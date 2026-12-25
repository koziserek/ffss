//! A name without the marks on its letters, so that a search for `rome`
//! finds `Rôme` and one for `zalia` finds `žalia`.
//!
//! The table keeps each name in lower case ([`super::push_lower`]). What
//! is held against a search is that with every letter that has a mark
//! made the plain letter under it: `é` is `e`, `ž` is `z`, `ł` is `l`,
//! `ß` is `ss`. A mark that is a character of its own, as macOS writes
//! the marks of a name, is left out. Nothing is kept of it: a name of
//! plain letters, as most are, is taken as it is, and any other is
//! folded when a search looks at it.
//!
//! The letters are those of the Latin alphabets, the Greek vowels with
//! an accent, and the Cyrillic `ё`. It is a table written here and not
//! a library, since all it has to tell is which plain letter a search
//! may type for one with a mark.

/// The plain letters `c` is searched as, in lower case. None for a
/// character that stays as it is, and nothing for a mark that goes on
/// the letter before it.
pub(super) fn plain(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        // Marks that go on the letter before them.
        0x300..=0x36f => "",
        // Latin-1.
        0xc0..=0xc5 | 0xe0..=0xe5 => "a",
        0xc6 | 0xe6 => "ae",
        0xc7 | 0xe7 => "c",
        0xc8..=0xcb | 0xe8..=0xeb => "e",
        0xcc..=0xcf | 0xec..=0xef => "i",
        0xd0 | 0xf0 => "d",
        0xd1 | 0xf1 => "n",
        0xd2..=0xd6 | 0xd8 | 0xf2..=0xf6 | 0xf8 => "o",
        0xd9..=0xdc | 0xf9..=0xfc => "u",
        0xdd | 0xfd | 0xff => "y",
        0xdf => "ss",
        // Latin Extended-A.
        0x100..=0x105 => "a",
        0x106..=0x10d => "c",
        0x10e..=0x111 => "d",
        0x112..=0x11b => "e",
        0x11c..=0x123 => "g",
        0x124..=0x127 => "h",
        0x128..=0x131 => "i",
        0x132..=0x133 => "ij",
        0x134..=0x135 => "j",
        0x136..=0x138 => "k",
        0x139..=0x142 => "l",
        0x143..=0x14b => "n",
        0x14c..=0x151 => "o",
        0x152..=0x153 => "oe",
        0x154..=0x159 => "r",
        0x15a..=0x161 => "s",
        0x162..=0x167 => "t",
        0x168..=0x173 => "u",
        0x174..=0x175 => "w",
        0x176..=0x178 => "y",
        0x179..=0x17e => "z",
        0x17f => "s",
        // Latin Extended-B, the letters with marks.
        0x1a0..=0x1a1 => "o",
        0x1af..=0x1b0 => "u",
        0x1cd..=0x1ce => "a",
        0x1cf..=0x1d0 => "i",
        0x1d1..=0x1d2 => "o",
        0x1d3..=0x1dc => "u",
        0x1e6..=0x1e7 | 0x1f4..=0x1f5 => "g",
        0x1e8..=0x1e9 => "k",
        0x1ea..=0x1ed => "o",
        0x1f8..=0x1f9 => "n",
        0x200..=0x203 | 0x226..=0x227 => "a",
        0x204..=0x207 | 0x228..=0x229 => "e",
        0x208..=0x20b => "i",
        0x20c..=0x20f | 0x22a..=0x231 => "o",
        0x210..=0x213 => "r",
        0x214..=0x217 => "u",
        0x218..=0x219 => "s",
        0x21a..=0x21b => "t",
        0x21e..=0x21f => "h",
        0x232..=0x233 => "y",
        // Greek vowels with an accent.
        0x386 | 0x3ac => "α",
        0x388 | 0x3ad => "ε",
        0x389 | 0x3ae => "η",
        0x38a | 0x390 | 0x3aa | 0x3af | 0x3ca => "ι",
        0x38c | 0x3cc => "ο",
        0x38e | 0x3ab | 0x3b0 | 0x3cb | 0x3cd => "υ",
        0x38f | 0x3ce => "ω",
        // Cyrillic.
        0x401 | 0x451 => "е",
        // Latin Extended Additional: the letters of Vietnamese and of
        // other alphabets, each large letter before its small one.
        0x1e00..=0x1e01 | 0x1e9a | 0x1ea0..=0x1eb7 => "a",
        0x1e02..=0x1e07 => "b",
        0x1e08..=0x1e09 => "c",
        0x1e0a..=0x1e13 => "d",
        0x1e14..=0x1e1d | 0x1eb8..=0x1ec7 => "e",
        0x1e1e..=0x1e1f => "f",
        0x1e20..=0x1e21 => "g",
        0x1e22..=0x1e2b | 0x1e96 => "h",
        0x1e2c..=0x1e2f | 0x1ec8..=0x1ecb => "i",
        0x1e30..=0x1e35 => "k",
        0x1e36..=0x1e3d => "l",
        0x1e3e..=0x1e43 => "m",
        0x1e44..=0x1e4b => "n",
        0x1e4c..=0x1e53 | 0x1ecc..=0x1ee3 => "o",
        0x1e54..=0x1e57 => "p",
        0x1e58..=0x1e5f => "r",
        0x1e60..=0x1e69 | 0x1e9b => "s",
        0x1e6a..=0x1e71 | 0x1e97 => "t",
        0x1e72..=0x1e7b | 0x1ee4..=0x1ef1 => "u",
        0x1e7c..=0x1e7f => "v",
        0x1e80..=0x1e89 | 0x1e98 => "w",
        0x1e8a..=0x1e8d => "x",
        0x1e8e..=0x1e8f | 0x1e99 | 0x1ef2..=0x1ef9 => "y",
        0x1e90..=0x1e95 => "z",
        _ => return None,
    })
}

/// Writes `lower`, a name in lower case, into `to` without the marks on
/// its letters, in place of what `to` had. Bytes that are no text stay
/// as they are.
pub(super) fn fold_into(lower: &[u8], to: &mut Vec<u8>) {
    to.clear();
    for chunk in lower.utf8_chunks() {
        for c in chunk.valid().chars() {
            match plain(c) {
                Some(plain) => to.extend_from_slice(plain.as_bytes()),
                None => to.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
        to.extend_from_slice(chunk.invalid());
    }
}

/// A text as a search holds it against names: in lower case, as the
/// table has names, and without the marks on its letters.
pub(super) fn folded(text: &str) -> Vec<u8> {
    let mut lower = Vec::with_capacity(text.len());
    super::push_lower(text.as_bytes(), &mut lower);
    if lower.is_ascii() {
        return lower;
    }
    let mut to = Vec::with_capacity(lower.len());
    fold_into(&lower, &mut to);
    to
}

/// As [`folded`], with where in `text` each byte of the result comes
/// from, and one more for the end: what is found in the folded name is
/// shown in the name as it is written.
pub(super) fn folded_with_places(text: &str) -> (Vec<u8>, Vec<usize>) {
    let mut to = Vec::with_capacity(text.len());
    let mut places = Vec::with_capacity(text.len() + 1);
    let mut lower = Vec::with_capacity(4);
    for (at, c) in text.char_indices() {
        lower.clear();
        super::push_lower(c.encode_utf8(&mut [0; 4]).as_bytes(), &mut lower);
        let before = to.len();
        match std::str::from_utf8(&lower)
            .ok()
            .and_then(|s| s.chars().next())
        {
            Some(small) => match plain(small) {
                Some(plain) => to.extend_from_slice(plain.as_bytes()),
                None => to.extend_from_slice(&lower),
            },
            None => to.extend_from_slice(&lower),
        }
        places.resize(places.len() + to.len() - before, at);
    }
    places.push(text.len());
    (to, places)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(text: &str) -> String {
        String::from_utf8(folded(text)).unwrap()
    }

    #[test]
    fn letters_lose_their_marks_and_plain_names_stay() {
        assert_eq!(fold("Rôme.PNG"), "rome.png");
        assert_eq!(fold("Žalia ąžuolų giraitė"), "zalia azuolu giraite");
        assert_eq!(fold("Straße Łódź Ærø"), "strasse lodz aero");
        assert_eq!(fold("Việt Nam"), "viet nam");
        assert_eq!(fold("Ελλάδα ёж"), "ελλαδα еж");
        // A mark written as a character of its own, as macOS has names.
        assert_eq!(fold("Ro\u{302}me"), "rome");
        assert_eq!(fold("notes 2026.txt"), "notes 2026.txt");
        assert_eq!(fold("日本語"), "日本語");
    }

    #[test]
    fn bytes_that_are_no_text_stay() {
        let mut to = Vec::new();
        fold_into(b"a\xff\xc3\xa9", &mut to);
        assert_eq!(to, b"a\xffe");
    }

    #[test]
    fn each_folded_byte_says_where_it_is_in_the_name() {
        let (folded, places) = folded_with_places("Rôme ß.x");
        assert_eq!(folded, b"rome ss.x");
        // ô has two bytes in the name and one here, ß one more here.
        assert_eq!(places, [0, 1, 3, 4, 5, 6, 6, 8, 9, 10]);
    }
}
