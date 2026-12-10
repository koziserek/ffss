//! The setup in a file: everything the user arranged and chose, written
//! to one file to keep or to take to another machine, and taken from
//! such a file again.
//!
//! The file is JSON. `ffss_setup` holds the number of the format
//! ([`VERSION`]) and `made_by` the ffss that wrote it. Each [`Part`] of
//! the setup is a section of its own beside them:
//!
//! - `layout`: the workspaces, the windows beside the main one and the
//!   drawers, each with its panes and what they show;
//! - `view`: the bars that are left out, the kinds of pane that are
//!   offered and their order, and the columns new Files panes start with;
//! - `bookmarks`: the folders that are bookmarks;
//! - `shortcuts`: the keys of the commands that do not have their usual
//!   ones, and the presets of keys the user kept (`presets`);
//! - `look`: the theme in use, the user's own themes, the font and the
//!   zoom;
//! - `settings`: the switches under Edit and of the copies, and how much
//!   room the kept files may take;
//! - `file_types`: the rows of Edit > File types, which say the program
//!   that opens a kind of file and the colour of its name.
//!
//! What belongs to one machine or one run is not in it: the folders
//! shown lately, the programs files were opened with, the history of
//! changes and the files kept for Undo. Passwords are never written
//! anywhere.
//!
//! A file is read section by section ([`read`]), so that one section
//! this version cannot read does not take the others with it: a file
//! from an older ffss lacks sections and settings, which then stay as
//! they are, and one from a newer ffss has sections this version does
//! not know, which are named and left out. The user sees what each
//! section holds and ticks the ones to take ([`SetupWindow`]). What was
//! there before is kept until the window is closed, to put it back.
//!
//! A new thing that is kept between runs and is the user's choice goes
//! into the section it fits, as a field that may be missing, or into a
//! new [`Part`]. The number of the format changes only when a file can
//! no longer be read the old way.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use ffss_core::by_kind::Rule;
use ffss_core::kept::Limits;
use ffss_ui::desk::{Desk, Reach};
use ffss_ui::fonts::FontChoice;
use ffss_ui::keymap::{Keymap, Preset};
use ffss_ui::pane::Modules;
use ffss_ui::shell::Hidden;
use ffss_ui::theme::Themes;
use ffss_ui::{ui_zoom, widgets};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::FfssApp;
use crate::panes::{NewColumns, Pane, PaneKind};
use crate::state::Wake;

/// The number of the format that this version writes.
pub const VERSION: u64 = 1;

/// The name a setup is written under until the user types another.
pub const FILE_NAME: &str = "ffss-setup.json";

/// The key that holds the number of the format, and by which a file is
/// known as a setup.
const MARK: &str = "ffss_setup";
const MADE_BY: &str = "made_by";

/// A file larger than this is not a setup, and is not read into memory.
const LARGEST: u64 = 64 << 20;

/// What is left out of the file, as the window says it.
const LEFT_OUT: &str = "Left out: the folders shown lately, the programs files were opened \
                        with, the history of changes, the files kept for Undo and passwords.";

/// A part of the setup, which is taken from a file or left there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Layout,
    View,
    Bookmarks,
    Shortcuts,
    Look,
    Settings,
    FileTypes,
}

impl Part {
    pub const ALL: [Part; 7] = [
        Part::Layout,
        Part::View,
        Part::Bookmarks,
        Part::Shortcuts,
        Part::Look,
        Part::Settings,
        Part::FileTypes,
    ];

    /// The name of the part's section in the file.
    fn key(self) -> &'static str {
        match self {
            Part::Layout => "layout",
            Part::View => "view",
            Part::Bookmarks => "bookmarks",
            Part::Shortcuts => "shortcuts",
            Part::Look => "look",
            Part::Settings => "settings",
            Part::FileTypes => "file_types",
        }
    }

    /// What the window calls the part.
    pub fn name(self) -> &'static str {
        match self {
            Part::Layout => "Workspaces, windows and drawers",
            Part::View => "Bars and kinds of pane",
            Part::Bookmarks => "Bookmarks",
            Part::Shortcuts => "Keyboard shortcuts",
            Part::Look => "Themes, font and zoom",
            Part::Settings => "Settings",
            Part::FileTypes => "File types",
        }
    }

    /// What is in the part, for the list of what a file gets.
    fn holds(self) -> &'static str {
        match self {
            Part::Layout => "every pane, where it lies and what it shows",
            Part::View => {
                "the bars that show, the kinds of pane that are offered, the columns of new \
                 Files panes"
            }
            Part::Bookmarks => "the folders that are bookmarks",
            Part::Shortcuts => "the keys you gave to commands",
            Part::Look => "the theme in use and your own themes",
            Part::Settings => {
                "vim keys, the search, swipes, copies, the room of kept files, your commands"
            }
            Part::FileTypes => "the program that opens a kind of file, the colour of its name",
        }
    }
}

/// The `view` section.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct View {
    bars: Option<Hidden>,
    modules: Option<Modules<PaneKind>>,
    new_columns: Option<NewColumns>,
}

/// The `look` section.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Look {
    themes: Option<Themes>,
    font: Option<FontChoice>,
    zoom: Option<f32>,
}

/// The `settings` section. A setting the file does not have stays as it
/// is in the app.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    vim_keys: Option<bool>,
    go_when_alone: Option<bool>,
    folders_first: Option<bool>,
    /// The endings that lead a folded row, the first one first.
    fold_lead: Option<Vec<String>>,
    /// Whether the cursor goes on after stars were given with a key.
    advance_after_stars: Option<bool>,
    /// How new notes files beside photos are named, and whether under
    /// both names.
    notes_files: Option<ffss_core::sidecar::Way>,
    parent_row: Option<bool>,
    /// Whether the filter of a Files pane matches exactly where the
    /// pane does not say, or loosely.
    filter_exact: Option<bool>,
    search_all_disks: Option<bool>,
    /// How far the Search names shortcut looks for a Search pane.
    search_shortcut: Option<Reach>,
    /// The names of the folders a search passes over, with commas
    /// between.
    search_passes_over: Option<String>,
    /// The searches the user saved. Those used lately belong to one
    /// machine and are not here.
    saved_searches: Option<Vec<crate::search::Kept>>,
    swipe_history: Option<bool>,
    queue_copies: Option<bool>,
    verify_copies: Option<bool>,
    /// What the Copy to dialogue was set to.
    copy_to: Option<crate::copyto::Choices>,
    kept_files: Option<Limits>,
    keep_terminal_text: Option<bool>,
    close_done_terminals: Option<bool>,
    user_commands: Option<Vec<ffss_core::usercmd::UserCommand>>,
}

impl Settings {
    fn count(&self) -> usize {
        let switches = [
            self.vim_keys,
            self.go_when_alone,
            self.folders_first,
            self.advance_after_stars,
            self.parent_row,
            self.filter_exact,
            self.search_all_disks,
            self.swipe_history,
            self.queue_copies,
            self.verify_copies,
            self.keep_terminal_text,
            self.close_done_terminals,
        ];
        switches.iter().flatten().count()
            + usize::from(self.kept_files.is_some())
            + usize::from(self.user_commands.is_some())
            + usize::from(self.search_passes_over.is_some())
            + usize::from(self.search_shortcut.is_some())
            + usize::from(self.saved_searches.is_some())
    }
}

/// The `file_types` section: the rows of the two tables of Edit > File
/// types, as the user wrote them. A table the file does not have stays
/// as it is in the app.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FileTypes {
    programs: Option<Vec<Rule>>,
    colours: Option<Vec<Rule>>,
}

/// The section of the shortcuts: the keys in use, as the app keeps them,
/// and beside them the presets the user kept. A file from before there
/// were presets has none, and the user's stay as they are.
#[derive(Serialize, Deserialize)]
struct Shortcuts {
    #[serde(flatten)]
    keymap: Keymap,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    presets: Option<Vec<Preset>>,
}

/// A setup as text for a file, and the parts that could not be written
/// into it, each with the reason.
pub struct Written {
    pub text: String,
    pub left_out: Vec<String>,
}

/// A setup file that was read.
#[derive(Debug, Clone)]
pub struct Read {
    /// The ffss that wrote it, such as "ffss 0.11.0"; empty when the
    /// file does not say.
    pub made_by: String,
    /// The number of the file's format.
    pub version: u64,
    /// Each part the file has, in the order of [`Part::ALL`]: what it
    /// holds, in a few words, or why this version cannot read it.
    pub parts: Vec<(Part, Result<String, String>)>,
    /// The sections of the file that this version does not know.
    pub unknown: Vec<String>,
    sections: Map<String, Value>,
}

impl Read {
    /// Whether a later ffss than this one wrote the file.
    pub fn newer(&self) -> bool {
        self.version > VERSION
    }

    /// The parts that can be taken from the file.
    pub fn usable(&self) -> Vec<Part> {
        let ok = |(part, held): &(Part, Result<String, String>)| held.is_ok().then_some(*part);
        self.parts.iter().filter_map(ok).collect()
    }

    fn section<T: serde::de::DeserializeOwned>(&self, part: Part) -> Result<T, String> {
        let value = (self.sections.get(part.key())).ok_or("The file does not have it")?;
        T::deserialize(value).map_err(|e| e.to_string())
    }

    fn layout(&self) -> Result<Desk<Pane>, String> {
        let desk: Desk<Pane> = self.section(Part::Layout)?;
        desk.restored().ok_or_else(|| "It has no workspace".into())
    }

    /// What `part` holds, in a few words.
    fn describe(&self, part: Part) -> Result<String, String> {
        let many = |n: usize, one: &str, more: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {more}"),
        };
        Ok(match part {
            Part::Layout => {
                let desk = self.layout()?;
                let names: Vec<&str> = desk.workspaces.iter().map(|w| w.name.as_str()).collect();
                let mut said = format!(
                    "{} ({})",
                    many(names.len(), "workspace", "workspaces"),
                    names.join(", ")
                );
                if !desk.windows.is_empty() {
                    said += &format!(", {}", many(desk.windows.len(), "window", "windows"));
                }
                let drawers = desk.drawers.iter().filter(|(_, d)| d.has_panes()).count();
                if drawers > 0 {
                    said += &format!(", {}", many(drawers, "drawer", "drawers"));
                }
                said
            }
            Part::View => {
                let view: View = self.section(part)?;
                let mut said = Vec::new();
                if view.bars.is_some() {
                    said.push("which bars show");
                }
                if view.modules.is_some() {
                    said.push("which kinds of pane are offered");
                }
                if view.new_columns.is_some() {
                    said.push("the columns of new Files panes");
                }
                match said.is_empty() {
                    true => return Err("It is empty".into()),
                    false => said.join(", "),
                }
            }
            Part::Bookmarks => {
                let folders: Vec<PathBuf> = self.section(part)?;
                many(folders.len(), "folder", "folders")
            }
            Part::Shortcuts => {
                let shortcuts: Shortcuts = self.section(part)?;
                let mut said = match shortcuts.keymap.changed() {
                    0 => "the usual keys for every command".to_string(),
                    n => many(n, "command with other keys", "commands with other keys"),
                };
                if let Some(presets) = shortcuts.presets.filter(|p| !p.is_empty()) {
                    said += &format!(", {}", many(presets.len(), "preset", "presets"));
                }
                said
            }
            Part::Look => {
                let look: Look = self.section(part)?;
                let mut said = Vec::new();
                if let Some(themes) = &look.themes {
                    // The name as the file has it: the theme may be one
                    // this version does not come with.
                    let themes = themes.clone().restored(Default::default());
                    said.push(format!("theme {}", themes.chosen()));
                    if !themes.custom().is_empty() {
                        let n = themes.custom().len();
                        said.push(many(n, "theme of your own", "themes of your own"));
                    }
                }
                if let Some(font) = look.font {
                    said.push(format!("font {}", font.sanitized().label()));
                }
                if let Some(zoom) = look.zoom.and_then(zoom_within) {
                    said.push(format!("zoom {:.0} %", zoom * 100.0));
                }
                match said.is_empty() {
                    true => return Err("It is empty".into()),
                    false => said.join(", "),
                }
            }
            Part::Settings => {
                let settings: Settings = self.section(part)?;
                match settings.count() {
                    0 => return Err("It is empty".into()),
                    n => many(n, "setting", "settings"),
                }
            }
            Part::FileTypes => {
                let types: FileTypes = self.section(part)?;
                let mut said = Vec::new();
                if let Some(programs) = &types.programs {
                    said.push(many(programs.len(), "row of programs", "rows of programs"));
                }
                if let Some(colours) = &types.colours {
                    said.push(many(colours.len(), "row of colours", "rows of colours"));
                }
                match said.is_empty() {
                    true => return Err("It is empty".into()),
                    false => said.join(", "),
                }
            }
        })
    }
}

/// A zoom from a file as one the interface can have, if it is a number
/// at all.
fn zoom_within(zoom: f32) -> Option<f32> {
    zoom.is_finite()
        .then(|| zoom.clamp(ui_zoom::MIN, ui_zoom::MAX))
}

/// Reads the text of a setup file. An error says why the whole text is
/// not one; a part that cannot be read is said in [`Read::parts`].
pub fn read(text: &str) -> Result<Read, String> {
    const NOT_ONE: &str = "Choose a file that Export setup wrote.";
    // A file saved by an editor of Windows starts with a mark.
    let text = text.trim_start_matches('\u{feff}');
    let value: Value = serde_json::from_str(text)
        .map_err(|e| format!("This is not a setup of ffss: {e}. {NOT_ONE}"))?;
    let Value::Object(mut sections) = value else {
        return Err(format!("This is not a setup of ffss. {NOT_ONE}"));
    };
    let version = match sections.remove(MARK).as_ref().map(Value::as_u64) {
        Some(Some(version)) if version > 0 => version,
        Some(_) => {
            return Err(format!(
                "This setup does not say which format it has: \"{MARK}\" is to be a number from 1."
            ));
        }
        None => {
            return Err(format!(
                "This is not a setup of ffss: it has no \"{MARK}\". {NOT_ONE}"
            ));
        }
    };
    let made_by = match sections.remove(MADE_BY) {
        Some(Value::String(by)) => by,
        _ => String::new(),
    };
    let known = |key: &String| Part::ALL.iter().any(|p| p.key() == key);
    let unknown = sections.keys().filter(|k| !known(k)).cloned().collect();
    let mut read = Read {
        made_by,
        version,
        parts: Vec::new(),
        unknown,
        sections,
    };
    for part in Part::ALL {
        if read.sections.contains_key(part.key()) {
            let held = read.describe(part);
            read.parts.push((part, held));
        }
    }
    Ok(read)
}

impl FfssApp {
    /// The setup as it is now, as the text of a file.
    pub fn setup(&self, ctx: &egui::Context) -> Written {
        let state = &self.state;
        let mut left_out = Vec::new();
        let mut file = Map::new();
        file.insert(MARK.into(), VERSION.into());
        let by = format!("ffss {}", env!("CARGO_PKG_VERSION"));
        file.insert(MADE_BY.into(), by.into());
        // A folder whose name is not text cannot be written as text.
        let bookmarks: Vec<&PathBuf> = (state.bookmarks.iter())
            .filter(|b| b.to_str().is_some())
            .collect();
        if bookmarks.len() < state.bookmarks.len() {
            let n = state.bookmarks.len() - bookmarks.len();
            left_out.push(format!(
                "Bookmarks whose names cannot be written as text: {n}"
            ));
        }
        let view = View {
            bars: Some(state.shell.hidden),
            modules: Some(state.shell.modules.clone()),
            new_columns: Some(state.new_columns),
        };
        let look = Look {
            themes: Some(self.themes.clone()),
            font: Some(self.font),
            zoom: Some(ctx.zoom_factor()),
        };
        let settings = Settings {
            vim_keys: Some(state.vim),
            go_when_alone: Some(state.go_when_alone),
            folders_first: Some(state.folders_first),
            fold_lead: Some(state.fold_lead.clone()),
            advance_after_stars: Some(state.rate_advance),
            notes_files: Some(state.notes_way),
            parent_row: Some(state.parent_row),
            filter_exact: Some(state.filter_exact),
            search_all_disks: Some(state.names.all),
            search_shortcut: Some(state.search_reach),
            search_passes_over: Some(state.searches.skip.clone()),
            saved_searches: Some(state.searches.saved.clone()),
            swipe_history: Some(state.swipe_history),
            queue_copies: Some(state.queue),
            verify_copies: Some(state.verify),
            copy_to: state.copy_choices.clone(),
            kept_files: Some(state.kept_limits),
            keep_terminal_text: Some(state.keep_terminal_text),
            close_done_terminals: Some(state.close_done_terminals),
            user_commands: Some(state.user_commands.clone()),
        };
        let types = FileTypes {
            programs: Some(state.kinds.openers().to_vec()),
            colours: Some(state.kinds.colors().to_vec()),
        };
        let sections = [
            (Part::Layout, serde_json::to_value(&self.desk)),
            (Part::View, serde_json::to_value(view)),
            (Part::Bookmarks, serde_json::to_value(bookmarks)),
            (
                Part::Shortcuts,
                serde_json::to_value(Shortcuts {
                    keymap: state.keymap.clone(),
                    presets: Some(state.presets.all().to_vec()),
                }),
            ),
            (Part::Look, serde_json::to_value(look)),
            (Part::Settings, serde_json::to_value(settings)),
            (Part::FileTypes, serde_json::to_value(types)),
        ];
        for (part, section) in sections {
            match section {
                Ok(section) => drop(file.insert(part.key().into(), section)),
                Err(e) => left_out.push(format!("{}: {e}", part.name())),
            }
        }
        let text = serde_json::to_string_pretty(&Value::Object(file)).unwrap_or_default();
        Written {
            text: text + "\n",
            left_out,
        }
    }

    /// Takes `parts` of the setup from `file`. The user's own themes and
    /// presets of keys stay beside the ones of the file, unless `exact`
    /// says that they are to be those of the file and no others.
    ///
    /// Gives the parts that could not be taken, each with the reason;
    /// the others are in use.
    pub fn apply_setup(
        &mut self,
        ctx: &egui::Context,
        file: &Read,
        parts: &[Part],
        exact: bool,
    ) -> Vec<(Part, String)> {
        let mut failed = Vec::new();
        for part in parts {
            if let Err(why) = self.apply_part(ctx, file, *part, exact) {
                failed.push((*part, why));
            }
        }
        failed
    }

    fn apply_part(
        &mut self,
        ctx: &egui::Context,
        file: &Read,
        part: Part,
        exact: bool,
    ) -> Result<(), String> {
        match part {
            Part::Layout => {
                self.desk = file.layout()?;
                // Nothing that was noted about the panes of before is
                // true of the ones that have their numbers now.
                let state = &mut self.state;
                state.shell.focused_pane = None;
                state.active_files = None;
                for tile in state.sources.tiles() {
                    state.sources.forget(tile);
                }
                state.views.forget(|_| true);
            }
            Part::View => {
                let view: View = file.section(part)?;
                if let Some(bars) = view.bars {
                    self.state.shell.hidden = bars;
                }
                if let Some(modules) = view.modules {
                    self.state.shell.modules = modules;
                }
                if let Some(columns) = view.new_columns {
                    self.state.new_columns = columns;
                }
            }
            Part::Bookmarks => self.state.bookmarks = file.section(part)?,
            Part::Shortcuts => {
                let shortcuts: Shortcuts = file.section(part)?;
                self.state.keymap = shortcuts.keymap;
                // The user's own presets stay beside those of the file,
                // as their themes do, unless only the file's are wanted.
                if let Some(presets) = shortcuts.presets {
                    if exact {
                        self.state.presets = Default::default();
                    }
                    self.state.presets.take(presets);
                }
            }
            Part::Look => {
                let look: Look = file.section(part)?;
                if let Some(themes) = look.themes {
                    let theirs = themes.restored(self.themes.kind());
                    if exact {
                        self.themes = theirs;
                    } else {
                        // A theme of the file that had to get another
                        // name is the one in use under that name.
                        let mut chosen = theirs.chosen().to_owned();
                        for theme in theirs.custom() {
                            let was = theme.name.clone();
                            let now = self.themes.put(theme.clone());
                            if was == chosen {
                                chosen = now;
                            }
                        }
                        self.themes.choose(&chosen);
                    }
                }
                if let Some(font) = look.font {
                    self.font = font.sanitized();
                }
                if let Some(zoom) = look.zoom.and_then(zoom_within) {
                    ctx.set_zoom_factor(zoom);
                }
                self.apply_look(ctx);
            }
            Part::Settings => {
                let settings: Settings = file.section(part)?;
                let state = &mut self.state;
                let set = |to: &mut bool, from: Option<bool>| *to = from.unwrap_or(*to);
                set(&mut state.vim, settings.vim_keys);
                set(&mut state.go_when_alone, settings.go_when_alone);
                set(&mut state.folders_first, settings.folders_first);
                if let Some(lead) = settings.fold_lead {
                    state.fold_lead = lead;
                }
                set(&mut state.rate_advance, settings.advance_after_stars);
                if let Some(way) = settings.notes_files {
                    state.notes_way = way;
                    ffss_core::sidecar::set_way(way);
                }
                set(&mut state.parent_row, settings.parent_row);
                set(&mut state.filter_exact, settings.filter_exact);
                set(&mut state.names.all, settings.search_all_disks);
                if let Some(reach) = settings.search_shortcut {
                    state.search_reach = reach;
                }
                if let Some(names) = settings.search_passes_over {
                    state.searches.skip = names;
                }
                if let Some(saved) = settings.saved_searches {
                    state.searches.saved = saved;
                }
                set(&mut state.swipe_history, settings.swipe_history);
                set(&mut state.queue, settings.queue_copies);
                set(&mut state.verify, settings.verify_copies);
                if let Some(choices) = settings.copy_to {
                    state.copy_choices = Some(choices);
                }
                set(&mut state.keep_terminal_text, settings.keep_terminal_text);
                set(
                    &mut state.close_done_terminals,
                    settings.close_done_terminals,
                );
                if let Some(commands) = settings.user_commands {
                    crate::usercmds::set_names(&commands);
                    state.user_commands = commands;
                }
                if let Some(limits) = settings.kept_files
                    && limits != state.kept_limits
                {
                    state.set_kept_limits(limits);
                }
            }
            Part::FileTypes => {
                let types: FileTypes = file.section(part)?;
                let kinds = &mut self.state.kinds;
                let programs = types.programs.unwrap_or_else(|| kinds.openers().to_vec());
                let colours = types.colours.unwrap_or_else(|| kinds.colors().to_vec());
                kinds.set(programs, colours);
            }
        }
        Ok(())
    }

    /// Opens the window to write the setup to a file: one beside the
    /// folder that shows, until the user types another.
    pub(crate) fn ask_export_setup(&mut self) {
        let path = self.setup_folder().join(FILE_NAME);
        self.setup_window.open_to(Mode::Export, &path);
    }

    /// Opens the window to take a setup from a file: the one under the
    /// cursor when that can be one, which is read at once.
    pub(crate) fn ask_import_setup(&mut self) {
        let json = |path: &Path| {
            let ending = path.extension().and_then(|e| e.to_str());
            ending.is_some_and(|e| e.eq_ignore_ascii_case("json"))
        };
        let picked = (self.state.picked.as_ref())
            .filter(|_| self.state.active_archive.is_none())
            .filter(|(path, entry)| {
                entry.kind == ffss_core::list::Kind::File && json(path) && on_disk(path)
            })
            .map(|(path, _)| path.clone());
        match picked {
            Some(path) => {
                self.setup_window.open_to(Mode::Import, &path);
                self.setup_window.start_read(path, &self.state.wake);
            }
            None => {
                let path = self.setup_folder().join(FILE_NAME);
                self.setup_window.open_to(Mode::Import, &path);
            }
        }
    }

    /// The folder a setup is written to and looked for in first: the
    /// one that shows, or the home folder when that is not on a disk.
    fn setup_folder(&self) -> PathBuf {
        (self.state.active_dir.clone())
            .filter(|dir| self.state.active_archive.is_none() && on_disk(dir))
            .unwrap_or_else(ffss_core::places::start)
    }

    /// Does what the window asked for.
    pub(crate) fn setup_asked(&mut self, ctx: &egui::Context, asked: Asked) {
        match asked {
            Asked::Export { to, replace } => {
                let written = self.setup(ctx);
                (self.setup_window).start_write(to, written, replace, &self.state.wake);
            }
            Asked::Apply(parts) => {
                let Some((path, file)) = self.setup_window.file.take() else {
                    return;
                };
                // What is there now, to put it back.
                let before = read(&self.setup(ctx).text).ok();
                let failed = self.apply_setup(ctx, &file, &parts, false);
                let taken: Vec<Part> = (parts.iter().copied())
                    .filter(|p| failed.iter().all(|(f, _)| f != p))
                    .collect();
                let names = |parts: &[Part]| {
                    let names: Vec<&str> = parts.iter().map(|p| p.name()).collect();
                    names.join(", ")
                };
                let mut said = Vec::new();
                if !taken.is_empty() {
                    said.push(format!("Taken from {}: {}.", path.display(), names(&taken)));
                }
                for (part, why) in &failed {
                    said.push(format!("{} stayed as it was: {why}.", part.name()));
                }
                let said = said.join(" ");
                match failed.is_empty() {
                    true => self.state.info(said.clone()),
                    false => self.state.error(said.clone()),
                }
                self.setup_window.note = Some((said, !failed.is_empty()));
                self.setup_window.before = before.filter(|_| !taken.is_empty()).map(|b| (b, taken));
                self.setup_window.file = Some((path, file));
            }
            Asked::PutBack => {
                let Some((before, parts)) = self.setup_window.before.take() else {
                    return;
                };
                let failed = self.apply_setup(ctx, &before, &parts, true);
                let said = match failed.first() {
                    None => "The setup is as it was before the file".to_owned(),
                    Some((part, why)) => format!("{} could not be put back: {why}", part.name()),
                };
                match failed.is_empty() {
                    true => self.state.info(said.clone()),
                    false => self.state.error(said.clone()),
                }
                self.setup_window.note = Some((said, !failed.is_empty()));
            }
        }
    }
}

/// Whether `path` is on this machine, where a setup can be written and
/// read, and not on a server.
fn on_disk(path: &Path) -> bool {
    !ffss_core::remote::is_inside(path)
}

/// Which of the two things the window does.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Export,
    Import,
}

/// What the window asks the app to do.
pub enum Asked {
    /// Write the setup to this file; `replace` when the user said that
    /// the file that is there may go.
    Export { to: PathBuf, replace: bool },
    /// Take these parts from the file that was read.
    Apply(Vec<Part>),
    /// Put back what was there before the last file was taken from.
    PutBack,
}

/// What reading or writing a file beside the window came to.
enum Done {
    /// The setup was written to this file, or why not.
    Wrote(PathBuf, Result<(), String>),
    /// There is a file of this name already: nothing was written.
    There(PathBuf),
    /// The file was read: what is in it, or why it cannot be read.
    Read(PathBuf, Result<Read, String>),
}

/// The window that writes the setup to a file and takes one from a
/// file. See the module.
#[derive(Default)]
pub struct SetupWindow {
    pub open: bool,
    mode: Mode,
    /// The path of the file, as it is typed.
    path: String,
    /// The folder a path that does not start at the root starts in.
    from: PathBuf,
    /// The box of the path is to take the keys.
    fresh: bool,
    /// A file is read or written beside the window: what it comes to
    /// arrives here.
    busy: Option<mpsc::Receiver<Done>>,
    /// What the last thing done led to, and whether it went wrong.
    note: Option<(String, bool)>,
    /// A file that is there already, which Export asks about.
    there: Option<PathBuf>,
    /// The file that was read, and where it is.
    file: Option<(PathBuf, Read)>,
    /// The parts of it that are ticked.
    ticked: Vec<Part>,
    /// The setup from before the last file was taken from, and the
    /// parts that were taken.
    before: Option<(Read, Vec<Part>)>,
    /// What could not be written into the file that is being written.
    left_out: Vec<String>,
}

impl SetupWindow {
    /// Opens the window to export or to import, with `path` in its box.
    pub fn open_to(&mut self, mode: Mode, path: &Path) {
        // What was taken can still be put back in a window that is
        // opened again.
        let before = self.before.take();
        *self = SetupWindow {
            open: true,
            mode,
            path: path.display().to_string(),
            from: path.parent().map(Path::to_owned).unwrap_or_default(),
            fresh: true,
            before,
            ..Default::default()
        };
    }

    /// The file that was read, if one was.
    pub fn file(&self) -> Option<&Read> {
        self.file.as_ref().map(|(_, file)| file)
    }

    /// Reads the file at `path` beside the window.
    pub fn start_read(&mut self, path: PathBuf, wake: &Wake) {
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        self.note = None;
        self.file = None;
        let wake = wake.clone();
        std::thread::spawn(move || {
            let read = read_file(&path);
            let _ = tx.send(Done::Read(path, read));
            wake.call();
        });
    }

    /// Writes `setup` to the file at `to` beside the window. A file
    /// that is there stays unless `replace` says it may go.
    fn start_write(&mut self, to: PathBuf, setup: Written, replace: bool, wake: &Wake) {
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        self.note = None;
        self.there = None;
        let wake = wake.clone();
        std::thread::spawn(move || {
            // A folder was named: the file goes into it.
            let to = match to.is_dir() {
                true => to.join(FILE_NAME),
                false => to,
            };
            let done = match !replace && std::fs::symlink_metadata(&to).is_ok() {
                true => Done::There(to),
                false => {
                    let wrote = ffss_core::ops::write_whole(&to, setup.text.as_bytes());
                    let wrote = wrote.map_err(|e| {
                        format!(
                            "{} cannot be written: {e}. Choose another folder.",
                            to.display()
                        )
                    });
                    Done::Wrote(to, wrote)
                }
            };
            let _ = tx.send(done);
            wake.call();
        });
        self.left_out = setup.left_out;
    }

    /// Takes what a thread came to, if one is done.
    fn arrived(&mut self) {
        let Some(rx) = &self.busy else {
            return;
        };
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.busy = None;
                return;
            }
        };
        self.busy = None;
        match done {
            Done::Wrote(to, Ok(())) => {
                let mut said = format!("The setup is in {}.", to.display());
                for left in std::mem::take(&mut self.left_out) {
                    said += &format!(" Left out: {left}.");
                }
                self.note = Some((said, false));
            }
            Done::Wrote(_, Err(why)) => self.note = Some((why, true)),
            Done::There(to) => self.there = Some(to),
            Done::Read(path, Ok(file)) => {
                self.ticked = file.usable();
                self.file = Some((path, file));
            }
            Done::Read(_, Err(why)) => self.note = Some((why, true)),
        }
    }

    /// Draws the window, and gives what the app is to do for it.
    pub fn show(&mut self, ctx: &egui::Context, wake: &Wake) -> Option<Asked> {
        if !self.open {
            return None;
        }
        self.arrived();
        let mut asked = None;
        let mut open = true;
        egui::Window::new("Setup in a file")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                ui.set_width(520.0_f32.min(ctx.content_rect().width() - 40.0));
                let was = self.mode;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.mode, Mode::Export, "Export");
                    ui.selectable_value(&mut self.mode, Mode::Import, "Import");
                });
                if was != self.mode {
                    self.note = None;
                    self.there = None;
                    self.fresh = true;
                }
                ui.separator();
                asked = match self.mode {
                    Mode::Export => self.export(ui),
                    Mode::Import => self.import(ui, wake),
                };
                if let Some((said, wrong)) = &self.note {
                    ui.add_space(4.0);
                    let color = match wrong {
                        true => ui.visuals().error_fg_color,
                        false => ui.visuals().text_color(),
                    };
                    ui.label(egui::RichText::new(said).color(color));
                }
            });
        if !open {
            self.open = false;
        }
        asked
    }

    /// The box of the path. True when Enter was pressed in it.
    fn path_box(&mut self, ui: &mut egui::Ui) -> bool {
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.path)
                .desired_width(f32::INFINITY)
                .hint_text("Path of the file"),
        );
        if std::mem::take(&mut self.fresh) {
            r.request_focus();
        }
        r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    }

    /// The path that is typed, as one from the root.
    fn typed(&self) -> PathBuf {
        crate::dialogs::typed_path(&self.from, &self.path)
    }

    fn export(&mut self, ui: &mut egui::Ui) -> Option<Asked> {
        ui.label("Write the whole setup to one file, to keep it or to take it to another machine:");
        for part in Part::ALL {
            ui.horizontal(|ui| {
                ui.label(format!("• {}", part.name()));
                ui.weak(part.holds());
            });
        }
        ui.weak(LEFT_OUT);
        ui.add_space(4.0);
        let entered = self.path_box(ui);
        let busy = self.busy.is_some();
        let mut asked = None;
        if let Some(there) = self.there.clone() {
            ui.label(format!(
                "{} is there already. Replace it with the setup of now?",
                there.display()
            ));
            ui.horizontal(|ui| {
                if ui.button("Replace it").clicked() {
                    asked = Some(Asked::Export {
                        to: there,
                        replace: true,
                    });
                }
                if ui.button("Keep it").clicked() {
                    self.there = None;
                }
            });
        } else {
            let go = ui.add_enabled(!busy, egui::Button::new("Export setup"));
            if (go.clicked() || entered) && !busy && !self.path.trim().is_empty() {
                asked = Some(Asked::Export {
                    to: self.typed(),
                    replace: false,
                });
            }
        }
        asked
    }

    fn import(&mut self, ui: &mut egui::Ui, wake: &Wake) -> Option<Asked> {
        ui.label("Take a setup from a file that Export setup wrote:");
        let entered = self.path_box(ui);
        let busy = self.busy.is_some();
        let go = ui.add_enabled(!busy, egui::Button::new("Read the file"));
        if (go.clicked() || entered) && !busy && !self.path.trim().is_empty() {
            self.start_read(self.typed(), wake);
        }
        let mut asked = None;
        if let Some((path, file)) = &self.file {
            ui.separator();
            let by = match file.made_by.as_str() {
                "" => String::new(),
                by => format!(", written by {by}"),
            };
            ui.label(format!("{}{by}", path.display()));
            if file.newer() {
                ui.label(
                    "A later ffss than this one wrote the file. What this version can read \
                     of it is offered.",
                );
            }
            ui.add_space(4.0);
            for (part, held) in &file.parts {
                match held {
                    Ok(held) => {
                        let mut on = self.ticked.contains(part);
                        let label = format!("{}: {held}", part.name());
                        if ui.checkbox(&mut on, label).changed() {
                            self.ticked.retain(|p| p != part);
                            if on {
                                self.ticked.push(*part);
                            }
                        }
                    }
                    Err(why) => {
                        let label = format!("{}: cannot be read ({why})", part.name());
                        ui.add_enabled(false, egui::Checkbox::new(&mut false, label));
                    }
                }
            }
            for part in Part::ALL {
                if file.parts.iter().all(|(p, _)| *p != part) {
                    ui.weak(format!("{}: not in the file, stays as it is", part.name()));
                }
            }
            if !file.unknown.is_empty() {
                ui.weak(format!(
                    "Left in the file, since this version does not know them: {}",
                    file.unknown.join(", ")
                ));
            }
            ui.add_space(4.0);
            ui.weak(
                "What is ticked takes the place of what is here now. Your own themes stay \
                 beside the ones of the file.",
            );
            let some = !self.ticked.is_empty();
            if ui
                .add_enabled(some, egui::Button::new("Take what is ticked"))
                .clicked()
            {
                // In the order of the file, whichever was ticked last.
                let parts = (Part::ALL.into_iter())
                    .filter(|p| self.ticked.contains(p))
                    .collect();
                asked = Some(Asked::Apply(parts));
            }
        }
        if self.before.is_some()
            && ui
                .button("Put back what was before")
                .on_hover_text("Undoes what the last file changed in the setup")
                .clicked()
        {
            asked = Some(Asked::PutBack);
        }
        asked
    }
}

/// Reads the setup file at `path`, on a thread.
fn read_file(path: &Path) -> Result<Read, String> {
    let wrong = |e: std::io::Error| format!("{} cannot be read: {e}", path.display());
    let size = std::fs::metadata(path).map_err(wrong)?.len();
    if size > LARGEST {
        return Err(format!(
            "{} is too large to be a setup of ffss. Choose a file that Export setup wrote.",
            path.display()
        ));
    }
    let bytes = std::fs::read(path).map_err(wrong)?;
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "{} is not text, so it is not a setup of ffss. Choose a file that Export setup wrote.",
            path.display()
        )
    })?;
    read(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Cmd;
    use egui::{Color32, Key, KeyboardShortcut, Modifiers};
    use ffss_ui::shell::Bar;
    use ffss_ui::theme::Slot;

    /// An app in a folder of its own, and what it is drawn on.
    fn app() -> (FfssApp, egui::Context) {
        (
            FfssApp::new(Path::new("/tmp/setup-test")),
            egui::Context::default(),
        )
    }

    /// An app whose user changed something of every part.
    fn changed() -> (FfssApp, egui::Context) {
        let (mut app, ctx) = app();
        app.desk.workspaces[0].name = "Mine".into();
        app.desk.workspaces.truncate(2);
        app.state.shell.hidden.set(Bar::Status, true);
        app.state.new_columns.tags = false;
        app.state.new_columns.columns.no_changed = true;
        app.state.new_columns.columns.size_width = Some(90.0);
        app.state.bookmarks = vec!["/srv/photos".into(), "/srv/music".into()];
        let keys = vec![KeyboardShortcut::new(Modifiers::ALT, Key::F9)];
        app.state.keymap.set(Cmd::Themes, keys);
        (app.state.presets).keep("Mine", crate::commands::commander());
        app.themes
            .edit()
            .set(Slot::ALL[0], Color32::from_rgb(1, 2, 3));
        app.font = FontChoice::Plex;
        app.state.vim = true;
        app.state.verify = true;
        app.state.folders_first = false;
        app.state.fold_lead = vec!["cr2".to_owned(), "jpg".to_owned()];
        app.state.rate_advance = true;
        app.state.parent_row = true;
        app.state.filter_exact = true;
        app.state.kept_limits = Limits {
            gigabytes: Some(2),
            percent: None,
        };
        app.state.recent = vec!["/srv/shown-lately".into()];
        let search = |text: &str| crate::search::Kept {
            text: text.to_owned(),
            ..Default::default()
        };
        app.state.searches.saved = vec![search("*.pdf size:>10mb")];
        app.state.searches.recent = vec![search("searched-lately")];
        app.state.searches.skip = "node_modules, .git".to_owned();
        app.state.programs = vec!["some-editor".into()];
        app.state.kinds.set(
            vec![Rule::new("*.csv", "a-table-editor")],
            vec![Rule::new("image/*", "magenta"), Rule::new("zip", "#e0a040")],
        );
        (app, ctx)
    }

    #[test]
    fn a_setup_that_was_written_is_the_same_after_it_is_taken() {
        let (from, ctx) = changed();
        let written = from.setup(&ctx);
        assert!(written.left_out.is_empty(), "{:?}", written.left_out);
        let file = read(&written.text).unwrap();
        assert_eq!(file.version, VERSION);
        assert_eq!(file.usable(), Part::ALL);
        assert!(file.unknown.is_empty());
        let (mut to, ctx) = app();
        assert_eq!(to.apply_setup(&ctx, &file, &Part::ALL, false), []);
        assert_eq!(to.setup(&ctx).text, written.text);
        assert_eq!(to.desk.workspaces[0].name, "Mine");
        assert!(to.state.shell.hidden.is(Bar::Status));
        assert!(!to.state.folders_first);
        assert_eq!(to.state.fold_lead, ["cr2", "jpg"]);
        assert!(to.state.rate_advance);
        assert!(to.state.parent_row);
        assert!(to.state.filter_exact);
        assert_eq!(to.state.new_columns, from.state.new_columns);
        assert_eq!(to.themes.current(), from.themes.current());
        assert!(to.state.vim && to.state.verify);
        assert_eq!(to.state.kinds.openers(), from.state.kinds.openers());
        assert_eq!(to.state.kinds.colors(), from.state.kinds.colors());
        assert_eq!(to.state.keymap, from.state.keymap);
        assert_eq!(to.state.presets, from.state.presets);
        assert_eq!(to.state.searches.saved, from.state.searches.saved);
        assert_eq!(to.state.searches.skip, "node_modules, .git");
    }

    #[test]
    fn presets_of_keys_from_a_file_go_beside_the_user_s_own() {
        let text = r#"{"ffss_setup": 1, "shortcuts": {"changed": {},
            "presets": [{"name": "Theirs", "keys": {"changed": {}}}]}}"#;
        let file = read(text).unwrap();
        assert_eq!(
            file.parts[0].1.as_deref(),
            Ok("the usual keys for every command, 1 preset")
        );
        let (mut to, ctx) = changed();
        assert_eq!(to.apply_setup(&ctx, &file, &[Part::Shortcuts], false), []);
        assert_eq!(to.state.keymap, Keymap::default());
        let names: Vec<_> = to.state.presets.all().iter().map(|p| &p.name).collect();
        assert_eq!(names, ["Mine", "Theirs"]);
        // A file from before there were presets leaves them as they are.
        let old = read(r#"{"ffss_setup": 1, "shortcuts": {"changed": {}}}"#).unwrap();
        assert_eq!(to.apply_setup(&ctx, &old, &[Part::Shortcuts], true), []);
        assert_eq!(to.state.presets.len(), 2);
        // Only the file's, where that is asked.
        assert_eq!(to.apply_setup(&ctx, &file, &[Part::Shortcuts], true), []);
        assert_eq!(to.state.presets.len(), 1);
    }

    #[test]
    fn a_table_of_file_types_the_file_lacks_stays_as_it_is() {
        let text =
            r#"{"ffss_setup": 1, "file_types": {"colours": [{"kinds": "jpg", "value": "red"}]}}"#;
        let file = read(text).unwrap();
        assert_eq!(file.usable(), [Part::FileTypes]);
        assert_eq!(file.parts[0].1.as_deref(), Ok("1 row of colours"));
        let (mut to, ctx) = changed();
        assert_eq!(to.apply_setup(&ctx, &file, &[Part::FileTypes], false), []);
        assert_eq!(
            to.state.kinds.openers(),
            [Rule::new("*.csv", "a-table-editor")]
        );
        assert_eq!(to.state.kinds.colors(), [Rule::new("jpg", "red")]);
    }

    #[test]
    fn what_belongs_to_one_machine_is_not_written() {
        let (from, ctx) = changed();
        let text = from.setup(&ctx).text;
        assert!(!text.contains("shown-lately"), "the folders shown lately");
        assert!(
            !text.contains("searched-lately"),
            "the searches used lately"
        );
        assert!(
            !text.contains("some-editor"),
            "the programs files were opened with"
        );
    }

    #[test]
    fn only_the_parts_that_are_asked_for_are_taken() {
        let (from, ctx) = changed();
        let file = read(&from.setup(&ctx).text).unwrap();
        let (mut to, ctx) = app();
        to.apply_setup(&ctx, &file, &[Part::Bookmarks], false);
        assert_eq!(to.state.bookmarks, from.state.bookmarks);
        assert_eq!(to.state.keymap, Keymap::default());
        assert!(!to.state.vim);
        assert_eq!(to.desk.workspaces.len(), 3);
        assert_eq!(to.font, FontChoice::default());
    }

    #[test]
    fn a_file_with_less_in_it_leaves_the_rest_as_it_is() {
        // As an older ffss would write it: one section, and in it one
        // setting of the ones this version has.
        let file = read(r#"{"ffss_setup": 1, "settings": {"vim_keys": true}}"#).unwrap();
        assert_eq!(file.usable(), [Part::Settings]);
        assert_eq!(file.parts[0].1.as_deref(), Ok("1 setting"));
        let (mut to, ctx) = app();
        to.state.queue = true;
        assert_eq!(to.apply_setup(&ctx, &file, &[Part::Settings], false), []);
        assert!(to.state.vim);
        assert!(to.state.queue, "a setting the file lacks stays");
        assert_eq!(to.state.kept_limits, Limits::default());
    }

    #[test]
    fn a_file_of_a_later_version_gives_what_can_be_read_of_it() {
        let text = r#"{
            "ffss_setup": 7,
            "made_by": "ffss 3.0.0",
            "bookmarks": ["/srv/photos"],
            "shortcuts": 5,
            "settings": {"vim_keys": true, "a_later_setting": [1, 2]},
            "openers": {"txt": "editor"}
        }"#;
        let file = read(text).unwrap();
        assert!(file.newer());
        assert_eq!(file.made_by, "ffss 3.0.0");
        assert_eq!(file.unknown, ["openers"]);
        assert_eq!(file.usable(), [Part::Bookmarks, Part::Settings]);
        let shortcuts = file.parts.iter().find(|(p, _)| *p == Part::Shortcuts);
        assert!(shortcuts.unwrap().1.is_err());
        // The part that cannot be read is not taken, and says so.
        let (mut to, ctx) = app();
        let failed = to.apply_setup(&ctx, &file, &[Part::Bookmarks, Part::Shortcuts], false);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, Part::Shortcuts);
        assert_eq!(to.state.bookmarks, [PathBuf::from("/srv/photos")]);
    }

    #[test]
    fn a_text_that_is_no_setup_says_so() {
        for text in ["", "buy milk", "[1, 2]", "{}", r#"{"name": "A theme"}"#] {
            let said = read(text).unwrap_err();
            assert!(said.contains("not a setup of ffss"), "{text:?}: {said}");
        }
        assert!(read(r#"{"ffss_setup": "one"}"#).is_err());
        assert!(read(r#"{"ffss_setup": 0}"#).is_err());
        // A layout without a workspace cannot be shown.
        let file = read(r#"{"ffss_setup": 1, "layout": {"workspaces": []}}"#).unwrap();
        assert_eq!(file.usable(), []);
    }

    #[test]
    fn the_user_s_own_themes_stay_beside_those_of_a_file() {
        let (from, ctx) = changed();
        let file = read(&from.setup(&ctx).text).unwrap();
        let theirs = from.themes.chosen().to_owned();
        let (mut to, ctx) = app();
        to.themes.duplicate();
        let mine = to.themes.chosen().to_owned();
        let before = read(&to.setup(&ctx).text).unwrap();
        to.apply_setup(&ctx, &file, &[Part::Look], false);
        assert_eq!(to.themes.chosen(), theirs);
        assert_eq!(to.themes.current(), from.themes.current());
        assert!(to.themes.is_custom(&mine));
        assert_eq!(to.font, FontChoice::Plex);
        // Taking it a second time changes nothing more.
        to.apply_setup(&ctx, &file, &[Part::Look], false);
        assert_eq!(to.themes.custom().len(), 2);
        // Putting back leaves the themes of before and no others.
        to.apply_setup(&ctx, &before, &[Part::Look], true);
        assert_eq!(to.themes.chosen(), mine);
        assert_eq!(to.themes.custom().len(), 1);
        assert_eq!(to.font, FontChoice::default());
    }

    #[test]
    fn a_zoom_from_a_file_stays_within_what_the_interface_can_have() {
        assert_eq!(zoom_within(40.0), Some(ui_zoom::MAX));
        assert_eq!(zoom_within(0.0), Some(ui_zoom::MIN));
        assert_eq!(zoom_within(1.2), Some(1.2));
        assert_eq!(zoom_within(f32::NAN), None);
        let file = read(r#"{"ffss_setup": 1, "look": {"zoom": 40.0}}"#).unwrap();
        assert_eq!(file.parts[0].1.as_deref(), Ok("zoom 300 %"));
    }
}
