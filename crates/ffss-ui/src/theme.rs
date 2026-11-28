//! The colours the app is drawn with.
//!
//! A theme ([`ThemeSpec`]) is a name and one colour for each [`Slot`]: a
//! thing on screen that has a colour of its own, such as a pane's
//! background, a pressed button, the header of an input step or a keyword
//! in SQL. From a theme come egui's [`Visuals`] and the app's own
//! [`Colors`], and nothing else decides a colour.
//!
//! The app comes with the themes of [`builtins`]. The first two are
//! The app's own, inspired by Blender's default look: neutral greys, a muted
//! blue accent and small rounded corners. The others are well-known
//! colour schemes, each built from its published palette ([`Palette`]):
//! the scheme gives some twenty colours and [`Palette::theme`] gives each
//! slot one of them, darkened or lightened where text would be hard to
//! read otherwise. A user's own themes ([`Themes`]) start as a copy of
//! one of these and are saved with the app.
//!
//! A pane takes the colours of the theme in use from [`colors`], never a
//! literal.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use egui::{Color32, CornerRadius, Stroke, Visuals};
use serde::{Deserialize, Serialize};

/// What the saved state of versions before 0.47 called its theme. It is
/// still written, as the nearer of the two, so that an older the app that
/// opens the saved state starts dark or light as the user left it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    /// The built-in theme this was.
    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => DARK,
            Theme::Light => LIGHT,
        }
    }
}

/// The names of the app's own two themes.
pub const DARK: &str = "Dark";
pub const LIGHT: &str = "Light";

/// The colours the Graph offers for the lines of a tag, one after the
/// other: apart from each other and from the colours lines have without
/// a tag, in dark and in light. Any other colour can be chosen there.
pub const LINE_COLOURS: [[u8; 3]; 8] = [
    [0xd6, 0x45, 0x6b],
    [0x9b, 0x6b, 0xdf],
    [0x1f, 0xa8, 0xa8],
    [0xe0, 0x7b, 0x39],
    [0xc2, 0x4f, 0xc2],
    [0x8a, 0xa8, 0x2c],
    [0x5b, 0x8d, 0xef],
    [0xa0, 0x6a, 0x4a],
];

/// The marks drawn on a picture of the window for a report (`annotate.rs`).
/// They go into the picture, which is read outside the app, so they are the
/// same in every theme: a red that shows on dark and on light, and the
/// yellow of a highlighter.
pub const MARK_RED: Color32 = Color32::from_rgb(0xe5, 0x25, 0x2a);
pub const MARK_HIGHLIGHT: Color32 = Color32::from_rgb(0xff, 0xe1, 0x1a);

/// Declares [`Slot`]: for each group, its slots with the key a theme file
/// names them by and the label the Themes window shows.
macro_rules! slots {
    ($($group:literal { $($slot:ident $key:literal $label:literal,)* })*) => {
        /// One thing on screen that a theme gives a colour.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Slot {
            $($($slot,)*)*
        }

        impl Slot {
            /// Every slot, in the order the Themes window lists them.
            pub const ALL: &'static [Slot] = &[$($(Slot::$slot,)*)*];

            /// What a written theme calls the slot. Never change one:
            /// themes that users saved name their colours by it.
            pub fn key(self) -> &'static str {
                match self {
                    $($(Slot::$slot => $key,)*)*
                }
            }

            /// What the Themes window calls the slot.
            pub fn label(self) -> &'static str {
                match self {
                    $($(Slot::$slot => $label,)*)*
                }
            }

            /// The heading the Themes window lists the slot under.
            pub fn group(self) -> &'static str {
                match self {
                    $($(Slot::$slot => $group,)*)*
                }
            }
        }
    };
}

slots! {
    "Panes and windows" {
        Panel "panel" "Pane background",
        Window "window" "Window and menu background",
        Field "field" "Text box and table background",
        Stripe "stripe" "Every second row of a table",
        CodeBg "code_bg" "Behind code",
        WindowBorder "window_border" "Edge of a window",
        Separator "separator" "Lines between things",
        Text "text" "Text",
        WeakText "weak_text" "Weak text and hints",
    }
    "Buttons" {
        Button "button" "Button",
        ButtonBorder "button_border" "Edge of a button",
        ButtonText "button_text" "Text of a button",
        Control "control" "Checkbox, slider and scroll bar",
        ButtonHovered "button_hovered" "Button under the pointer",
        HoveredBorder "hovered_border" "Edge of a button under the pointer",
        HoveredText "hovered_text" "Text of a button under the pointer",
        ControlHovered "control_hovered" "Checkbox, slider and scroll bar under the pointer",
        Pressed "pressed" "Pressed button",
        PressedBorder "pressed_border" "Edge of a pressed button",
        PressedText "pressed_text" "Text of a pressed button, and strong text",
        Open "open" "Button of an open menu",
    }
    "Selection and signals" {
        Selection "selection" "Selected text and rows",
        SelectionText "selection_text" "Text of a selected row",
        Accent "accent" "Accent: what is picked, dragged or in focus",
        Link "link" "Link",
        Ok "ok" "A check that passed",
        Warn "warn" "Warning",
        Error "error" "Error",
    }
    "Designer" {
        HeaderText "header_text" "Text on step and table headers",
        StepInput "step_input" "Input step",
        StepOutput "step_output" "Output step",
        StepJoin "step_join" "Join step",
        StepRunJob "step_run_job" "Run job step",
        StepAi "step_ai" "Step that asks a model",
        StepOther "step_other" "Any other step",
        RunPassed "run_passed" "Wire the rows of a run have passed",
        RunRejected "run_rejected" "Wire of rows left out or rejected",
    }
    "Graph and tables" {
        TableHeader "table_header" "Header of a table in the Graph",
        KeyFileLink "key_file_link" "Key from a key file",
        ProjectLink "project_link" "Relation declared in the project",
        KeptLink "kept_link" "Line that a click keeps",
        Found "found" "Behind text that Find found",
        FoundInHeader "found_in_header" "The same in a table's header",
        FoundFrame "found_frame" "Around the place Find is at",
        KeptCell "kept_cell" "Highlighted cell of a table",
        SaidByKeyFile "said_by_key_file" "The words \"Key file\" over a description",
        SaidByDatabase "said_by_database" "The words \"Database comment\"",
    }
    "SQL" {
        SqlKeyword "sql_keyword" "Keyword",
        SqlFunction "sql_function" "Function",
        SqlString "sql_string" "Text in quotes",
        SqlNumber "sql_number" "Number",
        SqlComment "sql_comment" "Comment",
        SqlQuotedName "sql_quoted_name" "Quoted name",
        SqlParameter "sql_parameter" "Parameter",
        SqlOperator "sql_operator" "Operator",
        SqlName "sql_name" "Name",
    }
    "Notes" {
        NoteTag "note_tag" "Tag",
        NoteHighlight "note_highlight" "Behind highlighted text",
        NoteCode "note_code" "Code",
        NoteInfo "note_info" "Callout that informs",
        NoteGood "note_good" "Callout for a tip or a success",
        NoteWarn "note_warn" "Callout that warns or asks",
        NoteBad "note_bad" "Callout for a failure or a danger",
        NoteExample "note_example" "Callout with an example",
    }
    "Terminal" {
        TermBlack "term_black" "Black",
        TermRed "term_red" "Red",
        TermGreen "term_green" "Green",
        TermYellow "term_yellow" "Yellow",
        TermBlue "term_blue" "Blue",
        TermMagenta "term_magenta" "Magenta",
        TermCyan "term_cyan" "Cyan",
        TermWhite "term_white" "White",
        TermBrightBlack "term_bright_black" "Bright black",
        TermBrightRed "term_bright_red" "Bright red",
        TermBrightGreen "term_bright_green" "Bright green",
        TermBrightYellow "term_bright_yellow" "Bright yellow",
        TermBrightBlue "term_bright_blue" "Bright blue",
        TermBrightMagenta "term_bright_magenta" "Bright magenta",
        TermBrightCyan "term_bright_cyan" "Bright cyan",
        TermBrightWhite "term_bright_white" "Bright white",
    }
}

impl Slot {
    pub const COUNT: usize = Slot::ALL.len();

    /// The slot a written theme calls `key`.
    pub fn of_key(key: &str) -> Option<Slot> {
        Slot::ALL.iter().copied().find(|s| s.key() == key)
    }

    /// The headings of the Themes window, in order.
    pub fn groups() -> Vec<&'static str> {
        let mut groups: Vec<&'static str> = Vec::new();
        for s in Slot::ALL {
            if groups.last() != Some(&s.group()) {
                groups.push(s.group());
            }
        }
        groups
    }
}

/// A theme: its name, whether it is a dark one, and the colour of every
/// slot.
///
/// It is written as its name, `dark` and a map from each slot's key to
/// `#rrggbb`, or `#rrggbbaa` for a colour that is seen through. A slot
/// the written theme does not name, as one from before the slot existed
/// does not, takes the colour of the app's own dark or light theme, and a
/// key this version does not know is left out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct ThemeSpec {
    pub name: String,
    /// Dark themes get egui's dark shadows and cursor, light ones its
    /// light ones, and it says which of the app's two themes fills a slot
    /// that a written theme leaves out.
    pub dark: bool,
    colors: [Color32; Slot::COUNT],
}

/// A theme as it is saved, copied and pasted.
#[derive(Serialize, Deserialize)]
struct Written {
    name: String,
    #[serde(default)]
    dark: bool,
    #[serde(default)]
    colors: BTreeMap<String, String>,
}

impl From<Written> for ThemeSpec {
    fn from(w: Written) -> Self {
        let base = builtin(if w.dark { DARK } else { LIGHT });
        let mut spec = ThemeSpec {
            name: w.name,
            dark: w.dark,
            colors: base.colors,
        };
        for (key, hex) in &w.colors {
            if let (Some(slot), Some(color)) = (Slot::of_key(key), from_hex(hex)) {
                spec.set(slot, color);
            }
        }
        spec
    }
}

impl From<ThemeSpec> for Written {
    fn from(spec: ThemeSpec) -> Self {
        Written {
            colors: (Slot::ALL.iter())
                .map(|s| (s.key().to_owned(), to_hex(spec.get(*s))))
                .collect(),
            name: spec.name,
            dark: spec.dark,
        }
    }
}

/// `#rrggbb`, or `#rrggbbaa` for a colour that is seen through.
pub fn to_hex(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

/// The colour `#rrggbb` or `#rrggbbaa` says, with or without the `#`.
pub fn from_hex(text: &str) -> Option<Color32> {
    let hex = text.trim().trim_start_matches('#');
    if !hex.is_ascii() || (hex.len() != 6 && hex.len() != 8) {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let a = if hex.len() == 8 { part(6)? } else { 255 };
    Some(Color32::from_rgba_unmultiplied(
        part(0)?,
        part(2)?,
        part(4)?,
        a,
    ))
}

impl ThemeSpec {
    pub fn get(&self, slot: Slot) -> Color32 {
        self.colors[slot as usize]
    }

    pub fn set(&mut self, slot: Slot, color: Color32) {
        self.colors[slot as usize] = color;
    }

    /// The theme as text that [`ThemeSpec::from_text`] reads: what Copy
    /// in the Themes window puts on the clipboard.
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// A theme from the text of [`ThemeSpec::to_text`].
    pub fn from_text(text: &str) -> Result<ThemeSpec, String> {
        let spec: ThemeSpec = serde_json::from_str(text.trim()).map_err(|e| {
            format!("This is not a theme: {e}. Paste the text that Copy gave for a theme.")
        })?;
        if spec.name.trim().is_empty() {
            return Err("The theme has no name. Give it one after \"name\".".into());
        }
        Ok(spec)
    }

    /// egui's own colours, as this theme has them.
    pub fn visuals(&self) -> Visuals {
        let c = |slot| self.get(slot);
        let line = |slot| Stroke::new(1.0, c(slot));
        let mut v = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        v.panel_fill = c(Slot::Panel);
        v.window_fill = c(Slot::Window);
        v.extreme_bg_color = c(Slot::Field);
        v.faint_bg_color = c(Slot::Stripe);
        v.code_bg_color = c(Slot::CodeBg);
        v.window_stroke = line(Slot::WindowBorder);
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(4);
        v.selection.bg_fill = c(Slot::Selection);
        v.selection.stroke = line(Slot::SelectionText);
        v.hyperlink_color = c(Slot::Link);
        v.warn_fg_color = c(Slot::Warn);
        v.error_fg_color = c(Slot::Error);
        v.weak_text_color = Some(c(Slot::WeakText));

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = c(Slot::Panel);
        w.noninteractive.weak_bg_fill = c(Slot::Panel);
        w.noninteractive.bg_stroke = line(Slot::Separator);
        w.noninteractive.fg_stroke = line(Slot::Text);
        w.inactive.bg_fill = c(Slot::Control);
        w.inactive.weak_bg_fill = c(Slot::Button);
        w.inactive.bg_stroke = line(Slot::ButtonBorder);
        w.inactive.fg_stroke = line(Slot::ButtonText);
        w.hovered.bg_fill = c(Slot::ControlHovered);
        w.hovered.weak_bg_fill = c(Slot::ButtonHovered);
        w.hovered.bg_stroke = line(Slot::HoveredBorder);
        w.hovered.fg_stroke = line(Slot::HoveredText);
        // egui also uses the pressed text colour for strong text, so it
        // has to be readable on a pane as well as on a pressed button.
        w.active.bg_fill = c(Slot::Pressed);
        w.active.weak_bg_fill = c(Slot::Pressed);
        w.active.bg_stroke = line(Slot::PressedBorder);
        w.active.fg_stroke = line(Slot::PressedText);
        w.open.bg_fill = c(Slot::Open);
        w.open.weak_bg_fill = c(Slot::Open);
        w.open.bg_stroke = line(Slot::ButtonBorder);
        w.open.fg_stroke = line(Slot::ButtonText);
        let radius = CornerRadius::same(4);
        for s in [
            &mut w.noninteractive,
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
        ] {
            s.corner_radius = radius;
        }
        v
    }

    /// The colours the app paints with beyond egui's own.
    pub fn colors(&self) -> Colors {
        let c = |slot| self.get(slot);
        Colors {
            accent: c(Slot::Accent),
            ok: c(Slot::Ok),
            header_text: c(Slot::HeaderText),
            step_input: c(Slot::StepInput),
            step_output: c(Slot::StepOutput),
            step_join: c(Slot::StepJoin),
            step_run_job: c(Slot::StepRunJob),
            step_ai: c(Slot::StepAi),
            step_other: c(Slot::StepOther),
            run_passed: c(Slot::RunPassed),
            run_rejected: c(Slot::RunRejected),
            table_header: c(Slot::TableHeader),
            key_file_link: c(Slot::KeyFileLink),
            project_link: c(Slot::ProjectLink),
            kept_link: c(Slot::KeptLink),
            found: c(Slot::Found),
            found_in_header: c(Slot::FoundInHeader),
            found_frame: c(Slot::FoundFrame),
            kept_cell: c(Slot::KeptCell),
            said_by_key_file: c(Slot::SaidByKeyFile),
            said_by_database: c(Slot::SaidByDatabase),
            sql: SqlColors {
                keyword: c(Slot::SqlKeyword),
                function: c(Slot::SqlFunction),
                string: c(Slot::SqlString),
                number: c(Slot::SqlNumber),
                comment: c(Slot::SqlComment),
                quoted_name: c(Slot::SqlQuotedName),
                parameter: c(Slot::SqlParameter),
                operator: c(Slot::SqlOperator),
                name: c(Slot::SqlName),
            },
            notes: NoteColors {
                tag: c(Slot::NoteTag),
                highlight: c(Slot::NoteHighlight),
                code: c(Slot::NoteCode),
                info: c(Slot::NoteInfo),
                good: c(Slot::NoteGood),
                warn: c(Slot::NoteWarn),
                bad: c(Slot::NoteBad),
                example: c(Slot::NoteExample),
            },
            terminal: TERMINAL.map(c),
        }
    }
}

/// The colours the app paints with beyond egui's own [`Visuals`]: SQL
/// highlighting, step and table headers, and the links of the Graph. Every
/// colour that is not in `Visuals` belongs here, and has a [`Slot`].
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    /// What is picked, dragged or in focus; and a key of the database in
    /// the Graph.
    pub accent: Color32,
    /// A check that passed.
    pub ok: Color32,
    /// Text on the coloured headers of steps and tables.
    pub header_text: Color32,
    pub step_input: Color32,
    pub step_output: Color32,
    pub step_join: Color32,
    pub step_run_job: Color32,
    /// A step that asks a model: a purple darker than the icon's.
    pub step_ai: Color32,
    pub step_other: Color32,
    /// The part of a wire the rows of a run have passed.
    pub run_passed: Color32,
    /// The same for rows a step left out or an output rejected.
    pub run_rejected: Color32,
    /// The header of a table in the Graph.
    pub table_header: Color32,
    /// A key that comes from a key file.
    pub key_file_link: Color32,
    /// A relation declared in the project.
    pub project_link: Color32,
    /// The line of the Graph that a click keeps: an amber brighter than
    /// a project's relation, to tell the two apart.
    pub kept_link: Color32,
    /// Behind text that Find found in the Graph: in a column's name, and
    /// in a table's header.
    pub found: Color32,
    pub found_in_header: Color32,
    /// Around the place Find is at.
    pub found_frame: Color32,
    /// Behind a cell of a table that stays highlighted: see through, so
    /// that the stripes of a table and the cells picked show under it.
    pub kept_cell: Color32,
    /// The words "Key file" and "Database comment" over a description in
    /// the Graph's popup: the colours of their lines, as text.
    pub said_by_key_file: Color32,
    pub said_by_database: Color32,
    pub sql: SqlColors,
    pub notes: NoteColors,
    /// The sixteen colours a program in a terminal names: black, red,
    /// green, yellow, blue, magenta, cyan and white, then the bright
    /// ones. Text that names none has the colour of text, on the
    /// background of a text box.
    pub terminal: [Color32; 16],
}

/// The slots of [`Colors::terminal`], in its order.
const TERMINAL: [Slot; 16] = [
    Slot::TermBlack,
    Slot::TermRed,
    Slot::TermGreen,
    Slot::TermYellow,
    Slot::TermBlue,
    Slot::TermMagenta,
    Slot::TermCyan,
    Slot::TermWhite,
    Slot::TermBrightBlack,
    Slot::TermBrightRed,
    Slot::TermBrightGreen,
    Slot::TermBrightYellow,
    Slot::TermBrightBlue,
    Slot::TermBrightMagenta,
    Slot::TermBrightCyan,
    Slot::TermBrightWhite,
];

/// Colours of a note's Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteColors {
    /// A `#tag`.
    pub tag: Color32,
    /// Behind `==highlighted==` text.
    pub highlight: Color32,
    /// Code in the source of a note.
    pub code: Color32,
    /// Callouts that inform, such as `[!note]`.
    pub info: Color32,
    /// Callouts for what is good to know or went well, such as `[!tip]`.
    pub good: Color32,
    /// Callouts that warn or ask.
    pub warn: Color32,
    /// Callouts for what failed or is dangerous.
    pub bad: Color32,
    pub example: Color32,
}

/// Colours of the parts of an SQL text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SqlColors {
    pub keyword: Color32,
    pub function: Color32,
    pub string: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub quoted_name: Color32,
    pub parameter: Color32,
    pub operator: Color32,
    pub name: Color32,
}

/// Where a window keeps the [`Colors`] of the theme it is drawn with.
fn colors_id() -> egui::Id {
    egui::Id::unique("ui::theme::colors")
}

/// Uses `theme` from now on, whatever the system's preference.
pub fn apply(ctx: &egui::Context, theme: &ThemeSpec) {
    let kind = match theme.dark {
        true => egui::Theme::Dark,
        false => egui::Theme::Light,
    };
    ctx.set_visuals_of(kind, theme.visuals());
    ctx.set_theme(kind);
    let colors = Arc::new(theme.colors());
    ctx.data_mut(|d| d.insert_temp(colors_id(), colors));
}

/// The colours of the theme in use. Take them once for a pane or a
/// picture, not once for each thing drawn.
pub fn colors(ctx: &egui::Context) -> Arc<Colors> {
    static OWN: LazyLock<[Arc<Colors>; 2]> =
        LazyLock::new(|| [DARK, LIGHT].map(|name| Arc::new(builtin(name).colors())));
    if let Some(colors) = ctx.data(|d| d.get_temp::<Arc<Colors>>(colors_id())) {
        return colors;
    }
    // No theme was applied, as in a test that only sets the visuals:
    // the app's own dark or light.
    OWN[usize::from(!ctx.global_style().visuals.dark_mode)].clone()
}

/// The visuals of the app's own dark theme.
pub fn dark() -> Visuals {
    builtin(DARK).visuals()
}

/// The visuals of the app's own light theme.
pub fn light() -> Visuals {
    builtin(LIGHT).visuals()
}

/// The themes the app comes with: the app's own dark and light first.
pub fn builtins() -> &'static [ThemeSpec] {
    static ALL: LazyLock<Vec<ThemeSpec>> = LazyLock::new(|| {
        let mut all = vec![own_dark(), own_light()];
        all.extend(PALETTES.iter().map(Palette::theme));
        all
    });
    &ALL
}

/// The built-in theme called `name`; the app's dark one for a name that none
/// has.
fn builtin(name: &str) -> &'static ThemeSpec {
    let all = builtins();
    all.iter().find(|t| t.name == name).unwrap_or(&all[0])
}

/// The themes a user can choose from, and the one chosen. Saved with the
/// app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Themes {
    /// The name of the theme in use. Empty in a saved state from before
    /// there were more than two.
    #[serde(default)]
    chosen: String,
    /// The user's own themes. None has the name of a built-in one or of
    /// another.
    #[serde(default)]
    custom: Vec<ThemeSpec>,
}

impl Themes {
    /// What a saved state holds: `was` is the theme of a state from
    /// before there were more than two.
    pub fn restored(mut self, was: Theme) -> Themes {
        // A file edited by hand can name a theme twice.
        let mut kept: Vec<ThemeSpec> = Vec::new();
        for mut theme in std::mem::take(&mut self.custom) {
            theme.name = free_name(&theme.name, |n| kept.iter().any(|t| t.name == n));
            kept.push(theme);
        }
        self.custom = kept;
        if self.chosen.is_empty() || self.find(&self.chosen).is_none() {
            self.chosen = was.name().to_owned();
        }
        self
    }

    /// The name of the theme in use.
    pub fn chosen(&self) -> &str {
        match self.find(&self.chosen) {
            Some(theme) => &theme.name,
            None => DARK,
        }
    }

    /// The theme in use.
    pub fn current(&self) -> &ThemeSpec {
        self.find(&self.chosen).unwrap_or_else(|| builtin(DARK))
    }

    /// Dark or light, for a the app from before there were more.
    pub fn kind(&self) -> Theme {
        match self.current().dark {
            true => Theme::Dark,
            false => Theme::Light,
        }
    }

    pub fn custom(&self) -> &[ThemeSpec] {
        &self.custom
    }

    /// Whether `name` is one of the user's own themes, which can be
    /// changed and removed.
    pub fn is_custom(&self, name: &str) -> bool {
        self.custom.iter().any(|t| t.name == name)
    }

    fn find(&self, name: &str) -> Option<&ThemeSpec> {
        (self.custom.iter())
            .chain(builtins())
            .find(|t| t.name == name)
    }

    /// Uses the theme called `name` from now on. False when there is
    /// none.
    pub fn choose(&mut self, name: &str) -> bool {
        let found = self.find(name).is_some();
        if found {
            self.chosen = name.to_owned();
        }
        found
    }

    /// `wanted`, or `wanted 2` and so on while a theme has that name.
    fn free(&self, wanted: &str) -> String {
        free_name(wanted, |n| self.find(n).is_some())
    }

    /// Adds `theme` to the user's own under a name no theme has yet, and
    /// uses it. Gives the name it got.
    pub fn add(&mut self, mut theme: ThemeSpec) -> String {
        theme.name = self.free(theme.name.trim());
        self.chosen = theme.name.clone();
        self.custom.push(theme);
        self.chosen.clone()
    }

    /// A copy of the theme in use among the user's own, which is used
    /// from now on. Gives its name.
    pub fn duplicate(&mut self) -> String {
        let mut copy = self.current().clone();
        copy.name = format!("{} copy", copy.name);
        self.add(copy)
    }

    /// The theme in use, to change it. A built-in theme stays as it is:
    /// a copy of it is made and used first.
    pub fn edit(&mut self) -> &mut ThemeSpec {
        if !self.is_custom(self.chosen()) {
            let mut copy = self.current().clone();
            copy.name = format!("My {}", copy.name);
            self.add(copy);
        }
        let chosen = self.chosen.clone();
        (self.custom.iter_mut())
            .find(|t| t.name == chosen)
            .expect("the theme in use is one of the user's own")
    }

    /// Calls the theme in use `name`, if it is one of the user's own and
    /// no other theme has the name. Says why not otherwise.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        let chosen = self.chosen().to_owned();
        if name == chosen {
            return Ok(());
        }
        if name.is_empty() {
            return Err("A theme needs a name.".into());
        }
        if self.find(name).is_some() {
            return Err(format!(
                "There is a theme called \"{name}\" already. Choose another name."
            ));
        }
        match self.custom.iter_mut().find(|t| t.name == chosen) {
            Some(theme) => {
                theme.name = name.to_owned();
                self.chosen = name.to_owned();
                Ok(())
            }
            None => Err(format!(
                "\"{chosen}\" comes with the app and keeps its name. Duplicate it to have one of your own."
            )),
        }
    }

    /// Removes the theme in use, if it is one of the user's own, and
    /// gives it back; the app's dark or light one is used then, whichever
    /// is nearer.
    pub fn remove(&mut self) -> Option<ThemeSpec> {
        let chosen = self.chosen().to_owned();
        let at = self.custom.iter().position(|t| t.name == chosen)?;
        let gone = self.custom.remove(at);
        self.chosen = if gone.dark { DARK } else { LIGHT }.to_owned();
        Some(gone)
    }
}

/// `wanted`, or `wanted 2` and so on while `taken` says the name is in
/// use. A name that is empty becomes "Theme".
fn free_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    let wanted = match wanted.trim() {
        "" => "Theme",
        name => name,
    };
    if !taken(wanted) {
        return wanted.to_owned();
    }
    (2..)
        .map(|n| format!("{wanted} {n}"))
        .find(|name| !taken(name))
        .expect("some number is free")
}

const fn grey(v: u8) -> Color32 {
    Color32::from_rgb(v, v, v)
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// A theme from a colour for every slot. A slot left out is a mistake
/// that the tests catch.
fn theme(name: &str, dark: bool, colors: &[(Slot, Color32)]) -> ThemeSpec {
    let mut spec = ThemeSpec {
        name: name.to_owned(),
        dark,
        colors: [MISSING; Slot::COUNT],
    };
    for (slot, color) in colors {
        spec.set(*slot, *color);
    }
    spec
}

/// What a slot holds that a built-in theme forgot: nothing a theme would
/// choose, so a test can tell.
const MISSING: Color32 = Color32::from_rgba_premultiplied(1, 2, 3, 4);

const ACCENT: Color32 = rgb(0x4772b3);

/// The app's own dark theme.
fn own_dark() -> ThemeSpec {
    use Slot::*;
    let text = grey(0xcc);
    theme(
        DARK,
        true,
        &[
            (Panel, grey(0x30)),
            (Window, grey(0x30)),
            (Field, grey(0x1d)),
            (Stripe, grey(0x2b)),
            (CodeBg, grey(0x24)),
            (WindowBorder, grey(0x1a)),
            (Separator, grey(0x24)),
            (Text, text),
            (WeakText, text.gamma_multiply(0.6)),
            (Button, grey(0x48)),
            (ButtonBorder, grey(0x3d)),
            (ButtonText, grey(0xe6)),
            (Control, grey(0x54)),
            (ButtonHovered, grey(0x5a)),
            (HoveredBorder, grey(0x75)),
            (HoveredText, Color32::WHITE),
            (ControlHovered, grey(0x65)),
            (Pressed, ACCENT),
            (PressedBorder, ACCENT),
            (PressedText, Color32::WHITE),
            (Open, grey(0x3d)),
            (Selection, ACCENT),
            (SelectionText, Color32::WHITE),
            (Accent, ACCENT),
            (Link, rgb(0x719ce0)),
            (Ok, rgb(0x6cc06c)),
            (Warn, rgb(0xe0a040)),
            (Error, rgb(0xe05a50)),
            // Headers are the same in the app's two themes: white text on
            // a saturated fill reads well on either background.
            (HeaderText, Color32::WHITE),
            (StepInput, rgb(0x3b6e4b)),
            (StepOutput, rgb(0x8f5a2a)),
            (StepJoin, rgb(0x5d4f92)),
            (StepRunJob, rgb(0x2a6a8f)),
            (StepAi, rgb(0x4c2491)),
            (StepOther, rgb(0x46505e)),
            (RunPassed, rgb(0x5cc86c)),
            (RunRejected, rgb(0xe0a040)),
            (TableHeader, rgb(0x3a557a)),
            (KeyFileLink, rgb(0x3e9e6a)),
            (ProjectLink, rgb(0xc08430)),
            (KeptLink, rgb(0xffb300)),
            (Found, rgb(0x6b5a12)),
            (FoundInHeader, rgb(0x8a6d0a)),
            (FoundFrame, rgb(0xf0c840)),
            (
                KeptCell,
                Color32::from_rgba_unmultiplied(0xff, 0xe6, 0x1a, 0x50),
            ),
            (SaidByKeyFile, rgb(0x5cc08a)),
            (SaidByDatabase, rgb(0x7fa8e8)),
            (SqlKeyword, rgb(0x82aaff)),
            (SqlFunction, rgb(0xd7a6f0)),
            (SqlString, rgb(0xa6d189)),
            (SqlNumber, rgb(0xef9f76)),
            (SqlComment, rgb(0x858a93)),
            (SqlQuotedName, rgb(0x81c8be)),
            (SqlParameter, rgb(0xe5c890)),
            (SqlOperator, rgb(0x99d1db)),
            (SqlName, rgb(0xe0e0e0)),
            (NoteTag, rgb(0xd7a6f0)),
            (NoteHighlight, rgb(0x6b5a12)),
            (NoteCode, rgb(0xa6d189)),
            (NoteInfo, rgb(0x719ce0)),
            (NoteGood, rgb(0x5cc0a0)),
            (NoteWarn, rgb(0xe0a040)),
            (NoteBad, rgb(0xe05a50)),
            (NoteExample, rgb(0xb090e8)),
            // In a terminal: black can be told from the ground, as
            // programs draw with it.
            (TermBlack, rgb(0x3a3a3a)),
            (TermRed, rgb(0xe05a50)),
            (TermGreen, rgb(0x6cc06c)),
            (TermYellow, rgb(0xe0a040)),
            (TermBlue, rgb(0x719ce0)),
            (TermMagenta, rgb(0xb090e8)),
            (TermCyan, rgb(0x5cc0c0)),
            (TermWhite, rgb(0xcccccc)),
            (TermBrightBlack, rgb(0x767676)),
            (TermBrightRed, rgb(0xf0776c)),
            (TermBrightGreen, rgb(0x8cd88c)),
            (TermBrightYellow, rgb(0xf0c060)),
            (TermBrightBlue, rgb(0x8fb4f0)),
            (TermBrightMagenta, rgb(0xc8aef5)),
            (TermBrightCyan, rgb(0x7fd8d8)),
            (TermBrightWhite, Color32::WHITE),
        ],
    )
}

/// The app's own light theme: the same layout of greys as the dark one,
/// inverted, with the same accent.
fn own_light() -> ThemeSpec {
    use Slot::*;
    let text = grey(0x2a);
    // Strong text has the colour of a pressed button's text, so that is
    // dark here, on a lighter accent.
    let pressed = rgb(0x9cb8e4);
    let mut spec = own_dark();
    spec.name = LIGHT.to_owned();
    spec.dark = false;
    for (slot, color) in [
        (Panel, grey(0xdc)),
        (Window, grey(0xe4)),
        (Field, grey(0xf6)),
        (Stripe, grey(0xe6)),
        (CodeBg, grey(0xd0)),
        (WindowBorder, grey(0xa8)),
        (Separator, grey(0xc0)),
        (Text, text),
        (WeakText, text.gamma_multiply(0.6)),
        (Button, grey(0xcc)),
        (ButtonBorder, grey(0xb0)),
        (ButtonText, grey(0x18)),
        (Control, grey(0xc4)),
        (ButtonHovered, grey(0xbe)),
        (HoveredBorder, grey(0x90)),
        (HoveredText, Color32::BLACK),
        (ControlHovered, grey(0xb4)),
        (Pressed, pressed),
        (PressedBorder, ACCENT),
        (PressedText, Color32::BLACK),
        (Open, grey(0xcc)),
        (Selection, rgb(0xa9c3ea)),
        (SelectionText, rgb(0x123466)),
        (Link, rgb(0x2a5aa8)),
        (Ok, rgb(0x2a802a)),
        (Warn, rgb(0x9a5c00)),
        (Error, rgb(0xb82c22)),
        (RunPassed, rgb(0x1f9a3a)),
        (RunRejected, rgb(0xc07810)),
        (KeptLink, rgb(0xe88e00)),
        (Found, rgb(0xf5e070)),
        (FoundFrame, rgb(0xb07800)),
        (
            KeptCell,
            Color32::from_rgba_premultiplied(0x9c, 0x86, 0x10, 0x9c),
        ),
        (SaidByKeyFile, rgb(0x1f7a4a)),
        (SaidByDatabase, rgb(0x2f5ca0)),
        (SqlKeyword, rgb(0x1e4fb8)),
        (SqlFunction, rgb(0x8839a8)),
        (SqlString, rgb(0x408020)),
        (SqlNumber, rgb(0xb05010)),
        (SqlComment, rgb(0x808080)),
        (SqlQuotedName, rgb(0x177e89)),
        (SqlParameter, rgb(0x8a6a10)),
        (SqlOperator, rgb(0x306070)),
        (SqlName, rgb(0x202020)),
        (NoteTag, rgb(0x8839a8)),
        (NoteHighlight, rgb(0xf5e070)),
        (NoteCode, rgb(0x408020)),
        (NoteInfo, rgb(0x2a5aa8)),
        (NoteGood, rgb(0x127a60)),
        (NoteWarn, rgb(0x9a5c00)),
        (NoteBad, rgb(0xb82c22)),
        (NoteExample, rgb(0x6a40b8)),
        (TermBlack, rgb(0x2a2a2a)),
        (TermRed, rgb(0xb82c22)),
        (TermGreen, rgb(0x2a802a)),
        (TermYellow, rgb(0x9a5c00)),
        (TermBlue, rgb(0x2a5aa8)),
        (TermMagenta, rgb(0x6a40b8)),
        (TermCyan, rgb(0x177e89)),
        (TermWhite, rgb(0xa8a8a8)),
        (TermBrightBlack, rgb(0x666666)),
        (TermBrightRed, rgb(0xd0453a)),
        (TermBrightGreen, rgb(0x3a9a3a)),
        (TermBrightYellow, rgb(0xb87400)),
        (TermBrightBlue, rgb(0x3f74c8)),
        (TermBrightMagenta, rgb(0x8458d0)),
        (TermBrightCyan, rgb(0x2298a4)),
        (TermBrightWhite, rgb(0xd8d8d8)),
    ] {
        spec.set(slot, color);
    }
    spec
}

/// The colours a published colour scheme gives, from which
/// [`Palette::theme`] makes a theme.
struct Palette {
    name: &'static str,
    dark: bool,
    /// Behind a pane, behind a window or a menu, and behind a text box
    /// or a table.
    panel: u32,
    window: u32,
    field: u32,
    /// A button, a button under the pointer, and a step darker or
    /// lighter than that for edges.
    button: u32,
    hovered: u32,
    edge: u32,
    text: u32,
    /// Comments and hints.
    muted: u32,
    accent: u32,
    red: u32,
    orange: u32,
    yellow: u32,
    green: u32,
    cyan: u32,
    blue: u32,
    purple: u32,
    /// Text, and the header of a table, where the scheme is known for
    /// another choice than [`Palette::theme`] makes, such as Dracula's
    /// pink keywords. These are kept readable in the same way.
    with: &'static [(Slot, u32)],
}

/// The parts `a` and `b` are made of, `t` of the way from `a` to `b`.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgb(part(a.r(), b.r()), part(a.g(), b.g()), part(a.b(), b.b()))
}

/// How light a colour looks, from 0 for black to 1 for white (the
/// relative luminance of WCAG 2).
fn luminance(c: Color32) -> f32 {
    let part = |v: u8| {
        let v = f32::from(v) / 255.0;
        match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
}

/// How well `a` shows on `b`, from 1 for the same colour to 21 for black
/// on white (the contrast ratio of WCAG 2).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color`, moved towards `to` as far as it takes to show on each of
/// `on` with a contrast of `least`.
fn shown_on(color: Color32, on: &[Color32], least: f32, to: Color32) -> Color32 {
    (0..=20)
        .map(|step| mix(color, to, step as f32 / 20.0))
        .find(|c| on.iter().all(|on| contrast(*c, *on) >= least))
        .unwrap_or(to)
}

impl Palette {
    /// The theme of the scheme: each slot gets the colour of the palette
    /// that has its meaning. Text and lines are moved towards the text
    /// colour where they would be hard to see, and fills that carry text
    /// away from it, so a scheme with pale colours stays readable.
    fn theme(&self) -> ThemeSpec {
        use Slot::*;
        let (panel, window, field) = (rgb(self.panel), rgb(self.window), rgb(self.field));
        let (button, hovered, edge) = (rgb(self.button), rgb(self.hovered), rgb(self.edge));
        let text = rgb(self.text);
        let end = match self.dark {
            true => Color32::WHITE,
            false => Color32::BLACK,
        };
        let strong = mix(text, end, 0.6);
        // What text is written on: a pane, a window and a text box.
        let grounds = [panel, window, field];
        let fg = |c: u32| shown_on(rgb(c), &grounds, 3.2, strong);
        let line = |c: u32| shown_on(rgb(c), &grounds, 2.2, strong);
        // A fill that carries the white text of a header.
        let header = |c: Color32| shown_on(c, &[Color32::WHITE], 4.5, Color32::BLACK);
        // A pressed button and a selected row carry strong text.
        let pressed = shown_on(rgb(self.accent), &[strong], 4.5, panel);
        // A selected row is the accent itself with white text where that
        // can be read, as the schemes with a strong accent have it.
        let accent = rgb(self.accent);
        let (selection, selection_text) = match contrast(accent, Color32::WHITE) >= 3.5 {
            true => (accent, Color32::WHITE),
            false => (pressed, strong),
        };
        // Behind text that was found: as yellow as the text on it allows.
        let found = shown_on(mix(panel, rgb(self.yellow), 0.35), &[text], 4.2, panel);
        let kept_cell = {
            let [r, g, b, _] = rgb(self.yellow).to_array();
            Color32::from_rgba_unmultiplied(r, g, b, if self.dark { 0x50 } else { 0x70 })
        };
        // The colours of a terminal. Black and white are the two ends
        // between the ground and the text, the dark one first, and the
        // bright colours are a step nearer to strong text.
        let bright = |c: u32| mix(fg(c), strong, 0.25);
        let (dark_end, light_end, bright_end) = match self.dark {
            true => (mix(field, text, 0.2), text, strong),
            false => (text, mix(field, text, 0.3), mix(field, text, 0.12)),
        };
        let mut spec = theme(
            self.name,
            self.dark,
            &[
                (Panel, panel),
                (Window, window),
                (Field, field),
                (Stripe, mix(panel, field, 0.3)),
                (CodeBg, mix(panel, field, 0.65)),
                (
                    WindowBorder,
                    match self.dark {
                        true => mix(field, Color32::BLACK, 0.4),
                        false => mix(edge, text, 0.2),
                    },
                ),
                (Separator, mix(panel, edge, 0.5)),
                (Text, text),
                (WeakText, shown_on(rgb(self.muted), &grounds, 3.0, text)),
                (Button, button),
                (ButtonBorder, mix(button, edge, 0.4)),
                (ButtonText, mix(text, strong, 0.5)),
                (Control, mix(button, hovered, 0.6)),
                (ButtonHovered, hovered),
                (HoveredBorder, mix(edge, text, 0.25)),
                (HoveredText, strong),
                (ControlHovered, mix(hovered, edge, 0.5)),
                (Pressed, pressed),
                (PressedBorder, rgb(self.accent)),
                (PressedText, strong),
                (Open, mix(panel, button, 0.6)),
                (Selection, selection),
                (SelectionText, selection_text),
                (Accent, line(self.accent)),
                (Link, fg(self.blue)),
                (Ok, fg(self.green)),
                (Warn, fg(self.yellow)),
                (Error, fg(self.red)),
                (HeaderText, Color32::WHITE),
                (StepInput, header(rgb(self.green))),
                (StepOutput, header(rgb(self.orange))),
                (StepJoin, header(rgb(self.purple))),
                (StepRunJob, header(rgb(self.cyan))),
                (StepAi, header(mix(rgb(self.purple), Color32::BLACK, 0.35))),
                (StepOther, header(mix(edge, panel, 0.3))),
                (RunPassed, line(self.green)),
                (RunRejected, line(self.orange)),
                (TableHeader, header(rgb(self.blue))),
                (KeyFileLink, line(self.green)),
                (ProjectLink, line(self.orange)),
                (KeptLink, line(self.yellow)),
                (Found, found),
                (FoundInHeader, header(rgb(self.yellow))),
                (FoundFrame, line(self.yellow)),
                (KeptCell, kept_cell),
                (SaidByKeyFile, fg(self.green)),
                (SaidByDatabase, fg(self.blue)),
                (SqlKeyword, fg(self.blue)),
                (SqlFunction, fg(self.purple)),
                (SqlString, fg(self.green)),
                (SqlNumber, fg(self.orange)),
                (SqlComment, shown_on(rgb(self.muted), &[field], 2.6, text)),
                (SqlQuotedName, fg(self.cyan)),
                (SqlParameter, fg(self.yellow)),
                (
                    SqlOperator,
                    shown_on(mix(rgb(self.cyan), text, 0.5), &grounds, 3.2, strong),
                ),
                (SqlName, text),
                (NoteTag, fg(self.purple)),
                (NoteHighlight, found),
                (NoteCode, fg(self.green)),
                (NoteInfo, fg(self.blue)),
                (NoteGood, fg(self.green)),
                (NoteWarn, fg(self.yellow)),
                (NoteBad, fg(self.red)),
                (NoteExample, fg(self.purple)),
                (TermBlack, dark_end),
                (TermRed, fg(self.red)),
                (TermGreen, fg(self.green)),
                (TermYellow, fg(self.yellow)),
                (TermBlue, fg(self.blue)),
                (TermMagenta, fg(self.purple)),
                (TermCyan, fg(self.cyan)),
                (TermWhite, light_end),
                (
                    TermBrightBlack,
                    shown_on(rgb(self.muted), &[field], 2.6, text),
                ),
                (TermBrightRed, bright(self.red)),
                (TermBrightGreen, bright(self.green)),
                (TermBrightYellow, bright(self.yellow)),
                (TermBrightBlue, bright(self.blue)),
                (TermBrightMagenta, bright(self.purple)),
                (TermBrightCyan, bright(self.cyan)),
                (TermBrightWhite, bright_end),
            ],
        );
        for (slot, color) in self.with {
            let color = match slot {
                TableHeader => header(rgb(*color)),
                _ => fg(*color),
            };
            spec.set(*slot, color);
        }
        spec
    }
}

/// The colour schemes the app comes with beside its own. The colours are the
/// ones each scheme publishes under these names.
const PALETTES: &[Palette] = &[
    Palette {
        name: "Nord",
        dark: true,
        panel: 0x2e3440,
        window: 0x3b4252,
        field: 0x272c36,
        button: 0x434c5e,
        hovered: 0x4c566a,
        edge: 0x616e88,
        text: 0xd8dee9,
        muted: 0x7b88a1,
        accent: 0x88c0d0,
        red: 0xbf616a,
        orange: 0xd08770,
        yellow: 0xebcb8b,
        green: 0xa3be8c,
        cyan: 0x8fbcbb,
        blue: 0x81a1c1,
        purple: 0xb48ead,
        with: &[(Slot::TableHeader, 0x5e81ac)],
    },
    Palette {
        name: "Dracula",
        dark: true,
        panel: 0x282a36,
        window: 0x2d2f3d,
        field: 0x21222c,
        button: 0x44475a,
        hovered: 0x545872,
        edge: 0x6272a4,
        text: 0xf8f8f2,
        muted: 0x6272a4,
        accent: 0xbd93f9,
        red: 0xff5555,
        orange: 0xffb86c,
        yellow: 0xf1fa8c,
        green: 0x50fa7b,
        cyan: 0x8be9fd,
        blue: 0x8be9fd,
        purple: 0xbd93f9,
        with: &[
            (Slot::SqlKeyword, 0xff79c6),
            (Slot::SqlFunction, 0x50fa7b),
            (Slot::SqlString, 0xf1fa8c),
            (Slot::SqlNumber, 0xbd93f9),
            (Slot::SqlParameter, 0xffb86c),
            (Slot::SqlOperator, 0xff79c6),
            (Slot::NoteTag, 0xff79c6),
            (Slot::TableHeader, 0x4f5d8f),
        ],
    },
    Palette {
        name: "Catppuccin Mocha",
        dark: true,
        panel: 0x1e1e2e,
        window: 0x181825,
        field: 0x11111b,
        button: 0x313244,
        hovered: 0x45475a,
        edge: 0x585b70,
        text: 0xcdd6f4,
        muted: 0x7f849c,
        accent: 0xcba6f7,
        red: 0xf38ba8,
        orange: 0xfab387,
        yellow: 0xf9e2af,
        green: 0xa6e3a1,
        cyan: 0x94e2d5,
        blue: 0x89b4fa,
        purple: 0xcba6f7,
        with: &[(Slot::SqlOperator, 0x89dceb), (Slot::NoteTag, 0xf5c2e7)],
    },
    Palette {
        name: "Catppuccin Latte",
        dark: false,
        panel: 0xe6e9ef,
        window: 0xeff1f5,
        field: 0xeff1f5,
        button: 0xccd0da,
        hovered: 0xbcc0cc,
        edge: 0xacb0be,
        text: 0x4c4f69,
        muted: 0x8c8fa1,
        accent: 0x8839ef,
        red: 0xd20f39,
        orange: 0xfe640b,
        yellow: 0xdf8e1d,
        green: 0x40a02b,
        cyan: 0x179299,
        blue: 0x1e66f5,
        purple: 0x8839ef,
        with: &[(Slot::SqlOperator, 0x04a5e5), (Slot::NoteTag, 0xea76cb)],
    },
    Palette {
        name: "Solarized Dark",
        dark: true,
        panel: 0x002b36,
        window: 0x073642,
        field: 0x00212b,
        button: 0x0d4654,
        hovered: 0x1a5565,
        edge: 0x586e75,
        text: 0x93a1a1,
        muted: 0x657b83,
        accent: 0x268bd2,
        red: 0xdc322f,
        orange: 0xcb4b16,
        yellow: 0xb58900,
        green: 0x859900,
        cyan: 0x2aa198,
        blue: 0x268bd2,
        purple: 0x6c71c4,
        with: &[(Slot::NoteTag, 0xd33682)],
    },
    Palette {
        name: "Solarized Light",
        dark: false,
        panel: 0xeee8d5,
        window: 0xfdf6e3,
        field: 0xfdf6e3,
        button: 0xddd6c1,
        hovered: 0xcdc7b2,
        edge: 0x93a1a1,
        text: 0x586e75,
        muted: 0x93a1a1,
        accent: 0x268bd2,
        red: 0xdc322f,
        orange: 0xcb4b16,
        yellow: 0xb58900,
        green: 0x859900,
        cyan: 0x2aa198,
        blue: 0x268bd2,
        purple: 0x6c71c4,
        with: &[(Slot::NoteTag, 0xd33682)],
    },
    Palette {
        name: "macOS Dark",
        dark: true,
        panel: 0x282828,
        window: 0x323232,
        field: 0x1e1e1e,
        button: 0x4a4a4c,
        hovered: 0x5c5c5e,
        edge: 0x6e6e73,
        text: 0xdfdfdf,
        muted: 0x98989d,
        accent: 0x0a84ff,
        red: 0xff453a,
        orange: 0xff9f0a,
        yellow: 0xffd60a,
        green: 0x32d74b,
        cyan: 0x64d2ff,
        blue: 0x0a84ff,
        purple: 0xbf5af2,
        with: &[(Slot::NoteTag, 0xff375f)],
    },
    Palette {
        name: "macOS Light",
        dark: false,
        panel: 0xececec,
        window: 0xf6f6f6,
        field: 0xffffff,
        button: 0xdcdcdc,
        hovered: 0xcfcfcf,
        edge: 0xb4b4b4,
        text: 0x262626,
        muted: 0x8e8e93,
        accent: 0x007aff,
        red: 0xff3b30,
        orange: 0xff9500,
        yellow: 0xffcc00,
        green: 0x28cd41,
        cyan: 0x32ade6,
        blue: 0x007aff,
        purple: 0xaf52de,
        with: &[(Slot::NoteTag, 0xff2d55)],
    },
    Palette {
        name: "Gruvbox Dark",
        dark: true,
        panel: 0x282828,
        window: 0x32302f,
        field: 0x1d2021,
        button: 0x3c3836,
        hovered: 0x504945,
        edge: 0x665c54,
        text: 0xebdbb2,
        muted: 0x928374,
        accent: 0xfe8019,
        red: 0xfb4934,
        orange: 0xfe8019,
        yellow: 0xfabd2f,
        green: 0xb8bb26,
        cyan: 0x8ec07c,
        blue: 0x83a598,
        purple: 0xd3869b,
        with: &[(Slot::SqlKeyword, 0xfb4934), (Slot::Link, 0x83a598)],
    },
    Palette {
        name: "Gruvbox Light",
        dark: false,
        panel: 0xf2e5bc,
        window: 0xfbf1c7,
        field: 0xf9f5d7,
        button: 0xebdbb2,
        hovered: 0xd5c4a1,
        edge: 0xbdae93,
        text: 0x3c3836,
        muted: 0x928374,
        accent: 0xaf3a03,
        red: 0x9d0006,
        orange: 0xaf3a03,
        yellow: 0xb57614,
        green: 0x79740e,
        cyan: 0x427b58,
        blue: 0x076678,
        purple: 0x8f3f71,
        with: &[(Slot::SqlKeyword, 0x9d0006)],
    },
    Palette {
        name: "Tokyo Night",
        dark: true,
        panel: 0x1a1b26,
        window: 0x1f2335,
        field: 0x16161e,
        button: 0x292e42,
        hovered: 0x3b4261,
        edge: 0x545c7e,
        text: 0xc0caf5,
        muted: 0x565f89,
        accent: 0x7aa2f7,
        red: 0xf7768e,
        orange: 0xff9e64,
        yellow: 0xe0af68,
        green: 0x9ece6a,
        cyan: 0x7dcfff,
        blue: 0x7aa2f7,
        purple: 0xbb9af7,
        with: &[(Slot::SqlKeyword, 0xbb9af7), (Slot::SqlFunction, 0x7aa2f7)],
    },
    Palette {
        name: "One Dark",
        dark: true,
        panel: 0x282c34,
        window: 0x2c313a,
        field: 0x21252b,
        button: 0x3a3f4b,
        hovered: 0x4b5263,
        edge: 0x5c6370,
        text: 0xabb2bf,
        muted: 0x5c6370,
        accent: 0x61afef,
        red: 0xe06c75,
        orange: 0xd19a66,
        yellow: 0xe5c07b,
        green: 0x98c379,
        cyan: 0x56b6c2,
        blue: 0x61afef,
        purple: 0xc678dd,
        with: &[(Slot::SqlKeyword, 0xc678dd), (Slot::SqlFunction, 0x61afef)],
    },
    Palette {
        name: "Monokai",
        dark: true,
        panel: 0x272822,
        window: 0x2d2e27,
        field: 0x1e1f1c,
        button: 0x3e3d32,
        hovered: 0x49483e,
        edge: 0x75715e,
        text: 0xf8f8f2,
        muted: 0x75715e,
        accent: 0xa6e22e,
        red: 0xf92672,
        orange: 0xfd971f,
        yellow: 0xe6db74,
        green: 0xa6e22e,
        cyan: 0x66d9ef,
        blue: 0x66d9ef,
        purple: 0xae81ff,
        with: &[
            (Slot::SqlKeyword, 0xf92672),
            (Slot::SqlFunction, 0xa6e22e),
            (Slot::SqlString, 0xe6db74),
            (Slot::SqlNumber, 0xae81ff),
            (Slot::SqlOperator, 0xf92672),
        ],
    },
    Palette {
        name: "GitHub Dark",
        dark: true,
        panel: 0x161b22,
        window: 0x1c2128,
        field: 0x0d1117,
        button: 0x21262d,
        hovered: 0x30363d,
        edge: 0x484f58,
        text: 0xc9d1d9,
        muted: 0x8b949e,
        accent: 0x58a6ff,
        red: 0xf85149,
        orange: 0xdb6d28,
        yellow: 0xd29922,
        green: 0x3fb950,
        cyan: 0x39c5cf,
        blue: 0x58a6ff,
        purple: 0xbc8cff,
        with: &[(Slot::SqlKeyword, 0xff7b72), (Slot::SqlString, 0xa5d6ff)],
    },
    Palette {
        name: "GitHub Light",
        dark: false,
        panel: 0xf6f8fa,
        window: 0xffffff,
        field: 0xffffff,
        button: 0xeaeef2,
        hovered: 0xd8dee4,
        edge: 0xafb8c1,
        text: 0x24292f,
        muted: 0x6e7781,
        accent: 0x0969da,
        red: 0xcf222e,
        orange: 0xbc4c00,
        yellow: 0x9a6700,
        green: 0x1a7f37,
        cyan: 0x1b7c83,
        blue: 0x0969da,
        purple: 0x8250df,
        with: &[(Slot::SqlKeyword, 0xcf222e), (Slot::SqlString, 0x0a3069)],
    },
    Palette {
        name: "Everforest",
        dark: true,
        panel: 0x2d353b,
        window: 0x343f44,
        field: 0x232a2e,
        button: 0x3d484d,
        hovered: 0x475258,
        edge: 0x7a8478,
        text: 0xd3c6aa,
        muted: 0x859289,
        accent: 0xa7c080,
        red: 0xe67e80,
        orange: 0xe69875,
        yellow: 0xdbbc7f,
        green: 0xa7c080,
        cyan: 0x83c092,
        blue: 0x7fbbb3,
        purple: 0xd699b6,
        with: &[(Slot::SqlKeyword, 0xe67e80)],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_gives_every_slot_a_colour() {
        for theme in builtins() {
            for slot in Slot::ALL {
                assert_ne!(theme.get(*slot), MISSING, "{}: {slot:?}", theme.name);
            }
        }
        // A dozen schemes beside the app's own two, each under its own name.
        assert!(builtins().len() >= 14);
        let mut names: Vec<&str> = builtins().iter().map(|t| t.name.as_str()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), builtins().len());
    }

    #[test]
    fn slots_have_keys_of_their_own() {
        let mut keys: Vec<&str> = Slot::ALL.iter().map(|s| s.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), Slot::COUNT);
        // The Themes window, and a test of it, tell the rows apart by
        // their labels.
        let mut labels: Vec<&str> = Slot::ALL.iter().map(|s| s.label()).collect();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), Slot::COUNT);
        for (i, slot) in Slot::ALL.iter().enumerate() {
            assert_eq!(*slot as usize, i);
            assert_eq!(Slot::of_key(slot.key()), Some(*slot));
        }
    }

    /// Text can be read in every theme the app comes with: on a pane, in
    /// a text box, on a button in each of its states, on a selected row
    /// and on the headers of steps and tables.
    #[test]
    fn built_in_themes_are_readable() {
        use Slot::*;
        for theme in builtins() {
            let c = |s| theme.get(s);
            let check = |text: Slot, on: Slot, least: f32| {
                let is = contrast(c(text), c(on));
                assert!(
                    is >= least,
                    "{}: {text:?} on {on:?} has a contrast of {is:.2}",
                    theme.name
                );
            };
            for on in [Panel, Window, Field, Stripe] {
                check(Text, on, 4.0);
                check(PressedText, on, 4.5);
                for text in [Link, Ok, Warn, Error] {
                    check(text, on, 3.0);
                }
            }
            check(ButtonText, Button, 4.0);
            check(HoveredText, ButtonHovered, 4.0);
            check(PressedText, Pressed, 3.0);
            check(SelectionText, Selection, 3.0);
            check(ButtonText, Open, 4.0);
            for header in [
                StepInput,
                StepOutput,
                StepJoin,
                StepRunJob,
                StepAi,
                StepOther,
                TableHeader,
                FoundInHeader,
            ] {
                check(HeaderText, header, 4.0);
            }
            for text in [
                SqlKeyword,
                SqlFunction,
                SqlString,
                SqlNumber,
                SqlQuotedName,
                SqlParameter,
                SqlOperator,
                SqlName,
            ] {
                check(text, Field, 3.0);
            }
            check(SqlComment, Field, 2.5);
            for text in [NoteTag, NoteCode, NoteInfo, NoteGood, NoteWarn, NoteBad] {
                check(text, Panel, 3.0);
                check(text, Field, 3.0);
            }
            // The colours of a terminal are text in a text box. Black
            // and white are the ends there, and one of them is near the
            // ground in any theme.
            for text in [
                TermRed,
                TermGreen,
                TermYellow,
                TermBlue,
                TermMagenta,
                TermCyan,
            ] {
                check(text, Field, 3.0);
            }
            for text in [
                TermBrightRed,
                TermBrightGreen,
                TermBrightYellow,
                TermBrightBlue,
                TermBrightMagenta,
                TermBrightCyan,
            ] {
                check(text, Field, 3.0);
            }
            check(TermBrightBlack, Field, 2.5);
            check(Text, Found, 4.0);
            for line in [Accent, KeyFileLink, ProjectLink, KeptLink, FoundFrame] {
                check(line, Field, 2.0);
                check(line, Panel, 1.8);
            }
            // A dark theme is dark.
            assert_eq!(
                luminance(c(Panel)) < luminance(c(Text)),
                theme.dark,
                "{}",
                theme.name
            );
        }
    }

    #[test]
    fn a_theme_is_written_and_read_back_the_same() {
        for theme in builtins() {
            let back = ThemeSpec::from_text(&theme.to_text()).unwrap();
            assert_eq!(back.name, theme.name);
            assert_eq!(back.dark, theme.dark);
            for slot in Slot::ALL {
                // A colour that is seen through is written without its
                // alpha multiplied in, which rounds.
                let (a, b) = (back.get(*slot).to_array(), theme.get(*slot).to_array());
                assert!(
                    (0..4).all(|i| a[i].abs_diff(b[i]) <= 3),
                    "{}: {slot:?} {a:?} {b:?}",
                    theme.name
                );
            }
        }
    }

    #[test]
    fn a_written_theme_may_leave_slots_out_and_name_unknown_ones() {
        let text = r##"{"name": "Mine", "colors": {"panel": "#ffeedd", "kept_cell": "10203040",
                       "from_a_later_version": "#000000", "text": "no colour"}}"##;
        let theme = ThemeSpec::from_text(text).unwrap();
        assert!(!theme.dark);
        assert_eq!(theme.get(Slot::Panel), rgb(0xffeedd));
        assert_eq!(
            theme.get(Slot::KeptCell),
            Color32::from_rgba_unmultiplied(0x10, 0x20, 0x30, 0x40)
        );
        let light = builtin(LIGHT);
        assert_eq!(theme.get(Slot::Text), light.get(Slot::Text));
        assert_eq!(theme.get(Slot::Button), light.get(Slot::Button));

        let e = ThemeSpec::from_text("SELECT 1").unwrap_err();
        assert!(e.starts_with("This is not a theme"), "{e}");
        let e = ThemeSpec::from_text(r#"{"name": " "}"#).unwrap_err();
        assert!(e.contains("no name"), "{e}");
    }

    #[test]
    fn hex_colours() {
        assert_eq!(to_hex(rgb(0x0a84ff)), "#0a84ff");
        assert_eq!(from_hex("#0A84FF"), Some(rgb(0x0a84ff)));
        assert_eq!(from_hex(" 0a84ff "), Some(rgb(0x0a84ff)));
        let seen_through = Color32::from_rgba_unmultiplied(255, 0, 0, 0x80);
        assert_eq!(to_hex(seen_through), "#ff000080");
        assert_eq!(from_hex("#ff000080"), Some(seen_through));
        for bad in ["", "#fff", "#12345", "#gg0000", "#1234567", "żółty!"] {
            assert_eq!(from_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn changing_a_built_in_theme_changes_a_copy() {
        let mut themes = Themes::default().restored(Theme::Light);
        assert_eq!(themes.chosen(), LIGHT);
        assert_eq!(themes.kind(), Theme::Light);
        assert!(themes.choose("Nord"));
        assert!(!themes.choose("No such theme"));
        assert_eq!(themes.chosen(), "Nord");

        themes.edit().set(Slot::Panel, Color32::RED);
        assert_eq!(themes.chosen(), "My Nord");
        assert!(themes.is_custom("My Nord"));
        assert_eq!(themes.current().get(Slot::Panel), Color32::RED);
        assert_ne!(builtin("Nord").get(Slot::Panel), Color32::RED);
        // A second change is to the same copy.
        themes.edit().set(Slot::Text, Color32::BLUE);
        assert_eq!(themes.custom().len(), 1);

        // Another copy of Nord gets a name of its own.
        themes.choose("Nord");
        themes.edit();
        assert_eq!(themes.chosen(), "My Nord 2");
        assert_eq!(themes.duplicate(), "My Nord 2 copy");
    }

    #[test]
    fn own_themes_are_renamed_and_removed_and_built_in_ones_are_not() {
        let mut themes = Themes::default().restored(Theme::Dark);
        assert!(
            themes
                .rename("Mine")
                .unwrap_err()
                .contains("keeps its name")
        );
        assert_eq!(themes.remove(), None);

        themes.choose("Solarized Light");
        themes.duplicate();
        assert!(themes.rename("Nord").unwrap_err().contains("already"));
        assert!(themes.rename("  ").unwrap_err().contains("needs a name"));
        themes.rename(" Paper ").unwrap();
        assert_eq!(themes.chosen(), "Paper");

        let gone = themes.remove().unwrap();
        assert_eq!(gone.name, "Paper");
        // What is left is the nearer of the app's own two.
        assert_eq!(themes.chosen(), LIGHT);
        assert!(themes.custom().is_empty());
    }

    #[test]
    fn a_saved_state_keeps_its_theme() {
        // From before there were more than two.
        let old = Themes::default().restored(Theme::Light);
        assert_eq!(old.chosen(), LIGHT);

        let mut themes = Themes::default().restored(Theme::Dark);
        themes.choose("Dracula");
        themes.edit().set(Slot::Accent, Color32::GREEN);
        let saved = serde_json::to_string(&themes).unwrap();
        let back: Themes = serde_json::from_str(&saved).unwrap();
        let back = back.restored(Theme::Dark);
        assert_eq!(back.chosen(), "My Dracula");
        assert_eq!(back.current().get(Slot::Accent), Color32::GREEN);

        // A theme that is gone, and two with one name.
        let odd =
            r#"{"chosen": "Gone", "custom": [{"name": "A"}, {"name": "A"}, {"name": "Nord"}]}"#;
        let odd: Themes = serde_json::from_str(odd).unwrap();
        let odd = odd.restored(Theme::Light);
        assert_eq!(odd.chosen(), LIGHT);
        let names: Vec<&str> = odd.custom().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["A", "A 2", "Nord"]);
    }

    /// The app's own two themes look as they did before a theme was a list
    /// of slots.
    #[test]
    fn own_themes_keep_their_colours() {
        let dark = dark();
        assert!(dark.dark_mode);
        assert_eq!(dark.panel_fill, grey(0x30));
        assert_eq!(dark.widgets.inactive.weak_bg_fill, grey(0x48));
        assert_eq!(dark.widgets.active.bg_fill, ACCENT);
        assert_eq!(dark.weak_text_color(), grey(0xcc).gamma_multiply(0.6));
        let light = light();
        assert!(!light.dark_mode);
        assert_eq!(light.extreme_bg_color, grey(0xf6));
        assert_eq!(light.selection.stroke.color, rgb(0x123466));
        let colors = builtin(LIGHT).colors();
        assert_eq!(colors.step_input, rgb(0x3b6e4b));
        assert_eq!(colors.sql.keyword, rgb(0x1e4fb8));
        assert_eq!(colors.accent, ACCENT);
    }
}
