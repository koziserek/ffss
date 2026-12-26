//! The highlights and notes in PDF files.
//!
//! A reader that marks a PDF file (a highlight, an underline, a note on
//! the margin) writes an annotation into it: what kind it is, the
//! words typed with it, when it was made and where on the page it
//! lies. The words that were marked are not in it, only where they lie:
//! they are read from the page ([`letters`]), the letters that stand
//! inside the mark in the order they are written. So a highlight is
//! shown by the words typed with it, else by the words it marks, and a
//! search finds it by both. Only the pages with such a mark are read
//! for their letters; the words of the whole file are not kept.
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
//! node, with no marks. A page whose letters cannot be told (a scan,
//! a font that does not say which letters its shapes are) gives a mark
//! without words.

use std::path::Path;

use hayro::hayro_interpret as interpret;
use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, Name, String as PdfString};
use hayro_syntax::page::Page;
use interpret::hayro_cmap::BfString;
use interpret::kurbo::{Affine, BezPath, Point, Rect};

use super::cache::{Piece, Said};
use super::{NodeKind, changed};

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
    /// The words it marks, where the page tells its letters.
    pub words: Option<String>,
}

/// The kinds of mark that lie over words of the page.
const OVER_WORDS: &[&str] = &["Highlight", "Underline", "StrikeOut", "Squiggly"];

/// The most letters of one page that are looked at.
const MOST_LETTERS: usize = 200_000;

/// The most of the words under one mark that is kept, in characters.
const MOST_WORDS: usize = 2000;

/// One letter of a page, with where it starts on its line, in the
/// points of the page.
struct Letter {
    text: String,
    at: Point,
}

/// What takes the letters of a page as it is gone through, and nothing
/// else of it.
#[derive(Default)]
struct Letters(Vec<Letter>);

impl<'a> interpret::Device<'a> for Letters {
    fn draw_path(&mut self, _: &BezPath, _: interpret::DrawProps<'a>, _: &interpret::DrawMode) {}
    fn push_clip_path(&mut self, _: &interpret::ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<interpret::SoftMask<'a>>,
        _: interpret::BlendMode,
    ) {
    }
    fn draw_glyph_run(
        &mut self,
        run: &interpret::font::GlyphRun<'_, 'a>,
        props: interpret::DrawProps<'a>,
        _: &interpret::DrawMode,
    ) {
        for glyph in run.glyphs() {
            if self.0.len() >= MOST_LETTERS {
                return;
            }
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(text)) => text,
                None => continue,
            };
            let at = (props.transform * glyph.transform()) * Point::ZERO;
            self.0.push(Letter { text, at });
        }
    }
    fn draw_image(&mut self, _: interpret::Image<'a, '_>, _: interpret::ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// The letters of `page` in the order they are written, each with
/// where it stands.
fn letters(page: &Page<'_>) -> Vec<Letter> {
    let settings = interpret::InterpreterSettings {
        render_content: interpret::RenderContent::PAGE,
        ..Default::default()
    };
    let cache = interpret::InterpreterCache::new();
    let all = Rect::new(-1e6, -1e6, 1e6, 1e6);
    // As the page counts: a mark says where it lies in the same points.
    let mut context = interpret::Context::new(Affine::IDENTITY, all, &cache, page.xref(), settings);
    let mut found = Letters::default();
    interpret::interpret_page(page, &mut context, &mut found);
    found.0
}

/// Where a mark lies: a box for each line it is over (`QuadPoints`,
/// four corners each), else the one box round it (`Rect`).
fn boxes(annot: &Dict) -> Vec<Rect> {
    let numbers = |key: &[u8]| -> Vec<f64> {
        (annot.get::<Array>(key))
            .map(|array| array.iter::<f64>().collect())
            .unwrap_or_default()
    };
    let round = |corners: &[f64]| {
        let xs = corners.iter().step_by(2).copied();
        let ys = corners.iter().skip(1).step_by(2).copied();
        Rect::new(
            xs.clone().fold(f64::MAX, f64::min),
            ys.clone().fold(f64::MAX, f64::min),
            xs.fold(f64::MIN, f64::max),
            ys.fold(f64::MIN, f64::max),
        )
    };
    let quads = numbers(b"QuadPoints");
    let found: Vec<Rect> = quads
        .as_chunks::<8>()
        .0
        .iter()
        .map(|corners| round(corners))
        .collect();
    match (found.is_empty(), numbers(b"Rect")) {
        (true, rect) if rect.len() == 4 => vec![round(&rect)],
        _ => found,
    }
}

/// The words of `letters` that stand in `boxes`, one box after the
/// other, with a space wherever a letter starts much further on than
/// the ones before it did.
fn words_in(letters: &[Letter], boxes: &[Rect]) -> Option<String> {
    let mut words = String::new();
    for lies in boxes {
        // A letter starts at the foot of its line, which a mark may
        // only just reach.
        let within: Vec<&Letter> = (letters.iter())
            .filter(|l| {
                l.at.x >= lies.x0 - 1.0
                    && l.at.x < lies.x1 - 0.5
                    && l.at.y >= lies.y0 - 2.0
                    && l.at.y < lies.y1
            })
            .collect();
        let mut steps: Vec<f64> = (within.windows(2))
            .map(|pair| pair[1].at.x - pair[0].at.x)
            .filter(|step| *step > 0.0)
            .collect();
        steps.sort_by(f64::total_cmp);
        let usual = steps.get(steps.len() / 2).copied().unwrap_or(f64::MAX);
        if !words.is_empty() {
            words.push(' ');
        }
        for (i, letter) in within.iter().enumerate() {
            let step = match i {
                0 => 0.0,
                _ => letter.at.x - within[i - 1].at.x,
            };
            // Another line inside the box, or a gap no letter fills.
            if i > 0 && (step < 0.0 || step > usual * 2.2) && !words.ends_with(' ') {
                words.push(' ');
            }
            words.push_str(&letter.text);
        }
    }
    let words: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let words: String = words.chars().take(MOST_WORDS).collect();
    (!words.is_empty()).then_some(words)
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
            // The letters of the page, read once, for its first mark
            // that lies over words.
            let mut on_page: Option<Vec<Letter>> = None;
            for annot in annots.iter::<Dict>() {
                let Some(kind) = annot.get::<Name>(b"Subtype") else {
                    continue;
                };
                let kind = String::from_utf8_lossy(kind.as_ref()).into_owned();
                if !MARKS.contains(&kind.as_str()) {
                    continue;
                }
                let text = |key: &[u8]| annot.get::<PdfString>(key).map(|s| decode(&s[..]));
                let words = match OVER_WORDS.contains(&kind.as_str()) {
                    true => words_in(on_page.get_or_insert_with(|| letters(page)), &boxes(&annot)),
                    false => None,
                };
                found.push(Mark {
                    page: at + 1,
                    kind,
                    words,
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
            let (pairs, _) = rest.as_chunks::<2>();
            let units: Vec<u16> = pairs.iter().map(|p| u16::from_be_bytes(*p)).collect();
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
pub(super) fn hashtags(text: &str) -> Vec<String> {
    let words = (text.split_whitespace())
        .filter_map(|word| word.strip_prefix('#'))
        .map(|word| word.trim_end_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty() && !word.chars().all(|c| c.is_ascii_digit()));
    crate::tags::cleaned(words)
}

/// What the PDF file at `path` says: the file, then each of its marks.
pub fn file(path: &Path) -> Said {
    let name = (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let key = path.to_string_lossy().into_owned();
    let mut piece = Piece::new(NodeKind::Pdf, key.clone(), name.clone());
    piece.at = changed(path);
    piece.detail = (path.parent()).map_or_else(String::new, |p| p.display().to_string());
    piece.tags = crate::tags::of(path).given();
    let file_at = piece.at;
    let mut said = Said {
        pieces: vec![piece],
        problem: None,
    };
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > LARGEST {
        return said;
    }
    let Ok(data) = std::fs::read(path) else {
        said.problem = Some(format!("{} could not be read", path.display()));
        return said;
    };
    let Some(marks) = marks(data) else {
        said.problem = Some(format!(
            "{} could not be read as a PDF file",
            path.display()
        ));
        return said;
    };
    for (n, mark) in marks.into_iter().enumerate() {
        let title = match (&mark.note, &mark.words) {
            (Some(note), _) => first_line(note),
            (None, Some(words)) => {
                let start: String = words.chars().take(60).collect();
                let more = if start.len() < words.len() {
                    "\u{2026}"
                } else {
                    ""
                };
                format!("\u{201c}{start}{more}\u{201d}")
            }
            (None, None) => format!("{} on page {}", mark.kind, mark.page),
        };
        let mut piece = Piece::new(NodeKind::Highlight, format!("{key}#{n}"), title);
        piece.at = mark.at.or(file_at);
        piece.detail = format!("{name}, page {}", mark.page);
        piece.within = Some(0);
        if let Some(note) = &mark.note {
            piece.tags = hashtags(note);
        }
        // What was typed with it, then the words it marks.
        let inside: Vec<&str> = [mark.note.as_deref(), mark.words.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        piece.text = super::search::kept(&inside.join("\n"));
        said.pieces.push(piece);
    }
    said
}

pub(super) fn first_line(text: &str) -> String {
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
        // The page says "Hel spit moves east" in Helvetica of 12 points
        // from 12 points in, and the highlight lies over "spit moves".
        let says = "BT /F1 12 Tf 12 14 Td (Hel spit moves east) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 5 0 R] \
             /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>"
                .to_owned(),
            format!(
                "<< /Type /Annot /Subtype /Highlight /Rect [32 10 92 30] \
                 /QuadPoints [32 30 92 30 32 10 92 10] /Contents ({note}) \
                 /M (D:20260614103000+02'00') >>"
            ),
            "<< /Type /Annot /Subtype /Link /Rect [0 0 5 5] >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{says}\nendstream", says.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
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
        // The words it lies over, and none of those beside them.
        assert_eq!(marks[0].words.as_deref(), Some("spit moves"));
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
        let source = super::super::Source {
            kind: super::super::SourceKind::Pdfs,
            path: dir.clone(),
            on: true,
        };
        let graph = super::super::build(&[source], &Default::default());
        let key = dir.join("a.pdf").to_string_lossy().into_owned();
        let file = graph.find(&key).unwrap();
        let mark = graph.find(&format!("{key}#0")).unwrap();
        let tag = graph.find("#hel").unwrap();
        use super::super::{EdgeKind, Store};
        assert!(graph.neighbors(mark).contains(&(file, EdgeKind::In)));
        assert!(graph.neighbors(mark).contains(&(tag, EdgeKind::Tagged)));
        assert_eq!(graph.node(mark).unwrap().detail, "a.pdf, page 1");
        // What was typed with it and the words it marks are kept for a
        // search, and a mark with nothing typed is called by its words.
        assert_eq!(graph.said(mark), "spit moves #hel\nspit moves");
        std::fs::write(dir.join("b.pdf"), with_highlight("")).unwrap();
        let source = super::super::Source {
            kind: super::super::SourceKind::Pdfs,
            path: dir.clone(),
            on: true,
        };
        let graph = super::super::build(&[source], &Default::default());
        let key = dir.join("b.pdf").to_string_lossy().into_owned();
        let mark = graph.find(&format!("{key}#0")).unwrap();
        assert_eq!(
            graph.node(mark).unwrap().title,
            "\u{201c}spit moves\u{201d}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
