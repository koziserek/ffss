//! Files from many folders in one list, as a Files pane shows them: the
//! files of a folder and of every folder below it ([`tree`]), or files
//! that were found ([`of_paths`]).
//!
//! Such a list is a [`Listing`] of the folder that holds them all, in
//! which an entry's name is its path from there: `2026/rome/a.jpg`. So
//! [`Entry::path_in`] leads to the file, and whatever a Files pane does
//! to the files it lists (copy, rename, compare, checksums) does the
//! same to these. Folders are not listed: their files are.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::list::{self, Entry, Listing};

/// The most files a list holds: more is not a list anyone reads.
pub const MOST: usize = 100_000;

/// A list of files from many folders.
#[derive(Debug, Clone)]
pub struct Flat {
    pub listing: Listing,
    /// More files were there than [`MOST`], and are not listed.
    pub cut: bool,
    /// The folders that could not be read.
    pub unreadable: Vec<String>,
}

/// `entry`, found in the folder `within` under the folder listed, as
/// the list names it.
fn moved(mut entry: Entry, within: &Path) -> Entry {
    let path = within.join(&entry.file_name);
    entry.name = path.to_string_lossy().replace('\\', "/");
    entry.file_name = OsString::from(path);
    entry
}

/// Every file under `dir`, in the folders below it too. Hidden files,
/// and what is in hidden folders, only with `hidden`. A link to a folder
/// is not followed: it may lead back up. A folder on a server and in an
/// archive is read as any other. Stops early when `stop` is set.
pub fn tree(dir: &Path, hidden: bool, stop: &AtomicBool) -> Result<Flat, String> {
    let top = list::read(dir)?;
    let mut flat = Flat {
        listing: Listing {
            dir: dir.to_owned(),
            entries: Vec::new(),
            unreadable: top.unreadable,
            archive: top.archive.clone(),
            complete: true,
        },
        cut: false,
        unreadable: Vec::new(),
    };
    // Each folder to read, by its path under `dir`.
    let mut ahead = vec![(PathBuf::new(), top)];
    while let Some((within, listing)) = ahead.pop() {
        for entry in listing.entries {
            if stop.load(Relaxed) {
                return Ok(flat);
            }
            if entry.hidden && !hidden {
                continue;
            }
            if entry.is_folder() {
                if entry.link {
                    continue;
                }
                let inner = within.join(&entry.file_name);
                match list::read(&dir.join(&inner)) {
                    Ok(listing) => ahead.push((inner, listing)),
                    Err(why) => flat.unreadable.push(why),
                }
                continue;
            }
            if flat.listing.entries.len() == MOST {
                flat.cut = true;
                return Ok(flat);
            }
            flat.listing.entries.push(moved(entry, &within));
        }
    }
    Ok(flat)
}

/// The folder that holds every one of `paths`.
pub fn common_dir(paths: &[PathBuf]) -> PathBuf {
    let mut common: Option<PathBuf> = None;
    for path in paths {
        let dir = path.parent().unwrap_or(path);
        common = Some(match common {
            None => dir.to_owned(),
            Some(common) => {
                let mut shared = PathBuf::new();
                for (a, b) in common.components().zip(dir.components()) {
                    if a != b {
                        break;
                    }
                    shared.push(a);
                }
                shared
            }
        });
    }
    common.unwrap_or_default()
}

/// The files and folders of `paths`, as they are on the disk now, in
/// one list of the folder that holds them all. What is not there any
/// more is left out. Asks the disk for each: on a thread of its own.
pub fn of_paths(paths: &[PathBuf]) -> Flat {
    let dir = common_dir(paths);
    let mut entries = Vec::new();
    let mut gone = 0;
    for path in paths.iter().take(MOST) {
        let Ok(inner) = path.strip_prefix(&dir) else {
            continue;
        };
        match list::entry_named(&dir, inner.as_os_str()) {
            Some(mut entry) => {
                entry.name = entry.name.replace('\\', "/");
                // What was found is listed, hidden or not.
                entry.hidden = false;
                entries.push(entry);
            }
            None => gone += 1,
        }
    }
    Flat {
        listing: Listing {
            dir,
            entries,
            unreadable: gone,
            archive: None,
            complete: true,
        },
        cut: paths.len() > MOST,
        unreadable: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(flat: &Flat) -> Vec<&str> {
        let mut names: Vec<_> = flat
            .listing
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_files_of_every_folder_below_are_one_list() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("2026/rome")).unwrap();
        fs::create_dir_all(at.join(".cache")).unwrap();
        fs::write(at.join("top.txt"), "1").unwrap();
        fs::write(at.join("2026/rome/a.jpg"), "22").unwrap();
        fs::write(at.join("2026/b.jpg"), "333").unwrap();
        fs::write(at.join(".cache/c"), "").unwrap();
        fs::write(at.join("2026/.hidden"), "").unwrap();
        let stop = AtomicBool::new(false);
        let flat = tree(at, false, &stop).unwrap();
        assert_eq!(names(&flat), ["2026/b.jpg", "2026/rome/a.jpg", "top.txt"]);
        assert!(!flat.cut);
        // Each entry leads to its file, with what the disk says of it.
        let a = (flat.listing.entries.iter())
            .find(|e| e.name == "2026/rome/a.jpg")
            .unwrap();
        assert_eq!(a.path_in(&flat.listing.dir), at.join("2026/rome/a.jpg"));
        assert_eq!(a.size, Some(2));
        let with_hidden = tree(at, true, &stop).unwrap();
        assert_eq!(with_hidden.listing.entries.len(), 5);
        // Asked to stop, it lists no more.
        stop.store(true, Relaxed);
        assert!(tree(at, false, &stop).unwrap().listing.entries.is_empty());
        assert!(tree(&at.join("gone"), false, &stop).is_err());
    }

    #[test]
    fn files_that_were_found_are_listed_in_the_folder_that_holds_them() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/old")).unwrap();
        fs::create_dir_all(at.join("photos")).unwrap();
        fs::write(at.join("docs/old/a.pdf"), "").unwrap();
        fs::write(at.join("photos/b.jpg"), "").unwrap();
        let paths = [
            at.join("docs/old/a.pdf"),
            at.join("photos/b.jpg"),
            at.join("docs/old"),
            at.join("photos/gone.jpg"),
        ];
        let flat = of_paths(&paths);
        assert_eq!(flat.listing.dir, at);
        assert_eq!(names(&flat), ["docs/old", "docs/old/a.pdf", "photos/b.jpg"]);
        assert_eq!(flat.listing.unreadable, 1);
        let old = flat
            .listing
            .entries
            .iter()
            .find(|e| e.name == "docs/old")
            .unwrap();
        assert!(old.is_folder());
        assert_eq!(common_dir(&[at.join("x/y.txt")]), at.join("x"));
    }
}
