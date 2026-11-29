//! How Linux tells that names changed: each folder of the table is
//! watched by itself (inotify), since watching a whole disk at once
//! (fanotify) is for the administrator only.
//!
//! The system gives each watched folder a number, and says with that
//! number and a name what changed in it. A watch stays with its folder
//! when the folder is renamed or moved, so the numbers are kept by the
//! row of the folder, not by its path.
//!
//! - **The system only lets a user watch so many folders**
//!   (`fs.inotify.max_user_watches`, by default a share of the memory),
//!   for all their programs together. No more than half of that is
//!   taken here, so that other programs keep theirs. The folders of a
//!   table are watched in the order of its rows, those nearest the root
//!   first.
//! - **The folders that are not watched are looked at every while**
//!   ([`Inotify::sweep`]): a folder says when a name came to it or went
//!   from it last, and one that says another time than the table is
//!   read again.
//! - **A folder is watched after the table was built**, so one that
//!   changed since is read again: that is each whose time is not the
//!   one the table has, or is as late as the building.

use super::follow::{COVERED, Dirty, REFUSED};
use super::{FOLDER, GONE, Index, NONE, disk_of, seconds};
use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

/// What is told of a watched folder: names that came, went, were
/// renamed or written to, and whose details changed. Only a folder is
/// watched, never what a link leads to, and nothing is told of a file
/// that was deleted while a program still has it open.
const MASK: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_MODIFY
    | libc::IN_CLOSE_WRITE
    | libc::IN_ATTRIB
    | libc::IN_ONLYDIR
    | libc::IN_DONT_FOLLOW
    | libc::IN_EXCL_UNLINK;

/// How many folders all the tables of this program watch together.
static WATCHES: AtomicUsize = AtomicUsize::new(0);

/// More changes than this that wait to be looked at, and the table is
/// read again instead.
const WAITING_AT_MOST: usize = 1 << 20;

pub(super) struct Inotify {
    fd: OwnedFd,
    /// The row of the folder each watch is of, or `NONE` while the
    /// folder has no row yet.
    row_of: HashMap<i32, u32>,
    /// The watch of each folder, by its row.
    wd_of: HashMap<u32, i32>,
    /// The rows of the folders that are not watched.
    unwatched: Vec<u32>,
    /// What the system told and was not looked at yet: the watch and
    /// the name, which is empty for the folder itself.
    told: Vec<(i32, Vec<u8>)>,
    /// The system told less than happened.
    lost: bool,
    /// The system said that no more folders can be watched.
    full: bool,
    /// How many folders this program may watch in all.
    allowed: usize,
    /// How many this table may watch, where a test says so.
    at_most: Option<usize>,
    /// How often a watch was asked for.
    asked: usize,
    /// When the folders that are not watched were looked at last, in
    /// seconds since 1970.
    swept: i64,
    buffer: Vec<u8>,
}

impl Inotify {
    /// None where the system has no such thing, or no more of it.
    pub(super) fn open(at_most: Option<usize>) -> Option<Inotify> {
        // SAFETY: the call takes no pointer.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // Half of what the user may watch, for their other programs.
        let allowed = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches")
            .ok()
            .and_then(|text| text.trim().parse::<usize>().ok())
            .map_or(usize::MAX, |most| most / 2);
        Some(Inotify {
            // SAFETY: the descriptor was just made and is nobody else's.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            row_of: HashMap::new(),
            wd_of: HashMap::new(),
            unwatched: Vec::new(),
            told: Vec::new(),
            lost: false,
            full: false,
            allowed,
            at_most,
            asked: 0,
            swept: seconds(Some(SystemTime::now())),
            buffer: vec![0; 1 << 16],
        })
    }

    /// Watches the folder at `dir`. Gives the number of the watch, or
    /// `REFUSED` when no more folders can be watched, or `COVERED` when
    /// this one cannot be: it is not there, or may not be read.
    pub(super) fn watch(&mut self, dir: &Path) -> i32 {
        // While many folders are watched one after the other, what the
        // system tells meanwhile is taken from it: it only keeps so
        // much.
        self.asked += 1;
        if self.asked.is_multiple_of(256) {
            self.take();
        }
        let room = (self.at_most).is_none_or(|at_most| self.row_of.len() < at_most);
        if self.full || !room || WATCHES.load(Relaxed) >= self.allowed {
            return REFUSED;
        }
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return COVERED;
        };
        // SAFETY: `path` is a string that ends in a zero and lives
        // through the call.
        let wd = unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), MASK) };
        if wd < 0 {
            return match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::ENOSPC) => {
                    self.full = true;
                    REFUSED
                }
                _ => COVERED,
            };
        }
        if let std::collections::hash_map::Entry::Vacant(new) = self.row_of.entry(wd) {
            new.insert(NONE);
            WATCHES.fetch_add(1, Relaxed);
        }
        wd
    }

    /// The folder that `watch` gave `ticket` for has the row `row`.
    pub(super) fn settle(&mut self, row: u32, ticket: i32) {
        match ticket {
            REFUSED => self.unwatched.push(row),
            wd if wd >= 0 => {
                // The folder of this watch may have had another row.
                if let Some(old) = self.row_of.insert(wd, row)
                    && self.wd_of.get(&old) == Some(&wd)
                {
                    self.wd_of.remove(&old);
                }
                self.wd_of.insert(row, wd);
            }
            _ => {}
        }
    }

    /// The folder that had the row `old` has the row `new` now.
    pub(super) fn moved(&mut self, old: u32, new: u32) {
        if let Some(wd) = self.wd_of.remove(&old) {
            self.row_of.insert(wd, new);
            self.wd_of.insert(new, wd);
        } else if let Some(row) = self.unwatched.iter_mut().find(|row| **row == old) {
            *row = new;
        }
    }

    /// Whether some folders are not watched.
    pub(super) fn partly(&self) -> bool {
        !self.unwatched.is_empty()
    }

    fn unwatch(&mut self, wd: i32) {
        // SAFETY: the call takes no pointer. The system says that the
        // watch is over, and it is forgotten then.
        unsafe { libc::inotify_rm_watch(self.fd.as_raw_fd(), wd) };
    }

    fn forget(&mut self, wd: i32) {
        if let Some(row) = self.row_of.remove(&wd) {
            WATCHES.fetch_sub(1, Relaxed);
            if self.wd_of.get(&row) == Some(&wd) {
                self.wd_of.remove(&row);
            }
        }
    }

    /// Takes from the system what it has to tell, without waiting.
    fn take(&mut self) {
        let header = std::mem::size_of::<libc::inotify_event>();
        loop {
            // SAFETY: the buffer is as long as the call is told.
            let read = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    self.buffer.as_mut_ptr().cast(),
                    self.buffer.len(),
                )
            };
            let Ok(read) = usize::try_from(read) else {
                return;
            };
            if read == 0 {
                return;
            }
            let mut at = 0;
            while at + header <= read {
                // SAFETY: that many bytes are there; they need not lie
                // where such a value usually has to.
                let event: libc::inotify_event =
                    unsafe { std::ptr::read_unaligned(self.buffer.as_ptr().add(at).cast()) };
                let name = at + header..at + header + event.len as usize;
                if name.end > read {
                    break;
                }
                at = name.end;
                if event.mask & libc::IN_Q_OVERFLOW != 0 {
                    self.lost = true;
                    continue;
                }
                if event.mask & libc::IN_IGNORED != 0 {
                    self.forget(event.wd);
                    continue;
                }
                // The name is filled up with zeros.
                let name = &self.buffer[name];
                let end = name
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(name.len());
                self.told.push((event.wd, name[..end].to_vec()));
            }
            if self.told.len() > WAITING_AT_MOST {
                self.told.clear();
                self.lost = true;
            }
        }
    }

    /// Waits up to `wait` for the system to tell something, and notes in
    /// `dirty` which names are to be looked at.
    pub(super) fn hear(&mut self, wait: Duration, index: &Index, dirty: &mut Dirty) {
        if self.told.is_empty() && !self.lost {
            let mut fd = libc::pollfd {
                fd: self.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let wait = i32::try_from(wait.as_millis()).unwrap_or(i32::MAX);
            // SAFETY: one descriptor is asked about, and one is given.
            unsafe { libc::poll(&mut fd, 1, wait) };
        }
        self.take();
        dirty.lost |= std::mem::take(&mut self.lost);
        if self.told.is_empty() {
            return;
        }
        let mut over = Vec::new();
        {
            let table = index.table();
            for (wd, name) in self.told.drain(..) {
                let Some(row) = self.row_of.get(&wd).copied() else {
                    continue;
                };
                let at = row as usize;
                if row == NONE || at >= table.rows() {
                    continue;
                }
                // A folder that was moved out of the table: nothing in
                // it is followed any longer.
                if table.flags[at] & GONE != 0 {
                    over.push(wd);
                } else if !name.is_empty() {
                    dirty.name(row, &name);
                } else if table.parent[at] != NONE {
                    dirty.name(table.parent[at], table.name_bytes(row));
                }
            }
        }
        over.sort_unstable();
        over.dedup();
        for wd in over {
            self.unwatch(wd);
        }
    }

    /// Watches the folders of a table that was just built, in the order
    /// of its rows, and notes in `dirty` those that changed since they
    /// were read.
    pub(super) fn cover(
        &mut self,
        index: &Index,
        disks: &[u64],
        dirty: &mut Dirty,
        stop: &AtomicBool,
    ) {
        let built = seconds(Some(index.built()));
        let mut from = 0;
        while !stop.load(Relaxed) {
            // A few thousand rows at a time, so that the table is not
            // held while the disk is asked.
            let mut some = Vec::new();
            {
                let table = index.table();
                if from >= table.rows() {
                    break;
                }
                let to = table.rows().min(from + 4096);
                for row in from..to {
                    if table.flags[row] == FOLDER {
                        let path = table.path(index.root(), row as u32);
                        some.push((row as u32, path, table.modified[row]));
                    }
                }
                from = to;
            }
            for (row, path, modified) in some {
                let ticket = self.watch(&path);
                let meta = match row {
                    0 => std::fs::metadata(&path),
                    _ => std::fs::symlink_metadata(&path),
                };
                match meta {
                    Ok(meta) if meta.is_dir() && disks.contains(&disk_of(&meta)) => {
                        self.settle(row, ticket);
                        let now = seconds(meta.modified().ok());
                        if now != modified || now >= built - 1 {
                            dirty.all(row);
                        }
                    }
                    // It is not there any more, which the folder it was
                    // in tells; or another disk is mounted here.
                    _ if ticket >= 0 => self.unwatch(ticket),
                    _ => {}
                }
            }
        }
    }

    /// Looks at each folder that is not watched, and notes in `dirty`
    /// those that say another time than the table has, or a time since
    /// the look before.
    pub(super) fn sweep(&mut self, index: &Index, dirty: &mut Dirty, stop: &AtomicBool) {
        let began = seconds(Some(SystemTime::now()));
        let rows = std::mem::take(&mut self.unwatched);
        let mut kept = Vec::with_capacity(rows.len());
        for rows in rows.chunks(4096) {
            if stop.load(Relaxed) {
                kept.extend_from_slice(rows);
                continue;
            }
            let some: Vec<_> = {
                let table = index.table();
                (rows.iter())
                    .filter(|row| table.flags[**row as usize] == FOLDER)
                    .map(|row| {
                        let path = table.path(index.root(), *row);
                        (*row, path, table.modified[*row as usize])
                    })
                    .collect()
            };
            for (row, path, modified) in some {
                kept.push(row);
                let meta = match row {
                    0 => std::fs::metadata(&path),
                    _ => std::fs::symlink_metadata(&path),
                };
                if let Ok(meta) = meta
                    && meta.is_dir()
                {
                    let now = seconds(meta.modified().ok());
                    if now != modified || now >= self.swept - 2 {
                        dirty.all(row);
                    }
                }
            }
        }
        self.unwatched = kept;
        self.swept = began;
    }
}

impl Drop for Inotify {
    fn drop(&mut self) {
        // Closing ends every watch.
        WATCHES.fetch_sub(self.row_of.len(), Relaxed);
    }
}
