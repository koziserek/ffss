//! Looking through the rows of tables for what a [`Query`] asks: which
//! rows it holds for, which of them come first, and where in a name
//! what was typed is.
//!
//! - **Every row is asked in turn**, on every core, and nothing is kept
//!   beside the columns the table has. A row has its name looked at
//!   first, and the folders above it only when the name left a question
//!   open: a word that may be in the path, a folder to be under, or
//!   folders that are passed over.
//! - **The order is over all that was found**, not over the part that
//!   is given back ([`find`]): the largest of ten thousand files are
//!   the largest there are. Each thread keeps the first rows of its
//!   part of the table in the order asked for, and those are put
//!   together.
//! - **Without an order, the best fit is first.** A name that is the
//!   word comes before one that starts with it, that before a name
//!   with a word that starts with it, and that before one that has it
//!   somewhere inside; a word found only in a folder above counts as
//!   further still. Among names that fit as well, what was changed
//!   last is first.
//! - **When next to nothing was found**, the rows are looked through
//!   once more for names that are close to a word (`close.rs`). Those
//!   come after what was found as it was typed, and are marked.

use super::close;
use super::fold::{fold_into, folded_with_places};
use super::query::{Query, Test, could_be_close, ending, fits};
use super::{FOLDER, Found, GONE, Index, NONE, Table};
use memchr::memmem::Finder;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// A column that what was found can be ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Name,
    /// The folder a file is in, and the name within a folder.
    Folder,
    /// The bytes of a file. Folders, which have none here, are the
    /// smallest.
    Size,
    /// When it was last changed.
    Changed,
}

/// The order of what was found: what by, and which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub by: By,
    pub descending: bool,
}

/// How much of what is found is given back, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    /// The order. None is the best fit first.
    pub order: Option<Order>,
    /// The most rows to give back.
    pub at_most: usize,
    /// Whether names that are only close to a word are looked for when
    /// next to nothing was found.
    pub close: bool,
}

/// A row that was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// Which of the tables it is in.
    pub table: usize,
    pub row: u32,
    /// Whether its name is only close to what was typed.
    pub close: bool,
}

/// What [`find`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hits {
    /// The rows in the order asked for, no more than were asked for:
    /// first those found as it was typed, then the close ones.
    pub hits: Vec<Hit>,
    /// How many were found in all as it was typed.
    pub total: usize,
    /// How many have a name that is only close to it.
    pub close: usize,
    /// How many more are in folders that the query passes over.
    pub skipped: usize,
}

/// With fewer found than this, names that are close are looked for.
const FEW: usize = 10;
/// The most close names that are given back.
const CLOSE_SHOWN: usize = 200;

/// How well a word fits a name: the lower, the better.
const WHOLE: u32 = 0;
const START: u32 = 1;
const WORD: u32 = 2;
const INSIDE: u32 = 3;
/// A word that is in the name of a folder above.
const ABOVE: u32 = 6;

/// The rows of `tables` that `query` holds for. It ends early, with
/// what it has, when `stop` is set.
pub fn find(tables: &[&Index], query: &Query, want: Want, stop: &AtomicBool) -> Hits {
    let mut all = Hits::default();
    if query.is_empty() {
        return all;
    }
    let sorting = match want.order {
        Some(order) => Sorting::By(order),
        None => Sorting::Fit,
    };
    let pass = |close: bool, at_most: usize, all: &mut Hits| {
        let mut kept: Vec<(usize, Kept)> = Vec::new();
        let (mut total, mut skipped) = (0, 0);
        for (number, index) in tables.iter().enumerate() {
            // Held for this one look through the rows.
            let table = index.table();
            let part = table.look(&index.root, query, sorting, at_most, close, stop);
            total += part.total;
            skipped += part.skipped;
            kept.extend(part.kept.into_iter().map(|kept| (number, kept)));
        }
        kept.sort_by(|a, b| {
            sorting
                .compare(&a.1, &b.1)
                .then_with(|| (a.0, a.1.row).cmp(&(b.0, b.1.row)))
        });
        kept.truncate(at_most);
        all.hits.extend(kept.into_iter().map(|(table, kept)| Hit {
            table,
            row: kept.row,
            close,
        }));
        (total, skipped)
    };
    (all.total, all.skipped) = pass(false, want.at_most, &mut all);
    if want.close && all.total < FEW && query.may_be_close() && !stop.load(Relaxed) {
        let room = (want.at_most - all.hits.len()).min(CLOSE_SHOWN);
        (all.close, _) = pass(true, room, &mut all);
    }
    all
}

impl Index {
    /// The rows that `query` asks for: at most `at_most` of them, those
    /// nearest the root first, and how many there are in all. It ends
    /// early, with what it has, when `stop` is set.
    pub fn matching(&self, query: &Query, at_most: usize, stop: &AtomicBool) -> Found {
        if query.is_empty() {
            return Found::default();
        }
        // Held for this one look through the rows.
        let table = self.table();
        let part = table.look(&self.root, query, Sorting::Rows, at_most, false, stop);
        Found {
            rows: part.kept.into_iter().map(|kept| kept.row).collect(),
            total: part.total,
        }
    }

    /// The rows whose name contains every word of `text`, whatever the
    /// case: at most `at_most` of them, and how many there are in all.
    /// It ends early, with what it has, when `stop` is set.
    pub fn search(&self, text: &str, at_most: usize, stop: &AtomicBool) -> Found {
        self.matching(&Query::words(text), at_most, stop)
    }
}

impl Query {
    /// Where in `name` what was typed is: the parts of it that a row of
    /// what was found shows marked. They are in the order of the name
    /// and do not lie over one another.
    pub fn marks(&self, name: &str) -> Vec<Range<usize>> {
        let (folded, places) = folded_with_places(name);
        let written = name.is_ascii().then_some(name.as_bytes());
        // A part of the folded name, as a part of the name itself.
        let shown = |part: Range<usize>| {
            let last = places[part.end - 1];
            let letter = name[last..].chars().next().map_or(0, char::len_utf8);
            places[part.start]..last + letter
        };
        let mut marks: Vec<Range<usize>> = Vec::new();
        let tests = (self.terms.iter())
            .filter(|term| !term.not)
            .flat_map(|term| &term.any);
        for test in tests {
            match test {
                Test::Word { text, as_typed } if !text.is_empty() => {
                    let before = marks.len();
                    let finder = Finder::new(text);
                    let found = finder.find_iter(&folded);
                    marks.extend(found.map(|at| shown(at..at + text.len())));
                    if marks.len() > before || *as_typed || !could_be_close(text) {
                        continue;
                    }
                    let most = close::slips_allowed(text);
                    if let Some(part) = close::slipped_part(text, &folded, most) {
                        marks.push(shown(part));
                    } else if let Some(at) = close::starts(text, &folded, written) {
                        let letters = at[..text.len()].iter().map(|at| usize::from(*at));
                        marks.extend(letters.map(|at| shown(at..at + 1)));
                    }
                }
                Test::Regex(regex) => {
                    let found = regex.find(name.as_bytes()).map(|found| found.range());
                    marks.extend(found.filter(|part| {
                        !part.is_empty()
                            && name.is_char_boundary(part.start)
                            && name.is_char_boundary(part.end)
                    }));
                }
                _ => {}
            }
        }
        // One after the other, and what touches is one mark.
        marks.retain(|mark| !mark.is_empty());
        marks.sort_by_key(|mark| (mark.start, mark.end));
        let mut apart: Vec<Range<usize>> = Vec::with_capacity(marks.len());
        for mark in marks {
            match apart.last_mut() {
                Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
                _ => apart.push(mark),
            }
        }
        apart
    }
}

/// The order rows are kept in while they are looked through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sorting {
    /// As they lie in the table: those nearest the root first.
    Rows,
    /// The best fit first, and among those what was changed last.
    Fit,
    By(Order),
}

impl Sorting {
    /// Which of two rows comes first, as far as their keys say.
    fn compare(self, a: &Kept, b: &Kept) -> std::cmp::Ordering {
        self.compare_keys(&a.key, &b.key)
    }

    fn compare_keys(self, a: &[u8], b: &[u8]) -> std::cmp::Ordering {
        match self {
            Sorting::By(order) if order.descending => b.cmp(a),
            _ => a.cmp(b),
        }
    }
}

/// A row that was found, with what it is ordered by: bytes that compare
/// the way the order asks.
#[derive(Debug, Clone, Default)]
struct Kept {
    key: Vec<u8>,
    row: u32,
}

/// What one look through a table, or a part of one, found.
#[derive(Debug, Default)]
struct Looked {
    /// The first rows in the order asked for.
    kept: Vec<Kept>,
    total: usize,
    skipped: usize,
}

/// The first rows of many in an order, without keeping the others.
struct First {
    sorting: Sorting,
    at_most: usize,
    kept: Vec<Kept>,
    /// The last of those that are kept for sure: what comes after it is
    /// not taken in at all.
    last: Option<Kept>,
}

impl First {
    fn before(&self, key: &[u8], row: u32, other: &Kept) -> bool {
        (self.sorting.compare_keys(key, &other.key))
            .then(row.cmp(&other.row))
            .is_lt()
    }

    fn offer(&mut self, key: &[u8], row: u32) {
        if self.at_most == 0 {
            return;
        }
        if let Some(last) = &self.last
            && !self.before(key, row, last)
        {
            return;
        }
        self.kept.push(Kept {
            key: key.to_vec(),
            row,
        });
        // Tidied when there are twice as many as are wanted, so that
        // each row costs little.
        if self.kept.len() >= self.at_most.saturating_mul(2).max(64) {
            self.tidy();
        }
    }

    /// Lets go of all but the first `at_most`.
    fn tidy(&mut self) {
        if self.kept.len() <= self.at_most {
            return;
        }
        let sorting = self.sorting;
        let order = |a: &Kept, b: &Kept| sorting.compare(a, b).then(a.row.cmp(&b.row));
        let (_, last, _) = self.kept.select_nth_unstable_by(self.at_most - 1, order);
        self.last = Some(last.clone());
        self.kept.truncate(self.at_most);
    }
}

/// What the folder a query is kept under is in one table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Under {
    /// Above the whole table, or not asked for.
    All,
    Row(u32),
    /// Not in this table.
    Nowhere,
}

/// What a row is to a query.
enum Fit {
    No,
    /// It holds, but the row is in a folder that is passed over.
    Skipped,
    /// It holds: how well, the lower the better.
    Yes(u32),
}

/// What is worked out of one row while it is looked at, in buffers kept
/// from row to row.
#[derive(Default)]
struct Scratch {
    /// The name without marks, when it has letters with marks.
    folded: Vec<u8>,
    /// The same of a folder above.
    other: Vec<u8>,
    /// The rows of the folders above, the nearest first, and not the
    /// root.
    above: Vec<u32>,
    /// The path as a search has it.
    path: Vec<u8>,
    key: Vec<u8>,
    /// The folder the key of the last row was made for, and its part of
    /// the key: rows of one folder lie side by side.
    dir: Option<(u32, Vec<u8>)>,
}

/// One look through a table.
struct Looking<'a> {
    table: &'a Table,
    root: &'a Path,
    /// The root as a search has paths, with a `/` at its end.
    root_folded: Vec<u8>,
    query: &'a Query,
    /// What looks for the text of each test that has one.
    finders: Vec<Vec<Option<Finder<'a>>>>,
    under: Under,
    /// Whether names that are only close to a word are what is looked
    /// for.
    close: bool,
}

impl Table {
    /// The rows that `query` holds for, in the table of `root`: the
    /// first `at_most` in the order of `sorting`. With `close`, those
    /// whose name is only close to a word of it.
    fn look(
        &self,
        root: &Path,
        query: &Query,
        sorting: Sorting,
        at_most: usize,
        close: bool,
        stop: &AtomicBool,
    ) -> Looked {
        let under = match &query.under {
            None => Under::All,
            Some(dir) => {
                let dir = crate::host::system_of(dir);
                match root.starts_with(&dir) {
                    true => Under::All,
                    false => (self.find(root, &dir)).map_or(Under::Nowhere, Under::Row),
                }
            }
        };
        if under == Under::Nowhere {
            return Looked::default();
        }
        let text_of = |test: &'_ Test| match test {
            Test::Word { text, .. } | Test::Path(text) => Some(Finder::new(text).into_owned()),
            _ => None,
        };
        let shown = crate::host::shown_at(root);
        let mut root_folded = super::fold::folded(&shown.to_string_lossy().replace('\\', "/"));
        if root_folded.last() != Some(&b'/') {
            root_folded.push(b'/');
        }
        let looking = Looking {
            table: self,
            root,
            root_folded,
            query,
            finders: (query.terms.iter())
                .map(|term| term.any.iter().map(text_of).collect())
                .collect(),
            under,
            close,
        };
        let part = |from: usize, to: usize| {
            let mut scratch = Scratch::default();
            let mut first = First {
                sorting,
                at_most,
                kept: Vec::new(),
                last: None,
            };
            let mut looked = Looked::default();
            for row in from..to {
                // Asked now and then, so that it can be stopped.
                if (row - from).is_multiple_of(4096) && stop.load(Relaxed) {
                    break;
                }
                let fit = match looking.fit(row, &mut scratch) {
                    Fit::No => continue,
                    Fit::Skipped => {
                        looked.skipped += 1;
                        continue;
                    }
                    Fit::Yes(fit) => fit,
                };
                looked.total += 1;
                if sorting == Sorting::Rows {
                    if looked.kept.len() < at_most {
                        looked.kept.push(Kept {
                            key: Vec::new(),
                            row: row as u32,
                        });
                    }
                    continue;
                }
                looking.key(row, fit, sorting, &mut scratch);
                first.offer(&scratch.key, row as u32);
            }
            if sorting != Sorting::Rows {
                first.tidy();
                looked.kept = first.kept;
            }
            looked
        };
        // The root has no name and is not looked for.
        let rows = self.rows();
        let parts = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
        // Not worth a thread for less than some ten thousand names.
        let parts = parts.min(rows / (1 << 14) + 1);
        let looked: Vec<Looked> = match parts {
            0 | 1 => vec![part(1.min(rows), rows)],
            parts => std::thread::scope(|scope| {
                let part = &part;
                let running: Vec<_> = (0..parts)
                    .map(|i| {
                        let (from, to) = (rows * i / parts, rows * (i + 1) / parts);
                        scope.spawn(move || part(from.max(1), to))
                    })
                    .collect();
                (running.into_iter())
                    .map(|part| part.join().unwrap_or_default())
                    .collect()
            }),
        };
        let mut all = Looked::default();
        for some in looked {
            all.total += some.total;
            all.skipped += some.skipped;
            all.kept.extend(some.kept);
        }
        if sorting != Sorting::Rows {
            (all.kept).sort_by(|a, b| sorting.compare(a, b).then(a.row.cmp(&b.row)));
        }
        all.kept.truncate(at_most);
        all
    }
}

impl Looking<'_> {
    /// Fills `above` with the rows of the folders above `row`.
    fn climb(&self, row: usize, above: &mut Vec<u32>) {
        above.clear();
        let mut at = self.table.parent[row];
        // Not more steps than a path has parts, whatever the rows say.
        while at != NONE && at != 0 && above.len() < 4096 {
            above.push(at);
            at = self.table.parent[at as usize];
        }
    }

    /// The name of a row as a search has it: in lower case, and folded
    /// into `to` when it has letters with marks.
    fn name<'b>(&'b self, row: usize, to: &'b mut Vec<u8>) -> &'b [u8] {
        let table = self.table;
        let lower = &table.lower[table.name_at[row] as usize..table.name_at[row + 1] as usize];
        match lower.is_ascii() {
            true => lower,
            false => {
                fold_into(lower, to);
                to
            }
        }
    }

    /// Whether `query` holds for a row, and how well.
    fn fit(&self, row: usize, scratch: &mut Scratch) -> Fit {
        let table = self.table;
        let flags = table.flags[row];
        // Not a name that is on the disk no longer.
        if flags & GONE != 0 {
            return Fit::No;
        }
        let folder = flags & FOLDER != 0;
        let Scratch {
            folded,
            other,
            above,
            path,
            ..
        } = scratch;
        let span = table.name_at[row] as usize..table.name_at[row + 1] as usize;
        let written = &table.names[span.clone()];
        let plain = table.lower[span].is_ascii();
        let name = self.name(row, folded);
        // Where capital letters are says where words start, when the
        // name as it is written is as long as the one searched.
        let cased = plain.then_some(written);
        let (mut climbed, mut pathed) = (false, false);
        // How well it fits, and how many terms hold by the name itself,
        // by a name that is only close, and by a folder above.
        let (mut fit, mut own, mut nearly, mut higher) = (0u32, 0usize, 0usize, 0usize);
        for (term, finders) in self.query.terms.iter().zip(&self.finders) {
            // The best of the choices that hold, and how it holds.
            let mut best: Option<(u32, Held)> = None;
            for (test, finder) in term.any.iter().zip(finders) {
                let held = match (test, finder) {
                    (Test::Word { text, as_typed }, Some(finder)) => {
                        match word_fit(finder, text, name, cased) {
                            Some(fit) => Some((fit, Held::Own)),
                            None if term.not => None,
                            None => {
                                if !climbed {
                                    self.climb(row, above);
                                    climbed = true;
                                }
                                let is_above = above.iter().any(|folder| {
                                    finder.find(self.name(*folder as usize, other)).is_some()
                                });
                                match is_above {
                                    true => Some((ABOVE, Held::Above)),
                                    false if self.close && !as_typed => {
                                        close_fit(text, name, cased).map(|fit| (fit, Held::Nearly))
                                    }
                                    false => None,
                                }
                            }
                        }
                    }
                    (Test::Path(_), Some(finder)) => {
                        if !climbed {
                            self.climb(row, above);
                            climbed = true;
                        }
                        if !pathed {
                            path.clear();
                            path.extend_from_slice(&self.root_folded);
                            for folder in above.iter().rev() {
                                let part = self.name(*folder as usize, other);
                                path.extend_from_slice(part);
                                path.push(b'/');
                            }
                            path.extend_from_slice(name);
                            pathed = true;
                        }
                        finder.find(path).map(|_| (WHOLE, Held::Limit))
                    }
                    (Test::Pattern(pattern), _) => {
                        fits(pattern, name).then_some((WHOLE, Held::Own))
                    }
                    (Test::Regex(regex), _) => {
                        regex.is_match(written).then_some((WHOLE, Held::Own))
                    }
                    (Test::Folder(wanted), _) => {
                        (*wanted == folder).then_some((WHOLE, Held::Limit))
                    }
                    (Test::Size(from, to), _) => {
                        let size = table.size[row];
                        (!folder && size >= *from && size <= *to).then_some((WHOLE, Held::Limit))
                    }
                    (Test::Date(from, to), _) => {
                        let at = table.modified[row];
                        (at >= *from && at < *to).then_some((WHOLE, Held::Limit))
                    }
                    (Test::Endings(endings), _) => (ending(name).filter(|_| !folder))
                        .is_some_and(|ending| endings.iter().any(|one| one == ending))
                        .then_some((WHOLE, Held::Limit)),
                    (Test::Word { .. } | Test::Path(_), None) => None,
                };
                let Some(held) = held else {
                    continue;
                };
                if best.is_none_or(|best| held.0 < best.0) {
                    best = Some(held);
                }
                // Nothing fits better, and one is enough to say no.
                if held.0 == WHOLE || term.not {
                    break;
                }
            }
            match (term.not, best) {
                (true, None) => {}
                (false, Some((how, held))) => {
                    fit += how;
                    match held {
                        Held::Own => own += 1,
                        Held::Nearly => nearly += 1,
                        Held::Above => higher += 1,
                        Held::Limit => {}
                    }
                }
                _ => return Fit::No,
            }
        }
        // A word in a folder above says something only with something
        // else found in the name itself: `tax` alone is not everything
        // that is in the folder `tax`.
        if higher > 0 && own + nearly == 0 {
            return Fit::No;
        }
        // What was found as it was typed is not found again as close.
        if self.close != (nearly > 0) {
            return Fit::No;
        }
        if let Under::Row(dir) = self.under {
            if !climbed {
                self.climb(row, above);
                climbed = true;
            }
            if !above.contains(&dir) {
                return Fit::No;
            }
        }
        if !self.query.skip.is_empty() {
            if !climbed {
                self.climb(row, above);
            }
            let skipped = above.iter().any(|folder| {
                let name = self.name(*folder as usize, other);
                self.query.skip.iter().any(|skip| skip == name)
            });
            if skipped {
                return Fit::Skipped;
            }
        }
        Fit::Yes(fit)
    }

    /// Writes what a row is ordered by into `scratch.key`.
    fn key(&self, row: usize, fit: u32, sorting: Sorting, scratch: &mut Scratch) {
        let table = self.table;
        let key = &mut scratch.key;
        key.clear();
        // A date as bytes that compare as the dates do.
        let date = |at: i64| (at as u64 ^ (1 << 63)).to_be_bytes();
        let name = |row: usize, key: &mut Vec<u8>| {
            let name = table.name_bytes(row as u32);
            crate::list::push_name_key(&String::from_utf8_lossy(name), key);
        };
        match sorting {
            Sorting::Rows => {}
            Sorting::Fit => {
                key.extend_from_slice(&fit.to_be_bytes());
                // What was changed last is first.
                key.extend(date(table.modified[row]).map(|byte| !byte));
            }
            Sorting::By(Order { by: By::Name, .. }) => name(row, key),
            Sorting::By(Order { by: By::Folder, .. }) => {
                let dir = table.parent[row];
                if scratch.dir.as_ref().is_none_or(|(of, _)| *of != dir) {
                    let path = crate::host::shown_at(&table.path(self.root, dir));
                    let mut dir_key = Vec::new();
                    crate::list::push_name_key(&path.to_string_lossy(), &mut dir_key);
                    // No key has a nul at its start, so a folder comes
                    // before the folders whose path goes on from its.
                    dir_key.push(0);
                    scratch.dir = Some((dir, dir_key));
                }
                if let Some((_, dir)) = &scratch.dir {
                    key.extend_from_slice(dir);
                }
                name(row, key);
            }
            Sorting::By(Order { by: By::Size, .. }) => match table.flags[row] & FOLDER != 0 {
                true => key.push(0),
                false => {
                    key.push(1);
                    key.extend_from_slice(&table.size[row].to_be_bytes());
                }
            },
            Sorting::By(Order {
                by: By::Changed, ..
            }) => key.extend_from_slice(&date(table.modified[row])),
        }
    }
}

/// How a term holds for a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// By the name of the row itself.
    Own,
    /// By something else of the row: its size, its date, its kind, its
    /// path.
    Limit,
    /// By a word that is in the name of a folder above.
    Above,
    /// By a name that is only close to a word.
    Nearly,
}

/// How well `word` fits the name it is in, or none when it is not in
/// it. `cased` is the name as it is written, when it is as long.
fn word_fit(finder: &Finder<'_>, word: &[u8], name: &[u8], cased: Option<&[u8]>) -> Option<u32> {
    let mut fit = None;
    for at in finder.find_iter(name) {
        if at == 0 {
            // The whole name, or all of it before its ending.
            let rest = &name[word.len()..];
            let whole =
                rest.is_empty() || (rest[0] == b'.' && memchr::memchr(b'.', &rest[1..]).is_none());
            return Some(if whole { WHOLE } else { START });
        }
        if close::starts_word(name, cased, at) {
            return Some(WORD);
        }
        fit = Some(INSIDE);
    }
    fit
}

/// How well a name fits a word it is only close to (`close.rs`), or
/// none when it is not.
fn close_fit(word: &[u8], name: &[u8], cased: Option<&[u8]>) -> Option<u32> {
    if !could_be_close(word) {
        return None;
    }
    let most = close::slips_allowed(word);
    if most > 0
        && let Some((slips, _)) = close::slips(word, name, most)
    {
        return Some(20 * u32::from(slips));
    }
    close::starts(word, name, cased).map(|_| 30)
}
