//! A picture in a Preview pane: how it lies there, how the wheel, the
//! fingers and the mouse zoom and move it, and how two Preview panes
//! show their pictures the same way.
//!
//! How a picture lies in its pane is a [`View`]: how many times larger
//! than fitted to the pane it is, and which of its points is at the
//! middle of the pane. That point is counted from 0 to 1 across the
//! picture and down it, not in pixels, so the same view of two pictures
//! of different sizes shows the same part of both.
//!
//! Each Preview pane has a view of its own, kept by its tile in
//! [`Views`]. A pane that is anchored to another one uses the view of
//! that one, so whatever zooms or moves either picture does so to both:
//! that is how two pictures are compared side by side. A pane on its own
//! shows a picture whole when it comes to it; panes that share a view
//! keep it from one picture to the next.
//!
//! A preview is read small ([`ffss_core::preview::SIDE`]). When a picture
//! is zoomed in so far that this shows, it is read again with all its
//! pixels, in the background, and the small one is shown until then
//! ([`crate::state::AppState::closer_look`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Pos2, Rect, Vec2};
use egui_tiles::TileId;

/// A change to the zoom of a picture that a command asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    /// The whole picture, as large as the pane lets it be.
    Fit,
    /// Each pixel of the picture as one of the screen: 100 %.
    Actual,
}

impl Zoom {
    pub const ALL: [Zoom; 4] = [Zoom::Fit, Zoom::Actual, Zoom::In, Zoom::Out];
}

/// A turn of the pages of a document, such as a PDF file, that a
/// command asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Next,
    Previous,
}

impl Turn {
    pub const ALL: [Turn; 2] = [Turn::Next, Turn::Previous];

    /// The page this turn goes to from page `at` of `of`, counted from 0.
    pub fn from(self, at: usize, of: usize) -> usize {
        match self {
            Turn::Next => (at + 1).min(of.saturating_sub(1)),
            Turn::Previous => at.saturating_sub(1),
        }
    }
}

/// How much one step of [`Zoom::In`] or of the wheel zooms.
const STEP: f32 = 1.25;

/// A picture can be zoomed in until a pixel of it is this many of the
/// screen's across.
const MOST: f32 = 32.0;

/// How a picture lies in a Preview pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// How many times larger it is than fitted to the pane.
    pub zoom: f32,
    /// The point of the picture at the middle of the pane, from 0 to 1
    /// across it and down it.
    pub centre: Vec2,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 1.0,
            centre: Vec2::splat(0.5),
        }
    }
}

/// The room a picture has in a pane, and what a view of it comes to
/// there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    /// Where in the pane the picture is drawn.
    pub rect: Rect,
    /// The size of the picture in its own pixels.
    pub full: Vec2,
    /// How many points across a pixel of the picture is at a zoom of 1.
    fit: f32,
    /// How many points across it is at 100 %: one pixel of the screen.
    actual: f32,
}

impl Room {
    /// `shared` says that the view is one that several panes use. A
    /// picture alone is not made larger than it is to fill its pane; one
    /// that is compared with others fills it, so that all of them do.
    pub fn new(rect: Rect, full: (u32, u32), pixels_per_point: f32, shared: bool) -> Room {
        let full = egui::vec2(full.0.max(1) as f32, full.1.max(1) as f32);
        let actual = 1.0 / pixels_per_point.max(0.01);
        let fills = (rect.width() / full.x).min(rect.height() / full.y);
        let fit = match shared {
            true => fills,
            false => fills.min(actual),
        };
        Room {
            rect,
            full,
            fit: fit.max(1e-6),
            actual,
        }
    }

    /// How many points across a pixel of the picture is in this view.
    pub fn scale(&self, view: View) -> f32 {
        self.fit * view.zoom
    }

    /// How large the picture is in this view, as a share of 100 %.
    pub fn percent(&self, view: View) -> f32 {
        100.0 * self.scale(view) / self.actual
    }

    /// The zoom at which a pixel of the picture is one of the screen.
    pub fn actual_zoom(&self) -> f32 {
        self.actual / self.fit
    }

    /// The view as it can be shown here: not zoomed further in or out
    /// than a picture goes, and with no room left empty at a side that
    /// the picture could fill.
    pub fn within(&self, view: View) -> View {
        let least = self.actual_zoom().min(1.0);
        let most = (MOST * self.actual_zoom()).max(1.0);
        let zoom = match view.zoom.is_finite() {
            true => view.zoom.clamp(least, most),
            false => 1.0,
        };
        let size = self.full * self.fit * zoom;
        let along = |centre: f32, size: f32, room: f32| match size <= room || !centre.is_finite() {
            true => 0.5,
            false => {
                let half = room / 2.0 / size;
                centre.clamp(half, 1.0 - half)
            }
        };
        View {
            zoom,
            centre: egui::vec2(
                along(view.centre.x, size.x, self.rect.width()),
                along(view.centre.y, size.y, self.rect.height()),
            ),
        }
    }

    /// Where the whole picture lies in this view: a part of it may be
    /// outside the pane.
    pub fn lies(&self, view: View) -> Rect {
        let size = self.full * self.scale(view);
        let corner = self.rect.center() - view.centre * size;
        Rect::from_min_size(corner, size)
    }

    /// The view zoomed `times` further in, with the point of the picture
    /// that is at `about` staying there.
    pub fn zoomed(&self, view: View, times: f32, about: Pos2) -> View {
        let view = self.within(view);
        let lies = self.lies(view);
        let point = (about - lies.min) / lies.size();
        let zoomed = self.within(View {
            zoom: view.zoom * times,
            ..view
        });
        let size = self.full * self.scale(zoomed);
        self.within(View {
            centre: point - (about - self.rect.center()) / size,
            ..zoomed
        })
    }

    /// The view with the picture moved by `by` points.
    pub fn moved(&self, view: View, by: Vec2) -> View {
        let view = self.within(view);
        let size = self.full * self.scale(view);
        self.within(View {
            centre: view.centre - by / size,
            ..view
        })
    }

    /// The view after a command changed its zoom. The middle stays.
    pub fn stepped(&self, view: View, zoom: Zoom) -> View {
        let middle = self.rect.center();
        match zoom {
            Zoom::In => self.zoomed(view, STEP, middle),
            Zoom::Out => self.zoomed(view, 1.0 / STEP, middle),
            Zoom::Fit => View::default(),
            Zoom::Actual => {
                let view = self.within(view);
                self.zoomed(view, self.actual_zoom() / view.zoom, middle)
            }
        }
    }
}

/// A Preview pane on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lens {
    pub tile: TileId,
    /// What its tab calls it.
    pub title: String,
    /// The Preview pane it is anchored to.
    pub anchor: Option<TileId>,
}

/// Where a Preview pane was drawn last, and what it showed.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub window: egui::ViewportId,
    pub rect: Rect,
    /// The name of the file or folder it showed.
    pub name: Option<String>,
}

/// The views of the Preview panes on screen, by their tiles, and which
/// of the panes share one. The app says which panes there are
/// (`FfssApp::follow_panes`); a pane says where it was drawn.
#[derive(Debug, Default)]
pub struct Views {
    panes: Vec<Lens>,
    /// The view of each pane, and the picture it is a view of.
    views: HashMap<TileId, (View, Option<PathBuf>)>,
    drawn: HashMap<TileId, Drawn>,
    /// What a command asked of the view of a pane, and for how many
    /// frames more a pane may take it up: none may show a picture.
    asked: HashMap<TileId, (Zoom, u8)>,
    /// The same for a turn of the pages. Each pane turns the pages of
    /// what it shows, anchored or not.
    turns: HashMap<TileId, (Turn, u8)>,
}

impl Views {
    /// The Preview panes on screen, as they lie there.
    pub fn panes(&self) -> &[Lens] {
        &self.panes
    }

    /// Says which Preview panes are on screen now. What was kept for
    /// the ones that are gone is let go.
    pub fn set_panes(&mut self, panes: Vec<Lens>) {
        let here = |tile: &TileId| panes.iter().any(|p| p.tile == *tile);
        self.views.retain(|tile, _| here(tile));
        self.drawn.retain(|tile, _| here(tile));
        self.panes = panes;
    }

    /// Forgets the panes that `gone` says are gone, without their being
    /// closed: another workspace shows.
    pub fn forget(&mut self, gone: impl Fn(TileId) -> bool) {
        self.panes.retain(|p| !gone(p.tile));
        self.views.retain(|tile, _| !gone(*tile));
        self.drawn.retain(|tile, _| !gone(*tile));
    }

    /// The pane of `from` has the tile `to` now.
    pub fn moved(&mut self, from: TileId, to: TileId) {
        if let Some(view) = self.views.remove(&from) {
            self.views.insert(to, view);
        }
        self.drawn.remove(&from);
        for pane in &mut self.panes {
            if pane.tile == from {
                pane.tile = to;
            }
            if pane.anchor == Some(from) {
                pane.anchor = Some(to);
            }
        }
    }

    fn pane(&self, tile: TileId) -> Option<&Lens> {
        self.panes.iter().find(|p| p.tile == tile)
    }

    /// The pane whose view the pane of `tile` uses, which is anchored to
    /// `anchor`: the one at the end of the anchors, or itself. An anchor
    /// to a pane that is not on screen does not count.
    pub fn root(&self, tile: TileId, anchor: Option<TileId>) -> TileId {
        let mut at = tile;
        let mut next = anchor;
        // Anchors that were saved may go round in a circle.
        for _ in 0..self.panes.len() {
            match next.and_then(|to| self.pane(to)) {
                Some(to) if to.tile != tile => {
                    at = to.tile;
                    next = to.anchor;
                }
                _ => break,
            }
        }
        at
    }

    /// The pane whose view a pane on screen uses.
    pub fn root_of(&self, tile: TileId) -> TileId {
        self.root(tile, self.pane(tile).and_then(|p| p.anchor))
    }

    /// Whether the pane of `tile`, anchored to `anchor`, shares its view
    /// with another pane.
    pub fn shared(&self, tile: TileId, anchor: Option<TileId>) -> bool {
        let root = self.root(tile, anchor);
        let others = self.panes.iter().filter(|p| p.tile != tile);
        root != tile || others.clone().any(|p| self.root_of(p.tile) == tile)
    }

    /// The view the pane of `tile` shows the picture at `path` in. A
    /// pane on its own starts each picture whole.
    pub fn view(&mut self, tile: TileId, anchor: Option<TileId>, path: &Path) -> View {
        let shared = self.shared(tile, anchor);
        let root = self.root(tile, anchor);
        let (view, of) = self.views.entry(root).or_default();
        if !shared && of.as_deref() != Some(path) {
            *view = View::default();
        }
        if root == tile || of.is_none() {
            *of = Some(path.to_owned());
        }
        *view
    }

    /// The view of a pane as it is kept, whatever it shows.
    pub fn kept(&self, tile: TileId) -> View {
        self.views
            .get(&tile)
            .map(|(view, _)| *view)
            .unwrap_or_default()
    }

    /// Changes the view the pane of `tile` uses.
    pub fn set(&mut self, tile: TileId, anchor: Option<TileId>, view: View) {
        let root = self.root(tile, anchor);
        self.views.entry(root).or_default().0 = view;
    }

    /// Gives a pane a view of its own that is `view`, for the picture it
    /// shows: what it starts from when it is let go from its anchor.
    pub fn keep(&mut self, tile: TileId, view: View) {
        let shown = |of: &(View, Option<PathBuf>)| of.1.clone();
        let of = self.views.get(&self.root_of(tile)).and_then(shown);
        let of = of.or_else(|| self.views.get(&tile).and_then(shown));
        self.views.insert(tile, (view, of));
    }

    /// Notes what a command asks of the view the pane of `tile` uses.
    pub fn ask(&mut self, tile: TileId, zoom: Zoom) {
        self.asked.insert(self.root_of(tile), (zoom, 2));
    }

    /// What a command asked of the view this pane uses, once.
    pub fn take_asked(&mut self, tile: TileId, anchor: Option<TileId>) -> Option<Zoom> {
        let root = self.root(tile, anchor);
        self.asked.remove(&root).map(|(zoom, _)| zoom)
    }

    /// Notes that a command asks the pane of `tile` to turn the pages
    /// of what it shows.
    pub fn ask_turn(&mut self, tile: TileId, turn: Turn) {
        self.turns.insert(tile, (turn, 2));
    }

    /// The turn a command asked of this pane, once.
    pub fn take_turn(&mut self, tile: TileId) -> Option<Turn> {
        self.turns.remove(&tile).map(|(turn, _)| turn)
    }

    /// Call once a frame, before the panes are drawn: what was asked and
    /// taken up by no pane is forgotten.
    pub fn start_frame(&mut self) {
        self.asked.retain(|_, (_, frames)| {
            *frames -= 1;
            *frames > 0
        });
        self.turns.retain(|_, (_, frames)| {
            *frames -= 1;
            *frames > 0
        });
    }

    /// Notes where a Preview pane is drawn and what it shows.
    pub fn note(&mut self, tile: TileId, drawn: Drawn) {
        self.drawn.insert(tile, drawn);
    }

    pub fn drawn(&self, tile: TileId) -> Option<&Drawn> {
        self.drawn.get(&tile)
    }

    /// The Preview panes on screen other than `but`, as a menu lists
    /// them: by what their tabs say and what they show. One in another
    /// window says which, and of two that read the same the later ones
    /// are numbered.
    pub fn labels(&self, but: TileId) -> Vec<(TileId, String)> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut labels = Vec::new();
        for pane in &self.panes {
            let mut label = pane.title.clone();
            if let Some(name) = self.drawn.get(&pane.tile).and_then(|d| d.name.as_ref()) {
                label = format!("{label} · {name}");
            }
            match ffss_ui::windows::window_of(pane.tile) {
                ffss_ui::windows::MAIN => {}
                window => label = format!("{label} · {}", ffss_ui::windows::label(window)),
            }
            let n = seen.entry(label.clone()).or_default();
            *n += 1;
            if *n > 1 {
                label = format!("{label} ({n})");
            }
            if pane.tile != but {
                labels.push((pane.tile, label));
            }
        }
        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(shared: bool) -> Room {
        // A pane of 400 by 300 points, a picture of 4000 by 2000 pixels.
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), egui::vec2(400.0, 300.0));
        Room::new(rect, (4000, 2000), 1.0, shared)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_picture_starts_whole_in_the_middle_of_its_pane() {
        let room = room(false);
        let view = View::default();
        assert!(close(room.percent(view), 10.0));
        let lies = room.lies(view);
        assert!(close(lies.width(), 400.0) && close(lies.height(), 200.0));
        assert!(close(lies.center().y, 200.0));
        // A small one is not made larger alone, but fills the pane where
        // it is compared with another.
        let rect = room.rect;
        let small = Room::new(rect, (40, 20), 1.0, false);
        assert!(close(small.percent(view), 100.0));
        let small = Room::new(rect, (40, 20), 1.0, true);
        assert!(close(small.percent(view), 1000.0));
        assert!(close(small.stepped(view, Zoom::Actual).zoom, 0.1));
        // On a screen with two pixels to a point, 100 % is half as large.
        let dense = Room::new(rect, (4000, 2000), 2.0, false);
        assert!(close(dense.percent(view), 20.0));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer_where_it_is() {
        let room = room(false);
        let about = Pos2::new(180.0, 150.0);
        let before = room.lies(View::default());
        let point = (about - before.min) / before.size();
        let view = room.zoomed(View::default(), 4.0, about);
        assert!(close(view.zoom, 4.0));
        let after = room.lies(view);
        let there = after.min + point * after.size();
        assert!(close(there.x, about.x) && close(there.y, about.y));
        // Zoomed out again, it is whole and in the middle: no room is
        // left empty that the picture could fill.
        let back = room.zoomed(view, 0.01, about);
        assert_eq!(back, View::default());
        // It is not zoomed in without end.
        let far = room.zoomed(view, 1e9, about);
        assert!(close(room.percent(far), 3200.0));
    }

    #[test]
    fn a_picture_is_moved_no_further_than_its_edge() {
        let room = room(false);
        let view = room.stepped(View::default(), Zoom::Actual);
        assert!(close(room.percent(view), 100.0));
        assert_eq!(view.centre, Vec2::splat(0.5));
        // 100 points to the right show what is 100 pixels to the left.
        let moved = room.moved(view, egui::vec2(100.0, 0.0));
        assert!(close(moved.centre.x, 0.5 - 100.0 / 4000.0));
        // As far as the left edge, and no further.
        let edge = room.moved(view, egui::vec2(1e6, 0.0));
        assert!(close(edge.centre.x, 200.0 / 4000.0));
        assert!(close(room.lies(edge).min.x, room.rect.min.x));
        assert_eq!(room.stepped(edge, Zoom::Fit), View::default());
        let stepped = room.stepped(View::default(), Zoom::In);
        assert!(close(stepped.zoom, STEP));
        assert!(close(room.stepped(stepped, Zoom::Out).zoom, 1.0));
    }

    #[test]
    fn the_same_view_shows_the_same_part_of_pictures_of_two_sizes() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 200.0));
        let large = Room::new(rect, (4000, 2000), 1.0, true);
        let small = Room::new(rect, (1000, 500), 1.0, true);
        let view = View {
            zoom: 5.0,
            centre: egui::vec2(0.25, 0.75),
        };
        // The part of each picture in the pane, from 0 to 1.
        let part = |room: &Room| {
            let lies = room.lies(room.within(view));
            let at = |p: Pos2| (p - lies.min) / lies.size();
            (at(rect.min), at(rect.max))
        };
        assert_eq!(part(&large), part(&small));
        assert!(close(large.percent(view), 50.0) && close(small.percent(view), 200.0));
    }

    fn tile(n: u64) -> TileId {
        TileId::from_u64(n)
    }

    fn lens(n: u64, anchor: Option<u64>) -> Lens {
        Lens {
            tile: tile(n),
            title: "Preview".into(),
            anchor: anchor.map(tile),
        }
    }

    #[test]
    fn pages_turn_within_the_document() {
        assert_eq!(Turn::Next.from(0, 3), 1);
        assert_eq!(Turn::Next.from(2, 3), 2);
        assert_eq!(Turn::Previous.from(2, 3), 1);
        assert_eq!(Turn::Previous.from(0, 3), 0);
        assert_eq!(Turn::Next.from(0, 0), 0);
        // A turn is taken once, by the pane it was asked of, and is
        // forgotten when no pane takes it.
        let mut views = Views::default();
        views.ask_turn(tile(1), Turn::Next);
        views.ask_turn(tile(2), Turn::Previous);
        assert_eq!(views.take_turn(tile(1)), Some(Turn::Next));
        assert_eq!(views.take_turn(tile(1)), None);
        views.start_frame();
        views.start_frame();
        assert_eq!(views.take_turn(tile(2)), None);
    }

    #[test]
    fn panes_anchored_to_one_another_share_its_view() {
        let mut views = Views::default();
        views.set_panes(vec![lens(1, None), lens(2, Some(1)), lens(3, None)]);
        let (a, b) = (Path::new("/a.jpg"), Path::new("/b.jpg"));
        assert_eq!(views.root(tile(2), Some(tile(1))), tile(1));
        assert!(views.shared(tile(1), None) && views.shared(tile(2), Some(tile(1))));
        assert!(!views.shared(tile(3), None));
        let zoomed = View {
            zoom: 3.0,
            centre: egui::vec2(0.2, 0.4),
        };
        // What the second one does to its view shows in the first one.
        assert_eq!(views.view(tile(1), None, a), View::default());
        views.set(tile(2), Some(tile(1)), zoomed);
        assert_eq!(views.view(tile(1), None, a), zoomed);
        assert_eq!(views.view(tile(2), Some(tile(1)), b), zoomed);
        // The shared view stays when another picture comes; a pane on
        // its own starts each picture whole.
        assert_eq!(views.view(tile(1), None, b), zoomed);
        views.set(tile(3), None, zoomed);
        assert_eq!(views.view(tile(3), None, a), View::default());
        views.set(tile(3), None, zoomed);
        assert_eq!(views.view(tile(3), None, a), zoomed);
        assert_eq!(views.view(tile(3), None, b), View::default());
        // An anchor to a pane that is gone does not count, and anchors
        // in a circle end somewhere.
        assert_eq!(views.root(tile(3), Some(tile(9))), tile(3));
        views.set_panes(vec![lens(1, Some(2)), lens(2, Some(1))]);
        assert_eq!(views.root_of(tile(1)), tile(2));
        assert_eq!(views.root_of(tile(2)), tile(1));
    }

    #[test]
    fn what_a_command_asks_is_taken_once_and_not_kept_for_long() {
        let mut views = Views::default();
        views.set_panes(vec![lens(1, None), lens(2, Some(1))]);
        views.ask(tile(2), Zoom::In);
        views.start_frame();
        // Whichever of the two draws first takes it.
        assert_eq!(views.take_asked(tile(1), None), Some(Zoom::In));
        assert_eq!(views.take_asked(tile(2), Some(tile(1))), None);
        views.ask(tile(1), Zoom::Fit);
        views.start_frame();
        views.start_frame();
        assert_eq!(views.take_asked(tile(1), None), None);
    }

    #[test]
    fn preview_panes_are_listed_by_what_they_show() {
        let mut views = Views::default();
        views.set_panes(vec![lens(1, None), lens(2, None), lens(3, None)]);
        let drawn = |name: &str| Drawn {
            window: egui::ViewportId::ROOT,
            rect: Rect::ZERO,
            name: Some(name.into()),
        };
        views.note(tile(1), drawn("a.jpg"));
        views.note(tile(2), drawn("a.jpg"));
        let labels: Vec<String> = views.labels(tile(1)).into_iter().map(|l| l.1).collect();
        assert_eq!(labels, ["Preview · a.jpg (2)", "Preview"]);
        // A pane that moved to another tile keeps its view.
        let view = View {
            zoom: 2.0,
            centre: Vec2::splat(0.5),
        };
        views.set(tile(3), None, view);
        views.moved(tile(3), tile(7));
        assert_eq!(views.kept(tile(7)), view);
        assert_eq!(views.panes()[2].tile, tile(7));
    }
}
