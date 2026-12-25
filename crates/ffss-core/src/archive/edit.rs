//! A change to an archive, whatever its kind.
//!
//! Every change is one [`Edit`]: what goes out, what gets another name,
//! what comes in from the disk. The archive is written anew into a file
//! beside it ([`in_place`]), and that file takes its place once it is
//! complete. So a change that fails or is stopped leaves the archive
//! untouched.
//!
//! Each kind that can be changed (`zip.rs`, `tar.rs`, `seven.rs`) goes
//! through the old archive in its own way and asks a [`Plan`] what
//! becomes of each thing in it. What comes in from the disk is the same
//! for all of them ([`bring_in`]): they only say how a folder and a file
//! are written ([`Out`]).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::below;
use crate::ops::Progress;

/// One change to an archive. Paths in the archive are the names on the
/// way, joined by `/`.
#[derive(Debug, Default)]
pub(crate) struct Edit {
    /// These go out, with all that is in them.
    pub remove: Vec<String>,
    /// These get another path, with all that is in them.
    pub rename: Vec<(String, String)>,
    /// These files and folders of the disk come in at these paths. A file
    /// takes the place of the file there; a folder is put into the
    /// folder there.
    pub add: Vec<(PathBuf, String)>,
    /// New folders with nothing in them.
    pub folders: Vec<String>,
}

pub(super) fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// One thing of the disk that comes in.
pub(super) struct Coming {
    pub from: PathBuf,
    pub to: String,
    pub folder: bool,
    pub len: u64,
}

/// Lists `from` and all that is in it, as it comes in at `to`.
fn coming(from: &Path, to: &str, all: &mut Vec<Coming>) -> Result<(), String> {
    let failed = |e: io::Error| format!("{} could not be read: {e}", from.display());
    // What a link leads to comes in: an archive holds no links to the
    // disk it was made on.
    let meta = fs::metadata(from).map_err(failed)?;
    if meta.is_dir()
        && from.is_symlink()
        && from
            .parent()
            .is_some_and(|dir| crate::ops::is_in(dir, from))
    {
        return Err(format!(
            "{} is a link to a folder that it is in, so what it leads to has no end. Leave it \
             out, or take the link away first",
            from.display()
        ));
    }
    all.push(Coming {
        from: from.to_owned(),
        to: to.to_owned(),
        folder: meta.is_dir(),
        len: meta.len(),
    });
    if meta.is_dir() {
        let mut inside: Vec<_> = (fs::read_dir(from).map_err(failed)?)
            .collect::<io::Result<_>>()
            .map_err(failed)?;
        inside.sort_by_key(|e| e.file_name());
        for entry in inside {
            let name = entry.file_name().to_string_lossy().into_owned();
            coming(&entry.path(), &format!("{to}/{name}"), all)?;
        }
    }
    Ok(())
}

/// What an [`Edit`] makes of an archive, thing by thing.
pub(super) struct Plan<'a> {
    edit: &'a Edit,
    /// Everything that comes in from the disk, folders before what is in
    /// them.
    coming: Vec<Coming>,
    /// Where a file comes in, and so takes the place of the one there.
    replaced: HashSet<String>,
    /// The folders the new archive lists, so that none is listed twice.
    folders: HashSet<String>,
    /// What stays at each path, and whether it is a folder: to say so
    /// before a file would take the place of a folder, or the other way.
    kinds: HashMap<String, bool>,
}

impl<'a> Plan<'a> {
    /// Looks at what comes in from the disk, and adds its bytes to what
    /// `progress` has to do.
    pub(super) fn new(edit: &'a Edit, progress: &Progress) -> Result<Plan<'a>, String> {
        let mut all = Vec::new();
        for (from, to) in &edit.add {
            coming(from, to, &mut all)?;
        }
        let bytes: u64 = all.iter().map(|c| c.len).sum();
        progress.bytes_total.fetch_add(bytes, Relaxed);
        let replaced = (all.iter())
            .filter(|c| !c.folder)
            .map(|c| c.to.clone())
            .collect();
        Ok(Plan {
            edit,
            coming: all,
            replaced,
            folders: HashSet::new(),
            kinds: HashMap::new(),
        })
    }

    /// Whether files come in from the disk.
    pub(super) fn brings_files(&self) -> bool {
        self.coming.iter().any(|c| !c.folder)
    }

    /// The path that `path` of the old archive has in the new one, when
    /// it is given another.
    pub(super) fn renamed(&self, path: &str) -> Option<String> {
        (self.edit.rename.iter())
            .find(|(from, _)| below(path, from))
            .map(|(from, to)| format!("{to}{}", &path[from.len()..]))
    }

    /// The path in the new archive of what is at `path` in the old one.
    /// `None` when it does not stay: it is taken out, a file comes in at
    /// its path, or it is a folder that is listed already.
    pub(super) fn stays(&mut self, path: &str, folder: bool) -> Option<String> {
        if self.edit.remove.iter().any(|gone| below(path, gone)) {
            return None;
        }
        let path = self.renamed(path).unwrap_or_else(|| path.to_owned());
        if !folder && self.replaced.contains(&path) {
            return None;
        }
        if folder && !self.folders.insert(path.clone()) {
            return None;
        }
        self.kinds.insert(path.clone(), folder);
        Some(path)
    }
}

/// How one kind of archive takes a folder and a file.
pub(super) trait Out {
    /// A folder at `path`: a new one with nothing in it, or the folder
    /// `from` of the disk.
    fn folder(&mut self, path: &str, from: Option<&Path>) -> Result<(), String>;
    /// The file `from` of the disk at `path`, with the bytes that `bytes`
    /// reads.
    fn file(&mut self, path: &str, from: &Path, bytes: &mut dyn Read) -> Result<(), String>;
}

/// Reads a file of the disk for an archive: counts what was read, and
/// stops when the job is asked to.
struct Counted<'a> {
    from: fs::File,
    progress: &'a Progress,
}

impl Read for Counted<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.progress.stopped() {
            return Err(io::Error::other("it was stopped"));
        }
        let n = self.from.read(into)?;
        self.progress.bytes.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}

/// Writes the new folders of the plan and all that comes in from the
/// disk, after what stayed of the old archive. False when it was asked
/// to stop.
pub(super) fn bring_in(
    plan: &mut Plan,
    out: &mut dyn Out,
    progress: &Progress,
) -> Result<bool, String> {
    for path in &plan.edit.folders {
        if plan.folders.insert(path.clone()) {
            out.folder(path, None)?;
        }
    }
    for coming in &plan.coming {
        if progress.stopped() {
            return Ok(false);
        }
        progress.set_now(&coming.from);
        let failed = |e: &dyn std::fmt::Display| {
            format!("{} could not be put in: {e}", coming.from.display())
        };
        match (coming.folder, plan.kinds.get(&coming.to)) {
            (true, Some(false)) => {
                return Err(failed(&"a file with that name is in the archive"));
            }
            (false, Some(true)) => {
                return Err(failed(&"a folder with that name is in the archive"));
            }
            _ => {}
        }
        if coming.folder {
            if plan.folders.insert(coming.to.clone()) {
                (out.folder(&coming.to, Some(&coming.from))).map_err(|e| failed(&e))?;
            }
            continue;
        }
        let from = fs::File::open(&coming.from).map_err(|e| failed(&e))?;
        let mut bytes = Counted { from, progress };
        match out.file(&coming.to, &coming.from, &mut bytes) {
            Ok(()) => {}
            Err(_) if progress.stopped() => return Ok(false),
            Err(e) => return Err(failed(&e)),
        }
    }
    Ok(true)
}

/// A file beside `file` that is not there yet, for the new archive.
fn beside(file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = crate::ops::cut_for_part(&name);
    (1..)
        .map(|n| file.with_file_name(format!(".{name}.ffss-{}-{n}", std::process::id())))
        .find(|p| fs::symlink_metadata(p).is_err())
        .expect("a name that is free")
}

/// Has `write` make the new archive in a file beside `file`, which then
/// takes the place of `file`. When `write` fails, or says false because
/// it was asked to stop, `file` is as it was.
pub(super) fn in_place(
    file: &Path,
    write: impl FnOnce(fs::File) -> Result<bool, String>,
) -> Result<bool, String> {
    // Where a link leads to the archive, the archive is what changes.
    let file = &fs::canonicalize(file).map_err(say)?;
    let before = super::stamp(file).map_err(say)?;
    let temp = beside(file);
    let made = fs::File::create_new(&temp)
        .map_err(|e| format!("the folder it is in cannot be written to ({e})"))?;
    match write(made) {
        Ok(true) => {
            // On the disk before it takes the place of the old one, and
            // before what was moved into it is taken away.
            (fs::File::options().write(true).open(&temp))
                .and_then(|made| made.sync_all())
                .map_err(|e| {
                    let _ = fs::remove_file(&temp);
                    say(e)
                })?;
            // The new archive may be used as the old one could.
            if let Ok(meta) = fs::metadata(file) {
                let _ = fs::set_permissions(&temp, meta.permissions());
            }
            // What another program wrote into it since is not in the new
            // one.
            if super::stamp(file).ok() != Some(before) {
                let _ = fs::remove_file(&temp);
                return Err("another program changed it meanwhile. Try again".into());
            }
            fs::rename(&temp, file).map_err(|e| {
                let _ = fs::remove_file(&temp);
                say(e)
            })?;
            if let Some(dir) = file.parent() {
                crate::copy::flush_folder(dir);
            }
            Ok(true)
        }
        other => {
            let _ = fs::remove_file(&temp);
            other
        }
    }
}
