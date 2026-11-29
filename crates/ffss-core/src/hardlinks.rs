//! A file's other names: the hard links that lead to the same file from
//! other folders.
//!
//! How many names a file has comes with what a folder listing asks of each
//! file anyway on Linux and macOS, and takes one more question per file
//! on Windows ([`count`]).
//!
//! Where the other names are is another matter. Windows keeps a list of a
//! file's names on NTFS, and [`find`] reads it at once. Linux and macOS
//! keep no such list: the only way is to look through the folders of the
//! disk the file is on for an entry that is the same file. [`find`] looks
//! near the file first, in its folder and everything under it, then in the
//! folder above and everything under that, and so on up to the top of the
//! disk, and stops as soon as it has found as many names as the file has.
//! Most hard links are close to each other, so that is usually quick, but
//! on a large disk the last of them can take minutes: it runs on a thread
//! of its own, says how far it is through a [`Search`], and can be
//! stopped.
//!
//! That search is the last resort. Where a table of names is kept
//! ([`crate::index`]), it has the other names already, and
//! [`find_knowing`] only asks each of them whether it is still one: the
//! disk is looked through for the names the table does not have.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// How many names the file at `path` has, of which `meta` was asked
/// already: 1 for most files. A folder and anything that is not a file
/// is given 1, as the count a system keeps for a folder says something
/// else (how many folders are in it).
pub fn count(path: &Path, meta: &std::fs::Metadata) -> u32 {
    if !meta.is_file() {
        return 1;
    }
    count_of_file(path, meta).max(1)
}

#[cfg(unix)]
fn count_of_file(_path: &Path, meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    u32::try_from(meta.nlink()).unwrap_or(u32::MAX)
}

#[cfg(windows)]
fn count_of_file(path: &Path, _meta: &std::fs::Metadata) -> u32 {
    windows::count(path).unwrap_or(1)
}

#[cfg(not(any(unix, windows)))]
fn count_of_file(_path: &Path, _meta: &std::fs::Metadata) -> u32 {
    1
}

/// How far a search for a file's other names is, read by the window while
/// it runs.
#[derive(Debug, Default)]
pub struct Search {
    /// Set to ask the search to stop.
    pub stop: AtomicBool,
    /// How many folders were looked through so far.
    pub folders: AtomicU64,
    /// How many folders could not be read, and so were not looked
    /// through.
    pub unreadable: AtomicU64,
    /// How many other names the file has, as far as the system says.
    pub wanted: AtomicU64,
    done: AtomicBool,
    found: Mutex<Vec<PathBuf>>,
    error: Mutex<Option<String>>,
}

impl Search {
    /// The other names found so far, nearest first.
    pub fn found(&self) -> Vec<PathBuf> {
        self.found.lock().map(|f| f.clone()).unwrap_or_default()
    }

    /// Whether the search has ended: it found them all, looked
    /// everywhere, was stopped, or could not start.
    pub fn is_done(&self) -> bool {
        self.done.load(Relaxed)
    }

    /// Why the search could not start.
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|e| e.clone())
    }

    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// Adds a name, unless it was found already.
    fn add(&self, path: PathBuf) {
        if let Ok(mut found) = self.found.lock()
            && !found.contains(&path)
        {
            found.push(path);
        }
    }

    #[cfg(unix)]
    fn enough(&self) -> bool {
        let found = self.found.lock().map(|f| f.len()).unwrap_or(0) as u64;
        found >= self.wanted.load(Relaxed)
    }

    fn fail(&self, error: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(error);
        }
    }
}

/// Looks for the other names of the file at `path`, and says what it
/// finds through `search` as it goes. It returns when it has ended.
pub fn find(path: &Path, search: &Search) {
    find_knowing(path, search, &[]);
}

/// As [`find`], when some names are known from before, as a table of
/// names has them ([`crate::index::Index::other_names`]): each of
/// `known` is asked whether it is still a name of the file, and the disk
/// is only looked through when that leaves names to find. With all of
/// them known, the answer is there at once.
pub fn find_knowing(path: &Path, search: &Search, known: &[PathBuf]) {
    if let Err(e) = find_names(path, search, known) {
        search.fail(e);
    }
    search.done.store(true, Relaxed);
}

/// Whether `path` is in a trash folder: a name there is a file that was
/// moved to the trash, not one that is still in use.
pub fn in_trash(path: &Path) -> bool {
    let names: Vec<String> = (path.components())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let trash = |name: &str| {
        name == ".Trash"
            || name == ".Trashes"
            || name.starts_with(".Trash-")
            || name.eq_ignore_ascii_case("$Recycle.Bin")
    };
    names.iter().any(|n| trash(n)) || names.windows(2).any(|w| w[0] == "share" && w[1] == "Trash")
}

fn could_not_ask(path: &Path, e: &std::io::Error) -> String {
    format!("Could not ask {} for its other names: {e}", path.display())
}

#[cfg(unix)]
fn find_names(path: &Path, search: &Search, known: &[PathBuf]) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::metadata(path).map_err(|e| could_not_ask(path, &e))?;
    let wanted = meta.nlink().saturating_sub(1);
    search.wanted.store(wanted, Relaxed);
    if wanted == 0 || !meta.is_file() {
        return Ok(());
    }
    // The folder it is in, as the system knows it: going up from there
    // follows the disk, not the links on the way.
    let (dir, name) = match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => (dir, name),
        _ => return Ok(()),
    };
    let dir = match dir.as_os_str().is_empty() {
        true => Path::new("."),
        false => dir,
    };
    let mut from = std::fs::canonicalize(dir).map_err(|e| could_not_ask(path, &e))?;
    let itself = from.join(name);
    let file = unix::Wanted {
        dev: meta.dev(),
        ino: meta.ino(),
        itself,
    };
    // What was known before, as far as it is still true.
    for name in known {
        let same = std::fs::symlink_metadata(name)
            .is_ok_and(|m| m.is_file() && m.dev() == file.dev && m.ino() == file.ino);
        if same && *name != file.itself {
            search.add(name.clone());
        }
    }
    if search.enough() {
        return Ok(());
    }
    let mut done: Option<PathBuf> = None;
    loop {
        unix::walk(&from, done.as_deref(), &file, search);
        if search.enough() || search.stopped() {
            return Ok(());
        }
        // Up, unless that is another disk: a hard link never leads
        // from one disk to another.
        let Some(up) = from.parent().map(Path::to_owned) else {
            return Ok(());
        };
        match std::fs::metadata(&up) {
            Ok(m) if m.dev() == file.dev => {}
            _ => return Ok(()),
        }
        done = Some(std::mem::replace(&mut from, up));
    }
}

#[cfg(unix)]
mod unix {
    use std::collections::VecDeque;
    use std::os::unix::fs::{DirEntryExt as _, MetadataExt as _};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering::Relaxed;

    use super::Search;

    /// The file whose names are looked for.
    pub struct Wanted {
        pub dev: u64,
        pub ino: u64,
        /// The name it was asked about, which is not one of the others.
        pub itself: PathBuf,
    }

    /// Looks through `top` and every folder under it on the same disk,
    /// nearest first, but not through `done`, which was looked through
    /// already.
    pub fn walk(top: &Path, done: Option<&Path>, file: &Wanted, search: &Search) {
        let mut queue = VecDeque::from([top.to_owned()]);
        while let Some(dir) = queue.pop_front() {
            if search.stopped() || search.enough() {
                return;
            }
            let Ok(read) = std::fs::read_dir(&dir) else {
                search.unreadable.fetch_add(1, Relaxed);
                continue;
            };
            search.folders.fetch_add(1, Relaxed);
            for entry in read.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    let path = entry.path();
                    if Some(path.as_path()) == done {
                        continue;
                    }
                    // Not into another disk mounted here.
                    if entry.metadata().is_ok_and(|m| m.dev() == file.dev) {
                        queue.push_back(path);
                    }
                } else if kind.is_file() && entry.ino() == file.ino {
                    let path = entry.path();
                    let same = entry.metadata().is_ok_and(|m| m.dev() == file.dev);
                    if same && path != file.itself {
                        search.add(path);
                        if search.enough() {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
fn find_names(path: &Path, search: &Search, _known: &[PathBuf]) -> Result<(), String> {
    let wanted = windows::count(path).map_err(|e| could_not_ask(path, &e))?;
    search
        .wanted
        .store(u64::from(wanted.saturating_sub(1)), Relaxed);
    if wanted <= 1 {
        return Ok(());
    }
    search.folders.store(1, Relaxed);
    let itself = windows::plain(path).to_lowercase();
    for name in windows::names(path).map_err(|e| could_not_ask(path, &e))? {
        if search.stopped() {
            break;
        }
        if windows::plain(&name).to_lowercase() != itself {
            search.add(name);
        }
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn find_names(_path: &Path, _search: &Search, _known: &[PathBuf]) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    //! What NTFS says about a file's names.

    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_HANDLE_EOF, ERROR_MORE_DATA, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FindClose, FindFirstFileNameW,
        FindNextFileNameW, GetFileInformationByHandle, GetVolumePathNameW, OPEN_EXISTING,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// The text up to the first nul.
    fn text(buf: &[u16]) -> OsString {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..end])
    }

    /// A path without the `\\?\` that marks a long one, to compare it.
    pub fn plain(path: &Path) -> String {
        let text = path.to_string_lossy();
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
    }

    /// How many names the file has.
    pub fn count(path: &Path) -> io::Result<u32> {
        let name = wide(path);
        // SAFETY: `name` ends with a nul, and the handle is closed below.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: an all-zero BY_HANDLE_FILE_INFORMATION is a valid value.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `handle` is open and `info` is ours to write.
        let ok = unsafe { GetFileInformationByHandle(handle, &mut info) } != 0;
        let error = io::Error::last_os_error();
        // SAFETY: `handle` is open, and not used after this.
        unsafe { CloseHandle(handle) };
        match ok {
            true => Ok(info.nNumberOfLinks),
            false => Err(error),
        }
    }

    /// Every name of the file, this one among them, as whole paths.
    pub fn names(path: &Path) -> io::Result<Vec<PathBuf>> {
        let name = wide(path);
        // The volume the file is on, as `C:\` or the folder it is
        // mounted in: the names come without it.
        let mut volume = vec![0u16; 1024];
        // SAFETY: `name` ends with a nul, and `volume` is as long as said.
        let ok = unsafe { GetVolumePathNameW(name.as_ptr(), volume.as_mut_ptr(), 1024) } != 0;
        if !ok {
            return Err(io::Error::last_os_error());
        }
        let volume = PathBuf::from(text(&volume));
        let mut buf = vec![0u16; 1024];
        let mut names = Vec::new();
        let mut handle;
        loop {
            let mut len = buf.len() as u32;
            // SAFETY: `name` ends with a nul, and `buf` is `len` long.
            handle = unsafe { FindFirstFileNameW(name.as_ptr(), 0, &mut len, buf.as_mut_ptr()) };
            if handle != INVALID_HANDLE_VALUE {
                break;
            }
            // SAFETY: only reads the error of this thread.
            match unsafe { GetLastError() } {
                ERROR_MORE_DATA => buf.resize(len as usize + 1, 0),
                _ => return Err(io::Error::last_os_error()),
            }
        }
        let whole = |buf: &[u16]| {
            let name = text(buf);
            let name = name.to_string_lossy();
            volume.join(name.trim_start_matches('\\'))
        };
        names.push(whole(&buf));
        loop {
            let mut len = buf.len() as u32;
            // SAFETY: `handle` is open, and `buf` is `len` long.
            let ok = unsafe { FindNextFileNameW(handle, &mut len, buf.as_mut_ptr()) } != 0;
            if ok {
                names.push(whole(&buf));
                continue;
            }
            // SAFETY: only reads the error of this thread.
            match unsafe { GetLastError() } {
                ERROR_MORE_DATA => buf.resize(len as usize + 1, 0),
                ERROR_HANDLE_EOF => break,
                _ => {
                    let error = io::Error::last_os_error();
                    // SAFETY: `handle` is open, and not used after this.
                    unsafe { FindClose(handle) };
                    return Err(error);
                }
            }
        }
        // SAFETY: `handle` is open, and not used after this.
        unsafe { FindClose(handle) };
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(path: &Path) -> Search {
        let search = Search::default();
        find(path, &search);
        assert_eq!(search.error(), None);
        assert!(search.is_done());
        search
    }

    #[test]
    fn a_file_with_one_name_has_no_others() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("one.txt");
        std::fs::write(&file, "hello").unwrap();
        let meta = std::fs::metadata(&file).unwrap();
        assert_eq!(count(&file, &meta), 1);
        let search = found(&file);
        assert_eq!(search.wanted.load(Relaxed), 0);
        assert!(search.found().is_empty());
    }

    #[test]
    fn a_folder_counts_as_one_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub/deeper")).unwrap();
        let meta = std::fs::metadata(dir.path().join("sub")).unwrap();
        assert_eq!(count(&dir.path().join("sub"), &meta), 1);
    }

    #[test]
    fn the_other_names_are_found_near_and_further_up() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("a/b/c")).unwrap();
        std::fs::create_dir_all(root.join("x/y")).unwrap();
        let file = root.join("a/b/c/file.txt");
        std::fs::write(&file, "hello").unwrap();
        // Beside it, below the folder above, and in another branch.
        std::fs::hard_link(&file, root.join("a/b/c/beside.txt")).unwrap();
        std::fs::hard_link(&file, root.join("a/up.txt")).unwrap();
        std::fs::hard_link(&file, root.join("x/y/far.txt")).unwrap();
        std::fs::write(root.join("x/y/other.txt"), "hello").unwrap();

        let meta = std::fs::metadata(&file).unwrap();
        assert_eq!(count(&file, &meta), 4);
        let search = found(&file);
        assert_eq!(search.wanted.load(Relaxed), 3);
        let names = search.found();
        // The nearest comes first, where the disk is looked through.
        #[cfg(unix)]
        assert_eq!(names[0], root.join("a/b/c/beside.txt"));
        let mut names: Vec<_> = names.iter().map(|p| p.file_name().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["beside.txt", "far.txt", "up.txt"]);
    }

    #[test]
    fn a_stopped_search_ends() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "hello").unwrap();
        std::fs::hard_link(&file, dir.path().join("other.txt")).unwrap();
        let search = Search::default();
        search.stop.store(true, Relaxed);
        find(&file, &search);
        assert!(search.is_done());
    }

    #[test]
    fn a_file_that_is_not_there_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let search = Search::default();
        find(&dir.path().join("gone.txt"), &search);
        let said = search.error().unwrap();
        assert!(said.contains("gone.txt"), "{said}");
    }

    #[test]
    fn names_in_a_trash_are_told_apart() {
        assert!(in_trash(Path::new(
            "/home/anna/.local/share/Trash/files/a.txt"
        )));
        assert!(in_trash(Path::new("/media/disk/.Trash-1000/files/a.txt")));
        assert!(in_trash(Path::new("/Users/anna/.Trash/a.txt")));
        assert!(!in_trash(Path::new("/home/anna/share/a.txt")));
        assert!(!in_trash(Path::new("/home/anna/Trash/a.txt")));
    }

    #[cfg(unix)]
    #[test]
    fn names_known_from_before_are_asked_and_spare_the_search() {
        let dir = tempfile::tempdir().unwrap();
        let at = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(at.join("far")).unwrap();
        std::fs::write(at.join("a.txt"), "one").unwrap();
        std::fs::hard_link(at.join("a.txt"), at.join("far/b.txt")).unwrap();
        std::fs::write(at.join("other.txt"), "another file").unwrap();
        // One that is right, one that is another file now, one that is
        // gone.
        let known = [at.join("far/b.txt"), at.join("other.txt"), at.join("gone")];
        let search = Search::default();
        find_knowing(&at.join("a.txt"), &search, &known);
        assert!(search.is_done());
        assert_eq!(search.found(), [at.join("far/b.txt")]);
        // No folder had to be looked through.
        assert_eq!(search.folders.load(Relaxed), 0);
        // With nothing known that is true, the disk is looked through.
        let search = Search::default();
        find_knowing(&at.join("a.txt"), &search, &known[1..]);
        assert_eq!(search.found(), [at.join("far/b.txt")]);
        assert!(search.folders.load(Relaxed) > 0);
    }
}
