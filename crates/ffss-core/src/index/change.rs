//! Changes to a table of names in place: a name that came, one that
//! went with all that was under it, one that is not as large as it was,
//! and a folder that is somewhere else now.
//!
//! Nothing here reads the disk: `follow.rs` finds out what is there and
//! says it with these. Each keeps true what the rest of the table counts
//! on:
//!
//! - **A row keeps its number.** A name that came is a new row at the
//!   end, put in front of its folder's entries. One that went stays as a
//!   row that is marked as gone, and is taken out of its folder's
//!   entries ([`Table::drop_gone`], once for a folder however many of
//!   its entries went).
//! - **A folder is as large as what is under it.** What comes or goes
//!   is added to or taken from every folder above it.
//! - **A file with several names counts once**, with the first of its
//!   rows in the map of such files. When that one goes, the next one
//!   counts instead, in the folders it is in.
//!
//! A folder that was moved is a new row too, since a row's name cannot
//! be changed where it is. Its entries keep their rows and are told
//! which row their folder has now, so a folder with a million names
//! under it is moved without reading one of them again. After that a
//! row can be before the row of its folder.

use super::{FOLDER, GONE, NONE, Read1, Table};

impl Table {
    /// Whether another row, with a name of this many bytes, has room.
    fn room(&self, name: usize) -> bool {
        self.rows() + 1 < NONE as usize && self.names.len() + name < NONE as usize
    }

    /// Adds `bytes` to every folder above `row`, or takes them away.
    fn weigh(&mut self, row: u32, bytes: u64, more: bool) {
        if bytes == 0 {
            return;
        }
        let mut at = self.parent[row as usize];
        let mut left = self.rows();
        while at != NONE && left > 0 {
            let size = &mut self.size[at as usize];
            *size = match more {
                true => size.saturating_add(bytes),
                false => size.saturating_sub(bytes),
            };
            at = self.parent[at as usize];
            left -= 1;
        }
    }

    /// Counts the file of `row` in the folders above it, unless it has
    /// another name that is counted already.
    fn count_in(&mut self, row: u32) {
        let at = row as usize;
        if self.flags[at] != 0 {
            return;
        }
        if self.names_of[at] > 1 {
            let rows = self.linked.entry(self.inode[at]).or_default();
            rows.push(row);
            if rows.len() > 1 {
                return;
            }
        }
        self.weigh(row, self.size[at], true);
    }

    /// Counts the file of `row` no longer. When it has another name, that
    /// one is counted from now on.
    fn count_out(&mut self, row: u32) {
        let at = row as usize;
        if self.flags[at] != 0 {
            return;
        }
        if self.names_of[at] > 1 {
            let inode = self.inode[at];
            let Some(rows) = self.linked.get_mut(&inode) else {
                return;
            };
            let Some(place) = rows.iter().position(|other| *other == row) else {
                return;
            };
            rows.remove(place);
            let next = rows.first().copied();
            if rows.is_empty() {
                self.linked.remove(&inode);
            }
            // Only the first of them was counted.
            if place != 0 {
                return;
            }
            if let Some(next) = next {
                self.weigh(next, self.size[next as usize], true);
            }
        }
        self.weigh(row, self.size[at], false);
    }

    /// A new row for `entry` in the folder `dir`. None when the table is
    /// full.
    pub(super) fn add(&mut self, dir: u32, entry: &Read1) -> Option<u32> {
        if !self.room(entry.name.len()) {
            return None;
        }
        let row = self.rows() as u32;
        self.push(entry, dir);
        self.next[row as usize] = self.first[dir as usize];
        self.first[dir as usize] = row;
        self.count[dir as usize] += 1;
        self.count_in(row);
        self.changed = true;
        Some(row)
    }

    /// Marks `row` and all that is under it as gone. Its folder still
    /// has it among its entries until [`Table::drop_gone`].
    pub(super) fn remove(&mut self, row: u32) {
        if row == 0 || self.flags[row as usize] & GONE != 0 {
            return;
        }
        // The row and every row under it.
        let mut all = vec![row];
        let mut done = 0;
        while done < all.len() {
            let dir = all[done];
            // Not one that was moved elsewhere and is still listed here.
            let there = |entry: &u32| self.flags[*entry as usize] & GONE == 0;
            all.extend(self.entries(dir).filter(there));
            done += 1;
        }
        // The files with several names one by one: another name of
        // each may be elsewhere and count from now on. The rest is
        // what the folder still adds up to.
        let several = |table: &Table, row: u32| {
            table.flags[row as usize] == 0 && table.names_of[row as usize] > 1
        };
        for at in &all {
            if several(self, *at) {
                self.count_out(*at);
            }
        }
        if !several(self, row) {
            self.weigh(row, self.size[row as usize], false);
        }
        for at in &all {
            let at = *at as usize;
            self.flags[at] |= GONE;
            self.count[at] = 0;
            if at != row as usize {
                self.next[at] = NONE;
            }
            self.first[at] = NONE;
        }
        self.gone += all.len();
        self.changed = true;
    }

    /// Takes the rows that are gone out of the entries of `dir`.
    pub(super) fn drop_gone(&mut self, dir: u32) {
        if dir == NONE {
            return;
        }
        let entries: Vec<u32> = self.entries(dir).collect();
        let (mut last, mut kept) = (NONE, 0);
        self.first[dir as usize] = NONE;
        for entry in entries {
            let at = entry as usize;
            self.next[at] = NONE;
            // One that was moved has another folder now.
            if self.flags[at] & GONE != 0 || self.parent[at] != dir {
                continue;
            }
            match last {
                NONE => self.first[dir as usize] = entry,
                last => self.next[last as usize] = entry,
            }
            last = entry;
            kept += 1;
        }
        self.count[dir as usize] = kept;
    }

    /// Makes `row` say what the disk says of its name now: how large it
    /// is, when it was changed, how many names it has. A file's other
    /// names in the table are the same file, and say the same.
    pub(super) fn update(&mut self, row: u32, entry: &Read1) {
        let at = row as usize;
        if self.flags[at] != 0 {
            self.modified[at] = entry.modified;
            self.inode[at] = entry.inode;
            return;
        }
        let mut rows = match entry.names_of > 1 {
            true => self.linked.get(&entry.inode).cloned().unwrap_or_default(),
            false => Vec::new(),
        };
        if !rows.contains(&row) {
            rows.push(row);
        }
        for same in &rows {
            self.count_out(*same);
        }
        for same in &rows {
            let same = *same as usize;
            self.size[same] = entry.size;
            self.modified[same] = entry.modified;
            self.names_of[same] = entry.names_of;
            self.inode[same] = entry.inode;
        }
        for same in &rows {
            self.count_in(*same);
        }
    }

    /// When the folder of `row` was changed, as the disk says now.
    pub(super) fn touch(&mut self, row: u32, modified: i64) {
        self.modified[row as usize] = modified;
    }

    /// The folder `old` is now `entry` in the folder `dir`: a new row
    /// that has the entries `old` had. The row `old` is gone, and still
    /// among the entries of the folder it was in until
    /// [`Table::drop_gone`]. None when the table is full.
    pub(super) fn move_to(&mut self, old: u32, dir: u32, entry: &Read1) -> Option<u32> {
        if !self.room(entry.name.len()) || self.flags[old as usize] & (FOLDER | GONE) != FOLDER {
            return None;
        }
        let (was, new) = (old as usize, self.rows());
        self.weigh(old, self.size[was], false);
        self.push(entry, dir);
        self.next[new] = self.first[dir as usize];
        self.first[dir as usize] = new as u32;
        self.count[dir as usize] += 1;
        self.first[new] = self.first[was];
        self.count[new] = self.count[was];
        self.size[new] = self.size[was];
        let entries: Vec<u32> = self.entries(new as u32).collect();
        for entry in entries {
            self.parent[entry as usize] = new as u32;
        }
        self.weigh(new as u32, self.size[new], true);
        self.flags[was] |= GONE;
        self.first[was] = NONE;
        self.count[was] = 0;
        self.gone += 1;
        self.changed = true;
        Some(new as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Building, Index, entry_of};
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    /// `docs` with a letter and `tax/2026.csv`, and `notes.txt`.
    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/tax")).unwrap();
        fs::write(at.join("notes.txt"), "12345").unwrap();
        fs::write(at.join("docs/Letter.txt"), "Dear Anna").unwrap();
        fs::write(at.join("docs/tax/2026.csv"), "1,2,3").unwrap();
        dir
    }

    fn built(root: &Path) -> Index {
        Index::build(root, &Building::default()).unwrap()
    }

    /// What the disk says of `path` now, as the table keeps it.
    fn read(path: &Path) -> Read1 {
        let meta = fs::symlink_metadata(path).unwrap();
        let disks = [super::super::disk_of(&meta)];
        entry_of(
            path.parent().unwrap(),
            path.file_name().unwrap(),
            &meta,
            &disks,
        )
        .0
    }

    /// The table has the same names, sizes and folders as one that is
    /// built from the disk now.
    fn same_as_the_disk(index: &Index) {
        let fresh = built(index.root());
        let (table, fresh) = (index.table(), fresh.table());
        let listed = |table: &Table| {
            let mut all: Vec<_> = (0..table.rows() as u32)
                .filter(|row| table.flags[*row as usize] & GONE == 0)
                .map(|row| {
                    let at = row as usize;
                    let path = table.path(Path::new("/"), row);
                    (path, table.flags[at], table.size[at], table.count[at])
                })
                .collect();
            all.sort();
            all
        };
        assert_eq!(listed(&table), listed(&fresh));
        assert_eq!(table.rows() - table.gone, fresh.rows());
        // Each folder's entries are the rows that say they are in it.
        for dir in 0..table.rows() as u32 {
            if table.flags[dir as usize] & GONE != 0 {
                continue;
            }
            let entries: Vec<u32> = table.entries(dir).collect();
            assert_eq!(entries.len(), table.count[dir as usize] as usize);
            for entry in entries {
                assert_eq!(table.parent[entry as usize], dir);
                assert_eq!(table.flags[entry as usize] & GONE, 0);
            }
        }
        let mut linked: Vec<_> = table.linked.iter().map(|(k, v)| (*k, v.len())).collect();
        let mut fresh_linked: Vec<_> = fresh.linked.iter().map(|(k, v)| (*k, v.len())).collect();
        linked.sort();
        fresh_linked.sort();
        assert_eq!(linked, fresh_linked);
    }

    fn found(index: &Index, text: &str) -> usize {
        index.search(text, 100, &AtomicBool::new(false)).total
    }

    #[test]
    fn a_name_that_came_is_found_and_weighs_on_the_folders_above_it() {
        let dir = sample();
        let at = dir.path();
        let index = built(at);
        fs::write(at.join("docs/tax/2027.csv"), "1,2,3,4").unwrap();
        fs::create_dir(at.join("docs/new")).unwrap();
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let tax = table.find(at, &at.join("docs/tax")).unwrap();
            let docs = table.find(at, &at.join("docs")).unwrap();
            table
                .add(tax, &read(&at.join("docs/tax/2027.csv")))
                .unwrap();
            table.add(docs, &read(&at.join("docs/new"))).unwrap();
        }
        assert_eq!(found(&index, "2027"), 1);
        assert_eq!(index.len(), 8);
        let row = index.find(&at.join("docs/tax/2027.csv")).unwrap();
        assert_eq!(index.path(row), at.join("docs/tax/2027.csv"));
        assert_eq!(index.size(0), 5 + 9 + 5 + 7);
        assert_eq!(index.size(index.find(&at.join("docs")).unwrap()), 9 + 5 + 7);
        same_as_the_disk(&index);
    }

    #[test]
    fn a_folder_that_went_takes_all_under_it_along() {
        let dir = sample();
        let at = dir.path();
        let index = built(at);
        let row = index.find(&at.join("docs/tax/2026.csv")).unwrap();
        fs::remove_dir_all(at.join("docs")).unwrap();
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let docs = table.find(at, &at.join("docs")).unwrap();
            table.remove(docs);
            table.drop_gone(0);
        }
        assert_eq!(found(&index, "2026") + found(&index, "docs"), 0);
        assert_eq!(index.find(&at.join("docs/tax")), None);
        assert_eq!((index.len(), index.size(0)), (2, 5));
        // A row that was found before still says where it was.
        assert!(index.is_gone(row));
        assert_eq!(index.path(row), at.join("docs/tax/2026.csv"));
        same_as_the_disk(&index);
    }

    #[test]
    fn a_file_that_grew_weighs_more() {
        let dir = sample();
        let at = dir.path();
        let index = built(at);
        fs::write(at.join("docs/Letter.txt"), "Dear Anna, how are you?").unwrap();
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let row = table.find(at, &at.join("docs/Letter.txt")).unwrap();
            table.update(row, &read(&at.join("docs/Letter.txt")));
        }
        assert_eq!(index.size(0), 5 + 23 + 5);
        same_as_the_disk(&index);
    }

    #[test]
    fn a_folder_that_moved_keeps_what_is_under_it() {
        let dir = sample();
        let at = dir.path();
        let index = built(at);
        fs::create_dir(at.join("kept")).unwrap();
        fs::rename(at.join("docs"), at.join("kept/papers")).unwrap();
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let kept = table.add(0, &read(&at.join("kept"))).unwrap();
            let docs = table.find(at, &at.join("docs")).unwrap();
            let rows = table.rows();
            table
                .move_to(docs, kept, &read(&at.join("kept/papers")))
                .unwrap();
            // Only the folder itself has a new row.
            assert_eq!(table.rows(), rows + 1);
            table.drop_gone(0);
        }
        let row = index.find(&at.join("kept/papers/tax/2026.csv")).unwrap();
        assert_eq!(index.path(row), at.join("kept/papers/tax/2026.csv"));
        assert_eq!(index.find(&at.join("docs")), None);
        assert_eq!(index.size(index.find(&at.join("kept")).unwrap()), 9 + 5);
        assert_eq!(index.size(0), 5 + 9 + 5);
        same_as_the_disk(&index);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_several_names_counts_once_whichever_goes() {
        let dir = sample();
        let at = dir.path();
        fs::hard_link(at.join("notes.txt"), at.join("docs/same.txt")).unwrap();
        let index = built(at);
        assert_eq!(index.size(0), 5 + 9 + 5);
        // The name that was counted goes: the other one counts now.
        let first = index.table().linked.values().next().unwrap()[0];
        let gone = index.path(first);
        fs::remove_file(&gone).unwrap();
        let left = match gone == at.join("notes.txt") {
            true => at.join("docs/same.txt"),
            false => at.join("notes.txt"),
        };
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let dir = table.parent[first as usize];
            table.remove(first);
            table.drop_gone(dir);
            let row = table.find(at, &left).unwrap();
            table.update(row, &read(&left));
        }
        assert_eq!(index.size(0), 5 + 9 + 5);
        assert_eq!(index.other_names(&left), Some((Vec::new(), true)));
        same_as_the_disk(&index);
        // A third name, and all of them written to: each row says so,
        // and the bytes are counted once.
        fs::hard_link(&left, at.join("docs/tax/third.txt")).unwrap();
        fs::write(&left, "1234567").unwrap();
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let tax = table.find(at, &at.join("docs/tax")).unwrap();
            let row = table.find(at, &left).unwrap();
            table.update(row, &read(&left));
            table
                .add(tax, &read(&at.join("docs/tax/third.txt")))
                .unwrap();
        }
        assert_eq!(index.size(0), 7 + 9 + 5);
        let (others, all) = index.other_names(&left).unwrap();
        assert_eq!((others, all), (vec![at.join("docs/tax/third.txt")], true));
        same_as_the_disk(&index);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_added_as_a_link() {
        let dir = sample();
        let at = dir.path();
        let index = built(at);
        std::os::unix::fs::symlink(at.join("docs"), at.join("to-docs")).unwrap();
        let entry = read(&at.join("to-docs"));
        assert_eq!(entry.flags & super::super::LINK, super::super::LINK);
        index
            .change(&AtomicBool::new(false))
            .unwrap()
            .add(0, &entry)
            .unwrap();
        same_as_the_disk(&index);
    }

    #[test]
    fn a_table_that_changed_is_written_tidy_and_read_back() {
        let dir = sample();
        let at = dir.path();
        let index = built(at);
        fs::remove_dir_all(at.join("docs/tax")).unwrap();
        fs::write(at.join("docs/more.txt"), "more").unwrap();
        {
            let mut table = index.change(&AtomicBool::new(false)).unwrap();
            let docs = table.find(at, &at.join("docs")).unwrap();
            let tax = table.find(at, &at.join("docs/tax")).unwrap();
            table.remove(tax);
            table.drop_gone(docs);
            table.add(docs, &read(&at.join("docs/more.txt"))).unwrap();
        }
        let kept = tempfile::tempdir().unwrap();
        let file = kept.path().join("names.idx");
        index.save(&file).unwrap();
        let read = Index::load(&file).unwrap();
        assert_eq!(read.len(), index.len());
        assert_eq!(read.table().gone, 0);
        assert_eq!(found(&read, "more"), 1);
        assert_eq!(found(&read, "2026"), 0);
        same_as_the_disk(&read);
    }
}
