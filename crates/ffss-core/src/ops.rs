//! What is done to files: copy, move, to the trash and out of it, delete
//! for good, rename, a new folder or file, a link, permissions, dates
//! and owner, the ejecting of a disk, and the undoing of each of these
//! that can be undone.
//!
//! Each is a [`Job`], and [`run`] carries one out. It is made to run on a
//! thread of its own: it says how far it is through a [`Progress`], which
//! also takes the wish to stop, and it goes on after something failed, so
//! that one file that cannot be read does not leave the rest undone. What
//! went wrong is in the [`Outcome`].
//!
//! Nothing here replaces a file without being told to: a job says what
//! happens to a name that is already there ([`Clash`]), for all of them
//! or for each by itself ([`How`]), and [`clashes`] finds those names
//! before the job starts, so that the user can be asked once. A file
//! that a copy or a move replaces on the disk is kept first, where the
//! disk has a place for that ([`crate::kept`]), so that the change can
//! be undone.
//!
//! A job that runs can be made to wait and to go on again
//! ([`Progress::pause`]): it waits where it would look whether it was
//! asked to stop, so nothing is left half done by the wait.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::kept::Keeper;
use crate::noted::{self, Noted};
use crate::only::Only;
use crate::tags::Grade;
use crate::{archive, copy, trashed};

/// What happens when a name is already in the folder copied or moved to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clash {
    /// Leave what is there, and do not copy or move that one.
    #[default]
    Skip,
    /// A file takes the place of the file there; a folder is put into
    /// the folder there, and the files in it take the place of theirs.
    Replace,
    /// Give what arrives another name, as in `notes (2).txt`.
    KeepBoth,
    /// As [`Clash::Replace`], but a file only takes the place of one
    /// that is older: one that was changed at the same time or later
    /// stays, and the file that would have replaced it stays where it
    /// is. So it is for each file of a folder that is put into a folder.
    Newer,
}

impl Clash {
    /// Whether a file that is there may be gone after this.
    pub fn replaces(self) -> bool {
        matches!(self, Clash::Replace | Clash::Newer)
    }
}

/// How a copy or a move is done.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct How {
    /// What happens to a name that is already there.
    pub clash: Clash,
    /// The names that something else happens to: what the user chose
    /// for each of them by itself.
    pub each: Vec<(String, Clash)>,
    /// Whether each copy is read again from the disk and held against
    /// the file it was made from, before it gets its name.
    pub verify: bool,
    /// Whether a file there that has other names (hard links) is
    /// written into when it is replaced, so that its other names have
    /// the new bytes too. Else the new file takes this name only, and
    /// the other names stay names of the old file. Written into, the
    /// old bytes are not kept: the job cannot be undone.
    #[serde(default)]
    pub into: bool,
    /// A name filter, such as `*.jpg`: only the files whose names match
    /// are copied, moved or linked, also those in folders, and a folder
    /// only when it holds one (see [`crate::only`]). Empty, all are.
    #[serde(default)]
    pub only: String,
}

impl From<Clash> for How {
    fn from(clash: Clash) -> How {
        How {
            clash,
            ..How::default()
        }
    }
}

impl How {
    /// Nothing is replaced: what arrives under a name that is there
    /// gets another name. What a link made before links could replace
    /// anything did.
    pub fn keeping_both() -> How {
        Clash::KeepBoth.into()
    }

    /// What happens to `name` when it is already there.
    pub fn of(&self, name: &str) -> Clash {
        (self.each.iter())
            .find(|(of, _)| of == name)
            .map_or(self.clash, |(_, clash)| *clash)
    }

    /// Whether a file that is there may be gone after this, so that the
    /// job cannot be undone.
    pub(crate) fn replaces(&self) -> bool {
        self.clash.replaces() || self.each.iter().any(|(_, clash)| clash.replaces())
    }
}

/// How much later a file has to be changed to count as newer. Some
/// disks keep the time only to two seconds (FAT), so a copy on one may
/// seem that much older than the file it was made from.
const SAME_AGE: Duration = Duration::from_secs(2);

/// Whether what was changed at `here` is newer than what was changed at
/// `there`. A time that is not known is not newer than anything, so
/// nothing is replaced on a guess.
pub(crate) fn newer(here: Option<SystemTime>, there: Option<SystemTime>) -> bool {
    match (here, there) {
        (Some(here), Some(there)) => {
            (here.duration_since(there)).is_ok_and(|later| later > SAME_AGE)
        }
        _ => false,
    }
}

/// One thing asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
        how: How,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
        how: How,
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
    /// or a move, and does it again after that. Nothing that is at the
    /// second path is replaced.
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
    /// A link in the folder `to` to each of `from`, under the name it
    /// has. A link leads to the path of what it is a link to, and is
    /// left leading nowhere when that goes. A hard link is a second name
    /// of the same file, on the same disk: the file is there for as
    /// long as one of its names is. A folder cannot have one: a hard
    /// link to a folder is a new folder with a hard link to each file
    /// in it. `how` says what happens to a name
    /// that is already there: a file or a link may be replaced by the
    /// link, a folder never is.
    Link {
        from: Vec<PathBuf>,
        to: PathBuf,
        hard: bool,
        #[serde(default = "How::keeping_both")]
        how: How,
    },
    /// When it was changed and when it was read last. One that is None
    /// stays as it is.
    Dates {
        path: PathBuf,
        modified: Option<SystemTime>,
        accessed: Option<SystemTime>,
    },
    /// The user and the group it belongs to, each by name or by number.
    /// One that is None stays as it is. Not on Windows.
    Owner {
        path: PathBuf,
        user: Option<String>,
        group: Option<String>,
    },
    /// Each file gets the grade beside it: stars, or that it is
    /// rejected (see [`crate::tags`]).
    Rate(Vec<(PathBuf, Grade)>),
    /// Each file gets a star more than it has, up to five, or a star
    /// less. What it has is asked when the job runs.
    RateBy {
        paths: Vec<PathBuf>,
        more: bool,
    },
    /// Each file gets the notes beside it: its title, its keywords
    /// and the like, in the notes file beside it (see
    /// [`crate::sidecar`]).
    Note(Vec<(PathBuf, Vec<crate::xmp::Field>)>),
    /// The notes files of each of these files say the same from now
    /// on: what the one changed last says.
    SyncNotes(Vec<PathBuf>),
    /// Each file or folder gets the tags beside it and no others (see
    /// [`crate::tags::retag`]).
    Tag(Vec<(PathBuf, Vec<String>)>),
    /// Each file or folder gets the tags `tags` as well, or loses
    /// them. What it has is asked when the job runs.
    TagBy {
        paths: Vec<PathBuf>,
        tags: Vec<String>,
        add: bool,
    },
    /// These things of the trash, back to where each was.
    PutBack(Vec<trashed::Item>),
    /// These things of the trash, gone for good.
    Purge(Vec<trashed::Item>),
    /// Everything in the trash, gone for good.
    EmptyTrash,
    /// The disk this path is on, made ready to be taken out: nothing of
    /// it is in use any more, and all that was written to it is on it.
    Eject(PathBuf),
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
                [(_, back)] => format!("Put {} back", name_of(back)),
                many => format!("Put {} items back", many.len()),
            },
            Job::Untrash(paths) => format!("Take {} out of the trash", items(paths)),
            Job::Permissions { path, .. } => format!("Change who may use {}", name_of(path)),
            Job::Pack { from, to } => format!("Pack {} into {}", items(from), name_of(to)),
            Job::Link { from, to, hard, .. } => format!(
                "Make a {} to {} in {}",
                if *hard { "hard link" } else { "link" },
                items(from),
                name_of(to)
            ),
            Job::Dates { path, .. } => format!("Change the dates of {}", name_of(path)),
            Job::Owner { path, .. } => format!("Change who {} belongs to", name_of(path)),
            Job::Rate(grades) => {
                let paths: Vec<_> = grades.iter().map(|(path, _)| path.clone()).collect();
                match grades.as_slice() {
                    [(_, first), rest @ ..] if rest.iter().all(|(_, grade)| grade == first) => {
                        format!("{}: {}", first.in_words(), items(&paths))
                    }
                    _ => format!("Change the stars of {}", items(&paths)),
                }
            }
            Job::RateBy { paths, more: true } => format!("A star more: {}", items(paths)),
            Job::RateBy { paths, more: false } => format!("A star less: {}", items(paths)),
            Job::Note(notes) => {
                let paths: Vec<_> = notes.iter().map(|(path, _)| path.clone()).collect();
                format!("Change the notes of {}", items(&paths))
            }
            Job::SyncNotes(paths) => format!("Bring the notes files of {} in sync", items(paths)),
            Job::Tag(tags) => {
                let paths: Vec<_> = tags.iter().map(|(path, _)| path.clone()).collect();
                format!("Change the tags of {}", items(&paths))
            }
            Job::TagBy {
                paths,
                tags,
                add: true,
            } => format!("Tag {}: {}", items(paths), tags.join(", ")),
            Job::TagBy {
                paths,
                tags,
                add: false,
            } => format!("Take {} off {}", tags.join(", "), items(paths)),
            Job::PutBack(found) => format!("Take {} out of the trash", trashed::items(found)),
            Job::Purge(found) => format!("Delete {} from the trash", trashed::items(found)),
            Job::EmptyTrash => "Empty the trash".to_owned(),
            Job::Eject(path) => format!("Eject {}", name_of(path)),
        }
    }

    /// How many things it works on.
    fn count(&self) -> usize {
        match self {
            Job::Copy { from, .. }
            | Job::Move { from, .. }
            | Job::Pack { from, .. }
            | Job::Link { from, .. } => from.len(),
            Job::Trash(paths) | Job::Delete(paths) | Job::Untrash(paths) => paths.len(),
            Job::RenameMany(names) => names.len(),
            Job::Rate(grades) => grades.len(),
            Job::RateBy { paths, .. } | Job::SyncNotes(paths) | Job::TagBy { paths, .. } => {
                paths.len()
            }
            Job::Note(notes) => notes.len(),
            Job::Tag(tags) => tags.len(),
            Job::Restore(paths) => paths.len(),
            Job::PutBack(found) | Job::Purge(found) => found.len(),
            Job::Rename { .. }
            | Job::NewFolder { .. }
            | Job::NewFile { .. }
            | Job::Permissions { .. }
            | Job::Dates { .. }
            | Job::Owner { .. }
            | Job::EmptyTrash
            | Job::Eject(_) => 1,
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
    /// Set to make the job wait, and cleared to let it go on. It waits
    /// where it would stop, so a file is not left half copied: the piece
    /// that is being copied is copied first.
    pub pause: AtomicBool,
    /// Bytes of copies that were read again and held against their file,
    /// of the bytes there are to copy, in a job that does that.
    pub checked: AtomicU64,
    /// Whether the job reads its copies again: then it is done when it
    /// copied and checked every byte.
    pub checking: AtomicBool,
    /// How many files inside folders were left because the file there
    /// is not older. Taken into the outcome when the job ends.
    pub(crate) left: AtomicU64,
    /// The name being worked on.
    now: Mutex<String>,
}

/// How often a job that waits looks whether it may go on.
const PAUSE_LOOK: Duration = Duration::from_millis(50);

impl Progress {
    /// The name being worked on.
    pub fn now(&self) -> String {
        self.now.lock().map(|n| n.clone()).unwrap_or_default()
    }

    pub(crate) fn set_now(&self, path: &Path) {
        self.set_now_text(&name_of(path));
    }

    pub(crate) fn set_now_text(&self, text: &str) {
        if let Ok(mut now) = self.now.lock() {
            *now = text.to_owned();
        }
    }

    /// How much is done, from 0 to 1: by bytes where bytes are copied,
    /// else by things.
    pub fn part(&self) -> f32 {
        let part = |done: &AtomicU64, total: &AtomicU64| match total.load(Relaxed) {
            0 => None,
            total => Some((done.load(Relaxed) as f32 / total as f32).min(1.0)),
        };
        let bytes = part(&self.bytes, &self.bytes_total).map(|copied| {
            match self.checking.load(Relaxed) {
                // Half of the work is the reading again.
                true => (copied + part(&self.checked, &self.bytes_total).unwrap_or(0.0)) / 2.0,
                false => copied,
            }
        });
        bytes
            .or_else(|| part(&self.items, &self.items_total))
            .unwrap_or(0.0)
    }

    /// Whether the job was asked to stop. A job that was asked to wait
    /// waits here, until it may go on or is asked to stop.
    pub(crate) fn stopped(&self) -> bool {
        while self.pause.load(Relaxed) && !self.stop.load(Relaxed) {
            std::thread::sleep(PAUSE_LOOK);
        }
        self.stop.load(Relaxed)
    }
}

/// How a job ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// What is there now that was not before, or under another name.
    pub made: Vec<PathBuf>,
    /// How many of the things asked for were done.
    pub done: usize,
    /// How many were left because their name was there already.
    pub skipped: usize,
    /// How many of the things asked for were left out, since no name
    /// in them matches the name filter (`How::only`).
    #[serde(default)]
    pub left_out: usize,
    /// What went wrong, one line for each.
    pub errors: Vec<String>,
    /// Whether it was stopped before the end.
    pub stopped: bool,
    /// The job that undoes what this one did, when it can be undone.
    /// The job named here names in turn the one that does it again:
    /// see [`crate::history`].
    pub undo: Option<Job>,
}

impl Outcome {
    /// The outcome in a sentence, for the status line.
    pub fn summary(&self, job: &Job) -> String {
        // What the name filter left out was not asked for.
        let asked = job.count().saturating_sub(self.left_out);
        let mut said = match (job, self.done == asked) {
            (Job::Rename { name, .. }, true) => format!("Renamed to {name}"),
            (Job::NewFolder { name, .. }, true) => format!("Made the folder {name}"),
            (Job::NewFile { name, .. }, true) => format!("Made the file {name}"),
            (Job::Permissions { path, .. }, true) => {
                format!("Changed who may use {}", name_of(path))
            }
            (Job::Dates { path, .. }, true) => {
                format!("Changed the dates of {}", name_of(path))
            }
            (Job::Owner { path, .. }, true) => {
                format!("Changed who {} belongs to", name_of(path))
            }
            (Job::EmptyTrash, true) => "Emptied the trash".to_owned(),
            (Job::Eject(path), true) => {
                format!("{} can be taken out now", name_of(path))
            }
            (
                Job::Rename { .. }
                | Job::NewFolder { .. }
                | Job::NewFile { .. }
                | Job::Permissions { .. }
                | Job::Dates { .. }
                | Job::Owner { .. }
                | Job::EmptyTrash
                | Job::Eject(_),
                false,
            ) => String::new(),
            (job, all) => {
                let (verb, to) = match job {
                    Job::Copy { to, .. } => ("Copied", format!(" to {}", name_of(to))),
                    Job::Move { to, .. } => ("Moved", format!(" to {}", name_of(to))),
                    Job::Pack { to, .. } => ("Packed", format!(" into {}", name_of(to))),
                    Job::Link { to, .. } => ("Made a link to", format!(" in {}", name_of(to))),
                    Job::Trash(_) => ("Moved", " to the trash".to_owned()),
                    Job::RenameMany(_) => ("Renamed", String::new()),
                    Job::Rate(grades) => match grades.as_slice() {
                        [(_, first), rest @ ..] if rest.iter().all(|(_, g)| g == first) => {
                            ("Rated", format!(": {}", first.in_words().to_lowercase()))
                        }
                        _ => ("Changed the stars of", String::new()),
                    },
                    Job::RateBy { more: true, .. } => ("Gave a star more to", String::new()),
                    Job::RateBy { more: false, .. } => ("Took a star from", String::new()),
                    Job::Note(_) => ("Changed the notes of", String::new()),
                    Job::SyncNotes(_) => ("Brought the notes files of", " in sync".to_owned()),
                    Job::Tag(_) => ("Changed the tags of", String::new()),
                    Job::TagBy { tags, add, .. } => (
                        if *add { "Tagged" } else { "Took tags off" },
                        format!(": {}", tags.join(", ")),
                    ),
                    Job::Restore(_) => ("Put back", String::new()),
                    Job::Untrash(_) | Job::PutBack(_) => ("Took", " out of the trash".to_owned()),
                    Job::Purge(_) => ("Deleted", " from the trash".to_owned()),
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
        if self.left_out > 0 {
            add(format!("{} left out by the name filter", self.left_out));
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

    /// Whether something was left undone because this user may not do
    /// it: the system said so of a file or a folder. Then the
    /// administrator of the machine may (see `admin`).
    pub fn denied(&self) -> bool {
        // What the system says when it refuses: on Unix that the user
        // may not, or that only the owner may; on Windows that access
        // is denied, or that a right is not held.
        let codes: &[u32] = if cfg!(windows) { &[5, 1314] } else { &[13, 1] };
        let said = |error: &String| {
            (codes.iter()).any(|code| error.contains(&format!("(os error {code})")))
        };
        self.errors.iter().any(said)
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
        Job::Copy { from, to, how } => {
            // What is replaced is kept, and what is made is noted, so
            // that the copies can go and the files they replaced come
            // back: see `kept.rs`.
            let keeper = Keeper::new();
            transfer_keeping(from, to, how, false, progress, out, &keeper);
            // Where nothing can be kept, what was replaced is gone, and
            // only a copy that replaced nothing is undone, by moving
            // the copies to the trash.
            out.undo = keeper.undo().or_else(|| {
                (!how.replaces() && !out.made.is_empty()).then(|| Job::Trash(out.made.clone()))
            });
        }
        Job::Move { from, to, how } => {
            let keeper = Keeper::new();
            let moved = transfer_keeping(from, to, how, true, progress, out, &keeper);
            out.undo = keeper.undo().or_else(|| {
                let back: Vec<_> = moved.into_iter().map(|(from, to)| (to, from)).collect();
                (!how.replaces() && !back.is_empty()).then_some(Job::Restore(back))
            });
        }
        // Always done among the archives: see `archive::run`.
        Job::Pack { .. } => {}
        Job::Trash(paths) => {
            let there = to_trash(paths, progress, out);
            if UNTRASH && out.done > 0 {
                out.undo = Some(Job::Untrash(there));
            }
        }
        Job::Untrash(paths) => untrash(paths, out),
        Job::PutBack(found) => trashed::put_back(found, out),
        Job::Purge(found) => trashed::purge(found, out),
        Job::EmptyTrash => trashed::empty(out),
        Job::Eject(path) => match crate::disks::eject(path) {
            Ok(()) => out.done = 1,
            Err(e) => out.errors.push(e),
        },
        Job::Link {
            from,
            to,
            hard,
            how,
        } => link(from, to, *hard, how, progress, out),
        Job::Dates {
            path,
            modified,
            accessed,
        } => match set_dates(path, *modified, *accessed) {
            Ok((was_modified, was_accessed)) => {
                out.undo = Some(Job::Dates {
                    path: path.clone(),
                    modified: modified.and(was_modified),
                    accessed: accessed.and(was_accessed),
                });
                out.done = 1;
            }
            Err(e) => out.errors.push(format!(
                "Could not change the dates of {}: {e}",
                name_of(path)
            )),
        },
        Job::Owner { path, user, group } => {
            match set_owner(path, user.as_deref(), group.as_deref()) {
                Ok((was_user, was_group)) => {
                    out.undo = Some(Job::Owner {
                        path: path.clone(),
                        user: user.as_ref().map(|_| was_user.to_string()),
                        group: group.as_ref().map(|_| was_group.to_string()),
                    });
                    out.done = 1;
                }
                Err(e) => out.errors.push(format!(
                    "Could not change who {} belongs to: {e}",
                    name_of(path)
                )),
            }
        }
        Job::RenameMany(names) => rename_many(names, progress, out),
        Job::Rate(grades) => rate(grades, progress, out),
        Job::RateBy { paths, more } => {
            // What each has is asked here, beside the window.
            let grades: Vec<_> = (paths.iter())
                .map(|path| {
                    let now = crate::tags::of(path).grade();
                    (path.clone(), now.stepped(*more))
                })
                .collect();
            rate(&grades, progress, out)
        }
        Job::Note(notes) => {
            let mut before = Vec::new();
            for (path, fields) in notes {
                if progress.stopped() {
                    out.stopped = true;
                    break;
                }
                progress.set_now(path);
                match crate::tags::note(path, fields) {
                    Ok(was) => {
                        out.done += 1;
                        if was != *fields {
                            before.push((path.clone(), was));
                        }
                    }
                    Err(e) => out.errors.push(format!(
                        "Could not change the notes of {}: {e}",
                        name_of(path)
                    )),
                }
                progress.items.fetch_add(1, Relaxed);
            }
            if !before.is_empty() {
                out.undo = Some(Job::Note(before));
            }
        }
        Job::SyncNotes(paths) => {
            for path in paths {
                if progress.stopped() {
                    out.stopped = true;
                    break;
                }
                progress.set_now(path);
                match crate::sidecar::sync(path) {
                    Ok(_) => out.done += 1,
                    Err(e) => out.errors.push(format!(
                        "Could not bring the notes files of {} in sync: {e}",
                        name_of(path)
                    )),
                }
                progress.items.fetch_add(1, Relaxed);
            }
        }
        Job::Tag(tags) => tag(tags, progress, out),
        Job::TagBy {
            paths,
            tags: names,
            add,
        } => {
            // What each has is asked here, beside the window.
            let tags: Vec<_> = (paths.iter())
                .map(|path| {
                    let had = crate::tags::of(path).given();
                    (path.clone(), crate::tags::with_tags(&had, names, *add))
                })
                .collect();
            tag(&tags, progress, out)
        }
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

/// Gives each file its grade until asked to stop. What undoes it gives
/// each file that was changed the grade it had.
fn rate(grades: &[(PathBuf, Grade)], progress: &Progress, out: &mut Outcome) {
    let mut before = Vec::new();
    for (path, grade) in grades {
        if progress.stopped() {
            out.stopped = true;
            break;
        }
        progress.set_now(path);
        match crate::tags::rate(path, *grade) {
            Ok(was) => {
                out.done += 1;
                if was != *grade {
                    before.push((path.clone(), was));
                }
            }
            Err(e) => out.errors.push(format!(
                "Could not change the stars of {}: {e}",
                name_of(path)
            )),
        }
        progress.items.fetch_add(1, Relaxed);
    }
    if !before.is_empty() {
        out.undo = Some(Job::Rate(before));
    }
}

/// Gives each file or folder its tags until asked to stop. What undoes
/// it gives each that was changed the tags it had.
fn tag(tags: &[(PathBuf, Vec<String>)], progress: &Progress, out: &mut Outcome) {
    let mut before = Vec::new();
    for (path, names) in tags {
        if progress.stopped() {
            out.stopped = true;
            break;
        }
        progress.set_now(path);
        match crate::tags::retag(path, names) {
            Ok(was) => {
                out.done += 1;
                if was != *names {
                    before.push((path.clone(), was));
                }
            }
            Err(e) => out.errors.push(format!(
                "Could not change the tags of {}: {e}",
                name_of(path)
            )),
        }
        progress.items.fetch_add(1, Relaxed);
    }
    if !before.is_empty() {
        out.undo = Some(Job::Tag(before));
    }
}

/// How many things are moved to the trash in one request. The system's
/// trash is found anew for each request, which costs more than the move
/// itself; and a job can only be stopped between two of them.
const TRASHED_AT_ONCE: usize = 64;

/// Moves each of `paths` to the trash, some at a time. One that is not
/// there is named: the trash would take it without a word. Gives the
/// ones that were there.
fn to_trash(paths: &[PathBuf], progress: &Progress, out: &mut Outcome) -> Vec<PathBuf> {
    let (paths, gone): (Vec<PathBuf>, Vec<PathBuf>) =
        (paths.iter().cloned()).partition(|path| fs::symlink_metadata(path).is_ok());
    for path in &gone {
        out.errors.push(format!(
            "Could not move {} to the trash: it is not there any more",
            name_of(path)
        ));
        progress.items.fetch_add(1, Relaxed);
    }
    for some in paths.chunks(TRASHED_AT_ONCE) {
        if progress.stopped() {
            out.stopped = true;
            return paths;
        }
        progress.set_now(&some[0]);
        if trash_all(some).is_ok() {
            out.done += some.len();
            progress.items.fetch_add(some.len() as u64, Relaxed);
            continue;
        }
        // One of them could not go: each is tried by itself, so that
        // the rest still goes and the one is named. What went already
        // is not there any more.
        let left: Vec<PathBuf> = (some.iter())
            .filter(|path| fs::symlink_metadata(path).is_ok())
            .cloned()
            .collect();
        out.done += some.len() - left.len();
        progress
            .items
            .fetch_add((some.len() - left.len()) as u64, Relaxed);
        each(&left, progress, out, "move to the trash", |path| {
            trash_all(&[path])
        });
    }
    paths
}

/// Moves `paths` to the system's trash.
#[cfg(not(target_os = "android"))]
fn trash_all<P: AsRef<Path>>(paths: &[P]) -> Result<(), String> {
    trash::delete_all(paths).map_err(|e| e.to_string())
}

/// Android has no trash that an app can put files in: nothing is moved,
/// and the app offers to delete for good instead.
#[cfg(target_os = "android")]
fn trash_all<P: AsRef<Path>>(_paths: &[P]) -> Result<(), String> {
    Err("Android has no trash: delete them for good instead".into())
}

/// Whether this system has a trash that files can be moved to. Not
/// Android.
pub const CAN_TRASH: bool = cfg!(not(target_os = "android"));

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
    match rename_new(path, &to) {
        Ok(()) => Ok(to),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(format!(
            "Could not rename {old}: {name} is already there. Choose another name"
        )),
        Err(e) => Err(format!("Could not rename {old}: {e}")),
    }
}

/// Gives what is at `from` the path `to`, where nothing is. What is at
/// `to` after all, as it may have come there a moment ago, is never
/// replaced: that is an error of the kind `AlreadyExists`.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match rename_where_free(from, to) {
        // Where the case of letters does not count, a name that differs
        // only in case finds the file itself, which is not in the way.
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && finds_itself(from, to) => {
            fs::rename(from, to)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "something named {} is there now, so it was left alone",
                name_of(to)
            ),
        )),
        went => went,
    }
}

/// Whether `to` is another spelling of the name `from`, and there only
/// as that: the folder does not list `to` as a name of its own.
fn finds_itself(from: &Path, to: &Path) -> bool {
    let listed = || {
        let names = from.parent().and_then(|dir| fs::read_dir(dir).ok());
        names.is_none_or(|mut names| {
            names.any(|e| e.is_ok_and(|e| Some(e.file_name().as_os_str()) == to.file_name()))
        })
    };
    from != to
        && from.parent() == to.parent()
        && name_of(from).to_lowercase() == name_of(to).to_lowercase()
        && !listed()
}

/// The rename behind [`rename_new`]: the system looks whether the name is
/// free and takes it in one step, so nothing can come in between.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_where_free(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    // What a disk says that cannot do that.
    let cannot = [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP];
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Err(e) if cannot.contains(&e) => look_and_rename(from, to),
        went => went.map_err(io::Error::from),
    }
}

/// Android ends a program that asks for a call it does not know, and
/// Windows has none that the standard library reaches.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rename_where_free(from: &Path, to: &Path) -> io::Result<()> {
    look_and_rename(from, to)
}

/// As [`rename_where_free`], in two steps that follow each other at once.
fn look_and_rename(from: &Path, to: &Path) -> io::Result<()> {
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

fn new_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let made = dir.join(name);
    if fs::symlink_metadata(&made).is_ok() {
        return Err(format!(
            "Could not make the folder: {name} is already there. Choose another name"
        ));
    }
    fs::create_dir(&made)
        .map_err(|e| format!("Could not make the folder {name}: {e}{}", whose(dir, &e)))?;
    Ok(made)
}

/// Why the system refused to let something be made in `dir`, when it
/// refused because `dir` belongs to someone else: said after the
/// system's own words.
fn whose(dir: &Path, e: &io::Error) -> String {
    if e.kind() != io::ErrorKind::PermissionDenied {
        return String::new();
    }
    let Some(owner) = crate::info::owner_if_not_yours(dir) else {
        return String::new();
    };
    let folder = name_of(dir);
    let mut said =
        format!(". {folder} belongs to {owner}, so only {owner} may make anything in it");
    if owner == "root" {
        said.push_str(
            ". A disk formatted as btrfs or ext4 belongs to root until it is given to you once, \
             as with `sudo chown $USER: <where it is mounted>`",
        );
    }
    said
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
        Err(e) => Err(format!(
            "Could not make the file {name}: {e}{}",
            whose(dir, &e)
        )),
    }
}

/// The names that `names` would give, in the folders they are in, or
/// why they cannot be given: a name that is not one, two that are the
/// same, or one that is taken by a file that is not being renamed.
pub fn check_names(names: &[(PathBuf, String)]) -> Result<(), String> {
    let mut given = std::collections::HashSet::new();
    let mut folded = std::collections::HashSet::new();
    let leaving: std::collections::HashSet<&Path> =
        names.iter().map(|(path, _)| path.as_path()).collect();
    for (path, name) in names {
        check_name(name).map_err(|e| format!("{e}: {}", name_of(path)))?;
        let to = path.with_file_name(name);
        if !given.insert(to.clone()) {
            return Err(format!("Two would be named {name}"));
        }
        let small = path.with_file_name(name.to_lowercase());
        if !folded.insert(small) && folds_case(path) {
            return Err(format!(
                "Two would be named {name}, since this disk takes capital and small letters \
                 for the same"
            ));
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

/// Renames each of `names`, each once the name it is to have is free. Only
/// where names change places in a circle does one of them wait under a
/// hidden name. One that fails keeps its old name, and so does each that
/// was to have that name.
fn rename_many(names: &[(PathBuf, String)], progress: &Progress, out: &mut Outcome) {
    let names: Vec<_> = (names.iter())
        .filter(|(path, name)| path.file_name() != Some(std::ffi::OsStr::new(name)))
        .cloned()
        .collect();
    if let Err(e) = check_names(&names) {
        out.errors.push(format!("Could not rename: {e}"));
        return;
    }
    // Who has the name that another is to have, as the disk tells names
    // apart.
    let folded: Vec<bool> = names.iter().map(|(path, _)| folds_case(path)).collect();
    let key = |path: &Path, folds: bool| match folds {
        true => path.with_file_name(name_of(path).to_lowercase()),
        false => path.to_owned(),
    };
    let to: Vec<PathBuf> = (names.iter())
        .map(|(path, name)| path.with_file_name(name))
        .collect();
    let has: HashMap<PathBuf, usize> = (names.iter().zip(&folded).enumerate())
        .map(|(at, ((path, _), folds))| (key(path, *folds), at))
        .collect();
    let in_the_way = |at: usize| {
        let other = has.get(&key(&to[at], folded[at])).copied();
        other.filter(|other| *other != at)
    };
    // The one that waits for the name each has.
    let mut waiter = vec![None; names.len()];
    for at in 0..names.len() {
        if let Some(other) = in_the_way(at) {
            waiter[other] = Some(at);
        }
    }
    let mut went: Vec<Option<Result<(), String>>> = vec![None; names.len()];
    // First those whose names are free, each followed by the one that
    // waits for the name it had; what is left then are circles.
    let free = (0..names.len()).filter(|at| in_the_way(*at).is_none());
    for first in free.chain(0..names.len()) {
        if went[first].is_some() {
            continue;
        }
        if progress.stopped() {
            out.stopped = true;
            break;
        }
        let mut chain = vec![first];
        while let Some(next) = waiter[chain[chain.len() - 1]].filter(|next| *next != first) {
            chain.push(next);
        }
        let circle = in_the_way(first).is_some();
        for (at, result) in rename_chain(&names, &to, &chain, circle, progress) {
            went[at] = Some(result);
            progress.items.fetch_add(1, Relaxed);
        }
    }
    let mut back = Vec::new();
    for (((path, _), to), went) in names.iter().zip(&to).zip(went) {
        match went {
            Some(Ok(())) => {
                back.push((to.clone(), name_of(path)));
                out.made.push(to.clone());
                out.done += 1;
            }
            Some(Err(e)) => (out.errors).push(format!("Could not rename {}: {e}", name_of(path))),
            None => {}
        }
    }
    if !back.is_empty() {
        out.undo = Some(Job::RenameMany(back));
    }
}

/// Renames those of `names` that `chain` lists, each of which gets the
/// name that the one before it had. In a `circle` the first gets the name
/// of the last: it waits under a hidden name for it, and all of them keep
/// their old names when one fails.
fn rename_chain(
    names: &[(PathBuf, String)],
    to: &[PathBuf],
    chain: &[usize],
    circle: bool,
    progress: &Progress,
) -> Vec<(usize, Result<(), String>)> {
    if !circle {
        let one = |at: &usize| {
            progress.set_now(&names[*at].0);
            let went = rename_new(&names[*at].0, &to[*at]);
            (*at, went.map_err(|e| e.to_string()))
        };
        return chain.iter().map(one).collect();
    }
    let all = |e: String| chain.iter().map(|at| (*at, Err(e.clone()))).collect();
    let first = &names[chain[0]].0;
    let part = part_name(first);
    if let Err(e) = rename_new(first, &part) {
        return all(e.to_string());
    }
    let mut done: Vec<(&Path, &Path)> = Vec::new();
    let steps = (chain[1..].iter())
        .map(|at| (names[*at].0.as_path(), to[*at].as_path()))
        .chain([(part.as_path(), to[chain[0]].as_path())]);
    for (from, to) in steps {
        progress.set_now(from);
        let Err(e) = rename_new(from, to) else {
            done.push((from, to));
            continue;
        };
        for (from, to) in done.into_iter().rev() {
            let _ = rename_new(to, from);
        }
        return match rename_new(&part, first) {
            Ok(()) => all(e.to_string()),
            Err(back) => all(format!(
                "{e}. {} is named {} now, since it could not get its name back: {back}",
                name_of(first),
                name_of(&part)
            )),
        };
    }
    chain.iter().map(|at| (*at, Ok(()))).collect()
}

/// Puts each first path back at the second, without replacing anything
/// that is there now.
fn restore(paths: &[(PathBuf, PathBuf)], progress: &Progress, out: &mut Outcome) {
    restore_each(paths, progress, out);
    out.undo = restored(paths, &out.made);
}

/// The job that takes back a [`Job::Restore`] of `paths`, of which
/// `made` are where they went: each of those goes to where it came from,
/// the last one first.
pub(crate) fn restored(paths: &[(PathBuf, PathBuf)], made: &[PathBuf]) -> Option<Job> {
    let again: Vec<_> = (paths.iter().rev())
        .filter(|(_, back)| made.contains(back))
        .map(|(now, back)| (back.clone(), now.clone()))
        .collect();
    (!again.is_empty()).then_some(Job::Restore(again))
}

fn restore_each(paths: &[(PathBuf, PathBuf)], progress: &Progress, out: &mut Outcome) {
    for (now, back) in paths {
        if progress.stopped() {
            out.stopped = true;
            return;
        }
        progress.set_now(back);
        let went = match fs::symlink_metadata(back) {
            Ok(_) => Err(format!("{} is there again", name_of(back))),
            Err(_) => match rename_new(now, back) {
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                    let ask = copy::Ask {
                        flush_each: !copy::FLUSHES_DISK,
                        only_newer: false,
                        into: false,
                    };
                    let copier = copy::Copier::new(progress, false).noting();
                    match copier.tree(now, back, ask) {
                        Ok(true) => take_away(now, back, &copier.take_noted(), &[], None),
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
/// trash of macOS cannot be asked from outside the Finder, and Android
/// has none.
const UNTRASH: bool = cfg!(any(
    windows,
    all(unix, not(any(target_os = "macos", target_os = "android")))
));

/// Takes `paths` out of the trash, each the one put there last.
#[cfg(any(
    windows,
    all(unix, not(any(target_os = "macos", target_os = "android")))
))]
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
            // They go back to the trash the way they came.
            out.undo = Some(Job::Trash(made.clone()));
            out.made.extend(made);
        }
        Err(e) => out
            .errors
            .push(format!("Could not take them out of the trash: {e}")),
    }
}

#[cfg(target_os = "macos")]
fn untrash(_paths: &[PathBuf], out: &mut Outcome) {
    out.errors
        .push("The trash of this system can only be emptied from the Finder".into());
}

#[cfg(target_os = "android")]
fn untrash(_paths: &[PathBuf], out: &mut Outcome) {
    out.errors.push("Android has no trash".into());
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

/// Makes a link in the folder `to` to each of `from`. What is made can
/// be undone: a link that replaced nothing by moving it to the trash,
/// which leaves what it leads to, and one that replaced a file by
/// putting the kept file back.
fn link(
    from: &[PathBuf],
    to: &Path,
    hard: bool,
    how: &How,
    progress: &Progress,
    out: &mut Outcome,
) {
    let keeper = Keeper::new();
    let only = Only::new(&how.only, from);
    for source in from {
        if progress.stopped() {
            out.stopped = true;
            break;
        }
        progress.set_now(source);
        let ask = LinkAsk {
            hard,
            how,
            only: only.as_ref(),
        };
        match link_one(source, to, ask, &keeper, progress, &mut out.errors) {
            Ok(Linked::LeftOut) => out.left_out += 1,
            Ok(Linked::Stopped) => {
                out.stopped = true;
                break;
            }
            Ok(Linked::Made(made)) => {
                out.made.push(made);
                out.done += 1;
            }
            Ok(Linked::Skipped) => out.skipped += 1,
            Err(e) => out
                .errors
                .push(format!("Could not make a link to {}: {e}", name_of(source))),
        }
        progress.items.fetch_add(1, Relaxed);
    }
    // The files in folders that stayed, since the file that would have
    // had its name was not newer.
    out.skipped += progress.left.swap(0, Relaxed) as usize;
    out.undo = keeper.undo().or_else(|| {
        (!how.replaces() && !out.made.is_empty()).then(|| Job::Trash(out.made.clone()))
    });
}

/// What became of one thing a link was asked for.
enum Linked {
    Made(PathBuf),
    /// Its name was there, and was left alone.
    Skipped,
    /// The job was asked to stop while a folder was gone through.
    Stopped,
    /// Nothing in it matches the name filter.
    LeftOut,
}

/// What links a job makes.
#[derive(Clone, Copy)]
struct LinkAsk<'a> {
    hard: bool,
    how: &'a How,
    /// The name filter: only what it takes gets a link.
    only: Option<&'a Only>,
}

/// A link to `source` in the folder `to`, under the name of `source`.
/// When that name is taken, `how` says what happens: the link gets a
/// name like it, or stays unmade, or takes the place of the file or the
/// link that is there. A folder that is there is never replaced.
///
/// A folder cannot have a second name. A hard link to one is a new
/// folder like it, with a hard link to each file in it and in the
/// folders below ([`link_folder`]): what goes wrong with one of those
/// is added to `errors`, and the rest is still made.
fn link_one(
    source: &Path,
    to: &Path,
    ask: LinkAsk<'_>,
    keeper: &Keeper,
    progress: &Progress,
    errors: &mut Vec<String>,
) -> Result<Linked, String> {
    let LinkAsk { hard, how, only } = ask;
    let raw = source
        .file_name()
        .ok_or("it has no name to be found under")?;
    let name = raw.to_string_lossy().into_owned();
    let meta = fs::symlink_metadata(source).map_err(|e| e.to_string())?;
    if only.is_some_and(|only| !only.takes(source, meta.is_dir())) {
        return Ok(Linked::LeftOut);
    }
    // A link to a folder leads to all of it: with a name filter, a
    // folder like it is made, with a link to each file that is taken.
    let folder = (hard || only.is_some()) && meta.is_dir();
    if folder && is_in(to, source) {
        return Err("a folder cannot go into itself".into());
    }
    if folder && hard && !same_disk(&meta, to) {
        return Err(
            "all names of a file are on one disk, and that folder is on another. Make a link \
             to it instead"
                .into(),
        );
    }
    let mut dest = to.join(raw);
    let mut replaces = false;
    // What happens to the files of a folder whose names are in the
    // folder that is there. None while the folder is a new one.
    let mut inside = None;
    if let Ok(there) = fs::symlink_metadata(&dest) {
        // A link beside what it leads to is a second one by another name.
        let here = source.parent() == Some(to);
        match if here { Clash::KeepBoth } else { how.of(&name) } {
            Clash::Skip => return Ok(Linked::Skipped),
            Clash::KeepBoth => dest = to.join(free_name(to, &name)),
            // A folder is put into the folder there, as a copy is.
            clash @ (Clash::Replace | Clash::Newer) if folder && there.is_dir() => {
                inside = Some(clash)
            }
            Clash::Replace | Clash::Newer if folder => {
                return Err(format!(
                    "{name} is a file there and a folder here, so it was left alone"
                ));
            }
            clash @ (Clash::Replace | Clash::Newer) => {
                if there.is_dir() {
                    return Err(format!(
                        "{name} is a folder there, and a link does not take the place of a \
                         folder, so it was left alone"
                    ));
                }
                let is_newer = newer(meta.modified().ok(), there.modified().ok());
                if clash == Clash::Newer && !is_newer {
                    return Ok(Linked::Skipped);
                }
                replaces = true;
            }
        }
    }
    if folder {
        let whole = link_folder(source, &dest, inside, false, ask, keeper, progress, errors)
            .map_err(|e| e.to_string())?;
        return Ok(match whole {
            true => Linked::Made(dest),
            false => Linked::Stopped,
        });
    }
    if !replaces {
        make_link(source, &dest, hard, meta.is_dir())?;
        keeper.made(&dest);
        return Ok(Linked::Made(dest));
    }
    replace_by_link(source, &dest, hard, keeper).map(|()| Linked::Made(dest))
}

/// Whether the folder `to` is on the disk of what `meta` is of, as far
/// as the system says: a hard link is a name on the disk of its file.
#[cfg(unix)]
fn same_disk(meta: &fs::Metadata, to: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    fs::metadata(to).map_or(true, |there| there.dev() == meta.dev())
}

/// Not asked on other systems: there each file says it when its link
/// is made.
#[cfg(not(unix))]
fn same_disk(_meta: &fs::Metadata, _to: &Path) -> bool {
    true
}

/// Makes the folder `dest` like the folder `source`: a folder for each
/// folder in it, and a hard link to each file, so that the files are
/// there under both and take their room once. A link in it is made
/// again as the link it is. With a name filter (`ask.only`), only the
/// files it takes get a link, and only the folders that hold one are
/// made; then a link that is not hard is made to each file, since a
/// link to the folder would lead to all of it.
///
/// `inside` says what happens to a file whose name is in `dest`, which
/// was there before: it is replaced by the link, or only when it is
/// older. None for a `dest` that is new; `in_new` says that a folder
/// above it is, which was noted as a whole for the undoing. What goes
/// wrong with one file is added to `errors`. Returns false when the job
/// was asked to stop.
#[allow(clippy::too_many_arguments)]
fn link_folder(
    source: &Path,
    dest: &Path,
    inside: Option<Clash>,
    in_new: bool,
    ask: LinkAsk<'_>,
    keeper: &Keeper,
    progress: &Progress,
    errors: &mut Vec<String>,
) -> io::Result<bool> {
    let new = match fs::create_dir(dest) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && inside.is_some() => false,
        Err(e) => return Err(e),
    };
    if new && !in_new {
        keeper.made(dest);
    }
    let noted = new || in_new;
    for entry in fs::read_dir(source)? {
        if progress.stopped() {
            return Ok(false);
        }
        let entry = entry?;
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        progress.set_now(&from);
        // Asked of the folder that is open, and never follows a link.
        let meta = entry.metadata()?;
        if let Some(only) = ask.only
            && !only.takes(&from, meta.is_dir())
        {
            continue;
        }
        if meta.is_dir() {
            match link_folder(&from, &to, inside, noted, ask, keeper, progress, errors) {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(e) => errors.push(format!("Could not make the folder {}: {e}", name_of(&from))),
            }
            continue;
        }
        let there = match new {
            true => None,
            false => fs::symlink_metadata(&to).ok(),
        };
        let made = match (there, inside) {
            (None, _) => make_link(&from, &to, ask.hard, false).map(|()| {
                if !noted {
                    keeper.made(&to);
                }
            }),
            (Some(there), _) if there.is_dir() => Err(format!(
                "{} is a folder there and a file here, so it was left alone",
                name_of(&from)
            )),
            (Some(there), Some(Clash::Newer))
                if !newer(meta.modified().ok(), there.modified().ok()) =>
            {
                progress.left.fetch_add(1, Relaxed);
                Ok(())
            }
            (Some(_), _) => replace_by_link(&from, &to, ask.hard, keeper),
        };
        if let Err(e) = made {
            errors.push(format!("Could not make a link to {}: {e}", name_of(&from)));
        }
    }
    Ok(true)
}

/// Puts a link to `source` in the place of the file or the link `dest`.
fn replace_by_link(source: &Path, dest: &Path, hard: bool, keeper: &Keeper) -> Result<(), String> {
    // It is a name of that file already.
    if hard && same_file(source, dest) {
        return Ok(());
    }
    let folder = fs::metadata(source).is_ok_and(|meta| meta.is_dir());
    // As a copy: the link is made whole under a hidden name beside the
    // file, and takes its name over.
    let part = part_name(dest);
    make_link(source, &part, hard, folder)?;
    let kept = keeper.keep(dest);
    match fs::rename(&part, dest) {
        Ok(()) => {
            // Two names of one file: the system says the rename is done
            // and leaves both.
            let _ = fs::remove_file(&part);
            if let Some(kept) = kept {
                keeper.replaced(kept);
            }
            Ok(())
        }
        Err(e) => {
            if let Some(kept) = kept {
                keeper.give_back(kept);
            }
            let _ = fs::remove_file(&part);
            Err(e.to_string())
        }
    }
}

/// Whether the two paths are names of one file, as far as the system
/// says.
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_a: &Path, _b: &Path) -> bool {
    false
}

/// Makes the link `dest` to `source`: one that leads to it, or a hard
/// link.
fn make_link(source: &Path, dest: &Path, hard: bool, folder: bool) -> Result<(), String> {
    if !hard {
        return soft_link(source, dest, folder).map_err(|e| match e.raw_os_error() {
            // Windows keeps links for administrators.
            Some(1314) if cfg!(windows) => format!(
                "{e}. Windows lets a user make links only when Developer Mode is on in \
                 its settings"
            ),
            _ => e.to_string(),
        });
    }
    match fs::hard_link(source, dest) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => Err(
            "all names of a file are on one disk, and that folder is on another. Make a link \
             to it instead"
                .into(),
        ),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(unix)]
fn soft_link(source: &Path, dest: &Path, _folder: bool) -> io::Result<()> {
    std::os::unix::fs::symlink(source, dest)
}

/// Windows has one kind of link to a file and another to a folder.
#[cfg(windows)]
fn soft_link(source: &Path, dest: &Path, folder: bool) -> io::Result<()> {
    match folder {
        true => std::os::windows::fs::symlink_dir(source, dest),
        false => std::os::windows::fs::symlink_file(source, dest),
    }
}

/// A time as the system counts it: seconds since 1970, and the part of
/// a second. None is the mark for a time that is to stay as it is.
#[cfg(unix)]
// The part of a second is a number of another width on some systems.
#[allow(clippy::unnecessary_cast)]
fn timespec(time: Option<SystemTime>) -> rustix::fs::Timespec {
    let (secs, nanos) = match time {
        None => (0, rustix::fs::UTIME_OMIT as i64),
        Some(time) => match time.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(after) => (after.as_secs() as i64, i64::from(after.subsec_nanos())),
            // Before 1970 the seconds are below zero, and the part of a
            // second still counts up.
            Err(before) => {
                let before = before.duration();
                match before.subsec_nanos() {
                    0 => (-(before.as_secs() as i64), 0),
                    nanos => (
                        -(before.as_secs() as i64) - 1,
                        1_000_000_000 - i64::from(nanos),
                    ),
                }
            }
        },
    };
    rustix::fs::Timespec {
        tv_sec: secs,
        tv_nsec: nanos as _,
    }
}

/// Sets when `path` was changed and read, each where one is given, and
/// says what they were. A link gets the dates itself, not what it leads
/// to.
#[cfg(unix)]
fn set_dates(
    path: &Path,
    modified: Option<SystemTime>,
    accessed: Option<SystemTime>,
) -> io::Result<(Option<SystemTime>, Option<SystemTime>)> {
    use rustix::fs::{AtFlags, CWD, Timestamps};
    let meta = fs::symlink_metadata(path)?;
    let times = Timestamps {
        last_access: timespec(accessed),
        last_modification: timespec(modified),
    };
    // By its path, so that a file that may not be opened can be changed
    // too.
    rustix::fs::utimensat(CWD, path, &times, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok((meta.modified().ok(), meta.accessed().ok()))
}

#[cfg(windows)]
fn set_dates(
    path: &Path,
    modified: Option<SystemTime>,
    accessed: Option<SystemTime>,
) -> io::Result<(Option<SystemTime>, Option<SystemTime>)> {
    use std::os::windows::fs::OpenOptionsExt as _;
    // The right to write what is known about a file, which is all this
    // needs; and the two marks that let a folder be opened, and a link
    // as itself.
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let meta = fs::symlink_metadata(path)?;
    let file = fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut times = fs::FileTimes::new();
    if let Some(modified) = modified {
        times = times.set_modified(modified);
    }
    if let Some(accessed) = accessed {
        times = times.set_accessed(accessed);
    }
    file.set_times(times)?;
    Ok((meta.modified().ok(), meta.accessed().ok()))
}

/// Gives `path` to the user and the group named, each where one is
/// named, and says the numbers of those it belonged to. A link is given
/// itself, not what it leads to.
#[cfg(unix)]
fn set_owner(path: &Path, user: Option<&str>, group: Option<&str>) -> Result<(u32, u32), String> {
    use std::os::unix::fs::MetadataExt as _;
    let user = match user {
        Some(name) => Some(
            crate::info::user_id(name)
                .ok_or(format!("there is no user named {name} on this computer"))?,
        ),
        None => None,
    };
    let group = match group {
        Some(name) => Some(
            crate::info::group_id(name)
                .ok_or(format!("there is no group named {name} on this computer"))?,
        ),
        None => None,
    };
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    std::os::unix::fs::lchown(path, user, group).map_err(|e| e.to_string())?;
    Ok((meta.uid(), meta.gid()))
}

#[cfg(not(unix))]
fn set_owner(
    _path: &Path,
    _user: Option<&str>,
    _group: Option<&str>,
) -> Result<(u32, u32), String> {
    Err("on Windows the owner is changed in the Security tab of Explorer's Properties".into())
}

/// Adds the bytes of the files under `path` to what there is to copy,
/// as far as they can be read, and as they are found: the copy does not
/// wait for the count.
fn count_under(path: &Path, progress: &Progress, only: Option<&Only>) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_file() && only.is_none_or(|only| only.takes_file(path)) {
        progress.bytes_total.fetch_add(meta.len(), Relaxed);
    } else if meta.is_dir() {
        count_in(path, progress, only);
    }
}

/// As [`count_under`], for what is in the folder `dir`. Each entry is
/// asked of the folder that is open, which is the cheapest way.
fn count_in(dir: &Path, progress: &Progress, only: Option<&Only>) {
    let Ok(inside) = fs::read_dir(dir) else {
        return;
    };
    for entry in inside.flatten() {
        if progress.stopped() {
            return;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            count_in(&entry.path(), progress, only);
        } else if kind.is_file()
            && only.is_none_or(|only| only.takes_name(&entry.file_name().to_string_lossy()))
            && let Ok(meta) = entry.metadata()
        {
            progress.bytes_total.fetch_add(meta.len(), Relaxed);
        }
    }
}

/// Copies or moves each of `from` into the folder `to`. Returns where
/// each that went came from and where it is now. What is replaced is
/// gone.
pub(crate) fn transfer(
    from: &[PathBuf],
    to: &Path,
    how: &How,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
) -> Vec<(PathBuf, PathBuf)> {
    transfer_keeping(from, to, how, moving, progress, out, &Keeper::off())
}

/// As [`transfer`], with `keeper` keeping what is replaced and noting
/// what is done, for the undoing of it.
fn transfer_keeping(
    from: &[PathBuf],
    to: &Path,
    how: &How,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
    keeper: &Keeper,
) -> Vec<(PathBuf, PathBuf)> {
    let verb = if moving { "move" } else { "copy" };
    progress.checking.store(how.verify, Relaxed);
    // One for the whole job: two names of one file stay two names of
    // one file, wherever among what is copied they are.
    let only = Only::new(&how.only, from);
    let mut copier = (copy::Copier::new(progress, how.verify).keeping(keeper)).only(only.as_ref());
    if moving {
        copier = copier.noting();
    }
    // The bytes are counted while the first of them are copied already.
    let went = std::thread::scope(|scope| {
        if !moving {
            let only = only.as_ref();
            scope.spawn(move || (from.iter()).for_each(|path| count_under(path, progress, only)));
        }
        let mut went = Vec::new();
        for source in from {
            if progress.stopped() {
                out.stopped = true;
                return went;
            }
            progress.set_now(source);
            match transfer_one(source, to, how, moving, &copier, keeper, &went) {
                Ok(Moved::Done(made)) => {
                    went.push((source.clone(), made.clone()));
                    out.made.push(made);
                    out.done += 1;
                }
                Ok(Moved::Skipped) => out.skipped += 1,
                Ok(Moved::LeftOut) => out.left_out += 1,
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
    });
    // The files in folders that stayed as they were, since the file
    // that would have replaced each was not newer.
    out.skipped += progress.left.swap(0, Relaxed) as usize;
    // A disk that is made to be pulled out has what was copied to it
    // when the job says it is done.
    if !moving
        && !went.is_empty()
        && copy::pulled_out(to)
        && let Err(e) = copy::flush_disk(to)
    {
        out.errors.push(format!(
            "Could not make sure that all of it is on the disk of {}: {e}",
            name_of(to)
        ));
    }
    went
}

enum Moved {
    Done(PathBuf),
    Skipped,
    /// Nothing in it matches the name filter.
    LeftOut,
    Stopped,
}

fn transfer_one(
    source: &Path,
    to: &Path,
    how: &How,
    moving: bool,
    copier: &copy::Copier,
    keeper: &Keeper,
    went: &[(PathBuf, PathBuf)],
) -> Result<Moved, String> {
    let progress = copier.progress;
    let raw = source.file_name().ok_or("it has no name to arrive under")?;
    let name = raw.to_string_lossy().into_owned();
    let meta = fs::symlink_metadata(source).map_err(|e| e.to_string())?;
    let only = copier.only;
    if only.is_some_and(|only| !only.takes(source, meta.is_dir())) {
        return Ok(Moved::LeftOut);
    }
    // A folder of which only some files go: it is never moved whole.
    let picking = only.is_some() && meta.is_dir();
    if meta.is_dir() && is_in(to, source) {
        return Err("a folder cannot go into itself".into());
    }
    // Also when a link or a second mount leads to the folder it is in.
    let here = source.parent().is_some_and(|dir| same_folder(dir, to));
    if here && moving {
        // It is where it is asked to be.
        return Ok(Moved::Skipped);
    }
    let mut dest = to.join(raw);
    let mut merge = false;
    let mut only_newer = false;
    // Whether a file there is replaced by this one.
    let mut replaces = false;
    // Whether it is written into the file there, which has other names.
    let mut into = false;
    if let Ok(there) = fs::symlink_metadata(&dest) {
        // A copy into its own folder is a second one by another name.
        match if here { Clash::KeepBoth } else { how.of(&name) } {
            Clash::Skip => return Ok(Moved::Skipped),
            Clash::KeepBoth => dest = to.join(free_name(to, &name)),
            // What is there came with this job, by a name that differs
            // only in case: nobody said that it can be replaced.
            _ if went.iter().any(|(_, made)| only_case_differs(made, &dest)) => {
                return Err(format!(
                    "{name} and another name that arrived with it differ only in capital \
                     letters, which the disk there takes for one name. Give one of them \
                     another name first"
                ));
            }
            clash @ (Clash::Replace | Clash::Newer) => match (meta.is_dir(), there.is_dir()) {
                (true, true) => {
                    merge = true;
                    only_newer = clash == Clash::Newer;
                }
                (false, false) => {
                    let is_newer = newer(meta.modified().ok(), there.modified().ok());
                    if clash == Clash::Newer && !is_newer {
                        return Ok(Moved::Skipped);
                    }
                    replaces = true;
                    into = how.into && meta.is_file() && copy::has_other_names(&dest);
                }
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
    // What is written into a file is copied, also on one disk: a rename
    // would put another file under the name.
    if moving && !into {
        let renamed = match merge || picking {
            // Each name is moved into the folder that is there. What
            // that replaces is not kept, and the folders it takes away
            // here are not noted: it cannot be undone.
            true => (if merge { Ok(()) } else { fs::create_dir(&dest) })
                .and_then(|()| {
                    let ask = Into {
                        only_newer,
                        into: how.into,
                        only,
                    };
                    move_into(source, &dest, ask, progress)
                })
                .inspect(|_| keeper.lose()),
            false => {
                let kept = if replaces { keeper.keep(&dest) } else { None };
                let went = match replaces {
                    true => fs::rename(source, &dest),
                    false => rename_new(source, &dest),
                };
                match went {
                    Ok(()) => {
                        if let Some(kept) = kept {
                            keeper.set_aside(kept);
                        }
                        keeper.moved(source, &dest);
                        Ok(true)
                    }
                    Err(e) => {
                        if let Some(kept) = kept {
                            keeper.give_back(kept);
                        }
                        Err(e)
                    }
                }
            }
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
        count_under(source, progress, only);
    }
    let ask = copy::Ask {
        flush_each: moving && !copy::FLUSHES_DISK,
        only_newer,
        into: how.into,
    };
    let whole = copier.tree(source, &dest, ask).map_err(|e| e.to_string());
    // What was left because the file there is not older stays here,
    // also when the rest is moved away.
    let left = copier.take_left();
    if !whole? {
        return Ok(Moved::Stopped);
    }
    if moving {
        take_away(source, &dest, &copier.take_noted(), &left, only)
            // Part of it may be gone here, so undoing the copy alone
            // would lose that part.
            .inspect_err(|_| keeper.lose())?;
        match merge || picking {
            // As above: what a folder was filled with cannot go back.
            true => keeper.lose(),
            false => keeper.made_is_moved(source, &dest),
        }
    }
    Ok(Moved::Done(dest))
}

/// Takes `source` away after it was copied to `dest` on another disk,
/// once the copy is on that disk for good: a power cut must not find
/// the file gone here and not yet written there.
///
/// Only what is `noted` goes: what came or was changed here since it was
/// copied stays, which is said as an error. The files of `left` were not
/// copied, and stay too, with the folders they are in. So do the files
/// that `only` does not take.
fn take_away(
    source: &Path,
    dest: &Path,
    noted: &Noted,
    left: &[PathBuf],
    only: Option<&Only>,
) -> Result<(), String> {
    copy::flush_disk(dest).map_err(|e| {
        format!("it was copied, but it is not sure that the copy is on the disk, so it stays here too: {e}")
    })?;
    let left: std::collections::HashSet<&Path> = left.iter().map(PathBuf::as_path).collect();
    let stays = |path: &Path, folder: bool| {
        left.contains(path) || only.is_some_and(|only| !only.takes(path, folder))
    };
    match noted.take_away(source, &stays) {
        Ok(0) => Ok(()),
        Ok(late) => Err(noted::said(late)),
        Err(e) => Err(format!("it was copied, but not taken away here: {e}")),
    }
}

/// Whether both are one folder, whatever links lead to them.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b || same_file(&a, &b),
        _ => false,
    }
}

/// Whether `path` is the folder `folder` or somewhere in it, whatever
/// links lead there.
pub(crate) fn is_in(path: &Path, folder: &Path) -> bool {
    if path.starts_with(folder) {
        return true;
    }
    match (fs::canonicalize(path), fs::canonicalize(folder)) {
        (Ok(path), Ok(folder)) => {
            path.starts_with(&folder) || path.ancestors().any(|above| same_file(above, &folder))
        }
        _ => false,
    }
}

/// Whether `b` finds what was made as `a`, though the names differ: on a
/// disk that takes capital and small letters for the same.
fn only_case_differs(a: &Path, b: &Path) -> bool {
    a != b
        && a.parent() == b.parent()
        && name_of(a).to_lowercase() == name_of(b).to_lowercase()
        && (cfg!(windows) || same_file(a, b))
}

/// Whether the disk of the file `path` takes capital and small letters
/// for the same, as far as another spelling of its name tells.
fn folds_case(path: &Path) -> bool {
    let name = name_of(path);
    let (small, large) = (name.to_lowercase(), name.to_uppercase());
    let other = path.with_file_name(if small == name { large } else { small });
    fs::symlink_metadata(&other).is_ok() && only_case_differs(path, &other)
}

/// Whether `name` is the name of one thing in a folder, and not a path
/// that leads elsewhere. For each name that somebody else wrote, as a
/// server or an archive, before it becomes part of a path of the disk.
pub(crate) fn is_one_name(name: &str) -> bool {
    is_one_name_on(name, cfg!(windows))
}

fn is_one_name_on(name: &str, windows: bool) -> bool {
    // Windows also takes `\` as a step, `C:` as a disk and `a:b` as a
    // stream of the file `a`.
    let step = |c: char| c == '/' || c == '\0' || (windows && matches!(c, '\\' | ':'));
    !matches!(name, "" | "." | "..") && !name.contains(step)
}

/// How [`move_into`] moves the names of a folder.
#[derive(Clone, Copy)]
struct Into<'a> {
    /// Whether a file there is only replaced when it is older.
    only_newer: bool,
    /// Whether a file there that has other names is written into.
    into: bool,
    /// The name filter: what it does not take stays here.
    only: Option<&'a Only>,
}

/// Moves what is in the folder `source` into the folder `dest` on the
/// same disk, one name at a time, so that nothing is copied: a name that
/// is not in `dest` is renamed into it, a folder that is there too is
/// filled the same way, and a file there is replaced: with `only_newer`,
/// only when it is older, and else the file here stays here. With
/// `into`, a file there that has other names is written into and stays
/// the file it is. With a name filter, a file it does not take stays
/// here, and a folder goes whole only when it holds no such file.
/// `source` is taken away when it is empty. False when it was asked to
/// stop.
fn move_into(source: &Path, dest: &Path, ask: Into<'_>, progress: &Progress) -> io::Result<bool> {
    let Into {
        only_newer,
        into,
        only,
    } = ask;
    let mut stays = false;
    for entry in fs::read_dir(source)? {
        if progress.stopped() {
            return Ok(false);
        }
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        progress.set_now(&from);
        let is_dir = entry.file_type()?.is_dir();
        if let Some(only) = only
            && !only.takes(&from, is_dir)
        {
            stays = true;
            continue;
        }
        // A folder that holds a file the filter does not take is gone
        // into, and not moved whole.
        if is_dir
            && only.is_some_and(|only| only.leaves(&from))
            && fs::symlink_metadata(&to).is_err()
        {
            fs::create_dir(&to)?;
        }
        match fs::symlink_metadata(&to) {
            Ok(there) if there.is_dir() && is_dir => {
                if !move_into(&from, &to, ask, progress)? {
                    return Ok(false);
                }
                // It is still here when something in it stayed.
                stays |= fs::symlink_metadata(&from).is_ok();
            }
            Ok(there) if there.is_dir() != is_dir => {
                let name = entry.file_name().to_string_lossy().into_owned();
                return Err(io::Error::other(match is_dir {
                    true => format!("{name} is a file there and a folder here"),
                    false => format!("{name} is a folder there and a file here"),
                }));
            }
            Ok(there)
                if only_newer
                    && !newer(entry.metadata()?.modified().ok(), there.modified().ok()) =>
            {
                progress.left.fetch_add(1, Relaxed);
                stays = true;
            }
            // Its bytes go into the file there, and it is taken away.
            Ok(_) if into && entry.file_type()?.is_file() && copy::has_other_names(&to) => {
                copy::write_into_from(&from, &to)?;
                fs::remove_file(&from)?
            }
            // A file there that a rename replaces.
            Ok(_) => fs::rename(&from, &to)?,
            Err(_) => rename_new(&from, &to)?,
        }
    }
    if !stays {
        fs::remove_dir(source)?;
    }
    Ok(true)
}

/// The hidden name beside `dest` for a copy that is not whole yet, the
/// `n`th of them: `.notes.txt.ffss-part`, then `.notes.txt.ffss-part-2`.
/// A name so long that the disk would not take more is cut.
pub(crate) fn part_numbered(dest: &Path, n: u32) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    let own = dest.file_name().unwrap_or_default();
    match own.len() > PART_ROOM {
        true => name.push(cut_for_part(&own.to_string_lossy())),
        false => name.push(own),
    }
    name.push(".ffss-part");
    if n > 1 {
        name.push(format!("-{n}"));
    }
    dest.with_file_name(name)
}

/// How many bytes of a name fit into the hidden name of its copy: a disk
/// takes 255 in all, and `.`, `.ffss-part` and a number go with it.
const PART_ROOM: usize = 230;

/// As much of `name` as fits into the hidden name of its copy.
pub(crate) fn cut_for_part(name: &str) -> &str {
    &name[..name.floor_char_boundary(PART_ROOM)]
}

/// A hidden name beside `dest` that is free, for a copy that is not
/// whole yet.
pub(crate) fn part_name(dest: &Path) -> PathBuf {
    (1..)
        .map(|n| part_numbered(dest, n))
        .find(|part| fs::symlink_metadata(part).is_err())
        .expect("a number that is free")
}

/// Writes a new file `dest` of `bytes`, whole or not at all: the bytes
/// go to a hidden name beside it, which is renamed over `dest` once they
/// reached the disk. A file that is there is replaced only then, so the
/// caller asks the user first.
pub fn write_whole(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let part = part_name(dest);
    let written = (|| {
        let mut file = fs::File::create_new(&part)?;
        file.write_all(bytes)?;
        // It takes the place of another file: see `copy`.
        file.sync_all()?;
        fs::rename(&part, dest)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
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

    fn only(text: &str) -> How {
        How {
            only: text.to_owned(),
            ..Clash::Skip.into()
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_someone_else_is_said_to_be_theirs() {
        let dir = tempfile::tempdir().unwrap();
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        // Our own folder: the system's words are enough.
        assert_eq!(whose(dir.path(), &denied), "");
        // Only the administrator can give a folder away, as the tests
        // may run.
        if std::os::unix::fs::chown(dir.path(), Some(65534), None).is_err() {
            return;
        }
        let said = whose(dir.path(), &denied);
        assert!(said.contains("belongs to"), "{said}");
        // Another failure is not about who it belongs to.
        assert_eq!(
            whose(dir.path(), &io::Error::from(io::ErrorKind::NotFound)),
            ""
        );
    }

    #[test]
    fn a_copy_with_a_name_filter_takes_only_the_files_that_match() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir(at.join("docs/empty")).unwrap();
        let from = vec![at.join("a.txt"), at.join("docs"), at.join("b.txt")];
        let progress = Progress::default();
        let job = Job::Copy {
            from: from.clone(),
            to: at.join("to"),
            how: only("*.csv;a*"),
        };
        let out = run(&job, &progress);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!((out.done, out.left_out), (2, 1));
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        assert!(!at.join("to/b.txt").exists());
        assert!(!at.join("to/docs/letter.txt").exists());
        // A folder that holds nothing that matches is not made.
        assert!(!at.join("to/docs/empty").exists());
        assert_eq!(progress.bytes_total.load(Relaxed), 10);
        assert!(out.summary(&job).contains("1 left out by the name filter"));
        // Nothing matches at all.
        let out = done(Job::Copy {
            from: from.clone(),
            to: at.join("to"),
            how: only("*.png"),
        });
        assert_eq!((out.done, out.left_out), (0, 3));
    }

    #[test]
    fn a_move_with_a_name_filter_leaves_what_does_not_match() {
        let dir = sample();
        let at = dir.path();
        let out = done(Job::Move {
            from: vec![at.join("docs"), at.join("a.txt")],
            to: at.join("to"),
            how: only("*.csv"),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!((out.done, out.left_out), (1, 1));
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        assert!(!at.join("docs/tax").exists());
        assert_eq!(text(at.join("docs/letter.txt")), "Dear Anna");
        assert!(!at.join("to/docs/letter.txt").exists());
        assert_eq!(text(at.join("a.txt")), "alpha");
        // All that is left matches: it goes, and so does the folder.
        fs::create_dir(at.join("to/again")).unwrap();
        let out = done(Job::Move {
            from: vec![at.join("docs")],
            to: at.join("to/again"),
            how: only("*.txt"),
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(!at.join("docs").exists());
        assert_eq!(text(at.join("to/again/docs/letter.txt")), "Dear Anna");
    }

    #[test]
    fn what_a_move_left_is_kept_when_the_rest_is_taken_away() {
        let dir = sample();
        let at = dir.path();
        let only = Only::new("*.txt", &[at.join("docs")]).unwrap();
        let docs = at.join("docs");
        take_away(&docs, &at.join("to"), &Noted::of(&docs), &[], Some(&only)).unwrap();
        assert!(!at.join("docs/letter.txt").exists());
        assert_eq!(text(at.join("docs/tax/2026.csv")), "1,2,3");
    }

    #[cfg(unix)]
    #[test]
    fn links_with_a_name_filter_are_made_to_the_files_that_match() {
        let dir = sample();
        let at = dir.path();
        for hard in [false, true] {
            let to = at.join(format!("to/{hard}"));
            fs::create_dir(&to).unwrap();
            let out = done(Job::Link {
                from: vec![at.join("docs"), at.join("b.txt")],
                to: to.clone(),
                hard,
                how: only("*.csv"),
            });
            assert!(out.is_clean(), "{out:?}");
            assert_eq!((out.done, out.left_out), (1, 1));
            let made = to.join("docs/tax/2026.csv");
            assert_eq!(text(&made), "1,2,3");
            let link = fs::symlink_metadata(&made).unwrap().is_symlink();
            assert_eq!(link, !hard);
            assert!(!to.join("docs").is_symlink());
            assert!(!to.join("docs/letter.txt").exists());
        }
    }

    #[test]
    fn a_copy_takes_folders_with_all_that_is_in_them() {
        let dir = sample();
        let at = dir.path();
        let progress = Progress::default();
        let job = Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            how: Clash::Skip.into(),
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
        let copy = |clash: Clash| Job::Copy {
            from: from.clone(),
            to: at.join("to"),
            how: clash.into(),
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

    /// Sets when the file at `path` was last changed, in seconds since
    /// 1970.
    fn aged(path: impl AsRef<Path>, secs: u64) {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    #[test]
    fn only_a_newer_file_takes_the_place_of_the_one_there() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir(at.join("to/docs")).unwrap();
        // One there is older, one is newer, one is as old as the file.
        fs::write(at.join("to/a.txt"), "old").unwrap();
        fs::write(at.join("to/b.txt"), "newer there").unwrap();
        fs::write(at.join("to/docs/letter.txt"), "newer there").unwrap();
        for (path, secs) in [
            ("a.txt", 2_000),
            ("to/a.txt", 1_000),
            ("b.txt", 1_000),
            ("to/b.txt", 2_000),
            ("docs/letter.txt", 1_000),
            ("to/docs/letter.txt", 1_000),
        ] {
            aged(at.join(path), secs);
        }
        let job = Job::Copy {
            from: vec![at.join("a.txt"), at.join("b.txt"), at.join("docs")],
            to: at.join("to"),
            how: Clash::Newer.into(),
        };
        let out = done(job.clone());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("to/b.txt")), "newer there");
        // So it is for each file of a folder: the one there stays, and
        // the one that was not there arrives.
        assert_eq!(text(at.join("to/docs/letter.txt")), "newer there");
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        assert_eq!((out.done, out.skipped), (2, 2));
        assert_eq!(
            out.summary(&job),
            "Copied 2 of 3 items to to; 2 already there and left alone"
        );
        // Undone, the folder is as it was before, with the file that
        // was replaced.
        done(out.undo.expect("an undo"));
        assert_eq!(text(at.join("to/a.txt")), "old");
        assert_eq!(text(at.join("to/b.txt")), "newer there");
        assert_eq!(text(at.join("to/docs/letter.txt")), "newer there");
        assert!(!at.join("to/docs/tax").exists());
    }

    #[test]
    fn a_name_is_one_step_and_not_a_path() {
        for name in ["", ".", "..", "a/b", "/a", "../a", "a\0"] {
            assert!(!is_one_name_on(name, false), "{name:?}");
        }
        for name in [r"..\a", r"C:\a", "C:a", "a:b", r"\\nas\a"] {
            assert!(!is_one_name_on(name, true), "{name:?}");
            assert!(is_one_name_on(name, false), "{name:?}");
        }
        assert!(is_one_name_on("..a.txt", true) && is_one_name_on(".a", true));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_same_folder_does_not_hide_that_it_is_the_same() {
        let dir = sample();
        let at = dir.path();
        std::os::unix::fs::symlink(at, at.join("to/link")).unwrap();
        std::os::unix::fs::symlink(at.join("docs/tax"), at.join("to/tax")).unwrap();
        fs::hard_link(at.join("docs/letter.txt"), at.join("to/letter.txt")).unwrap();
        // Onto itself, also when files are written into.
        for into in [false, true] {
            let out = done(Job::Move {
                from: vec![at.join("docs"), at.join("a.txt")],
                to: at.join("to/link"),
                how: How {
                    clash: Clash::Replace,
                    into,
                    ..Default::default()
                },
            });
            assert_eq!((out.done, out.skipped), (0, 2), "{out:?}");
            assert_eq!(text(at.join("docs/letter.txt")), "Dear Anna");
            assert_eq!(text(at.join("a.txt")), "alpha");
        }
        // And into itself.
        for moving in [false, true] {
            let (from, to) = (vec![at.join("docs")], at.join("to/tax"));
            let how = Clash::Skip.into();
            let out = done(match moving {
                true => Job::Move { from, to, how },
                false => Job::Copy { from, to, how },
            });
            assert!(out.errors[0].contains("into itself"), "{out:?}");
            assert_eq!(fs::read_dir(at.join("docs/tax")).unwrap().count(), 1);
        }
    }

    /// A move that has to copy, as one to another disk: what is written
    /// while it runs is not taken away.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_arrives_during_a_move_to_another_disk_stays() {
        use std::os::unix::fs::MetadataExt as _;
        let here = sample();
        let Ok(there) = tempfile::tempdir_in("/dev/shm") else {
            return;
        };
        let dev = |dir: &Path| fs::metadata(dir).unwrap().dev();
        if dev(here.path()) == dev(there.path()) {
            return;
        }
        let docs = here.path().join("docs");
        fs::write(docs.join("large.bin"), vec![1; 32 << 20]).unwrap();
        let progress = Progress::default();
        let out = std::thread::scope(|scope| {
            // Written once the copy has begun, and before it goes on.
            progress.pause.store(true, Relaxed);
            let job = scope.spawn(|| {
                run(
                    &Job::Move {
                        from: vec![docs.clone()],
                        to: there.path().to_owned(),
                        how: Clash::Skip.into(),
                    },
                    &progress,
                )
            });
            let wait = std::time::Instant::now();
            while !there.path().join("docs").exists() && wait.elapsed().as_secs() < 10 {
                progress.pause.store(false, Relaxed);
                std::thread::yield_now();
            }
            progress.pause.store(true, Relaxed);
            std::thread::sleep(Duration::from_millis(100));
            fs::write(docs.join("late.txt"), "late").unwrap();
            progress.pause.store(false, Relaxed);
            job.join().unwrap()
        });
        // Early enough to be copied, or too late: it is somewhere.
        let late = [&docs, &there.path().join("docs")].map(|d| d.join("late.txt").exists());
        assert!(late[0] || late[1], "{out:?}");
        assert_eq!(late[0], !out.is_clean(), "{out:?}");
        assert_eq!(text(there.path().join("docs/letter.txt")), "Dear Anna");
    }

    #[test]
    fn a_time_two_seconds_later_is_not_yet_newer() {
        let at = |secs| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
        assert!(newer(at(1_003), at(1_000)));
        // A disk that keeps time to two seconds makes a copy seem older.
        assert!(!newer(at(1_002), at(1_000)));
        assert!(!newer(at(1_000), at(1_000)));
        assert!(!newer(at(1_000), at(2_000)));
        // Nothing is replaced on a guess.
        assert!(!newer(None, at(1_000)) && !newer(at(1_000), None));
    }

    #[test]
    fn a_move_of_only_the_newer_leaves_the_others_where_they_are() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir_all(at.join("to/docs/tax")).unwrap();
        fs::write(at.join("to/docs/letter.txt"), "older there").unwrap();
        fs::write(at.join("to/docs/tax/2026.csv"), "newer there").unwrap();
        aged(at.join("docs/letter.txt"), 2_000);
        aged(at.join("to/docs/letter.txt"), 1_000);
        aged(at.join("docs/tax/2026.csv"), 1_000);
        aged(at.join("to/docs/tax/2026.csv"), 2_000);
        let out = done(Job::Move {
            from: vec![at.join("docs")],
            to: at.join("to"),
            how: Clash::Newer.into(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!((out.done, out.skipped), (1, 1));
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert!(!at.join("docs/letter.txt").exists());
        // The one that did not go is still here, in its folders.
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "newer there");
        assert_eq!(text(at.join("docs/tax/2026.csv")), "1,2,3");
    }

    #[test]
    fn what_was_copied_is_taken_away_and_what_was_left_stays() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir(at.join("docs/empty")).unwrap();
        let keep = at.join("docs/tax/2026.csv");
        let docs = at.join("docs");
        take_away(
            &docs,
            &at.join("to"),
            &Noted::of(&docs),
            std::slice::from_ref(&keep),
            None,
        )
        .unwrap();
        assert_eq!(text(&keep), "1,2,3");
        assert!(!at.join("docs/letter.txt").exists());
        assert!(!at.join("docs/empty").exists());
        // With nothing left, all of it goes.
        fs::remove_file(&keep).unwrap();
        take_away(&docs, &at.join("to"), &Noted::of(&docs), &[], None).unwrap();
        assert!(!at.join("docs").exists());
    }

    #[test]
    fn each_name_that_is_there_can_get_an_answer_of_its_own() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("c.txt"), "gamma").unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(at.join("to").join(name), "old").unwrap();
        }
        let how = How {
            clash: Clash::Skip,
            each: vec![
                ("a.txt".into(), Clash::Replace),
                ("b.txt".into(), Clash::KeepBoth),
            ],
            verify: false,
            into: false,
            only: String::new(),
        };
        assert_eq!(how.of("a.txt"), Clash::Replace);
        assert_eq!(how.of("c.txt"), Clash::Skip);
        let out = done(Job::Copy {
            from: vec![at.join("a.txt"), at.join("b.txt"), at.join("c.txt")],
            to: at.join("to"),
            how,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!((out.done, out.skipped), (2, 1));
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("to/b.txt")), "old");
        assert_eq!(text(at.join("to/b (2).txt")), "beta");
        assert_eq!(text(at.join("to/c.txt")), "old");
        // Undone, the file that was replaced is back, and the copy
        // beside the other is gone.
        let before = seen(&at.join("to"));
        let out = done(out.undo.expect("an undo"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "old");
        assert!(!at.join("to/b (2).txt").exists());
        // And done again, all is as the copy left it.
        done(out.undo.expect("a redo"));
        assert_eq!(seen(&at.join("to")), before);
    }

    #[test]
    fn a_job_that_is_asked_to_wait_waits_and_goes_on() {
        let dir = sample();
        let at = dir.path();
        let progress = Progress::default();
        progress.pause.store(true, Relaxed);
        let job = Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            how: Clash::Skip.into(),
        };
        std::thread::scope(|scope| {
            let running = scope.spawn(|| run(&job, &progress));
            std::thread::sleep(Duration::from_millis(300));
            // Nothing arrived while it waits.
            assert!(!running.is_finished());
            assert!(fs::read_dir(at.join("to")).unwrap().next().is_none());
            progress.pause.store(false, Relaxed);
            let out = running.join().unwrap();
            assert!(out.is_clean(), "{out:?}");
            assert_eq!(out.done, 2);
        });
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        // One that waits can still be stopped.
        progress.pause.store(true, Relaxed);
        progress.stop.store(true, Relaxed);
        let out = run(&job, &progress);
        assert!(out.stopped);
    }

    #[test]
    fn a_copy_that_is_read_again_is_checked_to_its_last_byte() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "the old one").unwrap();
        let progress = Progress::default();
        let job = Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            how: How {
                clash: Clash::Replace,
                each: Vec::new(),
                verify: true,
                into: false,
                only: String::new(),
            },
        };
        let out = run(&job, &progress);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(progress.bytes.load(Relaxed), 5 + 9 + 5);
        assert_eq!(progress.checked.load(Relaxed), 5 + 9 + 5);
        assert_eq!(progress.part(), 1.0);
        // Half done when all is copied and nothing read again yet.
        progress.checked.store(0, Relaxed);
        assert_eq!(progress.part(), 0.5);
        // Nothing is left under a hidden name.
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn two_names_of_one_file_are_two_names_of_one_copy() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = sample();
        let at = dir.path();
        fs::hard_link(at.join("a.txt"), at.join("docs/same.txt")).unwrap();
        fs::hard_link(at.join("a.txt"), at.join("docs/tax/same.txt")).unwrap();
        let progress = Progress::default();
        let job = Job::Copy {
            from: vec![at.join("docs"), at.join("a.txt"), at.join("b.txt")],
            to: at.join("to"),
            how: Clash::Skip.into(),
        };
        let out = run(&job, &progress);
        assert!(out.is_clean(), "{out:?}");
        let file = |name: &str| fs::metadata(at.join("to").join(name)).unwrap();
        // In a folder, and across what was asked for.
        assert_eq!(file("docs/same.txt").ino(), file("docs/tax/same.txt").ino());
        assert_eq!(file("docs/same.txt").ino(), file("a.txt").ino());
        assert_eq!(file("a.txt").nlink(), 3);
        // The copies are not names of the file they were copied from.
        assert_ne!(
            file("a.txt").ino(),
            fs::metadata(at.join("a.txt")).unwrap().ino()
        );
        assert_eq!(text(at.join("to/docs/tax/same.txt")), "alpha");
        // A file with one name stays a file of its own.
        assert_eq!(file("b.txt").nlink(), 1);
        assert_eq!(
            progress.bytes.load(Relaxed),
            progress.bytes_total.load(Relaxed)
        );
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
            how: Clash::Replace.into(),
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
            how: Clash::Replace.into(),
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
            how: Clash::Skip.into(),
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
                how: Clash::Skip.into(),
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
            how: Clash::Skip.into(),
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
            how: Clash::Skip.into(),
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
            how: Clash::Replace.into(),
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
            how: Clash::Replace.into(),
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
            how: Clash::Replace.into(),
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
            how: Clash::Replace.into(),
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

    /// As [`Clash::Replace`], writing into files that have other names.
    fn into_names() -> How {
        How {
            into: true,
            ..Clash::Replace.into()
        }
    }

    #[test]
    fn a_replaced_file_with_another_name_leaves_that_name_the_old_file() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "the old one").unwrap();
        fs::hard_link(at.join("to/a.txt"), at.join("other.txt")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            how: Clash::Replace.into(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("other.txt")), "the old one");
        assert!(out.undo.is_some());
    }

    #[test]
    fn a_file_with_another_name_is_written_into_when_asked() {
        let dir = sample();
        let at = dir.path();
        // Longer than what arrives: nothing of it may stay at the end.
        fs::write(at.join("to/a.txt"), "the old one, which is longer").unwrap();
        fs::hard_link(at.join("to/a.txt"), at.join("other.txt")).unwrap();
        // One name only: replaced as ever, and no other file changes.
        fs::write(at.join("to/b.txt"), "old beta").unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt"), at.join("b.txt")],
            to: at.join("to"),
            how: into_names(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.done, 2);
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("other.txt")), "alpha");
        assert_eq!(text(at.join("to/b.txt")), "beta");
        assert_eq!(text(at.join("a.txt")), "alpha");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let file = |name: &str| fs::metadata(at.join(name)).unwrap();
            assert_eq!(file("to/a.txt").ino(), file("other.txt").ino());
            assert_eq!(file("other.txt").nlink(), 2);
        }
        // Nothing is left beside them.
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 2);
        // The old bytes are in no kept file.
        assert_eq!(out.undo, None);
    }

    #[test]
    fn a_move_writes_into_a_file_with_another_name_when_asked() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old alpha").unwrap();
        fs::hard_link(at.join("to/a.txt"), at.join("other.txt")).unwrap();
        // And in a folder that is there, which is filled name by name.
        fs::create_dir(at.join("to/docs")).unwrap();
        fs::write(at.join("to/docs/letter.txt"), "old letter").unwrap();
        fs::hard_link(at.join("to/docs/letter.txt"), at.join("letter.txt")).unwrap();
        let out = done(Job::Move {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            how: into_names(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(!at.join("a.txt").exists());
        assert!(!at.join("docs").exists());
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("other.txt")), "alpha");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(text(at.join("letter.txt")), "Dear Anna");
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 2);
        assert_eq!(fs::read_dir(at.join("to/docs")).unwrap().count(), 2);
        assert_eq!(out.undo, None);
    }

    #[test]
    fn a_file_written_into_itself_under_another_name_stays_whole() {
        let dir = sample();
        let at = dir.path();
        fs::hard_link(at.join("a.txt"), at.join("to/a.txt")).unwrap();
        fs::create_dir(at.join("to/docs")).unwrap();
        fs::hard_link(at.join("docs/letter.txt"), at.join("to/docs/letter.txt")).unwrap();
        fs::hard_link(at.join("docs/letter.txt"), at.join("third.txt")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            how: into_names(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("a.txt")), "alpha");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        let out = done(Job::Move {
            from: vec![at.join("docs")],
            to: at.join("to"),
            how: into_names(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(!at.join("docs").exists());
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(text(at.join("third.txt")), "Dear Anna");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_is_replaced_is_never_written_through() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("aim.txt"), "the aim").unwrap();
        fs::hard_link(at.join("aim.txt"), at.join("other.txt")).unwrap();
        std::os::unix::fs::symlink(at.join("aim.txt"), at.join("to/a.txt")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            how: into_names(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(
            !fs::symlink_metadata(at.join("to/a.txt"))
                .unwrap()
                .is_symlink()
        );
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("aim.txt")), "the aim");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_written_into_stays_as_it_was() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "the old one").unwrap();
        fs::hard_link(at.join("to/a.txt"), at.join("other.txt")).unwrap();
        fs::set_permissions(at.join("to/a.txt"), fs::Permissions::from_mode(0o444)).unwrap();
        // Who may do anything is not refused.
        if fs::OpenOptions::new()
            .write(true)
            .open(at.join("to/a.txt"))
            .is_ok()
        {
            return;
        }
        let out = done(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            how: into_names(),
        });
        assert_eq!(out.errors.len(), 1, "{out:?}");
        assert_eq!(text(at.join("other.txt")), "the old one");
        assert_eq!(fs::read_dir(at.join("to")).unwrap().count(), 1);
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
            how: Clash::Replace.into(),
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
            how: Clash::Skip.into(),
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
    fn a_rename_of_many_that_fails_halfway_replaces_nothing() {
        let long = "x".repeat(300);
        let dir = sample();
        let at = dir.path();
        // `b.txt` is to have the name that `a.txt` cannot give up.
        let out = done(Job::RenameMany(vec![
            (at.join("a.txt"), long.clone()),
            (at.join("b.txt"), "a.txt".into()),
            (at.join("docs"), "b.txt".into()),
            (at.join("to"), "from".into()),
        ]));
        assert_eq!((out.done, out.errors.len()), (1, 3), "{out:?}");
        assert_eq!(text(at.join("a.txt")), "alpha");
        assert_eq!(text(at.join("b.txt")), "beta");
        assert!(at.join("docs").is_dir() && at.join("from").is_dir());
        // Names in a row, given in the order that is in the way.
        let out = done(Job::RenameMany(vec![
            (at.join("a.txt"), "b.txt".into()),
            (at.join("b.txt"), "c.txt".into()),
        ]));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.made, [at.join("b.txt"), at.join("c.txt")]);
        assert_eq!(text(at.join("b.txt")), "alpha");
        assert_eq!(text(at.join("c.txt")), "beta");
        // Three in a circle, and back.
        fs::write(at.join("a.txt"), "third").unwrap();
        let circle = Job::RenameMany(vec![
            (at.join("a.txt"), "b.txt".into()),
            (at.join("b.txt"), "c.txt".into()),
            (at.join("c.txt"), "a.txt".into()),
        ]);
        let out = done(circle);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("a.txt")), "beta");
        assert_eq!(text(at.join("b.txt")), "third");
        assert_eq!(text(at.join("c.txt")), "alpha");
        done(out.undo.expect("an undo"));
        assert_eq!(text(at.join("a.txt")), "third");
        // No hidden name is left.
        assert_eq!(fs::read_dir(at).unwrap().count(), 5);
    }

    #[test]
    fn a_file_with_a_name_as_long_as_the_disk_takes_is_copied() {
        let dir = sample();
        let at = dir.path();
        for name in ["n".repeat(255), "\u{436}".repeat(125)] {
            let long = at.join(&name);
            // Some disks take shorter names only.
            if fs::write(&long, "long").is_err() {
                continue;
            }
            let copy = |clash: Clash| Job::Copy {
                from: vec![long.clone()],
                to: at.join("to"),
                how: clash.into(),
            };
            let out = done(copy(Clash::Skip));
            assert!(out.is_clean(), "{out:?}");
            assert_eq!(text(at.join("to").join(&name)), "long");
            let out = done(copy(Clash::Replace));
            assert!(out.is_clean(), "{out:?}");
        }
    }

    #[test]
    fn what_came_where_a_copy_goes_while_it_was_made_is_not_replaced() {
        // The copy may be over before the other program writes, on a
        // busy machine or a disk that clones: then it is made once more.
        for _ in 0..20 {
            let dir = sample();
            let at = dir.path();
            fs::write(at.join("big"), vec![7u8; 48 << 20]).unwrap();
            let to = at.join("to");
            // Read again after the copy, so that there is time to be late.
            let how = How {
                verify: true,
                ..Clash::Skip.into()
            };
            let job = Job::Copy {
                from: vec![at.join("big")],
                to: to.clone(),
                how,
            };
            let progress = Progress::default();
            let (out, came) = std::thread::scope(|scope| {
                let copy = scope.spawn(|| run(&job, &progress));
                while fs::read_dir(&to).unwrap().next().is_none() {
                    std::thread::yield_now();
                }
                // Refused when the copy is there already.
                let came = fs::File::create_new(to.join("big"));
                let came = came.and_then(|mut f| {
                    use std::io::Write as _;
                    f.write_all(b"of another program")
                });
                (copy.join().unwrap(), came)
            });
            match came {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                came => came.unwrap(),
            }
            assert_eq!((out.done, out.errors.len()), (0, 1), "{out:?}");
            assert!(out.errors[0].contains("is there now"), "{out:?}");
            assert_eq!(text(to.join("big")), "of another program");
            assert_eq!(fs::read_dir(&to).unwrap().count(), 1);
            return;
        }
        panic!("the copy was over each time before the other program wrote");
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
        // What undid it says what does it again, and so on.
        let out = done(out.undo.expect("a redo"));
        assert_eq!(text(at.join("first.txt")), "alpha");
        assert!(!at.join("a.txt").exists());
        done(out.undo.expect("an undo again"));
        assert_eq!(text(at.join("a.txt")), "alpha");
        let out = done(Job::Move {
            from: vec![at.join("b.txt"), at.join("docs")],
            to: at.join("to"),
            how: Clash::Skip.into(),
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
        // Done again, only what went back is moved once more.
        assert_eq!(
            out.undo,
            Some(Job::Restore(vec![(at.join("docs"), at.join("to/docs"))]))
        );
    }

    /// Every file and folder under `dir` with what is in it, to hold
    /// two states of a folder against each other.
    fn seen(dir: &Path) -> std::collections::BTreeMap<PathBuf, String> {
        let mut all = std::collections::BTreeMap::new();
        let mut left = vec![dir.to_owned()];
        while let Some(folder) = left.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                let under = path.strip_prefix(dir).unwrap().to_owned();
                if path.is_dir() {
                    all.insert(under, "a folder".to_owned());
                    left.push(path);
                } else {
                    all.insert(under, text(&path));
                }
            }
        }
        all
    }

    #[test]
    fn a_copy_is_undone_by_keeping_the_copies_and_done_again_with_them() {
        let dir = sample();
        let at = dir.path();
        let before = seen(at);
        let out = done(Job::Copy {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            how: Clash::Skip.into(),
        });
        let after = seen(at);
        // The copies go among the kept files, not to the trash.
        let Some(Job::Restore(back)) = &out.undo else {
            panic!("a job that puts things back: {:?}", out.undo);
        };
        assert_eq!(back.len(), 2);
        let out = done(out.undo.unwrap());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(seen(at), before);
        // Done again, they are the copies that were made, also when
        // the file they were made from has changed since.
        fs::write(at.join("a.txt"), "changed").unwrap();
        let out = done(out.undo.expect("a redo"));
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        fs::write(at.join("a.txt"), "alpha").unwrap();
        assert_eq!(seen(at), after);
        done(out.undo.expect("an undo again"));
        assert_eq!(seen(at), before);
    }

    #[test]
    fn a_copy_that_replaced_files_is_undone_and_the_files_are_back() {
        let dir = sample();
        let at = dir.path();
        // A folder that is there, with a file that is replaced, one
        // that is only there, and room for what is new.
        fs::create_dir_all(at.join("to/docs/old")).unwrap();
        fs::write(at.join("to/a.txt"), "old alpha").unwrap();
        fs::write(at.join("to/docs/letter.txt"), "old letter").unwrap();
        fs::write(at.join("to/docs/old/kept.txt"), "stays").unwrap();
        let before = seen(at);
        let out = done(Job::Copy {
            from: vec![at.join("a.txt"), at.join("b.txt"), at.join("docs")],
            to: at.join("to"),
            how: Clash::Replace.into(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(text(at.join("to/docs/tax/2026.csv")), "1,2,3");
        let after = seen(at);
        // Undone: what was replaced is back, what was new is gone, and
        // what was only there was never touched.
        let out = done(out.undo.expect("an undo"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(seen(at), before);
        // And back and forth again.
        let out = done(out.undo.expect("a redo"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(seen(at), after);
        let out = done(out.undo.expect("an undo again"));
        assert_eq!(seen(at), before);
        assert!(out.undo.is_some());
    }

    #[test]
    fn a_move_that_replaced_a_file_is_undone_and_the_file_is_back() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old alpha").unwrap();
        let before = seen(at);
        let out = done(Job::Move {
            from: vec![at.join("a.txt"), at.join("b.txt")],
            to: at.join("to"),
            how: Clash::Replace.into(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert!(!at.join("a.txt").exists());
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        let after = seen(at);
        let out = done(out.undo.expect("an undo"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(seen(at), before);
        done(out.undo.expect("a redo"));
        assert_eq!(seen(at), after);
    }

    #[test]
    fn what_is_in_the_way_of_an_undo_is_left_alone() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old alpha").unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            how: Clash::Replace.into(),
        });
        // The copy was taken away by something else, and another file
        // has its name now.
        fs::remove_file(at.join("to/a.txt")).unwrap();
        fs::create_dir(at.join("to/a.txt")).unwrap();
        let out = done(out.undo.expect("an undo"));
        // The folder with that name went aside as the copy would have,
        // and the file that was replaced is back: nothing is lost.
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "old alpha");
        done(out.undo.expect("a redo"));
        assert!(at.join("to/a.txt").is_dir());
    }

    #[test]
    fn a_folder_moved_into_one_that_is_there_cannot_be_undone() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir_all(at.join("to/docs")).unwrap();
        fs::write(at.join("to/docs/letter.txt"), "old letter").unwrap();
        let out = done(Job::Move {
            from: vec![at.join("docs")],
            to: at.join("to"),
            how: Clash::Replace.into(),
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(out.undo, None);
    }

    #[test]
    fn where_nothing_can_be_kept_a_copy_that_replaced_files_cannot_be_undone() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old alpha").unwrap();
        // A place to keep files that is no folder.
        let keeper = Keeper::with(crate::kept::Root::At(at.join("b.txt")));
        let copy = |how: Clash, keeper: &Keeper| {
            let mut out = Outcome::default();
            let from = [at.join("a.txt")];
            let progress = Progress::default();
            transfer_keeping(
                &from,
                &at.join("to"),
                &how.into(),
                false,
                &progress,
                &mut out,
                keeper,
            );
            out
        };
        let out = copy(Clash::Replace, &keeper);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "alpha");
        assert_eq!(keeper.undo(), None);
        // Nor where keeping is off, which is how a job is run that
        // does not say otherwise.
        let keeper = Keeper::off();
        copy(Clash::Replace, &keeper);
        assert_eq!(keeper.undo(), None);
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

    #[cfg(unix)]
    #[test]
    fn a_link_leads_to_what_it_was_made_for_and_takes_a_free_name() {
        let dir = sample();
        let at = dir.path();
        let job = Job::Link {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            hard: false,
            how: How::keeping_both(),
        };
        assert_eq!(job.title(), "Make a link to 2 items in to");
        let out = done(job.clone());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.made, [at.join("to/a.txt"), at.join("to/docs")]);
        assert_eq!(out.summary(&job), "Made a link to 2 items in to");
        assert_eq!(
            fs::read_link(at.join("to/a.txt")).unwrap(),
            at.join("a.txt")
        );
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        // Undone, the links are gone and what they led to is not.
        done(out.undo.clone().expect("an undo"));
        assert!(fs::symlink_metadata(at.join("to/a.txt")).is_err());
        assert!(fs::symlink_metadata(at.join("to/docs")).is_err());
        assert_eq!(text(at.join("docs/letter.txt")), "Dear Anna");
        // Beside what it leads to, and where its name is taken, it gets
        // a name of its own: nothing is replaced.
        let out = done(Job::Link {
            from: vec![at.join("a.txt")],
            to: at.to_owned(),
            hard: false,
            how: How::keeping_both(),
        });
        assert_eq!(out.made, [at.join("a (2).txt")]);
        assert_eq!(text(at.join("a (2).txt")), "alpha");
        assert_eq!(text(at.join("a.txt")), "alpha");
        // What is not there has no link made to it.
        let out = done(Job::Link {
            from: vec![at.join("gone")],
            to: at.join("to"),
            hard: false,
            how: How::keeping_both(),
        });
        assert!(
            out.errors[0].starts_with("Could not make a link to gone: "),
            "{out:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_to_a_name_that_is_there_what_it_is_told() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old").unwrap();
        fs::create_dir(at.join("to/b.txt")).unwrap();
        let link = |hard: bool, clash: Clash| {
            done(Job::Link {
                from: vec![at.join("a.txt"), at.join("b.txt")],
                to: at.join("to"),
                hard,
                how: clash.into(),
            })
        };
        // Skipped, both stay as they are.
        let out = link(false, Clash::Skip);
        assert_eq!((out.done, out.skipped), (0, 2), "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "old");
        // Only newer: the file there is as new, so it stays.
        let out = link(true, Clash::Newer);
        assert_eq!(out.done, 0, "{out:?}");
        assert_eq!(text(at.join("to/a.txt")), "old");
        // Replaced: the link takes the place of the file, and nothing
        // is left under a hidden name. A folder is never replaced.
        let out = link(false, Clash::Replace);
        assert_eq!(out.made, [at.join("to/a.txt")], "{out:?}");
        assert_eq!(
            fs::read_link(at.join("to/a.txt")).unwrap(),
            at.join("a.txt")
        );
        assert!(at.join("to/b.txt").is_dir());
        assert!(out.errors[0].contains("b.txt is a folder there"), "{out:?}");
        let names = |dir: &Path| fs::read_dir(dir).unwrap().count();
        assert_eq!(names(&at.join("to")), 2);
        // A hard link over the link, and over itself once more: one
        // file, two names, and no third.
        for _ in 0..2 {
            let out = link(true, Clash::Replace);
            assert_eq!(out.made, [at.join("to/a.txt")], "{out:?}");
            assert!(
                !fs::symlink_metadata(at.join("to/a.txt"))
                    .unwrap()
                    .is_symlink()
            );
            let meta = fs::metadata(at.join("a.txt")).unwrap();
            assert_eq!(crate::hardlinks::count(&at.join("a.txt"), &meta), 2);
            assert_eq!(names(&at.join("to")), 2);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_a_link_replaced_comes_back_when_it_is_undone() {
        let dir = sample();
        let at = dir.path();
        fs::write(at.join("to/a.txt"), "old").unwrap();
        let keeper = Keeper::with(crate::kept::Root::At(at.join("kept")));
        let how = Clash::Replace.into();
        let (progress, mut errors) = (Progress::default(), Vec::new());
        let (from, to) = (at.join("a.txt"), at.join("to"));
        let ask = LinkAsk {
            hard: false,
            how: &how,
            only: None,
        };
        let made = link_one(&from, &to, ask, &keeper, &progress, &mut errors);
        assert!(matches!(made, Ok(Linked::Made(path)) if path == at.join("to/a.txt")));
        assert!(
            fs::symlink_metadata(at.join("to/a.txt"))
                .unwrap()
                .is_symlink()
        );
        done(keeper.undo().expect("an undo"));
        assert!(
            !fs::symlink_metadata(at.join("to/a.txt"))
                .unwrap()
                .is_symlink()
        );
        assert_eq!(text(at.join("to/a.txt")), "old");
        assert_eq!(text(at.join("a.txt")), "alpha");
    }

    #[test]
    fn a_hard_link_is_a_second_name_of_the_same_file() {
        let dir = sample();
        let at = dir.path();
        let job = Job::Link {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: at.join("to"),
            hard: true,
            how: How::keeping_both(),
        };
        assert_eq!(job.title(), "Make a hard link to 2 items in to");
        let out = done(job.clone());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.made, [at.join("to/a.txt"), at.join("to/docs")]);
        // A folder has one name only: it is a new folder, and each file
        // in it is a second name of the file here.
        assert!(!at.join("to/docs").is_symlink());
        for file in ["docs/letter.txt", "docs/tax/2026.csv"] {
            let meta = fs::metadata(at.join(file)).unwrap();
            assert_eq!(crate::hardlinks::count(&at.join(file), &meta), 2, "{file}");
        }
        fs::write(at.join("to/docs/tax/2026.csv"), "4,5,6").unwrap();
        assert_eq!(text(at.join("docs/tax/2026.csv")), "4,5,6");
        // What is written under one name is read under the other, and
        // the file stays when the first name goes.
        fs::write(at.join("to/a.txt"), "changed").unwrap();
        assert_eq!(text(at.join("a.txt")), "changed");
        let meta = fs::metadata(at.join("a.txt")).unwrap();
        assert_eq!(crate::hardlinks::count(&at.join("a.txt"), &meta), 2);
        fs::remove_file(at.join("a.txt")).unwrap();
        assert_eq!(text(at.join("to/a.txt")), "changed");
    }

    #[test]
    fn a_link_job_kept_before_links_could_replace_still_reads() {
        // As a history kept by an earlier version has it.
        let kept = r#"{"Link":{"from":["/a/x"],"to":"/b","hard":true}}"#;
        let job: Job = serde_json::from_str(kept).unwrap();
        let Job::Link { how, hard, .. } = job else {
            panic!("not a link");
        };
        assert!(hard);
        assert_eq!(how, How::keeping_both());
    }

    #[test]
    fn a_hard_linked_folder_goes_into_the_folder_that_is_there() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir_all(at.join("to/docs/tax")).unwrap();
        fs::write(at.join("to/docs/letter.txt"), "old letter").unwrap();
        fs::write(at.join("to/docs/own.txt"), "its own").unwrap();
        let link = |clash: Clash| {
            done(Job::Link {
                from: vec![at.join("docs")],
                to: at.join("to"),
                hard: true,
                how: clash.into(),
            })
        };
        let names = |path: &str| {
            let meta = fs::metadata(at.join(path)).unwrap();
            crate::hardlinks::count(&at.join(path), &meta)
        };
        // Skipped, nothing of it is made.
        let out = link(Clash::Skip);
        assert_eq!((out.done, out.skipped), (0, 1), "{out:?}");
        assert!(!at.join("to/docs/tax/2026.csv").exists());
        // Only newer: the file that is there is as new and stays, and
        // the one that is not there is made.
        let out = link(Clash::Newer);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!((out.done, out.skipped), (1, 1), "{out:?}");
        assert_eq!(text(at.join("to/docs/letter.txt")), "old letter");
        assert_eq!(names("docs/tax/2026.csv"), 2);
        // Replaced: the file there gives way, and what else is in the
        // folder stays.
        let out = link(Clash::Replace);
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(text(at.join("to/docs/letter.txt")), "Dear Anna");
        assert_eq!(names("docs/letter.txt"), 2);
        assert_eq!(text(at.join("to/docs/own.txt")), "its own");
        // Under another name beside it, and never into itself.
        let out = link(Clash::KeepBoth);
        assert_eq!(out.made, [at.join("to/docs (2)")], "{out:?}");
        assert_eq!(names("docs/letter.txt"), 3);
        let out = done(Job::Link {
            from: vec![at.join("docs")],
            to: at.join("docs/tax"),
            hard: true,
            how: How::keeping_both(),
        });
        assert!(
            out.errors[0].contains("a folder cannot go into itself"),
            "{out:?}"
        );
    }

    #[test]
    fn the_dates_of_a_file_are_changed_and_changed_back() {
        use std::time::Duration;
        let dir = sample();
        let path = dir.path().join("a.txt");
        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        let dates = |p: &Path| {
            let meta = fs::metadata(p).unwrap();
            (meta.modified().unwrap(), meta.accessed().unwrap())
        };
        let first = done(Job::Dates {
            path: path.clone(),
            modified: Some(at(1_000_000_000)),
            accessed: Some(at(1_100_000_000)),
        });
        assert!(first.is_clean(), "{first:?}");
        assert_eq!(dates(&path), (at(1_000_000_000), at(1_100_000_000)));
        // One of the two alone leaves the other as it is.
        let job = Job::Dates {
            path: path.clone(),
            modified: Some(at(1_200_000_000)),
            accessed: None,
        };
        assert_eq!(job.title(), "Change the dates of a.txt");
        let out = done(job.clone());
        assert_eq!(out.summary(&job), "Changed the dates of a.txt");
        assert_eq!(dates(&path), (at(1_200_000_000), at(1_100_000_000)));
        assert_eq!(
            out.undo,
            Some(Job::Dates {
                path: path.clone(),
                modified: Some(at(1_000_000_000)),
                accessed: None,
            })
        );
        done(out.undo.unwrap());
        assert_eq!(dates(&path), (at(1_000_000_000), at(1_100_000_000)));
        // A folder has dates too.
        let folder = dir.path().join("docs");
        let out = done(Job::Dates {
            path: folder.clone(),
            modified: Some(at(1_000_000_000)),
            accessed: None,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(dates(&folder).0, at(1_000_000_000));
        // What is not there says so.
        let out = done(Job::Dates {
            path: dir.path().join("gone"),
            modified: Some(at(1)),
            accessed: None,
        });
        assert!(
            out.errors[0].starts_with("Could not change the dates of gone: "),
            "{out:?}"
        );
    }

    /// A date before 1970 is counted down from it.
    #[cfg(unix)]
    #[test]
    fn a_date_before_1970_is_kept_to_the_part_of_a_second() {
        use std::time::Duration;
        let dir = sample();
        let path = dir.path().join("a.txt");
        let then = SystemTime::UNIX_EPOCH - Duration::new(86_400, 250_000_000);
        let out = done(Job::Dates {
            path: path.clone(),
            modified: Some(then),
            accessed: None,
        });
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), then);
    }

    /// Only the administrator may give a file away, so the test gives
    /// it to who has it.
    #[cfg(unix)]
    #[test]
    fn a_file_is_given_to_a_user_and_a_group_by_name_or_number() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = sample();
        let path = dir.path().join("a.txt");
        let meta = fs::metadata(&path).unwrap();
        let job = Job::Owner {
            path: path.clone(),
            user: Some(meta.uid().to_string()),
            group: Some(meta.gid().to_string()),
        };
        assert_eq!(job.title(), "Change who a.txt belongs to");
        let out = done(job.clone());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.summary(&job), "Changed who a.txt belongs to");
        assert_eq!(out.undo, Some(job));
        let out = done(Job::Owner {
            path,
            user: Some("nobody who is here".into()),
            group: None,
        });
        assert_eq!(
            out.errors,
            [
                "Could not change who a.txt belongs to: there is no user named nobody who is \
              here on this computer"
            ]
        );
    }

    #[test]
    fn what_the_system_refused_a_user_is_told_apart() {
        let said = |error: &str| Outcome {
            errors: vec![error.to_owned()],
            ..Outcome::default()
        };
        let code = if cfg!(windows) { 5 } else { 13 };
        let denied = format!("Could not delete hosts: Permission denied (os error {code})");
        assert!(said(&denied).denied());
        assert!(!said("Could not delete hosts: No such file or directory (os error 2)").denied());
        assert!(!said("notes.txt is already there").denied());
        assert!(!Outcome::default().denied());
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
            how: Clash::Skip.into(),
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
            how: Clash::Skip.into(),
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

    #[test]
    fn a_file_that_is_not_there_is_not_said_to_have_gone_to_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("never was.txt");
        let job = Job::Trash(vec![gone]);
        let out = done(job.clone());
        assert_eq!(out.done, 0, "{out:?}");
        assert_eq!(
            out.errors,
            ["Could not move never was.txt to the trash: it is not there any more"]
        );
        // Nothing went, so there is nothing to take out again.
        assert_eq!(out.undo, None);
        assert!(
            out.summary(&job)
                .starts_with("Moved 0 of 1 items to the trash; "),
            "{}",
            out.summary(&job)
        );
    }
}
