//! A table that says something about files by their kind: the program
//! that opens them, or the colour their names are shown in.
//!
//! The user writes the table, a [`Rule`] for each row. A row names kinds
//! of file and has a value, which is only text here: whoever asks knows
//! what it means. The kinds of a row are written with `;` between them,
//! and each is one of these:
//!
//! - a pattern for the name, with `*` for any run of characters and `?`
//!   for one: `*.jpg`, `img_????.*`, `Makefile*`;
//! - a word without either, which is the end of a name after a dot, or
//!   the whole name: `jpg` and `.jpg` are every name that ends in
//!   `.jpg`, `tar.gz` every one that ends in `.tar.gz`, and `Makefile`
//!   the file of that name;
//! - a type as the desktops of Linux name it, known by its `/`:
//!   `image/png`, or `image/*` for every type of picture, and
//!   `inode/directory` for a folder.
//!
//! The case of letters never counts. The rows are asked in their order
//! and the first that names the file says the value, so a row for
//! `*.svg` goes above one for `image/*`.
//!
//! A type is what [`crate::mime`] says: a Python file is `text/x-python`
//! and so also `text/plain`, and a row for either names it. `text/*` is
//! for what is a text type itself. Where no desktop has tables of types
//! (macOS, Windows), the type comes from the end of the name alone
//! ([`mime::usual`]), so the rows for types still work there for the
//! kinds of file that are common.
//!
//! A [`Table`] is the rows made ready to be asked. [`Table::of_name`]
//! never asks the disk and is for a list that is drawn;
//! [`Table::of_file`] may read the start of the file and is called on a
//! thread.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::mime::{self, Types};
use crate::pattern::Pattern;

/// One row as the user wrote it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// The kinds of file the row is for: see the module.
    pub kinds: String,
    /// What the row says about them.
    pub value: String,
}

impl Rule {
    pub fn new(kinds: &str, value: &str) -> Rule {
        Rule {
            kinds: kinds.to_owned(),
            value: value.to_owned(),
        }
    }
}

/// One of the kinds a row names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// A type, in lower case.
    Type(String),
    /// Every type that starts so: `image/` of `image/*`.
    Types(String),
    /// A name of this shape.
    Shape(Pattern),
    /// A name that is this or ends in a dot and this, in lower case.
    Word(String),
}

impl Kind {
    fn new(text: &str) -> Kind {
        let text = text.to_lowercase();
        if text.contains('/') {
            return match text.strip_suffix('*') {
                Some(start) if start.ends_with('/') => Kind::Types(start.to_owned()),
                _ => Kind::Type(text),
            };
        }
        match text.contains(['*', '?']) {
            true => Kind::Shape(Pattern::new(&text)),
            false => Kind::Word(text.trim_start_matches('.').to_owned()),
        }
    }

    /// Whether a type decides it.
    fn is_type(&self) -> bool {
        matches!(self, Kind::Type(_) | Kind::Types(_))
    }

    /// Whether the name `name`, in lower case, is of this kind. A type
    /// is not asked here.
    fn names(&self, name: &str) -> bool {
        match self {
            Kind::Shape(shape) => shape.matches(name),
            Kind::Word(word) => {
                name == word
                    || (name.strip_suffix(word.as_str())).is_some_and(|start| start.ends_with('.'))
            }
            Kind::Type(_) | Kind::Types(_) => false,
        }
    }

    /// Whether a file whose types are `line`, the nearest first, is of
    /// this kind.
    fn is(&self, line: &[String]) -> bool {
        match self {
            Kind::Type(mime) => line.iter().any(|l| l == mime),
            Kind::Types(start) => line.first().is_some_and(|l| l.starts_with(start)),
            Kind::Shape(_) | Kind::Word(_) => false,
        }
    }
}

/// A row that says something.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    kinds: Vec<Kind>,
    value: String,
    /// Which of the user's rows it is, counted from 0.
    at: usize,
}

/// What a table says about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found<'a> {
    pub value: &'a str,
    /// The row that said it, counted from 0 among the rows the table
    /// was made of.
    pub row: usize,
}

/// The rows of a table, ready to be asked. See the module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    rows: Vec<Row>,
}

impl Table {
    /// The table of `rules`. A row that names no kind or has no value
    /// says nothing and is left out: it is one the user is still
    /// writing.
    pub fn new(rules: &[Rule]) -> Table {
        let rows = (rules.iter().enumerate())
            .filter_map(|(at, rule)| {
                let kinds: Vec<Kind> = (rule.kinds.split(';'))
                    .map(str::trim)
                    .filter(|kind| !kind.is_empty())
                    .map(Kind::new)
                    .collect();
                let value = rule.value.trim();
                (!kinds.is_empty() && !value.is_empty()).then(|| Row {
                    kinds,
                    value: value.to_owned(),
                    at,
                })
            })
            .collect();
        Table { rows }
    }

    /// Whether no row says anything.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The values of the rows that say something.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(|row| row.value.as_str())
    }

    /// Whether a row names a type, so that the types of files have to
    /// be known.
    pub fn asks_type(&self) -> bool {
        (self.rows.iter()).any(|row| row.kinds.iter().any(Kind::is_type))
    }

    /// What the first row says that is for the file called `name`.
    /// `line` gives the types of the file, the nearest first, and is
    /// asked once, and only when a row that names a type is come to.
    pub fn find(&self, name: &str, line: impl FnOnce() -> Vec<String>) -> Option<Found<'_>> {
        let name = name.to_lowercase();
        let mut line = Some(line);
        let mut types: Option<Vec<String>> = None;
        self.rows
            .iter()
            .find(|row| {
                row.kinds.iter().any(|kind| match kind.is_type() {
                    false => kind.names(&name),
                    true => {
                        if let Some(line) = line.take() {
                            types = Some(line());
                        }
                        types.as_deref().is_some_and(|line| kind.is(line))
                    }
                })
            })
            .map(|row| Found {
                value: &row.value,
                row: row.at,
            })
    }

    /// What the table says about an entry of a list, by its name alone
    /// and by whether it is a folder. The disk is not asked: a file
    /// whose name says no type is of the unknown one.
    pub fn of_name(&self, name: &str, folder: bool, types: &Types) -> Option<Found<'_>> {
        self.find(name, || match folder {
            true => vec![mime::FOLDER.to_owned()],
            false => types.line(type_of_name(name, types).unwrap_or(mime::UNKNOWN)),
        })
    }

    /// What the table says about the file at `path`. This may ask the
    /// disk: the type of a file whose name says none is read from its
    /// first bytes.
    pub fn of_file(&self, path: &Path, types: &Types) -> Option<Found<'_>> {
        let name = path.file_name()?.to_string_lossy();
        self.find(&name, || {
            let named = type_of_name(&name, types).map(str::to_owned);
            let folder = || path.is_dir().then(|| mime::FOLDER.to_owned());
            // A folder may be called `notes.txt`.
            let mime = (folder().or(named)).unwrap_or_else(|| types.of(path));
            types.line(&mime)
        })
    }
}

/// The type that `name` says: what the desktop's tables know of it, or
/// else what its end is known for everywhere.
fn type_of_name<'a>(name: &str, types: &'a Types) -> Option<&'a str> {
    types.of_name(name).or_else(|| mime::usual(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[(&str, &str)]) -> Table {
        let rules: Vec<Rule> = (rows.iter().map(|(k, v)| Rule::new(k, v))).collect();
        Table::new(&rules)
    }

    /// What `table` says about the name, on a machine without a desktop.
    fn says<'a>(table: &'a Table, name: &str) -> Option<&'a str> {
        (table.of_name(name, false, &Types::default())).map(|found| found.value)
    }

    #[test]
    fn a_pattern_is_held_against_the_whole_name() {
        let t = table(&[("*.jpg; img_????.*", "viewer")]);
        assert_eq!(says(&t, "beach.JPG"), Some("viewer"));
        assert_eq!(says(&t, "img_0001.png"), Some("viewer"));
        assert_eq!(says(&t, "beach.jpg.txt"), None);
        assert_eq!(says(&t, "img_1.png"), None);
    }

    #[test]
    fn a_word_is_the_end_of_a_name_or_all_of_it() {
        let t = table(&[("jpg; .PNG; tar.gz; Makefile", "x")]);
        for name in ["a.jpg", "a.png", "b.tar.gz", "makefile", "old.Makefile"] {
            assert_eq!(says(&t, name), Some("x"), "{name}");
        }
        // Not a name that only has the word in it.
        for name in ["jpg.txt", "ajpg", "a.jpeg", "Makefile.am", "star.gz"] {
            assert_eq!(says(&t, name), None, "{name}");
        }
        assert_eq!(says(&t, "jpg"), Some("x"));
    }

    #[test]
    fn the_first_row_that_fits_says_the_value() {
        let t = table(&[
            ("*.svg", "inkscape"),
            ("image/*", "viewer"),
            ("*", "editor"),
        ]);
        assert_eq!(says(&t, "logo.svg"), Some("inkscape"));
        assert_eq!(says(&t, "photo.png"), Some("viewer"));
        assert_eq!(says(&t, "notes"), Some("editor"));
        assert_eq!(
            t.of_name("photo.png", false, &Types::default())
                .unwrap()
                .row,
            1
        );
    }

    #[test]
    fn a_row_still_being_written_says_nothing() {
        let t = table(&[
            ("", "gimp"),
            ("*.png", "  "),
            (" ; ", "x"),
            ("*.png", "gimp"),
        ]);
        let found = t.of_name("a.png", false, &Types::default()).unwrap();
        assert_eq!((found.value, found.row), ("gimp", 3));
        assert!(table(&[("", "gimp"), ("*.png", "")]).is_empty());
    }

    #[test]
    fn a_type_names_the_files_that_are_of_it() {
        let t = table(&[("text/x-python", "ide"), ("text/plain", "editor")]);
        assert!(t.asks_type());
        assert_eq!(says(&t, "run.py"), Some("ide"));
        // A text type is plain text too.
        assert_eq!(says(&t, "page.html"), Some("editor"));
        assert_eq!(says(&t, "photo.png"), None);
        // Every type of a group, but only what is of the group itself.
        let t = table(&[("TEXT/*", "editor"), ("application/*", "other")]);
        assert_eq!(says(&t, "page.html"), Some("editor"));
        assert_eq!(says(&t, "book.pdf"), Some("other"));
        assert_eq!(says(&t, "photo.png"), None);
    }

    #[test]
    fn a_folder_is_of_the_type_of_folders_whatever_its_name() {
        let t = table(&[("inode/directory", "blue"), ("image/*", "green")]);
        let types = Types::default();
        assert_eq!(t.of_name("photos.png", true, &types).unwrap().value, "blue");
        assert_eq!(
            t.of_name("photos.png", false, &types).unwrap().value,
            "green"
        );
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("photos.png")).unwrap();
        std::fs::write(dir.path().join("beach.png"), [0u8; 4]).unwrap();
        let of = |name: &str| (t.of_file(&dir.path().join(name), &types)).map(|f| f.value);
        assert_eq!(of("photos.png"), Some("blue"));
        assert_eq!(of("beach.png"), Some("green"));
    }

    #[test]
    fn the_types_are_not_asked_for_when_a_name_decides() {
        let t = table(&[("*.png", "viewer"), ("text/plain", "editor")]);
        let found = t.find("a.png", || panic!("the type was asked for"));
        assert_eq!(found.unwrap().value, "viewer");
        assert!(!table(&[("*.png", "viewer")]).asks_type());
    }

    #[test]
    fn a_file_whose_name_says_nothing_is_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("README"), "Read me first.\n").unwrap();
        std::fs::write(dir.path().join("blob"), [0u8, 159, 146, 150]).unwrap();
        let t = table(&[("text/plain", "editor")]);
        let types = Types::default();
        let of = |name: &str| (t.of_file(&dir.path().join(name), &types)).map(|f| f.value);
        assert_eq!(of("README"), Some("editor"));
        assert_eq!(of("blob"), None);
        // A list does not read it.
        assert_eq!(says(&t, "README"), None);
    }

    #[test]
    fn the_tables_of_a_desktop_say_the_type_before_the_usual_ends() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("globs2"),
            "50:application/x-krita:*.kra\n50:text/x-notes:*.txt\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("subclasses"),
            "application/x-krita image/x-layers\n",
        )
        .unwrap();
        let types = Types::read(&[dir.path().to_owned()]);
        let t = table(&[("image/x-layers", "krita"), ("text/x-notes", "notes")]);
        assert_eq!(t.of_name("a.kra", false, &types).unwrap().value, "krita");
        assert_eq!(t.of_name("a.txt", false, &types).unwrap().value, "notes");
    }
}
