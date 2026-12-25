//! The Search pane: what is asked of a name and of what is in a file,
//! and the user's files that it holds for, from the tables of names
//! that are kept in memory (`ffss_core::index`).
//!
//! - **The tables are looked through beside the window** ([`Job`]): a
//!   table of millions of names takes a moment, and each letter typed
//!   asks again. What was found before stays listed until the new
//!   answer is there, and a search nobody waits for any more is
//!   stopped.
//! - **A search left open follows the tables only so often**
//!   ([`look_again`]): they change each second on a busy disk, and
//!   looking through millions of names (and for names close to what was
//!   typed) each time keeps a core busy while nobody types.
//! - **What is listed is the start of all that was found** in the order
//!   the pane asks for, the best fit first unless a heading was
//!   clicked: the tables order all of it, so the largest listed are the
//!   largest there are. **List more** asks for a longer start.
//! - **What was typed is marked in each name**, and in the line of a
//!   file that has the text.
//! - **A search can be kept to one folder** ([`SearchPane::under`]) and
//!   passes over what is in folders the user named ([`Searches::skip`]),
//!   saying how many it left out.
//! - **The searches used lately and the ones the user saved**
//!   ([`Searches`]) are in a menu of the pane, and are kept between
//!   runs.
//!
//! - **The keys of Search names go to a Search pane** as far as the user
//!   chose ([`reach_label`]): any one there is, one of the workspace
//!   that shows or of a drawer, only one that shows, or a new one each
//!   time.
//!
//! They are listed in a table like the one of a Files pane: a click on
//! a heading orders it, the columns of the name and of the line can be
//! made wider, and a click on a row shows the file in its folder.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_tiles::TileId;
use ffss_core::index::{self, Index, Query};
use ffss_core::{contents, list, size};
use ffss_ui::desk::Reach;
use ffss_ui::fonts;
use ffss_ui::shell::Head;
use serde::{Deserialize, Serialize};

use crate::commands::Cmd;
use crate::files;
use crate::panes::when;
use crate::state::{Action, AppState, Wake};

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
    /// The folder it is kept to: only what is under it is found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<PathBuf>,
    /// What the table of what was found is ordered by. None is the best
    /// fit first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SearchSort>,
    /// How many more than the usual number are listed, asked for with
    /// **List more**.
    #[serde(skip)]
    more: usize,
    /// Whether what is in the folders that a search passes over is
    /// listed this once.
    #[serde(skip)]
    with_skipped: bool,
    /// What was found for what was asked in the tables as they were
    /// then.
    #[serde(skip)]
    found: Option<Same<SearchFound>>,
    /// The search that is running beside the window.
    #[serde(skip)]
    job: Option<Same<Job>>,
    /// The order what was found is shown in.
    #[serde(skip)]
    ordered: Option<SearchOrdered>,
    /// What was found that is selected, with Ctrl or Shift and a click,
    /// to be shown in a Files pane together.
    #[serde(skip)]
    picked: std::collections::BTreeSet<PathBuf>,
    /// The row a range selected with Shift starts at.
    #[serde(skip)]
    anchor: Option<usize>,
    /// The search the selection is of.
    #[serde(skip)]
    picked_in: Option<SearchAsked>,
}

/// Something shared that is the same only as itself: what a pane holds
/// of a search is not compared part by part.
pub(crate) struct Same<T>(pub(crate) Arc<T>);

impl<T> Clone for Same<T> {
    fn clone(&self) -> Self {
        Same(self.0.clone())
    }
}

impl<T> PartialEq for Same<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> std::fmt::Debug for Same<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(std::any::type_name::<T>())
    }
}

impl<T> std::ops::Deref for Same<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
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

impl SearchSort {
    /// The same as the tables of names are asked for it.
    fn order(self) -> index::Order {
        index::Order {
            by: match self.by {
                SearchBy::Name => index::By::Name,
                SearchBy::Folder => index::By::Folder,
                SearchBy::Size => index::By::Size,
                SearchBy::Changed => index::By::Changed,
            },
            descending: self.descending,
        }
    }

    /// Which way a column is ordered at the first click: sizes and
    /// dates start with the largest and the newest.
    fn first(by: SearchBy) -> SearchSort {
        SearchSort {
            by,
            descending: matches!(by, SearchBy::Size | SearchBy::Changed),
        }
    }

    /// The order after a click on the heading of `by`: one way, the
    /// other way, and then the best fit first again.
    fn after_click(now: Option<SearchSort>, by: SearchBy) -> Option<SearchSort> {
        let first = SearchSort::first(by);
        match now.filter(|now| now.by == by) {
            None => Some(first),
            Some(now) if now == first => Some(SearchSort {
                by,
                descending: !first.descending,
            }),
            Some(_) => None,
        }
    }
}

/// The rows of what was found in the order they are shown in, kept
/// until what was found or the order changes.
#[derive(Debug, Clone)]
struct SearchOrdered {
    of: Same<SearchFound>,
    sort: Option<SearchSort>,
    rows: Arc<Vec<u32>>,
}

impl PartialEq for SearchOrdered {
    fn eq(&self, other: &Self) -> bool {
        self.of == other.of && self.sort == other.sort
    }
}

/// The rows of `hits` in the order `sort` asks for. Names and folders
/// are ordered as the Files pane orders names, and what is the same in
/// the column stays in the order it was found in. Folders, which have no
/// size here, are the smallest.
///
/// This orders the files found with a text inside them, which come one
/// by one as they are read. Names alone are ordered by the tables, over
/// all that was found (`ffss_core::index::find`).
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

/// A search as it is kept to be asked again: what the boxes and the
/// lists of a Search pane hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The text inside files. Files are read when there is one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub inside: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub regex: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub size: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<PathBuf>,
}

impl Kept {
    /// What `pane` asks now.
    fn of(pane: &SearchPane) -> Kept {
        Kept {
            text: pane.text.trim().to_owned(),
            inside: match pane.read {
                true => pane.inside.clone(),
                false => String::new(),
            },
            regex: pane.regex,
            kind: pane.kind.clone(),
            size: pane.size.clone(),
            date: pane.date.clone(),
            under: pane.under.clone(),
        }
    }

    /// Makes `pane` ask it.
    fn put(&self, pane: &mut SearchPane) {
        pane.text = self.text.clone();
        pane.inside = self.inside.clone();
        pane.read = !self.inside.is_empty();
        pane.regex = self.regex;
        pane.kind = self.kind.clone();
        pane.size = self.size.clone();
        pane.date = self.date.clone();
        pane.under = self.under.clone();
    }

    /// Whether it asks for nothing.
    fn is_empty(&self) -> bool {
        let Kept {
            text,
            inside,
            regex: _,
            kind,
            size,
            date,
            under: _,
        } = self;
        [text, inside, kind, size, date]
            .iter()
            .all(|part| part.is_empty())
    }

    /// It in a line, for a menu.
    fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.text.is_empty() {
            parts.push(self.text.clone());
        }
        if !self.inside.is_empty() {
            parts.push(format!("with \u{201c}{}\u{201d} inside", self.inside));
        }
        for limit in [&self.kind, &self.size, &self.date] {
            if !limit.is_empty() {
                parts.push(limit.clone());
            }
        }
        if self.regex {
            parts.push("regex".to_owned());
        }
        if let Some(dir) = &self.under {
            parts.push(format!("in {}", folder_name(dir)));
        }
        parts.join(" \u{b7} ")
    }
}

/// The name of a folder, or the whole of a path that has none.
fn folder_name(dir: &Path) -> String {
    match dir.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => dir.display().to_string(),
    }
}

/// How many of the searches used lately are kept.
const RECENT_KEPT: usize = 15;

/// What the user keeps of searches, between runs: the ones saved, the
/// ones used lately, and the folders a search passes over.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Searches {
    /// The searches the user saved, in the order they were saved in.
    pub saved: Vec<Kept>,
    /// The searches something was gone to from, the last one first.
    pub recent: Vec<Kept>,
    /// The names of the folders whose entries a search passes over, as
    /// the user typed them, with commas between.
    pub skip: String,
}

impl Searches {
    /// The names of the folders a search passes over.
    pub fn skipped(&self) -> Vec<String> {
        (self.skip.split(','))
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// Notes a search as the one used last.
    pub fn note(&mut self, kept: Kept) {
        if kept.is_empty() {
            return;
        }
        self.recent.retain(|other| *other != kept);
        self.recent.insert(0, kept);
        self.recent.truncate(RECENT_KEPT);
    }

    /// Saves a search, once.
    pub fn save(&mut self, kept: Kept) {
        if !kept.is_empty() && !self.saved.contains(&kept) {
            self.saved.push(kept);
        }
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
    /// The folder it is kept to.
    under: Option<PathBuf>,
    /// The names of the folders that are passed over.
    skip: Vec<String>,
    /// The order of the names found. Files read for a text inside them
    /// are ordered as they come, by the pane.
    sort: Option<SearchSort>,
    /// How many are listed at most.
    at_most: usize,
}

/// What a search found.
#[derive(Debug)]
struct SearchFound {
    asked: SearchAsked,
    /// Which tables it was found in: see `Names::stamp`.
    stamp: u64,
    /// When it was found, and how long looking for it took: the tables
    /// are looked through again for it only so often ([`look_again`]).
    at: Instant,
    took: Duration,
    /// Why nothing was searched: a part of what was asked that is not
    /// understood.
    error: Option<String>,
    /// Whether nothing was asked for at all.
    nothing: bool,
    /// What is listed: first what was found as it was typed, then the
    /// names that are only close to it.
    hits: Vec<SearchHit>,
    /// How many were found in all as it was typed.
    total: usize,
    /// How many have a name that is only close to what was typed.
    close: usize,
    /// How many more are in folders that the search passes over.
    skipped: usize,
    /// What was asked of the names, to mark it in each.
    query: Option<Query>,
    /// The files being read for the text inside them, when one was
    /// asked for.
    reading: Option<SearchReading>,
}

/// A search inside files that a pane started. It is stopped when the
/// last pane that shows it lets go of it.
#[derive(Clone)]
struct SearchReading(Arc<SearchRun>);

struct SearchRun {
    search: Arc<contents::Search>,
    /// The tables whose files are read: a file found says which.
    tables: Vec<Arc<Index>>,
    /// The text that is looked for, to mark it in each line.
    text: contents::Text,
}

impl Drop for SearchRun {
    fn drop(&mut self) {
        self.search.stop.store(true, Relaxed);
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
    /// Whether its name is only close to what was typed.
    close: bool,
}

impl SearchHit {
    fn of(table: &Index, row: u32, line: Option<String>, close: bool) -> SearchHit {
        let path = table.path(row);
        SearchHit {
            name: table.name(row),
            within: (path.parent()).map_or(String::new(), |dir| dir.display().to_string()),
            folder: table.is_folder(row),
            size: table.size(row),
            modified: table.modified(row),
            line,
            close,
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

/// How many of the names that were found are listed, until more are
/// asked for.
const SEARCH_SHOWN: usize = 2000;
/// The most that are ever listed.
const SEARCH_SHOWN_AT_MOST: usize = 200_000;

/// A search of the tables that runs beside the window. Letting go of it
/// stops it.
struct Job {
    asked: SearchAsked,
    since: Instant,
    run: Arc<Run>,
}

/// What a [`Job`] shares with its thread.
#[derive(Default)]
struct Run {
    stop: AtomicBool,
    found: Mutex<Option<SearchFound>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.run.stop.store(true, Relaxed);
    }
}

impl Job {
    /// Starts looking through `tables` for what is `asked`. `wake` is
    /// called when the answer is there.
    fn start(asked: SearchAsked, stamp: u64, tables: Vec<Arc<Index>>, wake: Wake) -> Job {
        let run = Arc::new(Run::default());
        let (theirs, what) = (run.clone(), asked.clone());
        ffss_ui::diagnostics::count_background();
        std::thread::spawn(move || {
            let began = Instant::now();
            let mut found = search_tables(what, stamp, &tables, &theirs.stop);
            (found.at, found.took) = (Instant::now(), began.elapsed());
            *theirs.found.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
            wake.call();
        });
        Job {
            asked,
            since: Instant::now(),
            run,
        }
    }

    /// What it found, once, when it is done.
    fn take(&self) -> Option<SearchFound> {
        (self.run.found.lock())
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

/// The shortest time before the names are looked through again for
/// what was asked, when only the tables changed under it.
const LOOK_AGAIN_PAUSE: Duration = Duration::from_secs(3);

/// How long to wait yet before the names are looked through again for
/// what was found `ago`, in a look that `took` so long, because the
/// tables changed since; none when it is time. A look that took long
/// is followed by a pause twenty times as long, so that a search left
/// open never keeps more than a twentieth of one core busy.
fn look_again(ago: Duration, took: Duration) -> Option<Duration> {
    let pause = LOOK_AGAIN_PAUSE.max(took * 20);
    (ago < pause).then(|| pause - ago)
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

/// Searches the tables for what a pane asks, on the thread of a
/// [`Job`]. A text to find inside files starts the reading of them,
/// which goes on after this.
fn search_tables(
    asked: SearchAsked,
    stamp: u64,
    tables: &[Arc<Index>],
    stop: &AtomicBool,
) -> SearchFound {
    let mut found = SearchFound {
        asked,
        stamp,
        at: Instant::now(),
        took: Duration::ZERO,
        error: None,
        nothing: false,
        hits: Vec::new(),
        total: 0,
        close: 0,
        skipped: 0,
        query: None,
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
    if let Some(dir) = &asked.under {
        query.under(dir);
    }
    query.skip(asked.skip.iter().map(String::as_str));
    let Some(inside) = inside else {
        found.nothing = query.is_empty();
        let all: Vec<&Index> = tables.iter().map(|table| &**table).collect();
        let want = index::Want {
            order: asked.sort.map(SearchSort::order),
            at_most: asked.at_most,
            // A regular expression says exactly what it finds.
            close: !asked.regex,
        };
        let hits = index::find(&all, &query, want, stop);
        (found.total, found.close, found.skipped) = (hits.total, hits.close, hits.skipped);
        found.hits = (hits.hits.iter())
            .map(|hit| SearchHit::of(&tables[hit.table], hit.row, None, hit.close))
            .collect();
        found.query = Some(query);
        return found;
    };
    // With nothing asked of the names, every file is read.
    if query.is_empty() {
        let _ = query.limit("type:file");
    }
    let files = (tables.iter())
        .map(|table| {
            let rows = table.matching(&query, usize::MAX, stop).rows;
            (table.clone(), rows)
        })
        .collect();
    // Nobody waits for it any more: no file is read.
    if stop.load(Relaxed) {
        return found;
    }
    found.reading = Some(SearchReading(Arc::new(SearchRun {
        search: contents::start(files, inside.clone(), SEARCH_SHOWN),
        tables: tables.to_vec(),
        text: inside,
    })));
    found.query = Some(query);
    found
}

/// The icon and the name of a row, as [`files::icon_and_name`] lays
/// them out, with the parts of the name at `marks` marked: what was
/// typed, where it is in the name.
fn marked_name(
    ui: &Ui,
    icon: &str,
    name: &str,
    color: egui::Color32,
    marks: &[Range<usize>],
) -> egui::text::LayoutJob {
    let mut job = files::icon_and_name(ui, icon, name, color);
    if marks.is_empty() {
        return job;
    }
    let Some(whole) = job.sections.pop() else {
        return job;
    };
    // The name is the end of the text.
    let (start, end) = (whole.byte_range.start.0, whole.byte_range.end.0);
    let shift = end - name.len();
    let marked = marked_format(ui, &whole.format);
    let (mut at, mut leading) = (start, whole.leading_space);
    let mut part = |to: usize, format: &egui::TextFormat| {
        if to > at {
            job.sections.push(egui::text::LayoutSection {
                leading_space: std::mem::take(&mut leading),
                byte_range: egui::text::ByteIndex(at)..egui::text::ByteIndex(to),
                format: format.clone(),
            });
            at = to;
        }
    };
    for mark in marks {
        part(mark.start + shift, &whole.format);
        part(mark.end + shift, &marked);
    }
    part(end, &whole.format);
    job
}

/// How a part of a text that was looked for is written: on the colour
/// of what is picked, thinned so that the letters stay as they are.
pub(crate) fn marked_format(ui: &Ui, plain: &egui::TextFormat) -> egui::TextFormat {
    egui::TextFormat {
        background: ui.visuals().selection.bg_fill.gamma_multiply(0.55),
        ..plain.clone()
    }
}

/// A line of text in the faint colour of the columns beside the name,
/// with the part at `mark` marked.
fn marked_line(
    ui: &Ui,
    text: &str,
    font: &egui::FontId,
    mark: Option<Range<usize>>,
) -> egui::text::LayoutJob {
    let plain = egui::TextFormat::simple(font.clone(), ui.visuals().weak_text_color());
    let mut job = egui::text::LayoutJob::default();
    match mark.filter(|mark| text.get(mark.clone()).is_some()) {
        Some(mark) => {
            job.append(&text[..mark.start], 0.0, plain.clone());
            job.append(&text[mark.clone()], 0.0, marked_format(ui, &plain));
            job.append(&text[mark.end..], 0.0, plain);
        }
        None => job.append(text, 0.0, plain),
    }
    job
}

/// The menu of the searches that are kept, and of the folders that are
/// passed over. What it changes in the pane is what the user picked.
fn searches_menu(ui: &mut Ui, pane: &mut SearchPane, state: &mut AppState) {
    let now = Kept::of(pane);
    let can_save = !now.is_empty() && !state.searches.saved.contains(&now);
    if ui
        .add_enabled(can_save, egui::Button::new("Save this search"))
        .on_hover_text("Keeps what this pane asks now in this menu, to ask it again later")
        .clicked()
    {
        state.searches.save(now);
        ui.close();
    }
    let mut picked: Option<Kept> = None;
    let mut removed = None;
    if !state.searches.saved.is_empty() {
        ui.separator();
        ui.weak("Saved");
        for (at, kept) in state.searches.saved.iter().enumerate() {
            ui.horizontal(|ui| {
                let label = kept.label();
                if ui
                    .small_button("✖")
                    .on_hover_text("Take this search off the list")
                    .widget_info_labeled(format!("Forget the saved search {label}"))
                    .clicked()
                {
                    removed = Some(at);
                }
                if ui.button(&label).clicked() {
                    picked = Some(kept.clone());
                }
            });
        }
    }
    if !state.searches.recent.is_empty() {
        ui.separator();
        ui.weak("Used lately");
        for kept in &state.searches.recent {
            if ui.button(kept.label()).clicked() {
                picked = Some(kept.clone());
            }
        }
        if ui
            .button("Forget the searches used lately")
            .on_hover_text("Empties this list. The saved searches stay")
            .clicked()
        {
            state.searches.recent.clear();
            ui.close();
        }
    }
    ui.separator();
    ui.label("Pass over what is in folders named");
    ui.add(
        egui::TextEdit::singleline(&mut state.searches.skip)
            .hint_text("node_modules, .git, .cache")
            .desired_width(220.0),
    )
    .on_hover_text(
        "A search leaves out what is in folders of these names, wherever they are, \
         and says how many it left out. Write the names with commas between. \
         The folders themselves are still found",
    );
    if let Some(at) = removed {
        state.searches.saved.remove(at);
    }
    if let Some(kept) = picked {
        kept.put(pane);
        state.search_asked = true;
        ui.close();
    }
}

/// Gives a response the name that a screen reader says, and that a test
/// finds it by.
trait Labeled {
    fn widget_info_labeled(self, label: String) -> Self;
}

impl Labeled for egui::Response {
    fn widget_info_labeled(self, label: String) -> Self {
        self.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        self
    }
}

/// The Search pane. See the module.
pub(crate) fn search_pane(
    mut head: Head<'_>,
    tile: TileId,
    pane: &mut SearchPane,
    state: &mut AppState,
) {
    let bar = head.bar();
    let edit = egui::TextEdit::singleline(&mut pane.text)
        .hint_text("Part of a name")
        .desired_width(240.0);
    let edit = bar.add(edit).on_hover_text(
        "Lists the files and folders whose name contains this, whatever the case \
         and whatever marks its letters have, the best fit first. \
         Of several words, each has to be in the name, or in a folder above it.\n\
         *.jpg or rome* is a pattern for the whole name: * is any run of characters, ? is one.\n\
         \"two words\" in quotes is one text, taken as it is written.\n\
         -draft leaves out what has it, and anna|ben finds either.\n\
         path:photos/2026 asks for a part of the path.\n\
         Limits can be typed too: size:>10mb, size:1kb..2mb, date:today, date:7d, date:2026-11, \
         date:<2026, ext:jpg;png, type:picture, type:folder.\n\
         regex: makes the rest a regular expression.\n\
         When next to nothing is found, names that are close to a word are listed too",
    );
    if std::mem::take(&mut state.search_asked) {
        edit.request_focus();
    }
    // Enter says that this is the search that was meant.
    let entered = edit.lost_focus() && bar.input(|i| i.key_pressed(egui::Key::Enter));
    if let Some(dir) = pane.under.clone() {
        let chip = bar
            .button(format!("In {} ✖", folder_name(&dir)))
            .on_hover_text(format!(
                "Only what is under {} is found. A click looks everywhere again",
                dir.display()
            ));
        if chip.clicked() {
            pane.under = None;
        }
    }
    let tick = bar.checkbox(&mut pane.read, "Inside files").on_hover_text(
        "Looks for a text inside the files too, in a box that this opens. \
         The files are read from the disk when you ask, which takes much longer \
         than looking through their names",
    );
    if pane.read {
        let inside = egui::TextEdit::singleline(&mut pane.inside)
            .hint_text("Text inside files")
            .desired_width(180.0);
        let inside = bar.add(inside).on_hover_text(
            "Reads the files that the rest asks for and lists those that have this text in them, \
             whatever the case, each with the first line that has it. \
             Files that are not text are left out: programs, pictures, films, archives, \
             and also PDF and office documents, whose text is packed.\n\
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
    bar.menu_button("Searches", |ui| searches_menu(ui, pane, state))
        .response
        .on_hover_text(
            "The searches you saved and the ones used lately, \
             and the folders a search passes over",
        );
    // Said only of a search that takes long enough to be waited for.
    if (pane.job.as_ref()).is_some_and(|job| job.since.elapsed() > Duration::from_millis(250)) {
        bar.spinner().on_hover_text("Looking through the names…");
    }
    let all = pane.all(state.names.all);
    if all {
        state.read_names_of_all_disks();
    }
    let ui = &mut head.body();
    let reading = state.names.reading();
    if reading.is_some() {
        // The count moves on without anything else asking for a frame.
        ui.ctx().request_repaint_after(Duration::from_millis(200));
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
    // The text stays in its box while the tick is off, and is not
    // looked for.
    let inside = match pane.read {
        true => pane.inside.clone(),
        false => String::new(),
    };
    let text = pane.text.trim().to_owned();
    // Another text starts with the usual number listed, and with the
    // folders passed over that the user named.
    if (pane.found.as_ref()).is_some_and(|found| found.asked.text != text) {
        (pane.more, pane.with_skipped) = (0, false);
    }
    let asked = SearchAsked {
        text,
        regex: pane.regex,
        limits: [pane.kind.clone(), pane.size.clone(), pane.date.clone()],
        all,
        under: pane.under.clone(),
        skip: match pane.with_skipped {
            true => Vec::new(),
            false => state.searches.skipped(),
        },
        // Files that are read come in the order they are read in: the
        // pane orders them, and reading does not start again for it.
        sort: pane.sort.filter(|_| inside.is_empty()),
        at_most: match inside.is_empty() {
            true => (SEARCH_SHOWN + pane.more).min(SEARCH_SHOWN_AT_MOST),
            false => SEARCH_SHOWN,
        },
        inside,
    };
    let stamp = state.names.stamp();
    // Files are not read again for each change of the tables: reading
    // them is the long part, and what was found stays until what is
    // asked changes.
    let same =
        |f: &Same<SearchFound>| f.asked == asked && (f.stamp == stamp || f.reading.is_some());
    // Nor are the names looked through again each time the tables
    // change: on a disk that never rests they change every second, and
    // what is asked would be looked for over and over while it is open.
    let wait = (pane.found.as_ref())
        .filter(|found| found.asked == asked && !same(found))
        .and_then(|found| look_again(found.at.elapsed(), found.took));
    match pane.found.as_ref().is_some_and(same) || wait.is_some() {
        true => {
            pane.job = None;
            if let Some(wait) = wait {
                ui.ctx().request_repaint_after(wait);
            }
        }
        false => {
            // A search that runs is let to its end when only the tables
            // changed under it: on a disk that never rests, none would
            // end otherwise. What it found is then asked for once more.
            if !pane.job.as_ref().is_some_and(|job| job.asked == asked) {
                let job = Job::start(asked, stamp, tables.clone(), state.wake.clone());
                pane.job = Some(Same(Arc::new(job)));
            }
            if let Some(found) = pane.job.as_ref().and_then(|job| job.take()) {
                pane.found = Some(Same(Arc::new(found)));
                pane.job = None;
                ui.ctx().request_repaint();
            }
        }
    }
    if pane.job.is_some() {
        // The spinner comes without anything else asking for a frame.
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    // The files found inside so far, when there are more than listed.
    if let Some(found) = &pane.found
        && let Some(run) = &found.reading
        && run.0.search.count() != found.hits.len()
    {
        let hits: Vec<SearchHit> = (run.0.search.found().into_iter())
            .map(|hit| {
                let line = format!("{}: {}", hit.line.number, hit.line.text);
                SearchHit::of(&run.0.tables[hit.table], hit.row, Some(line), false)
            })
            .collect();
        pane.found = Some(Same(Arc::new(SearchFound {
            asked: found.asked.clone(),
            stamp: found.stamp,
            at: found.at,
            took: found.took,
            error: None,
            nothing: false,
            total: hits.len(),
            close: 0,
            skipped: 0,
            hits,
            query: found.query.clone(),
            reading: found.reading.clone(),
        })));
    }
    let Some(found) = pane.found.clone() else {
        ui.weak("Looking through the names…");
        return;
    };
    // The other disks take longer than the home folder the first time.
    if all && state.names.disks_coming() {
        ui.weak(format!(
            "Reading the names on the other disks: {} so far. What is listed is from the disks read.",
            size::thousands(reading.unwrap_or(0))
        ));
    }
    if let Some(dir) = &pane.under
        && !tables.iter().any(|table| table.covers(dir))
    {
        ui.weak(format!(
            "{} is not under your home folder. Tick All disks to search it.",
            dir.display()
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
            // How many of those found as typed are listed.
            let listed = found.hits.iter().filter(|hit| !hit.close).count();
            let count = |count: usize| size::thousands(count as u64);
            let mut said = match (found.total, found.close) {
                (0, 0) => "Nothing was found.".to_owned(),
                (0, 1) => "Nothing has this in its name. 1 name is close to it:".to_owned(),
                (0, close) => format!(
                    "Nothing has this in its name. {} names are close to it:",
                    count(close)
                ),
                (total, _) if total > listed => {
                    format!("{} found, the first {} listed", count(total), count(listed))
                }
                (total, 0) => format!("{} found", count(total)),
                (total, close) => format!(
                    "{} found, and {} with a name close to it",
                    count(total),
                    count(close)
                ),
            };
            if found.skipped > 0 {
                said.push_str(&format!(
                    " \u{b7} {} more in folders that are passed over",
                    count(found.skipped)
                ));
            }
            ui.horizontal(|ui| {
                ui.weak(said);
                if found.total > listed
                    && listed < SEARCH_SHOWN_AT_MOST
                    && ui
                        .small_button("List more")
                        .on_hover_text("Lists as many again, in the same order")
                        .clicked()
                {
                    pane.more += listed;
                }
                if found.skipped > 0
                    && ui
                        .small_button("List those too")
                        .on_hover_text(format!(
                            "For this search, also what is in the folders named {}",
                            state.searches.skipped().join(", ")
                        ))
                        .clicked()
                {
                    pane.with_skipped = true;
                }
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
                ui.ctx().request_repaint_after(Duration::from_millis(100));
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
    // Names come from the tables in the order asked for. Files that
    // were read are ordered here.
    let sort = pane.sort.filter(|_| found.reading.is_some());
    let same = |o: &SearchOrdered| o.of == found && o.sort == sort;
    if !pane.ordered.as_ref().is_some_and(same) {
        pane.ordered = Some(SearchOrdered {
            rows: Arc::new(search_order(&found.hits, sort)),
            of: found.clone(),
            sort,
        });
    }
    let order = match &pane.ordered {
        Some(ordered) => ordered.rows.clone(),
        None => return,
    };
    // What was found, or what of it is selected, goes to a Files pane,
    // where all that a Files pane does can be done to it.
    // Another search starts with nothing selected.
    if pane.picked_in.as_ref() != Some(&found.asked) {
        pane.picked.clear();
        pane.anchor = None;
        pane.picked_in = Some(found.asked.clone());
    }
    ui.horizontal(|ui| {
        let (label, hover) = match pane.picked.len() {
            0 => (
                "Show all in a Files pane".to_owned(),
                "Lists what is listed here in a Files pane, from the folders it is in, \
                 to copy, move, rename or delete it all at once. \
                 Ctrl and a click select some of them, Shift and a click a range",
            ),
            n => (
                format!("Show {n} in a Files pane"),
                "Lists what is selected in a Files pane, from the folders it is in, \
                 to copy, move, rename or delete it all at once",
            ),
        };
        if ui.button(label).on_hover_text(hover).clicked() {
            let paths: Vec<PathBuf> = match pane.picked.is_empty() {
                true => order
                    .iter()
                    .map(|&i| found.hits[i as usize].path.clone())
                    .collect(),
                false => pane.picked.iter().cloned().collect(),
            };
            state.searches.note(Kept::of(pane));
            state.request(Action::ShowFound(paths));
        }
        if !pane.picked.is_empty() && ui.button("Select nothing").clicked() {
            pane.picked.clear();
            pane.anchor = None;
        }
    });
    // The line that has the text is a column only while a text is
    // looked for inside files.
    let lines = found.reading.as_ref();
    let mut sort = pane.sort;
    let mut go = None;
    let mut open = None;
    // A row clicked with Ctrl or Shift held, and which of them.
    let mut picked_row = None;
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
        .id_salt(("search", tile, lines.is_some()))
        .striped(true)
        .sense(egui::Sense::click())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink([false, false])
        .column(column(if lines.is_some() { 0.24 } else { 0.32 }));
    if lines.is_some() {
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
                        sort = SearchSort::after_click(sort, by);
                    }
                });
            };
            heading(&mut header, SearchBy::Name, "Name");
            if lines.is_some() {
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
                let at = row.index();
                let hit = &found.hits[order[at] as usize];
                row.set_selected(pane.picked.contains(&hit.path));
                let weak = |text: String| {
                    let text = RichText::new(text).weak().font(list_font.clone());
                    egui::Label::new(text).selectable(false).truncate()
                };
                row.col(|ui| {
                    // A name that is only close is written fainter.
                    let color = match hit.close {
                        true => ui.visuals().weak_text_color(),
                        false => {
                            (tints.of(&hit.name, hit.folder)).unwrap_or(ui.visuals().text_color())
                        }
                    };
                    let marks = (found.query.as_ref())
                        .map(|query| query.marks(&hit.name))
                        .unwrap_or_default();
                    let name = marked_name(ui, hit.icon(), &hit.name, color, &marks);
                    let name = egui::Label::new(name).selectable(false).truncate();
                    let r = ui.add(name.sense(egui::Sense::click()));
                    let r = match hit.close {
                        true => r.on_hover_text("Its name is close to what was typed"),
                        false => r,
                    };
                    if r.clicked() {
                        go = Some(hit.path.clone());
                        picked_row = Some(at);
                    }
                });
                if let Some(run) = lines {
                    row.col(|ui| {
                        let line = hit.line.as_deref().unwrap_or_default();
                        // The text is after the number of the line.
                        let from = line.find(": ").map_or(0, |at| at + 2);
                        let mark = (run.0.text.place_in(&line[from..]))
                            .map(|mark| mark.start + from..mark.end + from);
                        let line = marked_line(ui, line, &list_font, mark);
                        ui.add(egui::Label::new(line).selectable(false).truncate());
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
                    picked_row = Some(at);
                }
                r.context_menu(|ui| {
                    if ui.button("Show in its folder").clicked() {
                        go = Some(hit.path.clone());
                    }
                    if !hit.folder && ui.button("Open with its usual program").clicked() {
                        open = Some(hit.path.clone());
                    }
                    if hit.folder && ui.button("Search under this folder").clicked() {
                        pane.under = Some(hit.path.clone());
                        ui.close();
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(hit.path.display().to_string());
                    }
                });
            });
        });
    pane.sort = sort;
    // With Ctrl or Shift held a click selects, and goes nowhere.
    let held = ui.input(|i| i.modifiers);
    if let Some(at) = picked_row
        && (held.command || held.shift)
    {
        go = None;
        let path_at = |i: usize| found.hits[order[i] as usize].path.clone();
        match (held.shift, pane.anchor) {
            (true, Some(from)) => {
                let (low, high) = (from.min(at), from.max(at));
                for i in low..=high.min(order.len() - 1) {
                    pane.picked.insert(path_at(i));
                }
            }
            _ => {
                let path = path_at(at);
                if !pane.picked.remove(&path) {
                    pane.picked.insert(path);
                }
                pane.anchor = Some(at);
            }
        }
    }
    // A search that led somewhere, or that Enter was pressed on, is one
    // of those used lately.
    if entered || go.is_some() || open.is_some() {
        state.searches.note(Kept::of(pane));
    }
    // The table can be behind the disk: only what is still there is gone
    // to or opened.
    let (go, open) = (go.map(Action::ShowInFiles), open.map(Action::Open));
    if let Some(action) = go.or(open) {
        let (Action::ShowInFiles(path) | Action::Open(path)) = &action else {
            return;
        };
        let asked = path.clone();
        let there = crate::state::soon(move || ffss_core::archive::exists(&asked));
        match there.unwrap_or(true) {
            true => state.request(action),
            false => state.info(format!(
                "{} is not there any more. Read the folders again (Ctrl+R) to search what is there now",
                path.display()
            )),
        }
    }
}

/// What the Search names shortcut does with each [`Reach`], as the
/// Edit menu and the status line say it.
pub fn reach_label(reach: Reach) -> &'static str {
    match reach {
        Reach::Anywhere => "Goes to the Search pane, wherever it is",
        Reach::WorkspaceOrDrawer => "Goes to one in this workspace or a drawer",
        Reach::Workspace => "Goes to one this workspace shows",
        Reach::New => "Always opens a new Search pane",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_found_is_ordered_by_a_column() {
        let at = |secs| std::time::UNIX_EPOCH + Duration::from_secs(secs);
        let hit = |within: &str, name: &str, folder, size, changed| SearchHit {
            path: Path::new(within).join(name),
            name: name.to_owned(),
            within: within.to_owned(),
            folder,
            size,
            modified: Some(at(changed)),
            line: None,
            close: false,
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
    fn a_search_left_open_is_looked_for_again_only_so_often() {
        let ms = Duration::from_millis;
        // A quick look waits the shortest pause.
        assert_eq!(look_again(ms(0), ms(10)), Some(LOOK_AGAIN_PAUSE));
        assert_eq!(
            look_again(ms(1000), ms(10)),
            Some(LOOK_AGAIN_PAUSE - ms(1000))
        );
        assert_eq!(look_again(LOOK_AGAIN_PAUSE, ms(10)), None);
        // A long one waits twenty times as long as it took.
        assert_eq!(look_again(ms(4000), ms(500)), Some(ms(6000)));
        assert_eq!(look_again(ms(10_000), ms(500)), None);
    }

    #[test]
    fn a_click_on_a_heading_orders_one_way_the_other_and_not_at_all() {
        let by = |by, descending| Some(SearchSort { by, descending });
        let size = |now| SearchSort::after_click(now, SearchBy::Size);
        // The largest first, then the smallest, then the best fit again.
        assert_eq!(size(None), by(SearchBy::Size, true));
        assert_eq!(size(by(SearchBy::Size, true)), by(SearchBy::Size, false));
        assert_eq!(size(by(SearchBy::Size, false)), None);
        // Another heading starts its own order.
        assert_eq!(size(by(SearchBy::Name, true)), by(SearchBy::Size, true));
        let name = SearchSort::after_click(None, SearchBy::Name);
        assert_eq!(name, by(SearchBy::Name, false));
    }

    #[test]
    fn a_search_pane_keeps_its_order_and_loads_without_one() {
        let pane: SearchPane = serde_json::from_str(r#"{"text":"anna"}"#).unwrap();
        assert_eq!((pane.sort, &pane.under), (None, &None));
        let pane = SearchPane {
            sort: Some(SearchSort {
                by: SearchBy::Size,
                descending: true,
            }),
            under: Some("/home/anna/docs".into()),
            ..pane
        };
        let saved = serde_json::to_string(&pane).unwrap();
        let back: SearchPane = serde_json::from_str(&saved).unwrap();
        assert_eq!((back.sort, back.under), (pane.sort, pane.under));
    }

    #[test]
    fn searches_are_kept_the_last_one_first_and_each_once() {
        let kept = |text: &str| Kept {
            text: text.to_owned(),
            ..Kept::default()
        };
        let mut searches = Searches::default();
        searches.note(kept("anna"));
        searches.note(kept("*.pdf"));
        searches.note(kept("anna"));
        // Nothing asked is nothing to keep.
        searches.note(Kept::default());
        assert_eq!(searches.recent, [kept("anna"), kept("*.pdf")]);
        for i in 0..40 {
            searches.note(kept(&format!("report {i}")));
        }
        assert_eq!(searches.recent.len(), RECENT_KEPT);
        assert_eq!(searches.recent[0], kept("report 39"));
        searches.save(kept("anna"));
        searches.save(kept("anna"));
        assert_eq!(searches.saved, [kept("anna")]);
        // What a file from before does not have is as it starts.
        let old: Searches = serde_json::from_str(r#"{"saved":[{"text":"x"}]}"#).unwrap();
        assert_eq!((old.saved, old.skip.as_str()), (vec![kept("x")], ""));
        searches.skip = " node_modules, .git ,,My Cache ".to_owned();
        assert_eq!(searches.skipped(), ["node_modules", ".git", "My Cache"]);
    }

    #[test]
    fn a_kept_search_fills_a_pane_and_says_what_it_is() {
        let mut pane = SearchPane {
            text: " *.pdf ".to_owned(),
            inside: "invoice".to_owned(),
            read: true,
            size: "size:>10mb".to_owned(),
            under: Some("/home/anna/docs".into()),
            ..SearchPane::default()
        };
        let kept = Kept::of(&pane);
        assert_eq!(
            kept.label(),
            "*.pdf \u{b7} with \u{201c}invoice\u{201d} inside \u{b7} size:>10mb \u{b7} in docs"
        );
        // A text that is not looked for is not kept.
        pane.read = false;
        assert_eq!(Kept::of(&pane).inside, "");
        let mut other = SearchPane::default();
        kept.put(&mut other);
        assert_eq!((other.text.as_str(), other.read), ("*.pdf", true));
        assert_eq!(Kept::of(&other), kept);
    }
}
