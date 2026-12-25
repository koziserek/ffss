//! A folder of this machine that stands in for a server, for the tests
//! of ffss: `test://name/…` reads and writes the folder that
//! [`serve_folder`] was given under that name. Everything that is done
//! to a server can so be tried without one, and the sign-in with it.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::{Answers, Ask, Backend, Meta, Need, Scheme, Server, Sink};
use crate::list::Kind;
use crate::ops::Progress;

/// A folder that is served.
struct Served {
    root: PathBuf,
    /// What has to be said to sign in, where something has to.
    password: Option<String>,
    /// Set to break the connections that stand, as a network does.
    cut: Arc<AtomicBool>,
    /// How many bytes can still be written before writing fails, as on
    /// a line that drops in the middle of a file.
    room: Arc<AtomicU64>,
}

static SERVED: Mutex<Option<HashMap<String, Served>>> = Mutex::new(None);

fn served<T>(with: impl FnOnce(&mut HashMap<String, Served>) -> T) -> T {
    let mut served = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    with(served.get_or_insert_with(HashMap::new))
}

/// Serves the folder `root` of this machine as the server `name`, and
/// says how a path names it. With a `password`, signing in asks for it.
/// For tests: what is served stays served while the program runs.
#[doc(hidden)]
pub fn serve_folder(name: &str, root: &Path, password: Option<&str>) -> Server {
    let was = served(|s| {
        s.insert(
            name.to_owned(),
            Served {
                root: root.to_owned(),
                password: password.map(str::to_owned),
                cut: Arc::default(),
                room: Arc::new(AtomicU64::new(u64::MAX)),
            },
        )
    });
    // A connection to what was served under the name before is over.
    if let Some(was) = was {
        was.cut.store(true, Relaxed);
    }
    let server = Server {
        scheme: Scheme::Test,
        user: None,
        host: name.to_owned(),
        port: None,
    };
    super::disconnect(&server);
    server
}

pub(super) fn is_served(name: &str) -> bool {
    served(|s| s.contains_key(name))
}

pub(super) fn connect(server: &Server, answers: &Answers) -> Result<Arc<dyn Backend>, Need> {
    let found = served(|s| {
        (s.get(&server.host)).map(|s| {
            let (cut, room) = (s.cut.clone(), s.room.clone());
            (s.root.clone(), s.password.clone(), cut, room)
        })
    });
    let Some((root, password, cut, room)) = found else {
        return Err(Need::Failed(format!("There is no server {}", server.host)));
    };
    if let Some(password) = password {
        match &answers.password {
            Some(given) if *given == password => {}
            given => {
                return Err(Need::Ask(Ask::Password {
                    user: "tester".into(),
                    wrong: given.is_some(),
                }));
            }
        }
    }
    Ok(Arc::new(Folder { root, cut, room }))
}

/// The connection to a folder that is served.
struct Folder {
    root: PathBuf,
    cut: Arc<AtomicBool>,
    room: Arc<AtomicU64>,
}

impl Folder {
    fn at(&self, path: &str) -> io::Result<PathBuf> {
        if self.cut.load(Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the connection was lost",
            ));
        }
        Ok(self.root.join(path.trim_start_matches('/')))
    }
}

fn meta_of(meta: &fs::Metadata) -> Meta {
    let link = meta.is_symlink();
    Meta {
        kind: match () {
            _ if meta.is_dir() => Kind::Folder,
            _ if meta.is_file() => Kind::File,
            _ => Kind::Other,
        },
        link,
        size: meta.len(),
        modified: meta.modified().ok(),
        accessed: meta.accessed().ok(),
        mode: Some(mode_of(meta)),
        owner: None,
        group: None,
    }
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn mode_of(meta: &fs::Metadata) -> u32 {
    match meta.permissions().readonly() {
        true => 0o444,
        false => 0o644,
    }
}

struct Writer(fs::File, Arc<AtomicU64>);

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let room = self.1.load(Relaxed);
        if room < buf.len() as u64 {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the connection was lost",
            ));
        }
        if room != u64::MAX {
            self.1.fetch_sub(buf.len() as u64, Relaxed);
        }
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Sink for Writer {
    fn done(self: Box<Self>, _: &Progress) -> io::Result<()> {
        self.0.sync_all()
    }
}

impl Backend for Folder {
    fn home(&self) -> String {
        "/home".into()
    }

    fn alive(&self) -> bool {
        !self.cut.load(Relaxed)
    }

    fn list(&self, dir: &str) -> io::Result<Vec<(String, Meta)>> {
        let mut listed = Vec::new();
        for entry in fs::read_dir(self.at(dir)?)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            listed.push((
                entry.file_name().to_string_lossy().into_owned(),
                meta_of(&meta),
            ));
        }
        Ok(listed)
    }

    fn meta(&self, path: &str) -> io::Result<Meta> {
        fs::symlink_metadata(self.at(path)?).map(|m| meta_of(&m))
    }

    fn target(&self, path: &str) -> io::Result<Meta> {
        fs::metadata(self.at(path)?).map(|m| meta_of(&m))
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(fs::File::open(self.at(path)?)?))
    }

    fn create(&self, path: &str) -> io::Result<Box<dyn Sink>> {
        let file = fs::File::create(self.at(path)?)?;
        Ok(Box::new(Writer(file, self.room.clone())))
    }

    fn make_folder(&self, path: &str) -> io::Result<()> {
        fs::create_dir(self.at(path)?)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        fs::remove_file(self.at(path)?)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        fs::remove_dir(self.at(path)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let to = self.at(to)?;
        if fs::symlink_metadata(&to).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "it is already there",
            ));
        }
        fs::rename(self.at(from)?, to)
    }

    fn replace(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(self.at(from)?, self.at(to)?)
    }

    fn read_link(&self, path: &str) -> io::Result<String> {
        fs::read_link(self.at(path)?).map(|t| t.to_string_lossy().into_owned())
    }

    #[cfg(unix)]
    fn link(&self, target: &str, at: &str) -> io::Result<()> {
        std::os::unix::fs::symlink(target, self.at(at)?)
    }

    #[cfg(not(unix))]
    fn link(&self, _target: &str, _at: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this server has no links",
        ))
    }

    #[cfg(unix)]
    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(self.at(path)?, fs::Permissions::from_mode(mode))
    }

    #[cfg(not(unix))]
    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        let path = self.at(path)?;
        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_readonly(mode & 0o200 == 0);
        fs::set_permissions(path, permissions)
    }

    fn set_modified(&self, path: &str, modified: SystemTime) -> io::Result<()> {
        let path = self.at(path)?;
        // A folder is opened to read, which is all Unix lets one be.
        let opened = match path.is_dir() {
            true => fs::File::open(path),
            false => fs::File::options().write(true).open(path),
        };
        opened?.set_modified(modified)
    }
}

/// Breaks the connections to the folder served as `name`, as a network
/// that fails does. The next thing asked of it signs in anew.
#[cfg(test)]
pub(super) fn cut(name: &str) {
    served(|s| {
        if let Some(served) = s.get_mut(name) {
            served.cut.store(true, Relaxed);
            served.cut = Arc::default();
        }
    });
}

/// Lets `bytes` more be written to the folder served as `name` before
/// writing fails.
#[cfg(test)]
pub(super) fn room(name: &str, bytes: u64) {
    served(|s| {
        if let Some(served) = s.get(name) {
            served.room.store(bytes, Relaxed);
        }
    });
}
