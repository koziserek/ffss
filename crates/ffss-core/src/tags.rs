//! The tags, the stars and the comment of a file, as other programs
//! gave them to it, the giving of stars to one ([`rate`]) and of tags
//! ([`retag`]). The comment is not changed here. A file that is
//! rejected has the tag `Rejected`, since no system has a number of
//! stars for that: it goes with the stars, not with the other tags.
//!
//! **The tags of a photo are its keywords.** A photo, or a file with a
//! notes file beside it, keeps keywords there (`sidecar.rs`), and the
//! user sees one list: the system's tags and the keywords together
//! ([`Tags::given`]). What is given is written to both, so that a
//! program that reads only one of them finds them too.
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
//!
//! Stars are written the way the system of this machine writes them.
//! Where a file carries the notes of the other system too, those are
//! changed with them: else the two would say different things, and the
//! reading takes the larger number of stars.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The tag that says a file was looked at and is not wanted.
pub const REJECTED: &str = "Rejected";

/// What a file is given in one go: that it is rejected, or a number of
/// stars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Grade {
    Rejected,
    /// The stars in halves: 10 is five stars, 0 is none.
    Stars(u8),
}

impl Grade {
    /// This many whole stars, five at most.
    pub fn stars(whole: u8) -> Grade {
        Grade::Stars(whole.min(5) * 2)
    }

    /// The whole stars of it: none for a rejected file, and half a
    /// star does not count.
    pub fn whole(self) -> u8 {
        match self {
            Grade::Rejected => 0,
            Grade::Stars(halves) => halves.min(10) / 2,
        }
    }

    /// A star more than this, up to five, or a star less, down to
    /// none. A rejected file counts as one without stars, and half a
    /// star as none.
    pub fn stepped(self, more: bool) -> Grade {
        match more {
            true => Grade::stars(self.whole() + 1),
            false => Grade::stars(self.whole().saturating_sub(1)),
        }
    }

    /// The grade in words: `Rejected`, `No stars`, `1 star`,
    /// `3.5 stars`.
    pub fn in_words(self) -> String {
        match self {
            Grade::Rejected => "Rejected".to_owned(),
            Grade::Stars(0) => "No stars".to_owned(),
            Grade::Stars(2) => "1 star".to_owned(),
            Grade::Stars(halves) if halves % 2 == 0 => format!("{} stars", halves / 2),
            Grade::Stars(halves) => format!("{}.5 stars", halves / 2),
        }
    }
}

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
    /// What the notes files beside the file say (`sidecar.rs`), where
    /// it has any. Their stars are the ones that count.
    pub notes: Option<Box<crate::sidecar::Seen>>,
}

impl Tags {
    /// Whether nothing was given to the file.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.rating == 0 && self.comment.is_none() && self.notes.is_none()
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

    /// The tags the user gave the file: the system's and the keywords
    /// of its notes files, each name once whatever its case, and not
    /// the one that says it is rejected, which goes with the stars.
    pub fn given(&self) -> Vec<String> {
        let keywords = (self.notes.iter()).flat_map(|seen| seen.notes.keywords.iter());
        let names = (self.tags.iter().map(|tag| &tag.name)).chain(keywords);
        cleaned(names.map(String::as_str))
    }

    /// Whether the file has the tag that says it is rejected.
    pub fn rejected(&self) -> bool {
        self.tags.iter().any(|tag| is_rejected(&tag.name))
    }

    /// What the file is given: rejected, or its stars.
    pub fn grade(&self) -> Grade {
        match self.rejected() {
            true => Grade::Rejected,
            false => Grade::Stars(self.rating),
        }
    }

    /// The tags and stars with what the notes files of the file say.
    /// Their stars count over those the system keeps, which only say
    /// the same again for the programs that do not read notes files;
    /// but half a star that the system keeps on top of theirs stays.
    fn with(mut self, notes: Option<crate::sidecar::Seen>) -> Tags {
        match notes.as_ref().and_then(|seen| seen.notes.rating) {
            Some(stars) if stars < 0 => {
                self.rating = 0;
                if !self.rejected() {
                    self.tags.push(Tag {
                        name: REJECTED.to_owned(),
                        color: None,
                    });
                }
            }
            Some(stars) => {
                let stars = stars.clamp(0, 5) as u8;
                if self.rating / 2 != stars {
                    self.rating = stars * 2;
                }
                self.tags.retain(|tag| !is_rejected(&tag.name));
            }
            None => {}
        }
        self.notes = notes.map(Box::new);
        self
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
    read(path).with(crate::sidecar::read(path))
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

/// Whether a tag of this name says that its file is rejected.
fn is_rejected(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case(REJECTED)
}

/// Gives the file at `path` the grade `grade`, and says what it had
/// before. A rejected file loses its stars, and a file that gets stars
/// is rejected no more.
///
/// The stars go into the notes files beside the file (`sidecar.rs`),
/// which a photo gets when it has none, and into what the system keeps
/// on the file itself. One of the two is enough: the disk of a camera
/// keeps nothing on a file, and a text gets no notes file.
pub fn rate(path: &Path, grade: Grade) -> Result<Grade, String> {
    if crate::remote::is_inside(path) {
        return Err("a file on a server keeps no stars".to_owned());
    }
    let before = of(path).grade();
    let stars = match grade {
        Grade::Rejected => -1,
        Grade::Stars(_) => grade.whole() as i8,
    };
    let noted = crate::sidecar::write(path, &[crate::xmp::Field::Rating(stars)])?;
    match (noted, write(path, grade)) {
        (Some(_), _) | (None, Ok(_)) => Ok(before),
        (None, Err(e)) => Err(e),
    }
}

/// Gives the file at `path` these notes, and says what it had under
/// each of them before. The stars among them go the way of [`rate`];
/// the rest is kept in the notes files beside the file, which only a
/// photo gets when it has none.
pub fn note(path: &Path, fields: &[crate::xmp::Field]) -> Result<Vec<crate::xmp::Field>, String> {
    use crate::xmp::Field;
    if crate::remote::is_inside(path) {
        return Err("a file on a server keeps no notes".to_owned());
    }
    let (stars, rest): (Vec<&Field>, Vec<&Field>) =
        (fields.iter()).partition(|field| matches!(field, Field::Rating(_)));
    let mut before = Vec::new();
    if !rest.is_empty() {
        let rest: Vec<Field> = rest.into_iter().cloned().collect();
        let wrote = crate::sidecar::write(path, &rest)?
            .ok_or("only a photo, or a file with a notes file beside it, keeps such notes")?;
        let was = wrote.before.fields();
        let kind = std::mem::discriminant::<Field>;
        before.extend(
            rest.iter()
                .filter_map(|field| was.iter().find(|was| kind(was) == kind(field)).cloned()),
        );
    }
    for field in stars {
        let Field::Rating(stars) = field else {
            continue;
        };
        let grade = match *stars {
            ..0 => Grade::Rejected,
            stars => Grade::stars(stars as u8),
        };
        before.push(Field::Rating(match rate(path, grade)? {
            Grade::Rejected => -1,
            was => was.whole() as i8,
        }));
    }
    Ok(before)
}

/// Tags as given: each trimmed and once whatever its case, the first
/// of the same name kept, none empty, and not the one that says a file
/// is rejected. A comma parts two tags: Linux keeps them so.
pub fn cleaned<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names.flat_map(|name| name.split(',')).map(str::trim) {
        let had = |was: &String| was.to_lowercase() == name.to_lowercase();
        if !name.is_empty() && !is_rejected(name) && !kept.iter().any(had) {
            kept.push(name.to_owned());
        }
    }
    kept
}

/// The tags of a list with `names` added, or taken away whatever
/// their case.
pub fn with_tags(given: &[String], names: &[String], add: bool) -> Vec<String> {
    let named =
        |was: &String| (names.iter()).any(|name| name.trim().to_lowercase() == was.to_lowercase());
    let mut tags: Vec<String> = (given.iter())
        .filter(|was| add || !named(was))
        .cloned()
        .collect();
    if add {
        tags.extend(names.iter().cloned());
    }
    cleaned(tags.iter().map(String::as_str))
}

/// Why the thing at `path` cannot be given tags, when it cannot. On a
/// system that keeps no tags on files, only a photo can: in the notes
/// file beside it.
pub fn can_tag(path: &Path) -> Result<(), &'static str> {
    if crate::remote::is_inside(path) {
        return Err("A file on a server keeps no tags");
    }
    let photo = || crate::sidecar::kept_for(path) || !crate::sidecar::beside(path).is_empty();
    match cfg!(any(target_os = "linux", target_os = "macos")) || photo() {
        true => Ok(()),
        false => Err("Windows keeps no tags on files: only a photo has them, in its notes file"),
    }
}

/// Gives the thing at `path` the tags `names` and no others, and says
/// what it had before (as [`Tags::given`]). Whether it is rejected
/// stays as it is.
///
/// The tags go into what the system keeps on the file, and for a
/// photo, or a file with a notes file, into the keywords there too.
/// One of the two is enough: the disk of a camera keeps nothing on a
/// file, and a text gets no notes file.
pub fn retag(path: &Path, names: &[String]) -> Result<Vec<String>, String> {
    if crate::remote::is_inside(path) {
        return Err("a file on a server keeps no tags".to_owned());
    }
    let had = of(path);
    let before = had.given();
    let names = cleaned(names.iter().map(String::as_str));
    if names == before {
        // Nothing to change: not even on a disk that keeps no tags.
        return Ok(before);
    }
    // A photo without notes gets a notes file for its tags, not for
    // none.
    let noted = match had.notes.is_some() || !names.is_empty() {
        true => crate::sidecar::write(path, &[crate::xmp::Field::Keywords(names.clone())])?,
        false => None,
    };
    match (noted, write_tags(path, &names)) {
        (Some(_), _) | (None, Ok(())) => Ok(before),
        (None, Err(e)) => Err(e),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn write_tags(path: &Path, names: &[String]) -> Result<(), String> {
    write_changes(path, To::Tags(names), "tags").map(|_| ())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn write_tags(_path: &Path, _names: &[String]) -> Result<(), String> {
    Err("this system keeps no tags on files".to_owned())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn write(path: &Path, grade: Grade) -> Result<Grade, String> {
    write_changes(path, To::Grade(grade), "stars")
}

/// Notes on the file at `path` what `to` asks, and says the grade it
/// had. `what` says what the disk keeps none of, when it keeps none.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn write_changes(path: &Path, to: To, what: &str) -> Result<Grade, String> {
    use crate::copy::attributes;
    std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    let names = attributes::noted(path);
    let value = |name: &[u8]| {
        let name = std::ffi::CString::new(name).ok()?;
        attributes::value(path, &name)
    };
    let names = || names.iter().map(|name| name.to_bytes());
    let before = from(names(), value).grade();
    for (name, noted) in changes(names(), value, to, cfg!(target_os = "macos")) {
        let name = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
        attributes::change(path, &name, noted.as_deref()).map_err(|e| match e.kind() {
            std::io::ErrorKind::Unsupported => format!("the disk keeps no {what} on files"),
            _ => e.to_string(),
        })?;
    }
    Ok(before)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn write(_path: &Path, _grade: Grade) -> Result<Grade, String> {
    Err("this system keeps no stars on files".to_owned())
}

/// What a change of the notes on a file is to: a grade, or these tags
/// and no others.
#[derive(Clone, Copy)]
#[cfg_attr(
    not(any(test, target_os = "linux", target_os = "macos")),
    allow(dead_code)
)]
enum To<'a> {
    Grade(Grade),
    Tags(&'a [String]),
}

/// What has to be noted on a file for it to have what `to` says: each
/// name with what is noted under it from now on, or with nothing where
/// the note goes. `names` and `value` say what is noted on it now, as
/// for [`from`]. The stars and the tags of this system are written,
/// those of a Mac with `mac`, and the other system's where the file
/// has them. A note that is as it has to be is not named.
///
/// A grade leaves the other tags as they are, and tags leave the stars
/// and whether the file is rejected; a tag of a Mac keeps its colour.
#[cfg_attr(
    not(any(test, target_os = "linux", target_os = "macos")),
    allow(dead_code)
)]
fn changes<'a>(
    names: impl Iterator<Item = &'a [u8]>,
    value: impl Fn(&[u8]) -> Option<Vec<u8>>,
    to: To,
    mac: bool,
) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    let (halves, rejected) = match to {
        To::Grade(Grade::Rejected) => (0, Some(true)),
        To::Grade(Grade::Stars(halves)) => (halves.min(10), Some(false)),
        To::Tags(_) => (0, None),
    };
    let names_to = match to {
        To::Tags(names) => Some(names),
        To::Grade(_) => None,
    };
    let mut all: Vec<&[u8]> = names.filter(|name| about(name).is_some()).collect();
    let own: [&[u8]; 2] = match mac {
        true => [
            b"com.apple.metadata:kMDItemStarRating",
            b"com.apple.metadata:_kMDItemUserTags",
        ],
        false => [b"user.baloo.rating", b"user.xdg.tags"],
    };
    for name in own {
        if !all.contains(&name) {
            all.push(name);
        }
    }
    let mut changes = Vec::new();
    for name in all {
        let now = value(name);
        let then = match about(name) {
            Some(About::Rating | About::MacRating) if names_to.is_some() => continue,
            Some(About::Rating) => (halves > 0).then(|| halves.to_string().into_bytes()),
            Some(About::MacRating) => (halves > 0).then(|| plist::number(halves)),
            Some(About::Tags) => {
                let text = String::from_utf8_lossy(now.as_deref().unwrap_or_default()).into_owned();
                let had: Vec<&str> = (text.split(',').map(str::trim))
                    .filter(|tag| !tag.is_empty())
                    .collect();
                let mut tags: Vec<&str> = match names_to {
                    Some(names) => names.iter().map(String::as_str).collect(),
                    None => had
                        .iter()
                        .copied()
                        .filter(|tag| !is_rejected(tag))
                        .collect(),
                };
                if rejected.unwrap_or_else(|| had.iter().any(|tag| is_rejected(tag))) {
                    tags.push(REJECTED);
                }
                (!tags.is_empty()).then(|| tags.join(",").into_bytes())
            }
            Some(About::MacTags) => {
                let mut tags = match now.as_deref().map(plist::read) {
                    Some(Some(plist::Value::List(tags))) => tags,
                    // A list that cannot be read is left as it is.
                    Some(_) => continue,
                    None => Vec::new(),
                };
                let is_rejection = |tag: &plist::Value| match tag {
                    plist::Value::Text(tag) => {
                        mac_tag(tag).is_some_and(|tag| is_rejected(&tag.name))
                    }
                    _ => false,
                };
                let was_rejected = tags.iter().any(is_rejection);
                if let Some(names) = names_to {
                    // Each tag as the file had it, with its colour, or
                    // new and without one.
                    let as_had = |name: &String| {
                        let same = |tag: &&plist::Value| match tag {
                            plist::Value::Text(text) => {
                                mac_tag(text).is_some_and(|tag| tag.name == *name)
                            }
                            _ => false,
                        };
                        (tags.iter().find(same).cloned())
                            .unwrap_or_else(|| plist::Value::Text(name.clone()))
                    };
                    let kept: Vec<plist::Value> = names.iter().map(as_had).collect();
                    tags = kept;
                } else {
                    tags.retain(|tag| matches!(tag, plist::Value::Text(_)) && !is_rejection(tag));
                }
                if rejected.unwrap_or(was_rejected) {
                    // Red, as Finder numbers it.
                    tags.push(plist::Value::Text(format!("{REJECTED}\n6")));
                }
                let texts = tags.iter().filter_map(|tag| match tag {
                    plist::Value::Text(tag) => Some(tag.as_str()),
                    _ => None,
                });
                (!tags.is_empty()).then(|| plist::list(texts))
            }
            _ => continue,
        };
        // The same stars may be written in another way: a note is
        // changed when it says something else, not when it looks
        // different.
        let same = match (&now, &then) {
            (None, None) => true,
            (Some(now), Some(then)) => {
                now == then
                    || (matches!(about(name), Some(About::MacRating))
                        && mac_stars(now).is_some_and(|stars| mac_stars(then) == Some(stars)))
            }
            _ => false,
        };
        if !same {
            changes.push((name.to_vec(), then));
        }
    }
    changes
}

/// What the note named `name` is about, when it is about tags.
fn about(name: &[u8]) -> Option<About> {
    // A Mac's notes on a disk of Linux.
    let known = match name.strip_prefix(b"user.") {
        Some(rest) if rest.starts_with(b"com.apple.") => rest,
        _ => name,
    };
    Some(match known {
        b"user.xdg.tags" => About::Tags,
        b"user.baloo.rating" => About::Rating,
        b"user.xdg.comment" => About::Comment,
        b"com.apple.metadata:_kMDItemUserTags" => About::MacTags,
        b"com.apple.metadata:kMDItemStarRating" => About::MacRating,
        b"com.apple.metadata:kMDItemFinderComment" => About::MacComment,
        b"com.apple.FinderInfo" => About::MacLabel,
        _ => return None,
    })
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
        let Some(about) = about(name) else {
            continue;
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
                if let Some(halves) = mac_stars(&noted) {
                    found.rating = found.rating.max(halves);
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

/// The stars that a note of macOS says, in halves: a whole or a real
/// number of stars from none to five.
fn mac_stars(noted: &[u8]) -> Option<u8> {
    let stars = match plist::read(noted)? {
        plist::Value::Whole(stars) => stars as f64,
        plist::Value::Real(stars) => stars,
        _ => return None,
    };
    (0.0..=5.0)
        .contains(&stars)
        .then(|| (stars * 2.0).round() as u8)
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

    /// A list of one object that is a number of stars, given in
    /// halves: a whole number, or a real one for half a star.
    pub fn number(halves: u8) -> Vec<u8> {
        let object = match halves % 2 {
            0 => vec![0x10, halves / 2],
            _ => {
                let mut object = vec![0x23];
                object.extend((f64::from(halves) / 2.0).to_be_bytes());
                object
            }
        };
        written(vec![object])
    }

    /// A list of one object that is a list of `texts`, as macOS writes
    /// the tags of a file.
    pub fn list<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<u8> {
        let texts: Vec<Vec<u8>> = texts.map(text).collect();
        let mut first = Vec::new();
        mark(&mut first, 0xa0, texts.len());
        // Each entry is the number of its object, in two bytes.
        for number in 1..=texts.len() {
            first.extend((number as u16).to_be_bytes());
        }
        let mut objects = vec![first];
        objects.extend(texts);
        written(objects)
    }

    /// A text as an object: a byte for each letter where all are
    /// ASCII, else two.
    fn text(text: &str) -> Vec<u8> {
        let mut object = Vec::new();
        match text.is_ascii() {
            true => {
                mark(&mut object, 0x50, text.len());
                object.extend(text.bytes());
            }
            false => {
                let units: Vec<u16> = text.encode_utf16().collect();
                mark(&mut object, 0x60, units.len());
                object.extend(units.iter().flat_map(|unit| unit.to_be_bytes()));
            }
        }
        object
    }

    /// The marker of an object of `kind` that holds `count` letters or
    /// objects: fifteen and more are said in a number after it.
    fn mark(out: &mut Vec<u8>, kind: u8, count: usize) {
        match count < 15 {
            true => out.push(kind | count as u8),
            false => {
                out.extend([kind | 0xf, 0x12]);
                out.extend((count as u32).to_be_bytes());
            }
        }
    }

    /// The list made of `objects`, the first of which is the one a
    /// reader starts with: the objects, the table of where each
    /// starts in four bytes, and the last 32 bytes.
    fn written(objects: Vec<Vec<u8>>) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        let mut places = Vec::new();
        for object in &objects {
            places.push(out.len() as u32);
            out.extend(object);
        }
        let table = out.len() as u64;
        out.extend(places.iter().flat_map(|place| place.to_be_bytes()));
        out.extend([0, 0, 0, 0, 0, 0, 4, 2]);
        out.extend((objects.len() as u64).to_be_bytes());
        out.extend(0u64.to_be_bytes());
        out.extend(table.to_be_bytes());
        out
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

    /// The notes that `notes` become when a file with them is given
    /// `grade` on Linux, or on a Mac with `mac`.
    fn graded(notes: &[(&str, Vec<u8>)], grade: Grade, mac: bool) -> Vec<(String, Vec<u8>)> {
        changed_to(notes, To::Grade(grade), mac)
    }

    /// The notes that `notes` become when a file with them is changed
    /// to `to`.
    fn changed_to(notes: &[(&str, Vec<u8>)], to: To, mac: bool) -> Vec<(String, Vec<u8>)> {
        let changed = changes(
            notes.iter().map(|(name, _)| name.as_bytes()),
            |name| {
                let found = notes.iter().find(|(has, _)| has.as_bytes() == name);
                found.map(|(_, value)| value.clone())
            },
            to,
            mac,
        );
        let mut after: Vec<(String, Vec<u8>)> = (notes.iter())
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        for (name, value) in changed {
            let name = String::from_utf8(name).unwrap();
            after.retain(|(has, _)| *has != name);
            if let Some(value) = value {
                after.push((name, value));
            }
        }
        after
    }

    /// What notes say that are given as owned names.
    fn said_by(notes: &[(String, Vec<u8>)]) -> Tags {
        let notes: Vec<(&str, Vec<u8>)> = (notes.iter())
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        said(&notes)
    }

    #[test]
    fn a_grade_says_what_it_is_in_words() {
        assert_eq!(Grade::Rejected.in_words(), "Rejected");
        assert_eq!(Grade::stars(0).in_words(), "No stars");
        assert_eq!(Grade::stars(1).in_words(), "1 star");
        assert_eq!(Grade::stars(9).in_words(), "5 stars");
        assert_eq!(Grade::Stars(7).in_words(), "3.5 stars");
        assert_eq!(Grade::Stars(7).whole(), 3);
        assert_eq!(Grade::Rejected.whole(), 0);
        assert_eq!(Grade::Rejected.stepped(false), Grade::stars(0));
        assert_eq!(Grade::Stars(7).stepped(true), Grade::stars(4));
        assert_eq!(Grade::stars(5).stepped(true), Grade::stars(5));
    }

    #[test]
    fn stars_are_written_as_linux_writes_them() {
        // A file without notes gets the one note of its stars.
        let after = graded(&[], Grade::stars(3), false);
        assert_eq!(after, [("user.baloo.rating".to_owned(), b"6".to_vec())]);
        assert_eq!(said_by(&after).grade(), Grade::stars(3));
        // No stars takes the note away, and the other notes stay.
        let notes = [
            ("user.xdg.tags", b"holiday".to_vec()),
            ("user.baloo.rating", b"6".to_vec()),
            ("user.xdg.comment", b"On the beach".to_vec()),
        ];
        let after = graded(&notes, Grade::stars(0), false);
        assert_eq!(after.len(), 2);
        let found = said_by(&after);
        assert_eq!((found.names().as_str(), found.rating), ("holiday", 0));
        assert_eq!(found.comment.as_deref(), Some("On the beach"));
        // The stars a file has already are not written again.
        let none = changes(
            ["user.baloo.rating".as_bytes()].into_iter(),
            |_| Some(b"6".to_vec()),
            To::Grade(Grade::stars(3)),
            false,
        );
        assert_eq!(none, []);
    }

    #[test]
    fn a_rejected_file_has_the_tag_and_no_stars() {
        let notes = [
            ("user.xdg.tags", b"holiday, family".to_vec()),
            ("user.baloo.rating", b"8".to_vec()),
        ];
        let after = graded(&notes, Grade::Rejected, false);
        let found = said_by(&after);
        assert_eq!(found.names(), "holiday, family, Rejected");
        assert_eq!(found.grade(), Grade::Rejected);
        assert!(found.rejected() && found.rating == 0);
        // Stars take the tag away again, however it is written.
        let notes = [("user.xdg.tags", b"rejected ,holiday".to_vec())];
        let after = graded(&notes, Grade::stars(5), false);
        let found = said_by(&after);
        assert_eq!((found.names().as_str(), found.rating), ("holiday", 10));
        // The only tag gone, the note of the tags goes too.
        let notes = [("user.xdg.tags", b"Rejected".to_vec())];
        assert_eq!(graded(&notes, Grade::stars(0), false), []);
    }

    #[test]
    fn stars_are_written_as_a_mac_writes_them() {
        let after = graded(&[], Grade::stars(4), true);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].0, "com.apple.metadata:kMDItemStarRating");
        assert_eq!(plist::read(&after[0].1), Some(plist::Value::Whole(4)));
        assert_eq!(said_by(&after).rating, 8);
        // Half a star is a real number there.
        let after = graded(&[], Grade::Stars(5), true);
        assert_eq!(plist::read(&after[0].1), Some(plist::Value::Real(2.5)));
        // The same stars written as a real number are left alone.
        let mut real = vec![0x23];
        real.extend(4f64.to_be_bytes());
        let none = changes(
            ["com.apple.metadata:kMDItemStarRating".as_bytes()].into_iter(),
            |_| Some(mac_one(&real)),
            To::Grade(Grade::stars(4)),
            true,
        );
        assert_eq!(none, []);
        // Rejected is a red tag, and the tags that were there keep
        // their colours.
        let many = ["garden\n2", "Urlaub für alle", "a tag of twenty letters\n4"];
        let notes = [
            ("com.apple.metadata:_kMDItemUserTags", mac_list(&many)),
            ("com.apple.metadata:kMDItemStarRating", mac_one(&[0x10, 4])),
        ];
        let after = graded(&notes, Grade::Rejected, true);
        let found = said_by(&after);
        assert_eq!(
            found.tags,
            [
                tag("garden", Some(Color::Green)),
                tag("Urlaub für alle", None),
                tag("a tag of twenty letters", Some(Color::Blue)),
                tag("Rejected", Some(Color::Red)),
            ]
        );
        assert_eq!(found.grade(), Grade::Rejected);
        let after = graded(&notes, Grade::stars(1), true);
        assert_eq!(after.len(), 2);
        assert_eq!((said_by(&after).tags.len(), said_by(&after).rating), (3, 2));
        // A list of tags that cannot be read is not written over.
        let broken = [("com.apple.metadata:_kMDItemUserTags", b"what".to_vec())];
        let after = graded(&broken, Grade::Rejected, true);
        assert!(after.contains(&(broken[0].0.to_owned(), b"what".to_vec())));
    }

    #[test]
    fn tags_are_given_and_the_stars_and_rejection_stay() {
        let names =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        // A file without notes gets the tags of this system.
        let after = changed_to(&[], To::Tags(&names(&["sea", "sky"])), false);
        assert_eq!(after, [("user.xdg.tags".to_owned(), b"sea,sky".to_vec())]);
        // The stars stay, and so does Rejected.
        let notes = [
            ("user.xdg.tags", b"old, Rejected".to_vec()),
            ("user.baloo.rating", b"6".to_vec()),
        ];
        let after = changed_to(&notes, To::Tags(&names(&["new"])), false);
        let found = said_by(&after);
        assert_eq!((found.names().as_str(), found.rating), ("new, Rejected", 6));
        // No tags takes the note away.
        let notes = [("user.xdg.tags", b"old".to_vec())];
        assert_eq!(changed_to(&notes, To::Tags(&[]), false), []);
        // The same tags are not written again.
        assert_eq!(
            changes(
                ["user.xdg.tags".as_bytes()].into_iter(),
                |_| Some(b"a,b".to_vec()),
                To::Tags(&names(&["a", "b"])),
                false
            ),
            []
        );
        // On a Mac a tag that stays keeps its colour, and the notes of
        // Linux on the same file say the same.
        let notes = [
            (
                "com.apple.metadata:_kMDItemUserTags",
                mac_list(&["garden\n2", "Rejected\n6"]),
            ),
            ("user.xdg.tags", b"garden,Rejected".to_vec()),
        ];
        let after = changed_to(&notes, To::Tags(&names(&["garden", "Café"])), true);
        let found = said_by(&after);
        assert_eq!(
            found.tags,
            [
                tag("garden", Some(Color::Green)),
                tag("Café", None),
                tag("Rejected", Some(Color::Red)),
            ]
        );
        let linux = after
            .iter()
            .find(|(name, _)| name == "user.xdg.tags")
            .unwrap();
        assert_eq!(linux.1, "garden,Café,Rejected".as_bytes());
    }

    #[test]
    fn tags_are_cleaned_and_added_and_taken_away_whatever_their_case() {
        let given = cleaned([" sea", "Sky, sea ", "", "rejected", "sky", "dawn"].into_iter());
        assert_eq!(given, ["sea", "Sky", "dawn"]);
        let one = |name: &str| vec![name.to_owned()];
        assert_eq!(with_tags(&given, &one("SKY"), false), ["sea", "dawn"]);
        assert_eq!(with_tags(&given, &one("sea"), true), ["sea", "Sky", "dawn"]);
        let two = vec![" new ".to_owned(), "dawn".to_owned()];
        assert_eq!(with_tags(&given, &two, true), ["sea", "Sky", "dawn", "new"]);
        assert_eq!(with_tags(&given, &two, false), ["sea", "Sky"]);
        // The keywords of a photo are among its tags.
        let tags = Tags {
            tags: vec![tag("sea", None), tag("Rejected", Some(Color::Red))],
            notes: Some(Box::new(crate::sidecar::Seen {
                notes: crate::xmp::Notes {
                    keywords: vec!["Sea".to_owned(), "boat".to_owned()],
                    ..Default::default()
                },
                ..Default::default()
            })),
            ..Default::default()
        };
        assert_eq!(tags.given(), ["sea", "boat"]);
    }

    #[test]
    fn the_notes_of_the_other_system_are_changed_with_the_own() {
        // A file from a Mac on a disk of Linux: both say the stars.
        let notes = [
            (
                "user.com.apple.metadata:kMDItemStarRating",
                mac_one(&[0x10, 5]),
            ),
            (
                "user.com.apple.metadata:_kMDItemUserTags",
                mac_list(&["Rejected\n6", "home"]),
            ),
        ];
        let after = graded(&notes, Grade::stars(2), false);
        let found = said_by(&after);
        assert_eq!((found.names().as_str(), found.rating), ("home", 4));
        assert_eq!(after.len(), 3);
        // And a file from Linux on a Mac.
        let notes = [("user.baloo.rating", b"10".to_vec())];
        let after = graded(&notes, Grade::Rejected, true);
        assert_eq!(said_by(&after).grade(), Grade::Rejected);
        assert_eq!(said_by(&after).rating, 0);
    }

    #[test]
    fn a_long_list_of_long_tags_is_read_as_it_was_written() {
        let long = "a tag that goes on and on ".repeat(12);
        let names: Vec<String> = (0..40).map(|n| format!("{long}{n} für")).collect();
        let list = plist::list(names.iter().map(String::as_str));
        let Some(plist::Value::List(read)) = plist::read(&list) else {
            panic!("no list was read");
        };
        let read: Vec<String> = (read.into_iter())
            .map(|value| match value {
                plist::Value::Text(text) => text,
                other => panic!("{other:?} is no text"),
            })
            .collect();
        assert_eq!(read, names);
        assert_eq!(
            plist::read(&plist::list(std::iter::empty())),
            Some(plist::Value::List(Vec::new()))
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn stars_given_to_a_file_on_the_disk_are_read_again() {
        use crate::copy::attributes::note;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("beach.jpg");
        std::fs::write(&file, "a picture").unwrap();
        assert!(rate(&dir.path().join("gone"), Grade::stars(1)).is_err());
        // A disk that keeps no notes has none to write.
        if !note(&file, c"user.xdg.comment", b"On the beach") {
            assert!(rate(&file, Grade::stars(3)).is_err());
            return;
        }
        assert_eq!(rate(&file, Grade::stars(3)), Ok(Grade::stars(0)));
        assert_eq!(of(&file).stars(), "★★★");
        assert_eq!(rate(&file, Grade::Rejected), Ok(Grade::stars(3)));
        let found = of(&file);
        assert!(found.rejected() && found.rating == 0);
        assert_eq!(found.comment.as_deref(), Some("On the beach"));
        assert_eq!(rate(&file, Grade::stars(0)), Ok(Grade::Rejected));
        assert_eq!(of(&file).names(), "");
        // Nothing to take away is no error.
        assert_eq!(rate(&file, Grade::stars(0)), Ok(Grade::stars(0)));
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
