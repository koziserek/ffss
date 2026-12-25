//! The notes files beside photos: `IMG_1.xmp` beside `IMG_1.CR2` holds
//! the stars, the label, the title, the description and the keywords
//! of that photo (`xmp.rs`), for every program that works on photos to
//! read. ffss never writes into a photo itself.
//!
//! **Two names are in use.** Lightroom, Bridge and Capture One look
//! for `IMG_1.xmp`, the name without its ending; darktable writes
//! `IMG_1.CR2.xmp`, the whole name, and digiKam does one or the other.
//! Both are read here. A new notes file gets the name the user chose
//! ([`Style`]), or both names.
//!
//! **Two notes files of one photo are kept in sync.** What is changed
//! is written to each of them that is there. When they say different
//! things, because another program changed one, the one changed last
//! counts, and [`Seen::differ`] says so; nothing is written for a mere
//! look. [`sync`] brings them in line.
//!
//! Only the five notes of `xmp.rs` are ever changed in a notes file,
//! and each where it stands: all that another program keeps there
//! stays byte for byte.

use crate::xmp::{self, Field, Notes};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::SystemTime;

/// The name of a new notes file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Style {
    /// `IMG_1.xmp`, as Lightroom reads it.
    #[default]
    Short,
    /// `IMG_1.CR2.xmp`, as darktable writes it.
    Full,
}

/// How new notes files are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Way {
    pub style: Style,
    /// Whether a notes file is made under the other name too.
    pub both: bool,
}

static WAY: RwLock<Way> = RwLock::new(Way {
    style: Style::Short,
    both: false,
});

/// Says how notes files are made from now on, for the whole program.
pub fn set_way(way: Way) {
    if let Ok(mut now) = WAY.write() {
        *now = way;
    }
}

/// How notes files are made.
pub fn way() -> Way {
    WAY.read().map(|way| *way).unwrap_or_default()
}

/// What the names of the files end with that get a notes file when
/// they are given stars: photos, raw files of cameras and films.
/// Another file only has notes where a notes file is beside it.
const KEPT_FOR: &[&str] = &[
    "jpg", "jpeg", "jpe", "heic", "heif", "jxl", "avif", "png", "tif", "tiff", "webp", "psd",
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "gpr", "iiq", "k25", "kdc", "mef",
    "mos", "mrw", "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw",
    "x3f", "mp4", "mov", "avi", "mts", "m2ts", "mkv",
];

/// A notes file is not read when it is longer than this: it is none.
const LONGEST: u64 = 16 << 20;

fn ending(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// Whether the file at `path` is a notes file itself.
pub fn is_notes(path: &Path) -> bool {
    ending(path).as_deref() == Some("xmp")
}

/// Whether a file of this name gets a notes file when it has none.
pub fn kept_for(path: &Path) -> bool {
    ending(path).is_some_and(|ending| KEPT_FOR.contains(&ending.as_str()))
}

/// The name of the notes file of `path` in one style.
fn named(path: &Path, style: Style) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let name = match style {
        Style::Short => crate::folded::stem(name).unwrap_or(name),
        Style::Full => name,
    };
    Some(path.with_file_name(format!("{name}.xmp")))
}

/// The notes files of the file at `path` that are there. A notes file
/// is its own.
pub fn beside(path: &Path) -> Vec<PathBuf> {
    let there = |path: &Path| path.symlink_metadata().is_ok_and(|about| about.is_file());
    if is_notes(path) {
        return there(path).then(|| path.to_owned()).into_iter().collect();
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for style in [Style::Short, Style::Full] {
        let Some(lower) = named(path, style) else {
            continue;
        };
        // Cameras and some programs write the ending in capitals.
        let upper = lower.with_extension("XMP");
        let file = [lower, upper].into_iter().find(|file| there(file));
        if let Some(file) = file
            && !found.contains(&file)
        {
            found.push(file);
        }
    }
    found
}

/// What the notes files of a file say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub notes: Notes,
    /// Whether two notes files say different things. The notes are
    /// then those of the file that was changed last.
    pub differ: bool,
    /// The notes files, the one that counts first.
    pub files: Vec<PathBuf>,
}

struct Loaded {
    file: PathBuf,
    text: String,
    notes: Notes,
    changed: SystemTime,
}

fn load(file: &Path) -> Result<Loaded, String> {
    let name = || file.file_name().unwrap_or_default().to_string_lossy();
    let about = file.metadata().map_err(|e| format!("{}: {e}", name()))?;
    if about.len() > LONGEST {
        return Err(format!("{} is too long for a notes file", name()));
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", name()))?;
    let notes = xmp::read(&text).ok_or_else(|| format!("{} is not a notes file", name()))?;
    Ok(Loaded {
        file: file.to_owned(),
        notes,
        text,
        changed: about.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    })
}

/// The notes files that can be read, the one changed last first.
fn loaded(files: &[PathBuf]) -> Vec<Result<Loaded, String>> {
    let mut all: Vec<Result<Loaded, String>> = files.iter().map(|file| load(file)).collect();
    all.sort_by_key(|loaded| {
        std::cmp::Reverse(match loaded {
            Ok(loaded) => loaded.changed,
            Err(_) => SystemTime::UNIX_EPOCH,
        })
    });
    all
}

/// What the notes files of the file at `path` say. None where it has
/// none that can be read.
pub fn read(path: &Path) -> Option<Seen> {
    let files = beside(path);
    if files.is_empty() {
        return None;
    }
    let all: Vec<Loaded> = loaded(&files).into_iter().flatten().collect();
    let first = all.first()?;
    Some(Seen {
        notes: first.notes.clone(),
        differ: all.iter().any(|other| !other.notes.same(&first.notes)),
        files: all.iter().map(|loaded| loaded.file.clone()).collect(),
    })
}

/// The people the notes files of the file at `path` say are in it: of
/// the file changed last that names any.
pub fn people(path: &Path) -> Vec<String> {
    (loaded(&beside(path)).into_iter().flatten())
        .map(|loaded| xmp::people(&loaded.text))
        .find(|people| !people.is_empty())
        .unwrap_or_default()
}

/// The file at `file` under the name the disk has for it. On a disk
/// that takes `a.XMP` for `a.xmp`, a notes file found under one is
/// written under the name it has, so that it keeps it.
fn as_named(file: &Path) -> PathBuf {
    let real = std::fs::canonicalize(file).ok();
    let real = real.as_deref().and_then(Path::file_name);
    match (real, file.file_name()) {
        (Some(real), Some(asked)) if real.eq_ignore_ascii_case(asked) => file.with_file_name(real),
        _ => file.to_owned(),
    }
}

/// What a change of notes did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wrote {
    /// What the notes said before.
    pub before: Notes,
    /// The notes files that were changed or made.
    pub files: Vec<PathBuf>,
}

/// Writes `fields` into the notes files of the file at `path`, and
/// brings them in line in the same go. A photo that has no notes file
/// gets one. None for another file that has no notes file: its notes
/// are not kept this way.
pub fn write(path: &Path, fields: &[Field]) -> Result<Option<Wrote>, String> {
    write_as(path, fields, way())
}

/// Brings the notes files of the file at `path` in line: each says
/// from then on what the one changed last says. Gives the files that
/// were changed.
pub fn sync(path: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(write(path, &[])?
        .map(|wrote| wrote.files)
        .unwrap_or_default())
}

/// [`write`] with the way to make new notes files said.
pub fn write_as(path: &Path, fields: &[Field], way: Way) -> Result<Option<Wrote>, String> {
    let files = beside(path);
    let mut new: Vec<PathBuf> = Vec::new();
    if (files.is_empty() || way.both) && kept_for(path) && path.is_file() {
        let other = match way.style {
            Style::Short => Style::Full,
            Style::Full => Style::Short,
        };
        let styles = [Some(way.style), way.both.then_some(other)];
        // A name that is there in other letters is the same file on
        // the disks of cameras.
        let has = |all: &[PathBuf], file: &Path| {
            let name = |file: &Path| file.file_name().map(|name| name.to_ascii_lowercase());
            all.iter().any(|other| name(other) == name(file))
        };
        for file in styles
            .into_iter()
            .flatten()
            .filter_map(|style| named(path, style))
        {
            if !has(&files, &file) && !has(&new, &file) {
                new.push(file);
            }
        }
    }
    if files.is_empty() && new.is_empty() {
        return Ok(None);
    }
    let all = loaded(&files).into_iter().collect::<Result<Vec<_>, _>>()?;
    let before = all
        .first()
        .map(|first| first.notes.clone())
        .unwrap_or_default();
    let after = fields.iter().fold(before.clone(), Notes::with);
    let mut wrote = Vec::new();
    let made = new.into_iter().map(|file| Loaded {
        file,
        text: xmp::empty(),
        notes: Notes::default(),
        changed: SystemTime::UNIX_EPOCH,
    });
    // A new file that would say nothing is not made.
    let made = made.filter(|_| !after.same(&Notes::default()));
    for loaded in all.into_iter().chain(made) {
        let is_new = !files.contains(&loaded.file);
        let mut text = loaded.text.clone();
        for field in after.fields() {
            if !loaded.notes.clone().with(&field).same(&loaded.notes) {
                text = xmp::set(&text, &field)?;
            }
        }
        if is_new || text != loaded.text {
            let file = match is_new {
                true => loaded.file.clone(),
                false => as_named(&loaded.file),
            };
            crate::ops::write_whole(&file, text.as_bytes()).map_err(|e| {
                let name = loaded.file.file_name().unwrap_or_default();
                format!("{}: {e}", name.to_string_lossy())
            })?;
            wrote.push(loaded.file);
        }
    }
    Ok(Some(Wrote {
        before,
        files: wrote,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SHORT: Way = Way {
        style: Style::Short,
        both: false,
    };

    fn stars(path: &Path) -> Option<i8> {
        read(path)?.notes.rating
    }

    /// Makes the file changed `seconds` ago.
    fn aged(file: &Path, seconds: u64) {
        let then = SystemTime::now() - std::time::Duration::from_secs(seconds);
        let open = fs::File::options().write(true).open(file).unwrap();
        open.set_modified(then).unwrap();
    }

    #[test]
    fn a_photo_gets_a_notes_file_of_the_chosen_name() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("IMG_1.CR2");
        fs::write(&photo, "raw").unwrap();
        assert_eq!(read(&photo), None);
        let wrote = write_as(&photo, &[Field::Rating(3)], SHORT)
            .unwrap()
            .unwrap();
        assert_eq!(wrote.files, [dir.path().join("IMG_1.xmp")]);
        assert_eq!(wrote.before, Notes::default());
        assert_eq!(stars(&photo), Some(3));
        // The notes file is its own, and the JPEG of the same name
        // shares it.
        assert_eq!(stars(&dir.path().join("IMG_1.xmp")), Some(3));
        fs::write(dir.path().join("IMG_1.JPG"), "jpeg").unwrap();
        assert_eq!(stars(&dir.path().join("IMG_1.JPG")), Some(3));

        let other = dir.path().join("IMG_2.CR2");
        fs::write(&other, "raw").unwrap();
        let full = Way {
            style: Style::Full,
            both: false,
        };
        let wrote = write_as(&other, &[Field::Rating(-1)], full)
            .unwrap()
            .unwrap();
        assert_eq!(wrote.files, [dir.path().join("IMG_2.CR2.xmp")]);
        assert_eq!(stars(&other), Some(-1));
    }

    #[test]
    fn both_names_are_made_when_asked_and_only_for_photos() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("a.nef");
        fs::write(&photo, "raw").unwrap();
        let both = Way {
            style: Style::Short,
            both: true,
        };
        // Nothing to say: nothing is made.
        let wrote = write_as(&photo, &[Field::Rating(0)], both)
            .unwrap()
            .unwrap();
        assert!(wrote.files.is_empty());
        assert!(beside(&photo).is_empty());
        let wrote = write_as(&photo, &[Field::Rating(2)], both)
            .unwrap()
            .unwrap();
        assert_eq!(wrote.files.len(), 2);
        assert_eq!(
            beside(&photo),
            [dir.path().join("a.xmp"), dir.path().join("a.nef.xmp")]
        );
        assert!(!read(&photo).unwrap().differ);

        let text = dir.path().join("notes.txt");
        fs::write(&text, "text").unwrap();
        assert_eq!(write_as(&text, &[Field::Rating(2)], both), Ok(None));
        let gone = dir.path().join("gone.jpg");
        assert_eq!(write_as(&gone, &[Field::Rating(2)], both), Ok(None));
        // A text with a notes file beside it has notes.
        fs::write(dir.path().join("notes.xmp"), xmp::empty()).unwrap();
        assert!(
            write_as(&text, &[Field::Rating(2)], SHORT)
                .unwrap()
                .is_some()
        );
        assert_eq!(stars(&text), Some(2));
    }

    #[test]
    fn two_notes_files_are_kept_in_sync() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("IMG_1.CR2");
        fs::write(&photo, "raw").unwrap();
        let short = dir.path().join("IMG_1.xmp");
        let full = dir.path().join("IMG_1.CR2.XMP");
        let kept = "<!-- much that another program keeps -->";
        let with = |stars: i8| {
            let text = xmp::set(&xmp::empty(), &Field::Rating(stars)).unwrap();
            text.replace("</rdf:RDF>", &format!("{kept}</rdf:RDF>"))
        };
        fs::write(&short, with(1)).unwrap();
        fs::write(&full, with(4)).unwrap();
        aged(&short, 100);
        // The one changed last counts, and a look writes nothing.
        let seen = read(&photo).unwrap();
        assert!(seen.differ);
        assert_eq!(seen.notes.rating, Some(4));
        // Where the disk takes `.XMP` for `.xmp`, it is found as that.
        let names = |files: &[PathBuf]| -> Vec<String> {
            (files.iter().filter_map(|file| file.file_name()))
                .map(|name| name.to_string_lossy().to_lowercase())
                .collect()
        };
        assert_eq!(names(&seen.files), ["img_1.cr2.xmp", "img_1.xmp"]);
        assert_eq!(fs::read_to_string(&short).unwrap(), with(1));

        assert_eq!(sync(&photo).unwrap(), std::slice::from_ref(&short));
        let seen = read(&photo).unwrap();
        assert!(!seen.differ);
        assert_eq!(seen.notes.rating, Some(4));
        assert!(fs::read_to_string(&short).unwrap().contains(kept));
        assert!(sync(&photo).unwrap().is_empty());

        // A change goes to both.
        let fields = [Field::Rating(5), Field::Title("Dawn".to_owned())];
        let wrote = write_as(&photo, &fields, SHORT).unwrap().unwrap();
        assert_eq!(wrote.before.rating, Some(4));
        assert_eq!(wrote.files.len(), 2);
        // Each keeps the name it had, capitals and all.
        let mut listed: Vec<String> = (fs::read_dir(dir.path()).unwrap())
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        listed.sort();
        assert_eq!(listed, ["IMG_1.CR2", "IMG_1.CR2.XMP", "IMG_1.xmp"]);
        for file in [&short, &full] {
            let notes = xmp::read(&fs::read_to_string(file).unwrap()).unwrap();
            assert_eq!(notes.rating, Some(5));
            assert_eq!(notes.title.as_deref(), Some("Dawn"));
            assert!(fs::read_to_string(file).unwrap().contains(kept));
        }
    }

    #[test]
    fn a_file_that_is_no_notes_file_is_not_written_into() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("b.jpg");
        fs::write(&photo, "jpeg").unwrap();
        let notes = dir.path().join("b.xmp");
        fs::write(&notes, "not xml at all").unwrap();
        assert_eq!(read(&photo), None);
        assert!(write_as(&photo, &[Field::Rating(2)], SHORT).is_err());
        assert_eq!(fs::read_to_string(&notes).unwrap(), "not xml at all");
        // A folder has no notes file, whatever lies beside it.
        assert!(beside(&dir.path().join("b.xmp").join("x")).is_empty());
    }

    #[test]
    fn the_way_is_said_for_the_whole_program() {
        assert_eq!(way(), Way::default());
        assert!(is_notes(Path::new("a.XMP")) && !is_notes(Path::new("a.jpg")));
        assert!(kept_for(Path::new("a.Cr3")) && !kept_for(Path::new("a.txt")));
    }
}
