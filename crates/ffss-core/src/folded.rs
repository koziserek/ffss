//! Files of one folder that have the same name and differ in what
//! follows the last dot, listed as one row: the photo `IMG_1234.JPG`
//! with the raw file `IMG_1234.CR2` and the notes on both in
//! `IMG_1234.xmp`, or `report.tex` with `report.pdf`.
//!
//! - **What is one name.** The name up to its last dot. A file whose
//!   name is the whole name of another file and one more ending belongs
//!   to that file: `IMG_1234.CR2.xmp` is folded with `IMG_1234.CR2`, and
//!   so with all that is named `IMG_1234`. A folder is never folded, and
//!   neither is a file without an ending or one whose name only starts
//!   with a dot (`.bashrc`).
//! - **Which file the row shows** is the leading one: the first ending
//!   of a list the user orders (`jpg` before `dng`, say) that one of the
//!   files has. Where none of them has an ending of the list, the
//!   largest file leads.
//! - **Where the row is** in the list is where its leading file would
//!   be. A filter keeps the row when it keeps any of its files.
//!
//! What is done to a folded row is done to all its files: whoever lists
//! the rows asks [`Folded::with`] for the others.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::list::{Entry, Kind};

/// The endings that lead a row unless the user orders their own: the
/// pictures that every program shows before the raw files of cameras,
/// which are many and lead by being the largest where no picture is.
pub const USUAL_LEAD: &[&str] = &[
    "jpg", "jpeg", "heic", "heif", "jxl", "avif", "png", "tif", "tiff", "dng",
];

/// The rows of a list in which files of one name are folded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folded {
    /// The entries that have a row, as their places among the entries,
    /// in the order of the list.
    pub rows: Vec<usize>,
    /// For each row that stands for more files than its own, the
    /// others, in the order of the list.
    under: HashMap<usize, Vec<usize>>,
    /// The name that each file is folded under which shares it with
    /// another file, folded or opened.
    names: HashMap<usize, String>,
    /// How many rows there would be with nothing folded.
    pub files: usize,
}

impl Folded {
    /// The other files of the row whose own entry is at `row`. None
    /// for a row that stands for itself alone.
    pub fn with(&self, row: usize) -> &[usize] {
        self.under.get(&row).map_or(&[], Vec::as_slice)
    }

    /// The name that the entry at `at` shares with other files: what
    /// to open for its row to list them, and what to close again.
    /// None for a file that is alone with its name.
    pub fn name(&self, at: usize) -> Option<&str> {
        self.names.get(&at).map(String::as_str)
    }

    /// Whether any row stands for more than one file.
    pub fn any(&self) -> bool {
        !self.under.is_empty()
    }
}

/// The name up to its last dot, for a name that has something on both
/// sides of one.
pub fn stem(name: &str) -> Option<&str> {
    let (stem, ending) = name.rsplit_once('.')?;
    // In a list of many folders a name is a path: only its last part
    // counts as the name.
    let last = stem.rsplit(['/', '\\']).next().unwrap_or(stem);
    (!last.is_empty() && !ending.is_empty() && !ending.contains(['/', '\\'])).then_some(stem)
}

/// The name that `name` is folded under, where `is_file` says whether
/// a text is the whole name of a file in the same list.
fn key(name: &str, is_file: impl Fn(&str) -> bool) -> Option<&str> {
    let mut key = stem(name)?;
    // `IMG.CR2.xmp` beside `IMG.CR2` is about that file.
    while is_file(key)
        && let Some(shorter) = stem(key)
    {
        key = shorter;
    }
    Some(key)
}

/// The rows of a list of `entries` with the files of one name folded.
/// `all` are the entries that may be listed, in their order, and
/// `listed` those of them that a filter keeps. `lead` are the endings
/// that lead a row, the first one first, in lower case. A name in
/// `open` is not folded: the user opened that row.
pub fn fold(
    entries: &[Entry],
    all: &[usize],
    listed: &[usize],
    lead: &[String],
    open: &BTreeSet<String>,
) -> Folded {
    let folds = |at: usize| entries[at].kind == Kind::File;
    let names: HashSet<&str> = (all.iter().filter(|at| folds(**at)))
        .map(|at| entries[*at].name.as_str())
        .collect();
    // The files of each name, in the order of the list.
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for at in all.iter().copied().filter(|at| folds(*at)) {
        if let Some(key) = key(&entries[at].name, |name| names.contains(name)) {
            groups.entry(key).or_default().push(at);
        }
    }
    let kept: HashSet<usize> = listed.iter().copied().collect();
    // The leading file of each name with more than one file, and
    // which name each file that does not lead is folded away under.
    let mut under = HashMap::new();
    let mut away = HashSet::new();
    let mut shared = HashMap::new();
    for (key, group) in groups.into_iter().filter(|(_, group)| group.len() > 1) {
        shared.extend(group.iter().map(|at| (*at, key.to_owned())));
        // The user opened this row: its files are listed.
        if open.contains(key) {
            continue;
        }
        let leading = leading(entries, &group, lead);
        let others: Vec<usize> = group.iter().copied().filter(|at| *at != leading).collect();
        away.extend(others.iter().copied());
        // A row that the filter keeps none of is not listed at all.
        if group.iter().any(|at| kept.contains(at)) {
            under.insert(leading, others);
        } else {
            away.insert(leading);
        }
    }
    let rows = (all.iter().copied())
        .filter(|at| !away.contains(at) && (under.contains_key(at) || kept.contains(at)))
        .collect();
    Folded {
        rows,
        under,
        names: shared,
        files: listed.len(),
    }
}

/// The file of `group` that leads: the one with the first ending of
/// `lead` that any has, else the largest, and of files as large the
/// first.
fn leading(entries: &[Entry], group: &[usize], lead: &[String]) -> usize {
    let ending = |at: usize| entries[at].extension();
    for wanted in lead {
        if let Some(at) = group
            .iter()
            .find(|at| ending(**at).as_ref() == Some(wanted))
        {
            return *at;
        }
    }
    let mut largest = group[0];
    for at in &group[1..] {
        if entries[*at].size > entries[largest].size {
            largest = *at;
        }
    }
    largest
}

/// The endings a text names, as the user types them: `jpg, heic dng`
/// or `.JPG;.HEIC`. Each once, in lower case, without its dot.
pub fn lead_of(text: &str) -> Vec<String> {
    let mut lead: Vec<String> = Vec::new();
    for ending in text.split([' ', ',', ';']) {
        let ending = ending.trim().trim_start_matches(['*', '.']).to_lowercase();
        if !ending.is_empty() && !lead.contains(&ending) {
            lead.push(ending);
        }
    }
    lead
}

/// The usual endings as a list of the user's.
pub fn usual_lead() -> Vec<String> {
    USUAL_LEAD
        .iter()
        .map(|ending| (*ending).to_owned())
        .collect()
}

/// The name a file of a folded row gets when the row is renamed: its
/// own ending, or endings, after the new name. `was` is the name of
/// the leading file, `becomes` the name typed for it, and `name` the
/// name of the file. None when `name` does not start as `was` does,
/// which a file of the same row always does.
pub fn renamed(was: &str, becomes: &str, name: &str) -> Option<String> {
    if name == was {
        return Some(becomes.to_owned());
    }
    // The row is named as its leading file is up to the dot at which
    // the two part: `IMG.CR2.xmp` under `IMG.JPG` keeps `.CR2.xmp`.
    let mut old = stem(was)?;
    while !name.starts_with(old) || !name[old.len()..].starts_with('.') {
        old = stem(old)?;
    }
    // What was typed with the ending of the leading file names the
    // row before that ending. Typed with another ending, or with none,
    // that only changes the leading file.
    let new = (becomes.strip_suffix(&was[old.len()..]))
        .or_else(|| stem(becomes))
        .unwrap_or(becomes);
    Some(format!("{new}{}", &name[old.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind, size: u64) -> Entry {
        Entry {
            name: name.into(),
            file_name: name.into(),
            kind,
            link: false,
            size: (kind == Kind::File).then_some(size),
            modified: None,
            names: 1,
            complete: true,
            hidden: name.starts_with('.'),
            program: false,
        }
    }

    fn files(names: &[(&str, u64)]) -> Vec<Entry> {
        (names.iter())
            .map(|(name, size)| entry(name, Kind::File, *size))
            .collect()
    }

    /// The rows of `entries`, all of them listed in the order given,
    /// each as its name and how many more files it stands for.
    fn rows<'a>(entries: &'a [Entry], lead: &[&str], open: &[&str]) -> Vec<(&'a str, usize)> {
        let all: Vec<usize> = (0..entries.len()).collect();
        let lead: Vec<String> = lead.iter().map(|e| (*e).to_owned()).collect();
        let open = open.iter().map(|name| (*name).to_owned()).collect();
        let folded = fold(entries, &all, &all, &lead, &open);
        (folded.rows.iter())
            .map(|at| (entries[*at].name.as_str(), folded.with(*at).len()))
            .collect()
    }

    #[test]
    fn files_of_one_name_are_one_row_led_by_the_ending_asked_for() {
        let entries = files(&[
            ("IMG_1.CR2", 30),
            ("IMG_1.JPG", 8),
            ("IMG_1.xmp", 1),
            ("IMG_2.CR2", 31),
            ("notes.txt", 2),
        ]);
        assert_eq!(
            rows(&entries, &["jpg", "cr2"], &[]),
            [("IMG_1.JPG", 2), ("IMG_2.CR2", 0), ("notes.txt", 0)]
        );
        // Another order of the endings, and the raw file leads, where
        // it is in the list.
        assert_eq!(
            rows(&entries, &["cr2", "jpg"], &[]),
            [("IMG_1.CR2", 2), ("IMG_2.CR2", 0), ("notes.txt", 0)]
        );
        // No ending of the list: the largest file leads.
        assert_eq!(rows(&entries, &["png"], &[])[0], ("IMG_1.CR2", 2));
        // A row that was opened lists its files.
        assert_eq!(rows(&entries, &["jpg"], &["IMG_1"]).len(), 5);
    }

    #[test]
    fn the_others_of_a_row_are_told_in_the_order_of_the_list() {
        let entries = files(&[("a.xmp", 1), ("a.jpg", 5), ("a.dng", 20), ("b.jpg", 5)]);
        let all = [0, 1, 2, 3];
        let folded = fold(&entries, &all, &all, &usual_lead(), &BTreeSet::new());
        assert_eq!(folded.rows, [1, 3]);
        assert_eq!(folded.with(1), [0, 2]);
        assert_eq!(folded.with(3), [0usize; 0]);
        assert!(folded.any());
        assert_eq!(folded.files, 4);
        assert_eq!((folded.name(0), folded.name(3)), (Some("a"), None));
        let alone = fold(&entries[3..], &[0], &[0], &[], &BTreeSet::new());
        assert!(!alone.any());
        // An opened row lists its files, which still say their name.
        let open = BTreeSet::from(["a".to_owned()]);
        let opened = fold(&entries, &all, &all, &usual_lead(), &open);
        assert_eq!(opened.rows, all);
        assert_eq!(opened.name(2), Some("a"));
        assert!(!opened.any());
    }

    #[test]
    fn a_file_named_after_another_file_is_folded_with_it() {
        let entries = files(&[
            ("IMG_1.CR2", 30),
            ("IMG_1.CR2.xmp", 1),
            ("IMG_1.JPG", 8),
            ("archive.tar.gz", 5),
            ("letter.txt.bak", 1),
        ]);
        assert_eq!(
            rows(&entries, &["jpg"], &[]),
            [
                ("IMG_1.JPG", 2),
                ("archive.tar.gz", 0),
                ("letter.txt.bak", 0)
            ]
        );
    }

    #[test]
    fn folders_and_names_without_an_ending_are_never_folded() {
        let mut entries = files(&[
            ("Makefile", 1),
            ("Makefile.am", 2),
            (".bashrc", 1),
            (".profile", 1),
            ("notes.", 1),
            ("notes.txt", 1),
        ]);
        entries.push(entry("trip.d", Kind::Folder, 0));
        entries.push(entry("trip.txt", Kind::File, 1));
        entries.push(entry("pipe.a", Kind::Other, 0));
        entries.push(entry("pipe.b", Kind::Other, 0));
        let all = rows(&entries, &[], &[]);
        assert_eq!(all.len(), entries.len());
        assert!(all.iter().all(|(_, more)| *more == 0));
        assert_eq!(stem("to/anna.d/letter"), None);
        assert_eq!(stem("to/.hidden"), None);
        assert_eq!(stem("to/anna.txt"), Some("to/anna"));
    }

    #[test]
    fn a_filter_keeps_the_row_of_which_it_keeps_a_file() {
        let entries = files(&[("a.dng", 20), ("a.jpg", 5), ("b.dng", 20), ("b.jpg", 5)]);
        let all = [0, 1, 2, 3];
        let lead = lead_of("jpg");
        // Only the raw file of `a` matches: its row is listed, led by
        // the picture all the same.
        let folded = fold(&entries, &all, &[0], &lead, &BTreeSet::new());
        assert_eq!(folded.rows, [1]);
        assert_eq!(folded.with(1), [0]);
        assert_eq!(folded.files, 1);
    }

    #[test]
    fn the_endings_that_lead_are_read_as_they_are_typed() {
        assert_eq!(
            lead_of("jpg, HEIC  .dng;*.cr2,jpg"),
            ["jpg", "heic", "dng", "cr2"]
        );
        assert!(lead_of(" , ").is_empty());
        assert_eq!(usual_lead()[0], "jpg");
    }

    #[test]
    fn each_file_of_a_renamed_row_keeps_its_ending() {
        let to = |name| renamed("IMG_1.JPG", "beach.JPG", name);
        assert_eq!(to("IMG_1.JPG").as_deref(), Some("beach.JPG"));
        assert_eq!(to("IMG_1.CR2").as_deref(), Some("beach.CR2"));
        assert_eq!(to("IMG_1.CR2.xmp").as_deref(), Some("beach.CR2.xmp"));
        assert_eq!(to("other.CR2"), None);
        // A name typed with another ending changes the leading file's
        // ending, and only that.
        let to = |name| renamed("IMG_1.JPG", "beach.jpeg", name);
        assert_eq!(to("IMG_1.JPG").as_deref(), Some("beach.jpeg"));
        assert_eq!(to("IMG_1.xmp").as_deref(), Some("beach.xmp"));
        // And one typed without any names them all.
        let to = |name| renamed("IMG_1.JPG", "beach", name);
        assert_eq!(to("IMG_1.xmp").as_deref(), Some("beach.xmp"));
        // The leading file is itself named after another one.
        let to = |name| renamed("a.CR2.xmp", "b.CR2.xmp", name);
        assert_eq!(to("a.CR2").as_deref(), Some("b.CR2"));
        assert_eq!(to("a.CR2.xmp").as_deref(), Some("b.CR2.xmp"));
        assert_eq!(to("a.JPG").as_deref(), Some("b.JPG"));
    }
}
