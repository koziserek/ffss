//! The Themes window: choose the theme the app is drawn with, and make
//! themes of one's own.
//!
//! On the left are the themes: the ones the app comes with and the user's
//! own. In the middle is everything a theme gives a colour, each with its
//! colour as a button that changes it. On the right is a small picture of
//! The app made of those things, to see them together. A change shows at
//! once, in the whole app.
//!
//! A theme that comes with the app stays as it is: the first change to one
//! makes a copy among the user's own and changes that. A theme travels as
//! text: Copy puts the one in use on the clipboard, and Paste takes one
//! from text put in a box.

use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_extras::{Size, StripBuilder};

use crate::theme::{self, Slot, ThemeSpec, Themes};

#[derive(Default)]
pub struct ThemesWindow {
    pub open: bool,
    /// The name being typed for the theme in use, and the theme it is
    /// for.
    name: String,
    name_of: String,
    /// What the last thing done led to, such as a copy made, or why a
    /// name was not taken.
    note: Option<(String, bool)>,
    /// The text of a theme to add, while the box for it is open.
    paste: Option<String>,
    /// A theme just removed, for Undo.
    removed: Option<ThemeSpec>,
}

impl ThemesWindow {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.note = None;
        self.paste = None;
        self.removed = None;
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), false));
    }

    /// Draws the window. True when the theme in use changed, or is
    /// another one: the app has to be drawn with it.
    pub fn show(&mut self, ctx: &egui::Context, themes: &mut Themes) -> bool {
        if !self.open {
            return false;
        }
        let before = (themes.chosen().to_owned(), themes.current().clone());
        let mut open = true;
        let screen = ctx.content_rect();
        egui::Window::new("Themes")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([
                900.0_f32.min(screen.width() - 24.0),
                560.0_f32.min(screen.height() - 140.0),
            ])
            .min_size([420.0, 260.0])
            .pivot(Align2::CENTER_TOP)
            .default_pos(crate::widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                self.top(ui, themes);
                ui.separator();
                // A narrow window, as on a phone, has no room for the
                // picture.
                let picture = ui.available_width() >= 760.0;
                // The columns get the room the window has and claim no
                // more. A window that is resized keeps the size it was
                // given unless what is in it is wider, so a column a
                // fraction of a pixel too wide made it grow by that, and
                // again the next frame, and the next.
                let room = ui.available_rect_before_wrap();
                let mut columns = ui.new_child(egui::UiBuilder::new().max_rect(room));
                let mut strip = StripBuilder::new(&mut columns)
                    .size(Size::exact(170.0))
                    .size(Size::remainder().at_least(200.0));
                if picture {
                    strip = strip.size(Size::exact(300.0));
                }
                strip.horizontal(|mut strip| {
                    strip.cell(|ui| self.list(ui, themes));
                    strip.cell(|ui| self.slots(ui, themes));
                    if picture {
                        strip.cell(|ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("theme picture")
                                .auto_shrink(false)
                                .show(ui, |ui| {
                                    picture_of(ui, themes.current());
                                    if let Some(more) = APP_PICTURE.get() {
                                        ui.add_space(8.0);
                                        more(ui, themes.current());
                                    }
                                });
                        });
                    }
                });
                ui.allocate_rect(room, Sense::hover());
            });
        self.open = open;
        before.0 != themes.chosen() || before.1 != *themes.current()
    }

    /// The row over the lists: the name of the theme in use, and what
    /// can be done with it.
    fn top(&mut self, ui: &mut Ui, themes: &mut Themes) {
        let chosen = themes.chosen().to_owned();
        let own = themes.is_custom(&chosen);
        if self.name_of != chosen {
            self.name_of = chosen.clone();
            self.name = chosen.clone();
        }
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Theme name");
            let r = ui
                .add_enabled(
                    own,
                    egui::TextEdit::singleline(&mut self.name).desired_width(180.0),
                )
                .labelled_by(label.id);
            if !own {
                r.on_disabled_hover_text(
                    "This theme comes with the app and keeps its name. Change a colour, or \
                     duplicate it, to have one of your own.",
                );
            } else if r.lost_focus() && self.name.trim() != chosen {
                match themes.rename(&self.name) {
                    Ok(()) => self.note = None,
                    Err(e) => {
                        self.note = Some((e, true));
                        self.name = chosen.clone();
                    }
                }
            }

            let mut dark = themes.current().dark;
            if ui
                .checkbox(&mut dark, "Dark")
                .on_hover_text(
                    "Whether this is a dark theme: shadows and the text cursor are drawn for \
                     a dark or a light background",
                )
                .changed()
            {
                self.edit(themes).dark = dark;
            }
            ui.separator();

            if ui
                .button("Duplicate")
                .on_hover_text("Makes a copy of this theme among your own")
                .clicked()
            {
                let name = themes.duplicate();
                self.say(format!("\"{name}\" is a copy of \"{chosen}\"."));
            }
            if ui
                .add_enabled(own, egui::Button::new("Delete"))
                .on_hover_text("Removes this theme")
                .on_disabled_hover_text("A theme that comes with the app cannot be removed")
                .clicked()
            {
                self.removed = themes.remove();
                self.say(format!("\"{chosen}\" was removed."));
            }
            crate::long_list::menu(ui, "Load colours from", |ui| {
                let names: Vec<&str> = theme::builtins().iter().map(|t| t.name.as_str()).collect();
                if let Some(i) = crate::long_list::pick(ui, "theme presets", &names) {
                    let from = &theme::builtins()[i];
                    let into = self.edit(themes);
                    let name = std::mem::take(&mut into.name);
                    *into = from.clone();
                    into.name = name;
                    self.say(format!(
                        "\"{}\" has the colours of \"{}\" now.",
                        themes.chosen(),
                        from.name
                    ));
                }
            })
            .response
            .on_hover_text("Gives this theme every colour of a theme that comes with the app");
            ui.separator();
            if ui
                .button("Copy")
                .on_hover_text(
                    "Puts this theme on the clipboard as text, to keep it in a file or send \
                     it to someone",
                )
                .clicked()
            {
                ui.ctx().copy_text(themes.current().to_text());
                self.say(format!("\"{chosen}\" is on the clipboard as text."));
            }
            if ui
                .selectable_label(self.paste.is_some(), "Paste…")
                .on_hover_text("Adds a theme from the text that Copy gave")
                .clicked()
            {
                self.paste = match self.paste {
                    Some(_) => None,
                    None => Some(String::new()),
                };
            }
        });
        self.paste_box(ui, themes);
        if let Some((text, error)) = &self.note {
            let color = match error {
                true => ui.visuals().error_fg_color,
                false => ui.visuals().weak_text_color(),
            };
            let mut undo = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).color(color));
                undo = self.removed.is_some() && ui.button("Undo").clicked();
            });
            if undo && let Some(theme) = self.removed.take() {
                let name = themes.add(theme);
                self.say(format!("\"{name}\" is back."));
            }
        }
    }

    /// The box a theme's text is put in, while Paste is on.
    fn paste_box(&mut self, ui: &mut Ui, themes: &mut Themes) {
        let Some(text) = &mut self.paste else { return };
        let mut add = false;
        let mut close = false;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .desired_rows(3)
                    .desired_width(ui.available_width() - 150.0)
                    .code_editor()
                    .hint_text("Put the text of a theme here"),
            );
            ui.vertical(|ui| {
                add = ui
                    .add_enabled(!text.trim().is_empty(), egui::Button::new("Add theme"))
                    .clicked();
                close = ui.button("Cancel").clicked();
            });
        });
        if add {
            match ThemeSpec::from_text(text) {
                Ok(theme) => {
                    let name = themes.add(theme);
                    self.paste = None;
                    self.removed = None;
                    self.say(format!("\"{name}\" was added to your themes."));
                }
                Err(e) => self.note = Some((e, true)),
            }
        } else if close {
            self.paste = None;
        }
    }

    /// The theme in use, to change it; says so when that made a copy of
    /// one that comes with the app.
    fn edit<'a>(&mut self, themes: &'a mut Themes) -> &'a mut ThemeSpec {
        let was = themes.chosen().to_owned();
        self.removed = None;
        if !themes.is_custom(&was) {
            let name = themes.edit().name.clone();
            self.say(format!(
                "\"{was}\" comes with the app and stays as it is. \"{name}\" is a copy of it \
                 with your changes."
            ));
        }
        themes.edit()
    }

    /// The themes there are; a click uses one.
    fn list(&mut self, ui: &mut Ui, themes: &mut Themes) {
        egui::ScrollArea::vertical()
            .id_salt("theme list")
            .auto_shrink(false)
            .show(ui, |ui| {
                let mut pick = None;
                let chosen = themes.chosen().to_owned();
                if !themes.custom().is_empty() {
                    ui.weak("Yours");
                    for t in themes.custom() {
                        if theme_row(ui, t, t.name == chosen) {
                            pick = Some(t.name.clone());
                        }
                    }
                    ui.add_space(6.0);
                }
                ui.weak("Come with the app");
                for t in theme::builtins() {
                    if theme_row(ui, t, t.name == chosen) {
                        pick = Some(t.name.clone());
                    }
                }
                if let Some(name) = pick {
                    themes.choose(&name);
                    self.note = None;
                    self.removed = None;
                }
            });
    }

    /// Everything the theme gives a colour, under its headings.
    fn slots(&mut self, ui: &mut Ui, themes: &mut Themes) {
        egui::ScrollArea::vertical()
            .id_salt("theme slots")
            .auto_shrink(false)
            .show(ui, |ui| {
                for group in Slot::groups() {
                    ui.add_space(4.0);
                    ui.strong(group);
                    // Each row begins with two things of a fixed width,
                    // so the rows line up without a grid.
                    for slot in Slot::ALL.iter().filter(|s| s.group() == group) {
                        ui.horizontal(|ui| self.slot(ui, themes, Named::Own(*slot)));
                    }
                }
                // What only this app draws comes after what every app has.
                for group in theme::app_groups() {
                    ui.add_space(4.0);
                    ui.strong(group);
                    for (at, slot) in theme::app_slots().iter().enumerate() {
                        if slot.group == group {
                            ui.horizontal(|ui| self.slot(ui, themes, Named::App(at)));
                        }
                    }
                }
            });
    }

    /// One row: the colour as a button that changes it, the colour as
    /// text, and what it is the colour of.
    fn slot(&mut self, ui: &mut Ui, themes: &mut Themes, slot: Named) {
        let was = slot.get(themes.current());
        let mut color = was;
        let button = ui.color_edit_button_srgba(&mut color);
        // The colour as text can be typed over, for a colour known by
        // its number.
        let id = ui.scope_id().with(("hex", slot));
        let mut hex = ui
            .data(|d| d.get_temp::<String>(id))
            .unwrap_or_else(|| theme::to_hex(was));
        let text = ui.add(
            egui::TextEdit::singleline(&mut hex)
                .font(egui::TextStyle::Monospace)
                .desired_width(HEX_WIDTH),
        );
        // A long name is cut short to fit its column, and shown whole
        // under the pointer.
        let label = ui.add(egui::Label::new(slot.label()).truncate());
        button.labelled_by(label.id);
        if text.clone().labelled_by(label.id).has_focus() {
            if let Some(typed) = theme::from_hex(&hex) {
                color = typed;
            }
            ui.data_mut(|d| d.insert_temp(id, hex));
        } else {
            ui.data_mut(|d| d.remove::<String>(id));
        }
        if color != was {
            slot.set(self.edit(themes), color);
        }
    }
}

/// A slot in the list: one every app has, or one of the app's own by its
/// place in [`theme::app_slots`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Named {
    Own(Slot),
    App(usize),
}

impl Named {
    fn label(self) -> &'static str {
        match self {
            Named::Own(slot) => slot.label(),
            Named::App(at) => theme::app_slots().get(at).map_or("", |s| s.label),
        }
    }

    fn get(self, theme: &ThemeSpec) -> Color32 {
        match self {
            Named::Own(slot) => theme.get(slot),
            Named::App(at) => theme.app(at),
        }
    }

    fn set(self, theme: &mut ThemeSpec, color: Color32) {
        match self {
            Named::Own(slot) => theme.set(slot, color),
            Named::App(at) => theme.set_app(at, color),
        }
    }
}

/// The width of the box a colour is written in: room for `#rrggbbaa`.
const HEX_WIDTH: f32 = 82.0;

/// A theme in the list: a few of its colours, and its name. True when it
/// was clicked.
fn theme_row(ui: &mut Ui, t: &ThemeSpec, chosen: bool) -> bool {
    let height = ui.spacing().interact_size.y;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, &t.name));
    if !ui.is_rect_visible(rect) {
        return r.clicked();
    }
    let visuals = ui.visuals();
    let painter = ui.painter();
    if chosen {
        painter.rect_filled(rect, 3.0, visuals.selection.bg_fill);
    } else if r.hovered() {
        painter.rect_filled(rect, 3.0, visuals.widgets.hovered.weak_bg_fill);
    }
    // The theme in small: its pane, with its text, accent and three of
    // its colours on it.
    let chip = Rect::from_min_size(rect.left_center() + vec2(4.0, -7.0), vec2(34.0, 14.0));
    painter.rect_filled(chip, 3.0, t.get(Slot::Panel));
    painter.rect_stroke(
        chip,
        3.0,
        Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        egui::StrokeKind::Outside,
    );
    for (i, slot) in [Slot::Text, Slot::Accent, Slot::Ok, Slot::Warn, Slot::Error]
        .into_iter()
        .enumerate()
    {
        let dot = chip.left_center() + vec2(5.0 + 6.0 * i as f32, 0.0);
        painter.circle_filled(dot, 2.2, t.get(slot));
    }
    let color = match chosen {
        true => visuals.selection.stroke.color,
        false => visuals.text_color(),
    };
    painter.with_clip_rect(rect).text(
        pos2(chip.right() + 7.0, rect.center().y),
        Align2::LEFT_CENTER,
        &t.name,
        egui::TextStyle::Body.resolve(ui.style()),
        color,
    );
    r.clicked()
}

static APP_PICTURE: std::sync::OnceLock<fn(&mut Ui, &ThemeSpec)> = std::sync::OnceLock::new();

/// Gives the Themes window a picture of what only this app draws, in the
/// colours of its own slots ([`theme::AppSlot`]): `draw` is handed the
/// room under the picture of what every app has, as wide as that, and
/// the theme to draw in. An app with slots of its own gives one, so that
/// every slot is seen somewhere. The first call counts.
pub fn set_app_picture(draw: fn(&mut Ui, &ThemeSpec)) {
    let _ = APP_PICTURE.set(draw);
}

/// A small picture of the app in `t`'s colours: every slot is in it
/// somewhere, so a change to one shows beside the list.
fn picture_of(ui: &mut Ui, t: &ThemeSpec) {
    let c = |slot| t.get(slot);
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = egui::TextStyle::Small.resolve(ui.style());
    let width = ui.available_width() - 8.0;
    let line = |slot| Stroke::new(1.0, c(slot));

    // A window with a pane in it.
    let (rect, _) = ui.allocate_exact_size(vec2(width, 150.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, c(Slot::Window));
    p.rect_stroke(
        rect,
        6.0,
        line(Slot::WindowBorder),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.left_top() + vec2(10.0, 6.0),
        Align2::LEFT_TOP,
        "A window",
        body.clone(),
        c(Slot::PressedText),
    );
    let pane = Rect::from_min_max(
        rect.left_top() + vec2(8.0, 28.0),
        rect.right_bottom() - vec2(8.0, 8.0),
    );
    p.rect_filled(pane, 4.0, c(Slot::Panel));
    let mut at = pane.left_top() + vec2(8.0, 6.0);
    p.text(
        at,
        Align2::LEFT_TOP,
        "Text in a pane",
        body.clone(),
        c(Slot::Text),
    );
    let w = p
        .text(
            at + vec2(104.0, 0.0),
            Align2::LEFT_TOP,
            "weak text",
            body.clone(),
            c(Slot::WeakText),
        )
        .right();
    p.text(
        pos2(w + 10.0, at.y),
        Align2::LEFT_TOP,
        "a link",
        body.clone(),
        c(Slot::Link),
    );
    at.y += 22.0;
    // Buttons: as they are, under the pointer, pressed, and with a menu
    // open.
    let mut x = at.x;
    for (label, fill, edge, text) in [
        ("Button", Slot::Button, Slot::ButtonBorder, Slot::ButtonText),
        (
            "Pointed at",
            Slot::ButtonHovered,
            Slot::HoveredBorder,
            Slot::HoveredText,
        ),
        (
            "Pressed",
            Slot::Pressed,
            Slot::PressedBorder,
            Slot::PressedText,
        ),
        ("Menu ⏷", Slot::Open, Slot::ButtonBorder, Slot::ButtonText),
    ] {
        let galley = p.layout_no_wrap(label.to_owned(), body.clone(), c(text));
        let r = Rect::from_min_size(pos2(x, at.y), galley.size() + vec2(12.0, 6.0));
        p.rect_filled(r, 4.0, c(fill));
        p.rect_stroke(r, 4.0, line(edge), egui::StrokeKind::Inside);
        p.galley(r.min + vec2(6.0, 3.0), galley, c(text));
        x = r.right() + 6.0;
    }
    at.y += 30.0;
    // A checkbox and a slider, as they are and under the pointer.
    for (i, slot) in [Slot::Control, Slot::ControlHovered]
        .into_iter()
        .enumerate()
    {
        let left = at.x + 132.0 * i as f32;
        let tick = Rect::from_min_size(pos2(left, at.y), vec2(14.0, 14.0));
        p.rect_filled(tick, 3.0, c(slot));
        p.text(
            tick.center(),
            Align2::CENTER_CENTER,
            "✔",
            small.clone(),
            c(Slot::ButtonText),
        );
        let rail = Rect::from_min_size(pos2(left + 22.0, at.y + 5.0), vec2(70.0, 4.0));
        p.rect_filled(rail, 2.0, c(Slot::Field));
        p.circle_filled(pos2(rail.left() + 40.0, rail.center().y), 6.0, c(slot));
    }
    at.y += 22.0;
    p.hline(pane.x_range().shrink(8.0), at.y, line(Slot::Separator));
    at.y += 6.0;
    for (label, slot) in [
        ("✔ Passed", Slot::Ok),
        ("⚠ Warning", Slot::Warn),
        ("✖ Error", Slot::Error),
    ] {
        at.x = p
            .text(at, Align2::LEFT_TOP, label, body.clone(), c(slot))
            .right()
            + 12.0;
    }
    let focus = Rect::from_min_size(pos2(at.x, at.y - 1.0), vec2(64.0, 18.0));
    p.rect_stroke(
        focus,
        4.0,
        Stroke::new(2.0, c(Slot::Accent)),
        egui::StrokeKind::Inside,
    );
    p.text(
        focus.center(),
        Align2::CENTER_CENTER,
        "Accent",
        small.clone(),
        c(Slot::Text),
    );

    // A list of files: stripes and a selected row.
    ui.add_space(8.0);
    let row_h = 18.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, row_h * 5.0 + 2.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, c(Slot::Field));
    let rows = [
        ["Name", "Size", "Modified"],
        ["notes.txt", "4 KB", "Yesterday"],
        ["Selected row", "12 KB", "Today"],
        ["photo.jpg", "2.1 MB", "Monday"],
        ["archive.zip", "88 MB", "March"],
    ];
    for (i, cells) in rows.iter().enumerate() {
        let r = Rect::from_min_size(
            rect.left_top() + vec2(1.0, 1.0 + row_h * i as f32),
            vec2(rect.width() - 2.0, row_h),
        );
        let mut text = c(Slot::Text);
        match i {
            0 => text = c(Slot::PressedText),
            2 => {
                p.rect_filled(r, 0.0, c(Slot::Selection));
                text = c(Slot::SelectionText);
            }
            _ if i % 2 == 1 => {
                p.rect_filled(r, 0.0, c(Slot::Stripe));
            }
            _ => {}
        }
        for (col, cell) in cells.iter().enumerate() {
            let left = r.left() + 8.0 + [0.0, 110.0, 180.0][col];
            p.text(
                pos2(left, r.center().y),
                Align2::LEFT_CENTER,
                *cell,
                body.clone(),
                text,
            );
        }
    }
}
