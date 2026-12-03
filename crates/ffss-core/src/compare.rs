//! Two folders held against each other, as the file managers with two
//! panes do before they make them the same: which files are on one side
//! only, which are newer on one side, and which differ otherwise. And
//! the copies that make the two the same, as jobs of [`crate::ops`].
//!
//! A file is newer when it was changed more than two seconds later than
//! the other (some disks keep the time no finer: see `ops::newer`). Two
//! files of the same age and size are the same, unless the bytes are
//! asked to be held against each other too ([`Options::content`]).
//!
//! A folder that is on one side only is one row: copying it copies all
//! that is in it. A link is compared as what it is, never gone through,
//! so that a link to a folder above cannot lead round and round.
//!
//! Only folders on this machine's disks are compared: one in an archive
//! or on a server says so.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::SystemTime;

use crate::ops::{self, Clash, How, Job};

/// What is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// The folders inside, all the way down. Else only what is in the
    /// two folders themselves.
    pub subfolders: bool,
    /// Files of the same age and size are read and held against each
    /// other, byte for byte.
    pub content: bool,
    /// Names that start with a dot are compared too.
    pub hidden: bool,
}

/// What one side has under a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub folder: bool,
    /// The size of a file.
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

/// How the two sides of a name differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Differs {
    OnlyLeft,
    OnlyRight,
    LeftNewer,
    RightNewer,
    /// As old as each other, and of another size or other bytes.
    Unlike,
    /// A folder on one side and a file on the other.
    Kinds,
    Same,
}

/// Which way the copy of one name goes, when the two are made the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Way {
    ToRight,
    ToLeft,
    Skip,
}

impl Differs {
    /// The way that is offered first: what is missing or older on one
    /// side gets the other side's. What differs otherwise is left for
    /// the user to choose.
    pub fn way(self) -> Way {
        match self {
            Differs::OnlyLeft | Differs::LeftNewer => Way::ToRight,
            Differs::OnlyRight | Differs::RightNewer => Way::ToLeft,
            Differs::Unlike | Differs::Kinds | Differs::Same => Way::Skip,
        }
    }
}

/// A name, and what each side has under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The path under each of the two folders.
    pub path: PathBuf,
    pub left: Option<Side>,
    pub right: Option<Side>,
    pub differs: Differs,
}

/// How far a comparison is, and a way to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    pub stop: AtomicBool,
    /// How many names were looked at.
    pub seen: AtomicU64,
}

/// Why two folders cannot be compared, or `None` when they can: both
/// have to be folders on a disk of this machine, and neither inside the
/// other.
pub fn refused(left: &Path, right: &Path) -> Option<String> {
    for dir in [left, right] {
        if crate::remote::is_inside(dir) {
            return Some(format!(
                "{} is on a server: only folders on this machine are compared",
                dir.display()
            ));
        }
        if !dir.is_dir() {
            return Some(format!(
                "{} is not a folder on a disk here: folders in an archive are not compared",
                dir.display()
            ));
        }
    }
    if left == right {
        return Some("Both sides are the same folder".into());
    }
    if left.starts_with(right) || right.starts_with(left) {
        return Some("One folder is inside the other: compare two folders side by side".into());
    }
    None
}

/// Holds the folder `left` against `right`, and returns every name of
/// either in the order of their paths, the same ones too.
pub fn compare(
    left: &Path,
    right: &Path,
    options: Options,
    progress: &Progress,
) -> Result<Vec<Row>, String> {
    if let Some(why) = refused(left, right) {
        return Err(why);
    }
    let mut rows = Vec::new();
    walk(left, right, Path::new(""), options, progress, &mut rows)?;
    Ok(rows)
}

fn could_not_read(dir: &Path, e: &std::io::Error) -> String {
    format!("Could not read {}: {e}", dir.display())
}

/// What a folder holds, by name, each as its side.
fn sides(dir: &Path, hidden: bool) -> Result<Vec<(std::ffi::OsString, Side)>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| could_not_read(dir, &e))? {
        let entry = entry.map_err(|e| could_not_read(dir, &e))?;
        let name = entry.file_name();
        if !hidden && name.to_string_lossy().starts_with('.') {
            continue;
        }
        // A link is what it is, not what it leads to: never gone into.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let folder = meta.is_dir();
        found.push((
            name,
            Side {
                folder,
                size: (!folder).then_some(meta.len()),
                modified: meta.modified().ok(),
            },
        ));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

fn walk(
    left: &Path,
    right: &Path,
    under: &Path,
    options: Options,
    progress: &Progress,
    rows: &mut Vec<Row>,
) -> Result<(), String> {
    if progress.stop.load(Relaxed) {
        return Err("Stopped".into());
    }
    let here = sides(&left.join(under), options.hidden)?;
    let there = sides(&right.join(under), options.hidden)?;
    let mut names: Vec<&std::ffi::OsString> =
        (here.iter().chain(&there)).map(|(name, _)| name).collect();
    names.sort();
    names.dedup();
    let find = |list: &[(std::ffi::OsString, Side)], name: &std::ffi::OsString| {
        (list.binary_search_by(|(n, _)| n.cmp(name)).ok()).map(|at| list[at].1)
    };
    for name in names {
        progress.seen.fetch_add(1, Relaxed);
        let path = under.join(name);
        let (l, r) = (find(&here, name), find(&there, name));
        let differs = match (l, r) {
            (Some(_), None) => Differs::OnlyLeft,
            (None, Some(_)) => Differs::OnlyRight,
            (Some(l), Some(r)) if l.folder != r.folder => Differs::Kinds,
            (Some(l), Some(_)) if l.folder => {
                if options.subfolders {
                    walk(left, right, &path, options, progress, rows)?;
                }
                continue;
            }
            (Some(l), Some(r)) => files(&left.join(&path), &right.join(&path), l, r, options)?,
            (None, None) => continue,
        };
        rows.push(Row {
            path,
            left: l,
            right: r,
            differs,
        });
    }
    Ok(())
}

/// How two files of the same name differ.
fn files(a: &Path, b: &Path, l: Side, r: Side, options: Options) -> Result<Differs, String> {
    if ops::newer(l.modified, r.modified) {
        return Ok(Differs::LeftNewer);
    }
    if ops::newer(r.modified, l.modified) {
        return Ok(Differs::RightNewer);
    }
    if l.size != r.size {
        return Ok(Differs::Unlike);
    }
    if options.content
        && !same_bytes(a, b).map_err(|e| format!("Could not read {}: {e}", a.display()))?
    {
        return Ok(Differs::Unlike);
    }
    Ok(Differs::Same)
}

/// Whether two files hold the same bytes.
pub fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let n = read_full(&mut a, &mut x)?;
        let m = read_full(&mut b, &mut y)?;
        if n != m || x[..n] != y[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

/// Reads until `buf` is full or the file ends, so that two files are
/// held against each other in pieces of the same size.
fn read_full(file: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut at = 0;
    while at < buf.len() {
        match file.read(&mut buf[at..])? {
            0 => break,
            n => at += n,
        }
    }
    Ok(at)
}

/// The copies that make the two folders the same for these rows, each
/// going the way beside it: one job for each folder something goes into.
/// A file that is there is replaced, and so can be undone as any copy.
pub fn jobs(left: &Path, right: &Path, chosen: &[(&Row, Way)], verify: bool) -> Vec<Job> {
    let mut into: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for (row, way) in chosen {
        let (from, to) = match way {
            Way::ToRight if row.left.is_some() => (left, right),
            Way::ToLeft if row.right.is_some() => (right, left),
            _ => continue,
        };
        let dir = match row.path.parent() {
            Some(parent) => to.join(parent),
            None => to.to_owned(),
        };
        let path = from.join(&row.path);
        match into.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, paths)) => paths.push(path),
            None => into.push((dir, vec![path])),
        }
    }
    let how = How {
        clash: Clash::Replace,
        verify,
        ..How::default()
    };
    (into.into_iter())
        .map(|(to, from)| Job::Copy {
            from,
            to,
            how: how.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn file(path: &Path, text: &str, age: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + age);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    fn found(rows: &[Row]) -> Vec<(String, Differs)> {
        (rows.iter())
            .map(|r| (r.path.to_string_lossy().replace('\\', "/"), r.differs))
            .collect()
    }

    #[test]
    fn says_how_each_name_differs() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        file(&a.join("only-left.txt"), "x", 0);
        file(&b.join("only-right.txt"), "x", 0);
        file(&a.join("newer.txt"), "new", 100);
        file(&b.join("newer.txt"), "old", 0);
        file(&a.join("older.txt"), "old", 0);
        file(&b.join("older.txt"), "new", 100);
        file(&a.join("same.txt"), "same", 0);
        file(&b.join("same.txt"), "same", 1);
        file(&a.join("size.txt"), "long", 0);
        file(&b.join("size.txt"), "x", 0);
        file(&a.join("bytes.txt"), "abcd", 0);
        file(&b.join("bytes.txt"), "abce", 0);
        file(&a.join("sub/deep.txt"), "x", 0);
        file(&b.join("kind/inside.txt"), "x", 0);
        file(&a.join("kind"), "x", 0);
        file(&a.join(".hidden"), "x", 0);
        std::fs::create_dir_all(b.join("sub")).unwrap();

        let progress = Progress::default();
        let usual = Options::default();
        let rows = compare(&a, &b, usual, &progress).unwrap();
        assert_eq!(
            found(&rows),
            [
                ("bytes.txt".into(), Differs::Same),
                ("kind".into(), Differs::Kinds),
                ("newer.txt".into(), Differs::LeftNewer),
                ("older.txt".into(), Differs::RightNewer),
                ("only-left.txt".into(), Differs::OnlyLeft),
                ("only-right.txt".into(), Differs::OnlyRight),
                ("same.txt".into(), Differs::Same),
                ("size.txt".into(), Differs::Unlike),
            ]
        );
        let deep = Options {
            subfolders: true,
            content: true,
            hidden: true,
        };
        let rows = compare(&a, &b, deep, &progress).unwrap();
        let rows = found(&rows);
        assert!(rows.contains(&("bytes.txt".into(), Differs::Unlike)));
        assert!(rows.contains(&("sub/deep.txt".into(), Differs::OnlyLeft)));
        assert!(rows.contains(&(".hidden".into(), Differs::OnlyLeft)));
    }

    #[test]
    fn a_folder_on_one_side_is_one_row_and_is_copied_whole() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        file(&a.join("photos/1.jpg"), "1", 0);
        file(&a.join("photos/2.jpg"), "2", 0);
        file(&a.join("docs/new.txt"), "new", 100);
        file(&b.join("docs/new.txt"), "old", 0);
        file(&b.join("docs/mine.txt"), "x", 0);
        let options = Options {
            subfolders: true,
            ..Options::default()
        };
        let rows = compare(&a, &b, options, &Progress::default()).unwrap();
        assert_eq!(
            found(&rows),
            [
                ("docs/mine.txt".into(), Differs::OnlyRight),
                ("docs/new.txt".into(), Differs::LeftNewer),
                ("photos".into(), Differs::OnlyLeft),
            ]
        );
        let chosen: Vec<_> = rows.iter().map(|r| (r, r.differs.way())).collect();
        let jobs = jobs(&a, &b, &chosen, false);
        assert_eq!(jobs.len(), 3);
        assert!(jobs.iter().all(|job| matches!(
            job,
            Job::Copy { how, .. } if how.clash == Clash::Replace
        )));
        let to: Vec<_> = (jobs.iter())
            .map(|job| match job {
                Job::Copy { from, to, .. } => (from.clone(), to.clone()),
                _ => unreachable!(),
            })
            .collect();
        assert!(to.contains(&(vec![b.join("docs/mine.txt")], a.join("docs"))));
        assert!(to.contains(&(vec![a.join("docs/new.txt")], b.join("docs"))));
        assert!(to.contains(&(vec![a.join("photos")], b.clone())));
    }

    #[test]
    fn refuses_a_folder_inside_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        assert!(refused(dir.path(), &inner).is_some());
        assert!(refused(dir.path(), dir.path()).is_some());
        assert!(refused(dir.path(), &dir.path().join("none")).is_some());
        let other = tempfile::tempdir().unwrap();
        assert_eq!(refused(dir.path(), other.path()), None);
    }

    #[test]
    fn stops_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        file(&a.join("x"), "x", 0);
        std::fs::create_dir(&b).unwrap();
        let progress = Progress::default();
        progress.stop.store(true, Relaxed);
        assert!(compare(&a, &b, Options::default(), &progress).is_err());
    }
}
