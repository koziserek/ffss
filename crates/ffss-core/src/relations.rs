//! What ties the user's things together: photos, notes, the highlights
//! in PDF files and the events of a calendar, joined by the tags they
//! share, the links between them and the days they happened on. The
//! Relations pane of the app draws it.
//!
//! - **Sources** ([`Source`]) are what the user chose to have read: a
//!   folder of photos, a vault of notes (Obsidian, Logseq or plain
//!   Markdown), a folder of PDF files, and a calendar file or a folder
//!   of them. Nothing is ever written to a source here.
//! - **The graph** ([`Graph`]) holds a node for each thing and for each
//!   tag ([`Node`], [`NodeKind`]), and an edge for each tie between two
//!   ([`EdgeKind`]): a thing carries a tag, a note links to something, a
//!   highlight is in a PDF file, something happened during an event, or
//!   on the day of a daily note. The last two are worked out from the
//!   dates, not read.
//! - **It is read from the sources** ([`build`]), on a thread of its
//!   own, which says how far it is and can be stopped ([`Progress`]),
//!   and is kept in memory only: it is made again from the sources
//!   whenever they are read again, so it is never the only copy of
//!   anything. What the pane asks of it goes through [`Store`], so that
//!   a store on disk can take its place without a change to the pane.
//!   Reading is in two halves: what the files say is gathered
//!   ([`gather`], [`Pieces`]), which is the slow one, and the graph is
//!   put together from that ([`assemble`]), which is done again alone
//!   when only the matching of names changed.
//! - **Which names are one tag** is said by the user
//!   (`relations/matching.rs`, [`Matching`]): names of different sources
//!   that stand for one thing, and equal names that do not. A tag knows
//!   the names it was made of ([`Graph::names`], [`Called`]).
//! - **What the pane draws** is asked for in one call: the things
//!   around one node ([`Graph::around`]), the tags (`tags`), and the
//!   dated things in a span of time ([`Graph::dated`]), each through a
//!   [`Filter`] of the kinds and the span the user switched on.
//!
//! - **A search** (`relations/search.rs`, [`Graph::search`]) finds the
//!   things that have some words: in their names, their tags, and in
//!   what is written inside them, which the readers keep beside the
//!   graph for it (the body of a note, a description, a caption, what
//!   was typed with a highlight and the words it marks). What is tied
//!   to a thing that was found is found through it, for less.
//!
//! Each kind of source has a reader of its own: the photos are read
//! here, with the tags of `tags.rs`, the date of `meta.rs` and the
//! people their notes files name (`sidecar.rs`); notes in
//! `relations/notes.rs`, PDF files in `relations/pdf.rs` and calendars
//! in `relations/ics.rs`.

mod books;
pub mod cache;
mod calendars;
mod ics;
mod library;
pub mod matching;
mod notes;
mod pdf;
pub mod search;
mod watch;

pub use cache::Facet;
pub use matching::{Dimension, Matching, Name, Origin, Resolver, Shown};
pub use search::{Ask, Found, Hit, Why};
pub use watch::Watch;

use cache::{Mark, Said};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// A number that names a node of a [`Graph`].
pub type Id = u32;

/// One day, in seconds.
pub const DAY: i64 = 86_400;

/// What kind of things a source holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceKind {
    /// A folder of photos, read with their tags, stars and dates.
    Photos,
    /// A vault of notes in Markdown.
    Notes,
    /// A folder of PDF files, read for their highlights and notes.
    Pdfs,
    /// A calendar file (`.ics`) or a folder of them.
    Calendar,
    /// The library of digiKam: its database, with the tags, albums,
    /// stars and places it keeps of the photos.
    DigiKam,
    /// The library of Apple Photos (a `.photoslibrary` folder): its
    /// keywords, albums, people and places.
    ApplePhotos,
    /// The calendars a calendar program keeps in step with accounts:
    /// Thunderbird, Evolution or Apple Calendar.
    CalendarApp,
    /// A calendar on the web, by its address: `path` is the address.
    CalendarWeb,
    /// The highlights and notes made in e-books: by calibre, KOReader,
    /// Apple Books or a Kobo reader.
    Books,
}

impl SourceKind {
    pub const ALL: [SourceKind; 9] = [
        SourceKind::Photos,
        SourceKind::Notes,
        SourceKind::Pdfs,
        SourceKind::Books,
        SourceKind::Calendar,
        SourceKind::CalendarApp,
        SourceKind::CalendarWeb,
        SourceKind::DigiKam,
        SourceKind::ApplePhotos,
    ];

    /// Whether it is a library of photos kept in a database.
    pub fn is_library(self) -> bool {
        matches!(self, SourceKind::DigiKam | SourceKind::ApplePhotos)
    }

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Photos => "Folder of photos",
            SourceKind::Notes => "Vault of notes",
            SourceKind::Pdfs => "Folder of PDF files",
            SourceKind::Calendar => "Calendar",
            SourceKind::DigiKam => "digiKam library",
            SourceKind::ApplePhotos => "Apple Photos library",
            SourceKind::CalendarApp => "Calendar app",
            SourceKind::CalendarWeb => "Calendar address",
            SourceKind::Books => "E-book highlights",
        }
    }

    /// What is read from such a source.
    pub fn what(self) -> &'static str {
        match self {
            SourceKind::Photos => "Photos with their tags, stars, date taken and place",
            SourceKind::Notes => "Notes in Markdown (Obsidian, Logseq): links, tags, daily notes",
            SourceKind::Pdfs => "The highlights and notes in PDF files, with their dates",
            SourceKind::Calendar => "Events of .ics files: when, where and their categories",
            SourceKind::DigiKam => {
                "The tags, albums, stars and places digiKam keeps (its digikam4.db or its folder)"
            }
            SourceKind::ApplePhotos => {
                "The keywords, albums, people and places of a .photoslibrary folder"
            }
            SourceKind::CalendarApp => {
                "The calendars Thunderbird, Evolution (GNOME) or Apple Calendar keep in step with \
                 your Google, iCloud, Exchange or CalDAV accounts: no password is asked for"
            }
            SourceKind::CalendarWeb => {
                "A calendar's secret address (https:// or webcal://), as Google, iCloud and \
                 Outlook give one: fetched again each half hour"
            }
            SourceKind::Books => {
                "Highlights and notes made in e-books by calibre, KOReader, Apple Books or a Kobo \
                 reader: a library, a folder of books or the reader"
            }
        }
    }
}

/// A place the user chose to have read.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source {
    pub kind: SourceKind,
    pub path: PathBuf,
    /// Whether it is read: a source can be switched off without being
    /// forgotten.
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NodeKind {
    Photo,
    Note,
    Pdf,
    Highlight,
    Event,
    Tag,
    /// An e-book with highlights.
    Book,
}

impl NodeKind {
    /// Every kind, in the order the pane lists them.
    pub const ALL: [NodeKind; 7] = [
        NodeKind::Photo,
        NodeKind::Note,
        NodeKind::Highlight,
        NodeKind::Pdf,
        NodeKind::Book,
        NodeKind::Event,
        NodeKind::Tag,
    ];

    /// What a group of them is called.
    pub fn label(self) -> &'static str {
        match self {
            NodeKind::Photo => "Photos",
            NodeKind::Note => "Notes",
            NodeKind::Pdf => "PDF files",
            NodeKind::Highlight => "Highlights",
            NodeKind::Event => "Events",
            NodeKind::Tag => "Tags",
            NodeKind::Book => "Books",
        }
    }

    /// What one of them is called.
    pub fn one(self) -> &'static str {
        match self {
            NodeKind::Photo => "Photo",
            NodeKind::Note => "Note",
            NodeKind::Pdf => "PDF file",
            NodeKind::Highlight => "Highlight",
            NodeKind::Event => "Event",
            NodeKind::Tag => "Tag",
            NodeKind::Book => "Book",
        }
    }

    /// Its place in a table by kind. It stays the same as kinds are
    /// added, so that what was kept by it reads back.
    pub fn index(self) -> usize {
        match self {
            NodeKind::Photo => 0,
            NodeKind::Note => 1,
            NodeKind::Highlight => 2,
            NodeKind::Pdf => 3,
            NodeKind::Event => 4,
            NodeKind::Tag => 5,
            NodeKind::Book => 6,
        }
    }
}

/// A thing, or a tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    /// What tells it from every other node: its path, a path and a
    /// number for a highlight or an event, `#` and the name in lower
    /// case for a tag.
    pub key: String,
    /// What it is called where it is shown.
    pub title: String,
    /// The file it is, or is in. None for a tag.
    pub path: Option<PathBuf>,
    /// When it happened, as seconds since 1970 by the clock of where it
    /// happened (the time of the camera, the note, the calendar), so
    /// that a day is the day it was there.
    pub at: Option<i64>,
    /// When it ended, for an event.
    pub end: Option<i64>,
    /// A line more: the folder, the page, the place.
    pub detail: String,
    /// Where it was found, by its place among the sources.
    pub source: Option<usize>,
}

impl Node {
    /// When it ended, or when it happened for what takes no time.
    pub fn until(&self) -> Option<i64> {
        self.end.or(self.at)
    }
}

/// How two nodes are tied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EdgeKind {
    /// The thing carries the tag.
    Tagged,
    /// The note links to it or shows it.
    Links,
    /// The highlight is in the PDF file.
    In,
    /// It happened while the event went on.
    During,
    /// It happened on the day of the daily note.
    SameDay,
}

impl EdgeKind {
    /// What the tie is called, from the side of what it starts at.
    pub fn label(self) -> &'static str {
        match self {
            EdgeKind::Tagged => "tagged",
            EdgeKind::Links => "links to",
            EdgeKind::In => "in",
            EdgeKind::During => "during",
            EdgeKind::SameDay => "same day",
        }
    }
}

/// What a pane asks of a graph, whatever keeps it.
pub trait Store: Send + Sync {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn node(&self, id: Id) -> Option<&Node>;
    /// The node of this key, as [`Node::key`] has it.
    fn find(&self, key: &str) -> Option<Id>;
    /// Every node tied to this one, and how.
    fn neighbors(&self, id: Id) -> Vec<(Id, EdgeKind)>;
}

/// Which nodes are shown: by their kind and by when they happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter {
    /// By [`NodeKind::index`]. A tag is always shown.
    pub kinds: [bool; 7],
    /// Only what happened between these, where set. What has no date
    /// is shown only while neither is set.
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl Default for Filter {
    fn default() -> Filter {
        Filter {
            kinds: [true; 7],
            from: None,
            to: None,
        }
    }
}

impl Filter {
    pub fn shows(&self, node: &Node) -> bool {
        if node.kind == NodeKind::Tag {
            return true;
        }
        if !self.kinds[node.kind.index()] {
            return false;
        }
        if self.from.is_none() && self.to.is_none() {
            return true;
        }
        let (Some(at), Some(until)) = (node.at, node.until()) else {
            return false;
        };
        self.from.is_none_or(|from| until >= from) && self.to.is_none_or(|to| at <= to)
    }
}

/// The nodes around one, for the pane to lay out in two rings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Around {
    /// What is tied to it, with how; the tags first, then by kind and
    /// date.
    pub inner: Vec<(Id, EdgeKind)>,
    /// What is a step further: for a tag, the tags most often given
    /// with it; for a thing, the things that share the most of its
    /// tags. With how strongly, the strongest first.
    pub outer: Vec<(Id, f32)>,
    /// How many were tied in all, before `limit` cut the inner ring.
    pub all: usize,
}

/// A name a tag was made of: one that things of a source carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    /// The source it is of, by its place among the sources. None for a
    /// name given without one.
    pub source: Option<usize>,
    /// Which list of its source it is of.
    pub facet: Facet,
    /// The names it lies under there, as `People/`.
    pub under: String,
    /// As it was written the first time.
    pub name: String,
    /// How many things carry it.
    pub things: usize,
}

/// The graph, kept in memory.
#[derive(Debug, Default)]
pub struct Graph {
    nodes: Vec<Node>,
    keys: HashMap<String, Id>,
    /// For each tag, the names it was made of, in the order they were
    /// met.
    called: HashMap<Id, Vec<Called>>,
    /// The tags the user chose a name for.
    chosen: HashSet<Id>,
    /// For each node, the nodes it is tied to, and how.
    ties: Vec<Vec<(Id, EdgeKind)>>,
    edges: usize,
    /// For each node, what is written inside it, as far as it is kept
    /// for a search (`relations/search.rs`). Empty for most.
    said: Vec<std::sync::Arc<str>>,
    /// What went wrong while reading, one line each: a source that is
    /// not there, a file that could not be read.
    pub problems: Vec<String>,
}

impl Store for Graph {
    fn len(&self) -> usize {
        self.nodes.len()
    }

    fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.get(id as usize)
    }

    fn find(&self, key: &str) -> Option<Id> {
        self.keys.get(key).copied()
    }

    fn neighbors(&self, id: Id) -> Vec<(Id, EdgeKind)> {
        self.ties.get(id as usize).cloned().unwrap_or_default()
    }
}

/// The key of a tag: what tells it from the others whatever its case.
pub fn tag_key(name: &str) -> String {
    format!("#{}", name.trim().trim_start_matches('#').to_lowercase())
}

impl Graph {
    /// How many ties there are.
    pub fn edges(&self) -> usize {
        self.edges
    }

    /// Adds `node`, or gives the one of its key that is there already.
    pub fn add(&mut self, node: Node) -> Id {
        if let Some(id) = self.keys.get(&node.key) {
            return *id;
        }
        let id = self.nodes.len() as Id;
        self.keys.insert(node.key.clone(), id);
        self.nodes.push(node);
        self.ties.push(Vec::new());
        self.said.push(Default::default());
        id
    }

    /// Ties `a` and `b`, once.
    pub fn tie(&mut self, a: Id, b: Id, how: EdgeKind) {
        if a == b || self.ties[a as usize].iter().any(|(to, _)| *to == b) {
            return;
        }
        self.ties[a as usize].push((b, how));
        self.ties[b as usize].push((a, how));
        self.edges += 1;
    }

    /// Gives `thing` the tags `names`.
    pub fn tag_all(&mut self, thing: Id, names: &[String]) {
        self.label(thing, None, names, None);
    }

    /// Gives `thing` the tags `names`, each a plain tag of no source.
    fn label(
        &mut self,
        thing: Id,
        source: Option<usize>,
        names: &[String],
        resolver: Option<&Resolver>,
    ) {
        for name in names {
            self.name(thing, source, (Facet::Tag, ""), name, resolver);
        }
    }

    /// Gives `thing` of the source at `source` the name `name` of the
    /// list `list` (with what it lies under there), as the tag that
    /// `resolver` says it is.
    fn name(
        &mut self,
        thing: Id,
        source: Option<usize>,
        list: (Facet, &str),
        name: &str,
        resolver: Option<&Resolver>,
    ) {
        let (facet, under) = list;
        let name = name.trim().trim_start_matches('#').trim();
        if name.is_empty() {
            return;
        }
        let (key, shown) = match (resolver, source) {
            (Some(resolver), Some(source)) => resolver.key(source, facet, name),
            _ => (tag_key(name), None),
        };
        let tag = self.add(Node {
            kind: NodeKind::Tag,
            key,
            title: shown.unwrap_or(name).to_owned(),
            path: None,
            at: None,
            end: None,
            detail: String::new(),
            source: None,
        });
        if shown.is_some() {
            self.chosen.insert(tag);
        }
        self.tie(thing, tag, EdgeKind::Tagged);
        let word = matching::plain(name);
        let called = self.called.entry(tag).or_default();
        let at = (called.iter())
            .position(|c| {
                c.source == source && c.facet == facet && matching::plain(&c.name) == word
            })
            .unwrap_or_else(|| {
                called.push(Called {
                    source,
                    facet,
                    under: under.to_owned(),
                    name: name.to_owned(),
                    things: 0,
                });
                called.len() - 1
            });
        called[at].things += 1;
    }

    /// Every name of every tag.
    fn all_names(&self) -> impl Iterator<Item = (Id, &Called)> {
        (self.called.iter()).flat_map(|(id, called)| called.iter().map(|c| (*id, c)))
    }

    /// The names the tag `id` was made of, with the source of each.
    pub fn names(&self, id: Id) -> &[Called] {
        self.called.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The tag that the name `name` of the list `facet` of the source
    /// at `source` is.
    pub fn tag_called(&self, source: usize, facet: Facet, name: &str) -> Option<Id> {
        let word = matching::plain(name);
        (self.all_names())
            .find(|(_, c)| {
                c.source == Some(source) && c.facet == facet && matching::plain(&c.name) == word
            })
            .map(|(id, _)| id)
    }

    /// Calls each tag of several names by one of them, as `shown` says.
    /// A tag whose names differ in their case only keeps the first, and
    /// one the user chose a name for keeps that.
    fn entitle(&mut self, shown: Shown) {
        for (id, called) in &self.called {
            let first = matching::plain(&called[0].name);
            if self.chosen.contains(id) || called.iter().all(|c| matching::plain(&c.name) == first)
            {
                continue;
            }
            // The things of a name, in all the sources that have it.
            let things = |name: &str| -> usize {
                (called.iter())
                    .filter(|c| matching::plain(&c.name) == matching::plain(name))
                    .map(|c| c.things)
                    .sum()
            };
            let mut best = &called[0];
            for other in &called[1..] {
                let better = match shown {
                    Shown::Most => things(&other.name) > things(&best.name),
                    Shown::Longest => other.name.chars().count() > best.name.chars().count(),
                    Shown::First => (other.source, other.facet) < (best.source, best.facet),
                };
                if better {
                    best = other;
                }
            }
            self.nodes[*id as usize].title = best.name.clone();
        }
    }

    /// The tags that may be the same as the tag `id`: with `typed`
    /// empty, those whose names are like one of its names, the most
    /// alike first; else those with `typed` in a name. At most `most`,
    /// the tags of more things first among equals.
    pub fn likely(&self, id: Id, typed: &str, most: usize) -> Vec<Id> {
        let typed = matching::folded(typed);
        let mine = self.names(id);
        let mut found: Vec<(u8, usize, Id)> = (self.called.iter())
            .filter(|(other, _)| **other != id)
            .filter_map(|(other, called)| {
                let score = match typed.is_empty() {
                    true => (called.iter())
                        .flat_map(|c| mine.iter().map(|m| matching::alike(&c.name, &m.name)))
                        .max()
                        .unwrap_or(0),
                    false => u8::from(
                        called
                            .iter()
                            .any(|c| matching::folded(&c.name).contains(&typed)),
                    ),
                };
                let things = self.ties[*other as usize].len();
                (score > 0).then_some((score, things, *other))
            })
            .collect();
        found.sort_by(|a, b| {
            (b.0.cmp(&a.0)).then(b.1.cmp(&a.1)).then_with(|| {
                self.nodes[a.2 as usize]
                    .title
                    .cmp(&self.nodes[b.2 as usize].title)
            })
        });
        found.truncate(most);
        found.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Every tag with how many shown things carry it, the most first.
    pub fn tags(&self, filter: &Filter) -> Vec<(Id, usize)> {
        let mut tags: Vec<(Id, usize)> = (self.nodes.iter().enumerate())
            .filter(|(_, node)| node.kind == NodeKind::Tag)
            .map(|(id, _)| {
                let count = (self.ties[id].iter())
                    .filter(|(to, _)| filter.shows(&self.nodes[*to as usize]))
                    .count();
                (id as Id, count)
            })
            .filter(|(_, count)| *count > 0)
            .collect();
        tags.sort_by(|a, b| {
            (b.1.cmp(&a.1)).then_with(|| {
                self.nodes[a.0 as usize]
                    .title
                    .cmp(&self.nodes[b.0 as usize].title)
            })
        });
        tags
    }

    /// The shown things that happened between `from` and `to`, in the
    /// order they happened.
    pub fn dated(&self, filter: &Filter, from: i64, to: i64) -> Vec<Id> {
        let mut found: Vec<Id> = (self.nodes.iter().enumerate())
            .filter(|(_, node)| node.kind != NodeKind::Tag && filter.kinds[node.kind.index()])
            .filter(|(_, node)| matches!((node.at, node.until()), (Some(at), Some(until)) if until >= from && at <= to))
            .map(|(id, _)| id as Id)
            .collect();
        found.sort_by_key(|id| self.nodes[*id as usize].at);
        found
    }

    /// When the first and the last dated thing happened.
    pub fn span(&self) -> Option<(i64, i64)> {
        let at = self.nodes.iter().filter_map(|node| node.at);
        let first = at.clone().min()?;
        let last = (self.nodes.iter().filter_map(Node::until)).max()?;
        Some((first, last))
    }

    /// The first node that is a thing and not a tag, by date: where a
    /// pane with nothing chosen starts. The tag given most is better.
    pub fn start(&self, filter: &Filter) -> Option<Id> {
        self.tags(filter).first().map(|(id, _)| *id).or_else(|| {
            (self.nodes.iter().enumerate())
                .find(|(_, node)| filter.shows(node))
                .map(|(id, _)| id as Id)
        })
    }

    /// The nodes around `id` that `filter` shows: at most `limit` in
    /// the inner ring and `outer` in the outer one.
    pub fn around(&self, id: Id, filter: &Filter, limit: usize, outer: usize) -> Around {
        let Some(center) = self.nodes.get(id as usize) else {
            return Around::default();
        };
        let mut inner: Vec<(Id, EdgeKind)> = (self.ties[id as usize].iter())
            .filter(|(to, _)| filter.shows(&self.nodes[*to as usize]))
            .copied()
            .collect();
        inner.sort_by(|a, b| {
            let (na, nb) = (&self.nodes[a.0 as usize], &self.nodes[b.0 as usize]);
            (nb.kind == NodeKind::Tag)
                .cmp(&(na.kind == NodeKind::Tag))
                .then_with(|| na.kind.index().cmp(&nb.kind.index()))
                .then_with(|| na.at.cmp(&nb.at))
                .then_with(|| na.title.cmp(&nb.title))
        });
        let all = inner.len();
        let near: HashSet<Id> = inner.iter().map(|(to, _)| *to).chain([id]).collect();
        let mut scores: HashMap<Id, f32> = HashMap::new();
        match center.kind {
            // The tags that the things of this tag carry too.
            NodeKind::Tag => {
                for (thing, _) in &inner {
                    for (tag, how) in &self.ties[*thing as usize] {
                        if *how == EdgeKind::Tagged && *tag != id {
                            *scores.entry(*tag).or_default() += 1.0;
                        }
                    }
                }
            }
            // The things that share its tags, a tag that few things
            // carry counting for more than one that many do.
            _ => {
                for (tag, how) in &self.ties[id as usize] {
                    if *how != EdgeKind::Tagged {
                        continue;
                    }
                    let many = self.ties[*tag as usize].len() as f32;
                    let weight = 1.0 / (1.0 + many).ln();
                    for (thing, _) in &self.ties[*tag as usize] {
                        if !near.contains(thing) && filter.shows(&self.nodes[*thing as usize]) {
                            *scores.entry(*thing).or_default() += weight;
                        }
                    }
                }
            }
        }
        let mut far: Vec<(Id, f32)> = scores.into_iter().collect();
        far.sort_by(|a, b| {
            (b.1.total_cmp(&a.1)).then_with(|| {
                self.nodes[a.0 as usize]
                    .title
                    .cmp(&self.nodes[b.0 as usize].title)
            })
        });
        far.truncate(outer);
        inner.truncate(limit);
        Around {
            inner,
            outer: far,
            all,
        }
    }

    /// Ties what happened during an event to it, and what happened on
    /// the day of a daily note to the note.
    /// Puts in what the file `path` of the source at `source` said.
    /// Notes are noted in `notes` with their links, which are tied once
    /// every source is in.
    fn take(
        &mut self,
        source: usize,
        path: &Path,
        said: &Said,
        notes: &mut Vec<(Id, PathBuf, Vec<String>)>,
        people: &HashMap<(usize, String), String>,
        resolver: &Resolver,
    ) {
        if let Some(problem) = &said.problem {
            self.problems.push(problem.clone());
        }
        let mut ids = Vec::with_capacity(said.pieces.len());
        for piece in &said.pieces {
            let file = piece.path.clone().unwrap_or_else(|| path.to_owned());
            let id = self.add(Node {
                kind: piece.kind,
                key: piece.key.clone(),
                title: piece.title.clone(),
                path: Some(file.clone()),
                at: piece.at,
                end: piece.end,
                detail: piece.detail.clone(),
                source: Some(source),
            });
            if !piece.text.is_empty() {
                self.say(id, piece.text.clone());
            }
            for name in &piece.tags {
                for list in piece.lists_of(name) {
                    self.name(id, Some(source), list, name, Some(resolver));
                }
            }
            if let Some(within) = piece.within.and_then(|w| ids.get(w).copied()) {
                self.tie(id, within, EdgeKind::In);
            }
            if piece.kind == NodeKind::Note {
                // A note of a person carries the person's name, and so
                // does each note that links to it.
                let person = (Facet::Person, "");
                if let Some(name) = piece.stands.first() {
                    self.name(id, Some(source), person, name, Some(resolver));
                }
                let mut linked: Vec<&String> = (piece.links.iter())
                    .filter_map(|link| people.get(&(source, notes::linked_name(link)?)))
                    .collect();
                linked.sort();
                linked.dedup();
                for name in linked {
                    self.name(id, Some(source), person, name, Some(resolver));
                }
                notes.push((id, file, piece.links.clone()));
            }
            ids.push(id);
        }
    }

    fn tie_by_date(&mut self) {
        let mut dated: Vec<(i64, Id)> = (self.nodes.iter().enumerate())
            .filter(|(_, node)| {
                matches!(
                    node.kind,
                    NodeKind::Photo | NodeKind::Note | NodeKind::Highlight
                )
            })
            .filter_map(|(id, node)| Some((node.at?, id as Id)))
            .collect();
        dated.sort();
        let within = |from: i64, to: i64| -> Vec<Id> {
            let first = dated.partition_point(|(at, _)| *at < from);
            (dated[first..].iter())
                .take_while(|(at, _)| *at < to)
                .map(|(_, id)| *id)
                .collect()
        };
        let mut ties: Vec<(Id, Id, EdgeKind)> = Vec::new();
        for (id, node) in self.nodes.iter().enumerate() {
            let Some(at) = node.at else { continue };
            match node.kind {
                NodeKind::Event => {
                    let end = node.end.unwrap_or(at + 3600).max(at + 1);
                    for thing in within(at, end) {
                        ties.push((thing, id as Id, EdgeKind::During));
                    }
                }
                NodeKind::Note if notes::is_daily(node) => {
                    let day = at.div_euclid(DAY) * DAY;
                    for thing in within(day, day + DAY) {
                        if thing as usize != id && self.nodes[thing as usize].kind != NodeKind::Note
                        {
                            ties.push((thing, id as Id, EdgeKind::SameDay));
                        }
                    }
                }
                _ => {}
            }
        }
        for (a, b, how) in ties {
            self.tie(a, b, how);
        }
    }
}

/// How far a reading of the sources is, and a way to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    /// How many files were looked at.
    pub files: AtomicUsize,
    /// The source being read.
    pub now: Mutex<String>,
    stop: AtomicBool,
}

impl Progress {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn reading(&self, what: String) {
        if let Ok(mut now) = self.now.lock() {
            *now = what;
        }
    }
}

/// How many files of one source are read at most: a folder past that
/// is read in part, and says so.
const MOST: usize = 200_000;

/// The files under `dir` whose names end in one of `endings`, without
/// what is hidden. A file is given as itself.
fn files_under(dir: &Path, endings: &[&str], progress: &Progress) -> Vec<PathBuf> {
    let fits = |path: &Path| {
        (path.extension().and_then(|e| e.to_str()))
            .is_some_and(|e| endings.iter().any(|want| want.eq_ignore_ascii_case(e)))
    };
    if dir.is_file() {
        return match fits(dir) {
            true => vec![dir.to_owned()],
            false => Vec::new(),
        };
    }
    let mut found = Vec::new();
    let mut left = vec![dir.to_owned()];
    while let Some(dir) = left.pop() {
        if progress.stopped() || found.len() >= MOST {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                left.push(path);
            } else if kind.is_file() && fits(&path) {
                progress.files.fetch_add(1, Ordering::Relaxed);
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// When a file was last changed, as the clock here showed it.
pub fn changed(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(local(time))
}

/// A time as seconds since 1970 by the clock here.
pub fn local(time: SystemTime) -> i64 {
    chrono::DateTime::<chrono::Local>::from(time)
        .naive_local()
        .and_utc()
        .timestamp()
}

/// The endings of the files a source of `kind` reads.
fn endings(kind: SourceKind) -> &'static [&'static str] {
    match kind {
        SourceKind::Photos => &[
            "jpg", "jpeg", "jpe", "tif", "tiff", "heic", "heif", "avif", "png", "webp", "jxl",
            "arw", "cr2", "cr3", "dng", "nef", "nrw", "orf", "pef", "raf", "rw2", "srw",
        ],
        SourceKind::Notes => &["md", "markdown"],
        SourceKind::Pdfs => &["pdf"],
        SourceKind::Calendar => &["ics", "ical"],
        SourceKind::CalendarApp => calendars::ENDINGS,
        SourceKind::Books => books::ENDINGS,
        SourceKind::DigiKam | SourceKind::ApplePhotos | SourceKind::CalendarWeb => &[],
    }
}

/// The files a source reads: those under its folder, or the database of
/// a library.
pub fn files_of(source: &Source, progress: &Progress) -> Vec<PathBuf> {
    match source.kind {
        SourceKind::DigiKam | SourceKind::ApplePhotos => {
            library::database(source.kind, &source.path)
                .into_iter()
                .collect()
        }
        SourceKind::CalendarApp => calendars::files(&source.path, progress),
        SourceKind::Books => books::files(&source.path, progress),
        // What an address gives is fetched while the sources are read.
        SourceKind::CalendarWeb => Vec::new(),
        kind => files_under(&source.path, endings(kind), progress),
    }
}

/// What the file `path` of `source` says.
fn read_file(source: &Source, path: &Path) -> Said {
    match source.kind {
        SourceKind::Photos => photo(path),
        SourceKind::Notes => notes::note(path, &source.path),
        SourceKind::Pdfs => pdf::file(path),
        SourceKind::Calendar => ics::calendar(path),
        SourceKind::DigiKam => library::digikam(path),
        SourceKind::ApplePhotos => library::apple(path),
        SourceKind::CalendarApp => calendars::read(path),
        SourceKind::Books => books::read(path),
        SourceKind::CalendarWeb => {
            let address = source.path.to_string_lossy();
            match std::fs::read_to_string(path) {
                Ok(text) => ics::said_of(&text, &address, &calendars::address_name(&address)),
                Err(e) => Said::problem(format!("{address} could not be read: {e}")),
            }
        }
    }
}

/// Whether `path` is the address of a calendar on the web.
pub fn is_address(path: &Path) -> bool {
    calendars::is_address(path)
}

/// How many files of the sources were read again, and how many were
/// taken as they were kept from before.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub read: usize,
    pub kept: usize,
}

/// Reads `sources` into a graph: each file that changed since it was
/// last read, and what was kept of the others. What cannot be read is
/// noted in [`Graph::problems`] and does not stop the rest.
pub fn build(sources: &[Source], progress: &Progress) -> Graph {
    build_counting(sources, progress).0
}

/// As [`build`], saying how many files were read and how many kept.
pub fn build_counting(sources: &[Source], progress: &Progress) -> (Graph, Counts) {
    build_kept_in(sources, progress, cache::root().as_deref())
}

/// As [`build_counting`], with what is read kept in `root`, or nowhere.
pub fn build_kept_in(
    sources: &[Source],
    progress: &Progress,
    root: Option<&Path>,
) -> (Graph, Counts) {
    let (pieces, counts) = gather_kept_in(sources, progress, root);
    (assemble(&pieces, sources, &Matching::default()), counts)
}

/// What the files of some sources said, before it is a graph.
#[derive(Debug, Default)]
pub struct Pieces {
    /// What each file said, with the place of its source.
    said: Vec<(usize, PathBuf, Said)>,
    problems: Vec<String>,
}

/// Puts the graph together from what the files of `sources` said, with
/// the names that `matching` says are one as one tag. No file is read.
pub fn assemble(pieces: &Pieces, sources: &[Source], matching: &Matching) -> Graph {
    let resolver = Resolver::new(matching, sources);
    let mut graph = Graph::default();
    let mut notes_seen: Vec<(Id, PathBuf, Vec<String>)> = Vec::new();
    // The notes that stand for a person, by each of their names.
    let mut people: HashMap<(usize, String), String> = HashMap::new();
    for (at, _, said) in &pieces.said {
        for piece in &said.pieces {
            for name in &piece.stands {
                people
                    .entry((*at, name.trim().to_lowercase()))
                    .or_insert_with(|| piece.stands[0].clone());
            }
        }
    }
    for (at, path, said) in &pieces.said {
        graph.take(*at, path, said, &mut notes_seen, &people, &resolver);
    }
    // The problems of the sources first, as they were found first.
    let of_files = std::mem::replace(&mut graph.problems, pieces.problems.clone());
    graph.problems.extend(of_files);
    notes::tie_links(&mut graph, &notes_seen);
    graph.tie_by_date();
    graph.entitle(resolver.shown());
    graph
}

/// Reads what the files of `sources` say: each file that changed since
/// it was last read, and what was kept of the others.
pub fn gather(sources: &[Source], progress: &Progress) -> (Pieces, Counts) {
    gather_kept_in(sources, progress, cache::root().as_deref())
}

fn gather_kept_in(
    sources: &[Source],
    progress: &Progress,
    root: Option<&Path>,
) -> (Pieces, Counts) {
    let mut pieces = Pieces::default();
    let mut counts = Counts::default();
    for (at, source) in sources.iter().enumerate() {
        if !source.on || progress.stopped() {
            continue;
        }
        let web = source.kind == SourceKind::CalendarWeb;
        if !web && !source.path.exists() {
            pieces.problems.push(format!(
                "{} is not there. Choose it again in the sources of the Relations pane",
                source.path.display()
            ));
            continue;
        }
        progress.reading(format!(
            "{}: {}",
            source.kind.label(),
            source.path.display()
        ));
        let mut files = files_of(source, progress);
        if web {
            let into = root.map_or_else(
                || std::env::temp_dir().join("ffss-relations"),
                Path::to_owned,
            );
            let (file, problem) = calendars::fetch(&into, &source.path.to_string_lossy());
            pieces.problems.extend(problem);
            files.extend(file);
        }
        let empty = match source.kind {
            SourceKind::DigiKam => {
                "holds no library of digiKam. Choose its database or the folder it is in"
            }
            SourceKind::ApplePhotos => {
                "holds no library of Apple Photos. Choose its database or the folder it is in"
            }
            SourceKind::CalendarApp => {
                "holds no calendar of Thunderbird, Evolution or Apple Calendar. Choose the \
                 profile of Thunderbird, Evolution's ~/.cache/evolution/calendar or the folder \
                 of Calendar.sqlitedb"
            }
            SourceKind::Books => {
                "holds no highlights of calibre, KOReader, Apple Books or a Kobo reader. Choose \
                 a library of calibre, a folder of books or the reader"
            }
            _ => "",
        };
        if files.is_empty() && !empty.is_empty() {
            pieces
                .problems
                .push(format!("{} {empty}", source.path.display()));
            continue;
        }
        let mut kept = match root {
            Some(root) => cache::load(root, source.kind, &source.path),
            None => cache::Kept::default(),
        };
        let mut still = HashSet::new();
        for path in files {
            if progress.stopped() {
                break;
            }
            let mark = Mark::of(&path, source.kind);
            let said = match mark.and_then(|mark| kept.said(&path, mark)) {
                Some(said) => {
                    counts.kept += 1;
                    said.clone()
                }
                None => {
                    counts.read += 1;
                    let said = read_file(source, &path);
                    if let Some(mark) = mark {
                        kept.keep(path.clone(), mark, said.clone());
                    }
                    said
                }
            };
            still.insert(path.clone());
            pieces.said.push((at, path, said));
        }
        if let Some(root) = root
            && !progress.stopped()
        {
            kept.only(&still);
            if let Err(e) = cache::save(root, source.kind, &source.path, &kept) {
                pieces.problems.push(format!(
                    "What was read of {} could not be kept for the next time: {e}",
                    source.path.display()
                ));
            }
        }
    }
    (pieces, counts)
}

/// What a photo says: when and where it was taken, its tags, and the
/// people its notes file says are in it.
fn photo(path: &Path) -> Said {
    let name = (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut piece = cache::Piece::new(NodeKind::Photo, path.to_string_lossy().into_owned(), name);
    let taken = crate::meta::taken(path);
    piece.at = taken.and_then(|t| t.at).or_else(|| changed(path));
    piece.detail = match taken.and_then(|t| t.place) {
        Some((lat, lon)) => format!("{lat:.4}, {lon:.4}"),
        None => (path.parent()).map_or_else(String::new, |p| p.display().to_string()),
    };
    let noted = crate::tags::of(path);
    piece.tags = noted.given();
    // What is written about it: its title, its description and the
    // comment kept on the file, each once.
    let notes = noted.notes.as_ref().map(|seen| &seen.notes);
    let mut caption: Vec<&str> = Vec::new();
    let written = [
        notes.and_then(|n| n.title.as_deref()),
        notes.and_then(|n| n.description.as_deref()),
        noted.comment.as_deref(),
    ];
    for text in written.into_iter().flatten().map(str::trim) {
        if !text.is_empty() && !caption.contains(&text) {
            caption.push(text);
        }
    }
    piece.text = search::kept(&caption.join("\n"));
    if !crate::remote::is_inside(path) {
        let keywords = piece.tags.clone();
        for person in crate::sidecar::people(path) {
            // A person who is a keyword too is in both lists.
            if keywords
                .iter()
                .any(|k| k.to_lowercase() == person.to_lowercase())
            {
                piece.list(&person, Facet::Tag, "");
            }
            piece.list(&person, Facet::Person, "");
        }
    }
    Said {
        pieces: vec![piece],
        problem: None,
    }
}

/// The sources found in the usual places of the home folder: its
/// folders of pictures and documents, the vaults of Obsidian (a folder
/// with `.obsidian` in it, two folders down at most) and the calendars
/// of Evolution and Thunderbird kept as files.
pub fn suggest() -> Vec<Source> {
    let Some(home) = crate::places::home() else {
        return Vec::new();
    };
    suggest_in(&home)
}

fn suggest_in(home: &Path) -> Vec<Source> {
    let mut found = Vec::new();
    let mut add = |kind: SourceKind, path: PathBuf| {
        if path.exists() && !found.iter().any(|s: &Source| s.path == path) {
            found.push(Source {
                kind,
                path,
                on: true,
            });
        }
    };
    for name in ["Pictures", "Photos", "Obrazy", "Bilder", "Images"] {
        add(SourceKind::Photos, home.join(name));
    }
    let subs = |dir: &Path| -> Vec<PathBuf> {
        (std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path())
            .collect()
    };
    for first in subs(home) {
        if first.join(".obsidian").is_dir() || first.join("logseq").is_dir() {
            add(SourceKind::Notes, first.clone());
            continue;
        }
        for second in subs(&first).into_iter().take(200) {
            if second.join(".obsidian").is_dir() || second.join("logseq").is_dir() {
                add(SourceKind::Notes, second);
            }
        }
    }
    for name in ["Documents", "Dokumenty", "Books", "Papers"] {
        add(SourceKind::Pdfs, home.join(name));
    }
    let evolution = home.join(".local/share/evolution/calendar");
    for dir in subs(&evolution) {
        add(SourceKind::Calendar, dir.join("calendar.ics"));
    }
    for name in ["Calendars", "Calendar"] {
        add(SourceKind::Calendar, home.join(name));
    }
    // digiKam says in its settings which folder its database is in.
    for settings in [".config/digikamrc", "Library/Preferences/digikamrc"] {
        let Ok(text) = std::fs::read_to_string(home.join(settings)) else {
            continue;
        };
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("Database Name=") {
                let dir = PathBuf::from(value.trim());
                if dir.join("digikam4.db").is_file() {
                    add(SourceKind::DigiKam, dir);
                }
            }
        }
    }
    // Calendar programs that keep accounts in step.
    for profiles in [
        ".thunderbird",
        "snap/thunderbird/common/.thunderbird",
        ".var/app/org.mozilla.Thunderbird/.thunderbird",
        "Library/Thunderbird/Profiles",
        "AppData/Roaming/Thunderbird/Profiles",
    ] {
        for profile in subs(&home.join(profiles)) {
            if profile.join("calendar-data/local.sqlite").is_file() {
                add(SourceKind::CalendarApp, profile);
            }
        }
    }
    let evolution = home.join(".cache/evolution/calendar");
    if subs(&evolution)
        .iter()
        .any(|d| d.join("cache.db").is_file())
    {
        add(SourceKind::CalendarApp, evolution);
    }
    for dir in [
        "Library/Group Containers/group.com.apple.calendar",
        "Library/Calendars",
    ] {
        if home.join(dir).join("Calendar.sqlitedb").is_file() {
            add(SourceKind::CalendarApp, home.join(dir));
        }
    }
    // Highlights in e-books.
    for dir in [
        "Calibre Library",
        "Calibre-Bibliothek",
        "Biblioteka calibre",
    ] {
        if home.join(dir).join("metadata.db").is_file() {
            add(SourceKind::Books, home.join(dir));
        }
    }
    let apple_books = home.join("Library/Containers/com.apple.iBooksX/Data/Documents");
    if apple_books.join("AEAnnotation").is_dir() {
        add(SourceKind::Books, apple_books);
    }
    let user = home.file_name().map(|n| n.to_owned()).unwrap_or_default();
    for mounts in [
        PathBuf::from("/media").join(&user),
        PathBuf::from("/run/media").join(&user),
        PathBuf::from("/Volumes"),
    ] {
        for device in subs(&mounts) {
            if device.join(".kobo/KoboReader.sqlite").is_file() {
                add(SourceKind::Books, device);
            }
        }
    }
    for name in ["Pictures", "Photos"] {
        if home.join(name).join("digikam4.db").is_file() {
            add(SourceKind::DigiKam, home.join(name));
        }
        add(
            SourceKind::ApplePhotos,
            home.join(name).join("Photos Library.photoslibrary"),
        );
    }
    found
}

/// A date and a time as text, from seconds since 1970: `2026-06-14
/// 10:30`, without the time when it is midnight.
pub fn when(at: i64) -> String {
    match chrono::DateTime::from_timestamp(at, 0) {
        Some(time) if at.rem_euclid(DAY) == 0 => time.format("%Y-%m-%d").to_string(),
        Some(time) => time.format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

/// Seconds since 1970 at the start of a day written `2026-06-14`.
pub fn day_of(text: &str) -> Option<i64> {
    let date = chrono::NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()?;
    Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(graph: &mut Graph, kind: NodeKind, key: &str, at: Option<&str>) -> Id {
        graph.add(Node {
            kind,
            key: key.to_owned(),
            title: key.to_owned(),
            path: None,
            at: at.and_then(day_of),
            end: None,
            detail: String::new(),
            source: None,
        })
    }

    #[test]
    fn calendar_programs_and_readers_of_e_books_are_found_at_home() {
        let home = tempfile::tempdir().unwrap();
        let at = home.path();
        let touch = |path: &str| {
            let path = at.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        };
        touch(".thunderbird/abc.default/calendar-data/local.sqlite");
        touch(".thunderbird/empty.default/prefs.js");
        touch(".cache/evolution/calendar/1a2b/cache.db");
        touch("Library/Group Containers/group.com.apple.calendar/Calendar.sqlitedb");
        touch("Calibre Library/metadata.db");
        touch("Library/Containers/com.apple.iBooksX/Data/Documents/AEAnnotation/a.sqlite");
        let found: Vec<(SourceKind, PathBuf)> = (suggest_in(at).into_iter())
            .filter(|s| matches!(s.kind, SourceKind::CalendarApp | SourceKind::Books))
            .map(|s| (s.kind, s.path))
            .collect();
        assert_eq!(
            found,
            [
                (SourceKind::CalendarApp, at.join(".thunderbird/abc.default")),
                (
                    SourceKind::CalendarApp,
                    at.join(".cache/evolution/calendar")
                ),
                (
                    SourceKind::CalendarApp,
                    at.join("Library/Group Containers/group.com.apple.calendar")
                ),
                (SourceKind::Books, at.join("Calibre Library")),
                (
                    SourceKind::Books,
                    at.join("Library/Containers/com.apple.iBooksX/Data/Documents")
                ),
            ]
        );
    }

    #[test]
    fn books_and_calendars_of_programs_are_read_as_sources() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let sources = [
            Source {
                kind: SourceKind::Books,
                path: fixtures.join("books").join("calibre"),
                on: true,
            },
            Source {
                kind: SourceKind::CalendarApp,
                path: fixtures.join("sqlite").join("thunderbird"),
                on: true,
            },
            Source {
                kind: SourceKind::Books,
                path: fixtures.join("sqlite").join("thunderbird"),
                on: true,
            },
            Source {
                kind: SourceKind::CalendarWeb,
                path: PathBuf::from("http://127.0.0.1:9/nothing.ics"),
                on: true,
            },
        ];
        let kept = tempfile::tempdir().unwrap();
        let (graph, _) = build_kept_in(&sources, &Progress::default(), Some(kept.path()));
        let book = graph.find(
            &(["books", "calibre", "Anna Writer", "The Sea (1)"].iter())
                .fold(fixtures.clone(), |at, part| at.join(part))
                .join("The Sea - Anna Writer.epub")
                .to_string_lossy(),
        );
        let book = book.expect("the book");
        assert_eq!(graph.node(book).unwrap().kind, NodeKind::Book);
        // The highlight and the event share the day, the book and the
        // author's tags hold.
        let tag = graph.find(&tag_key("travel")).expect("the tag of the book");
        assert!(graph.neighbors(book).iter().any(|(n, _)| *n == tag));
        assert!(graph.find(&tag_key("work")).is_some());
        // A folder with no highlights and an address that gives nothing
        // are problems, and the rest is read.
        assert_eq!(graph.problems.len(), 2, "{:?}", graph.problems);
        assert!(graph.problems[0].contains("holds no highlights"));
        assert!(graph.problems[1].contains("could not be fetched"));
    }

    #[test]
    fn only_what_changed_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(vault.join(format!("{name}.md")), format!("# {name} #sea\n")).unwrap();
        }
        let kept = dir.path().join("kept");
        let sources = [Source {
            kind: SourceKind::Notes,
            path: vault.clone(),
            on: true,
        }];
        let read = |sources: &[Source]| build_kept_in(sources, &Progress::default(), Some(&kept));
        let (graph, counts) = read(&sources);
        assert_eq!(counts, Counts { read: 3, kept: 0 });
        assert_eq!(graph.problems, Vec::<String>::new());
        let (again, counts) = read(&sources);
        assert_eq!(counts, Counts { read: 0, kept: 3 });
        assert_eq!(again.len(), graph.len());
        assert_eq!(again.edges(), graph.edges());
        // A note changed, one went and one came.
        std::fs::write(vault.join("a.md"), "# a\nlonger now, #hel\n").unwrap();
        std::fs::remove_file(vault.join("b.md")).unwrap();
        std::fs::write(vault.join("d.md"), "# d\n").unwrap();
        let (now, counts) = read(&sources);
        assert_eq!(counts, Counts { read: 2, kept: 1 });
        assert!(now.find("#hel").is_some());
        assert!(now.find(&vault.join("b.md").to_string_lossy()).is_none());
    }

    #[test]
    fn matched_names_are_one_tag_and_no_file_is_read_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let (vault, other) = (dir.path().join("vault"), dir.path().join("other"));
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(vault.join("a.md"), "# a\n#people/anna #sea\n").unwrap();
        std::fs::write(vault.join("b.md"), "# b\n#people/anna\n").unwrap();
        std::fs::write(other.join("c.md"), "# c\n#Anna-Kowalska #Sea\n").unwrap();
        std::fs::write(other.join("d.md"), "# d\n#anna #other/Anna\n").unwrap();
        let source = |path: &Path| Source {
            kind: SourceKind::Notes,
            path: path.to_owned(),
            on: true,
        };
        let sources = [source(&vault), source(&other)];
        let (pieces, counts) = gather_kept_in(&sources, &Progress::default(), None);
        assert_eq!(counts.read, 4);
        let mut matching = Matching::default();
        let graph = assemble(&pieces, &sources, &matching);
        let anna = graph.find("#people/anna").unwrap();
        assert_eq!(graph.neighbors(anna).len(), 2);
        let sea = graph.find("#sea").unwrap();
        assert_eq!(graph.node(sea).unwrap().title, "sea", "the first case");
        assert_eq!(graph.names(sea).len(), 2, "one of each source");
        assert_eq!(graph.names(anna)[0].things, 2);
        // What may be the same: the alike first, then what was typed.
        let full = graph.find("#anna-kowalska").unwrap();
        let short = graph.find("#anna").unwrap();
        let path = graph.find("#other/anna").unwrap();
        assert_eq!(graph.likely(anna, "", 9), vec![short, path, full]);
        assert_eq!(graph.likely(anna, "KOWAL", 9), vec![full]);
        assert_eq!(graph.likely(anna, "", 1).len(), 1);
        // Matched: one tag with the three notes, called by the name of
        // most things.
        let name = |at: usize, name: &str| Name {
            origin: Origin::of(&sources[at]),
            facet: Facet::Tag,
            name: name.to_owned(),
        };
        matching.join(&[name(0, "people/anna")], &[name(1, "Anna-Kowalska")]);
        let graph = assemble(&pieces, &sources, &matching);
        assert!(graph.find("#people/anna").is_none());
        let anna = graph.find("#=people/anna").unwrap();
        assert_eq!(graph.neighbors(anna).len(), 3);
        assert_eq!(graph.node(anna).unwrap().title, "people/anna");
        let called: Vec<(Option<usize>, &str, usize)> = (graph.names(anna).iter())
            .map(|c| (c.source, c.name.as_str(), c.things))
            .collect();
        assert_eq!(
            called,
            [(Some(0), "people/anna", 2), (Some(1), "Anna-Kowalska", 1)]
        );
        matching.shown = Shown::Longest;
        let graph = assemble(&pieces, &sources, &matching);
        assert_eq!(graph.node(anna).unwrap().title, "Anna-Kowalska");
        matching.shown = Shown::First;
        let graph = assemble(&pieces, &sources, &matching);
        assert_eq!(graph.node(anna).unwrap().title, "people/anna");
        matching.call(&[name(0, "people/anna")], Some("Ania".into()));
        let graph = assemble(&pieces, &sources, &matching);
        assert_eq!(graph.node(anna).unwrap().title, "Ania");
        assert_eq!(
            graph.tag_called(1, Facet::Tag, "#anna-kowalska"),
            Some(anna)
        );
        assert_eq!(graph.tag_called(0, Facet::Tag, "anna-kowalska"), None);
        // A source that keeps its names to itself has a sea of its own.
        matching.set_separate(&Origin::of(&sources[1]), true);
        let graph = assemble(&pieces, &sources, &matching);
        let sea = graph.find("#sea").unwrap();
        assert_eq!(graph.neighbors(sea).len(), 1);
        assert_eq!(graph.tags(&Filter::default()).len(), 5);
    }

    #[test]
    fn people_are_read_from_each_source_and_offered_by_their_days() {
        use matching::{Standing, pair};
        let dir = tempfile::tempdir().unwrap();
        let (vault, photos) = (dir.path().join("vault"), dir.path().join("photos"));
        std::fs::create_dir_all(vault.join("People")).unwrap();
        std::fs::create_dir_all(&photos).unwrap();
        // A note in People stands for a person, under each of its names.
        std::fs::write(
            vault.join("People/Anna Kowalska.md"),
            "---\naliases: [Ania]\n---\nMy sister.\n",
        )
        .unwrap();
        std::fs::write(vault.join("Tomek.md"), "---\ntype: person\n---\n").unwrap();
        std::fs::write(vault.join("2026-06-14.md"), "With [[Anna Kowalska]].\n").unwrap();
        std::fs::write(vault.join("2026-06-15.md"), "[[Ania]] and [[Tomek]].\n").unwrap();
        std::fs::write(
            vault.join("2026-07-02.md"),
            "[[People/Anna Kowalska|her]]\n",
        )
        .unwrap();
        // Photos whose notes files name who is in them, otherwise
        // written, taken on the days of those notes.
        let photo = |name: &str, day: &str, people: &[&str]| {
            let file = photos.join(format!("{name}.jpg"));
            std::fs::write(&file, b"no picture").unwrap();
            let at = std::time::UNIX_EPOCH
                + std::time::Duration::from_secs(day_of(day).unwrap() as u64 + 12 * 3600);
            (std::fs::File::options().write(true).open(&file).unwrap())
                .set_modified(at)
                .unwrap();
            let keyword = match people.contains(&"T. K.") {
                true => "<rdf:li>T. K.</rdf:li>",
                false => "",
            };
            let entries: String = people
                .iter()
                .map(|p| format!("<rdf:li>{p}</rdf:li>"))
                .collect();
            std::fs::write(
                photos.join(format!("{name}.xmp")),
                format!(
                    "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
                     xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
                     <rdf:Description rdf:about=\"\" \
                     xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
                     xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\">\
                     <dc:subject><rdf:Bag><rdf:li>sea</rdf:li>{keyword}</rdf:Bag></dc:subject>\
                     <Iptc4xmpExt:PersonInImage><rdf:Bag>{entries}</rdf:Bag></Iptc4xmpExt:PersonInImage>\
                     </rdf:Description></rdf:RDF></x:xmpmeta>"
                ),
            )
            .unwrap();
        };
        photo("a", "2026-06-14", &["A. K.", "T. K."]);
        photo("b", "2026-06-15", &["A. K."]);
        photo("c", "2026-07-02", &["A. K."]);
        let source = |kind, path: &Path| Source {
            kind,
            path: path.to_owned(),
            on: true,
        };
        let sources = [
            source(SourceKind::Notes, &vault),
            source(SourceKind::Photos, &photos),
        ];
        let (pieces, _) = gather_kept_in(&sources, &Progress::default(), None);
        let matching = Matching::default();
        let graph = assemble(&pieces, &sources, &matching);
        let lists = graph.lists(&sources);
        let people_of = |at: usize| {
            (lists.iter())
                .find(|(list, _)| {
                    list.origin == Origin::of(&sources[at]) && list.facet == Facet::Person
                })
                .map(|(list, _)| list.clone())
                .expect("a list of people")
        };
        let (notes, faces) = (people_of(0), people_of(1));
        // The person's note and the three notes that link to it, by
        // its name, its other name and its path.
        let names = graph.names_in(&notes, &sources);
        let told: Vec<(&str, usize)> = names.iter().map(|e| (e.shown.as_str(), e.things)).collect();
        assert_eq!(told, [("Anna Kowalska", 4), ("Tomek", 2)]);
        // A person of a photo who is a keyword too is one tag with it.
        let theirs = graph.names_in(&faces, &sources);
        let told: Vec<(&str, usize)> = theirs
            .iter()
            .map(|e| (e.shown.as_str(), e.things))
            .collect();
        assert_eq!(told, [("A. K.", 3), ("T. K.", 1)]);
        assert_eq!(
            graph.tag_called(1, Facet::Tag, "T. K."),
            graph.tag_called(1, Facet::Person, "T. K.")
        );
        // Written otherwise, but on the same three days: offered. One
        // shared day is not enough.
        let rows = pair(&graph, &sources, &matching, &notes, &faces);
        let told: Vec<(&str, Option<&str>, Standing)> = (rows.iter())
            .map(|r| {
                let right = r.right.as_ref().map(|e| e.shown.as_str());
                (r.left.shown.as_str(), right, r.standing)
            })
            .collect();
        assert_eq!(
            told,
            [
                ("Anna Kowalska", Some("A. K."), Standing::Days(3)),
                ("Tomek", None, Standing::Alone),
            ]
        );
        assert_eq!(rows[0].standing.why(), "on the same 3 days");
        // The other way round, two names share a day with one: it is
        // offered to the one it shares most with only.
        let rows = pair(&graph, &sources, &matching, &faces, &notes);
        let told: Vec<(&str, Option<&str>, Standing)> = (rows.iter())
            .map(|r| {
                let right = r.right.as_ref().map(|e| e.shown.as_str());
                (r.left.shown.as_str(), right, r.standing)
            })
            .collect();
        assert_eq!(
            told,
            [
                ("A. K.", Some("Anna Kowalska"), Standing::Days(3)),
                ("T. K.", None, Standing::Alone),
            ]
        );
    }

    #[test]
    fn two_lists_are_held_against_each_other() {
        use matching::{Standing, pair};
        let dir = tempfile::tempdir().unwrap();
        let (vault, other) = (dir.path().join("vault"), dir.path().join("other"));
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            vault.join("a.md"),
            "#people/anna #people/tomek #people/ola #people/ewa #sea\n",
        )
        .unwrap();
        std::fs::write(vault.join("b.md"), "#people/anna\n").unwrap();
        std::fs::write(
            other.join("c.md"),
            "#Anna-Kowalska #Tomek #Ewa-Lis #Ewa-Nowak #Sea\n",
        )
        .unwrap();
        std::fs::write(
            other.join("plans.ics"),
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Trip\r\n\
             DTSTART;VALUE=DATE:20260609\r\nCATEGORIES:Sea,travel\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        )
        .unwrap();
        let source = |kind, path: &Path| Source {
            kind,
            path: path.to_owned(),
            on: true,
        };
        let sources = [
            source(SourceKind::Notes, &vault),
            source(SourceKind::Notes, &other),
            source(SourceKind::Calendar, &other),
        ];
        let (pieces, _) = gather_kept_in(&sources, &Progress::default(), None);
        let mut matching = Matching::default();
        let graph = assemble(&pieces, &sources, &matching);
        // The lists: all tags of each vault, those under people/, and
        // the categories of the calendar.
        let lists = graph.lists(&sources);
        let said: Vec<(usize, String, usize)> = (lists.iter())
            .map(|(list, names)| {
                let at = (sources.iter()).position(|s| Origin::of(s) == list.origin);
                (at.unwrap(), list.what(), *names)
            })
            .collect();
        assert_eq!(
            said,
            [
                (0, "Tags".to_owned(), 5),
                (0, "Tags under people/".to_owned(), 4),
                (1, "Tags".to_owned(), 5),
                (2, "Categories".to_owned(), 2),
            ]
        );
        let (people, theirs) = (&lists[1].0, &lists[2].0);
        let rows = pair(&graph, &sources, &matching, people, theirs);
        let told: Vec<(&str, Option<&str>, Standing)> = (rows.iter())
            .map(|r| {
                let right = r.right.as_ref().map(|e| e.shown.as_str());
                (r.left.shown.as_str(), right, r.standing)
            })
            .collect();
        assert_eq!(
            told,
            [
                ("anna", Some("Anna-Kowalska"), Standing::Starts),
                // Two names start with it: neither is offered.
                ("ewa", None, Standing::Alone),
                ("ola", None, Standing::Alone),
                ("tomek", Some("Tomek"), Standing::Same),
            ]
        );
        assert_eq!(rows[0].left.things, 2);
        assert!(rows[3].standing.is_offer() && !rows[1].standing.is_offer());
        // An offer taken is a match; one refused is not made again.
        let (anna, tomek) = (&rows[0], &rows[3]);
        matching.join(
            std::slice::from_ref(&anna.left.name),
            std::slice::from_ref(&anna.right.as_ref().unwrap().name),
        );
        matching.refuse(&tomek.left.name, &tomek.right.as_ref().unwrap().name);
        matching.refuse(&tomek.right.as_ref().unwrap().name, &tomek.left.name);
        assert_eq!(matching.refused.len(), 1);
        let graph = assemble(&pieces, &sources, &matching);
        let rows = pair(&graph, &sources, &matching, people, theirs);
        assert_eq!(rows[0].standing, Standing::Matched);
        assert_eq!(rows[0].standing.why(), "one tag");
        assert_eq!(rows[3].standing, Standing::Alone);
        // The category Sea is the tag sea of the notes, until the list
        // of categories keeps its names to itself.
        let sea = graph.find("#sea").unwrap();
        assert_eq!(graph.names(sea).len(), 3);
        let calendar = &lists[3].0;
        matching.set_separate_list(&calendar.origin, calendar.facet, true);
        assert!(matching.is_separate_list(&calendar.origin, Facet::Category));
        let graph = assemble(&pieces, &sources, &matching);
        let sea = graph.find("#sea").unwrap();
        assert_eq!(graph.names(sea).len(), 2);
        assert_eq!(
            graph
                .tag_called(2, Facet::Category, "sea")
                .map(|id| graph.names(id).len()),
            Some(1)
        );
        matching.set_separate_list(&calendar.origin, calendar.facet, false);
        assert!(matching.separate_lists.is_empty());
    }

    #[test]
    fn a_tag_gathers_what_carries_it_and_the_tags_given_with_it() {
        let mut graph = Graph::default();
        let photo = thing(&mut graph, NodeKind::Photo, "a.jpg", Some("2026-06-14"));
        let note = thing(&mut graph, NodeKind::Note, "trip.md", Some("2026-06-10"));
        let other = thing(&mut graph, NodeKind::Photo, "b.jpg", Some("2026-07-01"));
        graph.tag_all(photo, &["Hel".into(), "sea".into()]);
        graph.tag_all(note, &["hel".into(), "family".into(), "sea".into()]);
        graph.tag_all(other, &["family".into()]);
        let hel = graph.find("#hel").unwrap();
        assert_eq!(
            graph.node(hel).unwrap().title,
            "Hel",
            "the first case seen is kept"
        );
        let around = graph.around(hel, &Filter::default(), 50, 6);
        let inner: Vec<Id> = around.inner.iter().map(|(id, _)| *id).collect();
        assert_eq!(inner, vec![photo, note], "photos before notes");
        let sea = graph.find("#sea").unwrap();
        assert_eq!(
            around.outer.first().map(|(id, _)| *id),
            Some(sea),
            "sea is with both"
        );
        // Only June: the July photo goes, and so would its tag's count.
        let june = Filter {
            from: day_of("2026-06-01"),
            to: day_of("2026-06-30"),
            ..Filter::default()
        };
        let family = graph.find("#family").unwrap();
        let counted: HashMap<Id, usize> = graph.tags(&june).into_iter().collect();
        assert_eq!(counted.get(&family), Some(&1));
    }

    #[test]
    fn things_that_share_rare_tags_are_nearer() {
        let mut graph = Graph::default();
        let me = thing(&mut graph, NodeKind::Photo, "me.jpg", None);
        let rare = thing(&mut graph, NodeKind::Note, "rare.md", None);
        let common = thing(&mut graph, NodeKind::Note, "common.md", None);
        graph.tag_all(me, &["lighthouse".into(), "2026".into()]);
        graph.tag_all(rare, &["lighthouse".into()]);
        graph.tag_all(common, &["2026".into()]);
        for n in 0..20 {
            let more = thing(&mut graph, NodeKind::Photo, &format!("{n}.jpg"), None);
            graph.tag_all(more, &["2026".into()]);
        }
        let around = graph.around(me, &Filter::default(), 50, 3);
        assert_eq!(around.outer.first().map(|(id, _)| *id), Some(rare));
        assert_eq!(around.inner.len(), 2, "its two tags");
    }

    #[test]
    fn what_happened_during_an_event_or_on_a_daily_note_is_tied_to_it() {
        let mut graph = Graph::default();
        let trip = graph.add(Node {
            kind: NodeKind::Event,
            key: "cal#trip".into(),
            title: "Hel trip".into(),
            path: None,
            at: day_of("2026-06-12"),
            end: day_of("2026-06-19"),
            detail: String::new(),
            source: None,
        });
        let photo = thing(&mut graph, NodeKind::Photo, "a.jpg", Some("2026-06-14"));
        let late = thing(&mut graph, NodeKind::Photo, "b.jpg", Some("2026-06-20"));
        let daily = graph.add(Node {
            kind: NodeKind::Note,
            key: "/v/2026-06-14.md".into(),
            title: "2026-06-14".into(),
            path: Some(PathBuf::from("/v/2026-06-14.md")),
            at: day_of("2026-06-14"),
            end: None,
            detail: String::new(),
            source: None,
        });
        graph.tie_by_date();
        let of = |id: Id| -> Vec<Id> { graph.neighbors(id).iter().map(|(to, _)| *to).collect() };
        assert!(of(trip).contains(&photo));
        assert!(
            of(trip).contains(&daily),
            "the note was written during the trip"
        );
        assert!(!of(trip).contains(&late));
        assert!(of(daily).contains(&photo));
        assert_eq!(
            graph.span(),
            Some((day_of("2026-06-12").unwrap(), day_of("2026-06-20").unwrap()))
        );
    }

    #[test]
    fn a_source_that_is_not_there_is_a_problem_and_not_a_stop() {
        let dir = std::env::temp_dir().join(format!("ffss-rel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vault/Daily")).unwrap();
        std::fs::write(
            dir.join("vault/Daily/2026-06-14.md"),
            "Went to [[Hel]] #trip\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("vault/Hel.md"),
            "---\ntags: [place, sea]\n---\n# Hel\n",
        )
        .unwrap();
        let sources = [
            Source {
                kind: SourceKind::Photos,
                path: dir.join("missing"),
                on: true,
            },
            Source {
                kind: SourceKind::Notes,
                path: dir.join("vault"),
                on: true,
            },
        ];
        let graph = build(&sources, &Progress::default());
        assert_eq!(graph.problems.len(), 1);
        let daily = graph
            .find(
                &dir.join("vault")
                    .join("Daily")
                    .join("2026-06-14.md")
                    .to_string_lossy(),
            )
            .unwrap();
        let hel = graph
            .find(&dir.join("vault").join("Hel.md").to_string_lossy())
            .unwrap();
        assert!(graph.neighbors(daily).contains(&(hel, EdgeKind::Links)));
        assert!(graph.find("#trip").is_some() && graph.find("#sea").is_some());
        assert_eq!(graph.node(hel).unwrap().title, "Hel");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
