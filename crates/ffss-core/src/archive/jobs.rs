//! The jobs on files when an archive is part of them: copying out of
//! one, and into, renaming and deleting inside, and packing files into a
//! new archive.
//!
//! [`run`] looks at the paths of a job and leaves the job to `ops` when
//! none of them leads into an archive. Files that go from one archive
//! into another are unpacked into a folder for temporary files on the
//! way.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::edit::Edit;
use super::{
    Archive, Format, Hold, Unpack, change, folder, folder_of, inside, join, lock, name_of,
    temp_dir, unpack,
};
use crate::list::Kind;
use crate::noted::{self, Noted};
use crate::ops::{self, Clash, How, Job, Outcome, Progress};

/// Carries out `job` if an archive is part of it. `None` when it is all
/// on the disk.
pub(crate) fn run(job: &Job, progress: &Progress) -> Option<Outcome> {
    let mut out = Outcome::default();
    // From before the archives are looked at until they are changed.
    let Some(_hold) = Hold::of(changed(job).into_iter(), progress) else {
        out.stopped = true;
        return Some(out);
    };
    match job {
        Job::Copy { from, to, how } => transfer(from, to, how, false, progress, &mut out)?,
        Job::Move { from, to, how } => transfer(from, to, how, true, progress, &mut out)?,
        Job::Pack { from, to } => pack(from, to, progress, &mut out),
        Job::Trash(paths) => {
            let found = found(paths, &mut out)?;
            for (path, spot) in paths.iter().zip(found) {
                match spot {
                    Some(_) => out.errors.push(format!(
                        "{} is in an archive, where there is no trash. Delete it instead",
                        ops::name_of(path)
                    )),
                    None => ops::run_into(&Job::Trash(vec![path.clone()]), progress, &mut out),
                }
            }
        }
        Job::Delete(paths) => delete(paths, progress, &mut out)?,
        Job::Rename { path, name } => match inside(path) {
            Ok(None) => return None,
            Ok(Some((archive, inner))) => match rename(&archive, &inner, name, progress) {
                Ok(()) => {
                    out.made.push(path.with_file_name(name));
                    out.done = 1;
                }
                Err(e) => out.errors.push(e),
            },
            Err(e) => out.errors.push(e),
        },
        Job::NewFolder { dir, name } => match folder(dir) {
            Ok(None) => return None,
            Ok(Some((archive, inner))) => match new_folder(&archive, &inner, name, progress) {
                Ok(()) => {
                    out.made.push(dir.join(name));
                    out.done = 1;
                }
                Err(e) => out.errors.push(e),
            },
            Err(e) => out.errors.push(e),
        },
        Job::NewFile { dir, name } => match folder(dir) {
            Ok(None) => return None,
            Ok(Some(_)) => out.errors.push(format!(
                "Could not make the file {name}: a new file can only be made on the disk, not in an archive"
            )),
            Err(e) => out.errors.push(e),
        },
        Job::RenameMany(names) => {
            let paths: Vec<_> = names.iter().map(|(path, _)| path.clone()).collect();
            found(&paths, &mut out)?;
            out.errors.push(
                "Many files can only be renamed at once on the disk: in an archive, rename one at a time"
                    .into(),
            );
        }
        Job::Link { from, to, .. } => {
            let mut paths = from.clone();
            paths.push(to.clone());
            found(&paths, &mut out)?;
            out.errors.push(
                "A link can only be made on the disk, to what is on the disk, not in an \
                 archive. Copy it instead"
                    .into(),
            );
        }
        // These are only ever asked for on the disk.
        Job::Restore(_)
        | Job::Untrash(_)
        | Job::Permissions { .. }
        | Job::Dates { .. }
        | Job::Owner { .. }
        | Job::Rate(_)
        | Job::RateBy { .. }
        | Job::Note(_)
        | Job::SyncNotes(_)
        | Job::Tag(_)
        | Job::TagBy { .. }
        | Job::PutBack(_)
        | Job::Purge(_)
        | Job::EmptyTrash
        | Job::Eject(_) => return None,
    }
    Some(out)
}

/// The paths of `job` that lead into the archives it may change. A path
/// of the disk is among them where it may be an archive itself, that
/// something is put into.
fn changed(job: &Job) -> Vec<&Path> {
    fn in_archives(paths: &[PathBuf]) -> Vec<&Path> {
        (paths.iter().map(PathBuf::as_path))
            .filter(|path| fs::symlink_metadata(path).is_err())
            .collect()
    }
    // Of the many files of one folder, one leads to the archive.
    let mut all = match job {
        Job::Copy { to, .. } | Job::Pack { to, .. } => vec![to.as_path()],
        Job::Move { from, to, .. } => [in_archives(from), vec![to.as_path()]].concat(),
        Job::Delete(paths) => in_archives(paths),
        Job::Rename { path, .. } => in_archives(std::slice::from_ref(path)),
        Job::NewFolder { dir, .. } => vec![dir.as_path()],
        _ => Vec::new(),
    };
    all.dedup_by_key(|path| path.parent());
    all
}

/// Where each of `paths` leads. `None` when all are on the disk.
fn found(paths: &[PathBuf], out: &mut Outcome) -> Option<Vec<Option<(Archive, String)>>> {
    let mut all = Vec::new();
    let mut any = false;
    for path in paths {
        match inside(path) {
            Ok(spot) => {
                any |= spot.is_some();
                all.push(spot);
            }
            Err(e) => {
                any = true;
                out.errors.push(e);
                all.push(None);
            }
        }
    }
    any.then_some(all)
}

/// The things to do in one archive, kept together so that the archive is
/// gone through once.
struct PerArchive<T> {
    archive: Archive,
    things: Vec<T>,
}

fn group<T>(groups: &mut Vec<PerArchive<T>>, archive: &Archive, thing: T) {
    match groups.iter_mut().find(|g| g.archive.file == archive.file) {
        Some(group) => group.things.push(thing),
        None => groups.push(PerArchive {
            archive: archive.clone(),
            things: vec![thing],
        }),
    }
}

fn rename(archive: &Archive, inner: &str, name: &str, progress: &Progress) -> Result<(), String> {
    ops::check_name(name)?;
    let old = name_of(inner);
    let to = join(folder_of(inner), name);
    let index = archive.index()?;
    if index.get(inner).is_none() {
        return Err(format!("Could not rename {old}: it is not there any more"));
    }
    if to == inner {
        return Ok(());
    }
    if index.get(&to).is_some() {
        return Err(format!(
            "Could not rename {old}: {name} is already there. Choose another name"
        ));
    }
    let edit = Edit {
        rename: vec![(inner.to_owned(), to)],
        ..Default::default()
    };
    change(archive, &edit, progress).map(|_| ())
}

fn new_folder(
    archive: &Archive,
    inner: &str,
    name: &str,
    progress: &Progress,
) -> Result<(), String> {
    ops::check_name(name)?;
    let made = join(inner, name);
    if archive.index()?.get(&made).is_some() {
        return Err(format!(
            "Could not make the folder: {name} is already there. Choose another name"
        ));
    }
    let edit = Edit {
        folders: vec![made],
        ..Default::default()
    };
    change(archive, &edit, progress).map(|_| ())
}

fn delete(paths: &[PathBuf], progress: &Progress, out: &mut Outcome) -> Option<()> {
    let found = found(paths, out)?;
    let mut groups: Vec<PerArchive<String>> = Vec::new();
    for (path, spot) in paths.iter().zip(found) {
        match spot {
            Some((archive, inner)) => group(&mut groups, &archive, inner),
            None => ops::run_into(&Job::Delete(vec![path.clone()]), progress, out),
        }
    }
    for PerArchive { archive, things } in groups {
        if progress.stopped() {
            out.stopped = true;
            return Some(());
        }
        let count = things.len();
        let edit = Edit {
            remove: things,
            ..Default::default()
        };
        match change(&archive, &edit, progress) {
            Ok(true) => {
                out.done += count;
                progress.items.fetch_add(count as u64, Relaxed);
            }
            Ok(false) => out.stopped = true,
            Err(e) => out.errors.push(e),
        }
    }
    Some(())
}

/// Makes the archive `to`, of the kind its name says, and puts `from`
/// into it.
fn pack(from: &[PathBuf], to: &Path, progress: &Progress, out: &mut Outcome) {
    let name = ops::name_of(to);
    if super::exists(to) {
        out.errors.push(format!(
            "Could not make {name}: it is already there. Choose another name"
        ));
        return;
    }
    // A password can be given to the kinds that have a lock.
    let lockable = matches!(Format::of_name(&name), Some(Format::Zip | Format::SevenZ));
    if lock::new_and_locked(to) && !lockable {
        lock::made(to);
        lock::forget(to);
        out.errors.push(format!(
            "Could not make {name}: only a ZIP or a 7z archive can be locked with a password. Choose one of those, or leave the password out"
        ));
        return;
    }
    if let Err(e) = super::create(to) {
        lock::made(to);
        lock::forget(to);
        out.errors.push(format!("Could not make {name}: {e}"));
        return;
    }
    if transfer(from, to, &Clash::Skip.into(), false, progress, out).is_none() {
        out.errors.push(format!("Could not make {name}"));
    }
    let locked = lock::made(to);
    // One that was stopped, or got nothing, is not left behind empty.
    if out.done == 0 {
        let _ = fs::remove_file(to);
        if locked {
            lock::forget(to);
        }
    } else {
        out.made = vec![to.to_owned()];
    }
}

/// Said when a move copied only part of what it was asked to.
const NOT_TAKEN_OUT: &str =
    "Not everything could be unpacked, so nothing was taken out of the archive it came from";

/// Said of a folder that would be put into a folder that is there, with
/// only the newer files replacing theirs: the files of an archive are
/// put in or taken out as a whole folder.
const NEWER_IN_FOLDER: &str = "a folder of that name is there, and where an archive is part of it, \
     the newer files cannot be picked out of a folder, so it was left alone. Choose Replace or \
     Keep both for it, or unpack it to another folder first";

/// What is taken away once a move has arrived.
enum Leaves {
    /// With what is there before it is packed: what comes later is not
    /// in the archive.
    Disk(PathBuf, Noted),
    Archive(Archive, String),
}

/// Copies or moves `from` into `to`, when `to` or one of `from` is in an
/// archive.
fn transfer(
    from: &[PathBuf],
    to: &Path,
    how: &How,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
) -> Option<()> {
    let dest = match folder(to) {
        Ok(dest) => dest,
        Err(e) => {
            out.errors.push(e);
            return Some(());
        }
    };
    let found = match (found(from, out), &dest) {
        (Some(found), _) => found,
        (None, Some(_)) => from.iter().map(|_| None).collect(),
        (None, None) => return None,
    };
    // An archive is read by other code, which knows no name filter.
    if !how.only.is_empty() {
        out.errors.push(
            "A name filter does not reach into an archive. Copy without one, or unpack \
             the archive first"
                .into(),
        );
        return Some(());
    }
    match dest {
        None => out_of(from, found, to, how, moving, progress, out),
        Some((archive, inner)) => {
            into(
                from, found, to, &archive, &inner, how, moving, progress, out,
            );
        }
    }
    Some(())
}

/// Copies or moves `from`, some of it in archives, into the folder `to`
/// of the disk.
fn out_of(
    from: &[PathBuf],
    found: Vec<Option<(Archive, String)>>,
    to: &Path,
    how: &How,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
) {
    let verb = if moving { "move" } else { "copy" };
    let mut groups: Vec<PerArchive<Unpack>> = Vec::new();
    for (path, spot) in from.iter().zip(found) {
        let Some((archive, inner)) = spot else {
            ops::transfer(std::slice::from_ref(path), to, how, moving, progress, out);
            continue;
        };
        let name = name_of(&inner).to_owned();
        let failed = |e: &str| format!("Could not {verb} {name}: {e}");
        let item = match archive.index() {
            Ok(index) => index.get(&inner).cloned(),
            Err(e) => {
                out.errors.push(e);
                continue;
            }
        };
        let Some(item) = item else {
            out.errors.push(failed("it is not there any more"));
            continue;
        };
        if moving && let Some(why) = archive.read_only() {
            out.errors.push(failed(&format!("{why}, or copy it")));
            continue;
        }
        let mut dest = to.join(&name);
        if let Ok(there) = fs::symlink_metadata(&dest) {
            match how.of(&name) {
                Clash::Skip => {
                    out.skipped += 1;
                    continue;
                }
                Clash::KeepBoth => dest = to.join(ops::free_name(to, &name)),
                clash @ (Clash::Replace | Clash::Newer) => {
                    match (item.kind == Kind::Folder, there.is_dir()) {
                        (true, false) => {
                            out.errors.push(failed(
                                "it is a file there and a folder here, so it was left alone",
                            ));
                            continue;
                        }
                        (false, true) => {
                            out.errors.push(failed(
                                "it is a folder there and a file here, so it was left alone",
                            ));
                            continue;
                        }
                        (true, true) if clash == Clash::Newer => {
                            out.errors.push(failed(NEWER_IN_FOLDER));
                            continue;
                        }
                        (false, false)
                            if clash == Clash::Newer
                                && !ops::newer(item.modified, there.modified().ok()) =>
                        {
                            out.skipped += 1;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
        }
        group(&mut groups, &archive, Unpack { inner, to: dest });
    }
    for PerArchive { archive, things } in groups {
        if progress.stopped() {
            out.stopped = true;
            return;
        }
        let before = out.errors.len();
        match unpack(&archive, &things, progress, &mut out.errors) {
            Ok(true) => {}
            Ok(false) => {
                out.stopped = true;
                return;
            }
            Err(e) => {
                out.errors.push(e);
                continue;
            }
        }
        out.done += things.len();
        progress.items.fetch_add(things.len() as u64, Relaxed);
        out.made.extend(things.iter().map(|t| t.to.clone()));
        if moving && out.errors.len() > before {
            // What could not be unpacked must not be lost.
            out.errors.push(NOT_TAKEN_OUT.to_owned());
        } else if moving && let Err(e) = crate::copy::flush_disk(to) {
            // On the disk first: a power cut must not find them gone
            // from the archive and not yet written here.
            out.errors.push(format!(
                "It was copied, but it is not sure that the copy is on the disk, so nothing \
                 was taken out of the archive: {e}"
            ));
        } else if moving {
            let edit = Edit {
                remove: things.into_iter().map(|t| t.inner).collect(),
                ..Default::default()
            };
            if let Err(e) = change(&archive, &edit, &Progress::default()) {
                out.errors.push(format!(
                    "It was copied, but not taken out of the archive: {e}"
                ));
            }
        }
    }
}

/// Copies or moves `from` into the folder `inner` of the archive `dest`,
/// which the path `to` leads to.
#[allow(clippy::too_many_arguments)]
fn into(
    from: &[PathBuf],
    found: Vec<Option<(Archive, String)>>,
    to: &Path,
    dest: &Archive,
    inner: &str,
    how: &How,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
) {
    let verb = if moving { "move" } else { "copy" };
    if let Some(why) = dest.read_only() {
        out.errors.push(why);
        return;
    }
    let index = match dest.index() {
        Ok(index) => index,
        Err(e) => return out.errors.push(e),
    };
    if !index.is_folder(inner) {
        out.errors.push(format!(
            "{} is not there any more. Choose another folder.",
            to.display()
        ));
        return;
    }
    let stage = match temp_dir() {
        Ok(stage) => stage,
        Err(e) => return out.errors.push(e),
    };
    let mut edit = Edit::default();
    let mut leaves = Vec::new();
    let mut staged: Vec<PerArchive<Unpack>> = Vec::new();
    // The names this job puts there, which the next one must not take.
    let mut arriving: Vec<String> = Vec::new();
    let mut made = Vec::new();
    for (n, (path, spot)) in from.iter().zip(found).enumerate() {
        let name = ops::name_of(path);
        let failed = |e: &str| format!("Could not {verb} {name}: {e}");
        let here = path.parent() == Some(to);
        if here && moving {
            // It is where it is asked to be.
            out.skipped += 1;
            continue;
        }
        // Whether it is a folder, and when it was last changed.
        let (is_folder, changed) = match &spot {
            None => match fs::metadata(path) {
                Ok(meta) => (meta.is_dir(), meta.modified().ok()),
                Err(e) => {
                    out.errors.push(failed(&e.to_string()));
                    continue;
                }
            },
            Some((archive, at)) => match archive.index().map(|i| i.get(at).cloned()) {
                Ok(Some(item)) => (item.kind == Kind::Folder, item.modified),
                Ok(None) => {
                    out.errors.push(failed("it is not there any more"));
                    continue;
                }
                Err(e) => {
                    out.errors.push(e);
                    continue;
                }
            },
        };
        // The archive may be in the folder over a link, so its file is
        // asked about too.
        if is_folder
            && (to.starts_with(path) || spot.is_none() && ops::is_in(dest.outermost(), path))
        {
            out.errors.push(failed("a folder cannot go into itself"));
            continue;
        }
        if !is_folder && spot.is_none() && ops::same_folder(dest.outermost(), path) {
            out.errors.push(failed("an archive cannot go into itself"));
            continue;
        }
        if moving
            && let Some((archive, _)) = &spot
            && let Some(why) = archive.read_only()
        {
            out.errors.push(failed(&format!("{why}, or copy it")));
            continue;
        }
        let taken = |name: &str| {
            let at = join(inner, name);
            index.get(&at).is_some() || arriving.contains(&at)
        };
        let mut target = join(inner, &name);
        let mut merge = false;
        if taken(&name) {
            // A copy into its own folder is a second one by another name.
            match if here { Clash::KeepBoth } else { how.of(&name) } {
                Clash::Skip => {
                    out.skipped += 1;
                    continue;
                }
                Clash::KeepBoth => target = join(inner, &ops::free_name_by(&name, taken)),
                clash @ (Clash::Replace | Clash::Newer) => {
                    match (is_folder, index.is_folder(&target)) {
                        (true, false) => {
                            out.errors.push(failed(
                                "it is a file there and a folder here, so it was left alone",
                            ));
                            continue;
                        }
                        (false, true) => {
                            out.errors.push(failed(
                                "it is a folder there and a file here, so it was left alone",
                            ));
                            continue;
                        }
                        (true, true) if clash == Clash::Newer => {
                            out.errors.push(failed(NEWER_IN_FOLDER));
                            continue;
                        }
                        (false, false) if clash == Clash::Newer => {
                            let there = index.get(&target).and_then(|item| item.modified);
                            if !ops::newer(changed, there) {
                                out.skipped += 1;
                                continue;
                            }
                        }
                        (folders, _) => merge = folders,
                    }
                }
            }
        }
        match spot {
            None => {
                edit.add.push((path.clone(), target.clone()));
                if moving {
                    leaves.push((target.clone(), Leaves::Disk(path.clone(), Noted::of(path))));
                }
            }
            // Within one archive a move is another path for what is
            // there, unless it is put into a folder that stays.
            Some((archive, at)) if moving && archive.file == dest.file && !merge => {
                if index.get(&target).is_some() {
                    edit.remove.push(target.clone());
                }
                edit.rename.push((at, target.clone()));
            }
            Some((archive, at)) => {
                // Unpacked on the way, each under a number of its own so
                // that two of the same name stay apart.
                let on_the_way = stage.join(n.to_string()).join(name_of(&target));
                let want = Unpack {
                    inner: at.clone(),
                    to: on_the_way.clone(),
                };
                group(&mut staged, &archive, want);
                edit.add.push((on_the_way, target.clone()));
                if moving {
                    leaves.push((target.clone(), Leaves::Archive(archive, at)));
                }
            }
        }
        made.push((target.clone(), to.join(name_of(&target))));
        arriving.push(target);
    }
    let before = out.errors.len();
    let result = (|| -> Result<bool, String> {
        for PerArchive { archive, things } in &staged {
            if !unpack(archive, things, progress, &mut out.errors)? {
                return Ok(false);
            }
        }
        // What could not be unpacked does not come in.
        edit.add.retain(|(from, _)| fs::metadata(from).is_ok());
        if edit.add.is_empty() && edit.rename.is_empty() {
            return Ok(true);
        }
        change(dest, &edit, progress)
    })();
    let _ = fs::remove_dir_all(&stage);
    match result {
        Ok(true) => {}
        Ok(false) => {
            out.stopped = true;
            return;
        }
        Err(e) => {
            out.errors.push(e);
            return;
        }
    }
    let arrived: Vec<&String> = (edit.add.iter().map(|(_, to)| to))
        .chain(edit.rename.iter().map(|(_, to)| to))
        .collect();
    out.done += arrived.len();
    progress.items.fetch_add(arrived.len() as u64, Relaxed);
    let came = |target: &String| arrived.contains(&target);
    (out.made).extend(made.into_iter().filter(|m| came(&m.0)).map(|m| m.1));
    // What was moved is taken away where it came from, unless part of it
    // could not be read: that must not be lost.
    let whole = out.errors.len() == before;
    let mut groups: Vec<PerArchive<String>> = Vec::new();
    for (target, leave) in leaves {
        if !came(&target) {
            continue;
        }
        match leave {
            Leaves::Disk(path, noted) => {
                let name = ops::name_of(&path);
                match noted.take_away(&path, &|_, _| false) {
                    Ok(0) => {}
                    Ok(late) => {
                        let said = noted::said(late);
                        out.errors.push(format!("Could not move {name}: {said}"));
                    }
                    Err(e) => out
                        .errors
                        .push(format!("{name} was copied, but not taken away here: {e}")),
                }
            }
            Leaves::Archive(archive, at) if whole => group(&mut groups, &archive, at),
            Leaves::Archive(..) => {}
        }
    }
    if !whole && moving {
        out.errors.push(NOT_TAKEN_OUT.to_owned());
    }
    for PerArchive { archive, things } in groups {
        let edit = Edit {
            remove: things,
            ..Default::default()
        };
        if let Err(e) = change(&archive, &edit, &Progress::default()) {
            out.errors.push(format!(
                "It was copied, but not taken out of the archive: {e}"
            ));
        }
    }
}
