//! The kinds of pane ffss has and what each one shows. Any pane can be
//! switched to any other kind from its header.
//!
//! A Files pane lists one folder, and each has its own, so two of them
//! side by side are the two panes of a commander. The Parent, Preview and
//! Places panes follow the Files pane that was used last: put Parent on
//! its left and Preview on its right, and they are the three columns of
//! ranger. The Tasks pane lists what is being copied, moved or deleted,
//! and how each of those ended. The History pane draws the changes to
//! files as a tree, to go back to any of them: see `history.rs`. The
//! Terminal pane is a shell: see
//! `terminal.rs`. The Trash pane lists what is in the trash of the
//! system, to put back where it was or to delete for good. The Places
//! pane says how much room each disk has left, and ejects one. The Space
//! pane draws what takes the room in a folder: see `space.rs`.
//!
//! Each Parent, Preview, Places or Space pane can be locked to one Files pane
//! instead ([`Link`]), from the 🔗 button of its header: beside two Files
//! panes, each can then have a Preview of its own. The lock is saved with
//! the layout. When the Files pane it names is closed, the pane follows
//! the one last used again, and the status line says so.
//!
//! A picture in a Preview pane is zoomed and moved with the wheel, the
//! fingers and the mouse, and a Preview pane can be anchored to another
//! one, from the ⚓ button of its header, so that both show their
//! pictures at the same zoom and place: see `picture.rs`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use egui::{RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_tiles::TileId;
use ffss_core::preview::Preview;
use ffss_core::preview::markdown::Target;
use ffss_core::{Entry, Kind as EntryKind, Listing, Sort, list, places, size};
use ffss_ui::fonts;
use ffss_ui::pane::{self, Kind as _};
use ffss_ui::shell::{Head, Host, Shell, ShellCmd};
use serde::{Deserialize, Serialize};

use crate::commands::Cmd;
use crate::files;
use crate::picture::{Drawn, Room, Turn, View, Zoom};
use crate::space::SpacePane;
use crate::state::{Action, AppState, Folder, Select, Shown, Task};
use crate::tags;
use crate::terminal::TerminalPane;
use crate::vim;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaneKind {
    Files,
    Parent,
    Preview,
    Places,
    Tasks,
    Messages,
    History,
    Terminal,
    Search,
    Trash,
    Space,
    Compare,
}

impl pane::Kind for PaneKind {
    fn all() -> &'static [PaneKind] {
        &[
            PaneKind::Files,
            PaneKind::Parent,
            PaneKind::Preview,
            PaneKind::Places,
            PaneKind::Tasks,
            PaneKind::Messages,
            PaneKind::History,
            PaneKind::Terminal,
            PaneKind::Search,
            PaneKind::Trash,
            PaneKind::Space,
            PaneKind::Compare,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            PaneKind::Files => "Files",
            PaneKind::Parent => "Parent folder",
            PaneKind::Preview => "Preview",
            PaneKind::Places => "Places",
            PaneKind::Tasks => "Tasks",
            PaneKind::Messages => "Messages",
            PaneKind::History => "History",
            PaneKind::Terminal => "Terminal",
            PaneKind::Search => "Search",
            PaneKind::Trash => "Trash",
            PaneKind::Space => "Space",
            PaneKind::Compare => "Compare",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            PaneKind::Files => "📁",
            PaneKind::Parent => "⬆",
            PaneKind::Preview => "👁",
            PaneKind::Places => "📌",
            PaneKind::Tasks => "⏳",
            PaneKind::Messages => "📜",
            PaneKind::History => "⟲",
            PaneKind::Terminal => "🖳",
            PaneKind::Search => "🔍",
            PaneKind::Trash => "🗑",
            PaneKind::Space => "◔",
            PaneKind::Compare => "↔",
        }
    }
}

/// What is selected in a Trash pane: the things, as the system knows
/// them. It is not kept between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrashPane {
    #[serde(skip)]
    selected: BTreeSet<std::ffi::OsString>,
}

/// What a Search pane looks for, and what it found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchPane {
    /// What is asked of a name: words, patterns and limits, as
    /// `ffss_core::index::Query` reads them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The text a file must have inside it. Empty when files are not
    /// read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inside: String,
    /// Whether files are read for that text. It is asked for with a
    /// tick, since reading files is much slower than looking through
    /// the names, and the box for the text is there only then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read: bool,
    /// Whether both texts are regular expressions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub regex: bool,
    /// The limits picked from the lists, each as it would be typed
    /// (`type:picture`), or empty: the kind, the size and the date.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub size: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub date: String,
    /// Whether it looks through all disks, or only the home folder.
    /// None while it goes by the user's usual choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<bool>,
    /// What the table of what was found is ordered by. None leaves it
    /// in the order it was found in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SearchSort>,
    /// What was found for what was asked in the tables as they were
    /// then.
    #[serde(skip)]
    found: Option<std::sync::Arc<SearchFound>>,
    /// The order what was found is shown in.
    #[serde(skip)]
    ordered: Option<SearchOrdered>,
}

/// A column of the table of what was found that it can be ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchBy {
    Name,
    /// The folder a file is in, and the name within a folder.
    Folder,
    Size,
    Changed,
}

/// The order of the table of what was found: what by, and which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSort {
    pub by: SearchBy,
    #[serde(default)]
    pub descending: bool,
}

/// The rows of what was found in the order they are shown in, kept
/// until what was found or the order changes.
#[derive(Debug, Clone)]
struct SearchOrdered {
    of: std::sync::Arc<SearchFound>,
    sort: Option<SearchSort>,
    rows: std::sync::Arc<Vec<u32>>,
}

impl PartialEq for SearchOrdered {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.of, &other.of) && self.sort == other.sort
    }
}

/// The rows of `hits` in the order `sort` asks for. Names and folders
/// are ordered as the Files pane orders names, and what is the same in
/// the column stays in the order it was found in. Folders, which have no
/// size here, are the smallest.
fn search_order(hits: &[SearchHit], sort: Option<SearchSort>) -> Vec<u32> {
    fn by<K: Ord>(hits: &[SearchHit], descending: bool, key: impl Fn(&SearchHit) -> K) -> Vec<u32> {
        let mut rows: Vec<(K, u32)> = (hits.iter().zip(0..))
            .map(|(hit, row)| (key(hit), row))
            .collect();
        rows.sort_by(|a, b| match descending {
            false => a.0.cmp(&b.0),
            true => b.0.cmp(&a.0),
        });
        rows.into_iter().map(|(_, row)| row).collect()
    }
    let Some(sort) = sort else {
        return (0..hits.len() as u32).collect();
    };
    let down = sort.descending;
    match sort.by {
        SearchBy::Name => by(hits, down, |hit| list::name_key(&hit.name)),
        SearchBy::Folder => by(hits, down, |hit| {
            (list::name_key(&hit.within), list::name_key(&hit.name))
        }),
        SearchBy::Size => by(hits, down, |hit| (!hit.folder).then_some(hit.size)),
        SearchBy::Changed => by(hits, down, |hit| hit.modified),
    }
}

impl SearchPane {
    /// Whether it looks through all disks, where `usual` is the user's
    /// usual choice.
    pub fn all(&self, usual: bool) -> bool {
        self.all.unwrap_or(usual)
    }

    /// Looks through the other of the two: all disks, or the home folder.
    pub fn switch(&mut self, usual: bool) {
        let all = !self.all(usual);
        // Back at the usual choice, it follows it again.
        self.all = (all != usual).then_some(all);
    }
}

/// The kinds a search can be limited to, as the list shows them and as
/// they are typed.
const SEARCH_KINDS: &[(&str, &str)] = &[
    ("Any kind", ""),
    ("Folders", "type:folder"),
    ("Files", "type:file"),
    ("Pictures", "type:picture"),
    ("Videos", "type:video"),
    ("Music and sound", "type:audio"),
    ("Documents", "type:document"),
    ("Archives", "type:archive"),
    ("Code", "type:code"),
];

const SEARCH_SIZES: &[(&str, &str)] = &[
    ("Any size", ""),
    ("Empty", "size:empty"),
    ("Under 100 kB", "size:<100kb"),
    ("100 kB to 10 MB", "size:100kb..10mb"),
    ("10 MB to 1 GB", "size:10mb..1gb"),
    ("Over 1 GB", "size:>1gb"),
];

const SEARCH_DATES: &[(&str, &str)] = &[
    ("Any time", ""),
    ("Today", "date:today"),
    ("Yesterday", "date:yesterday"),
    ("Last 7 days", "date:7d"),
    ("Last 30 days", "date:30d"),
    ("Last 365 days", "date:365d"),
    ("Older than a year", "date:<365d"),
];

/// What a search was asked: when any of it changes, it is searched
/// again.
#[derive(Debug, Clone, PartialEq)]
struct SearchAsked {
    text: String,
    inside: String,
    regex: bool,
    limits: [String; 3],
    /// Whether all disks are looked through.
    all: bool,
}

/// What a search found.
#[derive(Debug, PartialEq)]
struct SearchFound {
    asked: SearchAsked,
    /// Which tables it was found in: see `Names::stamp`.
    stamp: u64,
    /// Why nothing was searched: a part of what was asked that is not
    /// understood.
    error: Option<String>,
    /// Whether nothing was asked for at all.
    nothing: bool,
    hits: Vec<SearchHit>,
    /// How many there are in all: no more than [`SEARCH_SHOWN`] are
    /// listed.
    total: usize,
    /// The files being read for the text inside them, when one was
    /// asked for.
    reading: Option<SearchReading>,
}

/// A search inside files that a pane started. It is stopped when the
/// last pane that shows it lets go of it.
#[derive(Clone)]
struct SearchReading(std::sync::Arc<SearchRun>);

struct SearchRun {
    search: std::sync::Arc<ffss_core::contents::Search>,
    /// The tables whose files are read: a file found says which.
    tables: Vec<std::sync::Arc<ffss_core::index::Index>>,
}

impl Drop for SearchRun {
    fn drop(&mut self) {
        self.search.stop.store(true, Relaxed);
    }
}

impl PartialEq for SearchReading {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for SearchReading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SearchReading")
    }
}

#[derive(Debug, PartialEq)]
struct SearchHit {
    path: PathBuf,
    name: String,
    /// The folder it is in, as it is shown.
    within: String,
    folder: bool,
    size: u64,
    /// When it was last changed, as the table of names has it.
    modified: Option<std::time::SystemTime>,
    /// The first line that has the text that was looked for inside it,
    /// after the number of the line.
    line: Option<String>,
}

impl SearchHit {
    fn of(table: &ffss_core::index::Index, row: u32, line: Option<String>) -> SearchHit {
        let path = table.path(row);
        SearchHit {
            name: table.name(row),
            within: (path.parent()).map_or(String::new(), |dir| dir.display().to_string()),
            folder: table.is_folder(row),
            size: table.size(row),
            modified: table.modified(row),
            line,
            path,
        }
    }

    /// The glyph that stands for it in the table, as in a Files pane.
    fn icon(&self) -> &'static str {
        match self.folder {
            true => "📁",
            false if ffss_core::archive::Format::of_name(&self.name).is_some() => "📦",
            false => "📄",
        }
    }
}

/// How many of the names that were found are listed.
const SEARCH_SHOWN: usize = 2000;

/// A tile a pane goes by, kept as its bare number.
///
/// A pane is kept with its kind beside what it holds (`tag = "kind"`),
/// and a Preview or Space pane takes in its [`Link`] (`flatten`). serde
/// reads such a pane in two steps, first as a value of no type, and
/// eframe's RON writes a tile as `(7)`, which that first step takes for
/// a list: the tile then could not be read, nor all that was kept with
/// it, and a pane locked to a Files pane cost the user every shortcut and
/// setting at the next start. A bare `7` reads in both steps. Both are
/// read, so the state of an ffss that wrote `(7)` is still taken.
mod tile_number {
    use std::fmt;

    use egui_tiles::TileId;
    use serde::de::{self, Deserializer, SeqAccess, Visitor};
    use serde::{Deserialize, Serializer};

    pub fn serialize<S: Serializer>(tile: &Option<TileId>, to: S) -> Result<S::Ok, S::Error> {
        match tile {
            Some(tile) => to.serialize_some(&tile.0),
            None => to.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<TileId>, D::Error> {
        Ok(Option::<Number>::deserialize(from)?.map(|n| TileId::from_u64(n.0)))
    }

    /// `7`, or `(7)` as an older ffss wrote it.
    struct Number(u64);

    impl<'de> Deserialize<'de> for Number {
        fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
            from.deserialize_any(NumberVisitor)
        }
    }

    struct NumberVisitor;

    impl<'de> Visitor<'de> for NumberVisitor {
        type Value = Number;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("the number of a tile")
        }

        fn visit_u64<E: de::Error>(self, n: u64) -> Result<Number, E> {
            Ok(Number(n))
        }

        fn visit_i64<E: de::Error>(self, n: i64) -> Result<Number, E> {
            u64::try_from(n).map(Number).map_err(E::custom)
        }

        fn visit_newtype_struct<D: Deserializer<'de>>(self, from: D) -> Result<Number, D::Error> {
            u64::deserialize(from).map(Number)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Number, A::Error> {
            let n = seq
                .next_element::<u64>()?
                .ok_or_else(|| de::Error::invalid_length(0, &self))?;
            if seq.next_element::<de::IgnoredAny>()?.is_some() {
                return Err(de::Error::invalid_length(2, &self));
            }
            Ok(Number(n))
        }
    }
}

/// Which Files pane a Parent, Preview, Places or Space pane goes by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The tile of the Files pane it is locked to. None while it follows
    /// the Files pane last used.
    ///
    /// A tile is told from the others of its workspace or window, so a
    /// copy of a workspace has the locks of the first one among its own
    /// panes. A pane in a window of its own that is locked to a pane of
    /// a workspace goes by it while that workspace shows.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "tile_number")]
    pub lock: Option<TileId>,
}

/// What a Preview pane goes by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewPane {
    /// Which Files pane it shows the cursor of.
    #[serde(flatten)]
    pub link: Link,
    /// The tile of the Preview pane it is anchored to: it shows its
    /// picture at the zoom and place that one shows its own at, and what
    /// zooms or moves either does so to both. None for a pane on its own.
    ///
    /// As with a lock, the tile is one of the same workspace or of a
    /// window.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "tile_number")]
    pub anchor: Option<TileId>,
    /// Whether a Markdown file is shown as its text and not as the page
    /// it describes, and an XML file as its text and not as a tree.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
}

/// What a Files pane shows and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilesPane {
    /// The folder listed.
    pub dir: PathBuf,
    /// Text a name must contain to be listed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filter: String,
    #[serde(default)]
    pub sort: Sort,
    /// Whether folders are listed before the files, where the user said
    /// so for this pane. A pane that never said goes by what is usual
    /// (`AppState::folders_first`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders_first: Option<bool>,
    /// Whether hidden files are listed too.
    #[serde(default)]
    pub hidden: bool,
    /// Whether the tags and stars of files have a column. Saved only
    /// where the user changed it.
    #[serde(default = "tags::usual", skip_serializing_if = "tags_as_usual")]
    pub tags: bool,
    /// Which of the size and the date have a column, and how wide the
    /// user made the columns. Saved only where the user changed them.
    #[serde(default, skip_serializing_if = "Columns::is_usual")]
    pub columns: Columns,
    /// The folders shown before this one, the last one last, and the ones
    /// gone back from.
    #[serde(skip)]
    pub back: Vec<PathBuf>,
    #[serde(skip)]
    pub forward: Vec<PathBuf>,
    /// The name of the entry the cursor is on.
    #[serde(skip)]
    pub cursor: Option<String>,
    /// The list is to scroll to the cursor: a key moved it.
    #[serde(skip)]
    pub reveal: bool,
    /// The names that are selected: what Copy, Cut, the trash and Delete
    /// act on. With none selected they act on the entry under the cursor.
    #[serde(skip)]
    pub selected: BTreeSet<String>,
    /// Where a range selected with Shift starts.
    #[serde(skip)]
    pub anchor: Option<String>,
    /// A change to the selection that a command asked for, made when the
    /// pane is drawn next: only then is it known what is listed.
    #[serde(skip)]
    pub select: Option<Select>,
    /// A pattern whose names are to be selected, or with `false` taken
    /// out of the selection, when the pane is drawn next.
    #[serde(skip)]
    pub matching: Option<(String, bool)>,
    /// The vim keys pressed so far, where the user turned them on. In a
    /// box: most panes are of another kind and would carry its room.
    #[serde(skip)]
    pub keys: Box<vim::Keys>,
    /// A key asked for the box of the filter: the header opens it when
    /// the pane is drawn next.
    #[serde(skip)]
    pub ask_filter: bool,
    /// The pane was just made and was never drawn: when it is drawn
    /// first it takes the columns the user chose for new Files panes
    /// ([`NewColumns`]). A pane read from a saved layout keeps its own.
    #[serde(skip)]
    pub fresh: Fresh,
}

/// Whether a Files pane was just made, as [`FilesPane::fresh`] says. Two
/// panes are the same whether or not either was drawn yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fresh(pub bool);

impl PartialEq for Fresh {
    fn eq(&self, _: &Fresh) -> bool {
        true
    }
}

/// The columns of a Files pane beside the names, as the user set them:
/// the right-click menu on the headings hides and shows them, the
/// edge of a heading is dragged to make one wider or narrower, and a
/// heading is dragged to another place. A width the user never set is
/// as wide as the column's longest text.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Columns {
    /// The columns from left to right, the names among them.
    #[serde(default, skip_serializing_if = "ColumnOrder::is_usual")]
    pub order: ColumnOrder,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_size: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags_width: Option<f32>,
}

impl Columns {
    pub fn is_usual(&self) -> bool {
        *self == Columns::default()
    }
}

/// A column of a Files pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Name,
    Size,
    Changed,
    Tags,
}

impl Col {
    const ALL: [Col; 4] = [Col::Name, Col::Size, Col::Changed, Col::Tags];

    /// What the column is called in a saved state.
    fn word(self) -> &'static str {
        match self {
            Col::Name => "name",
            Col::Size => "size",
            Col::Changed => "changed",
            Col::Tags => "tags",
        }
    }
}

/// The columns of a Files pane from left to right, each of them once,
/// whether it is shown or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<String>", into = "Vec<String>")]
pub struct ColumnOrder([Col; 4]);

impl Default for ColumnOrder {
    fn default() -> Self {
        ColumnOrder(Col::ALL)
    }
}

impl ColumnOrder {
    pub fn is_usual(&self) -> bool {
        *self == ColumnOrder::default()
    }

    pub fn iter(&self) -> impl Iterator<Item = Col> + '_ {
        self.0.iter().copied()
    }

    /// Moves `col` to just before `before`, or to the end.
    pub fn put(&mut self, col: Col, before: Option<Col>) {
        if before == Some(col) {
            return;
        }
        let mut rest: Vec<Col> = self.iter().filter(|c| *c != col).collect();
        let at = before.and_then(|b| rest.iter().position(|c| *c == b));
        rest.insert(at.unwrap_or(rest.len()), col);
        self.0.copy_from_slice(&rest);
    }
}

/// Reads an order that a later or an earlier version wrote: a column it
/// names twice counts once, one this version does not have is passed
/// over, and one it leaves out comes after the others.
impl From<Vec<String>> for ColumnOrder {
    fn from(words: Vec<String>) -> Self {
        let named = (words.iter()).filter_map(|w| Col::ALL.into_iter().find(|c| c.word() == w));
        let mut order: Vec<Col> = Vec::with_capacity(Col::ALL.len());
        for col in named.chain(Col::ALL) {
            if !order.contains(&col) {
                order.push(col);
            }
        }
        let mut all = Col::ALL;
        all.copy_from_slice(&order);
        ColumnOrder(all)
    }
}

impl From<ColumnOrder> for Vec<String> {
    fn from(order: ColumnOrder) -> Self {
        order.iter().map(|c| c.word().to_owned()).collect()
    }
}

/// The columns a Files pane starts with when it is made: which are
/// shown and how wide. The user chooses them under View > Columns of new
/// Files panes, or takes them from a pane with the menu of its headings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NewColumns {
    #[serde(flatten)]
    pub columns: Columns,
    /// Whether the tags and stars have a column.
    #[serde(default = "tags::usual")]
    pub tags: bool,
}

impl Default for NewColumns {
    fn default() -> Self {
        NewColumns {
            columns: Columns::default(),
            tags: tags::usual(),
        }
    }
}

impl NewColumns {
    /// The columns `pane` shows now.
    pub fn of(pane: &FilesPane) -> Self {
        NewColumns {
            columns: pane.columns,
            tags: pane.tags,
        }
    }

    /// Gives `pane` these columns.
    pub fn give(&self, pane: &mut FilesPane) {
        pane.columns = self.columns;
        pane.tags = self.tags;
    }
}

fn tags_as_usual(shown: &bool) -> bool {
    *shown == tags::usual()
}

impl FilesPane {
    pub fn at(dir: PathBuf) -> Self {
        FilesPane {
            dir,
            filter: String::new(),
            sort: Sort::default(),
            folders_first: None,
            hidden: false,
            tags: tags::usual(),
            columns: Columns::default(),
            back: Vec::new(),
            forward: Vec::new(),
            cursor: None,
            reveal: false,
            selected: BTreeSet::new(),
            anchor: None,
            select: None,
            matching: None,
            keys: Box::default(),
            ask_filter: false,
            fresh: Fresh(true),
        }
    }

    /// The order the pane lists its folder in. `folders_first` is what
    /// is usual, for a pane that never said.
    pub fn order(&self, folders_first: bool) -> Sort {
        Sort {
            mixed: !self.folders_first.unwrap_or(folders_first),
            ..self.sort
        }
    }

    /// Shows the folder `to`. The one shown now can be gone back to.
    pub fn go(&mut self, to: PathBuf) {
        if to == self.dir {
            return;
        }
        // Going up leaves the cursor on the folder that was left, so that
        // going in again is one key.
        let came_from = (self.dir.parent() == Some(to.as_path()))
            .then(|| {
                self.dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .flatten();
        let from = std::mem::replace(&mut self.dir, to);
        self.back.push(from);
        self.forward.clear();
        self.arrive(came_from);
    }

    /// Goes up to the folder this one is in. False at a root.
    pub fn go_up(&mut self) -> bool {
        match places::parent(&self.dir) {
            Some(parent) => {
                self.go(parent);
                true
            }
            None => false,
        }
    }

    /// The folder in this one that a swipe down the folders goes into:
    /// the one under the cursor, which after going up is the folder that
    /// was left. With the cursor on no folder it is the one on the way
    /// to the folder below this one that was shown last. `listing` is
    /// this folder's, which says what is a folder here.
    pub fn below(&self, listing: &Listing) -> Option<PathBuf> {
        let folder = |name: &str| {
            (listing.entries.iter())
                .find(|e| e.name == name)
                .filter(|e| crate::files::opens_as_folder(e, &self.dir))
                .map(|e| e.path_in(&self.dir))
        };
        if let Some(under) = self.cursor.as_deref().and_then(folder) {
            return Some(under);
        }
        let on_the_way = (self.back.iter().rev())
            .find_map(|was| was.strip_prefix(&self.dir).ok()?.components().next())?;
        folder(&on_the_way.as_os_str().to_string_lossy())
    }

    /// Goes back to the folder shown before. False when there is none.
    pub fn go_back(&mut self) -> bool {
        let Some(to) = self.back.pop() else {
            return false;
        };
        let from = std::mem::replace(&mut self.dir, to);
        self.forward.push(from);
        self.arrive(None);
        true
    }

    /// Goes forward again after going back. False when there is nowhere to.
    pub fn go_forward(&mut self) -> bool {
        let Some(to) = self.forward.pop() else {
            return false;
        };
        let from = std::mem::replace(&mut self.dir, to);
        self.back.push(from);
        self.arrive(None);
        true
    }

    /// What every way into a folder does: the filter was for the folder
    /// that was left.
    fn arrive(&mut self, cursor: Option<String>) {
        self.filter.clear();
        self.reveal = cursor.is_some();
        self.cursor = cursor;
        // What was selected is in the folder that was left.
        self.selected.clear();
        self.anchor = None;
        self.select = None;
        self.matching = None;
        self.keys.arrive();
    }
}

/// A pane and what it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Pane {
    Files(FilesPane),
    /// The folder that the folder of a Files pane is in: of the one last
    /// used, or of the one it is locked to.
    Parent(Link),
    /// What the cursor of that Files pane is on.
    Preview(PreviewPane),
    /// The user's own folders and the disks of the machine. A click
    /// shows one in that Files pane.
    Places(Link),
    /// What is being copied, moved or deleted, and how each ended.
    Tasks,
    /// What the status line said.
    Messages,
    /// The changes to files made since ffss started, as a tree.
    History,
    /// A shell in a folder.
    Terminal(TerminalPane),
    /// The names of all files that contain a text.
    Search(SearchPane),
    /// What is in the trash of the system.
    Trash(TrashPane),
    /// What takes the room in the folder of that Files pane.
    Space(SpacePane),
    /// Two folders held against each other and made the same, or two
    /// files line by line.
    Compare(crate::compare::ComparePane),
}

impl Pane {
    /// A Files pane that shows `dir`.
    pub fn files(dir: PathBuf) -> Pane {
        Pane::Files(FilesPane::at(dir))
    }

    /// Which Files pane it goes by, when it is of a kind that goes by one.
    pub fn link(&self) -> Option<Link> {
        match self {
            Pane::Parent(link) | Pane::Places(link) => Some(*link),
            Pane::Preview(preview) => Some(preview.link),
            Pane::Space(space) => Some(space.link),
            _ => None,
        }
    }

    pub fn link_mut(&mut self) -> Option<&mut Link> {
        match self {
            Pane::Parent(link) | Pane::Places(link) => Some(link),
            Pane::Preview(preview) => Some(&mut preview.link),
            Pane::Space(space) => Some(&mut space.link),
            _ => None,
        }
    }
}

impl pane::Pane for Pane {
    type Kind = PaneKind;

    fn new(kind: PaneKind) -> Self {
        match kind {
            PaneKind::Files => Pane::files(places::start()),
            PaneKind::Parent => Pane::Parent(Link::default()),
            PaneKind::Preview => Pane::Preview(PreviewPane::default()),
            PaneKind::Places => Pane::Places(Link::default()),
            PaneKind::Tasks => Pane::Tasks,
            PaneKind::Messages => Pane::Messages,
            PaneKind::History => Pane::History,
            PaneKind::Terminal => Pane::Terminal(TerminalPane::default()),
            PaneKind::Search => Pane::Search(SearchPane::default()),
            PaneKind::Trash => Pane::Trash(TrashPane::default()),
            PaneKind::Space => Pane::Space(SpacePane::default()),
            PaneKind::Compare => Pane::Compare(Default::default()),
        }
    }

    fn kind(&self) -> PaneKind {
        match self {
            Pane::Files(_) => PaneKind::Files,
            Pane::Parent(_) => PaneKind::Parent,
            Pane::Preview(_) => PaneKind::Preview,
            Pane::Places(_) => PaneKind::Places,
            Pane::Tasks => PaneKind::Tasks,
            Pane::Messages => PaneKind::Messages,
            Pane::History => PaneKind::History,
            Pane::Terminal(_) => PaneKind::Terminal,
            Pane::Search(_) => PaneKind::Search,
            Pane::Trash(_) => PaneKind::Trash,
            Pane::Space(_) => PaneKind::Space,
            Pane::Compare(_) => PaneKind::Compare,
        }
    }

    /// A Files pane is called by its folder.
    fn default_title(&self) -> String {
        match self {
            Pane::Files(files) => folder_name(&files.dir),
            _ => self.kind().label().to_owned(),
        }
    }
}

/// What a folder is called on a tab: its own name, or the whole path of
/// a root, which has none.
pub fn folder_name(dir: &Path) -> String {
    match dir.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => dir.display().to_string(),
    }
}

impl Host<Pane> for AppState {
    fn shell(&mut self) -> &mut Shell<PaneKind> {
        &mut self.shell
    }

    fn keys(&self, cmd: ShellCmd<PaneKind>) -> String {
        self.keymap.text(match cmd {
            ShellCmd::Pane(op) => Cmd::Pane(op),
            ShellCmd::AddPane(kind) => Cmd::AddPane(kind),
            ShellCmd::MoveToNewWindow => Cmd::MoveToNewWindow,
            ShellCmd::MoveToMainWindow => Cmd::MoveToMainWindow,
            ShellCmd::MoveToDrawer(edge) => Cmd::MoveToDrawer(edge),
        })
    }

    fn pane_ui(&mut self, head: Head<'_>, tile: TileId, pane: &mut Pane) {
        let drawn = self.diagnostics.start();
        match pane {
            Pane::Files(files) => files::ui(head, tile, files, self),
            Pane::Parent(link) => parent(head, link, self),
            Pane::Preview(pane) => preview(head, tile, pane, self),
            Pane::Places(link) => places_pane(head, link, self),
            Pane::Tasks => tasks(head, self),
            Pane::Messages => messages(head, self),
            Pane::History => crate::history::ui(head, self),
            Pane::Terminal(terminal) => crate::terminal::ui(head, tile, terminal, self),
            Pane::Search(search) => search_pane(head, tile, search, self),
            Pane::Trash(trash) => trash_pane(head, trash, self),
            Pane::Space(space) => crate::space::ui(head, tile, space, self),
            Pane::Compare(compare) => crate::compare::ui(head, tile, compare, self),
        }
        self.diagnostics.stop(drawn, || {
            use ffss_ui::pane::Pane as _;
            format!("{} · {}", pane.kind().label(), pane.default_title())
        });
    }
}

/// The glyph that stands for an entry in a list.
pub fn entry_icon(entry: &Entry) -> &'static str {
    match (entry.kind, entry.link) {
        _ if crate::files::is_archive(entry) => "📦",
        (EntryKind::Folder, _) => "📁",
        (_, true) => "🔗",
        // Pages on pages: a file with names in other places too.
        (EntryKind::File, _) if entry.names > 1 => "📑",
        (EntryKind::File, _) => "📄",
        (EntryKind::Other, _) => "❔",
    }
}

/// When a file was changed, as the time here: `2026-11-28 13:05`.
pub fn when(time: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

/// How many folders and files a list of entries holds, in words.
pub fn counted(entries: &[&Entry]) -> String {
    let folders = entries.iter().filter(|e| e.is_folder()).count();
    let files = entries.len() - folders;
    let bytes: u64 = entries.iter().filter_map(|e| e.size).sum();
    let plural = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{} {many}", size::thousands(n as u64)),
    };
    match (folders, files) {
        (0, 0) => "Nothing here".into(),
        (_, 0) => plural(folders, "folder", "folders"),
        (0, _) => format!("{}, {}", plural(files, "file", "files"), size::human(bytes)),
        _ => format!(
            "{}, {}, {}",
            plural(folders, "folder", "folders"),
            plural(files, "file", "files"),
            size::human(bytes)
        ),
    }
}

/// The order of a list that has only names: folders first where that
/// is usual in the Files panes.
fn by_name(folders_first: bool) -> Sort {
    Sort {
        mixed: !folders_first,
        ..Sort::default()
    }
}

/// The names of a folder, one to a line, for the panes that only show a
/// folder: Parent and Preview. `lit` is the name drawn as picked, and
/// `order` has whether folders come first. Returns the entry that was
/// clicked.
fn name_list<'a>(
    ui: &mut Ui,
    salt: &str,
    listing: &'a Listing,
    (order, hidden): (Sort, bool),
    lit: Option<&str>,
) -> Option<&'a Entry> {
    let listed = list::sorted(&listing.entries, order, hidden, "");
    if listed.is_empty() {
        ui.weak("Nothing here");
        return None;
    }
    let mut clicked = None;
    let font = fonts::list_font(ui.style());
    let row = (ui.fonts_mut(|f| f.row_height(&font)))
        .max(ui.text_style_height(&egui::TextStyle::Button))
        + 2.0 * ui.spacing().button_padding.y;
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false])
        .show_rows(ui, row, listed.len(), |ui, rows| {
            for entry in &listed[rows] {
                let on = lit == Some(entry.name.as_str());
                let label = format!("{} {}", entry_icon(entry), entry.name);
                let label = RichText::new(label).font(font.clone());
                let r = ui.add(egui::Button::selectable(on, label).truncate());
                // The folder the Files pane shows stays in sight.
                if on && !ui.is_rect_visible(r.rect) {
                    r.scroll_to_me(Some(egui::Align::Center));
                }
                if r.clicked() {
                    clicked = Some(*entry);
                }
            }
        });
    clicked
}

/// Says why there is nothing to show yet, or shows the folder.
fn with_folder(
    ui: &mut Ui,
    state: &mut AppState,
    dir: &Path,
    show: impl FnOnce(&mut Ui, &Listing),
) {
    match state.folder(dir) {
        Folder::Reading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!("Reading {}…", dir.display()));
            });
        }
        Folder::Failed(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        Folder::Ready(listing) => show(ui, &listing),
    }
}

/// What the menu of the 🔗 button calls following.
pub const FOLLOW: &str = "Follow the Files pane last used";

/// How many characters of a Files pane's name the 🔗 button shows.
const LOCK_NAME: usize = 18;

/// The button in the header of a pane that goes by a Files pane. It says
/// whether the pane follows the one last used or is locked to one, and
/// its menu changes that. A Files pane pointed at in the menu is framed
/// where it is.
pub(crate) fn link_button(ui: &mut Ui, link: &mut Link, state: &AppState) {
    let labels = state.sources.labels();
    let locked = link.lock.map(|tile| {
        let name = labels.iter().find(|(t, _)| *t == tile);
        (tile, name.map(|(_, name)| name.as_str()))
    });
    let (text, hint) = match locked {
        None => (
            "🔗".to_owned(),
            "Follows the Files pane last used. Click to lock it to one Files pane.".to_owned(),
        ),
        Some((_, Some(name))) => {
            let short: String = name.chars().take(LOCK_NAME).collect();
            let more = if short.len() < name.len() { "…" } else { "" };
            (
                format!("🔒 {short}{more}"),
                format!("Locked to the Files pane {name}. Click to change that."),
            )
        }
        // In a workspace that does not show now.
        Some((_, None)) => (
            "🔒".to_owned(),
            "Locked to a Files pane that is not on screen now: until it is, this follows \
             the Files pane last used. Click to change that."
                .to_owned(),
        ),
    };
    let frame = |ui: &Ui, tile: TileId| {
        let drawn = state.sources.get(tile).and_then(|s| s.drawn);
        if let Some((window, rect)) = drawn
            && window == ui.ctx().viewport_id()
        {
            // Over the panes and under the menu.
            let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("link frame"));
            let stroke = ui.visuals().selection.stroke;
            (ui.ctx().layer_painter(layer)).rect_stroke(
                rect,
                2.0,
                egui::Stroke::new(2.0, stroke.color),
                egui::StrokeKind::Inside,
            );
        }
    };
    let button = ui.menu_button(text, |ui| {
        if ui.radio(link.lock.is_none(), FOLLOW).clicked() {
            link.lock = None;
            ui.close();
        }
        ui.separator();
        if labels.is_empty() {
            ui.weak("No Files pane is open to lock to");
            return;
        }
        ui.weak("Lock to");
        for (tile, name) in &labels {
            let r = ui.radio(link.lock == Some(*tile), name);
            if r.hovered() || r.has_focus() {
                frame(ui, *tile);
            }
            if r.clicked() {
                link.lock = Some(*tile);
                ui.close();
            }
        }
    });
    button.response.on_hover_text(hint);
}

/// The Parent pane: the folder that the folder of a Files pane is in,
/// with that pane's folder picked. A click on a folder shows it there.
fn parent(mut head: Head<'_>, link: &mut Link, state: &mut AppState) {
    link_button(head.bar(), link, state);
    let shows = state.shown_to(*link);
    let dir = shows.dir.clone();
    let parent = dir.as_deref().and_then(Path::parent).map(Path::to_owned);
    if let Some(parent) = &parent {
        head.bar()
            .label(RichText::new(folder_name(parent)).strong());
    }
    let ui = &mut head.body();
    let (Some(dir), Some(parent)) = (dir, parent) else {
        ui.weak(match shows.dir {
            Some(_) => "This is the top: there is no folder above it.",
            None => "Shows the folder that the folder of a Files pane is in.",
        });
        return;
    };
    let here = dir.file_name().map(|n| n.to_string_lossy().into_owned());
    let hidden = shows.hidden;
    let tile = shows.tile;
    let order = by_name(state.folders_first);
    let mut go = None;
    with_folder(ui, state, &parent, |ui, listing| {
        if let Some(entry) = name_list(ui, "parent", listing, (order, hidden), here.as_deref())
            && entry.is_folder()
        {
            go = Some(entry.path_in(&parent));
        }
    });
    if let Some(to) = go {
        state.request(Action::Go { tile, to });
    }
}

/// What the menu of the ⚓ button calls a pane that is not anchored.
pub const ALONE: &str = "Zoom and move its picture on its own";

/// The button in the header of a Preview pane that says whether it is
/// anchored to another one, with a menu that changes that. A Preview
/// pane pointed at in the menu is framed where it is.
fn anchor_button(ui: &mut Ui, own: TileId, pane: &PreviewPane, state: &mut AppState) {
    let labels = state.views.labels(own);
    let to = (pane.anchor).and_then(|to| labels.iter().find(|(tile, _)| *tile == to));
    let (text, hint) = match to {
        Some((_, name)) => {
            let short: String = name.chars().take(LOCK_NAME).collect();
            let more = if short.len() < name.len() { "…" } else { "" };
            (
                format!("⚓ {short}{more}"),
                format!(
                    "Shows its picture at the same zoom and place as the pane {name}. Click \
                     to change that."
                ),
            )
        }
        None => (
            "⚓".to_owned(),
            "Zooms and moves its picture on its own. Click to anchor it to another Preview \
             pane: both then show their pictures at the same zoom and place, to compare them."
                .to_owned(),
        ),
    };
    let mut ask = None;
    let button = ui.menu_button(text, |ui| {
        if ui.radio(to.is_none(), ALONE).clicked() {
            ask = Some(None);
            ui.close();
        }
        ui.separator();
        if labels.is_empty() {
            ui.weak("No other Preview pane is open to anchor it to");
            return;
        }
        ui.weak("Same zoom and place as");
        for (tile, name) in &labels {
            let r = ui.radio(pane.anchor == Some(*tile), name);
            if (r.hovered() || r.has_focus())
                && let Some(drawn) = state.views.drawn(*tile)
                && drawn.window == ui.ctx().viewport_id()
            {
                // Over the panes and under the menu.
                let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("link frame"));
                let stroke = ui.visuals().selection.stroke;
                (ui.ctx().layer_painter(layer)).rect_stroke(
                    drawn.rect,
                    2.0,
                    egui::Stroke::new(2.0, stroke.color),
                    egui::StrokeKind::Inside,
                );
            }
            if r.clicked() {
                ask = Some(Some(*tile));
                ui.close();
            }
        }
    });
    button.response.on_hover_text(hint);
    if let Some(to) = ask {
        state.request(Action::Anchor { tile: own, to });
    }
}

/// What the button of a Preview pane is called that shows a page or a
/// tree as the text it is written as.
pub const AS_TEXT: &str = "As text";

/// What the buttons of a Preview pane are called that lead back and
/// forward on the way it went by the links of pages.
pub const LINK_BACK: &str = "⏴";
pub const LINK_FORWARD: &str = "⏵";

/// What the button is called that shows the file a link led to in the
/// Files pane.
pub const SHOW_IN_FILES: &str = "Show in Files";

/// The Preview pane: what the cursor of a Files pane is on. A folder
/// shows what is in it, a file how it starts, a picture itself. Code
/// has the colours of its language, a Markdown file is the page it
/// describes, whose links are followed in the pane, and an XML file is
/// a tree.
fn preview(mut head: Head<'_>, own: TileId, pane: &mut PreviewPane, state: &mut AppState) {
    link_button(head.bar(), &mut pane.link, state);
    anchor_button(head.bar(), own, pane, state);
    let shows = state.shown_to(pane.link);
    let picked = shows.picked;
    // A short archive, or one that lists what it holds at one place,
    // shows what is in it. A long one of the other kinds would be read
    // from start to end for a look.
    let archive = picked.as_ref().and_then(|(path, entry)| {
        (ffss_core::archive::Format::of_name(&entry.name))
            .filter(|_| entry.kind == EntryKind::File && !ffss_core::remote::is_inside(path))
            .filter(|f| f.lists_fast() || entry.size.is_some_and(|s| s < 64 << 20))
    });
    let lists = (picked.as_ref()).is_some_and(|(_, entry)| entry.is_folder()) || archive.is_some();
    // The way the pane went by the links of pages, from a file.
    let mut browse = (picked.as_ref())
        .filter(|(_, entry)| entry.kind == EntryKind::File && !lists)
        .map(|(path, _)| crate::rich::Browse::of(head.bar(), own, path));
    if let Some(browse) = &mut browse
        && (browse.back().is_some() || browse.forward().is_some())
    {
        let name = |to: Option<&Path>| to.map(folder_name).unwrap_or_default();
        let (back, forward) = (name(browse.back()), name(browse.forward()));
        let ui = head.bar();
        let button = ui.add_enabled(!back.is_empty(), egui::Button::new(LINK_BACK));
        if button.on_hover_text(format!("Back to {back}")).clicked() {
            browse.go_back();
        }
        let button = ui.add_enabled(!forward.is_empty(), egui::Button::new(LINK_FORWARD));
        if (button.on_hover_text(format!("Forward to {forward}"))).clicked() {
            browse.go_forward();
        }
    }
    // The file a link led to, where the pane shows one.
    let led = (browse.as_ref()).and_then(|browse| browse.left().map(|_| browse.shown().to_owned()));
    // The file that is shown, and what was read of it.
    let file = match (&led, &picked) {
        (Some(path), _) => Some(path.clone()),
        (None, Some((path, entry))) if entry.kind == EntryKind::File && !lists => {
            Some(path.clone())
        }
        _ => None,
    };
    let file = file.map(|path: PathBuf| {
        let shown = state.preview_of(&path);
        (path, shown)
    });
    // The files next to it are read once it is, so that the cursor moved
    // to one shows it at once.
    if led.is_none()
        && file
            .as_ref()
            .is_some_and(|(_, shown)| *shown != Shown::Reading)
    {
        state.read_ahead(&shows.around);
    }
    match (&led, &picked) {
        (Some(path), _) => {
            head.bar().label(RichText::new(folder_name(path)).strong());
        }
        (None, Some((_, entry))) => {
            head.bar().label(RichText::new(&entry.name).strong());
        }
        (None, None) => {}
    }
    if let Some((_, Shown::Ready(Preview::Text { look, .. }))) = &file
        && (look.page.is_some() || look.tree.is_some())
    {
        let hint = match look.page.is_some() {
            true => "Show the text the page is written as, not the page",
            false => "Show the text of the file, not its tree",
        };
        (head.bar().toggle_value(&mut pane.plain, AS_TEXT)).on_hover_text(hint);
    }
    let ui = &mut head.body();
    // Where it is and what it shows, for the menus that name it.
    let drawn = Drawn {
        window: ui.ctx().viewport_id(),
        rect: ui.max_rect(),
        name: picked.as_ref().map(|(_, entry)| entry.name.clone()),
    };
    state.views.note(own, drawn);
    let Some((path, entry)) = picked else {
        ui.weak("Shows the file or folder the cursor of a Files pane is on.");
        return;
    };
    let mut about = vec![match (entry.kind, entry.link) {
        _ if archive.is_some() => "Archive".to_owned(),
        (EntryKind::Folder, false) => "Folder".to_owned(),
        (EntryKind::Folder, true) => "Link to a folder".to_owned(),
        (EntryKind::File, false) => "File".to_owned(),
        (EntryKind::File, true) => "Link to a file".to_owned(),
        (EntryKind::Other, true) => "Link that leads nowhere".to_owned(),
        (EntryKind::Other, false) => "Neither a file nor a folder".to_owned(),
    }];
    if let Some(bytes) = entry.size {
        about.push(match bytes < 1024 {
            true => size::human(bytes),
            false => format!("{} ({} B)", size::human(bytes), size::thousands(bytes)),
        });
    }
    if let Some(time) = entry.modified {
        about.push(format!("changed {}", when(time)));
    }
    // The language a text is written in.
    let language = match &file {
        Some((_, Shown::Ready(Preview::Text { look, .. }))) => {
            look.code.as_ref().map(|code| code.language)
        }
        _ => None,
    };
    match &led {
        // What is known of the file the cursor is on says nothing of
        // the one a link led to.
        Some(led) => {
            ui.horizontal_wrapped(|ui| {
                let mut said = format!("Reached by a link from {}", entry.name);
                if let Some(language) = language {
                    said = format!("{said} · {language}");
                }
                ui.weak(said).on_hover_text(led.display().to_string());
                let button = ui.small_button(SHOW_IN_FILES);
                if (button
                    .on_hover_text("Go to its folder in the Files pane, with the cursor on it"))
                .clicked()
                {
                    state.request(Action::ShowInFiles(led.clone()));
                }
            });
        }
        None => {
            about.extend(language.map(str::to_owned));
            ui.weak(about.join(" · "));
        }
    }
    let Some((file, shown)) = file else {
        if lists {
            let hidden = shows.hidden;
            let order = by_name(state.folders_first);
            let mut go = None;
            with_folder(ui, state, &path, |ui, listing| {
                let listed = list::sorted(&listing.entries, order, hidden, "");
                ui.weak(counted(&listed));
                ui.separator();
                if let Some(inside) = name_list(ui, "preview", listing, (order, hidden), None)
                    && crate::files::opens_as_folder(inside, &path)
                {
                    go = Some(inside.path_in(&path));
                }
            });
            if let Some(to) = go {
                let tile = shows.tile;
                state.request(Action::Go { tile, to });
            }
        }
        return;
    };
    match shown {
        Shown::Reading => {
            ui.spinner();
        }
        Shown::Failed(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        Shown::Ready(Preview::Empty) => {
            ui.weak("The file is empty.");
        }
        Shown::Ready(Preview::Binary(bytes)) => {
            ui.weak(format!(
                "Not a text file. Its first {} as numbers:",
                size::human(bytes.len() as u64)
            ));
            ui.separator();
            egui::ScrollArea::both()
                .id_salt("preview-bytes")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let text = ffss_core::preview::hex(&bytes);
                    ui.add(
                        egui::Label::new(RichText::new(text).monospace())
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
        }
        Shown::Ready(Preview::Image(picture)) => {
            picture_preview(ui, own, pane.anchor, &file, &picture, state)
        }
        Shown::Ready(Preview::Text {
            text,
            more,
            look,
            id,
        }) => {
            if more {
                let shown = size::human(text.len() as u64);
                ui.weak(format!("The first {shown} of the file."));
            }
            match (&look.page, &look.tree) {
                (Some(page), _) if !pane.plain => {
                    ui.separator();
                    let jump = browse.as_mut().and_then(crate::rich::Browse::take_jump);
                    let led = crate::rich::page(ui, own, id, &file, page, state, jump.as_deref());
                    match (led, &mut browse) {
                        // A place on the web is for the browser.
                        (Some(Target::Web(link)), _) => {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
                        }
                        (Some(Target::Anchor(anchor)), Some(browse)) => browse.jump_to(anchor),
                        (Some(Target::File { path, anchor }), Some(browse)) => {
                            browse.follow(path, anchor);
                        }
                        _ => {}
                    }
                }
                (_, Some(tree)) if !pane.plain => crate::rich::tree(ui, own, id, tree),
                _ => {
                    ui.separator();
                    crate::rich::text(ui, own, id, &text, look.code.as_deref());
                }
            }
        }
    }
    if let Some(browse) = &browse {
        browse.keep(ui, own);
    }
}

/// What the buttons over a picture are called.
pub const FIT: &str = "Fit";
pub const ACTUAL: &str = "100%";
/// And those over a page of a PDF file.
pub const PAGE_BACK: &str = "⏶";
pub const PAGE_ON: &str = "⏷";

/// A picture, whole in the pane to start with: as large as the pane
/// lets it be but no larger than it is. The wheel zooms it at the
/// pointer, two fingers on a touchpad move it and pinched zoom it, the
/// mouse drags it, and a double click shows it at 100 % or whole again.
/// `anchor` is the Preview pane whose zoom and place it shares. A page
/// of a PDF file is a picture too, with buttons and keys that turn the
/// pages, at the same zoom and place.
fn picture_preview(
    ui: &mut egui::Ui,
    own: TileId,
    anchor: Option<TileId>,
    path: &Path,
    picture: &ffss_core::preview::Picture,
    state: &mut AppState,
) {
    let (w, h) = picture.full;
    let mut view = state.views.view(own, anchor, path);
    let shared = state.views.shared(own, anchor);
    let mut asked = state.views.take_asked(own, anchor);
    let mut turn = state.views.take_turn(own);
    // The line over the picture: what it is, how large it is shown, and
    // the buttons that zoom it.
    let keys = |zoom: Zoom, does: &str| match state.keymap.text(Cmd::PictureZoom(zoom)) {
        keys if keys.is_empty() => does.to_owned(),
        keys => format!("{does} ({keys})"),
    };
    // How large it was shown in the frame before: how large it is shown
    // in this one is known once the picture has its room, below.
    let percent_id = egui::Id::unique(("preview-percent", own));
    let percent = ui.data(|d| d.get_temp::<f32>(percent_id));
    let turn_keys = |turn: Turn, does: &str| match state.keymap.text(Cmd::PictureTurn(turn)) {
        keys if keys.is_empty() => does.to_owned(),
        keys => format!("{does} ({keys})"),
    };
    ui.horizontal_wrapped(|ui| {
        match picture.page {
            Some(page) => {
                let (wide, high) = page.mm;
                let at = page.at + 1;
                ui.weak(format!(
                    "Page {at} of {} · {wide} × {high} mm · {}",
                    page.of, picture.kind
                ));
                let buttons = [
                    (Turn::Previous, PAGE_BACK, page.at > 0, "Previous page"),
                    (Turn::Next, PAGE_ON, at < page.of, "Next page"),
                ];
                for (to, label, can, does) in buttons {
                    let button = ui.add_enabled(can, egui::Button::new(label).small());
                    if button.on_hover_text(turn_keys(to, does)).clicked() {
                        turn = Some(to);
                    }
                }
            }
            None => {
                ui.weak(format!("{w} × {h} pixels · {}", picture.kind));
            }
        }
        let buttons = [
            (Zoom::Fit, FIT, "Show the whole picture"),
            (Zoom::Actual, ACTUAL, "Show each pixel as one of the screen"),
            (Zoom::Out, "−", "Zoom out"),
            (Zoom::In, "+", "Zoom in"),
        ];
        for (zoom, label, does) in buttons {
            if ui
                .small_button(label)
                .on_hover_text(keys(zoom, does))
                .clicked()
            {
                asked = Some(zoom);
            }
        }
        if let Some(percent) = percent {
            ui.weak(format!("{percent:.0}%"));
        }
    });
    if let (Some(turn), Some(page)) = (turn, picture.page) {
        let to = turn.from(state.page(path), page.of);
        state.turn_page(path, to, page.of);
    }
    // The page shown, of a document: another one may be on its way.
    let at = picture.page.map_or(0, |page| page.at);
    let turning = picture.page.is_some() && state.page(path) != at;
    ui.separator();
    let (rect, response) = ui.allocate_exact_size(
        ui.available_size().max(egui::Vec2::splat(1.0)),
        egui::Sense::click_and_drag(),
    );
    let room = Room::new(rect, picture.full, ui.ctx().pixels_per_point(), shared);
    let before = view;
    if let Some(zoom) = asked {
        view = room.stepped(view, zoom);
    }
    if response.dragged() {
        view = room.moved(view, response.drag_delta());
    }
    if response.double_clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        // To 100 %, or where that is no closer, to twice as large; and
        // back to the whole picture.
        let closer = match room.actual_zoom() > room.within(view).zoom * 1.01 {
            true => room.actual_zoom() / room.within(view).zoom,
            false => 2.0,
        };
        view = match room.within(view).zoom > 1.01 {
            true => View::default(),
            false => room.zoomed(view, closer, at),
        };
    }
    if let Some(at) = response.hover_pos() {
        let (pinched, wheel) = ui.input(|i| {
            let wheel: Vec<(egui::MouseWheelUnit, egui::Vec2)> = (i.events.iter())
                .filter_map(|event| match event {
                    // With Ctrl held the wheel is a pinch, counted below.
                    egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                        ..
                    } if !modifiers.command && !modifiers.ctrl => Some((*unit, *delta)),
                    _ => None,
                })
                .collect();
            (i.zoom_delta(), wheel)
        });
        if pinched != 1.0 {
            view = room.zoomed(view, pinched, at);
        }
        for (unit, delta) in wheel {
            view = match unit {
                // A touchpad: the fingers move the picture.
                egui::MouseWheelUnit::Point => room.moved(view, delta),
                // A wheel: each notch is a step in or out.
                _ => room.zoomed(view, 1.25f32.powf(delta.y), at),
            };
        }
    }
    let view = room.within(view);
    if room.within(before) != view {
        state.views.set(own, anchor, view);
        ui.ctx().request_repaint();
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if percent != Some(room.percent(view)) {
        ui.data_mut(|d| d.insert_temp(percent_id, room.percent(view)));
        ui.ctx().request_repaint();
    }
    let lies = room.lies(view);
    let painter = ui.painter_at(rect);
    let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    // The small picture shows fewer pixels than the screen has room for
    // once it is zoomed in: then all its pixels are asked for, and the
    // small one is shown until they are there. They are kept while the
    // picture stays zoomed in, so that zooming a little out and in again
    // does not read them twice.
    let dense = lies.width() * ui.ctx().pixels_per_point() > picture.width as f32 + 0.5;
    let more = picture.full.0 > picture.width || picture.full.1 > picture.height;
    let zoomed = view.zoom > 1.01 && state.looks_closer(path, at);
    let side = ffss_ui::crash::texture_side().min(ui.input(|i| i.max_texture_side));
    let sharp = match more && (dense || zoomed) {
        true => state.closer_look(ui.ctx(), path, at, side),
        false => None,
    };
    if let Some(sharp) = sharp {
        for (part, texture) in sharp.parts.iter() {
            let at = egui::Rect::from_min_max(
                lies.min + part.min.to_vec2() * lies.size(),
                lies.min + part.max.to_vec2() * lies.size(),
            );
            if at.intersects(rect) {
                painter.image(texture.id(), at, whole, egui::Color32::WHITE);
            }
        }
        if turning {
            corner_spinner(ui, rect);
        }
        return;
    }
    // Two Preview panes may show two pictures. The texture is kept while
    // the pane shows the same pixels.
    let id = egui::Id::unique(("preview-picture", own));
    let kept = ui.data(|d| d.get_temp::<(u64, egui::TextureHandle)>(id));
    let texture = match kept {
        Some((of, texture)) if of == picture.id => texture,
        _ => {
            let size = [picture.width as usize, picture.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
            let texture = ui.ctx().load_texture("preview", image, Default::default());
            ui.data_mut(|d| d.insert_temp(id, (picture.id, texture.clone())));
            texture
        }
    };
    painter.image(texture.id(), lies, whole, egui::Color32::WHITE);
    // The pixels, or the next page, are on their way.
    if (more && dense) || turning {
        corner_spinner(ui, rect);
    }
}

/// A spinner in the corner of a picture's room, for what is on its way.
fn corner_spinner(ui: &mut egui::Ui, rect: egui::Rect) {
    let at = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), egui::Vec2::splat(16.0));
    egui::Spinner::new().paint_at(ui, at);
}

/// The Places pane: the user's own folders and the disks. A click shows
/// one in the Files pane last used, or in the one the pane is locked to.
fn places_pane(mut head: Head<'_>, link: &mut Link, state: &mut AppState) {
    link_button(head.bar(), link, state);
    let shows = state.shown_to(*link);
    let ui = &mut head.body();
    let (own, devices) = state.places();
    let here = shows.dir;
    let mut go = None;
    let mut new_pane = None;
    let mut toggle = None;
    let mut dropped = Vec::new();
    let mut drop_hint = None;
    let mut eject = None;
    let air = state.air.clone();
    // The bookmarks are listed as places are: by the name of the folder.
    let bookmarks: Vec<places::Place> = (state.bookmarks.iter())
        .map(|dir| places::Place {
            name: folder_name(dir),
            path: dir.clone(),
        })
        .collect();
    let bookmarks = std::sync::Arc::new(bookmarks);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let groups = [
                ("Bookmarks", "★", &bookmarks),
                ("Yours", "📁", &own),
                ("This machine", "🖴", &devices),
            ];
            for (heading, icon, places) in groups {
                if places.is_empty() {
                    continue;
                }
                ui.weak(heading);
                for place in places.iter() {
                    let on = here.as_deref() == Some(place.path.as_path());
                    // A disk says how much room it has left.
                    let disk = match heading == "This machine" {
                        true => state.disk(&place.path),
                        false => Default::default(),
                    };
                    let (label, hint) = match disk.space {
                        Some(space) => (
                            format!("{icon} {} · {} free", place.name, size::human(space.free)),
                            format!("{}\n{}", place.path.display(), space.text()),
                        ),
                        None => (
                            format!("{icon} {}", place.name),
                            place.path.display().to_string(),
                        ),
                    };
                    let r = ui
                        .add(egui::Button::selectable(on, label).truncate())
                        .on_hover_text(hint);
                    if r.clicked() {
                        go = Some(place.path.clone());
                    }
                    dropped.extend(crate::state::drop_on(
                        &r,
                        &place.path,
                        air.as_ref(),
                        &mut drop_hint,
                    ));
                    if r.middle_clicked() {
                        new_pane = Some(place.path.clone());
                    }
                    r.context_menu(|ui| {
                        if ui.button("Open in a new pane").clicked() {
                            new_pane = Some(place.path.clone());
                        }
                        if ui.button("Copy path").clicked() {
                            ui.ctx().copy_text(place.path.display().to_string());
                        }
                        if disk.eject
                            && ui
                                .button("Eject")
                                .on_hover_text(
                                    "Make it ready to be taken out: what was written to it \
                                     is on it, and nothing uses it any more",
                                )
                                .clicked()
                        {
                            eject = Some(place.path.clone());
                        }
                        ui.separator();
                        let label = match heading == "Bookmarks" {
                            true => "Take out of the bookmarks",
                            false => "Add to the bookmarks",
                        };
                        if ui.button(label).clicked() {
                            toggle = Some(place.path.clone());
                        }
                    });
                }
                ui.add_space(6.0);
            }
        });
    if let Some(to) = go {
        let tile = shows.tile;
        state.request(Action::Go { tile, to });
    }
    if let Some(to) = new_pane {
        state.request(Action::GoInNewPane(to));
    }
    if let Some(dir) = toggle {
        state.request(Action::ToggleBookmarkAt(dir));
    }
    if let Some(disk) = eject {
        state.request(Action::Start(ffss_core::ops::Job::Eject(disk)));
    }
    state.pending.extend(dropped);
    if drop_hint.is_some() {
        state.drop_hint = drop_hint;
    }
}

/// The Messages pane: what the status line said, the newest first.
fn messages(mut head: Head<'_>, state: &mut AppState) {
    let bar = head.bar();
    let any = !state.messages.is_empty();
    if bar
        .add_enabled(any, egui::Button::new("Copy all"))
        .on_hover_text("Copy every message, the oldest first")
        .clicked()
    {
        let mut lines: Vec<String> = state.messages.newest_first().map(|m| m.line()).collect();
        lines.reverse();
        bar.ctx().copy_text(lines.join("\n"));
    }
    if bar.add_enabled(any, egui::Button::new("Clear")).clicked() {
        state.messages.clear();
    }
    let ui = &mut head.body();
    if state.messages.is_empty() {
        ui.weak("What the status line says is kept here while ffss is open.");
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for m in state.messages.newest_first() {
                ui.horizontal(|ui| {
                    ui.weak(&m.at);
                    let text = match m.times {
                        1 => m.text.clone(),
                        n => format!("{} (×{n})", m.text),
                    };
                    match m.error {
                        true => ui.colored_label(ui.visuals().error_fg_color, text),
                        false => ui.label(text),
                    };
                });
            }
        });
}

/// How far a task is, in words: bytes where it copies, else things.
/// A task that copies and reads its copies again says how far both
/// are, and one that waits says so first.
fn how_far(task: &Task) -> String {
    let p = &task.progress;
    let (bytes, of) = (p.bytes.load(Relaxed), p.bytes_total.load(Relaxed));
    let far = match of {
        0 => {
            let (items, of) = (p.items.load(Relaxed), p.items_total.load(Relaxed));
            format!("{items} of {of}")
        }
        of if p.checking.load(Relaxed) => format!(
            "{} of {}, {} checked",
            size::human(bytes),
            size::human(of),
            size::human(p.checked.load(Relaxed))
        ),
        of => format!("{} of {}", size::human(bytes), size::human(of)),
    };
    match task.paused() {
        true => format!("Paused · {far}"),
        false => far,
    }
}

/// One of the lists of limits in the bar of the Search pane.
fn search_limit(
    ui: &mut Ui,
    salt: &str,
    choices: &[(&str, &str)],
    picked: &mut String,
    hover: &str,
) {
    let shown = (choices.iter())
        .find(|(_, word)| *word == picked.as_str())
        .map_or(picked.as_str(), |(label, _)| *label)
        .to_owned();
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .width(0.0)
        .show_ui(ui, |ui| {
            for (label, word) in choices {
                ui.selectable_value(picked, (*word).to_owned(), *label);
            }
        })
        .response
        .on_hover_text(hover);
}

/// As much of the end of `text` as is no wider than `room` in `font`,
/// after a … where its start was left out.
fn end_that_fits(ui: &Ui, text: &str, font: &egui::FontId, room: f32) -> String {
    let wide = |text: &str| {
        let color = ui.visuals().text_color();
        let galley = (ui.painter()).layout_no_wrap(text.to_owned(), font.clone(), color);
        galley.size().x
    };
    if wide(text) <= room {
        return text.to_owned();
    }
    // The fewest characters left out with which it fits.
    let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let (mut fits, mut too_wide) = (starts.len(), 0);
    while fits - too_wide > 1 {
        let middle = (fits + too_wide) / 2;
        match wide(&format!("…{}", &text[starts[middle]..])) <= room {
            true => fits = middle,
            false => too_wide = middle,
        }
    }
    match starts.get(fits) {
        Some(&at) => format!("…{}", &text[at..]),
        None => "…".to_owned(),
    }
}

/// Searches the tables for what a pane asks. A text to find inside
/// files starts the reading of them, which goes on beside the window.
fn search_tables(
    asked: SearchAsked,
    stamp: u64,
    tables: &[std::sync::Arc<ffss_core::index::Index>],
) -> SearchFound {
    use ffss_core::{contents, index::Query};
    let mut found = SearchFound {
        asked,
        stamp,
        error: None,
        nothing: false,
        hits: Vec::new(),
        total: 0,
        reading: None,
    };
    let asked = &found.asked;
    let query = Query::parse(&asked.text, asked.regex).and_then(|mut query| {
        for limit in asked.limits.iter().filter(|limit| !limit.is_empty()) {
            query.limit(limit)?;
        }
        Ok(query)
    });
    let inside = match asked.inside.is_empty() {
        true => Ok(None),
        false => contents::Text::new(&asked.inside, asked.regex).map(Some),
    };
    let (mut query, inside) = match (query, inside) {
        (Ok(query), Ok(inside)) => (query, inside),
        (Err(error), _) | (_, Err(error)) => {
            found.error = Some(error);
            return found;
        }
    };
    let never = std::sync::atomic::AtomicBool::new(false);
    let Some(inside) = inside else {
        found.nothing = query.is_empty();
        for table in tables {
            let some = table.matching(&query, SEARCH_SHOWN - found.hits.len(), &never);
            found.total += some.total;
            let hits = some.rows.into_iter();
            found
                .hits
                .extend(hits.map(|row| SearchHit::of(table, row, None)));
        }
        return found;
    };
    // With nothing asked of the names, every file is read.
    if query.is_empty() {
        let _ = query.limit("type:file");
    }
    let files = (tables.iter())
        .map(|table| {
            let rows = table.matching(&query, usize::MAX, &never).rows;
            (table.clone(), rows)
        })
        .collect();
    found.reading = Some(SearchReading(std::sync::Arc::new(SearchRun {
        search: contents::start(files, inside, SEARCH_SHOWN),
        tables: tables.to_vec(),
    })));
    found
}

/// The Search pane: what is asked of a name and of what is in a file,
/// and the user's files that it holds for, from the tables of names that
/// are kept in memory. They are listed in a table like the one of a
/// Files pane: a click on a heading orders it, the columns of the name
/// and of the line can be made wider, and a click on a row shows the
/// file in its folder.
fn search_pane(mut head: Head<'_>, tile: TileId, pane: &mut SearchPane, state: &mut AppState) {
    let bar = head.bar();
    let edit = egui::TextEdit::singleline(&mut pane.text)
        .hint_text("Part of a name")
        .desired_width(240.0);
    let edit = bar.add(edit).on_hover_text(
        "Lists the files and folders whose name contains this, whatever the case. \
         Of several words, each has to be in the name.\n\
         *.jpg or rome* is a pattern for the whole name: * is any run of characters, ? is one.\n\
         \"two words\" in quotes is one text.\n\
         Limits can be typed too: size:>10mb, size:1kb..2mb, date:today, date:7d, date:2026-11, \
         date:<2026, ext:jpg;png, type:picture, type:folder.\n\
         regex: makes the rest a regular expression",
    );
    if std::mem::take(&mut state.search_asked) {
        edit.request_focus();
    }
    let tick = bar.checkbox(&mut pane.read, "Inside files").on_hover_text(
        "Looks for a text inside the files too, in a box that this opens.          The files are read from the disk when you ask, which takes much longer          than looking through their names",
    );
    if pane.read {
        let inside = egui::TextEdit::singleline(&mut pane.inside)
            .hint_text("Text inside files")
            .desired_width(180.0);
        let inside = bar.add(inside).on_hover_text(
            "Reads the files that the rest asks for and lists those that have this text in them,              whatever the case, each with the first line that has it.              Files that are not text are left out: programs, pictures, films, archives,              and also PDF and office documents, whose text is packed.\n\
             Reading takes time: ask for a name, a kind or a size as well to read fewer files",
        );
        // The tick is followed by the text.
        if tick.changed() {
            inside.request_focus();
        }
    }
    let limits = [
        (
            "search kind",
            SEARCH_KINDS,
            &mut pane.kind,
            "Only this kind of file",
        ),
        (
            "search size",
            SEARCH_SIZES,
            &mut pane.size,
            "Only files of this size. Folders have none here",
        ),
        (
            "search date",
            SEARCH_DATES,
            &mut pane.date,
            "Only what was last changed then",
        ),
    ];
    for (salt, choices, picked, hover) in limits {
        search_limit(bar, salt, choices, picked, hover);
    }
    bar.checkbox(&mut pane.regex, "Regex").on_hover_text(
        "Reads both texts as regular expressions: ^report.*\\.pdf$ for a name, \
         TODO|FIXME for a text inside files",
    );
    let mut all = pane.all(state.names.all);
    let key = state.keymap.text(Cmd::SearchNames);
    let switch = bar.checkbox(&mut all, "All disks").on_hover_text(format!(
        "Looks through every disk of this machine, not only your home folder. \
         {key} switches while the search has the keys. \
         Edit > Search names in all disks says which of the two a search starts with"
    ));
    if switch.changed() {
        pane.switch(state.names.all);
    }
    let all = pane.all(state.names.all);
    if all {
        state.read_names_of_all_disks();
    }
    let ui = &mut head.body();
    let reading = state.names.reading();
    if reading.is_some() {
        // The count moves on without anything else asking for a frame.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
    let tables: Vec<_> = (state.names.searched(all).into_iter().cloned()).collect();
    if tables.is_empty() {
        ui.weak(match reading {
            Some(read) => format!(
                "Reading the names of your files: {} so far…",
                size::thousands(read)
            ),
            None => "The names of your files were not read, so there is nothing to search.".into(),
        });
        return;
    }
    let asked = SearchAsked {
        text: pane.text.trim().to_owned(),
        // The text stays in its box while the tick is off, and is not
        // looked for.
        inside: match pane.read {
            true => pane.inside.clone(),
            false => String::new(),
        },
        regex: pane.regex,
        limits: [pane.kind.clone(), pane.size.clone(), pane.date.clone()],
        all,
    };
    let stamp = state.names.stamp();
    // Files are not read again for each change of the tables: reading
    // them is the long part, and what was found stays until what is
    // asked changes.
    let same = |f: &std::sync::Arc<SearchFound>| {
        f.asked == asked && (f.stamp == stamp || f.reading.is_some())
    };
    if !pane.found.as_ref().is_some_and(same) {
        pane.found = Some(std::sync::Arc::new(search_tables(asked, stamp, &tables)));
    }
    // The files found inside so far, when there are more than listed.
    if let Some(found) = &pane.found
        && let Some(run) = &found.reading
        && run.0.search.count() != found.hits.len()
    {
        let hits: Vec<SearchHit> = (run.0.search.found().into_iter())
            .map(|hit| {
                let line = format!("{}: {}", hit.line.number, hit.line.text);
                SearchHit::of(&run.0.tables[hit.table], hit.row, Some(line))
            })
            .collect();
        pane.found = Some(std::sync::Arc::new(SearchFound {
            asked: found.asked.clone(),
            stamp: found.stamp,
            error: None,
            nothing: false,
            total: hits.len(),
            hits,
            reading: found.reading.clone(),
        }));
    }
    let Some(found) = pane.found.clone() else {
        return;
    };
    // The other disks take longer than the home folder the first time.
    if all && state.names.disks_coming() {
        ui.weak(format!(
            "Reading the names on the other disks: {} so far. What is listed is from the disks read.",
            size::thousands(reading.unwrap_or(0))
        ));
    }
    if let Some(error) = &found.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
        return;
    }
    if found.nothing {
        let known: usize = tables.iter().map(|table| table.len()).sum();
        let roots: Vec<String> = (tables.iter())
            .map(|table| table.root().display().to_string())
            .collect();
        ui.weak(format!(
            "Type a part of a name. {} names under {} are known.",
            size::thousands(known as u64),
            roots.join(" and ")
        ));
        return;
    }
    match &found.reading {
        None => {
            ui.weak(match (found.total, found.hits.len()) {
                (0, _) => "Nothing was found.".to_owned(),
                (total, shown) if total > shown => format!(
                    "{} found, the first {} listed",
                    size::thousands(total as u64),
                    size::thousands(shown as u64)
                ),
                (total, _) => format!("{} found", size::thousands(total as u64)),
            });
        }
        Some(run) => {
            let search = &run.0.search;
            let (files, read) = (search.files, search.read.load(Relaxed));
            let count = size::thousands(found.hits.len() as u64);
            let of = match files {
                1 => "1 file".to_owned(),
                files => format!("{} files", size::thousands(files)),
            };
            if !search.is_done() {
                // It moves on without anything else asking for a frame.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
                ui.horizontal(|ui| {
                    if ui
                        .button("Stop reading")
                        .on_hover_text("What was found so far stays listed")
                        .clicked()
                    {
                        search.stop.store(true, Relaxed);
                    }
                    ui.weak(format!(
                        "Reading {of}: {} read, {count} found…",
                        size::thousands(read)
                    ));
                });
            } else {
                let mut said = match () {
                    _ if search.is_full() => format!(
                        "The first {count} files found with this text are listed. \
                         There may be more: ask for less to find them."
                    ),
                    _ if read < files => format!(
                        "Stopped after {} of {of}: {count} found",
                        size::thousands(read)
                    ),
                    _ if found.hits.is_empty() => format!("None of {of} has this text."),
                    _ => format!("{count} found in {of}"),
                };
                match search.unreadable.load(Relaxed) {
                    0 => {}
                    unreadable => said.push_str(&format!(
                        " {} could not be read.",
                        size::thousands(unreadable)
                    )),
                }
                ui.weak(said);
            }
        }
    }
    if found.hits.is_empty() {
        return;
    }
    let same = |o: &SearchOrdered| std::sync::Arc::ptr_eq(&o.of, &found) && o.sort == pane.sort;
    if !pane.ordered.as_ref().is_some_and(same) {
        pane.ordered = Some(SearchOrdered {
            rows: std::sync::Arc::new(search_order(&found.hits, pane.sort)),
            of: found.clone(),
            sort: pane.sort,
        });
    }
    let order = match &pane.ordered {
        Some(ordered) => ordered.rows.clone(),
        None => return,
    };
    // The line that has the text is a column only while a text is
    // looked for inside files.
    let lines = found.reading.is_some();
    let mut sort = pane.sort;
    let mut go = None;
    let mut open = None;
    let row = files::row_height(ui);
    let (size_width, date_width) = files::size_and_date_width(ui);
    let list_font = fonts::list_font(ui.style());
    let tints = state.kinds.tints(ui, &state.desktop, &state.wake);
    let room = ui.available_width();
    // The name and the line start with a share of the pane and are made
    // wider by hand; the folder takes what is left.
    let column = |share: f32| {
        Column::initial((room * share).clamp(120.0, 480.0))
            .at_least(60.0)
            .resizable(true)
            .clip(true)
    };
    let mut table = TableBuilder::new(ui)
        // The widths are kept for each pane, and apart for the table
        // that has a column more.
        .id_salt(("search", tile, lines))
        .striped(true)
        .sense(egui::Sense::click())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink([false, false])
        .column(column(if lines { 0.24 } else { 0.32 }));
    if lines {
        table = table.column(column(0.28));
    }
    table
        .column(Column::remainder().at_least(80.0).clip(true))
        .column(Column::exact(size_width))
        .column(Column::exact(date_width))
        .header(row, |mut header| {
            let mut heading = |header: &mut egui_extras::TableRow<'_, '_>, by, label: &str| {
                header.col(|ui| {
                    let on = sort.filter(|sort| sort.by == by);
                    let named = format!("Order what was found by {label}");
                    if files::column_heading(ui, label, on.map(|s| s.descending), named) {
                        sort = Some(SearchSort {
                            by,
                            // Sizes and dates start with the largest and
                            // the newest.
                            descending: match on {
                                Some(on) => !on.descending,
                                None => matches!(by, SearchBy::Size | SearchBy::Changed),
                            },
                        });
                    }
                });
            };
            heading(&mut header, SearchBy::Name, "Name");
            if lines {
                header.col(|ui| {
                    ui.label(RichText::new("Line").strong()).on_hover_text(
                        "The first line of the file that has the text, after its number",
                    );
                });
            }
            heading(&mut header, SearchBy::Folder, "Folder");
            heading(&mut header, SearchBy::Size, "Size");
            heading(&mut header, SearchBy::Changed, "Changed");
        })
        .body(|body| {
            body.rows(row, order.len(), |mut row| {
                let hit = &found.hits[order[row.index()] as usize];
                let weak = |text: String| {
                    let text = RichText::new(text).weak().font(list_font.clone());
                    egui::Label::new(text).selectable(false).truncate()
                };
                row.col(|ui| {
                    let color =
                        (tints.of(&hit.name, hit.folder)).unwrap_or(ui.visuals().text_color());
                    let name = files::icon_and_name(ui, hit.icon(), &hit.name, color);
                    let name = egui::Label::new(name).selectable(false).truncate();
                    if ui.add(name.sense(egui::Sense::click())).clicked() {
                        go = Some(hit.path.clone());
                    }
                });
                if lines {
                    row.col(|ui| {
                        ui.add(weak(hit.line.clone().unwrap_or_default()));
                    });
                }
                row.col(|ui| {
                    // Where a folder is says most at its end, so that is
                    // what stays when the column is too narrow for it.
                    let room = ui.available_width();
                    let shown = end_that_fits(ui, &hit.within, &list_font, room);
                    let cut = shown.len() != hit.within.len();
                    let r = ui.add(weak(shown));
                    if cut {
                        r.on_hover_text(&hit.within);
                    }
                });
                row.col(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let size = match hit.folder {
                            true => String::new(),
                            false => size::human(hit.size),
                        };
                        ui.add(weak(size));
                    });
                });
                row.col(|ui| {
                    ui.add(weak(hit.modified.map(when).unwrap_or_default()));
                });
                let r = row.response();
                if r.clicked() {
                    go = Some(hit.path.clone());
                }
                r.context_menu(|ui| {
                    if ui.button("Show in its folder").clicked() {
                        go = Some(hit.path.clone());
                    }
                    if !hit.folder && ui.button("Open with its usual program").clicked() {
                        open = Some(hit.path.clone());
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(hit.path.display().to_string());
                    }
                });
            });
        });
    pane.sort = sort;
    // The table can be behind the disk: only what is still there is gone
    // to or opened.
    let (go, open) = (go.map(Action::ShowInFiles), open.map(Action::Open));
    if let Some(action) = go.or(open) {
        let (Action::ShowInFiles(path) | Action::Open(path)) = &action else {
            return;
        };
        match ffss_core::archive::exists(path) {
            true => state.request(action),
            false => state.info(format!(
                "{} is not there any more. Read the folders again (F5) to search what is there now",
                path.display()
            )),
        }
    }
}

fn tasks(mut head: Head<'_>, state: &mut AppState) {
    let bar = head.bar();
    let over = state.tasks.len() - state.running();
    if bar
        .add_enabled(over > 0, egui::Button::new("Clear finished"))
        .on_hover_text("Take the tasks that are over off the list")
        .clicked()
    {
        state.request(Action::ClearTasks);
    }
    let mut queue = state.queue;
    let r = bar
        .checkbox(&mut queue, "One at a time")
        .on_hover_text(crate::QUEUE_HINT);
    if r.changed() {
        state.request(Action::ToggleQueue);
    }
    let mut verify = state.verify;
    let r = bar
        .checkbox(&mut verify, "Verify copies")
        .on_hover_text(crate::VERIFY_HINT);
    if r.changed() {
        state.request(Action::ToggleVerify);
    }
    let ui = &mut head.body();
    if state.tasks.is_empty() {
        ui.weak("Nothing is being copied, moved or deleted.");
        return;
    }
    // A running task moves on without anything else asking for a frame.
    if state.running() > 0 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let mut stop = None;
    let mut as_admin = None;
    let mut asked = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for task in state.tasks.iter().rev() {
                let title = match task.admin {
                    true => format!("{}, as the administrator", task.job.title()),
                    false => task.job.title(),
                };
                ui.label(RichText::new(title).strong());
                match &task.outcome {
                    None if task.waiting => {
                        ui.horizontal(|ui| {
                            if ui
                                .button("Start now")
                                .on_hover_text("Do not wait for the copies before it")
                                .clicked()
                            {
                                asked = Some(Action::StartTask(task.id));
                            }
                            if ui
                                .button("Remove")
                                .on_hover_text("Take it off the list. Nothing of it was done yet")
                                .clicked()
                            {
                                stop = Some(task.id);
                            }
                            ui.weak("Waits for the copies before it");
                        });
                    }
                    None => {
                        ui.horizontal(|ui| {
                            let stopping = task.progress.stop.load(Relaxed);
                            let label = if stopping { "Stopping…" } else { "Stop" };
                            if ui
                                .add_enabled(!stopping, egui::Button::new(label))
                                .on_hover_text("What was done so far stays as it is")
                                .clicked()
                            {
                                stop = Some(task.id);
                            }
                            let (label, hint) = match task.paused() {
                                true => ("Resume", "Go on from where it waits"),
                                false => (
                                    "Pause",
                                    "Wait here until asked to go on. The piece that is being \
                                     copied is copied first",
                                ),
                            };
                            if ui
                                .add_enabled(!stopping, egui::Button::new(label))
                                .on_hover_text(hint)
                                .clicked()
                            {
                                asked = Some(Action::PauseTask(task.id));
                            }
                            let bar = egui::ProgressBar::new(task.progress.part())
                                .text(how_far(task))
                                .desired_width(ui.available_width());
                            ui.add(bar);
                        });
                        ui.add(
                            egui::Label::new(RichText::new(task.progress.now()).weak()).truncate(),
                        );
                    }
                    Some(outcome) => {
                        let said = outcome.summary(&task.job);
                        match outcome.errors.is_empty() {
                            true => ui.weak(said),
                            false => ui.colored_label(ui.visuals().error_fg_color, said),
                        };
                        if outcome.errors.len() > 1 {
                            let all = format!("All {} problems", outcome.errors.len());
                            egui::CollapsingHeader::new(all)
                                .id_salt(("task problems", task.id))
                                .show(ui, |ui| {
                                    for error in &outcome.errors {
                                        ui.label(error);
                                    }
                                });
                        }
                        if let Some(job) = &task.again
                            && ui
                                .button("Do it as the administrator")
                                .on_hover_text(
                                    "You may not do this here, and the administrator of this \
                                     computer may: the system asks for the password",
                                )
                                .clicked()
                        {
                            as_admin = Some((task.id, job.clone()));
                        }
                    }
                }
                ui.separator();
            }
        });
    if let Some(id) = stop {
        state.request(Action::StopTask(id));
    }
    if let Some(action) = asked {
        state.request(action);
    }
    if let Some((id, job)) = as_admin {
        // Offered once: the task that takes it over says how it went.
        if let Some(task) = state.tasks.iter_mut().find(|task| task.id == id) {
            task.again = None;
        }
        state.request(Action::AsAdmin(job));
    }
}

/// The Trash pane: what is in the trash of the system, what went there
/// last first. A click selects a thing, and the bar puts what is
/// selected back where it was or deletes it for good.
fn trash_pane(mut head: Head<'_>, pane: &mut TrashPane, state: &mut AppState) {
    use ffss_core::ops::Job;
    use ffss_core::trashed::{self, Item};
    let listed = state.trash();
    let items: std::sync::Arc<Vec<Item>> = match &listed {
        Some(Ok(items)) => items.clone(),
        _ => Default::default(),
    };
    // What left the trash is not selected any more.
    pane.selected
        .retain(|id| items.iter().any(|item| item.id == *id));
    let chosen = |selected: &BTreeSet<std::ffi::OsString>| -> Vec<Item> {
        (items.iter())
            .filter(|item| selected.contains(&item.id))
            .cloned()
            .collect()
    };
    let any = !pane.selected.is_empty();
    let bar = head.bar();
    if bar
        .add_enabled(any, egui::Button::new("Put back"))
        .on_hover_text("Put what is selected back into the folder it was in")
        .clicked()
    {
        state.request(Action::Start(Job::PutBack(chosen(&pane.selected))));
    }
    if bar
        .add_enabled(any, egui::Button::new("Delete for good…"))
        .on_hover_text("Delete what is selected from the trash")
        .clicked()
    {
        state.request(Action::AskPurge(chosen(&pane.selected)));
    }
    // The trash of a Mac cannot be listed, and can still be emptied.
    let empties = !items.is_empty() || !trashed::READABLE;
    if bar
        .add_enabled(empties, egui::Button::new("Empty the trash…"))
        .on_hover_text("Delete everything in the trash for good")
        .clicked()
    {
        state.request(Action::AskEmptyTrash);
    }
    let ui = &mut head.body();
    match &listed {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Reading the trash…");
            });
            return;
        }
        Some(Err(why)) if !trashed::READABLE => {
            ui.weak(why);
            return;
        }
        Some(Err(why)) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            return;
        }
        Some(Ok(items)) if items.is_empty() => {
            ui.weak("The trash is empty.");
            return;
        }
        Some(Ok(_)) => {}
    }
    ui.weak(match (items.len(), pane.selected.len()) {
        (1, 0) => "1 item. Click one to select it.".to_owned(),
        (n, 0) => format!(
            "{} items. Click one to select it.",
            size::thousands(n as u64)
        ),
        (n, some) => format!(
            "{} of {} selected",
            size::thousands(some as u64),
            size::thousands(n as u64)
        ),
    });
    let mut put_back = None;
    let mut purge = None;
    let mut show = None;
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, height, items.len(), |ui, rows| {
            for item in &items[rows] {
                let on = pane.selected.contains(&item.id);
                let went = match item.when {
                    0 => String::new(),
                    secs => {
                        let at = std::time::UNIX_EPOCH
                            + std::time::Duration::from_secs(secs.unsigned_abs());
                        format!("{} · ", when(at))
                    }
                };
                ui.horizontal(|ui| {
                    let r = ui.add(egui::Button::selectable(on, item.shown()));
                    let from = format!("{went}from {}", item.folder.display());
                    ui.add(egui::Label::new(RichText::new(from).weak()).truncate());
                    if r.clicked() && !pane.selected.remove(&item.id) {
                        pane.selected.insert(item.id.clone());
                    }
                    r.context_menu(|ui| {
                        if ui.button("Put back").clicked() {
                            put_back = Some(item.clone());
                        }
                        if ui.button("Delete for good…").clicked() {
                            purge = Some(item.clone());
                        }
                        if ui.button("Show the folder it was in").clicked() {
                            show = Some(item.folder.clone());
                        }
                    });
                });
            }
        });
    if let Some(item) = put_back {
        state.request(Action::Start(Job::PutBack(vec![item])));
    }
    if let Some(item) = purge {
        state.request(Action::AskPurge(vec![item]));
    }
    if let Some(folder) = show {
        state.request(Action::ShowInFiles(folder));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ffss_ui::pane::Pane as _;

    /// Panes locked to a Files pane, each kind that can be, and a
    /// Preview pane anchored to another.
    fn locked_panes() -> Vec<Pane> {
        let link = Link {
            lock: Some(TileId::from_u64(7)),
        };
        let mut space = SpacePane::default();
        space.link = link;
        vec![
            Pane::Parent(link),
            Pane::Places(link),
            Pane::Preview(PreviewPane {
                link,
                anchor: Some(TileId::from_u64(9)),
                plain: true,
            }),
            Pane::Space(space),
        ]
    }

    #[test]
    fn a_locked_pane_is_the_same_after_it_is_kept_as_eframe_keeps_it() {
        for pane in locked_panes() {
            let text = ron::ser::to_string(&pane).unwrap();
            let back: Pane = ron::from_str(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(back, pane, "{text}");
        }
    }

    #[test]
    fn a_locked_pane_as_an_older_ffss_kept_it_is_read() {
        let older = [
            r#"{"kind":"Parent","lock":Some((7))}"#,
            r#"{"kind":"Places","lock":Some((7))}"#,
            r#"{"kind":"Preview","lock":Some((7)),"anchor":Some((9)),"plain":true}"#,
            r#"{"kind":"Space","lock":Some((7))}"#,
        ];
        for (text, pane) in older.iter().zip(locked_panes()) {
            let back: Pane = ron::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(back, pane, "{text}");
        }
    }

    #[test]
    fn below_is_the_folder_under_the_cursor_or_the_one_last_gone_up_from() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::create_dir_all(at.join("docs/tax")).unwrap();
        std::fs::create_dir(at.join("photos")).unwrap();
        std::fs::write(at.join("notes.txt"), "").unwrap();
        let listing = list::read(at).unwrap();
        let mut pane = FilesPane::at(at.join("docs/tax"));
        pane.go_up();
        pane.go_up();
        // The cursor is on the folder that was left.
        assert_eq!(pane.below(&listing), Some(at.join("docs")));
        // On another folder it is that one, and a file is no way down.
        pane.cursor = Some("photos".into());
        assert_eq!(pane.below(&listing), Some(at.join("photos")));
        pane.cursor = Some("notes.txt".into());
        assert_eq!(pane.below(&listing), Some(at.join("docs")));
        // Gone into again, the way down goes on to where it came from.
        pane.go(at.join("docs"));
        let docs = list::read(&at.join("docs")).unwrap();
        assert_eq!(pane.cursor, None);
        assert_eq!(pane.below(&docs), Some(at.join("docs/tax")));
        // A pane that was nowhere else has no way down.
        assert_eq!(FilesPane::at(at.into()).below(&listing), None);
    }

    #[test]
    fn a_files_pane_goes_into_folders_back_forward_and_up() {
        let mut pane = FilesPane::at("/home/anna".into());
        pane.filter = "x".into();
        pane.go("/home/anna/docs".into());
        assert_eq!(pane.filter, "");
        pane.go("/home/anna/docs/tax".into());
        assert_eq!(pane.back.len(), 2);
        assert!(pane.go_back());
        assert_eq!(pane.dir, Path::new("/home/anna/docs"));
        assert!(pane.go_forward());
        assert_eq!(pane.dir, Path::new("/home/anna/docs/tax"));
        assert!(!pane.go_forward());
        // Going up leaves the cursor on the folder that was left.
        assert!(pane.go_up());
        assert_eq!(pane.dir, Path::new("/home/anna/docs"));
        assert_eq!(pane.cursor.as_deref(), Some("tax"));
        assert!(pane.reveal);
        // Going somewhere new forgets where forward led.
        pane.go_back();
        pane.go("/tmp".into());
        assert!(pane.forward.is_empty());
        // Going to where it is changes nothing.
        let before = pane.clone();
        pane.go("/tmp".into());
        assert_eq!(pane, before);
        let mut root = FilesPane::at("/".into());
        assert!(!root.go_up());
        assert!(!root.go_back());
    }

    #[test]
    fn panes_are_saved_with_what_they_show() {
        let mut files = FilesPane::at("/home/anna".into());
        files.hidden = true;
        files.back.push("/".into());
        files.cursor = Some("docs".into());
        let pane = Pane::Files(files);
        let json = serde_json::to_string(&pane).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"Files","dir":"/home/anna","sort":{"by":"name","descending":false},"hidden":true}"#
        );
        // Where it has been and its cursor are for the session only.
        let back: Pane = serde_json::from_str(&json).unwrap();
        let Pane::Files(back) = back else {
            panic!("a Files pane")
        };
        assert_eq!(back.dir, Path::new("/home/anna"));
        assert!(back.hidden && back.back.is_empty() && back.cursor.is_none());
        // One saved before it had an order or a filter.
        let old: Pane = serde_json::from_str(r#"{"kind":"Files","dir":"/tmp"}"#).unwrap();
        assert_eq!(old, Pane::files("/tmp".into()));
        for kind in PaneKind::all() {
            let pane = Pane::new(*kind);
            assert_eq!(pane.kind(), *kind);
            let json = serde_json::to_string(&pane).unwrap();
            assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), pane);
        }
        assert_eq!(Pane::files("/home/anna".into()).default_title(), "anna");
        assert_eq!(Pane::files("/".into()).default_title(), "/");
        assert_eq!(Pane::new(PaneKind::Preview).default_title(), "Preview");
    }

    #[test]
    fn the_order_of_the_columns_is_saved_where_the_user_changed_it() {
        // A pane saved before columns could be moved reads as it did.
        let json = r#"{"dir":"/home/anna","columns":{"no_size":true}}"#;
        let mut pane: FilesPane = serde_json::from_str(json).unwrap();
        assert!(pane.columns.order.is_usual() && pane.columns.no_size);
        assert_eq!(pane.folders_first, None);
        assert!(!serde_json::to_string(&pane).unwrap().contains("order"));
        pane.columns.order.put(Col::Name, None);
        pane.columns.order.put(Col::Tags, Some(Col::Size));
        let order = [Col::Tags, Col::Size, Col::Changed, Col::Name];
        assert_eq!(pane.columns.order.iter().collect::<Vec<_>>(), order);
        pane.folders_first = Some(false);
        let json = serde_json::to_string(&pane).unwrap();
        assert!(
            json.contains(r#""order":["tags","size","changed","name"]"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<FilesPane>(&json).unwrap(), pane);
        // An order with a column twice, one of another version and
        // some left out still has each column once.
        let odd: ColumnOrder = serde_json::from_str(r#"["size","owner","size"]"#).unwrap();
        let order = [Col::Size, Col::Name, Col::Changed, Col::Tags];
        assert_eq!(odd.iter().collect::<Vec<_>>(), order);
    }

    #[test]
    fn a_lock_to_a_files_pane_is_saved_with_the_pane() {
        // One that follows is saved as before there were locks, and one
        // saved then follows.
        let follows = Pane::Preview(PreviewPane::default());
        let json = serde_json::to_string(&follows).unwrap();
        assert_eq!(json, r#"{"kind":"Preview"}"#);
        assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), follows);
        let lock = Some(TileId::from_u64(7));
        for locked in [
            Pane::Parent(Link { lock }),
            Pane::Preview(PreviewPane {
                link: Link { lock },
                ..Default::default()
            }),
            Pane::Places(Link { lock }),
        ] {
            let json = serde_json::to_string(&locked).unwrap();
            assert!(json.ends_with(r#","lock":7}"#), "{json}");
            assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), locked);
            assert_eq!(locked.link(), Some(Link { lock }));
        }
        assert_eq!(Pane::Tasks.link(), None);
        assert_eq!(Pane::files("/tmp".into()).link_mut(), None);
        // An anchor to another Preview pane is saved beside the lock.
        let anchored = Pane::Preview(PreviewPane {
            link: Link { lock },
            anchor: Some(TileId::from_u64(9)),
            plain: false,
        });
        let json = serde_json::to_string(&anchored).unwrap();
        assert_eq!(json, r#"{"kind":"Preview","lock":7,"anchor":9}"#);
        assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), anchored);
        // And that it shows a page or a tree as its text, where it does.
        let plain = Pane::Preview(PreviewPane {
            plain: true,
            ..Default::default()
        });
        let json = serde_json::to_string(&plain).unwrap();
        assert_eq!(json, r#"{"kind":"Preview","plain":true}"#);
        assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), plain);
    }

    #[test]
    fn a_list_says_how_much_is_in_it() {
        let entry = |name: &str, kind, bytes| Entry {
            name: name.into(),
            file_name: name.into(),
            kind,
            link: false,
            size: (kind == EntryKind::File).then_some(bytes),
            modified: None,
            names: 1,
            complete: true,
            hidden: false,
            program: false,
        };
        let all = [
            entry("a", EntryKind::Folder, 0),
            entry("b", EntryKind::File, 1024),
            entry("c", EntryKind::File, 512),
        ];
        let refs: Vec<&Entry> = all.iter().collect();
        assert_eq!(counted(&refs), "1 folder, 2 files, 1.5 kB");
        assert_eq!(counted(&refs[..1]), "1 folder");
        assert_eq!(counted(&refs[1..2]), "1 file, 1.0 kB");
        assert_eq!(counted(&[]), "Nothing here");
    }

    #[test]
    fn what_was_found_is_ordered_by_a_column() {
        let at = |secs| std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let hit = |within: &str, name: &str, folder, size, changed| SearchHit {
            path: Path::new(within).join(name),
            name: name.to_owned(),
            within: within.to_owned(),
            folder,
            size,
            modified: Some(at(changed)),
            line: None,
        };
        let hits = [
            hit("/home/anna/b", "photo 10.jpg", false, 300, 30),
            hit("/home/anna/a", "Photo 9.jpg", false, 100, 40),
            hit("/home/anna", "photos", true, 0, 10),
            hit("/home/anna/a", "notes.txt", false, 100, 20),
        ];
        let order = |by, descending| search_order(&hits, Some(SearchSort { by, descending }));
        // With no order asked for, they stay as they were found.
        assert_eq!(search_order(&hits, None), [0, 1, 2, 3]);
        // Names as a Files pane orders them: 9 before 10, whatever the case.
        assert_eq!(order(SearchBy::Name, false), [3, 1, 0, 2]);
        assert_eq!(order(SearchBy::Name, true), [2, 0, 1, 3]);
        // By folder, and by name within one.
        assert_eq!(order(SearchBy::Folder, false), [2, 3, 1, 0]);
        // A folder has no size, and the same sizes stay as found.
        assert_eq!(order(SearchBy::Size, false), [2, 1, 3, 0]);
        assert_eq!(order(SearchBy::Size, true), [0, 1, 3, 2]);
        assert_eq!(order(SearchBy::Changed, true), [1, 0, 3, 2]);
    }

    #[test]
    fn a_search_pane_keeps_its_order_and_loads_without_one() {
        let pane: SearchPane = serde_json::from_str(r#"{"text":"anna"}"#).unwrap();
        assert_eq!(pane.sort, None);
        let pane = SearchPane {
            sort: Some(SearchSort {
                by: SearchBy::Size,
                descending: true,
            }),
            ..pane
        };
        let saved = serde_json::to_string(&pane).unwrap();
        let back: SearchPane = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.sort, pane.sort);
    }
}
