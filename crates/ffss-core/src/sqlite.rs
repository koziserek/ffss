//! A database file of SQLite read without SQLite: its tables row by
//! row, for the photo libraries of digiKam and Apple Photos that the
//! Relations pane reads (`relations/library.rs`). It is written from
//! the description of the file format at <https://sqlite.org/fileformat2.html>.
//!
//! - **Nothing is written, and nothing is locked.** The database and
//!   its write-ahead log (`-wal`) are read into memory at once, and only
//!   that copy is looked at, so the program that owns the library can
//!   go on writing. A copy taken while it wrote can be torn: then
//!   something in it does not add up, which is an error here ([`Bad`]),
//!   and the caller reads it again a moment later.
//! - **The log counts.** A database in WAL mode, as Apple Photos keeps
//!   its own, has its latest changes in the `-wal` file. The pages of
//!   every transaction that was committed there, and whose checksums
//!   hold, are taken in place of those of the database file.
//! - **Only tables with a row id** are read, which is all that the
//!   libraries use. Their columns are named from the `CREATE TABLE` of
//!   the schema; a column that is the row id (`INTEGER PRIMARY KEY`)
//!   gets the row id, and one added after a row was written is `Null`
//!   in that row.
//! - **A damaged file cannot make it loop or run out of memory**: each
//!   page is gone through once at most for a table, the depth of a tree
//!   is limited, and every length is held against what is there.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A value of a column.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    pub fn int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Real(r) => Some(*r as i64),
            Value::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn real(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Real(r) => Some(*r),
            Value::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// What does not add up in a database file: one that is not SQLite's,
/// is damaged, or was copied while it was written.
#[derive(Debug, Clone, PartialEq)]
pub struct Bad(pub String);

impl std::fmt::Display for Bad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn bad<T>(what: impl Into<String>) -> Result<T, Bad> {
    Err(Bad(what.into()))
}

/// How deep a tree of pages goes at most. SQLite's are rarely past 6.
const DEEPEST: usize = 40;

/// A table as the schema has it.
#[derive(Debug, Clone)]
pub struct Table {
    pub name: String,
    /// The names of its columns, in their order.
    pub columns: Vec<String>,
    /// The column that is the row id, where there is one.
    rowid: Option<usize>,
    root: u32,
}

impl Table {
    /// The place of the column `name`, whatever its case.
    pub fn column(&self, name: &str) -> Option<usize> {
        (self.columns.iter()).position(|c| c.eq_ignore_ascii_case(name))
    }
}

/// A database, read into memory.
pub struct Db {
    pages: Vec<u8>,
    /// Pages that the log has newer than the file: page number to where
    /// its bytes start in `log`.
    newer: HashMap<u32, usize>,
    log: Vec<u8>,
    page_size: usize,
    /// The bytes of a page that hold cells: the page less what is
    /// reserved at its end.
    usable: usize,
    count: u32,
    encoding: u32,
    tables: Vec<Table>,
}

impl Db {
    /// Reads the database at `path`, and its log beside it if there is
    /// one.
    pub fn open(path: &Path) -> std::io::Result<Result<Db, Bad>> {
        let pages = std::fs::read(path)?;
        let wal = PathBuf::from(format!("{}-wal", path.display()));
        let log = std::fs::read(wal).unwrap_or_default();
        Ok(Db::from_bytes(pages, log))
    }

    /// A database from the bytes of its file and of its log, which may
    /// be empty.
    pub fn from_bytes(pages: Vec<u8>, log: Vec<u8>) -> Result<Db, Bad> {
        if pages.len() < 100 || &pages[..16] != b"SQLite format 3\0" {
            return bad("it is not a database of SQLite");
        }
        let page_size = match u16::from_be_bytes([pages[16], pages[17]]) {
            1 => 65_536,
            n if n >= 512 && n.is_power_of_two() => n as usize,
            _ => return bad("its page size is not one SQLite uses"),
        };
        let reserved = pages[20] as usize;
        if reserved >= page_size - 480 {
            return bad("too much of each page is reserved");
        }
        let encoding = u32::from_be_bytes([pages[56], pages[57], pages[58], pages[59]]);
        let mut db = Db {
            count: (pages.len() / page_size) as u32,
            pages,
            newer: HashMap::new(),
            log: Vec::new(),
            page_size,
            usable: page_size - reserved,
            encoding,
            tables: Vec::new(),
        };
        db.take_log(log)?;
        db.tables = db.read_schema()?;
        Ok(db)
    }

    /// Takes in the transactions committed in the log `log`.
    fn take_log(&mut self, log: Vec<u8>) -> Result<(), Bad> {
        if log.len() < 32 {
            return Ok(());
        }
        let be = |at: usize| u32::from_be_bytes([log[at], log[at + 1], log[at + 2], log[at + 3]]);
        let magic = be(0);
        if magic & !1 != 0x377f_0682 {
            // A log that is not one is not used: SQLite does the same.
            return Ok(());
        }
        let big_endian = magic & 1 == 1;
        if be(8) as usize != self.page_size {
            return Ok(());
        }
        let (salt1, salt2) = (be(16), be(20));
        let mut sums = checksum(&log[..24], (0, 0), big_endian);
        if (sums.0, sums.1) != (be(24), be(28)) {
            return Ok(());
        }
        let frame = 24 + self.page_size;
        let mut at = 32;
        let mut pending: Vec<(u32, usize)> = Vec::new();
        let mut size = self.count;
        while at + frame <= log.len() {
            let page = be(at);
            let commit = be(at + 4);
            if (be(at + 8), be(at + 12)) != (salt1, salt2) || page == 0 {
                break;
            }
            sums = checksum(&log[at..at + 8], sums, big_endian);
            sums = checksum(&log[at + 24..at + frame], sums, big_endian);
            if (sums.0, sums.1) != (be(at + 16), be(at + 20)) {
                break;
            }
            pending.push((page, at + 24));
            if commit != 0 {
                for (page, start) in pending.drain(..) {
                    self.newer.insert(page, start);
                }
                size = commit;
            }
            at += frame;
        }
        self.count = size;
        self.log = log;
        Ok(())
    }

    /// The bytes of page `number`, counted from 1.
    fn page(&self, number: u32) -> Result<&[u8], Bad> {
        if number == 0 || number > self.count {
            return bad(format!("it names a page that is not there ({number})"));
        }
        if let Some(start) = self.newer.get(&number) {
            return Ok(&self.log[*start..*start + self.page_size]);
        }
        let start = (number as usize - 1) * self.page_size;
        match self.pages.get(start..start + self.page_size) {
            Some(page) => Ok(page),
            None => bad("it is shorter than it says"),
        }
    }

    /// The tables of the database.
    pub fn tables(&self) -> &[Table] {
        &self.tables
    }

    /// The table `name`, whatever its case.
    pub fn table(&self, name: &str) -> Option<&Table> {
        (self.tables.iter()).find(|t| t.name.eq_ignore_ascii_case(name))
    }

    fn read_schema(&self) -> Result<Vec<Table>, Bad> {
        let mut tables = Vec::new();
        let mut rows = Vec::new();
        self.walk(1, &mut HashSet::new(), 0, &mut |_, row| rows.push(row))?;
        for row in rows {
            let text = |at: usize| row.get(at).and_then(Value::text).unwrap_or("");
            if text(0) != "table" {
                continue;
            }
            let root = row.get(3).and_then(Value::int).unwrap_or(0);
            let sql = text(4);
            let upper = sql.to_ascii_uppercase();
            if root <= 0 || upper.contains("WITHOUT ROWID") || upper.starts_with("CREATE VIRTUAL") {
                continue;
            }
            let (columns, rowid) = columns_of(sql);
            tables.push(Table {
                name: text(1).to_owned(),
                columns,
                rowid,
                root: root as u32,
            });
        }
        Ok(tables)
    }

    /// Every row of `table`, each with a value for each column.
    pub fn rows(&self, table: &Table) -> Result<Vec<Vec<Value>>, Bad> {
        let mut rows = Vec::new();
        let width = table.columns.len();
        self.walk(table.root, &mut HashSet::new(), 0, &mut |rowid, mut row| {
            row.resize(width.max(row.len()), Value::Null);
            row.truncate(width.max(1));
            if let Some(at) = table.rowid
                && let Some(value) = row.get_mut(at)
                && *value == Value::Null
            {
                *value = Value::Int(rowid);
            }
            rows.push(row);
        })?;
        Ok(rows)
    }

    /// Goes through the tree of a table from page `number`, giving each
    /// row with its row id.
    fn walk(
        &self,
        number: u32,
        seen: &mut HashSet<u32>,
        depth: usize,
        each: &mut dyn FnMut(i64, Vec<Value>),
    ) -> Result<(), Bad> {
        if depth > DEEPEST || !seen.insert(number) {
            return bad("its tree of pages goes round");
        }
        let page = self.page(number)?;
        let head = if number == 1 { 100 } else { 0 };
        let kind = *page.get(head).ok_or(Bad("a page is empty".into()))?;
        let cells = u16::from_be_bytes([page[head + 3], page[head + 4]]) as usize;
        let header = match kind {
            0x0d => 8,
            0x05 => 12,
            _ => return bad(format!("a page of a table is of kind {kind}")),
        };
        let pointers = head + header;
        if pointers + cells * 2 > self.usable {
            return bad("a page says it holds more than fits");
        }
        for cell in 0..cells {
            let at = u16::from_be_bytes([page[pointers + cell * 2], page[pointers + cell * 2 + 1]])
                as usize;
            if at >= self.usable {
                return bad("a cell lies outside its page");
            }
            match kind {
                0x05 => {
                    let child = u32_at(page, at)?;
                    self.walk(child, seen, depth + 1, each)?;
                }
                _ => {
                    let (length, used) = varint(page, at)?;
                    let (rowid, used2) = varint(page, at + used)?;
                    let payload = self.payload(page, at + used + used2, length as usize)?;
                    each(rowid as i64, self.record(&payload)?);
                }
            }
        }
        if kind == 0x05 {
            let right = u32_at(page, head + 8)?;
            self.walk(right, seen, depth + 1, each)?;
        }
        Ok(())
    }

    /// The `length` bytes of a cell's payload that starts at `at` of
    /// `page`, with those that went on to overflow pages.
    fn payload(&self, page: &[u8], at: usize, length: usize) -> Result<Vec<u8>, Bad> {
        let usable = self.usable;
        let most = usable - 35;
        if length <= most {
            return match page.get(at..at + length) {
                Some(bytes) => Ok(bytes.to_vec()),
                None => bad("a cell runs past its page"),
            };
        }
        let least = (usable - 12) * 32 / 255 - 23;
        let k = least + (length - least) % (usable - 4);
        let local = if k <= most { k } else { least };
        let mut bytes = Vec::with_capacity(length.min(64 << 20));
        bytes.extend_from_slice(
            page.get(at..at + local)
                .ok_or(Bad("a cell runs past its page".into()))?,
        );
        let mut next = u32_at(page, at + local)?;
        let mut seen = HashSet::new();
        while bytes.len() < length {
            if next == 0 || !seen.insert(next) {
                return bad("a value's overflow pages end too soon or go round");
            }
            let over = self.page(next)?;
            next = u32_at(over, 0)?;
            let take = (length - bytes.len()).min(usable - 4);
            bytes.extend_from_slice(&over[4..4 + take]);
        }
        Ok(bytes)
    }

    /// The values of a record.
    fn record(&self, payload: &[u8]) -> Result<Vec<Value>, Bad> {
        let (header, mut at) = varint(payload, 0)?;
        let header = header as usize;
        if header > payload.len() {
            return bad("a record's header runs past it");
        }
        let mut types = Vec::new();
        while at < header {
            let (kind, used) = varint(payload, at)?;
            types.push(kind);
            at += used;
        }
        let mut body = header;
        let mut values = Vec::with_capacity(types.len());
        for kind in types {
            let size = match kind {
                0 | 8 | 9 => 0,
                1..=4 => kind as usize,
                5 => 6,
                6 | 7 => 8,
                10 | 11 => return bad("a record holds a type kept for SQLite's own use"),
                n => ((n - 12) / 2) as usize,
            };
            let bytes = payload
                .get(body..body + size)
                .ok_or(Bad("a record's values run past it".into()))?;
            body += size;
            values.push(match kind {
                0 => Value::Null,
                1..=6 => {
                    let mut n: i64 = if bytes[0] & 0x80 != 0 { -1 } else { 0 };
                    for b in bytes {
                        n = (n << 8) | i64::from(*b);
                    }
                    Value::Int(n)
                }
                7 => Value::Real(f64::from_be_bytes(bytes.try_into().unwrap_or([0; 8]))),
                8 => Value::Int(0),
                9 => Value::Int(1),
                n if n % 2 == 0 => Value::Blob(bytes.to_vec()),
                _ => Value::Text(self.decode(bytes)),
            });
        }
        Ok(values)
    }

    fn decode(&self, bytes: &[u8]) -> String {
        match self.encoding {
            2 | 3 => {
                let (pairs, _) = bytes.as_chunks::<2>();
                let units: Vec<u16> = (pairs.iter())
                    .map(|p| match self.encoding {
                        2 => u16::from_le_bytes(*p),
                        _ => u16::from_be_bytes(*p),
                    })
                    .collect();
                String::from_utf16_lossy(&units)
            }
            _ => String::from_utf8_lossy(bytes).into_owned(),
        }
    }
}

/// The checksum of a log, carried on from `sums` over `bytes`.
fn checksum(bytes: &[u8], sums: (u32, u32), big_endian: bool) -> (u32, u32) {
    let (mut s0, mut s1) = sums;
    let (words, _) = bytes.as_chunks::<8>();
    for word in words {
        let (a, b) = match big_endian {
            true => (
                u32::from_be_bytes([word[0], word[1], word[2], word[3]]),
                u32::from_be_bytes([word[4], word[5], word[6], word[7]]),
            ),
            false => (
                u32::from_le_bytes([word[0], word[1], word[2], word[3]]),
                u32::from_le_bytes([word[4], word[5], word[6], word[7]]),
            ),
        };
        s0 = s0.wrapping_add(a).wrapping_add(s1);
        s1 = s1.wrapping_add(b).wrapping_add(s0);
    }
    (s0, s1)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Bad> {
    match bytes.get(at..at + 4) {
        Some(b) => Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        None => bad("a page number runs past its page"),
    }
}

/// A number of SQLite's of one to nine bytes, and how many it took.
fn varint(bytes: &[u8], at: usize) -> Result<(u64, usize), Bad> {
    let mut n: u64 = 0;
    for i in 0..9 {
        let Some(&b) = bytes.get(at + i) else {
            return bad("a number runs past its page");
        };
        if i == 8 {
            return Ok(((n << 8) | u64::from(b), 9));
        }
        n = (n << 7) | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            return Ok((n, i + 1));
        }
    }
    Ok((n, 9))
}

/// The names of the columns of a `CREATE TABLE`, and which of them is
/// the row id.
fn columns_of(sql: &str) -> (Vec<String>, Option<usize>) {
    let (Some(open), Some(close)) = (sql.find('('), sql.rfind(')')) else {
        return (Vec::new(), None);
    };
    if close <= open {
        return (Vec::new(), None);
    }
    let mut parts = Vec::new();
    let (mut depth, mut start, mut quote) = (0, open + 1, None);
    for (i, c) in sql[..close].char_indices().skip_while(|(i, _)| *i <= open) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '[') => quote = Some(']'),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(&sql[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&sql[start..close]);
    let mut columns = Vec::new();
    let mut rowid = None;
    for part in parts {
        let part = part.trim();
        let upper = part.to_ascii_uppercase();
        let first = upper.split_whitespace().next().unwrap_or("");
        if ["PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "CONSTRAINT"].contains(&first) {
            continue;
        }
        let name = match part.chars().next() {
            Some(q @ ('"' | '`' | '[')) => {
                let end = if q == '[' { ']' } else { q };
                part[1..].split(end).next().unwrap_or("").to_owned()
            }
            _ => part.split_whitespace().next().unwrap_or("").to_owned(),
        };
        if name.is_empty() {
            continue;
        }
        let words: Vec<&str> = upper.split_whitespace().collect();
        if words.get(1) == Some(&"INTEGER") && words.get(2) == Some(&"PRIMARY") {
            rowid = Some(columns.len());
        }
        columns.push(name);
    }
    (columns, rowid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/sqlite")
            .join(name)
    }

    #[test]
    fn columns_are_named_from_the_schema() {
        let (columns, rowid) = columns_of(
            "CREATE TABLE \"Images\" (id INTEGER PRIMARY KEY, album INT, name TEXT NOT NULL, \
             [size] INT DEFAULT (0), UNIQUE (album, name))",
        );
        assert_eq!(columns, ["id", "album", "name", "size"]);
        assert_eq!(rowid, Some(0));
    }

    #[test]
    fn rows_are_read_with_long_values_and_many_pages() {
        let db = Db::open(&fixture("plain.db")).unwrap().unwrap();
        let table = db.table("things").unwrap();
        let rows = db.rows(table).unwrap();
        assert_eq!(rows.len(), 3000);
        let id = table.column("id").unwrap();
        let name = table.column("name").unwrap();
        let note = table.column("note").unwrap();
        let weight = table.column("weight").unwrap();
        let row = rows.iter().find(|r| r[id] == Value::Int(1234)).unwrap();
        assert_eq!(row[name].text(), Some("thing 1234"));
        assert_eq!(row[weight].real(), Some(1234.5));
        // A value longer than a page goes on to overflow pages.
        let long = rows.iter().find(|r| r[id] == Value::Int(7)).unwrap();
        assert_eq!(long[note].text().map(str::len), Some(10_000));
        assert!(long[note].text().unwrap().starts_with("ééé"));
        // A big and a negative number.
        let row = rows.iter().find(|r| r[id] == Value::Int(3)).unwrap();
        assert_eq!(
            row[table.column("big").unwrap()],
            Value::Int(-9_000_000_000)
        );
    }

    #[test]
    fn what_is_only_in_the_log_is_read() {
        let db = Db::open(&fixture("wal.db")).unwrap().unwrap();
        let table = db.table("things").unwrap();
        let rows = db.rows(table).unwrap();
        let name = table.column("name").unwrap();
        let names: Vec<&str> = rows.iter().filter_map(|r| r[name].text()).collect();
        // One row was in the file, two came in a committed transaction
        // in the log, and the one of a transaction that was not
        // committed is not there.
        assert_eq!(names, ["in the file", "in the log", "also in the log"]);
        // Without its log, the file has the first only.
        let alone = Db::from_bytes(std::fs::read(fixture("wal.db")).unwrap(), Vec::new()).unwrap();
        let table = alone.table("things").unwrap();
        assert_eq!(alone.rows(table).unwrap().len(), 1);
    }

    #[test]
    fn a_damaged_file_is_an_error_and_not_a_hang() {
        let mut bytes = std::fs::read(fixture("plain.db")).unwrap();
        assert!(Db::from_bytes(b"not a database".to_vec(), Vec::new()).is_err());
        // Every page past the first made into nonsense.
        let size = u16::from_be_bytes([bytes[16], bytes[17]]) as usize;
        for (i, b) in bytes.iter_mut().enumerate().skip(size) {
            *b = (i * 7) as u8;
        }
        if let Ok(db) = Db::from_bytes(bytes, Vec::new()) {
            let table = db.table("things").unwrap();
            assert!(db.rows(table).is_err());
        }
    }
}
