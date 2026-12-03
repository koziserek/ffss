//! Looking for a text inside files: which of many files have it, and the
//! first line of each that does.
//!
//! The names come from a table of names ([`crate::index`]), already
//! narrowed by what was asked of the name, the size, the date and the
//! kind; the files themselves are read from the disk, since nothing
//! keeps what is in them. So this is as slow as reading the files is,
//! and it runs on threads of its own ([`start`]), says how far it is
//! ([`Search`]) and can be stopped.
//!
//! - **What is looked for** ([`Text`]) is a text, found whatever its
//!   case, or a regular expression. Either is looked for line by line:
//!   it does not reach from one line into the next.
//! - **A file is read a piece at a time**, never whole, so a file of
//!   many gigabytes takes no more memory than a small one.
//! - **A file that is not text is left out**: one with a zero byte near
//!   its start, as programs, pictures, films and archives have. What is
//!   written in a PDF or an office document is packed inside it and is
//!   not found either.
//! - **Only files are read**, not links and not the things that are
//!   neither files nor folders, which may never answer.

use crate::index::Index;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// How much of a file is read at once.
const PIECE: usize = 256 << 10;
/// How far into a file a zero byte says that it is not text.
const LOOKED_AT: usize = 8 << 10;
/// How much of a piece without the end of a line is looked through once
/// more with the next: a text that lies across the two is found then.
const KEPT: usize = 4 << 10;
/// The most of a line that is shown, in bytes.
const SHOWN: usize = 240;
/// How many files are read at once at most.
const READERS: usize = 8;

/// What is looked for in files.
#[derive(Debug, Clone)]
pub struct Text {
    regex: regex::bytes::Regex,
}

impl Text {
    /// A text to find whatever its case, or with `regex` a regular
    /// expression. An error says what is wrong with it, in words for the
    /// user.
    pub fn new(text: &str, regex: bool) -> Result<Text, String> {
        let pattern = match regex {
            true => text.to_owned(),
            false => regex::escape(text),
        };
        let built = regex::bytes::RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .multi_line(true)
            .build();
        match built {
            Ok(regex) => Ok(Text { regex }),
            Err(e) => {
                let said = e.to_string();
                let why = said.lines().last().unwrap_or_default();
                let why = why.trim().trim_start_matches("error: ");
                Err(format!("{text} is not a regular expression: {why}"))
            }
        }
    }
}

impl Text {
    /// Where the text is in `line`, a line as it is shown: the part of
    /// it to mark.
    pub fn place_in(&self, line: &str) -> Option<std::ops::Range<usize>> {
        let found = self.regex.find(line.as_bytes())?.range();
        let whole = line.is_char_boundary(found.start) && line.is_char_boundary(found.end);
        (whole && !found.is_empty()).then_some(found)
    }
}

/// A line of a file that has the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Which line of the file, the first being 1.
    pub number: u64,
    /// The line around the text, as it is shown: cut short when it is
    /// long.
    pub text: String,
}

/// The first line of `file` that has `text`. None when no line has it,
/// when the file is not text, and when `stop` was set before the end.
pub fn first_line(file: &Path, text: &Text, stop: &AtomicBool) -> io::Result<Option<Line>> {
    let mut from = std::fs::File::open(file)?;
    let mut piece = vec![0u8; PIECE];
    // How much of the piece is filled, and how many lines came before.
    let (mut filled, mut lines) = (0, 0u64);
    let mut first = true;
    loop {
        if stop.load(Relaxed) {
            return Ok(None);
        }
        let mut end = false;
        while filled < piece.len() {
            match from.read(&mut piece[filled..]) {
                Ok(0) => {
                    end = true;
                    break;
                }
                Ok(read) => filled += read,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if std::mem::take(&mut first) && piece[..filled.min(LOOKED_AT)].contains(&0) {
            return Ok(None);
        }
        // Up to the last line that is whole: the rest waits for more.
        let whole = match end {
            true => filled,
            false => memchr::memrchr(b'\n', &piece[..filled]).map_or(filled, |at| at + 1),
        };
        if let Some(hit) = text.regex.find(&piece[..whole]) {
            let before = &piece[..hit.start()];
            let line = memchr::memrchr(b'\n', before).map_or(0, |at| at + 1);
            let line_end = memchr::memchr(b'\n', &piece[hit.start()..whole])
                .map_or(whole, |at| hit.start() + at);
            let number = lines + memchr::memchr_iter(b'\n', before).count() as u64 + 1;
            return Ok(Some(Line {
                number,
                text: shown(&piece[line..line_end], hit.start() - line),
            }));
        }
        if end {
            return Ok(None);
        }
        lines += memchr::memchr_iter(b'\n', &piece[..whole]).count() as u64;
        // A piece that is one long line: its end is looked at again.
        let kept = match whole == filled {
            true => filled - KEPT.min(filled),
            false => whole,
        };
        piece.copy_within(kept..filled, 0);
        filled -= kept;
    }
}

/// A line as it is shown, where the text that was looked for is at
/// `found`: from a little before it when the line is long.
fn shown(line: &[u8], found: usize) -> String {
    let from = match found > SHOWN / 2 {
        true => found - SHOWN / 4,
        false => 0,
    };
    let to = line.len().min(from + SHOWN);
    let text = String::from_utf8_lossy(&line[from..to]);
    let text: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let (before, after) = (
        if from > 0 { "…" } else { "" },
        if to < line.len() { "…" } else { "" },
    );
    format!("{before}{}{after}", text.trim())
}

/// A file that has the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Which of the tables it is in, and its row there.
    pub table: usize,
    pub row: u32,
    pub path: PathBuf,
    pub line: Line,
    /// Its place among all the files that were to be read.
    at: usize,
}

/// How far a search inside files is, read by the window while it runs.
#[derive(Debug, Default)]
pub struct Search {
    /// Set to ask it to stop.
    pub stop: AtomicBool,
    /// How many files there are to read.
    pub files: u64,
    /// How many of them were read so far, or left out.
    pub read: AtomicU64,
    /// How many could not be read.
    pub unreadable: AtomicU64,
    done: AtomicBool,
    full: AtomicBool,
    found: Mutex<Vec<Hit>>,
}

impl Search {
    /// The files found so far, in the order of the tables.
    pub fn found(&self) -> Vec<Hit> {
        let mut found = self.found.lock().map(|f| f.clone()).unwrap_or_default();
        found.sort_by_key(|hit| hit.at);
        found
    }

    /// How many were found so far.
    pub fn count(&self) -> usize {
        self.found.lock().map_or(0, |found| found.len())
    }

    /// Whether it has ended: every file was read, it was stopped, or it
    /// found as many as it was asked for.
    pub fn is_done(&self) -> bool {
        self.done.load(Relaxed)
    }

    /// Whether it ended because it found as many as it was asked for:
    /// there may be more.
    pub fn is_full(&self) -> bool {
        self.full.load(Relaxed)
    }
}

/// Looks for `text` in the files at the rows of each table, on threads
/// of its own, until it has `at_most` of them. A row that is not a file
/// is left out.
pub fn start(files: Vec<(Arc<Index>, Vec<u32>)>, text: Text, at_most: usize) -> Arc<Search> {
    let search = Arc::new(Search {
        files: files.iter().map(|(_, rows)| rows.len() as u64).sum(),
        ..Search::default()
    });
    let shared = search.clone();
    std::thread::spawn(move || {
        let search = &*shared;
        let next = AtomicUsize::new(0);
        let readers = std::thread::available_parallelism().map_or(2, |n| n.get().min(READERS));
        let reader = || {
            loop {
                let at = next.fetch_add(1, Relaxed);
                if at as u64 >= search.files || search.stop.load(Relaxed) {
                    return;
                }
                // The table this one is in, and its row there.
                let mut within = at;
                let Some((table, (index, rows))) =
                    files.iter().enumerate().find(|(_, (_, rows))| {
                        let here = within < rows.len();
                        if !here {
                            within -= rows.len();
                        }
                        here
                    })
                else {
                    return;
                };
                let row = rows[within];
                if index.is_file(row) && index.size(row) > 0 {
                    let path = index.path(row);
                    match first_line(&path, &text, &search.stop) {
                        Ok(Some(line)) => {
                            let hit = Hit {
                                table,
                                row,
                                path,
                                line,
                                at,
                            };
                            if let Ok(mut found) = search.found.lock()
                                && found.len() < at_most
                            {
                                found.push(hit);
                                if found.len() == at_most {
                                    search.full.store(true, Relaxed);
                                    search.stop.store(true, Relaxed);
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(_) => {
                            search.unreadable.fetch_add(1, Relaxed);
                        }
                    }
                }
                search.read.fetch_add(1, Relaxed);
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..readers {
                scope.spawn(reader);
            }
        });
        search.done.store(true, Relaxed);
    });
    search
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Building, Query};
    use std::fs;
    use std::time::{Duration, Instant};

    fn line_of(file: &Path, text: &str, regex: bool) -> Option<(u64, String)> {
        let text = Text::new(text, regex).unwrap();
        let line = first_line(file, &text, &AtomicBool::new(false)).unwrap();
        line.map(|line| (line.number, line.text))
    }

    #[test]
    fn the_first_line_with_a_text_is_found_whatever_the_case() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("letter.txt");
        fs::write(
            &file,
            "Dear Anna,\n\n  the cat is fine.\r\nThe CAT sleeps.\n",
        )
        .unwrap();
        assert_eq!(
            line_of(&file, "cat", false),
            Some((3, "the cat is fine.".into()))
        );
        assert_eq!(
            line_of(&file, "CAT SLEEPS", false),
            Some((4, "The CAT sleeps.".into()))
        );
        assert_eq!(
            line_of(&file, "dear", false),
            Some((1, "Dear Anna,".into()))
        );
        assert_eq!(line_of(&file, "dog", false), None);
        // What a regular expression means by a sign is only a sign here.
        assert_eq!(line_of(&file, "fine.", false).map(|l| l.0), Some(3));
        assert_eq!(line_of(&file, "f.ne", false), None);
        assert_eq!(line_of(&file, "f.ne", true).map(|l| l.0), Some(3));
        assert_eq!(
            line_of(&file, r"^the \w+ sleeps\.$", true).map(|l| l.0),
            Some(4)
        );
        // Not from one line into the next.
        assert_eq!(line_of(&file, "anna,.*the", true), None);
        assert!(
            Text::new("(", true)
                .unwrap_err()
                .contains("is not a regular expression")
        );
        assert!(Text::new("(", false).is_ok());
        assert!(
            first_line(
                &dir.path().join("gone"),
                &Text::new("a", false).unwrap(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }

    #[test]
    fn letters_beyond_ascii_are_found_in_either_case() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "one\n\u{c9}t\u{e9} \u{e0} Z\u{fc}rich\n").unwrap();
        assert_eq!(line_of(&file, "\u{e9}T\u{c9}", false).map(|l| l.0), Some(2));
        assert_eq!(line_of(&file, "z\u{dc}rich", false).map(|l| l.0), Some(2));
    }

    #[test]
    fn a_text_is_found_far_into_a_large_file_and_across_its_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.txt");
        // Lines of many lengths, so that the pieces end anywhere.
        let mut text = String::new();
        let mut lines = 0u64;
        while text.len() < 3 * PIECE + 1000 {
            lines += 1;
            text.push_str(&format!(
                "line {lines} {}\n",
                "x".repeat((lines % 97) as usize)
            ));
        }
        text.push_str("the needle is here\n");
        fs::write(&file, &text).unwrap();
        assert_eq!(
            line_of(&file, "needle", false),
            Some((lines + 1, "the needle is here".into()))
        );
        assert_eq!(
            line_of(&file, &format!("^line {} ", lines - 3), true).map(|l| l.0),
            Some(lines - 3)
        );
        // One line longer than a piece, with the text across two pieces.
        let mut long = "y".repeat(PIECE - 3);
        long.push_str("needle");
        long.push_str(&"z".repeat(PIECE));
        fs::write(&file, &long).unwrap();
        let (number, shown) = line_of(&file, "needle", false).unwrap();
        assert_eq!(number, 1);
        assert!(
            shown.contains("needle") && shown.len() < SHOWN + 10,
            "{shown}"
        );
        assert!(shown.starts_with('…') && shown.ends_with('…'));
    }

    #[test]
    fn a_file_that_is_not_text_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("program");
        fs::write(&file, b"\x7fELF\0\0\0needle\n").unwrap();
        assert_eq!(line_of(&file, "needle", false), None);
        fs::write(&file, b"").unwrap();
        assert_eq!(line_of(&file, "needle", false), None);
    }

    fn wait(search: &Search) {
        let began = Instant::now();
        while !search.is_done() {
            assert!(began.elapsed() < Duration::from_secs(30), "it never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_files_of_a_table_that_have_a_text_are_found_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::create_dir_all(at.join("docs/old")).unwrap();
        fs::write(at.join("a.txt"), "nothing\n").unwrap();
        fs::write(at.join("b.txt"), "first\nDear Anna\n").unwrap();
        fs::write(at.join("docs/c.md"), "dear anna, again\n").unwrap();
        fs::write(at.join("docs/old/d.txt"), "dear anna").unwrap();
        fs::write(at.join("docs/anna"), "about someone else\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(at.join("b.txt"), at.join("link.txt")).unwrap();
        let index = Arc::new(Index::build(at, &Building::default()).unwrap());
        let rows_of = |text: &str| {
            let query = Query::parse(text, false).unwrap();
            (index.matching(&query, usize::MAX, &AtomicBool::new(false))).rows
        };
        let all = rows_of("type:file");
        let files = all.len() as u64;
        let text = Text::new("dear anna", false).unwrap();
        let search = start(vec![(index.clone(), all.clone())], text.clone(), 100);
        wait(&search);
        let found = search.found();
        let paths: Vec<_> = found.iter().map(|hit| hit.path.clone()).collect();
        assert_eq!(
            paths,
            [
                at.join("b.txt"),
                at.join("docs/c.md"),
                at.join("docs/old/d.txt")
            ]
        );
        assert_eq!(
            found[0].line,
            Line {
                number: 2,
                text: "Dear Anna".into()
            }
        );
        assert_eq!(index.path(found[1].row), at.join("docs/c.md"));
        assert_eq!((search.files, search.read.load(Relaxed)), (files, files));
        assert_eq!(search.unreadable.load(Relaxed), 0);
        assert!(!search.is_full() && search.count() == 3);
        // Only among the names that were asked for.
        let search = start(vec![(index.clone(), rows_of("*.md"))], text.clone(), 100);
        wait(&search);
        assert_eq!(search.found().len(), 1);
        // No more than asked for, and it says that there may be more.
        let search = start(vec![(index.clone(), all.clone())], text.clone(), 2);
        wait(&search);
        assert!(search.is_full() && search.count() == 2);
        // In two tables, those of the first come first.
        let search = start(
            vec![
                (index.clone(), rows_of("*.md")),
                (index.clone(), rows_of("b.txt")),
            ],
            text.clone(),
            100,
        );
        wait(&search);
        let tables: Vec<_> = search.found().iter().map(|hit| hit.table).collect();
        assert_eq!(tables, [0, 1]);
        // A file that is gone since the table was read is counted.
        fs::remove_file(at.join("b.txt")).unwrap();
        let search = start(vec![(index.clone(), all)], text, 100);
        wait(&search);
        assert_eq!((search.count(), search.unreadable.load(Relaxed)), (2, 1));
    }
}
