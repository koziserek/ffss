//! What a move that has to copy has copied so far, so that only that is
//! taken away where it came from.
//!
//! A move to another disk, to a server or into an archive is a copy, and
//! then the taking away of what was copied. A folder can change in
//! between: a download arrives in it, a program saves a file. Taking the
//! whole folder away would lose what the copy never saw. So the copy
//! notes each file, link and folder as it was when it was read, and only
//! what is still as noted is taken away. All else stays, and is counted,
//! so that the job can say so.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// How something was when it was copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stamp {
    /// A folder changes with what is in it, which is noted itself.
    Folder,
    /// A file or a link: how long it was, and when it was last changed.
    File(u64, Option<SystemTime>),
}

impl Stamp {
    pub(crate) fn of(meta: &fs::Metadata) -> Stamp {
        match meta.is_dir() {
            true => Stamp::Folder,
            false => Stamp::File(meta.len(), meta.modified().ok()),
        }
    }
}

/// What was copied, by its path where it came from.
#[derive(Debug, Default)]
pub(crate) struct Noted(HashMap<PathBuf, Stamp>);

impl Noted {
    /// Everything at and under `path` as it is now, as far as it can be
    /// read. A link is noted as the link it is.
    pub(crate) fn of(path: &Path) -> Noted {
        let mut noted = Noted::default();
        if let Ok(meta) = fs::symlink_metadata(path) {
            noted.go_through(path, &meta);
        }
        noted
    }

    fn go_through(&mut self, path: &Path, meta: &fs::Metadata) {
        self.note(path, Stamp::of(meta));
        if !meta.is_dir() {
            return;
        }
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            if let Ok(meta) = entry.metadata() {
                self.go_through(&entry.path(), &meta);
            }
        }
    }

    pub(crate) fn note(&mut self, path: &Path, stamp: Stamp) {
        self.0.insert(path.to_owned(), stamp);
    }

    /// Whether what is at `path`, which is as `now` says, was copied as
    /// it is.
    pub(crate) fn holds(&self, path: &Path, now: Stamp) -> bool {
        self.0.get(path) == Some(&now)
    }

    /// Takes away what is noted at and under `path` of the disk, and
    /// each folder that is empty then. What `stays` names, with whether
    /// it is a folder, stays as it should. Says how many things stay
    /// beside those: they came or were changed after the copy.
    pub(crate) fn take_away(
        &self,
        path: &Path,
        stays: &dyn Fn(&Path, bool) -> bool,
    ) -> io::Result<u64> {
        let meta = fs::symlink_metadata(path)?;
        self.take(path, &meta, stays)
    }

    fn take(
        &self,
        path: &Path,
        meta: &fs::Metadata,
        stays: &dyn Fn(&Path, bool) -> bool,
    ) -> io::Result<u64> {
        let folder = meta.is_dir();
        if stays(path, folder) {
            return Ok(0);
        }
        if !self.holds(path, Stamp::of(meta)) {
            return Ok(1);
        }
        if !folder {
            return gone(remove_name(path, meta)).map(|()| 0);
        }
        let mut late = 0;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            match entry.metadata() {
                Ok(meta) => late += self.take(&entry.path(), &meta, stays)?,
                Err(e) => gone(Err(e))?,
            }
        }
        // Only a folder with nothing in it can be taken away like this,
        // also when something arrives in it at this moment.
        if fs::read_dir(path)?.next().is_none() {
            match gone(remove_empty(path)) {
                Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => late += 1,
                went => went?,
            }
        }
        Ok(late)
    }
}

/// What somebody else took away meanwhile is gone as well.
fn gone(went: io::Result<()>) -> io::Result<()> {
    match went {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        went => went,
    }
}

/// Takes away a file or a link.
fn remove_name(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    // Windows has links to folders, which go as folders do.
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt as _;
        if meta.file_type().is_symlink_dir() {
            return fs::remove_dir(path);
        }
    }
    let _ = meta;
    fs::remove_file(path)
}

/// Takes away a folder with nothing in it.
fn remove_empty(path: &Path) -> io::Result<()> {
    let went = fs::remove_dir(path);
    // Windows marks a folder with a picture of its own as read-only, and
    // then does not take it away.
    #[cfg(windows)]
    if let Err(e) = &went
        && e.kind() == io::ErrorKind::PermissionDenied
        && let Ok(meta) = fs::symlink_metadata(path)
        && meta.permissions().readonly()
    {
        let mut may = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        may.set_readonly(false);
        fs::set_permissions(path, may)?;
        return fs::remove_dir(path);
    }
    went
}

/// What is said of a move after which `late` things stay where they
/// were.
pub(crate) fn said(late: u64) -> String {
    let what = match late {
        1 => "1 thing that came or was changed here meanwhile stays".to_owned(),
        n => format!("{n} things that came or were changed here meanwhile stay"),
    };
    format!("it was copied, but {what} here. Move it again to take the rest along")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_or_changed_after_the_copy_stays() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("docs");
        fs::create_dir_all(at.join("old/deep")).unwrap();
        for name in ["a.txt", "b.txt", "old/c.txt", "old/deep/d.txt"] {
            fs::write(at.join(name), name).unwrap();
        }
        let noted = Noted::of(&at);
        fs::write(at.join("b.txt"), "longer than it was").unwrap();
        fs::write(at.join("late.txt"), "late").unwrap();
        fs::create_dir(at.join("late")).unwrap();
        assert_eq!(noted.take_away(&at, &|_, _| false).unwrap(), 3);
        assert!(!at.join("a.txt").exists() && !at.join("old").exists());
        assert!(at.join("b.txt").exists() && at.join("late.txt").exists());
        assert!(at.join("late").is_dir());
        // What was not changed since goes, and the folder with it.
        let noted = Noted::of(&at);
        assert_eq!(noted.take_away(&at, &|_, _| false).unwrap(), 0);
        assert!(!at.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_goes_and_what_it_leads_to_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (at, other) = (dir.path().join("docs"), dir.path().join("other"));
        fs::create_dir(&at).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(other.join("x.txt"), "x").unwrap();
        std::os::unix::fs::symlink(&other, at.join("link")).unwrap();
        let noted = Noted::of(&at);
        assert_eq!(noted.take_away(&at, &|_, _| false).unwrap(), 0);
        assert!(!at.exists());
        assert!(other.join("x.txt").exists());
    }
}
