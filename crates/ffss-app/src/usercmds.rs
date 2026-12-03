//! The user's own commands (`ffss_core::usercmd`): the window that
//! lists them to add, change and take away (Edit > Your commands…), and
//! their names for the command search, where each is a command that can
//! be given keys as any other (`Cmd::User`).
//!
//! A command's keys go by its place in the list: the first command has
//! the keys of `user.1`, whatever it is called.

use std::sync::RwLock;

use ffss_core::usercmd::UserCommand;

use crate::commands::Cmd;
use crate::state::{Action, AppState};

/// How many commands of their own a user can have.
pub const MOST: usize = 40;

/// The names of the user's commands, in their order, for the labels of
/// [`Cmd::User`]: a command has no state to ask.
static NAMES: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Takes in the names of `commands`, for the command search and the
/// keys.
pub fn set_names(commands: &[UserCommand]) {
    let names = (commands.iter().take(MOST))
        .enumerate()
        .map(|(i, c)| match c.name.trim() {
            "" => format!("Your command {}", i + 1),
            name => name.to_owned(),
        })
        .collect();
    *NAMES.write().unwrap_or_else(|e| e.into_inner()) = names;
}

/// How many commands of their own the user has.
pub fn count() -> usize {
    NAMES.read().unwrap_or_else(|e| e.into_inner()).len()
}

/// The name of the user's command at `at`.
pub fn name(at: usize) -> String {
    let names = NAMES.read().unwrap_or_else(|e| e.into_inner());
    (names.get(at).cloned()).unwrap_or_else(|| format!("Your command {}", at + 1))
}

/// The user's commands as they are offered in a menu: each with its
/// place, its name and its keys.
pub fn offered(state: &AppState) -> Vec<(usize, String, String)> {
    (0..state.user_commands.len().min(MOST))
        .map(|at| (at, name(at), state.keymap.text(Cmd::User(at as u8))))
        .collect()
}

/// Those commands as entries of a menu, under "Your commands".
pub fn submenu(ui: &mut egui::Ui, offered: &[(usize, String, String)], asked: &mut Vec<Action>) {
    if offered.is_empty() {
        return;
    }
    ui.menu_button("Your commands", |ui| {
        for (at, name, key) in offered {
            if ffss_ui::widgets::menu_item(ui, name.as_str(), key.clone()) {
                asked.push(Action::RunUser(*at));
            }
        }
    });
}

/// The window that lists the user's commands.
#[derive(Default)]
pub struct UserCommandsWindow {
    pub open: bool,
}

const MARKS: &str = "%f is the path of what the cursor is on, %n its name, \
%s the paths of what is selected, %d the folder that is shown, \
%o the folder of the other Files pane, %% a %. Each path is put in quotes.";

impl UserCommandsWindow {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &mut AppState) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut changed = false;
        egui::Window::new("Your commands")
            .open(&mut open)
            .collapsible(false)
            .default_size([720.0, 360.0])
            .show(ctx, |ui| {
                ui.label(
                    "Commands of your own, run by the system's shell in the folder that is shown. \
                     Each is in the command search and in the menu of a row, and can be given \
                     keys in Keyboard shortcuts.",
                );
                ui.weak(MARKS);
                ui.add_space(6.0);
                let mut gone = None;
                let mut up = None;
                egui::Grid::new("user-commands")
                    .num_columns(5)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("Name");
                        ui.strong("Command");
                        ui.strong("In a terminal");
                        ui.label("");
                        ui.label("");
                        ui.end_row();
                        for (at, command) in state.user_commands.iter_mut().enumerate() {
                            let name = egui::TextEdit::singleline(&mut command.name)
                                .hint_text(format!("Your command {}", at + 1))
                                .desired_width(160.0);
                            changed |= ui.add(name).changed();
                            let line = egui::TextEdit::singleline(&mut command.line)
                                .hint_text("convert %f -resize 50% %d/small-%n")
                                .font(egui::TextStyle::Monospace)
                                .desired_width(360.0);
                            changed |= ui.add(line).on_hover_text(MARKS).changed();
                            changed |= (ui.checkbox(&mut command.terminal, ""))
                                .on_hover_text(
                                    "Runs it in a Terminal pane, where what it writes can be \
                                     read. Else it runs in the background, and only a failure \
                                     is said",
                                )
                                .changed();
                            if at > 0
                                && ui
                                    .small_button("⏶")
                                    .on_hover_text("Move it up: its keys go with the place")
                                    .clicked()
                            {
                                up = Some(at);
                            } else if at == 0 {
                                ui.label("");
                            }
                            if ui.small_button("✖").on_hover_text("Take it away").clicked() {
                                gone = Some(at);
                            }
                            ui.end_row();
                        }
                    });
                if let Some(at) = up {
                    state.user_commands.swap(at, at - 1);
                    changed = true;
                }
                if let Some(at) = gone {
                    state.user_commands.remove(at);
                    changed = true;
                }
                let room = state.user_commands.len() < MOST;
                if ui
                    .add_enabled(room, egui::Button::new("➕ Add a command"))
                    .clicked()
                {
                    state.user_commands.push(UserCommand::default());
                    changed = true;
                }
            });
        if changed {
            set_names(&state.user_commands);
        }
        self.open &= open;
    }
}
