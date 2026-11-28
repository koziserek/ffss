//! The start of a file, to show what is in it without opening it.

use std::io::Read as _;
use std::path::Path;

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
    /// Not text: nothing of it is shown.
    Binary,
    Empty,
}

/// Reads the first [`HEAD`] bytes of the file at `path`.
pub fn read(path: &Path) -> Result<Preview, String> {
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
    (file.take(HEAD as u64 + 1))
        .read_to_end(&mut head)
        .map_err(failed)?;
    let more = head.len() > HEAD;
    head.truncate(HEAD);
    Ok(of_bytes(&head, more))
}

/// What a preview shows of a file that starts with `head`.
pub fn of_bytes(head: &[u8], more: bool) -> Preview {
    if head.is_empty() {
        return Preview::Empty;
    }
    // A zero byte is in no text file, and in nearly every other.
    if head.contains(&0) {
        return Preview::Binary;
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
                false => Preview::Binary,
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
        assert_eq!(of_bytes(b"\x89PNG\r\n\x1a\n\0\0", false), Preview::Binary);
        // A character cut in two at the end of what was read.
        let cut = &"za\u{17c}".as_bytes()[..3];
        assert_eq!(of_bytes(cut, true), text("za", true));
        // Latin-1 text reads with a few characters replaced.
        let latin = b"a long line of plain text with one \xe9 in it";
        assert!(matches!(of_bytes(latin, false), Preview::Text { .. }));
        assert_eq!(of_bytes(&[0xff, 0xfe, 0xfd, 0xfc], false), Preview::Binary);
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
