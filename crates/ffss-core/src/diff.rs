//! Two files held against each other, line by line: which lines are
//! the same, which are only in the first, and which only in the second.
//! The lines that are the same are kept only around a change, a few
//! before and after, and the rest is said as how many lines are left
//! out.
//!
//! Two files that are not text are held against each other byte by
//! byte, and the first place where they differ is said.
//!
//! Only this module names the library that finds the lines in common
//! (`similar`).

use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// How many lines that are the same are shown before and after a
/// change.
const AROUND: usize = 3;

/// How much of each file is read, at most: a diff of larger texts takes
/// too long to be waited for.
pub const LARGEST: u64 = 8 * 1024 * 1024;

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// In both files: its number in each, counted from 1.
    Same(usize, usize, String),
    /// Only in the first file.
    Gone(usize, String),
    /// Only in the second file.
    Came(usize, String),
    /// Lines that are the same, left out: how many.
    Skipped(usize),
}

/// What two files are to each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diff {
    /// The same bytes.
    Same,
    /// Two texts, and their lines.
    Text {
        lines: Vec<Line>,
        gone: usize,
        came: usize,
    },
    /// Not both text: where the bytes first differ, as an offset from
    /// the start, and the sizes.
    Bytes { at: u64, sizes: (u64, u64) },
}

/// Holds the file `a` against `b`.
pub fn files(a: &Path, b: &Path) -> Result<Diff, String> {
    let read = |path: &Path| -> Result<Vec<u8>, String> {
        let file = std::fs::File::open(path)
            .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        if size > LARGEST {
            return Err(format!(
                "{} is larger than {}: only smaller files are compared line by line",
                path.display(),
                crate::size::human(LARGEST)
            ));
        }
        let mut bytes = Vec::new();
        (file.take(LARGEST).read_to_end(&mut bytes))
            .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        Ok(bytes)
    };
    let (x, y) = (read(a)?, read(b)?);
    Ok(bytes(&x, &y))
}

/// Holds the bytes `x` against `y`, as text where both are.
pub fn bytes(x: &[u8], y: &[u8]) -> Diff {
    if x == y {
        return Diff::Same;
    }
    match (text(x), text(y)) {
        (Some(x), Some(y)) => texts(x, y),
        _ => Diff::Bytes {
            at: (x.iter().zip(y).position(|(a, b)| a != b)).unwrap_or(x.len().min(y.len())) as u64,
            sizes: (x.len() as u64, y.len() as u64),
        },
    }
}

/// The bytes as text, unless they are not: not UTF-8, or with a nul.
fn text(bytes: &[u8]) -> Option<&str> {
    match memchr::memchr(0, bytes) {
        Some(_) => None,
        None => std::str::from_utf8(bytes).ok(),
    }
}

/// Holds the text `x` against `y`.
pub fn texts(x: &str, y: &str) -> Diff {
    if x == y {
        return Diff::Same;
    }
    let diff = similar::TextDiff::configure()
        .timeout(Duration::from_secs(5))
        .diff_lines(x, y);
    let (mut lines, mut gone, mut came) = (Vec::new(), 0, 0);
    let mut shown_old = 0;
    for group in diff.grouped_ops(AROUND) {
        let first = group.first().map(|op| op.old_range().start).unwrap_or(0);
        if first > shown_old {
            lines.push(Line::Skipped(first - shown_old));
        }
        for op in &group {
            for change in diff.iter_changes(op) {
                let text = change.value().trim_end_matches(['\n', '\r']).to_owned();
                match (change.old_index(), change.new_index()) {
                    (Some(o), Some(n)) => lines.push(Line::Same(o + 1, n + 1, text)),
                    (Some(o), None) => {
                        gone += 1;
                        lines.push(Line::Gone(o + 1, text));
                    }
                    (None, Some(n)) => {
                        came += 1;
                        lines.push(Line::Came(n + 1, text));
                    }
                    (None, None) => {}
                }
            }
        }
        shown_old = group
            .last()
            .map(|op| op.old_range().end)
            .unwrap_or(shown_old);
    }
    let left = diff.old_len().saturating_sub(shown_old);
    if left > 0 {
        lines.push(Line::Skipped(left));
    }
    Diff::Text { lines, gone, came }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_lines_around_a_change() {
        let x: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        let y = x.replace("line 10\n", "line ten\n") + "line 21\n";
        let Diff::Text { lines, gone, came } = texts(&x, &y) else {
            panic!("not text");
        };
        assert_eq!((gone, came), (1, 2));
        assert_eq!(lines[0], Line::Skipped(6));
        assert_eq!(lines[1], Line::Same(7, 7, "line 7".into()));
        assert!(lines.contains(&Line::Gone(10, "line 10".into())));
        assert!(lines.contains(&Line::Came(10, "line ten".into())));
        assert_eq!(lines.last(), Some(&Line::Came(21, "line 21".into())));
        assert!(lines.contains(&Line::Skipped(6)));
    }

    #[test]
    fn the_same_and_bytes() {
        assert_eq!(bytes(b"abc", b"abc"), Diff::Same);
        assert_eq!(
            bytes(b"ab\0cd", b"ab\0xd"),
            Diff::Bytes {
                at: 3,
                sizes: (5, 5)
            }
        );
        assert_eq!(
            bytes(&[0xff, 1], &[0xff]),
            Diff::Bytes {
                at: 1,
                sizes: (2, 1)
            }
        );
    }

    #[test]
    fn reads_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "one\ntwo\n").unwrap();
        std::fs::write(&b, "one\n2\n").unwrap();
        assert!(matches!(
            files(&a, &b),
            Ok(Diff::Text {
                gone: 1,
                came: 1,
                ..
            })
        ));
        assert!(files(&a, &dir.path().join("none")).is_err());
    }
}
