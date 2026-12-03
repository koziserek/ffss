//! One ffss for each user on a Linux desktop: starting ffss again while
//! it runs hands the folders it was given to the ffss that runs, which
//! shows each in a new Files pane and comes to the front, and the second
//! program ends without a window.
//!
//! So a folder that another program opens with ffss (`xdg-open ~/Music`,
//! "Open folder" in a browser) lands in the window that is there, and the
//! names under home are read and followed by one program, not by one for
//! each start. Two that ran at once would each hold the whole table, and
//! each take up to half of what the system lets a user watch.
//!
//! The ffss that runs listens on a socket of its own in the user's
//! runtime folder (`$XDG_RUNTIME_DIR/ffss.sock`; in a Flatpak, in the
//! folder that every start of that Flatpak shares). A start sends it the
//! folders, each ended by a zero byte, closes its side, and waits for
//! `ok`: only then has the window got them, and only then does it end.
//! A start that gets no answer opens its own window, so a socket left by
//! an ffss that crashed only costs the time to find no one there.
//!
//! The folders are sent as the start was given them, made whole first:
//! a path is made absolute against the folder the start was run in,
//! which the running ffss does not know, and a `file://` address is made
//! a path. An address of a server is sent as it is.
//!
//! `ffss-app --new-instance` always opens a window of its own and does
//! not listen. Where there is no runtime folder, every start is on its
//! own, as before. On macOS and Windows nothing here is done: the system
//! hands a running app what it opens there in ways of its own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The word that makes a start open its own window.
pub const NEW_INSTANCE: &str = "--new-instance";

/// The folders a start was given, made whole: each path absolute against
/// `cwd`, a `file://` address as its path, a server's address as it is.
/// The word [`NEW_INSTANCE`] is left out.
pub fn folders(args: &[OsString], cwd: &Path) -> Vec<PathBuf> {
    args.iter()
        .filter(|arg| *arg != NEW_INSTANCE)
        .map(|arg| {
            let text = arg.to_string_lossy();
            if let Some(path) = file_uri(&text) {
                return path;
            }
            let path = PathBuf::from(arg);
            match text.contains("://") || path.is_absolute() {
                true => path,
                false => cwd.join(path),
            }
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn file_uri(text: &str) -> Option<PathBuf> {
    ffss_ui::wl_dnd::path_of_file_uri(text)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn file_uri(_text: &str) -> Option<PathBuf> {
    None
}

/// What a start does.
pub enum Start {
    /// The ffss that runs took the folders: this start ends.
    Handed,
    /// This start opens its window. With a listener when it is the one
    /// that further starts hand their folders to.
    Own(Option<Listener>),
}

/// Asks the ffss that runs to show `folders`, or becomes the one that
/// is asked. `args` are the words the start was given, to see whether
/// it was told to be on its own.
pub fn start(args: &[OsString], folders: &[PathBuf]) -> Start {
    if args.iter().any(|arg| arg == NEW_INSTANCE) {
        return Start::Own(None);
    }
    match socket_path() {
        Some(socket) => imp::start(&socket, folders),
        None => Start::Own(None),
    }
}

/// Where the socket is, or None where the user has no runtime folder.
fn socket_path() -> Option<PathBuf> {
    if !cfg!(all(unix, not(target_os = "macos"))) {
        return None;
    }
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?);
    // Inside a Flatpak the runtime folder is the sandbox's own, but this
    // folder in it is the same for every start of the Flatpak.
    let dir = match std::env::var("FLATPAK_ID") {
        Ok(id) if !id.is_empty() => runtime.join("app").join(id),
        _ => runtime,
    };
    dir.is_dir().then(|| dir.join("ffss.sock"))
}

/// The folders as they go over the socket: each, then a zero byte.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn encode(folders: &[PathBuf]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for folder in folders {
        bytes.extend_from_slice(folder.as_os_str().as_encoded_bytes());
        bytes.push(0);
    }
    bytes
}

/// The folders that [`encode`] wrote. What a bad start sent is passed
/// over: a folder that is not there is said to be so when it is shown.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn decode(bytes: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    bytes
        .split(|&b| b == 0)
        .filter(|word| !word.is_empty())
        .map(|word| PathBuf::from(std::ffi::OsStr::from_bytes(word)))
        .collect()
}

pub use imp::Listener;

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::*;
    use std::io::{self, Read as _, Write as _};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    /// How long a start waits for the ffss that runs to answer, and the
    /// ffss that runs for a start to send its folders.
    const PATIENCE: Duration = Duration::from_secs(3);

    /// The socket that the ffss which runs listens on.
    pub struct Listener {
        listener: UnixListener,
        path: PathBuf,
    }

    pub(super) fn start(socket: &Path, folders: &[PathBuf]) -> Start {
        if hand(socket, folders).is_ok() {
            return Start::Handed;
        }
        match listen(socket) {
            Ok(listener) => Start::Own(Some(listener)),
            // Another start became the listener a moment ago.
            Err(_) if hand(socket, folders).is_ok() => Start::Handed,
            Err(_) => Start::Own(None),
        }
    }

    /// Sends `folders` to whoever listens on `socket`, and waits for it
    /// to say it has them.
    pub(super) fn hand(socket: &Path, folders: &[PathBuf]) -> io::Result<()> {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        stream.write_all(&encode(folders))?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer)?;
        match answer == b"ok" {
            true => Ok(()),
            false => Err(io::Error::other("the ffss that runs did not take them")),
        }
    }

    /// Listens on `socket`. One that is there with nobody behind it, left
    /// by an ffss that did not end well, is taken away first.
    pub(super) fn listen(socket: &Path) -> io::Result<Listener> {
        let listener = match UnixListener::bind(socket) {
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => match UnixStream::connect(socket) {
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    std::fs::remove_file(socket)?;
                    UnixListener::bind(socket)?
                }
                _ => return Err(e),
            },
            bound => bound?,
        };
        Ok(Listener {
            listener,
            path: socket.to_owned(),
        })
    }

    impl Listener {
        /// Takes the folders of every later start on a thread of its own,
        /// for as long as the program runs, and gives each start's to
        /// `asked`, an empty list for a start that was given none.
        pub fn serve(self, asked: impl Fn(Vec<PathBuf>) + Send + 'static) {
            std::thread::spawn(move || {
                for stream in self.listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let _ = stream.set_read_timeout(Some(PATIENCE));
                    let _ = stream.set_write_timeout(Some(PATIENCE));
                    let mut bytes = Vec::new();
                    if stream.read_to_end(&mut bytes).is_ok() {
                        asked(decode(&bytes));
                        let _ = stream.write_all(b"ok");
                    }
                }
            });
        }

        /// The socket's file, to take away when the program ends.
        pub fn path(&self) -> &Path {
            &self.path
        }
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
mod imp {
    use super::*;

    /// Never made on this system.
    pub struct Listener;

    pub(super) fn start(_socket: &Path, _folders: &[PathBuf]) -> Start {
        Start::Own(None)
    }

    impl Listener {
        pub fn serve(self, _asked: impl Fn(Vec<PathBuf>) + Send + 'static) {}

        pub fn path(&self) -> &Path {
            Path::new("")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_folder_is_made_whole_where_the_start_was_run() {
        let cwd = Path::new("/home/anna/work");
        let got = folders(&words(&["notes", "/etc", "../music"]), cwd);
        assert_eq!(
            got,
            [
                PathBuf::from("/home/anna/work/notes"),
                PathBuf::from("/etc"),
                PathBuf::from("/home/anna/work/../music"),
            ]
        );
    }

    #[test]
    fn the_word_for_a_window_of_its_own_is_not_a_folder() {
        let got = folders(&words(&[NEW_INSTANCE, "/tmp"]), Path::new("/"));
        assert_eq!(got, [PathBuf::from("/tmp")]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_file_address_is_its_path_and_a_server_stays_an_address() {
        let got = folders(
            &words(&["file:///home/anna/My%20files", "sftp://anna@box/srv"]),
            Path::new("/"),
        );
        assert_eq!(
            got,
            [
                PathBuf::from("/home/anna/My files"),
                PathBuf::from("sftp://anna@box/srv"),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn folders_come_through_as_they_went_with_any_name() {
        let sent = [
            PathBuf::from("/tmp/a b"),
            PathBuf::from("/tmp/line\nbreak"),
            PathBuf::from("/tmp/ü"),
        ];
        assert_eq!(decode(&encode(&sent)), sent);
        assert!(decode(&encode(&[])).is_empty());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    mod socket {
        use super::super::imp::{hand, listen};
        use super::super::*;
        use std::sync::mpsc;
        use std::time::Duration;

        #[test]
        fn a_later_start_hands_its_folders_to_the_one_that_listens() {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("ffss.sock");
            // Nobody listens yet.
            assert!(hand(&socket, &[]).is_err());
            let (tx, rx) = mpsc::channel();
            let listener = listen(&socket).unwrap();
            assert_eq!(listener.path(), socket);
            listener.serve(move |folders| tx.send(folders).unwrap());
            let folders = [PathBuf::from("/tmp"), PathBuf::from("/home")];
            hand(&socket, &folders).unwrap();
            let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(got, folders);
            // A start with no folder asks for the window to come forward.
            hand(&socket, &[]).unwrap();
            assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().is_empty());
        }

        #[test]
        fn a_socket_left_by_an_ffss_that_crashed_is_taken_over() {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("ffss.sock");
            // Bound and dropped: the file stays, with nobody behind it.
            drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
            assert!(socket.exists());
            assert!(hand(&socket, &[]).is_err());
            let (tx, rx) = mpsc::channel();
            listen(&socket).unwrap().serve(move |f| tx.send(f).unwrap());
            hand(&socket, &[PathBuf::from("/")]).unwrap();
            let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(got, [PathBuf::from("/")]);
        }

        #[test]
        fn a_second_listener_is_refused_while_the_first_runs() {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("ffss.sock");
            let first = listen(&socket).unwrap();
            assert!(listen(&socket).is_err());
            first.serve(|_| {});
            assert!(listen(&socket).is_err());
        }
    }
}
