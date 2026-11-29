//! The tags, the stars and the comment of a file, as other programs
//! gave them to it. Nothing here changes them yet.
//!
//! They are not in the file but noted on it by the disk, as extended
//! attributes. On Linux the desktops agreed on plain text:
//! `user.xdg.tags` holds the tags with commas between them,
//! `user.baloo.rating` a number from 0 to 10, which is half stars, and
//! `user.xdg.comment` the comment. macOS keeps a list of its own kind
//! (a binary property list) under `com.apple.metadata:_kMDItemUserTags`,
//! where a tag is its name and, after a line break, the number of its
//! colour. The colour that Finder gave a file before there were tags is
//! in a byte of `com.apple.FinderInfo`. Stars and a comment are under
//! `com.apple.metadata:kMDItemStarRating` and
//! `com.apple.metadata:kMDItemFinderComment`.
//!
//! A file that came from the other system may carry the other system's
//! notes, so both kinds are read on both. A disk of Linux only takes
//! names that start with `user.`, and the programs that carry a Mac's
//! notes there put that in front of them: such a name is read too.
//!
//! Reading asks the system once for the names of what is noted on a
//! file, and once more for each of these that is there: for most files
//! that is one question. It is still a question for each file, so ask
//! for the files that are shown, not for every file of a folder.
//! Windows has no such notes, and a file in an archive or on a server
//! is not asked: these have no tags here.

use std::path::Path;

/// The seven colours that macOS gives a tag, by the number it writes
/// for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    Grey,
    Green,
    Purple,
    Blue,
    Yellow,
    Red,
    Orange,
}

impl Color {
    /// The colour macOS numbers `number`: 1 to 7, and 0 is none.
    fn of_number(number: u8) -> Option<Color> {
        Some(match number {
            1 => Color::Grey,
            2 => Color::Green,
            3 => Color::Purple,
            4 => Color::Blue,
            5 => Color::Yellow,
            6 => Color::Red,
            7 => Color::Orange,
            _ => return None,
        })
    }

    /// What Finder calls a tag of the colour that has no other name.
    pub fn name(self) -> &'static str {
        match self {
            Color::Grey => "Grey",
            Color::Green => "Green",
            Color::Purple => "Purple",
            Color::Blue => "Blue",
            Color::Yellow => "Yellow",
            Color::Red => "Red",
            Color::Orange => "Orange",
        }
    }
}

/// One tag: its name, and its colour where it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub color: Option<Color>,
}

/// What was given to one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tags {
    pub tags: Vec<Tag>,
    /// The stars in halves: 10 is five stars, 0 is none given.
    pub rating: u8,
    pub comment: Option<String>,
}

impl Tags {
    /// Whether nothing was given to the file.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.rating == 0 && self.comment.is_none()
    }

    /// The names of the tags with commas between them.
    pub fn names(&self) -> String {
        let names: Vec<&str> = self.tags.iter().map(|tag| tag.name.as_str()).collect();
        names.join(", ")
    }

    /// The stars as text: `★★★` for three, `★★★½` for three and a
    /// half, and nothing for none.
    pub fn stars(&self) -> String {
        let mut text = "★".repeat(usize::from(self.rating / 2));
        if self.rating % 2 == 1 {
            text.push('½');
        }
        text
    }

    fn add(&mut self, tag: Tag) {
        match self.tags.iter_mut().find(|has| has.name == tag.name) {
            // The same tag from both systems: the colour is kept.
            Some(has) => has.color = has.color.or(tag.color),
            None => self.tags.push(tag),
        }
    }
}

/// What was given to the file at `path`. Nothing when the disk keeps no
/// such notes, or cannot be asked.
pub fn of(path: &Path) -> Tags {
    if crate::remote::is_inside(path) {
        return Tags::default();
    }
    read(path)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read(path: &Path) -> Tags {
    use crate::copy::attributes;
    let names = attributes::noted(path);
    from(names.iter().map(|name| name.to_bytes()), |name| {
        let name = std::ffi::CString::new(name).ok()?;
        attributes::value(path, &name)
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read(_path: &Path) -> Tags {
    Tags::default()
}

/// What the notes of a file say: `names` are the names of all that is
/// noted on it, and `value` gives what is noted under one of them. It
/// is only asked for the names that are about tags.
#[cfg_attr(
    not(any(test, target_os = "linux", target_os = "macos")),
    allow(dead_code)
)]
fn from<'a>(
    names: impl Iterator<Item = &'a [u8]>,
    value: impl Fn(&[u8]) -> Option<Vec<u8>>,
) -> Tags {
    let mut found = Tags::default();
    // The colour of a Mac before it had tags: a tag only when no tag
    // has that colour.
    let mut label = None;
    for name in names {
        // A Mac's notes on a disk of Linux.
        let known = match name.strip_prefix(b"user.") {
            Some(rest) if rest.starts_with(b"com.apple.") => rest,
            _ => name,
        };
        let about = match known {
            b"user.xdg.tags" => About::Tags,
            b"user.baloo.rating" => About::Rating,
            b"user.xdg.comment" => About::Comment,
            b"com.apple.metadata:_kMDItemUserTags" => About::MacTags,
            b"com.apple.metadata:kMDItemStarRating" => About::MacRating,
            b"com.apple.metadata:kMDItemFinderComment" => About::MacComment,
            b"com.apple.FinderInfo" => About::MacLabel,
            _ => continue,
        };
        let Some(noted) = value(name) else {
            continue;
        };
        let text = || String::from_utf8_lossy(&noted).trim().to_owned();
        let comment = |text: String| Some(text).filter(|text| !text.is_empty());
        match about {
            About::Tags => {
                for name in text().split(',').map(str::trim) {
                    if !name.is_empty() {
                        found.add(Tag {
                            name: name.to_owned(),
                            color: None,
                        });
                    }
                }
            }
            About::Rating => found.rating = found.rating.max(text().parse().unwrap_or(0).min(10)),
            About::Comment => found.comment = found.comment.or(comment(text())),
            About::MacTags => {
                let Some(plist::Value::List(tags)) = plist::read(&noted) else {
                    continue;
                };
                for tag in tags {
                    if let plist::Value::Text(tag) = tag
                        && let Some(tag) = mac_tag(&tag)
                    {
                        found.add(tag);
                    }
                }
            }
            About::MacRating => {
                let stars = match plist::read(&noted) {
                    Some(plist::Value::Whole(stars)) => stars as f64,
                    Some(plist::Value::Real(stars)) => stars,
                    _ => continue,
                };
                if (0.0..=5.0).contains(&stars) {
                    found.rating = found.rating.max((stars * 2.0).round() as u8);
                }
            }
            About::MacComment => {
                if let Some(plist::Value::Text(text)) = plist::read(&noted) {
                    found.comment = found.comment.or(comment(text.trim().to_owned()));
                }
            }
            About::MacLabel => label = finder_label(&noted),
        }
    }
    if let Some(color) = label
        && !found.tags.iter().any(|tag| tag.color == Some(color))
    {
        found.add(Tag {
            name: color.name().to_owned(),
            color: Some(color),
        });
    }
    found
}

/// What a note that is read is about.
enum About {
    Tags,
    Rating,
    Comment,
    MacTags,
    MacRating,
    MacComment,
    MacLabel,
}

/// A tag as macOS writes one: the name, then a line break and the
/// number of the colour, which a tag without a colour may leave out.
fn mac_tag(text: &str) -> Option<Tag> {
    let (name, number) = match text.split_once('\n') {
        Some((name, number)) => (name, number.trim().parse().unwrap_or(0)),
        None => (text, 0),
    };
    let name = name.trim();
    (!name.is_empty()).then(|| Tag {
        name: name.to_owned(),
        color: Color::of_number(number),
    })
}

/// The colour Finder gave a file before there were tags: three bits of
/// the tenth of the 32 bytes that Finder keeps about a file.
fn finder_label(info: &[u8]) -> Option<Color> {
    Color::of_number((info.get(9)? >> 1) & 7)
}

/// As much of a binary property list as the notes of macOS need: whole
/// and real numbers, texts, and lists of these. The format is Apple's
/// `bplist00`: the objects, a table of where each one starts, and at the
/// end 32 bytes that say how wide the entries of the table and the
/// numbers of objects are, how many objects there are, which one is the
/// first, and where the table is.
mod plist {
    #[derive(Debug, Clone, PartialEq)]
    pub enum Value {
        Whole(i64),
        Real(f64),
        Text(String),
        List(Vec<Value>),
        /// A kind that no note read here uses.
        Other,
    }

    struct List<'a> {
        bytes: &'a [u8],
        /// How many bytes a place in the table and the number of an
        /// object take.
        place_size: usize,
        number_size: usize,
        objects: usize,
        table: usize,
    }

    /// A list inside a list inside a list, and so on, deeper than this
    /// is not read: no note is, and a file could be made to go on for
    /// ever.
    const DEEPEST: usize = 8;

    /// The first object of the list in `bytes`. None when it is no such
    /// list, or one that is cut short.
    pub fn read(bytes: &[u8]) -> Option<Value> {
        let rest = bytes.strip_prefix(b"bplist00")?;
        let end = rest.len().checked_sub(32)?;
        let trailer = &rest[end..];
        let list = List {
            bytes,
            place_size: usize::from(trailer[6]),
            number_size: usize::from(trailer[7]),
            objects: usize::try_from(whole(&trailer[8..16])?).ok()?,
            table: usize::try_from(whole(&trailer[24..32])?).ok()?,
        };
        let first = usize::try_from(whole(&trailer[16..24])?).ok()?;
        list.object(first, 0)
    }

    /// The number that `bytes` are, the largest part first.
    fn whole(bytes: &[u8]) -> Option<u64> {
        (1..=8).contains(&bytes.len()).then(|| {
            bytes
                .iter()
                .fold(0, |sum, byte| (sum << 8) | u64::from(*byte))
        })
    }

    impl List<'_> {
        fn object(&self, number: usize, depth: usize) -> Option<Value> {
            if number >= self.objects || depth > DEEPEST {
                return None;
            }
            let place = self
                .table
                .checked_add(number.checked_mul(self.place_size)?)?;
            let place = self.bytes.get(place..place.checked_add(self.place_size)?)?;
            let at = usize::try_from(whole(place)?).ok()?;
            let marker = *self.bytes.get(at)?;
            let (kind, small) = (marker >> 4, usize::from(marker & 0xf));
            let after = at + 1;
            Some(match kind {
                0x1 => {
                    let bytes = self.bytes.get(after..after.checked_add(1 << small)?)?;
                    // Sixteen bytes are a number too large for a note.
                    Value::Whole(whole(bytes)? as i64)
                }
                0x2 => {
                    let bytes = self.bytes.get(after..after.checked_add(1 << small)?)?;
                    match bytes.len() {
                        4 => Value::Real(f64::from(f32::from_be_bytes(bytes.try_into().ok()?))),
                        8 => Value::Real(f64::from_be_bytes(bytes.try_into().ok()?)),
                        _ => return None,
                    }
                }
                // Text of one byte for each letter, and of two.
                0x5 => {
                    let (len, after) = self.count(small, after)?;
                    let bytes = self.bytes.get(after..after.checked_add(len)?)?;
                    Value::Text(bytes.iter().map(|byte| char::from(*byte)).collect())
                }
                0x6 => {
                    let (len, after) = self.count(small, after)?;
                    let bytes = self
                        .bytes
                        .get(after..after.checked_add(len.checked_mul(2)?)?)?;
                    let units = bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| u16::from_be_bytes(*pair));
                    Value::Text(
                        char::decode_utf16(units)
                            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                            .collect(),
                    )
                }
                0xa => {
                    let (len, after) = self.count(small, after)?;
                    let end = after.checked_add(len.checked_mul(self.number_size)?)?;
                    let numbers = self.bytes.get(after..end)?;
                    let mut list = Vec::new();
                    for number in numbers.chunks_exact(self.number_size.max(1)) {
                        let number = usize::try_from(whole(number)?).ok()?;
                        list.push(self.object(number, depth + 1)?);
                    }
                    Value::List(list)
                }
                _ => Value::Other,
            })
        }

        /// How many letters or objects there are in what starts with a
        /// marker whose second half is `small`, and where they start:
        /// `small` itself, or for fifteen the whole number that follows.
        fn count(&self, small: usize, after: usize) -> Option<(usize, usize)> {
            if small != 0xf {
                return Some((small, after));
            }
            let marker = *self.bytes.get(after)?;
            if marker >> 4 != 0x1 {
                return None;
            }
            let start = after + 1;
            let end = start.checked_add(1 << (marker & 0xf))?;
            let len = whole(self.bytes.get(start..end)?)?;
            Some((usize::try_from(len).ok()?, end))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A property list of one list of texts, as macOS writes the tags
    /// of a file. A text with a letter beyond ASCII is written with two
    /// bytes for each.
    fn mac_list(texts: &[&str]) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        let mut places = vec![out.len()];
        out.push(0xa0 | texts.len() as u8);
        out.extend(1..=texts.len() as u8);
        for text in texts {
            places.push(out.len());
            write_text(&mut out, text);
        }
        finish(out, &places)
    }

    fn write_text(out: &mut Vec<u8>, text: &str) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let (kind, len) = match text.is_ascii() {
            true => (0x50, text.len()),
            false => (0x60, wide.len()),
        };
        match len < 15 {
            true => out.push(kind | len as u8),
            // A longer one says its length in a number after the marker.
            false => out.extend([kind | 0xf, 0x10, len as u8]),
        }
        match text.is_ascii() {
            true => out.extend(text.bytes()),
            false => out.extend(wide.iter().flat_map(|unit| unit.to_be_bytes())),
        }
    }

    /// The table and the last 32 bytes of a list whose objects start
    /// at `places`.
    fn finish(mut out: Vec<u8>, places: &[usize]) -> Vec<u8> {
        let table = out.len();
        out.extend(places.iter().map(|place| *place as u8));
        out.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        out.extend((places.len() as u64).to_be_bytes());
        out.extend(0u64.to_be_bytes());
        out.extend((table as u64).to_be_bytes());
        out
    }

    /// A property list of one object: a marker and its bytes.
    fn mac_one(object: &[u8]) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        out.extend(object);
        finish(out, &[8])
    }

    fn tag(name: &str, color: Option<Color>) -> Tag {
        Tag {
            name: name.to_owned(),
            color,
        }
    }

    /// What `notes` say, given as names and what is under each.
    fn said(notes: &[(&str, Vec<u8>)]) -> Tags {
        from(notes.iter().map(|(name, _)| name.as_bytes()), |name| {
            let found = notes.iter().find(|(has, _)| has.as_bytes() == name);
            found.map(|(_, value)| value.clone())
        })
    }

    #[test]
    fn the_tags_of_linux_are_read_from_plain_text() {
        let found = said(&[
            ("user.xdg.tags", b"holiday, family,,work ".to_vec()),
            ("user.baloo.rating", b"7".to_vec()),
            ("user.xdg.comment", b" On the beach \n".to_vec()),
            ("user.ffss.note", b"not about tags".to_vec()),
        ]);
        assert_eq!(
            found.tags,
            [tag("holiday", None), tag("family", None), tag("work", None)]
        );
        assert_eq!(found.names(), "holiday, family, work");
        assert_eq!((found.rating, found.stars().as_str()), (7, "★★★½"));
        assert_eq!(found.comment.as_deref(), Some("On the beach"));
        assert!(!found.is_empty());
        // More stars than there are, and what is no number.
        assert_eq!(said(&[("user.baloo.rating", b"200".to_vec())]).rating, 10);
        let none = said(&[
            ("user.baloo.rating", b"many".to_vec()),
            ("user.xdg.tags", b" , ".to_vec()),
            ("user.xdg.comment", b"  ".to_vec()),
        ]);
        assert!(none.is_empty());
        assert_eq!(none.stars(), "");
    }

    #[test]
    fn the_tags_of_a_mac_are_read_with_their_colours() {
        let list = mac_list(&[
            "Red\n6",
            "Urlaub für alle\n0",
            "plain",
            "a tag of twenty letters\n4",
        ]);
        let found = said(&[("com.apple.metadata:_kMDItemUserTags", list.clone())]);
        let expected = [
            tag("Red", Some(Color::Red)),
            tag("Urlaub für alle", None),
            tag("plain", None),
            tag("a tag of twenty letters", Some(Color::Blue)),
        ];
        assert_eq!(found.tags, expected);
        // The same on a disk of Linux, where a tool put `user.` first.
        let found = said(&[("user.com.apple.metadata:_kMDItemUserTags", list)]);
        assert_eq!(found.tags, expected);
    }

    #[test]
    fn the_colour_finder_gave_a_file_is_a_tag_once() {
        let mut info = vec![0u8; 32];
        info[9] = 2 << 1;
        let found = said(&[("com.apple.FinderInfo", info.clone())]);
        assert_eq!(found.tags, [tag("Green", Some(Color::Green))]);
        // A tag of that colour says it already.
        let found = said(&[
            ("com.apple.FinderInfo", info),
            (
                "com.apple.metadata:_kMDItemUserTags",
                mac_list(&["garden\n2"]),
            ),
        ]);
        assert_eq!(found.tags, [tag("garden", Some(Color::Green))]);
        // No colour, and fewer bytes than Finder writes.
        assert!(said(&[("com.apple.FinderInfo", vec![0u8; 32])]).is_empty());
        assert!(said(&[("com.apple.FinderInfo", vec![0xff; 4])]).is_empty());
    }

    #[test]
    fn the_stars_and_the_comment_of_a_mac_are_read() {
        let found = said(&[
            ("com.apple.metadata:kMDItemStarRating", mac_one(&[0x10, 4])),
            (
                "com.apple.metadata:kMDItemFinderComment",
                mac_list(&["unused"]),
            ),
        ]);
        assert_eq!((found.rating, found.comment), (8, None));
        let mut real = vec![0x23];
        real.extend(2.5f64.to_be_bytes());
        let mut comment = Vec::new();
        write_text(&mut comment, "Sent to Anna");
        let found = said(&[
            ("com.apple.metadata:kMDItemStarRating", mac_one(&real)),
            ("com.apple.metadata:kMDItemFinderComment", mac_one(&comment)),
        ]);
        assert_eq!(found.rating, 5);
        assert_eq!(found.comment.as_deref(), Some("Sent to Anna"));
    }

    #[test]
    fn the_same_tag_from_both_systems_is_listed_once() {
        let found = said(&[
            ("user.xdg.tags", b"work,Red".to_vec()),
            (
                "com.apple.metadata:_kMDItemUserTags",
                mac_list(&["Red\n6", "home"]),
            ),
        ]);
        assert_eq!(
            found.tags,
            [
                tag("work", None),
                tag("Red", Some(Color::Red)),
                tag("home", None)
            ]
        );
    }

    #[test]
    fn a_list_that_is_cut_short_or_goes_round_gives_nothing() {
        let whole = mac_list(&["Red\n6", "plain"]);
        for len in 0..whole.len() {
            // Whatever is left is read without going past its end.
            let _ = plist::read(&whole[..len]);
            let mut cut = whole[..len].to_vec();
            cut.extend(&whole[whole.len() - 32..]);
            let _ = plist::read(&cut);
        }
        assert_eq!(plist::read(b"not a list"), None);
        // A list whose only entry is the list itself.
        let mut round = b"bplist00".to_vec();
        round.extend([0xa1, 0]);
        let round = finish(round, &[8]);
        assert_eq!(plist::read(&round), None);
        // Every byte of a list changed in turn: nothing is read past
        // the end.
        for at in 0..whole.len() {
            let mut wrong = whole.clone();
            wrong[at] = 0xff;
            let _ = plist::read(&wrong);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn what_is_noted_on_a_file_on_the_disk_is_read() {
        use crate::copy::attributes::note;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("beach.jpg");
        std::fs::write(&file, "a picture").unwrap();
        assert!(of(&file).is_empty());
        assert!(of(&dir.path().join("gone")).is_empty());
        // A disk that keeps no notes has none to read.
        if !note(&file, c"user.xdg.tags", b"holiday,family") {
            return;
        }
        assert!(note(&file, c"user.baloo.rating", b"8"));
        let found = of(&file);
        assert_eq!(found.names(), "holiday, family");
        assert_eq!(found.stars(), "★★★★");
        assert_eq!(crate::info::of(&file).unwrap().tags, found);
    }
}
