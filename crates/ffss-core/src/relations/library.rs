//! Libraries of photos kept in a database: digiKam's and Apple Photos'.
//! Each is a database of SQLite, read with `sqlite.rs`, so that nothing
//! is written to it and the program that owns it can stay open.
//!
//! **digiKam** keeps `digikam4.db` in a folder the user chose. Its
//! tables say where each photo is (`AlbumRoots`, `Albums`, `Images`),
//! when it was taken (`ImageInformation`), where (`ImagePositions`)
//! and its tags (`Tags`, `ImageTags`). A tag is named by the last part
//! of its path (`Places/Hel` is `Hel`), digiKam's own tags (under
//! `_Digikam_Internal_Tags_`) are left out, and the album a photo is
//! in is one of its tags too. A photo in digiKam's trash is left out.
//! Its title and its caption (`ImageComments`) are kept as what is
//! written about it, for a search.
//!
//! **Apple Photos** keeps `database/Photos.sqlite` in its
//! `.photoslibrary` folder (Photos 5 and later). Its tables are those
//! of Core Data, whose names change a little from one version to the
//! next: so the tables that tie photos to keywords and to albums are
//! found by the names of their columns. A photo (`ZASSET`, or
//! `ZGENERICASSET` before) has its keywords (`ZKEYWORD`), the albums the
//! user made (`ZGENERICALBUM`) and the people in it (`ZPERSON` through
//! `ZDETECTEDFACE`) as its tags, and lies under `originals/`. Its
//! title and its caption (`ZTITLE`, and `ZLONGDESCRIPTION` of
//! `ZASSETDESCRIPTION`) are kept as what is written about it. One that
//! is only in iCloud is still read, and is opened from there once
//! Photos brought it back.
//!
//! A photo of a library is the same node as the photo of a folder that
//! holds it: its key is its path. So a folder and its library can both
//! be sources, and the photo gets the tags of both.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::cache::{Facet, Piece, Said};
use super::{NodeKind, SourceKind, local};
use crate::sqlite::{Db, Table, Value};

/// The database of a library of `kind` at `path`: the file itself, or
/// the one in the folder.
pub fn database(kind: SourceKind, path: &Path) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = match kind {
        SourceKind::DigiKam => vec![path.to_owned(), path.join("digikam4.db")],
        SourceKind::ApplePhotos => vec![
            path.to_owned(),
            path.join("database/Photos.sqlite"),
            path.join("Photos.sqlite"),
        ],
        _ => Vec::new(),
    };
    candidates.into_iter().find(|p| p.is_file())
}

/// The database at `path`, read again a few times while it is being
/// written: a copy taken then does not add up.
pub(super) fn open(path: &Path) -> Result<Db, String> {
    let journal = PathBuf::from(format!("{}-journal", path.display()));
    let mut last = String::new();
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(300 * attempt));
        }
        // A journal that is not empty is a change under way.
        if std::fs::metadata(&journal).is_ok_and(|m| m.len() > 0) && attempt < 3 {
            last = "it is being written".into();
            continue;
        }
        match Db::open(path) {
            Ok(Ok(db)) => return Ok(db),
            Ok(Err(bad)) => last = bad.0,
            Err(e) => return Err(format!("{} could not be read: {e}", path.display())),
        }
    }
    Err(format!(
        "{} could not be read ({last}). Read the sources again when the program that owns it is idle",
        path.display()
    ))
}

/// The rows of `table` as maps from a column to its value, in lower case.
pub(super) struct Rows<'a> {
    table: &'a Table,
    pub(super) rows: Vec<Vec<Value>>,
}

impl<'a> Rows<'a> {
    pub(super) fn of(db: &'a Db, name: &str) -> Option<Rows<'a>> {
        let table = db.table(name)?;
        let rows = db.rows(table).ok()?;
        Some(Rows { table, rows })
    }

    pub(super) fn column(&self, name: &str) -> Option<usize> {
        self.table.column(name)
    }
}

pub(super) fn at(row: &[Value], column: Option<usize>) -> &Value {
    static NULL: Value = Value::Null;
    column.and_then(|c| row.get(c)).unwrap_or(&NULL)
}

/// What the digiKam database at `path` says: a piece for each photo.
pub fn digikam(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    match read_digikam(&db) {
        Some(said) => said,
        None => Said::problem(format!(
            "{} is not a database of digiKam that ffss knows",
            path.display()
        )),
    }
}

fn read_digikam(db: &Db) -> Option<Said> {
    let roots = Rows::of(db, "AlbumRoots")?;
    let albums = Rows::of(db, "Albums")?;
    let images = Rows::of(db, "Images")?;
    let mut root_of: HashMap<i64, PathBuf> = HashMap::new();
    let (id, identifier, specific) = (
        roots.column("id"),
        roots.column("identifier"),
        roots.column("specificPath"),
    );
    for row in &roots.rows {
        let Some(n) = at(row, id).int() else { continue };
        let identifier = at(row, identifier).text().unwrap_or("");
        let specific = at(row, specific).text().unwrap_or("");
        if let Some(path) = root_path(identifier, specific) {
            root_of.insert(n, path);
        }
    }
    let mut album_of: HashMap<i64, (PathBuf, String)> = HashMap::new();
    let (id, root, relative) = (
        albums.column("id"),
        albums.column("albumRoot"),
        albums.column("relativePath"),
    );
    for row in &albums.rows {
        let (Some(n), Some(r)) = (at(row, id).int(), at(row, root).int()) else {
            continue;
        };
        let Some(base) = root_of.get(&r) else {
            continue;
        };
        let relative = at(row, relative).text().unwrap_or("/");
        let dir = base.join(relative.trim_start_matches('/'));
        let name = relative.trim_matches('/').rsplit('/').next().unwrap_or("");
        album_of.insert(n, (dir, name.to_owned()));
    }
    // The tags, by their last name, without digiKam's own.
    let mut tag_name: HashMap<i64, String> = HashMap::new();
    // The tags a tag lies under, as `People/`.
    let mut tag_under: HashMap<i64, String> = HashMap::new();
    if let Some(tags) = Rows::of(db, "Tags") {
        let (id, pid, name) = (tags.column("id"), tags.column("pid"), tags.column("name"));
        let mut parent: HashMap<i64, i64> = HashMap::new();
        let mut names: HashMap<i64, String> = HashMap::new();
        for row in &tags.rows {
            let Some(n) = at(row, id).int() else { continue };
            parent.insert(n, at(row, pid).int().unwrap_or(0));
            names.insert(n, at(row, name).text().unwrap_or("").to_owned());
        }
        for (n, name) in &names {
            let mut up = *n;
            let mut internal = false;
            let mut above: Vec<&str> = Vec::new();
            for _ in 0..64 {
                if names.get(&up).is_some_and(|t| t.starts_with("_Digikam_")) {
                    internal = true;
                    break;
                }
                match parent.get(&up) {
                    Some(p) if *p != 0 && *p != up => {
                        up = *p;
                        above.extend(names.get(&up).map(String::as_str));
                    }
                    _ => break,
                }
            }
            if !internal && !name.is_empty() {
                tag_name.insert(*n, name.clone());
                if !above.is_empty() {
                    above.reverse();
                    tag_under.insert(*n, format!("{}/", above.join("/")));
                }
            }
        }
    }
    let mut tags_of: HashMap<i64, Vec<String>> = HashMap::new();
    let mut under_of: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    if let Some(links) = Rows::of(db, "ImageTags") {
        let (image, tag) = (links.column("imageid"), links.column("tagid"));
        for row in &links.rows {
            let t = at(row, tag).int();
            if let (Some(i), Some(name)) = (at(row, image).int(), t.and_then(|t| tag_name.get(&t)))
            {
                tags_of.entry(i).or_default().push(name.clone());
                if let Some(under) = t.and_then(|t| tag_under.get(&t)) {
                    (under_of.entry(i).or_default()).push((name.clone(), under.clone()));
                }
            }
        }
    }
    let mut taken: HashMap<i64, i64> = HashMap::new();
    if let Some(info) = Rows::of(db, "ImageInformation") {
        let (image, date) = (info.column("imageid"), info.column("creationDate"));
        for row in &info.rows {
            if let (Some(i), Some(when)) = (
                at(row, image).int(),
                at(row, date).text().and_then(iso_date),
            ) {
                taken.insert(i, when);
            }
        }
    }
    let mut place: HashMap<i64, (f64, f64)> = HashMap::new();
    if let Some(positions) = Rows::of(db, "ImagePositions") {
        let (image, lat, lon) = (
            positions.column("imageid"),
            positions.column("latitudeNumber"),
            positions.column("longitudeNumber"),
        );
        for row in &positions.rows {
            if let (Some(i), Some(la), Some(lo)) = (
                at(row, image).int(),
                at(row, lat).real(),
                at(row, lon).real(),
            ) {
                place.insert(i, (la, lo));
            }
        }
    }
    // What is written about each photo: its title, then its caption.
    let mut written: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
    if let Some(comments) = Rows::of(db, "ImageComments") {
        let (image, kind, text) = (
            comments.column("imageid"),
            comments.column("type"),
            comments.column("comment"),
        );
        for row in &comments.rows {
            // 1 is a caption, 2 a headline, 3 a title.
            if let (Some(i), Some(kind), Some(text)) = (
                at(row, image).int(),
                at(row, kind).int(),
                at(row, text).text().map(str::trim),
            ) && !text.is_empty()
            {
                written.entry(i).or_default().push((-kind, text.to_owned()));
            }
        }
    }
    let mut said = Said::default();
    let (id, album, name, status) = (
        images.column("id"),
        images.column("album"),
        images.column("name"),
        images.column("status"),
    );
    for row in &images.rows {
        let (Some(n), Some(a)) = (at(row, id).int(), at(row, album).int()) else {
            continue;
        };
        // 1 is shown, 2 hidden, 3 in digiKam's trash, 4 gone.
        if matches!(at(row, status).int(), Some(3 | 4)) {
            continue;
        }
        let Some((dir, album_name)) = album_of.get(&a) else {
            continue;
        };
        let Some(file) = at(row, name).text() else {
            continue;
        };
        let path = dir.join(file);
        let mut piece = Piece::new(
            NodeKind::Photo,
            path.to_string_lossy().into_owned(),
            file.to_owned(),
        );
        piece.at = taken.get(&n).copied();
        piece.detail = match place.get(&n) {
            Some((la, lo)) => format!("{la:.4}, {lo:.4}"),
            None => dir.display().to_string(),
        };
        let mut tags = tags_of.remove(&n).unwrap_or_default();
        if !album_name.is_empty() {
            tags.push(album_name.clone());
        }
        piece.tags = crate::tags::cleaned(tags.iter().map(String::as_str));
        for (name, under) in under_of.remove(&n).unwrap_or_default() {
            piece.list(&name, Facet::Tag, &under);
        }
        piece.list(album_name, Facet::Album, "");
        if let Some(mut lines) = written.remove(&n) {
            lines.sort();
            lines.dedup();
            let lines: Vec<String> = lines.into_iter().map(|(_, text)| text).collect();
            piece.text = super::search::kept(&lines.join("\n"));
        }
        piece.path = Some(path);
        said.pieces.push(piece);
    }
    Some(said)
}

/// The folder an album root of digiKam stands for: the `path=` of its
/// identifier (`volumeid:?path=%2Fhome%2Fanna%2FPictures`), else its
/// path on a disk where it is there.
fn root_path(identifier: &str, specific: &str) -> Option<PathBuf> {
    if let Some(at) = identifier.find("path=") {
        let value = identifier[at + 5..].split('&').next().unwrap_or("");
        let decoded = percent_decoded(value);
        if !decoded.is_empty() {
            return Some(PathBuf::from(decoded));
        }
    }
    let specific = specific.trim_end_matches('/');
    if specific.is_empty() {
        return None;
    }
    // The disk is named by its UUID: the path is from where it is
    // mounted, which is one of the places the disks are.
    let mut tried = vec![PathBuf::from(specific)];
    for mount in mounts() {
        tried.push(mount.join(specific.trim_start_matches('/')));
    }
    tried.into_iter().find(|p| p.is_dir())
}

/// Where disks are mounted, as far as this system says.
fn mounts() -> Vec<PathBuf> {
    let mut found = vec![PathBuf::from("/")];
    if let Ok(text) = std::fs::read_to_string("/proc/self/mounts") {
        for line in text.lines() {
            if let Some(at) = line.split_whitespace().nth(1) {
                found.push(PathBuf::from(at.replace("\\040", " ")));
            }
        }
    }
    for dir in ["/Volumes", "/media", "/run/media", "/mnt"] {
        if let Ok(entries) = std::fs::read_dir(dir) {
            found.extend(entries.flatten().map(|e| e.path()));
        }
    }
    found
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Seconds since 1970 from `2026-06-14T10:30:00.000`, as it was there.
pub(super) fn iso_date(text: &str) -> Option<i64> {
    let text = text.get(..19)?.replace(' ', "T");
    let time = chrono::NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M:%S").ok()?;
    Some(time.and_utc().timestamp())
}

/// Seconds from 1970 to 2001, where Core Data counts from.
pub(super) const FROM_2001: f64 = 978_307_200.0;

/// What the Apple Photos database at `path` says: a piece for each photo.
pub fn apple(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    // `database/Photos.sqlite` lies two folders down in the library.
    let library = (path.parent())
        .filter(|p| p.file_name().is_some_and(|n| n == "database"))
        .and_then(Path::parent)
        .unwrap_or_else(|| path.parent().unwrap_or(path))
        .to_owned();
    match read_apple(&db, &library) {
        Some(said) => said,
        None => Said::problem(format!(
            "{} is not a database of Apple Photos that ffss knows (Photos 5 or later)",
            path.display()
        )),
    }
}

/// The table whose name matches and that has columns ending in each
/// of `ends`, with the places of those columns.
fn joining<'a>(
    db: &'a Db,
    matches: impl Fn(&str) -> bool,
    ends: &[&str],
) -> Option<(&'a Table, Vec<usize>)> {
    for table in db.tables() {
        if !matches(&table.name.to_ascii_uppercase()) {
            continue;
        }
        let places: Vec<usize> = (ends.iter())
            .filter_map(|end| {
                (table.columns.iter()).position(|c| c.to_ascii_uppercase().ends_with(end))
            })
            .collect();
        if places.len() == ends.len() {
            return Some((table, places));
        }
    }
    None
}

fn read_apple(db: &Db, library: &Path) -> Option<Said> {
    let assets = Rows::of(db, "ZASSET").or_else(|| Rows::of(db, "ZGENERICASSET"))?;
    let (pk, dir, file, date, lat, lon, trashed, uuid) = (
        assets.column("Z_PK"),
        assets.column("ZDIRECTORY"),
        assets.column("ZFILENAME"),
        assets.column("ZDATECREATED"),
        assets.column("ZLATITUDE"),
        assets.column("ZLONGITUDE"),
        assets.column("ZTRASHEDSTATE"),
        assets.column("ZUUID"),
    );
    // What each photo is called, and how far its clock was from UTC.
    let mut original: HashMap<i64, String> = HashMap::new();
    let mut offset: HashMap<i64, i64> = HashMap::new();
    let mut attributes_of: HashMap<i64, i64> = HashMap::new();
    // What is written about each photo: its title, then its caption.
    let mut written: HashMap<i64, Vec<String>> = HashMap::new();
    if let Some(more) = Rows::of(db, "ZADDITIONALASSETATTRIBUTES") {
        let (apk, asset, name, zone, title) = (
            more.column("Z_PK"),
            more.column("ZASSET"),
            more.column("ZORIGINALFILENAME"),
            more.column("ZTIMEZONEOFFSET"),
            more.column("ZTITLE"),
        );
        for row in &more.rows {
            let Some(a) = at(row, asset).int() else {
                continue;
            };
            if let Some(p) = at(row, apk).int() {
                attributes_of.insert(p, a);
            }
            if let Some(name) = at(row, name).text() {
                original.insert(a, name.to_owned());
            }
            if let Some(z) = at(row, zone).int() {
                offset.insert(a, z);
            }
            if let Some(title) = at(row, title).text().map(str::trim)
                && !title.is_empty()
            {
                written.entry(a).or_default().push(title.to_owned());
            }
        }
    }
    if let Some(captions) = Rows::of(db, "ZASSETDESCRIPTION") {
        let (attributes, text) = (
            captions.column("ZASSETATTRIBUTES"),
            captions.column("ZLONGDESCRIPTION"),
        );
        for row in &captions.rows {
            if let (Some(a), Some(text)) = (
                at(row, attributes)
                    .int()
                    .and_then(|p| attributes_of.get(&p)),
                at(row, text).text().map(str::trim),
            ) && !text.is_empty()
            {
                written.entry(*a).or_default().push(text.to_owned());
            }
        }
    }
    let mut tags_of: HashMap<i64, Vec<String>> = HashMap::new();
    let mut keywords_of: HashMap<i64, Vec<String>> = HashMap::new();
    // Which of them are albums and people, not keywords.
    let mut lists_of: HashMap<i64, Vec<(String, Facet)>> = HashMap::new();
    // Keywords, tied to the attributes of a photo.
    if let Some(keywords) = Rows::of(db, "ZKEYWORD") {
        let (kpk, title) = (keywords.column("Z_PK"), keywords.column("ZTITLE"));
        let names: HashMap<i64, String> = (keywords.rows.iter())
            .filter_map(|r| Some((at(r, kpk).int()?, at(r, title).text()?.to_owned())))
            .collect();
        if let Some((table, cols)) = joining(
            db,
            |n| n.starts_with("Z_") && n.ends_with("KEYWORDS"),
            &["ASSETATTRIBUTES", "KEYWORDS"],
        ) && let Ok(rows) = db.rows(table)
        {
            for row in rows {
                let attr = at(&row, Some(cols[0])).int();
                let word = at(&row, Some(cols[1])).int().and_then(|k| names.get(&k));
                if let (Some(asset), Some(word)) = (attr.and_then(|a| attributes_of.get(&a)), word)
                {
                    tags_of.entry(*asset).or_default().push(word.clone());
                    keywords_of.entry(*asset).or_default().push(word.clone());
                }
            }
        }
    }
    // The albums the user made (kind 2), not those Photos keeps itself.
    if let Some(albums) = Rows::of(db, "ZGENERICALBUM") {
        let (apk, title, kind, gone) = (
            albums.column("Z_PK"),
            albums.column("ZTITLE"),
            albums.column("ZKIND"),
            albums.column("ZTRASHEDSTATE"),
        );
        let names: HashMap<i64, String> = (albums.rows.iter())
            .filter(|r| at(r, kind).int() == Some(2) && at(r, gone).int().unwrap_or(0) == 0)
            .filter_map(|r| Some((at(r, apk).int()?, at(r, title).text()?.to_owned())))
            .collect();
        if let Some((table, cols)) = joining(
            db,
            |n| {
                n.strip_prefix("Z_")
                    .and_then(|r| r.strip_suffix("ASSETS"))
                    .is_some_and(|mid| !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit()))
            },
            &["ALBUMS", "ASSETS"],
        ) && let Ok(rows) = db.rows(table)
        {
            for row in rows {
                let album = at(&row, Some(cols[0])).int().and_then(|a| names.get(&a));
                if let (Some(album), Some(asset)) = (album, at(&row, Some(cols[1])).int()) {
                    tags_of.entry(asset).or_default().push(album.clone());
                    (lists_of.entry(asset).or_default()).push((album.clone(), Facet::Album));
                }
            }
        }
    }
    // The people in each photo.
    if let (Some(people), Some(faces)) = (Rows::of(db, "ZPERSON"), Rows::of(db, "ZDETECTEDFACE")) {
        let (ppk, full, shown) = (
            people.column("Z_PK"),
            people.column("ZFULLNAME"),
            people.column("ZDISPLAYNAME"),
        );
        let names: HashMap<i64, String> = (people.rows.iter())
            .filter_map(|r| {
                let name = (at(r, full).text())
                    .filter(|n| !n.is_empty())
                    .or_else(|| at(r, shown).text())?;
                Some((at(r, ppk).int()?, name.to_owned()))
            })
            .filter(|(_, n)| !n.is_empty())
            .collect();
        let asset = faces
            .column("ZASSETFORFACE")
            .or_else(|| faces.column("ZASSET"));
        let person = faces
            .column("ZPERSONFORFACE")
            .or_else(|| faces.column("ZPERSON"));
        let mut seen = HashSet::new();
        for row in &faces.rows {
            if let (Some(a), Some(name)) = (
                at(row, asset).int(),
                at(row, person).int().and_then(|p| names.get(&p)),
            ) && seen.insert((a, name.clone()))
            {
                tags_of.entry(a).or_default().push(name.clone());
                (lists_of.entry(a).or_default()).push((name.clone(), Facet::Person));
            }
        }
    }
    let mut said = Said::default();
    for row in &assets.rows {
        let Some(n) = at(row, pk).int() else { continue };
        if at(row, trashed).int().unwrap_or(0) != 0 {
            continue;
        }
        let (Some(folder), Some(name)) = (at(row, dir).text(), at(row, file).text()) else {
            continue;
        };
        let path = ["originals", "Masters"]
            .iter()
            .map(|top| library.join(top).join(folder).join(name))
            .find(|p| p.exists())
            .unwrap_or_else(|| library.join("originals").join(folder).join(name));
        let title = original
            .get(&n)
            .cloned()
            .or_else(|| at(row, uuid).text().map(|_| name.to_owned()))
            .unwrap_or_else(|| name.to_owned());
        let mut piece = Piece::new(NodeKind::Photo, path.to_string_lossy().into_owned(), title);
        piece.at = at(row, date).real().map(|d| {
            let utc = (d + FROM_2001) as i64;
            match offset.get(&n) {
                Some(z) => utc + z,
                None => chrono::DateTime::from_timestamp(utc, 0)
                    .map(|t| local(t.into()))
                    .unwrap_or(utc),
            }
        });
        let (la, lo) = (at(row, lat).real(), at(row, lon).real());
        piece.detail = match (la, lo) {
            // Photos keeps -180 where it knows no place.
            (Some(la), Some(lo)) if la.abs() <= 90.0 && lo.abs() <= 180.0 && la != -180.0 => {
                format!("{la:.4}, {lo:.4}")
            }
            _ => "Apple Photos".to_owned(),
        };
        let tags = tags_of.remove(&n).unwrap_or_default();
        piece.tags = crate::tags::cleaned(tags.iter().map(String::as_str));
        // A keyword that is also the name of an album is both.
        let listed = lists_of.remove(&n).unwrap_or_default();
        let keywords = keywords_of.remove(&n).unwrap_or_default();
        for (name, facet) in &listed {
            piece.list(name, *facet, "");
        }
        for name in &keywords {
            if listed
                .iter()
                .any(|(l, _)| l.to_lowercase() == name.to_lowercase())
            {
                piece.list(name, Facet::Tag, "");
            }
        }
        if let Some(lines) = written.remove(&n) {
            piece.text = super::search::kept(&lines.join("\n"));
        }
        piece.path = Some(path);
        said.pieces.push(piece);
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/sqlite")
            .join(name)
    }

    #[test]
    fn digikam_s_photos_come_with_their_tags_albums_dates_and_places() {
        let said = digikam(&fixture("digikam4.db"));
        assert_eq!(said.problem, None);
        let names: Vec<&str> = said.pieces.iter().map(|p| p.title.as_str()).collect();
        // The photo in digiKam's trash is left out.
        assert_eq!(names, ["IMG_1.jpg", "IMG_2.jpg"]);
        let first = &said.pieces[0];
        assert_eq!(
            first.path.as_deref(),
            Some(Path::new("/home/anna/Pictures/2026/Trip/IMG_1.jpg"))
        );
        // A tag by its last name, the album, and none of digiKam's own.
        assert_eq!(first.tags, ["Hel", "sea", "Trip"]);
        // Which lists they are of: a tag under another, and the album.
        let lists: Vec<(&str, Facet, &str)> = (first.lists.iter())
            .map(|l| (l.name.as_str(), l.facet, l.under.as_str()))
            .collect();
        assert_eq!(
            lists,
            [("Hel", Facet::Tag, "Places/"), ("Trip", Facet::Album, "")]
        );
        assert_eq!(
            first.at,
            super::super::day_of("2026-06-14").map(|d| d + 37_800)
        );
        assert_eq!(first.detail, "54.6000, 18.8000");
        assert_eq!(&*first.text, "Hel harbour\nFishing boats at dusk");
        assert_eq!(&*said.pieces[1].text, "");
        assert_eq!(said.pieces[1].tags, ["Anna", "Trip"]);
    }

    #[test]
    fn apple_photos_photos_come_with_keywords_albums_and_people() {
        let library = fixture("Test.photoslibrary");
        let db = database(SourceKind::ApplePhotos, &library).unwrap();
        let said = apple(&db);
        assert_eq!(said.problem, None);
        assert_eq!(said.pieces.len(), 2, "the photo in the trash is left out");
        let first = &said.pieces[0];
        assert_eq!(first.title, "IMG_0001.HEIC");
        assert_eq!(
            &*first.text,
            "On the pier\nAnna with the kite, before the storm"
        );
        assert_eq!(
            first.path.as_deref(),
            Some(library.join("originals/A/1A2B.heic").as_path())
        );
        assert_eq!(first.tags, ["beach", "Summer 2026", "Anna"]);
        let lists: Vec<(&str, Facet)> = (first.lists.iter())
            .map(|l| (l.name.as_str(), l.facet))
            .collect();
        assert_eq!(
            lists,
            [("Summer 2026", Facet::Album), ("Anna", Facet::Person)]
        );
        assert_eq!(first.lists_of("ANNA"), [(Facet::Person, "")]);
        assert_eq!(first.lists_of("beach"), [(Facet::Tag, "")]);
        // 2026-06-14 10:30 UTC, taken two hours east of it.
        assert_eq!(first.at, Some(1_781_433_000 + 7_200));
        assert_eq!(said.pieces[1].detail, "Apple Photos");
    }

    #[test]
    fn a_root_of_digikam_is_found_by_its_path() {
        assert_eq!(
            root_path("volumeid:?path=%2Fhome%2Fanna%2FMy%20Pictures", ""),
            Some(PathBuf::from("/home/anna/My Pictures"))
        );
        assert_eq!(root_path("volumeid:?uuid=nowhere", ""), None);
    }
}
