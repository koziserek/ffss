//! The ffss desktop app: a file manager as a workspace of rearrangeable
//! panes.
//!
//! - Panes live in a tile tree: drag tabs to split, rearrange or stack
//!   them, and switch any pane's type from its header. A Files pane shows
//!   one folder, and there can be as many as are wanted, side by side.
//! - Several named workspaces, each with its own layout, are kept between
//!   runs.
//! - F3 opens a search over every command; Edit > Keyboard shortcuts
//!   changes the keys of any of them.
//! - A Parent, Preview or Places pane follows the Files pane last used,
//!   or is locked to one: after each frame the app tells the panes which
//!   Files panes there are, and unlocks the ones whose Files pane was
//!   closed (`FfssApp::follow_panes`).
//!
//! The interface itself (panes, workspaces, commands, themes, fonts) is
//! `ffss-ui`, which knows nothing of files. What is known about files is
//! `ffss-core`, which knows nothing of windows. This crate puts the two
//! together.

// Nothing in this crate needs what the compiler cannot check, and nothing
// may start to: the calls into the system are in `ffss-core` and `ffss-ui`.
#![forbid(unsafe_code)]

pub mod checksums;
pub mod clipboard;
pub mod commands;
pub mod compare;
pub mod copyto;
pub mod dialogs;
pub mod files;
pub mod flat;
pub mod history;
pub mod instance;
pub mod kinds;
pub mod licences;
pub mod metadata;
pub mod panes;
pub mod picture;
pub mod quick;
pub mod relations;
pub mod restore;
pub mod rich;
pub mod search;
pub mod setup;
pub mod space;
pub mod state;
pub mod tags;
pub mod terminal;
pub mod usercmds;
pub mod vim;

use std::path::PathBuf;

use egui::RichText;
use egui_tiles::Tree;
use ffss_core::ops::Job;
use ffss_core::places;
use ffss_ui::desk::{self, Desk, Reach, Workspace};
use ffss_ui::fonts::{self, FontChoice, MENU_SIZES};
use ffss_ui::keybar;
use ffss_ui::keymap::{self, Command as _, Keymap};
use ffss_ui::numbered::{self, Numbered};
use ffss_ui::palette::{Entry, Palette, Words};
use ffss_ui::pane::{self, Modules};
use ffss_ui::shell::{Ask, Bar};
use ffss_ui::shortcuts::ShortcutsWindow;
use ffss_ui::theme::{self, Theme};
use ffss_ui::themes::ThemesWindow;
use ffss_ui::{crash, diagnostics, layout, long_list, report, ui_zoom, widgets, windows};
use serde::{Deserialize, Serialize};

use commands::Cmd;
use dialogs::Dialog;
use licences::LicencesWindow;
use panes::{Link, Pane, PaneKind};
use state::{Action, AppState, Clip, Select, Wake};

/// The name of the key that changes what a swipe does.
const SWIPE_KEY: &str = match cfg!(target_os = "macos") {
    true => "⌘",
    false => "Ctrl",
};

/// What Verify copies says when pointed at, in the Edit menu and in the
/// Tasks pane.
pub const VERIFY_HINT: &str = "Each copy is made to reach the disk, read again from there \
and compared with the file it was made from, byte for byte, before it gets its name. A copy \
that differs is taken away and said. This takes about as long again as the copy.
It is done for copies and for moves to another disk or a server, not for what goes into or \
comes out of an archive";

/// What Copy one at a time says when pointed at.
pub const KEEP_HINT: &str = "The changes to files and the files kept for them stay when ffss \
     closes, so that they can be undone the next time too";

/// What Keep terminal text across restarts says when pointed at.
pub const KEEP_TERMINAL_HINT: &str = "When ffss closes, the last lines each terminal shows are \
     kept in a file only you can read, and shown again, dim, above the new shell the next time. \
     Each terminal also starts again in the folder its shell was in";

/// What Close terminals when done says when pointed at.
pub const CLOSE_DONE_HINT: &str = "A Terminal pane closes by itself when its program, or the \
     shell typed exit in, ends with no error. One that ends with an error stays, so that what it \
     wrote can be read. Each terminal has a tick of its own that overrides this one";

fn yes() -> bool {
    true
}

fn days_kept() -> Option<u32> {
    state::DAYS_KEPT
}

pub const QUEUE_HINT: &str = "A copy or a move waits until the ones before it are done, \
so that one runs at a time: on a disk that turns, or over a slow connection, that is faster \
than several at once. The Tasks pane lists what waits, and starts one at once when asked";

/// What the Vim keys entry of the Edit menu says when pointed at.
const VIM_HINT: &str = "Letters are keys as in ranger, lf and yazi, in place of jumping to a name:
j k  down and up, 5j five down
h l  the parent folder, into the folder or open the file
gg G  the first and the last entry
Ctrl+D Ctrl+U  half a page, Ctrl+F Ctrl+B  a page
H L  back and forward, gh  home
v  select with the cursor, Space  select one
y  copy, d or x  cut, p  paste, D  to the trash, r  rename
/  find a name, n N  the next and the one before
f  filter, .  hidden files, :  search the commands";

/// What a command about locks says when no pane is there to lock.
const NO_LINK_PANE: &str = "No Parent, Preview or Places pane is on screen to lock to a Files pane";
const NO_PREVIEW_PANE: &str = "No Preview pane is on screen";

/// The icon of the app's windows, and with them of its taskbar or dock
/// entry.
pub fn app_icon() -> std::sync::Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<std::sync::Arc<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let png = include_bytes!("../assets/icon/icon-256.png");
        // A file that does not decode leaves the windows without an icon
        // rather than keeping the app from starting.
        std::sync::Arc::new(eframe::icon_data::from_png_bytes(png).unwrap_or_default())
    })
    .clone()
}

/// The page of ffss's issues, where Help > Report issue or idea… opens a
/// new one.
pub const ISSUES: &str = "https://github.com/koziserek/ffss/issues";

/// Tells the interface what this app is called. Call it first.
pub fn introduce() {
    ffss_ui::app::set(ffss_ui::app::Info {
        name: "ffss",
        version: env!("CARGO_PKG_VERSION"),
        icon: Some(app_icon()),
    });
}

/// The workspaces a new install starts with, all in the folder `dir`.
pub fn default_workspaces(dir: &std::path::Path) -> Vec<Workspace<Pane>> {
    vec![
        browse_layout(0, dir),
        columns_layout(1, dir),
        two_panes_layout(2, dir),
    ]
}

fn layout_for(name: &str, n: usize) -> Tree<Pane> {
    let dir = places::start();
    match name {
        "Columns" => columns_layout(n, &dir).tree,
        "Two panes" => two_panes_layout(n, &dir).tree,
        _ => browse_layout(n, &dir).tree,
    }
}

/// Places beside a Files pane, and the Preview on the right.
fn browse_layout(n: usize, dir: &std::path::Path) -> Workspace<Pane> {
    Workspace::new("Browse", n, |tiles| {
        let places = desk::panel(tiles, vec![Pane::Places(Link::default())]);
        let files = desk::panel(tiles, vec![Pane::files(dir.to_owned())]);
        let side = vec![
            Pane::Preview(panes::PreviewPane::default()),
            Pane::Tasks,
            Pane::Messages,
        ];
        let preview = desk::panel(tiles, side);
        let root = tiles.insert_horizontal_tile(vec![places, files, preview]);
        desk::set_shares(tiles, root, &[(places, 1.0), (files, 4.0), (preview, 2.0)]);
        root
    })
}

/// The three columns of ranger: the folder above, the folder, and what
/// the cursor is on.
fn columns_layout(n: usize, dir: &std::path::Path) -> Workspace<Pane> {
    Workspace::new("Columns", n, |tiles| {
        let parent = desk::panel(tiles, vec![Pane::Parent(Link::default())]);
        let files = desk::panel(tiles, vec![Pane::files(dir.to_owned())]);
        let preview = desk::panel(tiles, vec![Pane::Preview(panes::PreviewPane::default())]);
        let root = tiles.insert_horizontal_tile(vec![parent, files, preview]);
        desk::set_shares(tiles, root, &[(parent, 1.0), (files, 3.0), (preview, 2.0)]);
        root
    })
}

/// Two folders side by side, as in a commander.
fn two_panes_layout(n: usize, dir: &std::path::Path) -> Workspace<Pane> {
    Workspace::new("Two panes", n, |tiles| {
        let places = desk::panel(tiles, vec![Pane::Places(Link::default())]);
        let left = desk::panel(tiles, vec![Pane::files(dir.to_owned())]);
        let right = desk::panel(tiles, vec![Pane::files(dir.to_owned())]);
        let root = tiles.insert_horizontal_tile(vec![places, left, right]);
        desk::set_shares(tiles, root, &[(places, 1.0), (left, 3.0), (right, 3.0)]);
        root
    })
}

/// What is kept between runs.
#[derive(Serialize, Deserialize)]
struct Saved {
    /// Missing only where it could not be read (see `restore`): the
    /// layout a new install starts with then takes its place.
    #[serde(default = "Desk::unread")]
    desk: Desk<Pane>,
    #[serde(default)]
    keymap: Keymap,
    /// The sets of keys the user kept under a name.
    #[serde(default)]
    presets: ffss_ui::keymap::Presets,
    /// The pane kinds the user chose not to be offered, and their order.
    #[serde(default)]
    modules: Modules<PaneKind>,
    /// Dark or light: the nearer of the two, for a version that does not
    /// know the theme in use.
    #[serde(default)]
    theme: Theme,
    /// The theme in use and the user's own themes.
    #[serde(default)]
    themes: theme::Themes,
    #[serde(default)]
    font: FontChoice,
    #[serde(default)]
    bookmarks: Vec<PathBuf>,
    /// The folders shown lately, the last one first.
    #[serde(default)]
    recent: Vec<PathBuf>,
    /// Whether letters are vim keys in a Files pane.
    #[serde(default)]
    vim: bool,
    /// Whether typing in the list of bookmarks goes at once to the one
    /// it leaves.
    #[serde(default)]
    go_when_alone: bool,
    /// Whether Files panes list folders before the files.
    #[serde(default = "yes")]
    folders_first: bool,
    /// The endings that lead a folded row of a Files pane.
    #[serde(default = "ffss_core::folded::usual_lead")]
    fold_lead: Vec<String>,
    /// Whether the cursor goes on after stars were given with a key.
    #[serde(default)]
    rate_advance: bool,
    /// How new notes files beside photos are made.
    #[serde(default)]
    notes_way: ffss_core::sidecar::Way,
    /// Whether Files panes start their list with `..`.
    #[serde(default)]
    parent_row: bool,
    /// Whether the filter of a Files pane matches exactly where the pane
    /// does not say.
    #[serde(default)]
    filter_exact: bool,
    /// Whether a search for a name starts in all disks, not in the home
    /// folder only.
    #[serde(default)]
    search_all: bool,
    /// The searches that were saved and used lately, and the folders a
    /// search passes over.
    #[serde(default)]
    searches: search::Searches,
    /// Which names of the sources of the Relations panes are one tag.
    #[serde(default)]
    relations_matching: ffss_core::relations::Matching,
    /// Whether two fingers moved sideways go back and forward, and up
    /// and down the folders only with Ctrl held.
    #[serde(default)]
    swipe_history: bool,
    /// How far the keys of the search for names look for a Search pane.
    #[serde(default)]
    search_reach: Reach,
    /// Whether a copy or a move waits for the ones before it to end.
    #[serde(default)]
    queue: bool,
    /// Whether copies are read again and held against their files.
    #[serde(default)]
    verify: bool,
    /// What the Copy to dialogue was set to when it was last used.
    #[serde(default)]
    copy_choices: Option<copyto::Choices>,
    /// Whether what the terminals show is kept for the next run.
    #[serde(default = "yes")]
    keep_terminal_text: bool,
    /// Whether Terminal panes close when their command ends well.
    #[serde(default)]
    close_done_terminals: bool,
    /// How much room the files kept for Undo may take on a disk.
    #[serde(default)]
    kept_limits: ffss_core::kept::Limits,
    /// Whether the history of changes is kept when ffss closes.
    #[serde(default)]
    keep_history: bool,
    /// How many days a change stays in a history that is kept.
    #[serde(default = "days_kept")]
    history_days: Option<u32>,
    /// The programs files were opened with lately, the last one first.
    #[serde(default)]
    programs: Vec<String>,
    /// The program that opens a kind of file, where the user chose one.
    #[serde(default)]
    openers: Vec<ffss_core::by_kind::Rule>,
    /// The colour the names of a kind of file are shown in.
    #[serde(default)]
    name_colors: Vec<ffss_core::by_kind::Rule>,
    /// Whether focus mode was on. The window's being full screen is kept
    /// as well, so the two start together again.
    #[serde(default)]
    focus: bool,
    /// The bars the user left out one by one, under View.
    #[serde(default)]
    hidden: ffss_ui::shell::Hidden,
    /// The columns a new Files pane starts with.
    #[serde(default)]
    new_columns: panes::NewColumns,
    /// The user's own commands.
    #[serde(default)]
    user_commands: Vec<ffss_core::usercmd::UserCommand>,
    /// The paths of a selection that was kept, to select again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kept_selection: Vec<PathBuf>,
    /// How often and how lately each folder was shown.
    #[serde(default)]
    visits: ffss_core::frecency::Visits,
}

const STORAGE_KEY: &str = "ffss";

/// The file eframe keeps the state in between runs: under the app's
/// name, not the window's id, so that it stays where it is in a Flatpak
/// too, in `~/.var/app/<id>/data/ffss` there.
pub fn storage_file() -> Option<PathBuf> {
    eframe::storage_dir(ffss_ui::app::name()).map(|dir| dir.join("app.ron"))
}

/// What the status line says when the state of the last run could not
/// be read in full, and a copy of its file was kept, at `file`'s side.
fn unread_text(read: Option<&restore::Read<Saved>>, file: Option<&std::path::Path>) -> String {
    let what = match read {
        Some(r) if r.value.is_some() => {
            let parts: Vec<String> = r.left_out.iter().map(|p| part_name(p)).collect();
            format!("Could not read {} from the last run", parts.join(", "))
        }
        _ => "Could not read the layout, shortcuts and settings of the last run".to_owned(),
    };
    match file.and_then(restore::keep_copy) {
        Some(copy) => format!("{what}. A copy of them is kept in {}.", copy.display()),
        None => format!("{what}."),
    }
}

/// A part of the saved state as the user knows it.
fn part_name(part: &str) -> String {
    match part {
        "desk" => "the workspaces and panes".into(),
        "keymap" => "the keyboard shortcuts".into(),
        "presets" => "the presets of keys".into(),
        "themes" | "theme" => "the theme".into(),
        "modules" => "the kinds of pane offered".into(),
        other => format!("the setting {}", other.replace('_', " ")),
    }
}

/// How what is said when focus mode starts begins.
const FOCUS_HINT: &str = "Focus mode: ";

pub struct FfssApp {
    pub state: AppState,
    /// The Files pane that commands act on, and the one they acted on
    /// before it: where the Copy to dialogue copies to unless told
    /// otherwise. Both of the workspace that shows.
    files_now: Option<egui_tiles::TileId>,
    files_before: Option<egui_tiles::TileId>,
    /// The workspace they are of, and for how many frames after it
    /// came to show no pane counts as used before.
    files_workspace: Option<(egui::Id, u8)>,
    /// The workspaces and windows, with the panes in them.
    pub desk: Desk<Pane>,
    pub palette: Palette,
    /// The search that goes to a workspace or a pane.
    pub pane_search: Palette,
    /// The list of the kinds of pane that can be added.
    pub new_pane: Palette,
    /// The list of the folders shown lately.
    pub recent: Palette,
    /// The list of folders to jump to, the most often and lately first.
    pub jump: Palette,
    /// The list of the bookmarks and of the other Files panes, to go to
    /// one by its number.
    pub bookmark_list: Numbered,
    /// The list of the Files panes a Parent, Preview or Places pane can
    /// go by.
    pub link: Palette,
    pub shortcuts_window: ShortcutsWindow<Cmd>,
    /// The mouse buttons, followed for the ones that are shortcuts.
    mouse_buttons: keymap::MouseButtons,
    pub themes_window: ThemesWindow,
    pub licences_window: LicencesWindow,
    pub kinds_window: kinds::KindsWindow,
    pub user_commands_window: usercmds::UserCommandsWindow,
    pub checksums_window: checksums::ChecksumsWindow,
    pub setup_window: setup::SetupWindow,
    pub report_window: ffss_ui::report::ReportWindow,
    /// Wayland's drag and drop, where the window is on Wayland.
    wayland: Option<ffss_ui::wl_dnd::Dnd>,
    /// The folders that later starts of ffss handed to this one (see
    /// [`instance`]).
    handed: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
    /// The mouse button that began a drag is to be let go for egui: the
    /// compositor carries the drag now and will not say when it ends.
    let_go: bool,
    /// The pointer egui was told of is to be taken away again.
    gone: bool,
    /// The zoom steps asked for this frame, taken once it is drawn.
    zoom_steps: Vec<ui_zoom::Step>,
    /// Chosen under View; applied with [`Self::apply_look`].
    pub themes: theme::Themes,
    pub font: FontChoice,
    /// Whether the main window was already brought to the front for the
    /// search or dialog that is open in it.
    raised_for_dialog: bool,
    /// While focus mode is on: whether the window was full screen before
    /// it, and so stays full screen after it.
    full_before: Option<bool>,
    /// In focus mode: which thing said to the status line shows over the
    /// panes, by its number, and the time it came at.
    note: Option<(u64, f64)>,
}

impl FfssApp {
    /// A fresh app with the default layout, in the folder `dir`.
    pub fn new(dir: &std::path::Path) -> Self {
        Self::with(
            AppState::default(),
            Desk::new(default_workspaces(dir)),
            theme::Themes::default().restored(Theme::default()),
            FontChoice::default(),
        )
    }

    fn with(state: AppState, desk: Desk<Pane>, themes: theme::Themes, font: FontChoice) -> Self {
        FfssApp {
            state,
            desk,
            palette: Palette::default(),
            pane_search: Palette::default(),
            new_pane: Palette::default(),
            recent: Palette::default(),
            jump: Palette::default(),
            bookmark_list: Numbered::default(),
            link: Palette::default(),
            shortcuts_window: ShortcutsWindow::default(),
            mouse_buttons: keymap::MouseButtons::default(),
            themes_window: ThemesWindow::default(),
            licences_window: LicencesWindow::default(),
            kinds_window: Default::default(),
            user_commands_window: Default::default(),
            checksums_window: Default::default(),
            files_now: None,
            files_before: None,
            files_workspace: None,
            setup_window: Default::default(),
            report_window: Default::default(),
            wayland: None,
            handed: None,
            let_go: false,
            gone: false,
            zoom_steps: Vec::new(),
            themes,
            font,
            raised_for_dialog: false,
            full_before: None,
            note: None,
        }
    }

    /// Draws the app with the chosen theme and font.
    pub fn apply_look(&self, ctx: &egui::Context) {
        theme::apply(ctx, self.themes.current());
        fonts::apply_with_terminal(ctx, self.font);
    }

    /// Restores the last session from eframe's storage, if there is one.
    pub fn from_creation_context(cc: &eframe::CreationContext<'_>) -> Self {
        let text = cc.storage.and_then(|s| s.get_string(STORAGE_KEY));
        let read = text.as_deref().map(restore::read::<Saved>);
        // What could not be read is kept in a copy of the file, before
        // the next save writes over it.
        let unread = read
            .as_ref()
            .is_some_and(|r| r.value.is_none() || !r.left_out.is_empty());
        let said = unread.then(|| unread_text(read.as_ref(), storage_file().as_deref()));
        let saved = read.and_then(|r| r.value);
        let restored = saved.map(|s| {
            let desk = (s.desk.restored())
                .unwrap_or_else(|| Desk::new(default_workspaces(&places::start())));
            let mut state = AppState::default();
            state.keymap = s.keymap;
            state.presets = s.presets;
            state.shell.modules = s.modules;
            state.shell.hidden = s.hidden;
            state.bookmarks = s.bookmarks;
            state.recent = s.recent;
            state.vim = s.vim;
            state.go_when_alone = s.go_when_alone;
            state.folders_first = s.folders_first;
            state.fold_lead = s.fold_lead;
            state.rate_advance = s.rate_advance;
            state.notes_way = s.notes_way;
            ffss_core::sidecar::set_way(s.notes_way);
            state.parent_row = s.parent_row;
            state.filter_exact = s.filter_exact;
            state.names.all = s.search_all;
            state.searches = s.searches;
            state.relations.set_matching(s.relations_matching);
            state.swipe_history = s.swipe_history;
            state.search_reach = s.search_reach;
            state.new_columns = s.new_columns;
            state.queue = s.queue;
            state.verify = s.verify;
            state.copy_choices = s.copy_choices;
            state.keep_terminal_text = s.keep_terminal_text;
            state.close_done_terminals = s.close_done_terminals;
            state.kept_limits = s.kept_limits;
            state.keep_history = s.keep_history;
            state.history_days = s.history_days;
            state.programs = s.programs;
            state.kinds.set(s.openers, s.name_colors);
            usercmds::set_names(&s.user_commands);
            state.user_commands = s.user_commands;
            state.kept_selection = s.kept_selection;
            state.visits = s.visits;
            let mut app = Self::with(state, desk, s.themes.restored(s.theme), s.font.sanitized());
            if s.focus {
                // The window comes back full screen by itself, and was
                // not before focus mode made it so.
                app.full_before = Some(false);
                app.state.shell.only_panes = true;
                app.say_focus_mode();
            }
            app
        });
        let mut app = restored.unwrap_or_else(|| Self::new(&places::start()));
        app.apply_look(&cc.egui_ctx);
        // The graphics card's errors are written down and not panics:
        // see `crash`.
        if let Some(render) = &cc.wgpu_render_state {
            crash::watch_graphics(render);
        }
        // Folders are read on other threads, which ask for a new frame
        // when they are done.
        let ctx = cc.egui_ctx.clone();
        app.state.wake = Wake::new(move || ctx.request_repaint());
        // The history of last time, when the user has it kept.
        if app.state.keep_history {
            app.state.load_history();
        }
        let ctx = cc.egui_ctx.clone();
        app.wayland = ffss_ui::wl_dnd::Dnd::connect(cc, move || ctx.request_repaint());
        app.state.clipboard = clipboard::Clipboard::new();
        if diagnostics::Diagnostics::asked_for() {
            app.state.diagnostics.set(true);
        }
        if let Some(said) = said {
            app.state.error(said);
        }
        // What the last run left, when it did not close as asked.
        if let Some(last) = crash::last() {
            app.state.error(last.text());
        }
        app
    }

    /// The Files pane a command without a pane of its own acts on: the
    /// one last used if it is still on screen, else any, else a new one.
    fn files_pane(&mut self) -> egui_tiles::TileId {
        let shell = &mut self.state.shell;
        let used = (self.state.active_files)
            .filter(|t| matches!(self.desk.pane_mut(*t), Some(Pane::Files(_))));
        let tile = used.unwrap_or_else(|| {
            let files = |p: &Pane| matches!(p, Pane::Files(_)).then_some(0);
            (self.desk).show_pane(shell, files, || Pane::files(places::start()))
        });
        self.state.active_files = Some(tile);
        tile
    }

    /// Makes the Files pane after the one commands act on, or the one
    /// before, the one they act on: among the Files panes of its own
    /// workspace or window, in the order they lie on screen and round the
    /// end. A tab that was hidden is shown.
    fn step_files_pane(&mut self, forward: bool) {
        let from = self.files_pane();
        let Some(tree) = self.desk.tree_mut(windows::window_of(from)) else {
            return;
        };
        let files: Vec<_> = (layout::panes_in_order(tree).into_iter())
            .filter(|t| {
                matches!(
                    tree.tiles.get(*t),
                    Some(egui_tiles::Tile::Pane(Pane::Files(_)))
                )
            })
            .collect();
        let Some(at) = files.iter().position(|t| *t == from) else {
            return;
        };
        if files.len() < 2 {
            self.state.info("This is the only Files pane here");
            return;
        }
        let to = match forward {
            true => files[(at + 1) % files.len()],
            false => files[(at + files.len() - 1) % files.len()],
        };
        layout::reveal(tree, to);
        self.state.shell.focused_pane = Some(to);
        self.state.active_files = Some(to);
    }

    /// The other Files pane, as a file manager with two panes has it:
    /// the Files pane after the one commands act on, among those of its
    /// workspace or window in the order they lie on screen.
    fn other_files_pane(&mut self) -> Option<egui_tiles::TileId> {
        let from = self.files_pane();
        let tree = self.desk.tree_mut(windows::window_of(from))?;
        let files: Vec<_> = (layout::panes_in_order(tree).into_iter())
            .filter(|t| {
                matches!(
                    tree.tiles.get(*t),
                    Some(egui_tiles::Tile::Pane(Pane::Files(_)))
                )
            })
            .collect();
        let at = files.iter().position(|t| *t == from)?;
        if files.len() < 2 {
            return None;
        }
        Some(files[(at + 1) % files.len()])
    }

    /// Notes which Files pane commands act on, and which one they acted
    /// on before. Another workspace has other panes under the same
    /// numbers: when one comes to show, there is none before, and the
    /// first frames are not looked at, in which its Files pane is yet
    /// to say that it is the one.
    fn follow_files_used(&mut self) {
        let workspace = self.desk.workspaces[self.desk.active].tree.id();
        match &mut self.files_workspace {
            Some((shows, wait)) if *shows == workspace => {
                if *wait > 0 {
                    *wait -= 1;
                    self.files_now = self.state.active_files;
                    return;
                }
            }
            _ => {
                self.files_workspace = Some((workspace, 3));
                self.files_before = None;
                self.files_now = self.state.active_files;
                return;
            }
        }
        if self.state.active_files != self.files_now {
            self.files_before = self.files_now;
            self.files_now = self.state.active_files;
        }
    }

    /// The folders the Copy to dialogue offers for files of the folder
    /// `origin`: the folder of each Files pane that shows another one,
    /// each folder once. First those of the workspace or window the
    /// files are in, as they lie on screen, then those of the other
    /// workspaces, of the drawers and of the other windows. The pane
    /// that was used before this one is ticked, when it is among the
    /// first: else the other Files pane, as a plain copy would take.
    fn copy_targets(&mut self, origin: &std::path::Path) -> Vec<copyto::Target> {
        let from = self.files_pane();
        let here = windows::window_of(from);
        let before = self
            .files_before
            .filter(|tile| windows::window_of(*tile) == here);
        let other = self.other_files_pane();
        let active = self.desk.active;
        let mut targets: Vec<copyto::Target> = Vec::new();
        let mut ticked = None;
        let mut add = |tree: &Tree<Pane>, names: &pane::PaneNames, group: Option<String>| {
            for tile in layout::panes_in_order(tree) {
                let Some(egui_tiles::Tile::Pane(Pane::Files(files))) = tree.tiles.get(tile) else {
                    continue;
                };
                if files.dir == origin || targets.iter().any(|t| t.dir == files.dir) {
                    continue;
                }
                // The pane used before, rather than the one beside.
                let wanted = Some(tile) == before || (Some(tile) == other && ticked.is_none());
                if group.is_none() && wanted {
                    ticked = Some(targets.len());
                }
                let label = match names.get(tile) {
                    Some(name) if !name.is_empty() => name.to_owned(),
                    _ => panes::folder_name(&files.dir),
                };
                // What a link cannot be made in. Not asked of the disk
                // here: a folder that was read says it of itself.
                let in_archive = matches!(
                    self.state.folder_read(&files.dir),
                    Some(listing) if listing.archive.is_some()
                );
                targets.push(copyto::Target {
                    no_links: in_archive || ffss_core::remote::is_inside(&files.dir),
                    archive: in_archive,
                    dir: files.dir.clone(),
                    label,
                    group: group.clone(),
                    bookmark: false,
                    ticked: false,
                });
            }
        };
        // Where the files are: the workspace that shows, a drawer, or a
        // window of its own.
        let desk = &self.desk;
        let main = here == windows::MAIN;
        if main {
            let ws = &desk.workspaces[active];
            add(&ws.tree, &ws.names, None);
        }
        for (edge, drawer) in desk.drawers.iter() {
            if edge.window() == here {
                add(&drawer.tree, &drawer.names, None);
            }
        }
        for window in desk.windows.iter().filter(|w| w.id == here) {
            add(&window.tree, &window.names, None);
        }
        // And everywhere else.
        for (n, ws) in desk.workspaces.iter().enumerate() {
            if !(main && n == active) {
                let group = format!("Workspace {}", ws.name);
                add(&ws.tree, &ws.names, Some(group));
            }
        }
        for (edge, drawer) in desk.drawers.iter() {
            if edge.window() != here {
                add(&drawer.tree, &drawer.names, Some(edge.title().to_owned()));
            }
        }
        for window in desk.windows.iter().filter(|w| w.id != here) {
            let group = format!("Window {}", window.id);
            add(&window.tree, &window.names, Some(group));
        }
        if let Some(at) = ticked {
            targets[at].ticked = true;
        }
        // The bookmarks that no pane shows.
        for dir in &self.state.bookmarks {
            if dir == origin || targets.iter().any(|t| t.dir == *dir) {
                continue;
            }
            targets.push(copyto::Target {
                no_links: ffss_core::remote::is_inside(dir),
                // Not asked of the disk here: a copy with a name filter
                // into an archive says so when it runs.
                archive: false,
                dir: dir.clone(),
                label: panes::folder_name(dir),
                group: None,
                bookmark: true,
                ticked: false,
            });
        }
        targets
    }

    /// Opens the Copy to dialogue for what is selected, set to move it
    /// with `moving`.
    fn ask_copy_to(&mut self, moving: bool) {
        let from = self.state.targets.clone();
        let Some(origin) = self.state.active_dir.clone() else {
            return self.state.info("No folder is shown to copy from");
        };
        if from.is_empty() {
            return self.state.info("Nothing is selected");
        }
        let targets = self.copy_targets(&origin);
        // As copies are set to be done, until the dialogue was used.
        let mut choices = self.state.copy_choices.clone().unwrap_or(copyto::Choices {
            one_by_one: self.state.queue,
            verify: self.state.verify,
            ..copyto::Choices::default()
        });
        // What is made is as it was left, but a move is only ever what
        // was asked for by name.
        use ffss_core::report::Deed;
        choices.deed = match (moving, choices.deed) {
            (true, _) => Deed::Move,
            (false, Deed::Move) => Deed::Copy,
            (false, deed) => deed,
        };
        // A name filter does not reach into an archive.
        let in_archive = matches!(
            self.state.folder_read(&origin),
            Some(listing) if listing.archive.is_some()
        );
        let mut dialog = copyto::CopyTo::new(from, origin, targets, choices);
        dialog.in_archive = in_archive;
        self.state.dialog = Some(Dialog::CopyTo(dialog));
    }

    /// The folder of the other Files pane: see [`Self::other_files_pane`].
    fn other_files_dir(&mut self) -> Option<PathBuf> {
        let to = self.other_files_pane()?;
        match self.desk.pane_mut(to) {
            Some(Pane::Files(other)) => Some(other.dir.clone()),
            _ => None,
        }
    }

    /// The Compare pane of `tile`, or the one on screen, or a new one.
    fn compare_pane(&mut self, tile: Option<egui_tiles::TileId>) -> egui_tiles::TileId {
        if let Some(tile) = tile
            && matches!(self.desk.pane_mut(tile), Some(Pane::Compare(_)))
        {
            return tile;
        }
        let is = |p: &Pane| matches!(p, Pane::Compare(_)).then_some(0);
        let new = || Pane::Compare(Default::default());
        (self.desk).show_pane(&mut self.state.shell, is, new)
    }

    /// Holds `left` against `right` in the Compare pane of `tile`, or
    /// in one brought on screen.
    fn compare_folders(&mut self, tile: Option<egui_tiles::TileId>, left: PathBuf, right: PathBuf) {
        let tile = self.compare_pane(tile);
        if let Some(Pane::Compare(pane)) = self.desk.pane_mut(tile) {
            compare::folders(pane, left, right, &self.state);
        }
    }

    /// The two files a comparison of files holds against each other:
    /// two that are selected, or the one under the cursor and the one
    /// under the cursor of the other Files pane.
    fn files_to_compare(&mut self) -> Result<(PathBuf, PathBuf), &'static str> {
        let targets = self.state.targets.clone();
        if let [a, b] = targets.as_slice() {
            return Ok((a.clone(), b.clone()));
        }
        let here = match &self.state.picked {
            Some((path, entry)) if !entry.is_folder() => path.clone(),
            _ => return Err("Select two files, or put the cursor on a file in each Files pane"),
        };
        let other = self.other_files_pane().ok_or(
            "Select two files to compare, or open a second Files pane with a file under its cursor",
        )?;
        let there = match self.desk.pane_mut(other) {
            Some(Pane::Files(other)) => (other.cursor.clone()).map(|name| other.dir.join(name)),
            _ => None,
        };
        match there {
            Some(there)
                if {
                    let there = there.clone();
                    state::soon(move || there.is_file()).unwrap_or(true)
                } =>
            {
                Ok((here, there))
            }
            _ => Err("The cursor of the other Files pane is not on a file"),
        }
    }

    /// Does `change` to the Files pane commands act on. It says whether
    /// there was something to do; if not, `nothing` goes to the status line.
    fn in_files(&mut self, change: impl FnOnce(&mut panes::FilesPane) -> bool, nothing: &str) {
        let tile = self.files_pane();
        if let Some(Pane::Files(files)) = self.desk.pane_mut(tile)
            && !change(files)
        {
            self.state.info(nothing);
        }
    }

    /// The panes a command about locks acts on, each with its tile, its
    /// kind and its link: the Parent, Preview or Places pane last
    /// clicked, else every one on screen.
    fn link_panes(&mut self) -> Vec<(egui_tiles::TileId, PaneKind, Link)> {
        use pane::Pane as _;
        let focused = self.state.shell.focused_pane;
        let clicked = focused.and_then(|tile| {
            let pane = self.desk.pane_mut(tile)?;
            Some((tile, pane.kind(), pane.link()?))
        });
        if let Some(clicked) = clicked {
            return vec![clicked];
        }
        let mut found = Vec::new();
        for tree in self.shown_trees() {
            for tile in layout::panes_in_order(tree) {
                if let Some(egui_tiles::Tile::Pane(pane)) = tree.tiles.get(tile)
                    && let Some(link) = pane.link()
                {
                    found.push((tile, pane.kind(), link));
                }
            }
        }
        found
    }

    /// The Preview panes a command about pictures acts on, each with its
    /// tile and what it is anchored to: the one last clicked, else every
    /// one on screen.
    fn preview_panes(&mut self) -> Vec<(egui_tiles::TileId, Option<egui_tiles::TileId>)> {
        let focused = self.state.shell.focused_pane;
        if let Some(tile) = focused
            && let Some(Pane::Preview(preview)) = self.desk.pane_mut(tile)
        {
            return vec![(tile, preview.anchor)];
        }
        let mut found = Vec::new();
        for tree in self.shown_trees() {
            for tile in layout::panes_in_order(tree) {
                if let Some(egui_tiles::Tile::Pane(Pane::Preview(preview))) = tree.tiles.get(tile) {
                    found.push((tile, preview.anchor));
                }
            }
        }
        found
    }

    /// Anchors the Preview pane of `tile` to the one of `to`, so that
    /// both show their pictures at the same zoom and place, or lets it
    /// show its picture on its own again, and says so.
    fn set_anchor(&mut self, tile: egui_tiles::TileId, to: Option<egui_tiles::TileId>) {
        let labels = self.state.views.labels(tile);
        let name = to.and_then(|to| labels.iter().find(|(t, _)| *t == to));
        if to.is_some() && name.is_none() {
            return self.state.info("That Preview pane was closed");
        }
        // A pane that was anchored to this one, straight or by way of
        // others, would lead round in a circle: it is let go, and still
        // shares the view, since this one is anchored to it now.
        let mut at = to;
        for _ in 0..labels.len() {
            let Some(Pane::Preview(preview)) = at.and_then(|at| self.desk.pane_mut(at)) else {
                break;
            };
            if preview.anchor == Some(tile) {
                preview.anchor = None;
                break;
            }
            at = preview.anchor;
        }
        // Let go, it stays where it was.
        let shared = self.state.views.kept(self.state.views.root_of(tile));
        let Some(Pane::Preview(preview)) = self.desk.pane_mut(tile) else {
            return self.state.info("That pane is not a Preview pane any more");
        };
        preview.anchor = to;
        match name {
            Some((_, name)) => (self.state).info(format!(
                "Preview shows its picture at the same zoom and place as {name}"
            )),
            None => {
                self.state.views.keep(tile, shared);
                (self.state).info("Preview zooms and moves its picture on its own");
            }
        }
    }

    /// The trees on screen: the workspace that shows, then the drawers
    /// and the windows.
    fn shown_trees(&self) -> impl Iterator<Item = &Tree<Pane>> {
        self.desk.shown().map(|(tree, _)| tree)
    }

    /// Locks the pane of `tile` to the Files pane of `to`, or makes it
    /// follow the Files pane last used, and says so.
    fn set_link(&mut self, tile: egui_tiles::TileId, to: Option<egui_tiles::TileId>) {
        use pane::{Kind as _, Pane as _};
        let Some(pane) = self.desk.pane_mut(tile) else {
            return self.state.info("That pane was closed");
        };
        let kind = pane.kind().label();
        let Some(link) = pane.link_mut() else {
            return (self.state).info(format!("A {kind} pane does not go by a Files pane"));
        };
        let labels = self.state.sources.labels();
        let name = to.and_then(|to| labels.iter().find(|(t, _)| *t == to));
        match (to, name) {
            (None, _) => {
                link.lock = None;
                (self.state).info(format!("{kind} follows the Files pane last used"));
            }
            (Some(to), Some((_, name))) => {
                link.lock = Some(to);
                (self.state).info(format!("{kind} is locked to the Files pane {name}"));
            }
            (Some(_), None) => self.state.info("That Files pane was closed"),
        }
    }

    /// Every way to change which Files pane the panes of
    /// [`Self::link_panes`] go by, for the list that asks.
    fn link_entries(&mut self) -> Vec<Entry<Action>> {
        use pane::Kind as _;
        let labels = self.state.sources.labels();
        let mut entries = Vec::new();
        for (tile, kind, link) in self.link_panes() {
            let kind = kind.label();
            let now = |on: bool| if on { "now" } else { "" };
            entries.push(Entry::new(
                format!("{kind}: follow the Files pane last used"),
                now(link.lock.is_none()),
                Action::Link { tile, to: None },
            ));
            for (files, name) in &labels {
                let to = Some(*files);
                entries.push(Entry::new(
                    format!("{kind}: lock to {name}"),
                    now(link.lock == to),
                    Action::Link { tile, to },
                ));
            }
        }
        entries
    }

    /// What the list of bookmarks offers: line 0, which unfolds into the
    /// other Files panes on screen, to show the folder one of them shows;
    /// and the bookmarks. Each goes there in the Files pane last used.
    fn bookmark_lines(&self) -> (numbered::Fold<Action>, Vec<numbered::Line<Action>>) {
        let go = |to: &std::path::Path| Action::Go {
            tile: None,
            to: to.to_owned(),
        };
        let sources = &self.state.sources;
        let used = self.state.active_files;
        let panes = (sources.labels().into_iter())
            .filter(|(tile, _)| Some(*tile) != used)
            .filter_map(|(tile, name)| {
                let dir = &sources.get(tile)?.dir;
                let path = dir.display().to_string();
                Some(numbered::Line {
                    // A pane the user named is found by that name too.
                    find: format!("{name} {path}"),
                    label: name,
                    aside: path,
                    action: go(dir),
                })
            })
            .collect();
        let fold = numbered::Fold {
            label: "Go to the same folder as in pane:".into(),
            hint: "Number or name of a Files pane…",
            none: "no other Files pane is open",
            lines: panes,
        };
        let bookmarks = (self.state.bookmarks.iter())
            .map(|dir| {
                let path = dir.display().to_string();
                numbered::Line {
                    label: panes::folder_name(dir),
                    // By the whole path: h, v and e find /home/verso.
                    find: path.clone(),
                    aside: path,
                    action: go(dir),
                }
            })
            .collect();
        (fold, bookmarks)
    }

    /// Tells the panes which Files panes are on screen, and keeps the
    /// locks to them right. Call once a frame, after what was asked for
    /// is carried out.
    ///
    /// A Files pane that went to another window has another tile there:
    /// the panes locked to it are locked to that. One that was closed, or
    /// became another kind, leaves the panes locked to it to follow the
    /// Files pane last used again, and the status line says so.
    ///
    /// The same goes for the Preview panes and the ones anchored to them
    /// (`picture::Views`).
    pub fn follow_panes(&mut self) {
        use pane::{Kind as _, Pane as _};
        let main = |tile: egui_tiles::TileId| windows::window_of(tile) == windows::MAIN;
        // A lock is to a tile of the workspace the pane is in, or of a
        // window: the tiles of the workspaces that do not show are told
        // apart by the same numbers.
        let active = self.desk.active;
        let relock = |desk: &mut Desk<Pane>, from: egui_tiles::TileId, to: Option<_>| {
            let mut kinds = Vec::new();
            let mut trees: Vec<&mut Tree<Pane>> = Vec::new();
            for (i, ws) in desk.workspaces.iter_mut().enumerate() {
                if i == active || !main(from) {
                    trees.push(&mut ws.tree);
                }
            }
            trees.extend(desk.drawers.trees_mut());
            trees.extend(desk.windows.iter_mut().map(|w| &mut w.tree));
            for tree in trees {
                for tile in tree.tiles.tiles_mut() {
                    if let egui_tiles::Tile::Pane(pane) = tile
                        && let kind = pane.kind()
                        && let Some(link) = pane.link_mut()
                        && link.lock == Some(from)
                    {
                        link.lock = to;
                        kinds.push(kind);
                    }
                }
            }
            kinds
        };
        // An anchor is to a tile as a lock is: of the same trees.
        let reanchor = |desk: &mut Desk<Pane>, from: egui_tiles::TileId, to: Option<_>| {
            let mut trees: Vec<&mut Tree<Pane>> = Vec::new();
            for (i, ws) in desk.workspaces.iter_mut().enumerate() {
                if i == active || !main(from) {
                    trees.push(&mut ws.tree);
                }
            }
            trees.extend(desk.drawers.trees_mut());
            trees.extend(desk.windows.iter_mut().map(|w| &mut w.tree));
            let mut let_go = 0;
            for tree in trees {
                for tile in tree.tiles.tiles_mut() {
                    if let egui_tiles::Tile::Pane(Pane::Preview(preview)) = tile
                        && preview.anchor == Some(from)
                    {
                        preview.anchor = to;
                        let_go += 1;
                    }
                }
            }
            let_go
        };
        for (from, to) in std::mem::take(&mut self.state.shell.moved) {
            self.state.sources.moved(from, to);
            relock(&mut self.desk, from, Some(to));
            self.state.views.moved(from, to);
            reanchor(&mut self.desk, from, Some(to));
        }
        // Another workspace shows: its Files panes are other ones, and
        // the ones that showed before were not closed.
        let workspace = Some(self.desk.workspaces[active].tree.id());
        if self.state.sources.workspace != workspace {
            self.state.sources.workspace = workspace;
            for tile in self.state.sources.tiles() {
                if main(tile) {
                    self.state.sources.forget(tile);
                }
            }
            self.state.views.forget(main);
        }
        let mut order = Vec::new();
        let mut previews = Vec::new();
        // A pane of a drawer that is hidden is still there to go by.
        for (tree, names) in self.desk.shown() {
            for tile in layout::panes_in_order(tree) {
                if let Some(egui_tiles::Tile::Pane(pane)) = tree.tiles.get(tile)
                    && let Pane::Files(files) = pane
                {
                    let title = pane::title(pane, names.get(tile));
                    (self.state.sources).note(tile, title, &files.dir, files.hidden);
                    order.push(tile);
                }
                if let Some(egui_tiles::Tile::Pane(pane)) = tree.tiles.get(tile)
                    && let Pane::Preview(preview) = pane
                {
                    previews.push(picture::Lens {
                        tile,
                        title: pane::title(pane, names.get(tile)),
                        anchor: preview.anchor,
                    });
                }
            }
        }
        let mut unlocked = Vec::new();
        for tile in self.state.sources.tiles() {
            if !order.contains(&tile) {
                self.state.sources.forget(tile);
                unlocked.extend(relock(&mut self.desk, tile, None));
            }
        }
        self.state.sources.order = order;
        // A Preview pane that was closed, or became another kind, leaves
        // the ones anchored to it on their own, where they were.
        let mut let_go = 0;
        let gone: Vec<_> = (self.state.views.panes().iter())
            .filter(|was| !previews.iter().any(|p| p.tile == was.tile))
            .map(|was| {
                (
                    was.tile,
                    self.state.views.kept(self.state.views.root_of(was.tile)),
                )
            })
            .collect();
        for (tile, view) in gone {
            for pane in previews.iter_mut().filter(|p| p.anchor == Some(tile)) {
                pane.anchor = None;
                self.state.views.keep(pane.tile, view);
            }
            let_go += reanchor(&mut self.desk, tile, None);
        }
        self.state.views.set_panes(previews);
        if let_go > 0 {
            self.state.info(
                "The Preview pane that another was anchored to was closed: that one zooms and \
                 moves its picture on its own again",
            );
        }
        match unlocked.as_slice() {
            [] => {}
            [kind] => self.state.info(format!(
                "The Files pane that {} was locked to was closed: it follows the Files pane \
                 last used again",
                kind.label()
            )),
            many => self.state.info(format!(
                "The Files pane that {} panes were locked to was closed: they follow the \
                 Files pane last used again",
                many.len()
            )),
        }
    }

    /// Notes in the Terminal panes what their shells are doing, and
    /// keeps what they show when the user wants it, for the next run.
    pub fn keep_terminals(&mut self) {
        let panes = (self.desk.trees_mut())
            .flat_map(|tree| tree.tiles.iter_mut())
            .filter_map(|(_, tile)| match tile {
                egui_tiles::Tile::Pane(Pane::Terminal(terminal)) => Some(terminal),
                _ => None,
            });
        let keep_text = self.state.keep_terminal_text;
        self.state.terminals.keep_for_next_run(panes, keep_text);
    }

    /// Ends the shells whose pane was closed or became another kind.
    fn end_closed_terminals(&mut self) {
        if self.state.terminals.is_empty() {
            return;
        }
        let named: Vec<u64> = (self.desk.trees())
            .flat_map(|tree| tree.tiles.tiles())
            .filter_map(|tile| match tile {
                egui_tiles::Tile::Pane(Pane::Terminal(terminal)) => Some(terminal.id),
                _ => None,
            })
            .collect();
        self.state.terminals.keep(&named);
    }

    /// Carries out queued actions.
    pub fn run_pending(&mut self) {
        let actions = std::mem::take(&mut self.state.pending);
        for a in actions {
            self.run(a);
        }
        let said = self.desk.run_asks(&mut self.state.shell, &layout_for);
        for said in said {
            match said {
                Ok(info) => self.state.info(info),
                Err(error) => self.state.error(error),
            }
        }
    }

    pub fn run(&mut self, action: Action) {
        match action.clone() {
            Action::Shell(ask) => self.state.shell.ask(ask),
            // One search at a time: they all want the keys.
            Action::OpenSearch => {
                self.pane_search.open = false;
                self.new_pane.open = false;
                self.recent.open = false;
                self.jump.open = false;
                self.link.open = false;
                self.bookmark_list.open = false;
                self.palette.toggle();
            }
            Action::SearchPanes => {
                self.palette.open = false;
                self.new_pane.open = false;
                self.recent.open = false;
                self.jump.open = false;
                self.link.open = false;
                self.bookmark_list.open = false;
                self.pane_search.toggle();
            }
            Action::NewPane => {
                self.palette.open = false;
                self.pane_search.open = false;
                self.recent.open = false;
                self.jump.open = false;
                self.link.open = false;
                self.bookmark_list.open = false;
                self.new_pane.toggle();
            }
            Action::OpenRecent => {
                self.palette.open = false;
                self.pane_search.open = false;
                self.new_pane.open = false;
                self.link.open = false;
                self.bookmark_list.open = false;
                self.jump.open = false;
                self.recent.toggle();
            }
            Action::OpenJump => {
                self.palette.open = false;
                self.pane_search.open = false;
                self.new_pane.open = false;
                self.link.open = false;
                self.bookmark_list.open = false;
                self.recent.open = false;
                self.jump.toggle();
            }
            Action::OpenBookmarks => {
                self.palette.open = false;
                self.pane_search.open = false;
                self.new_pane.open = false;
                self.recent.open = false;
                self.jump.open = false;
                self.link.open = false;
                self.bookmark_list.toggle();
            }
            Action::ToggleGoWhenAlone => {
                self.state.go_when_alone = !self.state.go_when_alone;
                self.state.info(match self.state.go_when_alone {
                    true => "The list of bookmarks goes at once when typing leaves one",
                    false => "The list of bookmarks waits for Enter when typing leaves one",
                });
            }
            Action::ChooseLink => {
                if self.link_panes().is_empty() {
                    return self.state.info(NO_LINK_PANE);
                }
                self.palette.open = false;
                self.pane_search.open = false;
                self.new_pane.open = false;
                self.recent.open = false;
                self.jump.open = false;
                self.bookmark_list.open = false;
                self.link.toggle();
            }
            Action::Link { tile, to } => self.set_link(tile, to),
            Action::ToggleLink => match self.link_panes().as_slice() {
                [] => self.state.info(NO_LINK_PANE),
                [(tile, _, link)] => {
                    let to = match link.lock {
                        Some(_) => None,
                        // The one it goes by now: the one last used.
                        None => match self.state.active_files {
                            Some(files) if self.state.sources.get(files).is_some() => Some(files),
                            _ => return self.state.info("No Files pane is open to lock to"),
                        },
                    };
                    self.set_link(*tile, to);
                }
                // Which of them is meant is asked.
                _ => self.run(Action::ChooseLink),
            },
            Action::Anchor { tile, to } => self.set_anchor(tile, to),
            Action::ToggleAnchor => {
                let panes = self.preview_panes();
                match panes.as_slice() {
                    [] => self.state.info(NO_PREVIEW_PANE),
                    [(tile, Some(_))] => self.set_anchor(*tile, None),
                    [(tile, None)] => {
                        let others = self.state.views.labels(*tile);
                        match others.as_slice() {
                            [] => {
                                (self.state).info("No other Preview pane is open to anchor it to")
                            }
                            [(other, _)] => self.set_anchor(*tile, Some(*other)),
                            _ => self.state.info(
                                "Several Preview panes are open: choose one from the ⚓ button \
                                 of the pane",
                            ),
                        }
                    }
                    // Which of them is meant is not known: all are let
                    // go, or, with two of them, the second follows the
                    // first.
                    many if many.iter().any(|(_, anchor)| anchor.is_some()) => {
                        for (tile, anchor) in many {
                            if anchor.is_some() {
                                self.set_anchor(*tile, None);
                            }
                        }
                    }
                    [(first, _), (second, _)] => self.set_anchor(*second, Some(*first)),
                    _ => self.state.info(
                        "Several Preview panes are open: choose one from the ⚓ button of a pane",
                    ),
                }
            }
            Action::ToggleAsText => {
                let tiles = self.preview_panes();
                if tiles.is_empty() {
                    self.state.info(NO_PREVIEW_PANE);
                }
                // All of them the same way, when several are meant.
                let mut plain = None;
                for (tile, _) in tiles {
                    if let Some(Pane::Preview(preview)) = self.desk.pane_mut(tile) {
                        let to = *plain.get_or_insert(!preview.plain);
                        preview.plain = to;
                    }
                }
                match plain {
                    Some(true) => (self.state).info("Preview shows a page or a tree as its text"),
                    Some(false) => {
                        (self.state).info("Preview shows a page as a page, a tree as a tree")
                    }
                    None => {}
                }
            }
            Action::PictureZoom(zoom) => {
                let panes = self.preview_panes();
                if panes.is_empty() {
                    return self.state.info(NO_PREVIEW_PANE);
                }
                for (tile, _) in panes {
                    self.state.views.ask(tile, zoom);
                }
            }
            Action::PictureTurn(turn) => {
                let panes = self.preview_panes();
                if panes.is_empty() {
                    return self.state.info(NO_PREVIEW_PANE);
                }
                for (tile, _) in panes {
                    self.state.views.ask_turn(tile, turn);
                }
            }
            Action::ToggleBookmarkAt(dir) => self.state.toggle_bookmark(&dir),
            Action::ToggleBookmark => match self.state.active_dir.clone() {
                Some(dir) => self.state.toggle_bookmark(&dir),
                None => self
                    .state
                    .info("No folder is shown to add to the bookmarks"),
            },
            Action::GoToPath(path) => {
                // A file is shown in its folder, with the cursor on it.
                // What is on a server is taken to be a folder: asking it
                // here would hold up the window.
                let far = ffss_core::remote::is_inside(&path);
                // Nor is a disk waited for that does not answer.
                let folder = far || {
                    let path = path.clone();
                    let ask = move || path.is_dir() || ffss_core::archive::is_folder(&path);
                    state::soon(ask).unwrap_or(true)
                };
                let (to, on) = match folder {
                    true => (path, None),
                    false => match path.parent() {
                        Some(dir) => (dir.to_owned(), Some(path.clone())),
                        None => (path, None),
                    },
                };
                self.run(Action::Go { tile: None, to });
                self.state.arrived = on;
            }
            Action::OpenShortcuts => self.shortcuts_window.toggle(),
            Action::ToggleVim => {
                self.state.vim = !self.state.vim;
                self.state.info(match self.state.vim {
                    true => {
                        "Vim keys are on: h, j, k and l move, / finds a name. \
                         Edit > Vim keys turns them off"
                    }
                    false => "Vim keys are off: letters jump to the name that starts with them",
                });
            }
            Action::ToggleSwipe => {
                self.state.swipe_history = !self.state.swipe_history;
                let (plain, held) = match self.state.swipe_history {
                    true => ("back and forward", "up and down the folders"),
                    false => ("up and down the folders", "back and forward"),
                };
                self.state.info(format!(
                    "Two fingers moved sideways go {plain}, and with {SWIPE_KEY} held {held}"
                ));
            }
            Action::OpenThemes => self.themes_window.toggle(),
            Action::OpenLicences => self.licences_window.toggle(),
            Action::OpenKinds => self.kinds_window.toggle(),
            Action::OpenUserCommands => self.user_commands_window.toggle(),
            Action::RunUser(at) => self.run_user(at),
            Action::KeepSelection => {
                let paths = self.state.targets.clone();
                match paths.len() {
                    0 => self.state.info("Nothing is selected to keep"),
                    n => {
                        self.state.kept_selection = paths;
                        self.state.info(format!(
                            "Kept {n} selected: Edit > Select what was kept selects them again"
                        ));
                    }
                }
            }
            Action::MakeChecksums => {
                let files: Vec<PathBuf> = (self.state.targets.iter())
                    .filter(|p| !ffss_core::remote::is_inside(p) && p.is_file())
                    .cloned()
                    .collect();
                match files.is_empty() {
                    true => self
                        .state
                        .info("Select files on this machine's disk to make their checksums"),
                    false => self.checksums_window.make(files, &self.state),
                }
            }
            Action::CheckChecksums => match self.state.picked.clone() {
                Some((path, entry)) if !entry.is_folder() => {
                    self.checksums_window.check(path, &self.state)
                }
                _ => self.state.info(
                    "Put the cursor on a list of checksums, such as SHA256SUMS or a .md5 file",
                ),
            },
            Action::AskExportSetup => self.ask_export_setup(),
            Action::AskImportSetup => self.ask_import_setup(),
            Action::OpenReport => self.report_window.toggle(),
            Action::Zoom(step) => self.zoom_steps.push(step),
            Action::ToggleFocus => {
                self.state.shell.only_panes = !self.state.shell.only_panes;
                let hint = |said: &(String, bool)| said.0.starts_with(FOCUS_HINT);
                if self.state.shell.only_panes {
                    self.say_focus_mode();
                } else if self.state.status.as_ref().is_some_and(hint) {
                    // The status bar is back, and has no need to say how.
                    self.state.status = None;
                }
            }
            Action::ToggleBar(bar) => {
                let hidden = !self.state.shell.hidden.is(bar);
                self.state.shell.hidden.set(bar, hidden);
                // The status bar says where what it says goes now, and
                // the other bars how to get them back: a tick under View > Show or hide
                // may be out of sight, in focus mode.
                let name = bar.name();
                let keys = self.state.keymap.text(Cmd::ToggleBar(bar));
                let back = match keys.is_empty() {
                    true => format!("View > Show or hide > {name} brings it back"),
                    false => format!("{keys} or View > Show or hide > {name} brings it back"),
                };
                match (bar, hidden) {
                    (Bar::Status, true) => self.state.info(format!(
                        "{name} hidden: what it says shows here for a moment. {back}"
                    )),
                    (_, true) => self.state.info(format!("{name} hidden. {back}")),
                    // It is back, and the status line need not say how.
                    (_, false) => {
                        let hint = |said: &(String, bool)| said.0.starts_with(name);
                        if self.state.status.as_ref().is_some_and(hint) {
                            self.state.status = None;
                        }
                    }
                }
            }
            Action::ShowMessages => {
                let is = |p: &Pane| matches!(p, Pane::Messages).then_some(0);
                (self.desk).show_pane(&mut self.state.shell, is, || Pane::Messages);
            }
            Action::Go { tile, to } => {
                let tile = tile
                    .filter(|t| matches!(self.desk.pane_mut(*t), Some(Pane::Files(_))))
                    .unwrap_or_else(|| self.files_pane());
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    files.go(to);
                }
            }
            Action::GoInNewPane(to) => {
                // Beside the pane it was asked from, as a tab.
                let beside = self.state.active_files;
                let into = beside.and_then(|t| {
                    let tree = self.desk.tree_mut(windows::window_of(t))?;
                    tree.tiles.parent_of(t)
                });
                let tile = self.desk.insert_pane(Pane::files(to), into);
                self.state.shell.focused_pane = Some(tile);
                self.state.active_files = Some(tile);
            }
            Action::TerminalHere => {
                // The pane finds the folder when it is drawn.
                self.add_terminal(terminal::TerminalPane::default());
            }
            Action::LeaveTerminal => {
                let tile = self.files_pane();
                if let Some(tree) = self.desk.tree_mut(windows::window_of(tile)) {
                    layout::reveal(tree, tile);
                }
                self.state.shell.focused_pane = Some(tile);
                self.state.terminals.leave = true;
            }
            Action::GoUp => self.in_files(|f| f.go_up(), "This is the top: no folder is above it"),
            Action::GoBack => self.in_files(|f| f.go_back(), "No folder was shown before this one"),
            Action::GoForward => self.in_files(|f| f.go_forward(), "Nothing to go forward to"),
            Action::GoHome => match places::home() {
                Some(home) => self.run(Action::Go {
                    tile: None,
                    to: home,
                }),
                None => self.state.error("This system names no home folder"),
            },
            Action::StepFilesPane { forward } => self.step_files_pane(forward),
            Action::Reload => self.state.reload(),
            Action::ToggleHidden => self.in_files(
                |f| {
                    f.hidden = !f.hidden;
                    true
                },
                "",
            ),
            Action::ToggleTags => self.in_files(
                |f| {
                    f.tags = !f.tags;
                    true
                },
                "",
            ),
            Action::ToggleFoldersFirst => {
                let usual = self.state.folders_first;
                let tile = self.files_pane();
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    let first = !files.folders_first.unwrap_or(usual);
                    // A pane that does as is usual goes by it again.
                    files.folders_first = Some(first).filter(|first| *first != usual);
                    self.state.info(match first {
                        true => "This pane lists folders before the files",
                        false => "This pane lists folders among the files",
                    });
                }
            }
            Action::ToggleFold => {
                let tile = self.files_pane();
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    files.fold = !files.fold;
                    files.unfolded.clear();
                    self.state.info(match files.fold {
                        true => {
                            "This pane lists files of the same name as one row: what is done \
                             to the row is done to all of them"
                        }
                        false => "This pane lists every file by itself",
                    });
                }
            }
            Action::ToggleUnfold => self.in_files(
                |f| {
                    f.unfold = f.fold;
                    f.fold
                },
                "This pane folds no files: turn that on in View > Files panes first",
            ),
            Action::AskFoldLead => {
                let tile = self.files_pane();
                let own = match self.desk.pane_mut(tile) {
                    Some(Pane::Files(files)) => files.lead.clone(),
                    _ => None,
                };
                let lead = own.unwrap_or_else(|| self.state.fold_lead.clone());
                self.state.dialog = Some(Dialog::fold_lead(&lead));
            }
            Action::SetFoldLead { lead, usual } => {
                let said = lead.join(", ");
                if usual {
                    self.state.fold_lead = lead;
                    self.state.info(format!(
                        "In panes that never said, a folded row is led by: {said}"
                    ));
                } else {
                    let same = lead == self.state.fold_lead;
                    self.in_files(
                        |f| {
                            // A pane that does as is usual goes by it again.
                            f.lead = (!same).then_some(lead);
                            true
                        },
                        "",
                    );
                    self.state
                        .info(format!("In this pane a folded row is led by: {said}"));
                }
            }
            Action::ToggleFoldersFirstUsual => {
                self.state.folders_first = !self.state.folders_first;
                self.state.info(match self.state.folders_first {
                    true => "Files panes list folders before the files",
                    false => "Files panes list folders among the files",
                });
            }
            Action::ToggleParentRow => {
                self.state.parent_row = !self.state.parent_row;
                self.state.info(match self.state.parent_row {
                    true => {
                        "Files panes start with \"..\", which goes up to the folder they are in"
                    }
                    false => "Files panes no longer start with \"..\"",
                });
            }
            Action::ColumnsForNewPanes => {
                let tile = self.files_pane();
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    self.state.new_columns = panes::NewColumns::of(files);
                    let said = "New Files panes start with the columns of this one";
                    self.state.info(said);
                }
            }
            Action::Open(path) => self.state.open(path),
            Action::Enter(path) => self.state.open_or_run(path, true),
            Action::RunPicked => match self.state.picked.clone() {
                Some((path, _)) => self.run(Action::Run(path)),
                None => self.state.info("The cursor is on nothing to run"),
            },
            Action::Run(path) => self.run_file(path),
            Action::OpenAsFolder => match self.state.picked.clone() {
                Some((path, _)) => self.run(Action::Go {
                    tile: None,
                    to: path,
                }),
                None => self.state.info("The cursor is on nothing to open"),
            },
            Action::ShowTasks => {
                let is = |p: &Pane| matches!(p, Pane::Tasks).then_some(0);
                (self.desk).show_pane(&mut self.state.shell, is, || Pane::Tasks);
            }
            Action::ToggleFlat => {
                let tile = self.files_pane();
                let (round, wake) = (self.state.flat_round, self.state.wake.clone());
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    files.flat = match files.flat.take() {
                        Some(_) => None,
                        None => Some(flat::FlatView::start(
                            flat::Source::Tree,
                            files.dir.clone(),
                            files.hidden,
                            round,
                            None,
                            &wake,
                        )),
                    };
                    files.selected.clear();
                    files.cursor = None;
                }
            }
            Action::ShowFound(paths) => {
                if paths.is_empty() {
                    return;
                }
                let dir = ffss_core::flat::common_dir(&paths);
                let tile = self.files_pane();
                let _ = (self.desk).go_to(&mut self.state.shell, None, Some(tile));
                let tile = self.files_pane();
                let (round, wake) = (self.state.flat_round, self.state.wake.clone());
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    files.go(dir.clone());
                    files.flat = Some(flat::FlatView::start(
                        flat::Source::Found(std::sync::Arc::new(paths)),
                        dir,
                        files.hidden,
                        round,
                        None,
                        &wake,
                    ));
                    files.selected.clear();
                    files.cursor = None;
                }
                self.state.shell.focused_pane = Some(tile);
            }
            Action::ShowInFiles(path) => {
                let tile = self.files_pane();
                // It may have been closed since: then a new one shows.
                let _ = (self.desk).go_to(&mut self.state.shell, None, Some(tile));
                self.run(Action::GoToPath(path));
            }
            Action::ShowSearch => {
                let is = |p: &Pane| matches!(p, Pane::Search(_)).then_some(0);
                let new = || Pane::Search(Default::default());
                let had = self.state.shell.focused_pane;
                let reach = self.state.search_reach;
                let tile = (self.desk).show_pane_within(&mut self.state.shell, reach, is, new);
                // Asked for again while it has the keys: the other of
                // the home folder and all disks.
                let usual = self.state.names.all;
                if had == Some(tile)
                    && let Some(Pane::Search(search)) = self.desk.pane_mut(tile)
                {
                    search.switch(usual);
                }
                self.state.shell.focused_pane = Some(tile);
                self.state.search_asked = true;
            }
            Action::SearchHere => {
                let is = |p: &Pane| matches!(p, Pane::Search(_)).then_some(0);
                let new = || Pane::Search(Default::default());
                let reach = self.state.search_reach;
                let tile = (self.desk).show_pane_within(&mut self.state.shell, reach, is, new);
                let here = self.state.active_dir.clone();
                if let Some(Pane::Search(search)) = self.desk.pane_mut(tile) {
                    search.under = here;
                }
                self.state.shell.focused_pane = Some(tile);
                self.state.search_asked = true;
            }
            Action::SetSearchReach(reach) => {
                self.state.search_reach = reach;
                let said = search::reach_label(reach);
                self.state
                    .info(format!("The Search names shortcut now: {said}"));
            }
            Action::ToggleSearchAll => {
                self.state.names.all = !self.state.names.all;
                self.state.info(match self.state.names.all {
                    true => "A search for a name now starts in all disks of this machine",
                    false => "A search for a name now starts in your home folder",
                });
            }
            Action::StopTask(id) => self.state.stop_task(id),
            Action::PauseTask(id) => self.state.pause_task(id),
            Action::PauseTasks => self.state.pause_tasks(),
            Action::StartTask(id) => self.state.start_task(id),
            Action::ToggleQueue => self.state.toggle_queue(),
            Action::ToggleVerify => self.state.toggle_verify(),
            Action::ToggleKeepTerminalText => self.state.toggle_keep_terminal_text(),
            Action::ToggleCloseDoneTerminals => self.state.toggle_close_done_terminals(),
            Action::ClearTasks => self.state.clear_tasks(),
            Action::Rate(rate) => {
                let paths = self.state.targets.clone();
                let tile = self.files_pane();
                if self.state.rate_advance
                    && !paths.is_empty()
                    && let Some(Pane::Files(files)) = self.desk.pane_mut(tile)
                {
                    // A selection stays where it is: it is given its
                    // stars as one.
                    files.advance = files.selected.is_empty();
                }
                self.state.rate(paths, rate)
            }
            Action::ToggleRateAdvance => {
                self.state.rate_advance = !self.state.rate_advance;
                self.state.info(match self.state.rate_advance {
                    true => "The cursor goes to the next file after stars were given with a key",
                    false => "The cursor stays where it is after stars were given",
                });
            }
            Action::ToggleNotesName => {
                use ffss_core::sidecar::Style;
                let mut way = self.state.notes_way;
                way.style = match way.style {
                    Style::Short => Style::Full,
                    Style::Full => Style::Short,
                };
                self.state.notes_way = way;
                ffss_core::sidecar::set_way(way);
                self.state.info(match way.style {
                    Style::Short => {
                        "A new notes file is named without the ending of its photo: IMG.xmp, \
                         as Lightroom reads it"
                    }
                    Style::Full => {
                        "A new notes file is named with the whole name of its photo: \
                         IMG.CR2.xmp, as darktable writes it"
                    }
                });
            }
            Action::ToggleNotesBoth => {
                let mut way = self.state.notes_way;
                way.both = !way.both;
                self.state.notes_way = way;
                ffss_core::sidecar::set_way(way);
                self.state.info(match way.both {
                    true => "A photo that is given stars gets notes files under both names",
                    false => "A photo that is given stars gets one notes file",
                });
            }
            Action::SyncNotes => {
                let paths = self.state.targets.clone();
                match paths.is_empty() {
                    true => {
                        (self.state).info("Nothing is selected to bring the notes files of in sync")
                    }
                    false => self.state.start(Job::SyncNotes(paths)),
                }
            }
            Action::Only(by) => {
                let tile = self.files_pane();
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    files.only = by;
                    if by.is_none() {
                        self.state
                            .info("This pane lists everything again, whatever its stars");
                    }
                }
            }
            Action::OnlyTag(tag) => {
                let tile = self.files_pane();
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    if tag.is_none() {
                        self.state
                            .info("This pane lists everything again, whatever its tags");
                    }
                    files.tag = tag;
                }
            }
            Action::ToggleFilterExact => {
                let usual = self.state.filter_exact;
                let tile = self.files_pane();
                if let Some(Pane::Files(files)) = self.desk.pane_mut(tile) {
                    let exact = !files.exact.unwrap_or(usual);
                    files.exact = Some(exact);
                    self.state
                        .info(quick::said_of(exact, "The filter of this pane"));
                }
            }
            Action::ToggleFilterExactUsual => {
                self.state.filter_exact = !self.state.filter_exact;
                let said = quick::said_of(
                    self.state.filter_exact,
                    "The filter of the panes that do not say for themselves",
                );
                self.state.info(said);
            }
            Action::ClearFilter => self.in_files(
                |f| {
                    let had = f.filtered();
                    f.clear_filter();
                    had
                },
                "This pane has no filter to take away",
            ),
            Action::RateFiles(mut paths, grade) => {
                // The file under the cursor of a list that folds stands
                // for the files folded with it.
                let picked = self.state.picked.as_ref().map(|(path, _)| path);
                if paths.first() == picked && paths.len() == 1 {
                    paths.extend(self.state.picked_with.iter().cloned());
                }
                self.state.rate(paths, state::Rate::To(grade))
            }
            Action::NoteFiles(mut paths, fields) => {
                let picked = self.state.picked.as_ref().map(|(path, _)| path);
                if paths.first() == picked && paths.len() == 1 {
                    paths.extend(self.state.picked_with.iter().cloned());
                }
                let notes = paths.into_iter().map(|path| (path, fields.clone()));
                self.state.start(Job::Note(notes.collect()));
            }
            Action::TagFiles(mut paths, tags) => {
                let picked = self.state.picked.as_ref().map(|(path, _)| path);
                if paths.first() == picked && paths.len() == 1 {
                    paths.extend(self.state.picked_with.iter().cloned());
                }
                let tags = paths.into_iter().map(|path| (path, tags.clone()));
                self.state.start(Job::Tag(tags.collect()));
            }
            Action::Start(job) => self.state.start(job),
            Action::StartPlanned(job, plan) => self.state.start_planned(job, &plan),
            Action::Checked(checked) => self.state.checked(*checked),
            Action::CopyTo(order) => self.state.copy_to(order),
            Action::AskCopyTo { moving } => self.ask_copy_to(moving),
            Action::StartAll(jobs) => jobs.into_iter().for_each(|job| self.state.start(job)),
            Action::AsAdmin(job) => self.state.start_as_admin(job),
            Action::ShowTrash => {
                let is = |p: &Pane| matches!(p, Pane::Trash(_)).then_some(0);
                let new = || Pane::Trash(Default::default());
                (self.desk).show_pane(&mut self.state.shell, is, new);
            }
            Action::SearchRelations => {
                self.state.relations.find = true;
                let is = |p: &Pane| matches!(p, Pane::Relations(_)).then_some(0);
                let new = || Pane::Relations(Default::default());
                (self.desk).show_pane(&mut self.state.shell, is, new);
            }
            Action::ShowRelations(path) => {
                let path =
                    path.or_else(|| self.state.picked.as_ref().map(|(path, _)| path.clone()));
                self.state.relations.asked = path;
                let is = |p: &Pane| matches!(p, Pane::Relations(_)).then_some(0);
                let new = || Pane::Relations(Default::default());
                (self.desk).show_pane(&mut self.state.shell, is, new);
            }
            Action::ShowSpace | Action::ShowMetadata => {
                let space = matches!(action, Action::ShowSpace);
                let is = |p: &Pane| match (p, space) {
                    (Pane::Space(_), true) | (Pane::Metadata(_), false) => Some(0),
                    _ => None,
                };
                let new = || match space {
                    true => Pane::Space(Default::default()),
                    false => Pane::Metadata(Default::default()),
                };
                // A new one is a tab beside the Preview pane, which goes
                // by a Files pane as it does: as a tab of the Files pane
                // it would hide the folder it draws.
                let tree = &self.desk.workspaces[self.desk.active].tree;
                let any = (tree.tiles.tiles()).any(|tile| match tile {
                    egui_tiles::Tile::Pane(pane) => is(pane).is_some(),
                    _ => false,
                });
                let beside = (tree.tiles.iter())
                    .find(|(_, tile)| matches!(tile, egui_tiles::Tile::Pane(Pane::Preview(_))))
                    .and_then(|(preview, _)| tree.tiles.parent_of(*preview))
                    .filter(|_| !any);
                match beside {
                    Some(panel) => {
                        let tile = self.desk.insert_pane(new(), Some(panel));
                        self.state.shell.focused_pane = Some(tile);
                    }
                    None => {
                        (self.desk).show_pane(&mut self.state.shell, is, new);
                    }
                }
            }
            Action::AskPurge(items) => self.state.dialog = Some(Dialog::Purge(items)),
            Action::Transfer { from, to, moving } => self.state.transfer(from, to, moving),
            Action::Select(change) => self.in_files(
                |f| {
                    f.select = Some(change);
                    true
                },
                "",
            ),
            Action::SelectMatching { pattern, add } => {
                self.state.note_pattern(&pattern);
                self.in_files(
                    |f| {
                        f.matching = Some((pattern, add));
                        true
                    },
                    "",
                )
            }
            // A question that is open is answered first: the keys of
            // these commands mean nothing while it is.
            _ if self.state.dialog.is_some() => {}
            Action::AskTag => {
                let paths = self.state.targets.clone();
                match paths.first().map(|first| ffss_core::tags::can_tag(first)) {
                    None => self.state.info("Nothing is selected to tag"),
                    Some(Err(why)) => self.state.info(why),
                    Some(Ok(())) => self.state.dialog = Some(Dialog::tag(paths)),
                }
            }
            Action::AskSelect { add } => match self.state.active_dir {
                Some(_) => {
                    let under = self.state.picked.as_ref().map(|(_, entry)| entry);
                    let last = self.state.patterns.first();
                    self.state.dialog = Some(Dialog::select(add, under, last));
                }
                None => self.state.info("No folder is shown to select in"),
            },
            Action::AskFilter => self.in_files(
                |f| {
                    f.ask_filter = true;
                    true
                },
                "",
            ),
            Action::Copy | Action::Cut => {
                let cut = action == Action::Cut;
                let paths = self.state.targets.clone();
                if paths.is_empty() {
                    return self.state.info("Nothing is selected");
                }
                let what = match paths.as_slice() {
                    [one] => panes::folder_name(one),
                    many => format!("{} items", many.len()),
                };
                self.state.info(match cut {
                    true => format!("{what} will be moved to where you paste"),
                    false => format!("{what} will be copied to where you paste"),
                });
                // The files go to the clipboard of the system, where another
                // file manager can paste them. Where there is none they go
                // as text, the paths one to a line.
                // What is on a server is no file another program can
                // take: its paths go as text.
                let far = paths.iter().any(|p| ffss_core::remote::is_inside(p));
                let put = (self.state.clipboard.as_mut().filter(|_| !far)).map(|c| c.put(&paths));
                if !matches!(put, Some(Ok(()))) {
                    let lines: Vec<String> =
                        paths.iter().map(|p| p.display().to_string()).collect();
                    self.state.to_clipboard = Some(lines.join("\n"));
                }
                self.state.clip = Some(Clip { paths, cut });
            }
            Action::Paste => {
                let Some(to) = self.state.active_dir.clone() else {
                    return self.state.info("No folder is shown to paste into");
                };
                // Files that another program put on the clipboard of the
                // system since are copied here.
                let outside = (self.state.clipboard.as_mut()).and_then(|c| c.files());
                let ours = self.state.clip.as_ref().map(|c| &c.paths);
                if let Some(files) = outside.filter(|files| Some(files) != ours) {
                    return self.state.transfer(files, to, false);
                }
                let Some(clip) = self.state.clip.clone() else {
                    return self.state.info("Nothing was copied or cut to paste");
                };
                if clip.cut {
                    // What was cut is moved once.
                    self.state.clip = None;
                }
                self.state.transfer(clip.paths, to, clip.cut);
            }
            Action::Trash => match self.state.targets.clone() {
                paths if paths.is_empty() => self.state.info("Nothing is selected"),
                // An archive has no trash: there it is asked, and then
                // deleted for good.
                paths if self.state.active_archive.is_some() => {
                    self.state.dialog = Some(Dialog::Delete(paths))
                }
                // And so has a server, and Android.
                paths
                    if !ffss_core::ops::CAN_TRASH
                        || paths.iter().any(|p| ffss_core::remote::is_inside(p)) =>
                {
                    self.state.dialog = Some(Dialog::Delete(paths))
                }
                paths => self.state.start(Job::Trash(paths)),
            },
            Action::PasteLink { hard } => {
                let Some(to) = self.state.active_dir.clone() else {
                    return self.state.info("No folder is shown to make a link in");
                };
                if self.state.active_archive.is_some() || ffss_core::remote::is_inside(&to) {
                    return (self.state)
                        .info("A link can only be made in a folder on a disk of this computer");
                }
                // To the files another program put on the clipboard of
                // the system since, as Paste copies those.
                let outside = (self.state.clipboard.as_mut()).and_then(|c| c.files());
                let ours = self.state.clip.as_ref().map(|c| c.paths.clone());
                match outside.or(ours) {
                    Some(from) => self.state.start(Job::Link {
                        from,
                        to,
                        hard,
                        how: ffss_core::ops::How::keeping_both(),
                    }),
                    None => (self.state).info("Copy what the link is to lead to first"),
                }
            }
            Action::AskEmptyTrash => self.state.dialog = Some(Dialog::EmptyTrash),
            Action::Leave => self.state.leave(),
            Action::LeaveNow => self.state.may_close = true,
            Action::EjectHere => match self.state.active_dir.clone() {
                Some(dir) => self.state.start(Job::Eject(dir)),
                None => self
                    .state
                    .info("No folder is shown whose disk could be ejected"),
            },
            Action::AskPack => {
                let from = self.state.targets.clone();
                match self.state.active_dir.clone() {
                    Some(dir) if !from.is_empty() => {
                        self.state.dialog = Some(Dialog::pack(dir, from))
                    }
                    _ => self.state.info("Nothing is selected to pack"),
                }
            }
            Action::AskDelete => match self.state.targets.clone() {
                paths if paths.is_empty() => self.state.info("Nothing is selected"),
                paths => self.state.dialog = Some(Dialog::Delete(paths)),
            },
            Action::AskRename => match self.state.picked.clone() {
                _ if self.state.target_rows > 1 && self.state.active_archive.is_some() => self
                    .state
                    .info("In an archive, rename one at a time: select only one"),
                _ if self.state.target_rows > 1 => {
                    let paths = self.state.targets.clone();
                    // When each was changed, as the list read it.
                    let listing = match self.state.active_dir.clone() {
                        Some(dir) => match self.state.folder(&dir) {
                            state::Folder::Ready(listing) => Some(listing),
                            _ => None,
                        },
                        None => None,
                    };
                    let by_name: std::collections::HashMap<_, _> = (listing.iter())
                        .flat_map(|l| l.entries.iter())
                        .map(|e| (e.file_name.as_os_str(), e.modified))
                        .collect();
                    let dates = (paths.iter())
                        .map(|p| {
                            p.file_name()
                                .and_then(|n| by_name.get(n).copied().flatten())
                        })
                        .collect();
                    self.state.dialog = Some(Dialog::rename_many(paths, dates));
                }
                Some((path, _)) => {
                    let with = self.state.picked_with.clone();
                    self.state.dialog = Some(Dialog::rename(path, with))
                }
                None => self.state.info("The cursor is on nothing to rename"),
            },
            Action::AskNewFile => match self.state.active_dir.clone() {
                Some(_) if self.state.active_archive.is_some() => self
                    .state
                    .info("A new file can only be made on the disk, not in an archive"),
                Some(dir) => self.state.dialog = Some(Dialog::new_file(dir)),
                None => self.state.info("No folder is shown to make a file in"),
            },
            Action::Undo => self.state.undo(),
            Action::Redo => self.state.redo(),
            Action::HistoryEarlier => self.state.history_earlier(),
            Action::HistoryLater => self.state.history_later(),
            Action::HistoryGo(to) => self.state.history_go(to),
            Action::ShowHistory => {
                let is = |p: &Pane| matches!(p, Pane::History).then_some(0);
                (self.desk).show_pane(&mut self.state.shell, is, || Pane::History);
            }
            Action::AskKept => {
                self.state.measure_kept(None);
                let s = &self.state;
                let dialog = Dialog::kept(s.kept_limits, s.keep_history, s.history_days);
                self.state.dialog = Some(dialog);
            }
            Action::SetKept { limits, keep, days } => {
                self.state.set_keep_history(keep, days);
                self.state.set_kept_limits(limits);
            }
            Action::ToggleKeepHistory => {
                let (keep, days) = (!self.state.keep_history, self.state.history_days);
                self.state.set_keep_history(keep, days);
            }
            Action::FreeKept => self.state.free_kept(),
            Action::View => match self.state.picked.clone() {
                Some(_) => {
                    let is = |p: &Pane| matches!(p, Pane::Preview(_)).then_some(0);
                    let new = || Pane::Preview(panes::PreviewPane::default());
                    (self.desk).show_pane(&mut self.state.shell, is, new);
                }
                None => self.state.info("The cursor is on nothing to view"),
            },
            Action::Edit => match self.state.picked.clone() {
                Some((_, entry)) if entry.is_folder() => {
                    self.state.info("A folder has no text to edit")
                }
                Some((path, _)) => self.state.edit(path),
                None => self.state.info("The cursor is on nothing to edit"),
            },
            Action::CompareFolders(tile) => {
                let Some(left) = self.state.active_dir.clone() else {
                    return self.state.info("No folder is shown to compare");
                };
                match self.other_files_dir() {
                    Some(right) => self.compare_folders(tile, left, right),
                    None => self.state.info(
                        "There is no other Files pane here: split this one to have a second folder to compare with",
                    ),
                }
            }
            Action::CompareAgain(left, right) => self.compare_folders(None, left, right),
            Action::CompareFiles(tile) => match self.files_to_compare() {
                Ok((left, right)) => {
                    let tile = self.compare_pane(tile);
                    if let Some(Pane::Compare(pane)) = self.desk.pane_mut(tile) {
                        compare::files(pane, left, right, &self.state);
                    }
                }
                Err(why) => self.state.info(why),
            },
            Action::ToOtherPane { moving } => {
                let from = self.state.targets.clone();
                if from.is_empty() {
                    return self.state.info("Nothing is selected");
                }
                match self.other_files_dir() {
                    Some(to) if Some(&to) == self.state.active_dir.as_ref() => self
                        .state
                        .info("The other Files pane shows this same folder"),
                    Some(to) => self.state.transfer(from, to, moving),
                    None => self.state.info(
                        "There is no other Files pane here: split this one to have a second folder",
                    ),
                }
            }
            Action::AskOpenWith => match self.state.picked.clone() {
                Some(_) if self.state.active_archive.is_some() => self
                    .state
                    .info("Copy the file out of the archive to open it with another program"),
                Some((path, _)) => {
                    let last = self.state.programs.first();
                    self.state.dialog = Some(Dialog::open_with(path, last));
                }
                None => self.state.info("The cursor is on nothing to open"),
            },
            Action::OpenWith {
                path,
                program,
                always,
            } => self.state.open_with(&path, program, always),
            Action::StartWith { run, files } => self.state.start_with(&run, &files),
            Action::AskProperties => match self.state.picked.clone() {
                Some(_) if self.state.active_archive.is_some() => self
                    .state
                    .info("Properties are only shown for what is on the disk"),
                Some((path, _)) => self.state.properties(path),
                None => self.state.info("The cursor is on nothing to show"),
            },
            Action::PropertiesOf(path) => self.state.properties(path),
            Action::AskGoTo => {
                let from = self.state.active_dir.clone().unwrap_or_else(places::start);
                self.state.dialog = Some(Dialog::go_to(from));
            }
            Action::AskConnect => {
                let from = self.state.active_dir.clone().unwrap_or_else(places::start);
                self.state.dialog = Some(Dialog::connect(from));
            }
            Action::SignIn(server, answers) => self.state.sign_in(server, answers),
            Action::Pack(job, password) => {
                if let (Job::Pack { to, .. }, false) = (&job, password.0.is_empty()) {
                    ffss_core::archive::lock_new(to, &password.0);
                }
                self.state.start(job);
            }
            Action::AskUnlock => self.state.ask_unlock(),
            Action::Unlock(archive, password) => self.state.unlock(archive, password.0),
            Action::AskNewFolder => match self.state.active_dir.clone() {
                Some(dir) => self.state.dialog = Some(Dialog::new_folder(dir)),
                None => self.state.info("No folder is shown to make one in"),
            },
        }
    }

    /// Says how to leave focus mode: its bars and menus are hidden.
    fn say_focus_mode(&mut self) {
        let keys = match self.state.keymap.text(Cmd::FocusMode) {
            keys if keys.is_empty() => "Esc".to_owned(),
            keys => format!("{keys} or Esc"),
        };
        (self.state).info(format!("{FOCUS_HINT}{keys} brings the bars back"));
    }

    /// Makes the main window full screen when focus mode starts, and as
    /// it was before when it ends.
    fn follow_focus_mode(&mut self, ctx: &egui::Context) {
        let on = self.state.shell.only_panes;
        let full = |on| {
            let cmd = egui::ViewportCommand::Fullscreen(on);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, cmd);
        };
        match self.full_before {
            None if on => {
                let before = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                if !before {
                    full(true);
                }
                self.full_before = Some(before);
            }
            Some(before) if !on => {
                if !before {
                    full(false);
                }
                self.full_before = None;
            }
            _ => {}
        }
    }

    /// Without the status bar, in focus mode or when the user left it
    /// out, what it is given to say shows over the bottom of the panes
    /// for a few seconds.
    fn focus_note(&mut self, ctx: &egui::Context) {
        /// How long a message shows, in seconds.
        const SHOWN: f64 = 4.0;
        if self.state.shell.shows(Bar::Status) {
            // What is said from here on is new when the bar goes again.
            self.note = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let said = self.state.said;
        let since = match self.note {
            Some((n, since)) if n == said => since,
            _ => {
                self.note = Some((said, now));
                now
            }
        };
        let left = SHOWN - (now - since);
        let Some((text, error)) = self.state.status.clone().filter(|_| left > 0.0) else {
            return;
        };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        egui::Area::new(egui::Id::unique("ffss::focus note"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -12.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let color = match error {
                        true => ui.visuals().error_fg_color,
                        false => ui.visuals().text_color(),
                    };
                    ui.label(RichText::new(text).color(color));
                });
            });
    }

    /// Every action the command search offers right now.
    fn search_entries(&mut self) -> Vec<Entry<Action>> {
        let (own, devices, network) = self.state.places();
        let keys = &self.state.keymap;
        let modules = &self.state.shell.modules;
        let mut e: Vec<Entry<Action>> = Cmd::all()
            .into_iter()
            .filter(|c| *c != Cmd::OpenSearch)
            // A module hidden under View is not offered here either.
            .filter(|c| !matches!(c, Cmd::AddPane(k) if !modules.shows(*k)))
            .map(|c| Entry::new(c.label(), keys.text(c), c.action()))
            .collect();
        for w in &self.state.shell.windows {
            let to = windows::MoveTo::Window(*w);
            e.push(Entry::new(
                format!("Pane: move to {}", windows::label(*w)),
                "",
                Action::Shell(Ask::MovePane { tile: None, to }),
            ));
        }
        for dir in &self.state.bookmarks {
            e.push(Entry::new(
                format!("Go to: {}", panes::folder_name(dir)),
                dir.display().to_string(),
                Action::Go {
                    tile: None,
                    to: dir.clone(),
                },
            ));
        }
        for place in own.iter().chain(devices.iter()).chain(network.iter()) {
            e.push(Entry::new(
                format!("Go to: {}", place.name),
                place.path.display().to_string(),
                Action::Go {
                    tile: None,
                    to: place.path.clone(),
                },
            ));
        }
        e
    }

    /// Puts `pane` beside the Files pane last used, as a tab, and gives
    /// it the keys.
    fn add_terminal(&mut self, pane: terminal::TerminalPane) {
        let beside = self.state.active_files;
        let into = beside.and_then(|t| {
            let tree = self.desk.tree_mut(windows::window_of(t))?;
            tree.tiles.parent_of(t)
        });
        let tile = self.desk.insert_pane(Pane::Terminal(pane), into);
        self.state.shell.focused_pane = Some(tile);
    }

    /// Runs the file at `path` in a new Terminal pane, in its folder, so
    /// that what it writes can be read and what it asks answered. An
    /// application of macOS is started by the system instead.
    fn run_file(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| path.display().to_string());
        if ffss_core::remote::is_inside(&path) || ffss_core::archive::is_inside(&path) {
            let msg = format!("Copy {name} to this machine's disk to run it");
            return self.state.info(msg);
        }
        let asked = path.clone();
        if ffss_core::run::is_app(&name) && state::soon(move || asked.is_dir()) != Some(false) {
            return self.state.start_app(path);
        }
        let asked = path.clone();
        if state::soon(move || asked.is_file()) == Some(false) {
            return self
                .state
                .info(format!("{name} is not a file that can be run"));
        }
        self.add_terminal(terminal::TerminalPane::running(path));
    }

    /// Runs the user's own command at `at`, with its marks replaced by
    /// what the Files pane shows.
    fn run_user(&mut self, at: usize) {
        let Some(command) = self.state.user_commands.get(at).cloned() else {
            return;
        };
        let Some(dir) = self.state.active_dir.clone() else {
            return self.state.info("No folder is shown to run the command in");
        };
        if let Some(why) = ffss_core::usercmd::refused(&dir) {
            return self.state.info(why);
        }
        if command.line.trim().is_empty() {
            return self
                .state
                .info("This command has no line to run: write one in Edit > Your commands");
        }
        let context = ffss_core::usercmd::Context {
            dir: dir.clone(),
            cursor: self.state.picked.as_ref().map(|(path, _)| path.clone()),
            selected: self.state.targets.clone(),
            other: self.other_files_dir(),
        };
        match ffss_core::usercmd::expand(&command.line, &context) {
            Err(why) => self.state.info(why),
            Ok(line) if command.terminal => {
                self.add_terminal(terminal::TerminalPane::running_line(line, dir));
            }
            Ok(line) => self.state.run_line(line, &dir),
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            let s = &mut self.state;
            ui.menu_button("File", |ui| {
                menu_item(ui, s, Cmd::Reload, "Read the folder again");
                menu_item(ui, s, Cmd::TerminalHere, "Open a terminal here");
                menu_item(ui, s, Cmd::LeaveTerminal, "Leave the terminal");
                menu_item(ui, s, Cmd::OpenWith, "Open with…");
                menu_item(ui, s, Cmd::Run, commands::RUN);
                let mut on = s.keep_terminal_text;
                let r = ui
                    .checkbox(&mut on, "Keep terminal text across restarts")
                    .on_hover_text(KEEP_TERMINAL_HINT);
                if r.changed() {
                    s.request(Action::ToggleKeepTerminalText);
                }
                let mut on = s.close_done_terminals;
                let r = ui
                    .checkbox(&mut on, "Close terminals when done")
                    .on_hover_text(CLOSE_DONE_HINT);
                if r.changed() {
                    s.request(Action::ToggleCloseDoneTerminals);
                }
                menu_item(ui, s, Cmd::Properties, "Properties…");
                menu_item(ui, s, Cmd::ShowMetadata, "Metadata");
                menu_item(ui, s, Cmd::ShowSpace, "Space used in this folder");
                menu_item(ui, s, Cmd::ShowRelations, "Relations of this file");
                menu_item(ui, s, Cmd::SearchRelations, "Search the relations…");
                menu_item(
                    ui,
                    s,
                    Cmd::CompareFolders,
                    "Compare with the other Files pane",
                );
                menu_item(ui, s, Cmd::CompareFiles, "Compare two files");
                menu_item(ui, s, Cmd::Checksums, "Checksums…");
                menu_item(ui, s, Cmd::CheckChecksums, "Check checksums…");
                ui.separator();
                menu_item(ui, s, Cmd::ShowTrash, "Trash");
                menu_item(ui, s, Cmd::EmptyTrash, "Empty the trash…");
                menu_item(ui, s, Cmd::Eject, "Eject the disk of this folder");
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                let steps = s.history.steps();
                let undo = match s.history.to_undo() {
                    Some(step) => format!("Undo: {}", steps[step].title),
                    None => "Undo".to_owned(),
                };
                let redo = match s.history.to_redo() {
                    Some(step) => format!("Redo: {}", steps[step].title),
                    None => "Redo".to_owned(),
                };
                menu_item(ui, s, Cmd::Undo, undo);
                menu_item(ui, s, Cmd::Redo, redo);
                menu_item(ui, s, Cmd::HistoryEarlier, "Earlier change");
                menu_item(ui, s, Cmd::HistoryLater, "Later change");
                menu_item(ui, s, Cmd::KeptFiles, "Kept files…");
                ui.separator();
                menu_item(ui, s, Cmd::Copy, "Copy");
                menu_item(ui, s, Cmd::Cut, "Cut");
                menu_item(ui, s, Cmd::Paste, "Paste");
                menu_item(ui, s, Cmd::PasteLink, "Paste as a link");
                menu_item(ui, s, Cmd::PasteHardLink, "Paste as a hard link");
                // A menu of their own: the Edit menu is as long as a
                // small window is tall.
                ui.menu_button("Copy or move to", |ui| {
                    menu_item(ui, s, Cmd::CopyTo, "Copy to…");
                    menu_item(ui, s, Cmd::MoveTo, "Move to…");
                });
                ui.separator();
                menu_item(ui, s, Cmd::Rename, "Rename…");
                menu_item(ui, s, Cmd::NewFolder, "New folder…");
                menu_item(ui, s, Cmd::NewFile, "New file…");
                menu_item(ui, s, Cmd::Pack, "Pack into an archive…");
                menu_item(ui, s, Cmd::Unlock, "Unlock the archive…");
                menu_item(ui, s, Cmd::Trash, "Move to the trash");
                menu_item(ui, s, Cmd::Delete, "Delete for good…");
                ui.separator();
                let mut on = s.verify;
                let r = ui
                    .checkbox(&mut on, "Verify copies")
                    .on_hover_text(VERIFY_HINT);
                if r.changed() {
                    s.request(Action::ToggleVerify);
                }
                let mut on = s.queue;
                let r = ui
                    .checkbox(&mut on, "Copy one at a time")
                    .on_hover_text(QUEUE_HINT);
                if r.changed() {
                    s.request(Action::ToggleQueue);
                }
                menu_item(ui, s, Cmd::PauseTasks, "Pause or resume the tasks");
                let mut on = s.keep_history;
                let r = ui
                    .checkbox(&mut on, "Keep history across restarts")
                    .on_hover_text(KEEP_HINT);
                if r.changed() {
                    s.request(Action::ToggleKeepHistory);
                }
                ui.separator();
                menu_item(ui, s, Cmd::Select(Select::All), "Select all");
                menu_item(ui, s, Cmd::Select(Select::None), "Select nothing");
                menu_item(ui, s, Cmd::Select(Select::Invert), "Invert the selection");
                // The rarer ways, in a menu of their own: the Edit menu has
                // to fit a window that is not tall.
                ui.menu_button("More ways to select", |ui| {
                    menu_item(ui, s, Cmd::SelectPattern, "Select by pattern…");
                    menu_item(ui, s, Cmd::DeselectPattern, "Deselect by pattern…");
                    menu_item(
                        ui,
                        s,
                        Cmd::Select(Select::SameEnding),
                        "Select the same ending",
                    );
                    menu_item(ui, s, Cmd::KeepSelection, "Keep the selection");
                    menu_item(ui, s, Cmd::Select(Select::Kept), "Select what was kept");
                    if tags::usual() {
                        ui.separator();
                        let rejected = Cmd::Select(Select::Rejected);
                        menu_item(ui, s, rejected, "Select what is rejected");
                        for stars in 1..=5 {
                            let label = format!("Select {} or more", "★".repeat(stars));
                            menu_item(ui, s, Cmd::Select(Select::Stars(stars as u8)), label);
                        }
                    }
                });
                if tags::usual() {
                    // Tags are here, not in a line of their own: the
                    // Edit menu is as long as a small window is tall.
                    ui.menu_button("Stars and tags", |ui| {
                        menu_item(ui, s, Cmd::Tag, "Tags…");
                        ui.separator();
                        for stars in (0..=5).rev() {
                            let label = match stars {
                                0 => "No stars".to_owned(),
                                stars => "★".repeat(stars),
                            };
                            let to = state::Rate::To(ffss_core::tags::Grade::stars(stars as u8));
                            menu_item(ui, s, Cmd::Rate(to), label);
                        }
                        let reject = state::Rate::To(ffss_core::tags::Grade::Rejected);
                        menu_item(ui, s, Cmd::Rate(reject), "Rejected");
                        ui.separator();
                        menu_item(ui, s, Cmd::Rate(state::Rate::More), "One star more");
                        menu_item(ui, s, Cmd::Rate(state::Rate::Less), "One star less");
                        ui.separator();
                        menu_item(
                            ui,
                            s,
                            Cmd::RateAdvance,
                            "Go to the next file after giving stars",
                        );
                        ui.menu_button("List only", |ui| {
                            let rejected = Cmd::Only(Some(Select::Rejected));
                            menu_item(ui, s, rejected, "What is rejected");
                            for stars in 1..=5 {
                                let label = format!("{} or more", "★".repeat(stars));
                                let by = Cmd::Only(Some(Select::Stars(stars as u8)));
                                menu_item(ui, s, by, label);
                            }
                            menu_item(ui, s, Cmd::Only(None), "Everything again");
                        });
                        ui.menu_button("Notes files beside photos", |ui| {
                            menu_item(ui, s, Cmd::SyncNotes, "Bring in sync");
                            menu_item(
                                ui,
                                s,
                                Cmd::NotesName,
                                "Name new ones IMG.xmp, or IMG.CR2.xmp",
                            );
                            menu_item(ui, s, Cmd::NotesBoth, "Make new ones under both names");
                        });
                    });
                }
                ui.separator();
                menu_item(ui, s, Cmd::OpenSearch, "Search commands…");
                ui.separator();
                menu_item(ui, s, Cmd::ExportSetup, "Export setup…");
                menu_item(ui, s, Cmd::ImportSetup, "Import setup…");
                ui.separator();
                menu_item(ui, s, Cmd::Shortcuts, "Keyboard shortcuts…");
                menu_item(ui, s, Cmd::FileTypes, "File types…");
                menu_item(ui, s, Cmd::UserCommands, "Your commands…");
                let mut on = s.vim;
                let r = ui.checkbox(&mut on, "Vim keys").on_hover_text(VIM_HINT);
                if r.changed() {
                    s.request(Action::ToggleVim);
                }
                let mut all = s.names.all;
                let r = ui
                    .checkbox(&mut all, "Search names in all disks")
                    .on_hover_text(
                        "Whether a search for a part of a name starts in every disk of this \
                     machine or in your home folder. The Search pane switches for one search",
                    );
                if r.changed() {
                    s.request(Action::ToggleSearchAll);
                }
                ui.menu_button("Search names shortcut", |ui| {
                    for reach in Reach::ALL {
                        let keys = s.keymap.text(Cmd::SearchReach(reach));
                        let on = s.search_reach == reach;
                        if widgets::menu_tick(ui, on, search::reach_label(reach), keys) {
                            s.request(Action::SetSearchReach(reach));
                        }
                    }
                });
                let mut on = s.swipe_history;
                let r = ui
                    .checkbox(&mut on, "Swipe goes back and forward")
                    .on_hover_text(format!(
                        "Two fingers moved sideways on a touchpad turn the page in a Files pane.
Off: they go up to the folder this one is in and down into the one under the cursor, \
and with {SWIPE_KEY} held back and forward.
On: they go back and forward, and with {SWIPE_KEY} held up and down the folders."
                    ));
                if r.changed() {
                    s.request(Action::ToggleSwipe);
                }
            });
            ui.menu_button("Go", |ui| {
                menu_item(ui, s, Cmd::GoBack, "Back");
                menu_item(ui, s, Cmd::GoForward, "Forward");
                menu_item(ui, s, Cmd::GoUp, "Up");
                menu_item(ui, s, Cmd::GoHome, "Home");
                ui.separator();
                menu_item(ui, s, Cmd::GoTo, "Go to a folder…");
                menu_item(ui, s, Cmd::Connect, "Connect to a server…");
                menu_item(ui, s, Cmd::Recent, "Recent folders…");
                menu_item(ui, s, Cmd::Jump, "Jump to a folder…");
                menu_item(ui, s, Cmd::Bookmarks, "Bookmarks and other panes…");
                let marked = (s.active_dir.as_ref()).is_some_and(|d| s.bookmarks.contains(d));
                let label = match marked {
                    true => "Take out of the bookmarks",
                    false => "Add to the bookmarks",
                };
                menu_item(ui, s, Cmd::Bookmark, label);
            });
            // Grouped by what an entry acts on, so that the menu stays
            // short enough for a window 800 px tall, with room to grow:
            // the files that show, the searches and lists, the panes and
            // workspaces, the window's bars, and the look last.
            ui.menu_button("View", |ui| {
                menu_item(ui, s, Cmd::ToggleHidden, "Show hidden files");
                menu_item(ui, s, Cmd::ToggleTags, "Show tags and stars");
                menu_item(
                    ui,
                    s,
                    Cmd::FlatView,
                    "Flat view: the files of every folder below",
                );
                ui.menu_button("Quick filter", |ui| {
                    menu_item(ui, s, Cmd::Filter, "Filter the names…");
                    menu_item(ui, s, Cmd::ClearFilter, "Take the filter away");
                    ui.separator();
                    let keys = s.keymap.text(Cmd::FilterExact);
                    let exact = s.active_filter_exact.unwrap_or(s.filter_exact);
                    if widgets::menu_tick(ui, exact, "Match exactly in this pane", keys) {
                        s.request(Cmd::FilterExact.action());
                    }
                    let keys = s.keymap.text(Cmd::FilterExactUsual);
                    if widgets::menu_tick(ui, s.filter_exact, "Match exactly in all panes", keys) {
                        s.request(Cmd::FilterExactUsual.action());
                    }
                    ui.separator();
                    menu_item(ui, s, Cmd::OnlyTag(Some(true)), "Only what has a tag");
                    menu_item(ui, s, Cmd::OnlyTag(Some(false)), "Only what has no tag");
                    menu_item(ui, s, Cmd::OnlyTag(None), "Whatever its tags");
                    ui.separator();
                    for stars in 1..=5 {
                        let label = match stars {
                            5 => "Only ★★★★★".to_owned(),
                            _ => format!("Only {} or more", "★".repeat(stars)),
                        };
                        menu_item(ui, s, Cmd::Only(Some(Select::Stars(stars as u8))), label);
                    }
                    menu_item(
                        ui,
                        s,
                        Cmd::Only(Some(Select::Rejected)),
                        "Only what is rejected",
                    );
                    menu_item(ui, s, Cmd::Only(None), "Whatever its stars");
                });
                ui.menu_button("Files panes", |ui| {
                    menu_item(ui, s, Cmd::ToggleFoldersFirst, "Folders first in this pane");
                    menu_item(ui, s, Cmd::FoldersFirstUsual, "Folders first in all panes");
                    // The same tick as the one the column headings offer.
                    let keys = s.keymap.text(Cmd::ParentRow);
                    if widgets::menu_tick(ui, s.parent_row, "Show \"..\" at the top", keys) {
                        s.request(Cmd::ParentRow.action());
                    }
                    ui.separator();
                    menu_item(
                        ui,
                        s,
                        Cmd::ToggleFold,
                        "Fold files of the same name in this pane",
                    );
                    menu_item(ui, s, Cmd::Unfold, "Open or fold the row under the cursor");
                    menu_item(ui, s, Cmd::FoldLead, "Endings that lead a folded row…");
                    ui.separator();
                    ui.menu_button("Columns of new Files panes", |ui| {
                        new_columns_menu(ui, s);
                    });
                });
                ui.separator();
                menu_item(ui, s, Cmd::SearchNames, "Search names…");
                menu_item(ui, s, Cmd::SearchHere, "Search names under this folder…");
                menu_item(ui, s, Cmd::ShowTasks, "Tasks");
                menu_item(ui, s, Cmd::ShowMessages, "Messages");
                menu_item(ui, s, Cmd::ShowHistory, "History");
                ui.separator();
                ui.menu_button("Panes", |ui| {
                    ui.menu_button("Add pane", |ui| {
                        let offered: Vec<PaneKind> = s.shell.modules.offered().collect();
                        for k in offered {
                            let label = pane::atoms(k, ui);
                            menu_item(ui, s, Cmd::AddPane(k), label);
                        }
                    });
                    // It stays open on a click, so a type can go several places.
                    let stays = egui::containers::menu::MenuConfig::new()
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                    egui::containers::menu::SubMenuButton::new("Modules")
                        .config(stays)
                        .ui(ui, |ui| s.shell.modules.menu(ui));
                    menu_item(ui, s, Cmd::NewPane, "New pane: select from list");
                    menu_item(ui, s, Cmd::SearchPanes, "Search for pane");
                });
                ui.menu_button("Workspaces", |ui| {
                    menu_item(ui, s, Cmd::NewWorkspace, "New workspace");
                    menu_item(ui, s, Cmd::NewEmptyWorkspace, "New empty workspace");
                    menu_item(ui, s, Cmd::CloseWorkspace, "Close workspace");
                    ui.separator();
                    menu_item(ui, s, Cmd::ResetLayout, "Reset layout");
                });
                // The window's own parts, each with a tick that says
                // whether it shows.
                ui.menu_button("Show or hide", |ui| {
                    for bar in Bar::ALL {
                        let keys = s.keymap.text(Cmd::ToggleBar(bar));
                        let shown = !s.shell.hidden.is(bar);
                        if widgets::menu_tick(ui, shown, bar.name(), keys) {
                            s.request(Action::ToggleBar(bar));
                        }
                    }
                    ui.separator();
                    for (edge, drawer) in self.desk.drawers.iter() {
                        let keys = s.keymap.text(Cmd::ToggleDrawer(edge));
                        if widgets::menu_tick(ui, drawer.open, edge.title(), keys) {
                            s.request(Cmd::ToggleDrawer(edge).action());
                        }
                    }
                });
                menu_item(ui, s, Cmd::FocusMode, "Focus mode");
                ui.separator();
                let mut changed = false;
                let themes = &mut self.themes;
                long_list::submenu(ui, "Theme", |ui| {
                    menu_item(ui, s, Cmd::Themes, "Edit themes…");
                    ui.separator();
                    // The user's own first, then the ones ffss comes with.
                    let chosen = themes.chosen().to_owned();
                    let names: Vec<String> = (themes.custom().iter())
                        .chain(theme::builtins())
                        .map(|t| t.name.clone())
                        .collect();
                    long_list::rows(ui, "themes", &names, |ui, i| {
                        if ui.radio(names[i] == chosen, &names[i]).clicked() {
                            changed |= themes.choose(&names[i]);
                            ui.close();
                        }
                    });
                });
                ui.menu_button("Zoom", |ui| {
                    menu_item(ui, s, Cmd::Zoom(ui_zoom::Step::In), "Zoom in");
                    menu_item(ui, s, Cmd::Zoom(ui_zoom::Step::Out), "Zoom out");
                    menu_item(ui, s, Cmd::Zoom(ui_zoom::Step::Reset), "Reset zoom");
                    ui.separator();
                    ui.weak(match cfg!(target_os = "macos") {
                        true => "⌘ + wheel zooms as well",
                        false => "Ctrl + wheel zooms as well",
                    });
                });
                ui.menu_button("Font", |ui| {
                    let d = FontChoice::Default;
                    changed |= ui.radio_value(&mut self.font, d, d.label()).clicked();
                    for f in [FontChoice::Iosevka, FontChoice::Plex] {
                        changed |= ui.radio_value(&mut self.font, f, f.label()).clicked();
                    }
                    ui.separator();
                    ui.weak("Terminus, sharp pixels");
                    for px in MENU_SIZES {
                        let t = FontChoice::Terminus(px);
                        changed |= ui.radio_value(&mut self.font, t, t.label()).clicked();
                    }
                });
                if changed {
                    theme::apply(ui.ctx(), self.themes.current());
                    fonts::apply_with_terminal(ui.ctx(), self.font);
                }
            });
            ui.menu_button("Help", |ui| {
                ui.weak(format!("ffss {}", env!("CARGO_PKG_VERSION")));
                ui.separator();
                let s = &mut self.state;
                menu_item(ui, s, Cmd::ReportIssue, "Report issue or idea…");
                menu_item(ui, s, Cmd::Licences, "Licences…");
                ui.separator();
                let mut on = s.diagnostics.is_on();
                let hint = "Shows over the window what takes time, frame by frame, and writes \
                            the same to a log file once a second. For finding what makes the \
                            app slow. It is off again when the app is started the next time.";
                if ui
                    .checkbox(&mut on, "Diagnostics")
                    .on_hover_text(hint)
                    .changed()
                {
                    s.diagnostics.set(on);
                }
                if let Some(path) = s.diagnostics.log_path().map(|p| p.display().to_string())
                    && ui
                        .button("Copy path of diagnostics log")
                        .on_hover_text(&path)
                        .clicked()
                {
                    ui.ctx().copy_text(path);
                }
            });
            if self.state.shell.shows(Bar::Workspaces) {
                ui.separator();
                self.desk.tabs_ui(ui, &mut self.state.shell);
            }

            // The folder of the Files pane last used, at the right edge.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(dir) = &self.state.active_dir {
                    let room = ui.available_width();
                    let color = ui.visuals().weak_text_color();
                    widgets::fading_label(ui, &dir.display().to_string(), color, room);
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // What the line had after its message in the last frame: the
            // message may take the rest, and fades out where it ends.
            let tail_id = egui::Id::unique("ffss::status tail");
            let tail: f32 = ui.data(|d| d.get_temp(tail_id)).unwrap_or(0.0);
            let mut tail_now = 0.0;
            let gap = ui.spacing().item_spacing.x;
            let room = ui.available_width() - tail - 2.0 * gap;
            match &self.state.status {
                Some((m, true)) => widgets::fading_label(ui, m, ui.visuals().error_fg_color, room),
                Some((m, false)) => widgets::fading_label(ui, m, ui.visuals().text_color(), room),
                None => widgets::fading_label(ui, "Ready", ui.visuals().weak_text_color(), room),
            };
            // The messages before this one are in the Messages pane.
            let said = self.state.messages.len();
            let earlier = said - usize::from(self.state.status.is_some()).min(said);
            if earlier > 0 {
                let label = format!("⏶ {} earlier", ffss_core::size::thousands(earlier as u64));
                let hint = "Show what the status line said before, in the Messages pane";
                let link = egui::Button::new(RichText::new(label).weak()).frame(false);
                let link = ui.add(link);
                tail_now += link.rect.width() + gap;
                if link.on_hover_text(hint).clicked() {
                    self.state.request(Action::ShowMessages);
                }
            }
            // What is being done to files, and the way to the Tasks pane.
            let running = self.state.running();
            if running > 0 {
                // It moves on without anything else asking for a frame.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
                let part: f32 = (self.state.tasks.iter())
                    .filter(|t| t.outcome.is_none())
                    .map(|t| t.progress.part())
                    .sum::<f32>()
                    / running as f32;
                let label = match running {
                    1 => format!("⏳ 1 task, {:.0} %", part * 100.0),
                    n => format!("⏳ {n} tasks, {:.0} %", part * 100.0),
                };
                let link = ui.add(egui::Button::new(label).frame(false));
                tail_now += link.rect.width() + gap;
                if link
                    .on_hover_text("Show what is being copied, moved or deleted")
                    .clicked()
                {
                    self.state.request(Action::ShowTasks);
                }
            }
            let room = self.state.room();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The room left on the disk of the folder that shows.
                if let Some(room) = room {
                    let free = format!("{} free", ffss_core::size::human(room.free));
                    ui.weak(free).on_hover_text(format!(
                        "On the disk of the folder that shows: {}",
                        room.text()
                    ));
                    ui.weak("·");
                }
                let k = &self.state.keymap;
                let mut hints: Vec<String> = [(Cmd::OpenSearch, "search commands")]
                    .into_iter()
                    .filter(|(c, _)| !k.text(*c).is_empty())
                    .map(|(c, what)| format!("{}: {what}", k.text(c)))
                    .collect();
                hints.push("drag tabs to split panes".into());
                ui.weak(hints.join(" · "));
                tail_now += ui.min_rect().width();
            });
            ui.data_mut(|d| d.insert_temp(tail_id, tail_now));
        });
    }

    /// The status line in the strip under Android's own bar
    /// (`ffss_ui::bars`): text only, since nothing can be clicked there,
    /// clear of the system's clock and icons at each end, and one size on
    /// the screen whatever the zoom and the font are. What the status bar
    /// offers to click is in the menu and the search over commands.
    fn status_strip(&mut self, ui: &mut egui::Ui) {
        let text = ffss_ui::bars::text_size(ui.available_height());
        let side = ffss_ui::bars::side(ui.ctx());
        ui.horizontal_centered(|ui| {
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(text));
            ui.spacing_mut().interact_size.y = text;
            ui.add_space(side);
            let gap = ui.spacing().item_spacing.x;
            // What follows the message: the earlier ones, the tasks and
            // the room on the disk, all as plain text.
            let said = self.state.messages.len();
            let earlier = said - usize::from(self.state.status.is_some()).min(said);
            let mut after = Vec::new();
            if earlier > 0 {
                let n = ffss_core::size::thousands(earlier as u64);
                after.push(format!("{n} earlier"));
            }
            let running = self.state.running();
            if running > 0 {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
                let part: f32 = (self.state.tasks.iter())
                    .filter(|t| t.outcome.is_none())
                    .map(|t| t.progress.part())
                    .sum::<f32>()
                    / running as f32;
                after.push(match running {
                    1 => format!("⏳ 1 task, {:.0} %", part * 100.0),
                    n => format!("⏳ {n} tasks, {:.0} %", part * 100.0),
                });
            }
            if let Some(room) = self.state.room() {
                after.push(format!("{} free", ffss_core::size::human(room.free)));
            }
            let after = after.join(" · ");
            let weak = ui.visuals().weak_text_color();
            let font = egui::FontId::proportional(text);
            let after_width = match after.is_empty() {
                true => 0.0,
                false => {
                    let galley = (ui.painter()).layout_no_wrap(after.clone(), font, weak);
                    galley.size().x + gap
                }
            };
            let room = ui.available_width() - side - after_width - gap;
            match &self.state.status {
                Some((m, true)) => widgets::fading_label(ui, m, ui.visuals().error_fg_color, room),
                Some((m, false)) => widgets::fading_label(ui, m, ui.visuals().text_color(), room),
                None => widgets::fading_label(ui, "Ready", weak, room),
            };
            if !after.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(side);
                    ui.weak(after);
                });
            }
        });
    }

    /// Brings the main window to the front when a search or dialog opens
    /// in it, since the keys that opened it may have been pressed in
    /// another window.
    fn raise_for_dialog(&mut self, ctx: &egui::Context) {
        let dialog = self.palette.open
            || self.pane_search.open
            || self.new_pane.open
            || self.recent.open
            || self.jump.open
            || self.bookmark_list.open
            || self.link.open
            || self.shortcuts_window.open
            || self.themes_window.open
            || self.licences_window.open
            || self.kinds_window.open
            || self.user_commands_window.open
            || self.checksums_window.open
            || self.setup_window.open
            || self.report_window.open
            || self.state.dialog.is_some();
        if dialog && !self.raised_for_dialog && !self.desk.windows.is_empty() {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
        self.raised_for_dialog = dialog;
    }
}

/// Starts the app. With `folders`, its Files pane shows the first, and
/// each other one is shown in a new Files pane. With `listener`, later
/// starts of ffss hand their folders to this one (see [`instance`]).
pub fn run(
    options: eframe::NativeOptions,
    folders: Vec<PathBuf>,
    listener: Option<instance::Listener>,
) -> eframe::Result {
    // A panic leaves a note, and the next start says so: with no
    // terminal the window would only be gone.
    crash::install();
    // A file that its library cannot cope with is shown as bytes.
    crash::expect_panics_when(ffss_core::guard::expected);
    windows::keep_windows_apart();
    let mended = storage_file().and_then(|file| restore::mend(&file));
    let socket = listener.as_ref().map(|l| l.path().to_owned());
    let run = eframe::run_native(
        "ffss",
        options,
        Box::new(|cc| {
            let mut app = FfssApp::from_creation_context(cc);
            if let Some(said) = mended {
                app.state.error(said);
            }
            // The names under the user's own folder are read beside the
            // window, for the search, the sizes of folders and the other
            // names of files.
            if let Some(home) = places::home() {
                app.state.keep_names(&home);
            }
            for (n, folder) in folders.into_iter().enumerate() {
                app.show_folder(folder, n > 0);
            }
            if let Some(listener) = listener {
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = cc.egui_ctx.clone();
                listener.serve(move |folders| {
                    let _ = tx.send(folders);
                    ctx.request_repaint();
                });
                app.handed = Some(rx);
            }
            Ok(Box::new(app))
        }),
    );
    if let Some(socket) = socket {
        let _ = std::fs::remove_file(socket);
    }
    // What was unpacked out of archives to work with is not kept.
    ffss_core::archive::clean_up();
    match &run {
        Ok(()) => crash::closed(),
        Err(e) => crash::failed(&e.to_string()),
    }
    run
}

impl FfssApp {
    /// Shows `folder`, as a start of ffss was given it: in the Files pane
    /// last used, or with `new_pane` in a new one.
    fn show_folder(&mut self, folder: PathBuf, new_pane: bool) {
        // As the system writes it, so that going up works from a path
        // like `.`. A path into an archive is not one the system knows.
        // Nor is one on a server, which is taken as it is given.
        let inside = || {
            (ffss_core::remote::typed(&folder.to_string_lossy()))
                .or_else(|| {
                    (std::path::absolute(&folder).ok())
                        .filter(|path| ffss_core::archive::is_inside(path))
                })
                .ok_or(())
        };
        match std::fs::canonicalize(&folder).or_else(|e| inside().map_err(|()| e)) {
            Ok(to) if new_pane => self.run(Action::GoInNewPane(to)),
            Ok(to) => self.run(Action::Go { tile: None, to }),
            Err(e) => (self.state).error(format!("Could not open {}: {e}", folder.display())),
        }
    }

    /// Shows the folders that later starts of ffss handed over, each in a
    /// new Files pane, and brings the window forward for each start.
    fn take_handed(&mut self, ctx: &egui::Context) {
        let Some(handed) = &self.handed else { return };
        let starts: Vec<Vec<PathBuf>> = handed.try_iter().collect();
        for folders in starts {
            for folder in folders {
                self.show_folder(folder, true);
            }
            ctx.send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Minimized(false),
            );
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
    }

    /// Runs the commands whose mouse buttons were pressed, before egui
    /// sees them, or records one for the shortcuts window. A command run
    /// from the mouse acts on the Files pane under it, as if it had been
    /// clicked first.
    fn mouse_shortcuts(&mut self, raw_input: &mut egui::RawInput) {
        let FfssApp {
            mouse_buttons,
            shortcuts_window,
            state,
            ..
        } = self;
        mouse_buttons.filter(raw_input, |button| {
            if shortcuts_window.capture_chord(button, &mut state.keymap) {
                return true;
            }
            let Some(cmd) = state.keymap.mouse_owner::<Cmd>(&button) else {
                return false;
            };
            // A hidden module's shortcut does nothing, and leaves the button.
            if matches!(cmd, Cmd::AddPane(k) if !state.shell.modules.shows(k)) {
                return false;
            }
            if let Some(tile) = state.pointer_files {
                state.shell.focused_pane = Some(tile);
                state.active_files = Some(tile);
            }
            state.pending.push(cmd.action());
            true
        });
    }

    /// Tells egui what the compositor said about files in the air over
    /// the main window, as if the mouse had done it.
    fn wayland_input(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        use ffss_ui::wl_dnd::Event;
        if self.gone {
            self.gone = false;
            raw_input.events.push(egui::Event::PointerGone);
        }
        if self.let_go {
            self.let_go = false;
            let pos = ctx.input(|i| i.pointer.latest_pos()).unwrap_or_default();
            raw_input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            raw_input.events.push(egui::Event::PointerGone);
        }
        if self.state.outside.as_ref().is_some_and(|o| o.dropped) {
            // The frame that took the drop is drawn.
            self.state.outside = None;
        }
        let Some(wayland) = &self.wayland else { return };
        for event in wayland.events() {
            match event {
                Event::Enter { paths, own } => {
                    self.gone = false;
                    self.state.outside = Some(state::Outside {
                        paths,
                        own,
                        moving: own,
                        dropped: false,
                    });
                }
                Event::Motion(x, y) => {
                    // The compositor counts in points before zoom.
                    let pos = egui::pos2(x, y) / ctx.zoom_factor();
                    raw_input.events.push(egui::Event::PointerMoved(pos));
                }
                Event::Leave => {
                    self.state.outside = None;
                    raw_input.events.push(egui::Event::PointerGone);
                }
                Event::Drop { moving } => {
                    if let Some(outside) = &mut self.state.outside {
                        outside.moving = moving;
                        outside.dropped = true;
                        // Once more after this frame, to clear up.
                        self.gone = true;
                        ctx.request_repaint();
                    }
                }
                Event::Done => {}
            }
        }
    }

    /// Hands files dragged in the main window over to the compositor
    /// as soon as the drag starts, which carries them to other programs,
    /// and back to this window as files from outside marked as its own.
    /// Not only once they leave the window: a window that fills the
    /// screen, or one another program lies over, is never left.
    fn hand_over(&mut self, ctx: &egui::Context) {
        let Some(wayland) = &self.wayland else { return };
        let Some(dragged) = egui::DragAndDrop::payload::<state::Dragged>(ctx) else {
            return;
        };
        let held = ctx.input(|i| i.pointer.primary_down());
        // What is in an archive is not a file another program can take:
        // it stays a drag inside the window.
        let on_disk = || {
            let dragged = dragged.clone();
            let ask = move || dragged.paths.iter().all(|p| p.symlink_metadata().is_ok());
            state::soon(ask).unwrap_or(false)
        };
        if held && on_disk() && wayland.start_drag(dragged.paths.clone()) {
            egui::DragAndDrop::clear_payload(ctx);
            self.let_go = true;
            ctx.request_repaint();
        }
    }
}

impl FfssApp {
    /// Closes the window when that was asked for and nothing is lost by
    /// it, or asks the user first.
    fn close(&mut self, ctx: &egui::Context) {
        // Nothing can be asked in a window that cannot be drawn.
        if crash::graphics_lost() {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.state.close_asked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.request_repaint();
            }
        } else if self.state.leaves_now() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for FfssApp {
    fn on_exit(&mut self) {
        self.state.save_history_now();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        crash::limit_textures(raw_input);
        // What a pen or a mouse did on Android comes in beside what the
        // window passes on, before the mouse's shortcuts look at it.
        #[cfg(target_os = "android")]
        {
            // A finger first, while the window's events are all fingers.
            ffss_ui::touch::take_into(ctx, raw_input);
            ffss_ui::pen::take_into(ctx, raw_input);
            ffss_ui::bars::keep_out(ctx, raw_input);
        }
        self.mouse_shortcuts(raw_input);
        if raw_input.viewport_id == egui::ViewportId::ROOT {
            self.wayland_input(ctx, raw_input);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.state.diagnostics.begin_frame();
        let polled = self.state.diagnostics.start();
        self.state.poll();
        self.close(&ctx);
        self.take_handed(&ctx);
        self.state.end_other_names(ctx.cumulative_frame_nr());
        self.state.end_offers(ctx.cumulative_frame_nr());
        (self.state.diagnostics).stop(polled, || "what arrived from the background".into());
        for said in crash::frame(&ctx) {
            self.state.error(said);
        }
        // A search has the keys while it is open, and a pane leaves them.
        self.state.modal = self.palette.open
            || self.pane_search.open
            || self.new_pane.open
            || self.recent.open
            || self.jump.open
            || self.bookmark_list.open
            || self.link.open
            || self.shortcuts_window.open
            || self.themes_window.open
            || self.licences_window.open
            || self.kinds_window.open
            || self.user_commands_window.open
            || self.checksums_window.open
            || self.setup_window.open
            || self.report_window.open
            || self.state.dialog.is_some();
        // A shortcut being recorded takes the key press first.
        self.shortcuts_window.capture(&ctx, &mut self.state.keymap);
        // Esc leaves focus mode where nothing else has a use for it: not
        // a search or a dialog, a text box, an open menu or a shell.
        let focus = self.state.shell.only_panes;
        let esc_leaves = focus
            && !self.state.modal
            && !ctx.egui_wants_keyboard_input()
            && !egui::Popup::is_any_open(&ctx)
            && !(ctx.memory(|m| m.focused())).is_some_and(|id| self.state.terminals.has(id));
        shortcuts(&mut self.state, &ctx);
        // The pen's third side button: the search over every command.
        if ffss_ui::pen::take_top_press() {
            self.state.request(Action::OpenSearch);
        }
        ui_zoom::frame(&ctx);

        // Under Android's own bar the status line takes the strip that
        // nothing can be clicked in, and the menu comes below it. The
        // strip stays in focus mode too, empty, so that the panes do not
        // go under the system's bar.
        let strip = ffss_ui::bars::top_strip(&ctx);
        if let Some(height) = strip {
            // No margin of the app's own: it grows with the zoom, and
            // the strip does not.
            let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(0);
            let status = !focus && self.state.shell.shows(Bar::Status);
            egui::Panel::top("android-strip")
                .exact_size(height)
                .frame(frame)
                .show_separator_line(false)
                .show(ui, |ui| {
                    if status {
                        self.status_strip(ui);
                    }
                });
        }
        // Focus mode leaves the bars out: only the panes are drawn.
        if !focus {
            let bars = self.state.diagnostics.start();
            egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
            // Below the status bar, along the very bottom of the window.
            if self.state.shell.shows(Bar::Keys) {
                egui::Panel::bottom("keys").show(ui, |ui| {
                    if let Some(cmd) = keybar::show::<Cmd>(ui, &self.state.keymap) {
                        self.state.request(cmd.action());
                    }
                });
            }
            if self.state.shell.shows(Bar::Status) && strip.is_none() {
                egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
            }
            (self.state.diagnostics).stop(bars, || "menu and status bar".into());
        }

        self.state.lift(&ctx);
        self.desk.ui(ui, &mut self.state);
        self.state.note_recent();
        drops(&mut self.state, &ctx);
        self.hand_over(&ctx);
        if let Some(step) = ui_zoom::wheel(&ctx) {
            self.state.request(Action::Zoom(step));
        }
        self.desk.show_windows(&ctx, &mut self.state, |ctx, state| {
            shortcuts(state, ctx);
            state.lift(ctx);
            drops(state, ctx);
            if let Some(step) = ui_zoom::wheel(ctx) {
                state.request(Action::Zoom(step));
            }
        });

        // The panes are timed one by one; this is all that follows them.
        let after = self.state.diagnostics.start();
        // A pane that used Esc, as to select nothing, took it already.
        let esc =
            |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
        if esc_leaves && ctx.input_mut(esc) {
            self.state.request(Action::ToggleFocus);
        }
        if self.palette.open {
            let entries = self.search_entries();
            let words = Words {
                name: "Search commands",
                hint: "Search commands…",
                none: "No matching command",
            };
            if let Some(a) = self.palette.show_entries(&ctx, &words, entries) {
                self.state.request(a);
            }
        }
        if self.pane_search.open {
            let entries = self.desk.search_entries();
            let picked = (self.pane_search).show_entries(&ctx, &desk::SEARCH_WORDS, entries);
            if let Some(ask) = picked {
                self.state.shell.ask(ask);
            }
        }
        if self.new_pane.open {
            let keys = &self.state.keymap;
            let entries = desk::new_pane_entries(&self.state.shell.modules, |kind| {
                keys.text(Cmd::AddPane(kind))
            });
            let picked = (self.new_pane).show_entries(&ctx, &desk::NEW_PANE_WORDS, entries);
            if let Some(ask) = picked {
                self.state.shell.ask(ask);
            }
        }
        if self.recent.open {
            // The folder that shows is where the user is, not where to go.
            let entries: Vec<Entry<Action>> = (self.state.recent.iter().skip(1))
                .map(|dir| {
                    let to = dir.clone();
                    let name = panes::folder_name(dir);
                    Entry::new(
                        name,
                        dir.display().to_string(),
                        Action::Go { tile: None, to },
                    )
                })
                .collect();
            let words = Words {
                name: "Recent folders",
                hint: "Go to a recent folder…",
                none: "No recent folder matches",
            };
            if let Some(a) = self.recent.show_entries(&ctx, &words, entries) {
                self.state.request(a);
            }
        }
        if self.jump.open {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let here = self.state.active_dir.clone();
            // The best first: typing keeps that order among as good matches.
            let entries: Vec<Entry<Action>> = (self.state.visits.ranked(now).into_iter())
                .filter(|(dir, _)| Some(dir) != here.as_ref())
                .map(|(dir, _)| {
                    let name = panes::folder_name(&dir);
                    Entry::new(
                        dir.display().to_string(),
                        name,
                        Action::Go {
                            tile: None,
                            to: dir,
                        },
                    )
                })
                .collect();
            let words = Words {
                name: "Jump to a folder",
                hint: "A few letters of its path…",
                none: "No folder you went to matches",
            };
            if let Some(a) = self.jump.show_entries(&ctx, &words, entries) {
                self.state.request(a);
            }
        }
        if self.bookmark_list.open {
            let (fold, lines) = self.bookmark_lines();
            let words = numbered::Words {
                name: "Bookmarks to go to",
                hint: "Number or name of a bookmark…",
                none: "No bookmark matches",
                empty: "No folder is a bookmark yet: the star of a Files pane makes one",
                alone: "Go at once when typing leaves one",
                back: "Backspace: the bookmarks",
            };
            let mut alone = self.state.go_when_alone;
            let picked = (self.bookmark_list).show(&ctx, &words, fold, lines, &mut alone);
            self.state.go_when_alone = alone;
            if let Some(a) = picked {
                self.state.request(a);
            }
        }
        dialogs::show(&ctx, &mut self.state);
        let keys = (&mut self.state.keymap, &mut self.state.presets);
        self.shortcuts_window.show(&ctx, keys.0, keys.1);
        if self.themes_window.show(&ctx, &mut self.themes) {
            theme::apply(&ctx, self.themes.current());
        }
        self.licences_window.show(&ctx);
        self.kinds_window.show(&ctx, &mut self.state);
        self.user_commands_window.show(&ctx, &mut self.state);
        self.checksums_window.show(&ctx, &mut self.state);
        copyto::show_reports(&ctx, &mut self.state);
        if let Some(asked) = self.setup_window.show(&ctx, &self.state.wake) {
            self.setup_asked(&ctx, asked);
        }
        match self.report_window.show(&ctx, ISSUES) {
            Some(report::Said::Info(said)) => self.state.info(said),
            Some(report::Said::Error(said)) => self.state.error(said),
            None => {}
        }
        if self.link.open {
            let entries = self.link_entries();
            let words = Words {
                name: "Files pane to go by",
                hint: "Follow the Files pane last used, or lock to one…",
                none: "No matching Files pane",
            };
            if let Some(a) = self.link.show_entries(&ctx, &words, entries) {
                self.state.request(a);
            }
        }
        self.run_pending();
        self.state.terminals.let_go(&ctx);
        self.follow_focus_mode(&ctx);
        self.focus_note(&ctx);
        self.follow_panes();
        self.follow_files_used();
        self.end_closed_terminals();
        self.state.terminals.ask();
        if let Some(text) = self.state.to_clipboard.take() {
            ctx.copy_text(text);
        }
        match ui_zoom::apply(&ctx, std::mem::take(&mut self.zoom_steps)) {
            Some(Ok(info)) => self.state.info(info),
            Some(Err(error)) => self.state.error(error),
            None => {}
        }
        self.raise_for_dialog(&ctx);
        // egui asks for the keyboard on the screen whenever a text box
        // has the keys, and takes it away when none has, which on a
        // tablet with a keyboard of its own is in the way, and comes and
        // goes several times a second. So it is never asked for on
        // Android: a tap with three fingers shows and hides it (the Java
        // activity in android/).
        #[cfg(target_os = "android")]
        ctx.output_mut(|o| o.ime = None);
        (self.state.diagnostics).stop(after, || "searches, windows and what was asked for".into());
        if self.state.diagnostics.is_on() {
            let held = self.state.held();
            let painted = frame.info().cpu_usage;
            (self.state.diagnostics).end_frame(&ctx, painted, || held);
            // After the count, so that a second that just ended shows.
            self.state.diagnostics.show(&ctx);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.keep_terminals();
        // The desk is lent to what is saved and taken back: its trees
        // are not copied for it.
        let desk = std::mem::replace(&mut self.desk, Desk::new(vec![empty_workspace()]));
        let saved = Saved {
            desk,
            keymap: self.state.keymap.clone(),
            presets: self.state.presets.clone(),
            modules: self.state.shell.modules.clone(),
            theme: self.themes.kind(),
            themes: self.themes.clone(),
            font: self.font,
            bookmarks: self.state.bookmarks.clone(),
            recent: self.state.recent.clone(),
            vim: self.state.vim,
            go_when_alone: self.state.go_when_alone,
            folders_first: self.state.folders_first,
            fold_lead: self.state.fold_lead.clone(),
            rate_advance: self.state.rate_advance,
            notes_way: self.state.notes_way,
            parent_row: self.state.parent_row,
            filter_exact: self.state.filter_exact,
            search_all: self.state.names.all,
            searches: self.state.searches.clone(),
            relations_matching: self.state.relations.matching(),
            swipe_history: self.state.swipe_history,
            search_reach: self.state.search_reach,
            queue: self.state.queue,
            verify: self.state.verify,
            copy_choices: self.state.copy_choices.clone(),
            keep_terminal_text: self.state.keep_terminal_text,
            close_done_terminals: self.state.close_done_terminals,
            kept_limits: self.state.kept_limits,
            keep_history: self.state.keep_history,
            history_days: self.state.history_days,
            programs: self.state.programs.clone(),
            openers: self.state.kinds.openers().to_vec(),
            name_colors: self.state.kinds.colors().to_vec(),
            focus: self.state.shell.only_panes,
            hidden: self.state.shell.hidden,
            new_columns: self.state.new_columns,
            user_commands: self.state.user_commands.clone(),
            kept_selection: self.state.kept_selection.clone(),
            visits: self.state.visits.clone(),
        };
        eframe::set_value(storage, STORAGE_KEY, &saved);
        self.desk = saved.desk;
    }
}

/// A workspace without panes, to stand in for a moment.
fn empty_workspace() -> Workspace<Pane> {
    Workspace {
        name: String::new(),
        tree: Tree::empty(egui::Id::unique("stand-in")),
        names: Default::default(),
    }
}

/// What a window does about files in the air: the label that follows
/// files dragged inside ffss, and files another program drops on it.
fn drops(state: &mut AppState, ctx: &egui::Context) {
    // What comes from outside may bring a picture of its own along:
    // the label stands to the right of it.
    let right = if state.outside.is_some() { 44.0 } else { 14.0 };
    let label = move |ctx: &egui::Context, at: egui::Pos2, text: String| {
        egui::Area::new(egui::Id::unique("ffss::drag label"))
            .order(egui::Order::Tooltip)
            .fixed_pos(at + egui::vec2(right, 14.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                });
            });
    };
    let items = |n: usize| match n {
        1 => "1 item".to_owned(),
        n => format!("{n} items"),
    };
    let pointer = ctx.input(|i| i.pointer.latest_pos());
    if let Some(air) = (state.air.as_ref()).filter(|air| !air.released)
        && let Some(at) = pointer
    {
        let copy = !air.moving;
        let verb = if copy { "Copy" } else { "Move" };
        let what = items(air.dragged.paths.len());
        let text = match (&state.drop_hint, &state.outside) {
            (Some(to), _) => format!("{verb} {what} to {}", panes::folder_name(to)),
            (None, Some(o)) if o.own => {
                format!("{what}: drop on a folder or another program, with Ctrl to copy")
            }
            (None, Some(_)) => format!("{what}: drop on a folder"),
            (None, None) => format!("{what}: drop on a folder to move, with Ctrl to copy"),
        };
        ctx.set_cursor_icon(match (&state.drop_hint, copy) {
            (None, _) => egui::CursorIcon::Grabbing,
            (Some(_), true) => egui::CursorIcon::Copy,
            (Some(_), false) => egui::CursorIcon::Move,
        });
        label(ctx, at, text);
    }

    // From another program: into the pane under the pointer, or the one
    // last used where the system does not say where the pointer is.
    let (hovering, dropped) = ctx.input(|i| {
        let dropped: Vec<PathBuf> = (i.raw.dropped_files.iter())
            .map(|f| f.path().to_owned())
            .collect();
        (i.raw.hovered_files.len(), dropped)
    });
    let to = state.drop_dir.clone().or_else(|| state.active_dir.clone());
    if hovering > 0
        && let Some(to) = &to
    {
        let at = pointer.unwrap_or_else(|| ctx.content_rect().center());
        let what = items(hovering);
        label(
            ctx,
            at,
            format!("Copy {what} to {}", panes::folder_name(to)),
        );
    }
    if !dropped.is_empty() {
        match to {
            Some(to) => state.request(Action::Transfer {
                from: dropped,
                to,
                moving: false,
            }),
            None => state.error("No folder is shown to drop files into"),
        }
    }
}

/// Runs the commands whose keys were pressed in this window.
fn shortcuts(state: &mut AppState, ctx: &egui::Context) {
    let typing = ctx.egui_wants_keyboard_input();
    // While a Terminal pane has the keys, they are the shell's, but for
    // Ctrl and Shift with another key (see `terminal.rs`) and the keys of
    // the commands the user said work in a terminal.
    let focused = ctx.memory(|m| m.focused());
    let shell = !state.modal && focused.is_some_and(|id| state.terminals.has(id));
    let vim = state.vim && !typing && !state.modal && state.active_files.is_some();
    let keys = state.keymap.global::<Cmd>();
    let menu = egui::Popup::is_any_open(ctx);
    let mut actions = Vec::new();
    // A key egui moves its focus with ran a command instead.
    let mut stay = false;
    ctx.input_mut(|i| {
        for (cmd, key) in keys {
            // Plain keys are typing, and the keys that move a text box's
            // cursor or change its text are its own. A shell is no text
            // box: which keys it leaves is said below.
            let own = keymap::text_box_uses(&key) && !shell;
            let skip = !shell && typing && (!keymap::works_while_typing(&key) || own);
            // With the vim keys on, Ctrl with D, U, F or B moves the
            // cursor of the Files pane.
            let skip = skip || (vim && vim::claims(&key));
            let skip = skip || (shell && !state.keymap.passes(cmd, &key));
            // In a search, a dialog or a menu, Tab and the arrows go from
            // one of its widgets to the next, as egui has them.
            let skip = skip || (keymap::moves_focus(&key) && (state.modal || menu));
            // A hidden module's shortcut does nothing, and leaves the key.
            let hidden = matches!(cmd, Cmd::AddPane(k) if !state.shell.modules.shows(k));
            if !skip && !hidden && i.consume_shortcut(&key) {
                actions.push(cmd.action());
                stay |= keymap::moves_focus(&key);
                // A plain key that is a command is not typed as well: a
                // + would be the start of a name to jump to.
                if !keymap::works_while_typing(&key) {
                    i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
                }
            }
        }
        // The paste the key gave is not given again when it is let go.
        if actions.contains(&Action::Paste) {
            state.pasted = true;
        }
        // A desktop window turns the keys for cut, copy and paste into
        // these events before they are keys. In a text box they are for
        // its text.
        if !typing {
            let ks = |key| egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key);
            for event in &i.events {
                let key = match event {
                    egui::Event::Copy => egui::Key::C,
                    egui::Event::Cut => egui::Key::X,
                    egui::Event::Paste(_) => {
                        state.pasted = true;
                        egui::Key::V
                    }
                    // While the clipboard holds files and no text, the
                    // window hands over neither the paste nor the key
                    // when Ctrl+V is pressed, only the key let go of.
                    egui::Event::Key {
                        key: egui::Key::V,
                        pressed: false,
                        modifiers,
                        ..
                    } if modifiers.command_only() => match std::mem::take(&mut state.pasted) {
                        true => continue,
                        false => egui::Key::V,
                    },
                    _ => continue,
                };
                let action = state.keymap.owner::<Cmd>(&ks(key)).map(Cmd::action);
                // Not a second time where the key arrived as well.
                if let Some(action) = action.filter(|a| !actions.contains(a)) {
                    actions.push(action);
                }
            }
        }
    });
    // egui took the key as a move of its focus before the shortcuts saw
    // it: the move is taken back, or Tab would go to the next button too.
    if stay {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    state.pending.extend(actions);
}

/// View > Files panes > Columns of new Files panes: which columns a Files pane starts
/// with, and how wide. The panes there now keep theirs.
fn new_columns_menu(ui: &mut egui::Ui, s: &mut AppState) {
    let new = &mut s.new_columns;
    ui.label(egui::RichText::new("Files panes opened from now on show:").weak());
    ui.add_enabled(false, egui::Checkbox::new(&mut true, "Name"));
    let mut size = !new.columns.no_size;
    if ui.checkbox(&mut size, "Size").changed() {
        new.columns.no_size = !size;
    }
    let mut changed = !new.columns.no_changed;
    if ui.checkbox(&mut changed, "Changed").changed() {
        new.columns.no_changed = !changed;
    }
    ui.checkbox(&mut new.tags, "Tags and stars");
    ui.separator();
    let columns = &mut new.columns;
    let widths_set = columns.size_width.is_some()
        || columns.changed_width.is_some()
        || columns.tags_width.is_some();
    if ui
        .add_enabled(widths_set, egui::Button::new("Usual widths"))
        .on_hover_text("The widths were taken from a pane; new panes make each column as wide as its longest text")
        .clicked()
    {
        columns.size_width = None;
        columns.changed_width = None;
        columns.tags_width = None;
        ui.close();
    }
    let usual = *new == panes::NewColumns::default();
    if ui
        .add_enabled(!usual, egui::Button::new("All columns as at first"))
        .clicked()
    {
        *new = panes::NewColumns::default();
        ui.close();
    }
    menu_item(
        ui,
        s,
        Cmd::ColumnsForNewPanes,
        "Take the columns of this pane",
    );
}

/// A menu entry that runs `cmd` and shows its shortcut.
fn menu_item<'a>(ui: &mut egui::Ui, s: &mut AppState, cmd: Cmd, label: impl egui::IntoAtoms<'a>) {
    if widgets::menu_item(ui, label, s.keymap.text(cmd)) {
        s.request(cmd.action());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Cmd;
    use crate::panes::Link;
    use egui::{Key, KeyboardShortcut, Modifiers};

    /// eframe's storage, in memory.
    #[derive(Default)]
    struct Memory(std::collections::HashMap<String, String>);

    impl eframe::Storage for Memory {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    /// The state of an app whose user changed a shortcut and locked a
    /// Parent pane to a Files pane, as eframe keeps it.
    fn saved_text() -> String {
        let mut app = FfssApp::new(std::path::Path::new("/tmp/restore-test"));
        let keys = vec![KeyboardShortcut::new(Modifiers::ALT, Key::F9)];
        app.state.keymap.set(Cmd::Themes, keys);
        let lock = Some(app.desk.insert_pane(Pane::files("/tmp".into()), None));
        app.desk.insert_pane(Pane::Parent(Link { lock }), None);
        let mut storage = Memory::default();
        eframe::App::save(&mut app, &mut storage);
        storage.0.remove(STORAGE_KEY).unwrap()
    }

    #[test]
    fn the_state_with_a_locked_pane_is_read_whole_at_the_next_start() {
        let read = restore::read::<Saved>(&saved_text());
        assert!(read.left_out.is_empty(), "{:?}", read.left_out);
        assert_eq!(read.value.unwrap().keymap.changed(), 1);
    }

    #[test]
    fn the_shortcuts_stay_when_the_panes_cannot_be_read() {
        // A kind of pane that this version does not know, as a later
        // version may write.
        let text = saved_text().replacen(r#"kind:"Parent""#, r#"kind:"Later""#, 1);
        assert!(ron::from_str::<Saved>(&text).is_err());
        let read = restore::read::<Saved>(&text);
        assert_eq!(read.left_out, ["desk"]);
        let saved = read.value.unwrap();
        assert_eq!(saved.keymap.changed(), 1);
        assert!(saved.desk.restored().is_none());
        let said = unread_text(Some(&restore::read::<Saved>(&text)), None);
        assert_eq!(
            said,
            "Could not read the workspaces and panes from the last run."
        );
    }
}
