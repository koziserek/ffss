//! The folders the user goes to, ranked by how often and how lately:
//! a folder shown many times today comes before one shown more often a
//! month ago. A jump to a folder names a few letters of its path, and
//! the best of the folders that have them goes first.
//!
//! Each visit adds one to a folder's count. Its rank is the count
//! weighed by how long ago the last visit was: four times within the
//! hour, twice within the day, half within the week, a quarter after.
//! When the counts add up to more than [`MOST`], each is made smaller,
//! and the folders whose count falls under one are forgotten, so that
//! the list stays short and what is not gone to any more leaves it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How many visits all folders together count, at most.
const MOST: f64 = 5_000.0;

/// How often and how lately one folder was shown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub count: f64,
    /// When it was shown last, in seconds since 1970.
    pub last: u64,
}

/// The folders the user went to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Visits(HashMap<PathBuf, Visit>);

impl Visits {
    /// Notes that `dir` was shown at `now`, in seconds since 1970.
    pub fn visit(&mut self, dir: &Path, now: u64) {
        let visit = self.0.entry(dir.to_owned()).or_insert(Visit {
            count: 0.0,
            last: now,
        });
        visit.count += 1.0;
        visit.last = now;
        let total: f64 = self.0.values().map(|v| v.count).sum();
        if total > MOST {
            for visit in self.0.values_mut() {
                visit.count *= 0.9;
            }
            self.0.retain(|_, v| v.count >= 1.0);
        }
    }

    /// Forgets `dir`: one that is not there any more.
    pub fn forget(&mut self, dir: &Path) {
        self.0.remove(dir);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The rank of a visit at `now`.
    fn rank(visit: &Visit, now: u64) -> f64 {
        let age = now.saturating_sub(visit.last);
        let weight = match age {
            a if a < 3_600 => 4.0,
            a if a < 86_400 => 2.0,
            a if a < 7 * 86_400 => 0.5,
            _ => 0.25,
        };
        visit.count * weight
    }

    /// Every folder, the best first.
    pub fn ranked(&self, now: u64) -> Vec<(PathBuf, f64)> {
        let mut all: Vec<(PathBuf, f64)> = (self.0.iter())
            .map(|(dir, visit)| (dir.clone(), Self::rank(visit, now)))
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        all
    }

    /// The folders whose path has each of `words` in it, in that order
    /// and whatever the case, the last one in the folder's own name; the
    /// best first.
    pub fn matching(&self, words: &str, now: u64) -> Vec<PathBuf> {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        (self.ranked(now).into_iter())
            .filter(|(dir, _)| fits(dir, &words))
            .map(|(dir, _)| dir)
            .collect()
    }
}

/// Whether `dir` has `words` in its path in their order, the last in
/// its own name.
fn fits(dir: &Path, words: &[String]) -> bool {
    let path = dir.to_string_lossy().to_lowercase();
    let mut from = 0;
    for word in words {
        match path[from..].find(word.as_str()) {
            Some(at) => from += at + word.len(),
            None => return false,
        }
    }
    let name = (dir.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    words.last().is_none_or(|last| name.contains(last.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    #[test]
    fn ranks_by_how_often_and_how_lately() {
        let mut v = Visits::default();
        let now = 100 * DAY;
        for _ in 0..6 {
            v.visit(Path::new("/home/anna/old"), now - 30 * DAY);
        }
        v.visit(Path::new("/home/anna/today"), now - 60);
        v.visit(Path::new("/home/anna/today"), now - 30);
        // 2 × 4 = 8 against 6 × 0.25 = 1.5.
        let ranked = v.ranked(now);
        assert_eq!(ranked[0].0, Path::new("/home/anna/today"));
        assert_eq!(ranked[0].1, 8.0);
        assert_eq!(ranked[1].1, 1.5);
    }

    #[test]
    fn words_are_found_in_order_and_the_last_in_the_name() {
        let mut v = Visits::default();
        for dir in [
            "/home/anna/projects/ffss",
            "/home/anna/ffss-notes/old",
            "/srv/films",
        ] {
            v.visit(Path::new(dir), 0);
        }
        assert_eq!(
            v.matching("ffss", 0),
            [Path::new("/home/anna/projects/ffss")]
        );
        assert_eq!(
            v.matching("anna OLD", 0),
            [Path::new("/home/anna/ffss-notes/old")]
        );
        assert!(v.matching("films anna", 0).is_empty());
        assert_eq!(v.matching("", 0).len(), 3);
        v.forget(Path::new("/srv/films"));
        assert_eq!(v.matching("", 0).len(), 2);
    }

    #[test]
    fn the_counts_stay_within_bounds() {
        let mut v = Visits::default();
        v.visit(Path::new("/once"), 0);
        for _ in 0..6_000 {
            v.visit(Path::new("/often"), 0);
        }
        let total: f64 = v.0.values().map(|v| v.count).sum();
        assert!(total <= MOST + 1.0, "{total}");
        assert!(v.matching("once", 0).is_empty());
    }
}
