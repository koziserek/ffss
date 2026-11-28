//! What is done to files: copy, move, to the trash, delete for good,
//! rename, a new folder or file, permissions, and the undoing of each
//! of these that can be undone.
//!
//! Each is a [`Job`], and [`run`] carries one out. It is made to run on a
//! thread of its own: it says how far it is through a [`Progress`], which
//! also takes the wish to stop, and it goes on after something failed, so
//! that one file that cannot be read does not leave the rest undone. What
//! went wrong is in the [`Outcome`].
//!
//! Nothing here replaces a file without being told to: a job says what
//! happens to a name that is already there ([`Clash`]), and
//! [`clashes`] finds those names before the job starts, so that the user
//! can be asked once.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::archive;

/// What happens when a name is already in the folder copied or moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clash {
    /// Leave what is there, and do not copy or move that one.
    Skip,
    /// A file takes the place of the file there; a folder is put into
    /// the folder there, and the files in it take the place of theirs.
    Replace,
    /// Give what arrives another name, as in `notes (2).txt`.
    KeepBoth,
}

/// One thing asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
        clash: Clash,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
        clash: Clash,
    },
    /// Into the trash of the system, from where they can be taken back.
    Trash(Vec<PathBuf>),
    /// Gone for good.
    Delete(Vec<PathBuf>),
    Rename {
        path: PathBuf,
        name: String,
    },
    NewFolder {
        dir: PathBuf,
        name: String,
    },
    /// An empty file.
    NewFile {
        dir: PathBuf,
        name: String,
    },
    /// Each path gets the name beside it. Names may change places: `a`
    /// may become `b` while `b` becomes `a`.
    RenameMany(Vec<(PathBuf, String)>),
    /// Each first path goes back to be the second: what undoes a rename
    /// or a move. Nothing that is at the second path is replaced.
    Restore(Vec<(PathBuf, PathBuf)>),
    /// Out of the trash, back to where each was.
    Untrash(Vec<PathBuf>),
    /// Who may read, write and run it, as the bits of Unix (`0o644`). On
    /// Windows only whether the owner may write counts: a file that may
    /// not be written to is read-only.
    Permissions {
        path: PathBuf,
        mode: u32,
    },
    /// Into a new ZIP archive at `to`.
    Pack {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
}

/// `3 items`, or the name when it is one.
fn items(paths: &[PathBuf]) -> String {
    match paths {
        [one] => name_of(one),
        many => format!("{} items", many.len()),
    }
}

pub(crate) fn name_of(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

impl Job {
    /// What the job does, for a list of tasks: `Copy 3 items to docs`.
    pub fn title(&self) -> String {
        match self {
            Job::Copy { from, to, .. } => format!("Copy {} to {}", items(from), name_of(to)),
            Job::Move { from, to, .. } => format!("Move {} to {}", items(from), name_of(to)),
            Job::Trash(paths) => format!("Move {} to the trash", items(paths)),
            Job::Delete(paths) => format!("Delete {}", items(paths)),
            Job::Rename { path, name } => format!("Rename {} to {name}", name_of(path)),
            Job::NewFolder { name, .. } => format!("New folder {name}"),
            Job::NewFile { name, .. } => format!("New file {name}"),
            Job::RenameMany(names) => format!("Rename {} items", names.len()),
            Job::Restore(paths) => match paths.as_slice() {
                [(_, back)] => format!("Undo: put {} back", name_of(back)),
                many => format!("Undo: put {} items back", many.len()),
            },
            Job::Untrash(paths) => format!("Undo: take {} out of the trash", items(paths)),
            Job::Permissions { path, .. } => format!("Change who may use {}", name_of(path)),
            Job::Pack { from, to } => format!("Pack {} into {}", items(from), name_of(to)),
        }
    }

    /// How many things it works on.
    fn count(&self) -> usize {
        match self {
            Job::Copy { from, .. } | Job::Move { from, .. } | Job::Pack { from, .. } => from.len(),
            Job::Trash(paths) | Job::Delete(paths) | Job::Untrash(paths) => paths.len(),
            Job::RenameMany(names) => names.len(),
            Job::Restore(paths) => paths.len(),
            Job::Rename { .. }
            | Job::NewFolder { .. }
            | Job::NewFile { .. }
            | Job::Permissions { .. } => 1,
        }
    }
}

/// How far a job is, read by the window while the job runs.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes copied, of the bytes there are to copy. Both are 0 for a
    /// job that copies nothing.
    pub bytes: AtomicU64,
    pub bytes_total: AtomicU64,
    /// The things done, of the things asked for.
    pub items: AtomicU64,
    pub items_total: AtomicU64,
    /// Set to ask the job to stop.
    pub stop: AtomicBool,
    /// The name being worked on.
    now: Mutex<String>,
}

impl Progress {
    /// The name being worked on.
    pub fn now(&self) -> String {
        self.now.lock().map(|n| n.clone()).unwrap_or_default()
    }

    pub(crate) fn set_now(&self, path: &Path) {
        if let Ok(mut now) = self.now.lock() {
            *now = name_of(path);
        }
    }

    /// How much is done, from 0 to 1: by bytes where bytes are copied,
    /// else by things.
    pub fn part(&self) -> f32 {
        let part = |done: &AtomicU64, total: &AtomicU64| match total.load(Relaxed) {
            0 => None,
            total => Some((done.load(Relaxed) as f32 / total as f32).min(1.0)),
        };
        part(&self.bytes, &self.bytes_total)
            .or_else(|| part(&self.items, &self.items_total))
            .unwrap_or(0.0)
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
}

/// How a job ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// What is there now that was not before, or under another name.
    pub made: Vec<PathBuf>,
    /// How many of the things asked for were done.
    pub done: usize,
    /// How many were left because their name was there already.
    pub skipped: usize,
    /// What went wrong, one line for each.
    pub errors: Vec<String>,
    /// Whether it was stopped before the end.
    pub stopped: bool,
    /// The job that undoes what this one did, when it can be undone.
    pub undo: Option<Job>,
}

impl Outcome {
    /// The outcome in a sentence, for the status line.
    pub fn summary(&self, job: &Job) -> String {
        let asked = job.count();
        let mut said = match (job, self.done == asked) {
            (Job::Rename { name, .. }, true) => format!("Renamed to {name}"),
            (Job::NewFolder { name, .. }, true) => format!("Made the folder {name}"),
            (Job::NewFile { name, .. }, true) => format!("Made the file {name}"),
            (Job::Permissions { path, .. }, true) => {
                format!("Changed who may use {}", name_of(path))
            }
            (
                Job::Rename { .. }
                | Job::NewFolder { .. }
                | Job::NewFile { .. }
                | Job::Permissions { .. },
                false,
            ) => String::new(),
            (job, all) => {
                let (verb, to) = match job {
                    Job::Copy { to, .. } => ("Copied", format!(" to {}", name_of(to))),
                    Job::Move { to, .. } => ("Moved", format!(" to {}", name_of(to))),
                    Job::Pack { to, .. } => ("Packed", format!(" into {}", name_of(to))),
                    Job::Trash(_) => ("Moved", " to the trash".to_owned()),
                    Job::RenameMany(_) => ("Renamed", String::new()),
                    Job::Restore(_) => ("Put back", String::new()),
                    Job::Untrash(_) => ("Took", " out of the trash".to_owned()),
                    _ => ("Deleted", String::new()),
                };
                let what = match (all, asked) {
                    (true, 1) => "1 item".to_owned(),
                    (true, n) => format!("{n} items"),
                    (false, n) => format!("{} of {n} items", self.done),
                };
                format!("{verb} {what}{to}")
            }
        };
        let mut add = |text: String| {
            if !said.is_empty() {
                said.push_str("; ");
            }
            said.push_str(&text);
        };
        if self.stopped {
            add("stopped before the end".into());
        }
        if self.skipped > 0 {
            add(format!("{} already there and left alone", self.skipped));
        }
        match self.errors.as_slice() {
            [] => {}
            [one] => add(one.clone()),
            [first, rest @ ..] => add(format!("{first} (and {} more)", rest.len())),
        }
        said
    }

    /// Whether everything asked for was done.
    pub fn is_clean(&self) -> bool {
        self.errors.is_empty() && !self.stopped
    }
}

/// The names of `from` that are already in the folder `to`, and so need
/// a decision before they are copied or moved there. Something that is
/// in `to` already is not among them: copied there it gets another name,
/// and moved there it stays.
pub fn clashes(from: &[PathBuf], to: &Path) -> Vec<String> {
    if let Some(clashes) = crate::remote::clashes(from, to) {
        return clashes;
    }
    from.iter()
        .filter(|path| path.parent() != Some(to))
        .filter_map(|path| path.file_name())
        .filter(|name| archive::exists(&to.join(name)))
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// Why `name` cannot be the name of a file, if it cannot.
pub fn check_name(name: &str) -> Result<(), String> {
    let bad = |c: char| c == '/' || c == '\0' || (cfg!(windows) && r#"\:*?"<>|"#.contains(c));
    match name {
        "" => Err("A name cannot be empty".into()),
        "." | ".." => Err(format!("{name} is not a name a file can have")),
        n if n.contains(bad) => match cfg!(windows) {
            true => Err(r#"A name cannot contain any of \ / : * ? " < > |"#.into()),
            false => Err("A name cannot contain /".into()),
        },
        _ => Ok(()),
    }
}

/// A name like `name` that is not in `dir` yet: `notes (2).txt`, then
/// `notes (3).txt`. The number goes before the ending of a file's name.
pub fn free_name(dir: &Path, name: &str) -> String {
    free_name_by(name, |n| fs::symlink_metadata(dir.join(n)).is_ok())
}

/// As [`free_name`], where `taken` says whether a name is in use.
pub(crate) fn free_name_by(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    // A name that starts with a dot has no ending there: `.profile`.
    let (stem, ending) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ending}"))
        .find(|n| !taken(n))
        .expect("a number that is free")
}

/// Carries out `job`. Meant for a thread of its own.
pub fn run(job: &Job, progress: &Progress) -> Outcome {
    progress.items_total.store(job.count() as u64, Relaxed);
    // A path may name a server: then the job is done there.
    if let Some(out) = crate::remote::run(job, progress) {
        return out;
    }
    // A path may lead into an archive: then the job is done there.
    if let Some(out) = archive::run(job, progress) {
        return out;
    }
    let mut out = Outcome::default();
    run_into(job, progress, &mut out);
    out
}

/// Carries out a job that is all on the disk, adding to `out`.
pub(crate) fn run_into(job: &Job, progress: &Progress, out: &mut Outcome) {
    match job {
        Job::Copy { from, to, clash } => {
            transfer(from, to, *clash, false, progress, out);
            // What was replaced is gone, so only a copy that replaced
            // nothing is undone, by moving the copies to the trash.
            if *clash != Clash::Replace && !out.made.is_empty() {
                out.undo = Some(Job::Trash(out.made.clone()));
            }
        }
        Job::Move { from, to, clash } => {
            let moved = transfer(from, to, *clash, true, progress, out);
            if *clash != Clash::Replace && !moved.is_empty() {
                let back = moved.into_iter().map(|(from, to)| (to, from)).collect();
                out.undo = Some(Job::Restore(back));
            }
        }
        // Always done among the archives: see `archive::run`.
        Job::Pack { .. } => {}
        Job::Trash(paths) => {
            each(paths, progress, out, "move to the trash", |path| {
                trash::delete(path).map_err(|e| e.to_string())
            });
            if UNTRASH && out.done > 0 {
                out.undo = Some(Job::Untrash(paths.clone()));
            }
        }
        Job::Untrash(paths) => untrash(paths, out),
        Job::RenameMany(names) => rename_many(names, progress, out),
        Job::Restore(paths) => restore(paths, progress, out),
        Job::NewFile { dir, name } => match new_file(dir, name) {
            Ok(made) => {
                out.undo = Some(Job::Trash(vec![made.clone()]));
                out.made.push(made);
                out.done = 1;
            }
            Err(e) => out.errors.push(e),
        },
        Job::Permissions { path, mode } => match set_mode(path, *mode) {
            Ok(old) => {
                out.undo = Some(Job::Permissions {
                    path: path.clone(),
                    mode: old,
                });
                out.done = 1;
            }
            Err(e) => out.errors.push(format!(
                "Could not change who may use {}: {e}",
                name_of(path)
            )),
        },
        Job::Delete(paths) => each(paths, progress, out, "delete", |path| {
            remove(path).map_err(|e| e.to_string())
        }),
        Job::Rename { path, name } => match rename(path, name) {
            Ok(to) => {
                if to != *path {
                    out.undo = Some(Job::Restore(vec![(to.clone(), path.clone())]));
                }
                out.made.push(to);
                out.done = 1;
            }
            Err(e) => out.errors.push(e),
        },
        Job::NewFolder { dir, name } => match new_folder(dir, name) {
            Ok(made) => {
                out.undo = Some(Job::Trash(vec![made.clone()]));
                out.made.push(made);
                out.done = 1;
            }
            Err(e) => out.errors.push(e),
        },
    }
}

/// Does `one` to each of `paths` until asked to stop.
fn each(
    paths: &[PathBuf],
    progress: &Progress,
    out: &mut Outcome,
    verb: &str,
    one: impl Fn(&Path) -> Result<(), String>,
) {
    for path in paths {
        if progress.stopped() {
            out.stopped = true;
            return;
        }
        progress.set_now(path);
        match one(path) {
            Ok(()) => out.done += 1,
            Err(e) => out
                .errors
                .push(format!("Could not {verb} {}: {e}", name_of(path))),
        }
        progress.items.fetch_add(1, Relaxed);
    }
}

/// Takes away a file, a link, or a folder with all that is in it. A link
/// to a folder is taken away as the link it is.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path)?.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    }
}

fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let to = path.with_file_name(name);
    let old = name_of(path);
    if to == path {
        return Ok(to);
    }
    // Where the case of letters does not count, a name that differs only
    // in case finds the file itself, and that is not in the way. Then the
    // folder does not list the new name.
    let listed = || {
        let names = path.parent().and_then(|dir| fs::read_dir(dir).ok());
        names.is_none_or(|names| names.flatten().any(|e| e.file_name() == name))
    };
    let only_case = old.to_lowercase() == name.to_lowercase();
    if fs::symlink_metadata(&to).is_ok() && (!only_case || listed()) {
        return Err(format!(
            "Could not rename {old}: {name} is already there. Choose another name"
        ));
    }
    fs::rename(path, &to).map_err(|e| format!("Could not rename {old}: {e}"))?;
    Ok(to)
}

fn new_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let made = dir.join(name);
    if fs::symlink_metadata(&made).is_ok() {
        return Err(format!(
            "Could not make the folder: {name} is already there. Choose another name"
        ));
    }
    fs::create_dir(&made).map_err(|e| format!("Could not make the folder {name}: {e}"))?;
    Ok(made)
}

fn new_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let made = dir.join(name);
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&made)
    {
        Ok(_) => Ok(made),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(format!(
            "Could not make the file: {name} is already there. Choose another name"
        )),
        Err(e) => Err(format!("Could not make the file {name}: {e}")),
    }
}

/// The names that `names` would give, in the folders they are in, or
/// why they cannot be given: a name that is not one, two that are the
/// same, or one that is taken by a file that is not being renamed.
pub fn check_names(names: &[(PathBuf, String)]) -> Result<(), String> {
    let mut given = std::collections::HashSet::new();
    let leaving: std::collections::HashSet<&Path> =
        names.iter().map(|(path, _)| path.as_path()).collect();
    for (path, name) in names {
        check_name(name).map_err(|e| format!("{e}: {}", name_of(path)))?;
        let to = path.with_file_name(name);
        if !given.insert(to.clone()) {
            return Err(format!("Two would be named {name}"));
        }
        if !leaving.contains(to.as_path()) && fs::symlink_metadata(&to).is_ok() {
            return Err(format!("{name} is already there"));
        }
    }
    Ok(())
}

/// The new names for renaming `paths` at once: in each name, `find` is
/// replaced with `with`. When `find` is empty, `with` is the whole name
/// but its ending. In `with`, `{n}` is the number of the file in
/// `paths`, from 1, with as many digits as the last number has: `01` to
/// `12`.
pub fn new_names(paths: &[PathBuf], find: &str, with: &str) -> Vec<(PathBuf, String)> {
    let digits = paths.len().to_string().len();
    (paths.iter().enumerate())
        .map(|(i, path)| {
            let old = name_of(path);
            let with = with.replace("{n}", &format!("{:0digits$}", i + 1));
            let name = match find {
                "" => match old.rfind('.') {
                    Some(at) if at > 0 => format!("{with}{}", &old[at..]),
                    _ => with,
                },
                find => old.replace(find, &with),
            };
            (path.clone(), name)
        })
        .collect()
}

/// Renames each of `names`. Each first gets a hidden name of its own, and
/// then the one it was asked for, so that names can change places.
fn rename_many(names: &[(PathBuf, String)], progress: &Progress, out: &mut Outcome) {
    let names: Vec<_> = (names.iter())
        .filter(|(path, name)| path.file_name() != Some(std::ffi::OsStr::new(name)))
        .cloned()
        .collect();
    if let Err(e) = check_names(&names) {
        out.errors.push(format!("Could not rename: {e}"));
        return;
    }
    let mut aside = Vec::new();
    for (path, name) in &names {
        let part = part_name(path);
        match fs::rename(path, &part) {
            Ok(()) => aside.push((path.clone(), part, name.clone())),
            Err(e) => out
                .errors
                .push(format!("Could not rename {}: {e}", name_of(path))),
        }
    }
    let mut back = Vec::new();
    for (path, part, name) in aside {
        progress.set_now(&path);
        let to = path.with_file_name(&name);
        match fs::rename(&part, &to) {
            Ok(()) => {
                back.push((to.clone(), path));
                out.made.push(to);
                out.done += 1;
            }
            Err(e) => {
                // It gets its old name back, which is free again.
                let _ = fs::rename(&part, &path);
                out.errors
                    .push(format!("Could not rename {}: {e}", name_of(&path)));
            }
        }
        progress.items.fetch_add(1, Relaxed);
    }
    if !back.is_empty() {
        out.undo = Some(Job::RenameMany(
            back.into_iter()
                .map(|(now, was)| (now, name_of(&was)))
                .collect(),
        ));
    }
}

/// Puts each first path back at the second, without replacing anything
/// that is there now.
fn restore(paths: &[(PathBuf, PathBuf)], progress: &Progress, out: &mut Outcome) {
    for (now, back) in paths {
        if progress.stopped() {
            out.stopped = true;
            return;
        }
        progress.set_now(back);
        let went = match fs::symlink_metadata(back) {
            Ok(_) => Err(format!("{} is there again", name_of(back))),
            Err(_) => match fs::rename(now, back) {
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                    match copy_tree(now, back, progress) {
                        Ok(true) => remove(now).map_err(|e| e.to_string()),
                        Ok(false) => {
                            out.stopped = true;
                            return;
                        }
                        Err(e) => Err(e.to_string()),
                    }
                }
                went => went.map_err(|e| e.to_string()),
            },
        };
        match went {
            Ok(()) => {
                out.made.push(back.clone());
                out.done += 1;
            }
            Err(e) => out
                .errors
                .push(format!("Could not put {} back: {e}", name_of(back))),
        }
        progress.items.fetch_add(1, Relaxed);
    }
}

/// Whether this system's trash can give back what was put in it. The
/// trash of macOS cannot be asked from outside the Finder.
const UNTRASH: bool = cfg!(any(windows, all(unix, not(target_os = "macos"))));

/// Takes `paths` out of the trash, each the one put there last.
#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
fn untrash(paths: &[PathBuf], out: &mut Outcome) {
    let items = match trash::os_limited::list() {
        Ok(items) => items,
        Err(e) => return out.errors.push(format!("Could not read the trash: {e}")),
    };
    let mut found = Vec::new();
    for path in paths {
        let last = (items.iter())
            .filter(|item| item.original_path() == *path)
            .max_by_key(|item| item.time_deleted);
        match last {
            Some(item) if fs::symlink_metadata(path).is_ok() => out.errors.push(format!(
                "{} is there again, so it was left in the trash",
                item.name.to_string_lossy()
            )),
            Some(item) => found.push(item.clone()),
            None => out
                .errors
                .push(format!("{} is not in the trash any more", name_of(path))),
        }
    }
    let n = found.len();
    if n == 0 {
        return;
    }
    let made: Vec<_> = found.iter().map(|item| item.original_path()).collect();
    match trash::os_limited::restore_all(found) {
        Ok(()) => {
            out.done += n;
            out.made.extend(made);
        }
        Err(e) => out
            .errors
            .push(format!("Could not take them out of the trash: {e}")),
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn untrash(_paths: &[PathBuf], out: &mut Outcome) {
    out.errors
        .push("The trash of this system can only be emptied from the Finder".into());
}

/// Gives `path` the permissions `mode`, and says what they were.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> io::Result<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    let old = fs::symlink_metadata(path)?.permissions().mode() & 0o7777;
    fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o7777))?;
    Ok(old)
}

#[cfg(not(unix))]
fn set_mode(path: &Path, mode: u32) -> io::Result<u32> {
    let mut perms = fs::metadata(path)?.permissions();
    let old = match perms.readonly() {
        true => 0o444,
        false => 0o644,
    };
    perms.set_readonly(mode & 0o200 == 0);
    fs::set_permissions(path, perms)?;
    Ok(old)
}

/// The bytes of the files under `path`, as far as they can be read.
pub(crate) fn bytes_under(path: &Path, progress: &Progress) -> u64 {
    if progress.stopped() {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        let Ok(inside) = fs::read_dir(path) else {
            return 0;
        };
        inside
            .flatten()
            .map(|e| bytes_under(&e.path(), progress))
            .sum()
    } else if meta.is_file() {
        meta.len()
    } else {
        0
    }
}

/// Copies or moves each of `from` into the folder `to`. Returns where
/// each that went came from and where it is now.
pub(crate) fn transfer(
    from: &[PathBuf],
    to: &Path,
    clash: Clash,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
) -> Vec<(PathBuf, PathBuf)> {
    let mut went = Vec::new();
    let verb = if moving { "move" } else { "copy" };
    if !moving {
        let total = from.iter().map(|p| bytes_under(p, progress)).sum();
        progress.bytes_total.fetch_add(total, Relaxed);
    }
    for source in from {
        if progress.stopped() {
            out.stopped = true;
            return went;
        }
        progress.set_now(source);
        match transfer_one(source, to, clash, moving, progress) {
            Ok(Moved::Done(made)) => {
                went.push((source.clone(), made.clone()));
                out.made.push(made);
                out.done += 1;
            }
            Ok(Moved::Skipped) => out.skipped += 1,
            Ok(Moved::Stopped) => {
                out.stopped = true;
                return went;
            }
            Err(e) => out
                .errors
                .push(format!("Could not {verb} {}: {e}", name_of(source))),
        }
        progress.items.fetch_add(1, Relaxed);
    }
    went
}

enum Moved {
    Done(PathBuf),
    Skipped,
    Stopped,
}

fn transfer_one(
    source: &Path,
    to: &Path,
    clash: Clash,
    moving: bool,
    progress: &Progress,
) -> Result<Moved, String> {
    let raw = source.file_name().ok_or("it has no name to arrive under")?;
    let name = raw.to_string_lossy().into_owned();
    let meta = fs::symlink_metadata(source).map_err(|e| e.to_string())?;
    if meta.is_dir() && to.starts_with(source) {
        return Err("a folder cannot go into itself".into());
    }
    let here = source.parent() == Some(to);
    if here && moving {
        // It is where it is asked to be.
        return Ok(Moved::Skipped);
    }
    let mut dest = to.join(raw);
    let mut merge = false;
    if let Ok(there) = fs::symlink_metadata(&dest) {
        // A copy into its own folder is a second one by another name.
        match if here { Clash::KeepBoth } else { clash } {
            Clash::Skip => return Ok(Moved::Skipped),
            Clash::KeepBoth => dest = to.join(free_name(to, &name)),
            Clash::Replace => match (meta.is_dir(), there.is_dir()) {
                (true, true) => merge = true,
                (false, false) => {}
                (true, false) => {
                    return Err(format!(
                        "{name} is a file there and a folder here, so it was left alone"
                    ));
                }
                (false, true) => {
                    return Err(format!(
                        "{name} is a folder there and a file here, so it was left alone"
                    ));
                }
            },
        }
    }
    if moving {
        let renamed = match merge {
            // Each name is moved into the folder that is there.
            true => move_into(source, &dest, progress),
            false => fs::rename(source, &dest).map(|()| true),
        };
        match renamed {
            Ok(true) => return Ok(Moved::Done(dest)),
            Ok(false) => return Ok(Moved::Stopped),
            // Another disk: it is copied there and then taken away here.
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    if moving {
        // A move that turned out to be a copy has bytes to count.
        let bytes = bytes_under(source, progress);
        progress.bytes_total.fetch_add(bytes, Relaxed);
    }
    if !copy_tree(source, &dest, progress).map_err(|e| e.to_string())? {
        return Ok(Moved::Stopped);
    }
    if moving {
        remove(source).map_err(|e| format!("it was copied, but not taken away here: {e}"))?;
    }
    Ok(Moved::Done(dest))
}

/// Moves what is in the folder `source` into the folder `dest` on the
/// same disk, one name at a time, so that nothing is copied: a name that
/// is not in `dest` is renamed into it, a folder that is there too is
/// filled the same way, and a file there is replaced. `source` is taken
/// away when it is empty. False when it was asked to stop.
fn move_into(source: &Path, dest: &Path, progress: &Progress) -> io::Result<bool> {
    for entry in fs::read_dir(source)? {
        if progress.stopped() {
            return Ok(false);
        }
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        progress.set_now(&from);
        let is_dir = entry.file_type()?.is_dir();
        match fs::symlink_metadata(&to) {
            Ok(there) if there.is_dir() && is_dir => {
                if !move_into(&from, &to, progress)? {
                    return Ok(false);
                }
            }
            Ok(there) if there.is_dir() != is_dir => {
                let name = entry.file_name().to_string_lossy().into_owned();
                return Err(io::Error::other(match is_dir {
                    true => format!("{name} is a file there and a folder here"),
                    false => format!("{name} is a folder there and a file here"),
                }));
            }
            // Not there, or a file there that a rename replaces.
            _ => fs::rename(&from, &to)?,
        }
    }
    fs::remove_dir(source)?;
    Ok(true)
}

/// Copies a file, a link, or a folder with all that is in it. A folder
/// that is there already is filled; a file that is there is replaced,
/// but only once its copy is whole.
/// False when it was asked to stop.
fn copy_tree(source: &Path, dest: &Path, progress: &Progress) -> io::Result<bool> {
    if progress.stopped() {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(source)?;
    if meta.is_symlink() {
        // A link stays a link to the same place. It is made beside and
        // then takes the place of what is there, so that a link that
        // cannot be made leaves that alone.
        let target = fs::read_link(source)?;
        let part = part_name(dest);
        link(&target, &part)?;
        if let Err(e) = put_in_place(&part, dest) {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
    } else if meta.is_dir() {
        match fs::create_dir(dest) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dest.is_dir() => {}
            made => made?,
        }
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            progress.set_now(&entry.path());
            if !copy_tree(&entry.path(), &dest.join(entry.file_name()), progress)? {
                return Ok(false);
            }
        }
        keep_folder_time(dest, &meta);
        // Last, so that a folder that may not be written to can be filled.
        let _ = fs::set_permissions(dest, meta.permissions());
    } else if meta.is_file() {
        return copy_file(source, dest, &meta, progress);
    } else {
        return Err(io::Error::other(
            "it is not a file, a folder or a link, so it cannot be copied",
        ));
    }
    Ok(true)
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

/// A hidden name beside `dest` that is free, for a copy that is not
/// whole yet: `.notes.txt.ffss-part`, then `.notes.txt.ffss-part-2`.
pub(crate) fn part_name(dest: &Path) -> PathBuf {
    let mut base = std::ffi::OsString::from(".");
    base.push(dest.file_name().unwrap_or_default());
    base.push(".ffss-part");
    let free = |name: &std::ffi::OsStr| fs::symlink_metadata(dest.with_file_name(name)).is_err();
    let mut name = base.clone();
    let mut n = 2;
    while !free(&name) {
        name = base.clone();
        name.push(format!("-{n}"));
        n += 1;
    }
    dest.with_file_name(name)
}

/// Puts the whole copy `part` where `dest` is. A rename in one folder
/// takes the place of a file at once, so there is never a moment when
/// neither the old file nor the new one is there.
pub(crate) fn put_in_place(part: &Path, dest: &Path) -> io::Result<()> {
    fs::rename(part, dest)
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

/// How much of a file is copied before the job says how far it is and
/// looks whether it was asked to stop.
const PIECE: u64 = 8 << 20;

/// Copies one file a piece at a time, so that it can say how far it is
/// and be stopped. The copy is written under a hidden name beside, made
/// to reach the disk, and only then takes the place of a file that is
/// there: a copy that fails or is stopped leaves that file as it was.
///
/// Each piece goes through `io::copy` from file to file, which on Linux
/// lets the kernel copy it (`copy_file_range`): no bytes pass through
/// ffss, and on btrfs or XFS the copy shares the blocks of the file.
fn copy_file(
    source: &Path,
    dest: &Path,
    meta: &fs::Metadata,
    progress: &Progress,
) -> io::Result<bool> {
    let mut read = fs::File::open(source)?;
    let part = part_name(dest);
    let mut write = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
    let give_up = |write: fs::File, e: Option<io::Error>| {
        drop(write);
        let _ = fs::remove_file(&part);
        e.map_or(Ok(false), Err)
    };
    loop {
        if progress.stopped() {
            return give_up(write, None);
        }
        let n = match io::copy(&mut (&mut read).take(PIECE), &mut write) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return give_up(write, Some(e)),
        };
        progress.bytes.fetch_add(n, Relaxed);
    }
    // The copy is as old as the file, and may be used as it may.
    if let Ok(modified) = meta.modified() {
        let _ = write.set_modified(modified);
    }
    if let Err(e) = write.sync_all() {
        return give_up(write, Some(e));
    }
    drop(write);
    let _ = fs::set_permissions(&part, meta.permissions());
    if let Err(e) = put_in_place(&part, dest) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder to work in: `a.txt`, `b.txt`, and `docs` with a file and
    /// a folder in it; and an empty folder `to`.
    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::write(at.join("a.txt"), "alpha").unwrap();
        fs::write(at.join("b.txt"), "beta").unwrap();
        fs::create_dir_all(at.join("docs/tax")).unwrap();
        fs::write(at.join("docs/letter.txt"), "Dear Anna").unwrap();
        fs::write(at.join("docs/tax/2026.csv"), "1,2,3").unwrap();
        fs::create_dir(at.join("to")).unwrap();
        dir
    }

    fn text(path: impl AsRef<Path>) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn done(job: Job) -> Outcome {
        run(&job, &Progress::default())
    }

    #[test]
    fn a_copy_takes_folders_with_all_that_is_in_them() {
        let dir = sample();
        let at = dir.path();
        let progress = Progress::default();
        let job = Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            clash: Clash::Skip,
        };
        assert_eq!(job.title(), "Copy 2 items to to");
        let out = run(&job, &progress);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.done, 2);
        assert_eq!(out.made, [at.join("to/a.txt"), at.join("to/docs")]);
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        // What was copied is still where it was.
        assert_eq!(text(at.join("docs/letter.txt")), "Dear Anna");
        assert_eq!(progress.bytes.load(Relaxed), 5 + 9 + 5);
        assert_eq!(progress.bytes_total.load(Relaxed), 5 + 9 + 5);
        assert_eq!(progress.part(), 1.0);
        assert_eq!(out.summary(&job), "Copied 2 items to to");
        // The copy is as old as the file.
        let age = |p: PathBuf| fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(age(at.join("to/a.txt")), age(at.join("a.txt")));
    }

    #[test]
    fn a_name_that_is_there_is_skipped_replaced_or_kept_beside() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old").unwrap();
        let from = vec![at.join("a.txt"), at.join("b.txt")];
        assert_eq!(clashes(&from, &at.join("to")), ["a.txt"]);
        let copy = |clash| Job::Copy {
            from: from.clone(),
            to: at.join("to"),
            clash,
        };

        let job = copy(Clash::Skip);
        let out = done(job.clone());
        assert_eq!((out.done, out.skipped), (1, 1));
        assert_eq!(text(at.join("to/a.txt")), "old");
        assert_eq!(
            out.summary(&job),
            "Copied 1 of 2 items to to; 1 already there and left alone"
        );

        let out = done(copy(Clash::KeepBoth));
        assert_eq!(out.done, 2);
        assert_eq!(text(at.join("to/a.txt")), "old");
        assert_eq!(text(at.join("to/a (2).txt")), "alpha");
        assert_eq!(text(at.join("to/b (2).txt")), "beta");

        let out = done(copy(Clash::Replace));
        assert_eq!(out.done, 2);
        assert_eq!(text(at.join("to/a.txt")), "alpha");
    }

    #[test]
    fn replacing_a_folder_fills_it_and_keeps_what_else_is_in_it() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir(at.join("to/docs")).unwrap();
        fs::write(at.join("to/docs/letter.txt"), "old").unwrap();
        fs::write(at.join("to/docs/mine.txt"), "mine").unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("docs")],
            to: at.join("to"),
            clash: Clash::Replace,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(text(at.join("to/docs/mine.txt")), "mine");
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        // A file does not take the place of a folder, or a folder of a file.
        fs::create_dir(at.join("to/a.txt")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            clash: Clash::Replace,
        });
        assert_eq!(out.done, 0);
        assert!(out.errors[0].contains("is a folder there"), "{out:?}");
        assert!(at.join("to/a.txt").is_dir());
    }

    #[test]
    fn a_copy_into_its_own_folder_is_a_second_one() {
        let dir = sample();
        let at = dir.path();
        let from = vec![at.join("a.txt"), at.join("docs")];
        assert!(clashes(&from, at).is_empty());
        let out = done(Job::Copy {
            from,
            to: at.to_owned(),
            clash: Clash::Skip,
        });
        assert_eq!(out.made, [at.join("a (2).txt"), at.join("docs (2)")]);
        assert_eq!(text(at.join("docs (2)/tax/2026.csv")), "1,2,3");
    }

    #[test]
    fn a_folder_does_not_go_into_itself() {
        let dir = sample();
        let at = dir.path();
        for to in [at.join("docs"), at.join("docs/tax")] {
            let out = done(Job::Copy {
                from: vec![at.join("docs")],
                to,
                clash: Clash::Skip,
            });
            assert_eq!(out.done, 0);
            assert_eq!(
                out.errors,
                ["Could not copy docs: a folder cannot go into itself"]
            );
        }
        // A folder whose name only starts the same is another folder.
        fs::create_dir(at.join("docs-old")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("docs")],
            to: at.join("docs-old"),
            clash: Clash::Skip,
        });
        assert!(out.is_clean(), "{out:?}");
    }

    #[test]
    fn a_move_takes_it_away_from_where_it_was() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/b.txt"), "old").unwrap();
        let job = Job::Move {
            from: vec![at.join("a.txt"), at.join("b.txt"), at.join("docs")],
            to: at.join("to"),
            clash: Clash::Skip,
        };
        let out = done(job.clone());
        assert_eq!((out.done, out.skipped), (2, 1));
        assert!(!at.join("a.txt").exists() && !at.join("docs").exists());
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        // The one that was skipped is still here, and the one there too.
        assert_eq!(text(at.join("b.txt")), "beta");
        assert_eq!(text(at.join("to/b.txt")), "old");
        // Moved to where it is, nothing happens to it.
        let out = done(Job::Move {
            from: vec![at.join("b.txt")],
            to: at.to_owned(),
            clash: Clash::Replace,
        });
        assert_eq!((out.done, out.skipped), (0, 1));
        assert_eq!(text(at.join("b.txt")), "beta");
    }

    #[test]
    fn a_move_into_a_folder_that_is_there_fills_it() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir(at.join("to/docs")).unwrap();
        fs::write(at.join("to/docs/mine.txt"), "mine").unwrap();
        let out = done(Job::Move {
            from: vec![at.join("docs")],
            to: at.join("to"),
            clash: Clash::Replace,
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(!at.join("docs").exists());
        assert_eq!(text(at.join("to/docs/mine.txt")), "mine");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
    }

    #[test]
    fn a_move_into_a_folder_on_the_same_disk_renames_what_is_in_it() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir_all(at.join("to/docs/tax")).unwrap();
        fs::write(at.join("to/docs/tax/2026.csv"), "old").unwrap();
        #[cfg(unix)]
        let inode = |p: &Path| std::os::unix::fs::MetadataExt::ino(&fs::metadata(p).unwrap());
        #[cfg(unix)]
        let letter = inode(&at.join("docs/letter.txt"));
        let out = done(Job::Move {
            from: vec![at.join("docs")],
            to: at.join("to"),
            clash: Clash::Replace,
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(!at.join("docs").exists());
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        // The same file, renamed rather than copied.
        #[cfg(unix)]
        assert_eq!(inode(&at.join("to/docs/letter.txt")), letter);
    }

    #[test]
    fn a_replaced_file_is_whole_and_nothing_is_left_beside_it() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "the old one").unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            clash: Clash::Replace,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        let mut names: Vec<_> = fs::read_dir(at.join("to"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["a.txt", "docs"]);
    }

    /// `/proc/self/mem` is a file that cannot be read from its start, so
    /// its copy fails after the file there was already chosen to go.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_copy_that_fails_leaves_the_file_it_would_replace() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/mem"), "keep me").unwrap();
        let out = done(Job::Copy {
            from: vec![PathBuf::from("/proc/self/mem")],
            to: at.join("to"),
            clash: Clash::Replace,
        });
        assert_eq!(out.errors.len(), 1, "{out:?}");
        assert_eq!(text(at.join("to/mem")), "keep me");
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_copied_folder_is_as_old_as_the_one_it_came_from() {
        let dir = sample();
        let at = dir.path();
        let then =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::open(at.join("docs"))
            .unwrap()
            .set_modified(then)
            .unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("docs")],
            to: at.join("to"),
            clash: Clash::Skip,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(
            fs::metadata(at.join("to/docs"))
                .unwrap()
                .modified()
                .unwrap(),
            then
        );
    }

    #[test]
    fn many_files_are_renamed_at_once_and_may_swap_names() {
        let dir = sample();
        let at = dir.path();
        let out = done(Job::RenameMany(vec![
            (at.join("a.txt"), "b.txt".into()),
            (at.join("b.txt"), "a.txt".into()),
            (at.join("docs"), "papers".into()),
        ]));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.done, 3);
        assert_eq!(text(at.join("a.txt")), "beta");
        assert_eq!(text(at.join("b.txt")), "alpha");
        assert_eq!(text(at.join("papers/letter.txt")), "Dear Anna");
        // And undone.
        let out = done(out.undo.expect("an undo"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("a.txt")), "alpha");
        assert!(at.join("docs").is_dir() && !at.join("papers").exists());
    }

    #[test]
    fn many_new_names_replace_a_text_or_number_the_names() {
        let paths: Vec<PathBuf> = ["IMG_1.JPG", "IMG_2.JPG", "notes"]
            .iter()
            .map(|n| PathBuf::from("/photos").join(n))
            .collect();
        let names = |find, with| -> Vec<String> {
            new_names(&paths, find, with)
                .into_iter()
                .map(|(_, n)| n)
                .collect()
        };
        assert_eq!(
            names("IMG_", "Rome "),
            ["Rome 1.JPG", "Rome 2.JPG", "notes"]
        );
        assert_eq!(
            names("", "Rome {n}"),
            ["Rome 1.JPG", "Rome 2.JPG", "Rome 3"]
        );
        let many: Vec<PathBuf> = (0..12).map(|i| PathBuf::from(format!("{i}.txt"))).collect();
        assert_eq!(new_names(&many, "", "{n}")[0].1, "01.txt");
    }

    #[test]
    fn many_names_that_clash_change_nothing() {
        let dir = sample();
        let at = dir.path();
        let both = done(Job::RenameMany(vec![
            (at.join("a.txt"), "c.txt".into()),
            (at.join("b.txt"), "c.txt".into()),
        ]));
        assert_eq!(both.errors, ["Could not rename: Two would be named c.txt"]);
        let taken = done(Job::RenameMany(vec![(at.join("a.txt"), "b.txt".into())]));
        assert_eq!(taken.errors, ["Could not rename: b.txt is already there"]);
        assert_eq!(text(at.join("a.txt")), "alpha");
    }

    #[test]
    fn a_rename_and_a_move_are_undone_by_putting_them_back() {
        let dir = sample();
        let at = dir.path();
        let out = done(Job::Rename {
            path: at.join("a.txt"),
            name: "first.txt".into(),
        });
        let out = done(out.undo.expect("an undo"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("a.txt")), "alpha");
        let out = done(Job::Move {
            from: vec![at.join("b.txt"), at.join("docs")],
            to: at.join("to"),
            clash: Clash::Skip,
        });
        assert!(at.join("to/docs/letter.txt").exists());
        let undo = out.undo.expect("an undo");
        // What is in the way again is not replaced.
        fs::write(at.join("b.txt"), "new").unwrap();
        let out = done(undo);
        assert_eq!(out.done, 1);
        assert_eq!(
            out.errors,
            ["Could not put b.txt back: b.txt is there again"]
        );
        assert_eq!(text(at.join("docs/letter.txt")), "Dear Anna");
        assert_eq!(text(at.join("b.txt")), "new");
    }

    #[test]
    fn a_copy_that_replaced_files_cannot_be_undone() {
        let dir = sample();
        let at = dir.path();
        let copy = |clash| {
            done(Job::Copy {
                from: vec![at.join("a.txt")],
                to: at.join("to"),
                clash,
            })
        };
        assert_eq!(
            copy(Clash::Skip).undo,
            Some(Job::Trash(vec![at.join("to/a.txt")]))
        );
        assert_eq!(copy(Clash::Replace).undo, None);
    }

    #[test]
    fn a_new_file_is_empty_and_its_name_has_to_be_free() {
        let dir = sample();
        let at = dir.path();
        let new = |name: &str| {
            done(Job::NewFile {
                dir: at.to_owned(),
                name: name.into(),
            })
        };
        let out = new("notes.md");
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("notes.md")), "");
        assert_eq!(out.undo, Some(Job::Trash(vec![at.join("notes.md")])));
        assert_eq!(
            new("a.txt").errors,
            ["Could not make the file: a.txt is already there. Choose another name"]
        );
        assert_eq!(text(at.join("a.txt")), "alpha");
    }

    #[cfg(unix)]
    #[test]
    fn permissions_are_changed_and_changed_back() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = sample();
        let path = dir.path().join("a.txt");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o7777;
        let out = done(Job::Permissions {
            path: path.clone(),
            mode: 0o755,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(mode(&path), 0o755);
        done(out.undo.expect("an undo"));
        assert_eq!(mode(&path), 0o644);
    }

    #[test]
    fn deleting_takes_folders_with_all_that_is_in_them() {
        let dir = sample();
        let at = dir.path();
        let job = Job::Delete(vec![at.join("a.txt"), at.join("docs"), at.join("gone")]);
        let out = done(job.clone());
        assert_eq!(out.done, 2);
        assert!(!at.join("a.txt").exists() && !at.join("docs").exists());
        assert!(at.join("b.txt").exists());
        // The one that failed is named, and the rest was still done.
        assert_eq!(out.errors.len(), 1);
        assert!(out.errors[0].starts_with("Could not delete gone: "));
        assert!(
            out.summary(&job)
                .starts_with("Deleted 2 of 3 items; Could not delete gone")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_copied_and_deleted_as_a_link() {
        let dir = sample();
        let at = dir.path();
        std::os::unix::fs::symlink(at.join("docs"), at.join("link")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("link")],
            to: at.join("to"),
            clash: Clash::Skip,
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(
            fs::symlink_metadata(at.join("to/link"))
                .unwrap()
                .is_symlink()
        );
        assert_eq!(fs::read_link(at.join("to/link")).unwrap(), at.join("docs"));
        // Deleting the link leaves what it points to.
        let out = done(Job::Delete(vec![at.join("link")]));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("docs/letter.txt")), "Dear Anna");
    }

    #[test]
    fn a_job_that_is_asked_to_stop_stops() {
        let dir = sample();
        let at = dir.path();
        let progress = Progress::default();
        progress.stop.store(true, Relaxed);
        let job = Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            clash: Clash::Skip,
        };
        let out = run(&job, &progress);
        assert!(out.stopped && out.done == 0);
        assert!(fs::read_dir(at.join("to")).unwrap().next().is_none());
        assert_eq!(
            out.summary(&job),
            "Copied 0 of 2 items to to; stopped before the end"
        );
    }

    #[test]
    fn renaming_does_not_take_the_place_of_another_file() {
        let dir = sample();
        let at = dir.path();
        let rename = |from: &str, name: &str| Job::Rename {
            path: at.join(from),
            name: name.into(),
        };
        let job = rename("a.txt", "first.txt");
        let out = done(job.clone());
        assert_eq!(out.made, [at.join("first.txt")]);
        assert_eq!(out.summary(&job), "Renamed to first.txt");
        assert_eq!(text(at.join("first.txt")), "alpha");
        let out = done(rename("first.txt", "b.txt"));
        assert_eq!(
            out.errors,
            ["Could not rename first.txt: b.txt is already there. Choose another name"]
        );
        assert_eq!(text(at.join("b.txt")), "beta");
        // Windows keeps more characters out of a name, and says so.
        let cannot = match cfg!(windows) {
            true => r#"A name cannot contain any of \ / : * ? " < > |"#,
            false => "A name cannot contain /",
        };
        assert_eq!(done(rename("b.txt", "x/y")).errors, [cannot]);
        assert_eq!(done(rename("b.txt", "")).errors, ["A name cannot be empty"]);
        // Only the case of a letter changes.
        let out = done(rename("b.txt", "B.txt"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("B.txt")), "beta");
        // Where case counts, a file with the other case is another file.
        if fs::write(at.join("b.txt"), "small").is_ok() && text(at.join("B.txt")) == "beta" {
            let out = done(rename("b.txt", "B.txt"));
            assert_eq!(out.errors.len(), 1, "{out:?}");
            assert_eq!(text(at.join("B.txt")), "beta");
        }
    }

    #[test]
    fn a_new_folder_needs_a_name_that_is_free() {
        let dir = sample();
        let at = dir.path();
        let new = |name: &str| Job::NewFolder {
            dir: at.to_owned(),
            name: name.into(),
        };
        let out = done(new("photos"));
        assert_eq!(out.made, [at.join("photos")]);
        assert!(at.join("photos").is_dir());
        let out = done(new("docs"));
        assert!(out.errors[0].contains("docs is already there"), "{out:?}");
        assert_eq!(new("photos").title(), "New folder photos");
    }

    #[test]
    fn a_free_name_counts_up_before_the_ending() {
        let dir = sample();
        let at = dir.path();
        assert_eq!(free_name(at, "new.txt"), "new.txt");
        assert_eq!(free_name(at, "a.txt"), "a (2).txt");
        fs::write(at.join("a (2).txt"), "").unwrap();
        assert_eq!(free_name(at, "a.txt"), "a (3).txt");
        assert_eq!(free_name(at, "docs"), "docs (2)");
        fs::write(at.join(".profile"), "").unwrap();
        assert_eq!(free_name(at, ".profile"), ".profile (2)");
        fs::write(at.join("backup.tar.gz"), "").unwrap();
        assert_eq!(free_name(at, "backup.tar.gz"), "backup.tar (2).gz");
    }
}
