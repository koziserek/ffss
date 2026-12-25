//! The Relations pane: how the user's photos, notes, PDF highlights and
//! events are tied together, by the tags they share, the links between
//! them and the days they happened on (`ffss_core::relations`).
//!
//! - **It starts empty and asks for its sources**: folders of photos, a
//!   vault of notes, a folder of PDF files, a calendar. It offers those
//!   it found on this computer, and the folder of the Files pane it goes
//!   by. The sources are the pane's own, kept with it between runs.
//! - **They are read beside the window** ([`Reading`]), once for each
//!   set of sources, whichever pane asks; the pane says how far that is,
//!   and can read them again.
//! - **The constellation**: one thing or tag in the middle, what is tied
//!   to it on a ring round it, and a step further on an outer ring (for
//!   a tag, the tags given with it; for a thing, those that share most
//!   of its tags). A click on a dot travels to it, with the way back in
//!   a trail; the dots move to their new places as it does.
//! - **The timeline**: a lane for each kind that is switched on, with a
//!   bead wherever something happened, larger where many did. Dragging
//!   across it keeps the whole pane to those days (a slice); the wheel
//!   zooms and a drag with the right button moves it.
//! - **What it goes by**: the cursor of a Files pane, as the Preview pane
//!   does: when the cursor is on a file the graph knows, that file goes
//!   to the middle, unless the user switched that off.
//!
//! - **Names that are one**: a tag can be said to be the same as
//!   another ("Same as…" on its dot, its chip and in its details), as
//!   `#people/anna` of the notes and the person "Anna Kowalska" of the
//!   photos. The details list the names a tag is made of, each with its
//!   source, and take one out again. This is kept once for the app
//!   ([`Reading::matching`]), not with a pane: a person is the same one
//!   in every tab. A change puts the graph together again from what
//!   was read, without reading a file.
//!
//! - **Two lists side by side** (Matches in the bar): the people of a
//!   library against the tags under `people/` of a vault, say. Each
//!   name of the left list stands with the name of the right one that
//!   is the same tag, or that is offered as likely the same by how it
//!   is written or by its things being on the same days; the user takes the offers, refuses them, or chooses a
//!   name by hand. Which lists are held against each other is kept
//!   with the matching.
//!
//! - **A search** (the box in the bar): what is typed goes to the
//!   middle in place of a thing, with what has those words on the ring
//!   round it and what is only tied to those on the outer ring. The
//!   column beside it lists all that was found, the best first, each
//!   with the line that has the words or with the tie it was found by.
//!   The things are looked through beside the window ([`Job`]), and
//!   what was found before stays until the new answer is there. Back
//!   and the trail treat what was typed as any other middle.
//!
//! What it draws, how big and in which colours, is set in its menu (⚙)
//! and kept with the pane.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use std::time::Instant;

use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use ffss_core::relations::{
    self as rel, DAY, EdgeKind, Filter, Graph, Id, Node, NodeKind, Progress, Source, SourceKind,
    Store,
};
use ffss_ui::shell::Head;
use ffss_ui::theme;
use serde::{Deserialize, Serialize};

use crate::commands::Cmd;
use crate::panes::{Link, link_button};
use crate::search::Same;
use crate::state::{Action, AppState, Wake};

/// Which of its two pictures a Relations pane draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    #[default]
    Both,
    Constellation,
    Timeline,
}

impl View {
    pub const ALL: [View; 3] = [View::Both, View::Constellation, View::Timeline];

    pub fn label(self) -> &'static str {
        match self {
            View::Both => "Both",
            View::Constellation => "Constellation",
            View::Timeline => "Timeline",
        }
    }
}

/// The colours a kind can be drawn in: the slots of the theme's
/// terminal colours, and the accent.
const ACCENT: u8 = 255;

/// The colours of the kinds, by `NodeKind::index`, until the user
/// chooses others: bright blue, magenta, yellow, red and cyan of the
/// theme, its accent for the tags, and bright green for the books.
const HUES: [u8; 7] = [12, 13, 11, 9, 14, ACCENT, 10];

/// The colours as kept, where a pane kept before a kind was added has
/// fewer: the kinds it had not are given theirs.
fn kept_hues<'de, D: serde::Deserializer<'de>>(from: D) -> Result<[u8; 7], D::Error> {
    let kept: Vec<u8> = Vec::deserialize(from)?;
    let mut hues = HUES;
    for (hue, was) in hues.iter_mut().zip(kept) {
        *hue = was;
    }
    Ok(hues)
}

/// The colours that can be chosen for a kind.
const CHOICES: [u8; 13] = [12, 4, 13, 5, 11, 3, 9, 1, 14, 6, 10, 2, ACCENT];

/// What a Relations pane reads, shows and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RelationsPane {
    /// Which Files pane it goes by.
    #[serde(flatten)]
    pub link: Link,
    pub sources: Vec<Source>,
    pub view: View,
    /// The kinds that are not shown.
    pub hidden: Vec<NodeKind>,
    /// The colour of each kind, by `NodeKind::index`: a slot of the
    /// theme's terminal colours, or 255 for its accent.
    #[serde(deserialize_with = "kept_hues")]
    pub hues: [u8; 7],
    /// Whether the file under the cursor of the Files pane goes to the
    /// middle.
    pub follow: bool,
    /// Whether the dots have their names beside them.
    pub labels: bool,
    /// Whether the dots move to their places when the middle changes.
    pub motion: bool,
    /// How many things the inner ring holds at most, and the outer.
    pub inner: usize,
    pub outer: usize,
    /// How tall the timeline is, in points, where both are drawn.
    pub timeline: f32,
    /// Whether a search also finds what is only tied to a thing that
    /// has the words.
    pub related: bool,
    #[serde(skip)]
    look: Look,
}

impl Default for RelationsPane {
    fn default() -> RelationsPane {
        RelationsPane {
            link: Link::default(),
            sources: Vec::new(),
            view: View::Both,
            hidden: Vec::new(),
            hues: HUES,
            follow: true,
            labels: true,
            motion: true,
            inner: 24,
            outer: 8,
            timeline: 190.0,
            related: true,
            look: Look::default(),
        }
    }
}

/// Where the user is in the pane: not kept between runs.
#[derive(Debug, Clone, Default, PartialEq)]
struct Look {
    /// The key of the node in the middle, or `?` and what is typed in
    /// the search box: a search is a middle like any other, with its
    /// place on the trail.
    center: Option<String>,
    /// The search that runs beside the window, and what the last one
    /// found.
    job: Option<Same<Job>>,
    found: Option<Same<Sought>>,
    /// The keys of the nodes gone through to get here, the last last.
    trail: Vec<String>,
    /// The days the pane is kept to.
    slice: Option<(i64, i64)>,
    /// The span the timeline shows, where the user zoomed or moved it.
    span: Option<(i64, i64)>,
    /// Where a drag across the timeline started, in seconds.
    brush: Option<i64>,
    /// Whether the sources are being chosen.
    choosing: bool,
    /// The path typed for a new source, and its kind.
    typed: String,
    kind: Option<SourceKind>,
    /// The file the cursor of the Files pane was on when last looked at.
    followed: Option<PathBuf>,
    /// Where the dots lay, by key, as a share of the room from its
    /// middle: where they move from when the middle changes.
    laid: HashMap<String, (f32, f32)>,
    from: HashMap<String, (f32, f32)>,
    /// When the middle last changed.
    moved: Option<Instant>,
    /// How many more than `inner` the ring shows for this middle.
    more: usize,
    /// Whether the window of Matches is open, which pair of lists it
    /// shows, which of its rows, and what is typed to find a name.
    matches: bool,
    pair_at: usize,
    rows_shown: Rows,
    sought: String,
    /// The offers the user ticked or unticked, by the name on the left:
    /// the others are ticked where the two names are written the same.
    ticks: HashMap<rel::Name, bool>,
    /// The key of the dot whose menu is open, or would be.
    menu: Option<String>,
    /// What is typed to find a name in "Same as…".
    finding: String,
    /// A name whose tag goes to the middle once a graph other than
    /// this one (by where it is kept) is there: the tag in the middle
    /// has another key after its names were matched or taken apart.
    wanted: Option<(rel::Name, usize)>,
}

/// What a search is asked: the same while what was typed, what is
/// shown and the graph are.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    text: String,
    filter: Filter,
    related: bool,
    /// The graph, by where it is kept.
    graph: usize,
}

/// A search that runs beside the window. Letting go of it stops it.
struct Job {
    wanted: Wanted,
    run: Arc<Run>,
}

/// What a [`Job`] shares with its thread.
#[derive(Default)]
struct Run {
    stop: AtomicBool,
    found: Mutex<Option<Result<rel::Found, String>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.run.stop.store(true, Ordering::Relaxed);
    }
}

impl Job {
    /// Starts looking through `graph` for what is `wanted`. `wake` is
    /// called when the answer is there.
    fn start(wanted: Wanted, graph: Arc<Graph>, wake: Wake) -> Job {
        let run = Arc::new(Run::default());
        let (theirs, what) = (run.clone(), wanted.clone());
        ffss_ui::diagnostics::count_background();
        std::thread::spawn(move || {
            let found = match rel::Ask::parse(&what.text) {
                Ok(ask) => graph
                    .search(&ask, &what.filter, what.related, &theirs.stop)
                    .map(Ok),
                Err(why) => Some(Err(why)),
            };
            // One that was stopped has no answer anybody waits for.
            if let Some(found) = found {
                *theirs.found.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
                wake.call();
            }
        });
        Job { wanted, run }
    }

    /// What it found, once, when it is done.
    fn take(&self) -> Option<Result<rel::Found, String>> {
        (self.run.found.lock())
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

/// What a search found, with what it was asked.
struct Sought {
    wanted: Wanted,
    ask: rel::Ask,
    /// What was found, or what is wrong with what was typed.
    found: Result<rel::Found, String>,
}

/// The id that stands for what is typed in the search box where a
/// node is in the middle otherwise: no node has it.
const ASKED: Id = Id::MAX;

/// What the user said of the names of tags in one frame.
enum Change {
    /// The tags of these two lists of names are one.
    Join(Vec<rel::Name>, Vec<rel::Name>),
    /// This name is no longer of the tag that has these.
    TakeOut(rel::Name, Vec<rel::Name>),
    /// The tag of these names is called so, or as the options say.
    Call(Vec<rel::Name>, Option<String>),
}

/// Which rows the window of Matches shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Rows {
    #[default]
    All,
    Offered,
    Matched,
    Alone,
}

/// What the user asked for in one frame: of the app, and of the names
/// of tags.
#[derive(Default)]
struct Asked {
    actions: Vec<Action>,
    changes: Vec<Change>,
}

/// The names the tag `id` is made of, as the matching knows them.
fn names_of(graph: &Graph, sources: &[Source], id: Id) -> Vec<rel::Name> {
    (graph.names(id).iter())
        .filter_map(|called| {
            Some(rel::Name {
                origin: rel::Origin::of(sources.get(called.source?)?),
                facet: called.facet,
                name: called.name.clone(),
            })
        })
        .collect()
}

/// The kinds of source the names of the tag `id` are of, as a line.
fn sources_of(graph: &Graph, sources: &[Source], id: Id) -> String {
    let mut kinds: Vec<&str> = Vec::new();
    for called in graph.names(id) {
        if let Some(source) = called.source.and_then(|at| sources.get(at))
            && !kinds.contains(&source.kind.label())
        {
            kinds.push(source.kind.label());
        }
    }
    kinds.join(", ")
}

/// The button of "Same as…", in the details or in a menu. What it opens
/// stays open while a name is typed in it, and closes on a click
/// beside it or on a name.
fn same_as_button(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    id: Id,
    changes: &mut Vec<Change>,
) -> egui::Response {
    use egui::containers::menu::{MenuButton, MenuConfig, SubMenuButton, is_in_menu};
    let stays = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    match is_in_menu(ui) {
        true => {
            (SubMenuButton::new(SAME_AS).config(stays))
                .ui(ui, |ui| same_as(ui, pane, graph, id, changes))
                .0
        }
        false => {
            (MenuButton::new(SAME_AS).config(stays))
                .ui(ui, |ui| same_as(ui, pane, graph, id, changes))
                .0
        }
    }
}

/// What "Same as…" opens for the tag `id`: the tags whose names are
/// like its own, or those with what is typed in their names.
fn same_as(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    id: Id,
    changes: &mut Vec<Change>,
) {
    ui.set_min_width(300.0);
    ui.set_max_width(340.0);
    let field = ui.add(
        egui::TextEdit::singleline(&mut pane.look.finding)
            .hint_text("Find a name")
            .desired_width(300.0),
    );
    // Typing goes to the field at once, where nothing else takes it.
    if ui.memory(|memory| memory.focused().is_none()) {
        field.request_focus();
    }
    let found = graph.likely(id, &pane.look.finding, 12);
    if found.is_empty() {
        ui.weak(match pane.look.finding.trim().is_empty() {
            true => "No name is like this one. Type a part of the one you mean",
            false => "No tag has this in its name",
        });
    }
    for other in found {
        let Some(node) = graph.node(other) else {
            continue;
        };
        let things = graph.neighbors(other).len();
        let from = sources_of(graph, &pane.sources, other);
        let r = ui
            .horizontal(|ui| {
                let r = ui
                    .button(format!("#{}", node.title))
                    .on_hover_text("Make it one tag with this one");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("{from} · {things}")).small().weak());
                });
                r
            })
            .inner;
        if r.clicked() {
            changes.push(Change::Join(
                names_of(graph, &pane.sources, id),
                names_of(graph, &pane.sources, other),
            ));
            pane.look.finding.clear();
            ui.close();
        }
    }
}

impl RelationsPane {
    fn filter(&self) -> Filter {
        let mut kinds = [true; 7];
        for kind in &self.hidden {
            kinds[kind.index()] = false;
        }
        Filter {
            kinds,
            from: self.look.slice.map(|(from, _)| from),
            to: self.look.slice.map(|(_, to)| to),
        }
    }

    fn color(&self, ui: &Ui, kind: NodeKind) -> Color32 {
        hue(ui, self.hues[kind.index()])
    }

    /// What is typed in the search box, while a search is in the
    /// middle.
    fn query(&self) -> Option<&str> {
        self.look.center.as_deref()?.strip_prefix('?')
    }

    /// Puts a search for `text` in the middle, or changes the one that
    /// is there. With nothing typed, what was there before comes back.
    pub fn ask(&mut self, text: &str) {
        match (text.trim().is_empty(), self.query().is_some()) {
            (true, true) if self.look.trail.is_empty() => {
                self.look.center = None;
                self.look.more = 0;
            }
            (true, true) => self.back(),
            (true, false) => {}
            (false, true) => {
                self.look.center = Some(format!("?{text}"));
                self.look.more = 0;
            }
            (false, false) => self.travel(format!("?{text}")),
        }
    }

    /// What the search for `text` found among what `filter` shows of
    /// `graph`, asked for beside the window where it is not there yet.
    /// Until it is, what the search before found.
    fn sought(
        &mut self,
        text: &str,
        filter: &Filter,
        graph: &Arc<Graph>,
        wake: &Wake,
    ) -> Option<Same<Sought>> {
        let wanted = Wanted {
            text: text.trim().to_owned(),
            filter: *filter,
            related: self.related,
            graph: Arc::as_ptr(graph) as usize,
        };
        if let Some(job) = &self.look.job
            && let Some(found) = job.take()
        {
            let sought = Sought {
                wanted: job.wanted.clone(),
                ask: rel::Ask::parse(&job.wanted.text).unwrap_or_default(),
                found,
            };
            self.look.found = Some(Same(Arc::new(sought)));
            self.look.job = None;
        }
        let there = (self.look.found.as_ref()).is_some_and(|found| found.wanted == wanted);
        let coming = (self.look.job.as_ref()).is_some_and(|job| job.wanted == wanted);
        if !there && !coming {
            let job = Job::start(wanted, graph.clone(), wake.clone());
            self.look.job = Some(Same(Arc::new(job)));
        }
        self.look.found.clone()
    }

    /// Puts the node of `key` in the middle, and the one that was there
    /// on the trail.
    fn travel(&mut self, key: String) {
        if self.look.center.as_deref() == Some(key.as_str()) {
            return;
        }
        if let Some(was) = self.look.center.take() {
            self.look.trail.retain(|k| *k != key);
            self.look.trail.push(was);
            if self.look.trail.len() > 12 {
                self.look.trail.remove(0);
            }
        }
        self.look.center = Some(key);
        self.look.from = std::mem::take(&mut self.look.laid);
        self.look.moved = Some(Instant::now());
        self.look.more = 0;
    }

    fn back(&mut self) {
        if let Some(key) = self.look.trail.pop() {
            self.look.from = std::mem::take(&mut self.look.laid);
            self.look.moved = Some(Instant::now());
            self.look.center = Some(key);
            self.look.more = 0;
        }
    }
}

fn hue(ui: &Ui, slot: u8) -> Color32 {
    let colors = theme::colors(ui.ctx());
    match colors.terminal.get(usize::from(slot)) {
        Some(color) => *color,
        None => colors.accent,
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgb(part(a.r(), b.r()), part(a.g(), b.g()), part(a.b(), b.b()))
}

/// The sources read beside the window, for every pane that asks.
#[derive(Default)]
pub struct Reading {
    read: HashMap<Vec<Source>, Read>,
    /// Which names are one tag: the same for every pane.
    matching: Arc<Mutex<rel::Matching>>,
    /// The sources found on this computer, looked for once.
    found: Arc<Mutex<Option<Vec<Source>>>>,
    looked: bool,
    /// A file a command asked to see the relations of.
    pub asked: Option<PathBuf>,
    /// A command asked for the search box of a Relations pane: the
    /// next one drawn gives it the keys.
    pub find: bool,
}

struct Read {
    progress: Arc<Progress>,
    /// The graph read last: the one before stays shown while the
    /// sources are read again.
    done: Arc<Mutex<Option<Arc<Graph>>>>,
    /// Whether they are being read again now.
    updating: Arc<AtomicBool>,
    /// How many files were read and kept the last time.
    counts: Arc<Mutex<Option<rel::Counts>>>,
    /// Hears the changes to the sources while the reading is kept.
    _watch: rel::Watch,
    /// Tells the thread that the matching of names changed.
    tell: mpsc::Sender<Heard>,
}

/// What the thread of a reading is woken by.
enum Heard {
    /// A source changed: its files are read again.
    Source,
    /// The matching of names changed: the graph is put together again
    /// from what was read.
    Matching,
}

impl Drop for Read {
    fn drop(&mut self) {
        self.progress.stop();
    }
}

/// How long changes are taken in together before the sources are read
/// again: a program that writes many files makes one reading.
const SETTLE: Duration = Duration::from_millis(1500);

/// How often the calendars on the web are fetched again.
const FETCH_AGAIN: Duration = Duration::from_secs(30 * 60);

impl Reading {
    /// The graph of `sources` as far as it was read, and how far a
    /// reading is while one goes on and no graph is shown yet.
    fn of(
        &mut self,
        sources: &[Source],
        wake: &Wake,
    ) -> (Option<Arc<Graph>>, Option<Arc<Progress>>) {
        let read = self.read.entry(sources.to_vec()).or_insert_with(|| {
            let progress = Arc::new(Progress::default());
            let done = Arc::new(Mutex::new(None));
            let updating = Arc::new(AtomicBool::new(true));
            let counts = Arc::new(Mutex::new(None));
            let (heard, changes) = mpsc::channel::<Heard>();
            let tell = heard.clone();
            // Each change that could matter is heard here, and read in
            // on the thread below once the changes settle.
            let watch = rel::Watch::new(sources, move || {
                let _ = heard.send(Heard::Source);
            });
            let matching = self.matching.clone();
            let web = (sources.iter()).any(|s| s.on && s.kind == SourceKind::CalendarWeb);
            let (sources, p, d, u, c, wake) = (
                sources.to_vec(),
                progress.clone(),
                done.clone(),
                updating.clone(),
                counts.clone(),
                wake.clone(),
            );
            ffss_ui::diagnostics::count_background();
            std::thread::spawn(move || {
                loop {
                    u.store(true, Ordering::Relaxed);
                    p.files.store(0, Ordering::Relaxed);
                    let (pieces, read) = rel::gather(&sources, &p);
                    if p.stopped() {
                        return;
                    }
                    if let Ok(mut counts) = c.lock() {
                        *counts = Some(read);
                    }
                    // The graph of what was read, made again for each
                    // change of the matching until a source changes.
                    loop {
                        let now =
                            (matching.lock().ok()).map_or_else(Default::default, |m| m.clone());
                        let graph = rel::assemble(&pieces, &sources, &now);
                        if let Ok(mut done) = d.lock() {
                            *done = Some(Arc::new(graph));
                        }
                        u.store(false, Ordering::Relaxed);
                        wake.call();
                        // A calendar on the web tells of no change: it
                        // is fetched again by the clock.
                        let heard = match web {
                            true => match changes.recv_timeout(FETCH_AGAIN) {
                                Ok(heard) => Ok(heard),
                                Err(mpsc::RecvTimeoutError::Timeout) => Ok(Heard::Source),
                                Err(mpsc::RecvTimeoutError::Disconnected) => Err(()),
                            },
                            false => changes.recv().map_err(|_| ()),
                        };
                        match heard {
                            Ok(Heard::Matching) => continue,
                            Ok(Heard::Source) => break,
                            Err(()) => return,
                        }
                    }
                    // Wait for the changes to settle.
                    loop {
                        match changes.recv_timeout(SETTLE) {
                            Ok(_) => continue,
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    if p.stopped() {
                        return;
                    }
                }
            });
            Read {
                progress,
                done,
                updating,
                counts,
                _watch: watch,
                tell,
            }
        });
        let graph = read.done.lock().ok().and_then(|done| done.clone());
        let reading = graph.is_none().then(|| read.progress.clone());
        (graph, reading)
    }

    /// Whether `sources` are being read again while their graph shows,
    /// and how many files were read and kept the last time.
    fn updating(&self, sources: &[Source]) -> (bool, Option<rel::Counts>) {
        match self.read.get(sources) {
            Some(read) => (
                read.updating.load(Ordering::Relaxed),
                read.counts.lock().ok().and_then(|c| *c),
            ),
            None => (false, None),
        }
    }

    /// Which names are one tag.
    pub fn matching(&self) -> rel::Matching {
        (self.matching.lock().ok()).map_or_else(Default::default, |m| m.clone())
    }

    /// Sets which names are one tag: every graph that is shown is put
    /// together again, without a file being read.
    pub fn set_matching(&mut self, matching: rel::Matching) {
        if let Ok(mut kept) = self.matching.lock() {
            *kept = matching;
        }
        for read in self.read.values() {
            let _ = read.tell.send(Heard::Matching);
        }
    }

    /// Reads `sources` again the next time they are asked for.
    fn again(&mut self, sources: &[Source]) {
        self.read.remove(sources);
    }

    /// The sources found on this computer: None while they are looked
    /// for.
    fn found(&mut self, wake: &Wake) -> Option<Vec<Source>> {
        if !self.looked {
            self.looked = true;
            let (found, wake) = (self.found.clone(), wake.clone());
            std::thread::spawn(move || {
                let sources = rel::suggest();
                if let Ok(mut found) = found.lock() {
                    *found = Some(sources);
                }
                wake.call();
            });
        }
        self.found.lock().ok().and_then(|found| found.clone())
    }
}

/// What the pane says while its sources are being read.
pub const READING: &str = "Reading the sources";

/// What it says while it reads the sources again with a graph shown.
pub const UPDATING: &str = "Updating: a source changed";

/// How many files were read and how many were taken from what was kept.
pub fn read_and_kept(counts: rel::Counts) -> String {
    let thousands = |n: usize| ffss_core::size::thousands(n as u64);
    match (counts.read, counts.kept) {
        (read, 0) => format!("{} files read", thousands(read)),
        (0, kept) => format!("{} files, none changed since last time", thousands(kept)),
        (read, kept) => format!(
            "{} files read, {} unchanged since last time",
            thousands(read),
            thousands(kept)
        ),
    }
}

/// What a source is told that keeps its names to itself.
pub const OWN_NAMES: &str = "Names of its own";

/// What the menu calls the joining of equal names.
pub const JOIN_EQUAL: &str = "Equal names of different sources are one tag";

/// What it says before it has any.
pub const NO_SOURCES: &str = "Relations needs sources first";

/// The button of the Sources page that takes away what is kept on the
/// disk of what was read.
pub const DELETE_KEPT: &str = "Delete what is kept of the sources";

/// The name of the search box, and what it says while it is empty.
pub const SEARCH: &str = "Search the relations";

/// The tick that also finds what is only tied to what has the words.
pub const RELATED_TOO: &str = "Related too";

pub fn ui(mut head: Head<'_>, pane: &mut RelationsPane, state: &mut AppState) {
    let bar = head.bar();
    link_button(bar, &mut pane.link, state);
    for view in View::ALL {
        bar.selectable_value(&mut pane.view, view, view.label());
    }
    let choosing = pane.look.choosing || pane.sources.is_empty();
    if bar
        .selectable_label(choosing, "Sources")
        .on_hover_text("Choose what is read: folders of photos, notes, PDF files, calendars")
        .clicked()
    {
        pane.look.choosing = !choosing;
    }
    if bar
        .selectable_label(pane.look.matches, MATCHES)
        .on_hover_text(
            "Hold two lists of names against each other, as the people of the photos and \
             the tags of the notes, and say which names are the same",
        )
        .clicked()
    {
        pane.look.matches = !pane.look.matches;
    }
    bar.menu_button("⚙", |ui| settings(ui, pane, state))
        .response
        .on_hover_text("What the pane shows, how big, and in which colours");
    // Always there, so that the search box beside it stays where it is
    // while the first letter typed puts something on the trail.
    if bar
        .add_enabled(!pane.look.trail.is_empty(), egui::Button::new("⏴ Back"))
        .on_hover_text("Go back to what was in the middle before")
        .clicked()
    {
        pane.back();
    }
    let mut typed = pane.query().unwrap_or_default().to_owned();
    let keys = state.keymap.text(Cmd::SearchRelations);
    let hint = match keys.is_empty() {
        true => "Search".to_owned(),
        false => format!("Search ({keys})"),
    };
    let edit = egui::TextEdit::singleline(&mut typed)
        .hint_text(hint)
        .desired_width(bar.available_width().clamp(110.0, 230.0));
    let search = bar.add(edit).on_hover_text(
        "Finds what has these words: in its name, its tags, and what is written in a note, \
         a description, a caption or a highlight. All of the words, whatever their case. \
         \"two words\" as one, -word to leave out, a|b for either, tag:sea or #sea for a tag, \
         kind:note for one kind. Esc empties it",
    );
    search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, SEARCH));
    if std::mem::take(&mut state.relations.find) && !choosing {
        search.request_focus();
    }
    if search.changed() {
        pane.ask(&typed);
    }
    if search.lost_focus() && bar.input(|i| i.key_pressed(egui::Key::Escape)) {
        pane.ask("");
    }
    let ui = &mut head.body();
    if choosing {
        sources(ui, pane, state);
        return;
    }
    let (graph, reading) = state.relations.of(&pane.sources, &state.wake);
    let Some(graph) = graph else {
        reading_ui(ui, reading.as_deref(), state);
        return;
    };
    // The tag whose names were just matched or taken apart has a new
    // key in the graph made since: it stays in the middle.
    if let Some((name, was)) = &pane.look.wanted
        && Arc::as_ptr(&graph) as usize != *was
    {
        let source = (pane.sources.iter()).position(|s| rel::Origin::of(s) == name.origin);
        let tag = source.and_then(|at| graph.tag_called(at, name.facet, &name.name));
        if let Some(node) = tag.and_then(|id| graph.node(id)) {
            pane.look.center = Some(node.key.clone());
        }
        pane.look.wanted = None;
    }
    let (updating, counts) = state.relations.updating(&pane.sources);
    if updating {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(12.0));
            ui.weak(UPDATING).on_hover_text(
                "A source changed. What is shown stays until the new reading is done",
            );
        });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    } else if let Some(counts) = counts {
        ui.label(egui::RichText::new(read_and_kept(counts)).small().weak());
    }
    // A command asked for the relations of a file, or the cursor of the
    // Files pane went to one.
    if let Some(path) = state.relations.asked.take() {
        let key = path.to_string_lossy().into_owned();
        match graph.find(&key) {
            Some(_) => pane.travel(key),
            None => state.info(format!(
                "{} is not in the sources of the Relations pane. Add its folder in Sources",
                path.display()
            )),
        }
    }
    if pane.follow {
        let shows = state.shown_to(pane.link);
        let picked = shows.picked.map(|(path, _)| path);
        if picked != pane.look.followed {
            pane.look.followed = picked.clone();
            if let Some(path) = picked {
                let key = path.to_string_lossy().into_owned();
                if graph.find(&key).is_some() {
                    pane.travel(key);
                }
            }
        }
    }
    let filter = pane.filter();
    // A search in the middle: what it found, as far as it is there.
    let query = pane.query().map(str::to_owned);
    let sought =
        (query.as_deref()).and_then(|text| pane.sought(text, &filter, &graph, &state.wake));
    let found = (sought.as_ref())
        .filter(|_| query.is_some())
        .and_then(|sought| sought.found.as_ref().ok());
    let center = match query {
        Some(_) => Some(ASKED),
        None => (pane.look.center.as_deref())
            .and_then(|key| graph.find(key))
            .or_else(|| graph.start(&filter)),
    };
    let Some(center) = center else {
        ui.add_space(12.0);
        ui.weak("Nothing was found in the sources. Choose others in Sources.");
        problems(ui, &graph);
        return;
    };
    if pane.look.center.is_none() {
        pane.look.center = graph.node(center).map(|node| node.key.clone());
    }
    let mut asked = Asked::default();
    if pane.look.matches {
        matches_window(ui, pane, &graph, state);
    }
    chips(ui, pane, &graph, &filter, &mut asked.changes);
    let room = ui.available_rect_before_wrap();
    let (top, bottom) = match pane.view {
        View::Both => {
            let tall = pane.timeline.clamp(90.0, (room.height() - 160.0).max(90.0));
            let split = room.max.y - tall;
            (
                Some(Rect::from_min_max(room.min, pos2(room.max.x, split - 4.0))),
                Some(Rect::from_min_max(pos2(room.min.x, split), room.max)),
            )
        }
        View::Constellation => (Some(room), None),
        View::Timeline => (None, Some(room)),
    };
    let mut center = center;
    let mut around = match (&query, found) {
        (Some(_), Some(found)) => found.around(pane.inner + pane.look.more, pane.outer),
        (Some(_), None) => rel::Around::default(),
        (None, _) => graph.around(center, &filter, pane.inner + pane.look.more, pane.outer),
    };
    // Days were chosen in which nothing is tied to the middle: the tag
    // given most in those days takes its place, so that the picture is
    // never empty. Back goes to the one before.
    if around.all == 0
        && query.is_none()
        && pane.look.slice.is_some()
        && let Some((busiest, _)) = graph.tags(&filter).into_iter().next()
        && busiest != center
        && let Some(node) = graph.node(busiest)
    {
        pane.travel(node.key.clone());
        center = busiest;
        around = graph.around(center, &filter, pane.inner + pane.look.more, pane.outer);
    }
    if let Some(top) = top {
        let wide = top.width() > 640.0;
        // What a search found is listed with a line each, which takes
        // more room than the names of what is tied to a thing.
        let side = match query {
            Some(_) => (top.width() * 0.42).min(360.0),
            None => 250.0,
        };
        let sky = match wide {
            true => Rect::from_min_max(top.min, pos2(top.max.x - side, top.max.y)),
            false => top,
        };
        constellation(ui, sky, pane, &graph, center, &around, &mut asked);
        if wide {
            let card = Rect::from_min_max(pos2(top.max.x - side + 8.0, top.min.y), top.max);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card));
            if let Some(text) = &query {
                let waits = pane.look.job.is_some();
                found_list(
                    &mut child,
                    pane,
                    &graph,
                    text,
                    sought.as_deref(),
                    waits,
                    &mut asked.actions,
                );
            } else {
                details(
                    &mut child,
                    pane,
                    &graph,
                    center,
                    &around,
                    &mut asked.actions,
                    &mut asked.changes,
                );
            }
        }
    }
    if let Some(bottom) = bottom {
        // The timeline lights all that a search found, not only what
        // the rings have room for.
        let all = found.map(|found| found.around(usize::MAX, usize::MAX));
        let lit = all.as_ref().unwrap_or(&around);
        timeline(ui, bottom, pane, &graph, center, lit, &filter);
    }
    ui.allocate_rect(room, Sense::hover());
    let Asked { actions, changes } = asked;
    for action in actions {
        state.request(action);
    }
    if !changes.is_empty() {
        let mut matching = state.relations.matching();
        let was = Arc::as_ptr(&graph) as usize;
        for change in changes {
            let stays = match change {
                Change::Join(a, b) => {
                    matching.join(&a, &b);
                    state.info(match (a.first(), b.first()) {
                        (Some(a), Some(b)) => format!(
                            "#{} and #{} are one tag now. Its details take a name out again",
                            a.name, b.name
                        ),
                        _ => "These names are of no source that can be matched".to_owned(),
                    });
                    a.into_iter().next()
                }
                Change::TakeOut(name, with) => {
                    matching.take_out(&name, &with);
                    state.info(format!("#{} is a tag of its own now", name.name));
                    with.into_iter().find(|other| *other != name)
                }
                Change::Call(names, shown) => {
                    matching.call(&names, shown);
                    names.into_iter().next()
                }
            };
            pane.look.wanted = stays.map(|name| (name, was));
        }
        state.relations.set_matching(matching);
    }
}

fn reading_ui(ui: &mut Ui, progress: Option<&Progress>, state: &AppState) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Spinner::new().size(28.0));
        ui.add_space(8.0);
        ui.heading(READING);
        if let Some(progress) = progress {
            let files = progress.files.load(std::sync::atomic::Ordering::Relaxed);
            let now = progress
                .now
                .lock()
                .map(|now| now.clone())
                .unwrap_or_default();
            ui.weak(format!(
                "{} files looked at",
                ffss_core::size::thousands(files as u64)
            ));
            ui.weak(now);
        }
    });
    let _ = state;
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(250));
}

fn problems(ui: &mut Ui, graph: &Graph) {
    if graph.problems.is_empty() {
        return;
    }
    ui.add_space(8.0);
    egui::CollapsingHeader::new(format!("{} could not be read", graph.problems.len()))
        .id_salt("relations-problems")
        .show(ui, |ui| {
            for line in graph.problems.iter().take(50) {
                ui.weak(line);
            }
        });
}

/// The page where the sources are chosen.
fn sources(ui: &mut Ui, pane: &mut RelationsPane, state: &mut AppState) {
    let found = state.relations.found(&state.wake);
    let shows = state.shown_to(pane.link);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // A column in the middle of a wide pane, not lines across it.
            let pad = ((ui.available_width() - 720.0) / 2.0).max(0.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_max_width(720.0);
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| {
                        ui.set_max_width(640.0);
                        ui.heading(match pane.sources.is_empty() {
                            true => NO_SOURCES,
                            false => "Sources",
                        });
                        ui.add_space(4.0);
                        ui.label(
                    "Relations shows how your photos, notes, highlights in PDF files and e-books, \
                 and events are tied \
                 together: by the tags they share, the links between them and the days they \
                 happened on. Choose what it reads. Nothing is written to them; they are \
                 read beside the window. What they say, with the text of notes, captions and \
                 highlights for the search, is kept in memory and in a file of ffss's own, \
                 so that only what changed is read the next time.",
                );
                    });
                    ui.add_space(12.0);
                    let mut remove = None;
                    let mut changed = false;
                    let mut matching = state.relations.matching();
                    for (at, source) in pane.sources.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            changed |= ui
                                .checkbox(&mut source.on, "")
                                .on_hover_text("Read this source")
                                .changed();
                            ui.label(RichText::new(source.kind.label()).strong());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(source.path.display().to_string()).monospace(),
                                )
                                .truncate(),
                            );
                            let origin = rel::Origin::of(source);
                            let mut own = matching.is_separate(&origin);
                            if ui
                                .checkbox(&mut own, OWN_NAMES)
                                .on_hover_text(
                                    "Its names are not joined with the equal names of the other \
                                     sources. What you matched with Same as… still holds",
                                )
                                .changed()
                            {
                                matching.set_separate(&origin, own);
                                state.relations.set_matching(matching.clone());
                            }
                            if ui
                                .small_button("✖")
                                .on_hover_text("Take this source away")
                                .clicked()
                            {
                                remove = Some(at);
                            }
                        });
                    }
                    if let Some(at) = remove {
                        pane.sources.remove(at);
                        changed = true;
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("Add a source").strong());
                    let kind = pane.look.kind.get_or_insert(SourceKind::Photos);
                    ui.horizontal_wrapped(|ui| {
                        for choice in SourceKind::ALL {
                            ui.selectable_value(kind, choice, choice.label())
                                .on_hover_text(choice.what());
                        }
                    });
                    // An address typed is a calendar on the web.
                    if rel::is_address(Path::new(pane.look.typed.trim())) {
                        *kind = SourceKind::CalendarWeb;
                    }
                    let kind = *kind;
                    let web = kind == SourceKind::CalendarWeb;
                    let mut add: Option<Source> = None;
                    ui.horizontal(|ui| {
                        let edit = egui::TextEdit::singleline(&mut pane.look.typed)
                            .hint_text(match web {
                                true => "Address of a calendar: https://… or webcal://…",
                                false => "Path of a folder or a file",
                            })
                            .desired_width(ui.available_width() - 70.0);
                        let r = ui.add(edit);
                        let typed = PathBuf::from(pane.look.typed.trim());
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.button("Add").clicked() || enter)
                            && !pane.look.typed.trim().is_empty()
                        {
                            add = Some(Source {
                                kind,
                                path: typed,
                                on: true,
                            });
                        }
                    });
                    if web {
                        ui.weak(
                            "Google Calendar: Settings of the calendar > Secret address in \
                             iCal format. iCloud: share the calendar as public. Outlook: \
                             Settings > Calendar > Shared calendars > Publish.",
                        );
                    }
                    if let Some(dir) = shows.dir.as_ref().filter(|_| !web) {
                        let label = format!("Add the folder of the Files pane: {}", dir.display());
                        if ui
                            .button(label)
                            .on_hover_text("Go to a folder in the Files pane, then add it here")
                            .clicked()
                        {
                            add = Some(Source {
                                kind,
                                path: dir.clone(),
                                on: true,
                            });
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Found on this computer").strong());
                    match &found {
                        None => {
                            ui.weak("Looking for photos, vaults of notes, calendars and e-books…");
                        }
                        Some(found) => {
                            let new: Vec<&Source> = (found.iter())
                                .filter(|f| !pane.sources.iter().any(|s| s.path == f.path))
                                .collect();
                            if new.is_empty() {
                                ui.weak("Nothing more was found in the usual places.");
                            } else if new.len() > 1
                                && ui.button(format!("Add all {}", new.len())).clicked()
                            {
                                for source in &new {
                                    pane.sources.push((*source).clone());
                                }
                                pane.look.choosing = true;
                                changed = true;
                            }
                            for source in new {
                                ui.horizontal(|ui| {
                                    if ui.button("Add").clicked() {
                                        add = Some(source.clone());
                                    }
                                    ui.label(source.kind.label());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(source.path.display().to_string())
                                                .monospace()
                                                .weak(),
                                        )
                                        .truncate(),
                                    );
                                });
                            }
                        }
                    }
                    if let Some(source) = add {
                        let asked = source.path.clone();
                        let there = match source.kind {
                            SourceKind::CalendarWeb => Some(rel::is_address(&asked)),
                            _ => crate::state::soon(move || asked.exists()),
                        };
                        if there == Some(false) && source.kind == SourceKind::CalendarWeb {
                            state.error(format!(
                                "{} is no address of a calendar. Copy the one that starts with \
                                 https:// or webcal:// from the calendar's settings",
                                source.path.display()
                            ));
                        } else if there == Some(false) {
                            state.error(format!(
                                "{} is not there. Type the path of a folder or a file that is",
                                source.path.display()
                            ));
                        } else if !pane
                            .sources
                            .iter()
                            .any(|s| s.path == source.path && s.kind == source.kind)
                        {
                            pane.sources.push(source);
                            pane.look.typed.clear();
                            // The page stays until the user asks for the relations,
                            // so that more sources can be added.
                            pane.look.choosing = true;
                            changed = true;
                        }
                    }
                    let _ = changed;
                    ui.add_space(16.0);
                    if let Some(root) = rel::cache::root() {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(DELETE_KEPT)
                                .on_hover_text(format!(
                                    "Deletes the files in {} that hold what was read of every \
                                     source: names, tags, dates and the text of notes, captions \
                                     and highlights. The sources themselves are not touched. \
                                     They are written again the next time sources are read",
                                    root.display()
                                ))
                                .clicked()
                            {
                                let at = root.clone();
                                let cleared = crate::state::soon(move || rel::cache::clear(&at));
                                match cleared {
                                    Some(Ok(0)) => state.info("Nothing was kept of the sources"),
                                    Some(Ok(files)) => state.info(format!(
                                        "What was read of the sources is deleted: {files} files \
                                         in {}",
                                        root.display()
                                    )),
                                    Some(Err(e)) => state.error(format!(
                                        "What is kept in {} could not be deleted: {e}",
                                        root.display()
                                    )),
                                    None => state.error(format!(
                                        "The disk of {} does not answer. Try again in a moment",
                                        root.display()
                                    )),
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }
                    let any = pane.sources.iter().any(|s| s.on);
                    if ui
                        .add_enabled(
                            any,
                            egui::Button::new(RichText::new("Show the relations").strong())
                                .min_size(vec2(180.0, 32.0)),
                        )
                        .on_disabled_hover_text("Add a source first")
                        .clicked()
                    {
                        pane.look.choosing = false;
                        pane.look.center = None;
                        pane.look.trail.clear();
                    }
                });
            });
        });
}

/// The menu of the pane: what it shows, how big, in which colours.
fn settings(ui: &mut Ui, pane: &mut RelationsPane, state: &mut AppState) {
    ui.set_min_width(260.0);
    ui.checkbox(&mut pane.follow, "Follow the cursor of the Files pane")
        .on_hover_text("A file of the sources under the cursor goes to the middle");
    ui.checkbox(&mut pane.labels, "Names beside the dots");
    ui.checkbox(&mut pane.motion, "Move the dots when travelling");
    ui.add(egui::Slider::new(&mut pane.inner, 6..=80).text("things on the ring"));
    ui.add(egui::Slider::new(&mut pane.outer, 0..=16).text("a step further"));
    ui.add(egui::Slider::new(&mut pane.timeline, 90.0..=420.0).text("timeline height"));
    ui.separator();
    ui.label(RichText::new("Kinds and their colours").strong());
    for kind in NodeKind::ALL {
        ui.horizontal(|ui| {
            let mut shown = !pane.hidden.contains(&kind);
            if kind != NodeKind::Tag && ui.checkbox(&mut shown, kind.label()).changed() {
                match shown {
                    true => pane.hidden.retain(|k| *k != kind),
                    false => pane.hidden.push(kind),
                }
            }
            if kind == NodeKind::Tag {
                ui.label(kind.label());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for slot in CHOICES.iter().rev() {
                    let color = hue(ui, *slot);
                    let picked = pane.hues[kind.index()] == *slot;
                    let (r, painter) = ui.allocate_painter(vec2(14.0, 14.0), Sense::click());
                    painter.circle_filled(r.rect.center(), if picked { 6.5 } else { 4.5 }, color);
                    if picked {
                        painter.circle_stroke(
                            r.rect.center(),
                            6.5,
                            Stroke::new(1.5, ui.visuals().strong_text_color()),
                        );
                    }
                    if r.on_hover_text("Draw them in this colour").clicked() {
                        pane.hues[kind.index()] = *slot;
                    }
                }
            });
        });
    }
    if ui.small_button("Colours as they were").clicked() {
        pane.hues = HUES;
    }
    ui.separator();
    ui.label(RichText::new("Names of tags").strong());
    let before = state.relations.matching();
    let mut matching = before.clone();
    ui.checkbox(&mut matching.join_equal, JOIN_EQUAL)
        .on_hover_text(
            "Off: a name is one tag with another only where you matched the two with Same as…",
        );
    ui.label("A tag of several names is called by");
    for shown in rel::Shown::ALL {
        ui.radio_value(&mut matching.shown, shown, shown.label());
    }
    if matching != before {
        state.relations.set_matching(matching);
    }
    ui.separator();
    if ui.button("Read the sources again").clicked() {
        state.relations.again(&pane.sources);
        ui.close();
    }
}

/// What says that a tag is the same as another.
pub const SAME_AS: &str = "Same as…";

/// A rounded chip of the row over the pictures, tinted with `color`,
/// and outlined in it while `on`.
fn chip(ui: &mut Ui, text: RichText, color: Color32, on: bool) -> egui::Response {
    let (fill, stroke) = match on {
        true => (
            color.gamma_multiply(0.16),
            Stroke::new(1.0, color.gamma_multiply(0.7)),
        ),
        false => (
            Color32::TRANSPARENT,
            Stroke::new(1.0, color.gamma_multiply(0.25)),
        ),
    };
    ui.add(
        egui::Button::new(text)
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(10)),
    )
}

/// The row of kinds and tags over the pictures.
fn chips(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    filter: &Filter,
    changes: &mut Vec<Change>,
) {
    let mut counts = [0usize; 7];
    for id in 0..graph.len() as Id {
        if let Some(node) = graph.node(id)
            && filter.shows(node)
        {
            counts[node.kind.index()] += 1;
        }
    }
    ui.horizontal_wrapped(|ui| {
        for kind in NodeKind::ALL {
            if kind == NodeKind::Tag || (counts[kind.index()] == 0 && !pane.hidden.contains(&kind))
            {
                continue;
            }
            let shown = !pane.hidden.contains(&kind);
            let color = pane.color(ui, kind);
            let text = format!("⏺ {} {}", kind.label(), counts[kind.index()]);
            let rich = match shown {
                true => RichText::new(text).color(color),
                false => RichText::new(text).weak().strikethrough(),
            };
            if chip(ui, rich, color, shown)
                .on_hover_text("Show or hide this kind")
                .clicked()
            {
                match shown {
                    true => pane.hidden.push(kind),
                    false => pane.hidden.retain(|k| *k != kind),
                }
            }
        }
        if let Some((from, to)) = pane.look.slice {
            ui.separator();
            let text = format!(
                "Days {} to {} ✖",
                rel::when(from).get(..10).unwrap_or(""),
                rel::when(to).get(..10).unwrap_or("")
            );
            let accent = theme::colors(ui.ctx()).accent;
            if chip(ui, RichText::new(text).color(accent), accent, true)
                .on_hover_text("Show every day again")
                .clicked()
            {
                pane.look.slice = None;
            }
        }
        ui.separator();
        let tag_color = pane.color(ui, NodeKind::Tag);
        for (id, count) in graph.tags(filter).into_iter().take(14) {
            let Some(node) = graph.node(id) else { continue };
            let here = pane.look.center.as_deref() == Some(node.key.as_str());
            let text = RichText::new(format!("#{} {count}", node.title)).color(match here {
                true => ui.visuals().strong_text_color(),
                false => tag_color,
            });
            let r = chip(ui, text, tag_color, here).on_hover_text("Put this tag in the middle");
            if r.clicked() {
                pane.travel(node.key.clone());
            }
            r.context_menu(|ui| {
                same_as_button(ui, pane, graph, id, changes);
            });
        }
    });
    ui.add_space(4.0);
}

/// One dot of the constellation, as it is to be drawn.
struct Dot {
    id: Id,
    key: String,
    /// Where it lies, as a share of the room from its middle.
    at: (f32, f32),
    radius: f32,
    ring: u8,
    how: Option<EdgeKind>,
}

/// Where the dots of a constellation lie, as shares of the room from
/// its middle: the middle at (0, 0), the inner ring on an ellipse of
/// 0.62 across, the outer between the inner dots on one of 0.9.
fn lay(around: &rel::Around, more: bool) -> Vec<((f32, f32), u8)> {
    let mut laid = vec![((0.0, 0.0), 0u8)];
    let n = around.inner.len() + usize::from(more);
    for i in 0..n {
        let a = (-90.0 + 360.0 * i as f32 / n.max(1) as f32).to_radians();
        laid.push(((0.62 * a.cos(), 0.62 * a.sin()), 1));
    }
    let m = around.outer.len();
    for i in 0..m {
        let a = (-90.0 + 360.0 * (i as f32 + 0.5) / m.max(1) as f32).to_radians();
        laid.push(((0.92 * a.cos(), 0.9 * a.sin()), 2));
    }
    laid
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn short(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        true => format!("{}…", text.chars().take(most - 1).collect::<String>()),
        false => text.to_owned(),
    }
}

fn constellation(
    ui: &mut Ui,
    sky: Rect,
    pane: &mut RelationsPane,
    graph: &Graph,
    center: Id,
    around: &rel::Around,
    asked: &mut Asked,
) {
    // What is looked for, when that is the middle.
    let query = pane.query().map(str::to_owned);
    let query = query.as_deref();
    let Asked {
        actions: asked,
        changes,
    } = asked;
    let painter = ui.painter_at(sky);
    let visuals = ui.visuals().clone();
    let panel = visuals.panel_fill;
    let ink = visuals.strong_text_color();
    let weak = visuals.weak_text_color();
    let mid = sky.center();
    let half = vec2(sky.width() * 0.5 - 70.0, sky.height() * 0.5 - 34.0).max(vec2(40.0, 40.0));
    let place = |at: (f32, f32)| pos2(mid.x + at.0 * half.x, mid.y + at.1 * half.y);
    // The rings, faint, and a glow round the middle.
    let center_node = graph.node(center).cloned();
    let accent = theme::colors(ui.ctx()).accent;
    let center_color = match query {
        Some(_) => accent,
        None => center_node.as_ref().map_or(ink, |n| pane.color(ui, n.kind)),
    };
    for (share, alpha) in [(0.62, 26u8), (0.91, 14u8)] {
        let ring = (0..=96).map(|i| {
            let a = (i as f32 / 96.0) * std::f32::consts::TAU;
            pos2(
                mid.x + share * half.x * a.cos(),
                mid.y + share * half.y * a.sin(),
            )
        });
        painter.add(Shape::line(
            ring.collect(),
            Stroke::new(1.0, weak.gamma_multiply(f32::from(alpha) / 100.0)),
        ));
    }
    for (r, a) in [(64.0, 0.05), (46.0, 0.08), (32.0, 0.12)] {
        painter.circle_filled(mid, r, center_color.gamma_multiply(a));
    }
    let more = around.all > around.inner.len();
    let laid = lay(around, more);
    let mut dots: Vec<Dot> = Vec::new();
    if let Some(text) = query {
        // What was typed is the middle: a dot that is no node.
        dots.push(Dot {
            id: ASKED,
            key: format!("?{text}"),
            at: laid[0].0,
            radius: 22.0,
            ring: 0,
            how: None,
        });
    }
    let mut push = |id: Id, how: Option<EdgeKind>, (at, ring): ((f32, f32), u8)| {
        if let Some(node) = graph.node(id) {
            let radius = match ring {
                0 => 22.0,
                1 if node.kind == NodeKind::Tag => 12.0,
                1 => 10.0,
                _ => 7.5,
            };
            dots.push(Dot {
                id,
                key: node.key.clone(),
                at,
                radius,
                ring,
                how,
            });
        }
    };
    push(center, None, laid[0]);
    for (i, (id, how)) in around.inner.iter().enumerate() {
        push(*id, Some(*how), laid[1 + i]);
    }
    let first_outer = 1 + around.inner.len() + usize::from(more);
    for (i, (id, _)) in around.outer.iter().enumerate() {
        push(*id, None, laid[first_outer + i]);
    }
    // Where each dot is now, on its way from where it lay before.
    let t = match (pane.motion, pane.look.moved) {
        (true, Some(moved)) => ease(moved.elapsed().as_secs_f32() / 0.55),
        _ => 1.0,
    };
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    let now = |dot: &Dot| -> Pos2 {
        let from = pane
            .look
            .from
            .get(&dot.key)
            .copied()
            .unwrap_or((dot.at.0 * 0.15, dot.at.1 * 0.15));
        place((
            from.0 + (dot.at.0 - from.0) * t,
            from.1 + (dot.at.1 - from.1) * t,
        ))
    };
    let shown: Vec<(Pos2, &Dot)> = dots.iter().map(|dot| (now(dot), dot)).collect();
    pane.look.laid = dots.iter().map(|dot| (dot.key.clone(), dot.at)).collect();
    if t >= 1.0 {
        pane.look.from.clear();
    }
    let hovered = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| sky.contains(*p));
    let over = hovered.and_then(|p| {
        (shown.iter())
            .filter(|(at, dot)| at.distance(p) <= dot.radius + 6.0)
            .min_by(|a, b| a.0.distance(p).total_cmp(&b.0.distance(p)))
            .map(|(_, dot)| dot.id)
    });
    // Ties first, under the dots.
    let center_at = shown[0].0;
    let tag_of = |id: Id| {
        graph
            .node(id)
            .map(|n| n.kind == NodeKind::Tag)
            .unwrap_or(false)
    };
    for (at, dot) in shown.iter().skip(1) {
        let Some(node) = graph.node(dot.id) else {
            continue;
        };
        let color = pane.color(ui, node.kind);
        let lit = over == Some(dot.id) || over == Some(center);
        if dot.ring == 1 {
            let dir = (*at - center_at).normalized();
            let a = center_at + dir * 24.0;
            let b = *at - dir * (dot.radius + 2.0);
            let alpha = if lit { 0.85 } else { 0.42 };
            let width = if dot.how == Some(EdgeKind::Tagged) {
                1.4
            } else {
                1.8
            };
            let bend = vec2(-dir.y, dir.x) * (a.distance(b) * 0.06);
            let control = a + (b - a) * 0.5 + bend;
            painter.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
                [a, control, b],
                false,
                Color32::TRANSPARENT,
                Stroke::new(width, color.gamma_multiply(alpha)),
            ));
        } else {
            // A thing a step further, tied to the inner dots it shares
            // tags with, or a tag to the inner things that carry it.
            for (inner_at, inner) in shown.iter().filter(|(_, d)| d.ring == 1) {
                let tied = graph
                    .neighbors(dot.id)
                    .iter()
                    .any(|(to, _)| *to == inner.id);
                if !tied || (tag_of(dot.id) && tag_of(inner.id)) {
                    continue;
                }
                let alpha = if over == Some(dot.id) || over == Some(inner.id) {
                    0.6
                } else {
                    0.16
                };
                let tag = pane.color(ui, NodeKind::Tag);
                painter.extend(Shape::dashed_line(
                    &[*at, *inner_at],
                    Stroke::new(1.0, tag.gamma_multiply(alpha)),
                    4.0,
                    4.0,
                ));
            }
            let _ = color;
        }
    }
    // The dots, the outer first.
    let mut clicked: Option<(Id, bool)> = None;
    let mut ordered: Vec<&(Pos2, &Dot)> = shown.iter().collect();
    ordered.sort_by_key(|(_, dot)| std::cmp::Reverse(dot.ring));
    let font = egui::TextStyle::Small.resolve(ui.style());
    let body = egui::TextStyle::Body.resolve(ui.style());
    for (at, dot) in ordered {
        if let (0, Some(text)) = (dot.ring, query) {
            painter.circle_filled(*at, dot.radius + 5.0, accent.gamma_multiply(0.14));
            painter.circle(
                *at,
                dot.radius,
                mix(panel, accent, 0.22),
                Stroke::new(2.5, accent),
            );
            painter.text(
                *at,
                egui::Align2::CENTER_CENTER,
                "🔍",
                egui::FontId::proportional(16.0),
                accent,
            );
            let galley = painter.layout_no_wrap(short(text.trim(), 40), body.clone(), ink);
            let below = pos2(at.x - galley.size().x / 2.0, at.y + dot.radius + 4.0);
            let plate = Rect::from_min_size(below, galley.size()).expand2(vec2(3.0, 1.0));
            painter.rect_filled(plate, CornerRadius::same(3), panel.gamma_multiply(0.82));
            painter.galley(below, galley, ink);
            continue;
        }
        let Some(node) = graph.node(dot.id) else {
            continue;
        };
        let color = pane.color(ui, node.kind);
        let lit = over == Some(dot.id);
        let r = dot.radius * if lit { 1.18 } else { 1.0 };
        painter.circle_filled(
            *at,
            r + 5.0,
            color.gamma_multiply(if lit { 0.3 } else { 0.14 }),
        );
        let fill = match dot.ring {
            0 => mix(panel, color, 0.22),
            _ => mix(panel, color, 0.1),
        };
        painter.circle(
            *at,
            r,
            fill,
            Stroke::new(if dot.ring == 0 { 2.5 } else { 2.0 }, color),
        );
        if node.kind == NodeKind::Tag {
            let size = if dot.ring == 0 { 20.0 } else { 12.0 };
            painter.text(
                *at,
                egui::Align2::CENTER_CENTER,
                "#",
                egui::FontId::proportional(size),
                color,
            );
        } else if dot.ring == 0 {
            painter.text(
                *at,
                egui::Align2::CENTER_CENTER,
                glyph(node.kind),
                egui::FontId::proportional(16.0),
                color,
            );
        }
        if pane.labels || dot.ring == 0 || lit {
            let name = match node.kind {
                NodeKind::Tag => format!("#{}", node.title),
                _ => node.title.clone(),
            };
            let most = match dot.ring {
                0 => 40,
                1 => 22,
                _ => 18,
            };
            let font = if dot.ring == 0 {
                body.clone()
            } else {
                font.clone()
            };
            let text_color = if dot.ring == 2 && !lit { weak } else { ink };
            let galley = painter.layout_no_wrap(short(&name, most), font, text_color);
            let below = pos2(at.x - galley.size().x / 2.0, at.y + r + 4.0);
            let plate = Rect::from_min_size(below, galley.size()).expand2(vec2(3.0, 1.0));
            painter.rect_filled(plate, CornerRadius::same(3), panel.gamma_multiply(0.82));
            painter.galley(below, galley, text_color);
            if dot.ring == 0
                && let Some(at_time) = node.at
            {
                let line = rel::when(at_time);
                let y = below.y + body.size + 4.0;
                painter.text(
                    pos2(at.x, y),
                    egui::Align2::CENTER_TOP,
                    line,
                    font_small(ui),
                    weak,
                );
            }
        }
    }
    if more {
        let at = place(laid[1 + around.inner.len()].0);
        let text = format!("+{}", around.all - around.inner.len());
        painter.circle(at, 13.0, panel, Stroke::new(1.0, weak));
        painter.text(at, egui::Align2::CENTER_CENTER, text, font_small(ui), weak);
        if hovered.is_some_and(|p| p.distance(at) < 15.0)
            && ui.input(|i| i.pointer.primary_clicked())
        {
            pane.look.more += 24;
        }
    }
    // Each dot is a thing of its own for a screen reader and for the
    // keys. They lie under the sky, which has the pointer.
    let own = ui.make_persistent_id("relations-dot");
    for (at, dot) in &shown {
        let Some(node) = graph.node(dot.id) else {
            continue;
        };
        let rect = Rect::from_center_size(*at, vec2(dot.radius, dot.radius) * 2.0);
        let r = ui.interact(rect, own.with(&dot.key), Sense::click());
        let name = match node.kind {
            NodeKind::Tag => format!("Tag #{}", node.title),
            _ => format!("{}: {}", node.kind.one(), node.title),
        };
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if r.clicked() {
            clicked = Some((dot.id, false));
        }
    }
    let response = ui.interact(sky, ui.make_persistent_id("relations-sky"), Sense::click());
    if let Some(id) = over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if let Some(node) = graph.node(id) {
            response
                .clone()
                .on_hover_ui_at_pointer(|ui| tooltip(ui, node, graph));
        }
        if response.clicked() {
            clicked = Some((id, false));
        }
        if response.double_clicked() {
            clicked = Some((id, true));
        }
    }
    // The menu of a dot stays that dot's while it is open: the pointer
    // leaves the dot to reach what the menu offers.
    let opened = response.context_menu_opened();
    if !opened {
        pane.look.menu = over
            .and_then(|id| graph.node(id))
            .map(|node| node.key.clone());
    }
    let menu_of = match opened {
        true => pane.look.menu.as_deref().and_then(|key| graph.find(key)),
        false => over,
    };
    if let Some(id) = menu_of {
        response.context_menu(|ui| {
            if let Some(node) = graph.node(id) {
                if ui.button("Put in the middle").clicked() {
                    clicked = Some((id, false));
                }
                if node.kind == NodeKind::Tag {
                    same_as_button(ui, pane, graph, id, changes);
                }
                if let Some(path) = &node.path {
                    if ui.button("Open with its usual program").clicked() {
                        asked.push(Action::Open(path.clone()));
                    }
                    if ui.button("Show in the Files pane").clicked() {
                        asked.push(Action::ShowInFiles(path.clone()));
                    }
                }
            }
        });
    }
    match clicked {
        Some((id, true)) => {
            if let Some(path) = graph.node(id).and_then(|n| n.path.clone()) {
                asked.push(Action::Open(path));
            }
        }
        Some((id, false)) => {
            if let Some(node) = graph.node(id) {
                pane.travel(node.key.clone());
            }
        }
        None => {}
    }
    if over.is_none() && hovered.is_some() {
        let hint = "Click a dot to travel to it · double-click to open · right-click for more";
        painter.text(
            pos2(sky.min.x + 8.0, sky.max.y - 6.0),
            egui::Align2::LEFT_BOTTOM,
            hint,
            font_small(ui),
            weak.gamma_multiply(0.8),
        );
    }
}

fn font_small(ui: &Ui) -> egui::FontId {
    egui::TextStyle::Small.resolve(ui.style())
}

fn glyph(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Photo => "📷",
        NodeKind::Note => "✏",
        NodeKind::Pdf => "📄",
        NodeKind::Highlight => "🔖",
        NodeKind::Event => "📅",
        NodeKind::Tag => "#",
        NodeKind::Book => "📖",
    }
}

fn tooltip(ui: &mut Ui, node: &Node, graph: &Graph) {
    ui.label(RichText::new(node.kind.one()).weak());
    ui.label(RichText::new(&node.title).strong());
    if let Some(at) = node.at {
        let mut line = rel::when(at);
        if let Some(end) = node.end.filter(|end| end - at > 3600) {
            line = format!("{line} to {}", rel::when(end));
        }
        ui.label(line);
    }
    if !node.detail.is_empty() {
        ui.weak(&node.detail);
    }
    let ties = graph.neighbors(graph.find(&node.key).unwrap_or(0)).len();
    ui.weak(format!("{ties} ties"));
}

/// The card beside the constellation: what is in the middle, and what
/// it is tied to, as a list to click.
/// `text` in `font` and `color`, with the parts at `marks` marked as
/// what was looked for.
fn marked(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    marks: &[Range<usize>],
) -> egui::text::LayoutJob {
    let plain = egui::TextFormat::simple(font, color);
    let lit = crate::search::marked_format(ui, &plain);
    let mut job = egui::text::LayoutJob::default();
    let mut at = 0;
    for mark in marks {
        if mark.start < at || text.get(mark.clone()).is_none() {
            continue;
        }
        job.append(&text[at..mark.start], 0.0, plain.clone());
        job.append(&text[mark.clone()], 0.0, lit.clone());
        at = mark.end;
    }
    job.append(&text[at..], 0.0, plain);
    job
}

/// What a node is called where it is listed.
fn called(node: &Node) -> String {
    match node.kind {
        NodeKind::Tag => format!("#{}", node.title),
        _ => node.title.clone(),
    }
}

/// Why the node `node` was found, as a line under its name, and whether
/// what was typed is to be marked in it.
fn why_line(graph: &Graph, node: &Node, why: &rel::Why) -> (String, bool) {
    let of = |id: Id| graph.node(id).map(called).unwrap_or_default();
    let said = |text: &str| (text.to_owned(), false);
    match why {
        rel::Why::Title if node.kind == NodeKind::Tag => said("a tag of this name"),
        rel::Why::Title => match rel::when(node.at.unwrap_or(0)) {
            day if node.at.is_some() => (format!("{}, {day}", node.kind.one()), false),
            _ => said(node.kind.one()),
        },
        rel::Why::Tag(tag) => (format!("tagged {}", of(*tag)), true),
        rel::Why::File => {
            let name = (node.path.as_deref())
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned());
            (name.unwrap_or_default(), true)
        }
        rel::Why::Text(line) => (line.clone(), true),
        rel::Why::Detail => (node.detail.clone(), true),
        rel::Why::Tie(how, with) => {
            let with = of(*with);
            let line = match (how, node.kind) {
                (EdgeKind::Links, _) => format!("linked with {with}"),
                (EdgeKind::In, NodeKind::Highlight) => format!("in {with}"),
                (EdgeKind::In, _) => format!("has the highlight {with}"),
                (EdgeKind::During, NodeKind::Event) => format!("went on during {with}"),
                (EdgeKind::During, _) => format!("during {with}"),
                (EdgeKind::SameDay, _) => format!("same day as {with}"),
                (EdgeKind::Tagged, _) => format!("tagged {with}"),
            };
            (line, false)
        }
        rel::Why::Shares(tag, with) => (format!("{}, as {}", of(*tag), of(*with)), false),
        rel::Why::Kind => said(node.kind.one()),
    }
}

/// How many of the things found by their own words are listed, and of
/// those found through a tie.
const LISTED: (usize, usize) = (120, 60);

/// What the search for `text` found, in place of the details of a
/// thing: the best first, each with why it was found. `waits` says
/// that a newer answer is on its way.
fn found_list(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    text: &str,
    sought: Option<&Sought>,
    waits: bool,
    asked: &mut Vec<Action>,
) {
    let accent = theme::colors(ui.ctx()).accent;
    ui.label(RichText::new("SEARCH").small().color(accent));
    ui.add(egui::Label::new(RichText::new(text.trim()).heading()).wrap());
    ui.checkbox(&mut pane.related, RELATED_TOO).on_hover_text(
        "Also lists what has none of the words but is tied to a thing that has them:          the photo a note shows, what happened during an event, what shares a tag",
    );
    let Some(sought) = sought else {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(12.0));
            ui.weak("Looking…");
        });
        return;
    };
    let found = match &sought.found {
        Ok(found) => found,
        Err(why) => {
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(why).color(ui.visuals().warn_fg_color)).wrap());
            return;
        }
    };
    let paths: Vec<PathBuf> = {
        let mut paths: Vec<PathBuf> = (found.direct.iter())
            .filter_map(|hit| graph.node(hit.id)?.path.clone())
            .collect();
        paths.sort();
        paths.dedup();
        paths
    };
    if !paths.is_empty()
        && ui
            .button(format!("{} files to a Files pane", paths.len()))
            .on_hover_text(
                "List the files that have these words in a Files pane, to copy, open or tag                  them together",
            )
            .clicked()
    {
        asked.push(Action::ShowFound(paths));
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let head = match found.is_empty() {
            true => "NOTHING FOUND".to_owned(),
            false => format!("FOUND ({})", found.direct.len()),
        };
        ui.label(RichText::new(head).small().weak());
        if waits {
            ui.add(egui::Spinner::new().size(10.0));
        }
    });
    if found.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(
                    "No thing of the sources has all of these words. What is hidden by a                      chip or lies outside the days chosen is not looked through.",
                )
                .weak(),
            )
            .wrap(),
        );
        return;
    }
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = font_small(ui);
    let (ink, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let mut go: Option<(String, bool)> = None;
    egui::ScrollArea::vertical()
        .id_salt("relations-found")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut row = |ui: &mut Ui, hit: &rel::Hit| {
                let Some(node) = graph.node(hit.id) else {
                    return;
                };
                let color = pane.color(ui, node.kind);
                let name = short(&called(node), 44);
                let marks = sought.ask.marks(&name, node.kind == NodeKind::Tag);
                let r = ui
                    .horizontal(|ui| {
                        ui.label(RichText::new("⏺").color(color));
                        let name = marked(ui, &name, body.clone(), ink, &marks);
                        ui.add(egui::Button::new(name).frame(false))
                    })
                    .inner;
                let r = r.on_hover_text(match &node.path {
                    Some(path) => format!("{}\n{}", node.title, path.display()),
                    None => node.title.clone(),
                });
                if r.double_clicked() {
                    go = Some((node.key.clone(), true));
                } else if r.clicked() {
                    go = Some((node.key.clone(), false));
                }
                let (line, mark) = why_line(graph, node, &hit.why);
                if !line.is_empty() {
                    let marks = match mark {
                        true => sought.ask.marks(&line, true),
                        false => Vec::new(),
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        let line = marked(ui, &line, small.clone(), weak, &marks);
                        ui.add(egui::Label::new(line).wrap());
                    });
                }
                ui.add_space(2.0);
            };
            for hit in found.direct.iter().take(LISTED.0) {
                row(ui, hit);
            }
            if found.direct.len() > LISTED.0 {
                ui.weak(format!(
                    "and {} more: type another word to narrow them",
                    found.direct.len() - LISTED.0
                ));
            }
            if !found.related.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("TIED TO THOSE ({})", found.related.len()))
                        .small()
                        .weak(),
                );
                for hit in found.related.iter().take(LISTED.1) {
                    row(ui, hit);
                }
                if found.related.len() > LISTED.1 {
                    ui.weak(format!("and {} more", found.related.len() - LISTED.1));
                }
            }
        });
    match go {
        Some((key, true)) => {
            if let Some(path) = graph.find(&key).and_then(|id| graph.node(id)?.path.clone()) {
                asked.push(Action::Open(path));
            }
        }
        Some((key, false)) => pane.travel(key),
        None => {}
    }
}

fn details(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    center: Id,
    around: &rel::Around,
    asked: &mut Vec<Action>,
    changes: &mut Vec<Change>,
) {
    let Some(node) = graph.node(center) else {
        return;
    };
    let color = pane.color(ui, node.kind);
    ui.label(
        RichText::new(node.kind.one().to_uppercase())
            .small()
            .color(color),
    );
    let title = match node.kind {
        NodeKind::Tag => format!("#{}", node.title),
        _ => node.title.clone(),
    };
    ui.add(egui::Label::new(RichText::new(title).heading()).wrap());
    if let Some(at) = node.at {
        let mut line = rel::when(at);
        if let Some(end) = node.end.filter(|end| end - at > 3600) {
            line = format!("{line} to {}", rel::when(end));
        }
        ui.label(line);
    }
    if !node.detail.is_empty() {
        ui.add(egui::Label::new(RichText::new(&node.detail).weak()).wrap());
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(path) = &node.path {
            if ui.button("Open").clicked() {
                asked.push(Action::Open(path.clone()));
            }
            if ui.button("Show in Files").clicked() {
                asked.push(Action::ShowInFiles(path.clone()));
            }
        }
        let paths: Vec<PathBuf> = {
            let mut paths: Vec<PathBuf> = (around.inner.iter())
                .filter_map(|(id, _)| graph.node(*id)?.path.clone())
                .collect();
            paths.sort();
            paths.dedup();
            paths
        };
        if node.kind == NodeKind::Tag
            && !paths.is_empty()
            && ui
                .button(format!("{} files to a Files pane", paths.len()))
                .on_hover_text("List the files of this tag in a Files pane, to copy, open or tag them together")
                .clicked()
        {
            asked.push(Action::ShowFound(paths));
        }
    });
    if node.kind == NodeKind::Tag {
        known_as(ui, pane, graph, center, changes);
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(format!("TIED TO ({})", around.all))
            .small()
            .weak(),
    );
    egui::ScrollArea::vertical()
        .id_salt("relations-tied")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let rows = (around
                .inner
                .iter()
                .map(|(id, how)| (*id, how.label().to_owned())))
            .chain(
                around
                    .outer
                    .iter()
                    .map(|(id, _)| (*id, "a step further".to_owned())),
            );
            for (id, how) in rows {
                let Some(other) = graph.node(id) else {
                    continue;
                };
                let color = pane.color(ui, other.kind);
                let name = match other.kind {
                    NodeKind::Tag => format!("#{}", other.title),
                    _ => other.title.clone(),
                };
                let r = ui
                    .horizontal(|ui| {
                        ui.label(RichText::new("⏺").color(color));
                        let r = ui.add(egui::Button::new(short(&name, 26)).frame(false));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(how).small().weak());
                        });
                        r
                    })
                    .inner;
                if r.on_hover_text(&other.title).clicked() {
                    pane.travel(other.key.clone());
                }
            }
        });
}

/// The names the tag `id` is made of, each with its source and a way
/// to take it out, and what the tag is called.
fn known_as(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    id: Id,
    changes: &mut Vec<Change>,
) {
    let called = graph.names(id);
    let names = names_of(graph, &pane.sources, id);
    ui.add_space(6.0);
    if called.len() > 1 {
        ui.label(
            RichText::new(format!("ALSO KNOWN AS ({})", called.len()))
                .small()
                .weak(),
        );
    }
    for one in called {
        let Some(source) = one.source.and_then(|at| pane.sources.get(at)) else {
            continue;
        };
        ui.horizontal(|ui| {
            if called.len() > 1 {
                ui.label(short(&one.name, 18)).on_hover_text(&one.name);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if called.len() > 1
                    && ui
                        .small_button("✖")
                        .on_hover_text(format!("Take #{} out of this tag", one.name))
                        .clicked()
                {
                    let name = rel::Name {
                        origin: rel::Origin::of(source),
                        facet: one.facet,
                        name: one.name.clone(),
                    };
                    changes.push(Change::TakeOut(name, names.clone()));
                }
                let from = match one.facet {
                    rel::Facet::Tag => format!("{} · {}", source.kind.label(), one.things),
                    facet => format!(
                        "{} · {} · {}",
                        source.kind.label(),
                        facet.label(),
                        one.things
                    ),
                };
                ui.label(RichText::new(from).small().weak())
                    .on_hover_text(source.path.display().to_string());
            });
        });
    }
    ui.horizontal_wrapped(|ui| {
        same_as_button(ui, pane, graph, id, changes)
            .on_hover_text("Say that this tag and another are one, as a tag of the notes and a person of the photos");
        if called.len() > 1 {
            ui.menu_button(SHOWN_AS, |ui| {
                let mut had: Vec<&str> = Vec::new();
                for one in called {
                    if had.contains(&one.name.as_str()) {
                        continue;
                    }
                    had.push(&one.name);
                    if ui.button(&one.name).clicked() {
                        changes.push(Change::Call(names.clone(), Some(one.name.clone())));
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .button("As the menu of the pane says")
                    .on_hover_text("By the name most things carry, the longest or the first: see ⚙")
                    .clicked()
                {
                    changes.push(Change::Call(names.clone(), None));
                    ui.close();
                }
            })
            .response
            .on_hover_text("Which of its names the tag is called by");
        }
    });
}

/// What opens the window of two lists side by side.
pub const MATCHES: &str = "Matches";

/// What takes the ticked offers of that window.
pub const MATCH_TICKED: &str = "Match the ticked";

/// What a list is called where it is chosen: its source, and which of
/// the source's names it holds.
fn list_label(sources: &[Source], list: &rel::Dimension) -> String {
    let twins = (sources.iter())
        .filter(|s| s.kind == list.origin.kind)
        .count();
    let folder = (list.origin.path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match twins > 1 {
        true => format!("{} {folder} · {}", list.origin.kind.label(), list.what()),
        false => format!("{} · {}", list.origin.kind.label(), list.what()),
    }
}

/// The two lists a window of Matches starts with: one of people, where
/// there is one, against a list of another source.
fn first_pair(lists: &[(rel::Dimension, usize)]) -> Option<(rel::Dimension, rel::Dimension)> {
    let people = |list: &rel::Dimension| {
        list.facet == rel::Facet::Person
            || list.under.starts_with("people")
            || list.under.starts_with("person")
    };
    // A list of people as its source has it comes before tags that
    // only lie under `people/`.
    let named = |list: &&rel::Dimension| list.facet == rel::Facet::Person;
    let all = || lists.iter().map(|(list, _)| list);
    let left = (all().find(named))
        .or_else(|| all().find(|list| people(list)))
        .or_else(|| all().next())?;
    let others = || all().filter(|list| list.origin != left.origin);
    let right = (others().find(named))
        .or_else(|| others().find(|list| people(list)))
        .or_else(|| others().next())?;
    Some((left.clone(), right.clone()))
}

/// The window of Matches: two lists side by side, each name of the left
/// one with the name of the right one it is, or is offered as.
fn matches_window(ui: &mut Ui, pane: &mut RelationsPane, graph: &Graph, state: &mut AppState) {
    let before = state.relations.matching();
    let mut matching = before.clone();
    let lists = graph.lists(&pane.sources);
    let mut open = true;
    egui::Window::new(MATCHES)
        .id(ui.scope_id().with("matches"))
        .open(&mut open)
        .collapsible(false)
        // Under the bar, so that its button stays in reach.
        .default_pos(ui.cursor().min + vec2(24.0, 24.0))
        .default_width(820.0)
        .default_height(460.0)
        .show(ui.ctx(), |ui| {
            if matching.pairs.is_empty() {
                matching.pairs.extend(first_pair(&lists));
            }
            pane.look.pair_at = (pane.look.pair_at).min(matching.pairs.len().saturating_sub(1));
            let at = pane.look.pair_at;
            if matching.pairs.is_empty() {
                ui.label(
                    "Matches holds the names of two sources against each other. \
                     Add a second source with tags, people or albums in Sources.",
                );
                return;
            }
            // Which pair, where there are several.
            ui.horizontal_wrapped(|ui| {
                if matching.pairs.len() > 1 {
                    for (n, (left, right)) in matching.pairs.iter().enumerate() {
                        let hover = format!(
                            "{} and {}",
                            list_label(&pane.sources, left),
                            list_label(&pane.sources, right)
                        );
                        if ui
                            .selectable_label(n == at, format!("Pair {}", n + 1))
                            .on_hover_text(hover)
                            .clicked()
                        {
                            pane.look.pair_at = n;
                        }
                    }
                }
                if ui
                    .button("+ Another pair of lists")
                    .on_hover_text("Hold two other lists against each other, and keep this pair")
                    .clicked()
                {
                    let again = matching.pairs[at].clone();
                    matching.pairs.push(again);
                    pane.look.pair_at = matching.pairs.len() - 1;
                }
                if matching.pairs.len() > 1
                    && ui
                        .button("Forget this pair")
                        .on_hover_text("The names matched in it stay matched")
                        .clicked()
                {
                    matching.pairs.remove(at);
                    pane.look.pair_at = 0;
                }
            });
            let at = (pane.look.pair_at).min(matching.pairs.len() - 1);
            // The two lists.
            for side in 0..2 {
                ui.horizontal(|ui| {
                    let lead = match side {
                        0 => "The names of",
                        _ => "are the same as",
                    };
                    ui.allocate_ui_with_layout(
                        vec2(110.0, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| ui.weak(lead),
                    );

                    let chosen = match side {
                        0 => matching.pairs[at].0.clone(),
                        _ => matching.pairs[at].1.clone(),
                    };
                    let mut pick = None;
                    egui::ComboBox::from_id_salt(("relations-list", side))
                        .selected_text(list_label(&pane.sources, &chosen))
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            for (list, names) in &lists {
                                let text =
                                    format!("{} · {names} names", list_label(&pane.sources, list));
                                if ui.selectable_label(*list == chosen, text).clicked() {
                                    pick = Some(list.clone());
                                }
                            }
                        });
                    if let Some(list) = pick {
                        match side {
                            0 => matching.pairs[at].0 = list,
                            _ => matching.pairs[at].1 = list,
                        }
                    }
                    let mut own = matching.is_separate_list(&chosen.origin, chosen.facet);
                    if ui
                        .checkbox(&mut own, OWN_NAMES)
                        .on_hover_text(format!(
                            "The {} of this source are not joined with the equal names of other \
                             sources: only with what you match here",
                            chosen.facet.label().to_lowercase()
                        ))
                        .changed()
                    {
                        matching.set_separate_list(&chosen.origin, chosen.facet, own);
                    }
                });
            }
            let (left, right) = matching.pairs[at].clone();
            let rows = rel::matching::pair(graph, &pane.sources, &before, &left, &right);
            let count = |want: Rows| rows.iter().filter(|row| shows(want, row.standing)).count();
            ui.horizontal_wrapped(|ui| {
                for (rows, label) in [
                    (Rows::All, "All"),
                    (Rows::Offered, "Offered"),
                    (Rows::Matched, "Matched"),
                    (Rows::Alone, "Without a match"),
                ] {
                    let text = format!("{label} {}", count(rows));
                    ui.selectable_value(&mut pane.look.rows_shown, rows, text);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut pane.look.sought)
                        .hint_text("Find a name")
                        .desired_width(180.0),
                );
            });
            ui.separator();
            let sought = rel::matching::folded(&pane.look.sought);
            let shown: Vec<&rel::matching::Row> = (rows.iter())
                .filter(|row| shows(pane.look.rows_shown, row.standing))
                .filter(|row| {
                    sought.is_empty()
                        || rel::matching::folded(&row.left.shown).contains(&sought)
                        || (row.right.as_ref())
                            .is_some_and(|r| rel::matching::folded(&r.shown).contains(&sought))
                })
                .collect();
            if shown.is_empty() {
                ui.weak(match rows.is_empty() {
                    true => "The list on the left has no names",
                    false => "No row is of this kind",
                });
            }
            let ticked = |look: &Look, row: &rel::matching::Row| {
                (look.ticks.get(&row.left.name).copied())
                    .unwrap_or(row.standing == rel::matching::Standing::Same)
            };
            let height = ui.spacing().interact_size.y;
            let (left_color, right_color) = (
                pane.color(ui, kind_of(left.origin.kind)),
                pane.color(ui, kind_of(right.origin.kind)),
            );
            egui::ScrollArea::vertical()
                .id_salt("relations-matches")
                .auto_shrink([false, false])
                .max_height((ui.available_height() - 40.0).max(120.0))
                .show_rows(ui, height, shown.len(), |ui, range| {
                    for row in &shown[range] {
                        ui.horizontal(|ui| {
                            let offer = row.standing.is_offer();
                            // The tick of an offer.
                            ui.allocate_ui(vec2(22.0, height), |ui| {
                                if offer {
                                    let mut on = ticked(&pane.look, row);
                                    if ui.checkbox(&mut on, "").changed() {
                                        pane.look.ticks.insert(row.left.name.clone(), on);
                                    }
                                }
                            });
                            name_cell(ui, &row.left, left_color, 230.0);
                            let sign = match row.standing {
                                rel::matching::Standing::Matched => "=",
                                rel::matching::Standing::Alone => "·",
                                _ => "?",
                            };
                            ui.allocate_ui(vec2(16.0, height), |ui| ui.weak(sign));
                            match &row.right {
                                Some(entry) => name_cell(ui, entry, right_color, 230.0),
                                None => {
                                    ui.allocate_ui(vec2(230.0, height), |ui| {
                                        choose(ui, pane, graph, &right, row, &mut matching);
                                    });
                                }
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    match (&row.right, row.standing) {
                                        (Some(entry), rel::matching::Standing::Matched) => {
                                            if ui
                                                .button("Take apart")
                                                .on_hover_text("They are two tags again")
                                                .clicked()
                                            {
                                                let with =
                                                    names_of(graph, &pane.sources, entry.tag);
                                                matching.take_out(&row.left.name, &with);
                                            }
                                        }
                                        (Some(entry), _) => {
                                            if ui
                                                .button("Not the same")
                                                .on_hover_text("The two are not offered again")
                                                .clicked()
                                            {
                                                matching.refuse(&row.left.name, &entry.name);
                                            }
                                            if ui.button("Same").clicked() {
                                                join(
                                                    graph,
                                                    pane,
                                                    &mut matching,
                                                    row.left.tag,
                                                    entry.tag,
                                                );
                                            }
                                        }
                                        (None, _) => {}
                                    }
                                    ui.label(RichText::new(row.standing.why()).small().weak());
                                },
                            );
                        });
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                let offers: Vec<&rel::matching::Row> = (rows.iter())
                    .filter(|row| row.standing.is_offer() && ticked(&pane.look, row))
                    .collect();
                if ui
                    .add_enabled(
                        !offers.is_empty(),
                        egui::Button::new(format!("{MATCH_TICKED} ({})", offers.len())),
                    )
                    .on_hover_text(
                        "Each ticked name on the left is one tag with the name beside it",
                    )
                    .clicked()
                {
                    for row in &offers {
                        if let Some(entry) = &row.right {
                            join(graph, pane, &mut matching, row.left.tag, entry.tag);
                        }
                    }
                    pane.look.ticks.clear();
                }
                ui.weak("Kept by the app. Nothing is written to a source.");
            });
        });
    if !open {
        pane.look.matches = false;
    }
    if matching != before {
        state.relations.set_matching(matching);
    }
}

/// Whether a row of this standing is among the rows `want`.
fn shows(want: Rows, standing: rel::matching::Standing) -> bool {
    use rel::matching::Standing;
    match want {
        Rows::All => true,
        Rows::Offered => standing.is_offer(),
        Rows::Matched => standing == Standing::Matched,
        Rows::Alone => standing == Standing::Alone,
    }
}

/// The kind of thing a source of `kind` mostly holds: for its colour.
fn kind_of(kind: SourceKind) -> NodeKind {
    match kind {
        SourceKind::Notes => NodeKind::Note,
        SourceKind::Pdfs => NodeKind::Pdf,
        SourceKind::Calendar | SourceKind::CalendarApp | SourceKind::CalendarWeb => NodeKind::Event,
        SourceKind::Books => NodeKind::Book,
        SourceKind::Photos | SourceKind::DigiKam | SourceKind::ApplePhotos => NodeKind::Photo,
    }
}

/// Says that the tags `a` and `b` are one, with all their names.
fn join(graph: &Graph, pane: &RelationsPane, matching: &mut rel::Matching, a: Id, b: Id) {
    matching.join(
        &names_of(graph, &pane.sources, a),
        &names_of(graph, &pane.sources, b),
    );
}

/// A name of a list in a row of Matches, with how many things carry it.
fn name_cell(ui: &mut Ui, entry: &rel::matching::Entry, color: Color32, width: f32) {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.label(RichText::new("⏺").color(color));
            ui.label(short(&entry.shown, 22))
                .on_hover_text(&entry.name.name);
            ui.label(RichText::new(entry.things.to_string()).small().weak())
                .on_hover_text("How many things carry this name");
        },
    );
}

/// What a row without a match offers: any name of the right list, found
/// by what is typed.
fn choose(
    ui: &mut Ui,
    pane: &mut RelationsPane,
    graph: &Graph,
    right: &rel::Dimension,
    row: &rel::matching::Row,
    matching: &mut rel::Matching,
) {
    use egui::containers::menu::{MenuButton, MenuConfig};
    let stays = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    (MenuButton::new(CHOOSE).config(stays)).ui(ui, |ui| {
        ui.set_min_width(260.0);
        ui.set_max_width(300.0);
        let field = ui.add(
            egui::TextEdit::singleline(&mut pane.look.finding)
                .hint_text("Find a name")
                .desired_width(260.0),
        );
        // The menu holds nothing else to type in.
        if !field.has_focus() {
            field.request_focus();
        }
        let typed = rel::matching::folded(&pane.look.finding);
        let names = graph.names_in(right, &pane.sources);
        let found = (names.iter())
            .filter(|entry| entry.tag != row.left.tag)
            .filter(|entry| {
                typed.is_empty() || rel::matching::folded(&entry.shown).contains(&typed)
            })
            .take(12);
        for entry in found {
            if ui.button(&entry.shown).clicked() {
                join(graph, pane, matching, row.left.tag, entry.tag);
                pane.look.finding.clear();
                ui.close();
            }
        }
    });
}

/// What a row without a match chooses a name with.
pub const CHOOSE: &str = "Choose a name";

/// What chooses the name a tag of several is called by.
pub const SHOWN_AS: &str = "Shown as";

/// Steps of a timeline's scale, in seconds, and how each is written.
fn ticks(from: i64, to: i64, width: f32) -> Vec<(i64, String)> {
    use chrono::{Datelike, NaiveDate};
    let span = (to - from).max(1) as f32;
    let per = span / width.max(1.0) * 90.0;
    let date = |at: i64| chrono::DateTime::from_timestamp(at, 0).map(|d| d.date_naive());
    let (Some(first), Some(last)) = (date(from), date(to)) else {
        return Vec::new();
    };
    let at = |d: NaiveDate| {
        d.and_hms_opt(0, 0, 0)
            .map(|t| t.and_utc().timestamp())
            .unwrap_or(0)
    };
    let mut found = Vec::new();
    if per > 300.0 * DAY as f32 {
        for year in first.year()..=last.year() + 1 {
            if let Some(d) = NaiveDate::from_ymd_opt(year, 1, 1) {
                found.push((at(d), year.to_string()));
            }
        }
    } else if per > 20.0 * DAY as f32 {
        let step = if per > 80.0 * DAY as f32 { 3 } else { 1 };
        let mut d = NaiveDate::from_ymd_opt(first.year(), first.month(), 1);
        while let Some(day) = d {
            if day > last {
                break;
            }
            if (day.month0() as i32) % step == 0 {
                found.push((at(day), day.format("%b %Y").to_string()));
            }
            d = day.checked_add_months(chrono::Months::new(1));
        }
    } else if per > DAY as f32 {
        let step = if per > 5.0 * DAY as f32 { 7 } else { 1 };
        let mut day = first;
        while day <= last {
            if step == 1 || day.weekday() == chrono::Weekday::Mon {
                found.push((at(day), day.format("%-d %b").to_string()));
            }
            day = day.succ_opt().unwrap_or(last.succ_opt().unwrap_or(last));
            if day == last && step == 1 {
                found.push((at(day), day.format("%-d %b").to_string()));
                break;
            }
        }
    } else {
        let hours = if per > 6.0 * 3600.0 {
            12
        } else if per > 3600.0 {
            3
        } else {
            1
        };
        let mut t = from - from.rem_euclid(3600);
        while t <= to {
            if (t.rem_euclid(DAY) / 3600) % hours == 0 {
                let label = chrono::DateTime::from_timestamp(t, 0)
                    .map(|d| d.format("%-d %b %H:%M").to_string())
                    .unwrap_or_default();
                found.push((t, label));
            }
            t += 3600;
        }
    }
    found.retain(|(t, _)| *t >= from && *t <= to);
    found
}

fn timeline(
    ui: &mut Ui,
    room: Rect,
    pane: &mut RelationsPane,
    graph: &Graph,
    center: Id,
    around: &rel::Around,
    filter: &Filter,
) {
    let visuals = ui.visuals().clone();
    let weak = visuals.weak_text_color();
    let ink = visuals.text_color();
    let accent = theme::colors(ui.ctx()).accent;
    let painter = ui.painter_at(room);
    painter.rect_filled(
        room,
        CornerRadius::same(6),
        visuals.extreme_bg_color.gamma_multiply(0.6),
    );
    let Some((first, last)) = graph.span() else {
        painter.text(
            room.center(),
            egui::Align2::CENTER_CENTER,
            "Nothing in the sources has a date",
            font_small(ui),
            weak,
        );
        return;
    };
    let pad = ((last - first) / 40).max(DAY);
    let whole = (first - pad, last + pad);
    let (from, to) = pane.look.span.unwrap_or(whole);
    let label_w = 96.0;
    let track = Rect::from_min_max(
        pos2(room.min.x + label_w, room.min.y + 22.0),
        pos2(room.max.x - 10.0, room.max.y - 18.0),
    );
    let kinds: Vec<NodeKind> = [
        NodeKind::Photo,
        NodeKind::Note,
        NodeKind::Highlight,
        NodeKind::Pdf,
        NodeKind::Book,
        NodeKind::Event,
    ]
    .into_iter()
    .filter(|k| filter.kinds[k.index()])
    .collect();
    if kinds.is_empty() || track.width() < 40.0 {
        return;
    }
    let lane = track.height() / kinds.len() as f32;
    let x_of =
        |t: i64| track.min.x + ((t - from) as f32 / (to - from).max(1) as f32) * track.width();
    let t_of =
        |x: f32| from + (((x - track.min.x) / track.width()) as f64 * (to - from) as f64) as i64;
    // The scale.
    for (t, label) in ticks(from, to, track.width()) {
        let x = x_of(t);
        painter.line_segment(
            [pos2(x, track.min.y - 4.0), pos2(x, track.max.y)],
            Stroke::new(1.0, weak.gamma_multiply(0.18)),
        );
        painter.text(
            pos2(x + 3.0, room.min.y + 4.0),
            egui::Align2::LEFT_TOP,
            label,
            font_small(ui),
            weak,
        );
    }
    // The slice.
    if let Some((a, b)) = pane.look.slice {
        let r = Rect::from_min_max(
            pos2(x_of(a).max(track.min.x), track.min.y - 4.0),
            pos2(x_of(b).min(track.max.x), track.max.y),
        );
        if r.width() > 0.0 {
            painter.rect_filled(r, CornerRadius::same(3), accent.gamma_multiply(0.1));
            painter.rect_stroke(
                r,
                CornerRadius::same(3),
                Stroke::new(1.0, accent.gamma_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
        }
    }
    let lit: std::collections::HashSet<Id> = (around.inner.iter().map(|(id, _)| *id))
        .chain(around.outer.iter().map(|(id, _)| *id))
        .chain([center])
        .collect();
    let all_kinds = Filter {
        kinds: filter.kinds,
        from: None,
        to: None,
    };
    let dated = graph.dated(&all_kinds, from, to);
    let mut lanes_y: HashMap<NodeKind, f32> = HashMap::new();
    for (i, kind) in kinds.iter().enumerate() {
        let y = track.min.y + lane * (i as f32 + 0.5);
        lanes_y.insert(*kind, y);
        let color = pane.color(ui, *kind);
        painter.line_segment(
            [pos2(track.min.x, y), pos2(track.max.x, y)],
            Stroke::new(1.0, weak.gamma_multiply(0.12)),
        );
        painter.circle_filled(pos2(room.min.x + 12.0, y), 4.0, color);
        painter.text(
            pos2(room.min.x + 22.0, y),
            egui::Align2::LEFT_CENTER,
            kind.label(),
            font_small(ui),
            ink,
        );
    }
    // Beads: what happened at about the same place counted together.
    let mut beads: HashMap<(NodeKind, i32), (u32, Id)> = HashMap::new();
    let mut nearest: Option<(f32, Id)> = None;
    let pointer = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| track.expand(4.0).contains(*p));
    let tall = (lane * 0.36).clamp(3.0, 12.0);
    for id in &dated {
        let Some(node) = graph.node(*id) else {
            continue;
        };
        let (Some(at), Some(&y)) = (node.at, lanes_y.get(&node.kind)) else {
            continue;
        };
        let color = pane.color(ui, node.kind);
        let x = x_of(at);
        let inside = filter.shows(node);
        if node.kind == NodeKind::Event {
            let end = x_of(node.until().unwrap_or(at)).max(x + 3.0);
            let alpha = if lit.contains(id) {
                0.95
            } else if inside {
                0.4
            } else {
                0.15
            };
            let bar = Rect::from_min_max(pos2(x, y - tall * 0.6), pos2(end, y + tall * 0.6));
            painter.rect_filled(bar, CornerRadius::same(4), color.gamma_multiply(alpha));
            if end - x > 6.0 && lit.contains(id) {
                let band = Rect::from_min_max(pos2(x, track.min.y), pos2(end, track.max.y));
                painter.rect_filled(band, CornerRadius::ZERO, color.gamma_multiply(0.06));
            }
        } else {
            let entry = beads
                .entry((node.kind, (x / 3.0) as i32))
                .or_insert((0, *id));
            entry.0 += 1;
            if lit.contains(id) {
                entry.1 = *id;
            }
        }
        if let Some(p) = pointer {
            let d = (p.x - x).abs() + (p.y - y).abs() * 0.5;
            if d < 10.0 && nearest.is_none_or(|(best, _)| d < best) {
                nearest = Some((d, *id));
            }
        }
    }
    for ((kind, column), (count, id)) in &beads {
        let Some(&y) = lanes_y.get(kind) else {
            continue;
        };
        let color = pane.color(ui, *kind);
        let x = *column as f32 * 3.0 + 1.5;
        let node = graph.node(*id);
        let on = lit.contains(id);
        let inside = node.is_some_and(|n| filter.shows(n));
        let r = (2.2 + (*count as f32).log2() * 1.3).min(tall);
        let alpha = if on {
            1.0
        } else if inside {
            0.55
        } else {
            0.18
        };
        if on {
            painter.circle_filled(pos2(x, y), r + 4.0, color.gamma_multiply(0.25));
        }
        painter.circle_filled(
            pos2(x, y),
            if on { r + 1.5 } else { r },
            color.gamma_multiply(alpha),
        );
    }
    let response = ui.interact(
        room,
        ui.make_persistent_id("relations-timeline"),
        Sense::click_and_drag(),
    );
    // A drag with the first button chooses days; with another it moves
    // the timeline; the wheel zooms where the pointer is.
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = response.interact_pointer_pos()
    {
        pane.look.brush = Some(t_of(p.x));
    }
    if let (Some(start), Some(p)) = (pane.look.brush, response.interact_pointer_pos())
        && response.dragged_by(egui::PointerButton::Primary)
    {
        let now = t_of(p.x);
        let (a, b) = (start.min(now), start.max(now));
        if b - a > 3600 {
            pane.look.slice = Some((a, b));
        }
    }
    if response.drag_stopped() {
        pane.look.brush = None;
    }
    if response.dragged_by(egui::PointerButton::Secondary)
        || response.dragged_by(egui::PointerButton::Middle)
    {
        let dx = response.drag_delta().x;
        let shift = (-(dx as f64) / track.width() as f64 * (to - from) as f64) as i64;
        pane.look.span = Some((from + shift, to + shift));
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.smooth_scroll_delta.x);
        if scroll.abs() > 0.1
            && let Some(p) = pointer.or(response.hover_pos())
        {
            let pivot = t_of(p.x);
            let factor = (1.0 - scroll as f64 * 0.003).clamp(0.5, 2.0);
            let a = pivot - ((pivot - from) as f64 * factor) as i64;
            let b = pivot + ((to - pivot) as f64 * factor) as i64;
            if b - a > 3600 * 6 && b - a < (whole.1 - whole.0) * 4 {
                pane.look.span = Some((a, b));
            }
        }
    }
    if response.double_clicked() {
        pane.look.slice = None;
        pane.look.span = None;
    }
    match nearest {
        Some((_, id)) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if let Some(node) = graph.node(id) {
                response
                    .clone()
                    .on_hover_ui_at_pointer(|ui| tooltip(ui, node, graph));
                if response.clicked() {
                    pane.travel(node.key.clone());
                }
            }
        }
        None if response.hovered() => {
            painter.text(
                pos2(room.max.x - 8.0, room.max.y - 3.0),
                egui::Align2::RIGHT_BOTTOM,
                "Drag to choose days · wheel to zoom · right-drag to move · double-click for all",
                font_small(ui),
                weak.gamma_multiply(0.8),
            );
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_reads_back_with_its_sources_and_settings() {
        let pane = RelationsPane {
            sources: vec![Source {
                kind: SourceKind::Notes,
                path: PathBuf::from("/home/anna/Notes"),
                on: true,
            }],
            hidden: vec![NodeKind::Pdf],
            hues: [1, 2, 3, 4, 5, 255, 6],
            view: View::Timeline,
            inner: 40,
            ..RelationsPane::default()
        };
        let kept = ron::to_string(&crate::panes::Pane::Relations(pane.clone())).unwrap();
        let back: crate::panes::Pane = ron::from_str(&kept).unwrap();
        assert_eq!(back, crate::panes::Pane::Relations(pane));
        // A pane kept before a setting was there reads with its usual
        // value.
        let old: crate::panes::Pane = ron::from_str(r#"{"kind":"Relations"}"#).unwrap();
        assert_eq!(old, crate::panes::Pane::Relations(RelationsPane::default()));
        // Colours kept before the books were a kind: theirs is added.
        let six: crate::panes::Pane =
            ron::from_str(r#"{"kind":"Relations","hues":[1,2,3,4,5,255]}"#).unwrap();
        let crate::panes::Pane::Relations(six) = six else {
            panic!("a Relations pane")
        };
        assert_eq!(six.hues, [1, 2, 3, 4, 5, 255, HUES[6]]);
    }

    #[test]
    fn a_search_is_a_middle_with_its_place_on_the_trail() {
        let mut pane = RelationsPane::default();
        pane.travel("#sea".to_owned());
        // Each letter typed changes the search that is there.
        pane.ask("b");
        pane.ask("bo");
        assert_eq!(pane.query(), Some("bo"));
        assert_eq!(pane.look.trail, ["#sea"]);
        // From what was found and back.
        pane.travel("/notes/harbour.md".to_owned());
        assert_eq!(pane.query(), None);
        pane.back();
        assert_eq!(pane.query(), Some("bo"));
        // Emptied, what was there before is in the middle again.
        pane.ask(" ");
        assert_eq!(pane.look.center.as_deref(), Some("#sea"));
        assert!(pane.look.trail.is_empty());
        // And with nothing before, where the pane starts.
        let mut pane = RelationsPane::default();
        pane.ask("x");
        pane.ask("");
        assert_eq!(pane.look.center, None);
    }

    #[test]
    fn what_was_looked_for_is_marked_part_by_part() {
        egui::__run_test_ui(|ui| {
            let font = egui::FontId::proportional(12.0);
            let job = marked(
                ui,
                "a boat, two boats",
                font,
                Color32::WHITE,
                &[2..6, 12..17],
            );
            let parts: Vec<&str> = (job.sections.iter())
                .map(|section| &job.text[section.byte_range.start.0..section.byte_range.end.0])
                .collect();
            assert_eq!(parts, ["a ", "boat", ", two ", "boats", ""]);
        });
    }

    #[test]
    fn the_dots_lie_on_two_rings() {
        let around = rel::Around {
            inner: vec![(1, EdgeKind::Tagged), (2, EdgeKind::Links)],
            outer: vec![(3, 1.0)],
            all: 2,
        };
        let laid = lay(&around, false);
        assert_eq!(laid.len(), 4);
        assert_eq!(laid[0], ((0.0, 0.0), 0));
        assert!((laid[1].0.1 + 0.62).abs() < 1e-5, "the first is at the top");
        assert_eq!(laid[3].1, 2);
    }

    #[test]
    fn the_scale_steps_by_months_over_a_year() {
        let from = rel::day_of("2026-01-01").unwrap();
        let to = rel::day_of("2026-12-31").unwrap();
        let ticks = ticks(from, to, 1200.0);
        assert!(ticks.iter().any(|(_, label)| label == "Jun 2026"));
        assert!(ticks.len() >= 6 && ticks.len() <= 12);
    }
}
