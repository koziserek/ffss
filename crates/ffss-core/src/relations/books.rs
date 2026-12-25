//! The highlights and notes made in e-books. An EPUB file does not keep
//! them: the program that showed it does, each in its own way.
//!
//! **calibre** keeps them in its library's `metadata.db`, in the table
//! `annotations`: each a row whose `annot_data` is JSON, with the text
//! highlighted (`highlighted_text`), the note (`notes`), when
//! (`timestamp`, in UTC) and the chapters it is in
//! (`toc_family_titles`). One that was taken away says `removed`. The
//! book is a row of `books`, its file `<path>/<name>.<format>` of the
//! library (`data`), its authors and tags those of `authors` and
//! `tags`.
//!
//! **KOReader** keeps them beside each book, in `<book>.sdr/metadata.<ending>.lua`:
//! a table of Lua whose `annotations` hold the text highlighted
//! (`text`), the note (`note`), when (`datetime`, by the clock of the
//! reader) and the chapter (`chapter`); one without `drawer` marks a
//! page, not a text. Before 2024 they were under `highlight`, by page.
//! The title and the authors are in `doc_props`.
//!
//! **Apple Books** keeps them in `AEAnnotation/AEAnnotation*.sqlite` of
//! its container, the table `ZAEANNOTATION`: the text
//! (`ZANNOTATIONSELECTEDTEXT`), the note (`ZANNOTATIONNOTE`), when
//! (`ZANNOTATIONCREATIONDATE`, seconds since 2001) and the book
//! (`ZANNOTATIONASSETID`), whose title and file are in
//! `BKLibrary/BKLibrary*.sqlite` beside it (`ZBKLIBRARYASSET`).
//!
//! **Kobo** readers keep them in `.kobo/KoboReader.sqlite`: the table
//! `Bookmark` holds the text (`Text`), the note (`Annotation`) and when
//! (`DateCreated`), and the book (`VolumeID`), whose title is in
//! `content`. A book put on the reader by the user is named by its path
//! there (`file:///mnt/onboard/…`), which is found under the reader as
//! it is mounted here.
//!
//! Each book with highlights is a node, and each highlight a node in
//! it. A book is keyed by its file where that is known, so that two
//! programs that read the same file give one book.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::cache::{Facet, Piece, Said};
use super::library::{FROM_2001, Rows, at, iso_date, open};
use super::pdf::{first_line, hashtags};
use super::{NodeKind, Progress, local};
use crate::sqlite::Value;

/// What a file of a reader of e-books is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Store {
    Calibre,
    KoReader,
    AppleBooks,
    Kobo,
}

fn store_of(path: &Path) -> Option<Store> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let parent = (path.parent())
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name == "metadata.db" {
        Some(Store::Calibre)
    } else if name.starts_with("metadata.") && name.ends_with(".lua") && parent.ends_with(".sdr") {
        Some(Store::KoReader)
    } else if name.starts_with("AEAnnotation") && name.ends_with(".sqlite") {
        Some(Store::AppleBooks)
    } else if name == "KoboReader.sqlite" {
        Some(Store::Kobo)
    } else {
        None
    }
}

/// The endings of the files [`files`] gives, and of their logs: for
/// what is watched.
pub const ENDINGS: &[&str] = &["db", "db-wal", "lua", "sqlite", "sqlite-wal"];

/// The files with highlights under `path`: a library of calibre, a
/// folder of books read with KOReader, the container of Apple Books, a
/// Kobo reader, or one such file.
pub fn files(path: &Path, progress: &Progress) -> Vec<PathBuf> {
    if path.is_file() {
        return store_of(path)
            .map(|_| path.to_owned())
            .into_iter()
            .collect();
    }
    let mut found = Vec::new();
    // A Kobo reader keeps its database in a hidden folder.
    let kobo = path.join(".kobo/KoboReader.sqlite");
    if kobo.is_file() {
        found.push(kobo);
    }
    let mut left = vec![(path.to_owned(), 0)];
    while let Some((dir, depth)) = left.pop() {
        if progress.stopped() || found.len() >= 200_000 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < 12 {
                left.push((path, depth + 1));
            } else if kind.is_file() && store_of(&path).is_some() {
                progress
                    .files
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// What the file of a reader at `path` says.
pub fn read(path: &Path) -> Said {
    match store_of(path) {
        Some(Store::Calibre) => calibre(path),
        Some(Store::KoReader) => koreader(path),
        Some(Store::AppleBooks) => apple_books(path),
        Some(Store::Kobo) => kobo(path),
        None => Said::problem(format!(
            "{} holds no highlights of calibre, KOReader, Apple Books or a Kobo reader",
            path.display()
        )),
    }
}

/// A highlight as each reader gives it.
#[derive(Debug, Default)]
struct Mark {
    text: String,
    note: String,
    at: Option<i64>,
    chapter: String,
}

/// A book and its highlights, as each reader gives them.
#[derive(Debug, Default)]
struct Book {
    key: String,
    title: String,
    file: Option<PathBuf>,
    authors: Vec<String>,
    tags: Vec<String>,
    marks: Vec<(String, Mark)>,
}

/// The pieces of `books`: each book, then its highlights in it.
fn said_of(books: Vec<Book>) -> Said {
    let mut said = Said::default();
    for book in books {
        if book.marks.is_empty() {
            continue;
        }
        let within = said.pieces.len();
        let mut piece = Piece::new(NodeKind::Book, book.key.clone(), book.title.clone());
        piece.path = book.file.clone();
        piece.at = book.marks.iter().filter_map(|(_, m)| m.at).min();
        piece.detail = book.authors.join(", ");
        for author in &book.authors {
            piece.list(author, Facet::Person, "Authors/");
        }
        for tag in &book.tags {
            piece.list(tag, Facet::Tag, "");
        }
        said.pieces.push(piece);
        for (id, mark) in book.marks {
            let shown = match mark.text.trim().is_empty() {
                true => &mark.note,
                false => &mark.text,
            };
            let mut piece = Piece::new(
                NodeKind::Highlight,
                format!("{}#{id}", book.key),
                first_line(shown),
            );
            piece.path = book.file.clone();
            piece.at = mark.at;
            let mut detail = book.title.clone();
            if !mark.chapter.trim().is_empty() {
                detail = format!("{detail}, {}", mark.chapter.trim());
            }
            if !mark.note.trim().is_empty() && !mark.text.trim().is_empty() {
                detail = format!("{detail}. Note: {}", first_line(&mark.note));
            }
            piece.detail = detail;
            piece.tags = hashtags(&mark.note);
            // The words that were marked and what was typed with them,
            // for the search.
            let inside: Vec<&str> = [mark.text.trim(), mark.note.trim()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect();
            piece.text = super::search::kept(&inside.join("\n"));
            piece.within = Some(within);
            said.pieces.push(piece);
        }
    }
    said
}

/// A time in UTC as text (`2026-06-10T12:00:00.000Z`), by the clock here.
fn utc_text(text: &str) -> Option<i64> {
    let seconds = iso_date(text)?;
    Some(local(
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64),
    ))
}

fn calibre(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    let (Some(books), Some(annotations)) = (Rows::of(&db, "books"), Rows::of(&db, "annotations"))
    else {
        return Said::problem(format!(
            "{} is not a library of calibre that ffss knows",
            path.display()
        ));
    };
    let library = path.parent().unwrap_or(path);
    // The names of a table of names, by their ids.
    let names = |table: &str, column: &str| -> HashMap<i64, String> {
        let Some(rows) = Rows::of(&db, table) else {
            return HashMap::new();
        };
        let (id, name) = (rows.column("id"), rows.column(column));
        (rows.rows.iter())
            .filter_map(|r| Some((at(r, id).int()?, at(r, name).text()?.to_owned())))
            .collect()
    };
    // The names tied to each book through a table of links.
    let tied = |link: &str, other: &str, names: &HashMap<i64, String>| {
        let mut of: HashMap<i64, Vec<String>> = HashMap::new();
        if let Some(rows) = Rows::of(&db, link) {
            let (book, to) = (rows.column("book"), rows.column(other));
            for row in &rows.rows {
                if let (Some(b), Some(name)) = (
                    at(row, book).int(),
                    at(row, to).int().and_then(|t| names.get(&t)),
                ) {
                    of.entry(b).or_default().push(name.clone());
                }
            }
        }
        of
    };
    let authors = tied("books_authors_link", "author", &names("authors", "name"));
    let tags = tied("books_tags_link", "tag", &names("tags", "name"));
    // The file of each book in each format.
    let mut files: HashMap<(i64, String), String> = HashMap::new();
    if let Some(data) = Rows::of(&db, "data") {
        let (book, format, name) = (
            data.column("book"),
            data.column("format"),
            data.column("name"),
        );
        for row in &data.rows {
            if let (Some(b), Some(f), Some(n)) = (
                at(row, book).int(),
                at(row, format).text(),
                at(row, name).text(),
            ) {
                files.insert((b, f.to_ascii_lowercase()), n.to_owned());
            }
        }
    }
    let mut found: HashMap<i64, Book> = HashMap::new();
    let (id, title, folder) = (
        books.column("id"),
        books.column("title"),
        books.column("path"),
    );
    let mut folders: HashMap<i64, (String, String)> = HashMap::new();
    for row in &books.rows {
        if let Some(b) = at(row, id).int() {
            folders.insert(
                b,
                (
                    at(row, title).text().unwrap_or_default().to_owned(),
                    at(row, folder).text().unwrap_or_default().to_owned(),
                ),
            );
        }
    }
    let (annot, book, format, kind, data) = (
        annotations.column("id"),
        annotations.column("book"),
        annotations.column("format"),
        annotations.column("annot_type"),
        annotations.column("annot_data"),
    );
    for row in &annotations.rows {
        if at(row, kind).text() != Some("highlight") {
            continue;
        }
        let Some(b) = at(row, book).int() else {
            continue;
        };
        let Some(json) =
            (at(row, data).text()).and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
        else {
            continue;
        };
        if json.get("removed").and_then(|r| r.as_bool()) == Some(true) {
            continue;
        }
        let text = |key: &str| json.get(key).and_then(|v| v.as_str()).unwrap_or_default();
        let mark = Mark {
            text: text("highlighted_text").to_owned(),
            note: text("notes").to_owned(),
            at: utc_text(text("timestamp")),
            chapter: (json.get("toc_family_titles").and_then(|t| t.as_array()))
                .and_then(|t| t.last())
                .and_then(|t| t.as_str())
                .unwrap_or_default()
                .to_owned(),
        };
        if mark.text.trim().is_empty() && mark.note.trim().is_empty() {
            continue;
        }
        let (name, dir) = folders.get(&b).cloned().unwrap_or_default();
        let format = at(row, format)
            .text()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let entry = found.entry(b).or_insert_with(|| {
            let file = (files.get(&(b, format.clone()))).map(|stem| {
                // calibre writes the folder with `/` on every system.
                let folder = (dir.split('/')).fold(library.to_owned(), |at, part| at.join(part));
                folder.join(format!("{stem}.{format}"))
            });
            Book {
                key: match &file {
                    Some(file) => file.to_string_lossy().into_owned(),
                    None => format!("{}#{b}", path.display()),
                },
                title: name,
                file,
                authors: authors.get(&b).cloned().unwrap_or_default(),
                tags: tags.get(&b).cloned().unwrap_or_default(),
                marks: Vec::new(),
            }
        });
        let n = at(row, annot).int().unwrap_or(entry.marks.len() as i64);
        entry.marks.push((format!("calibre{n}"), mark));
    }
    let mut books: Vec<Book> = found.into_values().collect();
    books.sort_by(|a, b| a.key.cmp(&b.key));
    said_of(books)
}

/// A value of a table of Lua, as KOReader writes one.
#[derive(Debug, Clone, PartialEq)]
enum Lua {
    Nil,
    Bool(bool),
    Number(f64),
    Text(String),
    Table(Vec<(Lua, Lua)>),
}

impl Lua {
    fn get(&self, key: &str) -> &Lua {
        static NIL: Lua = Lua::Nil;
        match self {
            Lua::Table(pairs) => (pairs.iter())
                .find(|(k, _)| matches!(k, Lua::Text(t) if t == key))
                .map_or(&NIL, |(_, v)| v),
            _ => &NIL,
        }
    }

    fn text(&self) -> &str {
        match self {
            Lua::Text(t) => t,
            _ => "",
        }
    }

    fn values(&self) -> Vec<&Lua> {
        match self {
            Lua::Table(pairs) => pairs.iter().map(|(_, v)| v).collect(),
            _ => Vec::new(),
        }
    }
}

/// Reads the table that `-- comments` and `return` lead to, as
/// KOReader writes its files: strings, numbers, booleans, `nil` and
/// tables, keyed by `["name"]`, `[1]`, a bare name or their place. No
/// code is run: anything else is not read.
fn lua(text: &str) -> Option<Lua> {
    let mut reader = LuaReader {
        bytes: text.as_bytes(),
        at: 0,
        depth: 0,
    };
    reader.space();
    if reader.bytes[reader.at..].starts_with(b"return") {
        reader.at += 6;
    }
    reader.value()
}

struct LuaReader<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: usize,
}

impl LuaReader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// Passes over spaces and comments.
    fn space(&mut self) {
        loop {
            while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                self.at += 1;
            }
            if self.bytes[self.at..].starts_with(b"--") {
                while self.peek().is_some_and(|b| b != b'\n') {
                    self.at += 1;
                }
            } else {
                return;
            }
        }
    }

    fn value(&mut self) -> Option<Lua> {
        self.space();
        match self.peek()? {
            b'{' => self.table(),
            b'"' | b'\'' => self.string().map(Lua::Text),
            b'[' if matches!(self.bytes.get(self.at + 1), Some(b'[' | b'=')) => {
                self.long_string().map(Lua::Text)
            }
            b'-' | b'0'..=b'9' | b'.' => self.number().map(Lua::Number),
            _ => {
                let word = self.word();
                match word.as_str() {
                    "true" => Some(Lua::Bool(true)),
                    "false" => Some(Lua::Bool(false)),
                    "nil" => Some(Lua::Nil),
                    _ => None,
                }
            }
        }
    }

    fn word(&mut self) -> String {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned()
    }

    fn number(&mut self) -> Option<f64> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b"-+.".contains(&b))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        match text.strip_prefix("0x") {
            Some(hex) => i64::from_str_radix(hex, 16).ok().map(|n| n as f64),
            None => text.parse().ok(),
        }
    }

    fn string(&mut self) -> Option<String> {
        let quote = self.peek()?;
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let b = self.peek()?;
            self.at += 1;
            match b {
                b if b == quote => break,
                b'\\' => {
                    let e = self.peek()?;
                    self.at += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'\n' => out.push(b'\n'),
                        b'0'..=b'9' => {
                            let mut n = u32::from(e - b'0');
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(d @ b'0'..=b'9') => {
                                        n = n * 10 + u32::from(d - b'0');
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(n.min(255) as u8);
                        }
                        other => out.push(other),
                    }
                }
                b => out.push(b),
            }
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }

    /// `[[…]]` or `[==[…]==]`.
    fn long_string(&mut self) -> Option<String> {
        self.at += 1;
        let mut level = 0;
        while self.peek() == Some(b'=') {
            level += 1;
            self.at += 1;
        }
        if self.peek()? != b'[' {
            return None;
        }
        self.at += 1;
        let close = format!("]{}]", "=".repeat(level));
        let rest = &self.bytes[self.at..];
        let end = (0..rest.len()).find(|&i| rest[i..].starts_with(close.as_bytes()))?;
        let text = String::from_utf8_lossy(&rest[..end]);
        self.at += end + close.len();
        Some(text.strip_prefix('\n').unwrap_or(&text).to_owned())
    }

    fn table(&mut self) -> Option<Lua> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        self.at += 1;
        let mut pairs = Vec::new();
        let mut place = 1.0;
        loop {
            self.space();
            match self.peek()? {
                b'}' => {
                    self.at += 1;
                    break;
                }
                b',' | b';' => {
                    self.at += 1;
                    continue;
                }
                b'[' if !matches!(self.bytes.get(self.at + 1), Some(b'[' | b'=')) => {
                    self.at += 1;
                    let key = self.value()?;
                    self.space();
                    if self.peek()? != b']' {
                        return None;
                    }
                    self.at += 1;
                    self.space();
                    if self.peek()? != b'=' {
                        return None;
                    }
                    self.at += 1;
                    let value = self.value()?;
                    pairs.push((key, value));
                }
                b if b.is_ascii_alphabetic() || b == b'_' => {
                    let start = self.at;
                    let word = self.word();
                    self.space();
                    if self.peek() == Some(b'=') {
                        self.at += 1;
                        let value = self.value()?;
                        pairs.push((Lua::Text(word), value));
                    } else {
                        // A value by its place: true, false, nil.
                        self.at = start;
                        let value = self.value()?;
                        pairs.push((Lua::Number(place), value));
                        place += 1.0;
                    }
                }
                _ => {
                    let value = self.value()?;
                    pairs.push((Lua::Number(place), value));
                    place += 1.0;
                }
            }
        }
        self.depth -= 1;
        Some(Lua::Table(pairs))
    }
}

/// A time of KOReader, `2026-06-10 21:30:00`, by the clock of the
/// reader.
fn koreader_time(text: &str) -> Option<i64> {
    iso_date(text)
}

fn koreader(path: &Path) -> Said {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Said::problem(format!("{} could not be read", path.display()));
    };
    let Some(table) = lua(&text) else {
        return Said::problem(format!(
            "{} could not be read as the notes of KOReader",
            path.display()
        ));
    };
    // `Book.sdr/metadata.epub.lua` is of `Book.epub` beside the folder.
    let sdr = path.parent().unwrap_or(path);
    let stem = (sdr.file_name())
        .map(|n| n.to_string_lossy().trim_end_matches(".sdr").to_owned())
        .unwrap_or_default();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let ending = name
        .trim_start_matches("metadata.")
        .trim_end_matches(".lua");
    let file = sdr.parent().map(|dir| dir.join(format!("{stem}.{ending}")));
    let props = table.get("doc_props");
    let title = match props.get("title").text().trim() {
        "" => stem.clone(),
        title => title.to_owned(),
    };
    let split = |text: &str| -> Vec<String> {
        (text.split(['\n', ',']))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    };
    let mut book = Book {
        key: match &file {
            Some(file) => file.to_string_lossy().into_owned(),
            None => path.to_string_lossy().into_owned(),
        },
        title,
        file,
        authors: split(props.get("authors").text()),
        tags: split(props.get("keywords").text()),
        marks: Vec::new(),
    };
    let annotations = table.get("annotations").values();
    if !annotations.is_empty() {
        for (n, a) in annotations.into_iter().enumerate() {
            // One without a way of drawing it marks a page.
            if matches!(a.get("drawer"), Lua::Nil) && a.get("note").text().trim().is_empty() {
                continue;
            }
            book.marks.push((
                format!("ko{n}"),
                Mark {
                    text: a.get("text").text().to_owned(),
                    note: a.get("note").text().to_owned(),
                    at: koreader_time(a.get("datetime").text()),
                    chapter: a.get("chapter").text().to_owned(),
                },
            ));
        }
    } else {
        // Before: highlights by page.
        let mut n = 0;
        for page in table.get("highlight").values() {
            for h in page.values() {
                book.marks.push((
                    format!("ko{n}"),
                    Mark {
                        text: h.get("text").text().to_owned(),
                        note: String::new(),
                        at: koreader_time(h.get("datetime").text()),
                        chapter: h.get("chapter").text().to_owned(),
                    },
                ));
                n += 1;
            }
        }
    }
    said_of(vec![book])
}

/// The one file of `dir` whose name starts with `start` and ends in
/// `.sqlite`.
fn sqlite_in(dir: &Path, start: &str) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = (std::fs::read_dir(dir).ok()?.flatten())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                n.starts_with(start) && n.ends_with(".sqlite")
            })
        })
        .collect();
    found.sort();
    found.pop()
}

fn apple_books(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    let Some(annotations) = Rows::of(&db, "ZAEANNOTATION") else {
        return Said::problem(format!(
            "{} is not a database of Apple Books that ffss knows",
            path.display()
        ));
    };
    // The books: title, authors and file, by their ids.
    let mut known: HashMap<String, (String, String, Option<PathBuf>)> = HashMap::new();
    let library = (path.parent().and_then(Path::parent))
        .and_then(|dir| sqlite_in(&dir.join("BKLibrary"), "BKLibrary"));
    if let Some(library) = library
        && let Ok(books) = open(&library)
        && let Some(assets) = Rows::of(&books, "ZBKLIBRARYASSET")
    {
        let (id, title, author, file) = (
            assets.column("ZASSETID"),
            assets.column("ZTITLE"),
            assets.column("ZAUTHOR"),
            assets.column("ZPATH"),
        );
        for row in &assets.rows {
            if let Some(id) = at(row, id).text() {
                known.insert(
                    id.to_owned(),
                    (
                        at(row, title).text().unwrap_or_default().to_owned(),
                        at(row, author).text().unwrap_or_default().to_owned(),
                        at(row, file).text().map(PathBuf::from),
                    ),
                );
            }
        }
    }
    let column = |name| annotations.column(name);
    let (pk, text, note, asset, created, deleted) = (
        column("Z_PK"),
        column("ZANNOTATIONSELECTEDTEXT"),
        column("ZANNOTATIONNOTE"),
        column("ZANNOTATIONASSETID"),
        column("ZANNOTATIONCREATIONDATE"),
        column("ZANNOTATIONDELETED"),
    );
    let mut found: HashMap<String, Book> = HashMap::new();
    for row in &annotations.rows {
        if at(row, deleted).int().unwrap_or(0) != 0 {
            continue;
        }
        let Some(id) = at(row, asset).text() else {
            continue;
        };
        let mark = Mark {
            text: at(row, text).text().unwrap_or_default().to_owned(),
            note: at(row, note).text().unwrap_or_default().to_owned(),
            at: at(row, created).real().map(|seconds| {
                let utc = (seconds + FROM_2001) as i64;
                local(SystemTime::UNIX_EPOCH + Duration::from_secs(utc.max(0) as u64))
            }),
            chapter: String::new(),
        };
        if mark.text.trim().is_empty() && mark.note.trim().is_empty() {
            continue;
        }
        let book = found.entry(id.to_owned()).or_insert_with(|| {
            let (title, author, file) = known.get(id).cloned().unwrap_or_default();
            Book {
                key: match &file {
                    Some(file) => file.to_string_lossy().into_owned(),
                    None => format!("applebooks#{id}"),
                },
                title: match title.is_empty() {
                    true => "Book".to_owned(),
                    false => title,
                },
                file,
                authors: (!author.is_empty()).then_some(author).into_iter().collect(),
                tags: Vec::new(),
                marks: Vec::new(),
            }
        });
        let n = at(row, pk).int().unwrap_or(book.marks.len() as i64);
        book.marks.push((format!("ab{n}"), mark));
    }
    let mut books: Vec<Book> = found.into_values().collect();
    books.sort_by(|a, b| a.key.cmp(&b.key));
    said_of(books)
}

fn kobo(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    let Some(marks) = Rows::of(&db, "Bookmark") else {
        return Said::problem(format!(
            "{} is not a database of a Kobo reader that ffss knows",
            path.display()
        ));
    };
    // The reader as it is mounted here: `.kobo` lies at its top.
    let device = (path.parent())
        .filter(|p| p.file_name().is_some_and(|n| n == ".kobo"))
        .and_then(Path::parent)
        .map(Path::to_owned);
    let mut titles: HashMap<String, (String, String)> = HashMap::new();
    if let Some(content) = Rows::of(&db, "content") {
        let (id, title, author) = (
            content.column("ContentID"),
            content.column("Title"),
            content.column("Attribution"),
        );
        for row in &content.rows {
            if let Some(id) = at(row, id).text() {
                titles.entry(id.to_owned()).or_insert_with(|| {
                    (
                        at(row, title).text().unwrap_or_default().to_owned(),
                        at(row, author).text().unwrap_or_default().to_owned(),
                    )
                });
            }
        }
    }
    let column = |name| marks.column(name);
    let (id, volume, text, note, created, hidden) = (
        column("BookmarkID"),
        column("VolumeID"),
        column("Text"),
        column("Annotation"),
        column("DateCreated"),
        column("Hidden"),
    );
    let mut found: HashMap<String, Book> = HashMap::new();
    for row in &marks.rows {
        if matches!(at(row, hidden), Value::Text(t) if t == "true")
            || at(row, hidden).int() == Some(1)
        {
            continue;
        }
        let Some(volume) = at(row, volume).text() else {
            continue;
        };
        let mark = Mark {
            text: at(row, text).text().unwrap_or_default().to_owned(),
            note: at(row, note).text().unwrap_or_default().to_owned(),
            at: at(row, created)
                .text()
                .and_then(|t| match t.ends_with('Z') {
                    true => utc_text(t),
                    false => iso_date(t),
                }),
            chapter: String::new(),
        };
        if mark.text.trim().is_empty() && mark.note.trim().is_empty() {
            continue;
        }
        let book = found.entry(volume.to_owned()).or_insert_with(|| {
            let (title, author) = titles.get(volume).cloned().unwrap_or_default();
            // `file:///mnt/onboard/Books/a.epub` is `Books/a.epub` of
            // the reader.
            let file = (volume.strip_prefix("file:///mnt/onboard/"))
                .zip(device.as_ref())
                .map(|(inside, device)| device.join(inside));
            let title = match title.is_empty() {
                true => (file.as_ref())
                    .and_then(|f| f.file_stem())
                    .map_or_else(|| "Book".to_owned(), |s| s.to_string_lossy().into_owned()),
                false => title,
            };
            Book {
                key: match &file {
                    Some(file) => file.to_string_lossy().into_owned(),
                    None => format!("kobo#{volume}"),
                },
                title,
                file,
                authors: (!author.is_empty()).then_some(author).into_iter().collect(),
                tags: Vec::new(),
                marks: Vec::new(),
            }
        });
        let n = at(row, id)
            .text()
            .map_or_else(|| book.marks.len().to_string(), str::to_owned);
        book.marks.push((format!("kobo{n}"), mark));
    }
    let mut books: Vec<Book> = found.into_values().collect();
    books.sort_by(|a, b| a.key.cmp(&b.key));
    said_of(books)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("books")
            .join(name)
    }

    fn titles(said: &Said) -> Vec<(NodeKind, &str)> {
        (said.pieces.iter())
            .map(|p| (p.kind, p.title.as_str()))
            .collect()
    }

    #[test]
    fn calibre_s_highlights_come_with_their_book_its_authors_and_tags() {
        let db = fixture("calibre/metadata.db");
        let said = read(&db);
        assert_eq!(said.problem, None);
        assert_eq!(
            titles(&said),
            [
                (NodeKind::Book, "The Sea"),
                (NodeKind::Highlight, "The waves came in"),
            ]
        );
        let book = &said.pieces[0];
        let file = fixture("calibre")
            .join("Anna Writer")
            .join("The Sea (1)")
            .join("The Sea - Anna Writer.epub");
        assert_eq!(book.key, file.to_string_lossy());
        assert_eq!(book.path.as_ref(), Some(&file));
        assert_eq!(book.tags, ["Anna Writer", "travel"]);
        assert_eq!(book.lists_of("Anna Writer"), [(Facet::Person, "Authors/")]);
        let mark = &said.pieces[1];
        assert_eq!(mark.within, Some(0));
        assert_eq!(mark.detail, "The Sea, Chapter 2. Note: Like at #hel");
        // What was marked and what was typed with it, for the search.
        assert!(mark.text.ends_with("\nLike at #hel"), "{}", mark.text);
        assert!(mark.text.len() > "\nLike at #hel".len());
        assert_eq!(mark.tags, ["hel"]);
        let utc = 1_780_963_200 + 12 * 3600;
        assert_eq!(
            mark.at,
            Some(local(
                SystemTime::UNIX_EPOCH + Duration::from_secs(utc as u64)
            ))
        );
    }

    #[test]
    fn koreader_s_notes_beside_a_book_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let sdr = dir.path().join("Lisbon.sdr");
        std::fs::create_dir_all(&sdr).unwrap();
        std::fs::write(dir.path().join("Lisbon.epub"), b"").unwrap();
        let lua = sdr.join("metadata.epub.lua");
        std::fs::write(
            &lua,
            r#"-- we can read Lua syntax here!
return {
    ["annotations"] = {
        [1] = {
            ["chapter"] = "One",
            ["datetime"] = "2026-06-10 21:30:00",
            ["drawer"] = "lighten",
            ["note"] = "See #porto",
            ["pos0"] = "/body/DocFragment[3]/body/p[2]/text().0",
            ["text"] = "The \"old\" town\nby the river",
        },
        [2] = {
            ["datetime"] = "2026-06-11 08:00:00",
            ["page"] = 12,
            ["text"] = "Page 12",
        },
    },
    ["doc_props"] = {
        ["authors"] = "Anna Writer\nBo Second",
        ["title"] = [[Lisbon, a guide]],
    },
    ["percent_finished"] = 0.5,
    ["summary"] = { status = "reading", modified = "2026-06-11", done = false, },
}
"#,
        )
        .unwrap();
        assert_eq!(
            files(dir.path(), &Progress::default()),
            std::slice::from_ref(&lua)
        );
        let said = read(&lua);
        assert_eq!(said.problem, None);
        assert_eq!(
            titles(&said),
            [
                (NodeKind::Book, "Lisbon, a guide"),
                (NodeKind::Highlight, "The \"old\" town"),
            ]
        );
        let book = &said.pieces[0];
        assert_eq!(book.path, Some(dir.path().join("Lisbon.epub")));
        assert_eq!(book.detail, "Anna Writer, Bo Second");
        let mark = &said.pieces[1];
        assert_eq!(mark.at, iso_date("2026-06-10T21:30:00"));
        assert_eq!(mark.detail, "Lisbon, a guide, One. Note: See #porto");
        assert_eq!(mark.tags, ["porto"]);
    }

    #[test]
    fn koreader_s_older_highlights_by_page_are_read_too() {
        let table = lua(r#"return { ["highlight"] = { [3] = { [1] = { ["text"] = "Old one", ["datetime"] = "2023-01-02 10:00:00", ["chapter"] = "Two" } } } }"#).unwrap();
        assert_eq!(table.get("highlight").values().len(), 1);
        let dir = tempfile::tempdir().unwrap();
        let sdr = dir.path().join("Old.sdr");
        std::fs::create_dir_all(&sdr).unwrap();
        let file = sdr.join("metadata.pdf.lua");
        std::fs::write(
            &file,
            r#"return { ["highlight"] = { [3] = { [1] = { ["text"] = "Old one", ["datetime"] = "2023-01-02 10:00:00", ["chapter"] = "Two" } } } }"#,
        )
        .unwrap();
        let said = read(&file);
        assert_eq!(
            titles(&said),
            [(NodeKind::Book, "Old"), (NodeKind::Highlight, "Old one")]
        );
        assert_eq!(said.pieces[0].path, Some(dir.path().join("Old.pdf")));
    }

    #[test]
    fn what_is_not_a_table_of_lua_is_not_read() {
        assert_eq!(lua("return os.execute('rm')"), None);
        assert_eq!(lua("return { a = "), None);
        assert_eq!(lua(&"{".repeat(100)), None);
        assert_eq!(
            lua("return { 1, -2.5, 0x10, 'a\\65\\n', true, nil, [[x]] }"),
            Some(Lua::Table(vec![
                (Lua::Number(1.0), Lua::Number(1.0)),
                (Lua::Number(2.0), Lua::Number(-2.5)),
                (Lua::Number(3.0), Lua::Number(16.0)),
                (Lua::Number(4.0), Lua::Text("aA\n".into())),
                (Lua::Number(5.0), Lua::Bool(true)),
                (Lua::Number(6.0), Lua::Nil),
                (Lua::Number(7.0), Lua::Text("x".into())),
            ]))
        );
    }

    #[test]
    fn apple_books_highlights_come_with_their_book() {
        let db = fixture("iBooksX/AEAnnotation/AEAnnotation_v10312011_1727_local.sqlite");
        assert_eq!(store_of(&db), Some(Store::AppleBooks));
        let said = read(&db);
        assert_eq!(said.problem, None);
        assert_eq!(
            titles(&said),
            [
                (NodeKind::Book, "Porto Days"),
                (NodeKind::Highlight, "Bridges everywhere"),
            ]
        );
        assert_eq!(
            said.pieces[0].path,
            Some(PathBuf::from("/Users/anna/Books/porto.epub"))
        );
        assert_eq!(said.pieces[0].detail, "Bo Second");
        assert_eq!(said.pieces[1].tags, ["porto"]);
    }

    #[test]
    fn a_kobo_reader_s_highlights_come_with_their_book_on_the_reader() {
        let device = fixture("kobo");
        let found = files(&device, &Progress::default());
        assert_eq!(found, [device.join(".kobo/KoboReader.sqlite")]);
        let said = read(&found[0]);
        assert_eq!(said.problem, None);
        assert_eq!(
            titles(&said),
            [
                (NodeKind::Book, "Hel Stories"),
                (NodeKind::Highlight, "Sand and pines"),
                (NodeKind::Highlight, "A note alone"),
            ]
        );
        assert_eq!(said.pieces[0].path, Some(device.join("Books/hel.epub")));
        assert_eq!(said.pieces[1].at, iso_date("2026-06-12T09:00:00"));
    }
}
