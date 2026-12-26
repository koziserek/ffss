//! Calendars that a calendar program keeps in step with an account:
//! Google, iCloud, Exchange or any CalDAV server. Rather than signing in
//! to those itself, ffss reads what the program already brought home,
//! so that no password is asked for or kept.
//!
//! **Thunderbird** keeps its calendars in `calendar-data/local.sqlite`
//! of its profile (`cache.sqlite` beside it in older versions). Each
//! event is a row of `cal_events`: its title, its start and end as
//! microseconds since 1970 in UTC (or by the clock of nowhere, for a
//! whole day or a floating time), and flags of which 8 is a whole day.
//! Its place and its categories are rows of `cal_properties`. The name
//! of each calendar is in the profile's `prefs.js`, as
//! `calendar.registry.<id>.name`.
//!
//! **Evolution** (and GNOME Calendar, which goes through it) keeps a
//! `cache.db` for each calendar of an account under
//! `~/.cache/evolution/calendar/<id>/`: its table `ECacheObjects` holds
//! each event as iCalendar text (`ECacheOBJ`), read as `ics.rs` reads a
//! file. The name of the calendar is the `DisplayName` of
//! `~/.config/evolution/sources/<id>.source`. Its calendars of this
//! computer are `calendar.ics` files.
//!
//! **Apple Calendar** keeps `Calendar.sqlitedb`: each event is a row of
//! `CalendarItem`, with its start and end as seconds since 2001 in UTC,
//! `all_day`, and the calendar (`Calendar`) and the place (`Location`)
//! it has.
//!
//! The name of the calendar an event is in is one of its tags, listed
//! under "Calendars". An event that comes back is read once, at its
//! first time, as in `ics.rs`.
//!
//! **An address** of a calendar (`https://…` or `webcal://…`), as
//! Google, iCloud and Outlook give one to read a calendar without
//! signing in, is fetched and kept in the cache folder, and read as a
//! file. It is fetched again on each reading, which the pane makes at
//! least each half hour while it is open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::cache::{Facet, Piece, Said};
use super::ics;
use super::library::{FROM_2001, Rows, at, open};
use super::{DAY, NodeKind, Progress, local};
use crate::sqlite::Value;

/// What the list of the names of calendars lies under.
const CALENDARS: &str = "Calendars/";

/// What a file of a calendar program is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Store {
    Thunderbird,
    Evolution,
    Apple,
    /// An iCalendar file.
    File,
}

fn store_of(path: &Path) -> Option<Store> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    let parent = (path.parent())
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().to_ascii_lowercase());
    match name.as_str() {
        "local.sqlite" | "cache.sqlite" if parent.as_deref() == Some("calendar-data") => {
            Some(Store::Thunderbird)
        }
        "cache.db" => Some(Store::Evolution),
        "calendar.sqlitedb" => Some(Store::Apple),
        _ if name.ends_with(".ics") => Some(Store::File),
        _ => None,
    }
}

/// The files of the calendar program at `path`: a profile of
/// Thunderbird, a folder of Evolution's, the folder of Apple Calendar,
/// or one such file.
pub fn files(path: &Path, progress: &Progress) -> Vec<PathBuf> {
    if path.is_file() {
        return store_of(path)
            .map(|_| path.to_owned())
            .into_iter()
            .collect();
    }
    let mut found = Vec::new();
    let mut left = vec![(path.to_owned(), 0)];
    while let Some((dir, depth)) = left.pop() {
        if progress.stopped() || found.len() > 10_000 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < 4 {
                left.push((path, depth + 1));
            } else if kind.is_file() && store_of(&path).is_some() {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The endings of the files [`files`] gives, and of their logs: for
/// what is watched.
pub const ENDINGS: &[&str] = &[
    "sqlite",
    "sqlite-wal",
    "db",
    "db-wal",
    "sqlitedb",
    "sqlitedb-wal",
    "ics",
];

/// What the file of a calendar program at `path` says.
pub fn read(path: &Path) -> Said {
    match store_of(path) {
        Some(Store::Thunderbird) => thunderbird(path),
        Some(Store::Evolution) => evolution(path, evolution_name(path)),
        Some(Store::Apple) => apple(path),
        Some(Store::File) => {
            let mut said = ics::calendar(path);
            // Evolution's calendars of this computer are each named in
            // its sources too.
            if let Some(name) = evolution_name(path) {
                for piece in &mut said.pieces {
                    piece.list(&name, Facet::Category, CALENDARS);
                }
            }
            said
        }
        None => Said::problem(format!(
            "{} is not a calendar of Thunderbird, Evolution or Apple Calendar",
            path.display()
        )),
    }
}

/// A time of Thunderbird: microseconds since 1970 in UTC, by the clock
/// of nowhere where `floating`.
fn prtime(value: &Value, floating: bool) -> Option<i64> {
    let seconds = value.int()?.div_euclid(1_000_000);
    match floating {
        true => Some(seconds),
        false => Some(local(
            SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64),
        )),
    }
}

/// The names of Thunderbird's calendars, by their ids, from the
/// `prefs.js` of the profile.
fn thunderbird_names(profile: &Path) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let Ok(text) = std::fs::read_to_string(profile.join("prefs.js")) else {
        return names;
    };
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("user_pref(\"calendar.registry.") else {
            continue;
        };
        let Some((id, rest)) = rest.split_once(".name\"") else {
            continue;
        };
        let value = rest.trim_start_matches([',', ' ']);
        let Some(value) = value.strip_prefix('"') else {
            continue;
        };
        let Some(end) = value.rfind("\")") else {
            continue;
        };
        let name = value[..end].replace("\\\"", "\"").replace("\\\\", "\\");
        names.insert(id.to_owned(), name);
    }
    names
}

fn thunderbird(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    let Some(events) = Rows::of(&db, "cal_events") else {
        return Said::problem(format!(
            "{} is not a calendar of Thunderbird that ffss knows",
            path.display()
        ));
    };
    let profile = path.parent().and_then(Path::parent).unwrap_or(path);
    let names = thunderbird_names(profile);
    // The place and the categories of each event, by its calendar and id.
    let mut properties: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    if let Some(props) = Rows::of(&db, "cal_properties") {
        let (cal, item, key, value, recurrence) = (
            props.column("cal_id"),
            props.column("item_id"),
            props.column("key"),
            props.column("value"),
            props.column("recurrence_id"),
        );
        for row in &props.rows {
            // A property of one time of an event that comes back is
            // not one of the event.
            if !matches!(at(row, recurrence), Value::Null) {
                continue;
            }
            let text = |c| at(row, c).text().unwrap_or_default().to_owned();
            properties
                .entry((text(cal), text(item)))
                .or_default()
                .push((text(key), text(value)));
        }
    }
    let column = |name| events.column(name);
    let (cal, id, title, start, end, start_tz, flags, recurrence) = (
        column("cal_id"),
        column("id"),
        column("title"),
        column("event_start"),
        column("event_end"),
        column("event_start_tz"),
        column("flags"),
        column("recurrence_id"),
    );
    let mut said = Said::default();
    for row in &events.rows {
        if !matches!(at(row, recurrence), Value::Null) {
            continue;
        }
        let whole_day = at(row, flags).int().unwrap_or(0) & 8 != 0;
        // A time without a zone is by the clock of nowhere.
        let floating = whole_day
            || matches!(at(row, start_tz), Value::Null)
            || at(row, start_tz).text() == Some("floating");
        let Some(begins) = prtime(at(row, start), floating) else {
            continue;
        };
        let calendar = at(row, cal).text().unwrap_or_default().to_owned();
        let uid = at(row, id).text().unwrap_or_default().to_owned();
        let name = at(row, title).text().unwrap_or_default();
        let mut piece = Piece::new(
            NodeKind::Event,
            format!("{}#{calendar}#{uid}#{begins}", path.display()),
            match name.trim().is_empty() {
                true => "Event".to_owned(),
                false => name.trim().to_owned(),
            },
        );
        piece.at = Some(begins);
        let least = if whole_day { DAY } else { 3600 };
        piece.end = Some(
            prtime(at(row, end), floating)
                .filter(|e| *e > begins)
                .unwrap_or(begins + least),
        );
        let calendar_name = names.get(&calendar).cloned();
        let mut place = String::new();
        for (key, value) in properties
            .get(&(calendar.clone(), uid))
            .into_iter()
            .flatten()
        {
            match key.to_ascii_uppercase().as_str() {
                "LOCATION" => place = value.clone(),
                "CATEGORIES" => {
                    for category in categories(value) {
                        piece.list(&category, Facet::Category, "");
                    }
                }
                "DESCRIPTION" => {
                    piece.tags.extend(super::pdf::hashtags(value));
                    piece.text = super::search::kept(value);
                }
                _ => {}
            }
        }
        if let Some(name) = &calendar_name {
            piece.list(name, Facet::Category, CALENDARS);
        }
        piece.detail = joined(&place, calendar_name.as_deref().unwrap_or("Thunderbird"));
        piece.tags = crate::tags::cleaned(piece.tags.iter().map(String::as_str));
        said.pieces.push(piece);
    }
    said
}

/// The categories of a list as Thunderbird writes it: split by commas,
/// a comma that is part of a name with `\` before it.
fn categories(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut now = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => now.extend(chars.next()),
            ',' => found.push(std::mem::take(&mut now)),
            c => now.push(c),
        }
    }
    found.push(now);
    (found.into_iter())
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty())
        .collect()
}

fn joined(place: &str, calendar: &str) -> String {
    match (place.trim().is_empty(), calendar.is_empty()) {
        (true, _) => calendar.to_owned(),
        (false, true) => place.trim().to_owned(),
        (false, false) => format!("{}, {calendar}", place.trim()),
    }
}

/// The name Evolution gives the calendar whose file is `path`: the
/// `DisplayName` of the source named as the folder it lies in.
fn evolution_name(path: &Path) -> Option<String> {
    let id = path.parent()?.file_name()?.to_string_lossy().into_owned();
    let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => crate::places::home()?.join(".config"),
    };
    evolution_name_in(&config.join("evolution/sources"), &id)
}

fn evolution_name_in(sources: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(sources.join(format!("{id}.source"))).ok()?;
    let name = (text.lines())
        .find_map(|line| line.trim().strip_prefix("DisplayName="))?
        .trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn evolution(path: &Path, name: Option<String>) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    let Some(objects) = Rows::of(&db, "ECacheObjects") else {
        return Said::problem(format!(
            "{} is not a calendar of Evolution that ffss knows",
            path.display()
        ));
    };
    let (object, state) = (objects.column("ECacheOBJ"), objects.column("ECacheState"));
    let mut text = String::from("BEGIN:VCALENDAR\r\n");
    for row in &objects.rows {
        // 3 is an event deleted here and not yet on the server.
        if at(row, state).int() == Some(3) {
            continue;
        }
        if let Some(event) = at(row, object).text() {
            text.push_str(event);
            text.push_str("\r\n");
        }
    }
    text.push_str("END:VCALENDAR\r\n");
    let calendar = name.clone().unwrap_or_else(|| "Evolution".to_owned());
    let mut said = ics::said_of(&text, &path.display().to_string(), &calendar);
    if let Some(name) = &name {
        for piece in &mut said.pieces {
            piece.list(name, Facet::Category, CALENDARS);
        }
    }
    said
}

fn apple(path: &Path) -> Said {
    let db = match open(path) {
        Ok(db) => db,
        Err(problem) => return Said::problem(problem),
    };
    let Some(items) = Rows::of(&db, "CalendarItem") else {
        return Said::problem(format!(
            "{} is not a database of Apple Calendar that ffss knows",
            path.display()
        ));
    };
    let titles = |table: &str| -> HashMap<i64, String> {
        let Some(rows) = Rows::of(&db, table) else {
            return HashMap::new();
        };
        let (id, title) = (rows.column("ROWID"), rows.column("title"));
        (rows.rows.iter())
            .filter_map(|row| {
                Some((
                    at(row, id).int()?,
                    at(row, title).text().unwrap_or_default().to_owned(),
                ))
            })
            .collect()
    };
    let (calendars, places) = (titles("Calendar"), titles("Location"));
    let column = |name| items.column(name);
    let (id, summary, start, end, all_day, start_tz, calendar, location, description) = (
        column("ROWID"),
        column("summary"),
        column("start_date"),
        column("end_date"),
        column("all_day"),
        column("start_tz"),
        column("calendar_id"),
        column("location_id"),
        column("description"),
    );
    let time = |value: &Value, floating: bool| -> Option<i64> {
        let seconds = (value.real()? + FROM_2001) as i64;
        match floating {
            true => Some(seconds),
            false => Some(local(
                SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64),
            )),
        }
    };
    let mut said = Said::default();
    for row in &items.rows {
        let whole_day = at(row, all_day).int().unwrap_or(0) != 0;
        let floating = whole_day || at(row, start_tz).text() == Some("_float");
        let Some(begins) = time(at(row, start), floating) else {
            continue;
        };
        let name = at(row, summary).text().unwrap_or_default().trim();
        let mut piece = Piece::new(
            NodeKind::Event,
            format!(
                "{}#{}",
                path.display(),
                at(row, id).int().unwrap_or_default()
            ),
            match name.is_empty() {
                true => "Event".to_owned(),
                false => name.to_owned(),
            },
        );
        piece.at = Some(begins);
        let least = if whole_day { DAY } else { 3600 };
        piece.end = Some(
            time(at(row, end), floating)
                .filter(|e| *e > begins)
                .unwrap_or(begins + least),
        );
        let calendar_name = (at(row, calendar).int())
            .and_then(|c| calendars.get(&c))
            .filter(|n| !n.is_empty());
        let place = (at(row, location).int())
            .and_then(|l| places.get(&l))
            .cloned()
            .unwrap_or_default();
        if let Some(text) = at(row, description).text() {
            piece.tags = super::pdf::hashtags(text);
            piece.text = super::search::kept(text);
        }
        if let Some(name) = calendar_name {
            piece.list(name, Facet::Category, CALENDARS);
        }
        piece.detail = joined(
            &place,
            calendar_name.map_or("Apple Calendar", String::as_str),
        );
        said.pieces.push(piece);
    }
    said
}

/// Whether `path` is the address of a calendar on the web, not a path.
pub fn is_address(path: &Path) -> bool {
    let text = path.to_string_lossy().to_ascii_lowercase();
    ["https://", "http://", "webcal://", "webcals://"]
        .iter()
        .any(|start| text.starts_with(start))
}

/// The address to fetch for `address`: `webcal` is HTTPS.
fn to_fetch(address: &str) -> String {
    let address = address.trim();
    for (start, instead) in [("webcals://", "https://"), ("webcal://", "https://")] {
        if address.len() >= start.len() && address[..start.len()].eq_ignore_ascii_case(start) {
            return format!("{instead}{}", &address[start.len()..]);
        }
    }
    address.to_owned()
}

/// What a calendar of the address is called: its server, as no file
/// name says more.
pub fn address_name(address: &str) -> String {
    let fetch = to_fetch(address);
    let rest = fetch.split_once("://").map_or(fetch.as_str(), |(_, r)| r);
    let host = rest.split(['/', '?']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    host.trim_start_matches("www.").to_owned()
}

/// The file the calendar at `address` is kept in, under `root`.
fn kept_file(root: &Path, address: &str) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in address.trim().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    root.join("calendars").join(format!("{hash:016x}.ics"))
}

/// Fetches the calendar at `address` into a file under `root`, and
/// gives that file. The file is written only where what came differs,
/// so that it is read again only then. Where it cannot be fetched, the
/// file of the last time is given, with why.
pub fn fetch(root: &Path, address: &str) -> (Option<PathBuf>, Option<String>) {
    let file = kept_file(root, address);
    let had = file.is_file().then(|| file.clone());
    let fetched = fetch_text(&to_fetch(address));
    match fetched {
        Ok(text) => {
            if !text.contains("BEGIN:VCALENDAR") {
                return (
                    had,
                    Some(format!("{address} did not give a calendar (iCalendar)")),
                );
            }
            let same = std::fs::read_to_string(&file).is_ok_and(|was| was == text);
            if !same {
                let written = (file.parent())
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|_| {
                        let part = file.with_extension("part");
                        std::fs::write(&part, &text)?;
                        std::fs::rename(&part, &file)
                    });
                if let Err(e) = written {
                    return (had, Some(format!("{address} could not be kept: {e}")));
                }
            }
            (Some(file), None)
        }
        Err(why) => (had, Some(format!("{address} could not be fetched: {why}"))),
    }
}

/// The calendar at `address` as text: at most 32 MiB, in 30 seconds.
fn fetch_text(address: &str) -> Result<String, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent();
    let mut response = agent.get(address).call().map_err(|e| e.to_string())?;
    response
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())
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
    fn thunderbird_s_events_come_with_their_places_categories_and_calendar() {
        let db = fixture("thunderbird/calendar-data/local.sqlite");
        assert_eq!(store_of(&db), Some(Store::Thunderbird));
        let said = read(&db);
        assert_eq!(said.problem, None);
        let titles: Vec<&str> = said.pieces.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["Flight to Lisbon", "Holiday", "Coffee"]);
        let flight = &said.pieces[0];
        // 2026-06-09 08:00 UTC, by the clock here.
        let utc = 1_780_963_200 + 8 * 3600;
        assert_eq!(
            flight.at,
            Some(local(
                SystemTime::UNIX_EPOCH + Duration::from_secs(utc as u64)
            ))
        );
        assert_eq!(flight.end, Some(flight.at.unwrap() + 3 * 3600));
        assert_eq!(flight.tags, ["lisbon", "travel", "Work"]);
        // What is written in it is kept for the search.
        assert_eq!(&*flight.text, "Window seat");
        assert_eq!(flight.detail, "Airport, Work");
        assert_eq!(flight.lists_of("Work"), [(Facet::Category, CALENDARS)]);
        // A whole day is the day, wherever the clock is.
        let holiday = &said.pieces[1];
        assert_eq!(holiday.at, Some(1_780_963_200 + DAY));
        assert_eq!(holiday.end, Some(1_780_963_200 + 2 * DAY));
        // So is a time of no zone, and one with no end lasts an hour.
        let coffee = &said.pieces[2];
        assert_eq!(coffee.at, Some(1_780_963_200 + 15 * 3600));
        assert_eq!(coffee.end, Some(1_780_963_200 + 16 * 3600));
        assert_eq!(coffee.detail, "Thunderbird");
    }

    #[test]
    fn evolution_s_cache_is_read_as_its_events_with_the_name_of_the_calendar() {
        let db = fixture("evolution/1a2b/cache.db");
        assert_eq!(store_of(&db), Some(Store::Evolution));
        let said = evolution(&db, Some("Family".into()));
        assert_eq!(said.problem, None);
        let titles: Vec<&str> = said.pieces.iter().map(|p| p.title.as_str()).collect();
        // The event deleted here and not yet on the server is left out.
        assert_eq!(titles, ["Dinner"]);
        assert_eq!(said.pieces[0].tags, ["food", "Family"]);
        assert_eq!(said.pieces[0].detail, "Porto, Family");
        let sources = tempfile::tempdir().unwrap();
        std::fs::write(
            sources.path().join("1a2b.source"),
            "[Data Source]\nDisplayName=Family\nEnabled=true\n",
        )
        .unwrap();
        assert_eq!(
            evolution_name_in(sources.path(), "1a2b").as_deref(),
            Some("Family")
        );
        assert_eq!(evolution_name_in(sources.path(), "other"), None);
    }

    #[test]
    fn apple_calendar_s_events_come_with_their_calendar_and_place() {
        let db = fixture("Calendar.sqlitedb");
        let said = read(&db);
        assert_eq!(said.problem, None);
        assert_eq!(said.pieces.len(), 2);
        let walk = &said.pieces[0];
        assert_eq!(walk.title, "Walk");
        assert_eq!(walk.detail, "Hel, Home");
        assert_eq!(walk.tags, ["sea", "Home"]);
        // What is written in it is kept for the search.
        assert!(walk.text.contains('#'), "{}", walk.text);
        let day = &said.pieces[1];
        assert_eq!(day.at, Some(1_780_963_200));
        assert_eq!(day.end, Some(1_780_963_200 + DAY));
    }

    #[test]
    fn the_files_of_a_calendar_program_are_found_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("abc.default");
        std::fs::create_dir_all(profile.join("calendar-data")).unwrap();
        std::fs::write(profile.join("calendar-data/local.sqlite"), b"").unwrap();
        std::fs::write(profile.join("calendar-data/other.sqlite"), b"").unwrap();
        std::fs::write(profile.join("local.sqlite"), b"").unwrap();
        std::fs::write(
            profile.join("prefs.js"),
            "user_pref(\"calendar.registry.c1.name\", \"Work \\\"A\\\"\");\n\
             user_pref(\"calendar.registry.c1.color\", \"#fff\");\n",
        )
        .unwrap();
        let found = files(dir.path(), &Progress::default());
        assert_eq!(found, [profile.join("calendar-data/local.sqlite")]);
        assert_eq!(
            thunderbird_names(&profile).get("c1").map(String::as_str),
            Some("Work \"A\"")
        );
        assert_eq!(categories(r"a\, b,c ,"), ["a, b", "c"]);
    }

    #[test]
    fn an_address_of_a_calendar_is_told_from_a_path() {
        assert!(is_address(Path::new("webcal://p01-calendars.icloud.com/x")));
        assert!(is_address(Path::new(
            "https://calendar.google.com/calendar/ical/a/basic.ics"
        )));
        assert!(!is_address(Path::new("/home/anna/Calendars")));
        assert_eq!(
            to_fetch("webcal://p01-calendars.icloud.com/x"),
            "https://p01-calendars.icloud.com/x"
        );
        assert_eq!(
            address_name("https://www.example.com:8443/cal.ics?k=1"),
            "example.com:8443"
        );
        let dir = tempfile::tempdir().unwrap();
        // Nothing listens there: there is nothing yet to give.
        let (file, problem) = fetch(dir.path(), "http://127.0.0.1:9/cal.ics");
        assert_eq!(file, None);
        assert!(problem.unwrap().contains("could not be fetched"));
    }

    #[test]
    fn a_calendar_of_an_address_is_fetched_and_kept_until_it_changes() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let bodies = [
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:One\r\nDTSTART:20260610T100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:One\r\nDTSTART:20260610T100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
            "not a calendar",
        ];
        let server = std::thread::spawn(move || {
            for body in bodies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = [0u8; 2048];
                let _ = stream.read(&mut asked);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let address = format!("http://127.0.0.1:{port}/cal.ics");
        let (file, problem) = fetch(dir.path(), &address);
        assert_eq!(problem, None);
        let file = file.unwrap();
        let first = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        // The same again leaves the file as it was.
        let (again, _) = fetch(dir.path(), &address);
        assert_eq!(again.as_ref(), Some(&file));
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), first);
        // What is no calendar keeps the one before.
        let (kept, problem) = fetch(dir.path(), &address);
        assert_eq!(kept, Some(file.clone()));
        assert!(problem.unwrap().contains("did not give a calendar"));
        server.join().unwrap();
        let said = ics::said_of(
            &std::fs::read_to_string(&file).unwrap(),
            &address,
            &address_name(&address),
        );
        assert_eq!(said.pieces[0].title, "One");
        assert_eq!(
            said.pieces[0].detail,
            "127.0.0.1:".to_owned() + &port.to_string()
        );
    }
}
