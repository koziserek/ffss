//! Reading a folder: what is in it, and the order it is listed in.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::pattern::Pattern;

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
    /// Whether the entry was asked for its size, date and the rest yet:
    /// see [`read_in_steps`]. Until then it has its name, and whether it
    /// is a folder as far as the system said along with the name.
    pub complete: bool,
    /// Whether file managers leave it out unless asked: a name that starts
    /// with a dot, or on Windows a file marked hidden.
    pub hidden: bool,
    /// Whether it is a file marked as a program that may be run: see
    /// [`run::is_marked`](crate::run::is_marked). Known once the entry is
    /// complete.
    pub program: bool,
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
    /// Whether every entry's details are known: see [`read_in_steps`].
    pub complete: bool,
}

/// Reads the folder `dir`. An entry that cannot be asked what it is, such
/// as a link that leads nowhere, is still listed, as [`Kind::Other`].
///
/// An archive reads as a folder, and so does a folder inside one.
pub fn read(dir: &Path) -> Result<Listing, String> {
    read_in_steps(dir, |_| {})
}

/// How long the details of a folder's entries are asked for before what
/// is known so far is shown.
const STEP: std::time::Duration = std::time::Duration::from_millis(250);

/// How many entries of a folder are asked for their details at once, at
/// most. Each question is a wait for the disk, and on a network disk a
/// wait for the server: several at once shorten the whole by as much.
const ASKING: usize = 8;
/// How many entries one of them takes at a time.
const TAKEN: usize = 32;

/// As [`read`], in steps that can be shown as they come: `step` is given
/// the names first, which the system lists at once, and then the listing
/// with the details of more and more entries (size, date, what a link
/// leads to, how many names a file has), each time a little more of it
/// is known. Asking every entry for its details can take long, as on a
/// network disk or in a folder of many thousands, and the names are
/// worth showing in the meantime. What it returns is complete.
///
/// On Windows the system lists the size and the date along with the
/// names, so there they are in the first step too.
pub fn read_in_steps(dir: &Path, mut step: impl FnMut(&Listing)) -> Result<Listing, String> {
    // A folder on a server arrives whole, with all its details.
    if let Some(listing) = crate::remote::list(dir) {
        return listing;
    }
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
    // What the system gave for each, which can be asked for more without
    // finding the entry by its path again.
    let mut listed = Vec::new();
    let mut unreadable = 0;
    for entry in read {
        let Ok(entry) = entry else {
            unreadable += 1;
            continue;
        };
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy().into_owned();
        // What the system says along with the name, without asking the
        // entry itself: on most disks, whether it is a folder.
        let kind = entry.file_type().ok();
        let link = kind.is_some_and(|t| t.is_symlink());
        let kind = match kind {
            Some(t) if t.is_dir() => Kind::Folder,
            Some(t) if t.is_file() => Kind::File,
            _ => Kind::Other,
        };
        // On Windows that comes with the size, the date and the hidden
        // mark too; elsewhere it would mean asking the entry.
        let quick = match cfg!(windows) && !link {
            true => entry.metadata().ok(),
            false => None,
        };
        entries.push(Entry {
            hidden: is_hidden(&name, quick.as_ref()),
            name,
            file_name,
            kind,
            link,
            size: (quick.as_ref())
                .filter(|_| kind == Kind::File)
                .map(|m| m.len()),
            modified: quick.as_ref().and_then(|m| m.modified().ok()),
            names: 1,
            complete: false,
            program: false,
        });
        listed.push(entry);
    }
    let mut listing = Listing {
        dir: dir.to_owned(),
        entries,
        unreadable,
        archive: None,
        complete: false,
    };
    step(&listing);
    let asking = (listed.len() / TAKEN).clamp(1, ASKING);
    if asking < 2 {
        let mut since = std::time::Instant::now();
        for (i, entry) in listed.iter().enumerate() {
            details(entry, listing.entries[i].link).put_in(&mut listing.entries[i]);
            if since.elapsed() >= STEP {
                step(&listing);
                since = std::time::Instant::now();
            }
        }
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let links: Vec<bool> = listing.entries.iter().map(|e| e.link).collect();
        let (found, arriving) = std::sync::mpsc::channel::<Vec<(usize, Details)>>();
        std::thread::scope(|scope| {
            for _ in 0..asking {
                let (found, next, listed, links) = (found.clone(), &next, &listed, &links);
                scope.spawn(move || {
                    loop {
                        let from = next.fetch_add(TAKEN, std::sync::atomic::Ordering::Relaxed);
                        if from >= listed.len() {
                            return;
                        }
                        let to = (from + TAKEN).min(listed.len());
                        let some = (from..to)
                            .map(|i| (i, details(&listed[i], links[i])))
                            .collect();
                        if found.send(some).is_err() {
                            return;
                        }
                    }
                });
            }
            // What is left is the one each of them holds.
            drop(found);
            let mut since = std::time::Instant::now();
            for some in arriving {
                for (i, details) in some {
                    details.put_in(&mut listing.entries[i]);
                }
                if since.elapsed() >= STEP {
                    step(&listing);
                    since = std::time::Instant::now();
                }
            }
        });
    }
    listing.complete = true;
    Ok(listing)
}

/// What an entry says when it is asked itself.
struct Details {
    meta: Option<std::fs::Metadata>,
    names: u32,
}

impl Details {
    fn put_in(self, entry: &mut Entry) {
        let meta = self.meta;
        entry.kind = match &meta {
            Some(m) if m.is_dir() => Kind::Folder,
            Some(m) if m.is_file() => Kind::File,
            _ => Kind::Other,
        };
        entry.hidden = is_hidden(&entry.name, meta.as_ref());
        entry.size = (meta.as_ref())
            .filter(|_| entry.kind == Kind::File)
            .map(|m| m.len());
        entry.modified = meta.as_ref().and_then(|m| m.modified().ok());
        entry.names = self.names;
        entry.program = (meta.as_ref()).is_some_and(|m| crate::run::is_marked(&entry.name, m));
        entry.complete = true;
    }
}

/// Asks `entry` for its details. Anything but a link is asked of the
/// folder that is open, which spares the system the way down the whole
/// path; a link is asked what it leads to, so that a link to a folder
/// opens as a folder.
fn details(entry: &std::fs::DirEntry, link: bool) -> Details {
    let own = match link {
        true => None,
        false => entry.metadata().ok(),
    };
    let path = entry.path();
    let meta = match own {
        // A disk that does not say what an entry is along with its name
        // may still have a link here.
        Some(own) if !own.is_symlink() => Some(own),
        _ => std::fs::metadata(&path).ok(),
    };
    let names = (meta.as_ref()).map_or(1, |m| crate::hardlinks::count(&path, m));
    Details { meta, names }
}

/// The folder `listing` with the entries named `names` asked again: one
/// that is new is added, one that is gone is taken out, and the others
/// have the details they have now. For a folder in which the system said
/// which names changed: the rest of it is not asked at all, where
/// reading it again would ask every entry.
pub fn patch<'a>(
    listing: &Listing,
    names: impl IntoIterator<Item = &'a std::ffi::OsStr>,
) -> Listing {
    let mut patched = listing.clone();
    for name in names {
        let now = entry_named(&listing.dir, name);
        let at = (patched.entries.iter()).position(|e| e.file_name == name);
        match (at, now) {
            (Some(at), Some(now)) => patched.entries[at] = now,
            (Some(at), None) => drop(patched.entries.swap_remove(at)),
            (None, Some(now)) => patched.entries.push(now),
            (None, None) => {}
        }
    }
    patched
}

/// The entry `name` of the folder `dir` as it is now, if it is there.
pub(crate) fn entry_named(dir: &Path, name: &std::ffi::OsStr) -> Option<Entry> {
    let path = dir.join(name);
    let own = std::fs::symlink_metadata(&path).ok()?;
    let link = own.is_symlink();
    // Follows a link, so that a link to a folder opens as a folder.
    let meta = match link {
        true => std::fs::metadata(&path).ok(),
        false => Some(own),
    };
    let names = (meta.as_ref()).map_or(1, |m| crate::hardlinks::count(&path, m));
    let mut entry = Entry {
        name: name.to_string_lossy().into_owned(),
        file_name: name.to_owned(),
        kind: Kind::Other,
        link,
        size: None,
        modified: None,
        names: 1,
        complete: false,
        program: false,
        hidden: false,
    };
    Details { meta, names }.put_in(&mut entry);
    Some(entry)
}

/// Why a folder could not be read, in words that name it.
pub(crate) fn could_not_read(dir: &Path, e: &std::io::Error) -> String {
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
    /// Folders are among the files, each where the order puts it, and
    /// not all before them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mixed: bool,
}

/// The entries to list, in order: folders first and then the rest
/// (unless `sort` has them mixed), each in the order `sort` asks for. Hidden entries only when `hidden` is set,
/// and only names that match `filter`: that contain it, whatever the
/// case, or have its shape when it holds `*` or `?` (see [`Pattern`]).
pub fn sorted<'a>(entries: &'a [Entry], sort: Sort, hidden: bool, filter: &str) -> Vec<&'a Entry> {
    (order(entries, sort, hidden, filter).into_iter())
        .map(|i| &entries[i])
        .collect()
}

/// As [`sorted`], as the places of the entries in `entries`: for a list
/// that is kept while the entries stay the same.
///
/// What a name is ordered by is worked out once for each entry
/// ([`name_key`]) and not anew each time two of them are compared, which
/// is what makes a folder of a hundred thousand quick to order.
pub fn order(entries: &[Entry], sort: Sort, hidden: bool, filter: &str) -> Vec<usize> {
    order_with_sizes(entries, sort, hidden, filter, &FolderSizes::new())
}

/// How large folders are with all that is under them, by their names
/// in the folder listed, where that is known.
pub type FolderSizes = std::collections::HashMap<std::ffi::OsString, u64>;

/// The size an entry is shown with and ordered by: a file's own, or a
/// folder's from `folders` (a link to a folder has none, as what is
/// under it is counted where it is).
pub fn size_of(entry: &Entry, folders: &FolderSizes) -> Option<u64> {
    match entry.is_folder() && !entry.link {
        true => entry
            .size
            .or_else(|| folders.get(&entry.file_name).copied()),
        false => entry.size,
    }
}

/// As [`order`], with the folders ordered by their sizes in `folders`
/// when the list is ordered by size. Entries that are as large, as new
/// or of the same type as each other are in the order of their names,
/// whichever way the list is turned.
pub fn order_with_sizes(
    entries: &[Entry],
    sort: Sort,
    hidden: bool,
    filter: &str,
    folders: &FolderSizes,
) -> Vec<usize> {
    order_matching(entries, sort, hidden, &Pattern::new(filter), folders)
}

/// As [`order_with_sizes`], with the names held against `filter`, which
/// may match loosely ([`Pattern::fuzzy`]).
pub fn order_matching(
    entries: &[Entry],
    sort: Sort,
    hidden: bool,
    filter: &Pattern,
    folders: &FolderSizes,
) -> Vec<usize> {
    let listed = unordered_matching(entries, hidden, filter);
    // The keys of all of them end to end, and where each starts.
    let mut keys = Vec::with_capacity(listed.iter().map(|i| entries[*i].name.len() + 8).sum());
    let mut starts = Vec::with_capacity(listed.len() + 1);
    for i in &listed {
        starts.push(keys.len());
        push_name_key(&entries[*i].name, &mut keys);
    }
    starts.push(keys.len());
    let key = |at: usize| &keys[starts[at]..starts[at + 1]];
    let endings: Vec<Option<String>> = match sort.by {
        SortBy::Type => listed.iter().map(|i| entries[*i].extension()).collect(),
        _ => Vec::new(),
    };
    let sizes: Vec<Option<u64>> = match sort.by {
        SortBy::Size => listed
            .iter()
            .map(|i| size_of(&entries[*i], folders))
            .collect(),
        _ => Vec::new(),
    };
    // The places in `listed`, which is where the keys are.
    let mut places: Vec<usize> = (0..listed.len()).collect();
    places.sort_unstable_by(|x, y| {
        let (a, b) = (&entries[listed[*x]], &entries[listed[*y]]);
        // Folders stay on top whichever way the rest is turned, unless
        // they are to be among the files.
        let folders = match sort.mixed {
            true => Ordering::Equal,
            false => b.is_folder().cmp(&a.is_folder()),
        };
        folders.then_with(|| {
            let order = match sort.by {
                SortBy::Name => key(*x).cmp(key(*y)),
                SortBy::Size => sizes[*x].cmp(&sizes[*y]),
                SortBy::Modified => a.modified.cmp(&b.modified),
                SortBy::Type => endings[*x].cmp(&endings[*y]),
            };
            let order = match sort.descending {
                true => order.reverse(),
                false => order,
            };
            order.then_with(|| key(*x).cmp(key(*y)))
        })
    });
    places.into_iter().map(|at| listed[at]).collect()
}

/// The entries [`order`] would list, in the order they were read in:
/// for a list that is shown while it is being ordered.
pub fn unordered(entries: &[Entry], hidden: bool, filter: &str) -> Vec<usize> {
    unordered_matching(entries, hidden, &Pattern::new(filter))
}

/// As [`unordered`], with the names held against `filter`.
pub fn unordered_matching(entries: &[Entry], hidden: bool, filter: &Pattern) -> Vec<usize> {
    (0..entries.len())
        .filter(|i| hidden || !entries[*i].hidden)
        .filter(|i| filter.matches(&entries[*i].name))
        .collect()
}

/// Names as people order them: whatever the case, and a number in a name
/// by its value, so that `file2` comes before `file10`.
pub fn by_name(a: &str, b: &str) -> Ordering {
    name_key(a).cmp(&name_key(b))
}

/// What a name is ordered by, as bytes that compare the way people order
/// names: see [`by_name`]. Two names have the same key only when they
/// are the same.
pub fn name_key(name: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(name.len() + 8);
    push_name_key(name, &mut key);
    key
}

/// Adds the key of `name` to `key`: its letters in lower case, each
/// number as how many digits it has and then the digits, so that the
/// longer number is the larger, and at the end the name as it is, which
/// tells apart two names that differ only in case or in the zeros
/// before a number.
pub(crate) fn push_name_key(name: &str, key: &mut Vec<u8>) {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let digits = &bytes[start..i];
            let zeros = digits.iter().take_while(|d| **d == b'0').count();
            let digits = &digits[zeros..];
            // Where a number meets a letter, it is ordered as a digit is.
            key.push(b'0');
            key.extend((digits.len().min(usize::from(u16::MAX)) as u16).to_be_bytes());
            key.extend_from_slice(digits);
        } else if b.is_ascii() {
            key.push(b.to_ascii_lowercase());
            i += 1;
        } else {
            // Letters of more than one byte, up to the next plain one.
            let end = (i..bytes.len())
                .find(|at| bytes[*at].is_ascii())
                .unwrap_or(bytes.len());
            for c in name[i..end].chars().flat_map(char::to_lowercase) {
                key.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            i = end;
        }
    }
    // No name has a nul in it, so a name that ends here comes before
    // one that goes on.
    key.push(0);
    key.extend_from_slice(bytes);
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
            complete: true,
            hidden: name.starts_with('.'),
            program: false,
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
            how: crate::ops::Clash::Skip.into(),
        };
        let out = crate::ops::run(&job, &Default::default());
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(std::fs::read_to_string(to.join(raw)).unwrap(), "latin-1");
    }

    #[test]
    fn the_names_come_first_and_the_details_after() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let mut steps = Vec::new();
        let listing = read_in_steps(dir.path(), |step| steps.push(step.clone())).unwrap();
        // The first step has every name, and no details yet.
        let first = &steps[0];
        assert!(!first.complete);
        let mut names: Vec<_> = first.entries.iter().map(|e| e.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["a.txt", "sub"]);
        assert!(first.entries.iter().all(|e| !e.complete));
        // Windows lists the size along with the name.
        if !cfg!(windows) {
            assert!(first.entries.iter().all(|e| e.size.is_none()));
        }
        let sub = first.entries.iter().find(|e| e.name == "sub").unwrap();
        assert_eq!(sub.kind, Kind::Folder);
        // What is returned has them all.
        assert!(listing.complete);
        assert!(listing.entries.iter().all(|e| e.complete));
        let a = listing.entries.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!(a.size, Some(5));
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
            ..Sort::default()
        };
        assert_eq!(
            names(&sorted(&entries, down, false, "")),
            ["zeta", "alpha", "file10.txt", "File2.txt", "file1.txt"]
        );
        let by_size = Sort {
            by: SortBy::Size,
            descending: true,
            ..Sort::default()
        };
        assert_eq!(
            names(&sorted(&entries, by_size, false, ""))[2..],
            ["File2.txt", "file1.txt", "file10.txt"]
        );
    }

    #[test]
    fn folders_are_among_the_files_when_the_order_has_them_mixed() {
        let entries = [
            entry("file10.txt", Kind::File, 1),
            entry("zeta", Kind::Folder, 0),
            entry("alpha", Kind::Folder, 0),
            entry("file1.txt", Kind::File, 2),
        ];
        let mixed = Sort {
            mixed: true,
            ..Sort::default()
        };
        assert_eq!(
            names(&sorted(&entries, mixed, false, "")),
            ["alpha", "file1.txt", "file10.txt", "zeta"]
        );
        let down = Sort {
            descending: true,
            ..mixed
        };
        assert_eq!(
            names(&sorted(&entries, down, false, "")),
            ["zeta", "file10.txt", "file1.txt", "alpha"]
        );
    }

    #[test]
    fn folders_are_ordered_by_the_sizes_of_what_is_in_them() {
        let entries = [
            entry("TalendDemoFiles", Kind::Folder, 0),
            entry("talaxie", Kind::Folder, 0),
            entry("Syncthing", Kind::Folder, 0),
            entry("Public", Kind::Folder, 0),
            entry("Pictures", Kind::Folder, 0),
            entry("Projects", Kind::Folder, 0),
            entry("notes.txt", Kind::File, 10),
        ];
        let folders: FolderSizes = [
            ("TalendDemoFiles", 3_900_000),
            ("talaxie", 5_100_000_000),
            ("Syncthing", 3_200_000_000),
            ("Pictures", 124_000_000),
            ("Projects", 99_000_000),
        ]
        .into_iter()
        .map(|(name, size)| (name.into(), size))
        .collect();
        let largest = Sort {
            by: SortBy::Size,
            descending: true,
            ..Sort::default()
        };
        let listed = order_with_sizes(&entries, largest, false, "", &folders);
        let listed: Vec<&str> = listed.iter().map(|i| entries[*i].name.as_str()).collect();
        assert_eq!(
            listed,
            [
                "talaxie",
                "Syncthing",
                "Pictures",
                "Projects",
                "TalendDemoFiles",
                "Public",
                "notes.txt"
            ]
        );
        // Without their sizes, folders as large as each other keep the
        // order of their names, not the reverse of it.
        let listed = order(&entries, largest, false, "");
        assert_eq!(entries[listed[0]].name, "Pictures");
        assert_eq!(entries[listed[5]].name, "TalendDemoFiles");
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
    fn a_filter_with_a_star_keeps_the_names_of_that_shape() {
        let entries = [
            entry("Report.PDF", Kind::File, 1),
            entry("notes.txt", Kind::File, 1),
            entry("pdf", Kind::Folder, 0),
            entry("todo.TXT", Kind::File, 1),
        ];
        let found = sorted(&entries, Sort::default(), false, "*.pdf");
        assert_eq!(names(&found), ["Report.PDF"]);
        let found = sorted(&entries, Sort::default(), false, "*.pdf;*.txt");
        assert_eq!(names(&found), ["notes.txt", "Report.PDF", "todo.TXT"]);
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
            ..Sort::default()
        };
        assert_eq!(
            names(&sorted(&entries, by_type, true, "")),
            [".bashrc", "Makefile", "c.md", "a.txt", "b.txt"]
        );
        assert_eq!(entries[0].extension().as_deref(), Some("txt"));
        assert_eq!(entries[4].extension(), None);
    }

    #[test]
    fn a_key_orders_names_as_people_read_them() {
        let in_order = [
            "!first",
            "01",
            "1",
            "2",
            "10",
            "a",
            "A1",
            "a02",
            "a2",
            "a10",
            "a10b",
            "ab",
            "b",
            "file",
            "file1",
            "File2",
            "file10",
            "file10a",
            "zeta",
            "\u{c9}tude",
            "\u{e9}t\u{e9}",
        ];
        for pair in in_order.windows(2) {
            assert_eq!(
                by_name(pair[0], pair[1]),
                Ordering::Less,
                "{} before {}",
                pair[0],
                pair[1]
            );
            assert_eq!(by_name(pair[1], pair[0]), Ordering::Greater);
        }
        assert_eq!(by_name("same", "same"), Ordering::Equal);
        // A number of any length does not break the key.
        let long = "9".repeat(70_000);
        assert_eq!(by_name(&long, "1"), Ordering::Greater);
    }

    #[test]
    fn a_large_folder_has_the_details_of_every_entry() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..400 {
            std::fs::write(dir.path().join(format!("{i}.txt")), "x".repeat(i)).unwrap();
        }
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("sub"), dir.path().join("to-sub")).unwrap();
        let listing = read(dir.path()).unwrap();
        assert!(listing.complete && listing.entries.iter().all(|e| e.complete));
        for i in [0, 1, 250, 399] {
            let name = format!("{i}.txt");
            let entry = listing.entries.iter().find(|e| e.name == name).unwrap();
            assert_eq!(entry.size, Some(i as u64));
            assert!(entry.modified.is_some());
        }
        #[cfg(unix)]
        {
            let link = listing.entries.iter().find(|e| e.name == "to-sub").unwrap();
            assert_eq!((link.kind, link.link), (Kind::Folder, true));
        }
    }

    #[test]
    fn a_folder_is_patched_with_the_names_that_changed() {
        use std::ffi::OsStr;
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::write(at.join("stays.txt"), "same").unwrap();
        std::fs::write(at.join("grows.txt"), "1").unwrap();
        std::fs::write(at.join("goes.txt"), "bye").unwrap();
        let before = read(at).unwrap();
        std::fs::write(at.join("grows.txt"), "12345").unwrap();
        std::fs::remove_file(at.join("goes.txt")).unwrap();
        std::fs::create_dir(at.join("new")).unwrap();
        let names = ["grows.txt", "goes.txt", "new", "never-there"].map(OsStr::new);
        let patched = patch(&before, names);
        // The same as reading it again.
        let key = |l: &Listing| {
            let mut entries = l.entries.clone();
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            entries
        };
        assert_eq!(key(&patched), key(&read(at).unwrap()));
        let size = |name: &str| {
            patched
                .entries
                .iter()
                .find(|e| e.name == name)
                .unwrap()
                .size
        };
        assert_eq!(size("grows.txt"), Some(5));
        assert_eq!(size("stays.txt"), Some(4));
        assert!(patched.complete);
    }
}
