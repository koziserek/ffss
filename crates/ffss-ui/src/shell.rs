//! How a tree of panes is drawn: the tabs, the header of a pane with its
//! type switch, and the ☰ and ➕ menus that change the layout.
//!
//! In focus mode ([`Shell::only_panes`]) the main window draws neither the
//! tabs nor the line of controls of a pane: only what the panes show.
//! The user can also leave out one kind of bar at a time ([`Hidden`]):
//! the tabs of the panels and the lines of controls of the panes, in
//! every window, and the status bar, the workspace tabs and the bar of
//! the function keys, which are the app's to leave out.
//!
//! What is *in* a pane is the app's: it implements [`Host`], and gets a
//! [`Head`] to put the pane's own controls and content into. What the
//! menus ask for is queued in the [`Shell`] as [`Ask`]s, which the
//! [`crate::desk::Desk`] carries out after the frame is drawn.

use std::collections::HashMap;

use egui::Ui;
use egui_tiles::{TileId, Tiles, UiResponse};

use crate::drawers::Edge;
use crate::layout::{self, PaneOp, Place};
use crate::pane::{self, Kind, Modules, Pane, PaneNames};
use crate::windows::{self, MoveTo};

/// What the interface is asked to do to its panes, workspaces and
/// windows. A menu, a shortcut and the command search all ask the same
/// way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask<K> {
    /// A change to the layout around a pane: the one given, else the one
    /// last clicked.
    Pane { op: PaneOp, tile: Option<TileId> },
    /// A new pane of `kind`, as a tab of the panel `into`, or of the
    /// biggest panel of the workspace that shows.
    AddPane { kind: K, into: Option<TileId> },
    /// A new pane of `kind` in the drawer at `edge`, which then shows.
    AddToDrawer { edge: Edge, kind: K },
    /// Move a pane to another window, or to a drawer.
    MovePane { tile: Option<TileId>, to: MoveTo },
    /// Show the drawer at an edge of the main window, or hide it.
    ToggleDrawer(Edge),
    /// Show a workspace, and the pane of `tile` in it or in the window
    /// the pane has to itself.
    GoTo {
        workspace: Option<usize>,
        tile: Option<TileId>,
    },
    /// A copy of the workspace that shows.
    NewWorkspace,
    /// A workspace without any pane.
    NewEmptyWorkspace,
    /// Close a workspace with all its panes: the one that shows, when
    /// none is given.
    CloseWorkspace(Option<usize>),
    /// Give the workspace that shows the layout it started with.
    ResetLayout,
    /// Show the workspace after the one that shows, or the one before
    /// it. After the last comes the first.
    StepWorkspace { forward: bool },
    /// Show the workspace at this place among the tabs, counted from 0.
    Workspace(usize),
    /// Show the tab after the one that shows in the panel of the pane
    /// last clicked, or the one before it. After the last comes the
    /// first.
    StepTab { forward: bool },
}

/// A part of the interface that the user can leave out, one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    /// The line at the bottom of the main window.
    Status,
    /// The tabs of the workspaces.
    Workspaces,
    /// The tabs of every panel.
    Tabs,
    /// The line of controls of every pane.
    Tools,
    /// The line at the very bottom of the main window that says what the
    /// function keys do. It starts left out.
    Keys,
}

impl Bar {
    pub const ALL: [Bar; 5] = [
        Bar::Status,
        Bar::Workspaces,
        Bar::Tabs,
        Bar::Tools,
        Bar::Keys,
    ];

    /// A stable name, for the keys the user gives it.
    pub fn id(self) -> &'static str {
        match self {
            Bar::Status => "view.status_bar",
            Bar::Workspaces => "view.workspace_bar",
            Bar::Tabs => "view.tab_bars",
            Bar::Tools => "view.toolbars",
            Bar::Keys => "view.key_bar",
        }
    }

    /// What its tick in a menu says.
    pub fn name(self) -> &'static str {
        match self {
            Bar::Status => "Status bar",
            Bar::Workspaces => "Workspace bar",
            Bar::Tabs => "Tab bars",
            Bar::Tools => "Toolbars",
            Bar::Keys => "Function key bar",
        }
    }

    /// The name in the command search.
    pub fn label(self) -> &'static str {
        match self {
            Bar::Status => "View: show or hide the status bar",
            Bar::Workspaces => "View: show or hide the workspace bar",
            Bar::Tabs => "View: show or hide the tab bars of the panels",
            Bar::Tools => "View: show or hide the toolbars of the panes",
            Bar::Keys => "View: show or hide the bar of the function keys, F1 to F10",
        }
    }
}

/// The bars the user chose to leave out. Kept between runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Hidden {
    status: bool,
    workspaces: bool,
    tabs: bool,
    tools: bool,
    /// The bar of the function keys is left out until the user asks
    /// for it, also in a state saved before there was one.
    keys: bool,
}

impl Default for Hidden {
    fn default() -> Self {
        Hidden {
            status: false,
            workspaces: false,
            tabs: false,
            tools: false,
            keys: true,
        }
    }
}

impl Hidden {
    /// Whether the user left this bar out.
    pub fn is(&self, bar: Bar) -> bool {
        match bar {
            Bar::Status => self.status,
            Bar::Workspaces => self.workspaces,
            Bar::Tabs => self.tabs,
            Bar::Tools => self.tools,
            Bar::Keys => self.keys,
        }
    }

    /// Leaves a bar out, or shows it again.
    pub fn set(&mut self, bar: Bar, hidden: bool) {
        match bar {
            Bar::Status => self.status = hidden,
            Bar::Workspaces => self.workspaces = hidden,
            Bar::Tabs => self.tabs = hidden,
            Bar::Tools => self.tools = hidden,
            Bar::Keys => self.keys = hidden,
        }
    }
}

/// A command of the interface's own that a menu shows the keys of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellCmd<K> {
    Pane(PaneOp),
    AddPane(K),
    MoveToNewWindow,
    MoveToMainWindow,
    MoveToDrawer(Edge),
}

/// What the panes of every window share with the interface: which pane
/// commands act on, which kinds are on offer, and what was asked for.
/// An app keeps one, in the state its panes draw from.
#[derive(Debug)]
pub struct Shell<K> {
    /// The pane last clicked: the one pane commands act on.
    pub focused_pane: Option<TileId>,
    /// The pane kinds the user chose to be offered, in their order.
    pub modules: Modules<K>,
    /// The windows open beside the main one, by their numbers.
    pub windows: Vec<u64>,
    /// What was asked for and not yet done.
    pub asks: Vec<Ask<K>>,
    /// The panes that got another tile as they went to another window,
    /// each as the tile before and the tile after. They wait here for the
    /// app to take: what it keeps by tile goes with the pane.
    pub moved: Vec<(TileId, TileId)>,
    /// Focus mode: the main window shows only its panes, without their
    /// tabs and lines of controls. The app hides its own bars by it.
    pub only_panes: bool,
    /// The bars the user left out one by one. Those of the panes are
    /// left out in every window; the app leaves out its own by it.
    pub hidden: Hidden,
}

impl<K> Default for Shell<K> {
    fn default() -> Self {
        Shell {
            focused_pane: None,
            modules: Modules::default(),
            windows: Vec::new(),
            asks: Vec::new(),
            moved: Vec::new(),
            only_panes: false,
            hidden: Hidden::default(),
        }
    }
}

impl<K> Shell<K> {
    pub fn ask(&mut self, ask: Ask<K>) {
        self.asks.push(ask);
    }

    /// Whether a bar is drawn in the main window: neither left out by
    /// the user nor by focus mode.
    pub fn shows(&self, bar: Bar) -> bool {
        !self.only_panes && !self.hidden.is(bar)
    }
}

/// The app, as the panes see it.
pub trait Host<P: Pane> {
    fn shell(&mut self) -> &mut Shell<P::Kind>;

    /// The first shortcut of a command of the interface, as text, or ""
    /// when it has none: shown beside its menu entry.
    fn keys(&self, cmd: ShellCmd<P::Kind>) -> String;

    /// Draws a pane: its own controls into [`Head::bar`], and what it
    /// shows into [`Head::body`].
    fn pane_ui(&mut self, head: Head<'_>, tile: TileId, pane: &mut P);

    /// Something to say after a pane's name on its tab, such as how many
    /// things it lists.
    fn tab_note(&mut self, _pane: &P) -> Option<String> {
        None
    }
}

pub struct TreeBehavior<'a, P: Pane, H: Host<P>> {
    pub host: &'a mut H,
    /// The names of this tree's panes; a tab's right-click menu edits them.
    pub names: &'a mut PaneNames,
    /// Where each pane sits, for its ☰ menu. Worked out before drawing,
    /// because drawing a pane does not get to see the tree.
    pub places: HashMap<TileId, Place>,
    /// Draw no tabs over the panels.
    pub no_tabs: bool,
    /// Draw no lines of controls over the panes.
    pub no_tools: bool,
    kind: std::marker::PhantomData<P>,
}

impl<'a, P: Pane, H: Host<P>> TreeBehavior<'a, P, H> {
    pub fn new(host: &'a mut H, tree: &egui_tiles::Tree<P>, names: &'a mut PaneNames) -> Self {
        names.prune(tree);
        let places = tree
            .tiles
            .iter()
            .filter(|(_, t)| matches!(t, egui_tiles::Tile::Pane(_)))
            .map(|(id, _)| (*id, layout::place(tree, *id)))
            .collect();
        TreeBehavior {
            host,
            names,
            places,
            no_tabs: false,
            no_tools: false,
            kind: std::marker::PhantomData,
        }
    }
}

/// Space between a corner button and the panel's right edge.
const CORNER_MARGIN: f32 = 2.0;

/// Space between a pane's edge and what it shows, so text does not touch
/// the line between two panes.
pub const PANE_MARGIN: i8 = 6;
/// What a pane's list of kinds keeps clear below the bar: its own frame
/// and a little of the window under it.
const KIND_LIST_EDGE: f32 = 24.0;

/// Space above a pane's line of controls and, the same again, between that
/// line and the rule under it.
const BAR_PAD: f32 = 4.0;

/// The side of the square ➕ and ☰ buttons in a panel's right corner. Both
/// use it, so they line up at any font size.
pub fn corner_button_side(style: &egui::Style) -> f32 {
    let text = egui::TextStyle::Button.resolve(style).size;
    (text + 2.0 * style.spacing.button_padding.y)
        .max(style.spacing.interact_size.y)
        .round()
}

#[derive(Clone, Copy)]
enum CornerIcon {
    Plus,
    Menu,
}

/// A square button at the right edge of `ui`, drawn with lines rather than
/// a font glyph, so it looks the same in every font.
fn corner_button(ui: &mut Ui, icon: CornerIcon, sense: egui::Sense, label: &str) -> egui::Response {
    let side = corner_button_side(ui.style());
    // Right-to-left: the margin first puts it at the panel's right edge.
    ui.add_space(CORNER_MARGIN);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    let label = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    if ui.is_rect_visible(rect) {
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let v = if open {
            ui.visuals().widgets.open
        } else {
            *ui.style().interact(&response)
        };
        ui.painter().rect(
            rect,
            v.corner_radius,
            v.weak_bg_fill,
            v.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let c = rect.center();
        let r = (side * 0.28).round();
        let stroke = egui::Stroke::new((side / 12.0).max(1.5), v.fg_stroke.color);
        let p = ui.painter();
        match icon {
            CornerIcon::Plus => {
                p.line_segment([c - egui::vec2(r, 0.0), c + egui::vec2(r, 0.0)], stroke);
                p.line_segment([c - egui::vec2(0.0, r), c + egui::vec2(0.0, r)], stroke);
            }
            CornerIcon::Menu => {
                let gap = (r * 0.75).round();
                for dy in [-gap, 0.0, gap] {
                    let y = c.y + dy;
                    p.line_segment([egui::pos2(c.x - r, y), egui::pos2(c.x + r, y)], stroke);
                }
            }
        }
    }
    response
}

impl<P: Pane, H: Host<P>> egui_tiles::Behavior<P> for TreeBehavior<'_, P, H> {
    fn tab_title_for_pane(&mut self, pane: &P) -> egui::WidgetText {
        format!("{} {}", pane.kind().icon(), pane.default_title()).into()
    }

    fn tab_title_for_tile(&mut self, tiles: &Tiles<P>, tile_id: TileId) -> egui::WidgetText {
        match tiles.get(tile_id) {
            Some(egui_tiles::Tile::Pane(pane)) => {
                let name = pane::title(pane, self.names.get(tile_id));
                let icon = pane.kind().icon();
                match self.host.tab_note(pane) {
                    Some(note) => format!("{icon} {name} ({note})").into(),
                    None => format!("{icon} {name}").into(),
                }
            }
            Some(egui_tiles::Tile::Container(c)) => format!("{:?}", c.kind()).into(),
            None => "".into(),
        }
    }

    /// A tab's gestures beyond picking it: a double click maximizes its
    /// panel or brings the others back, a middle click closes it, and a
    /// right click opens a menu to rename it.
    fn on_tab_button(
        &mut self,
        tiles: &mut Tiles<P>,
        tile_id: TileId,
        button_response: egui::Response,
    ) -> egui::Response {
        let Some(egui_tiles::Tile::Pane(pane)) = tiles.get(tile_id) else {
            return button_response;
        };
        let tile = Some(tile_id);
        if button_response.clicked() {
            self.host.shell().focused_pane = tile;
        }
        if button_response.double_clicked() {
            let op = PaneOp::ToggleMaximize;
            self.host.shell().ask(Ask::Pane { op, tile });
        }
        if button_response.middle_clicked() {
            let op = PaneOp::Close;
            self.host.shell().ask(Ask::Pane { op, tile });
        }
        // The menu opens with the cursor in the name, ready to type.
        let focus_id = button_response.id.with("focus-name");
        if button_response.secondary_clicked() {
            self.host.shell().focused_pane = tile;
            button_response
                .ctx
                .data_mut(|d| d.insert_temp(focus_id, true));
        }
        let place = self.places.get(&tile_id).copied().unwrap_or_default();
        // A click in the name must not close the menu.
        egui::Popup::context_menu(&button_response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(200.0);
                let mut name = self.names.get(tile_id).unwrap_or_default().to_owned();
                let r = ui
                    .add(
                        egui::TextEdit::singleline(&mut name)
                            .hint_text(pane.default_title())
                            .desired_width(f32::INFINITY),
                    )
                    .on_hover_text("The name on this tab. Leave it empty for the usual one.");
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Tab name")
                });
                if ui.data_mut(|d| d.remove_temp::<bool>(focus_id)).is_some() {
                    r.request_focus();
                }
                if r.changed() {
                    self.names.set(tile_id, &name);
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ui.close();
                }
                ui.separator();
                let mut item = |ui: &mut Ui, op: PaneOp, label: &str| {
                    let keys = self.host.keys(ShellCmd::Pane(op));
                    let b = egui::Button::new(label).shortcut_text(keys);
                    if ui.add(b).clicked() {
                        self.host.shell().ask(Ask::Pane { op, tile });
                        ui.close();
                    }
                };
                let maximize = if place.maximized {
                    "Restore layout"
                } else {
                    "Maximize"
                };
                item(ui, PaneOp::ToggleMaximize, maximize);
                item(ui, PaneOp::Close, "Close tab");
            });
        button_response
    }

    fn pane_ui(&mut self, ui: &mut Ui, tile_id: TileId, pane: &mut P) -> UiResponse {
        // A click anywhere in a pane makes it the one pane commands act on.
        if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(ui.max_rect()) {
            self.host.shell().focused_pane = Some(tile_id);
        }
        if self.no_tools {
            // The pane still puts its controls somewhere: into a line
            // that is not drawn and takes no clicks.
            let full = ui.available_rect_before_wrap();
            let line = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), 0.0));
            let bar = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("bar")
                    .max_rect(line)
                    .invisible(),
            );
            let top = full.top();
            let hidden = true;
            (self.host).pane_ui(
                Head {
                    ui,
                    bar,
                    top,
                    hidden,
                },
                tile_id,
                pane,
            );
            return UiResponse::None;
        }
        let place = self.places.get(&tile_id).copied().unwrap_or_default();

        // The ☰ button keeps the top right corner, whatever the toolbar
        // beside it does.
        let full = ui.available_rect_before_wrap();
        let side = corner_button_side(ui.style());
        let top = full.top() + BAR_PAD;
        let corner = egui::Rect::from_min_max(
            egui::pos2(full.right() - side - CORNER_MARGIN, top),
            egui::pos2(full.right(), top + side),
        );
        let mut corner_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("corner")
                .max_rect(corner)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let menu = corner_button(
            &mut corner_ui,
            CornerIcon::Menu,
            egui::Sense::click_and_drag(),
            "Pane menu",
        )
        .on_hover_text("Pane menu. Drag to move this pane.");
        let drag = menu.drag_started();
        egui::Popup::menu(&menu).show(|ui| {
            pane_menu(ui, self.host, tile_id, place);
        });

        // One line for the type switch and the pane's own controls. It
        // wraps onto further lines only when the pane is too narrow.
        let bar_rect = egui::Rect::from_min_max(
            egui::pos2(full.left() + f32::from(PANE_MARGIN), top),
            egui::pos2(corner.left() - ui.spacing().item_spacing.x, top + side),
        );
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("bar")
                .max_rect(bar_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)),
        );
        // Blender-style editor type switch.
        let mut kind = pane.kind();
        // The list is as tall as its entries when the window has the room
        // below the bar, and scrolls only when it has not.
        let below = bar.ctx().content_rect().bottom() - bar_rect.bottom();
        let list_height = (below - KIND_LIST_EDGE).max(bar.spacing().combo_height);
        egui::ComboBox::from_id_salt(("pane-kind", tile_id))
            .selected_text(pane::icon_text(kind, &bar))
            .width(36.0)
            .height(list_height)
            .show_ui(&mut bar, |ui| {
                // A pane of a hidden kind still names its own.
                let shown = pane.kind();
                let modules = &self.host.shell().modules;
                for k in modules.all() {
                    if k == shown || modules.shows(k) {
                        let atoms = pane::atoms(k, ui);
                        ui.selectable_value(&mut kind, k, atoms);
                    }
                }
            })
            .response
            .on_hover_text("Change what this pane shows");
        if kind != pane.kind() {
            *pane = P::new(kind);
        }
        let hidden = false;
        let head = Head {
            ui,
            bar,
            top,
            hidden,
        };
        self.host.pane_ui(head, tile_id, pane);
        if drag {
            UiResponse::DragStarted
        } else {
            UiResponse::None
        }
    }

    fn top_bar_right_ui(
        &mut self,
        _tiles: &Tiles<P>,
        ui: &mut Ui,
        tile_id: TileId,
        _tabs: &egui_tiles::Tabs,
        _scroll_offset: &mut f32,
    ) {
        let add = corner_button(ui, CornerIcon::Plus, egui::Sense::click(), "Add pane")
            .on_hover_text("Add a pane here");
        egui::Popup::menu(&add).show(|ui| add_pane_menu(ui, self.host.shell(), Some(tile_id)));
    }

    /// The room after the last tab opens the ➕ menu on a right click.
    fn tab_bar_trailing_ui(
        &mut self,
        _tiles: &Tiles<P>,
        ui: &mut Ui,
        tile_id: TileId,
        _tabs: &egui_tiles::Tabs,
    ) {
        // The tabs scroll, so the room left is up to the edge of what
        // shows. It is not laid out: that would make the tabs wider, and
        // the scroll area then makes room for arrows, frame after frame.
        let left = ui.cursor().left();
        let right = ui.clip_rect().right().max(left);
        let bar = ui.max_rect();
        let rect = egui::Rect::from_x_y_ranges(left..=right, bar.y_range());
        // Clicks only: a drag still goes to the bar below, which moves the panel.
        let room = ui.interact(
            rect,
            ui.scope_id().with("tab-bar-room"),
            egui::Sense::click(),
        );
        let room = room.on_hover_text("Right-click to add a pane here");
        room.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Tab bar"));
        egui::Popup::context_menu(&room)
            .show(|ui| add_pane_menu(ui, self.host.shell(), Some(tile_id)));
    }

    fn is_tab_bar_visible(&self, _tile_id: TileId, _tabs: &egui_tiles::Tabs) -> bool {
        !self.no_tabs
    }

    fn is_tab_closable(&self, _tiles: &Tiles<P>, _tile_id: TileId) -> bool {
        true
    }

    /// Tall enough for the tab titles at any font size.
    fn tab_bar_height(&self, style: &egui::Style) -> f32 {
        let text = egui::TextStyle::Button.resolve(style).size;
        (text + 10.0).max(24.0)
    }

    fn simplification_options(&self) -> egui_tiles::SimplificationOptions {
        egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        }
    }
}

/// The kinds of pane on offer, each adding a pane as a tab of the panel
/// `into`, or of the workspace that shows when there is none.
pub fn add_pane_menu<K: Kind>(ui: &mut Ui, shell: &mut Shell<K>, into: Option<TileId>) {
    let offered: Vec<K> = shell.modules.offered().collect();
    for kind in offered {
        if ui.button(pane::atoms(kind, ui)).clicked() {
            shell.ask(Ask::AddPane { kind, into });
        }
    }
}

/// Whether a tree has no pane left in it.
pub fn is_empty<P>(tree: &egui_tiles::Tree<P>) -> bool {
    !(tree.tiles.tiles()).any(|t| matches!(t, egui_tiles::Tile::Pane(_)))
}

/// A workspace without panes: a line that says how to add one, and the ➕
/// menu on a right click anywhere in it.
pub fn empty_workspace<K: Kind>(ui: &mut Ui, shell: &mut Shell<K>) {
    let rect = ui.max_rect();
    let r = ui.interact(
        rect,
        ui.scope_id().with("empty-workspace"),
        egui::Sense::click(),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Empty workspace"));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "This workspace has no panes. Right-click to add one.",
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().weak_text_color(),
    );
    egui::Popup::context_menu(&r).show(|ui| add_pane_menu(ui, shell, None));
}

/// The ☰ menu of a pane: changes to the layout around it.
fn pane_menu<P: Pane, H: Host<P>>(ui: &mut Ui, host: &mut H, tile: TileId, place: Place) {
    host.shell().focused_pane = Some(tile);
    let mut item = |ui: &mut Ui, op: PaneOp, label: &str, enabled: bool, hover: &str| {
        let keys = host.keys(ShellCmd::Pane(op));
        let mut b = egui::Button::new(label);
        if !keys.is_empty() {
            b = b.shortcut_text(keys);
        }
        if ui.add_enabled(enabled, b).on_hover_text(hover).clicked() {
            host.shell().ask(Ask::Pane {
                op,
                tile: Some(tile),
            });
        }
    };
    let what = if place.tabs > 1 {
        "Move this tab into a new panel"
    } else {
        "Open a copy of this pane in a new panel"
    };
    item(
        ui,
        PaneOp::SplitRight,
        "Split right",
        true,
        &format!("{what} to the right"),
    );
    item(
        ui,
        PaneOp::SplitDown,
        "Split down",
        true,
        &format!("{what} below"),
    );
    let (label, hover) = if place.maximized {
        ("Restore layout", "Show all panels again")
    } else {
        ("Maximize", "Show only this panel, until restored")
    };
    item(ui, PaneOp::ToggleMaximize, label, true, hover);
    ui.separator();
    item(
        ui,
        PaneOp::Duplicate,
        "Duplicate as tab",
        true,
        "Open a copy of this pane as another tab here",
    );
    item(
        ui,
        PaneOp::MergeNeighbour,
        "Merge with next panel",
        place.has_neighbour && !place.maximized,
        "Take the panes of the panel next to this one in as tabs",
    );
    ui.separator();
    item(
        ui,
        PaneOp::CloseOthers,
        "Close other tabs",
        place.tabs > 1,
        "Close every other tab of this panel",
    );
    item(ui, PaneOp::Close, "Close", true, "Close this pane");
    ui.separator();
    window_items(ui, host, tile);
}

/// The ☰ menu's entries that move the pane somewhere else: to a new
/// window and each one that is open, and to each drawer.
fn window_items<P: Pane, H: Host<P>>(ui: &mut Ui, host: &mut H, tile: TileId) {
    let here = windows::window_of(tile);
    let mut targets = Vec::new();
    if windows::CAN_DETACH {
        targets.push((MoveTo::NewWindow, "Move to new window".to_owned()));
    }
    let open = windows::CAN_DETACH.then(|| host.shell().windows.clone());
    let open: Vec<u64> = std::iter::once(windows::MAIN)
        .chain(open.unwrap_or_default())
        .collect();
    for w in open.into_iter().filter(|w| *w != here) {
        let to = if w == windows::MAIN {
            MoveTo::Main
        } else {
            MoveTo::Window(w)
        };
        targets.push((to, format!("Move to {}", windows::label(w))));
    }
    for edge in Edge::ALL.into_iter().filter(|e| e.window() != here) {
        targets.push((MoveTo::Drawer(edge), format!("Move to {}", edge.label())));
    }
    for (to, label) in targets {
        let keys = match to {
            MoveTo::NewWindow => host.keys(ShellCmd::MoveToNewWindow),
            MoveTo::Main => host.keys(ShellCmd::MoveToMainWindow),
            MoveTo::Drawer(edge) => host.keys(ShellCmd::MoveToDrawer(edge)),
            MoveTo::Window(_) => String::new(),
        };
        let mut b = egui::Button::new(label);
        if !keys.is_empty() {
            b = b.shortcut_text(keys);
        }
        let hover = match to {
            MoveTo::Drawer(_) => {
                "The pane becomes a tab of that drawer, which slides in from its edge of the \
                 main window and out again."
            }
            MoveTo::Main if Edge::of_window(here).is_some() => {
                "The pane leaves the drawer for the workspace that shows."
            }
            _ => {
                "The pane leaves this window. Closing its new window brings it back to the \
                 main one."
            }
        };
        if ui.add(b).on_hover_text(hover).clicked() {
            host.shell().ask(Ask::MovePane {
                tile: Some(tile),
                to,
            });
        }
    }
}

/// The top of a pane: the line that starts with the type switch, where the
/// pane puts its own controls, and then the room below it for what the
/// pane shows. Controls share that line so that no pane spends a second
/// line on a toolbar.
pub struct Head<'a> {
    ui: &'a mut Ui,
    bar: Ui,
    top: f32,
    /// The line of controls is not drawn: in focus mode, or left out.
    hidden: bool,
}

impl Head<'_> {
    /// Where the pane's controls go, after the type switch. Left to right,
    /// wrapping when the pane is too narrow for them.
    pub fn bar(&mut self) -> &mut Ui {
        &mut self.bar
    }

    /// Whether the line of controls is not drawn: in focus mode, or left
    /// out by the user. What
    /// is put into it then is neither seen nor clicked, and a pane that
    /// has to ask something there asks it in its body.
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Ends the controls and returns the room below them, inside the
    /// pane's margins. A rule goes between the two, as far under the
    /// controls as the pane's top is above them.
    pub fn body(self) -> Ui {
        let Head {
            ui,
            bar,
            top,
            hidden,
        } = self;
        let margin = f32::from(PANE_MARGIN);
        if hidden {
            let rest = ui
                .available_rect_before_wrap()
                .shrink2(egui::vec2(margin, margin / 2.0));
            return ui.new_child(egui::UiBuilder::new().id_salt("body").max_rect(rest));
        }
        let full = ui.max_rect();
        let rule = bar
            .min_rect()
            .bottom()
            .max(top + corner_button_side(ui.style()))
            + BAR_PAD;
        ui.allocate_rect(
            egui::Rect::from_min_max(
                egui::pos2(full.left(), top - BAR_PAD),
                egui::pos2(full.right(), rule),
            ),
            egui::Sense::hover(),
        );
        ui.painter().hline(
            full.x_range(),
            rule,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        let mut rest = ui.available_rect_before_wrap();
        rest.min.x += margin;
        rest.max.x -= margin;
        rest.max.y -= margin / 2.0;
        ui.new_child(egui::UiBuilder::new().id_salt("body").max_rect(rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_left_out_are_kept_and_a_state_saved_before_them_shows_all() {
        let mut hidden = Hidden::default();
        hidden.set(Bar::Tabs, true);
        hidden.set(Bar::Status, true);
        let json = serde_json::to_string(&hidden).unwrap();
        let back: Hidden = serde_json::from_str(&json).unwrap();
        assert_eq!(back, hidden);
        assert!(back.is(Bar::Tabs) && back.is(Bar::Status));
        assert!(!back.is(Bar::Tools) && !back.is(Bar::Workspaces));
        // A state saved by a version that knew fewer bars, or none.
        let old: Hidden = serde_json::from_str(r#"{"tabs":true}"#).unwrap();
        assert!(old.is(Bar::Tabs) && !old.is(Bar::Status));
        // The bar of the function keys starts left out, there too.
        assert!(old.is(Bar::Keys) && Hidden::default().is(Bar::Keys));
        assert_eq!(
            serde_json::from_str::<Hidden>("{}").unwrap(),
            Hidden::default()
        );
    }

    #[test]
    fn focus_mode_leaves_out_every_bar_and_gives_back_what_was_shown() {
        let mut shell = Shell::<crate::testpane::Kind>::default();
        shell.hidden.set(Bar::Tools, true);
        assert!(shell.shows(Bar::Tabs) && !shell.shows(Bar::Tools));
        shell.only_panes = true;
        assert!(Bar::ALL.iter().all(|bar| !shell.shows(*bar)));
        shell.only_panes = false;
        assert!(shell.shows(Bar::Tabs) && !shell.shows(Bar::Tools));
    }
}
