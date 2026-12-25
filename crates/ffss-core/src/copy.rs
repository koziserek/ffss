//! Copying the bytes of files and whole folders, as fast as the system
//! lets a file be copied.
//!
//! A file is copied under a hidden name beside where it goes, and gets
//! its name by a rename once it is whole ([`crate::ops::part_name`]), so
//! a copy that fails or is stopped leaves a file that was there as it
//! was. How the bytes get there is the system's fastest way first:
//!
//! - Linux: one request that makes the copy share the blocks of the file
//!   (btrfs, XFS, bcachefs), else the kernel copies piece by piece
//!   (`copy_file_range`), so that no byte passes through ffss.
//! - macOS: a clone on APFS (`clonefile`), which is there at once.
//! - Windows: the system's own copy (`CopyFileExW`), which clones blocks
//!   on ReFS and lets a file server copy on its own side.
//! - Anywhere, when that is refused: read and written through a buffer.
//!
//! A copy is not made to reach the disk file by file: that would cost
//! more than the copy itself for small files. It is made to reach it
//! where a file is lost otherwise: before a file takes the place of
//! another, and before what was copied is taken away where it came from
//! (`flush_each`, and [`flush_disk`] where the system can do that in
//! one request).
//!
//! The files of a folder are copied by a few workers at once, which is
//! what makes many small files fast on an SSD or a network disk. A disk
//! that turns gets one, since several would only make its head travel.
//!
//! A copy keeps more of a file than its bytes, its age and who may use
//! it:
//!
//! - What else is noted on it (its extended attributes, among them the
//!   list of who may use it) is noted on the copy, on Linux and macOS.
//!   The system's copy of Windows takes a file's other streams along.
//! - A file with holes, as the picture of a disk has, is copied with
//!   its holes on Linux and macOS: only what was written is read.
//! - Two names of one file (hard links) are two names of one file among
//!   the copies too, on Linux and macOS, when both are part of one job.
//!
//! None of these stops a copy to a disk that cannot keep them: the
//! bytes arrive, and the rest is left.
//!
//! A copy can be read again before it gets its name ([`Copier::new`]):
//! it is made to reach the disk, read from there and held against the
//! file. A copy that differs is taken away and said.
//!
//! A rename puts a new file under the name. Where the file there has
//! other names (hard links), those stay names of the old file. A copy
//! can be told to write into such a file instead ([`Ask::into`],
//! [`write_into`]): the whole copy is made beside it as ever, and its
//! bytes are then written into the file, which stays the file it is.
//! That is not done at once as a rename is, and the old bytes are not
//! kept. A link there is replaced as the link it is, never written
//! through.
//!
//! A copy can be told to keep each file it replaces ([`Copier::keeping`]):
//! the file gets a second name among the kept files before the copy
//! takes its name over, so there is still no moment without it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::kept::Keeper;
use crate::noted::{Noted, Stamp};
use crate::only::Only;
use crate::ops::{Progress, name_of, newer, part_numbered, rename_new};

/// How much of a file is copied at first before the job says how far it
/// is and looks whether it was asked to stop.
const PIECE: u64 = 8 << 20;
/// A piece grows while pieces are quick: on a network disk each is a
/// question to the server.
const LARGEST_PIECE: u64 = 256 << 20;
/// A piece that takes less than this was too small.
const QUICK: Duration = Duration::from_millis(100);
/// A piece that takes more than this is too large to be stopped soon.
const SLOW: Duration = Duration::from_millis(1000);

/// How many files of a folder are copied at once, at most.
const WORKERS: usize = 4;
/// How many files may wait for a worker: the folders are read ahead of
/// the copying by no more.
const WAITING: usize = 1024;

/// Whether this system can make all that was written to a disk reach it
/// in one request: see [`flush_disk`].
pub(crate) const FLUSHES_DISK: bool = cfg!(target_os = "linux");

/// The copies of one job, and what they and their workers share.
pub(crate) struct Copier<'a> {
    pub(crate) progress: &'a Progress,
    /// Whether each copy is read again and held against its file.
    verify: bool,
    /// Set once the system said that it cannot clone here, so that it is
    /// not asked again for every file.
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    no_clone: AtomicBool,
    /// Set once the disk copied to said that it keeps no extended
    /// attributes, so that it is not asked again for every file.
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    no_attributes: AtomicBool,
    /// Where the first name of each file with several names was copied
    /// to: its other names become names of that copy.
    #[cfg_attr(not(unix), allow(dead_code))]
    names: Mutex<HashMap<(u64, u64), PathBuf>>,
    /// The files that were not copied, since the file there is not
    /// older.
    left: Mutex<Vec<PathBuf>>,
    /// Keeps each file that a copy replaces, and notes what is made,
    /// when the job can be undone that way.
    keeper: Option<&'a Keeper>,
    /// The name filter: only the files it takes are copied, and the
    /// folders that hold one.
    pub(crate) only: Option<&'a Only>,
    /// What was copied, for a move that takes only that away.
    noted: Option<Mutex<Noted>>,
    /// Whether the disk copied to takes `A.txt` and `a.txt` for one
    /// name. Asked of the disk, but said by a test.
    folds_case: Option<bool>,
}

/// How one file or folder of a job is copied.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ask {
    /// Whether each file is made to reach the disk before it gets its
    /// name.
    pub flush_each: bool,
    /// Whether a file only takes the place of one that is older.
    pub only_newer: bool,
    /// Whether a file that has other names is written into, so that
    /// its other names have the new bytes too: see [`write_into`].
    pub into: bool,
}

impl<'a> Copier<'a> {
    /// With `verify`, each copy is read again from the disk and held
    /// against the file it was made from, before it gets its name.
    pub(crate) fn new(progress: &'a Progress, verify: bool) -> Copier<'a> {
        Copier {
            progress,
            verify,
            no_clone: AtomicBool::new(false),
            no_attributes: AtomicBool::new(false),
            names: Mutex::new(HashMap::new()),
            left: Mutex::new(Vec::new()),
            keeper: None,
            only: None,
            noted: None,
            folds_case: None,
        }
    }

    /// As it is, but what is copied is noted: see [`Copier::take_noted`].
    pub(crate) fn noting(mut self) -> Copier<'a> {
        self.noted = Some(Mutex::default());
        self
    }

    /// What was copied since the last time this was asked, when it is
    /// noted.
    pub(crate) fn take_noted(&self) -> Noted {
        (self.noted.as_ref())
            .and_then(|noted| noted.lock().ok())
            .map(|mut noted| std::mem::take(&mut *noted))
            .unwrap_or_default()
    }

    /// Notes that `source` was copied as `meta` says it was.
    fn note(&self, source: &Path, meta: &fs::Metadata) {
        if let Some(Ok(mut noted)) = self.noted.as_ref().map(Mutex::lock) {
            noted.note(source, Stamp::of(meta));
        }
    }

    /// As it is, but only what `only` takes is copied.
    pub(crate) fn only(mut self, only: Option<&'a Only>) -> Copier<'a> {
        self.only = only;
        self
    }

    /// As it is, but each file that a copy replaces is kept by
    /// `keeper` first, which is also told what is made.
    pub(crate) fn keeping(mut self, keeper: &'a Keeper) -> Copier<'a> {
        self.keeper = Some(keeper).filter(|keeper| keeper.is_on());
        self
    }

    /// The files that were not copied since the last time this was
    /// asked, because the file there is not older.
    pub(crate) fn take_left(&self) -> Vec<PathBuf> {
        self.left
            .lock()
            .map(|mut l| std::mem::take(&mut *l))
            .unwrap_or_default()
    }

    /// Copies a file, a link, or a folder with all that is in it. A
    /// folder that is there already is filled; a file that is there is
    /// replaced, but only once its copy is whole. False when it was
    /// asked to stop.
    pub(crate) fn tree(&self, source: &Path, dest: &Path, ask: Ask) -> io::Result<bool> {
        tree(self, source, dest, ask)
    }
}

fn tree(copying: &Copier, source: &Path, dest: &Path, ask: Ask) -> io::Result<bool> {
    let progress = copying.progress;
    if progress.stopped() {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(source)?;
    if !meta.is_dir() || meta.is_symlink() {
        // Another name of a file that this job copied already.
        let went = match copying.first_name(&meta, dest) {
            Some(first) => copying.name(&first, source, dest, &meta, false, ask),
            None => copying.one(source, dest, &meta, false, ask),
        }?;
        if went {
            copying.note(source, &meta);
        }
        return Ok(went);
    }
    let workers = workers(dest);
    let halt = AtomicBool::new(false);
    let failed: Mutex<Option<io::Error>> = Mutex::new(None);
    let mut walk = Walk {
        copying,
        top: source,
        ask,
        halt: &halt,
        send: None,
        folders: Vec::new(),
        names: Vec::new(),
    };
    let walked = if workers < 2 {
        walk.folder(source, dest, meta, false)
    } else {
        let (send, waiting) = mpsc::sync_channel::<Task>(WAITING);
        let waiting = Mutex::new(waiting);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        // The lock is held only to take the next one.
                        let task = match waiting.lock() {
                            Ok(waiting) => waiting.recv(),
                            Err(_) => return,
                        };
                        let Ok(task) = task else { return };
                        // What still waits after a failure is let go.
                        if halt.load(Relaxed) || progress.stopped() {
                            continue;
                        }
                        progress.set_now(&task.from);
                        match copying.file(&task.from, &task.to, &task.meta, task.fresh, ask) {
                            Ok(true) => copying.note(&task.from, &task.meta),
                            Ok(false) => halt.store(true, Relaxed),
                            Err(e) => {
                                halt.store(true, Relaxed);
                                if let Ok(mut failed) = failed.lock() {
                                    failed.get_or_insert(inside(source, &task.from, e));
                                }
                            }
                        }
                    }
                });
            }
            walk.send = Some(send);
            let walked = walk.folder(source, dest, meta, false);
            // The workers end when nothing more can be sent.
            walk.send = None;
            walked
        })
    };
    // The other names of files, once the copies they are names of are
    // whole.
    let mut failed = failed.into_inner().ok().flatten();
    let mut whole = failed.is_none() && matches!(walked, Ok(true)) && !halt.load(Relaxed);
    for other in &walk.names {
        if !whole {
            break;
        }
        progress.set_now(&other.task.from);
        let Task {
            from,
            to,
            meta,
            fresh,
        } = &other.task;
        match copying.name(&other.first, from, to, meta, *fresh, ask) {
            Ok(went) => {
                whole = went;
                if went {
                    copying.note(from, meta);
                }
            }
            Err(e) => {
                failed = Some(inside(source, from, e));
                whole = false;
            }
        }
    }
    // Last, so that a folder that may not be written to could be filled,
    // and is as old as the one it was copied from.
    for (from, dir, meta) in &walk.folders {
        copying.attributes(from, dir);
        keep_folder_time(dir, meta);
        let _ = fs::set_permissions(dir, meta.permissions());
    }
    if let Some(e) = failed {
        return Err(e);
    }
    Ok(walked? && !progress.stopped())
}

/// `e`, which happened to `path` in the folder `top` that is copied,
/// said with where in it that is: one file of thousands failed, and the
/// user has to know which. The kind of the failure stays as it was.
fn inside(top: &Path, path: &Path, e: io::Error) -> io::Error {
    match path.strip_prefix(top) {
        Ok(at) if !at.as_os_str().is_empty() => {
            io::Error::new(e.kind(), format!("{}: {e}", at.display()))
        }
        _ => e,
    }
}

/// A file that waits for a worker.
struct Task {
    from: PathBuf,
    to: PathBuf,
    meta: fs::Metadata,
    fresh: bool,
}

/// Goes through a folder and all under it: makes the folders and the
/// links itself, and hands the files to the workers when there are any.
struct Walk<'a> {
    copying: &'a Copier<'a>,
    /// The folder the copy is of: a failure names where in it it was.
    top: &'a Path,
    ask: Ask,
    /// Set when a worker failed or was stopped: nothing more is started.
    halt: &'a AtomicBool,
    send: Option<mpsc::SyncSender<Task>>,
    /// The folders that were made or filled, each with the one it was
    /// copied from, those inside one before it.
    folders: Vec<(PathBuf, PathBuf, fs::Metadata)>,
    /// The other names of files that are copied under their first name:
    /// made when the workers are done, since the copy has to be whole.
    names: Vec<OtherName>,
}

/// Another name of a file whose copy is at `first`.
struct OtherName {
    first: PathBuf,
    task: Task,
}

impl Walk<'_> {
    /// False when it was asked to stop. `in_fresh` says that the folder
    /// `dest` is in was made by this copy too.
    fn folder(
        &mut self,
        source: &Path,
        dest: &Path,
        meta: fs::Metadata,
        in_fresh: bool,
    ) -> io::Result<bool> {
        let top = self.top;
        let failed = |e| inside(top, source, e);
        // In a folder that was not there, nothing is replaced.
        let fresh = match fs::create_dir(dest) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dest.is_dir() => false,
            Err(e) => return Err(failed(e)),
        };
        // A new folder is noted once, for all that goes into it.
        if let (Some(keeper), true, false) = (self.copying.keeper, fresh, in_fresh) {
            keeper.made(dest);
        }
        self.copying.note(source, &meta);
        // The names so far without their case: two of them can be one
        // name on the disk copied to.
        let mut names = HashSet::new();
        for entry in fs::read_dir(source).map_err(failed)? {
            if self.copying.progress.stopped() {
                return Ok(false);
            }
            if self.halt.load(Relaxed) {
                return Ok(true);
            }
            let entry = entry.map_err(failed)?;
            let (from, to) = (entry.path(), dest.join(entry.file_name()));
            // Asked of the folder that is open, and never follows a link.
            let meta = entry.metadata().map_err(|e| inside(top, &from, e))?;
            let folder = meta.is_dir() && !meta.is_symlink();
            if let Some(only) = self.copying.only
                && !only.takes(&from, folder)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !names.insert(name.to_lowercase()) && self.copying.folds_case(dest) {
                return Err(io::Error::other(format!(
                    "{name} and another name in {} differ only in capital letters, which \
                     the disk it goes to takes for one name. Give one of them another name \
                     first",
                    name_of(source)
                )));
            }
            if folder {
                if !self.folder(&from, &to, meta, fresh)? {
                    return Ok(false);
                }
                continue;
            }
            if let Some(first) = self.copying.first_name(&meta, &to) {
                let task = Task {
                    from,
                    to,
                    meta,
                    fresh,
                };
                self.names.push(OtherName { first, task });
                continue;
            }
            match &self.send {
                Some(send) if meta.is_file() => {
                    let task = Task {
                        from,
                        to,
                        meta,
                        fresh,
                    };
                    if send.send(task).is_err() {
                        return Ok(true);
                    }
                }
                _ => {
                    self.copying.progress.set_now(&from);
                    let went = self.copying.one(&from, &to, &meta, fresh, self.ask);
                    if !went.map_err(|e| inside(top, &from, e))? {
                        return Ok(false);
                    }
                    self.copying.note(&from, &meta);
                }
            }
        }
        self.folders
            .push((source.to_owned(), dest.to_owned(), meta));
        Ok(true)
    }
}

impl Copier<'_> {
    /// Whether the disk of the folder `dir`, which is being filled,
    /// takes two names that differ only in case for one.
    fn folds_case(&self, dir: &Path) -> bool {
        self.folds_case.unwrap_or_else(|| {
            let id = std::process::id();
            let probe = dir.join(format!(".ffss-case-{id}"));
            let made = fs::File::create_new(&probe).is_ok();
            let folds = fs::symlink_metadata(dir.join(format!(".FFSS-CASE-{id}"))).is_ok();
            if made {
                let _ = fs::remove_file(&probe);
            }
            folds
        })
    }

    /// Copies what is not a folder: a file or a link. `fresh` says that
    /// the folder it goes into was made just now, so nothing is there.
    fn one(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        fresh: bool,
        ask: Ask,
    ) -> io::Result<bool> {
        if meta.is_symlink() {
            let (stays, there) = self.stays(source, dest, meta, fresh, ask);
            if stays {
                return Ok(true);
            }
            // A link stays a link to the same place. It is made beside
            // and then takes the place of what is there, so that a link
            // that cannot be made leaves that alone.
            let target = fs::read_link(source)?;
            let (part, ()) = beside(dest, |part| link(&target, part))?;
            self.attributes(source, &part);
            self.put_in_place(&part, dest, there, fresh)?;
            Ok(true)
        } else if meta.is_file() {
            self.file(source, dest, meta, fresh, ask)
        } else {
            Err(io::Error::other(
                "it is not a file, a folder or a link, so it cannot be copied",
            ))
        }
    }

    /// Puts the whole copy `part` where `dest` is. A rename in one
    /// folder takes the place of a file at once, so there is never a
    /// moment when neither the old file nor the new one is there.
    ///
    /// `there` says that something is at `dest`: it is kept first, when
    /// the job keeps what it replaces. `fresh` says that the folder was
    /// made by this copy, which is noted as a whole.
    fn put_in_place(&self, part: &Path, dest: &Path, there: bool, fresh: bool) -> io::Result<()> {
        let kept = match (self.keeper, there) {
            (Some(keeper), true) => keeper.keep(dest),
            _ => None,
        };
        // Nothing was there when the copy began, so nobody said that what
        // came there since can be replaced.
        let went = match there {
            true => fs::rename(part, dest),
            false => rename_new(part, dest),
        };
        match (went, self.keeper) {
            (Ok(()), Some(keeper)) => match kept {
                Some(kept) => keeper.replaced(kept),
                None if !there && !fresh => keeper.made(dest),
                None => {}
            },
            (Ok(()), None) => {}
            (Err(e), keeper) => {
                if let (Some(keeper), Some(kept)) = (keeper, kept) {
                    keeper.give_back(kept);
                }
                let _ = fs::remove_file(part);
                return Err(e);
            }
        }
        Ok(())
    }

    /// Whether `source` stays uncopied because what is at `dest` is not
    /// older, and whether something is at `dest` at all. One that stays
    /// is counted as done, and noted as left.
    fn stays(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        fresh: bool,
        ask: Ask,
    ) -> (bool, bool) {
        let there = match fresh {
            true => None,
            false => fs::symlink_metadata(dest).ok(),
        };
        let Some(there) = there else {
            return (false, false);
        };
        if !ask.only_newer || newer(meta.modified().ok(), there.modified().ok()) {
            return (false, true);
        }
        self.passed(meta.len());
        self.progress.left.fetch_add(1, Relaxed);
        if let Ok(mut left) = self.left.lock() {
            left.push(source.to_owned());
        }
        // Its other names are not names of the file that stayed there.
        if let Ok(mut names) = self.names.lock() {
            names.retain(|_, first| first != dest);
        }
        (true, true)
    }

    /// Counts `len` bytes as copied that needed no copying, and as
    /// checked where copies are.
    fn passed(&self, len: u64) {
        self.progress.bytes.fetch_add(len, Relaxed);
        if self.verify {
            self.progress.checked.fetch_add(len, Relaxed);
        }
    }

    /// Where the copy of `meta`'s file is, when the file has several
    /// names and this job copied one of them already. Else this name,
    /// which goes to `dest`, is noted as its first.
    #[cfg(unix)]
    fn first_name(&self, meta: &fs::Metadata, dest: &Path) -> Option<PathBuf> {
        use std::os::unix::fs::MetadataExt as _;
        if !meta.is_file() || meta.nlink() < 2 {
            return None;
        }
        let mut names = self.names.lock().ok()?;
        match names.entry((meta.dev(), meta.ino())) {
            std::collections::hash_map::Entry::Occupied(first) => Some(first.get().clone()),
            std::collections::hash_map::Entry::Vacant(none) => {
                none.insert(dest.to_owned());
                None
            }
        }
    }

    /// Elsewhere each name gets a copy of its own.
    #[cfg(not(unix))]
    fn first_name(&self, _meta: &fs::Metadata, _dest: &Path) -> Option<PathBuf> {
        None
    }

    /// Makes `dest` another name of the copy at `first`, as `source` is
    /// another name of the file that one was copied from. Where that
    /// cannot be, it is copied as a file of its own.
    fn name(
        &self,
        first: &Path,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        fresh: bool,
        ask: Ask,
    ) -> io::Result<bool> {
        if self.progress.stopped() {
            return Ok(false);
        }
        let (stays, there) = self.stays(source, dest, meta, fresh, ask);
        if stays {
            return Ok(true);
        }
        // A file there that is written into stays the file it is, so it
        // cannot become a name of the copy.
        if ask.into && there && has_other_names(dest) {
            return self.file(source, dest, meta, fresh, ask);
        }
        match beside(dest, |part| fs::hard_link(first, part)) {
            Ok((part, ())) => {
                self.put_in_place(&part, dest, there, fresh)?;
                self.passed(meta.len());
                Ok(true)
            }
            // The copy is gone, or the disk has no second names.
            Err(_) => self.file(source, dest, meta, fresh, ask),
        }
    }

    /// Copies one file. False when it was asked to stop.
    fn file(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        fresh: bool,
        ask: Ask,
    ) -> io::Result<bool> {
        if self.progress.stopped() {
            return Ok(false);
        }
        let (stays, replaces) = self.stays(source, dest, meta, fresh, ask);
        if stays {
            return Ok(true);
        }
        // A file that takes the place of another reaches the disk first:
        // else a power cut could leave neither. So does one that is read
        // again: it is read from the disk, not from what the system
        // still remembers of it.
        let flush = ask.flush_each || self.verify || replaces;
        let whole = match self.by_system(source, dest, meta, flush)? {
            By::Done(whole) => whole,
            By::Stopped => return Ok(false),
            By::Refused => match self.through(source, dest, meta, flush)? {
                Some(whole) => whole,
                None => return Ok(false),
            },
        };
        if self.verify {
            match self.check(source, &whole, meta.len()) {
                Ok(true) => {}
                Ok(false) => {
                    let _ = fs::remove_file(&whole.part);
                    return Ok(false);
                }
                Err(e) => {
                    let _ = fs::remove_file(&whole.part);
                    return Err(e);
                }
            }
        }
        if ask.into && replaces && has_other_names(dest) {
            write_into(&whole.part, dest)?;
            // The bytes that were in it are in no kept file.
            if let Some(keeper) = self.keeper {
                keeper.lose();
            }
            return Ok(true);
        }
        self.put_in_place(&whole.part, dest, replaces, fresh)?;
        Ok(true)
    }

    /// Reads the copy again and holds it against the file. A copy that
    /// shares the blocks of its file has nothing of its own to read.
    /// False when it was asked to stop.
    fn check(&self, source: &Path, whole: &Whole, len: u64) -> io::Result<bool> {
        if whole.shares {
            self.progress.checked.fetch_add(len, Relaxed);
            return Ok(true);
        }
        let before = self.progress.checked.load(Relaxed);
        let same = same(source, &whole.part, self.progress)?;
        match same {
            Same::Yes => {
                // A file may be longer or shorter than it said.
                let read = self.progress.checked.load(Relaxed) - before;
                self.progress
                    .checked
                    .fetch_add(len.saturating_sub(read), Relaxed);
                Ok(true)
            }
            Same::Stopped => Ok(false),
            Same::No => Err(io::Error::other(format!(
                "the copy of {} was read again and is not the same as the file, so it was \
                 taken away. Copy it once more. If that happens again, the disk or the \
                 cable may be failing, or the file is being changed while it is copied",
                name_of(source)
            ))),
        }
    }

    /// Copies by opening both files: the way that works everywhere. On
    /// Linux the kernel does the copying. Gives the whole copy, or none
    /// when it was asked to stop.
    fn through(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        flush: bool,
    ) -> io::Result<Option<Whole>> {
        let mut read = fs::File::open(source)?;
        let (part, mut write) = beside(dest, |part| {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(part)
        })?;
        let give_up = |write: fs::File, e: Option<io::Error>| {
            drop(write);
            let _ = fs::remove_file(&part);
            e.map_or(Ok(None), Err)
        };
        let shares = match self.bytes(&mut read, &mut write, meta) {
            Ok(Some(shares)) => shares,
            Ok(None) => return give_up(write, None),
            Err(e) => return give_up(write, Some(e)),
        };
        // What else is noted on the file, while the copy may still be
        // written to. Then the copy is as old as the file, and may be
        // used as it may.
        self.attributes(source, &part);
        if let Ok(modified) = meta.modified() {
            let _ = write.set_modified(modified);
        }
        if let Ok(copy) = write.metadata() {
            let _ = write.set_permissions(allowed(meta, &copy));
        }
        if flush && let Err(e) = write.sync_all() {
            return give_up(write, Some(e));
        }
        Ok(Some(Whole { part, shares }))
    }

    /// Notes on `dest` what else is noted on `source` beside its bytes:
    /// its extended attributes. One that the disk there does not take
    /// is left out, and a disk that takes none is not asked again.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn attributes(&self, source: &Path, dest: &Path) {
        if !self.no_attributes.load(Relaxed) && !attributes::copy(source, dest) {
            self.no_attributes.store(true, Relaxed);
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn attributes(&self, _source: &Path, _dest: &Path) {}

    /// The bytes of `read` into `write`. None when it was asked to
    /// stop; else whether the copy shares the blocks of the file, so
    /// that no byte was copied.
    fn bytes(
        &self,
        read: &mut fs::File,
        write: &mut fs::File,
        meta: &fs::Metadata,
    ) -> io::Result<Option<bool>> {
        let len = meta.len();
        if len > 0 && self.cloned(read, write) {
            self.progress.bytes.fetch_add(len, Relaxed);
            return Ok(Some(true));
        }
        let mut piece = PIECE;
        let whole = match holes::has(meta) {
            true => match self.around_holes(read, write, len, &mut piece)? {
                Some(whole) => whole,
                // The disk does not say where the holes are.
                None => self.pieces(read, write, len, &mut piece)?,
            },
            false => self.pieces(read, write, len, &mut piece)?,
        };
        Ok(whole.then_some(false))
    }

    /// The bytes of a file with holes: what was written is copied, and
    /// what was never written is passed over, so that the copy has the
    /// same holes. None when the disk does not say where they are, and
    /// nothing was copied yet; else false when it was asked to stop.
    fn around_holes(
        &self,
        read: &mut fs::File,
        write: &mut fs::File,
        len: u64,
        piece: &mut u64,
    ) -> io::Result<Option<bool>> {
        use std::io::{Seek as _, SeekFrom};
        let mut at = 0;
        while at < len {
            // Where bytes were written next, and where they end.
            let (data, hole) = match holes::next(read, at) {
                Ok(Some(found)) => found,
                Ok(None) => break,
                Err(_) if at == 0 => {
                    read.seek(SeekFrom::Start(0))?;
                    return Ok(None);
                }
                Err(e) => return Err(e),
            };
            let (data, hole) = (data.min(len), hole.min(len));
            self.progress.bytes.fetch_add(data - at, Relaxed);
            read.seek(SeekFrom::Start(data))?;
            write.seek(SeekFrom::Start(data))?;
            if hole > data && !self.pieces(read, write, hole - data, piece)? {
                return Ok(Some(false));
            }
            at = hole.max(data);
            if hole == data {
                break;
            }
        }
        self.progress
            .bytes
            .fetch_add(len.saturating_sub(at), Relaxed);
        // A hole at the end is made by saying how long the file is.
        write.set_len(len)?;
        Ok(Some(true))
    }

    /// `len` bytes of `read` into `write`, from where both are, a piece
    /// at a time, so that the job can say how far it is and be stopped.
    /// `len` is how long the file said it is: the copy ends there
    /// without asking for more. False when it was asked to stop.
    fn pieces(
        &self,
        read: &mut fs::File,
        write: &mut fs::File,
        len: u64,
        piece: &mut u64,
    ) -> io::Result<bool> {
        let mut buffer = Buffer::for_len(len);
        let mut copied = 0;
        loop {
            if self.progress.stopped() {
                return Ok(false);
            }
            // A file that says it is empty may still have bytes, as
            // those of /proc do: then it is read until none come.
            let want = match len > copied {
                true => (*piece).min(len - copied),
                false => *piece,
            };
            let started = Instant::now();
            let n = match buffer.pour(read, write, want) {
                Ok(0) => return Ok(true),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            self.progress.bytes.fetch_add(n, Relaxed);
            copied += n;
            if copied == len {
                return Ok(true);
            }
            if n == *piece {
                let took = started.elapsed();
                if took < QUICK {
                    *piece = (*piece * 2).min(LARGEST_PIECE);
                } else if took > SLOW {
                    *piece = (*piece / 2).max(PIECE);
                }
            }
        }
    }

    /// Asks the file system to let `write` share the blocks of `read`:
    /// the whole file in one request, and no bytes are copied at all.
    #[cfg(target_os = "linux")]
    fn cloned(&self, read: &fs::File, write: &fs::File) -> bool {
        use rustix::io::Errno;
        if self.no_clone.load(Relaxed) {
            return false;
        }
        let Err(why) = rustix::fs::ioctl_ficlone(write, read) else {
            return true;
        };
        // A file system that cannot, or two of them: so it is for every
        // file of this copy. Anything else is about this file only.
        if [Errno::OPNOTSUPP, Errno::NOTTY, Errno::XDEV, Errno::NOSYS].contains(&why) {
            self.no_clone.store(true, Relaxed);
        }
        false
    }

    #[cfg(not(target_os = "linux"))]
    fn cloned(&self, _read: &fs::File, _write: &fs::File) -> bool {
        false
    }

    /// The way of the system to copy a whole file by its name, where it
    /// has one that is better than reading and writing.
    #[cfg(target_os = "macos")]
    #[allow(unsafe_code)]
    fn by_system(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        flush: bool,
    ) -> io::Result<By> {
        use std::os::unix::ffi::OsStrExt as _;
        /// A link is cloned as the link it is.
        const CLONE_NOFOLLOW: u32 = 0x1;
        /// The clone belongs to who made it, as a copy does.
        const CLONE_NOOWNERCOPY: u32 = 0x2;
        if self.no_clone.load(Relaxed) {
            return Ok(By::Refused);
        }
        let Ok(from) = std::ffi::CString::new(source.as_os_str().as_bytes()) else {
            return Ok(By::Refused);
        };
        let made = beside(dest, |part| {
            let to = std::ffi::CString::new(part.as_os_str().as_bytes())
                .map_err(|_| io::Error::other("a name with a nul in it"))?;
            // SAFETY: both are texts that end with a nul.
            let done = unsafe {
                libc::clonefile(
                    from.as_ptr(),
                    to.as_ptr(),
                    CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
                )
            };
            match done {
                0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        });
        let part = match made {
            Ok((part, ())) => part,
            Err(e) => {
                // Not APFS, or from one disk to another: so it is for
                // every file of this copy.
                if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EXDEV)) {
                    self.no_clone.store(true, Relaxed);
                }
                return Ok(By::Refused);
            }
        };
        self.progress.bytes.fetch_add(meta.len(), Relaxed);
        // A clone has the age and the permissions of the file already.
        if flush && let Err(e) = fs::File::open(&part).and_then(|part| part.sync_all()) {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
        // And what else is noted on it, and its holes.
        Ok(By::Done(Whole { part, shares: true }))
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn by_system(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        flush: bool,
    ) -> io::Result<By> {
        use std::os::windows::ffi::OsStrExt as _;
        use windows_sys::Win32::Foundation::{ERROR_REQUEST_ABORTED, HANDLE};
        use windows_sys::Win32::Storage::FileSystem::{
            COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, PROGRESS_CANCEL, PROGRESS_CONTINUE,
        };

        /// What the system's copy is given to say how far it is.
        struct Told<'a> {
            progress: &'a Progress,
            bytes: std::cell::Cell<u64>,
        }

        /// Called by the system as the copy goes on.
        unsafe extern "system" fn told(
            _total: i64,
            copied: i64,
            _stream: i64,
            _stream_copied: i64,
            _stream_number: u32,
            _reason: u32,
            _source: HANDLE,
            _dest: HANDLE,
            data: *const core::ffi::c_void,
        ) -> u32 {
            // SAFETY: `data` is the `Told` that the call below was given,
            // which lives until that call returns.
            let told = unsafe { &*data.cast::<Told>() };
            let copied = u64::try_from(copied).unwrap_or(0);
            let before = told.bytes.replace(copied);
            (told.progress.bytes).fetch_add(copied.saturating_sub(before), Relaxed);
            match told.progress.stopped() {
                true => PROGRESS_CANCEL,
                false => PROGRESS_CONTINUE,
            }
        }

        let wide =
            |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
        let from = wide(source);
        let said = Told {
            progress: self.progress,
            bytes: std::cell::Cell::new(0),
        };
        let made = beside(dest, |part| {
            let to = wide(part);
            // SAFETY: both names end with a nul, and `said` outlives the
            // call, which is the only one to use it.
            let done = unsafe {
                CopyFileExW(
                    from.as_ptr(),
                    to.as_ptr(),
                    Some(told),
                    (&raw const said).cast(),
                    std::ptr::null_mut(),
                    COPY_FILE_FAIL_IF_EXISTS,
                )
            };
            match done {
                0 => Err(io::Error::last_os_error()),
                _ => Ok(()),
            }
        });
        let part = match made {
            Ok((part, ())) => part,
            Err(e) => {
                // What it said it copied is not there: the system takes
                // away a copy that it did not end.
                self.progress.bytes.fetch_sub(said.bytes.get(), Relaxed);
                return Ok(match e.raw_os_error() {
                    Some(code) if code == ERROR_REQUEST_ABORTED as i32 => By::Stopped,
                    // A path it does not take, or a disk it cannot do
                    // this on: read and written instead.
                    _ => By::Refused,
                });
            }
        };
        // The system's copy has the age and the marks of the file. A
        // file that may not be written to cannot be asked to reach the
        // disk, so it is allowed for that moment.
        if flush {
            let allowed = meta.permissions();
            let flushed = match allowed.readonly() {
                false => fs::OpenOptions::new().write(true).open(&part),
                true => {
                    let mut may = allowed.clone();
                    #[allow(clippy::permissions_set_readonly_false)]
                    may.set_readonly(false);
                    let opened = fs::set_permissions(&part, may)
                        .and_then(|()| fs::OpenOptions::new().write(true).open(&part));
                    let _ = fs::set_permissions(&part, allowed);
                    opened
                }
            }
            .and_then(|part| part.sync_all());
            if let Err(e) = flushed {
                let _ = fs::remove_file(&part);
                return Err(e);
            }
        }
        Ok(By::Done(Whole {
            part,
            shares: false,
        }))
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn by_system(
        &self,
        _source: &Path,
        _dest: &Path,
        _meta: &fs::Metadata,
        _flush: bool,
    ) -> io::Result<By> {
        Ok(By::Refused)
    }
}

/// How the system's own copy of a file went.
// Each system makes only some of these.
#[cfg_attr(not(windows), allow(dead_code))]
enum By {
    /// The whole copy.
    Done(Whole),
    /// It was asked to stop, and nothing is left of the copy.
    Stopped,
    /// The system has no such way here: it is read and written.
    Refused,
}

/// A copy that has all its bytes, and not yet its name.
struct Whole {
    /// The hidden name it is under.
    part: PathBuf,
    /// Whether it shares the blocks of the file, so that it has no
    /// bytes of its own that could differ.
    shares: bool,
}

/// How a copy that was read again is, held against its file.
enum Same {
    Yes,
    No,
    Stopped,
}

/// How much of a file and its copy is read at once to hold them
/// against each other.
const CHECKED_AT_ONCE: usize = 1 << 20;

/// Reads the file `source` and its copy `part`, and says whether they
/// are the same, byte for byte. The copy is read from the disk as far
/// as the system lets that be asked for.
fn same(source: &Path, part: &Path, progress: &Progress) -> io::Result<Same> {
    let mut file = fs::File::open(source)?;
    let mut copy = fs::File::open(part)?;
    from_disk(&copy);
    let (mut a, mut b) = (vec![0; CHECKED_AT_ONCE], vec![0; CHECKED_AT_ONCE]);
    loop {
        if progress.stopped() {
            return Ok(Same::Stopped);
        }
        let (n, m) = (fill(&mut file, &mut a)?, fill(&mut copy, &mut b)?);
        if n != m || a[..n] != b[..m] {
            return Ok(Same::No);
        }
        if n == 0 {
            return Ok(Same::Yes);
        }
        progress.checked.fetch_add(n as u64, Relaxed);
    }
}

/// Reads until `buffer` is full or the file ends: how many bytes it got.
fn fill(read: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buffer.len() {
        match read.read(&mut buffer[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

/// Asks the system to read `file` from the disk and not from what it
/// remembers of it, so that reading a copy again says what the disk
/// has. The copy reached the disk before this.
#[cfg(target_os = "linux")]
fn from_disk(file: &fs::File) {
    // This only lets go of what is remembered of it, and a system that
    // will not is read as it is.
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
}

#[cfg(target_os = "macos")]
fn from_disk(file: &fs::File) {
    let _ = rustix::fs::fcntl_nocache(file, true);
}

/// Windows reads past what it remembers only in whole blocks, into
/// memory that lies on a block's border: the copy is read as it comes.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn from_disk(_file: &fs::File) {}

/// Where a file has holes: stretches that were never written, which
/// take no room on the disk and read as zeros.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod holes {
    use std::fs;
    use std::io;
    use std::os::unix::fs::MetadataExt as _;

    /// Whether the file takes less room on the disk than it is long.
    pub(super) fn has(meta: &fs::Metadata) -> bool {
        meta.blocks().saturating_mul(512) < meta.len()
    }

    /// The next stretch of written bytes at or after `at`: where it
    /// starts and where it ends. None when only a hole follows.
    pub(super) fn next(file: &fs::File, at: u64) -> io::Result<Option<(u64, u64)>> {
        use rustix::fs::SeekFrom;
        let seek = |to: SeekFrom| -> io::Result<Option<u64>> {
            match rustix::fs::seek(file, to) {
                Ok(at) => Ok(Some(at)),
                // Nothing was written from here on.
                Err(rustix::io::Errno::NXIO) => Ok(None),
                Err(e) => Err(e.into()),
            }
        };
        let Some(data) = seek(SeekFrom::Data(at))? else {
            return Ok(None);
        };
        Ok(seek(SeekFrom::Hole(data))?.map(|hole| (data, hole)))
    }
}

/// Elsewhere a file is copied from its first byte to its last.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod holes {
    use std::fs;
    use std::io;

    pub(super) fn has(_meta: &fs::Metadata) -> bool {
        false
    }

    pub(super) fn next(_file: &fs::File, _at: u64) -> io::Result<Option<(u64, u64)>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// What is noted on a file beside its bytes: its extended attributes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod attributes {
    use rustix::fs::XattrFlags;
    use rustix::io::Errno;
    use std::ffi::{CStr, CString};
    use std::path::Path;

    /// Notes on `dest` what is noted on `source`. A link is asked
    /// itself, not what it leads to. False when the disk of `dest`
    /// keeps no such notes at all.
    pub(super) fn copy(source: &Path, dest: &Path) -> bool {
        for name in noted(source) {
            // Where a file may go is told by the folder it arrives in,
            // not by the one it came from.
            if name.to_bytes().starts_with(b"security.") {
                continue;
            }
            let Some(value) = value(source, &name) else {
                continue;
            };
            // The two are one number on Linux and two on macOS.
            #[allow(unreachable_patterns)]
            if let Err(Errno::NOTSUP | Errno::OPNOTSUPP) = set(dest, &name, &value) {
                return false;
            }
        }
        true
    }

    /// The names of what is noted on `path`, as the system writes
    /// them: one call to the system. A link is asked itself.
    pub(crate) fn noted(path: &Path) -> Vec<CString> {
        let listed = sized(
            || rustix::fs::llistxattr_query(path),
            |room| rustix::fs::llistxattr(path, room),
        );
        listed
            .unwrap_or_default()
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .filter_map(|name| CString::new(name).ok())
            .collect()
    }

    /// What is noted on `path` under `name`, if anything.
    pub(crate) fn value(path: &Path, name: &CStr) -> Option<Vec<u8>> {
        sized(
            || rustix::fs::lgetxattr_query(path, name),
            |room| rustix::fs::lgetxattr(path, name, room),
        )
    }

    /// Notes `value` on `path` under `name`. False when the disk did
    /// not take it.
    #[cfg(test)]
    pub(crate) fn note(path: &Path, name: &CStr, value: &[u8]) -> bool {
        set(path, name, value).is_ok()
    }

    /// Notes `value` on `path` under `name`, or takes away what is
    /// noted under it when there is no value.
    pub(crate) fn change(path: &Path, name: &CStr, value: Option<&[u8]>) -> std::io::Result<()> {
        match value {
            Some(value) => set(path, name, value)?,
            None => rustix::fs::lremovexattr(path, name)?,
        }
        Ok(())
    }

    /// Notes `value` on `path` under `name`, on a link itself.
    fn set(path: &Path, name: &CStr, value: &[u8]) -> rustix::io::Result<()> {
        rustix::fs::lsetxattr(path, name, value, XattrFlags::empty())
    }

    /// What `fill` writes into the room it is given, which is as long
    /// as `size` said there is to write. None when either fails, or
    /// when there is more each time it is asked.
    fn sized(
        size: impl Fn() -> rustix::io::Result<usize>,
        fill: impl Fn(&mut [u8]) -> rustix::io::Result<usize>,
    ) -> Option<Vec<u8>> {
        for _ in 0..4 {
            let mut buffer = vec![0u8; size().ok()?];
            if buffer.is_empty() {
                return Some(buffer);
            }
            match fill(&mut buffer) {
                Ok(got) => {
                    buffer.truncate(got);
                    return Some(buffer);
                }
                // It grew in between: asked again.
                Err(Errno::RANGE) => {}
                Err(_) => return None,
            }
        }
        None
    }
}

/// Makes something under a hidden name beside `dest` that is free, and
/// gives that name: `.notes.txt.ffss-part`, then
/// `.notes.txt.ffss-part-2`. `make` is tried with one name after
/// another until it does not say that the name is taken, so the name is
/// never asked for first.
fn beside<T>(
    dest: &Path,
    mut make: impl FnMut(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    let mut n = 1;
    loop {
        let part = part_numbered(dest, n);
        match make(&part) {
            Ok(made) => return Ok((part, made)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Who may use the file `copy` that was made from the file `meta`: as
/// they could that one. But a program that runs as its owner (setuid) or
/// its group does not run as another one after it was copied: a copy made
/// by the administrator would else give its power to whoever wrote the
/// program.
#[cfg(unix)]
fn allowed(meta: &fs::Metadata, copy: &fs::Metadata) -> fs::Permissions {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let mode = meta.permissions().mode();
    let same = meta.uid() == copy.uid() && meta.gid() == copy.gid();
    fs::Permissions::from_mode(if same { mode } else { mode & !0o6000 })
}

#[cfg(not(unix))]
fn allowed(meta: &fs::Metadata, _copy: &fs::Metadata) -> fs::Permissions {
    meta.permissions()
}

/// Whether what is at `dest` is a file with more names than this one
/// (hard links). A link to such a file is not one.
pub(crate) fn has_other_names(dest: &Path) -> bool {
    fs::symlink_metadata(dest)
        .is_ok_and(|there| there.is_file() && crate::hardlinks::count(dest, &there) > 1)
}

/// Writes the bytes of the file `whole` into the file `dest` and takes
/// `whole` away: for a file with other names, which stays the same file
/// that way, so that each of its names has the new bytes. A rename over
/// `dest` would leave the other names with the old file.
///
/// `dest` gets the age of `whole`, who may use it and what else is
/// noted on it. It keeps its owner.
///
/// There is a moment when `dest` is neither the old file nor the new
/// one. `whole` stays until `dest` reached the disk, so the new bytes
/// are never lost: when the writing fails, the error says where they
/// are. The old bytes are gone once it starts.
pub(crate) fn write_into(whole: &Path, dest: &Path) -> io::Result<()> {
    let opened = fs::File::open(whole).and_then(|read| {
        let write = fs::OpenOptions::new().write(true).open(dest)?;
        Ok((read, write))
    });
    let (mut read, mut write) = match opened {
        Ok(both) => both,
        Err(e) => {
            // Nothing was written yet: the file there is as it was.
            let _ = fs::remove_file(whole);
            return Err(e);
        }
    };
    let written = (|| {
        let meta = read.metadata()?;
        // From the start, and cut to its new length at the end: what
        // was written stays in the place it has on the disk.
        let len = io::copy(&mut read, &mut write)?;
        write.set_len(len)?;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        attributes::copy(whole, dest);
        if let Ok(modified) = meta.modified() {
            let _ = write.set_modified(modified);
        }
        let _ = write.set_permissions(allowed(&meta, &write.metadata()?));
        write.sync_all()
    })();
    match written {
        Ok(()) => {
            let _ = fs::remove_file(whole);
            Ok(())
        }
        Err(e) => Err(io::Error::new(
            e.kind(),
            format!(
                "{e}. {} may be written in part only. All of the new file is beside it \
                 as {}",
                name_of(dest),
                name_of(whole)
            ),
        )),
    }
}

/// Writes the bytes of the file `source` into the file `dest`, as
/// [`write_into`] does, and leaves `source` as it is: a copy of it is
/// made beside `dest` first, since `source` may be another name of
/// `dest` itself.
pub(crate) fn write_into_from(source: &Path, dest: &Path) -> io::Result<()> {
    let part = crate::ops::part_name(dest);
    let copied = fs::copy(source, &part).and_then(|_| {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        attributes::copy(source, &part);
        let meta = fs::metadata(source)?;
        let write = fs::File::options().write(true).open(&part)?;
        write.set_permissions(allowed(&meta, &write.metadata()?))?;
        write.set_modified(meta.modified()?)
    });
    if let Err(e) = copied {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    write_into(&part, dest)
}

/// What bytes are read into and written from, where the kernel does not
/// copy them itself. On Linux it stays empty for as long as the kernel
/// does.
struct Buffer(Vec<u8>);

impl Buffer {
    /// As large as the file, between 8 KiB and 1 MiB: larger gains
    /// nothing, and smaller means more requests.
    fn for_len(len: u64) -> Buffer {
        match cfg!(target_os = "linux") {
            true => Buffer(Vec::new()),
            false => Buffer::of(len),
        }
    }

    fn of(len: u64) -> Buffer {
        Buffer(vec![0; len.clamp(8 << 10, 1 << 20) as usize])
    }

    /// Up to `want` bytes from `read` to `write`: how many it was, and 0
    /// at the end of the file.
    ///
    /// The kernel is asked first. Where it refuses in a way the standard
    /// library does not know to be a refusal, as a portable btrfs disk
    /// that said "Resource temporarily unavailable", the rest of the
    /// file is read and written here: a copy fails only where reading or
    /// writing does.
    #[cfg(target_os = "linux")]
    fn pour(&mut self, read: &mut fs::File, write: &mut fs::File, want: u64) -> io::Result<u64> {
        use std::io::Seek as _;
        if self.0.is_empty() {
            let at = read.stream_position()?;
            // From file to file, this is `copy_file_range` in the kernel.
            match io::copy(&mut read.take(want), write) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(e),
                Err(_) => {
                    *self = Buffer::of(want);
                    // What the kernel copied before it refused: it moves
                    // both files on by as much, so it is not copied twice.
                    let copied = read.stream_position()?.saturating_sub(at);
                    if copied > 0 {
                        return Ok(copied);
                    }
                }
            }
        }
        self.through(read, write, want)
    }

    #[cfg(not(target_os = "linux"))]
    fn pour(&mut self, read: &mut fs::File, write: &mut fs::File, want: u64) -> io::Result<u64> {
        self.through(read, write, want)
    }

    /// As [`Buffer::pour`], through the buffer.
    fn through(
        &mut self,
        read: &mut impl Read,
        write: &mut impl Write,
        want: u64,
    ) -> io::Result<u64> {
        let mut poured = 0;
        while poured < want {
            let room = (self.0.len() as u64).min(want - poured) as usize;
            let n = match read.read(&mut self.0[..room]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            write.write_all(&self.0[..n])?;
            poured += n as u64;
        }
        Ok(poured)
    }
}

#[cfg(unix)]
pub(crate) fn link(target: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
pub(crate) fn link(target: &Path, at: &Path) -> io::Result<()> {
    // Windows has two kinds of link, and asks which one.
    let to = at.parent().map(|p| p.join(target)).unwrap_or_default();
    match to.is_dir() {
        true => std::os::windows::fs::symlink_dir(target, at),
        false => std::os::windows::fs::symlink_file(target, at),
    }
}

/// A folder that was filled is as old as the one it was copied from.
#[cfg(unix)]
fn keep_folder_time(dir: &Path, meta: &fs::Metadata) {
    if let (Ok(modified), Ok(opened)) = (meta.modified(), fs::File::open(dir)) {
        let _ = opened.set_modified(modified);
    }
}

/// Windows opens a folder only with a flag the standard library does not
/// set, so a folder there keeps the time it was filled at.
#[cfg(not(unix))]
fn keep_folder_time(_dir: &Path, _meta: &fs::Metadata) {}

/// How many files are copied into `dest` at once.
fn workers(dest: &Path) -> usize {
    if turns(dest) {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(WORKERS))
}

/// Makes all that was written to the disk `path` is on reach it, in one
/// request. Only where [`FLUSHES_DISK`] says so; elsewhere it does
/// nothing.
#[cfg(target_os = "linux")]
pub(crate) fn flush_disk(path: &Path) -> io::Result<()> {
    // A link is not opened as what it leads to, which may be on another
    // disk: the folder it is in is on this one.
    let on_disk = match fs::symlink_metadata(path)?.is_symlink() {
        true => path.parent().unwrap_or(path),
        false => path,
    };
    let opened = fs::File::open(on_disk)?;
    Ok(rustix::fs::syncfs(&opened)?)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn flush_disk(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// Makes the names in the folder `dir` reach the disk, after a file in
/// it was given one. Windows sees to that itself.
pub(crate) fn flush_folder(dir: &Path) {
    #[cfg(unix)]
    let _ = fs::File::open(dir).and_then(|dir| dir.sync_all());
    #[cfg(not(unix))]
    let _ = dir;
}

/// What Linux says about the disk `path` is on, under the name `what`
/// in `/sys`: a partition is asked first, then the disk it is part of.
#[cfg(target_os = "linux")]
fn of_disk(path: &Path, what: &str) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let dev = fs::metadata(path).ok()?.dev();
    let (major, minor) = (libc::major(dev), libc::minor(dev));
    let at = PathBuf::from(format!("/sys/dev/block/{major}:{minor}"));
    [at.join(what), at.join("..").join(what)]
        .iter()
        .find_map(|file| fs::read_to_string(file).ok())
        .map(|said| said.trim().to_owned())
}

/// Whether `path` is on a disk that turns, where one file at a time is
/// fastest. A disk that cannot be asked, as one on a network, does not.
#[cfg(target_os = "linux")]
fn turns(path: &Path) -> bool {
    of_disk(path, "queue/rotational").as_deref() == Some("1")
}

#[cfg(not(target_os = "linux"))]
fn turns(_path: &Path) -> bool {
    false
}

/// Whether `path` is on a disk that is made to be pulled out, as a USB
/// stick: what was copied there should be on it when the job says it is
/// done.
#[cfg(target_os = "linux")]
pub(crate) fn pulled_out(path: &Path) -> bool {
    of_disk(path, "removable").as_deref() == Some("1")
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn pulled_out(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: impl AsRef<Path>) -> String {
        fs::read_to_string(path).unwrap()
    }

    const ASK: Ask = Ask {
        flush_each: false,
        only_newer: false,
        into: false,
    };

    /// A copy that is not read again.
    fn plain(progress: &Progress) -> Copier<'_> {
        Copier::new(progress, false)
    }

    #[test]
    fn a_folder_of_many_files_is_copied_whole_by_the_workers() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        for folder in 0..8 {
            fs::create_dir_all(at.join(format!("from/{folder}/deep"))).unwrap();
            for file in 0..60 {
                let name = format!("from/{folder}/deep/{file}.txt");
                fs::write(at.join(name), format!("{folder}-{file}")).unwrap();
            }
        }
        let progress = Progress::default();
        assert!(
            plain(&progress)
                .tree(&at.join("from"), &at.join("to"), ASK)
                .unwrap()
        );
        for folder in 0..8 {
            let copied = fs::read_dir(at.join(format!("to/{folder}/deep"))).unwrap();
            // Nothing is left under a hidden name.
            assert_eq!(copied.count(), 60);
            assert_eq!(
                text(at.join(format!("to/{folder}/deep/59.txt"))),
                format!("{folder}-59")
            );
        }
        let bytes: u64 = (0..8u64)
            .flat_map(|folder| (0..60u64).map(move |file| format!("{folder}-{file}").len() as u64))
            .sum();
        assert_eq!(progress.bytes.load(Relaxed), bytes);
    }

    #[test]
    fn a_file_that_cannot_be_copied_stops_the_folder_and_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir(at.join("from")).unwrap();
        fs::write(at.join("from/a.txt"), "alpha").unwrap();
        // A folder where the file should go, which a file cannot replace.
        fs::create_dir_all(at.join("to/a.txt/in")).unwrap();
        let progress = Progress::default();
        let failed = plain(&progress)
            .tree(&at.join("from"), &at.join("to"), ASK)
            .unwrap_err();
        // It says which file of the folder it was.
        assert!(failed.to_string().starts_with("a.txt: "), "{failed}");
        assert!(at.join("to/a.txt").is_dir());
        // The copy that could not get its name is not left beside it.
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 1);
    }

    #[test]
    fn a_failure_deep_in_a_folder_names_where_and_keeps_its_kind() {
        let top = Path::new("/home/me/project");
        let e = io::Error::from(io::ErrorKind::PermissionDenied);
        let said = inside(top, &top.join("target/debug/app"), e);
        assert_eq!(said.kind(), io::ErrorKind::PermissionDenied);
        assert!(said.to_string().starts_with("target/debug/app: "), "{said}");
        // The folder itself is named by the job already.
        let e = io::Error::from_raw_os_error(13);
        assert_eq!(inside(top, top, e).raw_os_error(), Some(13));
    }

    #[test]
    fn a_name_beside_is_found_without_taking_one_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("notes.txt");
        fs::write(dir.path().join(".notes.txt.ffss-part"), "left by another").unwrap();
        let (part, _) = beside(&dest, |part| {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(part)
        })
        .unwrap();
        assert_eq!(part, dir.path().join(".notes.txt.ffss-part-2"));
        assert_eq!(
            text(dir.path().join(".notes.txt.ffss-part")),
            "left by another"
        );
    }

    #[test]
    fn bytes_go_through_a_buffer_in_pieces() {
        let from: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let mut buffer = Buffer::of(from.len() as u64);
        let (mut read, mut to) = (io::Cursor::new(&from), Vec::new());
        // A piece is no longer than asked for, and the end is 0.
        assert_eq!(buffer.through(&mut read, &mut to, 30_000).unwrap(), 30_000);
        assert_eq!(buffer.through(&mut read, &mut to, 1 << 20).unwrap(), 70_000);
        assert_eq!(buffer.through(&mut read, &mut to, 1 << 20).unwrap(), 0);
        assert_eq!(to, from);
        // A small file gets a small buffer, and a large one no more than
        // 1 MiB.
        assert_eq!(Buffer::of(5).0.len(), 8 << 10);
        assert_eq!(Buffer::of(1 << 30).0.len(), 1 << 20);
    }

    #[test]
    fn a_file_is_copied_with_its_age_and_replaces_only_when_whole() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let large: Vec<u8> = (0..3_000_000u32).map(|i| (i % 253) as u8).collect();
        fs::write(at.join("a.bin"), &large).unwrap();
        fs::write(at.join("b.bin"), "the old one").unwrap();
        let progress = Progress::default();
        let flushed = Ask {
            flush_each: true,
            ..ASK
        };
        assert!(
            plain(&progress)
                .tree(&at.join("a.bin"), &at.join("b.bin"), flushed)
                .unwrap()
        );
        assert_eq!(fs::read(at.join("b.bin")).unwrap(), large);
        assert_eq!(progress.bytes.load(Relaxed), large.len() as u64);
        let age = |name: &str| fs::metadata(at.join(name)).unwrap().modified().unwrap();
        assert_eq!(age("a.bin"), age("b.bin"));
        assert_eq!(fs::read_dir(at).unwrap().count(), 2);
    }

    #[test]
    fn a_copy_that_differs_from_its_file_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let bytes: Vec<u8> = (0..2_500_000u32).map(|i| (i % 241) as u8).collect();
        fs::write(at.join("file"), &bytes).unwrap();
        fs::write(at.join("copy"), &bytes).unwrap();
        let progress = Progress::default();
        let held = |copy: &str| same(&at.join("file"), &at.join(copy), &progress).unwrap();
        assert!(matches!(held("copy"), Same::Yes));
        assert_eq!(progress.checked.load(Relaxed), bytes.len() as u64);
        // One byte near the end is another.
        let mut wrong = bytes.clone();
        wrong[2_400_000] ^= 1;
        fs::write(at.join("wrong"), &wrong).unwrap();
        assert!(matches!(held("wrong"), Same::No));
        // One that is shorter, or longer.
        fs::write(at.join("short"), &bytes[..2_000_000]).unwrap();
        assert!(matches!(held("short"), Same::No));
        wrong.push(0);
        fs::write(at.join("long"), &wrong).unwrap();
        assert!(matches!(held("long"), Same::No));
        progress.stop.store(true, Relaxed);
        assert!(matches!(held("copy"), Same::Stopped));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_file_with_holes_is_copied_with_its_holes() {
        use std::io::{Seek as _, SeekFrom};
        use std::os::unix::fs::MetadataExt as _;
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        // Some bytes, a long hole, some bytes, and a hole to the end.
        const LEN: u64 = 64 << 20;
        let mut file = fs::File::create(at.join("disk.img")).unwrap();
        file.write_all(b"start").unwrap();
        file.seek(SeekFrom::Start(40 << 20)).unwrap();
        file.write_all(b"middle").unwrap();
        file.set_len(LEN).unwrap();
        file.sync_all().unwrap();
        drop(file);
        let meta = fs::metadata(at.join("disk.img")).unwrap();
        let progress = Progress::default();
        // Read again too: the holes of the copy read as zeros.
        let copier = Copier::new(&progress, true);
        assert!(
            copier
                .tree(&at.join("disk.img"), &at.join("copy.img"), ASK)
                .unwrap()
        );
        let copy = fs::metadata(at.join("copy.img")).unwrap();
        assert_eq!(copy.len(), LEN);
        assert_eq!(progress.bytes.load(Relaxed), LEN);
        assert_eq!(progress.checked.load(Relaxed), LEN);
        let mut read = fs::File::open(at.join("copy.img")).unwrap();
        let mut found = [0u8; 6];
        read.read_exact(&mut found[..5]).unwrap();
        assert_eq!(&found[..5], b"start");
        read.seek(SeekFrom::Start(40 << 20)).unwrap();
        read.read_exact(&mut found).unwrap();
        assert_eq!(&found, b"middle");
        read.seek(SeekFrom::Start((40 << 20) - 1)).unwrap();
        read.read_exact(&mut found[..1]).unwrap();
        assert_eq!(found[0], 0);
        // Where the disk keeps holes, the copy takes no more room than
        // the file does.
        if holes::has(&meta) {
            assert!(
                copy.blocks() <= meta.blocks().max(64),
                "the copy takes {} blocks, the file {}",
                copy.blocks(),
                meta.blocks()
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_noted_on_a_file_is_noted_on_its_copy() {
        // Asked of the system here, not through what the copy uses.
        let note = |path: &Path, value: &[u8]| -> bool {
            let flags = rustix::fs::XattrFlags::empty();
            rustix::fs::lsetxattr(path, c"user.ffss.note", value, flags).is_ok()
        };
        let noted = |path: &Path| -> Option<Vec<u8>> {
            let mut value = vec![0u8; 64];
            let got = rustix::fs::lgetxattr(path, c"user.ffss.note", &mut value[..]).ok()?;
            value.truncate(got);
            Some(value)
        };
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir(at.join("from")).unwrap();
        fs::write(at.join("from/a.txt"), "alpha").unwrap();
        // A disk that keeps no notes has none to copy.
        if !note(&at.join("from/a.txt"), b"on the file") {
            return;
        }
        assert!(note(&at.join("from"), b"on the folder"));
        // A file that may not be written to still gets its notes.
        let mut read_only = fs::metadata(at.join("from/a.txt")).unwrap().permissions();
        read_only.set_readonly(true);
        fs::set_permissions(at.join("from/a.txt"), read_only).unwrap();
        let progress = Progress::default();
        assert!(
            plain(&progress)
                .tree(&at.join("from"), &at.join("to"), ASK)
                .unwrap()
        );
        assert_eq!(
            noted(&at.join("to/a.txt")).as_deref(),
            Some(&b"on the file"[..])
        );
        assert_eq!(
            noted(&at.join("to")).as_deref(),
            Some(&b"on the folder"[..])
        );
        assert!(
            fs::metadata(at.join("to/a.txt"))
                .unwrap()
                .permissions()
                .readonly()
        );
    }

    #[test]
    fn a_disk_can_be_asked_to_take_all_that_was_written() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        flush_disk(dir.path()).unwrap();
        flush_disk(&dir.path().join("a.txt")).unwrap();
    }

    #[test]
    fn two_names_that_are_one_on_the_disk_are_not_copied_over_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir(at.join("from")).unwrap();
        fs::write(at.join("from/Notes.txt"), "one").unwrap();
        fs::write(at.join("from/notes.txt"), "two").unwrap();
        if fs::read_dir(at.join("from")).unwrap().count() < 2 {
            // This disk is such a one, so they cannot be here either.
            return;
        }
        let progress = Progress::default();
        let mut copier = Copier::new(&progress, false);
        copier.folds_case = Some(true);
        let went = copier.tree(&at.join("from"), &at.join("to"), ASK);
        assert!(went.unwrap_err().to_string().contains("capital letters"));
        // The disk is asked, and this one keeps them apart.
        let copier = Copier::new(&progress, false);
        assert!(copier.tree(&at.join("from"), &at.join("to"), ASK).unwrap());
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_runs_as_its_owner_does_not_run_as_who_copies_it() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, chown};
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let (own, other) = (at.join("own"), at.join("other"));
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o7777;
        for path in [&own, &other] {
            fs::write(path, "x").unwrap();
        }
        // Only the administrator can give a file to somebody else.
        let root = chown(&other, Some(1234), Some(1234)).is_ok();
        for path in [&own, &other] {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o4755));
        }
        let progress = Progress::default();
        let copier = Copier::new(&progress, false);
        copier.tree(&own, &at.join("own2"), ASK).unwrap();
        // The clone of macOS leaves the mark behind for every copy.
        let kept = if cfg!(target_os = "macos") {
            0o755
        } else {
            0o4755
        };
        assert_eq!(mode(&at.join("own2")), kept);
        if root {
            copier.tree(&other, &at.join("other2"), ASK).unwrap();
            assert_eq!(mode(&at.join("other2")), 0o755);
            fs::write(at.join("there"), "old").unwrap();
            write_into_from(&other, &at.join("there")).unwrap();
            assert_eq!(mode(&at.join("there")), 0o755);
        }
    }
}
