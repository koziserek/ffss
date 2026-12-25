//! The start of a file, to show what is in it without opening it: its
//! text, a picture made small enough to show, or its first bytes.
//!
//! A picture is decoded once for the preview, and made small for it
//! ([`read`]). Its pixels for a closer look can come from that same
//! decoding ([`read_keeping`]), or be read again later ([`picture`]). `preview/decode.rs` tells which kinds of picture are
//! read, and reads them.
//!
//! A text says more than its letters where it is written in a language:
//! [`Look`] has how its language reads it (`preview/code.rs`), the page
//! a Markdown file describes (`preview/markdown.rs`) and the tree an XML
//! file is (`preview/xml.rs`).
//!
//! A PDF file is shown as a picture of one of its pages
//! (`preview/pdf.rs`), which is drawn again for a closer look.
//!
//! Each text and picture that is read gets a number of its own
//! ([`next_id`]), so that what a window works out to show it (the
//! heights of a page, a picture on the graphics card) is kept for that
//! reading and no other.

pub mod avif;
pub mod code;
mod decode;
pub mod markdown;
pub mod pdf;
mod raw;
pub mod xml;

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// How much of a file a preview reads.
pub const HEAD: usize = 64 * 1024;

/// How much it reads of a file that is shown as more than its text: a
/// page or a tree is only whole when the file is.
pub const LONG: usize = 1024 * 1024;

/// What a preview shows of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// The text the file starts with, whether the file goes on after
    /// it, and what the text is beyond its letters.
    Text {
        text: Arc<str>,
        more: bool,
        look: Look,
        /// The number of this reading: see [`next_id`].
        id: u64,
    },
    /// Not text: its first [`BYTES`] bytes, to be shown as numbers.
    Binary(Vec<u8>),
    Empty,
    /// A picture, made at most [`SIDE`] pixels wide and high.
    Image(Picture),
}

/// A number that no text or picture read before it in this run has,
/// and none after it will. Never 0, which stands for nothing read yet.
pub fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What a text is beyond its letters. Each part is there for a text
/// that it fits, and all are missing for a plain one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Look {
    /// How the language of the text reads it, to colour it by.
    pub code: Option<Arc<code::Code>>,
    /// The page a Markdown file describes.
    pub page: Option<Arc<markdown::Page>>,
    /// The tree an XML file is. Missing for one that is not read to its
    /// end, and for one with a mistake in it.
    pub tree: Option<Arc<xml::Tree>>,
}

impl Look {
    /// What the text of a file called `name` is beyond its letters.
    /// `more` says that the file goes on after `text`.
    pub fn of(name: &str, text: &str, more: bool) -> Look {
        let page = is_markdown(name).then(|| Arc::new(markdown::page(text)));
        let tree = (!more && xml::is_xml(name, text))
            .then(|| xml::tree(text).ok().map(Arc::new))
            .flatten();
        Look {
            code: code::of_file(name, text).map(Arc::new),
            page,
            tree,
        }
    }
}

/// Whether a file called `name` is a Markdown file, by what its name
/// ends in.
pub fn is_markdown(name: &str) -> bool {
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    matches!(
        ending.as_deref(),
        Some("md" | "markdown" | "mdown" | "mkd" | "mkdn")
    )
}

/// How much of the file at `path` a preview reads: more of one that is
/// shown as a page or a tree, told by its name.
fn head_of(path: &Path) -> usize {
    let name = name_of(path);
    match is_markdown(&name) || xml::is_xml(&name, "<") {
        true => LONG,
        false => HEAD,
    }
}

/// The name of the file at `path`, for telling what it is.
fn name_of(path: &Path) -> String {
    (path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What a preview shows of the file at `path` that starts with `head`:
/// as [`of_bytes`], and a text with its [`Look`].
fn of_file(path: &Path, mut head: Vec<u8>, most: usize) -> Preview {
    let more = head.len() > most;
    head.truncate(most);
    match of_bytes(&head, more) {
        Preview::Text { text, more, id, .. } => {
            let look = Look::of(&name_of(path), &text, more);
            Preview::Text {
                text,
                more,
                look,
                id,
            }
        }
        other => other,
    }
}

/// How many bytes of a file that is not text a preview keeps.
pub const BYTES: usize = 4096;

/// The longest side of a picture in a preview, in pixels.
pub const SIDE: u32 = 1024;

/// A picture larger than this, in bytes, is not read for a preview.
const IMAGE_MAX: u64 = 256 << 20;

/// A picture in a preview: its pixels, four bytes each (red, green, blue
/// and how opaque), row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
    /// The number of this reading: see [`next_id`].
    pub id: u64,
    /// How large the file's picture is, before it was made small.
    pub full: (u32, u32),
    /// What its kind is called: `JPEG`, `HEIC`.
    pub kind: &'static str,
    /// Which page of a document it is: of a PDF file.
    pub page: Option<Page>,
}

/// Which page of a document a picture is, of how many, and how large
/// the page is on paper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// Counted from 0.
    pub at: usize,
    pub of: usize,
    /// Across and down, in millimetres.
    pub mm: (u32, u32),
}

/// Reads the first [`HEAD`] bytes of the file at `path` ([`LONG`] of a
/// Markdown or XML file), or the picture it is: of a PDF file, its first
/// page.
pub fn read(path: &Path) -> Result<Preview, String> {
    read_if(path, 0, &mut || true).map(|read| read.expect("nothing said no"))
}

/// As [`read`], but `go` is asked before a picture is decoded: that is
/// the long part, and by then another file may be the one to show. None
/// when it said no. Of a PDF file, page `page` is drawn, counted from 0,
/// or its last one where it has fewer.
pub fn read_if(
    path: &Path,
    page: usize,
    go: &mut dyn FnMut() -> bool,
) -> Result<Option<Preview>, String> {
    read_keeping(path, page, 0, go).map(|read| read.map(|(preview, _)| preview))
}

/// As [`read_if`], and of a picture that has more pixels than its
/// preview, also the picture with up to `closer` of them, as
/// [`picture`] reads it, from the same decoding: a picture is not
/// decoded twice when the user looks closer. None of a PDF file, whose
/// page is drawn again for that, and where `closer` is 0.
pub fn read_keeping(
    path: &Path,
    page: usize,
    closer: u64,
    go: &mut dyn FnMut() -> bool,
) -> Result<Option<(Preview, Option<Picture>)>, String> {
    crate::guard::caught_or(&damaged(path), || read_kept(path, page, closer, go))
}

/// What is said of a file that a library could not cope with.
fn damaged(path: &Path) -> String {
    format!(
        "Could not read {}: it is damaged, or made in a way ffss does not know",
        path.display()
    )
}

fn read_kept(
    path: &Path,
    page: usize,
    closer: u64,
    go: &mut dyn FnMut() -> bool,
) -> Result<Option<(Preview, Option<Picture>)>, String> {
    // A file on a server: its start is all that is fetched.
    let most = head_of(path);
    if let Some(head) = crate::remote::head(path, most + 1) {
        return Ok(Some((of_file(path, head?, most), None)));
    }
    let failed = |e: std::io::Error| format!("Could not read {}: {e}", path.display());
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        // It may be a file in an archive.
        Err(e) => {
            return match crate::archive::head(path, most + 1)? {
                Some(head) => Ok(Some((of_file(path, head, most), None))),
                None => Err(failed(e)),
            };
        }
    };
    let mut head = Vec::with_capacity(HEAD);
    // One byte more than is shown tells whether the file goes on.
    (&file)
        .take(most as u64 + 1)
        .read_to_end(&mut head)
        .map_err(failed)?;
    if pdf::is_pdf(&head) && not_too_large(&file) {
        if !go() {
            return Ok(None);
        }
        // One that cannot be read is shown as the bytes it is, and one
        // that is locked says so.
        match pdf::page(path, page, u64::from(SIDE) * u64::from(SIDE), SIDE) {
            Ok(picture) => return Ok(Some((Preview::Image(picture), None))),
            Err(pdf::Unread::Locked) => return Err(pdf::Unread::Locked.said()),
            Err(pdf::Unread::Other(_)) => {}
        }
    }
    if let Some(kind) = kind_of(path, &head, &file) {
        if !go() {
            return Ok(None);
        }
        // One that cannot be read is shown as the bytes it is.
        let small = u64::from(SIDE) * u64::from(SIDE);
        let decoded = crate::guard::caught(|| decoded_twice(path, kind, small, SIDE, closer));
        if let Some(Ok((picture, sharp))) = decoded {
            return Ok(Some((Preview::Image(picture), sharp)));
        }
    }
    Ok(Some((of_file(path, head, most), None)))
}

/// The picture in the file at `path` with up to `most` pixels, for a
/// closer look than [`read`] gives: all of them, where it has no more.
/// Of a PDF file it is page `page`, drawn at its full size.
pub fn picture(path: &Path, page: usize, most: u64) -> Result<Picture, String> {
    let failed = |why: String| format!("Could not read the picture in {}: {why}", path.display());
    let file = std::fs::File::open(path).map_err(|e| failed(e.to_string()))?;
    let mut head = Vec::with_capacity(HEAD);
    (&file)
        .take(HEAD as u64)
        .read_to_end(&mut head)
        .map_err(|e| failed(e.to_string()))?;
    if pdf::is_pdf(&head) && not_too_large(&file) {
        return pdf::page(path, page, most, u32::MAX).map_err(|e| failed(e.said()));
    }
    let kind = kind_of(path, &head, &file).ok_or_else(|| failed("it is not one".into()))?;
    crate::guard::caught_or("it is damaged", || decoded(path, kind, most, u32::MAX)).map_err(failed)
}

/// The kind of picture in a file that starts with `head`, when it is
/// one of the kinds that can be read and not too large.
fn kind_of(path: &Path, head: &[u8], file: &std::fs::File) -> Option<decode::Kind> {
    let kind = decode::kind(head, path)?;
    not_too_large(file).then_some(kind)
}

/// Whether a file is small enough to be read whole for a picture.
fn not_too_large(file: &std::fs::File) -> bool {
    file.metadata().is_ok_and(|m| m.len() <= IMAGE_MAX)
}

/// The picture in a file, made small enough to have at most `most`
/// pixels and no side longer than `side`.
fn decoded(path: &Path, kind: decode::Kind, most: u64, side: u32) -> Result<Picture, String> {
    decoded_twice(path, kind, most, side, 0).map(|(picture, _)| picture)
}

/// As [`decoded`], and from the same pixels, where the picture has more
/// of them than that: the picture with up to `closer` pixels and sides
/// of any length. None where `closer` is 0.
fn decoded_twice(
    path: &Path,
    kind: decode::Kind,
    most: u64,
    side: u32,
    closer: u64,
) -> Result<(Picture, Option<Picture>), String> {
    let (pixels, kind) = decode::decode(path, kind)?;
    let full = pixels.dimensions();
    if full.0 == 0 || full.1 == 0 {
        return Err("it has no pixels".into());
    }
    let made = |pixels: image::RgbaImage| Picture {
        width: pixels.width(),
        height: pixels.height(),
        rgba: pixels.into_raw().into(),
        id: next_id(),
        full,
        kind,
        page: None,
    };
    let (wide, high) = small(full, most, side);
    if (wide, high) == full {
        return Ok((made(pixels), None));
    }
    let shown = made(image::imageops::thumbnail(&pixels, wide, high));
    let sharp = (closer > 0).then(|| {
        let (wide, high) = small(full, closer, u32::MAX);
        match (wide, high) == full {
            true => made(pixels),
            false => made(image::imageops::thumbnail(&pixels, wide, high)),
        }
    });
    Ok((shown, sharp))
}

/// The size a picture of the size `full` is made, to have at most `most`
/// pixels and no side longer than `side`. Its shape stays.
fn small(full: (u32, u32), most: u64, side: u32) -> (u32, u32) {
    let (wide, high) = (f64::from(full.0), f64::from(full.1));
    let by_pixels = (most as f64 / (wide * high)).sqrt();
    let by_side = f64::from(side) / wide.max(high);
    let scale = by_pixels.min(by_side);
    if scale >= 1.0 {
        return full;
    }
    let scaled = |n: f64| ((n * scale).floor() as u32).max(1);
    (scaled(wide), scaled(high))
}

/// The bytes of a file that is not text, as far as a preview keeps them.
fn binary(head: &[u8]) -> Preview {
    Preview::Binary(head[..head.len().min(BYTES)].to_vec())
}

/// Lines of sixteen bytes each as numbers and as the letters they are,
/// the way a hex viewer shows a file: `00000010  48 65 6c …  |Hel…|`.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (n, line) in bytes.chunks(16).enumerate() {
        out.push_str(&format!("{:08x} ", n * 16));
        for i in 0..16 {
            if i % 8 == 0 {
                out.push(' ');
            }
            match line.get(i) {
                Some(b) => out.push_str(&format!("{b:02x} ")),
                None => out.push_str("   "),
            }
        }
        out.push_str(" |");
        out.extend(line.iter().map(|&b| match b {
            0x20..=0x7e => b as char,
            _ => '.',
        }));
        out.push_str("|\n");
    }
    out
}

/// What a preview shows of a file that starts with `head`. A text is
/// plain: [`Look::of`] says more of one whose name is known.
pub fn of_bytes(head: &[u8], more: bool) -> Preview {
    if head.is_empty() {
        return Preview::Empty;
    }
    // A zero byte is in no text file, and in nearly every other.
    if head.contains(&0) {
        return binary(head);
    }
    match std::str::from_utf8(head) {
        Ok(text) => Preview::Text {
            text: text.into(),
            more,
            look: Look::default(),
            id: next_id(),
        },
        // The cut may have fallen inside a character of several bytes:
        // what is before it is still text.
        Err(e) if more && e.error_len().is_none() => {
            let text = String::from_utf8_lossy(&head[..e.valid_up_to()]).into();
            let look = Look::default();
            let id = next_id();
            Preview::Text {
                text,
                more,
                look,
                id,
            }
        }
        // Text in an older encoding: shown with what cannot be read
        // replaced, when most of it can be.
        Err(_) => {
            let text = String::from_utf8_lossy(head).into_owned();
            let bad = text.chars().filter(|c| *c == '\u{fffd}').count();
            match bad * 10 < text.chars().count() {
                true => Preview::Text {
                    text: text.into(),
                    more,
                    look: Look::default(),
                    id: next_id(),
                },
                false => binary(head),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_shown_and_anything_else_is_not() {
        // What was read, without the number of the reading.
        let text = |t: &str, more| Some((Arc::<str>::from(t), more, Look::default()));
        let read = |head: &[u8], more| match of_bytes(head, more) {
            Preview::Text {
                text, more, look, ..
            } => Some((text, more, look)),
            _ => None,
        };
        assert_eq!(of_bytes(b"", false), Preview::Empty);
        assert_eq!(read(b"hello\n", false), text("hello\n", false));
        let png = b"\x89PNG\r\n\x1a\n\0\0";
        assert_eq!(of_bytes(png, false), Preview::Binary(png.to_vec()));
        // A character cut in two at the end of what was read.
        let cut = &"za\u{17c}".as_bytes()[..3];
        assert_eq!(read(cut, true), text("za", true));
        // The same bytes read twice are two readings.
        let id = |preview| match preview {
            Preview::Text { id, .. } => id,
            other => panic!("{other:?}"),
        };
        let first = id(of_bytes(b"hello", false));
        assert_ne!(first, 0);
        assert_ne!(first, id(of_bytes(b"hello", false)));
        // Latin-1 text reads with a few characters replaced.
        let latin = b"a long line of plain text with one \xe9 in it";
        assert!(matches!(of_bytes(latin, false), Preview::Text { .. }));
        let bad = [0xff, 0xfe, 0xfd, 0xfc];
        assert_eq!(of_bytes(&bad, false), Preview::Binary(bad.to_vec()));
    }

    #[test]
    fn bytes_are_shown_as_numbers_and_letters() {
        let shown = hex(b"Hello, world!\0\x01\x7fXY");
        assert_eq!(
            shown,
            "00000000  48 65 6c 6c 6f 2c 20 77  6f 72 6c 64 21 00 01 7f  |Hello, world!...|\n\
             00000010  58 59                                             |XY|\n"
        );
    }

    #[test]
    fn a_picture_is_read_and_made_small() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.png");
        let wide = image::RgbaImage::from_pixel(2048, 512, image::Rgba([200, 10, 10, 255]));
        wide.save(&path).unwrap();
        let Preview::Image(picture) = read(&path).unwrap() else {
            panic!("a picture")
        };
        assert_eq!((picture.width, picture.height), (SIDE, 256));
        assert_eq!(picture.full, (2048, 512));
        assert_eq!(picture.rgba.len(), (SIDE * 256 * 4) as usize);
        // Its pixels for a closer look come from the same decoding.
        let keeping = read_keeping(&path, 0, 1024 * 256, &mut || true).unwrap();
        let Some((Preview::Image(shown), Some(sharp))) = keeping else {
            panic!("a picture, and its pixels")
        };
        assert_eq!((shown.width, shown.height), (SIDE, 256));
        assert_eq!(
            (sharp.width, sharp.height, sharp.full),
            (1024, 256, (2048, 512))
        );
        assert_eq!(sharp.rgba.len(), 1024 * 256 * 4);
        assert_ne!(shown.id, sharp.id);
        let all = read_keeping(&path, 0, u64::MAX, &mut || true).unwrap();
        let Some((_, Some(sharp))) = all else {
            panic!("its pixels")
        };
        assert_eq!((sharp.width, sharp.height), (2048, 512));
        // None where none are asked for, or the preview has them all.
        let none = read_keeping(&path, 0, 0, &mut || true).unwrap();
        assert!(matches!(none, Some((Preview::Image(_), None))));
        let small = read_keeping(&sample("quad.png"), 0, u64::MAX, &mut || true).unwrap();
        assert!(matches!(small, Some((Preview::Image(_), None))));
        // One whose bytes are not a picture after all is shown as bytes.
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0broken").unwrap();
        assert!(matches!(read(&path).unwrap(), Preview::Binary(_)));
    }

    /// A picture of the tests: red and green above, blue and white
    /// below, 96 wide and 64 high.
    fn sample(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/pictures")
            .join(name)
    }

    /// The colour at a place of a picture.
    fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * picture.width + x) * 4) as usize;
        picture.rgba[start..start + 4].try_into().unwrap()
    }

    /// Whether the four quarters of a picture are the four colours of
    /// the tests' pictures, as close as a lossy kind keeps them.
    fn four_colours(picture: &Picture) -> bool {
        let (w, h) = (picture.width, picture.height);
        let near = |x, y, colour: [u8; 3]| {
            let has = at(picture, x, y);
            (0..3).all(|i| has[i].abs_diff(colour[i]) <= 12)
        };
        near(w / 4, h / 4, [220, 30, 30])
            && near(3 * w / 4, h / 4, [30, 200, 30])
            && near(w / 4, 3 * h / 4, [30, 30, 220])
            && near(3 * w / 4, 3 * h / 4, [240, 240, 240])
    }

    #[test]
    fn pictures_of_the_newer_kinds_are_read() {
        for (name, kind) in [
            ("quad.png", "PNG"),
            ("quad.jxl", "JPEG XL"),
            ("quad.avif", "AVIF"),
            ("quad444.avif", "AVIF"),
            #[cfg(feature = "heic")]
            ("quad.heic", "HEIC"),
        ] {
            let Preview::Image(picture) = read(&sample(name)).unwrap() else {
                panic!("{name} is a picture")
            };
            assert_eq!((picture.width, picture.height), (96, 64), "{name}");
            assert_eq!(picture.full, (96, 64), "{name}");
            assert_eq!(picture.kind, kind);
            assert!(four_colours(&picture), "{name}");
            assert_eq!(at(&picture, 10, 10)[3], 255, "{name}");
            // The closer look is the same picture, of so few pixels, in
            // a reading of its own.
            let closer = super::picture(&sample(name), 0, 1 << 20).unwrap();
            assert_ne!(closer.id, picture.id);
            assert_eq!(Picture { id: 0, ..picture }, Picture { id: 0, ..closer });
        }
        // The left quarter of these two cannot be seen.
        let mut see_through = vec!["alpha.avif"];
        if cfg!(feature = "heic") {
            see_through.push("alpha.heic");
        }
        for name in see_through {
            let picture = super::picture(&sample(name), 0, 1 << 20).unwrap();
            assert_eq!(at(&picture, 5, 30)[3], 0, "{name}");
            assert_eq!(at(&picture, 80, 30)[3], 255, "{name}");
        }
        // A closer look with fewer pixels than the picture has.
        let picture = super::picture(&sample("quad.jxl"), 0, 96 * 64 / 4).unwrap();
        assert_eq!((picture.width, picture.height), (48, 32));
        assert_eq!(picture.full, (96, 64));
        let said = super::picture(&sample("gone.jxl"), 0, 1).unwrap_err();
        assert!(said.starts_with("Could not read the picture in"), "{said}");
    }

    #[test]
    fn a_picture_is_not_decoded_when_it_is_not_wanted_any_more() {
        let mut asked = 0;
        let read = read_if(&sample("quad.jxl"), 0, &mut || {
            asked += 1;
            false
        });
        assert_eq!((read, asked), (Ok(None), 1));
        // Text is short: nothing is asked.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "hello").unwrap();
        let read = read_if(&path, 0, &mut || panic!("asked")).unwrap();
        assert!(matches!(read, Some(Preview::Text { .. })));
    }

    #[test]
    fn a_photo_taken_on_its_side_is_turned_upright() {
        // A JPEG, 96 wide, that says its right side is its top.
        let dir = tempfile::tempdir().unwrap();
        let upright = image::open(sample("quad.png")).unwrap();
        let mut jpeg = Vec::new();
        upright
            .rotate270()
            .to_rgb8()
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        assert_eq!(&jpeg[..2], [0xff, 0xd8]);
        // Exif with the one field that says how it is turned: 6.
        let mut exif =
            b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        let mut turned = vec![0xff, 0xd8, 0xff, 0xe1];
        turned.extend(((exif.len() + 2) as u16).to_be_bytes());
        turned.append(&mut exif);
        turned.extend(&jpeg[2..]);
        let path = dir.path().join("side.jpg");
        std::fs::write(&path, &turned).unwrap();
        let Preview::Image(picture) = read(&path).unwrap() else {
            panic!("a picture")
        };
        assert_eq!(picture.full, (96, 64));
        assert!(four_colours(&picture));

        // A raw file, made as a TIFF file is: its first list says how
        // the picture is turned and where a small JPEG is, and a second
        // list where a larger one is, which is the one shown.
        let small = {
            let mut small = Vec::new();
            image::DynamicImage::new_rgb8(8, 8)
                .write_to(
                    &mut std::io::Cursor::new(&mut small),
                    image::ImageFormat::Jpeg,
                )
                .unwrap();
            small
        };
        let field = |tag: u16, kind: u16, value: u32| {
            let mut field = Vec::new();
            field.extend(tag.to_le_bytes());
            field.extend(kind.to_le_bytes());
            field.extend(1u32.to_le_bytes());
            field.extend(value.to_le_bytes());
            field
        };
        let first = 8u32;
        let second = first + 2 + 3 * 12 + 4;
        let small_at = second + 2 + 2 * 12 + 4;
        let large_at = small_at + small.len() as u32;
        let mut raw = b"II*\0".to_vec();
        raw.extend(first.to_le_bytes());
        raw.extend(3u16.to_le_bytes());
        raw.extend(field(0x0112, 3, 6));
        raw.extend(field(0x0201, 4, small_at));
        raw.extend(field(0x0202, 4, small.len() as u32));
        raw.extend(second.to_le_bytes());
        raw.extend(2u16.to_le_bytes());
        raw.extend(field(0x0201, 4, large_at));
        raw.extend(field(0x0202, 4, jpeg.len() as u32));
        raw.extend(0u32.to_le_bytes());
        raw.extend(&small);
        raw.extend(&jpeg);
        let path = dir.path().join("photo.nef");
        std::fs::write(&path, &raw).unwrap();
        let Preview::Image(picture) = read(&path).unwrap() else {
            panic!("a picture")
        };
        assert_eq!(picture.full, (96, 64));
        assert!(four_colours(&picture));
        assert!(picture.kind.contains("camera"));
        // A raw file without a picture of the camera's is shown as bytes.
        std::fs::write(&path, &raw[..second as usize]).unwrap();
        assert!(matches!(read(&path).unwrap(), Preview::Binary(_)));
    }

    /// A PDF file with a page for each of `pages`: its size in points
    /// and the colour it is filled with.
    fn pdf(pages: &[((u32, u32), &str)]) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                (0..pages.len())
                    .map(|n| format!("{} 0 R", 3 + 2 * n))
                    .collect::<Vec<_>>()
                    .join(" "),
                pages.len()
            ),
        ];
        for (n, ((w, h), colour)) in pages.iter().enumerate() {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {} 0 R >>",
                4 + 2 * n
            ));
            let content = format!("{colour} rg 0 0 {w} {h} re f");
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        let mut file = b"%PDF-1.4\n".to_vec();
        let mut at = Vec::new();
        for (n, object) in objects.iter().enumerate() {
            at.push(file.len());
            file.extend(format!("{} 0 obj\n{object}\nendobj\n", n + 1).bytes());
        }
        let xref = file.len();
        file.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for at in at {
            file.extend(format!("{at:010} 00000 n \n").bytes());
        }
        file.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        file
    }

    #[test]
    fn a_pdf_is_shown_as_a_picture_of_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("two pages.pdf");
        // A red page as large as A4, and a small blue one on its side.
        std::fs::write(&path, pdf(&[((595, 842), "1 0 0"), ((144, 72), "0 0 1")])).unwrap();
        let Preview::Image(first) = read(&path).unwrap() else {
            panic!("a picture")
        };
        assert_eq!(first.kind, "PDF");
        let page = first.page.unwrap();
        assert_eq!((page.at, page.of, page.mm), (0, 2, (210, 297)));
        // Drawn as large as a preview is, from a full size of 288 pixels
        // to an inch.
        assert_eq!(first.full, (2380, 3368));
        assert_eq!(first.height, SIDE);
        assert!(first.width.abs_diff(724) <= 1, "{}", first.width);
        assert_eq!(first.rgba.len(), (first.width * first.height * 4) as usize);
        assert_eq!(at(&first, 100, 100), [255, 0, 0, 255]);

        let mut asked = false;
        let second = read_if(&path, 1, &mut || {
            asked = true;
            true
        });
        let Ok(Some(Preview::Image(second))) = second else {
            panic!("a picture")
        };
        assert!(asked);
        assert_eq!(second.page.unwrap().at, 1);
        assert_eq!((second.width, second.height), (576, 288));
        assert_eq!(at(&second, 10, 10), [0, 0, 255, 255]);
        // A page past the last one is the last one.
        let Preview::Image(past) = read_if(&path, 9, &mut || true).unwrap().unwrap() else {
            panic!("a picture")
        };
        assert_ne!(past.id, second.id);
        assert_eq!(Picture { id: 0, ..past }, Picture { id: 0, ..second });

        // A closer look draws the page again, with more pixels.
        let closer = picture(&path, 0, 4_000_000).unwrap();
        assert_eq!(closer.full, first.full);
        assert!(closer.width > first.width && closer.height > first.height);
        assert!(u64::from(closer.width) * u64::from(closer.height) <= 4_000_000);
        assert_eq!(at(&closer, 500, 500), [255, 0, 0, 255]);
        assert_eq!(picture(&path, 0, u64::MAX).unwrap().full, closer.full);

        // One that is not a PDF after all is shown as its bytes.
        std::fs::write(&path, b"%PDF-1.7\n\0 nothing more").unwrap();
        assert!(matches!(read(&path).unwrap(), Preview::Binary(_)));
        let said = picture(&path, 0, 1 << 20).unwrap_err();
        assert!(said.starts_with("Could not read the picture in"), "{said}");
    }

    #[test]
    fn a_picture_is_made_small_by_its_sides_and_by_its_pixels() {
        assert_eq!(small((2048, 512), u64::MAX, 1024), (1024, 256));
        assert_eq!(small((800, 600), u64::MAX, 1024), (800, 600));
        assert_eq!(small((8000, 6000), 12_000_000, u32::MAX), (4000, 3000));
        assert_eq!(small((6000, 4000), 32_000_000, u32::MAX), (6000, 4000));
        assert_eq!(small((5000, 1), 100, u32::MAX), (707, 1));
    }

    #[test]
    fn only_the_start_of_a_long_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.txt");
        std::fs::write(&path, "x".repeat(HEAD + 10)).unwrap();
        match read(&path).unwrap() {
            Preview::Text {
                text, more, look, ..
            } => {
                assert_eq!(text.len(), HEAD);
                assert!(more);
                assert_eq!(look, Look::default());
            }
            other => panic!("{other:?}"),
        }
        let said = read(&dir.path().join("gone")).unwrap_err();
        assert!(said.starts_with("Could not read"), "{said}");
    }

    #[test]
    fn a_text_in_a_language_says_what_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let look = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            match read(&path).unwrap() {
                Preview::Text { look, .. } => look,
                other => panic!("{other:?}"),
            }
        };
        let rust = look("a.rs", "fn main() {}\n");
        assert_eq!(rust.code.as_ref().map(|code| code.language), Some("Rust"));
        assert!(rust.page.is_none() && rust.tree.is_none());
        let page = look("README.MD", "# Hello\n");
        assert_eq!(page.page.as_ref().map(|page| page.blocks.len()), Some(1));
        assert!(page.code.is_some() && page.tree.is_none());
        let tree = look("a.svg", "<svg><rect/></svg>");
        assert_eq!(tree.tree.as_ref().map(|tree| tree.nodes.len()), Some(2));
        assert!(tree.code.is_some());
        // XML with a mistake is text, coloured as far as it goes.
        let broken = look("b.xml", "<a><b></a>");
        assert!(broken.tree.is_none() && broken.code.is_some());
        assert_eq!(look("notes.txt", "buy milk\n"), Look::default());
    }

    #[test]
    fn more_is_read_of_a_page_and_of_a_tree() {
        let dir = tempfile::tempdir().unwrap();
        let read_len = |name: &str, len: usize| {
            let path = dir.path().join(name);
            std::fs::write(&path, "x\n".repeat(len / 2)).unwrap();
            match read(&path).unwrap() {
                Preview::Text { text, more, .. } => (text.len(), more),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(read_len("long.md", HEAD * 2), (HEAD * 2, false));
        assert_eq!(read_len("long.md", LONG + 10), (LONG, true));
        assert_eq!(read_len("long.txt", HEAD * 2), (HEAD, true));
    }
}
