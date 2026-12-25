//! The highlights and notes in PDF files.
//!
//! A reader that marks a PDF file (a highlight, an underline, a note on
//! the margin) writes an annotation into it: what kind it is, the
//! words typed with it, when it was made and where on the page it
//! lies. The words that were marked are not in it, only where they lie,
//! so a highlight is shown by its page and the words typed with it.
//!
//! - The file is a node, with the tags the disk keeps on it
//!   (`tags.rs`).
//! - Each mark is a node tied to its file, dated by the mark (or by the
//!   file, where the mark says nothing), with the words of its note
//!   that have `#` before them as its tags.
//!
//! The file is read by `hayro-syntax`, which `hayro`, the reader of the
//! Preview pane, is built on. It is young, and a file it cannot cope
//! with may make it panic: that is caught, and the file is still a
//! node, with no marks.

use std::path::Path;

use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, Name, String as PdfString};

use super::{EdgeKind, Graph, Node, NodeKind, Progress, changed, files_under};

/// A file larger than this is a node without its marks: reading it
/// whole would take too long and too much memory.
const LARGEST: u64 = 256 * 1024 * 1024;

/// One mark in a PDF file.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    /// Counted from 1.
    pub page: usize,
    /// `Highlight`, `Underline`, `Text` (a note on the margin)...
    pub kind: String,
    pub note: Option<String>,
    /// When it was made, as `D:20260614103000+02'00'` says it.
    pub at: Option<i64>,
}

/// The kinds of annotation that are a reader's mark, and not a link or
/// a field of a form.
const MARKS: &[&str] = &[
    "Highlight",
    "Underline",
    "StrikeOut",
    "Squiggly",
    "Text",
    "FreeText",
    "Ink",
];

/// The marks in the PDF file whose bytes are `data`. None for a file
/// that cannot be read.
pub fn marks(data: Vec<u8>) -> Option<Vec<Mark>> {
    let read = std::panic::catch_unwind(move || {
        let pdf = Pdf::new(data).ok()?;
        let mut found = Vec::new();
        for (at, page) in pdf.pages().iter().enumerate() {
            let Some(annots) = page.raw().get::<Array>(b"Annots") else {
                continue;
            };
            for annot in annots.iter::<Dict>() {
                let Some(kind) = annot.get::<Name>(b"Subtype") else {
                    continue;
                };
                let kind = String::from_utf8_lossy(kind.as_ref()).into_owned();
                if !MARKS.contains(&kind.as_str()) {
                    continue;
                }
                let text = |key: &[u8]| annot.get::<PdfString>(key).map(|s| decode(&s[..]));
                found.push(Mark {
                    page: at + 1,
                    kind,
                    note: text(b"Contents").filter(|t| !t.trim().is_empty()),
                    at: text(b"M")
                        .or_else(|| text(b"CreationDate"))
                        .and_then(|d| date(&d)),
                });
            }
        }
        Some(found)
    });
    read.ok().flatten()
}

/// A text of a PDF file: UTF-16 where it starts with its mark, else
/// the bytes as they are.
fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, rest @ ..] => {
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8(bytes.to_vec())
            .unwrap_or_else(|_| bytes.iter().map(|b| char::from(*b)).collect()),
    }
}

/// A date as a PDF file writes it, `D:YYYYMMDDHHmmSS` and a zone,
/// as seconds since 1970 by the clock of the zone it names.
pub fn date(text: &str) -> Option<i64> {
    let digits: String = text
        .trim_start_matches("D:")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let part = |from: usize, len: usize, or: u32| {
        digits
            .get(from..from + len)
            .and_then(|p| p.parse::<u32>().ok())
            .unwrap_or(or)
    };
    let year = digits.get(0..4)?.parse::<i32>().ok()?;
    let day = chrono::NaiveDate::from_ymd_opt(year, part(4, 2, 1), part(6, 2, 1))?;
    let time = day.and_hms_opt(part(8, 2, 0), part(10, 2, 0), part(12, 2, 0))?;
    Some(time.and_utc().timestamp())
}

/// The words of `text` with `#` before them.
fn hashtags(text: &str) -> Vec<String> {
    let words = (text.split_whitespace())
        .filter_map(|word| word.strip_prefix('#'))
        .map(|word| word.trim_end_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty() && !word.chars().all(|c| c.is_ascii_digit()));
    crate::tags::cleaned(words)
}

pub fn read(graph: &mut Graph, source: usize, dir: &Path, progress: &Progress) {
    for path in files_under(dir, &["pdf"], progress) {
        if progress.stopped() {
            return;
        }
        let name =
            (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let key = path.to_string_lossy().into_owned();
        let mut node = Node::thing(NodeKind::Pdf, key.clone(), name.clone(), &path, source);
        node.at = changed(&path);
        node.detail = (path.parent()).map_or_else(String::new, |p| p.display().to_string());
        let file_at = node.at;
        let file = graph.add(node);
        graph.tag_all(file, &crate::tags::of(&path).given());
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size > LARGEST {
            continue;
        }
        let Ok(data) = std::fs::read(&path) else {
            graph
                .problems
                .push(format!("{} could not be read", path.display()));
            continue;
        };
        let Some(marks) = marks(data) else {
            graph.problems.push(format!(
                "{} could not be read as a PDF file",
                path.display()
            ));
            continue;
        };
        for (n, mark) in marks.into_iter().enumerate() {
            let title = match &mark.note {
                Some(note) => first_line(note),
                None => format!("{} on page {}", mark.kind, mark.page),
            };
            let mut node = Node::thing(
                NodeKind::Highlight,
                format!("{key}#{n}"),
                title,
                &path,
                source,
            );
            node.at = mark.at.or(file_at);
            node.detail = format!("{name}, page {}", mark.page);
            let id = graph.add(node);
            graph.tie(id, file, EdgeKind::In);
            if let Some(note) = &mark.note {
                graph.tag_all(id, &hashtags(note));
            }
        }
    }
}

fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim();
    match line.chars().count() > 80 {
        true => format!("{}…", line.chars().take(79).collect::<String>()),
        false => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF file of one page with a highlight and its note, written
    /// out by hand with the offsets its table needs.
    pub fn with_highlight(note: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 5 0 R] >>"
                .to_owned(),
            format!(
                "<< /Type /Annot /Subtype /Highlight /Rect [10 10 100 30] \
                 /QuadPoints [10 30 100 30 10 10 100 10] /Contents ({note}) \
                 /M (D:20260614103000+02'00') >>"
            ),
            "<< /Type /Annot /Subtype /Link /Rect [0 0 5 5] >>".to_owned(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (n, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{object}\nendobj\n", n + 1).bytes());
        }
        let table = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            out.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        out
    }

    #[test]
    fn a_highlight_is_read_with_its_note_and_date_and_a_link_is_not() {
        let marks = marks(with_highlight("check the date #hel")).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].kind, "Highlight");
        assert_eq!(marks[0].page, 1);
        assert_eq!(marks[0].note.as_deref(), Some("check the date #hel"));
        assert_eq!(
            marks[0].at,
            super::super::day_of("2026-06-14").map(|d| d + 10 * 3600 + 30 * 60)
        );
        assert_eq!(hashtags("check the date #hel, #1"), vec!["hel"]);
    }

    #[test]
    fn bytes_that_are_no_pdf_file_are_none() {
        assert_eq!(marks(b"not a pdf".to_vec()), None);
    }

    #[test]
    fn a_folder_of_pdf_files_gives_files_and_marks() {
        let dir = std::env::temp_dir().join(format!("ffss-rel-pdf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.pdf"), with_highlight("spit moves #hel")).unwrap();
        let mut graph = Graph::default();
        read(&mut graph, 0, &dir, &Progress::default());
        let key = dir.join("a.pdf").to_string_lossy().into_owned();
        let file = graph.find(&key).unwrap();
        let mark = graph.find(&format!("{key}#0")).unwrap();
        let tag = graph.find("#hel").unwrap();
        use super::super::Store;
        assert!(graph.neighbors(mark).contains(&(file, EdgeKind::In)));
        assert!(graph.neighbors(mark).contains(&(tag, EdgeKind::Tagged)));
        assert_eq!(graph.node(mark).unwrap().detail, "a.pdf, page 1");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
