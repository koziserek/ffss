//! Archives as folders.
//!
//! A path may go on past an archive: `/home/anna/photos.zip/2026/a.jpg`
//! is the file `2026/a.jpg` inside `photos.zip`. The rest of ffss works
//! with such a path as with any other. Reading a folder, previewing a
//! file and the jobs on files ask here first whether a path leads into an
//! archive.
//!
//! An archive inside an archive opens the same way. The inner one is
//! unpacked into a folder for temporary files, and read from there; a
//! change to it is put back into the outer one.
//!
//! ZIP, 7z and TAR archives (also packed with gzip, bzip2, xz, zstd, lz4
//! or lzip) can be made and changed: files can be added, replaced,
//! renamed and taken out. A change writes the archive anew beside the old
//! one and then takes its place, so that a change that is stopped, or
//! fails, leaves the archive as it was. Every other kind is only read:
//! RAR, ISO disc images, CAB, LZH, XAR, `ar` (with `.deb` and `.a`),
//! cpio, a TAR packed with the old `.lzma`, and single packed files such
//! as `notes.txt.gz`.
//!
//! ZIP, 7z and RAR archives can be locked with a password. One that is
//! read without its password says so, and is noted for whoever can ask
//! the user ([`asked_since`]); the password that was typed is tried and kept
//! by [`unlock`].
//!
//! A file that comes out of an archive keeps its time and, on Unix, the
//! permissions the archive says it was packed with (so a program stays
//! one that runs), less the user's umask and without setuid, setgid or
//! the sticky bit, as `tar` unpacks for a user who is not the
//! administrator.
//!
//! What an archive holds is kept after the first look, for as long as
//! the archive stays the same: many kinds can only be listed by reading
//! them from start to end.

mod edit;
mod iso;
mod jobs;
mod lock;
mod read;
mod seven;
mod tar;
mod xar;
mod zip;

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use crate::list::{Entry, Kind, Listing};
use crate::ops::Progress;

use edit::Edit;
pub(crate) use jobs::run;
use lock::Lock;
pub use lock::{Locked, asked_since, lock_new, unlock};

/// How a single run of bytes is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pack {
    Gz,
    Bz2,
    Xz,
    Lzma,
    Lzip,
    Zst,
    Lz4,
}

/// A kind of archive ffss can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Zip,
    /// A tape archive, alone or packed as a whole.
    Tar(Option<Pack>),
    /// One packed file, such as `notes.txt.gz`: a folder of one file.
    Packed(Pack),
    SevenZ,
    Rar,
    Xar,
    /// The image of a CD or DVD.
    Iso,
    Cab,
    Lzh,
    /// The archive of `ar`: also a `.deb` package and a `.a` library.
    Ar,
    Cpio,
}

impl Format {
    /// What the name of a file says it is, by its ending. This is what
    /// decides whether Enter goes into a file: a document that happens
    /// to be a ZIP archive inside, such as `.docx`, still opens in its
    /// program.
    pub fn of_name(name: &str) -> Option<Format> {
        let name = name.to_lowercase();
        let ends = |endings: &[&str]| endings.iter().any(|e| name.ends_with(e));
        let packs = [
            (Pack::Gz, &[".tar.gz", ".tgz", ".crate"][..], ".gz"),
            (Pack::Bz2, &[".tar.bz2", ".tbz", ".tbz2"][..], ".bz2"),
            (Pack::Xz, &[".tar.xz", ".txz"][..], ".xz"),
            (Pack::Zst, &[".tar.zst", ".tzst"][..], ".zst"),
            (Pack::Lz4, &[".tar.lz4"][..], ".lz4"),
            (Pack::Lzip, &[".tar.lz"][..], ".lz"),
            (Pack::Lzma, &[".tar.lzma", ".tlz"][..], ".lzma"),
        ];
        for (pack, tars, alone) in packs {
            if ends(tars) {
                return Some(Format::Tar(Some(pack)));
            }
            if ends(&[alone]) {
                return Some(Format::Packed(pack));
            }
        }
        let by_ending: [(&[&str], Format); 10] = [
            (
                &[
                    ".zip", ".jar", ".war", ".ear", ".apk", ".cbz", ".xpi", ".whl", ".nupkg",
                ],
                Format::Zip,
            ),
            (&[".tar"], Format::Tar(None)),
            (&[".7z", ".cb7"], Format::SevenZ),
            (&[".rar", ".cbr"], Format::Rar),
            (&[".xar", ".pkg"], Format::Xar),
            (&[".iso"], Format::Iso),
            (&[".cab"], Format::Cab),
            (&[".lzh", ".lha"], Format::Lzh),
            (&[".ar", ".a", ".deb", ".udeb"], Format::Ar),
            (&[".cpio"], Format::Cpio),
        ];
        (by_ending.iter())
            .find(|(endings, _)| ends(endings))
            .map(|(_, format)| *format)
    }

    /// What the first bytes of a file say it is.
    fn of_start(head: &[u8]) -> Option<Format> {
        let at = |from: usize, bytes: &[u8]| head.get(from..from + bytes.len()) == Some(bytes);
        Some(match () {
            _ if at(0, b"PK\x03\x04") || at(0, b"PK\x05\x06") => Format::Zip,
            _ if at(0, b"7z\xbc\xaf\x27\x1c") => Format::SevenZ,
            _ if at(0, b"Rar!\x1a\x07") => Format::Rar,
            _ if at(0, b"xar!") => Format::Xar,
            _ if at(0, b"MSCF") => Format::Cab,
            _ if at(0, b"!<arch>\n") => Format::Ar,
            _ if at(0, b"070701") || at(0, b"070702") => Format::Cpio,
            _ if at(257, b"ustar") => Format::Tar(None),
            _ if at(0, b"\x1f\x8b") => Format::Packed(Pack::Gz),
            _ if at(0, b"BZh") => Format::Packed(Pack::Bz2),
            _ if at(0, b"\xfd7zXZ\0") => Format::Packed(Pack::Xz),
            _ if at(0, b"\x28\xb5\x2f\xfd") => Format::Packed(Pack::Zst),
            _ if at(0, b"\x04\x22\x4d\x18") => Format::Packed(Pack::Lz4),
            _ if at(0, b"LZIP") => Format::Packed(Pack::Lzip),
            // `-lh5-` and its like, after two bytes of length.
            _ if at(2, b"-lh") && at(6, b"-") => Format::Lzh,
            _ => return None,
        })
    }

    /// What the file at `path` is: by its name, else by how it starts.
    /// A packed file that holds a tape archive is one, whatever its name.
    pub fn of_file(path: &Path) -> Option<Format> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        let mut head = Vec::new();
        let start = |n: u64, head: &mut Vec<u8>| {
            let file = fs::File::open(path).ok()?;
            file.take(n).read_to_end(head).ok()
        };
        let format = match Format::of_name(&name) {
            Some(format) => format,
            None => {
                start(512, &mut head)?;
                match Format::of_start(&head) {
                    Some(format) => format,
                    // The mark of a disc image is far from its start.
                    None => return iso_mark(path).then_some(Format::Iso),
                }
            }
        };
        match format {
            Format::Packed(pack) => {
                let file = fs::File::open(path).ok()?;
                let mut inner = Vec::new();
                let read = read::unpacked(file, pack)
                    .ok()
                    .and_then(|from| from.take(512).read_to_end(&mut inner).ok());
                let tar = read.is_some() && inner.get(257..262) == Some(b"ustar");
                Some(match tar {
                    true => Format::Tar(Some(pack)),
                    false => Format::Packed(pack),
                })
            }
            format => Some(format),
        }
    }

    /// Whether what is in an archive of this kind is listed at its start
    /// or end, so that a long one is listed as fast as a short one. The
    /// others are read from start to end to see what they hold.
    pub fn lists_fast(self) -> bool {
        use Format::*;
        matches!(self, Zip | SevenZ | Rar | Xar | Iso | Cab)
    }

    /// Whether ffss can make and change an archive of this kind.
    pub fn writable(self) -> bool {
        match self {
            Format::Zip | Format::SevenZ => true,
            Format::Tar(pack) => tar::packs(pack),
            _ => false,
        }
    }
}

/// The endings of the kinds of archive ffss can make, the usual one
/// first.
pub const MAKES: [&str; 7] = [
    ".zip", ".7z", ".tar", ".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2",
];

/// Makes an archive with nothing in it at `file`, of the kind its name
/// says.
pub fn create(file: &Path) -> Result<(), String> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    match Format::of_name(&name.unwrap_or_default()) {
        Some(Format::Zip) => zip::create(file),
        Some(Format::SevenZ) => seven::create(file),
        Some(Format::Tar(pack)) if tar::packs(pack) => tar::create(file, pack),
        _ => Err(format!(
            "ffss cannot make that kind of archive. End its name with one of {}",
            MAKES.join(", ")
        )),
    }
}

/// Forgets the password of the archive at `at`, and what was listed of
/// it: it is locked again.
pub fn forget(at: &Path) {
    lock::forget(at);
    if let Ok(mut listed) = LISTED.lock() {
        listed.retain(|l| l.0 != at);
    }
}

fn iso_mark(path: &Path) -> bool {
    use std::io::{Seek as _, SeekFrom};
    let mut mark = [0u8; 5];
    let read = fs::File::open(path).and_then(|mut file| {
        file.seek(SeekFrom::Start(32769))?;
        file.read_exact(&mut mark)
    });
    read.is_ok() && &mark == b"CD001"
}

/// One thing in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    /// Where it is in the archive: the names on the way, joined by `/`.
    pub path: String,
    pub kind: Kind,
    pub link: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    /// The Unix permissions it was packed with (`0o755`), when the
    /// archive says.
    pub mode: Option<u32>,
}

/// Everything in an archive, by folder.
#[derive(Debug, Default)]
pub(crate) struct Index {
    items: Vec<Item>,
    by_path: HashMap<String, usize>,
    /// What is in each folder, the archive itself being `""`.
    inside: HashMap<String, Vec<usize>>,
}

/// The folder a path in an archive is in: `""` at the top.
pub(crate) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The last name of a path in an archive.
pub(crate) fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// `name` in the folder `folder` of an archive.
pub(crate) fn join(folder: &str, name: &str) -> String {
    match folder.is_empty() {
        true => name.to_owned(),
        false => format!("{folder}/{name}"),
    }
}

/// Whether `path` is `root` or something below it.
pub(crate) fn below(path: &str, root: &str) -> bool {
    path == root
        || (path.len() > root.len()
            && path.starts_with(root)
            && path.as_bytes()[root.len()] == b'/')
}

impl Index {
    fn of(listed: Vec<Item>) -> Index {
        let mut index = Index::default();
        index.inside.insert(String::new(), Vec::new());
        for item in listed {
            // An archive need not list the folders its files are in.
            let mut folder = folder_of(&item.path);
            let mut missing = Vec::new();
            while !folder.is_empty() && !index.by_path.contains_key(folder) {
                missing.push(folder.to_owned());
                folder = folder_of(folder);
            }
            for path in missing.into_iter().rev() {
                index.put(Item {
                    path,
                    kind: Kind::Folder,
                    link: false,
                    size: None,
                    modified: None,
                    mode: None,
                });
            }
            index.put(item);
        }
        index
    }

    fn put(&mut self, item: Item) {
        match self.by_path.get(&item.path) {
            // Listed twice: the later one is what unpacking leaves. A
            // folder that has things in it stays a folder.
            Some(at) => {
                let there = &mut self.items[*at];
                if !(there.kind == Kind::Folder && item.kind != Kind::Folder) {
                    *there = item;
                }
            }
            None => {
                let at = self.items.len();
                self.by_path.insert(item.path.clone(), at);
                (self.inside.entry(folder_of(&item.path).to_owned()))
                    .or_default()
                    .push(at);
                if item.kind == Kind::Folder {
                    self.inside.entry(item.path.clone()).or_default();
                }
                self.items.push(item);
            }
        }
    }

    pub(crate) fn get(&self, path: &str) -> Option<&Item> {
        self.by_path.get(path).map(|at| &self.items[*at])
    }

    /// Whether `path` is a folder in it. The archive itself, `""`, is.
    pub(crate) fn is_folder(&self, path: &str) -> bool {
        path.is_empty() || self.get(path).is_some_and(|i| i.kind == Kind::Folder)
    }

    /// What is in the folder `path`, if it is one.
    fn folder(&self, path: &str) -> Option<impl Iterator<Item = &Item>> {
        let inside = self.inside.get(path)?;
        Some(inside.iter().map(|at| &self.items[*at]))
    }

    /// `path` and everything below it.
    pub(crate) fn under<'a>(&'a self, path: &'a str) -> impl Iterator<Item = &'a Item> {
        self.items.iter().filter(move |i| below(&i.path, path))
    }
}

/// When a file was changed and how long it is: an archive that still has
/// both is taken to hold what it held.
type Stamp = (Option<SystemTime>, u64);

fn stamp(file: &Path) -> io::Result<Stamp> {
    let meta = fs::metadata(file)?;
    Ok((meta.modified().ok(), meta.len()))
}

/// What is said of an archive that a library could not cope with.
const DAMAGED: &str = "it is damaged, or packed in a way ffss does not know";

/// The archives that a job changes now, by their files on the disk.
static HELD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Told whenever a job lets go of archives.
static LET_GO: Condvar = Condvar::new();

/// Archives that only one job changes: a change writes an archive anew
/// from what it held when the change began, so that of two at once, the
/// later one would lose what the first put in.
struct Hold(Vec<PathBuf>);

impl Hold {
    /// Waits until no other job changes any of the archives that `paths`
    /// lead into, or are. `None` when it was asked to stop meanwhile.
    fn of<'a>(paths: impl Iterator<Item = &'a Path>, progress: &Progress) -> Option<Hold> {
        let mut files: Vec<PathBuf> = paths
            .filter_map(|path| match fs::metadata(path) {
                Ok(meta) => meta.is_file().then_some(path),
                Err(_) => outermost(path).map(|(file, _)| file),
            })
            .map(|file| fs::canonicalize(file).unwrap_or_else(|_| file.to_owned()))
            .collect();
        files.sort();
        files.dedup();
        // All of them at once, so that two jobs never wait for each other.
        while !files.is_empty() {
            let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
            if !files.iter().any(|file| held.contains(file)) {
                held.extend(files.iter().cloned());
                break;
            }
            drop(LET_GO.wait_timeout(held, Duration::from_millis(200)));
            if progress.stopped() {
                return None;
            }
        }
        Some(Hold(files))
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|file| !self.0.contains(file));
        LET_GO.notify_all();
    }
}

/// How many archives are kept listed.
const KEPT: usize = 12;

/// What one archive holds, once it was read. Whoever reads it holds
/// this, so that two panes that show the same archive read it once,
/// and the others can be listed meanwhile.
type Kept = Arc<Mutex<Option<(Stamp, Arc<Index>)>>>;

/// The archives that were listed, the last one used at the end.
static LISTED: Mutex<Vec<(PathBuf, Kept)>> = Mutex::new(Vec::new());

/// The archives unpacked out of other archives: by the file of the outer
/// one, its stamp, and the path in it.
static UNPACKED: Mutex<Vec<(Inner, PathBuf)>> = Mutex::new(Vec::new());

/// An archive in an archive: the file of the outer one, its stamp, and
/// the path in it.
type Inner = (PathBuf, Stamp, String);

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

/// The folder for what this run unpacks to work with, once there is one.
static TEMP: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder for what ffss unpacks to work with: its own, by the number
/// of the running program, so that two of them stay apart. It is made
/// new, under a name that cannot be told before, so that nobody else on
/// this machine can have made it to look in.
fn temp_root() -> io::Result<PathBuf> {
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut temp = TEMP.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = &*temp
        && dir.is_dir()
    {
        return Ok(dir.clone());
    }
    let all = std::env::temp_dir();
    let _ = fs::create_dir_all(&all);
    loop {
        let chance = std::hash::RandomState::new().build_hasher().finish();
        let dir = all.join(format!("ffss-{}-{chance:016x}", std::process::id()));
        match private().create(&dir) {
            Ok(()) => {
                *temp = Some(dir.clone());
                return Ok(dir);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// Makes folders that only this user can read.
fn private() -> fs::DirBuilder {
    #[allow(unused_mut)]
    let mut make = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        make.mode(0o700);
    }
    make
}

/// A new empty folder for temporary files, that only this user can read.
pub(crate) fn temp_dir() -> Result<PathBuf, String> {
    let made = temp_root().and_then(|root| {
        let dir = root.join(NEXT_TEMP.fetch_add(1, Relaxed).to_string());
        private().create(&dir).map(|()| dir)
    });
    made.map_err(|e| format!("Could not make a folder for temporary files: {e}"))
}

/// Takes away everything ffss unpacked to work with. For when it closes.
pub fn clean_up() {
    let temp = TEMP.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(temp) = temp {
        let _ = fs::remove_dir_all(temp);
    }
    if let Ok(mut unpacked) = UNPACKED.lock() {
        unpacked.clear();
    }
}

/// An archive that can be read.
#[derive(Debug, Clone)]
pub struct Archive {
    /// The file it is read from: itself, or the copy of one that is
    /// inside another archive.
    pub(crate) file: PathBuf,
    pub format: Format,
    /// The path that leads to it.
    pub at: PathBuf,
    /// The archive it is in, and where in that.
    pub(crate) parent: Option<Box<(Archive, String)>>,
}

impl Archive {
    pub fn name(&self) -> String {
        (self.at.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.at.display().to_string())
    }

    /// The file on the disk that it all is in.
    pub fn outermost(&self) -> &Path {
        match &self.parent {
            Some(parent) => parent.0.outermost(),
            None => &self.file,
        }
    }

    /// Why it cannot be changed, if it cannot: its own kind, or the kind
    /// of an archive it is in.
    pub fn read_only(&self) -> Option<String> {
        if !self.format.writable() {
            return Some(format!(
                "{} can only be read: ffss changes ZIP, 7z and TAR archives only. Copy the files out of it to change them",
                self.name()
            ));
        }
        let outer = &self.parent.as_ref()?.0;
        outer.read_only().map(|_| {
            format!(
                "{} is inside {}, which can only be read. Copy it out to change it",
                self.name(),
                outer.name()
            )
        })
    }

    /// Everything in it.
    pub(crate) fn index(&self) -> Result<Arc<Index>, String> {
        let failed = |e: &dyn std::fmt::Display| format!("Could not read {}: {e}", self.name());
        let stamp = stamp(&self.file).map_err(|e| failed(&e))?;
        let kept = {
            let mut listed = LISTED.lock().unwrap_or_else(|e| e.into_inner());
            let kept = match listed.iter().position(|l| l.0 == self.file) {
                Some(at) => listed.remove(at).1,
                None => Kept::default(),
            };
            listed.push((self.file.clone(), kept.clone()));
            if listed.len() > KEPT {
                listed.remove(0);
            }
            kept
        };
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((of, index)) = &*kept
            && *of == stamp
        {
            return Ok(index.clone());
        }
        let items = self.items().map_err(|e| failed(&e))?;
        let index = Arc::new(Index::of(items));
        *kept = Some((stamp, index.clone()));
        Ok(index)
    }

    /// Everything in it, read anew, with the password that is known for
    /// it.
    fn items(&self) -> Result<Vec<Item>, String> {
        let lock = Lock::of(&self.at);
        let items =
            crate::guard::caught_or(DAMAGED, || read::items(&self.file, self.format, &lock));
        lock.settle(&self.at);
        items
    }

    /// Hands the files of it that `sink` wants to it, with the password
    /// that is known for it.
    fn each(&self, sink: &mut dyn read::Sink) -> Result<(), String> {
        let lock = Lock::of(&self.at);
        let read =
            crate::guard::caught_or(DAMAGED, || read::each(&self.file, self.format, sink, &lock));
        lock.settle(&self.at);
        read
    }

    /// The archive that is the file `inner` of this one.
    fn nested(&self, inner: &str) -> Result<Archive, String> {
        let at = self.at.join(inner);
        let not_one = || {
            format!(
                "{} is not an archive ffss can read",
                name_of(inner).to_owned()
            )
        };
        let key = (
            self.file.clone(),
            stamp(&self.file).map_err(|e| e.to_string())?,
            inner.to_owned(),
        );
        // Not held while the archive is unpacked, which can take long:
        // others look into it meanwhile.
        let unpacked = || UNPACKED.lock().unwrap_or_else(|e| e.into_inner());
        let kept = || {
            let kept = unpacked().iter().find(|u| u.0 == key).map(|u| u.1.clone());
            kept.filter(|file| file.is_file())
        };
        let file = match kept() {
            Some(file) => file,
            None => {
                let file = temp_dir()?.join(name_of(inner));
                let mut sink = ToFile::new(inner, &file);
                (self.each(&mut sink))
                    .map_err(|e| format!("Could not read {}: {e}", self.name()))?;
                if !sink.found {
                    return Err(format!(
                        "{} is not there any more. Go up, or choose another folder.",
                        at.display()
                    ));
                }
                // Another thread may have unpacked it meanwhile: there is
                // one copy, so that a change to it is seen by all.
                match kept() {
                    Some(first) => {
                        let _ = file.parent().map(fs::remove_dir_all);
                        first
                    }
                    None => {
                        let mut unpacked = unpacked();
                        unpacked.retain(|u| u.0.0 != key.0 || u.0.2 != key.2);
                        unpacked.push((key, file.clone()));
                        file
                    }
                }
            }
        };
        let format = Format::of_file(&file).ok_or_else(not_one)?;
        Ok(Archive {
            file,
            format,
            at,
            parent: Some(Box::new((self.clone(), inner.to_owned()))),
        })
    }

    /// Notes that the copy this archive is read from is what its outer
    /// archive holds now, after it was put back there.
    pub(crate) fn note_put_back(&self) {
        let Some(parent) = &self.parent else { return };
        let (Ok(stamp), Ok(mut unpacked)) = (stamp(&parent.0.file), UNPACKED.lock()) else {
            return;
        };
        unpacked.retain(|u| u.1 != self.file);
        let key = (parent.0.file.clone(), stamp, parent.1.clone());
        unpacked.push((key, self.file.clone()));
    }
}

/// Writes the one file `want` of an archive to the disk, and takes it
/// away again when it is not whole. It takes at most three quarters of
/// the room that is free there: a small archive can hold a file that
/// fills any disk.
struct ToFile<'a> {
    /// How many bytes it may still take.
    room: u64,
    want: &'a str,
    to: PathBuf,
    out: Option<fs::File>,
    found: bool,
}

impl<'a> ToFile<'a> {
    fn new(want: &'a str, to: &Path) -> Self {
        let free = (to.parent())
            .and_then(crate::disks::space)
            .map_or(u64::MAX, |space| space.free);
        ToFile {
            room: free / 4 * 3,
            want,
            to: to.to_owned(),
            out: None,
            found: false,
        }
    }
}

impl Drop for ToFile<'_> {
    fn drop(&mut self) {
        if let Some(out) = self.out.take() {
            drop(out);
            let _ = fs::remove_file(&self.to);
        }
    }
}

impl read::Sink for ToFile<'_> {
    fn begin(&mut self, path: &str) -> io::Result<bool> {
        if path != self.want {
            return Ok(false);
        }
        self.out = Some(fs::File::create(&self.to)?);
        Ok(true)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write as _;
        let Some(out) = &mut self.out else {
            return Ok(());
        };
        match self.room.checked_sub(bytes.len() as u64) {
            Some(room) => self.room = room,
            None => {
                return Err(io::Error::other(format!(
                    "{} would take most of the room that is free for temporary files. Copy \
                     it to a disk with more room first",
                    name_of(self.want)
                )));
            }
        }
        out.write_all(bytes)
    }

    fn end(&mut self) -> io::Result<()> {
        self.out = None;
        self.found = true;
        Ok(())
    }

    fn done(&self) -> bool {
        self.found
    }
}

/// The archive that `path` leads into, and where in it `path` is. `None`
/// for a path that is on the disk, or nowhere. A path that names an
/// archive itself is on the disk, as the file it is: see [`open`].
pub fn inside(path: &Path) -> Result<Option<(Archive, String)>, String> {
    let Some((file, format)) = outermost(path) else {
        return Ok(None);
    };
    let mut archive = Archive {
        file: file.to_owned(),
        format,
        at: file.to_owned(),
        parent: None,
    };
    let Ok(rest) = path.strip_prefix(file) else {
        return Ok(None);
    };
    let names: Vec<String> = (rest.components())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let mut inner = String::new();
    for (i, name) in names.iter().enumerate() {
        inner = join(&inner, name);
        // A file on the way with more names after it is an archive
        // inside this one.
        let last = i + 1 == names.len();
        if !last && (archive.index()?.get(&inner)).is_some_and(|item| item.kind == Kind::File) {
            archive = archive.nested(&inner)?;
            inner.clear();
        }
    }
    Ok(Some((archive, inner)))
}

/// The archive at `path`, to look into: a file on the disk, or a file in
/// another archive. `None` when `path` is not an archive ffss can read.
pub fn open(path: &Path) -> Result<Option<Archive>, String> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Format::of_file(path).map(|format| Archive {
            file: path.to_owned(),
            format,
            at: path.to_owned(),
            parent: None,
        })),
        Ok(_) => Ok(None),
        Err(_) => match inside(path)? {
            Some((archive, inner)) => match archive.index()?.get(&inner) {
                Some(item) if item.kind == Kind::File && !item.link => {
                    archive.nested(&inner).map(Some)
                }
                _ => Ok(None),
            },
            None => Ok(None),
        },
    }
}

/// The archive and the folder in it that the path `dir` shows: an
/// archive itself, or a folder inside one. `None` for a path on the disk.
pub(crate) fn folder(dir: &Path) -> Result<Option<(Archive, String)>, String> {
    if fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Ok(None);
    }
    if let Some(archive) = open(dir)? {
        return Ok(Some((archive, String::new())));
    }
    inside(dir)
}

/// Whether there is something at `path`, on the disk or in an archive.
pub fn exists(path: &Path) -> bool {
    if fs::symlink_metadata(path).is_ok() {
        return true;
    }
    match inside(path) {
        Ok(Some((archive, inner))) => archive.index().is_ok_and(|i| i.get(&inner).is_some()),
        _ => false,
    }
}

/// Whether `path` is a folder in an archive.
pub fn is_folder(path: &Path) -> bool {
    match inside(path) {
        Ok(Some((archive, inner))) => archive.index().is_ok_and(|i| i.is_folder(&inner)),
        _ => false,
    }
}

/// Why the archive that `path` is in cannot be changed, if `path` is in
/// one that cannot.
pub fn read_only(path: &Path) -> Option<String> {
    inside(path).ok()??.0.read_only()
}

/// Whether `path` is in an archive that is opened as a folder. The
/// archive itself is not read for that.
pub fn is_inside(path: &Path) -> bool {
    outermost(path).is_some()
}

/// The archive on the disk that `path` leads into, and its kind. `None`
/// for a path that is on the disk, or nowhere.
fn outermost(path: &Path) -> Option<(&Path, Format)> {
    // What is on the disk is not in an archive.
    if fs::symlink_metadata(path).is_ok() {
        return None;
    }
    // The nearest thing on the way that is on the disk: an archive, if
    // the path leads into one.
    let file = (path.ancestors().skip(1)).find(|a| fs::symlink_metadata(a).is_ok())?;
    if !fs::metadata(file).is_ok_and(|m| m.is_file()) {
        return None;
    }
    Format::of_file(file).map(|format| (file, format))
}

/// About the archive a folder is in, for whoever shows the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Within {
    /// The file on the disk that it all is in: when that changes, the
    /// folder may have.
    pub file: PathBuf,
    /// Why nothing in the folder can be changed, if nothing can.
    pub read_only: Option<String>,
}

/// The folder `dir` of an archive, as a folder on the disk is listed.
/// `None` when `dir` does not lead into an archive.
pub fn list(dir: &Path) -> Result<Option<Listing>, String> {
    let Some((archive, inner)) = folder(dir)? else {
        return Ok(None);
    };
    let index = archive.index()?;
    let Some(inside) = index.folder(&inner) else {
        return Err(match index.get(&inner) {
            Some(_) => format!("{} is a file, not a folder.", dir.display()),
            None => format!(
                "{} is not there any more. Go up, or choose another folder.",
                dir.display()
            ),
        });
    };
    // A name that is a path on this system, as `C:\x` is on Windows, would
    // make the path of its entry lead out of the archive.
    let (inside, odd): (Vec<_>, Vec<_>) =
        inside.partition(|item| crate::ops::is_one_name(name_of(&item.path)));
    let entries = (inside.into_iter())
        .map(|item| {
            let name = name_of(&item.path).to_owned();
            Entry {
                hidden: name.starts_with('.'),
                file_name: name.clone().into(),
                name,
                kind: item.kind,
                link: item.link,
                size: item.size,
                modified: item.modified,
                // Hard links inside an archive are not files on a disk to
                // go to.
                names: 1,
                complete: true,
                program: false,
            }
        })
        .collect();
    Ok(Some(Listing {
        dir: dir.to_owned(),
        entries,
        unreadable: odd.len(),
        complete: true,
        archive: Some(Within {
            file: archive.outermost().to_owned(),
            read_only: archive.read_only(),
        }),
    }))
}

/// Keeps the start of one file of an archive.
struct Head<'a> {
    want: &'a str,
    most: usize,
    head: Vec<u8>,
    found: bool,
    over: bool,
}

/// Said by a [`read::Sink`] that has what it wants in the middle of a
/// file, to end the walk there.
const ENOUGH: &str = "enough was read";

impl read::Sink for Head<'_> {
    fn begin(&mut self, path: &str) -> io::Result<bool> {
        self.found = path == self.want;
        Ok(self.found)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let room = self.most - self.head.len();
        self.head.extend_from_slice(&bytes[..bytes.len().min(room)]);
        match self.head.len() == self.most {
            true => {
                self.over = true;
                Err(io::Error::other(ENOUGH))
            }
            false => Ok(()),
        }
    }

    fn end(&mut self) -> io::Result<()> {
        self.over = true;
        Ok(())
    }

    fn done(&self) -> bool {
        self.over
    }
}

/// The first `most` bytes of the file at `path`, if it is in an archive.
pub fn head(path: &Path, most: usize) -> Result<Option<Vec<u8>>, String> {
    let Some((archive, inner)) = inside(path)? else {
        return Ok(None);
    };
    let failed = |e: String| format!("Could not read {}: {e}", path.display());
    let mut sink = Head {
        want: &inner,
        most,
        head: Vec::new(),
        found: false,
        over: false,
    };
    let read = archive.each(&mut sink);
    match (read, sink.over) {
        (_, true) => Ok(Some(sink.head)),
        (Err(e), false) => Err(failed(e)),
        (Ok(()), false) => Err(failed("it is not there any more".into())),
    }
}

/// Unpacks the file at `path` of an archive into a folder for temporary
/// files, to be opened by another program, and says where it is.
pub fn fetch(path: &Path) -> Result<PathBuf, String> {
    let gone = || format!("{} is not in an archive", path.display());
    let (archive, inner) = inside(path)?.ok_or_else(gone)?;
    let to = temp_dir()?.join(name_of(&inner));
    let mut sink = ToFile::new(&inner, &to);
    (archive.each(&mut sink)).map_err(|e| format!("Could not unpack {}: {e}", name_of(&inner)))?;
    match sink.found {
        true => Ok(to),
        false => Err(format!("{} is not there any more", path.display())),
    }
}

/// One thing to unpack: `inner` of the archive, a file or a folder with
/// all that is in it, to arrive as `to` on the disk.
pub(crate) struct Unpack {
    pub inner: String,
    pub to: PathBuf,
}

/// Writes the wanted files of an archive to the disk.
struct ToDisk<'a> {
    /// Where each wanted file goes.
    files: HashMap<String, PathBuf>,
    modified: HashMap<String, SystemTime>,
    /// The Unix permissions of the files whose archive says them.
    #[cfg_attr(not(unix), allow(dead_code))]
    modes: HashMap<String, u32>,
    left: usize,
    /// The file that is written, its hidden name, its path in the
    /// archive, and whether it takes the place of another.
    out: Option<(fs::File, PathBuf, String, bool)>,
    progress: &'a Progress,
    stopped: bool,
    /// Writing to the disk failed, which the next file would too.
    broken: bool,
    /// The files that could not be read out of the archive, and why.
    unread: Vec<String>,
}

impl ToDisk<'_> {
    /// Takes away the file that was being written, which is not whole.
    fn give_up(&mut self) {
        if let Some((out, part, ..)) = self.out.take() {
            drop(out);
            let _ = fs::remove_file(part);
        }
    }
}

impl read::Sink for ToDisk<'_> {
    fn begin(&mut self, path: &str) -> io::Result<bool> {
        if self.progress.stopped() {
            self.stopped = true;
            return Err(io::Error::other(ENOUGH));
        }
        let Some(to) = self.files.get(path) else {
            return Ok(false);
        };
        self.progress.set_now(to);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        // Written beside under a hidden name, and put in place once whole,
        // so that a file it replaces is kept when the unpacking fails.
        let part = crate::ops::part_name(to);
        let mut open = fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        if let Some(mode) = self.modes.get(path) {
            use std::os::unix::fs::OpenOptionsExt as _;
            // As `tar` does for whoever is not the administrator: the
            // user's umask takes its part, and setuid, setgid and the
            // sticky bit stay behind, which an archive from elsewhere
            // should not give.
            open.mode(mode & 0o777);
        }
        let file = open.open(&part)?;
        let replaces = fs::symlink_metadata(to).is_ok();
        self.out = Some((file, part, path.to_owned(), replaces));
        Ok(true)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write as _;
        if self.progress.stopped() {
            self.stopped = true;
            self.give_up();
            return Err(io::Error::other(ENOUGH));
        }
        if let Some((out, ..)) = &mut self.out
            && let Err(e) = out.write_all(bytes)
        {
            self.broken = true;
            self.give_up();
            return Err(e);
        }
        self.progress.bytes.fetch_add(bytes.len() as u64, Relaxed);
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        if let Some((out, part, path, replaces)) = self.out.take() {
            // The file is as old as the archive says it is.
            if let Some(modified) = self.modified.get(&path) {
                let _ = out.set_modified(*modified);
            }
            let whole = out.sync_all();
            drop(out);
            if let Some(to) = self.files.get(&path)
                && let Err(e) = whole.and_then(|()| match replaces {
                    true => fs::rename(&part, to),
                    // What came there meanwhile was not asked about.
                    false => crate::ops::rename_new(&part, to),
                })
            {
                let _ = fs::remove_file(&part);
                if e.kind() == io::ErrorKind::AlreadyExists {
                    self.failed(&path, &e.to_string());
                    return Ok(());
                }
                self.broken = true;
                return Err(e);
            }
            self.files.remove(&path);
            self.left = self.left.saturating_sub(1);
        }
        Ok(())
    }

    fn done(&self) -> bool {
        self.left == 0
    }

    fn failed(&mut self, path: &str, why: &str) -> bool {
        if self.stopped || self.broken {
            return false;
        }
        self.give_up();
        self.files.remove(path);
        self.left = self.left.saturating_sub(1);
        (self.unread).push(format!("Could not unpack {}: {why}", name_of(path)));
        true
    }
}

/// Unpacks `wanted` out of `archive`, going through the archive once.
/// What could not be unpacked is said in `errors`. False when it was
/// asked to stop.
pub(crate) fn unpack(
    archive: &Archive,
    wanted: &[Unpack],
    progress: &Progress,
    errors: &mut Vec<String>,
) -> Result<bool, String> {
    let index = archive.index()?;
    let mut files = HashMap::new();
    let mut modified = HashMap::new();
    let mut modes = HashMap::new();
    let mut bytes = 0;
    for want in wanted {
        for item in index.under(&want.inner) {
            let rest = &item.path[want.inner.len()..];
            let to = match rest.trim_start_matches('/') {
                "" => want.to.clone(),
                // Windows takes signs for a path that other systems let a
                // name have, and would leave the folder over them.
                rest if !rest.split('/').all(crate::ops::is_one_name) => {
                    errors.push(format!(
                        "{rest:?} cannot be the name of a file here, so it was left in the \
                         archive"
                    ));
                    continue;
                }
                rest => want.to.join(rest),
            };
            match (item.kind, item.link) {
                (_, true) => errors.push(format!(
                    "{} is a link, and links are left in the archive",
                    name_of(&item.path)
                )),
                (Kind::Folder, _) => {
                    // Also a folder with nothing in it arrives.
                    fs::create_dir_all(&to)
                        .map_err(|e| format!("Could not make the folder {}: {e}", to.display()))?;
                }
                (Kind::File, _) => {
                    bytes += item.size.unwrap_or(0);
                    if let Some(at) = item.modified {
                        modified.insert(item.path.clone(), at);
                    }
                    if let Some(mode) = item.mode {
                        modes.insert(item.path.clone(), mode);
                    }
                    files.insert(item.path.clone(), to);
                }
                (Kind::Other, _) => errors.push(format!(
                    "{} is not a file or a folder, so it was left in the archive",
                    name_of(&item.path)
                )),
            }
        }
    }
    progress.bytes_total.fetch_add(bytes, Relaxed);
    let mut sink = ToDisk {
        left: files.len(),
        files,
        modified,
        modes,
        out: None,
        progress,
        stopped: false,
        broken: false,
        unread: Vec::new(),
    };
    if sink.left == 0 {
        return Ok(true);
    }
    let read = archive.each(&mut sink);
    sink.give_up();
    if sink.stopped {
        return Ok(false);
    }
    errors.append(&mut sink.unread);
    read.map_err(|e| format!("Could not unpack {}: {e}", archive.name()))?;
    for (path, _) in sink.files {
        errors.push(format!(
            "{} could not be found in {}",
            name_of(&path),
            archive.name()
        ));
    }
    Ok(true)
}

/// Writes `archive` anew with `edit` carried out, as its kind is
/// written. False when it was asked to stop, with nothing changed.
fn write(archive: &Archive, edit: &Edit, progress: &Progress) -> Result<bool, String> {
    let lock = Lock::of(&archive.at);
    let file = &archive.file;
    let went = match archive.format {
        Format::Zip => zip::edit(file, edit, &lock, progress),
        Format::SevenZ => seven::edit(file, edit, &lock, progress),
        Format::Tar(pack) if tar::packs(pack) => tar::edit(file, pack, edit, progress),
        _ => Err("it can only be read".to_owned()),
    };
    lock.settle(&archive.at);
    // What was listed is of the old archive. The new one can be as long
    // and, written within the same tick of the clock, as old.
    if let (Ok(true), Ok(mut listed)) = (&went, LISTED.lock()) {
        listed.retain(|l| l.0 != archive.file);
    }
    if let (Ok(true), Ok(mut unpacked)) = (&went, UNPACKED.lock()) {
        unpacked.retain(|u| u.0.0 != archive.file);
    }
    went
}

/// Changes an archive, and puts it back into the archive it is in, if it
/// is in one. False when it was asked to stop, with nothing changed.
pub(crate) fn change(archive: &Archive, edit: &Edit, progress: &Progress) -> Result<bool, String> {
    if let Some(why) = archive.read_only() {
        return Err(why);
    }
    if !write(archive, edit, progress)
        .map_err(|e| format!("Could not change {}: {e}", archive.name()))?
    {
        return Ok(false);
    }
    // From here on it is not stopped: the inner archive has changed, and
    // the outer one has to hold it as it is now.
    let mut inner = archive;
    while let Some(parent) = &inner.parent {
        let (outer, path) = (&parent.0, &parent.1);
        let put_back = Edit {
            add: vec![(inner.file.clone(), path.clone())],
            ..Default::default()
        };
        write(outer, &put_back, &Progress::default()).map_err(|e| {
            format!(
                "Could not put {} back into {}: {e}",
                inner.name(),
                outer.name()
            )
        })?;
        inner.note_put_back();
        inner = outer;
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
