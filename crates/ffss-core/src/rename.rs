//! New names for many files at once, by a rule: a text or a regular
//! expression replaced, the case of the letters changed, and marks in
//! the new text that stand for a number, the old name, its ending, the
//! folder and the date of each file. Or the names written one to a line,
//! as in a text editor.
//!
//! | Mark | Stands for |
//! | --- | --- |
//! | `{n}` | A number that counts the files, as the rule says it starts, steps and is padded |
//! | `{name}` | The old name without its ending |
//! | `{ext}` | The ending, without its dot |
//! | `{parent}` | The name of the folder the file is in |
//! | `{date}` | When it was changed: `2026-12-03` |
//! | `{time}` | At what time: `14-05-09` |
//!
//! What is found is replaced in the name without its ending, unless the
//! rule says the ending too. A regular expression's groups are `$1`,
//! `$2` and on in the new text. The renaming itself is a job of
//! [`crate::ops`] (`Job::RenameMany`), so it can be undone.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What happens to the case of the letters of a new name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
    /// The first letter of each word large, the others small.
    Title,
}

impl Case {
    pub const ALL: [Case; 4] = [Case::Keep, Case::Lower, Case::Upper, Case::Title];

    pub fn label(self) -> &'static str {
        match self {
            Case::Keep => "As it is",
            Case::Lower => "all small",
            Case::Upper => "ALL LARGE",
            Case::Title => "Each Word Large",
        }
    }

    fn apply(self, text: &str) -> String {
        match self {
            Case::Keep => text.to_owned(),
            Case::Lower => text.to_lowercase(),
            Case::Upper => text.to_uppercase(),
            Case::Title => {
                let mut out = String::new();
                let mut start = true;
                for c in text.chars() {
                    match start {
                        true => out.extend(c.to_uppercase()),
                        false => out.extend(c.to_lowercase()),
                    }
                    start = !c.is_alphanumeric() && c != '\'';
                }
                out
            }
        }
    }
}

/// How the new names are made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// What is looked for. Empty: the whole name without its ending is
    /// replaced.
    pub find: String,
    /// What takes its place, with the marks above in it.
    pub with: String,
    /// `find` is a regular expression.
    pub regex: bool,
    /// Large and small letters are the same to `find`.
    pub any_case: bool,
    /// What is found is replaced in the ending too.
    pub ending_too: bool,
    pub case: Case,
    /// The first number of `{n}`, and what is added for each file.
    pub start: i64,
    pub step: i64,
    /// How many digits `{n}` has at least. 0: as many as the last
    /// number has.
    pub digits: usize,
}

impl Default for Rule {
    fn default() -> Rule {
        Rule {
            find: String::new(),
            with: String::new(),
            regex: false,
            any_case: false,
            ending_too: false,
            case: Case::Keep,
            start: 1,
            step: 1,
            digits: 0,
        }
    }
}

/// A name split at the dot of its ending. A name that starts with its
/// only dot has no ending: `.bashrc`.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => (&name[..at], &name[at + 1..]),
        _ => (name, ""),
    }
}

/// The name of the last part of `path`, as text.
fn name_of(path: &Path) -> String {
    (path.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The new name of each of `paths` by `rule`, beside its path. `dates`
/// are when each was changed, where that is known, in the same order.
/// A regular expression that is not one says why.
pub fn names(
    paths: &[PathBuf],
    dates: &[Option<SystemTime>],
    rule: &Rule,
) -> Result<Vec<(PathBuf, String)>, String> {
    let pattern = match (rule.find.is_empty(), rule.regex) {
        (true, _) => None,
        (false, true) => Some(rule.find.clone()),
        (false, false) => Some(regex::escape(&rule.find)),
    };
    let found = match pattern {
        None => None,
        Some(pattern) => Some(
            regex::RegexBuilder::new(&pattern)
                .case_insensitive(rule.any_case)
                .build()
                .map_err(|e| format!("Find is not a regular expression: {e}"))?,
        ),
    };
    let last = rule.start + rule.step * (paths.len() as i64 - 1).max(0);
    let digits = match rule.digits {
        0 => last
            .unsigned_abs()
            .to_string()
            .len()
            .max(rule.start.unsigned_abs().to_string().len()),
        n => n,
    };
    let mut out = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let old = name_of(path);
        let (stem, ext) = split(&old);
        let number = rule.start + rule.step * i as i64;
        let date = dates.get(i).copied().flatten();
        let local = date.map(chrono::DateTime::<chrono::Local>::from);
        let parent = (path.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let with = marks(&rule.with, |mark| match mark {
            "n" => Some(match number < 0 {
                true => format!("-{:0digits$}", number.unsigned_abs()),
                false => format!("{number:0digits$}"),
            }),
            "name" => Some(stem.to_owned()),
            "ext" => Some(ext.to_owned()),
            "parent" => Some(parent.clone()),
            "date" => Some(
                local
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_default(),
            ),
            "time" => Some(
                local
                    .map(|d| d.format("%H-%M-%S").to_string())
                    .unwrap_or_default(),
            ),
            _ => None,
        });
        let dot = |stem: String| match ext {
            "" => stem,
            ext => format!("{stem}.{ext}"),
        };
        let name = match &found {
            None => dot(rule.case.apply(&with)),
            Some(found) if rule.ending_too => {
                rule.case.apply(&found.replace_all(&old, with.as_str()))
            }
            Some(found) => dot(rule.case.apply(&found.replace_all(stem, with.as_str()))),
        };
        out.push((path.clone(), name));
    }
    Ok(out)
}

/// `text` with each `{mark}` that `of` knows replaced. A mark it does
/// not know stays as it is.
fn marks(text: &str, of: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => match of(&after[..close]) {
                Some(value) => {
                    out.push_str(&value);
                    rest = &after[close + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            },
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The names of `paths` one to a line, as they are written to be
/// changed by hand.
pub fn as_lines(paths: &[PathBuf]) -> String {
    let names: Vec<String> = paths.iter().map(|p| name_of(p)).collect();
    names.join("\n")
}

/// The new names written one to a line, each beside its path in the
/// same order. There have to be as many lines as paths.
pub fn from_lines(paths: &[PathBuf], text: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let lines: Vec<&str> = text.lines().collect();
    // A last line left empty is not a name.
    let lines = match lines.as_slice() {
        [many @ .., ""] if many.len() == paths.len() => many.to_vec(),
        _ => lines,
    };
    if lines.len() != paths.len() {
        return Err(format!(
            "There are {} lines for {} names: write one name on each line",
            lines.len(),
            paths.len()
        ));
    }
    Ok((paths.iter().cloned())
        .zip(lines.into_iter().map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|n| Path::new("/photos/rome").join(n))
            .collect()
    }

    fn named(paths: &[PathBuf], rule: &Rule) -> Vec<String> {
        let dates = vec![None; paths.len()];
        let names = names(paths, &dates, rule).unwrap();
        names.into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn replaces_a_text_in_the_name_and_not_its_ending() {
        let p = paths(&["IMG_1.JPG", "img_2.jpg", "jpg.txt"]);
        let rule = Rule {
            find: "img".into(),
            with: "rome".into(),
            any_case: true,
            ..Rule::default()
        };
        assert_eq!(named(&p, &rule), ["rome_1.JPG", "rome_2.jpg", "jpg.txt"]);
        let rule = Rule {
            find: "jpg".into(),
            with: "jpeg".into(),
            any_case: true,
            ending_too: true,
            case: Case::Lower,
            ..Rule::default()
        };
        assert_eq!(named(&p, &rule), ["img_1.jpeg", "img_2.jpeg", "jpeg.txt"]);
    }

    #[test]
    fn a_regular_expression_has_groups() {
        let p = paths(&["2026-12-03 beach.jpg", "2025-01-09 snow.jpg"]);
        let rule = Rule {
            find: r"(\d+)-(\d+)-(\d+) (.*)".into(),
            with: "$4 $3.$2.$1".into(),
            regex: true,
            ..Rule::default()
        };
        assert_eq!(
            named(&p, &rule),
            ["beach 03.12.2026.jpg", "snow 09.01.2025.jpg"]
        );
        let wrong = Rule {
            find: "(".into(),
            regex: true,
            ..Rule::default()
        };
        assert!(names(&p, &[], &wrong).is_err());
        // Not a regular expression, a ( is a (.
        let plain = Rule {
            find: "(".into(),
            with: "[".into(),
            ..Rule::default()
        };
        assert_eq!(named(&paths(&["a(1).txt"]), &plain), ["a[1).txt"]);
    }

    #[test]
    fn marks_number_and_name_the_files() {
        let p = paths(&["a.jpg", "b.jpg", "c.png"]);
        let rule = Rule {
            with: "{parent}-{n}-{name}.{ext}".into(),
            start: 8,
            step: 2,
            ..Rule::default()
        };
        // 8, 10, 12: as many digits as the last one has.
        assert_eq!(
            named(&p, &rule),
            [
                "rome-08-a.jpg.jpg",
                "rome-10-b.jpg.jpg",
                "rome-12-c.png.png"
            ]
        );
        let rule = Rule {
            with: "{n}".into(),
            digits: 4,
            ..Rule::default()
        };
        assert_eq!(named(&p, &rule), ["0001.jpg", "0002.jpg", "0003.png"]);
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 3)
            .unwrap()
            .and_hms_opt(14, 5, 9)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap();
        let rule = Rule {
            with: "{date} {time} {what}".into(),
            ..Rule::default()
        };
        let names = names(&p[..1], &[Some(date.into())], &rule).unwrap();
        assert_eq!(names[0].1, "2026-12-03 14-05-09 {what}.jpg");
    }

    #[test]
    fn changes_the_case() {
        let p = paths(&["my HOLIDAY photo.JPG"]);
        let rule = |case| Rule {
            find: "x".into(),
            case,
            ..Rule::default()
        };
        assert_eq!(named(&p, &rule(Case::Title)), ["My Holiday Photo.JPG"]);
        assert_eq!(named(&p, &rule(Case::Upper)), ["MY HOLIDAY PHOTO.JPG"]);
        assert_eq!(named(&p, &rule(Case::Lower)), ["my holiday photo.JPG"]);
    }

    #[test]
    fn names_one_to_a_line() {
        let p = paths(&["a.jpg", "b.jpg"]);
        assert_eq!(as_lines(&p), "a.jpg\nb.jpg");
        let names = from_lines(&p, "first.jpg\nsecond.jpg\n").unwrap();
        assert_eq!(names[1], (p[1].clone(), "second.jpg".into()));
        assert!(from_lines(&p, "one.jpg").is_err());
    }
}
