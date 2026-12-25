//! What a photo and a piece of music say of themselves: when and with
//! which camera, lens and exposure a photo was taken (its Exif), and
//! the title, the artist and the album of a piece of music (its tags),
//! with how long it plays. Read for the Metadata pane, and only read:
//! nothing here writes into a file.
//!
//! Which of the two a file is asked for goes by the ending of its
//! name, so a file that is neither is not opened at all. Reading is a
//! question to the disk: the app asks beside the window.
//!
//! This is the only module that names the libraries `exif` (the crate
//! `kamadak-exif`) and `lofty`. Both are Rust and read the start of a
//! file, not the picture or the sound in it.

use std::path::Path;

/// What kind of file said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Music,
}

/// What a file says of itself, a line for each thing it says: what it
/// is, and the text of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub kind: Kind,
    pub lines: Vec<(&'static str, String)>,
}

/// What the names of the files end with that may hold Exif: pictures,
/// and the raw files of cameras that are built as TIFF files.
const PHOTOS: &[&str] = &[
    "jpg", "jpeg", "jpe", "tif", "tiff", "heic", "heif", "avif", "png", "webp", "3fr", "arw",
    "cr2", "dcr", "dng", "erf", "iiq", "k25", "kdc", "mef", "mos", "nef", "nrw", "orf", "pef",
    "rw2", "rwl", "sr2", "srf", "srw",
];

/// What the names of the files end with that may hold tags of music.
const MUSIC: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "wav", "aif", "aiff", "ape", "wv",
    "mpc", "spx",
];

/// What kind of facts a file of this name may hold.
pub fn kind_of(path: &Path) -> Option<Kind> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    if PHOTOS.contains(&ending.as_str()) {
        return Some(Kind::Photo);
    }
    MUSIC.contains(&ending.as_str()).then_some(Kind::Music)
}

/// What the file at `path` says of itself. None for a file that is
/// neither a photo nor music, that is on a server, or that says
/// nothing.
pub fn of(path: &Path) -> Option<Facts> {
    if crate::remote::is_inside(path) {
        return None;
    }
    let kind = kind_of(path)?;
    let lines = crate::guard::caught(|| match kind {
        Kind::Photo => photo(path),
        Kind::Music => music(path),
    })??;
    (!lines.is_empty()).then_some(Facts { kind, lines })
}

fn photo(path: &Path) -> Option<Vec<(&'static str, String)>> {
    use exif::{In, Tag, Value};
    let file = std::fs::File::open(path).ok()?;
    let mut reader = exif::Reader::new();
    // A camera's own notes that cannot be read do not take the rest
    // away.
    reader.continue_on_error(true);
    let exif = reader
        .read_from_container(&mut std::io::BufReader::new(file))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()?;
    // The big picture first, and for a raw file whatever part says it.
    let field = |tag: Tag| {
        (exif.get_field(tag, In::PRIMARY)).or_else(|| exif.fields().find(|field| field.tag == tag))
    };
    let text = |tag: Tag| match &field(tag)?.value {
        Value::Ascii(texts) => {
            let text = String::from_utf8_lossy(texts.first()?);
            Some(text.trim_matches(['\0', ' ']).to_owned()).filter(|text| !text.is_empty())
        }
        _ => None,
    };
    let shown = |tag: Tag| Some(field(tag)?.display_value().with_unit(&exif).to_string());
    let number = |tag: Tag| field(tag)?.value.get_uint(0);
    let mut lines: Vec<(&'static str, String)> = Vec::new();
    let mut add = |what: &'static str, said: Option<String>| {
        if let Some(said) = said.filter(|said| !said.is_empty()) {
            lines.push((what, said));
        }
    };
    add(
        "Taken",
        shown(Tag::DateTimeOriginal).or_else(|| shown(Tag::DateTime)),
    );
    let camera = match (text(Tag::Make), text(Tag::Model)) {
        // Most cameras say who made them in their name again.
        (Some(make), Some(model)) => {
            let first = make.split_whitespace().next().unwrap_or_default();
            match model.to_lowercase().starts_with(&first.to_lowercase()) {
                true => Some(model),
                false => Some(format!("{make} {model}")),
            }
        }
        (make, model) => model.or(make),
    };
    add("Camera", camera);
    add("Lens", text(Tag::LensModel));
    let film = number(Tag::FocalLengthIn35mmFilm).filter(|mm| *mm > 0);
    add(
        "Focal length",
        shown(Tag::FocalLength).map(|length| match film {
            Some(film) => format!("{length} ({film} mm on 35 mm film)"),
            None => length,
        }),
    );
    add("Aperture", shown(Tag::FNumber));
    add("Exposure", shown(Tag::ExposureTime));
    add("ISO", shown(Tag::PhotographicSensitivity));
    let bias = shown(Tag::ExposureBiasValue);
    add("Exposure bias", bias.filter(|bias| !bias.starts_with("0 ")));
    add("Flash", shown(Tag::Flash));
    let pixels = |across: Tag, down: Tag| Some(format!("{} × {}", number(across)?, number(down)?));
    add(
        "Pixels",
        pixels(Tag::PixelXDimension, Tag::PixelYDimension)
            .or_else(|| pixels(Tag::ImageWidth, Tag::ImageLength)),
    );
    // Degrees, minutes and seconds as one number, which a map takes.
    let degrees = |tag: Tag, side: Tag, minus: &str| {
        let Value::Rational(parts) = &field(tag)?.value else {
            return None;
        };
        let part = |at: usize| parts.get(at).map(|part| part.to_f64());
        let degrees = part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
        let sign = match text(side).as_deref() == Some(minus) {
            true => -1.0,
            false => 1.0,
        };
        degrees.is_finite().then_some(sign * degrees)
    };
    let place = degrees(Tag::GPSLatitude, Tag::GPSLatitudeRef, "S").zip(degrees(
        Tag::GPSLongitude,
        Tag::GPSLongitudeRef,
        "W",
    ));
    add(
        "Place",
        place.map(|(lat, lon)| format!("{lat:.5}, {lon:.5}")),
    );
    add("By", text(Tag::Artist));
    add("Copyright", text(Tag::Copyright));
    add("Software", text(Tag::Software));
    Some(lines)
}

/// When and where a photo was taken, as its Exif says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Taken {
    /// Seconds since 1970 in the time of the camera's clock, which Exif
    /// gives without a zone.
    pub at: Option<i64>,
    /// Degrees north and east.
    pub place: Option<(f64, f64)>,
}

/// When and where the photo at `path` was taken. None where the file
/// says neither.
pub fn taken(path: &Path) -> Option<Taken> {
    if crate::remote::is_inside(path) || kind_of(path) != Some(Kind::Photo) {
        return None;
    }
    crate::guard::caught(|| taken_of(path))?
}

fn taken_of(path: &Path) -> Option<Taken> {
    use exif::{In, Tag, Value};
    let file = std::fs::File::open(path).ok()?;
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let exif = reader
        .read_from_container(&mut std::io::BufReader::new(file))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()?;
    let field = |tag: Tag| {
        (exif.get_field(tag, In::PRIMARY)).or_else(|| exif.fields().find(|field| field.tag == tag))
    };
    let text = |tag: Tag| match &field(tag)?.value {
        Value::Ascii(texts) => Some(String::from_utf8_lossy(texts.first()?).into_owned()),
        _ => None,
    };
    let when = (text(Tag::DateTimeOriginal).or_else(|| text(Tag::DateTime)))
        .and_then(|text| {
            chrono::NaiveDateTime::parse_from_str(
                text.trim_matches(['\0', ' ']),
                "%Y:%m:%d %H:%M:%S",
            )
            .ok()
        })
        .map(|at| at.and_utc().timestamp());
    let degrees = |tag: Tag, side: Tag, minus: &str| {
        let Value::Rational(parts) = &field(tag)?.value else {
            return None;
        };
        let part = |at: usize| parts.get(at).map(|part| part.to_f64());
        let degrees = part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
        let sign = match text(side).as_deref().map(|s| s.trim_matches(['\0', ' '])) == Some(minus) {
            true => -1.0,
            false => 1.0,
        };
        degrees.is_finite().then_some(sign * degrees)
    };
    let place = degrees(Tag::GPSLatitude, Tag::GPSLatitudeRef, "S").zip(degrees(
        Tag::GPSLongitude,
        Tag::GPSLongitudeRef,
        "W",
    ));
    (when.is_some() || place.is_some()).then_some(Taken { at: when, place })
}

fn music(path: &Path) -> Option<Vec<(&'static str, String)>> {
    use lofty::config::ParseOptions;
    use lofty::prelude::*;
    use lofty::probe::Probe;
    // The picture of the cover is not shown here, and may be long.
    let options = ParseOptions::new().read_cover_art(false);
    let file = Probe::open(path).ok()?.options(options).read().ok()?;
    let mut lines: Vec<(&'static str, String)> = Vec::new();
    let mut add = |what: &'static str, said: Option<String>| {
        if let Some(said) = said.map(|said| said.trim().to_owned())
            && !said.is_empty()
        {
            lines.push((what, said));
        }
    };
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        let of = |n: Option<u32>, total: Option<u32>| match (n, total) {
            (Some(n), Some(total)) => Some(format!("{n} of {total}")),
            (Some(n), None) => Some(n.to_string()),
            _ => None,
        };
        let more = |key: ItemKey| tag.get_string(key).map(str::to_owned);
        add("Title", tag.title().map(|text| text.into_owned()));
        add("Artist", tag.artist().map(|text| text.into_owned()));
        add("Album", tag.album().map(|text| text.into_owned()));
        add("Album artist", more(ItemKey::AlbumArtist));
        add("Track", of(tag.track(), tag.track_total()));
        add("Disc", of(tag.disk(), tag.disk_total()));
        add("Date", tag.date().map(|date| date.to_string()));
        add("Genre", tag.genre().map(|text| text.into_owned()));
        add("Composer", more(ItemKey::Composer));
        add("Comment", tag.comment().map(|text| text.into_owned()));
    }
    let about = file.properties();
    let seconds = about.duration().as_secs();
    if seconds > 0 {
        add("Length", Some(length(seconds)));
    }
    let bitrate = about.audio_bitrate().or(about.overall_bitrate());
    add(
        "Bitrate",
        bitrate.filter(|b| *b > 0).map(|b| format!("{b} kbit/s")),
    );
    add(
        "Sample rate",
        (about.sample_rate()).map(|hz| format!("{} kHz", f64::from(hz) / 1000.0)),
    );
    add(
        "Channels",
        about.channels().map(|channels| match channels {
            1 => "1, mono".to_owned(),
            2 => "2, stereo".to_owned(),
            n => n.to_string(),
        }),
    );
    add(
        "Bits",
        about.bit_depth().map(|bits| format!("{bits} in a sample")),
    );
    Some(lines)
}

/// How long a piece plays: `3:07`, `1:02:45`.
fn length(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said<'a>(facts: &'a Facts, what: &str) -> Option<&'a str> {
        let line = facts.lines.iter().find(|(name, _)| *name == what)?;
        Some(line.1.as_str())
    }

    /// A TIFF file that holds no picture, only what a camera says.
    fn photo_file(dir: &Path, name: &str) -> std::path::PathBuf {
        use exif::experimental::Writer;
        use exif::{Field, In, Rational, Tag, Value};
        let ascii = |text: &str| Value::Ascii(vec![text.as_bytes().to_vec()]);
        let ratio = |num, denom| Rational { num, denom };
        let fields = [
            (Tag::Make, ascii("Canon")),
            (Tag::Model, ascii("Canon EOS 6D")),
            (Tag::DateTimeOriginal, ascii("2026:12:04 10:11:12")),
            (Tag::LensModel, ascii("EF50mm f/1.8 STM")),
            (Tag::FocalLength, Value::Rational(vec![ratio(50, 1)])),
            (Tag::FocalLengthIn35mmFilm, Value::Short(vec![80])),
            (Tag::FNumber, Value::Rational(vec![ratio(28, 10)])),
            (Tag::ExposureTime, Value::Rational(vec![ratio(1, 250)])),
            (Tag::PhotographicSensitivity, Value::Short(vec![400])),
            (Tag::PixelXDimension, Value::Long(vec![5472])),
            (Tag::PixelYDimension, Value::Long(vec![3648])),
            (
                Tag::GPSLatitude,
                Value::Rational(vec![ratio(52, 1), ratio(30, 1), ratio(0, 1)]),
            ),
            (Tag::GPSLatitudeRef, ascii("N")),
            (
                Tag::GPSLongitude,
                Value::Rational(vec![ratio(13, 1), ratio(15, 1), ratio(36, 1)]),
            ),
            (Tag::GPSLongitudeRef, ascii("W")),
            (Tag::Artist, ascii("  ")),
        ];
        let fields: Vec<Field> = (fields.into_iter())
            .map(|(tag, value)| Field {
                tag,
                ifd_num: In::PRIMARY,
                value,
            })
            .collect();
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        writer.write(&mut bytes, false).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes.into_inner()).unwrap();
        path
    }

    #[test]
    fn a_photo_says_how_it_was_taken() {
        let dir = tempfile::tempdir().unwrap();
        let facts = of(&photo_file(dir.path(), "IMG_1.CR2")).unwrap();
        assert_eq!(facts.kind, Kind::Photo);
        assert_eq!(said(&facts, "Taken"), Some("2026-12-04 10:11:12"));
        // Who made the camera is in its name already.
        assert_eq!(said(&facts, "Camera"), Some("Canon EOS 6D"));
        assert_eq!(said(&facts, "Lens"), Some("EF50mm f/1.8 STM"));
        assert_eq!(
            said(&facts, "Focal length"),
            Some("50 mm (80 mm on 35 mm film)")
        );
        assert_eq!(said(&facts, "Aperture"), Some("f/2.8"));
        assert_eq!(said(&facts, "Exposure"), Some("1/250 s"));
        assert_eq!(said(&facts, "ISO"), Some("400"));
        assert_eq!(said(&facts, "Pixels"), Some("5472 × 3648"));
        assert_eq!(said(&facts, "Place"), Some("52.50000, -13.26000"));
        // A text of blanks is nothing said.
        assert_eq!(said(&facts, "By"), None);
        assert_eq!(said(&facts, "Flash"), None);
    }

    /// A second of silence as a WAV file.
    fn wav(path: &Path) {
        let (rate, samples) = (8000u32, 8000u32);
        let mut bytes = Vec::new();
        bytes.extend(b"RIFF");
        bytes.extend((36 + samples * 2).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 2).to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend((samples * 2).to_le_bytes());
        bytes.resize(bytes.len() + (samples * 2) as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn music_says_what_it_is_and_how_long_it_plays() {
        use lofty::config::WriteOptions;
        use lofty::prelude::*;
        use lofty::tag::{Tag, TagType};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        wav(&path);
        let facts = of(&path).unwrap();
        assert_eq!(facts.kind, Kind::Music);
        assert_eq!(said(&facts, "Title"), None);
        assert_eq!(said(&facts, "Length"), Some("0:01"));
        assert_eq!(said(&facts, "Sample rate"), Some("8 kHz"));
        assert_eq!(said(&facts, "Channels"), Some("1, mono"));

        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title("Dawn".to_owned());
        tag.set_artist("The Larks".to_owned());
        tag.set_album("Mornings".to_owned());
        tag.set_track(3);
        tag.set_track_total(12);
        tag.save_to_path(&path, WriteOptions::default()).unwrap();
        let facts = of(&path).unwrap();
        assert_eq!(said(&facts, "Title"), Some("Dawn"));
        assert_eq!(said(&facts, "Artist"), Some("The Larks"));
        assert_eq!(said(&facts, "Album"), Some("Mornings"));
        assert_eq!(said(&facts, "Track"), Some("3 of 12"));
        assert_eq!(said(&facts, "Length"), Some("0:01"));
    }

    #[test]
    fn a_file_that_is_neither_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("a.txt");
        std::fs::write(&text, "text").unwrap();
        assert_eq!(of(&text), None);
        // A name that promises more than the file holds.
        let photo = dir.path().join("a.jpg");
        std::fs::write(&photo, "no picture").unwrap();
        assert_eq!(of(&photo), None);
        let song = dir.path().join("a.mp3");
        std::fs::write(&song, "no music").unwrap();
        assert_eq!(of(&song), None);
        assert_eq!(of(&dir.path().join("gone.flac")), None);
        assert_eq!(kind_of(Path::new("a.NEF")), Some(Kind::Photo));
        assert_eq!(kind_of(Path::new("a.Opus")), Some(Kind::Music));
        assert_eq!(kind_of(Path::new("a")), None);
        assert_eq!(length(3765), "1:02:45");
        assert_eq!(length(187), "3:07");
    }
}
