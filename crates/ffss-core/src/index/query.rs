//! What a search of the table of names can ask for beyond a part of a
//! name: a pattern with `*` and `?`, a regular expression, and limits on
//! the size, the date and the kind of what is found.
//!
//! A [`Query`] is made of the text the user typed ([`Query::parse`]):
//!
//! - **A word** has to be in the name, whatever the case. Words in
//!   double quotes are one word with its spaces, taken as it is written.
//! - **A word with `*` or `?`** is a pattern the whole name has to fit:
//!   `*` stands for any run of characters and `?` for one, so `*.jpg`
//!   is every name that ends so and `rome*` every name that starts so.
//! - **`regex:`** makes the rest of the text a regular expression that
//!   has to be found in the name.
//! - **`size:`**, **`date:`**, **`ext:`** and **`type:`** limit what is
//!   found: `size:>10mb`, `size:1kb..2mb`, `date:today`, `date:7d` (the
//!   last seven days), `date:2026-11`, `date:<2026`, `ext:jpg;png`,
//!   `type:picture`, `type:folder`. A size and an ending are those of
//!   files, so they find no folder.
//!
//! All of them have to hold for a row. A text of plain words is still
//! searched by [`Index::search`], in one pass over the block of names; any
//! other is asked of each row in turn ([`Index::matching`]), on every
//! core, which for ten million names takes a few tenths of a second at
//! most. There is nothing kept for it beside the columns the table has.

use super::{FOLDER, Found, GONE, Index, Table, push_lower};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::SystemTime;

/// What a search asks of a row. See the module.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// The texts a name must contain, in lower case.
    words: Vec<Vec<u8>>,
    /// The patterns a whole name must fit, in lower case.
    patterns: Vec<Vec<u8>>,
    /// What must be found in a name as the disk has it.
    regex: Option<regex::bytes::Regex>,
    /// Folders only, or only what is not a folder.
    folder: Option<bool>,
    /// The fewest and the most bytes a file may have.
    size: Option<(u64, u64)>,
    /// From when until when it was changed, in seconds since 1970: the
    /// first is in, the second is not.
    date: Option<(i64, i64)>,
    /// The endings a name may have, one of each list, in lower case.
    endings: Vec<Vec<Vec<u8>>>,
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
            query.set_regex(text)?;
            return Ok(query);
        }
        for (word, quoted, from) in words_of(text) {
            if quoted {
                query.word(&word);
                continue;
            }
            let lower = word.to_lowercase();
            if lower.starts_with("regex:") {
                // To the end of the text, spaces and all.
                query.set_regex(&text[from + "regex:".len()..])?;
                break;
            }
            if !query.limit_at(&word, now)? {
                match word.contains(['*', '?']) {
                    true => query.pattern(&word),
                    false => query.word(&word),
                }
            }
        }
        Ok(query)
    }

    /// Adds one limit as it is typed, `size:>1mb` or `type:picture`.
    pub fn limit(&mut self, word: &str) -> Result<(), String> {
        match self.limit_at(word, SystemTime::now())? {
            true => Ok(()),
            false => Err(format!("{word} is not a limit on size, date or kind")),
        }
    }

    /// Whether it asks for nothing, and so finds nothing.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
            && self.patterns.is_empty()
            && self.regex.is_none()
            && self.folder.is_none()
            && self.size.is_none()
            && self.date.is_none()
            && self.endings.is_empty()
    }

    /// The text for [`Index::search`], when it is words and no more.
    fn plain(&self) -> Option<String> {
        let only_words = self.patterns.is_empty()
            && self.regex.is_none()
            && self.folder.is_none()
            && self.size.is_none()
            && self.date.is_none()
            && self.endings.is_empty();
        let apart = |word: &Vec<u8>| !word.iter().any(u8::is_ascii_whitespace);
        if !only_words || !self.words.iter().all(apart) {
            return None;
        }
        let words: Option<Vec<&str>> = (self.words.iter())
            .map(|word| std::str::from_utf8(word).ok())
            .collect();
        Some(words?.join(" "))
    }

    fn word(&mut self, word: &str) {
        if !word.is_empty() {
            let mut lower = Vec::with_capacity(word.len());
            push_lower(word.as_bytes(), &mut lower);
            self.words.push(lower);
        }
    }

    fn pattern(&mut self, word: &str) {
        let mut lower = Vec::with_capacity(word.len());
        push_lower(word.as_bytes(), &mut lower);
        self.patterns.push(lower);
    }

    fn set_regex(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        let built = regex::bytes::RegexBuilder::new(text)
            .case_insensitive(true)
            .build();
        self.regex = Some(built.map_err(|e| not_a_regex(text, &e))?);
        Ok(())
    }

    /// Takes `word` as a limit. False when it is not one: a word like
    /// any other.
    fn limit_at(&mut self, word: &str, now: SystemTime) -> Result<bool, String> {
        let Some((name, value)) = word.split_once(':') else {
            return Ok(false);
        };
        let value = value.to_lowercase();
        match name.to_lowercase().as_str() {
            "size" => {
                let (from, to) = sizes(&value).ok_or_else(|| {
                    format!(
                        "{word} is not a size. Write it like size:>10mb, size:<1kb or size:1mb..2gb"
                    )
                })?;
                let (a, b) = self.size.unwrap_or((0, u64::MAX));
                self.size = Some((a.max(from), b.min(to)));
            }
            "date" => {
                let (from, to) = dates(&value, now).ok_or_else(|| {
                    format!(
                        "{word} is not a date. Write it like date:today, date:7d, date:2026-11 or date:<2026"
                    )
                })?;
                let (a, b) = self.date.unwrap_or((i64::MIN, i64::MAX));
                self.date = Some((a.max(from), b.min(to)));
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
                self.endings.push(endings);
            }
            "type" => match value.as_str() {
                "folder" | "folders" => self.folder = Some(true),
                "file" | "files" => self.folder = Some(false),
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
                    self.endings.push(endings.collect());
                }
            },
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// What a regular expression that could not be read is answered with:
/// the last line of what the library says, which names the mistake.
fn not_a_regex(text: &str, error: &regex::Error) -> String {
    let said = error.to_string();
    let why = said.lines().last().unwrap_or_default();
    let why = why.trim().trim_start_matches("error: ");
    format!("{text} is not a regular expression: {why}")
}

/// The words of a text with where each starts, and whether it was in
/// double quotes: such a word keeps its spaces.
fn words_of(text: &str) -> Vec<(String, bool, usize)> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut inside, mut from) = (false, false, 0);
    for (at, c) in text.char_indices() {
        if word.is_empty() && !quoted {
            from = at;
        }
        match c {
            '"' => {
                inside = !inside;
                quoted = true;
            }
            c if c.is_whitespace() && !inside => {
                if !word.is_empty() || quoted {
                    words.push((std::mem::take(&mut word), quoted, from));
                }
                quoted = false;
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push((word, quoted, from));
    }
    words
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
fn fits(pattern: &[u8], name: &[u8]) -> bool {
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
fn ending(lower: &[u8]) -> Option<&[u8]> {
    let dot = memchr::memrchr(b'.', lower)?;
    (dot > 0).then(|| &lower[dot + 1..])
}

impl Index {
    /// Whether a row is a file, and neither a folder, a link nor
    /// anything else.
    pub fn is_file(&self, row: u32) -> bool {
        self.table().flags[row as usize] == 0
    }

    /// The rows that `query` asks for: at most `at_most` of them, those
    /// nearest the root first, and how many there are in all. It ends
    /// early, with what it has, when `stop` is set.
    pub fn matching(&self, query: &Query, at_most: usize, stop: &AtomicBool) -> Found {
        if query.is_empty() {
            return Found::default();
        }
        if let Some(text) = query.plain() {
            return self.search(&text, at_most, stop);
        }
        // Held for this one look through the rows.
        let table = self.table();
        table.matching(query, at_most, stop)
    }
}

impl Table {
    /// See [`Index::matching`], for a query that is more than words.
    fn matching(&self, query: &Query, at_most: usize, stop: &AtomicBool) -> Found {
        let words: Vec<_> = (query.words.iter())
            .map(memchr::memmem::Finder::new)
            .collect();
        let fits_row = |row: usize| {
            // Not a name that is on the disk no longer.
            if self.flags[row] & GONE != 0 {
                return false;
            }
            let folder = self.flags[row] & FOLDER != 0;
            if query.folder.is_some_and(|wanted| wanted != folder) {
                return false;
            }
            if let Some((from, to)) = query.size
                && (folder || self.size[row] < from || self.size[row] > to)
            {
                return false;
            }
            if let Some((from, to)) = query.date
                && (self.modified[row] < from || self.modified[row] >= to)
            {
                return false;
            }
            let name = self.name_at[row] as usize..self.name_at[row + 1] as usize;
            let lower = &self.lower[name.clone()];
            if !query.endings.is_empty() {
                let Some(ending) = ending(lower).filter(|_| !folder) else {
                    return false;
                };
                if !(query.endings.iter()).all(|any| any.iter().any(|one| one == ending)) {
                    return false;
                }
            }
            words.iter().all(|word| word.find(lower).is_some())
                && query.patterns.iter().all(|pattern| fits(pattern, lower))
                && (query.regex.as_ref()).is_none_or(|regex| regex.is_match(&self.names[name]))
        };
        let part = |from: usize, to: usize| {
            let mut found = Found::default();
            for row in from..to {
                // Asked now and then, so that it can be stopped.
                if (row - from).is_multiple_of(4096) && stop.load(Relaxed) {
                    break;
                }
                if fits_row(row) {
                    found.total += 1;
                    if found.rows.len() < at_most {
                        found.rows.push(row as u32);
                    }
                }
            }
            found
        };
        // The root has no name and is not looked for.
        let rows = self.rows();
        let parts = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
        // Not worth a thread for less than some ten thousand names.
        let parts = parts.min(rows / (1 << 14) + 1);
        let found: Vec<Found> = match parts {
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
        let mut all = Found::default();
        for some in found {
            all.total += some.total;
            let room = at_most - all.rows.len();
            all.rows.extend(some.rows.into_iter().take(room));
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::super::Building;
    use super::*;
    use std::fs;
    use std::path::Path;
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
        assert_eq!(
            found(&index, "rome"),
            ["Rome 01.JPG", "rome 02.jpg", "rome.d"]
        );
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
            ["Rome 01.JPG", "rome 02.jpg", "rome.d"]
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
        assert_eq!(found(&index, "type:file o").len(), 4);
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
        assert_eq!(found_with(&index, &query), ["Rome 01.JPG", "rome 02.jpg"]);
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
}
