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

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::ops::{Progress, part_numbered};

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

/// One copy of a file or a folder, and what its workers share.
struct Copying<'a> {
    progress: &'a Progress,
    /// Whether each file is made to reach the disk before it gets its
    /// name.
    flush_each: bool,
    /// Set once the system said that it cannot clone here, so that it is
    /// not asked again for every file.
    #[cfg_attr(windows, allow(dead_code))]
    no_clone: AtomicBool,
}

/// Copies a file, a link, or a folder with all that is in it. A folder
/// that is there already is filled; a file that is there is replaced,
/// but only once its copy is whole. With `flush_each`, each file reaches
/// the disk before it gets its name. False when it was asked to stop.
pub(crate) fn tree(
    source: &Path,
    dest: &Path,
    progress: &Progress,
    flush_each: bool,
) -> io::Result<bool> {
    if progress.stopped() {
        return Ok(false);
    }
    let copying = Copying {
        progress,
        flush_each,
        no_clone: AtomicBool::new(false),
    };
    let meta = fs::symlink_metadata(source)?;
    if !meta.is_dir() || meta.is_symlink() {
        return copying.one(source, dest, &meta, false);
    }
    let workers = workers(dest);
    let halt = AtomicBool::new(false);
    let failed: Mutex<Option<io::Error>> = Mutex::new(None);
    let mut walk = Walk {
        copying: &copying,
        halt: &halt,
        send: None,
        folders: Vec::new(),
    };
    let walked = if workers < 2 {
        walk.folder(source, dest, meta)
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
                        match copying.file(&task.from, &task.to, &task.meta, task.fresh) {
                            Ok(true) => {}
                            Ok(false) => halt.store(true, Relaxed),
                            Err(e) => {
                                halt.store(true, Relaxed);
                                if let Ok(mut failed) = failed.lock() {
                                    failed.get_or_insert(e);
                                }
                            }
                        }
                    }
                });
            }
            walk.send = Some(send);
            let walked = walk.folder(source, dest, meta);
            // The workers end when nothing more can be sent.
            walk.send = None;
            walked
        })
    };
    // Last, so that a folder that may not be written to could be filled,
    // and is as old as the one it was copied from.
    for (dir, meta) in &walk.folders {
        keep_folder_time(dir, meta);
        let _ = fs::set_permissions(dir, meta.permissions());
    }
    if let Some(e) = failed.into_inner().ok().flatten() {
        return Err(e);
    }
    Ok(walked? && !progress.stopped())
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
    copying: &'a Copying<'a>,
    /// Set when a worker failed or was stopped: nothing more is started.
    halt: &'a AtomicBool,
    send: Option<mpsc::SyncSender<Task>>,
    /// The folders that were made or filled, those inside one before it.
    folders: Vec<(PathBuf, fs::Metadata)>,
}

impl Walk<'_> {
    /// False when it was asked to stop.
    fn folder(&mut self, source: &Path, dest: &Path, meta: fs::Metadata) -> io::Result<bool> {
        // In a folder that was not there, nothing is replaced.
        let fresh = match fs::create_dir(dest) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dest.is_dir() => false,
            Err(e) => return Err(e),
        };
        for entry in fs::read_dir(source)? {
            if self.copying.progress.stopped() {
                return Ok(false);
            }
            if self.halt.load(Relaxed) {
                return Ok(true);
            }
            let entry = entry?;
            let (from, to) = (entry.path(), dest.join(entry.file_name()));
            // Asked of the folder that is open, and never follows a link.
            let meta = entry.metadata()?;
            if meta.is_dir() && !meta.is_symlink() {
                if !self.folder(&from, &to, meta)? {
                    return Ok(false);
                }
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
                    if !self.copying.one(&from, &to, &meta, fresh)? {
                        return Ok(false);
                    }
                }
            }
        }
        self.folders.push((dest.to_owned(), meta));
        Ok(true)
    }
}

impl Copying<'_> {
    /// Copies what is not a folder: a file or a link. `fresh` says that
    /// the folder it goes into was made just now, so nothing is there.
    fn one(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        fresh: bool,
    ) -> io::Result<bool> {
        if meta.is_symlink() {
            // A link stays a link to the same place. It is made beside
            // and then takes the place of what is there, so that a link
            // that cannot be made leaves that alone.
            let target = fs::read_link(source)?;
            let (part, ()) = beside(dest, |part| link(&target, part))?;
            self.put_in_place(&part, dest)?;
            Ok(true)
        } else if meta.is_file() {
            self.file(source, dest, meta, fresh)
        } else {
            Err(io::Error::other(
                "it is not a file, a folder or a link, so it cannot be copied",
            ))
        }
    }

    /// Puts the whole copy `part` where `dest` is. A rename in one
    /// folder takes the place of a file at once, so there is never a
    /// moment when neither the old file nor the new one is there.
    fn put_in_place(&self, part: &Path, dest: &Path) -> io::Result<()> {
        fs::rename(part, dest).inspect_err(|_| {
            let _ = fs::remove_file(part);
        })
    }

    /// Copies one file. False when it was asked to stop.
    fn file(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        fresh: bool,
    ) -> io::Result<bool> {
        if self.progress.stopped() {
            return Ok(false);
        }
        // A file that takes the place of another reaches the disk first:
        // else a power cut could leave neither.
        let flush = self.flush_each || (!fresh && fs::symlink_metadata(dest).is_ok());
        let part = match self.by_system(source, dest, meta, flush)? {
            By::Done(part) => part,
            By::Stopped => return Ok(false),
            By::Refused => match self.through(source, dest, meta, flush)? {
                Some(part) => part,
                None => return Ok(false),
            },
        };
        self.put_in_place(&part, dest)?;
        Ok(true)
    }

    /// Copies by opening both files: the way that works everywhere. On
    /// Linux the kernel does the copying. Gives the name of the whole
    /// copy, or none when it was asked to stop.
    fn through(
        &self,
        source: &Path,
        dest: &Path,
        meta: &fs::Metadata,
        flush: bool,
    ) -> io::Result<Option<PathBuf>> {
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
        match self.bytes(&mut read, &mut write, meta.len()) {
            Ok(true) => {}
            Ok(false) => return give_up(write, None),
            Err(e) => return give_up(write, Some(e)),
        }
        // The copy is as old as the file, and may be used as it may.
        if let Ok(modified) = meta.modified() {
            let _ = write.set_modified(modified);
        }
        let _ = write.set_permissions(meta.permissions());
        if flush && let Err(e) = write.sync_all() {
            return give_up(write, Some(e));
        }
        Ok(Some(part))
    }

    /// The bytes of `read` into `write`, a piece at a time, so that the
    /// job can say how far it is and be stopped. `len` is how long the
    /// file said it is: the copy ends there without asking for more.
    fn bytes(&self, read: &mut fs::File, write: &mut fs::File, len: u64) -> io::Result<bool> {
        if len > 0 && self.cloned(read, write) {
            self.progress.bytes.fetch_add(len, Relaxed);
            return Ok(true);
        }
        let mut buffer = Buffer::for_len(len);
        let mut piece = PIECE;
        let mut copied = 0;
        loop {
            if self.progress.stopped() {
                return Ok(false);
            }
            // A file that says it is empty may still have bytes, as
            // those of /proc do: then it is read until none come.
            let want = match len > copied {
                true => piece.min(len - copied),
                false => piece,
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
            if n == piece {
                let took = started.elapsed();
                if took < QUICK {
                    piece = (piece * 2).min(LARGEST_PIECE);
                } else if took > SLOW {
                    piece = (piece / 2).max(PIECE);
                }
            }
        }
    }

    /// Asks the file system to let `write` share the blocks of `read`:
    /// the whole file in one request, and no bytes are copied at all.
    #[cfg(target_os = "linux")]
    fn cloned(&self, read: &fs::File, write: &fs::File) -> bool {
        use std::os::fd::AsRawFd as _;
        if self.no_clone.load(Relaxed) {
            return false;
        }
        // SAFETY: both are open files, and the request takes the number
        // of the file to share with.
        let done = unsafe { libc::ioctl(write.as_raw_fd(), libc::FICLONE as _, read.as_raw_fd()) };
        if done == 0 {
            return true;
        }
        // A file system that cannot, or two of them: so it is for every
        // file of this copy. Anything else is about this file only.
        let why = io::Error::last_os_error().raw_os_error();
        if matches!(
            why,
            Some(libc::EOPNOTSUPP | libc::ENOTTY | libc::EXDEV | libc::ENOSYS)
        ) {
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
        Ok(By::Done(part))
    }

    #[cfg(windows)]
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
        Ok(By::Done(part))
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
    /// The whole copy is under this name.
    Done(PathBuf),
    /// It was asked to stop, and nothing is left of the copy.
    Stopped,
    /// The system has no such way here: it is read and written.
    Refused,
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

/// What bytes are read into and written from, where the kernel does not
/// copy them itself.
struct Buffer(#[cfg_attr(target_os = "linux", allow(dead_code))] Vec<u8>);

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
    #[cfg(target_os = "linux")]
    fn pour(&mut self, read: &mut fs::File, write: &mut fs::File, want: u64) -> io::Result<u64> {
        // From file to file, this is `copy_file_range` in the kernel.
        io::copy(&mut read.take(want), write)
    }

    #[cfg(not(target_os = "linux"))]
    fn pour(&mut self, read: &mut fs::File, write: &mut fs::File, want: u64) -> io::Result<u64> {
        self.through(read, write, want)
    }

    /// As [`Buffer::pour`], through the buffer.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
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
    use std::os::fd::AsRawFd as _;
    // A link is not opened as what it leads to, which may be on another
    // disk: the folder it is in is on this one.
    let on_disk = match fs::symlink_metadata(path)?.is_symlink() {
        true => path.parent().unwrap_or(path),
        false => path,
    };
    let opened = fs::File::open(on_disk)?;
    // SAFETY: `opened` is an open file.
    match unsafe { libc::syncfs(opened.as_raw_fd()) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn flush_disk(_path: &Path) -> io::Result<()> {
    Ok(())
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
        assert!(tree(&at.join("from"), &at.join("to"), &progress, false).unwrap());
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
        assert!(tree(&at.join("from"), &at.join("to"), &progress, false).is_err());
        assert!(at.join("to/a.txt").is_dir());
        // The copy that could not get its name is not left beside it.
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 1);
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
        assert!(tree(&at.join("a.bin"), &at.join("b.bin"), &progress, true).unwrap());
        assert_eq!(fs::read(at.join("b.bin")).unwrap(), large);
        assert_eq!(progress.bytes.load(Relaxed), large.len() as u64);
        let age = |name: &str| fs::metadata(at.join(name)).unwrap().modified().unwrap();
        assert_eq!(age("a.bin"), age("b.bin"));
        assert_eq!(fs::read_dir(at).unwrap().count(), 2);
    }

    #[test]
    fn a_disk_can_be_asked_to_take_all_that_was_written() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        flush_disk(dir.path()).unwrap();
        flush_disk(&dir.path().join("a.txt")).unwrap();
    }
}
