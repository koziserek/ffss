//! Files kept aside so that a change which would lose them can be
//! undone: the file that a copy or a move replaces, and the copies that
//! an undo takes away again.
//!
//! A file is kept by giving it a name in a hidden folder on the disk it
//! is on already, so nothing is copied and it costs no time. Undo and
//! Redo then only rename: out of that folder and into it.
//!
//! Where the kept files are:
//!
//! - on the disk of the user's data folder, in `ffss/kept` there
//!   (`~/.local/share/ffss/kept` on Linux);
//! - on another disk, in `.ffss-kept-<user>` at the top of it, where
//!   the trash of that disk is too;
//! - nowhere, on a disk of another machine, and on a disk at whose top
//!   no folder can be made. What is replaced there is gone, as it was
//!   before there were kept files, and the change cannot be undone.
//!
//! Each run of the app keeps its files in a folder of its own, and
//! holds a lock on a file beside it for as long as it runs. A run that
//! starts later finds the folders whose lock nobody holds and takes
//! them away ([`sweep`]): the history of changes starts empty with each
//! run, so nothing could ask for those files again. When the user has
//! the history kept for the next run ([`crate::journal`]), the runs it
//! needs the files of are named in a list ([`spare`]) that the sweep
//! leaves alone, and the next run goes on using them ([`adopt`]).
//!
//! The kept files of one disk take no more room than the user allows
//! ([`Limits`]). [`usage`] says how much they take, and
//! [`History::make_room`](crate::history::History::make_room) chooses
//! the changes that give theirs up when it is too much.
//!
//! A [`Keeper`] goes along with one job. It notes what the job did
//! ([`Effect`]) as it does it, and says at the end which job takes all
//! of that back ([`Keeper::undo`]): one [`Job::Restore`], the list of
//! renames that puts every path back, the last change first.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::ops::Job;

/// Where files are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Root {
    /// On each disk, as the top of this file says.
    Auto,
    /// Nothing is kept: what is replaced is gone.
    Off,
    /// All in this folder, whatever disk a file is on. A file on
    /// another disk than the folder is not kept. For tests.
    At(PathBuf),
}

static ROOT: RwLock<Option<Root>> = RwLock::new(None);

/// Says where files are kept from now on, for the whole program.
/// Until it is said, nothing is kept: a program that runs one job for
/// another, as the administrator, or a test, leaves no files behind.
pub fn set_root(root: Root) {
    if let Ok(mut now) = ROOT.write() {
        *now = Some(root);
    }
}

fn root() -> Root {
    let set = ROOT.read().ok().and_then(|root| root.clone());
    set.unwrap_or_else(|| {
        // The tests of this crate keep nothing in the folders of
        // whoever runs them.
        if cfg!(test) {
            Root::At(test_folder())
        } else {
            Root::Off
        }
    })
}

/// A folder for the kept files of this crate's tests, which is taken
/// away when the tests are over.
#[allow(unsafe_code)]
fn test_folder() -> PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            #[cfg(unix)]
            {
                extern "C" fn tidy() {
                    if let Some(folder) = FOLDER.get() {
                        let _ = fs::remove_dir_all(folder);
                    }
                }
                // SAFETY: `tidy` takes nothing, gives nothing and does
                // not unwind.
                unsafe { libc::atexit(tidy) };
            }
            std::env::temp_dir().join(format!("ffss-kept-test-{}", std::process::id()))
        })
        .clone()
}

/// The folder of the user's data that the kept files and the notes on
/// them are in.
fn home_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let data = if cfg!(windows) {
        PathBuf::from(var("LOCALAPPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Application Support")
    } else {
        match var("XDG_DATA_HOME") {
            Some(dir) => PathBuf::from(dir),
            None => PathBuf::from(var("HOME")?).join(".local/share"),
        }
    };
    Some(data.join("ffss").join("kept"))
}

/// This run of the program among the runs that keep files.
struct Run {
    /// The name of its folders: no two runs have the same.
    id: String,
    /// The folder of the user's data that the notes are in.
    home: PathBuf,
    /// Held for as long as the program runs: that is how a later run
    /// knows that this one is over.
    _lock: fs::File,
}

fn lock_of(home: &Path, id: &str) -> PathBuf {
    home.join(format!("{id}.lock"))
}

/// The list of the folders a run keeps files in, one in a line.
fn list_of(home: &Path, id: &str) -> PathBuf {
    home.join(format!("{id}.dirs"))
}

fn run() -> Option<&'static Run> {
    static RUN: OnceLock<Option<Run>> = OnceLock::new();
    RUN.get_or_init(|| {
        let home = home_folder()?;
        fs::create_dir_all(&home).ok()?;
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!("{}-{since:x}", std::process::id());
        let lock = fs::File::create(lock_of(&home, &id)).ok()?;
        lock.try_lock().ok()?;
        Some(Run {
            id,
            home,
            _lock: lock,
        })
    })
    .as_ref()
}

/// Takes away what earlier runs of the program kept and no longer
/// need, since they are over. Meant for a thread of its own, once, when
/// the program starts.
pub fn sweep() {
    if root() != Root::Auto {
        return;
    }
    let Some(run) = run() else {
        return;
    };
    let Ok(entries) = fs::read_dir(&run.home) else {
        return;
    };
    let spared = spared(&run.home);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".lock")) else {
            continue;
        };
        if id == run.id || spared.iter().any(|run| run == id) {
            continue;
        }
        // A run that is not over holds the lock.
        let Ok(lock) = fs::File::open(entry.path()) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        let list = list_of(&run.home, id);
        for dir in fs::read_to_string(&list).unwrap_or_default().lines() {
            let dir = Path::new(dir);
            // Only ever a folder that is named as this run names its
            // own: a list that was changed takes nothing else away.
            if dir.file_name().and_then(|n| n.to_str()) == Some(id) {
                let _ = fs::remove_dir_all(dir);
                // The folder of all runs on that disk, once it is empty.
                if let Some(above) = dir.parent().filter(|above| *above != run.home) {
                    let _ = fs::remove_dir(above);
                }
            }
        }
        let _ = fs::remove_file(&list);
        // Let go of first: Windows takes no file away that is open.
        drop(lock);
        let _ = fs::remove_file(entry.path());
    }
}

/// The folder that the notes on the kept files are in, and the history
/// when it is kept from one run to the next: a folder of the user's
/// data, or the one folder that a test keeps everything in.
pub fn home() -> Option<PathBuf> {
    match root() {
        Root::Auto => run().map(|run| run.home.clone()),
        Root::At(all) => fs::create_dir_all(&all).is_ok().then_some(all),
        Root::Off => None,
    }
}

/// The list of the runs that [`sweep`] leaves alone though they are
/// over, one in a line.
fn spared_list(home: &Path) -> PathBuf {
    home.join("spared")
}

fn spared(home: &Path) -> Vec<String> {
    let list = fs::read_to_string(spared_list(home)).unwrap_or_default();
    list.lines().map(str::to_owned).collect()
}

/// The runs of earlier whose kept files this run goes on using.
static ADOPTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// This run and the runs before it whose kept files it goes on using:
/// what a history that is kept for the next run has to name.
pub fn runs() -> Vec<String> {
    let mut runs: Vec<String> = match root() {
        Root::Auto => run().map(|run| run.id.clone()).into_iter().collect(),
        _ => Vec::new(),
    };
    runs.extend(ADOPTED.lock().map(|a| a.clone()).unwrap_or_default());
    runs
}

/// Says which runs a later run leaves the kept files of, though the
/// runs are over: those that a kept history still needs. None spares
/// nothing.
pub fn spare(runs: &[String]) {
    let Some(home) = home() else {
        return;
    };
    let _ = match runs.is_empty() {
        true => fs::remove_file(spared_list(&home)),
        false => fs::write(spared_list(&home), runs.join("\n") + "\n"),
    };
}

/// Goes on using the kept files of these earlier runs, for a history
/// read from the last run: they count as kept by this one from now on.
/// A run that has nothing kept any more is left to [`sweep`].
pub fn adopt(runs: &[String]) {
    let Some(home) = home() else {
        return;
    };
    for id in runs {
        // The name of a run, and nothing that leads elsewhere.
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            continue;
        }
        let list = fs::read_to_string(list_of(&home, id)).unwrap_or_default();
        let has_some = |dir: &&Path| {
            dir.file_name().and_then(|n| n.to_str()) == Some(id)
                && fs::read_dir(dir).is_ok_and(|mut inside| inside.next().is_some())
        };
        let dirs: Vec<PathBuf> = (list.lines().map(Path::new))
            .filter(has_some)
            .map(Path::to_owned)
            .collect();
        if dirs.is_empty() {
            continue;
        }
        if let (Ok(mut all), Ok(mut adopted)) = (FOLDERS.lock(), ADOPTED.lock()) {
            if !adopted.contains(id) {
                adopted.push(id.clone());
            }
            for dir in dirs {
                if !all.contains(&dir) {
                    all.push(dir);
                }
            }
        }
    }
}

/// How much room the kept files of one disk may take. They are let go
/// of, the oldest first, when they take more than either of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// So many gigabytes. None is no limit.
    pub gigabytes: Option<u32>,
    /// So many hundredths of the room that is free on the disk, the
    /// kept files counted as free. None is no limit.
    pub percent: Option<u8>,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            gigabytes: Some(5),
            percent: Some(10),
        }
    }
}

impl Limits {
    /// How many bytes the kept files may take on a disk where they
    /// take `used` now and `free` are free. None when there is no
    /// limit.
    pub fn allowed(&self, used: u64, free: Option<u64>) -> Option<u64> {
        let by_size = self.gigabytes.map(|gb| u64::from(gb) << 30);
        let by_share = self.percent.zip(free).map(|(percent, free)| {
            let room = u128::from(free) + u128::from(used);
            (room * u128::from(percent.min(100)) / 100) as u64
        });
        match (by_size, by_share) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (one, other) => one.or(other),
        }
    }
}

/// The folders this program keeps files in, one for each disk it kept
/// something on.
static FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Whether this program has kept anything yet.
pub fn any() -> bool {
    !folders().is_empty()
}

fn folders() -> Vec<PathBuf> {
    FOLDERS.lock().map(|f| f.clone()).unwrap_or_default()
}

/// The kept files of one disk, and the room they take.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    /// The folder they are in.
    pub folder: PathBuf,
    /// The top of the disk, to name the disk by.
    pub disk: PathBuf,
    /// The bytes of all of them.
    pub bytes: u64,
    /// The bytes that are free on the disk, when the system says.
    pub free: Option<u64>,
    /// The bytes of each kept thing, by the folder of its own that it
    /// is in.
    pub slots: HashMap<PathBuf, u64>,
}

/// How much room the kept files of this program take on each disk. It
/// reads the folders they are in, so it is meant for a thread of its
/// own.
pub fn usage() -> Vec<Usage> {
    let mut all = Vec::new();
    for folder in folders() {
        let mut usage = Usage {
            disk: top_of(&folder).unwrap_or_else(|| folder.clone()),
            free: crate::disks::space(&folder).map(|space| space.free),
            folder,
            ..Usage::default()
        };
        for slot in fs::read_dir(&usage.folder).into_iter().flatten().flatten() {
            let bytes = bytes_under(&slot.path());
            usage.bytes += bytes;
            usage.slots.insert(slot.path(), bytes);
        }
        all.push(usage);
    }
    all
}

/// The bytes of the file at `path`, or of all files under the folder
/// there.
fn bytes_under(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let inside = fs::read_dir(path).into_iter().flatten().flatten();
    inside.map(|entry| bytes_under(&entry.path())).sum()
}

/// The folder of its own that the kept thing at `path` is in, when
/// `path` is among the kept files of this program.
pub fn slot_of(path: &Path) -> Option<PathBuf> {
    folders().into_iter().find_map(|folder| {
        let inside = path.strip_prefix(&folder).ok()?;
        Some(folder.join(inside.components().next()?))
    })
}

/// Takes these kept things away for good, each named by the folder of
/// its own ([`slot_of`]). Anything else is left alone. Meant for a
/// thread of its own.
pub fn free(slots: &[PathBuf]) {
    for slot in slots {
        if slot_of(slot).as_ref() == Some(slot) {
            let _ = fs::remove_dir_all(slot);
        }
    }
}

/// What tells one disk from another for a folder on it.
#[cfg(unix)]
fn disk_of(dir: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(dir).ok().map(|meta| meta.dev())
}

#[cfg(not(unix))]
fn disk_of(dir: &Path) -> Option<std::ffi::OsString> {
    match dir.components().next()? {
        std::path::Component::Prefix(disk) => Some(disk.as_os_str().to_ascii_uppercase()),
        _ => None,
    }
}

/// The topmost folder of the disk that the folder `dir` is on.
#[cfg(unix)]
fn top_of(dir: &Path) -> Option<PathBuf> {
    let disk = disk_of(dir)?;
    let mut top = fs::canonicalize(dir).ok()?;
    while let Some(above) = top.parent() {
        if disk_of(above) != Some(disk) {
            break;
        }
        top = above.to_owned();
    }
    Some(top)
}

#[cfg(not(unix))]
fn top_of(dir: &Path) -> Option<PathBuf> {
    let mut parts = dir.components();
    match (parts.next()?, parts.next()?) {
        (disk @ std::path::Component::Prefix(_), root @ std::path::Component::RootDir) => {
            Some(PathBuf::from(disk.as_os_str()).join(root.as_os_str()))
        }
        _ => None,
    }
}

/// The name of the folder at the top of a disk that this user's kept
/// files are in.
fn folder_name() -> String {
    #[cfg(unix)]
    let user = rustix::process::getuid().as_raw().to_string();
    #[cfg(not(unix))]
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_owned());
    format!(".ffss-kept-{user}")
}

/// Makes the folder this run keeps files in on the disk of `dir`, and
/// notes it for the run that takes it away.
fn make_folder(run: &Run, dir: &Path) -> Option<PathBuf> {
    if crate::places::is_remote(dir) {
        return None;
    }
    let on_home_disk = disk_of(dir).is_some() && disk_of(dir) == disk_of(&run.home);
    let all = match on_home_disk {
        true => run.home.clone(),
        false => {
            let all = top_of(dir)?.join(folder_name());
            if fs::create_dir(&all).is_ok() {
                // Nobody else has anything to look for in it.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&all, fs::Permissions::from_mode(0o700));
                }
            }
            // Where everybody can write, somebody else can have made it
            // to see what is kept, or have it lead elsewhere.
            if !is_mine(&all) {
                return None;
            }
            all
        }
    };
    let folder = all.join(&run.id);
    // The note comes first: a folder that is not noted is never taken
    // away. One that cannot be noted as text is not made.
    let line = format!("{}\n", folder.to_str()?);
    let mut list = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(list_of(&run.home, &run.id))
        .ok()?;
    list.write_all(line.as_bytes()).ok()?;
    fs::create_dir_all(&folder).ok()?;
    // A file here may be one that only the folder it was in kept from
    // others.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o700));
    }
    Some(folder)
}

/// Whether `path` is a folder, and no link to one, that belongs to this
/// user or to the system. A disk that knows no owners says the system.
fn is_mine(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let me = rustix::process::geteuid().as_raw();
        meta.is_dir() && (meta.uid() == me || meta.uid() == 0)
    }
    #[cfg(not(unix))]
    meta.is_dir()
}

/// One thing a job did, as far as taking it back goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Something is at this path that was not there before.
    Made(PathBuf),
    /// What was at the first path is at the second.
    Moved(PathBuf, PathBuf),
}

/// A file that was kept, until what replaces it is in its place.
#[derive(Debug)]
pub(crate) struct Kept {
    was: PathBuf,
    slot: PathBuf,
    /// Whether it is still at `was` too, under its old name.
    linked: bool,
}

/// Keeps the files that one job would lose, and notes what the job
/// did, so that all of it can be taken back.
#[derive(Debug)]
pub(crate) struct Keeper {
    root: Root,
    /// The folder files are kept in for each disk asked about so far,
    /// or that there is none.
    #[cfg(unix)]
    folders: Mutex<HashMap<u64, Option<PathBuf>>>,
    #[cfg(not(unix))]
    folders: Mutex<HashMap<std::ffi::OsString, Option<PathBuf>>>,
    effects: Mutex<Vec<Effect>>,
    /// Set when the job lost something or did something that is not
    /// noted: then it cannot be taken back.
    lost: AtomicBool,
}

/// Counts the kept files of this program, so that each has a place of
/// its own.
static NEXT: AtomicU64 = AtomicU64::new(1);

impl Keeper {
    /// One that keeps files where the program is set to keep them.
    pub(crate) fn new() -> Keeper {
        Keeper::with(root())
    }

    /// One that keeps nothing and notes nothing.
    pub(crate) fn off() -> Keeper {
        Keeper::with(Root::Off)
    }

    pub(crate) fn with(root: Root) -> Keeper {
        Keeper {
            root,
            folders: Mutex::new(HashMap::new()),
            effects: Mutex::new(Vec::new()),
            lost: AtomicBool::new(false),
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.root != Root::Off
    }

    /// The folder that files of the folder `dir` are kept in.
    fn folder_for(&self, dir: &Path) -> Option<PathBuf> {
        let disk = disk_of(dir)?;
        let mut folders = self.folders.lock().ok()?;
        if let Some(known) = folders.get(&disk) {
            return known.clone();
        }
        let folder = match &self.root {
            Root::Off => None,
            Root::At(all) => {
                let folder = all.join("kept");
                fs::create_dir_all(&folder).ok().map(|()| folder)
            }
            Root::Auto => run().and_then(|run| make_folder(run, dir)),
        };
        folders.insert(disk, folder.clone());
        if let (Some(folder), Ok(mut all)) = (&folder, FOLDERS.lock())
            && !all.contains(folder)
        {
            all.push(folder.clone());
        }
        folder
    }

    /// A free place to keep what is at `path`: its own name, in a new
    /// folder of its own among the kept files of its disk.
    fn slot(&self, path: &Path) -> Option<PathBuf> {
        let folder = self.folder_for(path.parent()?)?;
        let slot = folder.join(NEXT.fetch_add(1, Relaxed).to_string());
        fs::create_dir(&slot).ok()?;
        Some(slot.join(path.file_name()?))
    }

    /// Keeps the file or link at `path`, which is about to be replaced.
    /// It stays where it is too, where the disk can give a file two
    /// names, so that there is no moment without it: what replaces it
    /// then takes the name over. Call [`Keeper::replaced`] once that is
    /// done, or [`Keeper::give_back`] when it failed.
    ///
    /// None when nothing is kept: the job then cannot be undone.
    pub(crate) fn keep(&self, path: &Path) -> Option<Kept> {
        if !self.is_on() {
            return None;
        }
        // A folder is never replaced by a file: that fails by itself.
        if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
            return None;
        }
        let kept = self.slot(path).and_then(|slot| {
            let linked = fs::hard_link(path, &slot).is_ok();
            (linked || fs::rename(path, &slot).is_ok()).then(|| Kept {
                was: path.to_owned(),
                slot,
                linked,
            })
        });
        if kept.is_none() {
            self.lose();
        }
        kept
    }

    /// Notes that what `kept` stands for was replaced by something
    /// new.
    pub(crate) fn replaced(&self, kept: Kept) {
        let was = kept.was.clone();
        self.set_aside(kept);
        self.note(Effect::Made(was));
    }

    /// Notes that what `kept` stands for is among the kept files only,
    /// and no longer where it was.
    pub(crate) fn set_aside(&self, kept: Kept) {
        self.note(Effect::Moved(kept.was, kept.slot));
    }

    /// Undoes [`Keeper::keep`], after what was to replace the file did
    /// not arrive.
    pub(crate) fn give_back(&self, kept: Kept) {
        let _ = match kept.linked {
            true => fs::remove_file(&kept.slot),
            false => fs::rename(&kept.slot, &kept.was),
        };
        if let Some(folder) = kept.slot.parent() {
            let _ = fs::remove_dir(folder);
        }
    }

    /// Notes that something new is at `path`.
    pub(crate) fn made(&self, path: &Path) {
        if self.is_on() {
            self.note(Effect::Made(path.to_owned()));
        }
    }

    /// Notes that what was at `from` is at `to`.
    pub(crate) fn moved(&self, from: &Path, to: &Path) {
        if self.is_on() {
            self.note(Effect::Moved(from.to_owned(), to.to_owned()));
        }
    }

    /// Notes that what was made at `to` came from `from`, which is gone
    /// since: a move to another disk, which is a copy first.
    pub(crate) fn made_is_moved(&self, from: &Path, to: &Path) {
        if !self.is_on() {
            return;
        }
        let Ok(mut effects) = self.effects.lock() else {
            return self.lose();
        };
        let made = Effect::Made(to.to_owned());
        match effects.iter().rposition(|effect| *effect == made) {
            Some(at) => effects[at] = Effect::Moved(from.to_owned(), to.to_owned()),
            None => self.lose(),
        }
    }

    /// Notes that the job did something that cannot be taken back.
    pub(crate) fn lose(&self) {
        self.lost.store(true, Relaxed);
    }

    fn note(&self, effect: Effect) {
        match self.effects.lock() {
            Ok(mut effects) => effects.push(effect),
            Err(_) => self.lose(),
        }
    }

    /// The job that takes back all that was noted, the last of it
    /// first: what was made goes among the kept files, and what was
    /// moved goes back, also out of the kept files. None when nothing
    /// was noted, when something was lost, or when there is nowhere to
    /// keep what was made.
    pub(crate) fn undo(&self) -> Option<Job> {
        if self.lost.load(Relaxed) {
            return None;
        }
        let effects = self.effects.lock().ok()?;
        let mut back = Vec::with_capacity(effects.len());
        for effect in effects.iter().rev() {
            back.push(match effect {
                Effect::Made(path) => (path.clone(), self.slot(path)?),
                Effect::Moved(from, to) => (to.clone(), from.clone()),
            });
        }
        (!back.is_empty()).then_some(Job::Restore(back))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: impl AsRef<Path>) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_kept_file_stays_until_it_is_replaced_and_comes_back_by_the_undo() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let keeper = Keeper::with(Root::At(at.join("aside")));
        let notes = at.join("notes.txt");
        fs::write(&notes, "old").unwrap();
        let kept = keeper.keep(&notes).expect("it is kept");
        // It has two names for now.
        assert_eq!(text(&notes), "old");
        assert_eq!(text(&kept.slot), "old");
        // What replaces it takes the name over.
        fs::write(at.join("part"), "new").unwrap();
        fs::rename(at.join("part"), &notes).unwrap();
        keeper.replaced(kept);
        let Some(Job::Restore(back)) = keeper.undo() else {
            panic!("a job that takes it back");
        };
        // First the new one goes aside, then the old one comes back.
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].0, notes);
        assert!(back[0].1.starts_with(at.join("aside")));
        assert_eq!(back[1].1, notes);
        assert_eq!(text(&back[1].0), "old");
    }

    #[test]
    fn a_kept_file_is_given_back_when_nothing_replaced_it() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let keeper = Keeper::with(Root::At(at.join("aside")));
        let notes = at.join("notes.txt");
        fs::write(&notes, "old").unwrap();
        let kept = keeper.keep(&notes).unwrap();
        let slot = kept.slot.clone();
        keeper.give_back(kept);
        assert_eq!(text(&notes), "old");
        assert!(!slot.exists());
        assert_eq!(keeper.undo(), None);
    }

    #[test]
    fn nothing_is_kept_when_keeping_is_off_and_the_job_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes.txt");
        fs::write(&notes, "old").unwrap();
        let keeper = Keeper::off();
        assert!(keeper.keep(&notes).is_none());
        keeper.made(&notes);
        assert_eq!(keeper.undo(), None);
        // One that is on and finds no place says the file is lost.
        let nowhere = dir.path().join("a file");
        fs::write(&nowhere, "").unwrap();
        let keeper = Keeper::with(Root::At(nowhere));
        assert!(keeper.keep(&notes).is_none());
        keeper.made(&notes);
        assert_eq!(keeper.undo(), None);
        assert_eq!(text(&notes), "old");
    }

    #[test]
    fn the_room_kept_files_may_take_is_the_smaller_of_the_two_limits() {
        let gb = 1u64 << 30;
        let both = Limits::default();
        // A tenth of what is free, the kept files counted as free.
        assert_eq!(both.allowed(gb, Some(19 * gb)), Some(2 * gb));
        // Five gigabytes at most, on a disk with much room.
        assert_eq!(both.allowed(0, Some(1000 * gb)), Some(5 * gb));
        // Where the room is not known, only the size counts.
        assert_eq!(both.allowed(0, None), Some(5 * gb));
        let none = Limits {
            gigabytes: None,
            percent: None,
        };
        assert_eq!(none.allowed(gb, Some(gb)), None);
    }

    #[test]
    fn only_a_kept_thing_is_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let keeper = Keeper::with(Root::At(at.join("aside")));
        let notes = at.join("notes.txt");
        fs::write(&notes, "old").unwrap();
        let kept = keeper.keep(&notes).unwrap();
        let slot = slot_of(&kept.slot).expect("it is among the kept files");
        assert_eq!(slot, kept.slot.parent().unwrap());
        assert_eq!(slot_of(&notes), None);
        let mine = usage()
            .into_iter()
            .find(|u| u.folder == at.join("aside/kept"));
        assert_eq!(mine.unwrap().slots[&slot], 3);
        free(&[notes.clone(), at.to_owned(), slot.clone()]);
        assert_eq!(text(&notes), "old");
        assert!(!slot.exists());
    }

    #[test]
    fn a_copy_to_another_disk_that_took_the_file_away_is_a_move() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let keeper = Keeper::with(Root::At(at.join("aside")));
        keeper.made(&at.join("to/a.txt"));
        keeper.made_is_moved(&at.join("a.txt"), &at.join("to/a.txt"));
        assert_eq!(
            keeper.undo(),
            Some(Job::Restore(vec![(at.join("to/a.txt"), at.join("a.txt"))]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_leads_elsewhere_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::os::unix::fs::symlink(at, at.join("link")).unwrap();
        assert!(is_mine(at));
        assert!(!is_mine(&at.join("link")) && !is_mine(&at.join("gone")));
        // One of somebody else, which only the administrator can make.
        if std::os::unix::fs::chown(at, Some(1234), None).is_ok() {
            assert!(!is_mine(at));
        }
    }
}
