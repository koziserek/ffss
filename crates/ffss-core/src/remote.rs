//! Folders on other machines, reached over the network.
//!
//! A path may name a server: `sftp://anna@nas.local/srv/photos` is the
//! folder `/srv/photos` of the machine `nas.local`, as the user `anna`
//! sees it over SSH. The rest of ffss works with such a path as with any
//! other, as it does with a path into an archive. Reading a folder,
//! previewing a file and the jobs on files ask here first whether a path
//! names a server. `~` right after the server is the folder the user
//! starts in there: `sftp://nas.local/~/notes`.
//!
//! A server is reached through a [`Backend`], one for each way of talking
//! to one. So far that is SFTP ([`sftp`]). What is done to files is
//! written once, against that trait, in [`jobs`]: a copy reads from one
//! side and writes to the other, whichever of them is the disk.
//!
//! A server has to be signed in to before anything on it can be read:
//! [`connect`] does that, and says what it needs to be told when it
//! cannot on its own ([`Ask`]): whether to trust a server seen for the
//! first time, a password, or the passphrase of a key. The connection is
//! kept and used by every folder and job after that, and made again by
//! itself when it was lost.
//!
//! Another program that is built on this crate reads and writes a file
//! of a server as its bytes come: [`open`] and [`create`].

mod jobs;
mod sftp;
mod ssh_config;
mod test_server;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::info::Info;
use crate::list::{Entry, Kind, Listing};

pub(crate) use jobs::run;
pub use test_server::serve_folder;

/// The way a server is talked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    /// Files over SSH.
    Sftp,
    /// A folder of this machine that stands in for a server: see
    /// [`serve_folder`].
    #[doc(hidden)]
    Test,
}

impl Scheme {
    fn word(self) -> &'static str {
        match self {
            Scheme::Sftp => "sftp",
            Scheme::Test => "test",
        }
    }

    fn of_word(word: &str) -> Option<Scheme> {
        match word.to_ascii_lowercase().as_str() {
            "sftp" | "ssh" => Some(Scheme::Sftp),
            // Only a folder that is served is one: nothing else makes a
            // path of this kind.
            "test" => Some(Scheme::Test),
            _ => None,
        }
    }
}

/// A server, as a path names it: `sftp://anna@nas.local:2222`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Server {
    pub scheme: Scheme,
    /// Who to sign in as. Without one, the name `~/.ssh/config` gives for
    /// the host, else the user's name on this machine.
    pub user: Option<String>,
    pub host: String,
    /// Without one, the port the scheme usually has.
    pub port: Option<u16>,
}

impl Server {
    /// The server as it is written between `sftp://` and the path:
    /// `anna@nas.local:2222`.
    pub fn name(&self) -> String {
        let mut name = String::new();
        if let Some(user) = &self.user {
            name.push_str(user);
            name.push('@');
        }
        match self.host.contains(':') {
            // An address of IPv6 has colons of its own.
            true => name.push_str(&format!("[{}]", self.host)),
            false => name.push_str(&self.host),
        }
        if let Some(port) = self.port {
            name.push_str(&format!(":{port}"));
        }
        name
    }

    /// The path that names `inner` on this server. `inner` starts with
    /// `/`, as a path on the server does.
    pub fn path(&self, inner: &str) -> PathBuf {
        let mut path = format!("{}://{}", self.scheme.word(), self.name());
        if inner != "/" {
            path.push_str(inner);
        }
        PathBuf::from(path)
    }

    /// The server a text such as `anna@nas.local:2222` names.
    fn of_name(scheme: Scheme, name: &str) -> Option<Server> {
        let (user, rest) = match name.rsplit_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, name),
        };
        let (host, port) = match rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            Some((host, after)) => (host, after.strip_prefix(':')),
            None => match rest.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (rest, None),
            },
        };
        let port = match port {
            Some(port) => Some(port.parse().ok()?),
            None => None,
        };
        (!host.is_empty()).then(|| Server {
            scheme,
            user: user.filter(|u| !u.is_empty()).map(str::to_owned),
            host: host.to_owned(),
            port,
        })
    }
}

/// The server `path` names and the path on it, when it names one:
/// `sftp://nas.local/srv/photos` is `/srv/photos` on `nas.local`. The
/// path on the server starts with `/` and has no `/` at its end.
pub fn at(path: &Path) -> Option<(Server, String)> {
    let mut parts = path.components();
    // A path on this machine starts at a root or a drive.
    let Component::Normal(scheme) = parts.next()? else {
        return None;
    };
    let scheme = Scheme::of_word(scheme.to_str()?.strip_suffix(':')?)?;
    let Component::Normal(name) = parts.next()? else {
        return None;
    };
    let server = Server::of_name(scheme, name.to_str()?)?;
    if scheme == Scheme::Test && !test_server::is_served(&server.host) {
        return None;
    }
    let mut inner: Vec<String> = Vec::new();
    for part in parts {
        match part {
            Component::Normal(name) => inner.push(name.to_string_lossy().into_owned()),
            Component::ParentDir => drop(inner.pop()),
            _ => {}
        }
    }
    Some((server, format!("/{}", inner.join("/"))))
}

/// Whether `path` names something on a server.
pub fn is_inside(path: &Path) -> bool {
    at(path).is_some()
}

/// The path a typed text names, when it names a server: `sftp://nas`,
/// which is the folder the user starts in there, or
/// `sftp://anna@nas/srv/photos`.
pub fn typed(text: &str) -> Option<PathBuf> {
    // Windows writes a path with `\`, and so may its user.
    let text = match cfg!(windows) {
        true => text.trim().replace('\\', "/"),
        false => text.trim().to_owned(),
    };
    let (scheme, rest) = text.split_once("://")?;
    let scheme = Scheme::of_word(scheme)?;
    let (name, inner) = match rest.split_once('/') {
        Some((name, inner)) => (name, Some(inner)),
        None => (rest, None),
    };
    let server = Server::of_name(scheme, name)?;
    let path = match inner {
        // Only the server: where the user starts there.
        None => server.path("/~"),
        Some(inner) => server.path(&format!("/{}", inner.trim_end_matches('/'))),
    };
    // Written the one way such a path is, whatever was typed.
    at(&path).map(|(server, inner)| server.path(&inner))
}

/// What something on a server is, as the server says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Meta {
    /// What it is itself: a link is [`Kind::Other`] with `link` set.
    pub kind: Kind,
    pub link: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    /// The bits of Unix, where the server has them.
    pub mode: Option<u32>,
    pub owner: Option<String>,
    pub group: Option<String>,
}

/// A file on a server that is being written. It is only whole once
/// [`Sink::done`] said so: a server may refuse the last bytes.
pub(crate) trait Sink: Write + Send {
    fn done(self: Box<Self>) -> io::Result<()>;
}

/// One way of talking to a server, and a connection to one. Every path
/// is one on the server, starting with `/`.
///
/// Each call waits for the server, so none of them belongs on the thread
/// that draws.
pub(crate) trait Backend: Send + Sync {
    /// The folder the user starts in.
    fn home(&self) -> String;
    /// Whether the connection still stands.
    fn alive(&self) -> bool;
    /// The names in the folder `dir`, each with what it is. A link is
    /// listed as the link it is.
    fn list(&self, dir: &str) -> io::Result<Vec<(String, Meta)>>;
    /// What is at `path`. A link is described as the link it is.
    fn meta(&self, path: &str) -> io::Result<Meta>;
    /// What is at `path`, or what a link there leads to.
    fn target(&self, path: &str) -> io::Result<Meta>;
    fn open(&self, path: &str) -> io::Result<Box<dyn Read + Send>>;
    /// A new file at `path`, in place of one that is there.
    fn create(&self, path: &str) -> io::Result<Box<dyn Sink>>;
    fn make_folder(&self, path: &str) -> io::Result<()>;
    fn remove_file(&self, path: &str) -> io::Result<()>;
    /// Takes away a folder that is empty.
    fn remove_folder(&self, path: &str) -> io::Result<()>;
    /// Gives `from` the name `to`, where nothing is.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    /// Puts the file `from` where the file `to` is, in its place: at
    /// once where the server can, so that there is no moment without
    /// either.
    fn replace(&self, from: &str, to: &str) -> io::Result<()>;
    fn read_link(&self, path: &str) -> io::Result<String>;
    fn link(&self, target: &str, at: &str) -> io::Result<()>;
    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()>;
    fn set_modified(&self, path: &str, modified: SystemTime) -> io::Result<()>;
}

/// What [`connect`] needs to be told before it can sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// The server was not seen before: is the key it shows, by this
    /// fingerprint, the one its owner says it has?
    Trust {
        fingerprint: String,
        /// The kind of key: `ssh-ed25519`.
        kind: String,
    },
    /// The password of `user` on the server.
    Password {
        user: String,
        /// The one that was given was not taken.
        wrong: bool,
    },
    /// The passphrase the key in the file `key` is locked with.
    Passphrase { key: PathBuf, wrong: bool },
}

/// What the user told [`connect`]. Kept while the program runs, so that
/// a connection that was lost is made again without asking, and written
/// nowhere.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Answers {
    /// The fingerprint of the server's key that the user said to trust.
    pub trust: Option<String>,
    pub password: Option<String>,
    /// The passphrase of each key that has one.
    pub passphrases: Vec<(PathBuf, String)>,
    /// Do not sign in with keys that are locked: a password is given
    /// instead.
    pub no_locked_keys: bool,
}

/// Without what is secret, so that it never lands in a log.
impl std::fmt::Debug for Answers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answers")
            .field("trust", &self.trust)
            .field("password", &self.password.as_ref().map(|_| "…"))
            .field("passphrases", &self.passphrases.len())
            .field("no_locked_keys", &self.no_locked_keys)
            .finish()
    }
}

/// Why [`connect`] did not sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// It can once this is answered.
    Ask(Ask),
    /// It cannot, and this is why.
    Failed(String),
}

/// A connection, and what the user said to get it.
struct Held {
    backend: Arc<dyn Backend>,
    answers: Answers,
}

/// The servers that are signed in to.
static HELD: Mutex<Option<HashMap<Server, Held>>> = Mutex::new(None);

/// One sign-in at a time: two folders of one server that are read at
/// once share the connection the first of them makes.
static SIGNING_IN: Mutex<()> = Mutex::new(());

fn held<T>(with: impl FnOnce(&mut HashMap<Server, Held>) -> T) -> T {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    with(held.get_or_insert_with(HashMap::new))
}

/// Signs in to `server` with what the user said in `answers`, unless a
/// connection to it stands. Waits for the server, so it belongs on a
/// thread of its own.
pub fn connect(server: &Server, answers: &Answers) -> Result<(), Need> {
    // One that stands is not waited for behind another server's sign-in.
    if held(|h| h.get(server).is_some_and(|held| held.backend.alive())) {
        return Ok(());
    }
    let _one = SIGNING_IN.lock().unwrap_or_else(|e| e.into_inner());
    // What was said before still counts where nothing new is said.
    let before = held(|h| match h.get(server) {
        Some(held) if held.backend.alive() => None,
        Some(held) => Some(Some(held.answers.clone())),
        None => Some(None),
    });
    let Some(before) = before else {
        return Ok(());
    };
    let mut answers = answers.clone();
    if let Some(before) = before {
        answers.trust = answers.trust.or(before.trust);
        answers.password = answers.password.or(before.password);
        for known in before.passphrases {
            if !answers.passphrases.iter().any(|(key, _)| *key == known.0) {
                answers.passphrases.push(known);
            }
        }
        answers.no_locked_keys |= before.no_locked_keys;
    }
    let backend = match server.scheme {
        Scheme::Sftp => sftp::connect(server, &answers)?,
        Scheme::Test => test_server::connect(server, &answers)?,
    };
    held(|h| h.insert(server.clone(), Held { backend, answers }));
    Ok(())
}

/// Ends the connection to `server` and forgets what was said to get it.
pub fn disconnect(server: &Server) {
    held(|h| h.remove(server));
}

/// The connection to `server`: the one that stands, or a new one where
/// that needs no question.
pub(crate) fn backend(server: &Server) -> Result<Arc<dyn Backend>, String> {
    let get = || held(|h| h.get(server).map(|held| held.backend.clone()));
    if let Some(backend) = get().filter(|b| b.alive()) {
        return Ok(backend);
    }
    match connect(server, &Answers::default()) {
        Ok(()) => get().ok_or_else(|| format!("Not signed in to {}", server.host)),
        Err(Need::Ask(_)) => Err(not_signed_in(server)),
        Err(Need::Failed(why)) => Err(why),
    }
}

/// What is said of a server that has to be asked something before it can
/// be signed in to.
pub fn not_signed_in(server: &Server) -> String {
    format!("Not signed in to {} yet.", server.host)
}

/// The path on the server that `inner` means: `~` at its start is the
/// folder the user starts in.
pub(crate) fn real(backend: &dyn Backend, inner: &str) -> String {
    let rest = match inner.strip_prefix("/~") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => rest,
        _ => return inner.to_owned(),
    };
    let home = backend.home();
    match home.as_str() {
        "/" if rest.is_empty() => "/".to_owned(),
        "/" => rest.to_owned(),
        home => format!("{home}{rest}"),
    }
}

/// `inner` and a name in it, as one path on the server.
pub(crate) fn join(inner: &str, name: &str) -> String {
    match inner {
        "/" => format!("/{name}"),
        _ => format!("{inner}/{name}"),
    }
}

/// A connection, and the path on its server that is meant.
type Reached = (Arc<dyn Backend>, String);

/// The connection for `path` and the path on the server, when `path`
/// names a server.
fn reach(path: &Path) -> Option<Result<Reached, String>> {
    let (server, inner) = at(path)?;
    Some(backend(&server).map(|backend| {
        let inner = real(&*backend, &inner);
        (backend, inner)
    }))
}

/// What went wrong, in words: what the server said, or what the system
/// says of such an error.
pub(crate) fn said(e: &io::Error) -> String {
    use io::ErrorKind::*;
    match e.kind() {
        NotFound => "it is not there any more".into(),
        PermissionDenied => "you are not allowed to".into(),
        TimedOut => "the server did not answer in time".into(),
        _ => e.to_string(),
    }
}

/// The folder `dir` of a server, as a folder on the disk is listed.
/// `None` when `dir` does not name a server.
pub fn list(dir: &Path) -> Option<Result<Listing, String>> {
    let reached = reach(dir)?;
    Some(reached.and_then(|(backend, inner)| {
        let listed = backend
            .list(&inner)
            .map_err(|e| crate::list::could_not_read(dir, &e))?;
        let entries = listed
            .into_iter()
            .filter(|(name, _)| name != "." && name != "..")
            .map(|(name, meta)| {
                // A link is listed as what it leads to, which is asked.
                let led = match meta.link {
                    true => backend.target(&join(&inner, &name)).ok(),
                    false => None,
                };
                let kind = match (&led, meta.link) {
                    (Some(led), _) => led.kind,
                    (None, true) => Kind::Other,
                    (None, false) => meta.kind,
                };
                let of = led.as_ref().unwrap_or(&meta);
                Entry {
                    hidden: name.starts_with('.'),
                    file_name: name.clone().into(),
                    name,
                    kind,
                    link: meta.link,
                    size: (kind == Kind::File).then_some(of.size),
                    modified: of.modified,
                    names: 1,
                    complete: true,
                    program: false,
                }
            })
            .collect();
        Ok(Listing {
            dir: dir.to_owned(),
            entries,
            unreadable: 0,
            archive: None,
            complete: true,
        })
    }))
}

/// Whether there is something at `path`, when `path` names a server.
/// A server that is not signed in to is taken to have it: the folder
/// says what is wrong once it is shown.
pub fn exists(path: &Path) -> Option<bool> {
    Some(match reach(path)? {
        Ok((backend, inner)) => backend.meta(&inner).is_ok(),
        Err(_) => true,
    })
}

/// Whether `path` is a folder, when `path` names a server. One that
/// cannot be asked is taken to be one.
pub fn is_folder(path: &Path) -> Option<bool> {
    Some(match reach(path)? {
        Ok((backend, inner)) => backend
            .target(&inner)
            .map_or(true, |meta| meta.kind == Kind::Folder),
        Err(_) => true,
    })
}

/// The names of `from` that are already in the folder `to`, when `to`
/// names a server: see [`crate::ops::clashes`]. The folder is listed
/// once, however many names are asked about.
pub fn clashes(from: &[PathBuf], to: &Path) -> Option<Vec<String>> {
    let (backend, inner) = reach(to)?.ok()?;
    let there: Vec<String> = (backend.list(&inner).ok()?.into_iter())
        .map(|(name, _)| name)
        .collect();
    Some(
        from.iter()
            .filter(|path| path.parent() != Some(to))
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| there.contains(name))
            .collect(),
    )
}

/// The first `most` bytes of the file at `path`, when `path` names a
/// server.
pub fn head(path: &Path, most: usize) -> Option<Result<Vec<u8>, String>> {
    let reached = reach(path)?;
    let failed = |e: String| format!("Could not read {}: {e}", path.display());
    Some(reached.and_then(|(backend, inner)| {
        let mut head = Vec::new();
        let file = backend.open(&inner).map_err(|e| failed(said(&e)))?;
        (file.take(most as u64).read_to_end(&mut head)).map_err(|e| failed(said(&e)))?;
        Ok(head)
    }))
}

/// The file at `path` of a server, to be read from its start to its end,
/// when `path` names a server: for a program that takes the bytes as they
/// come, without a copy on the disk.
pub fn open(path: &Path) -> Option<Result<Box<dyn Read + Send>, String>> {
    let reached = reach(path)?;
    let failed = |e: String| format!("Could not read {}: {e}", path.display());
    Some(
        reached
            .map_err(failed)
            .and_then(|(backend, inner)| backend.open(&inner).map_err(|e| failed(said(&e)))),
    )
}

/// A file on a server that is being written by whoever has its bytes:
/// see [`create`]. The bytes go to a hidden name beside the file, which
/// takes the file's place only when [`Writing::done`] is called. One that
/// is dropped before that leaves the file as it was, and nothing beside
/// it.
pub struct Writing {
    backend: Arc<dyn Backend>,
    sink: Option<Box<dyn Sink>>,
    part: String,
    to: String,
    path: PathBuf,
}

impl Writing {
    fn failed(&self, e: &io::Error) -> String {
        format!("Could not write {}: {}", self.path.display(), said(e))
    }

    /// Ends the file and gives it its name, in the place of a file that
    /// has it.
    pub fn done(mut self) -> Result<(), String> {
        let whole = match self.sink.take() {
            Some(sink) => sink.done(),
            None => Ok(()),
        };
        let placed = whole.and_then(|()| self.backend.replace(&self.part, &self.to));
        placed.map_err(|e| {
            let _ = self.backend.remove_file(&self.part);
            self.failed(&e)
        })
    }
}

impl Write for Writing {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match &mut self.sink {
            Some(sink) => sink.write(bytes),
            None => Err(io::Error::other("the file was ended")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.sink {
            Some(sink) => sink.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        // Given up: what was written so far is not kept.
        if self.sink.take().is_some() {
            let _ = self.backend.remove_file(&self.part);
        }
    }
}

/// Starts a new file at `path` of a server, when `path` names a server:
/// for a program that has the bytes itself, where a copy has a file to
/// read them from. The folders on the way that are missing are made.
pub fn create(path: &Path) -> Option<Result<Writing, String>> {
    let reached = reach(path)?;
    let failed = |e: String| format!("Could not write {}: {e}", path.display());
    Some(reached.map_err(failed).and_then(|(backend, to)| {
        let (folder, name) = match to.rsplit_once('/') {
            Some((folder, name)) if !name.is_empty() => (folder, name),
            _ => return Err(failed("it names no file".into())),
        };
        make_folders(&*backend, folder).map_err(|e| failed(said(&e)))?;
        // A hidden name beside that is free, as a copy takes one.
        let base = format!(".{name}.ffss-part");
        let beside = |name: &str| format!("{folder}/{name}");
        let mut part = beside(&base);
        let mut n = 2;
        while backend.meta(&part).is_ok() {
            part = beside(&format!("{base}-{n}"));
            n += 1;
        }
        let sink = backend.create(&part).map_err(|e| failed(said(&e)))?;
        Ok(Writing {
            backend,
            sink: Some(sink),
            part,
            to,
            path: path.to_owned(),
        })
    }))
}

/// Makes the folder `folder` of a server and the folders above it, where
/// they are missing.
fn make_folders(backend: &dyn Backend, folder: &str) -> io::Result<()> {
    if folder.is_empty() || backend.target(folder).is_ok() {
        return Ok(());
    }
    if let Some((above, _)) = folder.rsplit_once('/') {
        make_folders(backend, above)?;
    }
    match backend.make_folder(folder) {
        // Another program may have made it in between.
        Err(_) if backend.target(folder).is_ok() => Ok(()),
        made => made,
    }
}

/// Copies the file at `path` of a server into a folder for temporary
/// files, to be opened by another program, and says where it is.
pub fn fetch(path: &Path) -> Result<PathBuf, String> {
    let name = crate::ops::name_of(path);
    let failed = |e: String| format!("Could not fetch {name}: {e}");
    let (backend, inner) = reach(path)
        .ok_or_else(|| format!("{} is not on a server", path.display()))?
        .map_err(failed)?;
    let to = crate::archive::temp_dir()?.join(&name);
    let mut from = backend.open(&inner).map_err(|e| failed(said(&e)))?;
    let mut file = std::fs::File::create(&to).map_err(|e| failed(e.to_string()))?;
    io::copy(&mut from, &mut file).map_err(|e| failed(said(&e)))?;
    Ok(to)
}

/// What is known about the thing at `path`, when `path` names a server:
/// see [`crate::info::of`].
pub fn info(path: &Path) -> Option<Result<Info, String>> {
    let reached = reach(path)?;
    let failed = |e: String| format!("Could not read about {}: {e}", path.display());
    Some(reached.map_err(failed).and_then(|(backend, inner)| {
        let meta = backend.meta(&inner).map_err(|e| failed(said(&e)))?;
        let kind = match (meta.link, meta.kind) {
            (true, _) => "Link",
            (_, Kind::Folder) => "Folder",
            (_, Kind::File) => "File",
            (_, Kind::Other) => "Other",
        };
        let inside = (meta.kind == Kind::Folder)
            .then(|| backend.list(&inner).ok())
            .flatten()
            .map(|listed| {
                let listed = listed.iter();
                listed.filter(|(n, _)| n != "." && n != "..").count()
            });
        let target = match meta.link {
            true => backend.read_link(&inner).ok().map(PathBuf::from),
            false => None,
        };
        Ok(Info {
            path: path.to_owned(),
            kind,
            target,
            size: (meta.kind == Kind::File).then_some(meta.size),
            inside,
            modified: meta.modified,
            accessed: meta.accessed,
            created: None,
            mode: meta.mode.unwrap_or(0) & 0o7777,
            owner: meta.owner,
            group: meta.group,
            // A server is not asked for tags.
            tags: Default::default(),
        })
    }))
}

#[cfg(test)]
mod tests;
