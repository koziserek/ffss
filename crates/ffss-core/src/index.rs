//! Every name under a folder, kept in memory: what makes a search for a
//! part of a name, the size of a folder and the other names of a file
//! answers that are there at once, where each would mean reading the
//! disk.
//!
//! An [`Index`] is a table with a row for each file and folder under its
//! root, on the disk the root is on (what is mounted below it is another
//! disk, and is left out). The table is kept as columns, each one plain
//! array: the names end to end in one block, and beside it where each
//! name starts, the row of the folder it is in, its size, its date and
//! its inode. A folder's row comes before the rows of what is in it, and
//! the entries of one folder lie side by side.
//!
//! - **A search** ([`Index::search`]) looks for the text in the block of
//!   names from one end to the other, with the processor's widest
//!   instructions and on every core. Ten million names take a few
//!   hundredths of a second, for a text of any length, so there is no
//!   second structure to keep in step with the names. The names are
//!   kept a second time in lower case, which is the block that is
//!   searched.
//! - **The size of a folder** is the sum of what is under it, added up
//!   from the last row to the first once the table is built. A file with
//!   several names is counted once.
//! - **The other names of a file** ([`Index::other_names`]) are the rows
//!   with the same inode: those of files that have more than one name
//!   are kept in a map of their own.
//!
//! The table says how the disk was when it was read ([`Index::build`]),
//! so it can be behind. Nothing may be done to a file on the word of the
//! table alone: what it says is shown, and asked of the disk again
//! before it is acted on. It is built again when ffss changed files
//! itself and when the user asks, and written to a file
//! ([`Index::save`]) so that the next start has it before the disk was
//! read ([`Index::load`]).
//!
//! A search can ask for more than a part of a name: see [`Query`].

mod query;

pub use query::Query;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime};

/// A row that is a folder.
const FOLDER: u8 = 1;
/// A row that is a link to something else.
const LINK: u8 = 2;
/// A row that is neither a file nor a folder.
const OTHER: u8 = 4;

/// The row no row is in: the root has no folder above it in the table.
const NONE: u32 = u32::MAX;

/// How many folders are read at once while the table is built.
const READERS: usize = 8;

/// The names under a folder and what is known of each. See the module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    root: PathBuf,
    built: SystemTime,
    /// The names end to end, as the disk has them. The root's is empty.
    names: Vec<u8>,
    /// The same in lower case, byte for byte as long: what is searched.
    lower: Vec<u8>,
    /// Where each name starts in both, and one more for the end.
    name_at: Vec<u32>,
    /// The row of the folder each is in.
    parent: Vec<u32>,
    /// The row of the first entry of a folder; its entries follow it.
    first: Vec<u32>,
    /// How many entries a folder has.
    count: Vec<u32>,
    /// The bytes of a file; of a folder, of all that is under it.
    size: Vec<u64>,
    /// When it was changed, in seconds since 1970.
    modified: Vec<i64>,
    inode: Vec<u64>,
    /// How many names a file has.
    names_of: Vec<u32>,
    flags: Vec<u8>,
    /// The rows of each file that has more than one name, by its inode.
    linked: HashMap<u64, Vec<u32>>,
}

/// How far the building of a table is, read by the window while it runs.
#[derive(Debug, Default)]
pub struct Building {
    /// Set to ask it to stop.
    pub stop: AtomicBool,
    /// How many names were read so far.
    pub entries: AtomicU64,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The rows that match, those nearest the root first, and no more
    /// than were asked for.
    pub rows: Vec<u32>,
    /// How many match in all.
    pub total: usize,
}

/// One entry as it is read from a folder, before it has a row.
struct Read1 {
    name: Vec<u8>,
    flags: u8,
    size: u64,
    modified: i64,
    inode: u64,
    names_of: u32,
    /// The number of the folder among those read, when it is read.
    folder: u32,
}

/// What the readers of folders share: the folders that wait to be read.
struct Waiting {
    folders: Vec<(PathBuf, u32)>,
    /// How many readers are reading a folder now, and may add more.
    reading: usize,
}

impl Index {
    /// Reads everything under `root` on the disk `root` is on. A folder
    /// that cannot be read is in the table without what is in it.
    pub fn build(root: &Path, building: &Building) -> io::Result<Index> {
        let built = SystemTime::now();
        let meta = std::fs::metadata(root)?;
        if !meta.is_dir() {
            return Err(io::Error::other("it is not a folder"));
        }
        let disks = disks_under(root, &meta);
        let disks = &disks[..];
        let waiting = Mutex::new(Waiting {
            folders: vec![(root.to_owned(), 0)],
            reading: 0,
        });
        let wake = Condvar::new();
        let numbers = AtomicU32::new(1);
        let readers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, READERS));
        // What each reader read: the entries of each folder by its number.
        let mut read: Vec<Vec<(u32, Vec<Read1>)>> = std::thread::scope(|scope| {
            let reader = || {
                let mut mine = Vec::new();
                loop {
                    let (dir, number) = {
                        let Ok(mut waiting) = waiting.lock() else {
                            return mine;
                        };
                        loop {
                            if let Some(next) = waiting.folders.pop() {
                                waiting.reading += 1;
                                break next;
                            }
                            // Nothing waits and nobody can add: the end.
                            if waiting.reading == 0 || building.stop.load(Relaxed) {
                                wake.notify_all();
                                return mine;
                            }
                            waiting = match wake.wait(waiting) {
                                Ok(waiting) => waiting,
                                Err(_) => return mine,
                            };
                        }
                    };
                    let (entries, below) = read_folder(&dir, disks, &numbers, building);
                    mine.push((number, entries));
                    if let Ok(mut waiting) = waiting.lock() {
                        waiting.folders.extend(below);
                        waiting.reading -= 1;
                    }
                    wake.notify_all();
                }
            };
            let readers: Vec<_> = (0..readers).map(|_| scope.spawn(reader)).collect();
            (readers.into_iter())
                .map(|reader| reader.join().unwrap_or_default())
                .collect()
        });
        if building.stop.load(Relaxed) {
            return Err(io::Error::other("it was stopped"));
        }
        // A place in the table is a number of 32 bits: four thousand
        // million names, or as many bytes of names, are the most it
        // holds.
        let (rows, bytes) = (read.iter().flatten())
            .flat_map(|(_, entries)| entries)
            .fold((1u64, 0u64), |(rows, bytes), entry| {
                (rows + 1, bytes + entry.name.len() as u64)
            });
        if rows.max(bytes) >= u64::from(NONE) {
            return Err(io::Error::other("there are more names than a table holds"));
        }
        let folders = numbers.load(Relaxed) as usize;
        let mut by_number: Vec<Vec<Read1>> = (0..folders).map(|_| Vec::new()).collect();
        for (number, entries) in read.drain(..).flatten() {
            by_number[number as usize] = entries;
        }
        let top = Read1 {
            name: Vec::new(),
            flags: FOLDER,
            size: 0,
            modified: seconds(meta.modified().ok()),
            inode: inode_of(&meta),
            names_of: 1,
            folder: 0,
        };
        let mut index = Index::empty(root, built);
        index.push(top, NONE);
        // Folder after folder in the order their rows were given: so a
        // folder's row is before those of its entries, which lie side by
        // side.
        let mut row = 0;
        let mut number_of = vec![0u32];
        while row < index.len() {
            if index.flags[row] & FOLDER != 0 && number_of[row] != NONE {
                let entries = std::mem::take(&mut by_number[number_of[row] as usize]);
                index.first[row] = index.len() as u32;
                index.count[row] = entries.len() as u32;
                for entry in entries {
                    number_of.push(match entry.flags & FOLDER != 0 && entry.folder != 0 {
                        true => entry.folder,
                        false => NONE,
                    });
                    index.push(entry, row as u32);
                }
            }
            row += 1;
        }
        index.finish();
        Ok(index)
    }

    fn empty(root: &Path, built: SystemTime) -> Index {
        Index {
            root: root.to_owned(),
            built,
            names: Vec::new(),
            lower: Vec::new(),
            name_at: vec![0],
            parent: Vec::new(),
            first: Vec::new(),
            count: Vec::new(),
            size: Vec::new(),
            modified: Vec::new(),
            inode: Vec::new(),
            names_of: Vec::new(),
            flags: Vec::new(),
            linked: HashMap::new(),
        }
    }

    fn push(&mut self, entry: Read1, parent: u32) {
        self.names.extend_from_slice(&entry.name);
        push_lower(&entry.name, &mut self.lower);
        self.name_at.push(self.names.len() as u32);
        self.parent.push(parent);
        self.first.push(0);
        self.count.push(0);
        self.size.push(entry.size);
        self.modified.push(entry.modified);
        self.inode.push(entry.inode);
        self.names_of.push(entry.names_of);
        self.flags.push(entry.flags);
    }

    /// Adds up the folders and finds the files with several names, once
    /// every row is there.
    fn finish(&mut self) {
        self.linked.clear();
        for row in 0..self.len() {
            if self.names_of[row] > 1 && self.flags[row] == 0 {
                (self.linked.entry(self.inode[row]).or_default()).push(row as u32);
            }
        }
        // A file with several names is counted with the first of them.
        let mut counted = vec![true; self.len()];
        for rows in self.linked.values() {
            for row in &rows[1..] {
                counted[*row as usize] = false;
            }
        }
        for row in 0..self.len() {
            if self.flags[row] & FOLDER != 0 {
                self.size[row] = 0;
            }
        }
        // From the last to the first: every row is after its folder's.
        for row in (1..self.len()).rev() {
            let parent = self.parent[row] as usize;
            if counted[row] || self.flags[row] & FOLDER != 0 {
                self.size[parent] += self.size[row];
            }
        }
    }

    /// The folder the table is of.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// When the disk was read for it.
    pub fn built(&self) -> SystemTime {
        self.built
    }

    /// How many rows it has: the root and everything under it.
    pub fn len(&self) -> usize {
        self.flags.len()
    }

    pub fn is_empty(&self) -> bool {
        self.flags.is_empty()
    }

    /// Whether `path` is the root or under it.
    pub fn covers(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }

    fn name_bytes(&self, row: u32) -> &[u8] {
        let row = row as usize;
        &self.names[self.name_at[row] as usize..self.name_at[row + 1] as usize]
    }

    /// The name of a row, as it is shown.
    pub fn name(&self, row: u32) -> String {
        String::from_utf8_lossy(self.name_bytes(row)).into_owned()
    }

    /// Where a row is on the disk.
    pub fn path(&self, row: u32) -> PathBuf {
        let mut parts = Vec::new();
        let mut at = row;
        while at != NONE && (at as usize) < self.len() && self.parent[at as usize] != NONE {
            parts.push(at);
            at = self.parent[at as usize];
        }
        let mut path = self.root.clone();
        for part in parts.into_iter().rev() {
            path.push(os_name(self.name_bytes(part)));
        }
        path
    }

    /// The bytes of a file, or of all that is under a folder.
    pub fn size(&self, row: u32) -> u64 {
        self.size[row as usize]
    }

    pub fn modified(&self, row: u32) -> Option<SystemTime> {
        let at = self.modified[row as usize];
        match at >= 0 {
            true => SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(at as u64)),
            false => SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(at.unsigned_abs())),
        }
    }

    pub fn is_folder(&self, row: u32) -> bool {
        self.flags[row as usize] & FOLDER != 0
    }

    /// Whether the names of `other` are in this table too: its root is
    /// a folder under this one's, on the same disk. A folder where
    /// another disk is mounted is in the table without what is in it.
    pub fn holds(&self, other: &Index) -> bool {
        if other.root == self.root || !other.root.starts_with(&self.root) {
            return false;
        }
        (self.find(&other.root)).is_some_and(|row| other.len() <= 1 || self.count[row as usize] > 0)
    }

    /// The row of `path`, when it is in the table.
    pub fn find(&self, path: &Path) -> Option<u32> {
        let below = path.strip_prefix(&self.root).ok()?;
        let mut row = 0u32;
        for part in below.components() {
            let std::path::Component::Normal(name) = part else {
                return None;
            };
            let name = name_bytes(name);
            let at = row as usize;
            if self.flags[at] & FOLDER == 0 {
                return None;
            }
            let entries = self.first[at]..self.first[at] + self.count[at];
            row = entries
                .clone()
                .find(|entry| self.name_bytes(*entry) == &*name)?;
        }
        Some(row)
    }

    /// The bytes of all that is under each folder that is in the folder
    /// `dir`, by its name: what a list of `dir` shows as their sizes.
    pub fn folder_sizes(&self, dir: &Path) -> HashMap<std::ffi::OsString, u64> {
        let Some(row) = self.find(dir) else {
            return HashMap::new();
        };
        let at = row as usize;
        (self.first[at]..self.first[at] + self.count[at])
            .filter(|entry| self.flags[*entry as usize] == FOLDER)
            .map(|entry| (os_name(self.name_bytes(entry)), self.size(entry)))
            .collect()
    }

    /// The other names of the file at `path`, as far as they are under
    /// the root, and whether those are all the file has. None when the
    /// file is not in the table.
    pub fn other_names(&self, path: &Path) -> Option<(Vec<PathBuf>, bool)> {
        let row = self.find(path)?;
        let at = row as usize;
        if self.flags[at] != 0 {
            return None;
        }
        let rows = (self.linked.get(&self.inode[at])).map_or(&[][..], Vec::as_slice);
        let others: Vec<PathBuf> = (rows.iter())
            .filter(|other| **other != row)
            .map(|other| self.path(*other))
            .collect();
        let all = others.len() as u64 + 1 >= u64::from(self.names_of[at]);
        Some((others, all))
    }

    /// The rows whose name contains every word of `text`, whatever the
    /// case: at most `at_most` of them, and how many there are in all.
    /// It ends early, with what it has, when `stop` is set.
    pub fn search(&self, text: &str, at_most: usize, stop: &AtomicBool) -> Found {
        let mut words: Vec<Vec<u8>> = (text.split_whitespace())
            .map(|word| {
                let mut lower = Vec::with_capacity(word.len());
                push_lower(word.as_bytes(), &mut lower);
                lower
            })
            .collect();
        // The longest word is the rarest, as a rule: it is looked for,
        // and the others only in the names it was found in.
        words.sort_by_key(|word| std::cmp::Reverse(word.len()));
        let Some((first, others)) = words.split_first() else {
            return Found::default();
        };
        let rows = self.len();
        let parts = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
        // Not worth a thread for less than a megabyte of names.
        let parts = parts.min(self.lower.len() / (1 << 20) + 1);
        let finder = memchr::memmem::Finder::new(first);
        let others: Vec<_> = (others.iter()).map(memchr::memmem::Finder::new).collect();
        let part = |from: usize, to: usize| {
            let (start, end) = (self.name_at[from] as usize, self.name_at[to] as usize);
            let mut found = Found::default();
            let mut row = from;
            let mut seen = None;
            let mut at = start;
            while at < end && !stop.load(Relaxed) {
                // Looked for a piece at a time, so that it can be stopped.
                let piece = end.min(at + (4 << 20));
                // A name may lie across the end of a piece.
                let reach = end.min(piece + first.len() - 1);
                for hit in finder.find_iter(&self.lower[at..reach]) {
                    let hit = at + hit;
                    // The row the hit is in: further on than the last.
                    if (self.name_at[row + 1] as usize) <= hit {
                        row +=
                            self.name_at[row + 1..to + 1].partition_point(|s| *s as usize <= hit);
                    }
                    let name = self.name_at[row] as usize..self.name_at[row + 1] as usize;
                    // Not one that begins in a name and ends in the next.
                    if hit + first.len() > name.end {
                        continue;
                    }
                    if !(others.iter()).all(|other| other.find(&self.lower[name.clone()]).is_some())
                    {
                        continue;
                    }
                    // A text that is in a name twice finds it once.
                    if seen == Some(row) {
                        continue;
                    }
                    seen = Some(row);
                    found.total += 1;
                    if found.rows.len() < at_most {
                        found.rows.push(row as u32);
                    }
                }
                at = piece;
            }
            found
        };
        let found: Vec<Found> = match parts {
            0 | 1 => vec![part(0, rows)],
            parts => std::thread::scope(|scope| {
                let part = &part;
                let running: Vec<_> = (0..parts)
                    .map(|i| {
                        let (from, to) = (rows * i / parts, rows * (i + 1) / parts);
                        scope.spawn(move || part(from, to))
                    })
                    .collect();
                (running.into_iter())
                    .map(|part| part.join().unwrap_or_default())
                    .collect()
            }),
        };
        let mut all = Found::default();
        for some in found {
            all.total += some.total;
            let room = at_most - all.rows.len();
            all.rows.extend(some.rows.into_iter().take(room));
        }
        all
    }

    /// Writes the table to `file`, by way of a file beside it, so that a
    /// table that is only half written is never read.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let part = crate::ops::part_name(file);
        let written = (|| {
            let mut to = io::BufWriter::new(std::fs::File::create(&part)?);
            to.write_all(MARK)?;
            let root = name_bytes(self.root.as_os_str());
            put_bytes(&mut to, &root)?;
            let built = self.built.duration_since(SystemTime::UNIX_EPOCH);
            to.write_all(&built.map_or(0, |d| d.as_secs()).to_le_bytes())?;
            put_bytes(&mut to, &self.names)?;
            put_bytes(&mut to, &self.lower)?;
            to.write_all(&(self.len() as u64).to_le_bytes())?;
            for row in 0..self.len() {
                to.write_all(&self.name_at[row + 1].to_le_bytes())?;
                to.write_all(&self.parent[row].to_le_bytes())?;
                to.write_all(&self.first[row].to_le_bytes())?;
                to.write_all(&self.count[row].to_le_bytes())?;
                to.write_all(&self.size[row].to_le_bytes())?;
                to.write_all(&self.modified[row].to_le_bytes())?;
                to.write_all(&self.inode[row].to_le_bytes())?;
                to.write_all(&self.names_of[row].to_le_bytes())?;
                to.write_all(&[self.flags[row]])?;
            }
            to.flush()
        })();
        match written.and_then(|()| std::fs::rename(&part, file)) {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }

    /// Reads a table that [`Index::save`] wrote. A file that is not one,
    /// or is damaged, is an error and never a table that is wrong in a
    /// way that could make a search fail.
    pub fn load(file: &Path) -> io::Result<Index> {
        let bad = || io::Error::other("it is not a table of names that ffss wrote");
        let mut from = io::BufReader::new(std::fs::File::open(file)?);
        let mut mark = [0; 8];
        from.read_exact(&mut mark)?;
        if mark != *MARK {
            return Err(bad());
        }
        let root = PathBuf::from(os_name(&take_bytes(&mut from)?));
        let built = SystemTime::UNIX_EPOCH + Duration::from_secs(take_u64(&mut from)?);
        let mut index = Index::empty(&root, built);
        index.names = take_bytes(&mut from)?;
        index.lower = take_bytes(&mut from)?;
        let rows = usize::try_from(take_u64(&mut from)?).map_err(|_| bad())?;
        if index.lower.len() != index.names.len() || rows == 0 {
            return Err(bad());
        }
        let mut row = [0u8; 45];
        for at in 0..rows {
            from.read_exact(&mut row)?;
            let u32_at =
                |i: usize| u32::from_le_bytes(row[i..i + 4].try_into().unwrap_or_default());
            let u64_at =
                |i: usize| u64::from_le_bytes(row[i..i + 8].try_into().unwrap_or_default());
            let (end, parent, first, count) = (u32_at(0), u32_at(4), u32_at(8), u32_at(12));
            // What the rest of the code counts on: names in order and
            // inside the block, a folder before its entries, and entries
            // that are rows.
            let before = index.name_at[at];
            let inside = end >= before && end as usize <= index.names.len();
            let above = match at {
                0 => parent == NONE,
                _ => (parent as usize) < at,
            };
            let entries = first as usize + count as usize <= rows;
            if !(inside && above && entries) {
                return Err(bad());
            }
            index.name_at.push(end);
            index.parent.push(parent);
            index.first.push(first);
            index.count.push(count);
            index.size.push(u64_at(16));
            index.modified.push(u64_at(24) as i64);
            index.inode.push(u64_at(32));
            index.names_of.push(u32_at(40));
            index.flags.push(row[44]);
        }
        if *index.name_at.last().unwrap_or(&0) as usize != index.names.len() {
            return Err(bad());
        }
        for row in 0..rows {
            if index.names_of[row] > 1 && index.flags[row] == 0 {
                (index.linked.entry(index.inode[row]).or_default()).push(row as u32);
            }
        }
        Ok(index)
    }
}

/// What a file of a table starts with: which kind of file, and which
/// form of it.
const MARK: &[u8; 8] = b"ffssidx1";

fn put_bytes(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    to.write_all(&(bytes.len() as u64).to_le_bytes())?;
    to.write_all(bytes)
}

fn take_u64(from: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    from.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn take_bytes(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let len = take_u64(from)?;
    let mut bytes = Vec::new();
    // No more is set aside than the file turns out to have.
    from.take(len).read_to_end(&mut bytes)?;
    match bytes.len() as u64 == len {
        true => Ok(bytes),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

/// The file a table of `root` is kept in between runs, in the folder
/// the system has for what a program can make again.
pub fn kept_at(root: &Path) -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let dir = if cfg!(windows) {
        PathBuf::from(var("LOCALAPPDATA")?).join("ffss")
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Caches/ffss")
    } else {
        match var("XDG_CACHE_HOME") {
            Some(dir) => PathBuf::from(dir).join("ffss"),
            None => PathBuf::from(var("HOME")?).join(".cache/ffss"),
        }
    };
    // A name of its own for each root, made of the root's bytes.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in name_bytes(root.as_os_str()).iter() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    Some(dir.join(format!("names-{hash:016x}.idx")))
}

/// Reads one folder for the table: its entries, and the folders in it
/// that are to be read too, each with the number it was given.
fn read_folder(
    dir: &Path,
    disks: &[u64],
    numbers: &AtomicU32,
    building: &Building,
) -> (Vec<Read1>, Vec<(PathBuf, u32)>) {
    let mut entries = Vec::new();
    let mut below = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return (entries, below);
    };
    for entry in read.flatten() {
        // Asked of the folder that is open, and never follows a link.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let mut flags = match () {
            _ if meta.is_symlink() => LINK,
            _ if meta.is_dir() => FOLDER,
            _ if meta.is_file() => 0,
            _ => OTHER,
        };
        let mut folder = 0;
        if flags == FOLDER {
            // What is mounted here is another disk: it is in the table
            // as a folder, without what is in it.
            if disks.contains(&disk_of(&meta)) && !read_elsewhere(dir, &entry) {
                folder = numbers.fetch_add(1, Relaxed);
                below.push((entry.path(), folder));
            }
        } else if flags == LINK && meta.is_dir() {
            flags |= FOLDER;
        }
        entries.push(Read1 {
            name: name_bytes(&entry.file_name()).into_owned(),
            flags,
            size: match flags {
                0 => meta.len(),
                _ => 0,
            },
            modified: seconds(meta.modified().ok()),
            inode: inode_of(&meta),
            names_of: match flags {
                0 => names_of(&meta),
                _ => 1,
            },
            folder,
        });
    }
    building.entries.fetch_add(entries.len() as u64, Relaxed);
    (entries, below)
}

fn seconds(at: Option<SystemTime>) -> i64 {
    match at.map(|at| at.duration_since(SystemTime::UNIX_EPOCH)) {
        Some(Ok(since)) => since.as_secs() as i64,
        Some(Err(before)) => -(before.duration().as_secs() as i64),
        None => 0,
    }
}

/// The disks whose folders are read under `root`: the one it is on. On
/// a Mac the system and the user's files are two disks that show as one
/// under `/`, so both are read there.
fn disks_under(root: &Path, meta: &std::fs::Metadata) -> Vec<u64> {
    let mut disks = vec![disk_of(meta)];
    if cfg!(target_os = "macos")
        && root == Path::new("/")
        && let Ok(data) = std::fs::metadata(MAC_DATA)
        && !disks.contains(&disk_of(&data))
    {
        disks.push(disk_of(&data));
    }
    disks
}

/// Where a Mac keeps the disk of the user's files beside the system's.
const MAC_DATA: &str = "/System/Volumes/Data";

/// Whether the folder `entry` of `dir` shows what the table has from
/// another place. On a Mac all that is under `/System/Volumes` is also
/// under `/` itself, or is a disk with a place of its own.
fn read_elsewhere(dir: &Path, entry: &std::fs::DirEntry) -> bool {
    cfg!(target_os = "macos") && dir == Path::new("/System") && entry.file_name() == "Volumes"
}

#[cfg(unix)]
fn disk_of(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::dev(meta)
}

#[cfg(unix)]
fn inode_of(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(unix)]
fn names_of(meta: &std::fs::Metadata) -> u32 {
    u32::try_from(std::os::unix::fs::MetadataExt::nlink(meta)).unwrap_or(u32::MAX)
}

/// Windows tells a file's other names itself, at once (see
/// `hardlinks.rs`), and a folder that leads to another disk is a link
/// there, which is not gone into anyway.
#[cfg(not(unix))]
fn disk_of(_meta: &std::fs::Metadata) -> u64 {
    0
}

#[cfg(not(unix))]
fn inode_of(_meta: &std::fs::Metadata) -> u64 {
    0
}

#[cfg(not(unix))]
fn names_of(_meta: &std::fs::Metadata) -> u32 {
    1
}

/// A name as the bytes the table keeps: on Unix the bytes it has on the
/// disk, whatever they are.
#[cfg(unix)]
fn name_bytes(name: &std::ffi::OsStr) -> std::borrow::Cow<'_, [u8]> {
    std::borrow::Cow::Borrowed(std::os::unix::ffi::OsStrExt::as_bytes(name))
}

#[cfg(unix)]
fn os_name(bytes: &[u8]) -> std::ffi::OsString {
    <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes).to_owned()
}

/// On Windows a name is kept as UTF-8. One that is not valid text, which
/// is rare there, is in the table as it is shown and does not lead back
/// to its file.
#[cfg(not(unix))]
fn name_bytes(name: &std::ffi::OsStr) -> std::borrow::Cow<'_, [u8]> {
    match name.to_string_lossy() {
        std::borrow::Cow::Borrowed(text) => std::borrow::Cow::Borrowed(text.as_bytes()),
        std::borrow::Cow::Owned(text) => std::borrow::Cow::Owned(text.into_bytes()),
    }
}

#[cfg(not(unix))]
fn os_name(bytes: &[u8]) -> std::ffi::OsString {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// Adds `name` in lower case to `lower`, in exactly as many bytes: a
/// letter whose lower case is longer or shorter stays as it is, so that
/// a place in one block is the same place in the other.
fn push_lower(name: &[u8], lower: &mut Vec<u8>) {
    if name.is_ascii() {
        lower.extend(name.iter().map(u8::to_ascii_lowercase));
        return;
    }
    for chunk in name.utf8_chunks() {
        for c in chunk.valid().chars() {
            let mut small = c.to_lowercase();
            let c = match (small.next(), small.next()) {
                (Some(small), None) if small.len_utf8() == c.len_utf8() => small,
                _ => c,
            };
            lower.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        lower.extend_from_slice(chunk.invalid());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// `docs` with a letter and `tax/2026.csv`, `Photos` with two
    /// pictures, and `notes.txt`.
    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/tax")).unwrap();
        fs::create_dir(at.join("Photos")).unwrap();
        fs::write(at.join("notes.txt"), "12345").unwrap();
        fs::write(at.join("docs/Letter to Anna.txt"), "Dear Anna").unwrap();
        fs::write(at.join("docs/tax/2026.csv"), "1,2,3").unwrap();
        fs::write(at.join("Photos/Rome 01.JPG"), "jpeg").unwrap();
        fs::write(at.join("Photos/rome 02.jpg"), "jpeg!").unwrap();
        dir
    }

    fn built(root: &Path) -> Index {
        Index::build(root, &Building::default()).unwrap()
    }

    fn found(index: &Index, text: &str) -> Vec<String> {
        let found = index.search(text, 100, &AtomicBool::new(false));
        assert_eq!(found.total, found.rows.len());
        let mut names: Vec<String> = found.rows.iter().map(|row| index.name(*row)).collect();
        names.sort();
        names
    }

    #[test]
    fn every_name_under_the_root_is_in_the_table() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(index.len(), 9);
        assert_eq!(index.path(0), dir.path());
        for path in [
            "docs",
            "docs/tax/2026.csv",
            "Photos/rome 02.jpg",
            "notes.txt",
        ] {
            let row = index.find(&dir.path().join(path)).expect(path);
            assert_eq!(index.path(row), dir.path().join(path));
        }
        assert_eq!(index.find(&dir.path().join("gone")), None);
        assert_eq!(index.find(Path::new("/elsewhere")), None);
        let row = index.find(&dir.path().join("notes.txt")).unwrap();
        assert_eq!(index.size(row), 5);
        assert!(!index.is_folder(row));
        assert!(index.modified(row).is_some());
    }

    #[test]
    fn a_table_holds_the_table_of_a_folder_under_it() {
        let dir = sample();
        let (whole, part) = (built(dir.path()), built(&dir.path().join("docs")));
        assert!(whole.holds(&part));
        assert!(!part.holds(&whole));
        assert!(!whole.holds(&whole));
        // As where another disk is mounted: the folder is there, and
        // nothing of what the other table has in it.
        let other = tempfile::tempdir().unwrap();
        fs::create_dir(other.path().join("docs")).unwrap();
        let beside = built(other.path());
        let mut moved = built(&dir.path().join("docs"));
        moved.root = other.path().join("docs");
        assert!(!beside.holds(&moved));
    }

    #[test]
    fn a_part_of_a_name_is_found_whatever_the_case() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(found(&index, "rome"), ["Rome 01.JPG", "rome 02.jpg"]);
        assert_eq!(found(&index, "JPG"), ["Rome 01.JPG", "rome 02.jpg"]);
        assert_eq!(
            found(&index, "o"),
            [
                "Letter to Anna.txt",
                "Photos",
                "Rome 01.JPG",
                "docs",
                "notes.txt",
                "rome 02.jpg"
            ]
        );
        // Every word has to be in the name, in any order.
        assert_eq!(found(&index, "anna letter"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "02 rome"), ["rome 02.jpg"]);
        assert_eq!(found(&index, "rome 2026"), [""; 0]);
        // Not a text that starts in one name and ends in the next.
        assert_eq!(found(&index, "txtdocs"), [""; 0]);
        assert_eq!(found(&index, "  "), [""; 0]);
        // A text that is in a name twice finds it once.
        assert_eq!(
            found(&index, "t"),
            ["Letter to Anna.txt", "Photos", "notes.txt", "tax"]
        );
    }

    #[test]
    fn a_search_gives_no_more_than_asked_for_and_counts_them_all() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..300 {
            fs::write(dir.path().join(format!("report {i}.txt")), "").unwrap();
        }
        let index = built(dir.path());
        let some = index.search("report", 10, &AtomicBool::new(false));
        assert_eq!((some.rows.len(), some.total), (10, 300));
        let all = index.search("REPORT 7", 1000, &AtomicBool::new(false));
        assert_eq!(all.total, all.rows.len());
        let sevens = (0..300).filter(|i| i.to_string().contains('7')).count();
        assert_eq!(all.total, sevens);
    }

    #[test]
    fn letters_beyond_ascii_are_found_in_either_case() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("\u{c9}t\u{e9} \u{e0} Z\u{fc}rich.txt"), "").unwrap();
        let index = built(dir.path());
        assert_eq!(found(&index, "\u{e9}t\u{c9}").len(), 1);
        assert_eq!(found(&index, "Z\u{dc}RICH").len(), 1);
        assert_eq!(found(&index, "zurich").len(), 0);
    }

    #[test]
    fn a_folder_is_as_large_as_all_that_is_under_it() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(index.size(0), 5 + 9 + 5 + 4 + 5);
        let sizes = index.folder_sizes(dir.path());
        assert_eq!(sizes.len(), 2);
        assert_eq!(sizes[std::ffi::OsStr::new("docs")], 9 + 5);
        assert_eq!(sizes[std::ffi::OsStr::new("Photos")], 4 + 5);
        assert_eq!(
            index.folder_sizes(&dir.path().join("docs"))[std::ffi::OsStr::new("tax")],
            5
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_other_names_of_a_file_are_there_at_once_and_it_counts_once() {
        let dir = sample();
        let at = dir.path();
        fs::hard_link(at.join("notes.txt"), at.join("docs/tax/same.txt")).unwrap();
        fs::hard_link(at.join("notes.txt"), at.join("Photos/also.txt")).unwrap();
        let index = built(at);
        let (mut others, all) = index.other_names(&at.join("notes.txt")).unwrap();
        others.sort();
        assert_eq!(
            others,
            [at.join("Photos/also.txt"), at.join("docs/tax/same.txt")]
        );
        assert!(all);
        // A file with one name has no others; a folder is not asked.
        let alone = index.other_names(&at.join("docs/tax/2026.csv")).unwrap();
        assert_eq!(alone, (Vec::new(), true));
        assert_eq!(index.other_names(&at.join("docs")), None);
        // The five bytes are on the disk once.
        assert_eq!(index.size(0), 5 + 9 + 5 + 4 + 5);
        // A name outside the root is known to be missing.
        let part = built(&at.join("Photos"));
        let (others, all) = part.other_names(&at.join("Photos/also.txt")).unwrap();
        assert!(others.is_empty() && !all);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_in_the_table_and_not_gone_into() {
        let dir = sample();
        let at = dir.path();
        std::os::unix::fs::symlink(at.join("docs"), at.join("to-docs")).unwrap();
        let index = built(at);
        assert_eq!(index.len(), 10);
        assert_eq!(found(&index, "2026").len(), 1);
        // A link to a folder is not a folder with a size of its own.
        assert_eq!(index.folder_sizes(at).len(), 2);
    }

    #[test]
    fn a_table_is_written_and_read_back_the_same() {
        let dir = sample();
        let index = built(dir.path());
        let kept = tempfile::tempdir().unwrap();
        let file = kept.path().join("names.idx");
        index.save(&file).unwrap();
        assert_eq!(fs::read_dir(kept.path()).unwrap().count(), 1);
        let read = Index::load(&file).unwrap();
        // To the second: that is how exactly the time is kept.
        assert_eq!(found(&read, "rome"), found(&index, "rome"));
        assert_eq!(read.len(), index.len());
        assert_eq!(
            read.folder_sizes(dir.path()),
            index.folder_sizes(dir.path())
        );
        assert_eq!(read.root(), index.root());
        // A file that is cut short or is something else is refused.
        let bytes = fs::read(&file).unwrap();
        fs::write(&file, &bytes[..bytes.len() - 7]).unwrap();
        assert!(Index::load(&file).is_err());
        fs::write(&file, b"something else entirely").unwrap();
        assert!(Index::load(&file).is_err());
        let mut wrong = bytes.clone();
        let last = wrong.len() - 45;
        // The last row says it is in a folder that comes after it.
        wrong[last + 4..last + 8].copy_from_slice(&1000u32.to_le_bytes());
        fs::write(&file, &wrong).unwrap();
        assert!(Index::load(&file).is_err());
    }

    #[test]
    fn building_can_be_stopped_and_says_how_far_it_is() {
        let dir = sample();
        let building = Building::default();
        Index::build(dir.path(), &building).unwrap();
        assert_eq!(building.entries.load(Relaxed), 8);
        building.stop.store(true, Relaxed);
        assert!(Index::build(dir.path(), &building).is_err());
        assert!(Index::build(&dir.path().join("notes.txt"), &Building::default()).is_err());
    }

    #[test]
    fn many_names_in_many_folders_are_all_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut wanted = 0;
        for folder in 0..40 {
            let at = dir.path().join(format!("f{folder}/deeper/still"));
            fs::create_dir_all(&at).unwrap();
            for file in 0..50 {
                let name = match (folder * 50 + file) % 7 {
                    0 => {
                        wanted += 1;
                        format!("Needle {folder}-{file}.txt")
                    }
                    _ => format!("hay {folder}-{file}.txt"),
                };
                fs::write(at.join(name), "").unwrap();
            }
        }
        let index = built(dir.path());
        assert_eq!(index.len(), 1 + 40 * 3 + 40 * 50);
        let found = index.search("needle", usize::MAX, &AtomicBool::new(false));
        assert_eq!(found.total, wanted);
        // Each is where the table says it is.
        for row in &found.rows {
            assert!(index.path(*row).is_file());
        }
        // A folder's row is before the rows of what is in it.
        for row in 1..index.len() as u32 {
            assert!(index.parent[row as usize] < row);
        }
    }
}
