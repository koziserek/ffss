//! What the user says about files by their kind: the program that opens
//! them, and the colour their names are shown in.
//!
//! Both are tables (`ffss_core::by_kind`): a row names kinds of file, as
//! patterns for names or as types, and has a value. [`Kinds`] keeps the
//! two tables, and Edit > File types… ([`KindsWindow`]) changes them, a
//! row at a time; a change counts at once and is saved with the app.
//! The rows are also a part of the setup in a file (`setup`).
//!
//! - **Programs.** The value of a row is a program as Open with takes
//!   one: a command (the name of an application on macOS), or, on a
//!   desktop of Linux, the file that describes a program there, which
//!   the window offers by name. A file that a row names is opened with
//!   that program wherever ffss opens a file; every other file with the
//!   system's usual one.
//! - **Colours.** The value of a row is a [`Tint`]: a colour of the
//!   theme by its name (`red`), or one of the user's own (`#e0a040`). A
//!   named colour is the theme's own red, the one its terminal has, so
//!   the table looks right in every theme. Either is moved towards the
//!   colour of text as far as it takes to be read on the background of
//!   a list (`theme::readable`): a blue of the user's is still read on
//!   the blue of a Commander theme. [`Tints`] is the table as one list
//!   asks it while it is drawn. It never asks the disk: a type comes
//!   from a name alone there.
//!
//! The types of files are the desktop's tables, read once on a thread
//! when a row of colours first names a type; until they are there, and
//! on a system without them, the usual ends of names say the type.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, OnceLock};

use egui::{Color32, RichText, Ui};
use ffss_core::by_kind::{Rule, Table};
use ffss_core::mime::Types;
use ffss_ui::{diagnostics, grip, long_list, theme, widgets};

use crate::state::{AppState, Desktop, Wake};

/// The colours of a theme that a row can name: what a table calls each,
/// and what the window calls it.
const NAMED: [(&str, &str); 8] = [
    ("red", "Red"),
    ("green", "Green"),
    ("yellow", "Yellow"),
    ("blue", "Blue"),
    ("magenta", "Magenta"),
    ("cyan", "Cyan"),
    ("grey", "Grey"),
    ("accent", "Accent"),
];

/// The colour a row gives to names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    /// A colour of the theme in use: its place in [`NAMED`].
    Named(usize),
    /// A colour of the user's own.
    Own(Color32),
}

impl Tint {
    /// The colour that `text` says: a name of [`NAMED`], or `#rrggbb`.
    pub fn parse(text: &str) -> Option<Tint> {
        let text = text.trim().to_lowercase();
        let named = NAMED.iter().position(|(key, _)| *key == text);
        named.map(Tint::Named).or_else(|| {
            let own = text.starts_with('#').then(|| theme::from_hex(&text))?;
            own.map(Tint::Own)
        })
    }

    /// The colour as a table has it.
    pub fn text(self) -> String {
        match self {
            Tint::Named(at) => NAMED[at].0.to_owned(),
            Tint::Own(color) => theme::to_hex(color),
        }
    }

    /// What the window calls it.
    fn label(self) -> &'static str {
        match self {
            Tint::Named(at) => NAMED[at].1,
            Tint::Own(_) => "Own colour",
        }
    }

    /// The colour itself in a theme, before it is made to be read.
    fn of_theme(self, colors: &theme::Colors) -> Color32 {
        match self {
            // Red to cyan are the terminal's, which every theme has.
            Tint::Named(at @ 0..=5) => colors.terminal[at + 1],
            // The terminal's bright black.
            Tint::Named(6) => colors.terminal[8],
            Tint::Named(_) => colors.accent,
            Tint::Own(color) => color,
        }
    }

    /// The colour a name is drawn in, in the theme that `v` and `colors`
    /// are of: one that is read on a pane and on the darker rows of a
    /// table.
    fn shown(self, v: &egui::Visuals, colors: &theme::Colors) -> Color32 {
        let on = [v.panel_fill, v.faint_bg_color];
        theme::readable(self.of_theme(colors), &on, v.text_color())
    }
}

/// The rows a new table of colours can start from: folders, pictures,
/// sound and film, archives, and what is written as text.
fn usual_colors() -> Vec<Rule> {
    [
        ("inode/directory", "blue"),
        ("image/*", "magenta"),
        ("audio/*; video/*", "cyan"),
        ("zip; 7z; rar; tar; gz; bz2; xz; zst; tgz; iso", "red"),
        (
            "application/pdf; odt; ods; odp; doc; docx; xls; xlsx; ppt; pptx",
            "yellow",
        ),
        ("text/*; json; toml; yaml; yml; xml; sh", "green"),
        ("*~; *.bak; *.tmp; *.part", "grey"),
    ]
    .map(|(kinds, value)| Rule::new(kinds, value))
    .to_vec()
}

/// The two tables. See the module.
#[derive(Default)]
pub struct Kinds {
    openers: Vec<Rule>,
    colors: Vec<Rule>,
    /// The tables ready to be asked, made anew after each change.
    opener_table: Arc<Table>,
    color_table: Arc<Table>,
    /// The desktop's tables of types, once they were read.
    types: Arc<OnceLock<Types>>,
    /// Whether they were asked for.
    asked: Arc<AtomicBool>,
}

impl Kinds {
    /// Takes the rows that were saved.
    pub fn set(&mut self, openers: Vec<Rule>, colors: Vec<Rule>) {
        (self.openers, self.colors) = (openers, colors);
        self.made();
    }

    /// The rows of programs, as the user wrote them.
    pub fn openers(&self) -> &[Rule] {
        &self.openers
    }

    /// The rows of colours, as the user wrote them.
    pub fn colors(&self) -> &[Rule] {
        &self.colors
    }

    /// Makes the tables that are asked from the rows.
    fn made(&mut self) {
        self.opener_table = Arc::new(Table::new(&self.openers));
        self.color_table = Arc::new(Table::new(&self.colors));
    }

    /// The table of programs, for a thread that opens a file.
    pub fn opener_table(&self) -> Arc<Table> {
        self.opener_table.clone()
    }

    /// Opens the files that are named as `path` is with `program` from
    /// now on: a row for the end of its name, above the others. A row
    /// that was for just that end goes.
    pub fn always_open(&mut self, path: &Path, program: &str) {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return;
        };
        let kinds = match name.rsplit_once('.') {
            Some((start, end)) if !start.is_empty() && !end.is_empty() => {
                format!("*.{}", end.to_lowercase())
            }
            _ => name,
        };
        self.openers.retain(|rule| rule.kinds.trim() != kinds);
        self.openers.insert(0, Rule::new(&kinds, program.trim()));
        self.made();
    }

    /// The types of files as far as they are known now, and has the
    /// desktop's tables read if `table` asks for types and they were
    /// not read yet.
    fn types(&self, table: &Table, desktop: &Desktop, wake: &Wake) -> &Types {
        static NONE: LazyLock<Types> = LazyLock::new(Types::default);
        if table.asks_type() && desktop.is_there() && !self.asked.swap(true, Relaxed) {
            let (types, desktop, wake) = (self.types.clone(), desktop.clone(), wake.clone());
            diagnostics::count_background();
            std::thread::spawn(move || {
                let _ = types.set(desktop.types());
                wake.call();
            });
        }
        self.types.get().unwrap_or(&NONE)
    }

    /// The table of colours as a list asks it in this frame.
    pub fn tints<'a>(&'a self, ui: &Ui, desktop: &Desktop, wake: &Wake) -> Tints<'a> {
        let table = &*self.color_table;
        if table.is_empty() {
            return Tints {
                table,
                types: None,
                colors: Vec::new(),
            };
        }
        let colors = theme::colors(ui.ctx());
        Tints {
            table,
            types: Some(self.types(table, desktop, wake)),
            colors: (self.colors.iter())
                .map(|rule| Tint::parse(&rule.value).map(|tint| tint.shown(ui.visuals(), &colors)))
                .collect(),
        }
    }
}

/// The colours of names for one list in one frame.
pub struct Tints<'a> {
    table: &'a Table,
    /// `None` when no row says a colour.
    types: Option<&'a Types>,
    /// The colour of each row of the user's, where it says one.
    colors: Vec<Option<Color32>>,
}

impl Tints<'_> {
    /// The colour for the entry called `name`, if a row is for it.
    pub fn of(&self, name: &str, folder: bool) -> Option<Color32> {
        let found = self.table.of_name(name, folder, self.types?)?;
        self.colors.get(found.row).copied().flatten()
    }
}

/// Which table the window shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Programs,
    Colors,
}

/// The programs of the desktop, as the name of the file of each and
/// what it is called, once they were read.
type Programs = Arc<OnceLock<Vec<(String, String)>>>;

/// Edit > File types…. See the module.
#[derive(Default)]
pub struct KindsWindow {
    pub open: bool,
    tab: Tab,
    /// A name the user tries the table with.
    name: String,
    /// The programs a row can choose from, while the window is open.
    programs: Option<Programs>,
}

/// How wide the box for the kinds of a row is, and the one for a
/// program.
const KINDS_WIDTH: f32 = 250.0;
const PROGRAM_WIDTH: f32 = 220.0;

impl KindsWindow {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &mut AppState) {
        if !self.open {
            self.programs = None;
            return;
        }
        if self.programs.is_none() && state.desktop.is_there() {
            // Read on a thread: there may be hundreds of them.
            let found = Programs::default();
            let (into, desktop, wake) = (found.clone(), state.desktop.clone(), state.wake.clone());
            diagnostics::count_background();
            std::thread::spawn(move || {
                let _ = into.set(desktop.catalog().programs());
                wake.call();
            });
            self.programs = Some(found);
        }
        let mut open = true;
        egui::Window::new("File types")
            .open(&mut open)
            .collapsible(false)
            .default_size([640.0, 480.0])
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Programs, "Programs");
                    ui.selectable_value(&mut self.tab, Tab::Colors, "Colours");
                });
                ui.separator();
                let before = (state.kinds.openers.clone(), state.kinds.colors.clone());
                match self.tab {
                    Tab::Programs => self.programs(ui, state),
                    Tab::Colors => self.colors(ui, state),
                }
                if before != (state.kinds.openers.clone(), state.kinds.colors.clone()) {
                    state.kinds.made();
                }
                ui.separator();
                self.tried(ui, state);
            });
        self.open = open;
    }

    fn programs(&mut self, ui: &mut Ui, state: &mut AppState) {
        ui.label(
            "A file that a row names is opened with the program of that row. Every other \
             file is opened with the system's usual program.",
        );
        about_kinds(ui);
        let known = self.programs.as_ref().and_then(|p| p.get());
        let has_desktop = self.programs.is_some();
        heading(ui, "Open with");
        rows(ui, "programs", &mut state.kinds.openers, |ui, at, value| {
            let hint = match cfg!(target_os = "macos") {
                true => "TextEdit",
                false => "gimp",
            };
            let r = ui.add(
                egui::TextEdit::singleline(value)
                    .desired_width(PROGRAM_WIDTH)
                    .hint_text(hint),
            );
            let named = format!("Program of row {}", at + 1);
            r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, &named));
            if has_desktop {
                let menu = long_list::menu(ui, "Choose…", |ui| match known {
                    None => {
                        ui.weak("Looking…");
                    }
                    Some(known) if known.is_empty() => {
                        ui.weak("The desktop lists no programs");
                    }
                    Some(known) => {
                        let names: Vec<&str> =
                            known.iter().map(|(_, name)| name.as_str()).collect();
                        if let Some(picked) = long_list::pick(ui, ("kinds programs", at), &names) {
                            *value = known[picked].0.clone();
                        }
                    }
                });
                menu.response
                    .on_hover_text("The programs this desktop has, to choose one from");
                // The file of a program says little: its name beside it.
                let called = (known.into_iter().flatten())
                    .find(|(id, _)| id == value.trim())
                    .map(|(_, name)| name.as_str());
                if let Some(called) = called {
                    ui.weak(called);
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Add a row").clicked() {
                state.kinds.openers.push(Rule::default());
            }
            ui.weak(match cfg!(target_os = "macos") {
                true => "A program is the name of an application, as in TextEdit.",
                false => "A program is a command, as in gimp or code --new-window.",
            });
        });
    }

    fn colors(&mut self, ui: &mut Ui, state: &mut AppState) {
        ui.label(
            "The name of a file that a row names is shown in the colour of that row, in \
             the lists of files. A named colour is the theme's own, and changes with the \
             theme.",
        );
        about_kinds(ui);
        let colors = theme::colors(ui.ctx());
        heading(ui, "Colour");
        rows(ui, "colours", &mut state.kinds.colors, |ui, at, value| {
            let tint = Tint::parse(value);
            let shown = tint.map(|tint| tint.shown(ui.visuals(), &colors));
            let chosen = match (tint, shown) {
                (Some(tint), Some(shown)) => RichText::new(tint.label()).color(shown),
                _ => RichText::new("Choose…"),
            };
            let combo = egui::ComboBox::from_id_salt(("kinds colour", at))
                .selected_text(chosen)
                .width(140.0)
                .show_ui(ui, |ui| {
                    for named in (0..NAMED.len()).map(Tint::Named) {
                        let label =
                            RichText::new(named.label()).color(named.shown(ui.visuals(), &colors));
                        if ui.selectable_label(tint == Some(named), label).clicked() {
                            *value = named.text();
                        }
                    }
                    let own = matches!(tint, Some(Tint::Own(_)));
                    if ui.selectable_label(own, "Own colour").clicked() && !own {
                        // It starts as the colour the row had.
                        let from = tint.map_or(ui.visuals().text_color(), |t| t.of_theme(&colors));
                        *value = Tint::Own(from).text();
                    }
                });
            // The colour is told with the row, for a screen reader.
            let named = format!(
                "Colour of row {}: {}",
                at + 1,
                tint.map_or("none", Tint::label)
            );
            (combo.response)
                .widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &named));
            if let Some(Tint::Own(mut color)) = tint {
                let button = ui.color_edit_button_srgba(&mut color);
                if button.changed() {
                    *value = Tint::Own(color.to_opaque()).text();
                }
                if shown != Some(color) {
                    ui.weak("made lighter or darker to be read").on_hover_text(
                        "The colour is too near the background of this theme, so names \
                             are shown in one that is nearer the colour of text.",
                    );
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Add a row").clicked() {
                state.kinds.colors.push(Rule::default());
            }
            let usual = ui.button("Add the usual colours").on_hover_text(
                "Adds rows for folders, pictures, sound and film, archives, documents and \
                 text, to change from there",
            );
            if usual.clicked() {
                let new: Vec<Rule> = (usual_colors().into_iter())
                    .filter(|rule| !state.kinds.colors.contains(rule))
                    .collect();
                state.kinds.colors.extend(new);
            }
        });
    }

    /// The box a name is tried in, and what the table of the tab says
    /// about it.
    fn tried(&mut self, ui: &mut Ui, state: &AppState) {
        ui.horizontal(|ui| {
            ui.label("Try a name:");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .desired_width(180.0)
                    .hint_text("holiday.jpg"),
            );
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Try a name"));
            let name = self.name.trim();
            if name.is_empty() {
                return;
            }
            let kinds = &state.kinds;
            match self.tab {
                Tab::Programs => {
                    let table = &*kinds.opener_table;
                    let types = kinds.types(table, &state.desktop, &state.wake);
                    match table.of_name(name, false, types) {
                        Some(found) => ui.label(format!(
                            "Row {} opens it with {}",
                            found.row + 1,
                            found.value
                        )),
                        None => ui.label("It is opened with the system's usual program"),
                    };
                }
                Tab::Colors => {
                    let tints = kinds.tints(ui, &state.desktop, &state.wake);
                    let found = (tints.types)
                        .and_then(|types| tints.table.of_name(name, false, types))
                        .map(|found| found.row);
                    match found.and_then(|row| Some((row, (*tints.colors.get(row)?)?))) {
                        Some((row, color)) => {
                            ui.label(format!("Row {} shows it like this:", row + 1));
                            ui.label(RichText::new(name).color(color));
                        }
                        None => {
                            ui.label("It is shown in the colour of text");
                        }
                    }
                }
            }
        });
    }
}

/// What a row can name files by, under the first words of a tab.
fn about_kinds(ui: &mut Ui) {
    ui.weak(
        "A row names files by a pattern (*.jpg), by the end of their names (jpg) or by \
         their type (image/*, text/plain, inode/directory for folders), with ; between \
         several. The first row that names a file counts: move a row by its grip.",
    );
    ui.add_space(4.0);
}

/// The line over the rows that says what each box is.
fn heading(ui: &mut Ui, value: &str) {
    ui.horizontal(|ui| {
        // As far in as the grip of a row.
        ui.add_space(14.0 + ui.spacing().item_spacing.x);
        let height = ui.text_style_height(&egui::TextStyle::Body);
        ui.add_sized(
            [KINDS_WIDTH, height],
            egui::Label::new(RichText::new("Files").strong()).halign(egui::Align::LEFT),
        );
        ui.label(RichText::new(value).strong());
    });
}

/// The rows of a table, each with its grip, the box for its kinds, what
/// `value` draws for its value, and a button that takes it away.
fn rows(
    ui: &mut Ui,
    salt: &str,
    rules: &mut Vec<Rule>,
    mut value: impl FnMut(&mut Ui, usize, &mut String),
) {
    if rules.is_empty() {
        ui.weak("No rows yet.");
        return;
    }
    let mut removed = None;
    let mut moved = None;
    egui::ScrollArea::vertical()
        .id_salt(("kinds rows", salt))
        .max_height(280.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let mut grips = grip::Rows::default();
            for (at, rule) in rules.iter_mut().enumerate() {
                let row = ui.horizontal(|ui| {
                    let id = egui::Id::unique(("kinds grip", salt, at));
                    grips.grip(ui, id, &format!("row {}", at + 1));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut rule.kinds)
                            .desired_width(KINDS_WIDTH)
                            .hint_text("*.jpg; image/*"),
                    );
                    let named = format!("Files of row {}", at + 1);
                    r.widget_info(move || {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, &named)
                    });
                    value(ui, at, &mut rule.value);
                    if ui.button("Remove").clicked() {
                        removed = Some(at);
                    }
                });
                grips.row(row.response.rect);
            }
            moved = grips.moved(ui);
        });
    if let Some(at) = removed {
        rules.remove(at);
    } else if let Some((from, to)) = moved {
        let rule = rules.remove(from);
        rules.insert(to, rule);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_written_as_a_name_of_the_theme_or_as_its_parts() {
        assert_eq!(Tint::parse(" Red "), Some(Tint::Named(0)));
        assert_eq!(Tint::parse("accent"), Some(Tint::Named(7)));
        let own = Tint::Own(Color32::from_rgb(0xe0, 0xa0, 0x40));
        assert_eq!(Tint::parse("#e0a040"), Some(own));
        assert_eq!(Tint::parse(&own.text()), Some(own));
        for at in 0..NAMED.len() {
            assert_eq!(Tint::parse(&Tint::Named(at).text()), Some(Tint::Named(at)));
        }
        assert_eq!(Tint::parse("gimp"), None);
        assert_eq!(Tint::parse("e0a040"), None);
    }

    #[test]
    fn every_colour_is_read_on_a_list_in_every_theme() {
        // A red, a blue and a yellow of a user's own beside the named.
        let own = [0xff0000, 0x0000aa, 0xffff00].map(|hex: u32| {
            Tint::Own(Color32::from_rgb(
                (hex >> 16) as u8,
                (hex >> 8) as u8,
                hex as u8,
            ))
        });
        let tints: Vec<Tint> = ((0..NAMED.len()).map(Tint::Named).chain(own)).collect();
        for spec in theme::builtins() {
            let (v, colors) = (spec.visuals(), spec.colors());
            for on in [v.panel_fill, v.faint_bg_color] {
                // As well as text is, where text itself is less than
                // well read.
                let least = theme::contrast(v.text_color(), on).min(4.5) - 0.01;
                for tint in &tints {
                    let shown = tint.shown(&v, &colors);
                    let name = &spec.name;
                    assert!(theme::contrast(shown, on) >= least, "{tint:?} in {name}");
                }
            }
        }
    }

    #[test]
    fn open_always_puts_a_row_for_the_end_of_the_name_first() {
        let mut kinds = Kinds::default();
        kinds.set(vec![Rule::new("image/*", "viewer")], Vec::new());
        kinds.always_open(Path::new("/home/anna/Beach.JPG"), " gimp ");
        kinds.always_open(Path::new("/home/anna/Makefile"), "kate");
        kinds.always_open(Path::new("/home/anna/other.jpg"), "krita");
        let rows: Vec<(&str, &str)> = (kinds.openers().iter())
            .map(|rule| (rule.kinds.as_str(), rule.value.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("*.jpg", "krita"),
                ("Makefile", "kate"),
                ("image/*", "viewer")
            ]
        );
        let types = Types::default();
        let found = kinds
            .opener_table()
            .of_name("x.jpg", false, &types)
            .map(|f| f.value.to_owned());
        assert_eq!(found.as_deref(), Some("krita"));
    }
}
