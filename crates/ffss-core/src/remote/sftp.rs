//! Files over SSH (SFTP): the way to the files of nearly every machine
//! that can be signed in to with `ssh`.
//!
//! Signing in goes as `ssh` does it. The server is the one `ssh` would
//! reach by that name (`~/.ssh/config`), and it has to show the key that
//! `~/.ssh/known_hosts` has for it: a server seen for the first time is
//! asked about, and one whose key changed is refused. Then the keys of
//! the agent are tried, the key files, and a password last.
//!
//! The library that speaks SSH works with futures. They run on a few
//! threads of their own here, and every call waits for its answer, so
//! that the rest of ffss, which gives each folder and each job a thread,
//! sees none of that.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::agent::client::AgentClient;
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{MethodKind, MethodSet};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::fs::File;
use russh_sftp::protocol::{FileAttributes, StatusCode};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::{Answers, Ask, Backend, Meta, Need, Server, Sink, ssh_config};
use crate::list::Kind;
use crate::ops::Progress;

/// How long a server has to answer the sign-in.
const SIGN_IN: Duration = Duration::from_secs(30);

/// How long a server has to answer anything asked after that, in
/// seconds.
const ANSWER: u64 = 30;

/// How many keys are shown to a server before a password is tried. A
/// server ends the connection after a few that it does not take.
const KEYS_TRIED: usize = 4;

/// The threads the futures of the SSH library run on.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ffss-ssh")
            .enable_all()
            .build()
            .expect("threads for the network")
    })
}

/// What the server showed for a key, when that was not one to go on
/// with.
enum Shown {
    /// A key that `known_hosts` has no line for.
    New { fingerprint: String, kind: String },
    /// Another key than the one `known_hosts` has, at this line.
    Changed { line: usize },
    /// A certificate, which is not looked into.
    Certificate,
}

/// Looks at the key a server shows.
struct Checks {
    host: String,
    port: u16,
    /// The fingerprint the user said to trust.
    trust: Option<String>,
    shown: Arc<Mutex<Option<Shown>>>,
}

impl client::Handler for Checks {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let note = |shown| {
            *self.shown.lock().unwrap_or_else(|e| e.into_inner()) = Some(shown);
            Ok(false)
        };
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return note(Shown::Certificate);
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        match keys::check_known_hosts(&self.host, self.port, key) {
            Ok(true) => Ok(true),
            Err(keys::Error::KeyChanged { line }) => note(Shown::Changed { line }),
            // No line for it, or no file yet.
            Ok(false) | Err(_) => {
                if self.trust.as_deref() != Some(fingerprint.as_str()) {
                    return note(Shown::New {
                        fingerprint,
                        kind: key.algorithm().to_string(),
                    });
                }
                // Written down, so that it is known from now on, to
                // `ssh` as well. Trusted for now even if that fails.
                let _ = keys::known_hosts::learn_known_hosts(&self.host, self.port, key);
                Ok(true)
            }
        }
    }
}

/// Signs in to `server`. Waits for it.
pub(super) fn connect(server: &Server, answers: &Answers) -> Result<Arc<dyn Backend>, Need> {
    let signed_in = runtime().block_on(async {
        match tokio::time::timeout(SIGN_IN, sign_in(server, answers)).await {
            Ok(done) => done,
            Err(_) => Err(Need::Failed(format!(
                "{} did not answer in time",
                server.host
            ))),
        }
    })?;
    Ok(Arc::new(signed_in))
}

fn failed<T>(why: String) -> Result<T, Need> {
    Err(Need::Failed(why))
}

async fn sign_in(server: &Server, answers: &Answers) -> Result<Sftp, Need> {
    let host = &server.host;
    let config = ssh_config::of(host);
    let machine = config.name.clone().unwrap_or_else(|| host.clone());
    let port = server.port.or(config.port).unwrap_or(22);
    let local = || std::env::var("USER").or_else(|_| std::env::var("USERNAME"));
    let Some(user) = (server.user.clone())
        .or(config.user.clone())
        .or(local().ok())
    else {
        return failed(format!(
            "Say who to sign in to {host} as: sftp://name@{host}"
        ));
    };
    let shown = Arc::new(Mutex::new(None));
    let checks = Checks {
        host: machine.clone(),
        port,
        trust: answers.trust.clone(),
        shown: shown.clone(),
    };
    let settings = client::Config {
        // A line that is quiet is kept open, and one that is dead is
        // noticed.
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    };
    let connected = client::connect(Arc::new(settings), (machine.as_str(), port), checks).await;
    let mut handle = match connected {
        Ok(handle) => handle,
        Err(e) => {
            let shown = shown.lock().unwrap_or_else(|e| e.into_inner()).take();
            return match shown {
                Some(Shown::New { fingerprint, kind }) => {
                    Err(Need::Ask(Ask::Trust { fingerprint, kind }))
                }
                Some(Shown::Changed { line }) => failed(format!(
                    "{host} shows another key than the one it had before. Someone may be \
                     listening in, or the machine was set up anew. Nothing was sent to it. If \
                     the new key is right, take line {line} out of ~/.ssh/known_hosts"
                )),
                Some(Shown::Certificate) => failed(format!(
                    "{host} shows a certificate for its key, which ffss cannot check yet"
                )),
                None => failed(format!("Could not reach {host}: {}", reach_error(&e))),
            };
        }
    };

    // The keys the agent holds, then the key files, then a password.
    let mut methods = MethodSet::client_supported();
    let mut tried: Vec<PublicKey> = Vec::new();
    let mut done = false;
    if let Some(mut agent) = agent().await {
        for key in agent.request_identities().await.unwrap_or_default() {
            if done || tried.len() >= KEYS_TRIED {
                break;
            }
            let keys::agent::AgentIdentity::PublicKey { key, .. } = key else {
                continue;
            };
            let hash = match key.algorithm().is_rsa() {
                true => rsa_hash(&handle).await,
                false => None,
            };
            tried.push(key.clone());
            let result = handle
                .authenticate_publickey_with(&user, key, hash, &mut agent)
                .await;
            // An agent that will not sign with a key is not the end.
            done = result.is_ok_and(|result| taken(&result, &mut methods));
        }
    }
    let files = match config.keys.is_empty() {
        false => config.keys.clone(),
        true => crate::places::home().map_or(Vec::new(), |home| {
            ["id_ed25519", "id_ecdsa", "id_rsa"]
                .map(|name| home.join(".ssh").join(name))
                .to_vec()
        }),
    };
    let mut locked: Option<PathBuf> = None;
    for file in files {
        if done || tried.len() >= KEYS_TRIED {
            break;
        }
        if !file.is_file() {
            continue;
        }
        let passphrase = (answers.passphrases.iter())
            .find(|(key, _)| *key == file)
            .map(|(_, passphrase)| passphrase.as_str());
        let key = match keys::load_secret_key(&file, passphrase) {
            Ok(key) => key,
            Err(keys::Error::KeyIsEncrypted) if passphrase.is_none() => {
                locked = locked.or(Some(file));
                continue;
            }
            Err(_) if passphrase.is_some() => {
                return Err(Need::Ask(Ask::Passphrase {
                    key: file,
                    wrong: true,
                }));
            }
            // A kind of key, or of file, that is not read.
            Err(_) => continue,
        };
        if tried.contains(key.public_key()) {
            continue;
        }
        tried.push(key.public_key().clone());
        let hash = match key.algorithm().is_rsa() {
            true => rsa_hash(&handle).await,
            false => None,
        };
        let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
        match handle.authenticate_publickey(&user, key).await {
            Ok(result) => done = taken(&result, &mut methods),
            Err(e) => return failed(format!("Could not sign in to {host}: {e}")),
        }
    }
    if !done && let Some(password) = &answers.password {
        let taken = match methods.contains(&MethodKind::Password) {
            true => match handle.authenticate_password(&user, password).await {
                Ok(result) => taken(&result, &mut methods),
                Err(e) => return failed(format!("Could not sign in to {host}: {e}")),
            },
            // Asked for in the server's own words: the answer to each
            // question is the password.
            false => typed_in(&mut handle, &user, password).await,
        };
        if !taken {
            return Err(Need::Ask(Ask::Password { user, wrong: true }));
        }
        done = true;
    }
    if !done {
        let takes_password = (methods.contains(&MethodKind::Password))
            || methods.contains(&MethodKind::KeyboardInteractive);
        return match locked {
            Some(key) if !answers.no_locked_keys => {
                Err(Need::Ask(Ask::Passphrase { key, wrong: false }))
            }
            _ if takes_password => Err(Need::Ask(Ask::Password { user, wrong: false })),
            _ => failed(format!(
                "{host} did not take any of your keys for {user}, and takes no password"
            )),
        };
    }

    let opened = async {
        let channel = handle.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        Ok::<_, russh::Error>(channel.into_stream())
    };
    let stream = match opened.await {
        Ok(stream) => stream,
        Err(e) => {
            return failed(format!(
                "{host} does not let files be reached over SSH: {e}"
            ));
        }
    };
    let sftp = match SftpSession::new(stream).await {
        Ok(sftp) => sftp,
        Err(e) => {
            return failed(format!(
                "{host} does not let files be reached over SSH: {e}"
            ));
        }
    };
    sftp.set_timeout(ANSWER);
    let home = (sftp.canonicalize(".").await).unwrap_or_else(|_| "/".to_owned());
    Ok(Sftp { handle, sftp, home })
}

/// Whether the server took what it was shown. If not, it says what it
/// would take.
fn taken(result: &AuthResult, methods: &mut MethodSet) -> bool {
    match result {
        AuthResult::Success => true,
        AuthResult::Failure {
            remaining_methods, ..
        } => {
            *methods = remaining_methods.clone();
            false
        }
    }
}

/// The way of signing with an RSA key that the server takes.
async fn rsa_hash(handle: &client::Handle<Checks>) -> Option<HashAlg> {
    handle
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten()
}

/// Why a server could not be reached, in words.
fn reach_error(e: &russh::Error) -> String {
    match e {
        russh::Error::IO(e) => e.to_string(),
        other => other.to_string(),
    }
}

/// Signs in the way a server asks for with questions of its own, by
/// answering each with the password.
async fn typed_in(handle: &mut client::Handle<Checks>, user: &str, password: &str) -> bool {
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await;
    // A server may ask more than once, and ask nothing in between.
    for _ in 0..4 {
        match reply {
            Ok(KeyboardInteractiveAuthResponse::Success) => return true,
            Ok(KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. }) => {
                let answers = prompts.iter().map(|_| password.to_owned()).collect();
                reply = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await;
            }
            _ => return false,
        }
    }
    false
}

type Agent = AgentClient<Box<dyn keys::agent::client::AgentStream + Send + Unpin>>;

/// The agent that holds the user's keys, where one runs.
#[cfg(unix)]
async fn agent() -> Option<Agent> {
    AgentClient::connect_env().await.ok().map(|a| a.dynamic())
}

/// The agent of Windows' own OpenSSH.
#[cfg(windows)]
async fn agent() -> Option<Agent> {
    (AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
        .await
        .ok())
    .map(|a| a.dynamic())
}

#[cfg(not(any(unix, windows)))]
async fn agent() -> Option<Agent> {
    None
}

/// A connection to a server, signed in, with its files open to be asked
/// for.
struct Sftp {
    /// Holds the connection open.
    handle: client::Handle<Checks>,
    sftp: SftpSession,
    home: String,
}

/// What the server said went wrong, as an error of the kind the system
/// has for it.
fn error(e: SftpError) -> io::Error {
    use io::ErrorKind::*;
    match e {
        SftpError::Status(status) => {
            let said = match status.error_message.trim() {
                "" | "Failure" => "the server refused, and did not say why".to_owned(),
                said => said.to_owned(),
            };
            let kind = match status.status_code {
                StatusCode::NoSuchFile => NotFound,
                StatusCode::PermissionDenied => PermissionDenied,
                StatusCode::OpUnsupported => Unsupported,
                StatusCode::NoConnection | StatusCode::ConnectionLost => ConnectionReset,
                _ => Other,
            };
            io::Error::new(kind, said)
        }
        SftpError::Timeout => io::Error::new(TimedOut, "the server did not answer in time"),
        other => io::Error::other(other.to_string()),
    }
}

fn meta_of(attrs: &FileAttributes) -> Meta {
    let kind = attrs.file_type();
    let time = |secs: Option<u32>| secs.map(|s| UNIX_EPOCH + Duration::from_secs(s.into()));
    Meta {
        kind: match () {
            _ if kind.is_dir() => Kind::Folder,
            _ if kind.is_file() => Kind::File,
            _ => Kind::Other,
        },
        link: kind.is_symlink(),
        size: attrs.size.unwrap_or(0),
        modified: time(attrs.mtime),
        accessed: time(attrs.atime),
        mode: attrs.permissions.map(|mode| mode & 0o7777),
        owner: attrs.user.clone().or(attrs.uid.map(|id| id.to_string())),
        group: attrs.group.clone().or(attrs.gid.map(|id| id.to_string())),
    }
}

/// A file on the server that is read from its start on.
struct Reader(File);

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        runtime().block_on(self.0.read(buf))
    }
}

/// A file on the server that is written.
struct Writer(File);

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        runtime().block_on(self.0.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        runtime().block_on(self.0.flush())
    }
}

impl Sink for Writer {
    fn done(mut self: Box<Self>, _: &Progress) -> io::Result<()> {
        // Waits for the server to say it has every byte.
        runtime().block_on(self.0.shutdown())
    }
}

impl Sftp {
    /// Waits for what was asked of the server.
    fn wait<T>(&self, asked: impl Future<Output = Result<T, SftpError>>) -> io::Result<T> {
        runtime().block_on(asked).map_err(error)
    }
}

impl Backend for Sftp {
    fn home(&self) -> String {
        self.home.clone()
    }

    fn alive(&self) -> bool {
        !self.handle.is_closed()
    }

    fn list(&self, dir: &str) -> io::Result<Vec<(String, Meta)>> {
        let listed = self.wait(self.sftp.read_dir(dir))?;
        Ok(listed
            .map(|entry| (entry.file_name(), meta_of(&entry.metadata())))
            .collect())
    }

    fn meta(&self, path: &str) -> io::Result<Meta> {
        (self.wait(self.sftp.symlink_metadata(path))).map(|attrs| meta_of(&attrs))
    }

    fn target(&self, path: &str) -> io::Result<Meta> {
        (self.wait(self.sftp.metadata(path))).map(|attrs| meta_of(&attrs))
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(Reader(self.wait(self.sftp.open(path))?)))
    }

    fn create(&self, path: &str) -> io::Result<Box<dyn Sink>> {
        Ok(Box::new(Writer(self.wait(self.sftp.create(path))?)))
    }

    fn make_folder(&self, path: &str) -> io::Result<()> {
        self.wait(self.sftp.create_dir(path))
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.wait(self.sftp.remove_file(path))
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        self.wait(self.sftp.remove_dir(path))
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.wait(self.sftp.rename(from, to))
    }

    fn replace(&self, from: &str, to: &str) -> io::Result<()> {
        // Most servers can put one file in the place of another at once.
        // With one that cannot, the old file waits under another name,
        // and comes back when the new one cannot take its place.
        if self.wait(self.sftp.posix_rename(from, to))? {
            return Ok(());
        }
        let old = format!("{from}-old");
        let there = self.wait(self.sftp.rename(to, &old)).is_ok();
        let went = self.wait(self.sftp.rename(from, to));
        if there {
            let _ = match went {
                Ok(()) => self.wait(self.sftp.remove_file(&old)),
                Err(_) => self.wait(self.sftp.rename(&old, to)),
            };
        }
        went
    }

    fn read_link(&self, path: &str) -> io::Result<String> {
        self.wait(self.sftp.read_link(path))
    }

    fn link(&self, target: &str, at: &str) -> io::Result<()> {
        // The other way round than the protocol was written down: the
        // server nearly every machine runs, OpenSSH, takes the target
        // first, and so every other client and server does by now.
        self.wait(self.sftp.symlink(target, at))
    }

    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        let attrs = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..FileAttributes::empty()
        };
        self.wait(self.sftp.set_metadata(path, attrs))
    }

    fn set_modified(&self, path: &str, modified: SystemTime) -> io::Result<()> {
        let secs = (modified.duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_secs());
        let secs = u32::try_from(secs).unwrap_or(u32::MAX);
        // The two times are only taken together.
        let attrs = FileAttributes {
            atime: Some(secs),
            mtime: Some(secs),
            ..FileAttributes::empty()
        };
        self.wait(self.sftp.set_metadata(path, attrs))
    }
}
