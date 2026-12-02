//! What takes the room under a folder: the folder as a tree of its
//! largest parts, read from the table without a look at the disk. It is
//! what a picture of the room is drawn from.
//!
//! A tree of every file would be as large as the table. So a part
//! counts only when it is at least a share of the whole folder
//! (`least`): what is smaller is added up, folder by folder, as one
//! part of small things. And the tree goes only so many folders down
//! (`deep`). A picture has no room for more than that either.

use std::ffi::OsString;
use std::path::Path;

use super::{FOLDER, GONE, Index, Table, os_name};

/// A folder or a file, how many bytes it takes, and its largest parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    /// Its name as the disk has it. Empty for the small things.
    pub name: OsString,
    /// The bytes of a file; of a folder, of all that is under it.
    pub size: u64,
    pub what: What,
    /// What is in a folder, the largest first, and last the small things
    /// when there are any. Empty for a folder further down than was
    /// asked for.
    pub inside: Vec<Used>,
}

/// What a part of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// A folder, and how many entries it has.
    Folder(u32),
    File,
    /// The entries of a folder that are each too small to be a part of
    /// their own, and how many they are.
    Small(u32),
}

impl Used {
    pub fn is_folder(&self) -> bool {
        matches!(self.what, What::Folder(_))
    }
}

impl Index {
    /// The folder `dir` as a tree of its parts, `deep` folders down. A
    /// part is at least the share `least` of the folder (0.01 is a
    /// hundredth). None when `dir` is not a folder of the table.
    pub fn used(&self, dir: &Path, deep: usize, least: f64) -> Option<Used> {
        let table = self.table();
        let row = table.find(&self.root, &crate::host::system_of(dir))?;
        if table.flags[row as usize] & (FOLDER | GONE) != FOLDER {
            return None;
        }
        let whole = table.size[row as usize];
        let floor = (whole as f64 * least.clamp(0.0, 1.0)).ceil() as u64;
        let mut used = table.used(row, deep, floor.max(1));
        // The root of the table has no name in it: it has the folder's.
        if row == 0 {
            used.name = (self.root.file_name()).map_or_else(OsString::new, OsString::from);
        }
        Some(used)
    }
}

impl Table {
    /// The folder of `row` with its parts of at least `floor` bytes.
    fn used(&self, row: u32, deep: usize, floor: u64) -> Used {
        let at = row as usize;
        let mut used = Used {
            name: os_name(self.name_bytes(row)),
            size: self.size[at],
            what: What::Folder(self.count[at]),
            inside: Vec::new(),
        };
        if deep == 0 {
            return used;
        }
        let mut large = Vec::new();
        let (mut small, mut small_bytes) = (0u32, 0u64);
        for entry in self.entries(row) {
            let size = self.size[entry as usize];
            match self.flags[entry as usize] & GONE != 0 {
                true => {}
                false if size >= floor => large.push(entry),
                false => {
                    small += 1;
                    small_bytes = small_bytes.saturating_add(size);
                }
            }
        }
        // The largest first, and those of one size by their names, so
        // that a picture stays the same from one look to the next.
        large.sort_by(|a, b| {
            (self.size[*b as usize].cmp(&self.size[*a as usize]))
                .then_with(|| self.name_bytes(*a).cmp(self.name_bytes(*b)))
        });
        // A file with several names counts once in the folder, so the
        // parts could add up to more than the whole: none takes more
        // than is left.
        let mut left = used.size;
        for entry in large {
            let size = self.size[entry as usize].min(left);
            if size == 0 {
                small += 1;
                continue;
            }
            left -= size;
            let part = match self.flags[entry as usize] == FOLDER {
                true => Used {
                    size,
                    ..self.used(entry, deep - 1, floor)
                },
                false => Used {
                    name: os_name(self.name_bytes(entry)),
                    size,
                    what: What::File,
                    inside: Vec::new(),
                },
            };
            used.inside.push(part);
        }
        let small_bytes = small_bytes.min(left);
        if small > 0 && small_bytes > 0 {
            used.inside.push(Used {
                name: OsString::new(),
                size: small_bytes,
                what: What::Small(small),
                inside: Vec::new(),
            });
        }
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Building;
    use std::fs;

    /// `films` with 600 bytes in two files, `docs` with 300 in `tax` and
    /// 10 beside it, and four files of 1 to 80 bytes.
    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/tax")).unwrap();
        fs::create_dir(at.join("films")).unwrap();
        fs::write(at.join("films/long.mkv"), vec![0; 400]).unwrap();
        fs::write(at.join("films/short.mkv"), vec![0; 200]).unwrap();
        fs::write(at.join("docs/tax/2026.pdf"), vec![0; 300]).unwrap();
        fs::write(at.join("docs/letter.txt"), vec![0; 10]).unwrap();
        fs::write(at.join("song.flac"), vec![0; 80]).unwrap();
        for (name, bytes) in [("a.txt", 1), ("b.txt", 2), ("c.txt", 7)] {
            fs::write(at.join(name), vec![0; bytes]).unwrap();
        }
        dir
    }

    fn built(root: &Path) -> Index {
        Index::build(root, &Building::default()).unwrap()
    }

    fn names(parts: &[Used]) -> Vec<(String, u64)> {
        (parts.iter())
            .map(|part| (part.name.to_string_lossy().into_owned(), part.size))
            .collect()
    }

    #[test]
    fn a_folder_is_made_of_its_largest_parts_and_the_small_things() {
        let dir = sample();
        let index = built(dir.path());
        // A part is at least a twentieth of the 1000 bytes: 50.
        let used = index.used(dir.path(), 8, 0.05).unwrap();
        assert_eq!(used.size, 1000);
        assert_eq!(used.what, What::Folder(6));
        assert_eq!(used.name, dir.path().file_name().unwrap());
        let tops = [("films", 600), ("docs", 310), ("song.flac", 80), ("", 10)];
        assert_eq!(names(&used.inside), tops.map(|(n, s)| (n.to_owned(), s)));
        assert_eq!(used.inside[3].what, What::Small(3));
        assert_eq!(used.inside[2].what, What::File);
        let films = &used.inside[0];
        assert!(films.is_folder());
        let inside = [("long.mkv", 400), ("short.mkv", 200)];
        assert_eq!(names(&films.inside), inside.map(|(n, s)| (n.to_owned(), s)));
        // The letter is too small to be a part of `docs`.
        let docs = &used.inside[1];
        let inside = [("tax", 300), ("", 10)];
        assert_eq!(names(&docs.inside), inside.map(|(n, s)| (n.to_owned(), s)));
        assert_eq!(
            names(&docs.inside[0].inside),
            [("2026.pdf".to_owned(), 300)]
        );
    }

    #[test]
    fn it_goes_no_further_down_than_asked_and_starts_at_any_folder() {
        let dir = sample();
        let index = built(dir.path());
        let used = index.used(dir.path(), 1, 0.0).unwrap();
        // Every entry is a part, and none says what is in it.
        assert_eq!(used.inside.len(), 6);
        assert!(used.inside.iter().all(|part| part.inside.is_empty()));
        assert_eq!(used.inside[1].what, What::Folder(2));
        let docs = index.used(&dir.path().join("docs"), 2, 0.0).unwrap();
        assert_eq!(docs.name, "docs");
        assert_eq!(docs.size, 310);
        assert_eq!(
            names(&docs.inside[0].inside),
            [("2026.pdf".to_owned(), 300)]
        );
        // A file is no folder, and neither is what is not there.
        assert_eq!(index.used(&dir.path().join("song.flac"), 2, 0.0), None);
        assert_eq!(index.used(&dir.path().join("nothing"), 2, 0.0), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_parts_of_a_folder_never_add_up_to_more_than_it() {
        let dir = sample();
        let at = dir.path();
        // The long film has a second name beside the first.
        fs::hard_link(at.join("films/long.mkv"), at.join("films/again.mkv")).unwrap();
        let index = built(at);
        let used = index.used(at, 8, 0.0).unwrap();
        assert_eq!(used.size, 1000);
        let films = &used.inside[0];
        assert_eq!(films.size, 600);
        let parts: u64 = films.inside.iter().map(|part| part.size).sum();
        assert_eq!(parts, 600);
    }
}
