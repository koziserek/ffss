//! The questions ffss asks before it changes files: a new name, the name
//! of a new folder, whether to delete for good, and what to do about
//! names that are already where a copy or a move goes.
//!
//! One is open at a time and has the keys while it is. Enter answers a
//! question about a name, Esc closes any of them without doing anything.
//! Deleting for good has to be clicked.

use std::path::{Path, PathBuf};

use egui::text::{CCursor, CCursorRange};
use egui::{Key, RichText, Ui};
use ffss_core::ops::{self, Clash, Job};
use ffss_ui::widgets;

use crate::panes::folder_name;
use crate::state::{Action, AppState, transfer_job};

/// A question that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    Rename {
        path: PathBuf,
        name: String,
        /// Not drawn yet: its text box takes the keys when it is.
        fresh: bool,
    },
    NewFolder {
        dir: PathBuf,
        name: String,
        fresh: bool,
    },
    /// Delete these for good?
    Delete(Vec<PathBuf>),
    /// These names of `from` are already in `to`.
    Clash {
        from: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
        names: Vec<String>,
    },
}

impl Dialog {
    pub fn rename(path: PathBuf) -> Dialog {
        let name = (path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Dialog::Rename {
            path,
            name,
            fresh: true,
        }
    }

    pub fn new_folder(dir: PathBuf) -> Dialog {
        let name = ops::free_name(&dir, "New folder");
        Dialog::NewFolder {
            dir,
            name,
            fresh: true,
        }
    }
}

/// How many names a question lists before it says how many more there are.
const LISTED: usize = 8;

/// What the user did with a question in this frame.
enum Answer {
    /// Still thinking.
    Open,
    Cancel,
    Do(Action),
}

/// Draws the open question, and carries out its answer.
pub fn show(ctx: &egui::Context, state: &mut AppState) {
    let Some(mut dialog) = state.dialog.take() else {
        return;
    };
    let title = match &dialog {
        Dialog::Rename { .. } => "Rename",
        Dialog::NewFolder { .. } => "New folder",
        Dialog::Delete(_) => "Delete for good",
        Dialog::Clash { moving: false, .. } => "Copy: names already there",
        Dialog::Clash { moving: true, .. } => "Move: names already there",
    };
    let mut open = true;
    let mut answer = Answer::Open;
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_TOP)
        .default_pos(widgets::dialog_pos(ctx))
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            answer = match &mut dialog {
                Dialog::Rename { path, name, fresh } => {
                    let old = folder_name(path);
                    ui.label(format!("New name for {old}:"));
                    let unchanged = *name == old;
                    match name_box(ui, name, fresh, "Rename", !unchanged) {
                        Answer::Do(_) => Answer::Do(Action::Start(Job::Rename {
                            path: path.clone(),
                            name: name.clone(),
                        })),
                        other => other,
                    }
                }
                Dialog::NewFolder { dir, name, fresh } => {
                    ui.label(format!("Name of the new folder in {}:", folder_name(dir)));
                    match name_box(ui, name, fresh, "Make folder", true) {
                        Answer::Do(_) => Answer::Do(Action::Start(Job::NewFolder {
                            dir: dir.clone(),
                            name: name.clone(),
                        })),
                        other => other,
                    }
                }
                Dialog::Delete(paths) => delete(ui, paths),
                Dialog::Clash {
                    from,
                    to,
                    moving,
                    names,
                } => clash(ui, from, to, *moving, names),
            };
        });
    let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    match answer {
        Answer::Open if open && !esc => state.dialog = Some(dialog),
        Answer::Open | Answer::Cancel => {}
        Answer::Do(action) => state.request(action),
    }
}

/// The text box for a name, what is wrong with the name if something is,
/// and the buttons. `Do` carries nothing of its own: the caller knows
/// what the name is for.
fn name_box(ui: &mut Ui, name: &mut String, fresh: &mut bool, go: &str, changed: bool) -> Answer {
    let id = ui.scope_id().with("name");
    let r = ui.add(
        egui::TextEdit::singleline(name)
            .id(id)
            .desired_width(f32::INFINITY),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Name"));
    if std::mem::take(fresh) {
        r.request_focus();
        // The name without its ending is selected, so that typing
        // replaces it and keeps the ending.
        let stem = match name.rfind('.') {
            Some(at) if at > 0 => name[..at].chars().count(),
            _ => name.chars().count(),
        };
        let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let range = CCursorRange::two(CCursor::new(0), CCursor::new(stem));
        edit.cursor.set_char_range(Some(range));
        egui::TextEdit::store_state(ui.ctx(), id, edit);
    }
    let wrong = ops::check_name(name).err();
    if let Some(why) = wrong.as_ref().filter(|_| !name.is_empty()) {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    let ok = wrong.is_none() && changed;
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let mut answer = Answer::Open;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(ok, egui::Button::new(go)).clicked() || (entered && ok) {
            answer = Answer::Do(Action::Reload);
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// Up to [`LISTED`] names, and how many more there are.
fn names(ui: &mut Ui, all: impl ExactSizeIterator<Item = String>) {
    let more = all.len().saturating_sub(LISTED);
    for name in all.take(LISTED) {
        ui.label(RichText::new(name).strong());
    }
    if more > 0 {
        ui.weak(format!("and {more} more"));
    }
}

fn delete(ui: &mut Ui, paths: &[PathBuf]) -> Answer {
    ui.label(match paths.len() {
        1 => "Delete this for good?".to_owned(),
        n => format!("Delete these {n} items for good?"),
    });
    names(ui, paths.iter().map(|p| folder_name(p)));
    ui.add_space(4.0);
    ui.label(
        "A folder goes with everything in it. Nothing of this goes to the trash, so it \
         cannot be taken back.",
    );
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        let delete = RichText::new("Delete").color(ui.visuals().error_fg_color);
        if ui.button(delete).clicked() {
            answer = Answer::Do(Action::Start(Job::Delete(paths.to_vec())));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

fn clash(ui: &mut Ui, from: &[PathBuf], to: &Path, moving: bool, there: &[String]) -> Answer {
    ui.label(match there.len() {
        1 => format!("This name is already in {}:", folder_name(to)),
        n => format!("These {n} names are already in {}:", folder_name(to)),
    });
    names(ui, there.iter().cloned());
    ui.add_space(4.0);
    let rest = from.len() - there.len().min(from.len());
    if rest > 0 {
        let verb = if moving { "moved" } else { "copied" };
        ui.weak(match rest {
            1 => format!("The other one is {verb} whatever you choose."),
            n => format!("The other {n} are {verb} whatever you choose."),
        });
    }
    let mut answer = Answer::Open;
    let job = |clash| Action::Start(transfer_job(from.to_vec(), to.to_owned(), moving, clash));
    ui.horizontal_wrapped(|ui| {
        let skip = ui
            .button("Skip them")
            .on_hover_text("Leave what is there, and leave these where they are");
        if skip.clicked() {
            answer = Answer::Do(job(Clash::Skip));
        }
        let both = ui
            .button("Keep both")
            .on_hover_text("Give what arrives another name, as in notes (2).txt");
        if both.clicked() {
            answer = Answer::Do(job(Clash::KeepBoth));
        }
        let replace = ui.button("Replace").on_hover_text(
            "A file takes the place of the file there. A folder is put into the folder \
             there, and what else is in that one stays",
        );
        if replace.clicked() {
            answer = Answer::Do(job(Clash::Replace));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}
