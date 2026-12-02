//! The keyboard shortcuts window: see, change, add and remove the keys of
//! any command.

use egui::{Event, KeyboardShortcut, RichText};

use crate::keymap::{self, Command, Keymap, MouseShortcut};
use crate::palette::fuzzy_score;

/// Which shortcut is waiting for keys: one to replace, or a new one.
#[derive(Clone, Copy, PartialEq)]
struct Recording<C> {
    cmd: C,
    replace: Option<usize>,
}

pub struct ShortcutsWindow<C> {
    pub open: bool,
    filter: String,
    recording: Option<Recording<C>>,
    /// What the last change did, such as taking a key from another command.
    note: Option<String>,
    /// Put the cursor in the filter on the next frame.
    focus_filter: bool,
}

impl<C> Default for ShortcutsWindow<C> {
    fn default() -> Self {
        ShortcutsWindow {
            open: false,
            filter: String::new(),
            recording: None,
            note: None,
            focus_filter: false,
        }
    }
}

impl<C: Command> ShortcutsWindow<C> {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.recording = None;
        self.note = None;
        self.focus_filter = self.open;
    }

    /// While waiting for keys, takes this frame's key press before any
    /// shortcut sees it. Escape alone cancels.
    pub fn capture(&mut self, ctx: &egui::Context, keymap: &mut Keymap) {
        let Some(rec) = self.recording else { return };
        let pressed = ctx.input_mut(|i| {
            let first = i.events.iter().find_map(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => Some(KeyboardShortcut::new(keymap::normalize(*modifiers), *key)),
                _ => None,
            });
            if first.is_some() {
                i.events
                    .retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_)));
            }
            first
        });
        let Some(key) = pressed else { return };
        self.recording = None;
        if key == KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Escape) {
            return;
        }
        let taken = keymap.assign(rec.cmd, rec.replace, key);
        self.note = taken.map(|other| {
            format!(
                "{} was removed from \"{}\"",
                keymap::format(&key),
                other.label()
            )
        });
    }

    /// While waiting for keys, takes a mouse button instead: the middle
    /// one or one on the side, perhaps with the right one held down. Says
    /// whether it was taken.
    pub fn capture_mouse(&mut self, button: MouseShortcut, keymap: &mut Keymap) -> bool {
        let Some(rec) = self.recording.take() else {
            return false;
        };
        let taken = keymap.assign(rec.cmd, rec.replace, button);
        self.note = taken.map(|other| {
            format!(
                "{} was removed from \"{}\"",
                keymap::format_mouse(&button),
                other.label()
            )
        });
        true
    }

    pub fn show(&mut self, ctx: &egui::Context, keymap: &mut Keymap) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Keyboard shortcuts")
            .open(&mut open)
            .collapsible(false)
            .default_size([560.0, 480.0])
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(crate::widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .hint_text("Filter commands…")
                            .desired_width(240.0),
                    );
                    if std::mem::take(&mut self.focus_filter) {
                        r.request_focus();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                *keymap != Keymap::default(),
                                egui::Button::new("Reset all"),
                            )
                            .on_hover_text("Go back to the shortcuts the app came with")
                            .clicked()
                        {
                            keymap.reset_all();
                            self.recording = None;
                            self.note = Some("All shortcuts reset".into());
                        }
                    });
                });
                ui.weak(
                    "Click a shortcut to change it, then press the new keys or a mouse \
                     button: the middle one, 4 or 5, also while holding the right one. \
                     Esc cancels.",
                );
                if let Some(n) = &self.note {
                    ui.label(RichText::new(n).color(ui.visuals().warn_fg_color));
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(400.0)
                    .show(ui, |ui| {
                        egui::Grid::new("shortcuts")
                            .num_columns(3)
                            .striped(true)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                for cmd in C::all() {
                                    if fuzzy_score(&self.filter, &cmd.label()).is_none() {
                                        continue;
                                    }
                                    self.row(ui, keymap, cmd);
                                    ui.end_row();
                                }
                            });
                    });
            });
        if !open {
            self.open = false;
            self.recording = None;
        }
    }

    fn row(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap, cmd: C) {
        ui.horizontal(|ui| {
            ui.label(cmd.label());
            if let Some(place) = cmd.place() {
                ui.weak(format!("({place})"));
            }
        });
        ui.horizontal(|ui| {
            let keys = keymap.shortcuts(cmd);
            let mut remove = None;
            for (i, k) in keys.iter().enumerate() {
                let rec = Recording {
                    cmd,
                    replace: Some(i),
                };
                if self.recording == Some(rec) {
                    ui.add(egui::Button::new("Press keys…").selected(true));
                } else {
                    if ui
                        .button(keymap::format_any(k))
                        .on_hover_text("Change")
                        .clicked()
                    {
                        self.recording = Some(rec);
                        self.note = None;
                    }
                    if ui.small_button("✖").on_hover_text("Remove").clicked() {
                        remove = Some(i);
                    }
                }
            }
            let add = Recording { cmd, replace: None };
            if self.recording == Some(add) {
                ui.add(egui::Button::new("Press keys…").selected(true));
            } else if ui
                .small_button("➕")
                .on_hover_text(format!("Add a shortcut for {}", cmd.label()))
                .clicked()
            {
                self.recording = Some(add);
                self.note = None;
            }
            if let Some(i) = remove {
                keymap.remove(cmd, i);
            }
        });
        if ui
            .add_enabled(keymap.is_changed(cmd), egui::Button::new("Reset").small())
            .on_hover_text("Back to the default")
            .clicked()
        {
            keymap.reset(cmd);
        }
    }
}
