//! Calendars kept as iCalendar files (`.ics`), as Thunderbird, Evolution
//! and most calendars export them.
//!
//! Each event (`VEVENT`) is a node: what it is called (`SUMMARY`), when
//! it starts and ends (`DTSTART`, `DTEND`; a day without a time is the
//! whole day, and an event without an end lasts an hour, or the day),
//! where (`LOCATION`), and its `CATEGORIES` and the words of its
//! `DESCRIPTION` with `#` before them as its tags. A time in UTC (`Z`)
//! is turned into the time here; any other is taken as the clock of the
//! event says it. An event that comes back (`RRULE`) is read once, at
//! its first time.

use std::path::Path;

use super::cache::{Facet, Piece, Said};
use super::{DAY, NodeKind, local};

/// One event of a calendar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Event {
    pub uid: String,
    pub summary: String,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub location: String,
    pub tags: Vec<String>,
    /// Those of the tags that are its categories.
    pub categories: Vec<String>,
}

/// The lines of an iCalendar text, the folded ones put together.
fn unfolded(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        match (
            line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')),
            lines.last_mut(),
        ) {
            (Some(more), Some(last)) => last.push_str(more),
            _ => lines.push(line.to_owned()),
        }
    }
    lines
}

fn unescape(text: &str) -> String {
    text.replace("\\n", "\n")
        .replace("\\N", "\n")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

/// A time as iCalendar writes it: `20260614`, `20260614T103000` or
/// `20260614T083000Z`. With whether it is a whole day.
pub fn time(value: &str) -> Option<(i64, bool)> {
    let value = value.trim();
    let day = chrono::NaiveDate::parse_from_str(value.get(..8)?, "%Y%m%d").ok()?;
    if value.len() == 8 {
        return Some((day.and_hms_opt(0, 0, 0)?.and_utc().timestamp(), true));
    }
    let clock = chrono::NaiveTime::parse_from_str(value.get(9..15)?, "%H%M%S").ok()?;
    let at = day.and_time(clock).and_utc();
    match value.ends_with('Z') {
        true => Some((local(std::time::SystemTime::from(at)), false)),
        false => Some((at.timestamp(), false)),
    }
}

/// The events of an iCalendar text.
pub fn events(text: &str) -> Vec<Event> {
    let mut found = Vec::new();
    let mut event: Option<Event> = None;
    let mut whole_day = false;
    for line in unfolded(text) {
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let name = head
            .split(';')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        match (name.as_str(), value.trim()) {
            ("BEGIN", "VEVENT") => {
                event = Some(Event::default());
                whole_day = false;
            }
            ("END", "VEVENT") => {
                if let Some(mut done) = event.take() {
                    if let Some(start) = done.start {
                        let least = if whole_day { DAY } else { 3600 };
                        done.end =
                            Some(done.end.filter(|end| *end > start).unwrap_or(start + least));
                    }
                    done.tags = crate::tags::cleaned(done.tags.iter().map(String::as_str));
                    found.push(done);
                }
            }
            _ => {}
        }
        let Some(event) = event.as_mut() else {
            continue;
        };
        match name.as_str() {
            "UID" => event.uid = value.trim().to_owned(),
            "SUMMARY" => event.summary = unescape(value.trim()),
            "LOCATION" => event.location = unescape(value.trim()),
            "DTSTART" => {
                if let Some((at, day)) = time(value) {
                    event.start = Some(at);
                    whole_day = day;
                }
            }
            "DTEND" => event.end = time(value).map(|(at, _)| at),
            "CATEGORIES" => {
                let categories: Vec<String> =
                    value.split(',').map(|t| unescape(t.trim())).collect();
                event.tags.extend(categories.iter().cloned());
                event.categories.extend(categories);
            }
            "DESCRIPTION" => {
                let text = unescape(value);
                let tags = (text.split_whitespace())
                    .filter_map(|w| w.strip_prefix('#'))
                    .map(|w| {
                        w.trim_end_matches(|c: char| !c.is_alphanumeric())
                            .to_owned()
                    })
                    .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()));
                event.tags.extend(tags);
            }
            _ => {}
        }
    }
    found
}

/// What the calendar file at `path` says: each of its events.
pub fn calendar(path: &Path) -> Said {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Said::problem(format!(
            "{} could not be read as a calendar",
            path.display()
        ));
    };
    let name = (path.file_stem()).map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let mut said = Said::default();
    for (n, event) in events(&text).into_iter().enumerate() {
        let Some(start) = event.start else { continue };
        let uid = match event.uid.is_empty() {
            true => n.to_string(),
            false => event.uid.clone(),
        };
        let title = match event.summary.is_empty() {
            true => "Event".to_owned(),
            false => event.summary.clone(),
        };
        let mut piece = Piece::new(
            NodeKind::Event,
            format!("{}#{uid}#{start}", path.display()),
            title,
        );
        piece.at = Some(start);
        piece.end = event.end;
        piece.detail = match event.location.is_empty() {
            true => name.clone(),
            false => format!("{}, {name}", event.location),
        };
        piece.tags = event.tags;
        for category in &event.categories {
            piece.list(category, Facet::Category, "");
        }
        said.pieces.push(piece);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relations::day_of;

    #[test]
    fn events_are_read_with_their_times_places_and_tags() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Hel trip\r\n\
                    DTSTART;VALUE=DATE:20260612\r\nDTEND;VALUE=DATE:20260619\r\n\
                    LOCATION:Hel\\, Poland\r\nCATEGORIES:family,travel\r\n\
                    DESCRIPTION:Bring the #camera and the long\r\n  lens #sea\r\nEND:VEVENT\r\n\
                    BEGIN:VEVENT\r\nSUMMARY:Call\r\nDTSTART:20260701T090000\r\nEND:VEVENT\r\n\
                    BEGIN:VEVENT\r\nSUMMARY:Birthday\r\nDTSTART;VALUE=DATE:20260721\r\nEND:VEVENT\r\n\
                    END:VCALENDAR\r\n";
        let events = events(text);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].summary, "Hel trip");
        assert_eq!(events[0].location, "Hel, Poland");
        assert_eq!(events[0].start, day_of("2026-06-12"));
        assert_eq!(events[0].end, day_of("2026-06-19"));
        assert_eq!(events[0].tags, vec!["family", "travel", "camera", "sea"]);
        assert_eq!(events[0].categories, vec!["family", "travel"]);
        let call = day_of("2026-07-01").unwrap() + 9 * 3600;
        assert_eq!(
            (events[1].start, events[1].end),
            (Some(call), Some(call + 3600))
        );
        let birthday = day_of("2026-07-21").unwrap();
        assert_eq!(
            events[2].end,
            Some(birthday + DAY),
            "a day without an end is that day"
        );
    }
}
