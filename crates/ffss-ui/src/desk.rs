//! Everything the panes of an app lie on: its named workspaces, each
//! with a layout of its own, and the windows beside the main one.
//!
//! The [`Desk`] draws them, carries out what the menus, shortcuts and
//! searches asked for ([`Ask`]), and is saved with the app as it is, so
//! the next start shows the same panes in the same places.
//!
//! Two searches go with it, both in the command search's box
//! ([`crate::palette`]): one that goes to a workspace or to a pane by
//! what its tab says ([`Desk::search_entries`]), and one that adds a pane
//! of a kind ([`new_pane_entries`]).

use egui_tiles::{Tile, TileId, Tiles, Tree};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::layout::{self, PaneOp};
use crate::palette::{Entry, Words};
use crate::pane::{self, Kind, Modules, Pane, PaneNames};
use crate::shell::{self, Ask, Bar, Host, Shell, TreeBehavior};
use crate::windows::{self, Detached, MoveTo};

/// A named layout of panes. The top bar has a tab for each.
#[derive(Serialize, Deserialize)]
#[serde(bound(serialize = "P: Serialize", deserialize = "P: DeserializeOwned"))]
pub struct Workspace<P> {
    pub name: String,
    pub tree: Tree<P>,
    /// The names the user gave to panes of this workspace.
    #[serde(default)]
    pub names: PaneNames,
}

impl<P> Workspace<P> {
    /// A workspace of the tiles `build` puts together; it returns the
    /// root. `n` tells its tree from every other: see [`Desk::take_id`].
    pub fn new(name: &str, n: usize, build: impl FnOnce(&mut Tiles<P>) -> TileId) -> Self {
        let mut tiles = Tiles::default();
        let root = build(&mut tiles);
        Workspace {
            name: name.to_owned(),
            tree: tree_id(n, root, tiles),
            names: PaneNames::default(),
        }
    }
}

fn tree_id<P>(n: usize, root: TileId, tiles: Tiles<P>) -> Tree<P> {
    Tree::new(egui::Id::unique(("workspace", n)), root, tiles)
}

/// A pane in a tab group of its own, as a workspace is put together.
pub fn panel<P>(tiles: &mut Tiles<P>, panes: Vec<P>) -> TileId {
    let ids = panes.into_iter().map(|p| tiles.insert_pane(p)).collect();
    tiles.insert_tab_tile(ids)
}

/// Gives the children of a split their shares of its room.
pub fn set_shares<P>(tiles: &mut Tiles<P>, linear: TileId, shares: &[(TileId, f32)]) {
    if let Some(Tile::Container(egui_tiles::Container::Linear(l))) = tiles.get_mut(linear) {
        for (id, s) in shares {
            l.shares.set_share(*id, *s);
        }
    }
}

/// What carrying out an [`Ask`] has to say: something for the status
/// line, or as an error why nothing was done.
pub type Said = Result<Option<String>, String>;

/// The workspaces and windows of an app.
#[derive(Serialize, Deserialize)]
#[serde(bound(serialize = "P: Serialize", deserialize = "P: DeserializeOwned"))]
pub struct Desk<P> {
    pub workspaces: Vec<Workspace<P>>,
    /// The workspace the main window shows.
    pub active: usize,
    /// Windows beside the main one, each with panes of its own. They stay
    /// open whichever workspace the main window shows.
    #[serde(default = "Vec::new")]
    pub windows: Vec<Detached<P>>,
    /// The number the next new tree is told apart by.
    next_id: usize,
    /// A window to bring to the front on the next frame.
    #[serde(skip)]
    raise: Option<egui::ViewportId>,
}

impl<P: Pane> Desk<P> {
    /// A desk of these workspaces, the first of them showing. There has
    /// to be one.
    pub fn new(workspaces: Vec<Workspace<P>>) -> Self {
        assert!(!workspaces.is_empty(), "a desk has a workspace");
        Desk {
            next_id: workspaces.len(),
            workspaces,
            active: 0,
            windows: Vec::new(),
            raise: None,
        }
    }

    /// Puts right what saving does not keep. `None` for a saved desk
    /// without a workspace, which cannot be shown.
    pub fn restored(mut self) -> Option<Self> {
        if self.workspaces.is_empty() {
            return None;
        }
        self.active = self.active.min(self.workspaces.len() - 1);
        self.windows = (self.windows.into_iter())
            .map(Detached::restored)
            .filter(Detached::has_panes)
            .collect();
        Some(self)
    }

    /// A number no tree of this desk has had: for a new [`Workspace`].
    pub fn take_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Every tree: the workspaces', then the windows'.
    pub fn trees(&self) -> impl Iterator<Item = &Tree<P>> {
        (self.workspaces.iter().map(|w| &w.tree)).chain(self.windows.iter().map(|w| &w.tree))
    }

    pub fn trees_mut(&mut self) -> impl Iterator<Item = &mut Tree<P>> {
        (self.workspaces.iter_mut().map(|w| &mut w.tree))
            .chain(self.windows.iter_mut().map(|w| &mut w.tree))
    }

    /// The tree of a window: the active workspace's for the main one.
    pub fn tree_mut(&mut self, window: u64) -> Option<&mut Tree<P>> {
        if window == windows::MAIN {
            return Some(&mut self.workspaces[self.active].tree);
        }
        (self.windows.iter_mut())
            .find(|w| w.id == window)
            .map(|w| &mut w.tree)
    }

    /// The names of a window's panes: the active workspace's for the main
    /// one.
    fn names_mut(&mut self, window: u64) -> Option<&mut PaneNames> {
        if window == windows::MAIN {
            return Some(&mut self.workspaces[self.active].names);
        }
        (self.windows.iter_mut())
            .find(|w| w.id == window)
            .map(|w| &mut w.names)
    }

    /// The pane of a tile that is on screen: in the workspace that shows
    /// or in a window of its own.
    pub fn pane_mut(&mut self, tile: TileId) -> Option<&mut P> {
        match self.tree_mut(windows::window_of(tile))?.tiles.get_mut(tile) {
            Some(Tile::Pane(pane)) => Some(pane),
            _ => None,
        }
    }

    /// The pane a pane command acts on: the one given, else the one last
    /// clicked, else the one showing in the main window's biggest panel.
    pub fn target_pane(&mut self, focused: Option<TileId>, tile: Option<TileId>) -> Option<TileId> {
        let wanted = tile.or(focused).filter(|t| self.pane_mut(*t).is_some());
        wanted.or_else(|| {
            let tree = &self.workspaces[self.active].tree;
            layout::biggest_panel(tree).and_then(|g| layout::active_tab(tree, g))
        })
    }

    /// Carries out everything the shell was asked. Returns what there is
    /// to say about it. `reset` makes the layout a workspace of a name
    /// starts with, for [`Ask::ResetLayout`].
    pub fn run_asks(
        &mut self,
        shell: &mut Shell<P::Kind>,
        reset: &dyn Fn(&str, usize) -> Tree<P>,
    ) -> Vec<Result<String, String>> {
        let asks = std::mem::take(&mut shell.asks);
        let mut said = Vec::new();
        for ask in asks {
            match self.apply(ask, shell, reset) {
                Ok(Some(info)) => said.push(Ok(info)),
                Ok(None) => {}
                Err(error) => said.push(Err(error)),
            }
        }
        said
    }

    /// Carries out one [`Ask`].
    pub fn apply(
        &mut self,
        ask: Ask<P::Kind>,
        shell: &mut Shell<P::Kind>,
        reset: &dyn Fn(&str, usize) -> Tree<P>,
    ) -> Said {
        match ask {
            Ask::Pane { op, tile } => {
                let pane = self.target_pane(shell.focused_pane, tile);
                // Closing the pane that commands act on hands that over to
                // the tab that shows in its place, so closing again closes
                // that one.
                let hand_over =
                    op == PaneOp::Close && shell.focused_pane.is_none_or(|f| Some(f) == pane);
                let tree = pane.and_then(|p| self.tree_mut(windows::window_of(p)));
                let (Some(p), Some(tree)) = (pane, tree) else {
                    return Err("No pane to act on".into());
                };
                let group = tree.tiles.parent_of(p);
                layout::apply(tree, p, op)?;
                if hand_over {
                    shell.focused_pane = group.and_then(|g| layout::active_tab(tree, g));
                }
                Ok(None)
            }
            Ask::AddPane { kind, into } => {
                self.insert_pane(P::new(kind), into);
                Ok(None)
            }
            Ask::MovePane { tile, to } => self.move_pane(shell, tile, to).map(|()| None),
            Ask::GoTo { workspace, tile } => self.go_to(shell, workspace, tile).map(|()| None),
            Ask::NewWorkspace => {
                let current = &self.workspaces[self.active];
                let (root, tiles) = (current.tree.root, current.tree.tiles.clone());
                let names = current.names.clone();
                self.push_workspace(root, tiles, names);
                Ok(None)
            }
            Ask::NewEmptyWorkspace => {
                self.push_workspace(None, Tiles::default(), PaneNames::default());
                Ok(None)
            }
            Ask::CloseWorkspace(i) => self.close_workspace(shell, i.unwrap_or(self.active)),
            Ask::ResetLayout => {
                let n = self.take_id();
                let ws = &mut self.workspaces[self.active];
                ws.tree = reset(&ws.name, n);
                ws.names = PaneNames::default();
                Ok(Some("Layout reset".into()))
            }
            Ask::StepWorkspace { forward } => {
                let n = self.workspaces.len();
                self.active = match forward {
                    true => (self.active + 1) % n,
                    false => (self.active + n - 1) % n,
                };
                Ok(None)
            }
            Ask::Workspace(i) => {
                if i >= self.workspaces.len() {
                    return Err(format!("There is no workspace {}", i + 1));
                }
                self.active = i;
                Ok(None)
            }
            Ask::StepTab { forward } => {
                let pane = self.target_pane(shell.focused_pane, None);
                let tree = pane.and_then(|p| self.tree_mut(windows::window_of(p)));
                let (Some(p), Some(tree)) = (pane, tree) else {
                    return Err("No pane to act on".into());
                };
                // Commands act on the tab that shows now.
                if let Some(shown) = layout::step_tab(tree, p, forward) {
                    shell.focused_pane = Some(shown);
                }
                Ok(None)
            }
        }
    }

    /// Moves a pane to another window. Its new window comes to the front.
    fn move_pane(
        &mut self,
        shell: &mut Shell<P::Kind>,
        tile: Option<TileId>,
        to: MoveTo,
    ) -> Result<(), String> {
        if !windows::CAN_DETACH {
            return Err("There are no other windows here".into());
        }
        let pane = (self.target_pane(shell.focused_pane, tile)).ok_or("No pane to act on")?;
        let from = windows::window_of(pane);
        let target = match to {
            MoveTo::NewWindow => None,
            MoveTo::Main => Some(windows::MAIN),
            MoveTo::Window(n) => Some(n),
        };
        if target == Some(from) {
            return Err(format!(
                "The pane is already in the {}",
                windows::label(from)
            ));
        }
        if let Some(n) = target
            && self.tree_mut(n).is_none()
        {
            return Err(format!("There is no {}", windows::label(n)));
        }
        let taken = self
            .tree_mut(from)
            .and_then(|tree| layout::take(tree, pane))
            .ok_or("No pane to act on")?;
        // The name the user gave the pane goes with it.
        let name = self.names_mut(from).and_then(|n| n.take(pane));
        let (window, tile) = match target {
            None => {
                let (w, tile) = Detached::new(windows::free_id(&self.windows), taken);
                let id = w.id;
                self.windows.push(w);
                (id, tile)
            }
            Some(n) => {
                let tree = self.tree_mut(n).expect("checked above");
                (n, layout::insert(tree, taken, None))
            }
        };
        if let (Some(name), Some(names)) = (name, self.names_mut(window)) {
            names.set(tile, &name);
        }
        shell.focused_pane = Some(tile);
        shell.moved.push((pane, tile));
        self.raise = Some(match self.windows.iter().find(|w| w.id == window) {
            Some(w) => w.viewport_id(),
            None => egui::ViewportId::ROOT,
        });
        // A window with nothing left in it closes.
        self.windows.retain(Detached::has_panes);
        Ok(())
    }

    /// Closes a window: its panes go back to the main one.
    pub fn dock(&mut self, shell: &mut Shell<P::Kind>, window: u64) {
        let Some(i) = self.windows.iter().position(|w| w.id == window) else {
            return;
        };
        let mut w = self.windows.remove(i);
        let ws = &mut self.workspaces[self.active];
        let into = layout::biggest_panel(&ws.tree);
        for (was, pane, name) in w.take_panes() {
            let tile = layout::insert(&mut ws.tree, pane, into);
            if let Some(name) = name {
                ws.names.set(tile, &name);
            }
            shell.focused_pane = Some(tile);
            shell.moved.push((was, tile));
        }
    }

    /// Adds a workspace of these tiles after the others, and shows it. An
    /// empty one has no root.
    fn push_workspace(&mut self, root: Option<TileId>, tiles: Tiles<P>, names: PaneNames) {
        let n = self.take_id();
        let mut tree = Tree::empty(egui::Id::unique(("workspace", n)));
        tree.root = root;
        tree.tiles = tiles;
        self.workspaces.push(Workspace {
            name: format!("Workspace {}", self.workspaces.len() + 1),
            tree,
            names,
        });
        self.active = self.workspaces.len() - 1;
    }

    /// Closes the workspace at `i`, with every pane in it. The last one
    /// stays: the window always shows a workspace.
    fn close_workspace(&mut self, shell: &mut Shell<P::Kind>, i: usize) -> Said {
        if i >= self.workspaces.len() {
            return Ok(None);
        }
        if self.workspaces.len() == 1 {
            return Err("The last workspace stays open".into());
        }
        let name = self.workspaces.remove(i).name;
        if i < self.active || self.active >= self.workspaces.len() {
            self.active = self.active.saturating_sub(1);
        }
        // The pane that commands acted on may have gone with it.
        if (shell.focused_pane).is_some_and(|p| windows::window_of(p) == windows::MAIN) {
            shell.focused_pane = None;
        }
        Ok(Some(format!("Closed workspace {name}")))
    }

    /// Shows a workspace, and the pane of `tile` in it or in the window
    /// the pane has to itself. Commands then act on that pane.
    pub fn go_to(
        &mut self,
        shell: &mut Shell<P::Kind>,
        workspace: Option<usize>,
        tile: Option<TileId>,
    ) -> Result<(), String> {
        if let Some(i) = workspace {
            if i >= self.workspaces.len() {
                return Err("That workspace was closed".into());
            }
            self.active = i;
        }
        let Some(tile) = tile else { return Ok(()) };
        let window = match workspace {
            Some(_) => windows::MAIN,
            None => windows::window_of(tile),
        };
        let shown = (self.tree_mut(window)).is_some_and(|tree| layout::reveal(tree, tile));
        if !shown {
            return Err("That pane was closed".into());
        }
        shell.focused_pane = Some(tile);
        // The search was in the main window; the pane may be in another.
        if let Some(w) = self.windows.iter().find(|w| w.id == window) {
            self.raise = Some(w.viewport_id());
        }
        Ok(())
    }

    /// Brings on screen the pane that `rank` gives the lowest number, and
    /// makes it the pane commands act on: one of the workspace that shows
    /// before one in a window of its own, and that before one of another
    /// workspace, which is then shown. Without any, `new` is added to the
    /// workspace that shows.
    pub fn show_pane(
        &mut self,
        shell: &mut Shell<P::Kind>,
        rank: impl Fn(&P) -> Option<u8>,
        new: impl FnOnce() -> P,
    ) -> TileId {
        let ranked = |tree: &Tree<P>, place: u8, workspace: Option<usize>| {
            let panes = tree.tiles.iter().filter_map(|(id, tile)| match tile {
                Tile::Pane(pane) => Some(((rank(pane)?, place, id.0), workspace, *id)),
                _ => None,
            });
            panes.collect::<Vec<_>>()
        };
        let active = self.active;
        let mut found = Vec::new();
        for (i, w) in self.workspaces.iter().enumerate() {
            let place = if i == active { 0 } else { 2 };
            found.extend(ranked(&w.tree, place, Some(i)));
        }
        for w in &self.windows {
            found.extend(ranked(&w.tree, 1, None));
        }
        match found.into_iter().min_by_key(|(key, ..)| *key) {
            Some((_, workspace, tile)) => {
                // It was just found, so there is nothing to say.
                let _ = self.go_to(shell, workspace, Some(tile));
                tile
            }
            None => {
                let tile = layout::insert(&mut self.workspaces[active].tree, new(), None);
                shell.focused_pane = Some(tile);
                tile
            }
        }
    }

    /// Adds `pane` as a tab of the panel `into`, or of the biggest panel
    /// of the workspace that shows. Returns its tile.
    pub fn insert_pane(&mut self, pane: P, into: Option<TileId>) -> TileId {
        let window = into.map_or(windows::MAIN, windows::window_of);
        let (tree, into) = match self.tree_mut(window) {
            Some(tree) => (tree, into),
            None => (&mut self.workspaces[self.active].tree, None),
        };
        layout::insert(tree, pane, into)
    }

    /// Draws the workspace that shows, into the room the bars left.
    pub fn ui<H: Host<P>>(&mut self, ui: &mut egui::Ui, host: &mut H) {
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(2))
            .show(ui, |ui| {
                let ws = &mut self.workspaces[self.active];
                let (tabs, tools) = (
                    host.shell().shows(Bar::Tabs),
                    host.shell().shows(Bar::Tools),
                );
                let mut behavior = TreeBehavior::new(host, &ws.tree, &mut ws.names);
                behavior.no_tabs = !tabs;
                behavior.no_tools = !tools;
                ws.tree.ui(&mut behavior, ui);
                if shell::is_empty(&ws.tree) {
                    shell::empty_workspace(ui, host.shell());
                }
            });
    }

    /// Draws the windows beside the main one. `each` is called in every
    /// window that is one of the system's, before its panes are drawn:
    /// such a window has its own keys, which the app looks at there.
    pub fn show_windows<H: Host<P>>(
        &mut self,
        ctx: &egui::Context,
        host: &mut H,
        mut each: impl FnMut(&egui::Context, &mut H),
    ) {
        if let Some(id) = self.raise.take() {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        }
        self.windows.retain(Detached::has_panes);
        host.shell().windows = self.windows.iter().map(|w| w.id).collect();
        let mut open = std::mem::take(&mut self.windows);
        let mut closed = Vec::new();
        for w in &mut open {
            let (id, builder) = (w.viewport_id(), w.builder());
            let close = ctx.show_viewport_immediate(id, builder, |ui, class| {
                let ctx = ui.ctx().clone();
                // A real window has its own keys and place on screen. One
                // drawn inside the main window (where the system has no
                // windows to give) shares the main window's.
                let own = class != egui::ViewportClass::EmbeddedWindow;
                if own {
                    each(&ctx, host);
                    w.track(&ctx);
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::central_panel(ui.style()).inner_margin(2))
                    .show(ui, |ui| {
                        // Focus mode is the main window's; what the user
                        // left out is left out in every window.
                        let hidden = host.shell().hidden;
                        let mut behavior = TreeBehavior::new(host, &w.tree, &mut w.names);
                        behavior.no_tabs = hidden.is(Bar::Tabs);
                        behavior.no_tools = hidden.is(Bar::Tools);
                        w.tree.ui(&mut behavior, ui);
                    });
                own && ctx.input(|i| i.viewport().close_requested())
            });
            if close {
                closed.push(w.id);
            }
        }
        self.windows = open;
        for id in closed {
            self.dock(host.shell(), id);
        }
    }

    /// The workspace tabs of the top bar, as in Blender's. A click shows
    /// a workspace, a double click renames it, and the ➕ after them adds
    /// one.
    pub fn tabs_ui(&mut self, ui: &mut egui::Ui, shell: &mut Shell<P::Kind>) {
        let mut close = None;
        for (i, ws) in self.workspaces.iter_mut().enumerate() {
            let rename_id = egui::Id::unique(("rename-ws", i));
            // While renaming: the name before editing, and whether the
            // text box has been given focus yet.
            let renaming = ui.data(|d| d.get_temp::<Rename>(rename_id));
            if let Some(rename) = renaming {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut ws.name)
                        .desired_width(100.0)
                        .hint_text("Workspace name"),
                );
                if !rename.focused {
                    // Focus once. Asking every frame would take focus
                    // back after Enter or Escape and never finish.
                    r.request_focus();
                    ui.data_mut(|d| {
                        d.insert_temp(
                            rename_id,
                            Rename {
                                focused: true,
                                ..rename.clone()
                            },
                        )
                    });
                } else if r.lost_focus() {
                    // Escape cancels, and an empty name is not kept.
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) || ws.name.trim().is_empty() {
                        ws.name = rename.original;
                    }
                    ui.data_mut(|d| d.remove::<Rename>(rename_id));
                }
            } else {
                let r = ui.selectable_label(i == self.active, &ws.name);
                if r.clicked() {
                    self.active = i;
                }
                if r.double_clicked() {
                    ui.data_mut(|d| d.insert_temp(rename_id, Rename::start(&ws.name)));
                }
                r.context_menu(|ui| {
                    if ui.button("Rename").clicked() {
                        ui.data_mut(|d| d.insert_temp(rename_id, Rename::start(&ws.name)));
                    }
                    if ui.button("Close workspace").clicked() {
                        close = Some(i);
                    }
                });
            }
        }
        let add = ui
            .button("➕")
            .on_hover_text("New workspace (copy of this one). Right-click for an empty one.");
        if add.clicked() {
            shell.ask(Ask::NewWorkspace);
        }
        if add.secondary_clicked() {
            shell.ask(Ask::NewEmptyWorkspace);
        }
        if let Some(i) = close {
            shell.ask(Ask::CloseWorkspace(Some(i)));
        }
    }

    /// Every place the pane search goes to: the workspaces in the order
    /// of their tabs, each followed by its panes as they lie on screen,
    /// then the panes of the other windows.
    pub fn search_entries(&self) -> Vec<Entry<Ask<P::Kind>>> {
        let mut e = Vec::new();
        for (i, ws) in self.workspaces.iter().enumerate() {
            let go = Ask::GoTo {
                workspace: Some(i),
                tile: None,
            };
            e.push(Entry::new(ws.name.clone(), "workspace", go));
            e.extend(panes_of(&ws.name, &ws.tree, &ws.names, Some(i)));
        }
        for w in &self.windows {
            // "Window 2", as a workspace's name starts a line.
            let name = windows::label(w.id).replacen('w', "W", 1);
            e.extend(panes_of(&name, &w.tree, &w.names, None));
        }
        e
    }
}

/// What the pane search says.
pub const SEARCH_WORDS: Words = Words {
    name: "Search for pane",
    hint: "Search for pane…",
    none: "No matching pane",
};

/// What the list of new panes says.
pub const NEW_PANE_WORDS: Words = Words {
    name: "New pane",
    hint: "New pane: select from list…",
    none: "No matching kind of pane",
};

fn panes_of<P: Pane>(
    place: &str,
    tree: &Tree<P>,
    names: &PaneNames,
    workspace: Option<usize>,
) -> Vec<Entry<Ask<P::Kind>>> {
    let entry = |tile| {
        let Some(Tile::Pane(pane)) = tree.tiles.get(tile) else {
            return None;
        };
        let kind = pane.kind();
        Some(Entry::new(
            format!("{place} › {}", pane::title(pane, names.get(tile))),
            format!("{} {}", kind.icon(), kind.label()),
            Ask::GoTo {
                workspace,
                tile: Some(tile),
            },
        ))
    };
    (layout::panes_in_order(tree).into_iter())
        .filter_map(entry)
        .collect()
}

/// Every kind of pane that can be added now, with the keys that add it:
/// the kinds View > Modules leaves switched on, in the order set there.
pub fn new_pane_entries<K: Kind>(
    modules: &Modules<K>,
    keys: impl Fn(K) -> String,
) -> Vec<Entry<Ask<K>>> {
    (modules.offered())
        .map(|kind| Entry {
            label: format!("{} {}", kind.icon(), kind.label()),
            aside: keys(kind),
            action: Ask::AddPane { kind, into: None },
            atoms: Some(|ui, label| {
                // The label is "icon name": the icon goes into a column
                // of its own, so that the names line up.
                use egui::{AtomExt as _, IntoAtoms as _};
                let (icon, name) = label.split_once(' ').unwrap_or(("", label));
                let height = ui.text_style_height(&egui::TextStyle::Button);
                let width = K::all()
                    .iter()
                    .map(|k| {
                        egui::WidgetText::from(pane::icon_text(*k, ui))
                            .into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Button,
                            )
                            .size()
                            .x
                    })
                    .fold(0.0, f32::max)
                    .ceil();
                let icon = egui::RichText::new(icon.to_owned())
                    .atom_size(egui::vec2(width, height))
                    .atom_align(egui::Align2::CENTER_TOP);
                (icon, name.to_owned()).into_atoms()
            }),
        })
        .collect()
}

/// A workspace tab being renamed.
#[derive(Clone)]
struct Rename {
    original: String,
    focused: bool,
}

impl Rename {
    fn start(name: &str) -> Self {
        Rename {
            original: name.to_owned(),
            focused: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testpane::{Kind as K, Pane as P};

    /// "Browse": List | (Detail, Log tabs). "Other": a Log alone.
    fn desk() -> Desk<P> {
        let browse = Workspace::new("Browse", 0, |tiles| {
            let left = panel(tiles, vec![P::List]);
            let right = panel(tiles, vec![P::Detail(None), P::Log]);
            tiles.insert_horizontal_tile(vec![left, right])
        });
        let other = Workspace::new("Other", 1, |tiles| panel(tiles, vec![P::Log]));
        Desk::new(vec![browse, other])
    }

    fn reset(_name: &str, n: usize) -> Tree<P> {
        Workspace::new("", n, |tiles| panel(tiles, vec![P::List])).tree
    }

    fn panes(tree: &Tree<P>) -> usize {
        layout::panes_in_order(tree).len()
    }

    #[test]
    fn workspaces_and_their_panes_are_listed_by_their_tabs() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        let first = layout::panes_in_order(&desk.workspaces[1].tree)[0];
        desk.workspaces[1].names.set(first, "Night load");
        desk.active = 1;
        let moved = Ask::MovePane {
            tile: Some(layout::panes_in_order(&desk.workspaces[0].tree)[0]),
            to: MoveTo::NewWindow,
        };
        // A pane of a workspace that does not show cannot be moved.
        assert!(desk.apply(moved, &mut shell, &reset).is_ok());
        let labels: Vec<String> = (desk.search_entries().iter())
            .map(|e| e.label.clone())
            .collect();
        assert_eq!(labels[0], "Browse");
        let other = labels.iter().position(|l| l == "Other").unwrap();
        assert!(labels[1..other].iter().all(|l| l.starts_with("Browse › ")));
        // A pane in a window of its own is found too, and a named pane
        // goes by its name.
        assert_eq!(labels.last().unwrap(), "Window 1 › Night load");
    }

    #[test]
    fn a_pane_moves_to_a_window_and_comes_back_when_it_closes() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        let list = layout::panes_in_order(&desk.workspaces[0].tree)[0];
        desk.workspaces[0].names.set(list, "Mine");
        let to_new = Ask::MovePane {
            tile: Some(list),
            to: MoveTo::NewWindow,
        };
        assert_eq!(desk.apply(to_new, &mut shell, &reset), Ok(None));
        assert_eq!(desk.windows.len(), 1);
        assert_eq!(panes(&desk.workspaces[0].tree), 2);
        let there = shell.focused_pane.unwrap();
        assert_eq!(windows::window_of(there), 1);
        assert_eq!(desk.windows[0].names.get(there), Some("Mine"));
        // The app is told which tile the pane has now.
        assert_eq!(shell.moved, [(list, there)]);
        // It is already there.
        let again = Ask::MovePane {
            tile: Some(there),
            to: MoveTo::Window(1),
        };
        assert!(desk.apply(again, &mut shell, &reset).is_err());
        desk.dock(&mut shell, 1);
        assert!(desk.windows.is_empty());
        assert_eq!(panes(&desk.workspaces[0].tree), 3);
        let back = shell.focused_pane.unwrap();
        assert_eq!(desk.workspaces[0].names.get(back), Some("Mine"));
        assert_eq!(shell.moved, [(list, there), (there, back)]);
    }

    #[test]
    fn workspaces_are_added_closed_and_reset_and_the_last_one_stays() {
        let mut desk = desk();
        let mut shell = Shell::<K> {
            asks: vec![Ask::NewWorkspace, Ask::NewEmptyWorkspace],
            ..Default::default()
        };
        assert!(desk.run_asks(&mut shell, &reset).is_empty());
        assert_eq!(desk.workspaces.len(), 4);
        assert_eq!(desk.active, 3);
        assert_eq!(panes(&desk.workspaces[2].tree), 3);
        assert!(shell::is_empty(&desk.workspaces[3].tree));
        // A pane is added to an empty workspace too.
        let add = Ask::AddPane {
            kind: K::Log,
            into: None,
        };
        desk.apply(add, &mut shell, &reset).unwrap();
        assert_eq!(panes(&desk.workspaces[3].tree), 1);
        let said = desk.apply(Ask::CloseWorkspace(None), &mut shell, &reset);
        assert_eq!(said, Ok(Some("Closed workspace Workspace 4".into())));
        assert_eq!(desk.active, 2);
        let said = desk.apply(Ask::ResetLayout, &mut shell, &reset);
        assert_eq!(said, Ok(Some("Layout reset".into())));
        assert_eq!(panes(&desk.workspaces[2].tree), 1);
        for _ in 0..2 {
            desk.apply(Ask::CloseWorkspace(Some(0)), &mut shell, &reset)
                .unwrap();
        }
        assert!(
            desk.apply(Ask::CloseWorkspace(None), &mut shell, &reset)
                .is_err()
        );
        assert_eq!(desk.workspaces.len(), 1);
    }

    #[test]
    fn a_pane_is_shown_where_it_is_or_added_where_there_is_none() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        desk.active = 1;
        // Only the other workspace has a List: it is shown.
        let is_list = |p: &P| matches!(p, P::List).then_some(0);
        let list = desk.show_pane(&mut shell, is_list, || P::List);
        assert_eq!(desk.active, 0);
        assert_eq!(shell.focused_pane, Some(list));
        // No pane shows "x": one is added to the workspace that shows.
        let shows_x = |p: &P| matches!(p, P::Detail(Some(x)) if x == "x").then_some(0);
        let before = panes(&desk.workspaces[0].tree);
        desk.show_pane(&mut shell, shows_x, || P::Detail(Some("x".into())));
        assert_eq!(panes(&desk.workspaces[0].tree), before + 1);
    }

    #[test]
    fn workspaces_are_gone_to_in_turn_and_by_their_place() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        let mut go = |desk: &mut Desk<P>, ask| desk.apply(ask, &mut shell, &reset);
        go(&mut desk, Ask::NewEmptyWorkspace).unwrap();
        assert_eq!(desk.workspaces.len(), 3);
        assert_eq!(go(&mut desk, Ask::Workspace(0)), Ok(None));
        assert_eq!(desk.active, 0);
        // Before the first is the last, and after the last the first.
        let back = Ask::StepWorkspace { forward: false };
        let on = Ask::StepWorkspace { forward: true };
        assert_eq!(go(&mut desk, back), Ok(None));
        assert_eq!(desk.active, 2);
        assert_eq!(go(&mut desk, on), Ok(None));
        assert_eq!(desk.active, 0);
        assert_eq!(go(&mut desk, on), Ok(None));
        assert_eq!(desk.active, 1);
        let said = go(&mut desk, Ask::Workspace(8));
        assert_eq!(said, Err("There is no workspace 9".into()));
        assert_eq!(desk.active, 1);
    }

    #[test]
    fn the_tabs_of_a_panel_show_in_turn() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        let order = layout::panes_in_order(&desk.workspaces[0].tree);
        let (list, detail, log) = (order[0], order[1], order[2]);
        let group = desk.workspaces[0].tree.tiles.parent_of(detail).unwrap();
        let shown = |desk: &Desk<P>| layout::active_tab(&desk.workspaces[0].tree, group);
        shell.focused_pane = Some(detail);
        let on = Ask::StepTab { forward: true };
        let back = Ask::StepTab { forward: false };
        desk.apply(on, &mut shell, &reset).unwrap();
        assert_eq!(shown(&desk), Some(log));
        assert_eq!(shell.focused_pane, Some(log));
        // After the last tab comes the first.
        desk.apply(on, &mut shell, &reset).unwrap();
        assert_eq!(shown(&desk), Some(detail));
        desk.apply(back, &mut shell, &reset).unwrap();
        assert_eq!(shown(&desk), Some(log));
        // A panel with one tab keeps it.
        shell.focused_pane = Some(list);
        desk.apply(on, &mut shell, &reset).unwrap();
        assert_eq!(shell.focused_pane, Some(list));
        assert_eq!(shown(&desk), Some(log));
    }

    #[test]
    fn closing_the_pane_commands_act_on_hands_over_to_the_next_tab() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        let order = layout::panes_in_order(&desk.workspaces[0].tree);
        let (detail, log) = (order[1], order[2]);
        shell.focused_pane = Some(detail);
        let close = Ask::Pane {
            op: PaneOp::Close,
            tile: None,
        };
        desk.apply(close, &mut shell, &reset).unwrap();
        assert_eq!(shell.focused_pane, Some(log));
        assert!(desk.pane_mut(detail).is_none());
    }

    #[test]
    fn a_desk_is_saved_and_comes_back_as_it_was() {
        let mut desk = desk();
        let mut shell = Shell::<K>::default();
        let list = layout::panes_in_order(&desk.workspaces[0].tree)[0];
        let to_new = Ask::MovePane {
            tile: Some(list),
            to: MoveTo::NewWindow,
        };
        desk.apply(to_new, &mut shell, &reset).unwrap();
        desk.active = 1;
        let json = serde_json::to_string(&desk).unwrap();
        let back: Desk<P> = serde_json::from_str::<Desk<P>>(&json)
            .unwrap()
            .restored()
            .unwrap();
        assert_eq!(back.active, 1);
        assert_eq!(back.workspaces.len(), 2);
        assert_eq!(back.windows.len(), 1);
        assert_eq!(panes(&back.workspaces[0].tree), 2);
        // Only the kinds on offer are listed to add.
        let mut modules = Modules::<K>::default();
        modules.set(K::Detail, false);
        let offered = new_pane_entries(&modules, |_| String::new());
        let labels: Vec<&str> = offered.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["📋 List", "📜 Log"]);
    }
}
