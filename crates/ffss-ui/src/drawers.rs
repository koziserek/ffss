//! Drawers: panes that slide in from the left, the right and the bottom
//! edge of the main window, and out again, as the navigators of an IDE do.
//!
//! A drawer pushes the workspace aside while it is open; it does not lie
//! over it. Its panes split, stack and drag as in the workspace: the
//! same ☰ menu lays them out. It belongs to the window, not to a
//! workspace, so it is there whichever workspace shows.
//!
//! A drawer is not part of a workspace's tile tree. It has a tree of its
//! own, as a window beside the main one has ([`crate::windows`]), with
//! tile ids only it uses: a pane moves in and out of it the way it moves
//! to another window, and everything that finds a pane by its tile finds
//! the ones in drawers too.

use egui_tiles::{Tile, TileId, Tree};
use serde::{Deserialize, Serialize};

use crate::layout;
use crate::pane::{self, Kind, Pane, PaneNames};
use crate::shell::{Ask, Bar, Host, Shell, TreeBehavior};
use crate::windows;

/// The edge of the main window a drawer slides in from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edge {
    Left,
    Right,
    Bottom,
}

/// The number [`windows::window_of`] gives the tiles of the first drawer.
/// Far above any window's number: those take the lowest free one.
const FIRST_WINDOW: u64 = 1 << 16;

impl Edge {
    /// In the order they are drawn: the bottom one lies between the two
    /// at the sides.
    pub const ALL: [Edge; 3] = [Edge::Left, Edge::Right, Edge::Bottom];

    /// What [`windows::window_of`] says of a tile in this drawer.
    pub fn window(self) -> u64 {
        FIRST_WINDOW + self as u64
    }

    /// The drawer whose tiles [`windows::window_of`] gives `window` for.
    pub fn of_window(window: u64) -> Option<Edge> {
        Edge::ALL.into_iter().find(|e| e.window() == window)
    }

    /// The drawer a tile is in, if it is in one.
    pub fn of_tile(tile: TileId) -> Option<Edge> {
        Edge::of_window(windows::window_of(tile))
    }

    /// A stable name, for the ids of commands.
    pub fn id(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Bottom => "bottom",
        }
    }

    /// What menus call the drawer.
    pub fn label(self) -> &'static str {
        match self {
            Edge::Left => "left drawer",
            Edge::Right => "right drawer",
            Edge::Bottom => "bottom drawer",
        }
    }

    /// The same, to start a line with.
    pub fn title(self) -> &'static str {
        match self {
            Edge::Left => "Left drawer",
            Edge::Right => "Right drawer",
            Edge::Bottom => "Bottom drawer",
        }
    }

    /// How wide a drawer at a side is, or how tall the bottom one, until
    /// the user drags its edge.
    fn usual_size(self) -> f32 {
        match self {
            Edge::Left | Edge::Right => 260.0,
            Edge::Bottom => 240.0,
        }
    }
}

/// One drawer: its panes, and whether it shows.
#[derive(Serialize, Deserialize)]
#[serde(bound(
    serialize = "P: Serialize",
    deserialize = "P: serde::de::DeserializeOwned"
))]
pub struct Drawer<P> {
    pub tree: Tree<P>,
    /// The names the user gave to this drawer's panes.
    #[serde(default)]
    pub names: PaneNames,
    /// Whether it shows. A drawer keeps its panes while it does not.
    #[serde(default)]
    pub open: bool,
    /// The pane commands acted on before the drawer opened: they act on
    /// it again when the drawer closes.
    #[serde(skip)]
    back: Option<TileId>,
    /// The pane of this drawer that commands acted on last: it takes
    /// them again when the drawer opens.
    #[serde(default)]
    last: Option<TileId>,
    /// Whether it had panes when last looked at: one whose last pane was
    /// closed closes too.
    #[serde(skip)]
    had_panes: bool,
}

impl<P> Drawer<P> {
    fn new(edge: Edge) -> Self {
        let mut tree = Tree::empty(egui::Id::unique(("drawer", edge.id())));
        windows::own_ids(&mut tree.tiles, edge.window());
        Drawer {
            tree,
            names: PaneNames::default(),
            open: false,
            back: None,
            last: None,
            had_panes: false,
        }
    }

    pub fn has_panes(&self) -> bool {
        self.tree.tiles.tiles().any(|t| matches!(t, Tile::Pane(_)))
    }
}

impl<P: Clone> Drawer<P> {
    /// The pane that takes the commands when the drawer opens: the one
    /// that had them last, if it still shows in its panel, else the one
    /// that shows in the first panel.
    pub fn showing(&self) -> Option<TileId> {
        let shows = |t: TileId| {
            let group = self.tree.tiles.parent_of(t);
            group.and_then(|g| layout::active_tab(&self.tree, g)) == Some(t)
                && self.tree.tiles.is_visible(t)
        };
        self.last.filter(|t| shows(*t)).or_else(|| {
            let first = layout::panes_in_order(&self.tree)
                .into_iter()
                .find(|t| self.tree.tiles.is_visible(*t))?;
            let group = self.tree.tiles.parent_of(first)?;
            layout::active_tab(&self.tree, group)
        })
    }

    /// Lets go of the panels a drawer whose last pane went still holds,
    /// so the next pane starts it afresh.
    fn tidy(&mut self) {
        if self.tree.root.is_some() && !self.has_panes() {
            let ids: Vec<TileId> = self.tree.tiles.tile_ids().collect();
            for id in ids {
                self.tree.tiles.remove(id);
            }
            self.tree.root = None;
        }
    }
}

/// The three drawers of the main window.
#[derive(Serialize, Deserialize)]
#[serde(bound(
    serialize = "P: Serialize",
    deserialize = "P: serde::de::DeserializeOwned"
))]
pub struct Drawers<P> {
    left: Drawer<P>,
    right: Drawer<P>,
    bottom: Drawer<P>,
}

impl<P> Default for Drawers<P> {
    fn default() -> Self {
        Drawers {
            left: Drawer::new(Edge::Left),
            right: Drawer::new(Edge::Right),
            bottom: Drawer::new(Edge::Bottom),
        }
    }
}

impl<P: Clone> Drawers<P> {
    pub fn get(&self, edge: Edge) -> &Drawer<P> {
        match edge {
            Edge::Left => &self.left,
            Edge::Right => &self.right,
            Edge::Bottom => &self.bottom,
        }
    }

    pub fn get_mut(&mut self, edge: Edge) -> &mut Drawer<P> {
        match edge {
            Edge::Left => &mut self.left,
            Edge::Right => &mut self.right,
            Edge::Bottom => &mut self.bottom,
        }
    }

    /// Each drawer with its edge, in the order of [`Edge::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = (Edge, &Drawer<P>)> {
        Edge::ALL.into_iter().map(|e| (e, self.get(e)))
    }

    /// The trees of the drawers, open or not.
    pub fn trees(&self) -> impl Iterator<Item = &Tree<P>> {
        [&self.left.tree, &self.right.tree, &self.bottom.tree].into_iter()
    }

    pub fn trees_mut(&mut self) -> impl Iterator<Item = &mut Tree<P>> {
        [
            &mut self.left.tree,
            &mut self.right.tree,
            &mut self.bottom.tree,
        ]
        .into_iter()
    }

    /// Whether the pane of `tile` is in a drawer that does not show.
    pub fn hides(&self, tile: TileId) -> bool {
        Edge::of_tile(tile).is_some_and(|e| !self.get(e).open)
    }

    /// Puts right what saving does not keep.
    pub fn restored(mut self) -> Self {
        for edge in Edge::ALL {
            let drawer = self.get_mut(edge);
            windows::own_ids(&mut drawer.tree.tiles, edge.window());
            drawer.tidy();
        }
        self
    }

    /// Shows the drawer at `edge`, or hides it. One that opens takes the
    /// pane commands act on with it, and gives it back when it closes:
    /// see [`Drawers::settle`].
    pub fn toggle<K>(&mut self, shell: &mut Shell<K>, edge: Edge) {
        match self.get(edge).open {
            true => self.get_mut(edge).open = false,
            false => self.open(shell, edge),
        }
        self.settle(shell);
    }

    /// Shows the drawer at `edge`. Commands then act on the pane that
    /// shows in it.
    pub fn open<K>(&mut self, shell: &mut Shell<K>, edge: Edge) {
        let before = shell.focused_pane.filter(|t| !self.hides(*t));
        let drawer = self.get_mut(edge);
        if !drawer.open {
            drawer.open = true;
            drawer.back = before.filter(|t| Edge::of_tile(*t) != Some(edge));
        }
        drawer.had_panes = drawer.has_panes();
        if let Some(showing) = drawer.showing() {
            shell.focused_pane = Some(showing);
        }
    }

    /// Keeps the drawers as they have to be, however they were changed:
    /// one whose last pane went closed; each knowing which of its panes
    /// commands acted on last; and the pane commands act on never one in
    /// a drawer that does not show. Call once a frame, and after a change.
    pub fn settle<K>(&mut self, shell: &mut Shell<K>) {
        let focused = shell.focused_pane;
        for edge in Edge::ALL {
            let drawer = self.get_mut(edge);
            drawer.tidy();
            if let Some(f) = focused.filter(|f| Edge::of_tile(*f) == Some(edge)) {
                drawer.last = Some(f);
            }
            let has = drawer.has_panes();
            if drawer.had_panes && !has {
                drawer.open = false;
            }
            drawer.had_panes = has;
        }
        for edge in Edge::ALL {
            if self.get(edge).open {
                continue;
            }
            let back = self.get_mut(edge).back.take();
            if shell.focused_pane.and_then(Edge::of_tile) == Some(edge) {
                // The pane it had before may be in a drawer that closed
                // since. Whether it was closed itself is for the one who
                // looks it up to find.
                shell.focused_pane = back.filter(|t| !self.hides(*t));
            }
        }
    }
}

impl<P: Pane> Drawers<P> {
    /// Draws the drawers that show at the edges of `ui`, and leaves the
    /// room between them for the workspace. A drawer slides in and out;
    /// its inner edge is dragged to size it, and dragged all the way to
    /// close it.
    pub fn ui<H: Host<P>>(&mut self, ui: &mut egui::Ui, host: &mut H) {
        self.settle(host.shell());
        // A drawer is the main window's: focus mode takes its bars, and
        // so does what the user left out.
        let tabs = host.shell().shows(Bar::Tabs);
        let tools = host.shell().shows(Bar::Tools);
        let room = ui.available_size();
        for edge in Edge::ALL {
            let drawer = self.get_mut(edge);
            let panel = match edge {
                Edge::Left => egui::Panel::left("drawer-left"),
                Edge::Right => egui::Panel::right("drawer-right"),
                Edge::Bottom => egui::Panel::bottom("drawer-bottom"),
            };
            // The workspace keeps some room whatever the drawers take.
            let most = match edge {
                Edge::Left | Edge::Right => room.x * 0.4,
                Edge::Bottom => room.y * 0.7,
            };
            let least = 80.0_f32.min(most);
            let panel = panel
                .resizable(true)
                .size_range(least..=most.max(least))
                .default_size(edge.usual_size().clamp(least, most.max(least)))
                .frame(egui::Frame::central_panel(ui.style()).inner_margin(2));
            let mut open = drawer.open;
            panel.show_collapsible(ui, &mut open, |ui| {
                if drawer.has_panes() {
                    let mut behavior = TreeBehavior::new(host, &drawer.tree, &mut drawer.names);
                    behavior.no_tabs = !tabs;
                    behavior.no_tools = !tools;
                    drawer.tree.ui(&mut behavior, ui);
                } else {
                    empty_drawer(ui, host.shell(), edge);
                }
            });
            drawer.open = open;
        }
        // An edge dragged shut closed its drawer.
        self.settle(host.shell());
    }
}

/// A drawer without panes: the kinds of pane on offer, each adding one.
fn empty_drawer<K: Kind>(ui: &mut egui::Ui, shell: &mut Shell<K>, edge: Edge) {
    let offered: Vec<K> = shell.modules.offered().collect();
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(4.0);
        ui.weak(format!("The {} is empty. Add a pane:", edge.label()));
        ui.horizontal_wrapped(|ui| {
            for kind in offered {
                if ui.button(pane::atoms(kind, ui)).clicked() {
                    shell.ask(Ask::AddToDrawer { edge, kind });
                }
            }
        });
        ui.weak("Or move one here from its ☰ menu.");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testpane::{Kind as K, Pane as P};

    fn shell() -> Shell<K> {
        Shell::default()
    }

    #[test]
    fn a_drawers_tiles_are_its_own_and_say_which_drawer() {
        let mut d = Drawers::<P>::default();
        for edge in Edge::ALL {
            let tile = layout::insert(&mut d.get_mut(edge).tree, P::Log, None);
            assert_eq!(Edge::of_tile(tile), Some(edge));
            assert_eq!(windows::label(edge.window()), edge.label());
        }
        // Neither the main window's tiles nor a window's are a drawer's.
        let mut main: egui_tiles::Tiles<P> = egui_tiles::Tiles::default();
        assert_eq!(Edge::of_tile(main.insert_pane(P::Log)), None);
        let (_, tile) = windows::Detached::new(3, P::Log);
        assert_eq!(Edge::of_tile(tile), None);
    }

    #[test]
    fn a_drawer_that_opens_takes_the_commands_and_gives_them_back() {
        let mut d = Drawers::<P>::default();
        let mut s = shell();
        let main = TileId::from_u64(7);
        s.focused_pane = Some(main);
        let places = layout::insert(&mut d.get_mut(Edge::Left).tree, P::List, None);
        d.settle(&mut s);
        assert!(!d.get(Edge::Left).open);
        assert!(d.hides(places));
        d.toggle(&mut s, Edge::Left);
        assert!(d.get(Edge::Left).open);
        assert_eq!(s.focused_pane, Some(places));
        d.toggle(&mut s, Edge::Left);
        assert!(!d.get(Edge::Left).open);
        assert_eq!(s.focused_pane, Some(main));
        // Opened from another drawer that then closes first: commands do
        // not go back to a pane that no longer shows.
        let log = layout::insert(&mut d.get_mut(Edge::Bottom).tree, P::Log, None);
        d.toggle(&mut s, Edge::Left);
        d.toggle(&mut s, Edge::Bottom);
        assert_eq!(s.focused_pane, Some(log));
        d.toggle(&mut s, Edge::Left);
        assert_eq!(s.focused_pane, Some(log));
        d.toggle(&mut s, Edge::Bottom);
        assert_eq!(s.focused_pane, None);
    }

    #[test]
    fn a_drawer_whose_last_pane_goes_closes_and_an_empty_one_can_open() {
        let mut d = Drawers::<P>::default();
        let mut s = shell();
        // Empty, it opens to offer the kinds of pane.
        d.toggle(&mut s, Edge::Right);
        assert!(d.get(Edge::Right).open);
        assert_eq!(s.focused_pane, None);
        let log = layout::insert(&mut d.get_mut(Edge::Right).tree, P::Log, None);
        d.settle(&mut s);
        assert!(d.get(Edge::Right).open);
        layout::apply(&mut d.get_mut(Edge::Right).tree, log, layout::PaneOp::Close).unwrap();
        d.settle(&mut s);
        assert!(!d.get(Edge::Right).open);
    }

    #[test]
    fn a_drawer_keeps_its_split_and_gives_the_commands_to_the_pane_used_last() {
        let mut d = Drawers::<P>::default();
        let mut s = shell();
        let tree = &mut d.get_mut(Edge::Bottom).tree;
        let a = layout::insert(tree, P::List, None);
        let b = layout::insert(tree, P::Log, None);
        layout::apply(tree, b, layout::PaneOp::SplitRight).unwrap();
        d.settle(&mut s);
        let tree = &d.get(Edge::Bottom).tree;
        assert_eq!(layout::panes_in_order(tree), vec![a, b]);
        assert_ne!(tree.tiles.parent_of(a), tree.tiles.parent_of(b));
        // Opened for the first time, the first panel's pane takes them.
        d.toggle(&mut s, Edge::Bottom);
        assert_eq!(s.focused_pane, Some(a));
        // Then the one clicked last, after the drawer was hidden.
        s.focused_pane = Some(b);
        d.settle(&mut s);
        d.toggle(&mut s, Edge::Bottom);
        assert_eq!(s.focused_pane, None);
        d.toggle(&mut s, Edge::Bottom);
        assert_eq!(s.focused_pane, Some(b));
        // Unless it was closed since.
        layout::apply(&mut d.get_mut(Edge::Bottom).tree, b, layout::PaneOp::Close).unwrap();
        d.toggle(&mut s, Edge::Bottom);
        d.toggle(&mut s, Edge::Bottom);
        assert_eq!(s.focused_pane, Some(a));
    }

    #[test]
    fn a_drawer_whose_panes_all_went_starts_afresh() {
        let mut d = Drawers::<P>::default();
        let mut s = shell();
        let tree = &mut d.get_mut(Edge::Left).tree;
        let a = layout::insert(tree, P::List, None);
        layout::apply(tree, a, layout::PaneOp::SplitDown).unwrap();
        for pane in layout::panes_in_order(tree) {
            layout::apply(tree, pane, layout::PaneOp::Close).unwrap();
        }
        d.settle(&mut s);
        let tree = &mut d.get_mut(Edge::Left).tree;
        assert_eq!(tree.root, None);
        assert_eq!(tree.tiles.tile_ids().count(), 0);
        let new = layout::insert(tree, P::Log, None);
        assert_eq!(layout::place(tree, new).tabs, 1);
        assert_eq!(tree.tiles.parent_of(new), tree.root);
    }

    #[test]
    fn a_split_drawer_is_saved_as_it_is() {
        let mut d = Drawers::<P>::default();
        let tree = &mut d.get_mut(Edge::Right).tree;
        let a = layout::insert(tree, P::List, None);
        layout::apply(tree, a, layout::PaneOp::SplitDown).unwrap();
        let json = serde_json::to_string(&d).unwrap();
        let back = serde_json::from_str::<Drawers<P>>(&json)
            .unwrap()
            .restored();
        let (was, is) = (&d.get(Edge::Right).tree, &back.get(Edge::Right).tree);
        assert_eq!(layout::panes_in_order(is), layout::panes_in_order(was));
        let [x, y] = layout::panes_in_order(is)[..] else {
            panic!("two panes")
        };
        assert_ne!(is.tiles.parent_of(x), is.tiles.parent_of(y));
    }

    #[test]
    fn drawers_are_saved_and_keep_to_their_ids() {
        let mut d = Drawers::<P>::default();
        let mut s = shell();
        let list = layout::insert(&mut d.get_mut(Edge::Left).tree, P::List, None);
        d.toggle(&mut s, Edge::Left);
        let json = serde_json::to_string(&d).unwrap();
        let mut back = serde_json::from_str::<Drawers<P>>(&json)
            .unwrap()
            .restored();
        assert!(back.get(Edge::Left).open);
        assert!(!back.get(Edge::Bottom).open);
        assert_eq!(back.get(Edge::Left).showing(), Some(list));
        let new = layout::insert(&mut back.get_mut(Edge::Left).tree, P::Log, None);
        assert_eq!(Edge::of_tile(new), Some(Edge::Left));
        assert_ne!(new, list);
    }
}
