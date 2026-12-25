//! The Space pane: a picture of what takes the room in a folder.
//!
//! It shows the folder of the Files pane it goes by, as the Parent and
//! Preview panes do, and can be locked to one Files pane. What it draws
//! comes from the table of names (`ffss_core::index::Index::used`), so
//! the disk is not read for it, and the picture changes as the table is
//! kept in step with the disk.
//!
//! There are three pictures of the same folder ([`Chart`]):
//!
//! - **Rings.** The folder is the disc in the middle. Round it lie its
//!   folders and files, each an arc as wide as its share of the room,
//!   and round each folder what is in it, ring after ring.
//! - **Boxes.** The folder is the whole rectangle. Each part is a box as
//!   large as its share, and a folder's box holds the boxes of what is
//!   in it.
//! - **Bars.** A list of what is in the folder, the largest first, each
//!   with a bar as long as its size beside the largest.
//!
//! A click on a folder looks inside it, here in the pane; a click on the
//! middle of the rings, or Up, goes back out. A click on a file shows it
//! in the Files pane, and Show in Files sends that pane to the folder
//! that was gone into here. When the Files pane shows another folder,
//! the pane shows that one.
//!
//! A pane that is locked to a Files pane and that pane always show the
//! same folder: a click on a folder here, or Up, takes the Files pane
//! there, and this pane follows it.
//!
//! Where the parts lie ([`rings`], [`boxes`]) is worked out apart from
//! drawing them, so that it is tested without a window.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_tiles::TileId;
use ffss_core::index::{Used, What};
use ffss_core::{places, size};
use ffss_ui::shell::Head;
use ffss_ui::{fonts, theme};
use serde::{Deserialize, Serialize};

use crate::panes::{Link, folder_name, link_button};
use crate::state::{Action, AppState};

/// Which picture of a folder a Space pane draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Chart {
    #[default]
    Rings,
    Boxes,
    Bars,
}

impl Chart {
    pub const ALL: [Chart; 3] = [Chart::Rings, Chart::Boxes, Chart::Bars];

    /// What its button is called.
    pub fn label(self) -> &'static str {
        match self {
            Chart::Rings => "Rings",
            Chart::Boxes => "Boxes",
            Chart::Bars => "Bars",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Chart::Rings => {
                "The folder in the middle, and round it what is in it, ring after ring: \
                 each arc is as wide as its share of the room"
            }
            Chart::Boxes => {
                "A box for each folder and file, as large as its share of the room. \
                 A folder's box holds the boxes of what is in it"
            }
            Chart::Bars => "A list of what is in the folder, the largest first",
        }
    }
}

/// What a Space pane goes by and how it draws.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SpacePane {
    /// Which Files pane it shows the folder of.
    #[serde(flatten)]
    pub link: Link,
    #[serde(default)]
    pub chart: Chart,
    /// The folder it shows, when that is another than the folder of the
    /// Files pane: one that was gone into, or out to, here.
    #[serde(skip)]
    pub at: Option<PathBuf>,
    /// The folder the Files pane showed when it was last looked at: when
    /// that pane shows another, this one follows it again.
    #[serde(skip)]
    from: Option<PathBuf>,
    /// The parts of the folder, as the table had them.
    #[serde(skip)]
    found: Option<Arc<Found>>,
}

/// The parts of a folder, and when they were asked for.
#[derive(Debug, PartialEq)]
struct Found {
    dir: PathBuf,
    /// Which tables it is from: see `Names::stamp`.
    stamp: u64,
    /// None when the folder is not in the table.
    used: Option<Used>,
}

/// How many folders down the parts of a folder are asked for.
const DEEP: usize = 5;

/// The smallest share of the folder that is a part of its own: what is
/// smaller is too small to point at in a pane.
const LEAST: f64 = 1.0 / 2000.0;

/// What a piece of a picture stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Of<'a> {
    /// A folder or a file, or the small things the table put together.
    Part(&'a Used),
    /// Parts that are each too small to draw, put together: how many
    /// things they are, and their bytes.
    Small { count: u32, size: u64 },
}

impl Of<'_> {
    pub fn size(self) -> u64 {
        match self {
            Of::Part(part) => part.size,
            Of::Small { size, .. } => size,
        }
    }

    fn is_folder(self) -> bool {
        matches!(self, Of::Part(part) if part.is_folder())
    }

    /// How many small things it stands for, when it is no folder or file
    /// of its own.
    fn small(self) -> Option<u32> {
        match self {
            Of::Small { count, .. } => Some(count),
            Of::Part(part) => match part.what {
                What::Small(count) => Some(count),
                _ => None,
            },
        }
    }

    /// What it is called where it is drawn.
    pub fn name(self) -> String {
        match (self.small(), self) {
            (Some(1), _) => "1 small thing".to_owned(),
            (Some(count), _) => format!("{} small things", size::thousands(u64::from(count))),
            (None, Of::Part(part)) => part.name.to_string_lossy().into_owned(),
            (None, Of::Small { .. }) => String::new(),
        }
    }

    /// What it is called for someone who does not see it: its name and
    /// how large it is.
    pub fn label(self) -> String {
        format!("{}, {}", self.name(), size::human(self.size()))
    }
}

/// Where a piece lies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lies {
    /// On a ring, between two places on it. A place is a part of a whole
    /// turn, from 0 at the top and clockwise to 1.
    Arc {
        from: f32,
        to: f32,
    },
    Box(Rect),
}

/// One piece of a picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece<'a> {
    pub of: Of<'a>,
    /// How far down it is: 1 for what is in the folder that is shown.
    pub level: usize,
    /// The piece of the folder it is in. None for what is in the folder
    /// that is shown.
    pub above: Option<usize>,
    /// Which of the parts of the folder that is shown it is, or is
    /// under: they are told apart by their colours.
    pub top: usize,
    pub lies: Lies,
    /// Whether the pieces of what is in it are drawn too.
    pub open: bool,
}

/// The parts of `part` that get a piece of their own, each with the
/// share of `part` it takes, and last the rest of them as one. `fits`
/// says whether a share is large enough to draw.
fn shares<'a>(part: &'a Used, fits: impl Fn(f64) -> bool) -> Vec<(Of<'a>, f64)> {
    let whole = part.size.max(1) as f64;
    let mut shares = Vec::with_capacity(part.inside.len());
    let (mut count, mut bytes) = (0u32, 0u64);
    for inside in &part.inside {
        let share = inside.size as f64 / whole;
        match inside.what {
            What::Small(n) => (count, bytes) = (count + n, bytes + inside.size),
            _ if !fits(share) => (count, bytes) = (count + 1, bytes + inside.size),
            _ => shares.push((Of::Part(inside), share)),
        }
    }
    let share = bytes as f64 / whole;
    if count > 0 && fits(share) {
        let small = Of::Small { count, size: bytes };
        shares.push((small, share));
    }
    shares
}

/// Where the parts of `used` lie on rings, `deep` rings out. An arc
/// narrower than `finest` of a turn is not drawn on its own: the narrow
/// ones of a folder are one arc at its end.
pub fn rings(used: &Used, deep: usize, finest: f32) -> Vec<Piece<'_>> {
    fn ring<'a>(
        pieces: &mut Vec<Piece<'a>>,
        part: &'a Used,
        above: Option<usize>,
        (from, to): (f32, f32),
        (deep, finest): (usize, f32),
    ) {
        let level = above.map_or(1, |above| pieces[above].level + 1);
        let sweep = f64::from(to - from);
        let mut at = from;
        for (of, share) in shares(part, |share| share * sweep >= f64::from(finest)) {
            let end = (at + (share * sweep) as f32).min(to);
            let index = pieces.len();
            let open =
                matches!(of, Of::Part(p) if p.is_folder() && !p.inside.is_empty()) && level < deep;
            let top = above.map_or(index, |above| pieces[above].top);
            pieces.push(Piece {
                of,
                level,
                above,
                top,
                lies: Lies::Arc { from: at, to: end },
                open,
            });
            if let (true, Of::Part(folder)) = (open, of) {
                ring(pieces, folder, Some(index), (at, end), (deep, finest));
            }
            at = end;
        }
    }
    let mut pieces = Vec::new();
    ring(&mut pieces, used, None, (0.0, 1.0), (deep, finest));
    number_tops(&mut pieces);
    pieces
}

/// Counts the parts of the folder that is shown from 0, where the pieces
/// said which piece they are under.
fn number_tops(pieces: &mut [Piece<'_>]) {
    let mut tops = Vec::new();
    for piece in pieces.iter_mut() {
        let number = match tops.iter().position(|top| *top == piece.top) {
            Some(number) => number,
            None => {
                tops.push(piece.top);
                tops.len() - 1
            }
        };
        piece.top = number;
    }
}

/// The rectangles that areas of the sizes `shares` take in `room`, which
/// they fill: laid out in rows along the shorter side, each row with as
/// many of them as keeps them nearest to squares. The largest come first
/// in `shares`.
fn squares(shares: &[f64], room: Rect) -> Vec<Rect> {
    let whole: f64 = shares.iter().sum();
    let mut out = Vec::with_capacity(shares.len());
    if whole <= 0.0 || room.width() <= 0.0 || room.height() <= 0.0 {
        out.resize(
            shares.len(),
            Rect::from_min_size(room.min, egui::Vec2::ZERO),
        );
        return out;
    }
    // Each share as the points it covers.
    let scale = f64::from(room.width()) * f64::from(room.height()) / whole;
    let areas: Vec<f64> = shares.iter().map(|share| share * scale).collect();
    let mut free = room;
    let mut first = 0;
    while first < areas.len() {
        let short = f64::from(free.width().min(free.height())).max(1e-6);
        // How far from a square the worst of a row is, with the areas
        // from `first` up to `last` in it.
        let worst = |last: usize, sum: f64| {
            let (largest, smallest) = (areas[first], areas[last].max(1e-9));
            let side = short * short;
            (side * largest / (sum * sum)).max(sum * sum / (side * smallest))
        };
        let mut sum = areas[first];
        let mut end = first + 1;
        while end < areas.len() && worst(end, sum + areas[end]) <= worst(end - 1, sum) {
            sum += areas[end];
            end += 1;
        }
        // The row lies along the shorter side, and is as thick as its
        // areas need.
        let thick = (sum / short) as f32;
        let wide = free.width() >= free.height();
        let mut along = 0.0;
        for area in &areas[first..end] {
            let long = (*area / f64::from(thick.max(1e-6))) as f32;
            out.push(match wide {
                true => Rect::from_min_size(free.min + vec2(0.0, along), vec2(thick, long)),
                false => Rect::from_min_size(free.min + vec2(along, 0.0), vec2(long, thick)),
            });
            along += long;
        }
        match wide {
            true => free.min.x = (free.min.x + thick).min(free.max.x),
            false => free.min.y = (free.min.y + thick).min(free.max.y),
        }
        first = end;
    }
    out
}

/// How a box is drawn, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Boxes {
    /// How many folders down boxes are drawn.
    pub deep: usize,
    /// The height of the line over a folder's boxes that has its name.
    pub head: f32,
    /// The shortest side of a box that is drawn.
    pub finest: f32,
}

/// The gap between the edge of a folder's box and the boxes in it.
const BOX_PAD: f32 = 2.0;

/// Where the parts of `used` lie as boxes in `room`. A folder's box has
/// a line with its name and under it the boxes of what is in it, while
/// there is room for those.
pub fn boxes(used: &Used, room: Rect, how: Boxes) -> Vec<Piece<'_>> {
    fn fill<'a>(
        pieces: &mut Vec<Piece<'a>>,
        part: &'a Used,
        above: Option<usize>,
        room: Rect,
        how: Boxes,
    ) {
        let level = above.map_or(1, |above| pieces[above].level + 1);
        // A share is a box when a square of it has the shortest side.
        let area = f64::from(room.width()) * f64::from(room.height());
        let least = f64::from(how.finest * how.finest);
        let parts = shares(part, |share| share * area >= least);
        let sizes: Vec<f64> = parts.iter().map(|(_, share)| *share).collect();
        for ((of, _), lies) in parts.into_iter().zip(squares(&sizes, room)) {
            let index = pieces.len();
            // What is in a folder lies under the line with its name.
            let inner = Rect::from_min_max(
                lies.min + vec2(BOX_PAD, how.head),
                lies.max - vec2(BOX_PAD, BOX_PAD),
            );
            let open = matches!(of, Of::Part(p) if p.is_folder() && !p.inside.is_empty())
                && level < how.deep
                && inner.width() >= 3.0 * how.finest
                && inner.height() >= 2.0 * how.finest;
            let top = above.map_or(index, |above| pieces[above].top);
            pieces.push(Piece {
                of,
                level,
                above,
                top,
                lies: Lies::Box(lies),
                open,
            });
            if let (true, Of::Part(folder)) = (open, of) {
                fill(pieces, folder, Some(index), inner, how);
            }
        }
    }
    let mut pieces = Vec::new();
    fill(&mut pieces, used, None, room, how);
    number_tops(&mut pieces);
    pieces
}

/// Where a piece is on the disk, when it is a folder or a file: the
/// names of the pieces above it and its own, under `dir`.
pub fn path_of(pieces: &[Piece<'_>], index: usize, dir: &Path) -> Option<PathBuf> {
    let mut names = Vec::new();
    let mut at = Some(index);
    while let Some(piece) = at.and_then(|at| pieces.get(at)) {
        match piece.of {
            Of::Part(part) if !matches!(part.what, What::Small(_)) => names.push(&part.name),
            _ => return None,
        }
        at = piece.above;
    }
    let mut path = dir.to_owned();
    path.extend(names.into_iter().rev());
    Some(path)
}

/// The rings as they lie in a pane: the disc of the folder in the
/// middle, and the rings round it, all as thick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    pub centre: Pos2,
    /// How far the disc in the middle reaches.
    pub hole: f32,
    /// How thick a ring is.
    pub ring: f32,
}

/// What of the rings a place in the pane is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum On {
    Centre,
    /// A ring, counted from 1, and how far round it.
    Ring(usize, f32),
}

impl Wheel {
    /// The rings in `room`, with as many rings as `levels`.
    pub fn new(room: Rect, levels: usize) -> Wheel {
        let reach = (room.width().min(room.height()) / 2.0 - 4.0).max(1.0);
        // The disc is as wide as two rings, but never the most of it.
        let levels = levels.max(1) as f32;
        let ring = reach / (levels + 1.6);
        Wheel {
            centre: room.center(),
            hole: reach - ring * levels,
            ring,
        }
    }

    /// From where to where a ring reaches, from the middle.
    fn reach(&self, level: usize) -> (f32, f32) {
        let inner = self.hole + self.ring * (level as f32 - 1.0);
        (inner, inner + self.ring)
    }

    /// The place that is `turn` round and `out` from the middle.
    pub fn point(&self, turn: f32, out: f32) -> Pos2 {
        let angle = (turn - 0.25) * std::f32::consts::TAU;
        self.centre + out * vec2(angle.cos(), angle.sin())
    }

    pub fn on(&self, at: Pos2) -> On {
        let from = at - self.centre;
        let out = from.length();
        if out < self.hole {
            return On::Centre;
        }
        let turn = (from.y.atan2(from.x) / std::f32::consts::TAU + 0.25).rem_euclid(1.0);
        On::Ring(((out - self.hole) / self.ring) as usize + 1, turn)
    }

    /// Whether `at` is on the arc of ring `level` between `from` and
    /// `to`, and at least `edge` points inside its edges.
    fn holds(&self, level: usize, (from, to): (f32, f32), at: Pos2, edge: f32) -> bool {
        let (inner, outer) = self.reach(level);
        let offset = at - self.centre;
        let out = offset.length();
        if out < inner + edge || out > outer - edge {
            return false;
        }
        if to - from >= 1.0 {
            return true;
        }
        let turn = (offset.y.atan2(offset.x) / std::f32::consts::TAU + 0.25).rem_euclid(1.0);
        // As far from the middle of the arc as half of it reaches, less
        // the edge.
        let middle = (from + to) / 2.0;
        let away = ((turn - middle + 0.5).rem_euclid(1.0) - 0.5).abs();
        away * std::f32::consts::TAU * out <= (to - from) / 2.0 * std::f32::consts::TAU * out - edge
    }
}

/// The piece that the place `at` is on.
fn piece_at(pieces: &[Piece<'_>], wheel: Option<&Wheel>, at: Pos2) -> Option<usize> {
    match wheel.map(|wheel| wheel.on(at)) {
        Some(On::Centre) => None,
        Some(On::Ring(level, turn)) => pieces.iter().position(|piece| {
            piece.level == level
                && matches!(piece.lies, Lies::Arc { from, to } if from <= turn && turn < to)
        }),
        // The box furthest down that holds it: a folder's own box is
        // under those of what is in it.
        None => pieces
            .iter()
            .rposition(|piece| matches!(piece.lies, Lies::Box(rect) if rect.contains(at))),
    }
}

/// A share as it is read: `12%`, `4.5%`, `<0.1%`.
pub fn percent(share: f64) -> String {
    match share * 100.0 {
        p if p >= 10.0 => format!("{p:.0}%"),
        p if p >= 0.1 => format!("{p:.1}%"),
        p if p > 0.0 => "<0.1%".to_owned(),
        _ => "0%".to_owned(),
    }
}

/// `a` with the share `t` of `b` mixed in.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgb(part(a.r(), b.r()), part(a.g(), b.g()), part(a.b(), b.b()))
}

/// How light a colour looks, from 0 to 1.
fn light(c: Color32) -> f32 {
    (0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())) / 255.0
}

/// The colours of the theme that the parts of a folder are told apart
/// by: those a terminal names, the black and the white left out.
const HUES: [usize; 12] = [4, 2, 3, 5, 6, 1, 12, 10, 11, 13, 14, 9];

/// The colour of a piece: that of the part of the shown folder it is
/// under, paler the further down it is, and paler still for a file.
/// Small things have no colour of their own.
fn tint(ui: &Ui, piece: &Piece<'_>) -> Color32 {
    let panel = ui.visuals().panel_fill;
    if piece.of.small().is_some() {
        return mix(ui.visuals().weak_text_color(), panel, 0.6);
    }
    let hue = theme::colors(ui.ctx()).terminal[HUES[piece.top % HUES.len()]];
    let down = (piece.level - 1).min(4) as f32;
    let pale = match piece.of.is_folder() {
        true => 0.12 + 0.11 * down,
        false => 0.34 + 0.09 * down,
    };
    mix(hue, panel, pale)
}

/// The colour of text on `fill`: of the text or of the pane, whichever
/// is told from it better.
fn text_on(ui: &Ui, fill: Color32) -> Color32 {
    let (text, panel) = (ui.visuals().strong_text_color(), ui.visuals().panel_fill);
    match (light(text) - light(fill)).abs() >= (light(panel) - light(fill)).abs() {
        true => text,
        false => panel,
    }
}

/// `text` on one line that is no wider than `width`: cut short with an
/// ellipsis where it is longer.
fn one_line(ui: &Ui, text: &str, width: f32, color: Color32) -> Arc<egui::Galley> {
    let font = fonts::list_font(ui.style());
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.fonts_mut(|f| f.layout_job(job))
}

/// What a click in a picture asked for.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    /// Look inside a folder, here.
    Into(PathBuf),
    /// Show the folder that this one is in.
    Out,
    /// Show a folder, or a file in its folder, in the Files pane.
    InFiles(PathBuf, bool),
    NewPane(PathBuf),
}

impl Asked {
    /// What a click on the folder or file at `path` asks for: to look
    /// inside a folder, and to see a file where it is.
    fn click(path: PathBuf, folder: bool) -> Asked {
        let path = opened(&path);
        match folder {
            true => Asked::Into(path),
            false => Asked::InFiles(path, false),
        }
    }
}

/// Where this program opens what the picture names `path`. The picture
/// joins names to the folder it shows, and in a Flatpak `/var` is then
/// the sandbox's: the system's, which the table has, is elsewhere (see
/// `ffss_core::host::shown_at`).
fn opened(path: &Path) -> PathBuf {
    ffss_core::host::shown_at(&ffss_core::host::system_of(path))
}

/// What the menu of a piece offers for the folder or file at `path`.
fn menu(ui: &mut Ui, path: &Path, folder: bool, asked: &mut Option<Asked>) {
    let path = &opened(path);
    if folder && ui.button("Look inside").clicked() {
        *asked = Some(Asked::Into(path.to_owned()));
    }
    if ui.button("Show in the Files pane").clicked() {
        *asked = Some(Asked::InFiles(path.to_owned(), folder));
    }
    if folder && ui.button("Open in a new pane").clicked() {
        *asked = Some(Asked::NewPane(path.to_owned()));
    }
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(path.display().to_string());
    }
}

/// What is said of a piece under the pointer.
fn about(ui: &mut Ui, of: Of<'_>, whole: &Used) {
    ui.label(RichText::new(of.name()).strong());
    let bytes = of.size();
    ui.label(match bytes < 1024 {
        true => size::human(bytes),
        false => format!("{} ({} B)", size::human(bytes), size::thousands(bytes)),
    });
    let share = bytes as f64 / whole.size.max(1) as f64;
    ui.label(format!("{} of what is shown", percent(share)));
    match of {
        Of::Part(Used {
            what: What::Folder(entries),
            ..
        }) => {
            ui.weak(match entries {
                1 => "1 entry in it".to_owned(),
                n => format!("{} entries in it", size::thousands(u64::from(*n))),
            });
            ui.weak("Click to look inside");
        }
        Of::Part(Used {
            what: What::File, ..
        }) => {
            ui.weak("Click to show it in the Files pane");
        }
        _ => {
            ui.weak("Folders and files that are each too small to draw");
        }
    }
}

/// An arc of a ring, filled, with a line round it.
fn paint_arc(
    painter: &egui::Painter,
    wheel: &Wheel,
    level: usize,
    (from, to): (f32, f32),
    fill: Option<Color32>,
    edge: Stroke,
) {
    let (inner, outer) = wheel.reach(level);
    let sweep = (to - from) * std::f32::consts::TAU;
    // A corner for every few points of the outer edge.
    let steps = ((sweep * outer / 4.0).ceil() as usize).clamp(1, 360);
    let place =
        |step: usize, out: f32| wheel.point(from + (to - from) * step as f32 / steps as f32, out);
    if let Some(fill) = fill {
        let mut mesh = egui::Mesh::default();
        for step in 0..=steps {
            mesh.colored_vertex(place(step, inner), fill);
            mesh.colored_vertex(place(step, outer), fill);
        }
        for step in 0..steps as u32 {
            let at = 2 * step;
            mesh.add_triangle(at, at + 1, at + 2);
            mesh.add_triangle(at + 1, at + 3, at + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    let mut round: Vec<Pos2> = (0..=steps).map(|step| place(step, outer)).collect();
    round.extend((0..=steps).rev().map(|step| place(step, inner)));
    painter.add(egui::Shape::closed_line(round, edge));
}

/// The name of a piece of a ring, drawn on it level where it has the
/// room. Returns where it was drawn.
fn label_arc(
    ui: &Ui,
    painter: &egui::Painter,
    wheel: &Wheel,
    piece: &Piece<'_>,
    fill: Color32,
) -> Option<Rect> {
    let Lies::Arc { from, to } = piece.lies else {
        return None;
    };
    let (inner, outer) = wheel.reach(piece.level);
    let middle = wheel.point((from + to) / 2.0, (inner + outer) / 2.0);
    let color = text_on(ui, fill);
    let whole = one_line(ui, &piece.of.name(), f32::INFINITY, color);
    let high = whole.size().y;
    // A line of text of this width has room when its corners and the
    // middles of its long sides are on the arc.
    let fits = |width: f32| {
        let half = vec2(width / 2.0, high / 2.0);
        [
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 1.0),
            (0.0, -1.0),
            (0.0, 1.0),
        ]
        .iter()
        .all(|(x, y)| wheel.holds(piece.level, (from, to), middle + half * vec2(*x, *y), 2.0))
    };
    // No shorter than a few letters: less says nothing.
    let least = (2.5 * high).min(whole.size().x);
    if !fits(least) {
        return None;
    }
    let galley = match fits(whole.size().x) {
        true => whole,
        false => {
            // The widest that has room, found by halving.
            let (mut narrow, mut wide) = (least, whole.size().x);
            for _ in 0..6 {
                let between = (narrow + wide) / 2.0;
                match fits(between) {
                    true => narrow = between,
                    false => wide = between,
                }
            }
            one_line(ui, &piece.of.name(), narrow, color)
        }
    };
    let rect = Rect::from_center_size(middle, galley.size());
    painter.galley(rect.min, galley, color);
    Some(rect)
}

/// The name of a box, and under it its size where there is room.
/// Returns where the name was drawn.
fn label_box(
    ui: &Ui,
    painter: &egui::Painter,
    piece: &Piece<'_>,
    rect: Rect,
    fill: Color32,
) -> Option<Rect> {
    let color = text_on(ui, fill);
    let room = rect.shrink2(vec2(4.0, 1.0));
    let font = fonts::list_font(ui.style());
    let high = ui.fonts_mut(|f| f.row_height(&font));
    if room.width() < 2.5 * high || room.height() < high {
        return None;
    }
    let name = piece.of.name();
    let large = size::human(piece.of.size());
    // A folder with its boxes under it says both on its one line.
    let two = !piece.open && room.height() >= 2.0 * high + 2.0;
    let text = match piece.open {
        true => format!("{name} · {large}"),
        false => name,
    };
    let galley = one_line(ui, &text, room.width(), color);
    let at = Rect::from_min_size(room.min, galley.size());
    painter.galley(at.min, galley, color);
    if two {
        let galley = one_line(ui, &large, room.width(), color);
        painter.galley(
            room.min + vec2(0.0, high),
            galley,
            color.gamma_multiply(0.8),
        );
    }
    Some(at)
}

/// The rings or the boxes of `used`, which is the folder `dir`, in the
/// room that is left. `out` says whether there is a folder to go out to.
fn picture(
    ui: &mut Ui,
    own: TileId,
    chart: Chart,
    used: &Used,
    dir: &Path,
    out: bool,
) -> Option<Asked> {
    let (room, _) = ui.allocate_exact_size(
        ui.available_size().max(egui::Vec2::splat(1.0)),
        Sense::hover(),
    );
    if room.width() < 40.0 || room.height() < 40.0 {
        return None;
    }
    let font = fonts::list_font(ui.style());
    let high = ui.fonts_mut(|f| f.row_height(&font));
    let (pieces, wheel) = match chart {
        Chart::Rings => {
            // An arc is drawn when it is a few points wide at the edge.
            let reach = room.width().min(room.height()) / 2.0;
            let finest = 3.0 / (std::f32::consts::TAU * reach.max(1.0));
            let pieces = rings(used, DEEP, finest);
            let levels = pieces.iter().map(|piece| piece.level).max().unwrap_or(1);
            (pieces, Some(Wheel::new(room, levels)))
        }
        _ => {
            let how = Boxes {
                deep: DEEP,
                head: high + 3.0,
                finest: 5.0,
            };
            (boxes(used, room, how), None)
        }
    };
    let wheel = wheel.as_ref();
    let pointer = (ui.input(|i| i.pointer.hover_pos()))
        .filter(|at| room.contains(*at) && ui.rect_contains_pointer(room));
    let under = pointer.and_then(|at| piece_at(&pieces, wheel, at));
    let middle = wheel.is_some_and(|wheel| pointer.is_some_and(|at| wheel.on(at) == On::Centre));
    let painter = ui.painter_at(room);
    let panel = ui.visuals().panel_fill;
    let edge = Stroke::new(1.0, panel);
    // Where each name is drawn: a name that shows can also be clicked
    // by someone who does not point.
    let mut named: Vec<(usize, Rect)> = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let mut fill = tint(ui, piece);
        if under == Some(index) {
            fill = mix(fill, text_on(ui, fill), 0.22);
        }
        let drawn = match (piece.lies, wheel) {
            (Lies::Arc { from, to }, Some(wheel)) => {
                paint_arc(&painter, wheel, piece.level, (from, to), Some(fill), edge);
                label_arc(ui, &painter, wheel, piece, fill)
            }
            (Lies::Box(rect), _) => {
                painter.rect_filled(rect, 2.0, fill);
                painter.rect_stroke(rect, 2.0, edge, egui::StrokeKind::Inside);
                // The name of a folder is on the line over its boxes.
                let line = match piece.open {
                    true => Rect::from_min_size(rect.min, vec2(rect.width(), high + 3.0)),
                    false => rect,
                };
                label_box(ui, &painter, piece, line, fill)
            }
            _ => None,
        };
        // What is in the folder that is shown is named to someone who
        // does not see it, with a name drawn or without.
        let seat = match (drawn, piece.lies, wheel) {
            (Some(rect), ..) => Some(rect),
            (None, Lies::Arc { from, to }, Some(wheel)) if piece.level == 1 => {
                let (inner, outer) = wheel.reach(1);
                let at = wheel.point((from + to) / 2.0, (inner + outer) / 2.0);
                Some(Rect::from_center_size(at, egui::Vec2::splat(2.0)))
            }
            (None, Lies::Box(rect), _) if piece.level == 1 && !piece.open => Some(rect),
            _ => None,
        };
        named.extend(seat.map(|rect| (index, rect)));
    }
    // The piece under the pointer has a line round it, over the others.
    let accent = Stroke::new(2.0, theme::colors(ui.ctx()).accent);
    if let Some(piece) = under.map(|under| &pieces[under]) {
        match (piece.lies, wheel) {
            (Lies::Arc { from, to }, Some(wheel)) => {
                paint_arc(&painter, wheel, piece.level, (from, to), None, accent)
            }
            (Lies::Box(rect), _) => {
                painter.rect_stroke(rect, 2.0, accent, egui::StrokeKind::Inside);
            }
            _ => {}
        }
    }
    if let Some(wheel) = wheel {
        // The disc of the folder itself: its name and how large it is.
        let lit = middle && out;
        let fill = match lit {
            true => ui.visuals().widgets.hovered.bg_fill,
            false => ui.visuals().faint_bg_color,
        };
        painter.circle_filled(wheel.centre, wheel.hole - 1.0, fill);
        if lit {
            painter.circle_stroke(wheel.centre, wheel.hole - 2.0, accent);
        }
        let color = ui.visuals().strong_text_color();
        let width = wheel.hole * 1.7;
        let name = one_line(ui, &folder_name(dir), width, color);
        let large = one_line(
            ui,
            &size::human(used.size),
            width,
            ui.visuals().text_color(),
        );
        if wheel.hole > 1.5 * high {
            let at = wheel.centre - vec2(name.size().x / 2.0, name.size().y);
            painter.galley(at, name, color);
            let at = wheel.centre - vec2(large.size().x / 2.0, 0.0);
            painter.galley(at, large, color);
        }
    }
    let mut asked = None;
    let id = egui::Id::unique(("space-picture", own));
    // Each name that shows is a thing of its own for a screen reader and
    // for the keys. They lie under the picture, which has the pointer.
    for (index, rect) in named {
        let piece = &pieces[index];
        let r = ui.interact(rect, id.with(("piece", index)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, piece.of.label()));
        if r.clicked()
            && let Some(path) = path_of(&pieces, index, dir)
        {
            asked = Some(Asked::click(path, piece.of.is_folder()));
        }
    }
    let response = ui.interact(room, id, Sense::click());
    let target = under.and_then(|under| {
        let folder = pieces[under].of.is_folder();
        Some((path_of(&pieces, under, dir)?, folder))
    });
    if response.clicked() {
        asked = match &target {
            Some((path, folder)) => Some(Asked::click(path.clone(), *folder)),
            None if middle && out => Some(Asked::Out),
            None => None,
        };
    }
    // The menu is of what the pointer was on when it was asked for.
    let menu_id = id.with("menu");
    if response.secondary_clicked() {
        let of = target.clone().unwrap_or_else(|| (dir.to_owned(), true));
        ui.data_mut(|d| d.insert_temp(menu_id, of));
    }
    response.context_menu(|ui| {
        if let Some((path, folder)) = ui.data(|d| d.get_temp::<(PathBuf, bool)>(menu_id)) {
            menu(ui, &path, folder, &mut asked);
        }
    });
    if let Some(piece) = under.map(|under| &pieces[under]) {
        response.on_hover_ui_at_pointer(|ui| about(ui, piece.of, used));
    } else if middle && out {
        response.on_hover_text_at_pointer("Click to show the folder this one is in");
    }
    asked
}

/// The list of what is in `used`, which is the folder `dir`: the largest
/// first, each with a bar as long as its share.
fn bars(ui: &mut Ui, used: &Used, dir: &Path) -> Option<Asked> {
    let mut asked = None;
    let font = fonts::list_font(ui.style());
    let high = ui.fonts_mut(|f| f.row_height(&font)) + 6.0;
    let parts = shares(used, |_| true);
    let largest = (parts.iter().map(|(_, share)| *share))
        .fold(0.0, f64::max)
        .max(1e-12);
    let pieces: Vec<Piece<'_>> = (parts.iter().enumerate())
        .map(|(index, (of, _))| Piece {
            of: *of,
            level: 1,
            above: None,
            top: index,
            lies: Lies::Box(Rect::NOTHING),
            open: false,
        })
        .collect();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, high, pieces.len(), |ui, rows| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for index in rows {
                let (piece, share) = (&pieces[index], parts[index].1);
                let (row, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::click());
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, piece.of.label())
                });
                let painter = ui.painter_at(row);
                let room = row.shrink2(vec2(0.0, 1.0));
                if r.hovered() || r.has_focus() {
                    painter.rect_filled(room, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
                }
                // The largest has the whole width, the others their
                // length beside it.
                let long = (share / largest) as f32;
                let bar = Rect::from_min_size(
                    room.min,
                    vec2((room.width() * long).max(1.0), room.height()),
                );
                // Pale, so that the text over it reads the same on the
                // bar and beside it.
                let fill = mix(tint(ui, piece), ui.visuals().panel_fill, 0.45);
                painter.rect_filled(bar, 2.0, fill);
                let color = ui.visuals().text_color();
                let about = format!("{} · {}", size::human(piece.of.size()), percent(share));
                let about = one_line(ui, &about, room.width() / 2.0, color);
                let icon = match piece.of {
                    Of::Part(Used {
                        what: What::Folder(_),
                        ..
                    }) => "📁 ",
                    Of::Part(Used {
                        what: What::File, ..
                    }) => "📄 ",
                    _ => "",
                };
                let width = room.width() - about.size().x - 16.0;
                let name = format!("{icon}{}", piece.of.name());
                let name = one_line(ui, &name, width.max(0.0), ui.visuals().strong_text_color());
                let down = (room.height() - name.size().y) / 2.0;
                painter.galley(room.min + vec2(4.0, down), name, color);
                let at = pos2(room.max.x - about.size().x - 4.0, room.min.y + down);
                painter.galley(at, about, color);
                let target =
                    (path_of(&pieces, index, dir)).map(|path| (path, piece.of.is_folder()));
                if let Some((path, folder)) = &target {
                    if r.clicked() {
                        asked = Some(Asked::click(path.clone(), *folder));
                    }
                    r.context_menu(|ui| menu(ui, path, *folder, &mut asked));
                }
                r.on_hover_ui_at_pointer(|ui| self::about(ui, piece.of, used));
            }
        });
    asked
}

/// Says why the sizes under `dir` are not known, and offers to read
/// the disks where that helps.
fn not_known(ui: &mut Ui, dir: &Path, state: &mut AppState) {
    if let Some(read) = state.names.reading() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(format!(
                "Reading the names of your files: {} so far…",
                size::thousands(read)
            ));
        });
        return;
    }
    if ffss_core::remote::is_inside(dir) {
        ui.weak(format!(
            "{} is on another machine. The sizes of folders there are not read: \
             that can take hours.",
            dir.display()
        ));
        return;
    }
    state.look_for_disks();
    if state.names.tables().is_empty() {
        ui.weak("The names of your files were not read, so the sizes of folders are not known.");
        return;
    }
    let roots: Vec<String> = (state.names.tables().iter())
        .map(|table| table.root().display().to_string())
        .collect();
    ui.weak(format!(
        "The sizes under {} are not known: only what is under {} was read.",
        dir.display(),
        roots.join(" and ")
    ));
    if ui
        .button("Read all disks")
        .on_hover_text(
            "Reads the names and sizes of everything on the disks of this machine. \
             The first time takes a while",
        )
        .clicked()
    {
        state.read_names_of_all_disks();
    }
}

/// Whether nothing is at `path` any more, as far as its disk says so at
/// once.
fn gone(path: &Path) -> bool {
    let path = path.to_owned();
    crate::state::soon(move || !ffss_core::archive::exists(&path)).unwrap_or(false)
}

/// Shows the folder `to` in the pane. A pane locked to a Files pane and
/// that pane show one folder, so it is that pane that goes there, and
/// this one follows it. A pane that is not locked looks on its own.
fn look(
    pane: &mut SpacePane,
    state: &mut AppState,
    shows: &crate::state::Shows,
    to: Option<PathBuf>,
) {
    let Some(to) = to else {
        return;
    };
    match shows.tile {
        None => pane.at = Some(to),
        // The table can be behind the disk: only what is still there is
        // gone to.
        Some(_) if gone(&to) => state.info(format!(
            "{} is not there any more. Read the folders again (Ctrl+R) to see what is there now",
            to.display()
        )),
        Some(tile) => state.request(Action::Go {
            tile: Some(tile),
            to,
        }),
    }
}

/// The Space pane: see the module.
pub fn ui(mut head: Head<'_>, own: TileId, pane: &mut SpacePane, state: &mut AppState) {
    let shows = state.shown_to(pane.link);
    // The Files pane shows another folder: so does this pane.
    if pane.from != shows.dir {
        pane.at = None;
        pane.from = shows.dir.clone();
    }
    if pane.at == shows.dir {
        pane.at = None;
    }
    let dir = pane.at.clone().or_else(|| shows.dir.clone());
    // Out is to the folder this one is in, while a table knows it.
    let above = (dir.as_deref())
        .and_then(places::parent)
        .filter(|above| state.names.of(above).is_some());
    let bar = head.bar();
    link_button(bar, &mut pane.link, state);
    for chart in Chart::ALL {
        bar.selectable_value(&mut pane.chart, chart, chart.label())
            .on_hover_text(chart.hint());
    }
    if bar
        .add_enabled(above.is_some(), egui::Button::new("⬆ Up"))
        .on_hover_text("Show the folder this one is in")
        .clicked()
    {
        look(pane, state, &shows, above.clone());
    }
    if pane.at.is_some()
        && bar
            .button("↩ Files pane")
            .on_hover_text("Show the folder of the Files pane again")
            .clicked()
    {
        pane.at = None;
    }
    if let Some(at) = pane.at.clone()
        && bar
            .button("Show in Files")
            .on_hover_text("Show this folder in the Files pane")
            .clicked()
    {
        state.request(Action::Go {
            tile: shows.tile,
            to: at,
        });
    }
    if let Some(dir) = &dir {
        bar.label(RichText::new(folder_name(dir)).strong());
    }
    let ui = &mut head.body();
    let Some(dir) = dir else {
        ui.weak("Shows what takes the room in the folder of a Files pane.");
        return;
    };
    let Some(table) = state.names.of(&dir).cloned() else {
        not_known(ui, &dir, state);
        return;
    };
    let stamp = state.names.stamp();
    let same = |found: &Arc<Found>| found.dir == dir && found.stamp == stamp;
    if !pane.found.as_ref().is_some_and(same) {
        pane.found = Some(Arc::new(Found {
            used: table.used(&dir, DEEP, LEAST),
            dir: dir.clone(),
            stamp,
        }));
    }
    if state.names.reading().is_some() {
        // The picture follows the names as they are read again.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    }
    let Some(found) = pane.found.clone() else {
        return;
    };
    let Some(used) = &found.used else {
        // It may be on a disk that was put in since the disks were
        // listed: it is read once it is found.
        state.look_for_disks();
        let inside = ffss_core::archive::is_inside(&dir);
        if !inside && state.names.reading().is_some() {
            not_known(ui, &dir, state);
            return;
        }
        ui.weak(match inside {
            true => format!(
                "{} is in an archive. The room inside an archive is not drawn.",
                dir.display()
            ),
            false => format!(
                "{} is not among the names that were read, so its sizes are not known. \
                 Read the folders again (Ctrl+R) to see what is there now.",
                dir.display()
            ),
        });
        return;
    };
    let entries = match used.what {
        What::Folder(1) => "1 entry".to_owned(),
        What::Folder(n) => format!("{} entries", size::thousands(u64::from(n))),
        _ => String::new(),
    };
    let line = format!("{} · {} · {entries}", dir.display(), size::human(used.size));
    ui.add(egui::Label::new(RichText::new(line).weak()).truncate());
    if used.size == 0 {
        ui.weak("Nothing in this folder takes any room.");
        return;
    }
    let asked = match pane.chart {
        Chart::Bars => bars(ui, used, &dir),
        chart => picture(ui, own, chart, used, &dir, above.is_some()),
    };
    match asked {
        None => {}
        Some(Asked::Into(path)) => look(pane, state, &shows, Some(path)),
        Some(Asked::Out) => look(pane, state, &shows, above),
        Some(Asked::NewPane(path)) => state.request(Action::GoInNewPane(path)),
        // The table can be behind the disk: only what is still there is
        // gone to.
        Some(Asked::InFiles(path, _)) if gone(&path) => {
            state.info(format!(
                "{} is not there any more. Read the folders again (Ctrl+R) to see what is there now",
                path.display()
            ));
        }
        Some(Asked::InFiles(path, true)) => state.request(Action::Go {
            tile: shows.tile,
            to: path,
        }),
        Some(Asked::InFiles(path, false)) => match (shows.tile, places::parent(&path)) {
            // A pane locked to a Files pane shows the file's folder
            // there.
            (Some(tile), Some(folder)) => state.request(Action::Go {
                tile: Some(tile),
                to: folder,
            }),
            _ => state.request(Action::ShowInFiles(path)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn file(name: &str, size: u64) -> Used {
        Used {
            name: OsString::from(name),
            size,
            what: What::File,
            inside: Vec::new(),
        }
    }

    fn folder(name: &str, inside: Vec<Used>) -> Used {
        Used {
            name: OsString::from(name),
            size: inside.iter().map(|part| part.size).sum(),
            what: What::Folder(inside.len() as u32),
            inside,
        }
    }

    /// `films` with 400 and 200, `docs` with `tax` of 300 and the small
    /// things of 10, a song of 80, and small things of 10.
    fn sample() -> Used {
        let small = |count: u32, size: u64| Used {
            name: OsString::new(),
            size,
            what: What::Small(count),
            inside: Vec::new(),
        };
        let tax = folder("tax", vec![file("2026.pdf", 300)]);
        folder(
            "home",
            vec![
                folder("films", vec![file("long.mkv", 400), file("short.mkv", 200)]),
                folder("docs", vec![tax, small(1, 10)]),
                file("song.flac", 80),
                small(3, 10),
            ],
        )
    }

    fn named<'a>(pieces: &'a [Piece<'a>], name: &str) -> &'a Piece<'a> {
        (pieces.iter())
            .find(|piece| piece.of.name() == name)
            .unwrap_or_else(|| panic!("no piece is called {name}"))
    }

    fn arc(piece: &Piece<'_>) -> (f32, f32) {
        match piece.lies {
            Lies::Arc { from, to } => (from, to),
            Lies::Box(_) => panic!("it is a box"),
        }
    }

    #[test]
    fn an_arc_is_as_wide_as_its_share_and_lies_over_its_folder() {
        let used = sample();
        let pieces = rings(&used, 5, 0.0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let films = arc(named(&pieces, "films"));
        assert!(near(films.0, 0.0) && near(films.1, 0.6));
        let docs = arc(named(&pieces, "docs"));
        assert!(near(docs.0, 0.6) && near(docs.1, 0.91));
        // What is in a folder is one ring out, within the folder's arc.
        let long = named(&pieces, "long.mkv");
        assert_eq!((long.level, named(&pieces, "films").level), (2, 1));
        assert!(near(arc(long).0, 0.0) && near(arc(long).1, 0.4));
        let pdf = named(&pieces, "2026.pdf");
        assert_eq!(pdf.level, 3);
        assert!(near(arc(pdf).0, 0.6) && near(arc(pdf).1, 0.9));
        // Each part of the shown folder has a colour, and what is under
        // it has the same.
        assert_eq!(named(&pieces, "films").top, 0);
        assert_eq!((named(&pieces, "docs").top, pdf.top), (1, 1));
        assert_eq!(named(&pieces, "song.flac").top, 2);
        // The last ring round is whole.
        let last = pieces.iter().rfind(|piece| piece.level == 1).unwrap();
        assert!(near(arc(last).1, 1.0));
    }

    #[test]
    fn arcs_too_narrow_to_draw_are_one_arc_of_small_things() {
        let used = sample();
        // A twentieth of a turn: the song has 0.08 and stays, the small
        // things of 0.01 do not.
        let pieces = rings(&used, 5, 0.05);
        assert!(pieces.iter().all(|piece| piece.of.small().is_none()));
        // At a tenth, the song joins the small things, which then show.
        let pieces = rings(&used, 5, 0.085);
        let small = pieces.iter().find(|piece| piece.of.small().is_some());
        let small = small.expect("the small things are drawn");
        assert_eq!(small.of, Of::Small { count: 4, size: 90 });
        assert_eq!(small.of.name(), "4 small things");
        assert_eq!(small.of.label(), "4 small things, 90 B");
        // Only so many rings are drawn.
        let pieces = rings(&used, 1, 0.0);
        assert!(pieces.iter().all(|piece| piece.level == 1 && !piece.open));
    }

    #[test]
    fn a_place_on_the_rings_is_on_the_piece_drawn_there() {
        let used = sample();
        let pieces = rings(&used, 5, 0.0);
        let room = Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 300.0));
        let wheel = Wheel::new(room, 3);
        assert_eq!(wheel.centre, pos2(300.0, 200.0));
        assert_eq!(wheel.on(wheel.centre + vec2(3.0, -2.0)), On::Centre);
        assert_eq!(piece_at(&pieces, Some(&wheel), wheel.centre), None);
        for name in ["films", "docs", "song.flac", "long.mkv", "tax", "2026.pdf"] {
            let piece = named(&pieces, name);
            let (from, to) = arc(piece);
            let (inner, outer) = wheel.reach(piece.level);
            let at = wheel.point((from + to) / 2.0, (inner + outer) / 2.0);
            let found = piece_at(&pieces, Some(&wheel), at).map(|at| pieces[at].of.name());
            assert_eq!(found.as_deref(), Some(name));
            assert!(wheel.holds(piece.level, (from, to), at, 1.0));
        }
        // The rings reach the edge of the room and no further.
        let (_, outer) = wheel.reach(3);
        assert!((outer - 146.0).abs() < 1e-3);
        // Nothing is beside the last ring.
        let beside = wheel.point(0.1, outer + 5.0);
        assert_eq!(piece_at(&pieces, Some(&wheel), beside), None);
    }

    #[test]
    fn boxes_fill_the_room_each_as_large_as_its_share() {
        let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
        let shares = [6.0, 3.0, 2.0, 1.0];
        let rects = squares(&shares, room);
        let whole: f32 = rects.iter().map(|rect| rect.area()).sum();
        assert!((whole - room.area()).abs() < 1.0);
        for (rect, share) in rects.iter().zip(shares) {
            assert!((rect.area() - room.area() * share as f32 / 12.0).abs() < 1.0);
            assert!(room.expand(0.01).contains_rect(*rect));
        }
        // None lies on another.
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(a.intersect(*b).area() < 0.01, "{a:?} lies on {b:?}");
            }
        }
        // Nothing to lay out takes no room, and does not fail.
        assert_eq!(squares(&[], room), []);
        assert_eq!(squares(&[0.0], room).len(), 1);
    }

    #[test]
    fn a_folder_s_box_holds_the_boxes_of_what_is_in_it() {
        let used = sample();
        let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(600.0, 400.0));
        let how = Boxes {
            deep: 5,
            head: 18.0,
            finest: 5.0,
        };
        let pieces = boxes(&used, room, how);
        let rect = |name: &str| match named(&pieces, name).lies {
            Lies::Box(rect) => rect,
            Lies::Arc { .. } => panic!("it is an arc"),
        };
        let films = rect("films");
        assert!((films.area() - room.area() * 0.6).abs() < 1.0);
        assert!(named(&pieces, "films").open);
        for inside in ["long.mkv", "short.mkv"] {
            assert!(
                films.contains_rect(rect(inside)),
                "{inside} is not in films"
            );
            // Under the line with the folder's name.
            assert!(rect(inside).top() >= films.top() + how.head - 0.01);
        }
        assert!(rect("docs").contains_rect(rect("tax")));
        assert!(rect("tax").contains_rect(rect("2026.pdf")));
        // The box furthest down is what a place is on.
        let at = rect("2026.pdf").center();
        let on = piece_at(&pieces, None, at).unwrap();
        assert_eq!(pieces[on].of.name(), "2026.pdf");
        assert_eq!(
            path_of(&pieces, on, Path::new("/home/anna")),
            Some(PathBuf::from("/home/anna/docs/tax/2026.pdf"))
        );
        // The line with a folder's name is the folder's.
        let on = piece_at(&pieces, None, films.min + vec2(20.0, 5.0)).unwrap();
        assert_eq!(pieces[on].of.name(), "films");
        // Small things are at no path.
        let small = pieces.iter().position(|piece| piece.of.small().is_some());
        assert_eq!(
            path_of(&pieces, small.unwrap(), Path::new("/home/anna")),
            None
        );
        // Without room for a name over them, the boxes inside are left
        // out.
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(60.0, 24.0));
        let pieces = boxes(&used, small, how);
        assert!(pieces.iter().all(|piece| piece.level == 1 && !piece.open));
    }

    #[test]
    fn a_share_is_read_as_a_percentage() {
        assert_eq!(percent(0.6), "60%");
        assert_eq!(percent(0.045), "4.5%");
        assert_eq!(percent(0.0001), "<0.1%");
        assert_eq!(percent(0.0), "0%");
    }
}
