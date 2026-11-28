//! The start of a file, to show what is in it without opening it: its
//! text, a picture made small enough to show, or its first bytes.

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
}

/// Reads the first [`HEAD`] bytes of the file at `path`.
pub fn read(path: &Path) -> Result<Preview, String> {
    // A file on a server: its start is all that is fetched.
    if let Some(head) = crate::remote::head(path, HEAD + 1) {
        let mut head = head?;
        let more = head.len() > HEAD;
        head.truncate(HEAD);
        return Ok(of_bytes(&head, more));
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
                    Ok(of_bytes(&head, more))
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
    if let Some(picture) = picture(path, &head, &file) {
        return Ok(Preview::Image(picture));
    }
    let more = head.len() > HEAD;
    head.truncate(HEAD);
    Ok(of_bytes(&head, more))
}

/// The picture in a file that starts with `head`, when it is one of the
/// kinds that can be read and not too large. One that cannot be read is
/// shown as the bytes it is.
fn picture(path: &Path, head: &[u8], file: &std::fs::File) -> Option<Picture> {
    let format = image::guess_format(head).ok()?;
    let len = file.metadata().ok()?.len();
    if len > IMAGE_MAX {
        return None;
    }
    let reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let decoded = image::load(reader, format).ok()?;
    let full = (decoded.width(), decoded.height());
    let small = match full.0.max(full.1) > SIDE {
        true => decoded.thumbnail(SIDE, SIDE),
        false => decoded,
    };
    let rgba = small.into_rgba8();
    Some(Picture {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw().into(),
        full,
    })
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
