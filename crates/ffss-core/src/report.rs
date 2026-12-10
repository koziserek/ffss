//! What a copy into one or several folders did, as a text to read: how
//! much went where and how long it took, which names were already there
//! and what was done about each, and what went wrong.
//!
//! The app makes a [`Report`] when the last of the jobs of one copy
//! ends, shows its [`Report::text`], and writes it to a file where the
//! user asked for one ([`Report::write`]). Nothing here asks the disk
//! but the writing: a report says what the jobs said.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::ops::{self, Clash, Outcome};
use crate::{archive, info, remote, size};

/// What was made of the files in each folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deed {
    /// A copy of each.
    #[default]
    Copy,
    /// A link that leads to each.
    Link,
    /// A hard link: a second name of each file.
    HardLink,
    /// They go there, and are gone from where they were. Into several
    /// folders, a copy goes into each but the last, and they are moved
    /// into that one once every copy is there.
    Move,
}

impl Deed {
    /// Whether it makes links, which only a folder on a disk of this
    /// machine can hold.
    pub fn links(self) -> bool {
        matches!(self, Deed::Link | Deed::HardLink)
    }

    /// `Copy`, as a button says it.
    pub fn verb(self) -> &'static str {
        match self {
            Deed::Copy => "Copy",
            Deed::Link => "Link",
            Deed::HardLink => "Hard link",
            Deed::Move => "Move",
        }
    }

    /// `copied`, as in `3 items copied`.
    fn done(self) -> &'static str {
        match self {
            Deed::Copy => "copied",
            Deed::Link => "linked",
            Deed::HardLink => "hard linked",
            Deed::Move => "moved",
        }
    }
}

/// How large one of the two that have a name is, and when it was
/// changed, as far as was known before the copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

/// A name that was already in the folder copied to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    pub name: String,
    /// What was to happen to it.
    pub chose: Clash,
    /// The one that was to arrive, and the one that was there.
    pub here: Seen,
    pub there: Seen,
}

impl Met {
    /// What was to happen, in a few words. For [`Clash::Newer`] it says
    /// which way the dates went, where both were known.
    fn chosen(&self) -> &'static str {
        match self.chose {
            Clash::Skip => "left alone",
            Clash::Replace => "replaced",
            Clash::KeepBoth => "both kept, under another name",
            Clash::Newer => match (self.here.modified, self.there.modified) {
                (Some(_), Some(_)) if ops::newer(self.here.modified, self.there.modified) => {
                    "replaced, it was older"
                }
                (Some(_), Some(_)) => "left alone, it was not older",
                _ => "replaced only if it was older",
            },
        }
    }
}

/// One folder that was copied to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub to: PathBuf,
    /// What was made there: of a move into several folders, a copy in
    /// each but the last.
    pub deed: Deed,
    /// How the job ended. None when it never started.
    pub outcome: Option<Outcome>,
    /// The bytes it copied.
    pub bytes: u64,
    /// How long it ran.
    pub took: Duration,
    /// The names that were there before it started.
    pub met: Vec<Met>,
}

/// What one copy into one or several folders did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub deed: Deed,
    /// What was copied.
    pub from: Vec<PathBuf>,
    pub parts: Vec<Part>,
    /// When it was asked for, and how long it was until the last job
    /// ended.
    pub started: SystemTime,
    pub took: Duration,
    /// Whether the copies were read again and held against their files.
    pub verified: bool,
    /// The name filter, such as `*.jpg`, when only the files whose names
    /// match were copied.
    pub only: String,
}

/// `14 s`, `2 min 5 s`, `1 h 3 min`.
pub fn duration(took: Duration) -> String {
    let secs = took.as_secs();
    match secs {
        0 if took.as_millis() < 100 => "under 0.1 s".to_owned(),
        0 => format!("{:.1} s", took.as_secs_f32()),
        1..60 => format!("{secs} s"),
        60..3600 => format!("{} min {} s", secs / 60, secs % 60),
        _ => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
    }
}

fn items(n: usize) -> String {
    match n {
        1 => "1 item".to_owned(),
        n => format!("{n} items"),
    }
}

/// `1.2 GB in 14 s, 86 MB a second`, or nothing where no bytes were
/// copied.
fn amount(bytes: u64, took: Duration) -> Option<String> {
    if bytes == 0 {
        return None;
    }
    let mut said = format!("{} in {}", size::human(bytes), duration(took));
    if took >= Duration::from_secs(1) {
        let rate = (bytes as f64 / took.as_secs_f64()) as u64;
        said.push_str(&format!(", {} a second", size::human(rate)));
    }
    Some(said)
}

fn seen(seen: Seen) -> String {
    match (seen.size, seen.modified) {
        (Some(size), Some(at)) => format!("{}, {}", size::human(size), info::when_text(at)),
        (Some(size), None) => size::human(size),
        (None, Some(at)) => info::when_text(at),
        (None, None) => "not known".to_owned(),
    }
}

impl Report {
    /// Whether everything asked for was done and nothing was already
    /// there: a report with nothing in it that needs reading.
    pub fn is_plain(&self) -> bool {
        self.parts.iter().all(|part| {
            part.met.is_empty()
                && (part.outcome.as_ref()).is_some_and(|out| {
                    out.is_clean() && out.skipped == 0 && out.done + out.left_out == self.from.len()
                })
        })
    }

    /// The whole report as plain text.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut line = |indent: usize, said: &str| {
            text.push_str(&" ".repeat(indent));
            text.push_str(said);
            text.push('\n');
        };
        line(0, &format!("{} report", self.deed.verb()));
        line(0, &info::when_text(self.started));
        line(0, "");
        let from = (self.from.first())
            .and_then(|path| crate::places::parent(path))
            .map(|dir| format!(" from {}", dir.display()))
            .unwrap_or_default();
        line(0, &format!("{}{from}", items(self.from.len())));
        let folders = match self.parts.len() {
            1 => "into 1 folder".to_owned(),
            n => format!("into {n} folders"),
        };
        let bytes = self.parts.iter().map(|part| part.bytes).sum();
        line(
            0,
            &match amount(bytes, self.took) {
                Some(amount) => format!("{folders}: {amount}"),
                None => format!("{folders}, in {}", duration(self.took)),
            },
        );
        if self.verified && !self.deed.links() {
            line(0, "Each copy was read again and compared with its file.");
        }
        if !self.only.trim().is_empty() {
            line(
                0,
                &format!("Only the files whose names match {}.", self.only.trim()),
            );
        }
        for part in &self.parts {
            line(0, "");
            line(0, &format!("To {}", part.to.display()));
            let Some(out) = &part.outcome else {
                line(2, "Not started.");
                continue;
            };
            let asked = self.from.len().saturating_sub(out.left_out);
            let done = match out.done == asked {
                true => format!("{} {}", items(asked), part.deed.done()),
                false => format!("{} of {} {}", out.done, items(asked), part.deed.done()),
            };
            line(
                2,
                &match amount(part.bytes, part.took) {
                    Some(amount) => format!("{done}: {amount}"),
                    None => done,
                },
            );
            if out.skipped > 0 {
                line(2, &format!("{} already there and left alone", out.skipped));
            }
            if out.left_out > 0 {
                line(
                    2,
                    &format!(
                        "{} left out: no name in them matches the filter",
                        items(out.left_out)
                    ),
                );
            }
            if out.stopped {
                line(2, "Stopped before the end.");
            }
            if !part.met.is_empty() {
                line(2, "");
                line(
                    2,
                    match part.met.len() {
                        1 => "1 name was already there:",
                        _ => "Names that were already there:",
                    },
                );
                for met in &part.met {
                    line(4, &format!("{}: {}", met.name, met.chosen()));
                    line(
                        6,
                        &format!("here {} · there {}", seen(met.here), seen(met.there)),
                    );
                }
            }
            if !out.errors.is_empty() {
                line(2, "");
                line(2, "What went wrong:");
                for error in &out.errors {
                    line(4, error);
                }
            }
        }
        line(0, "");
        line(
            0,
            match self.from.len() {
                1 => "The item:",
                _ => "The items:",
            },
        );
        for path in &self.from {
            line(2, &ops::name_of(path));
        }
        text
    }

    /// The name of the file a report is written to:
    /// `Copy report 2026-12-04 17.03.05.txt`. A colon cannot be in a
    /// name on every system.
    pub fn file_name(&self) -> String {
        let when = info::when_text(self.started).replace(':', ".");
        format!("{} report {when}.txt", self.deed.verb())
    }

    /// Writes the report into the folder `dir`, under a name that is
    /// free there, and returns where it is.
    pub fn write(&self, dir: &Path) -> Result<PathBuf, String> {
        cannot_hold(dir).map_or(Ok(()), Err)?;
        let path = dir.join(ops::free_name(dir, &self.file_name()));
        ops::write_whole(&path, self.text().as_bytes())
            .map_err(|e| format!("Could not write the report into {}: {e}", ops::name_of(dir)))?;
        Ok(path)
    }
}

/// Why a report cannot be written into the folder `dir`, if it cannot:
/// a report is a file on a disk of this machine.
pub fn cannot_hold(dir: &Path) -> Option<String> {
    if remote::is_inside(dir) {
        return Some(format!(
            "A report is not written to a server: {} is on one",
            ops::name_of(dir)
        ));
    }
    if !dir.is_dir() && archive::is_folder(dir) {
        return Some(format!(
            "A report is not written into an archive: {} is in one",
            ops::name_of(dir)
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn sample() -> Report {
        let seen = |size, secs| Seen {
            size: Some(size),
            modified: Some(at(secs)),
        };
        Report {
            deed: Deed::Copy,
            from: vec![
                "/home/anna/photos/a.jpg".into(),
                "/home/anna/photos/b.jpg".into(),
            ],
            parts: vec![
                Part {
                    to: "/mnt/backup".into(),
                    deed: Deed::Copy,
                    outcome: Some(Outcome {
                        done: 1,
                        skipped: 1,
                        errors: vec!["Could not copy c.jpg: no room".into()],
                        ..Outcome::default()
                    }),
                    bytes: 3 * 1024 * 1024,
                    took: Duration::from_secs(2),
                    met: vec![
                        Met {
                            name: "a.jpg".into(),
                            chose: Clash::Newer,
                            here: seen(2048, 1_000_000),
                            there: seen(1024, 900_000),
                        },
                        Met {
                            name: "b.jpg".into(),
                            chose: Clash::Newer,
                            here: seen(2048, 900_000),
                            there: seen(1024, 900_000),
                        },
                    ],
                },
                Part {
                    to: "/mnt/other".into(),
                    deed: Deed::Copy,
                    outcome: None,
                    bytes: 0,
                    took: Duration::ZERO,
                    met: Vec::new(),
                },
            ],
            started: at(1_800_000_000),
            took: Duration::from_secs(125),
            verified: true,
            only: String::new(),
        }
    }

    #[test]
    fn a_report_says_how_much_went_where_and_what_was_there() {
        let text = sample().text();
        for said in [
            "Copy report\n",
            "2 items from /home/anna/photos\n",
            "into 2 folders: 3.0 MB in 2 min 5 s, ",
            "Each copy was read again",
            "To /mnt/backup\n  1 of 2 items copied: 3.0 MB in 2 s, 1.5 MB a second\n",
            "  1 already there and left alone\n",
            "    a.jpg: replaced, it was older\n      here 2.0 kB, ",
            "    b.jpg: left alone, it was not older\n",
            "  What went wrong:\n    Could not copy c.jpg: no room\n",
            "To /mnt/other\n  Not started.\n",
            "The items:\n  a.jpg\n  b.jpg\n",
        ] {
            assert!(text.contains(said), "{said:?} is not in:\n{text}");
        }
        assert!(!sample().is_plain());
    }

    #[test]
    fn a_report_of_a_copy_that_met_nothing_is_plain() {
        let mut report = sample();
        report.parts.truncate(1);
        report.parts[0].met.clear();
        report.parts[0].outcome = Some(Outcome {
            done: 2,
            ..Outcome::default()
        });
        assert!(report.is_plain());
        assert!(report.text().contains("  2 items copied: 3.0 MB"));
    }

    #[test]
    fn a_report_says_the_name_filter_and_what_it_left_out() {
        let mut report = sample();
        report.parts.truncate(1);
        report.parts[0].met.clear();
        report.only = "*.jpg".into();
        report.parts[0].outcome = Some(Outcome {
            done: 1,
            left_out: 1,
            ..Outcome::default()
        });
        assert!(report.is_plain());
        let text = report.text();
        for said in [
            "Only the files whose names match *.jpg.\n",
            "  1 item copied: 3.0 MB",
            "  1 item left out: no name in them matches the filter\n",
        ] {
            assert!(text.contains(said), "{said:?} is not in:\n{text}");
        }
    }

    #[test]
    fn a_duration_is_said_in_the_units_that_fit() {
        let said = |ms| duration(Duration::from_millis(ms));
        assert_eq!(said(20), "under 0.1 s");
        assert_eq!(said(300), "0.3 s");
        assert_eq!(said(14_000), "14 s");
        assert_eq!(said(125_000), "2 min 5 s");
        assert_eq!(said(3_780_000), "1 h 3 min");
    }

    #[test]
    fn a_report_is_written_under_a_free_name_and_never_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let report = sample();
        let first = report.write(dir.path()).unwrap();
        let second = report.write(dir.path()).unwrap();
        assert_ne!(first, second);
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("Copy report 20") && name.ends_with(".txt"),
            "{name}"
        );
        assert!(!name.contains(':'));
        assert_eq!(std::fs::read_to_string(&first).unwrap(), report.text());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_report_is_not_written_to_a_server() {
        let said = sample()
            .write(Path::new("sftp://anna@nas/srv"))
            .unwrap_err();
        assert!(
            said.starts_with("A report is not written to a server"),
            "{said}"
        );
    }
}
