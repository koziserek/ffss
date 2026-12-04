//! Panes in windows of their own, to put on another monitor.
//!
//! A pane's ☰ menu moves it into a new window, into one that is already
//! open, or back into the main one. Each window has its own tile tree, so
//! panes in it split, stack and drag as in the main window. Closing a
//! window brings its panes back to the main one.
//!
//! Where the system gives an app one window only, the menu entries and
//! commands are left out (see [`CAN_DETACH`]).

use egui_tiles::{Tile, TileId, Tiles, Tree};
use serde::{Deserialize, Serialize};

use crate::drawers::Edge;
use crate::pane::PaneNames;

/// Whether panes can be given windows of their own: on every desktop, and
/// not on Android, where an app has one window, nor in a browser, where a
/// page has its one canvas.
pub const CAN_DETACH: bool = cfg!(not(any(target_arch = "wasm32", target_os = "android")));

/// Makes every window of the app open as a window. macOS otherwise opens
/// a new one as a tab of the main window when the user's "Prefer tabs when
/// opening documents" setting says so, or when the main window is full
/// screen: a pane moved to a new window would then land in a tab that has
/// to be dragged out. Call once, on the main thread, before any window
/// opens. Does nothing on other systems.
#[allow(unsafe_code)]
pub fn keep_windows_apart() {
    #[cfg(target_os = "macos")]
    {
        use objc2::{class, msg_send};
        // SAFETY: `allowsAutomaticWindowTabbing` is a class property of
        // NSWindow taking a BOOL and returning nothing. AppKit is linked
        // by the windowing library, and this runs on the main thread.
        unsafe {
            let () = msg_send![class!(NSWindow), setAllowsAutomaticWindowTabbing: false];
        }
    }
}

/// The main window, as [`window_of`] names it.
pub const MAIN: u64 = 0;

/// Where a pane is moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTo {
    NewWindow,
    Main,
    /// The open window with this number.
    Window(u64),
    /// A drawer of the main window: see [`crate::drawers`].
    Drawer(Edge),
}

/// Where a window is on screen, in points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Geometry {
    pub pos: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
}

/// A window beside the main one, with its own panes.
#[derive(Serialize, Deserialize)]
#[serde(bound(
    serialize = "P: Serialize",
    deserialize = "P: serde::de::DeserializeOwned"
))]
pub struct Detached<P> {
    /// The window's number, from 1. Its tiles have ids only it uses.
    pub id: u64,
    pub tree: Tree<P>,
    /// The names the user gave to this window's panes.
    #[serde(default)]
    pub names: PaneNames,
    /// Where the window last was, kept between runs.
    #[serde(default)]
    pub geometry: Geometry,
    /// Where the window was opened. The window is asked for this place
    /// every frame, so it must not follow the user moving the window.
    #[serde(skip)]
    opened: Option<Geometry>,
}

/// Tile ids of window `n` start here. A tile's id says which window it is
/// in, and no two tiles on screen share an id, so the state a pane keeps
/// under its id is its own.
fn first_tile(window: u64) -> u64 {
    window << 32
}

/// The window a tile is in: [`MAIN`], or a [`Detached::id`]. A tile of a
/// drawer of the main window has a number of its own here too:
/// [`Edge::of_window`] tells which drawer.
pub fn window_of(tile: TileId) -> u64 {
    tile.0 >> 32
}

/// Makes new tiles of window `n` get ids in the window's own range.
pub(crate) fn own_ids<P>(tiles: &mut Tiles<P>, window: u64) {
    let first = TileId::from_u64(first_tile(window));
    if tiles.get(first).is_some() {
        tiles.recompute_next_tile_id();
        return;
    }
    // Any tile does, to count from: it is taken out again at once.
    let stand_in = egui_tiles::Container::new_tabs(Vec::new());
    tiles.insert(first, Tile::Container(stand_in));
    tiles.recompute_next_tile_id();
    tiles.remove(first);
}

impl<P> Detached<P> {
    /// A window showing just `pane`. Returns the pane's tile too.
    pub fn new(id: u64, pane: P) -> (Self, TileId) {
        let mut tiles = Tiles::default();
        own_ids(&mut tiles, id);
        let tile = tiles.insert_pane(pane);
        let root = tiles.insert_tab_tile(vec![tile]);
        let w = Detached {
            id,
            tree: Tree::new(egui::Id::unique(("window", id)), root, tiles),
            names: PaneNames::default(),
            geometry: Geometry::default(),
            opened: None,
        };
        (w, tile)
    }

    /// Puts right what saving does not keep.
    pub fn restored(mut self) -> Self {
        own_ids(&mut self.tree.tiles, self.id);
        self
    }

    pub fn title(&self) -> String {
        format!("{} · {}", crate::app::name(), label(self.id))
    }

    pub fn viewport_id(&self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("detached-window", self.id))
    }

    pub fn builder(&mut self) -> egui::ViewportBuilder {
        let at = *self.opened.get_or_insert(self.geometry);
        let mut b = egui::ViewportBuilder::default()
            .with_title(self.title())
            .with_inner_size(at.size.unwrap_or([900.0, 600.0]))
            .with_min_inner_size([320.0, 200.0]);
        b = b.with_app_id(crate::app::window_id());
        if let Some(icon) = crate::app::icon() {
            b = b.with_icon(icon);
        }
        if let Some(p) = at.pos {
            b = b.with_position(p);
        }
        b
    }

    /// Notes where the window is now. Call while drawing the window.
    pub fn track(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            let v = i.viewport();
            if let Some(r) = v.outer_rect {
                self.geometry.pos = Some([r.min.x, r.min.y]);
            }
            if let Some(r) = v.inner_rect {
                self.geometry.size = Some([r.width(), r.height()]);
            }
        });
    }

    /// The window's panes, taken out of it, in the order of their ids,
    /// each with the tile it had and the name the user gave it.
    pub fn take_panes(&mut self) -> Vec<(TileId, P, Option<String>)> {
        let mut ids: Vec<TileId> = self
            .tree
            .tiles
            .iter()
            .filter(|(_, t)| matches!(t, Tile::Pane(_)))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_by_key(|id| id.0);
        ids.into_iter()
            .filter_map(|id| match self.tree.tiles.remove(id) {
                Some(Tile::Pane(p)) => Some((id, p, self.names.take(id))),
                _ => None,
            })
            .collect()
    }

    pub fn has_panes(&self) -> bool {
        self.tree.tiles.tiles().any(|t| matches!(t, Tile::Pane(_)))
    }
}

/// What menus call a window, or the drawer whose tiles say `window`.
pub fn label(window: u64) -> String {
    if window == MAIN {
        "main window".into()
    } else if let Some(edge) = Edge::of_window(window) {
        edge.label().into()
    } else {
        format!("window {window}")
    }
}

/// The lowest window number not in use.
pub fn free_id<P>(open: &[Detached<P>]) -> u64 {
    (1..)
        .find(|n| open.iter().all(|w| w.id != *n))
        .expect("a free number")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testpane::Pane;

    #[test]
    fn a_windows_tiles_have_ids_of_their_own() {
        let (mut w, tile) = Detached::new(2, Pane::List);
        assert_eq!(window_of(tile), 2);
        let more = w.tree.tiles.insert_pane(Pane::Log);
        assert_eq!(window_of(more), 2);
        assert_ne!(more, tile);
        // A main window's tiles start low.
        let mut main: Tiles<Pane> = Tiles::default();
        assert_eq!(window_of(main.insert_pane(Pane::Log)), MAIN);
    }

    #[test]
    fn a_restored_window_keeps_to_its_ids() {
        let (w, _) = Detached::new(1, Pane::List);
        let json = serde_json::to_string(&w).unwrap();
        let mut back: Detached<Pane> = serde_json::from_str::<Detached<Pane>>(&json)
            .unwrap()
            .restored();
        let new = back.tree.tiles.insert_pane(Pane::Log);
        assert_eq!(window_of(new), 1);
        assert_eq!(back.take_panes().len(), 2);
        assert!(!back.has_panes());
    }

    #[test]
    fn new_windows_take_the_lowest_free_number() {
        let w = |n| Detached::new(n, Pane::Log).0;
        assert_eq!(free_id::<Pane>(&[]), 1);
        assert_eq!(free_id(&[w(1), w(3)]), 2);
    }
}
