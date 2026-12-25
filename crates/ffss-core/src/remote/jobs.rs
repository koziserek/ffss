//! The jobs on files when a server is part of them: copying and moving
//! to one, from one and between two, and renaming, deleting and making
//! folders on one.
//!
//! [`run`] looks at the paths of a job and leaves the job to `ops` when
//! none of them names a server. What it does itself is written against a
//! [`Spot`], which is a place on the disk or on a server, so that a copy
//! is the same code whichever way it goes.
//!
//! As on the disk, a file is never written into: a copy arrives under a
//! hidden name beside, and takes the place of a file that is there only
//! once it is whole. A copy that fails halfway, which a network makes
//! likely, leaves what was there as it was.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::{Backend, Meta, Server, at, backend, join, real, said};
use crate::list::Kind;
use crate::noted::{self, Noted, Stamp};
use crate::ops::{self, Clash, How, Job, Outcome, Progress};
use crate::pattern::Pattern;

/// A place for a file or a folder: on the disk, or on a server.
#[derive(Clone)]
enum Spot {
    Disk(PathBuf),
    Far {
        backend: Arc<dyn Backend>,
        server: Server,
        /// The path that names it, as the user sees it.
        shown: PathBuf,
        /// The path on the server.
        inner: String,
    },
}

impl Spot {
    /// The place `path` names. Signs in to its server where that needs
    /// no question.
    fn of(path: &Path) -> Result<Spot, String> {
        let Some((server, inner)) = at(path) else {
            return Ok(Spot::Disk(path.to_owned()));
        };
        let backend = backend(&server)?;
        let inner = real(&*backend, &inner);
        Ok(Spot::Far {
            backend,
            server,
            shown: path.to_owned(),
            inner,
        })
    }

    /// The path that names it.
    fn path(&self) -> &Path {
        match self {
            Spot::Disk(path) => path,
            Spot::Far { shown, .. } => shown,
        }
    }

    fn name(&self) -> String {
        ops::name_of(self.path())
    }

    /// The place of `name` in this folder.
    fn join(&self, name: &str) -> Spot {
        match self {
            Spot::Disk(path) => Spot::Disk(path.join(name)),
            Spot::Far {
                backend,
                server,
                shown,
                inner,
            } => Spot::Far {
                backend: backend.clone(),
                server: server.clone(),
                shown: shown.join(name),
                inner: join(inner, name),
            },
        }
    }

    /// Another name in the folder this is in.
    fn beside(&self, name: &str) -> Spot {
        match self {
            Spot::Disk(path) => Spot::Disk(path.with_file_name(name)),
            Spot::Far {
                backend,
                server,
                shown,
                inner,
            } => {
                let folder = inner.rsplit_once('/').map_or("", |(folder, _)| folder);
                Spot::Far {
                    backend: backend.clone(),
                    server: server.clone(),
                    shown: shown.with_file_name(name),
                    inner: format!("{folder}/{name}"),
                }
            }
        }
    }

    /// Whether both are on the disk, or on one server: then a rename
    /// moves between them.
    fn same_store(&self, other: &Spot) -> bool {
        match (self, other) {
            (Spot::Disk(_), Spot::Disk(_)) => true,
            (Spot::Far { server: a, .. }, Spot::Far { server: b, .. }) => a == b,
            _ => false,
        }
    }

    /// Whether this is `folder`, or somewhere in it.
    fn is_under(&self, folder: &Spot) -> bool {
        match (self, folder) {
            (Spot::Disk(a), Spot::Disk(b)) => a.starts_with(b),
            (Spot::Far { inner: a, .. }, Spot::Far { inner: b, .. }) => {
                self.same_store(folder) && Path::new(a).starts_with(b)
            }
            _ => false,
        }
    }

    /// What is there, as itself: a link is not followed. `None` when
    /// nothing is.
    fn meta(&self) -> io::Result<Option<Meta>> {
        let found = match self {
            Spot::Disk(path) => fs::symlink_metadata(path).map(|m| disk_meta(&m)),
            Spot::Far { backend, inner, .. } => backend.meta(inner),
        };
        match found {
            Ok(meta) => Ok(Some(meta)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn exists(&self) -> bool {
        !matches!(self.meta(), Ok(None))
    }

    /// The names in this folder. A name that is not one is an error, so
    /// that nothing is done to only a part of a folder.
    fn names(&self) -> io::Result<Vec<String>> {
        let (names, odd) = self.names_and_odd()?;
        match odd.first() {
            Some(name) => Err(io::Error::other(not_text(std::slice::from_ref(name)))),
            None => Ok(names),
        }
    }

    /// The names in this folder, and those of the disk that are not
    /// text (UTF-8), as well as they can be shown: a server is only told
    /// names that are.
    ///
    /// What a server says is not trusted: a "name" such as `../../x`
    /// would lead out of the folder, so it is an error.
    fn names_and_odd(&self) -> io::Result<(Vec<String>, Vec<String>)> {
        let (mut names, mut odd) = (Vec::new(), Vec::new());
        match self {
            Spot::Disk(path) => {
                for entry in fs::read_dir(path)? {
                    match entry?.file_name().into_string() {
                        Ok(name) => names.push(name),
                        Err(name) => odd.push(name.to_string_lossy().into_owned()),
                    }
                }
            }
            Spot::Far { backend, inner, .. } => {
                for (name, _) in backend.list(inner)? {
                    match name.as_str() {
                        "." | ".." => {}
                        name if name.is_empty() || name.contains(['/', '\0']) => {
                            return Err(not_a_name(name));
                        }
                        _ => names.push(name),
                    }
                }
            }
        }
        Ok((names, odd))
    }

    /// The place of `name` in this folder, for a name that came from
    /// elsewhere: refused when it is no name on the disk of this
    /// machine, where it could lead out of the folder.
    fn join_checked(&self, name: &str) -> io::Result<Spot> {
        match self {
            Spot::Disk(_) if !ops::is_one_name(name) => Err(not_a_name(name)),
            _ => Ok(self.join(name)),
        }
    }

    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        match self {
            Spot::Disk(path) => Ok(Box::new(fs::File::open(path)?)),
            Spot::Far { backend, inner, .. } => backend.open(inner),
        }
    }

    /// As [`Spot::open`], for a job that can be stopped while a server
    /// sends nothing.
    fn open_for<'a>(&self, progress: &'a Progress) -> io::Result<Box<dyn Read + 'a>> {
        let read = self.open()?;
        Ok(match self {
            Spot::Disk(_) => read,
            Spot::Far { .. } => Box::new(Ahead::new(read, progress)),
        })
    }

    fn make_folder(&self) -> io::Result<()> {
        match self {
            Spot::Disk(path) => fs::create_dir(path),
            Spot::Far { backend, inner, .. } => backend.make_folder(inner),
        }
    }

    /// Takes away a file or a link.
    fn remove_file(&self) -> io::Result<()> {
        match self {
            Spot::Disk(path) => fs::remove_file(path),
            Spot::Far { backend, inner, .. } => backend.remove_file(inner),
        }
    }

    /// Takes away a file, a link, or a folder with all that is in it. A
    /// link to a folder is taken away as the link it is. False when it
    /// was asked to stop.
    fn remove(&self, progress: &Progress) -> io::Result<bool> {
        if progress.stopped() {
            return Ok(false);
        }
        let Spot::Far { backend, inner, .. } = self else {
            return ops::remove(self.path()).map(|()| true);
        };
        let folder = backend.meta(inner)?.kind == Kind::Folder;
        if !folder {
            return backend.remove_file(inner).map(|()| true);
        }
        for name in self.names()? {
            let child = self.join(&name);
            progress.set_now(child.path());
            if !child.remove(progress)? {
                return Ok(false);
            }
        }
        backend.remove_folder(inner).map(|()| true)
    }

    /// Gives it the name and place of `to`, where nothing is. Both are
    /// on the disk, or on one server.
    fn rename(&self, to: &Spot) -> io::Result<()> {
        match (self, to) {
            (Spot::Disk(from), Spot::Disk(to)) => ops::rename_new(from, to),
            (
                Spot::Far { backend, inner, .. },
                Spot::Far {
                    inner: to_inner, ..
                },
            ) => backend.rename(inner, to_inner),
            _ => Err(io::Error::other("it is on another machine")),
        }
    }

    fn read_link(&self) -> io::Result<String> {
        match self {
            Spot::Disk(path) => fs::read_link(path).map(|t| t.to_string_lossy().into_owned()),
            Spot::Far { backend, inner, .. } => backend.read_link(inner),
        }
    }

    /// Makes a link here that leads to `target`.
    fn link(&self, target: &str) -> io::Result<()> {
        match self {
            Spot::Disk(path) => crate::copy::link(Path::new(target), path),
            Spot::Far { backend, inner, .. } => backend.link(target, inner),
        }
    }

    /// As old as `meta` says, and to be used as it says, as far as that
    /// can be set here. What cannot be set is left.
    fn keep(&self, meta: &Meta) {
        match self {
            Spot::Disk(path) => {
                if let Some(modified) = meta.modified {
                    let opened = match meta.kind {
                        Kind::Folder => fs::File::open(path),
                        _ => fs::File::options().write(true).open(path),
                    };
                    let _ = opened.and_then(|f| f.set_modified(modified));
                }
                #[cfg(unix)]
                if let Some(mode) = meta.mode {
                    use std::os::unix::fs::PermissionsExt as _;
                    let mode = mode & carried(meta);
                    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
                }
            }
            Spot::Far { backend, inner, .. } => {
                if let Some(mode) = meta.mode {
                    let _ = backend.set_mode(inner, mode & carried(meta));
                }
                if let Some(modified) = meta.modified {
                    let _ = backend.set_modified(inner, modified);
                }
            }
        }
    }
}

fn not_a_name(name: &str) -> io::Error {
    io::Error::other(format!(
        "the server has something named {name:?}, which cannot be the name of a file here, so \
         it was not touched"
    ))
}

/// What is said of names on the disk that are not text.
fn not_text(names: &[String]) -> String {
    let more = match names.len() {
        0 | 1 => String::new(),
        n => format!(" and {} more", n - 1),
    };
    let first = names.first().map_or("", String::as_str);
    format!(
        "the name {first}{more} is not text that a server can be told (UTF-8). Give it \
         another name first"
    )
}

/// Which of the permissions go from one machine to another. A file has
/// another owner there, and a program that runs as its owner (setuid)
/// must not run as that one.
fn carried(meta: &Meta) -> u32 {
    match meta.kind {
        Kind::Folder => 0o7777,
        _ => 0o777,
    }
}

fn stamp(meta: &Meta) -> Stamp {
    match meta.kind == Kind::Folder && !meta.link {
        true => Stamp::Folder,
        false => Stamp::File(meta.size, meta.modified),
    }
}

/// What a copy has done so far.
#[derive(Default)]
struct Went {
    /// What was copied: a move takes only that away.
    noted: Noted,
    /// The names on the disk that could not be told to the server, so
    /// that what has them was not copied.
    odd: Vec<String>,
}

fn disk_meta(meta: &fs::Metadata) -> Meta {
    Meta {
        kind: match () {
            _ if meta.is_dir() => Kind::Folder,
            _ if meta.is_file() => Kind::File,
            _ => Kind::Other,
        },
        link: meta.is_symlink(),
        size: meta.len(),
        modified: meta.modified().ok(),
        accessed: meta.accessed().ok(),
        mode: disk_mode(meta),
        owner: None,
        group: None,
    }
}

#[cfg(unix)]
fn disk_mode(meta: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    Some(meta.permissions().mode() & 0o7777)
}

/// Windows has no such bits to carry to a server.
#[cfg(not(unix))]
fn disk_mode(_meta: &fs::Metadata) -> Option<u32> {
    None
}

/// Whether any of `paths` names a server.
fn any_far<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> bool {
    paths.into_iter().any(|path| at(path).is_some())
}

/// Carries out `job` if a server is part of it. `None` when it is all
/// on this machine.
pub(crate) fn run(job: &Job, progress: &Progress) -> Option<Outcome> {
    let mut out = Outcome::default();
    match job {
        Job::Copy { from, to, how } => {
            if !any_far(from.iter().chain([to])) {
                return None;
            }
            transfer(from, to, how, false, progress, &mut out);
        }
        Job::Move { from, to, how } => {
            if !any_far(from.iter().chain([to])) {
                return None;
            }
            let moved = transfer(from, to, how, true, progress, &mut out);
            if !how.replaces() && !moved.is_empty() {
                let back = moved.into_iter().map(|(from, to)| (to, from)).collect();
                out.undo = Some(Job::Restore(back));
            }
        }
        Job::Pack { from, to } => {
            if !any_far(from.iter().chain([to])) {
                return None;
            }
            out.errors.push(
                "Files on a server cannot be packed there. Copy them to this computer first".into(),
            );
        }
        Job::Trash(paths) => {
            if !any_far(paths) {
                return None;
            }
            for path in paths {
                match at(path) {
                    Some(_) => out.errors.push(format!(
                        "{} is on a server, where there is no trash. Delete it instead",
                        ops::name_of(path)
                    )),
                    None => ops::run_into(&Job::Trash(vec![path.clone()]), progress, &mut out),
                }
            }
        }
        Job::Delete(paths) => {
            if !any_far(paths) {
                return None;
            }
            delete(paths, progress, &mut out);
        }
        Job::Rename { path, name } => {
            at(path)?;
            match rename(path, name) {
                Ok(to) => {
                    if to != *path {
                        out.undo = Some(Job::Restore(vec![(to.clone(), path.clone())]));
                    }
                    out.made.push(to);
                    out.done = 1;
                }
                Err(e) => out.errors.push(e),
            }
        }
        Job::RenameMany(names) => {
            if !any_far(names.iter().map(|(path, _)| path)) {
                return None;
            }
            rename_many(names, progress, &mut out);
        }
        Job::Restore(paths) => {
            if !any_far(paths.iter().flat_map(|(from, to)| [from, to])) {
                return None;
            }
            restore(paths, progress, &mut out);
            out.undo = ops::restored(paths, &out.made);
        }
        Job::NewFolder { dir, name } => {
            at(dir)?;
            match new(dir, name, "folder", |spot| spot.make_folder()) {
                Ok(made) => {
                    out.made.push(made);
                    out.done = 1;
                }
                Err(e) => out.errors.push(e),
            }
        }
        Job::NewFile { dir, name } => {
            at(dir)?;
            let empty = |spot: &Spot| match spot {
                Spot::Far { backend, inner, .. } => {
                    backend.create(inner)?.done(&Progress::default())
                }
                Spot::Disk(path) => fs::File::create(path).map(|_| ()),
            };
            match new(dir, name, "file", empty) {
                Ok(made) => {
                    out.made.push(made);
                    out.done = 1;
                }
                Err(e) => out.errors.push(e),
            }
        }
        Job::Permissions { path, mode } => {
            at(path)?;
            match set_mode(path, *mode) {
                Ok(old) => {
                    out.undo = old.map(|mode| Job::Permissions {
                        path: path.clone(),
                        mode,
                    });
                    out.done = 1;
                }
                Err(e) => out.errors.push(format!(
                    "Could not change who may use {}: {e}",
                    ops::name_of(path)
                )),
            }
        }
        Job::Link { from, to, .. } => {
            if !any_far(from.iter().chain([to])) {
                return None;
            }
            out.errors.push(
                "A link can only be made on this computer, to what is on this computer. \
                 Copy it instead"
                    .into(),
            );
        }
        Job::Dates { path, .. } => {
            at(path)?;
            out.errors.push(format!(
                "Could not change the dates of {}: on a server they are set by the server",
                ops::name_of(path)
            ));
        }
        Job::Owner { path, .. } => {
            at(path)?;
            out.errors.push(format!(
                "Could not change who {} belongs to: that is for the server's own tools",
                ops::name_of(path)
            ));
        }
        // The trash and the disks are of this machine only, and
        // stars are only given on the disk (`tags::rate` says so).
        Job::Untrash(_)
        | Job::PutBack(_)
        | Job::Purge(_)
        | Job::EmptyTrash
        | Job::Eject(_)
        | Job::Rate(_)
        | Job::RateBy { .. }
        | Job::Note(_)
        | Job::SyncNotes(_)
        | Job::Tag(_)
        | Job::TagBy { .. } => {
            return None;
        }
    }
    Some(out)
}

fn delete(paths: &[PathBuf], progress: &Progress, out: &mut Outcome) {
    for path in paths {
        if progress.stopped() {
            out.stopped = true;
            return;
        }
        progress.set_now(path);
        let failed = |e: String| format!("Could not delete {}: {e}", ops::name_of(path));
        match Spot::of(path).and_then(|spot| spot.remove(progress).map_err(|e| said(&e))) {
            Ok(true) => out.done += 1,
            Ok(false) => {
                out.stopped = true;
                return;
            }
            Err(e) => out.errors.push(failed(e)),
        }
        progress.items.fetch_add(1, Relaxed);
    }
}

fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    ops::check_name(name)?;
    let old = ops::name_of(path);
    let failed = |e: String| format!("Could not rename {old}: {e}");
    let from = Spot::of(path).map_err(failed)?;
    let to = from.beside(name);
    if to.path() == path {
        return Ok(path.to_owned());
    }
    if to.exists() {
        return Err(failed(format!(
            "{name} is already there. Choose another name"
        )));
    }
    from.rename(&to).map_err(|e| failed(said(&e)))?;
    Ok(to.path().to_owned())
}

/// Gives each path the name beside it, one after the other. Names that
/// change places are not taken: that needs a name in between, and what
/// is in between on a server stays if the connection fails.
fn rename_many(names: &[(PathBuf, String)], progress: &Progress, out: &mut Outcome) {
    if let Err(e) = ops::check_names(names) {
        out.errors.push(e);
        return;
    }
    let taken = |name: &str, of: &Path| {
        (names.iter()).any(|(path, _)| path.parent() == of.parent() && ops::name_of(path) == name)
    };
    if names.iter().any(|(path, name)| taken(name, path)) {
        out.errors.push(
            "On a server, names cannot change places in one go. Rename them one after the other"
                .into(),
        );
        return;
    }
    let mut back = Vec::new();
    for (path, name) in names {
        if progress.stopped() {
            out.stopped = true;
            break;
        }
        progress.set_now(path);
        match rename(path, name) {
            Ok(to) => {
                if to != *path {
                    back.push((to.clone(), path.clone()));
                }
                out.made.push(to);
                out.done += 1;
            }
            Err(e) => out.errors.push(e),
        }
        progress.items.fetch_add(1, Relaxed);
    }
    if !back.is_empty() {
        back.reverse();
        out.undo = Some(Job::Restore(back));
    }
}

/// Makes each first path the second again, where nothing is.
fn restore(paths: &[(PathBuf, PathBuf)], progress: &Progress, out: &mut Outcome) {
    for (from, back) in paths {
        if progress.stopped() {
            out.stopped = true;
            return;
        }
        progress.set_now(back);
        let failed = |e: String| format!("Could not put {} back: {e}", ops::name_of(back));
        let put = || -> Result<bool, String> {
            let (from, back) = (Spot::of(from)?, Spot::of(back)?);
            if back.exists() {
                return Err("something else is there now".into());
            }
            let meta = (from.meta().map_err(|e| said(&e))?)
                .ok_or("it is not where it was put any more")?;
            if from.same_store(&back) {
                return from.rename(&back).map(|()| true).map_err(|e| said(&e));
            }
            let ask = Ask {
                only_newer: false,
                verify: false,
                only: None,
            };
            let mut went = Went::default();
            if !copy_tree(&from, &meta, &back, ask, progress, &mut went).map_err(|e| said(&e))? {
                return Ok(false);
            }
            take_away(&from, &went, None, progress)
        };
        match put() {
            Ok(true) => {
                out.made.push(back.clone());
                out.done += 1;
            }
            Ok(false) => {
                out.stopped = true;
                return;
            }
            Err(e) => out.errors.push(failed(e)),
        }
        progress.items.fetch_add(1, Relaxed);
    }
}

/// Makes something new by the name `name` in the folder `dir`.
fn new(
    dir: &Path,
    name: &str,
    what: &str,
    make: impl Fn(&Spot) -> io::Result<()>,
) -> Result<PathBuf, String> {
    ops::check_name(name)?;
    let failed = |e: String| format!("Could not make the {what} {name}: {e}");
    let spot = Spot::of(dir).map_err(failed)?.join(name);
    if spot.exists() {
        return Err(format!(
            "Could not make the {what}: {name} is already there. Choose another name"
        ));
    }
    make(&spot).map_err(|e| failed(said(&e)))?;
    Ok(spot.path().to_owned())
}

/// Sets who may use what is at `path`, and says what it was before,
/// where the server said.
fn set_mode(path: &Path, mode: u32) -> Result<Option<u32>, String> {
    let Spot::Far { backend, inner, .. } = Spot::of(path)? else {
        return Err("it is not on a server".into());
    };
    let old = backend.target(&inner).map_err(|e| said(&e))?.mode;
    backend.set_mode(&inner, mode).map_err(|e| said(&e))?;
    Ok(old.map(|mode| mode & 0o7777))
}

/// The bytes of the files at and under `path` of this machine, as far
/// as they can be read.
fn bytes_on_disk(path: &Path, progress: &Progress) -> u64 {
    if progress.stopped() {
        return 0;
    }
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta.len(),
        Ok(meta) if meta.is_dir() => match std::fs::read_dir(path) {
            Ok(inside) => inside
                .flatten()
                .map(|e| bytes_on_disk(&e.path(), progress))
                .sum(),
            Err(_) => 0,
        },
        _ => 0,
    }
}

/// The bytes of the files at and under `spot`, as far as they can be
/// read. With a name filter, of the files it takes.
fn bytes_under(spot: &Spot, progress: &Progress, only: Option<&Pattern>) -> u64 {
    if progress.stopped() {
        return 0;
    }
    if let Some(only) = only {
        return bytes_taken(spot, progress, only);
    }
    match spot {
        Spot::Disk(path) => bytes_on_disk(path, progress),
        Spot::Far { backend, inner, .. } => match backend.meta(inner) {
            Ok(meta) if meta.kind == Kind::Folder => {
                let Ok(listed) = backend.list(inner) else {
                    return 0;
                };
                listed
                    .into_iter()
                    .filter(|(name, _)| name != "." && name != "..")
                    .map(|(name, meta)| match meta.kind {
                        Kind::Folder => bytes_under(&spot.join(&name), progress, None),
                        Kind::File => meta.size,
                        Kind::Other => 0,
                    })
                    .sum()
            }
            Ok(meta) if meta.kind == Kind::File => meta.size,
            _ => 0,
        },
    }
}

/// As [`bytes_under`], of the files whose names `only` takes.
fn bytes_taken(spot: &Spot, progress: &Progress, only: &Pattern) -> u64 {
    if progress.stopped() {
        return 0;
    }
    let Ok(Some(meta)) = spot.meta() else {
        return 0;
    };
    match meta.kind {
        Kind::Folder if !meta.link => (spot.names().unwrap_or_default().iter())
            .map(|name| bytes_taken(&spot.join(name), progress, only))
            .sum(),
        Kind::File if !meta.link && only.matches(&spot.name()) => meta.size,
        _ => 0,
    }
}

/// Takes away what was copied from `from`, and nothing else: see
/// [`crate::noted`]. False when it was asked to stop, and an error when
/// something stays that should have gone.
fn take_away(
    from: &Spot,
    went: &Went,
    only: Option<&Pattern>,
    progress: &Progress,
) -> Result<bool, String> {
    if !went.odd.is_empty() {
        return Err(format!(
            "the rest was copied, and all of it stays here too: {}",
            not_text(&went.odd)
        ));
    }
    match take_noted(from, &went.noted, only, progress) {
        Ok(Some(0)) => Ok(true),
        Ok(Some(late)) => Err(noted::said(late)),
        Ok(None) => Ok(false),
        Err(e) => Err(format!(
            "it was copied, but not taken away here: {}",
            said(&e)
        )),
    }
}

/// Takes away what is noted at and under `spot`, and says how many
/// things stay that the name filter does not explain. None when it was
/// asked to stop.
fn take_noted(
    spot: &Spot,
    noted: &Noted,
    only: Option<&Pattern>,
    progress: &Progress,
) -> io::Result<Option<u64>> {
    if progress.stopped() {
        return Ok(None);
    }
    progress.set_now(spot.path());
    let Some(meta) = spot.meta()? else {
        return Ok(Some(0));
    };
    let folder = meta.kind == Kind::Folder && !meta.link;
    if !folder && only.is_some_and(|only| !only.matches(&spot.name())) {
        return Ok(Some(0));
    }
    if !noted.holds(spot.path(), stamp(&meta)) {
        return Ok(Some(1));
    }
    if !folder {
        return spot.remove_file().map(|()| Some(0));
    }
    let mut late = 0;
    for name in spot.names()? {
        match take_noted(&spot.join(&name), noted, only, progress)? {
            Some(more) => late += more,
            None => return Ok(None),
        }
    }
    if spot.names()?.is_empty() {
        match spot {
            Spot::Disk(path) => fs::remove_dir(path)?,
            Spot::Far { backend, inner, .. } => backend.remove_folder(inner)?,
        }
    }
    Ok(Some(late))
}

/// Whether what is put into the folder `to` turns up beside `from`:
/// then both are one folder, reached in two ways, as over two names of a
/// server or over a server that is this machine. It is tried with an
/// empty folder that is taken away again.
fn same_folder(from: &Spot, to: &Spot) -> bool {
    let name = format!(".ffss-same-{}", std::process::id());
    let probe = to.join(&name);
    if probe.make_folder().is_err() {
        return false;
    }
    let found = matches!(from.beside(&name).meta(), Ok(Some(_)));
    let _ = probe.remove(&Progress::default());
    found
}

/// Copies or moves each of `from` into the folder `to`, and says where
/// each one that was moved went.
fn transfer(
    from: &[PathBuf],
    to: &Path,
    how: &How,
    moving: bool,
    progress: &Progress,
    out: &mut Outcome,
) -> Vec<(PathBuf, PathBuf)> {
    let verb = if moving { "move" } else { "copy" };
    progress.checking.store(how.verify, Relaxed);
    let mut moved = Vec::new();
    let to = match Spot::of(to) {
        Ok(to) => to,
        Err(e) => {
            out.errors.push(e);
            return moved;
        }
    };
    for source in from {
        if progress.stopped() {
            out.stopped = true;
            return moved;
        }
        progress.set_now(source);
        // Disk to disk, in a job that also has a server in it, is done
        // as any other on the disk.
        if let (Spot::Disk(to), None) = (&to, at(source)) {
            let one = std::slice::from_ref(source);
            moved.extend(ops::transfer(one, to, how, moving, progress, out));
            continue;
        }
        match transfer_one(source, &to, how, moving, progress) {
            Ok(Moved::Done(made)) => {
                if moving {
                    moved.push((source.clone(), made.clone()));
                }
                out.made.push(made);
                out.done += 1;
            }
            Ok(Moved::Skipped) => out.skipped += 1,
            Ok(Moved::LeftOut) => out.left_out += 1,
            Ok(Moved::Stopped) => {
                out.stopped = true;
                return moved;
            }
            Err(e) => out
                .errors
                .push(format!("Could not {verb} {}: {e}", ops::name_of(source))),
        }
        progress.items.fetch_add(1, Relaxed);
    }
    // The files in folders that stayed as they were, since the file
    // that would have replaced each was not newer.
    out.skipped += progress.left.swap(0, Relaxed) as usize;
    moved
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
    to: &Spot,
    how: &How,
    moving: bool,
    progress: &Progress,
) -> Result<Moved, String> {
    // What is in an archive is unpacked by other code, which knows
    // nothing of servers.
    if crate::archive::is_inside(source) || crate::archive::is_inside(to.path()) {
        return Err(
            "an archive and a server cannot be copied between. Copy it to this computer first"
                .into(),
        );
    }
    let name = source
        .file_name()
        .ok_or("it has no name to arrive under")?
        .to_string_lossy()
        .into_owned();
    let from = Spot::of(source)?;
    let meta = (from.meta().map_err(|e| said(&e))?).ok_or("it is not there any more")?;
    let folder = meta.kind == Kind::Folder;
    let only = Some(Pattern::new(&how.only)).filter(|only| !only.is_empty());
    let only = only.as_ref();
    if only.is_some_and(|only| !(folder && !meta.link) && !only.matches(&name)) {
        return Ok(Moved::LeftOut);
    }
    // A folder of which only some files go: it is never moved whole.
    let picking = only.is_some() && folder && !meta.link;
    if folder && to.is_under(&from) {
        return Err("a folder cannot go into itself".into());
    }
    let mut dest = to.join_checked(&name).map_err(|e| said(&e))?;
    let mut merge = false;
    let mut only_newer = false;
    let there = dest.meta().map_err(|e| said(&e))?;
    let here = source.parent() == Some(to.path()) || (there.is_some() && same_folder(&from, to));
    if here && moving {
        // It is where it is asked to be.
        return Ok(Moved::Skipped);
    }
    if let Some(there) = there {
        // A copy into its own folder is a second one by another name.
        match if here { Clash::KeepBoth } else { how.of(&name) } {
            Clash::Skip => return Ok(Moved::Skipped),
            Clash::KeepBoth => {
                let free = ops::free_name_by(&name, |n| to.join(n).exists());
                dest = to.join(&free);
            }
            clash @ (Clash::Replace | Clash::Newer) => match (folder, there.kind == Kind::Folder) {
                (true, true) => {
                    merge = true;
                    only_newer = clash == Clash::Newer;
                }
                (false, false) => {
                    if clash == Clash::Newer && !ops::newer(meta.modified, there.modified) {
                        return Ok(Moved::Skipped);
                    }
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
    // On one server a move is a rename, as on one disk. A file that is
    // in the way is taken out of it first, which the user said to do.
    if moving && !merge && !picking && from.same_store(&dest) {
        if let (true, Spot::Far { backend, inner, .. }, Spot::Far { inner: over, .. }) =
            (dest.exists(), &from, &dest)
        {
            backend.replace(inner, over).map_err(|e| said(&e))?;
        } else {
            from.rename(&dest).map_err(|e| said(&e))?;
        }
        return Ok(Moved::Done(dest.path().to_owned()));
    }
    progress
        .bytes_total
        .fetch_add(bytes_under(&from, progress, only), Relaxed);
    let ask = Ask {
        only_newer,
        verify: how.verify,
        only,
    };
    let left = progress.left.load(Relaxed);
    let new = !dest.exists();
    let mut went = Went::default();
    if !copy_tree(&from, &meta, &dest, ask, progress, &mut went).map_err(|e| said(&e))? {
        return Ok(Moved::Stopped);
    }
    // A new folder that nothing went into was taken away again.
    if picking && new && !dest.exists() {
        return Ok(Moved::LeftOut);
    }
    if moving && progress.left.load(Relaxed) > left {
        // What was not copied must not be taken away with the rest.
        return Err(
            "the files that are newer were copied, but some there are not older, so all \
             of it stays here too. Delete here what you do not need any more"
                .into(),
        );
    }
    if moving && !take_away(&from, &went, only, progress)? {
        return Ok(Moved::Stopped);
    }
    if !went.odd.is_empty() {
        return Err(format!("the rest was copied: {}", not_text(&went.odd)));
    }
    Ok(Moved::Done(dest.path().to_owned()))
}

/// Copies a file, a link, or a folder with all that is in it, from one
/// place to another. A folder that is there already is filled; a file
/// that is there is replaced. False when it was asked to stop.
fn copy_tree(
    from: &Spot,
    meta: &Meta,
    dest: &Spot,
    ask: Ask,
    progress: &Progress,
    went: &mut Went,
) -> io::Result<bool> {
    if progress.stopped() {
        return Ok(false);
    }
    // A file or a link that the name filter does not take stays.
    if let Some(only) = ask.only
        && (meta.kind != Kind::Folder || meta.link)
        && !only.matches(&from.name())
    {
        return Ok(true);
    }
    // A file or a link only takes the place of one that is older, when
    // that was asked for.
    if ask.only_newer
        && meta.kind != Kind::Folder
        && let Some(there) = dest.meta()?
        && !ops::newer(meta.modified, there.modified)
    {
        let len = if meta.kind == Kind::File {
            meta.size
        } else {
            0
        };
        progress.bytes.fetch_add(len, Relaxed);
        if ask.verify {
            progress.checked.fetch_add(len, Relaxed);
        }
        progress.left.fetch_add(1, Relaxed);
        return Ok(true);
    }
    if meta.link {
        // A link stays a link to the same place.
        let target = from.read_link()?;
        if dest.exists() {
            dest.remove_file()?;
        }
        dest.link(&target)?;
        went.noted.note(from.path(), stamp(meta));
    } else if meta.kind == Kind::Folder {
        let made = match dest.make_folder() {
            Ok(()) => true,
            Err(e) => match dest.meta() {
                Ok(Some(there)) if there.kind == Kind::Folder => false,
                _ => return Err(e),
            },
        };
        let (names, odd) = from.names_and_odd()?;
        went.odd.extend(odd);
        for name in names {
            let child = from.join(&name);
            progress.set_now(child.path());
            let Some(meta) = child.meta()? else {
                continue;
            };
            let to = dest.join_checked(&name)?;
            if !copy_tree(&child, &meta, &to, ask, progress, went)? {
                return Ok(false);
            }
        }
        went.noted.note(from.path(), stamp(meta));
        // With a name filter, a folder is only made where a file went.
        if ask.only.is_some() && made && dest.names()?.is_empty() {
            return dest.remove(progress);
        }
        // Last, so that a folder that may not be written to can be
        // filled, and is as old as the one it was copied from.
        dest.keep(meta);
    } else if meta.kind == Kind::File {
        let whole = copy_file(from, meta, dest, ask.verify, progress)?;
        if whole {
            went.noted.note(from.path(), stamp(meta));
        }
        return Ok(whole);
    } else {
        return Err(io::Error::other(
            "it is not a file, a folder or a link, so it cannot be copied",
        ));
    }
    Ok(true)
}

/// How one file or folder of a job is copied.
#[derive(Debug, Clone, Copy)]
struct Ask<'a> {
    /// Whether a file only takes the place of one that is older.
    only_newer: bool,
    /// Whether each copy is read again and held against its file.
    verify: bool,
    /// The name filter: only the files and links it takes are copied.
    only: Option<&'a Pattern>,
}

/// How much of a file is copied before the job says how far it is and
/// looks whether it was asked to stop. A server takes less than this in
/// one go, so a larger piece would not be faster.
const PIECE: usize = 256 << 10;

/// A hidden name beside `dest` that is free, for a copy that is not
/// whole yet: `.notes.txt.ffss-part`.
fn part_of(dest: &Spot) -> Spot {
    if let Spot::Disk(path) = dest {
        return Spot::Disk(ops::part_name(path));
    }
    let base = format!(".{}.ffss-part", ops::cut_for_part(&dest.name()));
    let mut part = dest.beside(&base);
    let mut n = 2;
    while part.exists() {
        part = dest.beside(&format!("{base}-{n}"));
        n += 1;
    }
    part
}

/// Copies one file a piece at a time, so that it can say how far it is
/// and be stopped. The copy is written under a hidden name beside, and
/// only when it is whole does it take the place of a file that is
/// there: a copy that fails or is stopped leaves that file as it was.
/// With `verify`, the copy is read again from where it went, and held
/// against the file, before it gets its name.
fn copy_file(
    from: &Spot,
    meta: &Meta,
    dest: &Spot,
    verify: bool,
    progress: &Progress,
) -> io::Result<bool> {
    let there = dest.exists();
    let mut read = from.open_for(progress)?;
    let part = part_of(dest);
    let give_up = |e: Option<io::Error>| {
        let _ = part.remove_file();
        e.map_or(Ok(false), Err)
    };
    // Written and closed, or not: what is left of one that failed is
    // taken away by `give_up`.
    let written = (|| -> io::Result<bool> {
        let mut piece = vec![0u8; PIECE];
        match &part {
            Spot::Disk(path) => {
                let mut write = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)?;
                if !pieces(&mut read, &mut write, &mut piece, progress)? {
                    return Ok(false);
                }
                write.sync_all()?;
            }
            Spot::Far { backend, inner, .. } => {
                let mut write = backend.create(inner)?;
                if !pieces(&mut read, &mut write, &mut piece, progress)? {
                    return Ok(false);
                }
                write.done(progress)?;
            }
        }
        Ok(true)
    })();
    match written {
        Ok(true) => {}
        Ok(false) => return give_up(None),
        // What was cut off by the user is no failure.
        Err(_) if progress.stopped() => return give_up(None),
        Err(e) => return give_up(Some(e)),
    }
    if verify {
        match same(from, &part, progress) {
            Ok(Some(true)) => {}
            Ok(Some(false)) => {
                return give_up(Some(io::Error::other(format!(
                    "the copy of {} was read again and is not the same as the file, so it \
                     was taken away. Copy it once more. If that happens again, the disk or \
                     the connection may be failing, or the file is being changed while it \
                     is copied",
                    from.name()
                ))));
            }
            Ok(None) => return give_up(None),
            Err(_) if progress.stopped() => return give_up(None),
            Err(e) => return give_up(Some(e)),
        }
    }
    // The copy is as old as the file, and may be used as it may.
    part.keep(meta);
    let placed = match (&part, dest) {
        // Nothing was there when the copy began, so nobody said that what
        // came there since can be replaced.
        _ if !there => part.rename(dest),
        (Spot::Disk(part), Spot::Disk(dest)) => std::fs::rename(part, dest),
        (
            Spot::Far { backend, inner, .. },
            Spot::Far {
                inner: dest_inner, ..
            },
        ) => backend.replace(inner, dest_inner),
        _ => Err(io::Error::other("it is on another machine")),
    };
    match placed {
        Ok(()) => Ok(true),
        Err(e) => give_up(Some(e)),
    }
}

/// How many pieces of a file a server may send ahead of what is written.
const AHEAD: usize = 4;

/// A file of a server, read on a thread of its own: a server that stopped
/// sending holds up that thread, which ends when the server is given up,
/// and not the job, which looks meanwhile whether it was asked to stop.
struct Ahead<'a> {
    pieces: mpsc::Receiver<io::Result<Vec<u8>>>,
    /// What came and is not read yet.
    now: io::Cursor<Vec<u8>>,
    /// The file ended.
    over: bool,
    progress: &'a Progress,
}

impl Ahead<'_> {
    fn new(mut read: Box<dyn Read + Send>, progress: &Progress) -> Ahead<'_> {
        let (send, pieces) = mpsc::sync_channel(AHEAD);
        std::thread::spawn(move || {
            loop {
                let mut piece = vec![0u8; PIECE];
                let went = match read.read(&mut piece) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Ok(n) => {
                        piece.truncate(n);
                        Ok(piece)
                    }
                    Err(e) => Err(e),
                };
                // The end is an empty piece.
                let over = went.as_ref().map_or(true, Vec::is_empty);
                if send.send(went).is_err() || over {
                    return;
                }
            }
        });
        Ahead {
            pieces,
            now: io::Cursor::default(),
            over: false,
            progress,
        }
    }
}

impl Read for Ahead<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.over {
            return Ok(0);
        }
        while self.now.position() == self.now.get_ref().len() as u64 {
            match self.pieces.recv_timeout(Duration::from_millis(200)) {
                Ok(piece) => {
                    let piece = piece?;
                    if piece.is_empty() {
                        self.over = true;
                        return Ok(0);
                    }
                    self.now = io::Cursor::new(piece);
                }
                // It ended without the end of the file.
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) if self.progress.stopped() => {
                    return Err(io::Error::other("it was stopped"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        self.now.read(into)
    }
}

/// Reads the file at `from` and its copy at `part` again, and says
/// whether they are the same, byte for byte. None when it was asked to
/// stop.
fn same(from: &Spot, part: &Spot, progress: &Progress) -> io::Result<Option<bool>> {
    let (mut file, mut copy) = (from.open_for(progress)?, part.open_for(progress)?);
    let (mut a, mut b) = (vec![0u8; PIECE], vec![0u8; PIECE]);
    loop {
        if progress.stopped() {
            return Ok(None);
        }
        let (n, m) = (fill(&mut file, &mut a)?, fill(&mut copy, &mut b)?);
        if n != m || a[..n] != b[..m] {
            return Ok(Some(false));
        }
        if n == 0 {
            return Ok(Some(true));
        }
        progress.checked.fetch_add(n as u64, Relaxed);
    }
}

/// Reads until `buffer` is full or the file ends: how many bytes it got.
fn fill(read: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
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

/// Reads `read` to its end into `write`, a piece at a time. False when
/// it was asked to stop.
fn pieces(
    read: &mut dyn Read,
    write: &mut dyn Write,
    piece: &mut [u8],
    progress: &Progress,
) -> io::Result<bool> {
    loop {
        if progress.stopped() {
            return Ok(false);
        }
        let n = match read.read(piece) {
            Ok(0) => return Ok(true),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        write.write_all(&piece[..n])?;
        progress.bytes.fetch_add(n as u64, Relaxed);
    }
}

/// When something was last changed, for a test to look at.
#[cfg(test)]
pub(super) fn modified(path: &Path) -> Option<std::time::SystemTime> {
    Spot::of(path).ok()?.meta().ok()??.modified
}
