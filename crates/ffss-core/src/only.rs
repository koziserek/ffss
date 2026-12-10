//! What a copy with a name filter takes: only the files whose names
//! match a pattern such as `*.jpg` (see [`crate::pattern`]), wherever
//! they are in the folders that are copied.
//!
//! The filter is held against the names of files and of links, never
//! against those of folders: a folder is gone into, and it is made
//! there only when a file in it, or in a folder below it, is taken. So
//! a copy of a folder of pictures with `*.jpg` makes the folders that
//! hold a JPEG file and none other. A file that is not taken stays as
//! it is, also when the rest is moved.
//!
//! Which folders hold a file that is taken is found by going through
//! each folder once, before the copy, and kept as a set: asking it of a
//! folder again for each folder it is in would read a deep tree many
//! times.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::pattern::Pattern;

/// The filter of one job on the disk. See the module.
#[derive(Debug, Clone, Default)]
pub struct Only {
    pattern: Pattern,
    /// The folders that hold a file that is taken, at any depth.
    holding: HashSet<PathBuf>,
}

impl Only {
    /// The filter `text` says for a job of `from`. None when it says
    /// nothing, so that everything is taken. The folders of `from`
    /// that are on a disk of this machine are gone through.
    pub fn new(text: &str, from: &[PathBuf]) -> Option<Only> {
        let pattern = Pattern::new(text);
        if pattern.is_empty() {
            return None;
        }
        let mut only = Only {
            pattern,
            holding: HashSet::new(),
        };
        for path in from {
            if let Ok(meta) = fs::symlink_metadata(path)
                && meta.is_dir()
            {
                only.go_through(path);
            }
        }
        Some(only)
    }

    /// Notes `dir` and each folder in it that holds a file that is
    /// taken. Whether `dir` does.
    fn go_through(&mut self, dir: &Path) -> bool {
        let Ok(inside) = fs::read_dir(dir) else {
            return false;
        };
        let mut holds = false;
        for entry in inside.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            holds |= match kind.is_dir() {
                true => self.go_through(&entry.path()),
                false => self.pattern.matches(&entry.file_name().to_string_lossy()),
            };
        }
        if holds {
            self.holding.insert(dir.to_owned());
        }
        holds
    }

    /// Whether the file or the link `name` is taken.
    pub fn takes_name(&self, name: &str) -> bool {
        self.pattern.matches(name)
    }

    /// Whether the file or the link at `path` is taken.
    pub fn takes_file(&self, path: &Path) -> bool {
        (path.file_name()).is_some_and(|name| self.takes_name(&name.to_string_lossy()))
    }

    /// Whether the folder at `path` holds a file that is taken, so that
    /// it is made there. Only a folder that was gone through is known.
    pub fn takes_folder(&self, path: &Path) -> bool {
        self.holding.contains(path)
    }

    /// Whether `path` is taken: a folder by what it holds, anything
    /// else by its name. `folder` says that it is a folder, and not a
    /// link to one.
    pub fn takes(&self, path: &Path, folder: bool) -> bool {
        match folder {
            true => self.takes_folder(path),
            false => self.takes_file(path),
        }
    }

    /// Whether a file that is not taken is in the folder `dir` or below
    /// it, so that the folder stays where it is when the rest is moved.
    pub fn leaves(&self, dir: &Path) -> bool {
        let Ok(inside) = fs::read_dir(dir) else {
            return false;
        };
        inside.flatten().any(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => self.leaves(&entry.path()),
            Ok(_) => !self.takes_name(&entry.file_name().to_string_lossy()),
            Err(_) => true,
        })
    }
}

/// The items of `from` that a copy with the filter `text` takes: each
/// file whose name matches and each folder that holds one. What is on a
/// server or in an archive is kept: it is held against the filter as
/// it is copied.
pub fn picked(from: &[PathBuf], text: &str) -> Vec<PathBuf> {
    let Some(only) = Only::new(text, from) else {
        return from.to_vec();
    };
    (from.iter())
        .filter(|path| match fs::symlink_metadata(path) {
            Ok(meta) => only.takes(path, meta.is_dir()),
            Err(_) => true,
        })
        .cloned()
        .collect()
}

/// How many bytes the files of `from` that the filter `text` takes
/// hold, those in its folders too: what a copy of them needs on the
/// disk it goes to. Only what is on a disk of this machine is counted,
/// and a link counts as nothing.
pub fn bytes(from: &[PathBuf], text: &str) -> u64 {
    let pattern = Pattern::new(text);
    let taken = |name: &std::ffi::OsStr| pattern.matches(&name.to_string_lossy());
    fn under(dir: &Path, taken: &dyn Fn(&std::ffi::OsStr) -> bool) -> u64 {
        let Ok(inside) = fs::read_dir(dir) else {
            return 0;
        };
        let mut bytes = 0u64;
        for entry in inside.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                bytes = bytes.saturating_add(under(&entry.path(), taken));
            } else if kind.is_file()
                && taken(&entry.file_name())
                && let Ok(meta) = entry.metadata()
            {
                bytes = bytes.saturating_add(meta.len());
            }
        }
        bytes
    }
    let mut bytes = 0u64;
    for path in from {
        let Ok(meta) = fs::symlink_metadata(path) else {
            continue;
        };
        if meta.is_dir() {
            bytes = bytes.saturating_add(under(path, &taken));
        } else if meta.is_file() && path.file_name().is_some_and(taken) {
            bytes = bytes.saturating_add(meta.len());
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("trip/day 1")).unwrap();
        fs::create_dir_all(root.join("trip/notes")).unwrap();
        fs::write(root.join("trip/day 1/beach.JPG"), b"12345").unwrap();
        fs::write(root.join("trip/day 1/beach.raw"), b"1234567890").unwrap();
        fs::write(root.join("trip/notes/plan.txt"), b"go").unwrap();
        fs::write(root.join("cover.jpg"), b"123").unwrap();
        fs::write(root.join("list.txt"), b"1").unwrap();
        dir
    }

    #[test]
    fn a_folder_is_taken_when_a_file_below_it_matches() {
        let dir = tree();
        let root = dir.path();
        let only = Only::new("*.jpg", &[root.join("trip")]).unwrap();
        assert!(only.takes_folder(&root.join("trip")));
        assert!(only.takes_folder(&root.join("trip/day 1")));
        assert!(!only.takes_folder(&root.join("trip/notes")));
        assert!(only.takes_file(&root.join("trip/day 1/beach.JPG")));
        assert!(!only.takes_file(&root.join("trip/day 1/beach.raw")));
        // What stays when the rest is moved.
        assert!(only.leaves(&root.join("trip")));
        assert!(!Only::new("*", &[]).unwrap().leaves(&root.join("trip")));
        assert!(Only::new(" ; ", &[]).is_none());
    }

    #[test]
    fn only_what_matches_is_picked_and_counted() {
        let dir = tree();
        let root = dir.path();
        let from = [
            root.join("trip"),
            root.join("cover.jpg"),
            root.join("list.txt"),
        ];
        assert_eq!(picked(&from, "*.jpg"), from[..2].to_vec());
        assert_eq!(picked(&from, "*.txt"), [from[0].clone(), from[2].clone()]);
        assert_eq!(picked(&from, ""), from.to_vec());
        assert_eq!(bytes(&from, "*.jpg"), 8);
        assert_eq!(bytes(&from, ""), 21);
        assert_eq!(bytes(&from, "*.png"), 0);
    }
}
