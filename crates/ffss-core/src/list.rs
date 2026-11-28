//! Reading a folder: what is in it, and the order it is listed in.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    /// Neither: a device, a socket, a pipe, or something that could not
    /// be asked.
    Other,
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name as it is shown. A name that is not valid UTF-8, which
    /// Linux allows, is shown with `�` where it cannot be read.
    pub name: String,
    /// The name as the file system has it, which leads to the file even
    /// when [`Entry::name`] had to change it to be shown.
    pub file_name: std::ffi::OsString,
    /// What it is. For a link, what the link leads to.
    pub kind: Kind,
    /// Whether it is a link to something else.
    pub link: bool,
    /// The size of a file in bytes. A folder has none: counting what is in
    /// it would mean reading everything below it.
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    /// How many names a file has: more than 1 when there are hard links
    /// to it in other places. 1 for a folder and anything else.
    pub names: u32,
    /// Whether file managers leave it out unless asked: a name that starts
    /// with a dot, or on Windows a file marked hidden.
    pub hidden: bool,
}

impl Entry {
    /// Where the entry is when it is in the folder `dir`.
    pub fn path_in(&self, dir: &Path) -> PathBuf {
        dir.join(&self.file_name)
    }

    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }

    /// What comes after the last dot of a file's name, in lower case.
    /// A folder has none, and neither has `.bashrc`.
    pub fn extension(&self) -> Option<String> {
        if self.is_folder() {
            return None;
        }
        let (stem, ext) = self.name.rsplit_once('.')?;
        (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_lowercase())
    }
}

/// A folder as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub dir: PathBuf,
    /// In no particular order: see [`sorted`].
    pub entries: Vec<Entry>,
    /// How many entries could not be read, and so are not listed.
    pub unreadable: usize,
    /// Set when the folder is in an archive: see [`crate::archive`].
    pub archive: Option<crate::archive::Within>,
}

/// Reads the folder `dir`. An entry that cannot be asked what it is, such
/// as a link that leads nowhere, is still listed, as [`Kind::Other`].
///
/// An archive reads as a folder, and so does a folder inside one.
pub fn read(dir: &Path) -> Result<Listing, String> {
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(e) => {
            return match crate::archive::list(dir)? {
                Some(listing) => Ok(listing),
                None => Err(could_not_read(dir, &e)),
            };
        }
    };
    let mut entries = Vec::new();
    let mut unreadable = 0;
    for entry in read {
        let Ok(entry) = entry else {
            unreadable += 1;
            continue;
        };
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy().into_owned();
        let link = entry.file_type().is_ok_and(|t| t.is_symlink());
        // Follows a link, so that a link to a folder opens as a folder.
        let meta = std::fs::metadata(entry.path()).ok();
        let kind = match &meta {
            Some(m) if m.is_dir() => Kind::Folder,
            Some(m) if m.is_file() => Kind::File,
            _ => Kind::Other,
        };
        let hidden = is_hidden(&name, meta.as_ref());
        entries.push(Entry {
            size: (meta.as_ref())
                .filter(|_| kind == Kind::File)
                .map(|m| m.len()),
            modified: meta.as_ref().and_then(|m| m.modified().ok()),
            names: (meta.as_ref()).map_or(1, |m| crate::hardlinks::count(&entry.path(), m)),
            name,
            file_name,
            kind,
            link,
            hidden,
        });
    }
    Ok(Listing {
        dir: dir.to_owned(),
        entries,
        unreadable,
        archive: None,
    })
}

/// Why a folder could not be read, in words that name it.
fn could_not_read(dir: &Path, e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    let dir = dir.display();
    match e.kind() {
        NotFound => format!("{dir} is not there any more. Go up, or choose another folder."),
        PermissionDenied => format!("You are not allowed to read {dir}."),
        NotADirectory => format!("{dir} is a file, not a folder."),
        _ => format!("Could not read {dir}: {e}"),
    }
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: Option<&std::fs::Metadata>) -> bool {
    name.starts_with('.')
}

#[cfg(windows)]
fn is_hidden(name: &str, meta: Option<&std::fs::Metadata>) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    name.starts_with('.') || meta.is_some_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
}

/// What a list of entries is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    #[default]
    Name,
    Size,
    Modified,
    /// By what comes after the last dot, and by name within that.
    Type,
}

/// The order of a list: what by, and which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Sort {
    #[serde(default)]
    pub by: SortBy,
    #[serde(default)]
    pub descending: bool,
}

/// The entries to list, in order: folders first, then the rest, each in
/// the order `sort` asks for. Hidden entries only when `hidden` is set,
/// and only names that contain `filter`, whatever the case.
pub fn sorted<'a>(entries: &'a [Entry], sort: Sort, hidden: bool, filter: &str) -> Vec<&'a Entry> {
    (order(entries, sort, hidden, filter).into_iter())
        .map(|i| &entries[i])
        .collect()
}

/// As [`sorted`], as the places of the entries in `entries`: for a list
/// that is kept while the entries stay the same.
pub fn order(entries: &[Entry], sort: Sort, hidden: bool, filter: &str) -> Vec<usize> {
    let filter = filter.trim().to_lowercase();
    let mut listed: Vec<usize> = (0..entries.len())
        .filter(|i| hidden || !entries[*i].hidden)
        .filter(|i| filter.is_empty() || entries[*i].name.to_lowercase().contains(&filter))
        .collect();
    listed.sort_by(|a, b| {
        let (a, b) = (&entries[*a], &entries[*b]);
        // Folders stay on top whichever way the rest is turned.
        b.is_folder().cmp(&a.is_folder()).then_with(|| {
            let order = match sort.by {
                SortBy::Name => Ordering::Equal,
                SortBy::Size => a.size.cmp(&b.size),
                SortBy::Modified => a.modified.cmp(&b.modified),
                SortBy::Type => a.extension().cmp(&b.extension()),
            }
            .then_with(|| by_name(&a.name, &b.name));
            match sort.descending {
                true => order.reverse(),
                false => order,
            }
        })
    });
    listed
}

/// Names as people order them: whatever the case, and a number in a name
/// by its value, so that `file2` comes before `file10`.
pub fn by_name(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let n = digits(&mut x);
                let m = digits(&mut y);
                // Without their leading zeros, the longer number is larger.
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let order = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(p), Some(q)) => {
                let order = p.to_lowercase().cmp(q.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut out = String::new();
    while let Some(c) = chars.peek().copied().filter(char::is_ascii_digit) {
        out.push(c);
        chars.next();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind, size: u64) -> Entry {
        Entry {
            name: name.into(),
            file_name: name.into(),
            kind,
            link: false,
            size: (kind == Kind::File).then_some(size),
            modified: None,
            names: 1,
            hidden: name.starts_with('.'),
        }
    }

    fn names(listed: &[&Entry]) -> Vec<String> {
        listed.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn a_folder_is_read_with_what_each_entry_is() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        std::fs::write(dir.path().join(".hidden"), "").unwrap();
        let listing = read(dir.path()).unwrap();
        assert_eq!(listing.unreadable, 0);
        let all = sorted(&listing.entries, Sort::default(), true, "");
        assert_eq!(names(&all), ["sub", ".hidden", "a.txt"]);
        assert_eq!(all[0].kind, Kind::Folder);
        assert_eq!(all[0].size, None);
        assert_eq!(all[2].size, Some(5));
        assert!(all[2].modified.is_some());
        // Hidden entries are left out unless asked for.
        let shown = sorted(&listing.entries, Sort::default(), false, "");
        assert_eq!(names(&shown), ["sub", "a.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_listed_as_what_it_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("sub"), dir.path().join("to-sub")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join("broken")).unwrap();
        let listing = read(dir.path()).unwrap();
        let find = |name: &str| listing.entries.iter().find(|e| e.name == name).unwrap();
        assert_eq!(
            (find("to-sub").kind, find("to-sub").link),
            (Kind::Folder, true)
        );
        assert_eq!(
            (find("broken").kind, find("broken").link),
            (Kind::Other, true)
        );
    }

    /// Linux lets a name be any bytes but `/`, so it need not be UTF-8.
    /// The path to an entry keeps those bytes, whatever the name shows.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_to_an_entry_keeps_the_bytes_of_its_name() {
        use std::os::unix::ffi::OsStrExt as _;
        let raw = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
        let entry = Entry {
            file_name: raw.to_owned(),
            ..entry("caf\u{fffd}.txt", Kind::File, 7)
        };
        let path = entry.path_in(Path::new("/home/anna"));
        assert_eq!(path.as_os_str().as_bytes(), b"/home/anna/caf\xe9.txt");
    }

    /// The same on the disk, where it takes such a name: a file system
    /// made to hold only UTF-8 names (ZFS with utf8only, ext4 with
    /// strict casefolding) refuses it with EILSEQ, and then no file can
    /// have one there.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_utf8_still_leads_to_its_file() {
        use std::os::unix::ffi::OsStrExt as _;
        let dir = tempfile::tempdir().unwrap();
        let raw = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
        const EILSEQ: i32 = 84;
        match std::fs::write(dir.path().join(raw), "latin-1") {
            Err(e) if e.raw_os_error() == Some(EILSEQ) => return,
            written => written.unwrap(),
        }
        let listing = read(dir.path()).unwrap();
        let [entry] = listing.entries.as_slice() else {
            panic!("one entry")
        };
        assert_eq!(entry.name, "caf\u{fffd}.txt");
        let path = entry.path_in(dir.path());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "latin-1");
        let to = dir.path().join("to");
        std::fs::create_dir(&to).unwrap();
        let job = crate::ops::Job::Copy {
            from: vec![path],
            to: to.clone(),
            clash: crate::ops::Clash::Skip,
        };
        let out = crate::ops::run(&job, &Default::default());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(std::fs::read_to_string(to.join(raw)).unwrap(), "latin-1");
    }

    #[test]
    fn a_folder_that_is_not_there_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let said = read(&gone).unwrap_err();
        assert!(said.contains("is not there any more"), "{said}");
        assert!(said.contains("gone"), "{said}");
    }

    #[test]
    fn folders_come_first_and_names_are_ordered_as_people_read_them() {
        let entries = [
            entry("file10.txt", Kind::File, 1),
            entry("File2.txt", Kind::File, 3),
            entry("zeta", Kind::Folder, 0),
            entry("alpha", Kind::Folder, 0),
            entry("file1.txt", Kind::File, 2),
        ];
        let up = sorted(&entries, Sort::default(), false, "");
        assert_eq!(
            names(&up),
            ["alpha", "zeta", "file1.txt", "File2.txt", "file10.txt"]
        );
        let down = Sort {
            by: SortBy::Name,
            descending: true,
        };
        assert_eq!(
            names(&sorted(&entries, down, false, "")),
            ["zeta", "alpha", "file10.txt", "File2.txt", "file1.txt"]
        );
        let by_size = Sort {
            by: SortBy::Size,
            descending: true,
        };
        assert_eq!(
            names(&sorted(&entries, by_size, false, ""))[2..],
            ["File2.txt", "file1.txt", "file10.txt"]
        );
    }

    #[test]
    fn a_filter_keeps_the_names_that_contain_it() {
        let entries = [
            entry("Report.PDF", Kind::File, 1),
            entry("notes.txt", Kind::File, 1),
            entry("reports", Kind::Folder, 0),
        ];
        let found = sorted(&entries, Sort::default(), false, " report ");
        assert_eq!(names(&found), ["reports", "Report.PDF"]);
    }

    #[test]
    fn entries_are_ordered_by_type_and_then_by_name() {
        let entries = [
            entry("b.txt", Kind::File, 1),
            entry("a.txt", Kind::File, 1),
            entry("c.md", Kind::File, 1),
            entry("Makefile", Kind::File, 1),
            entry(".bashrc", Kind::File, 1),
        ];
        let by_type = Sort {
            by: SortBy::Type,
            descending: false,
        };
        assert_eq!(
            names(&sorted(&entries, by_type, true, "")),
            [".bashrc", "Makefile", "c.md", "a.txt", "b.txt"]
        );
        assert_eq!(entries[0].extension().as_deref(), Some("txt"));
        assert_eq!(entries[4].extension(), None);
    }
}
