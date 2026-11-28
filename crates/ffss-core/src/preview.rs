//! The start of a file, to show what is in it without opening it: its
//! text, a picture made small enough to show, or its first bytes.
//!
//! A picture is read twice at most: small, for the preview ([`read`]),
//! and with many more of its pixels when the user looks closer
//! ([`picture`]). `preview/decode.rs` tells which kinds of picture are
//! read, and reads them.

mod avif;
mod decode;
mod raw;

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

/// How much of a file a preview reads.
pub const HEAD: usize = 64 * 1024;

/// What a preview shows of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// The text the file starts with, and whether the file goes on after it.
    Text {
        text: String,
        more: bool,
    },
    /// Not text: its first [`BYTES`] bytes, to be shown as numbers.
    Binary(Vec<u8>),
    Empty,
    /// A picture, made at most [`SIDE`] pixels wide and high.
    Image(Picture),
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
    /// How large the file's picture is, before it was made small.
    pub full: (u32, u32),
    /// What its kind is called: `JPEG`, `HEIC`.
    pub kind: &'static str,
}

/// Reads the first [`HEAD`] bytes of the file at `path`, or the picture
/// it is.
pub fn read(path: &Path) -> Result<Preview, String> {
    read_if(path, &mut || true).map(|read| read.expect("nothing said no"))
}

/// As [`read`], but `go` is asked before a picture is decoded: that is
/// the long part, and by then another file may be the one to show. None
/// when it said no.
pub fn read_if(path: &Path, go: &mut dyn FnMut() -> bool) -> Result<Option<Preview>, String> {
    // A file on a server: its start is all that is fetched.
    if let Some(head) = crate::remote::head(path, HEAD + 1) {
        let mut head = head?;
        let more = head.len() > HEAD;
        head.truncate(HEAD);
        return Ok(Some(of_bytes(&head, more)));
    }
    let failed = |e: std::io::Error| format!("Could not read {}: {e}", path.display());
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        // It may be a file in an archive.
        Err(e) => {
            return match crate::archive::head(path, HEAD + 1)? {
                Some(mut head) => {
                    let more = head.len() > HEAD;
                    head.truncate(HEAD);
                    Ok(Some(of_bytes(&head, more)))
                }
                None => Err(failed(e)),
            };
        }
    };
    let mut head = Vec::with_capacity(HEAD);
    // One byte more than is shown tells whether the file goes on.
    (&file)
        .take(HEAD as u64 + 1)
        .read_to_end(&mut head)
        .map_err(failed)?;
    if let Some(kind) = kind_of(path, &head, &file) {
        if !go() {
            return Ok(None);
        }
        // One that cannot be read is shown as the bytes it is.
        if let Ok(picture) = decoded(path, kind, u64::from(SIDE) * u64::from(SIDE), SIDE) {
            return Ok(Some(Preview::Image(picture)));
        }
    }
    let more = head.len() > HEAD;
    head.truncate(HEAD);
    Ok(Some(of_bytes(&head, more)))
}

/// The picture in the file at `path` with up to `most` pixels, for a
/// closer look than [`read`] gives: all of them, where it has no more.
pub fn picture(path: &Path, most: u64) -> Result<Picture, String> {
    let failed = |why: String| format!("Could not read the picture in {}: {why}", path.display());
    let file = std::fs::File::open(path).map_err(|e| failed(e.to_string()))?;
    let mut head = Vec::with_capacity(HEAD);
    (&file)
        .take(HEAD as u64)
        .read_to_end(&mut head)
        .map_err(|e| failed(e.to_string()))?;
    let kind = kind_of(path, &head, &file).ok_or_else(|| failed("it is not one".into()))?;
    decoded(path, kind, most, u32::MAX).map_err(failed)
}

/// The kind of picture in a file that starts with `head`, when it is
/// one of the kinds that can be read and not too large.
fn kind_of(path: &Path, head: &[u8], file: &std::fs::File) -> Option<decode::Kind> {
    let kind = decode::kind(head, path)?;
    (file.metadata().ok()?.len() <= IMAGE_MAX).then_some(kind)
}

/// The picture in a file, made small enough to have at most `most`
/// pixels and no side longer than `side`.
fn decoded(path: &Path, kind: decode::Kind, most: u64, side: u32) -> Result<Picture, String> {
    let (pixels, kind) = decode::decode(path, kind)?;
    let full = pixels.dimensions();
    if full.0 == 0 || full.1 == 0 {
        return Err("it has no pixels".into());
    }
    let (wide, high) = small(full, most, side);
    let pixels = match (wide, high) == full {
        true => pixels,
        false => image::imageops::thumbnail(&pixels, wide, high),
    };
    Ok(Picture {
        width: wide,
        height: high,
        rgba: pixels.into_raw().into(),
        full,
        kind,
    })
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

/// What a preview shows of a file that starts with `head`.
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
            text: text.to_owned(),
            more,
        },
        // The cut may have fallen inside a character of several bytes:
        // what is before it is still text.
        Err(e) if more && e.error_len().is_none() => {
            let text = String::from_utf8_lossy(&head[..e.valid_up_to()]).into_owned();
            Preview::Text { text, more }
        }
        // Text in an older encoding: shown with what cannot be read
        // replaced, when most of it can be.
        Err(_) => {
            let text = String::from_utf8_lossy(head).into_owned();
            let bad = text.chars().filter(|c| *c == '\u{fffd}').count();
            match bad * 10 < text.chars().count() {
                true => Preview::Text { text, more },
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
        let text = |t: &str, more| Preview::Text {
            text: t.into(),
            more,
        };
        assert_eq!(of_bytes(b"", false), Preview::Empty);
        assert_eq!(of_bytes(b"hello\n", false), text("hello\n", false));
        let png = b"\x89PNG\r\n\x1a\n\0\0";
        assert_eq!(of_bytes(png, false), Preview::Binary(png.to_vec()));
        // A character cut in two at the end of what was read.
        let cut = &"za\u{17c}".as_bytes()[..3];
        assert_eq!(of_bytes(cut, true), text("za", true));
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
            // The closer look is the same picture, of so few pixels.
            assert_eq!(picture, super::picture(&sample(name), 1 << 20).unwrap());
        }
        // The left quarter of these two cannot be seen.
        let mut see_through = vec!["alpha.avif"];
        if cfg!(feature = "heic") {
            see_through.push("alpha.heic");
        }
        for name in see_through {
            let picture = super::picture(&sample(name), 1 << 20).unwrap();
            assert_eq!(at(&picture, 5, 30)[3], 0, "{name}");
            assert_eq!(at(&picture, 80, 30)[3], 255, "{name}");
        }
        // A closer look with fewer pixels than the picture has.
        let picture = super::picture(&sample("quad.jxl"), 96 * 64 / 4).unwrap();
        assert_eq!((picture.width, picture.height), (48, 32));
        assert_eq!(picture.full, (96, 64));
        let said = super::picture(&sample("gone.jxl"), 1).unwrap_err();
        assert!(said.starts_with("Could not read the picture in"), "{said}");
    }

    #[test]
    fn a_picture_is_not_decoded_when_it_is_not_wanted_any_more() {
        let mut asked = 0;
        let read = read_if(&sample("quad.jxl"), &mut || {
            asked += 1;
            false
        });
        assert_eq!((read, asked), (Ok(None), 1));
        // Text is short: nothing is asked.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "hello").unwrap();
        let read = read_if(&path, &mut || panic!("asked")).unwrap();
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
            Preview::Text { text, more } => {
                assert_eq!(text.len(), HEAD);
                assert!(more);
            }
            other => panic!("{other:?}"),
        }
        let said = read(&dir.path().join("gone")).unwrap_err();
        assert!(said.starts_with("Could not read"), "{said}");
    }
}
