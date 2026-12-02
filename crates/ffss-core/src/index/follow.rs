//! Keeps a table of names in step with the disk: a file that another
//! program made, renamed, wrote to or deleted is in the table a moment
//! later, wherever under the root it is, and no folder has to be on
//! screen for it.
//!
//! A [`Follow`] is a thread that hears from the system which names
//! changed, asks the disk what is there now, and writes that into the
//! table (`change.rs`). What it hears is only ever taken as "look at
//! this name again", never as what happened: so it does not matter in
//! which order the system tells, or whether it tells twice.
//!
//! - **How the system tells.** On Linux each folder is watched by itself
//!   (`inotify.rs`), since nothing there watches a whole disk without
//!   the rights of the administrator. On macOS and Windows the system
//!   watches everything under a folder at once (FSEvents and
//!   `ReadDirectoryChangesW`, through `notify`).
//! - **Nothing is missed between the reading and the watching.** Where
//!   the system watches a whole folder, it is asked to before the table
//!   is built ([`Follow::begin`]), and what it tells meanwhile waits.
//!   Where each folder is watched by itself, a folder that changed since
//!   the table was built is read again once it is watched.
//! - **Changes are taken in together**, a moment after the first of them
//!   and not more often than once a second, so that a program that
//!   writes a thousand files makes the table change a few times.
//! - **The disk is read without the lock on the table**, and the lock is
//!   held only to write what was found: a search or the window waits a
//!   few thousandths of a second at most.
//! - **A folder that was moved is known by its inode** among the folders
//!   that went in the same moment, and keeps its rows.
//!
//! What it cannot do it says ([`Said`]): when the system lost track of
//! what changed the table is to be read again, and when the system
//! does not let it watch every folder (Linux has a limit) the rest is
//! looked at every while instead, which sees names that came and went
//! there but not a file that only grew.
//!
//! Not kept in step: a file that got a second name elsewhere still
//! says it has one until the table is read again, since the system
//! tells of the new name only.

use super::{
    FOLDER, GONE, Index, LINK, NONE, Read1, Table, child_at, disk_of, entry_at, entry_of, os_name,
    seconds,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// What a [`Follow`] tells whoever shows the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// The table changed: what was worked out from it is out of date.
    Changed,
    /// The table is behind and cannot catch up by itself: the system
    /// lost track of what changed, or most of the rows are of names
    /// that are gone. It is to be read again from the disk.
    Stale,
    /// The system does not let every folder be watched. Those that are
    /// not are looked at every while.
    Partly,
}

/// A table that is about to be built and followed: the system was asked
/// to tell what changes from now on.
pub struct Begun {
    root: PathBuf,
    source: Source,
}

/// The thread that keeps a table in step with the disk. It stops when
/// this is dropped.
pub struct Follow {
    stop: Arc<AtomicBool>,
    sure: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// How long changes are waited for before they are taken in, so that
/// those that come together are taken in together.
const SETTLE: Duration = Duration::from_millis(200);

/// The shortest time between two times changes are taken in.
const PAUSE: Duration = Duration::from_secs(1);

/// How long the thread waits to hear something before it looks whether
/// it is to stop.
const IDLE: Duration = Duration::from_millis(250);

/// The shortest time between two looks at the folders that are not
/// watched. A look that took long is followed by a pause fifty times
/// as long, so that looking never takes more than a fiftieth of one
/// core.
const SWEEP_PAUSE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// More names than this to look at in one folder, and the whole folder
/// is read instead.
const MANY: usize = 64;

/// A folder that needs no watch of its own, or cannot be watched at
/// all.
pub(super) const COVERED: i32 = -1;
/// A folder that the system did not let be watched.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) const REFUSED: i32 = -2;

/// Whether a name the system tells is, byte for byte, the name the disk
/// has. Not where names are the same whatever their case: there the
/// folder is read, which gives the names as they are.
const EXACT: bool = cfg!(not(any(target_os = "macos", windows)));

impl Follow {
    /// Asks the system to tell what changes under `root` from now on.
    /// To be called before the table is built, so that nothing that
    /// changes while it is built is missed.
    pub fn begin(root: &Path) -> Begun {
        Begun {
            root: root.to_owned(),
            source: Source::usual(root),
        }
    }

    /// Whether every change is seen as it happens. Not when the system
    /// cannot tell here, lost track, or lets only some folders be
    /// watched: the table is then worth reading again after files were
    /// changed.
    pub fn sure(&self) -> bool {
        self.sure.load(Relaxed)
    }

    /// Stops the thread and waits until it has ended.
    fn end(mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

impl Begun {
    /// Keeps `table`, which was built since, in step with the disk from
    /// now on, and calls `said` on a thread of its own when there is
    /// something to say. `old` is what followed the table before this
    /// one: it is ended first, so that the two do not watch the same
    /// folders at once.
    pub fn follow(
        self,
        table: Arc<Index>,
        old: Option<Follow>,
        said: impl Fn(Said) + Send + 'static,
    ) -> Follow {
        let stop = Arc::new(AtomicBool::new(false));
        let sure = Arc::new(AtomicBool::new(!matches!(self.source, Source::Deaf)));
        let follower = Follower {
            table,
            source: self.source,
            disks: Vec::new(),
            stop: stop.clone(),
            sure: sure.clone(),
            said: Box::new(said),
        };
        // Folders in folders are read one inside the other.
        let thread = std::thread::Builder::new()
            .name("names".into())
            .stack_size(32 << 20)
            .spawn(move || follower.run(old));
        Follow {
            stop,
            sure,
            thread: thread.ok(),
        }
    }

    /// The folder that is to be followed.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// What tells that names changed.
enum Source {
    /// Each folder is watched by itself.
    #[cfg(target_os = "linux")]
    Watches(Box<super::inotify::Inotify>),
    /// The system watches everything under the root. Not how Linux is
    /// followed, where only the tests take this way.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Told(Box<Told>),
    /// Nothing tells here.
    Deaf,
}

impl Source {
    fn usual(root: &Path) -> Source {
        #[cfg(target_os = "linux")]
        {
            let _ = root;
            super::inotify::Inotify::open(None)
                .map_or(Source::Deaf, |watches| Source::Watches(Box::new(watches)))
        }
        #[cfg(not(target_os = "linux"))]
        {
            Told::begin(root).map_or(Source::Deaf, |told| Source::Told(Box::new(told)))
        }
    }

    /// Asks for the folder at `dir` to be watched, before it is read.
    /// What comes back goes to [`Source::settle`] with the folder's row.
    fn watch(&mut self, dir: &Path) -> i32 {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.watch(dir),
            _ => {
                let _ = dir;
                COVERED
            }
        }
    }

    fn settle(&mut self, row: u32, ticket: i32) {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.settle(row, ticket),
            _ => {
                let _ = (row, ticket);
            }
        }
    }

    /// The folder that had the row `old` has the row `new` now.
    fn moved(&mut self, old: u32, new: u32) {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.moved(old, new),
            _ => {
                let _ = (old, new);
            }
        }
    }

    /// Watches the folders of a table that was just built.
    fn cover(&mut self, table: &Index, disks: &[u64], dirty: &mut Dirty, stop: &AtomicBool) {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.cover(table, disks, dirty, stop),
            _ => {
                let _ = (table, disks, dirty, stop);
            }
        }
    }

    /// Waits up to `wait` for the system to tell something, and notes
    /// in `dirty` what is to be looked at.
    fn hear(&mut self, wait: Duration, table: &Index, dirty: &mut Dirty) {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.hear(wait, table, dirty),
            Source::Told(told) => told.hear(wait, table, dirty),
            Source::Deaf => std::thread::sleep(wait),
        }
    }

    /// Whether some folders are not watched.
    fn partly(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.partly(),
            _ => false,
        }
    }

    /// Looks at the folders that are not watched.
    fn sweep(&mut self, table: &Index, dirty: &mut Dirty, stop: &AtomicBool) {
        match self {
            #[cfg(target_os = "linux")]
            Source::Watches(watches) => watches.sweep(table, dirty, stop),
            _ => {
                let _ = (table, dirty, stop);
            }
        }
    }
}

/// What is to be looked at again: names in folders, by the folder's row.
#[derive(Default)]
pub(super) struct Dirty {
    dirs: HashMap<u32, Names>,
    /// The system lost track of what changed.
    pub(super) lost: bool,
}

enum Names {
    Some(HashSet<Vec<u8>>),
    /// The folder is read as a whole.
    All,
}

impl Dirty {
    /// The entry `name` of the folder `dir` is to be looked at.
    pub(super) fn name(&mut self, dir: u32, name: &[u8]) {
        let names = (self.dirs.entry(dir)).or_insert_with(|| Names::Some(HashSet::new()));
        if let Names::Some(some) = names {
            some.insert(name.to_vec());
            if some.len() > MANY || !EXACT {
                *names = Names::All;
            }
        }
    }

    /// The folder `dir` is to be read again.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) fn all(&mut self, dir: u32) {
        self.dirs.insert(dir, Names::All);
    }

    fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }
}

/// The paths the system told of, where it watches everything under a
/// folder (`notify`).
struct Told {
    _watcher: notify::RecommendedWatcher,
    heard: Arc<(std::sync::Mutex<Heard>, std::sync::Condvar)>,
    /// What the paths it tells may begin with: the root as it was
    /// given, and as the system writes it.
    roots: Vec<PathBuf>,
}

#[derive(Default)]
struct Heard {
    paths: HashSet<PathBuf>,
    lost: bool,
}

/// More paths than this that wait, and the table is read again instead.
#[cfg_attr(target_os = "linux", allow(dead_code))]
const HEARD_AT_MOST: usize = 1 << 20;

impl Told {
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    fn begin(root: &Path) -> Option<Told> {
        use notify::Watcher as _;
        let heard = Arc::new((
            std::sync::Mutex::new(Heard::default()),
            std::sync::Condvar::new(),
        ));
        let to = heard.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                // Reading a file changes nothing the table has.
                if event.kind.is_access() {
                    return;
                }
                let Ok(mut heard) = to.0.lock() else { return };
                if event.need_rescan() || heard.paths.len() >= HEARD_AT_MOST {
                    heard.lost = true;
                    heard.paths.clear();
                } else {
                    heard.paths.extend(event.paths);
                }
                to.1.notify_all();
            })
            .ok()?;
        (watcher.watch(root, notify::RecursiveMode::Recursive)).ok()?;
        let mut roots = vec![root.to_owned()];
        if let Ok(real) = std::fs::canonicalize(root)
            && real != root
        {
            roots.push(real);
        }
        Some(Told {
            _watcher: watcher,
            heard,
            roots,
        })
    }

    fn hear(&mut self, wait: Duration, table: &Index, dirty: &mut Dirty) {
        let heard = {
            let Ok(mut heard) = self.heard.0.lock() else {
                return;
            };
            if heard.paths.is_empty() && !heard.lost {
                heard = match self.heard.1.wait_timeout(heard, wait) {
                    Ok((heard, _)) => heard,
                    Err(_) => return,
                };
            }
            std::mem::take(&mut *heard)
        };
        dirty.lost |= heard.lost;
        if heard.paths.is_empty() {
            return;
        }
        let table = table.table();
        for path in heard.paths {
            let Some(below) = self
                .roots
                .iter()
                .find_map(|root| path.strip_prefix(root).ok())
            else {
                continue;
            };
            // The folder it is in is to look at it. Where a folder on
            // the way is not in the table, that one is what is new.
            let mut dir = 0u32;
            let mut parts = below.components().peekable();
            while let Some(part) = parts.next() {
                let name = super::name_bytes(part.as_os_str());
                let next = match parts.peek() {
                    Some(_) => table.find_in(dir, &name),
                    None => None,
                };
                match next {
                    Some(next) if table.flags[next as usize] == FOLDER => dir = next,
                    _ => {
                        dirty.name(dir, &name);
                        break;
                    }
                }
            }
        }
    }
}

/// What the disk says of a folder, beside what the table says.
struct Diff {
    dir: u32,
    path: PathBuf,
    /// When the folder itself was changed.
    own: i64,
    /// The rows of the names that are there no longer.
    gone: Vec<u32>,
    /// The names that are new, and whether each is a folder to read.
    came: Vec<(Read1, bool)>,
    /// The same with what is under them.
    nodes: Vec<Node>,
    /// The rows that say something else than the disk.
    changed: Vec<(u32, Read1)>,
}

/// A name that is new, with what is under it.
struct Node {
    read: Read1,
    below: Below,
    /// What the watching of this folder gave: see [`Source::settle`].
    ticket: i32,
}

enum Below {
    /// A file, or a folder whose entries are not in the table.
    Nothing,
    /// The entries of a new folder, as they were read.
    Read(Vec<Node>),
    /// The folder is the one of this row, moved here.
    Row(u32),
}

/// What looking at a folder came to.
enum Looked {
    Diff(Diff),
    /// The folder is not there: the folder it was in is to look at it.
    Gone(u32, Vec<u8>),
    /// Nothing to do.
    Skip,
}

struct Follower {
    table: Arc<Index>,
    source: Source,
    /// The disks whose folders are in the table: see `disks_under`.
    disks: Vec<u64>,
    stop: Arc<AtomicBool>,
    sure: Arc<AtomicBool>,
    said: Box<dyn Fn(Said) + Send>,
}

impl Follower {
    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    fn run(mut self, old: Option<Follow>) {
        if let Some(old) = old {
            old.end();
        }
        let at = crate::host::read_at(self.table.root());
        let Some(Ok(meta)) = at.map(std::fs::metadata) else {
            self.sure.store(false, Relaxed);
            return;
        };
        self.disks = super::disks_under(self.table.root(), &meta);
        let mut dirty = Dirty::default();
        (self.source).cover(&self.table, &self.disks, &mut dirty, &self.stop);
        let (mut said_partly, mut said_stale) = (false, false);
        // When the oldest change that waits was heard of.
        let mut first: Option<Instant> = None;
        let mut last: Option<Instant> = None;
        let (mut swept, mut sweep_pause) = (Instant::now(), SWEEP_PAUSE);
        while !self.stopped() {
            let now = Instant::now();
            let due = first.map(|first| {
                let settled = first + SETTLE;
                last.map_or(settled, |last| settled.max(last + PAUSE))
            });
            if due.is_none_or(|due| now < due) {
                let wait = due.map_or(IDLE, |due| (due - now).min(IDLE));
                self.source.hear(wait, &self.table, &mut dirty);
            }
            if self.source.partly() {
                if !said_partly {
                    said_partly = true;
                    self.sure.store(false, Relaxed);
                    (self.said)(Said::Partly);
                }
                if swept.elapsed() >= sweep_pause {
                    let began = Instant::now();
                    self.source.sweep(&self.table, &mut dirty, &self.stop);
                    sweep_pause = SWEEP_PAUSE.max(began.elapsed() * 50);
                    swept = Instant::now();
                }
            }
            if std::mem::take(&mut dirty.lost) && !said_stale {
                said_stale = true;
                self.sure.store(false, Relaxed);
                (self.said)(Said::Stale);
            }
            if dirty.is_empty() {
                first = None;
                continue;
            }
            let began = *first.get_or_insert_with(Instant::now);
            let settled = began + SETTLE;
            if Instant::now() < last.map_or(settled, |last| settled.max(last + PAUSE)) {
                continue;
            }
            let changed = self.take_in(&mut dirty);
            // What was put off is taken in with the next.
            first = (!dirty.is_empty()).then(Instant::now);
            last = Some(Instant::now());
            if changed {
                (self.said)(Said::Changed);
            }
            if !said_stale && self.table.table().mostly_gone() {
                said_stale = true;
                (self.said)(Said::Stale);
            }
        }
    }

    /// Looks at all that `dirty` names and writes into the table what
    /// is there now. Whether the table changed.
    fn take_in(&mut self, dirty: &mut Dirty) -> bool {
        let work = std::mem::take(&mut dirty.dirs);
        let mut diffs = Vec::new();
        for (dir, names) in work {
            if self.stopped() {
                return false;
            }
            match self.look(dir, names) {
                Looked::Diff(diff) => diffs.push(diff),
                Looked::Gone(dir, name) => dirty.name(dir, &name),
                Looked::Skip => {}
            }
        }
        // The folders that went, and those under them, by their inode:
        // one of them may be a folder that came, under another name or
        // in another folder.
        let mut went: HashMap<u64, (u32, i64)> = HashMap::new();
        let folder_came = |diff: &Diff| diff.came.iter().any(|(_, into)| *into);
        if diffs.iter().any(folder_came) {
            let table = self.table.table();
            let mut rows: Vec<u32> = (diffs.iter().flat_map(|diff| &diff.gone))
                .copied()
                .collect();
            let mut done = 0;
            while done < rows.len() {
                let row = rows[done];
                let at = row as usize;
                if table.flags[at] == FOLDER && table.count[at] > 0 && table.inode[at] != 0 {
                    went.insert(table.inode[at], (row, table.modified[at]));
                    rows.extend(table.entries(row));
                }
                done += 1;
            }
        }
        for diff in &mut diffs {
            for (read, into) in std::mem::take(&mut diff.came) {
                let name = os_name(&read.name);
                let Some(path) = child_at(&diff.path, &name) else {
                    continue;
                };
                let node = self.read_node(&path, read, into, &mut went);
                diff.nodes.push(node);
            }
        }
        if self.stopped() {
            return false;
        }
        let Some(mut table) = self.table.change(&self.stop) else {
            return false;
        };
        let (mut settled, mut moved) = (Vec::new(), Vec::new());
        let mut any = false;
        // What came before what went: a folder that moved is taken out
        // of the folder it was in before that one goes.
        for diff in &mut diffs {
            table.touch(diff.dir, diff.own);
            for node in std::mem::take(&mut diff.nodes) {
                put(&mut table, diff.dir, node, &mut settled, &mut moved);
                any = true;
            }
            for (row, read) in &diff.changed {
                table.update(*row, read);
                any = true;
            }
        }
        let mut fewer: HashSet<u32> = HashSet::new();
        for (old, _) in &moved {
            fewer.insert(table.parent[*old as usize]);
        }
        for diff in &diffs {
            for row in &diff.gone {
                table.remove(*row);
                any = true;
            }
            if !diff.gone.is_empty() {
                fewer.insert(diff.dir);
            }
        }
        for dir in fewer {
            table.drop_gone(dir);
        }
        drop(table);
        for (row, ticket) in settled {
            self.source.settle(row, ticket);
        }
        for (old, new) in moved {
            self.source.moved(old, new);
        }
        any
    }

    /// Asks the disk about the names `names` of the folder `dir`, and
    /// says where the table differs.
    fn look(&mut self, dir: u32, names: Names) -> Looked {
        let (path, parent, name) = {
            let table = self.table.table();
            let at = dir as usize;
            if at >= table.rows() || table.flags[at] & (FOLDER | LINK | GONE) != FOLDER {
                return Looked::Skip;
            }
            let name = table.name_bytes(dir).to_vec();
            (
                table.read_at(self.table.root(), dir),
                table.parent[at],
                name,
            )
        };
        // The root may be a link to a folder; nothing under it is gone
        // into as one.
        let own = match dir {
            0 => std::fs::metadata(&path),
            _ => std::fs::symlink_metadata(&path),
        };
        let own = match own {
            // The root is read whatever disk it is on: in a Flatpak `/`
            // is the sandbox's, on none.
            Ok(own) if own.is_dir() && (dir == 0 || self.disks.contains(&disk_of(&own))) => own,
            // Another disk is mounted here now.
            Ok(own) if own.is_dir() => return Looked::Skip,
            _ if parent == NONE => return Looked::Skip,
            _ => return Looked::Gone(parent, name),
        };
        let mut seen: Vec<(Read1, bool)> = Vec::new();
        let asked = match names {
            Names::All => {
                let Ok(entries) = std::fs::read_dir(&path) else {
                    return Looked::Skip;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    if let Some((_, meta)) = entry_at(&path, &name, entry.metadata()) {
                        seen.push(entry_of(&path, &name, &meta, &self.disks));
                    }
                }
                None
            }
            Names::Some(names) => {
                for name in &names {
                    let name = os_name(name);
                    let meta = std::fs::symlink_metadata(path.join(&name));
                    if let Some((_, meta)) = entry_at(&path, &name, meta) {
                        seen.push(entry_of(&path, &name, &meta, &self.disks));
                    }
                }
                Some(names)
            }
        };
        let mut diff = Diff {
            dir,
            path,
            own: seconds(own.modified().ok()),
            gone: Vec::new(),
            came: Vec::new(),
            nodes: Vec::new(),
            changed: Vec::new(),
        };
        let table = self.table.table();
        let by_name: HashMap<&[u8], usize> = (seen.iter().enumerate())
            .map(|(at, (read, _))| (&read.name[..], at))
            .collect();
        let mut known = vec![false; seen.len()];
        let mut compare = |row: u32, diff: &mut Diff| match by_name.get(table.name_bytes(row)) {
            Some(at) => {
                known[*at] = true;
                let (read, into) = &seen[*at];
                match differs(&table, row, read) {
                    Differs::Not => {}
                    Differs::Details => diff.changed.push((row, read.clone())),
                    Differs::Another => {
                        diff.gone.push(row);
                        diff.came.push((read.clone(), *into));
                    }
                }
            }
            None => diff.gone.push(row),
        };
        match &asked {
            None => {
                for row in table.entries(dir) {
                    compare(row, &mut diff);
                }
            }
            Some(names) => {
                for name in names {
                    if let Some(row) = table.find_in(dir, name) {
                        compare(row, &mut diff);
                    }
                }
            }
        }
        for (at, (read, into)) in seen.iter().enumerate() {
            if !known[at] {
                diff.came.push((read.clone(), *into));
            }
        }
        Looked::Diff(diff)
    }

    /// Reads what is under the new name `read` at `path`, when it is a
    /// folder: unless it is one of the folders in `went`, moved here.
    fn read_node(
        &mut self,
        path: &Path,
        read: Read1,
        into: bool,
        went: &mut HashMap<u64, (u32, i64)>,
    ) -> Node {
        if !into {
            return Node {
                read,
                below: Below::Nothing,
                ticket: COVERED,
            };
        }
        // The same inode, and changed at the same time: a new folder
        // that was given the inode of one that was deleted has a time
        // of its own.
        if let Some((row, modified)) = went.get(&read.inode).copied()
            && modified == read.modified
        {
            went.remove(&read.inode);
            return Node {
                read,
                below: Below::Row(row),
                ticket: COVERED,
            };
        }
        // Watched before it is read, so that nothing is missed between.
        let ticket = self.source.watch(path);
        let mut below = Vec::new();
        if !self.stopped()
            && let Ok(entries) = std::fs::read_dir(path)
        {
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let (read, into) = entry_of(path, &entry.file_name(), &meta, &self.disks);
                below.push(self.read_node(&entry.path(), read, into, went));
            }
        }
        Node {
            read,
            below: Below::Read(below),
            ticket,
        }
    }
}

/// How a row differs from what the disk says of its name.
enum Differs {
    Not,
    /// It is as large as it was no longer, or was changed since.
    Details,
    /// It is something else under the same name.
    Another,
}

fn differs(table: &Table, row: u32, read: &Read1) -> Differs {
    let at = row as usize;
    let kind = table.flags[at];
    if kind != read.flags || (kind == FOLDER && table.inode[at] != read.inode) {
        return Differs::Another;
    }
    let same = (table.modified[at], table.inode[at]) == (read.modified, read.inode)
        && (kind != 0 || (table.size[at], table.names_of[at]) == (read.size, read.names_of));
    match same {
        true => Differs::Not,
        false => Differs::Details,
    }
}

/// Writes `node` and what is under it into the table, in the folder
/// `dir`.
fn put(
    table: &mut Table,
    dir: u32,
    node: Node,
    settled: &mut Vec<(u32, i32)>,
    moved: &mut Vec<(u32, u32)>,
) {
    match node.below {
        Below::Nothing => {
            table.add(dir, &node.read);
        }
        Below::Row(old) => match table.move_to(old, dir, &node.read) {
            Some(new) => moved.push((old, new)),
            None => {
                table.add(dir, &node.read);
            }
        },
        Below::Read(below) => {
            let Some(row) = table.add(dir, &node.read) else {
                return;
            };
            settled.push((row, node.ticket));
            for node in below {
                put(table, row, node, settled, moved);
            }
        }
    }
}

impl Table {
    /// Whether more rows are of names that are gone than of names that
    /// are there, and so many that it is worth reading the disk again.
    fn mostly_gone(&self) -> bool {
        self.gone > 50_000 && self.gone * 2 > self.rows()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Building;
    use super::*;
    use std::fs;
    use std::sync::Mutex;

    /// A table of a folder with `docs/tax/2026.csv` and `notes.txt` in
    /// it, followed, and what was said so far.
    struct Followed {
        follow: Follow,
        index: Arc<Index>,
        said: Arc<Mutex<Vec<Said>>>,
        dir: tempfile::TempDir,
    }

    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/tax")).unwrap();
        fs::write(at.join("notes.txt"), "12345").unwrap();
        fs::write(at.join("docs/tax/2026.csv"), "1,2,3").unwrap();
        dir
    }

    fn followed_with(dir: tempfile::TempDir, source: impl FnOnce(&Path) -> Source) -> Followed {
        let begun = Begun {
            root: dir.path().to_owned(),
            source: source(dir.path()),
        };
        let index = Arc::new(Index::build(dir.path(), &Building::default()).unwrap());
        let said = Arc::new(Mutex::new(Vec::new()));
        let to = said.clone();
        let follow = begun.follow(index.clone(), None, move |said| {
            to.lock().unwrap().push(said);
        });
        Followed {
            dir,
            index,
            said,
            follow,
        }
    }

    fn followed() -> Followed {
        followed_with(sample(), Source::usual)
    }

    impl Followed {
        fn at(&self, path: &str) -> PathBuf {
            self.dir.path().join(path)
        }

        /// Waits until `is` holds, for as long as a slow machine may
        /// take to tell of a change.
        #[track_caller]
        fn until(&self, what: &str, is: impl Fn(&Index) -> bool) {
            let began = Instant::now();
            while !is(&self.index) {
                assert!(
                    began.elapsed() < Duration::from_secs(30),
                    "the table never said: {what}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn has(&self, path: &str) -> bool {
            self.index.find(&self.at(path)).is_some()
        }

        fn found(&self, text: &str) -> usize {
            (self.index)
                .search(text, 100, &AtomicBool::new(false))
                .total
        }

        /// Gives the system the time to say it watches: a change made
        /// before that is found too, but by another way than is tried.
        fn settled(self) -> Followed {
            fs::write(self.at("ready"), "").unwrap();
            self.until("ready", |index| index.find(&self.at("ready")).is_some());
            self
        }
    }

    #[test]
    fn a_file_made_by_another_program_is_found_a_moment_later() {
        let f = followed().settled();
        assert_eq!(f.found("invoice"), 0);
        fs::write(f.at("docs/tax/Invoice 7.pdf"), "pdf!").unwrap();
        f.until("the invoice is there", |_| f.found("invoice") == 1);
        let row = f.index.find(&f.at("docs/tax/Invoice 7.pdf")).unwrap();
        assert_eq!(f.index.size(row), 4);
        assert_eq!(f.index.size(0), 5 + 5 + 4);
        assert!(f.said.lock().unwrap().contains(&Said::Changed));
        assert!(f.follow.sure());
    }

    #[test]
    fn a_file_that_was_deleted_or_renamed_is_found_no_longer() {
        let f = followed().settled();
        fs::remove_file(f.at("notes.txt")).unwrap();
        fs::rename(f.at("docs/tax/2026.csv"), f.at("docs/tax/old.csv")).unwrap();
        f.until("the notes are gone", |_| !f.has("notes.txt"));
        f.until("the table is renamed", |_| {
            f.has("docs/tax/old.csv") && !f.has("docs/tax/2026.csv")
        });
        assert_eq!(f.found("2026") + f.found("notes"), 0);
        assert_eq!(f.index.size(0), 5);
    }

    #[test]
    fn a_file_that_grows_weighs_more_in_every_folder_above_it() {
        let f = followed().settled();
        fs::write(f.at("docs/tax/2026.csv"), "1,2,3,4,5,6,7,8").unwrap();
        f.until("the folders are larger", |index| index.size(0) == 5 + 15);
        let docs = f.index.find(&f.at("docs")).unwrap();
        assert_eq!(f.index.size(docs), 15);
    }

    #[test]
    fn a_new_folder_is_read_with_all_that_is_in_it_and_followed_too() {
        let f = followed().settled();
        // Made elsewhere and moved in: the system tells of the folder
        // only, not of what is in it.
        let elsewhere = tempfile::tempdir_in(f.dir.path().parent().unwrap()).unwrap();
        fs::create_dir_all(elsewhere.path().join("trip/day 1")).unwrap();
        fs::write(elsewhere.path().join("trip/day 1/beach.jpg"), "jpeg").unwrap();
        fs::rename(elsewhere.path().join("trip"), f.at("trip")).unwrap();
        f.until("the picture is there", |_| f.has("trip/day 1/beach.jpg"));
        // And what is made in it later is told of as well.
        fs::write(f.at("trip/day 1/sunset.jpg"), "jpeg!").unwrap();
        f.until("the sunset is there", |_| f.found("sunset") == 1);
        assert_eq!(f.index.size(f.index.find(&f.at("trip")).unwrap()), 9);
        fs::remove_dir_all(f.at("trip")).unwrap();
        f.until("the trip is gone", |_| !f.has("trip"));
        assert_eq!(f.found("beach") + f.found("sunset") + f.found("day"), 0);
    }

    /// On Linux, where the system tells of both ends of a move at once.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_that_is_moved_keeps_its_rows() {
        let f = followed().settled();
        let row = f.index.find(&f.at("docs/tax/2026.csv")).unwrap();
        fs::create_dir(f.at("kept")).unwrap();
        f.until("kept is there", |_| f.has("kept"));
        fs::rename(f.at("docs"), f.at("kept/papers")).unwrap();
        f.until("docs moved", |_| {
            f.has("kept/papers/tax/2026.csv") && !f.has("docs")
        });
        // The file under it was not read again: it has the row it had.
        assert_eq!(f.index.find(&f.at("kept/papers/tax/2026.csv")), Some(row));
        assert_eq!(f.index.path(row), f.at("kept/papers/tax/2026.csv"));
        // And it is still followed where it is now.
        fs::write(f.at("kept/papers/tax/2027.csv"), "1").unwrap();
        f.until("2027 is there", |_| f.has("kept/papers/tax/2027.csv"));
        assert_eq!(f.index.size(f.index.find(&f.at("kept")).unwrap()), 6);
        // Moved out of a folder that is deleted in the same moment.
        fs::rename(f.at("kept/papers/tax"), f.at("taxes")).unwrap();
        fs::remove_dir_all(f.at("kept")).unwrap();
        f.until("kept is gone", |_| {
            f.has("taxes/2027.csv") && !f.has("kept")
        });
        assert_eq!(f.index.find(&f.at("taxes/2026.csv")), Some(row));
        assert_eq!(f.index.size(0), 5 + 6);
        let fresh = Index::build(f.dir.path(), &Building::default()).unwrap();
        assert_eq!(f.index.len(), fresh.len());
    }

    #[test]
    fn what_changes_while_the_table_is_built_is_not_missed() {
        // Changed after the table was built and before anything
        // follows it.
        let dir = sample();
        let begun = Follow::begin(dir.path());
        let index = Arc::new(Index::build(dir.path(), &Building::default()).unwrap());
        fs::write(dir.path().join("docs/late.txt"), "late").unwrap();
        fs::remove_file(dir.path().join("docs/tax/2026.csv")).unwrap();
        let _follow = begun.follow(index.clone(), None, |_| {});
        let began = Instant::now();
        let caught = |index: &Index| {
            index.find(&dir.path().join("docs/late.txt")).is_some()
                && index.find(&dir.path().join("docs/tax/2026.csv")).is_none()
        };
        while !caught(&index) {
            assert!(began.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn many_changes_at_once_leave_the_table_as_the_disk_is() {
        let f = followed().settled();
        for folder in 0..20 {
            let at = f.at(&format!("build/out {folder}/deep"));
            fs::create_dir_all(&at).unwrap();
            for file in 0..100 {
                fs::write(at.join(format!("part {file}.o")), "object").unwrap();
            }
        }
        for folder in 0..10 {
            fs::remove_dir_all(f.at(&format!("build/out {folder}"))).unwrap();
        }
        for file in 0..50 {
            let at = f.at("build/out 15/deep");
            fs::rename(
                at.join(format!("part {file}.o")),
                at.join(format!("done {file}.o")),
            )
            .unwrap();
        }
        f.until("all parts are counted", |_| {
            f.found("part") == 10 * 100 - 50 && f.found("done") == 50
        });
        let fresh = Index::build(f.dir.path(), &Building::default()).unwrap();
        f.until("the table is as the disk", |index| {
            index.len() == fresh.len() && index.size(0) == fresh.size(0)
        });
    }

    /// The way macOS and Windows tell, tried here on whatever system
    /// the tests run on.
    #[test]
    fn a_system_that_watches_a_whole_folder_is_followed_too() {
        let told = |root: &Path| {
            Told::begin(root).map_or(Source::Deaf, |told| Source::Told(Box::new(told)))
        };
        let f = followed_with(sample(), told).settled();
        fs::create_dir_all(f.at("music/album")).unwrap();
        fs::write(f.at("music/album/song.flac"), "flac").unwrap();
        f.until("the song is there", |_| f.found("song") == 1);
        fs::rename(f.at("music"), f.at("Music")).unwrap();
        f.until("the folder is renamed", |_| {
            f.has("Music/album/song.flac") && !f.has("music")
        });
        fs::remove_file(f.at("notes.txt")).unwrap();
        f.until("the notes are gone", |_| f.found("notes") == 0);
        fs::write(f.at("Music/album/song.flac"), "flac flac").unwrap();
        f.until("the song is longer", |index| index.size(0) == 5 + 9);
        assert!(f.follow.sure());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn folders_the_system_does_not_let_be_watched_are_looked_at_instead() {
        // Room for the root and one folder more.
        let few = |_: &Path| {
            super::super::inotify::Inotify::open(Some(2))
                .map_or(Source::Deaf, |watches| Source::Watches(Box::new(watches)))
        };
        let dir = sample();
        fs::create_dir_all(dir.path().join("docs/tax/more/and more")).unwrap();
        let f = followed_with(dir, few);
        f.until("it says so", |_| {
            f.said.lock().unwrap().contains(&Said::Partly)
        });
        assert!(!f.follow.sure());
        // In a folder that is watched: at once.
        fs::write(f.at("near.txt"), "").unwrap();
        f.until("near is there", |_| f.has("near.txt"));
        // In one that is not: at the next look.
        fs::write(f.at("docs/tax/more/and more/far.txt"), "").unwrap();
        fs::remove_file(f.at("docs/tax/2026.csv")).unwrap();
        f.until("far is there", |_| {
            f.has("docs/tax/more/and more/far.txt") && !f.has("docs/tax/2026.csv")
        });
    }

    #[test]
    fn a_follow_that_is_dropped_stops() {
        let f = followed().settled();
        let Followed {
            dir, index, follow, ..
        } = f;
        follow.end();
        fs::write(dir.path().join("after.txt"), "").unwrap();
        std::thread::sleep(PAUSE + SETTLE * 2);
        assert_eq!(index.find(&dir.path().join("after.txt")), None);
    }
}
