//! What a search of the table of names can ask for: words, a pattern
//! with `*` and `?`, a regular expression, a part of the path, and
//! limits on the size, the date and the kind of what is found.
//!
//! A [`Query`] is made of the text the user typed ([`Query::parse`]):
//!
//! - **A word** has to be in the name, whatever the case and whatever
//!   marks its letters have (`fold.rs`). Of several words, one may be in
//!   the name of a folder above instead, as long as the name itself is
//!   asked for something too: `tax 2026` finds `2026.csv` in `tax`.
//!   Words in double quotes are one word with its spaces, taken as it
//!   is written.
//! - **A word with `*` or `?`** is a pattern the whole name has to fit:
//!   `*` stands for any run of characters and `?` for one, so `*.jpg`
//!   is every name that ends so and `rome*` every name that starts so.
//! - **`regex:`** makes the rest of the text a regular expression that
//!   has to be found in the name.
//! - **`path:`** is a text that has to be in the path, the folders and
//!   the name: `path:docs/tax`.
//! - **`size:`**, **`date:`**, **`ext:`** and **`type:`** limit what is
//!   found: `size:>10mb`, `size:1kb..2mb`, `date:today`, `date:7d` (the
//!   last seven days), `date:2026-11`, `date:<2026`, `ext:jpg;png`,
//!   `type:picture`, `type:folder`. A size and an ending are those of
//!   files, so they find no folder.
//! - **`-`** before any of them, or `not:`, turns it round: `-draft`,
//!   `-*.tmp`, `-type:folder`.
//! - **`|`** between two of them asks for either: `anna|ben`,
//!   `*.jpg|*.png`, `size:>1gb | type:video`.
//!
//! All of them have to hold for a row. Beside what is typed, a query
//! can be kept to what is under one folder ([`Query::under`]), and can
//! pass over what is in folders of some names ([`Query::skip`]).
//!
//! Each row is asked in turn, on every core (`look.rs`), which for ten
//! million names takes a few tenths of a second at most. There is
//! nothing kept for it beside the columns the table has.

use super::fold::folded;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a search asks of a row. See the module.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// What has to hold for a row, all of it.
    pub(super) terms: Vec<Term>,
    /// The folder a row has to be under.
    pub(super) under: Option<PathBuf>,
    /// The names of folders whose entries are passed over, as a search
    /// has names: in lower case and without marks.
    pub(super) skip: Vec<Vec<u8>>,
}

/// One thing asked of a row: any of its tests holds, or with `not`
/// none does.
#[derive(Debug, Clone)]
pub(super) struct Term {
    pub(super) not: bool,
    pub(super) any: Vec<Test>,
}

/// What a row is held against.
#[derive(Debug, Clone)]
pub(super) enum Test {
    /// A text the name contains, as a search has names. With
    /// `as_typed` it was in quotes: only what has it as it is written
    /// is found, and nothing that is merely close to it.
    Word { text: Vec<u8>, as_typed: bool },
    /// A pattern the whole name fits.
    Pattern(Vec<u8>),
    /// A text the path contains, with `/` between its parts.
    Path(Vec<u8>),
    /// What is found in the name as the disk has it.
    Regex(regex::bytes::Regex),
    /// A folder, or what is not a folder.
    Folder(bool),
    /// A file of no fewer and no more bytes.
    Size(u64, u64),
    /// Changed from the first second on and before the second.
    Date(i64, i64),
    /// A file whose name ends in one of these.
    Endings(Vec<Vec<u8>>),
}

/// The endings of the names of each kind of file that `type:` knows.
const KINDS: &[(&str, &str)] = &[
    (
        "picture",
        "jpg jpeg png gif bmp webp tif tiff heic heif avif jxl svg ico psd xcf raw cr2 cr3 nef arw dng orf rw2 raf",
    ),
    (
        "video",
        "mp4 mkv avi mov webm wmv flv m4v mpg mpeg 3gp ogv m2ts",
    ),
    (
        "audio",
        "mp3 flac wav ogg opus m4a aac wma aiff aif mid midi",
    ),
    (
        "document",
        "pdf doc docx odt rtf txt md xls xlsx ods csv ppt pptx odp epub tex djvu",
    ),
    (
        "archive",
        "zip 7z rar tar gz tgz bz2 tbz2 xz txz zst iso cab lzh cpio deb rpm jar ar",
    ),
    (
        "code",
        "rs c h cpp hpp cc py js ts jsx tsx java go rb sh html css json toml yaml yml xml nix lua php kt swift sql",
    ),
];

impl Query {
    /// Reads what the user typed. With `regex` the whole text is a
    /// regular expression. An error says which part is not understood,
    /// in words for the user.
    pub fn parse(text: &str, regex: bool) -> Result<Query, String> {
        Query::parse_at(text, regex, SystemTime::now())
    }

    /// As [`Query::parse`], where `now` is the time that `date:today`
    /// goes by.
    pub fn parse_at(text: &str, regex: bool, now: SystemTime) -> Result<Query, String> {
        let mut query = Query::default();
        if regex {
            query.terms.extend(regex_of(text)?.map(Term::of));
            return Ok(query);
        }
        // Whether a `|` said that what comes next is another choice of
        // the term before.
        let mut either = false;
        for token in tokens(text) {
            let many = token.len() > 1;
            let before = many && token.first().is_some_and(|part| part.text.is_empty());
            let after = many && token.last().is_some_and(|part| part.text.is_empty());
            let mut term = Term {
                not: false,
                any: Vec::new(),
            };
            let mut ends = false;
            for (at, part) in token.iter().enumerate() {
                let mut word = part.text.as_str();
                let mut from = part.from;
                if !part.quoted_start {
                    // Turned round, by a dash that has something after
                    // it or by `not:`, before the first of its choices.
                    let turned = (word.strip_prefix('-'))
                        .filter(|rest| !rest.is_empty() || many)
                        .or_else(|| strip_start(word, "not:"))
                        .filter(|_| at == 0);
                    if let Some(rest) = turned {
                        from += word.len() - rest.len();
                        word = rest;
                        term.not = true;
                    }
                    if strip_start(word, "regex:").is_some() {
                        // To the end of the text, spaces and all.
                        term.any.extend(regex_of(&text[from + "regex:".len()..])?);
                        ends = true;
                        break;
                    }
                }
                if word.is_empty() {
                    continue;
                }
                term.any.push(match part.quoted {
                    true => Test::Word {
                        text: folded(word),
                        as_typed: true,
                    },
                    false => match limit_of(word, now)? {
                        Some(limit) => limit,
                        None if word.contains(['*', '?']) => Test::Pattern(folded(word)),
                        None => Test::Word {
                            text: folded(word),
                            as_typed: false,
                        },
                    },
                });
            }
            if !term.any.is_empty() {
                match query.terms.last_mut() {
                    Some(last) if either || before => last.any.append(&mut term.any),
                    _ => query.terms.push(term),
                }
            }
            either = after;
            if ends {
                break;
            }
        }
        Ok(query)
    }

    /// The words of `text`, each of which a name has to contain, with
    /// nothing in it read as more than a word.
    pub fn words(text: &str) -> Query {
        let word = |word: &str| {
            Term::of(Test::Word {
                text: folded(word),
                as_typed: true,
            })
        };
        Query {
            terms: text.split_whitespace().map(word).collect(),
            ..Query::default()
        }
    }

    /// Adds one limit as it is typed, `size:>1mb` or `type:picture`.
    pub fn limit(&mut self, word: &str) -> Result<(), String> {
        match limit_of(word, SystemTime::now())? {
            Some(limit) => {
                self.terms.push(Term::of(limit));
                Ok(())
            }
            None => Err(format!("{word} is not a limit on size, date or kind")),
        }
    }

    /// Keeps it to what is under the folder `dir`.
    pub fn under(&mut self, dir: &Path) {
        self.under = Some(dir.to_owned());
    }

    /// Makes it pass over what is in folders of these names, whatever
    /// the case: the folders themselves are still found.
    pub fn skip<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        self.skip = (names.into_iter())
            .filter(|name| !name.is_empty())
            .map(folded)
            .collect();
    }

    /// Whether it asks for nothing, and so finds nothing.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether a word of it could find names that are only close to it
    /// (`close.rs`).
    pub(super) fn may_be_close(&self) -> bool {
        (self.terms.iter())
            .filter(|term| !term.not)
            .flat_map(|term| &term.any)
            .any(|test| match test {
                Test::Word { text, as_typed } => !as_typed && could_be_close(text),
                _ => false,
            })
    }
}

/// Whether names are looked at for being close to `word`: one long
/// enough to say something, and no longer than `close.rs` takes.
pub(super) fn could_be_close(word: &[u8]) -> bool {
    (3..=super::close::LONGEST).contains(&word.len())
}

impl Term {
    fn of(test: Test) -> Term {
        Term {
            not: false,
            any: vec![test],
        }
    }
}

/// `word` without `start` at its start, whatever the case.
fn strip_start<'a>(word: &'a str, start: &str) -> Option<&'a str> {
    let head = word.get(..start.len())?;
    head.eq_ignore_ascii_case(start)
        .then(|| &word[start.len()..])
}

/// The regular expression `text` is, or none for an empty one.
fn regex_of(text: &str) -> Result<Option<Test>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let built = regex::bytes::RegexBuilder::new(text)
        .case_insensitive(true)
        .build();
    Ok(Some(Test::Regex(built.map_err(|e| not_a_regex(text, &e))?)))
}

/// `word` as a limit or a part of the path. None when it is neither: a
/// word like any other.
fn limit_of(word: &str, now: SystemTime) -> Result<Option<Test>, String> {
    let Some((name, value)) = word.split_once(':') else {
        return Ok(None);
    };
    let value = value.to_lowercase();
    Ok(Some(match name.to_lowercase().as_str() {
        "size" => {
            let (from, to) = sizes(&value).ok_or_else(|| {
                format!(
                    "{word} is not a size. Write it like size:>10mb, size:<1kb or size:1mb..2gb"
                )
            })?;
            Test::Size(from, to)
        }
        "date" => {
            let (from, to) = dates(&value, now).ok_or_else(|| {
                format!(
                    "{word} is not a date. Write it like date:today, date:7d, date:2026-11 or date:<2026"
                )
            })?;
            Test::Date(from, to)
        }
        "ext" => {
            let endings: Vec<Vec<u8>> = (value.split([';', ',']))
                .map(|ending| ending.trim_start_matches('.'))
                .filter(|ending| !ending.is_empty())
                .map(|ending| ending.as_bytes().to_vec())
                .collect();
            if endings.is_empty() {
                return Err(format!(
                    "{word} names no ending. Write it like ext:jpg or ext:jpg;png"
                ));
            }
            Test::Endings(endings)
        }
        "type" => match value.as_str() {
            "folder" | "folders" => Test::Folder(true),
            "file" | "files" => Test::Folder(false),
            kind => {
                let kind = kind.strip_suffix('s').unwrap_or(kind);
                let kind = match kind {
                    "image" | "photo" => "picture",
                    "music" | "sound" => "audio",
                    "film" | "movie" => "video",
                    "doc" | "text" => "document",
                    "source" => "code",
                    kind => kind,
                };
                let Some((_, endings)) = KINDS.iter().find(|(name, _)| *name == kind) else {
                    let known: Vec<&str> = KINDS.iter().map(|(name, _)| *name).collect();
                    return Err(format!(
                        "{word} is not a kind. The kinds are folder, file, {}",
                        known.join(", ")
                    ));
                };
                let endings = endings.split(' ').map(|e| e.as_bytes().to_vec());
                Test::Endings(endings.collect())
            }
        },
        "path" => {
            let part = value.replace('\\', "/");
            if part.is_empty() {
                return Err(format!(
                    "{word} names no part of a path. Write it like path:photos/2026"
                ));
            }
            Test::Path(folded(&part))
        }
        _ => return Ok(None),
    }))
}

/// What a regular expression that could not be read is answered with:
/// the last line of what the library says, which names the mistake.
fn not_a_regex(text: &str, error: &regex::Error) -> String {
    let said = error.to_string();
    let why = said.lines().last().unwrap_or_default();
    let why = why.trim().trim_start_matches("error: ");
    format!("{text} is not a regular expression: {why}")
}

/// One of the choices of a token.
#[derive(Debug, Default, PartialEq, Eq)]
struct Part {
    /// What was typed, without the quotes.
    text: String,
    /// Whether any of it was in double quotes.
    quoted: bool,
    /// Whether it began with a quote: then nothing at its start is more
    /// than a letter.
    quoted_start: bool,
    /// Where it starts in the text.
    from: usize,
}

/// What was typed, apart at its spaces, and each of those apart at its
/// `|`. What is in double quotes keeps its spaces and its `|`.
fn tokens(text: &str) -> Vec<Vec<Part>> {
    let mut tokens = Vec::new();
    let mut token: Vec<Part> = Vec::new();
    let mut part: Option<Part> = None;
    let mut inside = false;
    for (at, c) in text.char_indices() {
        if c.is_whitespace() && !inside {
            token.extend(part.take());
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
            continue;
        }
        let part = part.get_or_insert_with(|| Part {
            from: at,
            ..Part::default()
        });
        match c {
            '"' => {
                inside = !inside;
                part.quoted_start |= part.text.is_empty() && !part.quoted;
                part.quoted = true;
            }
            '|' if !inside => {
                token.push(std::mem::take(part));
                // The next one starts after the bar, even when it is
                // empty.
                *part = Part {
                    from: at + 1,
                    ..Part::default()
                };
                continue;
            }
            c => part.text.push(c),
        }
    }
    token.extend(part.take());
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

/// A size as it is typed, in bytes: `10mb`, `1.5g`, `300`.
fn size_of(text: &str) -> Option<u64> {
    let digits = text.find(|c: char| !(c.is_ascii_digit() || c == '.'));
    let (number, unit) = text.split_at(digits.unwrap_or(text.len()));
    let number: f64 = number.parse().ok()?;
    let unit: u64 = match unit {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        "t" | "tb" => 1 << 40,
        _ => return None,
    };
    Some((number * unit as f64) as u64)
}

/// The fewest and the most bytes that a `size:` asks for.
fn sizes(text: &str) -> Option<(u64, u64)> {
    if text == "empty" {
        return Some((0, 0));
    }
    if let Some((from, to)) = text.split_once("..") {
        let (from, to) = (size_of(from)?, size_of(to)?);
        return (from <= to).then_some((from, to));
    }
    if let Some(over) = text.strip_prefix('>') {
        return Some((size_of(over)?.checked_add(1)?, u64::MAX));
    }
    if let Some(under) = text.strip_prefix('<') {
        return Some((0, size_of(under)?.checked_sub(1)?));
    }
    let size = size_of(text)?;
    Some((size, size))
}

/// The seconds a day, a month or a year begins and ends with, here
/// where the user is, or a run of days up to now.
fn period(text: &str, now: SystemTime) -> Option<(i64, i64)> {
    use chrono::{Datelike as _, Days, Local, Months, NaiveDate, TimeZone as _};
    let start = |day: NaiveDate| {
        let at = Local.from_local_datetime(&day.and_hms_opt(0, 0, 0)?);
        // An hour that the clocks skip has no midnight: the one after.
        Some(at.earliest().or(at.latest())?.timestamp())
    };
    let today = chrono::DateTime::<Local>::from(now).date_naive();
    match text {
        "today" => return Some((start(today)?, i64::MAX)),
        "yesterday" => {
            return Some((start(today.checked_sub_days(Days::new(1))?)?, start(today)?));
        }
        _ => {}
    }
    if let Some(days) = text.strip_suffix('d')
        && let Ok(days) = days.parse::<u64>()
    {
        let first = today.checked_sub_days(Days::new(days.checked_sub(1)?))?;
        return Some((start(first)?, i64::MAX));
    }
    let mut parts = text.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: Option<u32> = parts.next().map(str::parse).transpose().ok()?;
    let day: Option<u32> = parts.next().map(str::parse).transpose().ok()?;
    if parts.next().is_some() || !(1000..=9999).contains(&year) {
        return None;
    }
    let first = NaiveDate::from_ymd_opt(year, month.unwrap_or(1), day.unwrap_or(1))?;
    let after = match (month, day) {
        (_, Some(_)) => first.checked_add_days(Days::new(1))?,
        (Some(_), None) => first.checked_add_months(Months::new(1))?,
        (None, None) => first.with_year(year + 1)?,
    };
    Some((start(first)?, start(after)?))
}

/// From when until when a `date:` asks for.
fn dates(text: &str, now: SystemTime) -> Option<(i64, i64)> {
    if let Some((from, to)) = text.split_once("..") {
        let (from, to) = (period(from, now)?.0, period(to, now)?.1);
        return (from < to).then_some((from, to));
    }
    if let Some(after) = text.strip_prefix('>') {
        return Some((period(after, now)?.1, i64::MAX));
    }
    if let Some(before) = text.strip_prefix('<') {
        return Some((i64::MIN, period(before, now)?.0));
    }
    period(text, now)
}

/// Whether the whole of `name` fits `pattern`, where `*` is any run of
/// characters and `?` is one. Both are bytes of text in lower case.
pub(super) fn fits(pattern: &[u8], name: &[u8]) -> bool {
    // One character of a name: its first byte and those that go on it.
    let one = |at: usize| {
        let mut end = at + 1;
        while end < name.len() && name[end] & 0xc0 == 0x80 {
            end += 1;
        }
        end
    };
    let (mut p, mut n) = (0, 0);
    // The last `*`, and how much of the name it was tried with.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(b'?') => {
                p += 1;
                n = one(n);
            }
            Some(byte) if *byte == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                // The star takes one character more, and on from there.
                Some((at, took)) => {
                    let took = one(took);
                    star = Some((at, took));
                    p = at + 1;
                    n = took;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|byte| *byte == b'*')
}

/// The ending of a name in lower case: what follows its last dot, when
/// there is something before the dot.
pub(super) fn ending(lower: &[u8]) -> Option<&[u8]> {
    let dot = memchr::memrchr(b'.', lower)?;
    (dot > 0).then(|| &lower[dot + 1..])
}

impl super::Index {
    /// Whether a row is a file, and neither a folder, a link nor
    /// anything else.
    pub fn is_file(&self, row: u32) -> bool {
        self.table().flags[row as usize] == 0
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Building, By, Hits, Index, Order, Want, find};
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    /// As the sample of the table's own tests, with a film of three
    /// megabytes and a letter from long ago.
    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/tax")).unwrap();
        fs::create_dir(at.join("Photos")).unwrap();
        fs::create_dir(at.join("rome.d")).unwrap();
        fs::write(at.join("notes.txt"), "12345").unwrap();
        fs::write(at.join("docs/Letter to Anna.txt"), "Dear Anna").unwrap();
        fs::write(at.join("docs/tax/2026.csv"), "1,2,3").unwrap();
        fs::write(at.join("Photos/Rome 01.JPG"), "jpeg").unwrap();
        fs::write(at.join("Photos/rome 02.jpg"), "jpeg!").unwrap();
        fs::write(at.join("Photos/R\u{f4}me.png"), "").unwrap();
        fs::write(at.join("film.mkv"), vec![0; 3 << 20]).unwrap();
        let old = fs::File::options()
            .write(true)
            .open(at.join("docs/Letter to Anna.txt"))
            .unwrap();
        old.set_modified(at_day(2020, 5, 17) + Duration::from_secs(3600))
            .unwrap();
        dir
    }

    /// The start of a day here.
    fn at_day(year: i32, month: u32, day: u32) -> SystemTime {
        use chrono::TimeZone as _;
        let at = chrono::Local
            .with_ymd_and_hms(year, month, day, 0, 0, 0)
            .earliest()
            .unwrap();
        at.into()
    }

    fn built(root: &Path) -> Index {
        Index::build(root, &Building::default()).unwrap()
    }

    fn found(index: &Index, text: &str) -> Vec<String> {
        found_with(index, &Query::parse(text, false).unwrap())
    }

    fn found_with(index: &Index, query: &Query) -> Vec<String> {
        let found = index.matching(query, 100, &AtomicBool::new(false));
        assert_eq!(found.total, found.rows.len());
        let mut names: Vec<String> = found.rows.iter().map(|row| index.name(*row)).collect();
        names.sort();
        names
    }

    #[test]
    fn plain_words_are_found_as_before() {
        let dir = sample();
        let index = built(dir.path());
        // Whatever the case, and whatever marks the letters have.
        assert_eq!(
            found(&index, "rome"),
            ["Rome 01.JPG", "R\u{f4}me.png", "rome 02.jpg", "rome.d"]
        );
        assert_eq!(found(&index, "r\u{f4}me 02"), ["rome 02.jpg"]);
        assert_eq!(found(&index, "anna LETTER"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "  "), [""; 0]);
        // In quotes, the words and the space between them are one text.
        assert_eq!(found(&index, "\"to anna\""), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "\"anna to\""), [""; 0]);
        // And a star in quotes is a star.
        assert_eq!(found(&index, "\"*\""), [""; 0]);
    }

    #[test]
    fn a_pattern_has_to_fit_the_whole_name() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(found(&index, "*.jpg"), ["Rome 01.JPG", "rome 02.jpg"]);
        assert_eq!(
            found(&index, "ROME*"),
            ["Rome 01.JPG", "R\u{f4}me.png", "rome 02.jpg", "rome.d"]
        );
        assert_eq!(found(&index, "rome ??.*"), [""; 0]);
        assert_eq!(found(&index, "rome*??.j?g"), ["Rome 01.JPG", "rome 02.jpg"]);
        // One `?` is one letter, also one of two bytes.
        assert_eq!(found(&index, "r?me.png"), ["R\u{f4}me.png"]);
        assert_eq!(found(&index, "r??me.png"), [""; 0]);
        assert_eq!(found(&index, "*.txt letter"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "*").len(), 11);
        assert!(fits(b"*a*b*", b"xxaxxbxx"));
        assert!(fits(b"a*a", b"aaa"));
        assert!(!fits(b"a*a", b"ab"));
        assert!(fits(b"", b""));
        assert!(!fits(b"?", b""));
    }

    #[test]
    fn a_regular_expression_is_looked_for_in_each_name() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(
            found(&index, r"regex:^rome \d+\.jpe?g$"),
            ["Rome 01.JPG", "rome 02.jpg"]
        );
        // The box for it makes the whole text one.
        let whole = Query::parse(r"^\d{4}\.csv$", true).unwrap();
        assert_eq!(found_with(&index, &whole), ["2026.csv"]);
        // Words before it still count, and spaces in it are its own.
        assert_eq!(
            found(&index, "anna regex:^letter to"),
            ["Letter to Anna.txt"]
        );
        assert_eq!(found(&index, "2026 regex:^letter to"), [""; 0]);
        let error = Query::parse("regex:(", false).unwrap_err();
        assert!(error.contains("is not a regular expression"), "{error}");
        assert!(Query::parse("regex:", false).unwrap().is_empty());
    }

    #[test]
    fn what_is_found_is_limited_by_size_kind_and_ending() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(found(&index, "size:>1mb"), ["film.mkv"]);
        assert_eq!(found(&index, "size:3mb"), ["film.mkv"]);
        assert_eq!(found(&index, "size:1.5MB..4mb"), ["film.mkv"]);
        // A size is that of a file: the folder with the film in it is
        // not found.
        assert_eq!(
            found(&index, "size:5..9"),
            ["2026.csv", "Letter to Anna.txt", "notes.txt", "rome 02.jpg"]
        );
        assert_eq!(found(&index, "size:empty"), ["R\u{f4}me.png"]);
        assert_eq!(found(&index, "size:<5 size:>0"), ["Rome 01.JPG"]);
        assert_eq!(
            found(&index, "type:folder"),
            ["Photos", "docs", "rome.d", "tax"]
        );
        assert_eq!(found(&index, "type:folder rome"), ["rome.d"]);
        assert_eq!(found(&index, "type:file o").len(), 5);
        assert_eq!(
            found(&index, "TYPE:Pictures"),
            ["Rome 01.JPG", "R\u{f4}me.png", "rome 02.jpg"]
        );
        assert_eq!(found(&index, "type:picture ext:png"), ["R\u{f4}me.png"]);
        assert_eq!(found(&index, "type:video"), ["film.mkv"]);
        assert_eq!(
            found(&index, "ext:.CSV;txt"),
            ["2026.csv", "Letter to Anna.txt", "notes.txt"]
        );
        // A folder has no ending, whatever its name.
        assert_eq!(found(&index, "ext:d"), [""; 0]);
        for wrong in ["size:large", "size:9..5", "type:thing", "ext:", "date:soon"] {
            let error = Query::parse(wrong, false).unwrap_err();
            assert!(error.starts_with(wrong), "{error}");
        }
        // A word with a colon that is no limit is a word.
        assert_eq!(found(&index, "note:x"), [""; 0]);
        let mut query = Query::parse("rome", false).unwrap();
        query.limit("type:picture").unwrap();
        assert_eq!(
            found_with(&index, &query),
            ["Rome 01.JPG", "R\u{f4}me.png", "rome 02.jpg"]
        );
        assert!(query.limit("rome").is_err());
    }

    #[test]
    fn what_is_found_is_limited_by_when_it_was_changed() {
        let dir = sample();
        let index = built(dir.path());
        let all = found(&index, "type:file").len();
        assert_eq!(found(&index, "date:2020"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "date:2020-05"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "date:2020-05-17"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "date:2020-05-18"), [""; 0]);
        assert_eq!(found(&index, "date:2020-04"), [""; 0]);
        assert_eq!(found(&index, "date:<2021"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "date:<2020-05-17"), [""; 0]);
        assert_eq!(found(&index, "date:>2020 type:file").len(), all - 1);
        assert_eq!(found(&index, "date:2019..2020-06"), ["Letter to Anna.txt"]);
        assert_eq!(found(&index, "date:today type:file").len(), all - 1);
        assert_eq!(found(&index, "date:7d type:file").len(), all - 1);
        assert_eq!(found(&index, "date:yesterday"), [""; 0]);
        // What "today" is goes by the time it is asked at.
        let then = at_day(2020, 5, 18) + Duration::from_secs(60);
        let on = |text: &str| found_with(&index, &Query::parse_at(text, false, then).unwrap());
        assert_eq!(on("date:yesterday"), ["Letter to Anna.txt"]);
        assert_eq!(on("date:2d txt letter"), ["Letter to Anna.txt"]);
        assert_eq!(on("date:1d letter"), [""; 0]);
    }

    #[test]
    fn a_search_with_limits_gives_no_more_than_asked_for_and_counts_them_all() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..300 {
            fs::write(dir.path().join(format!("report {i}.txt")), "").unwrap();
        }
        let index = built(dir.path());
        let query = Query::parse("report*.txt", false).unwrap();
        let some = index.matching(&query, 10, &AtomicBool::new(false));
        assert_eq!((some.rows.len(), some.total), (10, 300));
        // Stopped before it began, it has nothing.
        let none = index.matching(&query, 10, &AtomicBool::new(true));
        assert_eq!(none.total, 0);
        assert!(index.is_file(some.rows[0]) && !index.is_file(0));
    }

    /// What `find` gives for a text, in its order, with a star before
    /// the names that are only close.
    fn ordered(index: &Index, text: &str, order: Option<Order>, at_most: usize) -> Vec<String> {
        let query = Query::parse(text, false).unwrap();
        let want = Want {
            order,
            at_most,
            close: true,
        };
        let hits = find(&[index], &query, want, &AtomicBool::new(false));
        (hits.hits.iter())
            .map(|hit| match hit.close {
                true => format!("*{}", index.name(hit.row)),
                false => index.name(hit.row),
            })
            .collect()
    }

    fn changed(path: &Path, year: i32) {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at_day(year, 1, 1)).unwrap();
    }

    #[test]
    fn the_best_fit_is_first_and_then_what_was_changed_last() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir(at.join("report")).unwrap();
        for (name, year) in [
            ("unreported.txt", 2026),
            ("annual report.pdf", 2025),
            ("myReport.doc", 2026),
            ("report 2024.pdf", 2024),
            ("report 2025.pdf", 2025),
            ("report.txt", 2020),
            ("report/inside.txt", 2026),
        ] {
            fs::write(at.join(name), "").unwrap();
            changed(&at.join(name), year);
        }
        let index = built(at);
        let names = ordered(&index, "report", None, 100);
        // The name itself, of the file and of the folder: then names
        // that start with it, the newer first, then words that start
        // with it, then the rest. What is in the folder is not found.
        assert_eq!(names.len(), 7, "{names:?}");
        assert!(
            names[..2].contains(&"report.txt".to_owned())
                && names[..2].contains(&"report".to_owned())
        );
        assert_eq!(
            names[2..],
            [
                "report 2025.pdf",
                "report 2024.pdf",
                "myReport.doc",
                "annual report.pdf",
                "unreported.txt"
            ]
        );
        // No more than asked for, and those are the first.
        assert_eq!(ordered(&index, "report", None, 3)[2], "report 2025.pdf");
    }

    #[test]
    fn an_order_is_over_all_that_was_found() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..300u32 {
            // The largest are neither the first nor the last read.
            let size = (i * 7919) % 300;
            fs::write(
                dir.path().join(format!("report {i}.txt")),
                vec![0; size as usize],
            )
            .unwrap();
        }
        fs::create_dir(dir.path().join("report b")).unwrap();
        fs::write(dir.path().join("report b/report 5.txt"), "").unwrap();
        let index = built(dir.path());
        let by = |by, descending| Some(Order { by, descending });
        let largest = ordered(&index, "report", by(By::Size, true), 3);
        let name_of = |size: u32| {
            let i = (0..300u32).find(|i| (i * 7919) % 300 == size).unwrap();
            format!("report {i}.txt")
        };
        assert_eq!(largest, [name_of(299), name_of(298), name_of(297)]);
        // A folder has no size here: the smallest of all.
        assert_eq!(
            ordered(&index, "report", by(By::Size, false), 1),
            ["report b"]
        );
        // Names as people order them: 2 before 10.
        assert_eq!(
            ordered(&index, "report*.txt", by(By::Name, false), 4),
            [
                "report 0.txt",
                "report 1.txt",
                "report 2.txt",
                "report 3.txt"
            ]
        );
        assert_eq!(
            ordered(&index, "report*.txt", by(By::Name, true), 2),
            ["report 299.txt", "report 298.txt"]
        );
        // By folder, and by name in a folder: the one file in the
        // folder below is the last.
        let by_folder = ordered(&index, "report*.txt", by(By::Folder, false), 400);
        assert_eq!(by_folder.len(), 301);
        assert_eq!(by_folder[..2], ["report 0.txt", "report 1.txt"]);
        assert_eq!(by_folder[300], "report 5.txt");
        let query = Query::parse("report", false).unwrap();
        let want = Want {
            order: by(By::Changed, true),
            at_most: 5,
            close: false,
        };
        let hits = find(&[&index], &query, want, &AtomicBool::new(false));
        assert_eq!((hits.hits.len(), hits.total), (5, 302));
    }

    #[test]
    fn a_word_may_be_in_a_folder_above_and_a_path_is_asked_for() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(found(&index, "tax 2026"), ["2026.csv"]);
        // Alone it is the folder, not all that is in it.
        assert_eq!(found(&index, "tax"), ["tax"]);
        assert_eq!(found(&index, "docs *.csv"), ["2026.csv"]);
        // A limit is not something found in the name.
        assert_eq!(found(&index, "docs type:file"), [""; 0]);
        assert_eq!(found(&index, "path:docs/tax"), ["2026.csv", "tax"]);
        assert_eq!(
            found(&index, "path:DOCS type:file"),
            ["2026.csv", "Letter to Anna.txt"]
        );
        assert_eq!(found(&index, "path:tax/2026.csv"), ["2026.csv"]);
        assert_eq!(found(&index, "-path:docs *.txt"), ["notes.txt"]);
        let error = Query::parse("path:", false).unwrap_err();
        assert!(error.starts_with("path:"), "{error}");
        // The name is found before what only has the word above it.
        fs::write(dir.path().join("docs/docs of 2026.txt"), "").unwrap();
        let index = built(dir.path());
        assert_eq!(
            ordered(&index, "docs 2026", None, 10),
            ["docs of 2026.txt", "2026.csv"]
        );
    }

    #[test]
    fn a_dash_turns_it_round_and_a_bar_asks_for_either() {
        let dir = sample();
        let index = built(dir.path());
        assert_eq!(
            found(&index, "rome -02"),
            ["Rome 01.JPG", "R\u{f4}me.png", "rome.d"]
        );
        assert_eq!(
            found(&index, "rome not:*.jpg -type:folder"),
            ["R\u{f4}me.png"]
        );
        assert_eq!(
            found(&index, "anna|film"),
            ["Letter to Anna.txt", "film.mkv"]
        );
        assert_eq!(
            found(&index, "anna | film"),
            ["Letter to Anna.txt", "film.mkv"]
        );
        assert_eq!(
            found(&index, "anna| film"),
            ["Letter to Anna.txt", "film.mkv"]
        );
        assert_eq!(
            found(&index, "*.csv|*.mkv|\"to anna\""),
            ["2026.csv", "Letter to Anna.txt", "film.mkv"]
        );
        assert_eq!(found(&index, "size:>1mb|ext:csv"), ["2026.csv", "film.mkv"]);
        assert_eq!(found(&index, "-ext:jpg|png type:picture"), [""; 0]);
        assert_eq!(
            found(&index, "-anna|film -type:folder o"),
            ["Rome 01.JPG", "R\u{f4}me.png", "notes.txt", "rome 02.jpg"]
        );
        // Only what is turned round: everything else.
        assert_eq!(found(&index, "-type:file").len(), 4);
        // In quotes a dash and a bar are letters, and a dash alone too.
        assert_eq!(found(&index, "\"-02\""), [""; 0]);
        assert_eq!(found(&index, "\"a|b\""), [""; 0]);
        assert_eq!(found(&index, "-"), [""; 0]);
        assert_eq!(found(&index, "type:file -regex:^r").len(), 4);
    }

    #[test]
    fn names_that_are_close_are_found_when_next_to_nothing_is() {
        let dir = sample();
        let index = built(dir.path());
        // A slip of the keys, and the first letters of the words.
        assert_eq!(ordered(&index, "lettr", None, 10), ["*Letter to Anna.txt"]);
        assert_eq!(ordered(&index, "lta", None, 10), ["*Letter to Anna.txt"]);
        assert_eq!(ordered(&index, "ntoes txt", None, 10), ["*notes.txt"]);
        // What is found as it was typed is first, and not once more.
        assert_eq!(
            ordered(&index, "notes|lettr", None, 10),
            ["notes.txt", "*Letter to Anna.txt"]
        );
        // In quotes it is taken as it is written.
        assert_eq!(ordered(&index, "\"lettr\"", None, 10), [""; 0]);
        // A short word with a wrong letter says nothing.
        assert_eq!(ordered(&index, "fiml", None, 10), [""; 0]);
        // Not asked for, they are not looked for.
        let query = Query::parse("lettr", false).unwrap();
        let mut want = Want {
            order: None,
            at_most: 10,
            close: false,
        };
        let never = AtomicBool::new(false);
        assert_eq!(find(&[&index], &query, want, &never), Hits::default());
        want.close = true;
        let hits = find(&[&index], &query, want, &never);
        assert_eq!((hits.total, hits.close, hits.hits.len()), (0, 1, 1));
        // Nor with enough found without them.
        let dir = tempfile::tempdir().unwrap();
        for i in 0..12 {
            fs::write(dir.path().join(format!("letter {i}.txt")), "").unwrap();
        }
        fs::write(dir.path().join("lettre.txt"), "").unwrap();
        let index = built(dir.path());
        let hits = find(
            &[&index],
            &Query::parse("letter", false).unwrap(),
            want,
            &never,
        );
        assert_eq!((hits.total, hits.close), (12, 0));
        let hits = find(
            &[&index],
            &Query::parse("letter 1", false).unwrap(),
            want,
            &never,
        );
        assert_eq!((hits.total, hits.close), (3, 0));
    }

    #[test]
    fn a_search_is_kept_under_a_folder_and_passes_over_others() {
        let dir = sample();
        let at = dir.path();
        fs::create_dir_all(at.join("code/node_modules/left")).unwrap();
        fs::write(at.join("code/node_modules/left/notes.md"), "").unwrap();
        fs::write(at.join("code/notes.rs"), "").unwrap();
        let index = built(at);
        let names = |query: &Query| {
            let want = Want {
                order: None,
                at_most: 100,
                close: false,
            };
            let hits = find(&[&index], query, want, &AtomicBool::new(false));
            let mut names: Vec<String> =
                (hits.hits.iter()).map(|hit| index.name(hit.row)).collect();
            names.sort();
            (names, hits.total, hits.skipped)
        };
        let mut query = Query::parse("notes", false).unwrap();
        let all = ["notes.md", "notes.rs", "notes.txt"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(names(&query), (all.clone(), 3, 0));
        query.under(&at.join("code"));
        assert_eq!(names(&query).0, ["notes.md", "notes.rs"]);
        // What is in such a folder is counted and not listed: the
        // folder itself is found.
        query.skip(["Node_Modules", ".git", ""]);
        assert_eq!(names(&query), (vec!["notes.rs".to_owned()], 1, 1));
        let mut query = Query::parse("node", false).unwrap();
        query.skip(["node_modules"]);
        assert_eq!(names(&query).0, ["node_modules"]);
        // A folder above the whole table, and one that is not in it.
        let mut query = Query::parse("notes", false).unwrap();
        query.under(at.parent().unwrap());
        assert_eq!(names(&query).0, all);
        query.under(&at.join("no such folder"));
        assert_eq!(names(&query).1, 0);
        query.under(&at.join("code"));
        assert_eq!(index.matching(&query, 10, &AtomicBool::new(false)).total, 2);
    }

    #[test]
    fn several_tables_are_found_in_as_one() {
        let (one, two) = (sample(), sample());
        fs::write(one.path().join("anna.txt"), "").unwrap();
        let tables = [&built(one.path()), &built(two.path())];
        let query = Query::parse("anna", false).unwrap();
        let want = Want {
            order: None,
            at_most: 2,
            close: false,
        };
        let hits = find(&tables, &query, want, &AtomicBool::new(false));
        assert_eq!(hits.total, 3);
        // The name that is the word, then one of the two letters.
        let first = hits.hits[0];
        assert_eq!(
            (first.table, tables[0].name(first.row)),
            (0, "anna.txt".to_owned())
        );
        assert_eq!(hits.hits.len(), 2);
        // Stopped before it began, it has nothing.
        assert_eq!(find(&tables, &query, want, &AtomicBool::new(true)).total, 0);
    }

    #[test]
    fn what_was_typed_is_marked_in_a_name() {
        let marks = |text: &str, name: &str| {
            let query = Query::parse(text, false).unwrap();
            let marked: Vec<&str> = (query.marks(name).into_iter())
                .map(|at| &name[at])
                .collect();
            marked.join("|")
        };
        assert_eq!(marks("anna let", "Letter to Anna.txt"), "Let|Anna");
        // Every place it is at, and what touches is one mark.
        assert_eq!(marks("an na", "banana"), "anana");
        // In the name as it is written, marks and all.
        assert_eq!(marks("rome", "R\u{f4}me.png"), "R\u{f4}me");
        assert_eq!(marks("s", "Stra\u{df}e"), "S|\u{df}");
        // Names that are only close: the part with the slip, and the
        // first letters.
        assert_eq!(marks("lettr", "Letter to Anna.txt"), "Letter");
        assert_eq!(marks("lta", "Letter to Anna.txt"), "L|t|A");
        assert_eq!(marks("regex:\\d+", "rome 02.jpg"), "02");
        // Not what is turned round, nor limits and patterns.
        assert_eq!(marks("-rome *.jpg type:picture", "rome 02.jpg"), "");
    }
}
