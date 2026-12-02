//! The keyboard shortcuts window: see, change, add and remove the keys of
//! any command, say whether they work in a pane that takes every key, and
//! keep all of them as a preset or take a preset.

use egui::{Event, KeyboardShortcut, RichText};

use crate::keymap::{self, Command, Keymap, Preset, Presets, Shortcut};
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
    /// The name typed to keep the keys under.
    preset_name: String,
}

impl<C> Default for ShortcutsWindow<C> {
    fn default() -> Self {
        ShortcutsWindow {
            open: false,
            filter: String::new(),
            recording: None,
            note: None,
            focus_filter: false,
            preset_name: String::new(),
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

    /// While waiting for keys, takes this frame's key presses before any
    /// shortcut sees them. Escape alone cancels.
    ///
    /// Ctrl, Shift, Alt and Super come as keys of their own when pressed,
    /// before the key they go with: they are passed over, so the shortcut
    /// recorded is the whole of Ctrl+Y and not Ctrl alone.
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
                } if !keymap::is_modifier(*key) => {
                    Some(KeyboardShortcut::new(keymap::normalize(*modifiers), *key))
                }
                _ => None,
            });
            // Nothing else gets the keys while they are being recorded,
            // modifiers on their own included.
            i.events
                .retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_)));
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

    /// While waiting for keys, takes a mouse button instead, the middle
    /// one or one on the side, or a key pressed while the right button is
    /// held down. Says whether it was taken.
    pub fn capture_chord(&mut self, chord: Shortcut, keymap: &mut Keymap) -> bool {
        let Some(rec) = self.recording.take() else {
            return false;
        };
        let taken = keymap.assign(rec.cmd, rec.replace, chord);
        self.note = taken.map(|other| {
            format!(
                "{} was removed from \"{}\"",
                keymap::format_any(&chord),
                other.label()
            )
        });
        true
    }

    pub fn show(&mut self, ctx: &egui::Context, keymap: &mut Keymap, presets: &mut Presets) {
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
                self.presets(ui, keymap, presets);
                ui.weak(
                    "Click a shortcut to change it, then press the new keys or a mouse \
                     button: the middle one, 4 or 5. Hold the right button while pressing \
                     a key or button to make a chord. Esc cancels.",
                );
                if let Some(n) = &self.note {
                    ui.label(RichText::new(n).color(ui.visuals().warn_fg_color));
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(400.0)
                    .show(ui, |ui| {
                        egui::Grid::new("shortcuts")
                            .num_columns(4)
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

    /// The line of the presets: the one in use, to take another, and to
    /// keep the keys as one.
    fn presets(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap, presets: &mut Presets) {
        let current = keymap::current_preset::<C>(keymap, presets);
        ui.horizontal(|ui| {
            let label = ui.label("Preset:");
            let shown = current.clone().unwrap_or_else(|| "Your own keys".into());
            let mut take = None;
            let combo = egui::ComboBox::from_id_salt("ffss::shortcut presets")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (preset, built_in) in keymap::every_preset::<C>(presets) {
                        let on = current.as_deref() == Some(preset.name.as_str());
                        let r = ui.selectable_label(on, &preset.name);
                        let r = match built_in {
                            true => r.on_hover_text("Comes with the app"),
                            false => r.on_hover_text("Kept by you"),
                        };
                        if r.clicked() {
                            take = Some(preset);
                        }
                    }
                });
            combo.response.labelled_by(label.id);
            if let Some(preset) = take {
                self.take(keymap, presets, current.is_none(), preset);
            }
            let own = current.clone().filter(|n| !keymap::is_built_in::<C>(n));
            if let Some(name) = own
                && ui
                    .button("Delete preset")
                    .on_hover_text(format!("Forget the preset \"{name}\"; the keys stay"))
                    .clicked()
            {
                presets.forget(&name);
                self.note = Some(format!("The preset \"{name}\" was deleted"));
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.preset_name)
                    .hint_text("Name of a new preset…")
                    .desired_width(200.0),
            );
            let name = self.preset_name.trim().to_owned();
            let save = ui
                .add_enabled(!name.is_empty(), egui::Button::new("Save as preset"))
                .on_hover_text("Keep the keys as they are now under this name, to take again");
            if save.clicked() {
                if keymap::is_built_in::<C>(&name) {
                    self.note = Some(format!(
                        "\"{name}\" comes with the app: choose another name"
                    ));
                } else {
                    let again = presets.get(&name).is_some();
                    presets.keep(&name, keymap.clone());
                    self.preset_name.clear();
                    self.note = Some(match again {
                        true => format!("The preset \"{name}\" now has these keys"),
                        false => format!("These keys are kept as the preset \"{name}\""),
                    });
                }
            }
        });
    }

    /// Puts the keys of `preset` in place of all the keys. Keys of the
    /// user's own that no preset has are kept as one first, so that
    /// nothing they set up is lost.
    fn take(&mut self, keymap: &mut Keymap, presets: &mut Presets, own: bool, preset: Preset) {
        self.recording = None;
        let mut said = format!("The keys of \"{}\" are in use", preset.name);
        if own && *keymap != Keymap::default() {
            let kept = format!("Before {}", preset.name);
            presets.keep(&kept, keymap.clone());
            said += &format!(". Your keys before are kept as the preset \"{kept}\"");
        }
        *keymap = preset.keys;
        self.note = Some(said);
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
        // A column of its own, the last, so the ticks of all the rows line
        // up on the right however many keys a command has.
        if let Some(pane) = C::grabbing_pane() {
            let mut on = keymap.any_passes(cmd);
            let r = ui
                .checkbox(&mut on, format!("In {pane}"))
                .on_hover_text(format!(
                    "Whether the keys work while a {pane} has them. Otherwise they go to the {pane}"
                ));
            if r.changed() {
                keymap.set_passes(cmd, on);
            }
        }
    }
}
