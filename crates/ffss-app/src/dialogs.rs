//! The questions ffss asks before it changes files: a new name, the name
//! of a new folder, whether to delete for good, and what to do about
//! names that are already where a copy or a move goes. The box that
//! takes a path to go to is here as well.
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
    /// Which folder to show?
    GoTo {
        /// The folder a path that does not start at the root starts in.
        from: PathBuf,
        text: String,
        fresh: bool,
        /// Why the path that was entered cannot be gone to.
        wrong: Option<String>,
    },
    /// Delete these for good?
    Delete(Vec<PathBuf>),
    /// The name of a new ZIP archive in `dir` that `from` is packed
    /// into.
    Pack {
        dir: PathBuf,
        from: Vec<PathBuf>,
        name: String,
        fresh: bool,
    },
    /// A file that was opened out of an archive was changed by its
    /// program: put the changed file, at `temp`, into the archive at
    /// `to`?
    PutBack { temp: PathBuf, to: PathBuf },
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

    pub fn go_to(from: PathBuf) -> Dialog {
        // It starts as the folder that shows, ready to be typed on to.
        let mut text = from.display().to_string();
        if !text.ends_with(std::path::MAIN_SEPARATOR) {
            text.push(std::path::MAIN_SEPARATOR);
        }
        Dialog::GoTo {
            from,
            text,
            fresh: true,
            wrong: None,
        }
    }

    /// Asks for the name of an archive for `from`, to be made in `dir`.
    pub fn pack(dir: PathBuf, from: Vec<PathBuf>) -> Dialog {
        // Named after the one thing packed, or after the folder they
        // are all in.
        let of = match from.as_slice() {
            [one] => one.as_path(),
            _ => dir.as_path(),
        };
        let stem = (of.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "archive".to_owned());
        Dialog::Pack {
            dir,
            from,
            name: format!("{stem}.zip"),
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
        Dialog::GoTo { .. } => "Go to a folder",
        Dialog::Delete(_) => "Delete for good",
        Dialog::Pack { .. } => "Pack into a ZIP archive",
        Dialog::PutBack { .. } => "Changed outside the archive",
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
                Dialog::GoTo {
                    from,
                    text,
                    fresh,
                    wrong,
                } => go_to(ui, from, text, fresh, wrong),
                Dialog::Delete(paths) => delete(ui, paths, state.active_archive.is_some()),
                Dialog::Pack {
                    dir,
                    from,
                    name,
                    fresh,
                } => {
                    ui.label(match from.as_slice() {
                        [one] => format!("Name of the archive for {}:", folder_name(one)),
                        many => format!("Name of the archive for these {} items:", many.len()),
                    });
                    match name_box(ui, name, fresh, "Pack", true) {
                        Answer::Do(_) => {
                            // A ZIP archive is known by its ending.
                            let name = match name.to_lowercase().ends_with(".zip") {
                                true => name.clone(),
                                false => format!("{name}.zip"),
                            };
                            Answer::Do(Action::Start(Job::Pack {
                                from: from.clone(),
                                to: dir.join(name),
                            }))
                        }
                        other => other,
                    }
                }
                Dialog::PutBack { temp, to } => put_back(ui, temp, to),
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

/// The path as it was typed, made whole: `~` is the home folder, and a
/// path that does not start at the root starts in `from`.
pub fn typed_path(from: &Path, text: &str) -> PathBuf {
    let text = text.trim();
    let home = ffss_core::places::home();
    let path = match (text.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(text),
    };
    match path.is_absolute() {
        true => path,
        false => from.join(path),
    }
}

fn go_to(
    ui: &mut Ui,
    from: &Path,
    text: &mut String,
    fresh: &mut bool,
    wrong: &mut Option<String>,
) -> Answer {
    ui.label("The path of a folder, or of a file to show in its folder:");
    let id = ui.scope_id().with("path");
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .desired_width(f32::INFINITY),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Path"));
    if std::mem::take(fresh) {
        r.request_focus();
        // The cursor is at the end, to type on from the folder that shows.
        let end = CCursor::new(text.chars().count());
        let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        edit.cursor.set_char_range(Some(CCursorRange::one(end)));
        egui::TextEdit::store_state(ui.ctx(), id, edit);
    }
    if r.changed() {
        *wrong = None;
    }
    ui.weak("~ is the home folder. A path without a start is taken from the folder that shows.");
    if let Some(why) = wrong {
        ui.colored_label(ui.visuals().error_fg_color, why.as_str());
    }
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let mut answer = Answer::Open;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("Go").clicked() || entered {
            let path = typed_path(from, text);
            match ffss_core::archive::exists(&path) {
                true => answer = Answer::Do(Action::GoToPath(path)),
                false => {
                    *wrong = Some(format!("There is nothing at {}", path.display()));
                    r.request_focus();
                }
            }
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

/// Whether the changed file `temp` is to take the place of `to` in its
/// archive.
fn put_back(ui: &mut Ui, temp: &Path, to: &Path) -> Answer {
    let name = folder_name(to);
    let archive = to.parent().map(folder_name).unwrap_or_default();
    ui.label(format!(
        "{name} was changed by the program it was opened with. Put the changed file \
         into {archive}, in place of the one there?"
    ));
    ui.add_space(4.0);
    ui.weak(format!(
        "Until then the changed file is only at {}",
        temp.display()
    ));
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        if ui.button("Put it in").clicked()
            && let Some(dir) = to.parent()
        {
            answer = Answer::Do(Action::Start(Job::Copy {
                from: vec![temp.to_owned()],
                to: dir.to_owned(),
                clash: Clash::Replace,
            }));
        }
        if ui.button("Not now").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

fn delete(ui: &mut Ui, paths: &[PathBuf], in_archive: bool) -> Answer {
    ui.label(match paths.len() {
        1 => "Delete this for good?".to_owned(),
        n => format!("Delete these {n} items for good?"),
    });
    names(ui, paths.iter().map(|p| folder_name(p)));
    ui.add_space(4.0);
    ui.label(match in_archive {
        true => {
            "A folder goes with everything in it. An archive has no trash, so this cannot \
             be taken back."
        }
        false => {
            "A folder goes with everything in it. Nothing of this goes to the trash, so it \
             cannot be taken back."
        }
    });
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
