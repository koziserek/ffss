//! The questions ffss asks before it changes files: a new name, new
//! names for many files at once, the name of a new folder or file,
//! whether to delete for good, and what to do about names that are
//! already where a copy or a move goes: one answer for all of them, or
//! one for each. The box that takes a path to go to, the one that takes
//! a program to open a file with, the one that takes a pattern to select
//! names by, and the Properties of a file are here as well: they show
//! what is known about it, and change who may use it, its dates, and who
//! it belongs to. So are the questions before something leaves the trash
//! for good, the one that offers to do as the administrator what the
//! system refused this user, and the one that gives what is selected a
//! tag or takes one off.
//!
//! One is open at a time and has the keys while it is. Enter answers a
//! question about a name, Esc closes any of them without doing anything.
//! Deleting for good has to be clicked.

use std::path::{Path, PathBuf};

use egui::text::{CCursor, CCursorRange};
use egui::{Key, RichText, Ui};
use ffss_core::ops::{self, Clash, How, Job};
use ffss_core::remote::{self, Answers, Ask, Server};
use ffss_core::size;
use ffss_ui::widgets;

use crate::panes::{self, folder_name};
use crate::state::{Action, AppState, Side, Sides, transfer_job};

/// A text that is secret while it is typed: a password. It is not
/// written out where the rest of a question is, as in a note about a
/// crash.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

/// A question that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    Rename {
        path: PathBuf,
        /// The other files of its row, in a list that folds files of
        /// one name: they are renamed with it, each keeping its ending.
        with: Vec<PathBuf>,
        name: String,
        /// Not drawn yet: its text box takes the keys when it is.
        fresh: bool,
    },
    /// Which endings lead a folded row, as typed.
    FoldLead { text: String, fresh: bool },
    NewFolder {
        dir: PathBuf,
        name: String,
        fresh: bool,
    },
    NewFile {
        dir: PathBuf,
        name: String,
        fresh: bool,
    },
    /// New names for these, by a rule (`ffss_core::rename`), or written
    /// one to a line in `lines`.
    RenameMany {
        paths: Vec<PathBuf>,
        /// When each was changed, as far as the list knew, for `{date}`.
        dates: Vec<Option<std::time::SystemTime>>,
        rule: ffss_core::rename::Rule,
        lines: Option<String>,
        fresh: bool,
    },
    /// Which program to open `path` with?
    OpenWith {
        path: PathBuf,
        program: String,
        /// Whether files of its kind are opened so from now on.
        always: bool,
        fresh: bool,
    },
    /// What is known about `path`, once it was read, and the
    /// permissions, the dates and the owner as they are being changed.
    Properties {
        path: PathBuf,
        info: Option<Result<ffss_core::info::Info, String>>,
        mode: u32,
        edits: Edits,
    },
    /// Delete these things of the trash for good?
    Purge(Vec<ffss_core::trashed::Item>),
    /// How much room may the files kept for Undo take? Each limit as
    /// it is typed: nothing is no limit.
    Kept {
        gigabytes: String,
        percent: String,
        /// Whether the history is kept when ffss closes, and for how
        /// many days a change stays in it, as typed.
        keep: bool,
        days: String,
    },
    /// Delete everything in the trash for good?
    EmptyTrash,
    /// Close ffss, though tasks run or changed files were not put back?
    Leave,
    /// The system refused this user `job`, and said `why`: do it as the
    /// administrator?
    AsAdmin { job: Job, why: String },
    /// Which folder to show?
    GoTo {
        /// The folder a path that does not start at the root starts in.
        from: PathBuf,
        text: String,
        fresh: bool,
        /// Why the path that was entered cannot be gone to.
        wrong: Option<String>,
    },
    /// What a server has to be told before it is signed in to.
    SignIn {
        server: Server,
        ask: Ask,
        /// What was said so far, to which the answer to this is added.
        answers: Answers,
        /// The password or passphrase as it is typed.
        text: Secret,
        fresh: bool,
    },
    /// Which names to select, or with `add` unset to take out of the
    /// selection: those that match `pattern`.
    Select {
        pattern: String,
        add: bool,
        fresh: bool,
    },
    /// Which tag to give these, or to take off them? It stays open for
    /// another.
    Tag {
        paths: Vec<PathBuf>,
        text: String,
        fresh: bool,
    },
    /// Delete these for good?
    Delete(Vec<PathBuf>),
    /// The password of the archive at this path, which is locked with
    /// one.
    Unlock {
        archive: PathBuf,
        /// The password that was typed before was not its own.
        wrong: bool,
        /// The password as it is typed.
        text: Secret,
        fresh: bool,
    },
    /// The name of a new archive in `dir` that `from` is packed into.
    /// Its ending says which kind it is.
    Pack {
        dir: PathBuf,
        from: Vec<PathBuf>,
        name: String,
        /// The password the archive is locked with, if one is typed,
        /// and the same again, against a slip of the fingers.
        password: Secret,
        again: Secret,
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
        /// What is known of the two that have each name.
        sides: Vec<Sides>,
        /// What happens to each name, as chosen so far.
        each: Vec<Clash>,
        /// Whether each name is asked about by itself.
        choosing: bool,
        /// Whether a file there that has other names is written into.
        into: bool,
        /// What goes with it when it is one folder of a copy that the
        /// Copy to dialogue asked for: copies or links are made as it
        /// says.
        plan: Option<crate::copyto::Plan>,
    },
    /// Where is what is selected copied to, and how? See `copyto`.
    CopyTo(crate::copyto::CopyTo),
    /// The disk of a folder that the Copy to dialogue copies to has less
    /// room than the copy needs: is it copied there all the same?
    NoRoom(ffss_core::disks::Short, Box<crate::state::Checked>),
}

/// The dates and the owner of a file as the Properties have them in
/// their text boxes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits {
    pub modified: String,
    pub accessed: String,
    pub owner: String,
    pub group: String,
}

impl Edits {
    /// The texts that say what `info` says: what the boxes start with,
    /// and what they are compared with to see what was changed.
    pub fn of(info: &ffss_core::info::Info) -> Edits {
        let when = |time: Option<std::time::SystemTime>| {
            time.map(ffss_core::info::when_text).unwrap_or_default()
        };
        Edits {
            modified: when(info.modified),
            accessed: when(info.accessed),
            owner: info.owner.clone().unwrap_or_default(),
            group: info.group.clone().unwrap_or_default(),
        }
    }

    /// The jobs that make the file as the boxes say, or which box does
    /// not hold a date.
    fn jobs(&self, info: &ffss_core::info::Info) -> Result<Vec<Job>, &'static str> {
        let was = Edits::of(info);
        let path = &info.path;
        let mut jobs = Vec::new();
        let date = |text: &String, was: &String, which| match text.trim() == was {
            true => Ok(None),
            false => ffss_core::info::when_typed(text).map(Some).ok_or(which),
        };
        let modified = date(&self.modified, &was.modified, "Changed")?;
        let accessed = date(&self.accessed, &was.accessed, "Read")?;
        if modified.is_some() || accessed.is_some() {
            jobs.push(Job::Dates {
                path: path.clone(),
                modified,
                accessed,
            });
        }
        let named = |text: &String, was: &String| {
            let text = text.trim();
            (text != was && !text.is_empty()).then(|| text.to_owned())
        };
        let user = named(&self.owner, &was.owner);
        let group = named(&self.group, &was.group);
        if user.is_some() || group.is_some() {
            jobs.push(Job::Owner {
                path: path.clone(),
                user,
                group,
            });
        }
        Ok(jobs)
    }
}

impl Dialog {
    pub fn rename(path: PathBuf, with: Vec<PathBuf>) -> Dialog {
        let name = (path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Dialog::Rename {
            path,
            with,
            name,
            fresh: true,
        }
    }

    /// Asks which endings lead a folded row, starting from `lead`.
    pub fn fold_lead(lead: &[String]) -> Dialog {
        Dialog::FoldLead {
            text: lead.join(", "),
            fresh: true,
        }
    }

    /// Asks for a server: the box for a path, with the start of one
    /// that names a server in it.
    pub fn connect(from: PathBuf) -> Dialog {
        Dialog::GoTo {
            from,
            text: "sftp://".to_owned(),
            fresh: true,
            wrong: None,
        }
    }

    pub fn sign_in(server: Server, ask: Ask, answers: Answers) -> Dialog {
        Dialog::SignIn {
            server,
            ask,
            answers,
            text: Secret::default(),
            fresh: true,
        }
    }

    pub fn unlock(archive: PathBuf, wrong: bool) -> Dialog {
        Dialog::Unlock {
            archive,
            wrong,
            text: Secret::default(),
            fresh: true,
        }
    }

    pub fn go_to(from: PathBuf) -> Dialog {
        // It starts as the folder that shows, ready to be typed on to.
        let mut text = from.display().to_string();
        // A path on a server is written with `/` on every system.
        let end = match remote::is_inside(&from) {
            true => '/',
            false => std::path::MAIN_SEPARATOR,
        };
        if remote::is_inside(&from) && cfg!(windows) {
            text = text.replace('\\', "/");
        }
        if !text.ends_with(end) {
            text.push(end);
        }
        Dialog::GoTo {
            from,
            text,
            fresh: true,
            wrong: None,
        }
    }

    /// Asks how much room the kept files may take, starting from what
    /// they may take now.
    pub fn kept(limits: ffss_core::kept::Limits, keep: bool, days: Option<u32>) -> Dialog {
        let typed = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
        Dialog::Kept {
            gigabytes: typed(limits.gigabytes),
            percent: typed(limits.percent.map(u32::from)),
            keep,
            days: typed(days),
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
            password: Secret::default(),
            again: Secret::default(),
            fresh: true,
        }
    }

    pub fn rename_many(paths: Vec<PathBuf>, dates: Vec<Option<std::time::SystemTime>>) -> Dialog {
        Dialog::RenameMany {
            paths,
            dates,
            rule: Default::default(),
            lines: None,
            fresh: true,
        }
    }

    pub fn open_with(path: PathBuf, last: Option<&String>) -> Dialog {
        Dialog::OpenWith {
            path,
            program: last.cloned().unwrap_or_default(),
            always: false,
            fresh: true,
        }
    }

    /// Asks for a pattern to select by. It starts as the names that end
    /// like the file `under` the cursor, as in `*.jpg`; else as the
    /// pattern used `last`; else as every name.
    pub fn select(add: bool, under: Option<&ffss_core::Entry>, last: Option<&String>) -> Dialog {
        let ending = under
            .filter(|entry| !entry.is_folder())
            .and_then(|entry| entry.extension())
            .map(|ending| format!("*.{ending}"));
        Dialog::Select {
            pattern: (ending.or(last.cloned())).unwrap_or_else(|| "*".to_owned()),
            add,
            fresh: true,
        }
    }

    /// Asks for a tag to give `paths`, or one to take off them.
    pub fn tag(paths: Vec<PathBuf>) -> Dialog {
        Dialog::Tag {
            paths,
            text: String::new(),
            fresh: true,
        }
    }

    pub fn new_file(dir: PathBuf) -> Dialog {
        let name = ops::free_name(&dir, "New file.txt");
        Dialog::NewFile {
            dir,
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
    /// Do it, and stay open.
    Keep(Action),
}

/// Draws the open question, and carries out its answer.
pub fn show(ctx: &egui::Context, state: &mut AppState) {
    let Some(mut dialog) = state.dialog.take() else {
        return;
    };
    let title = match &dialog {
        Dialog::Rename { .. } => "Rename",
        Dialog::FoldLead { .. } => "Endings that lead a folded row",
        Dialog::NewFolder { .. } => "New folder",
        Dialog::NewFile { .. } => "New file",
        Dialog::RenameMany { .. } => "Rename many",
        Dialog::OpenWith { .. } => "Open with",
        Dialog::Properties { .. } => "Properties",
        Dialog::GoTo { .. } => "Go to a folder",
        Dialog::SignIn { .. } => "Sign in",
        Dialog::Select { add: true, .. } => "Select by pattern",
        Dialog::Select { add: false, .. } => "Deselect by pattern",
        Dialog::Tag { .. } => "Tags",
        Dialog::Delete(_) | Dialog::Purge(_) => "Delete for good",
        Dialog::EmptyTrash => "Empty the trash",
        Dialog::Leave => "Close ffss",
        Dialog::Kept { .. } => "Kept files and history",
        Dialog::AsAdmin { .. } => "As the administrator",
        Dialog::Unlock { .. } => "Locked archive",
        Dialog::Pack { .. } => "Pack into an archive",
        Dialog::PutBack { to, .. } if remote::is_inside(to) => "Changed on this computer",
        Dialog::PutBack { .. } => "Changed outside the archive",
        Dialog::CopyTo(_) => "Copy or move to",
        Dialog::NoRoom(..) => "Not enough room",
        Dialog::Clash {
            plan: Some(plan), ..
        } if plan.deed.links() => "Link: names already there",
        Dialog::Clash { moving: false, .. } => "Copy: names already there",
        Dialog::Clash { moving: true, .. } => "Move: names already there",
    };
    // The tags these have, as far as they were read, and of how many.
    let had = match &dialog {
        Dialog::Tag { paths, .. } => tags_among(paths, |path| state.tags.at(path, &state.wake)),
        _ => Vec::new(),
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
                Dialog::Rename {
                    path,
                    with,
                    name,
                    fresh,
                } => {
                    let old = folder_name(path);
                    ui.label(match with.len() {
                        0 => format!("New name for {old}:"),
                        1 => format!("New name for {old} and the file folded with it:"),
                        n => format!("New name for {old} and the {n} files folded with it:"),
                    });
                    let unchanged = *name == old;
                    match name_box(ui, name, fresh, "Rename", !unchanged) {
                        Answer::Do(_) => Answer::Do(Action::Start(renaming(path, with, name))),
                        other => other,
                    }
                }
                Dialog::FoldLead { text, fresh } => fold_lead(ui, text, fresh),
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
                Dialog::NewFile { dir, name, fresh } => {
                    ui.label(format!("Name of the new file in {}:", folder_name(dir)));
                    match name_box(ui, name, fresh, "Make file", true) {
                        Answer::Do(_) => Answer::Do(Action::Start(Job::NewFile {
                            dir: dir.clone(),
                            name: name.clone(),
                        })),
                        other => other,
                    }
                }
                Dialog::RenameMany {
                    paths,
                    dates,
                    rule,
                    lines,
                    fresh,
                } => rename_many(ui, paths, dates, rule, lines, fresh),
                Dialog::OpenWith {
                    path,
                    program,
                    always,
                    fresh,
                } => open_with(ui, path, program, always, fresh, &state.programs),
                Dialog::Properties {
                    path,
                    info,
                    mode,
                    edits,
                } => properties(ui, path, info, mode, edits),
                Dialog::Purge(items) => purge(ui, items),
                Dialog::EmptyTrash => empty_trash(ui),
                Dialog::Leave => leave(ui, state.running(), &state.unsaved(), state.leaving),
                Dialog::Kept {
                    gigabytes,
                    percent,
                    keep,
                    days,
                } => kept(ui, gigabytes, percent, keep, days, &state.kept),
                Dialog::AsAdmin { job, why } => as_admin(ui, job, why),
                Dialog::GoTo {
                    from,
                    text,
                    fresh,
                    wrong,
                } => go_to(ui, from, text, fresh, wrong),
                Dialog::Select {
                    pattern,
                    add,
                    fresh,
                } => select(ui, pattern, *add, fresh, &state.patterns),
                Dialog::Tag { paths, text, fresh } => tag(ui, paths, text, fresh, &had),
                Dialog::Delete(paths) => delete(ui, paths, state.active_archive.is_some()),
                Dialog::Pack {
                    dir,
                    from,
                    name,
                    password,
                    again,
                    fresh,
                } => {
                    ui.label(match from.as_slice() {
                        [one] => format!("Name of the archive for {}:", folder_name(one)),
                        many => format!("Name of the archive for these {} items:", many.len()),
                    });
                    kinds(ui, name);
                    let ok = new_password(ui, name, &mut password.0, &mut again.0);
                    match name_box(ui, name, fresh, "Pack", ok) {
                        Answer::Do(_) => {
                            // An archive is known by its ending: one
                            // without is a ZIP archive.
                            let name = match made_ending(name) {
                                Some(_) => name.clone(),
                                None => format!("{name}.zip"),
                            };
                            let job = Job::Pack {
                                from: from.clone(),
                                to: dir.join(name),
                            };
                            again.0.clear();
                            Answer::Do(Action::Pack(job, std::mem::take(password)))
                        }
                        other => other,
                    }
                }
                Dialog::PutBack { temp, to } => put_back(ui, temp, to),
                Dialog::SignIn {
                    server,
                    ask,
                    answers,
                    text,
                    fresh,
                } => sign_in(ui, server, ask, answers, &mut text.0, fresh),
                Dialog::Unlock {
                    archive,
                    wrong,
                    text,
                    fresh,
                } => unlock(ui, archive, *wrong, &mut text.0, fresh),
                Dialog::Clash {
                    from,
                    to,
                    moving,
                    names,
                    sides,
                    each,
                    choosing,
                    into,
                    plan,
                } => {
                    let about = Clashing {
                        from,
                        to,
                        moving: *moving,
                        there: names,
                        sides,
                        verify: state.verify,
                        into: *into,
                        plan: plan.as_ref(),
                    };
                    match *choosing {
                        true => clash_each(ui, &about, each, choosing, into),
                        false => clash(ui, &about, choosing, into),
                    }
                }
                Dialog::NoRoom(short, checked) => no_room(ui, short, checked),
                Dialog::CopyTo(copy_to) => match crate::copyto::ui(ui, copy_to) {
                    crate::copyto::Said::Open => Answer::Open,
                    crate::copyto::Said::Cancel => Answer::Cancel,
                    crate::copyto::Said::Go(order) => Answer::Do(Action::CopyTo(order)),
                },
            };
        });
    let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    match answer {
        Answer::Open if open && !esc => state.dialog = Some(dialog),
        // An archive whose password was not typed stays locked, and
        // does not ask again by itself.
        Answer::Open | Answer::Cancel => match dialog {
            Dialog::Unlock { archive, .. } => state.leave_locked(archive),
            // One folder of a copy into several that is not copied to.
            Dialog::Clash {
                to,
                plan: Some(plan),
                ..
            } => state.leave_planned(plan.batch, &to),
            // It stays open: what was asked to stop stops all the same.
            Dialog::Leave => state.leaving = false,
            Dialog::NoRoom(_, checked) => {
                if let Some(plan) = &checked.plan {
                    state.leave_planned(plan.batch, &checked.to)
                }
            }
            _ => {}
        },
        Answer::Do(action) => state.request(action),
        Answer::Keep(action) => {
            state.dialog = Some(dialog);
            state.request(action);
        }
    }
}

/// The tags that `paths` have, each with how many of them have it, in
/// the order they come. `of` gives what is known of one, if anything.
fn tags_among(
    paths: &[PathBuf],
    of: impl Fn(&Path) -> Option<std::sync::Arc<ffss_core::tags::Tags>>,
) -> Vec<(String, usize)> {
    let mut had: Vec<(String, usize)> = Vec::new();
    for tags in paths.iter().filter_map(|path| of(path)) {
        for name in tags.given() {
            let same = |(was, _): &&mut (String, usize)| was.to_lowercase() == name.to_lowercase();
            match had.iter_mut().find(same) {
                Some((_, count)) => *count += 1,
                None => had.push((name, 1)),
            }
        }
    }
    had
}

/// Whether something is at `path`, as far as its disk says so at once.
fn is_there(path: &Path) -> bool {
    let path = path.to_owned();
    crate::state::soon(move || ffss_core::archive::exists(&path)).unwrap_or(true)
}

/// Asks for a tag to give `paths`, and offers to take off each of the
/// tags `had` that they have.
fn tag(
    ui: &mut Ui,
    paths: &[PathBuf],
    text: &mut String,
    fresh: &mut bool,
    had: &[(String, usize)],
) -> Answer {
    let mut answer = Answer::Open;
    let by = |tags: Vec<String>, add: bool| {
        Answer::Keep(Action::Start(Job::TagBy {
            paths: paths.to_vec(),
            tags,
            add,
        }))
    };
    ui.label(match paths {
        [one] => format!("The tags of {}:", folder_name(one)),
        many => format!("The tags of these {} items:", many.len()),
    });
    match had.is_empty() {
        true => {
            ui.weak("None");
        }
        false => {
            egui::Grid::new("tags-had").num_columns(3).show(ui, |ui| {
                for (name, count) in had {
                    ui.label(name);
                    match paths.len() {
                        1 => ui.label(""),
                        all if *count == all => ui.weak("all"),
                        all => ui.weak(format!("{count} of {all}")),
                    };
                    let r = ui.button("Take off");
                    let named = format!("Take off {name}");
                    r.widget_info(move || {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, &named)
                    });
                    if r.clicked() {
                        answer = by(vec![name.clone()], false);
                    }
                    ui.end_row();
                }
            });
        }
    }
    ui.add_space(6.0);
    ui.label("Give a tag:");
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text("A word of your own")
            .desired_width(f32::INFINITY),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "New tag"));
    if std::mem::take(fresh) {
        r.request_focus();
    }
    let names = ffss_core::tags::cleaned(std::iter::once(text.as_str()));
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let ok = !names.is_empty();
        if ui.add_enabled(ok, egui::Button::new("Give")).clicked() || (entered && ok) {
            // Two parted by a comma are two tags.
            answer = by(names.clone(), true);
            text.clear();
            *fresh = true;
        }
        if ui.button("Close").clicked() {
            answer = Answer::Cancel;
        }
    });
    if ffss_core::tags::REJECTED.eq_ignore_ascii_case(text.trim()) {
        ui.weak("Rejected goes with the stars: Edit > Stars and tags > Rejected");
    }
    answer
}

/// The ending of `name` that says which kind of archive it is, if it is
/// one ffss makes.
fn made_ending(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    // The longest that fits: `.tar.gz` before any shorter one.
    (ffss_core::archive::MAKES.iter().copied())
        .filter(|ending| lower.ends_with(ending) && lower.len() > ending.len())
        .max_by_key(|ending| ending.len())
}

/// The kinds of archive to choose from. Choosing one gives the name its
/// ending.
fn kinds(ui: &mut Ui, name: &mut String) {
    let now = made_ending(name);
    ui.horizontal_wrapped(|ui| {
        ui.weak("Kind:");
        for ending in ffss_core::archive::MAKES {
            let label = &ending[1..];
            if ui.selectable_label(now == Some(ending), label).clicked() {
                let stem = name.len() - now.map_or(0, str::len);
                name.truncate(stem);
                name.push_str(ending);
            }
        }
    });
    ui.add_space(2.0);
}

/// The boxes for the password of a new archive, which may be left
/// empty: then the archive is not locked. False while what is typed
/// cannot be used: the two are not the same, or the kind has no lock.
fn new_password(ui: &mut Ui, name: &str, password: &mut String, again: &mut String) -> bool {
    let secret = |ui: &mut Ui, text: &mut String, label: &'static str| {
        let r = ui.add(
            egui::TextEdit::singleline(text)
                .password(true)
                .desired_width(f32::INFINITY),
        );
        r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
    };
    ui.weak("A password to lock it with, or none:");
    secret(ui, password, "Password");
    if password.is_empty() {
        again.clear();
        ui.add_space(2.0);
        return true;
    }
    ui.weak("The password again:");
    secret(ui, again, "Password again");
    // A name without an ending is a ZIP archive.
    let lockable = matches!(made_ending(name), None | Some(".zip" | ".7z"));
    let wrong = match (lockable, password == again) {
        (false, _) => Some("Only a ZIP or a 7z archive can be locked with a password."),
        (true, false) if !again.is_empty() => Some("The two are not the same."),
        _ => None,
    };
    match wrong {
        Some(why) => drop(ui.colored_label(ui.visuals().error_fg_color, why)),
        None => drop(ui.weak(
            "Without it the archive cannot be opened, and nothing brings it back. \
             ffss keeps it until it is closed, and writes it nowhere.",
        )),
    }
    ui.add_space(2.0);
    lockable && password == again
}

/// The password of an archive that is locked with one.
fn unlock(ui: &mut Ui, archive: &Path, wrong: bool, text: &mut String, fresh: &mut bool) -> Answer {
    ui.label(format!("The password of {}:", folder_name(archive)));
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .password(true)
            .desired_width(f32::INFINITY),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Password"));
    if std::mem::take(fresh) {
        r.request_focus();
    }
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if wrong {
        ui.colored_label(ui.visuals().error_fg_color, "That password was not taken.");
    }
    ui.weak("It is kept until ffss is closed, and written nowhere.");
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        let ok = !text.is_empty();
        if ui.add_enabled(ok, egui::Button::new("Unlock")).clicked() || (entered && ok) {
            let password = Secret(std::mem::take(text));
            answer = Answer::Do(Action::Unlock(archive.to_owned(), password));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// The text box for a name, what is wrong with the name if something is,
/// and the buttons. `Do` carries nothing of its own: the caller knows
/// what the name is for.
/// The job that renames `path` to `name`, and with it the other files
/// of its folded row, each keeping its own ending.
fn renaming(path: &Path, with: &[PathBuf], name: &str) -> Job {
    let old = folder_name(path);
    let others: Vec<(PathBuf, String)> = (with.iter())
        .filter_map(|other| {
            let new = ffss_core::folded::renamed(&old, name, &folder_name(other))?;
            Some((other.clone(), new))
        })
        .collect();
    match others.is_empty() {
        true => Job::Rename {
            path: path.to_owned(),
            name: name.to_owned(),
        },
        false => {
            let mut names = vec![(path.to_owned(), name.to_owned())];
            names.extend(others);
            Job::RenameMany(names)
        }
    }
}

/// The box for the endings that lead a folded row, and the two ways to
/// set them: for the pane, or for every pane that never said.
fn fold_lead(ui: &mut Ui, text: &mut String, fresh: &mut bool) -> Answer {
    ui.label(
        "Files of the same name are one row, which shows the first of these endings that \
         one of them has. Where none has one, the largest file leads.",
    );
    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Endings"));
    if std::mem::take(fresh) {
        r.request_focus();
    }
    let lead = ffss_core::folded::lead_of(text);
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let mut answer = Answer::Open;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("For this pane").clicked() || entered {
            answer = Answer::Do(Action::SetFoldLead {
                lead: lead.clone(),
                usual: false,
            });
        }
        if ui.button("For all panes that never said").clicked() {
            answer = Answer::Do(Action::SetFoldLead {
                lead: lead.clone(),
                usual: true,
            });
        }
        if ui.button("The usual ones").clicked() {
            *text = ffss_core::folded::usual_lead().join(", ");
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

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
    // A server, named as `sftp://anna@nas.local/srv`.
    if let Some(far) = remote::typed(text) {
        return far;
    }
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
    ui.weak("sftp://name@machine is the home folder of name on another machine, over SSH.");
    ui.weak("davs://name@machine/folder is a folder on a WebDAV server, as Nextcloud has.");
    if let Some(why) = wrong {
        ui.colored_label(ui.visuals().error_fg_color, why.as_str());
    }
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let mut answer = Answer::Open;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("Go").clicked() || entered {
            let path = typed_path(from, text);
            // What is on a server is seen once the folder shows: asking
            // here would hold up the window.
            // Nor is a disk waited for that does not answer.
            match remote::is_inside(&path) || is_there(&path) {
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

/// A text box that takes the keys when it is new, with its label for
/// the tests and for screen readers.
fn text_box(ui: &mut Ui, text: &mut String, fresh: &mut bool, label: &str) -> egui::Response {
    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
    let named = label.to_owned();
    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, &named));
    if std::mem::take(fresh) {
        r.request_focus();
    }
    r
}

/// How many new names the question about renaming many lists, at most.
const RENAMES_LISTED: usize = 500;

fn rename_many(
    ui: &mut Ui,
    paths: &[PathBuf],
    dates: &[Option<std::time::SystemTime>],
    rule: &mut ffss_core::rename::Rule,
    lines: &mut Option<String>,
    fresh: &mut bool,
) -> Answer {
    use ffss_core::rename::{self, Case};
    ui.label(format!("New names for these {} items.", paths.len()));
    ui.add_space(4.0);
    let mut by_lines = lines.is_some();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut by_lines, false, "By a rule");
        ui.selectable_value(&mut by_lines, true, "One name to a line")
            .on_hover_text("Write the new names by hand, one to a line, as in a text editor");
    });
    match (by_lines, lines.is_some()) {
        (true, false) => *lines = Some(rename::as_lines(paths)),
        (false, true) => *lines = None,
        _ => {}
    }
    let mut entered = false;
    let names = match lines {
        Some(text) => {
            let height =
                (paths.len().min(16) as f32) * ui.text_style_height(&egui::TextStyle::Monospace);
            let r = ui.add(
                egui::TextEdit::multiline(text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .min_size(egui::vec2(0.0, height)),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, "New names")
            });
            if std::mem::take(fresh) {
                r.request_focus();
            }
            rename::from_lines(paths, text)
        }
        None => {
            egui::Grid::new("rename-many")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Find:");
                    let r = text_box(ui, &mut rule.find, fresh, "Find");
                    entered |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.end_row();
                    ui.label("Replace with:");
                    let r = text_box(ui, &mut rule.with, &mut false, "Replace with");
                    entered |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.end_row();
                    ui.label("");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut rule.regex, "Regex").on_hover_text(
                            "Find is a regular expression: $1, $2 and on in the new text are its groups",
                        );
                        ui.checkbox(&mut rule.any_case, "Any case")
                            .on_hover_text("Large and small letters are the same to Find");
                        ui.checkbox(&mut rule.ending_too, "Ending too")
                            .on_hover_text("What is found is replaced in the ending of the name too");
                    });
                    ui.end_row();
                    ui.label("Letters:");
                    egui::ComboBox::from_id_salt("rename-case")
                        .selected_text(rule.case.label())
                        .show_ui(ui, |ui| {
                            for case in Case::ALL {
                                ui.selectable_value(&mut rule.case, case, case.label());
                            }
                        });
                    ui.end_row();
                    ui.label("{n}:");
                    ui.horizontal(|ui| {
                        ui.label("starts at");
                        ui.add(egui::DragValue::new(&mut rule.start));
                        ui.label("steps by");
                        ui.add(egui::DragValue::new(&mut rule.step));
                        ui.label("digits");
                        ui.add(egui::DragValue::new(&mut rule.digits).range(0..=12))
                            .on_hover_text("0: as many as the last number has");
                    });
                    ui.end_row();
                });
            ui.weak(
                "With Find empty, the whole name but its ending is replaced. In the new name {n} \
                 is a number that counts the files, {name} the old name without its ending, \
                 {ext} the ending, {parent} the folder, {date} and {time} when it was changed.",
            );
            rename::names(paths, dates, rule)
        }
    };
    let names = match names {
        Ok(names) => names,
        Err(why) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            Vec::new()
        }
    };
    let changed = names
        .iter()
        .filter(|(path, name)| folder_name(path) != *name)
        .count();
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .max_height(220.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (path, name) in names.iter().take(RENAMES_LISTED) {
                let old = folder_name(path);
                match old == *name {
                    true => ui.weak(format!("{old} stays")),
                    false => ui.label(format!("{old} becomes {name}")),
                };
            }
            if names.len() > RENAMES_LISTED {
                ui.weak(format!("and {} more", names.len() - RENAMES_LISTED));
            }
        });
    let wrong = match changed {
        0 => None,
        _ => ops::check_names(&names).err(),
    };
    if let Some(why) = &wrong {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    let ok = wrong.is_none() && changed > 0;
    let mut answer = Answer::Open;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let go = format!("Rename {changed}");
        if ui.add_enabled(ok, egui::Button::new(go)).clicked() || (entered && ok) {
            answer = Answer::Do(Action::Start(Job::RenameMany(names.clone())));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// The question which names to select: a pattern, what one may hold,
/// and the patterns used before.
fn select(
    ui: &mut Ui,
    pattern: &mut String,
    add: bool,
    fresh: &mut bool,
    lately: &[String],
) -> Answer {
    ui.label(match add {
        true => "Select the names that match:",
        false => "Take the names out of the selection that match:",
    });
    let id = ui.scope_id().with("pattern");
    let r = ui.add(
        egui::TextEdit::singleline(pattern)
            .id(id)
            .desired_width(f32::INFINITY),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Pattern"));
    if std::mem::take(fresh) {
        r.request_focus();
        // All of it is selected, so that typing replaces it.
        let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = CCursor::new(pattern.chars().count());
        let range = CCursorRange::two(CCursor::new(0), end);
        edit.cursor.set_char_range(Some(range));
        egui::TextEdit::store_state(ui.ctx(), id, edit);
    }
    ui.weak(
        "* is any run of characters and ? is one, as in *.jpg or img_????.*. \
         A text without them is looked for anywhere in a name. \
         Put ; between several, as in *.jpg;*.png.",
    );
    let asks = |pattern: &str| {
        Answer::Do(Action::SelectMatching {
            pattern: pattern.to_owned(),
            add,
        })
    };
    let mut answer = Answer::Open;
    if !lately.is_empty() {
        ui.add_space(4.0);
        ui.label("Used lately:");
        ui.horizontal_wrapped(|ui| {
            for used in lately {
                if ui.button(used).clicked() {
                    answer = asks(used);
                }
            }
        });
    }
    let ok = !ffss_core::pattern::Pattern::new(pattern).is_empty();
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let go = match add {
            true => "Select",
            false => "Deselect",
        };
        if ui.add_enabled(ok, egui::Button::new(go)).clicked() || (entered && ok) {
            answer = asks(pattern);
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

fn open_with(
    ui: &mut Ui,
    path: &Path,
    program: &mut String,
    always: &mut bool,
    fresh: &mut bool,
    lately: &[String],
) -> Answer {
    ui.label(format!("The program to open {} with:", folder_name(path)));
    let r = text_box(ui, program, fresh, "Program");
    ui.weak(match cfg!(target_os = "macos") {
        true => "The name of an application, as in TextEdit.",
        false => "A command, as in gimp or code --new-window. The file goes after it.",
    });
    let mut answer = Answer::Open;
    if !lately.is_empty() {
        ui.add_space(4.0);
        ui.label("Used lately:");
        ui.horizontal_wrapped(|ui| {
            for used in lately {
                if ui.button(used).clicked() {
                    answer = Answer::Do(Action::OpenWith {
                        path: path.to_owned(),
                        program: used.clone(),
                        always: *always,
                    });
                }
            }
        });
    }
    let ok = !program.trim().is_empty();
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    ui.add_space(4.0);
    // What the row of the table will name: the end of the name.
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let kind = match name.as_deref().and_then(|n| n.rsplit_once('.')) {
        Some((start, end)) if !start.is_empty() && !end.is_empty() => {
            format!("files that end in .{}", end.to_lowercase())
        }
        _ => "files of this name".to_owned(),
    };
    ui.checkbox(always, format!("Always open {kind} with it"))
        .on_hover_text("Adds a row to Edit > File types, where it can be changed and taken away");
    ui.horizontal(|ui| {
        if ui.add_enabled(ok, egui::Button::new("Open")).clicked() || (entered && ok) {
            answer = Answer::Do(Action::OpenWith {
                path: path.to_owned(),
                program: program.clone(),
                always: *always,
            });
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// A time as the Files pane shows one, to the second.
fn when(time: Option<std::time::SystemTime>) -> String {
    match time {
        Some(t) => ffss_core::info::when_text(t),
        None => "not known".to_owned(),
    }
}

/// A text box in a row of the Properties, with its name for the tests
/// and for screen readers.
fn edit_box(ui: &mut Ui, text: &mut String, label: &str, width: f32) {
    let r = ui.add(egui::TextEdit::singleline(text).desired_width(width));
    let named = label.to_owned();
    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, &named));
}

fn properties(
    ui: &mut Ui,
    path: &Path,
    info: &Option<Result<ffss_core::info::Info, String>>,
    mode: &mut u32,
    edits: &mut Edits,
) -> Answer {
    let info = match info {
        None => {
            ui.spinner();
            return Answer::Open;
        }
        Some(Err(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return match ui.button("Close").clicked() {
                true => Answer::Cancel,
                false => Answer::Open,
            };
        }
        Some(Ok(info)) => info,
    };
    ui.label(RichText::new(folder_name(path)).strong());
    ui.add_space(4.0);
    egui::Grid::new("properties").num_columns(2).show(ui, |ui| {
        let row = |ui: &mut Ui, what: &str, text: String| {
            ui.weak(what);
            ui.label(text);
            ui.end_row();
        };
        row(ui, "Kind", info.kind.to_owned());
        row(
            ui,
            "Where",
            path.parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        );
        if let Some(target) = &info.target {
            row(ui, "Leads to", target.display().to_string());
        }
        if let Some(bytes) = info.size {
            let exact = ffss_core::size::thousands(bytes);
            row(
                ui,
                "Size",
                format!("{} ({exact} bytes)", ffss_core::size::human(bytes)),
            );
        }
        if let Some(n) = info.inside {
            row(
                ui,
                "Holds",
                match n {
                    1 => "1 item".to_owned(),
                    n => format!("{} items", ffss_core::size::thousands(n as u64)),
                },
            );
        }
        // What is on a server keeps the dates and the owner the server
        // gave it.
        let here = !remote::is_inside(path);
        if here {
            ui.weak("Changed");
            edit_box(ui, &mut edits.modified, "Date changed", 160.0);
            ui.end_row();
            ui.weak("Read");
            edit_box(ui, &mut edits.accessed, "Date read", 160.0);
            ui.end_row();
        } else {
            row(ui, "Changed", when(info.modified));
            row(ui, "Read", when(info.accessed));
        }
        row(ui, "Made", when(info.created));
        match (&info.owner, &info.group) {
            (Some(_), Some(_)) if here && cfg!(unix) => {
                ui.weak("Belongs to");
                ui.horizontal(|ui| {
                    edit_box(ui, &mut edits.owner, "Belongs to user", 100.0);
                    ui.weak("group");
                    edit_box(ui, &mut edits.group, "Belongs to group", 100.0);
                });
                ui.end_row();
            }
            (Some(owner), Some(group)) => row(ui, "Belongs to", format!("{owner}, group {group}")),
            _ => {}
        }
        // What other programs gave the file: shown, not changed here.
        let given = &info.tags;
        if !given.tags.is_empty() {
            ui.weak("Tags");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let colors = ffss_ui::theme::colors(ui.ctx());
                crate::tags::dots(ui, given, &colors);
                ui.label(given.names());
            });
            ui.end_row();
        }
        if given.rating > 0 {
            let of_five = crate::tags::stars_of_five(given);
            row(ui, "Stars", format!("{} ({of_five})", given.stars()));
        }
        if let Some(comment) = &given.comment {
            row(ui, "Comment", comment.clone());
        }
    });
    let jobs = edits.jobs(info);
    match &jobs {
        Err(which) => {
            let wrong = format!("{which} is not a date. Write it as 2026-11-29 08:15:00");
            ui.colored_label(ui.visuals().error_fg_color, wrong);
        }
        Ok(jobs) if jobs.iter().any(|job| matches!(job, Job::Owner { .. })) => {
            ui.weak("Only the administrator may give a file to another user: ffss asks.");
        }
        Ok(_) => {}
    }
    ui.add_space(6.0);
    // A link's own permissions mean nothing: what it leads to has them.
    let can_change = info.target.is_none();
    if can_change && cfg!(unix) {
        ui.label(format!(
            "Who may use it: {}",
            ffss_core::info::mode_text(*mode)
        ));
        egui::Grid::new("mode").num_columns(4).show(ui, |ui| {
            ui.label("");
            for what in ["Read", "Write", "Run"] {
                ui.weak(what);
            }
            ui.end_row();
            for (who, shift) in [("Owner", 6), ("Group", 3), ("Others", 0)] {
                ui.label(who);
                for bit in [4, 2, 1] {
                    let flag = bit << shift;
                    let mut on = *mode & flag != 0;
                    let r = ui.checkbox(&mut on, "");
                    let named = format!(
                        "{who} may {}",
                        match bit {
                            4 => "read",
                            2 => "write",
                            _ => "run",
                        }
                    );
                    r.widget_info(move || {
                        egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &named)
                    });
                    if r.changed() {
                        *mode ^= flag;
                    }
                }
                ui.end_row();
            }
        });
    } else if can_change {
        let mut read_only = *mode & 0o200 == 0;
        if ui.checkbox(&mut read_only, "Read-only").changed() {
            *mode = if read_only { 0o444 } else { 0o644 };
        }
    }
    // Who may use it first, then its dates, and who it belongs to
    // last: after that it may be another's to change.
    let mut all = Vec::new();
    if can_change && *mode != info.mode {
        all.push(Job::Permissions {
            path: path.to_owned(),
            mode: *mode,
        });
    }
    let dates_right = jobs.is_ok();
    all.extend(jobs.unwrap_or_default());
    let changed = dates_right && !all.is_empty();
    let mut answer = Answer::Open;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(changed, egui::Button::new("Apply"))
            .clicked()
        {
            answer = Answer::Do(Action::StartAll(all));
        }
        if ui.button("Close").clicked() {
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
/// What a server has to be told to be signed in to: whether to trust
/// it, a password, or the passphrase of a key.
fn sign_in(
    ui: &mut Ui,
    server: &Server,
    ask: &Ask,
    answers: &mut Answers,
    text: &mut String,
    fresh: &mut bool,
) -> Answer {
    let host = &server.host;
    let mut answer = Answer::Open;
    let go = |answers: Answers| Answer::Do(Action::SignIn(server.clone(), answers));
    // The box for what is secret, shown as dots. True when Enter was
    // pressed in it.
    let mut secret = |ui: &mut Ui, text: &mut String, label: &str| {
        let r = ui.add(
            egui::TextEdit::singleline(text)
                .password(true)
                .desired_width(f32::INFINITY),
        );
        let named = label.to_owned();
        r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, &named));
        if std::mem::take(fresh) {
            r.request_focus();
        }
        r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    };
    let wrong = |ui: &mut Ui, what: &str| {
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!("That {what} was not taken."),
        );
    };
    match ask {
        Ask::Trust { fingerprint, kind } => {
            ui.label(format!(
                "ffss has not signed in to {host} before. It shows this key:"
            ));
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{kind} {fingerprint}")).monospace());
            ui.add_space(4.0);
            ui.weak(
                "If the owner of the machine gave you its fingerprint, compare the two. \
                 Trusting it writes the key into ~/.ssh/known_hosts, and a machine that \
                 shows another key later is refused.",
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Trust and sign in").clicked() {
                    let mut answers = answers.clone();
                    answers.trust = Some(fingerprint.clone());
                    answer = go(answers);
                }
                if ui.button("Cancel").clicked() {
                    answer = Answer::Cancel;
                }
            });
        }
        Ask::Password {
            user,
            wrong: was_wrong,
        } => {
            ui.label(format!("The password of {user} on {host}:"));
            let entered = secret(ui, text, "Password");
            if *was_wrong {
                wrong(ui, "password");
            }
            ui.weak("It is kept until ffss is closed, and written nowhere.");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let ok = !text.is_empty();
                if ui.add_enabled(ok, egui::Button::new("Sign in")).clicked() || (entered && ok) {
                    let mut answers = answers.clone();
                    answers.password = Some(std::mem::take(text));
                    answer = go(answers);
                }
                if ui.button("Cancel").clicked() {
                    answer = Answer::Cancel;
                }
            });
        }
        Ask::Passphrase {
            key,
            wrong: was_wrong,
        } => {
            ui.label(format!(
                "The passphrase of the key {}, to sign in to {host}:",
                key.display()
            ));
            let entered = secret(ui, text, "Passphrase");
            if *was_wrong {
                wrong(ui, "passphrase");
            }
            ui.weak("It is kept until ffss is closed, and written nowhere.");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let ok = !text.is_empty();
                if ui.add_enabled(ok, egui::Button::new("Sign in")).clicked() || (entered && ok) {
                    let mut answers = answers.clone();
                    answers.passphrases.retain(|(of, _)| of != key);
                    answers
                        .passphrases
                        .push((key.clone(), std::mem::take(text)));
                    answer = go(answers);
                }
                if ui.button("Use a password instead").clicked() {
                    let mut answers = answers.clone();
                    answers.passphrases.retain(|(of, _)| of != key);
                    answers.no_locked_keys = true;
                    answer = go(answers);
                }
                if ui.button("Cancel").clicked() {
                    answer = Answer::Cancel;
                }
            });
        }
    }
    answer
}

/// The question about a folder whose disk is short of room.
fn no_room(
    ui: &mut Ui,
    short: &ffss_core::disks::Short,
    checked: &crate::state::Checked,
) -> Answer {
    use ffss_core::size::human;
    let name = folder_name(&checked.to);
    let verb = match &checked.plan {
        Some(plan) if plan.moves(&checked.to) => "Move",
        _ => "Copy",
    };
    ui.label(format!(
        "The disk of {name} has {} free, and this needs {}.",
        human(short.free),
        human(short.needs)
    ));
    if short.folders > 1 {
        ui.weak(format!(
            "That is for the {} folders on that disk that are copied to, together.",
            short.folders
        ));
    }
    ui.add_space(4.0);
    ui.weak(
        "Copied all the same, it stops when the disk is full, and what was copied by \
         then stays there. Make room first, or copy less.",
    );
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        if ui.button(format!("{verb} all the same")).clicked() {
            answer = Answer::Do(Action::Checked(Box::new(checked.clone())));
        }
        if ui.button(format!("Not to {name}")).clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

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
                how: Clash::Replace.into(),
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

fn purge(ui: &mut Ui, items: &[ffss_core::trashed::Item]) -> Answer {
    ui.label(match items.len() {
        1 => "Delete this from the trash, for good?".to_owned(),
        n => format!("Delete these {n} items from the trash, for good?"),
    });
    names(ui, items.iter().map(|item| item.shown()));
    ui.add_space(4.0);
    ui.label("A folder goes with everything in it. This cannot be taken back.");
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        let delete = RichText::new("Delete").color(ui.visuals().error_fg_color);
        if ui.button(delete).clicked() {
            answer = Answer::Do(Action::Start(Job::Purge(items.to_vec())));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

fn empty_trash(ui: &mut Ui) -> Answer {
    ui.label("Delete everything in the trash, for good?");
    ui.add_space(4.0);
    ui.label(
        "This is the trash of the whole system: what other programs moved there goes \
         too. It cannot be taken back.",
    );
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        let empty = RichText::new("Empty the trash").color(ui.visuals().error_fg_color);
        if ui.button(empty).clicked() {
            answer = Answer::Do(Action::Start(Job::EmptyTrash));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// Asks whether to close while `running` tasks run, or with these files
/// `unsaved`. Once the user said so (`leaving`), says what it waits for.
fn leave(ui: &mut Ui, running: usize, unsaved: &[PathBuf], leaving: bool) -> Answer {
    let tasks = match running {
        1 => "1 task".to_owned(),
        n => format!("{n} tasks"),
    };
    let mut answer = Answer::Open;
    if leaving {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("ffss closes once {tasks} stopped."));
        });
        ui.add_space(4.0);
        ui.weak("Closed now, a file that is being copied can be left half copied.");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let now = RichText::new("Close now").color(ui.visuals().error_fg_color);
            if ui.button(now).clicked() {
                answer = Answer::Do(Action::LeaveNow);
            }
            if ui.button("Stay open").clicked() {
                answer = Answer::Cancel;
            }
        });
        return answer;
    }
    if running > 0 {
        ui.label(format!(
            "{tasks} not done yet. Closing stops what runs: what was copied whole stays, and \
             the rest is not done."
        ));
        ui.add_space(4.0);
    }
    if !unsaved.is_empty() {
        ui.label(
            "These files were changed by the program they were opened with, and not put back \
             where they came from. Closing ffss deletes the changed files:",
        );
        for path in unsaved.iter().take(8) {
            ui.weak(path.display().to_string());
        }
        if unsaved.len() > 8 {
            ui.weak(format!("and {} more", unsaved.len() - 8));
        }
        ui.add_space(4.0);
    }
    ui.horizontal(|ui| {
        let close = match (running, unsaved.is_empty()) {
            (0, true) => "Close",
            (0, false) => "Close without the changes",
            _ => "Stop and close",
        };
        let close = RichText::new(close).color(ui.visuals().error_fg_color);
        if ui.button(close).clicked() {
            answer = Answer::Do(Action::Leave);
        }
        if ui.button("Stay open").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// What was typed as a limit: nothing is no limit, and a number up to
/// `most` is that many. Err when it is neither.
fn typed_limit(text: &str, most: u32) -> Result<Option<u32>, ()> {
    match text.trim() {
        "" => Ok(None),
        number => match number.parse::<u32>() {
            Ok(n) if n <= most => Ok(Some(n)),
            _ => Err(()),
        },
    }
}

fn kept(
    ui: &mut Ui,
    gigabytes: &mut String,
    percent: &mut String,
    keep: &mut bool,
    days: &mut String,
    usage: &[ffss_core::kept::Usage],
) -> Answer {
    ui.label(
        "A file that a copy or a move replaces is kept on its disk, so that the change \
         can be undone. So is a copy that was undone, to do it again. Kept files are \
         taken away when ffss starts, unless the history is kept.",
    );
    ui.add_space(4.0);
    let now: Vec<_> = usage.iter().filter(|disk| disk.bytes > 0).collect();
    if now.is_empty() {
        ui.label("Nothing is kept now.");
    }
    for disk in now {
        ui.label(format!(
            "Kept now on {}: {}",
            disk.disk.display(),
            ffss_core::size::human(disk.bytes)
        ));
    }
    ui.add_space(4.0);
    let limit = |ui: &mut Ui, text: &mut String, before: &str, name: &str, after: &str| {
        ui.horizontal(|ui| {
            ui.label(before);
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(48.0));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
            ui.label(after);
        });
    };
    limit(ui, gigabytes, "At most", "Gigabytes", "GB on a disk,");
    limit(
        ui,
        percent,
        "and at most",
        "Percent",
        "% of the room that is free on it.",
    );
    ui.weak("Leave one empty for no limit of that kind.");
    ui.add_space(4.0);
    ui.label(
        "When the kept files of a disk take more, the oldest are let go of. The changes \
         they were kept for cannot be undone after that.",
    );
    ui.add_space(4.0);
    ui.checkbox(keep, "Keep the history when ffss closes")
        .on_hover_text(crate::KEEP_HINT);
    ui.add_enabled_ui(*keep, |ui| {
        limit(ui, days, "Forget a change after", "Days", "days.");
    });
    let limits = typed_limit(gigabytes, u32::MAX)
        .and_then(|gb| Ok((gb, typed_limit(percent, 100)?, typed_limit(days, 36_500)?)))
        .map(|(gigabytes, percent, days)| {
            let limits = ffss_core::kept::Limits {
                gigabytes,
                percent: percent.map(|p| p as u8),
            };
            (limits, days)
        });
    if limits.is_err() {
        ui.colored_label(
            ui.visuals().error_fg_color,
            "A limit is a whole number, and a percentage is 100 at most",
        );
    }
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        let apply = ui.add_enabled(limits.is_ok(), egui::Button::new("Apply"));
        if let (true, Ok((limits, days))) = (apply.clicked(), limits) {
            answer = Answer::Do(Action::SetKept {
                limits,
                keep: *keep,
                days,
            });
        }
        if ui.button("Free them now").clicked() {
            answer = Answer::Do(Action::FreeKept);
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

fn as_admin(ui: &mut Ui, job: &Job, why: &str) -> Answer {
    ui.label("You may not do this here:");
    ui.label(RichText::new(job.title()).strong());
    if !why.is_empty() {
        ui.weak(why);
    }
    ui.add_space(4.0);
    ui.label(
        "The administrator of this computer may. The system asks for the password, and \
         ffss does this one thing as the administrator.",
    );
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        if ui.button("Do it as the administrator").clicked() {
            answer = Answer::Do(Action::AsAdmin(job.clone()));
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// A copy or a move that found names already there.
struct Clashing<'a> {
    from: &'a [PathBuf],
    to: &'a Path,
    moving: bool,
    /// The names that are there.
    there: &'a [String],
    /// What is known of the two that have each of them.
    sides: &'a [Sides],
    /// Whether copies are read again, as the user has set.
    verify: bool,
    /// Whether a file there that has other names is written into, as
    /// the user ticked.
    into: bool,
    /// What the Copy to dialogue said of it, when it asked for it.
    plan: Option<&'a crate::copyto::Plan>,
}

impl Clashing<'_> {
    /// Whether links are made, not copies.
    fn links(&self) -> bool {
        self.plan.is_some_and(|plan| plan.deed.links())
    }

    /// `copied`, as in `The other 2 are copied whatever you choose`.
    fn done(&self) -> &'static str {
        match (self.links(), self.moving) {
            (true, _) => "linked",
            (false, true) => "moved",
            (false, false) => "copied",
        }
    }

    /// What the button that starts it says.
    fn go(&self) -> &'static str {
        match (self.links(), self.moving) {
            (true, _) => "Link them",
            (false, true) => "Move them",
            (false, false) => "Copy them",
        }
    }

    /// Starts the copy or the move, done as `how` says.
    fn job(&self, how: How) -> Action {
        if let Some(plan) = self.plan {
            let how = How {
                verify: plan.verify,
                into: self.into && !plan.deed.links(),
                ..how
            };
            let job = plan.job(self.from.to_vec(), self.to.to_owned(), how);
            return Action::StartPlanned(job, plan.clone());
        }
        let how = How {
            verify: self.verify,
            into: self.into,
            ..how
        };
        Action::Start(transfer_job(
            self.from.to_vec(),
            self.to.to_owned(),
            self.moving,
            how,
        ))
    }
}

/// How large and how old the two that have one name are, in a line:
/// `Here: 12 KB, 2026-05-03 14:02 (newer) · there: 10 KB, 2026-05-01 09:00`.
fn sides_text(sides: &Sides) -> String {
    let side = |side: Side| match (side.size, side.modified) {
        (Some(size), Some(at)) => format!("{}, {}", size::human(size), panes::when(at)),
        (Some(size), None) => size::human(size),
        (None, Some(at)) => panes::when(at),
        (None, None) => "not known".to_owned(),
    };
    let (here, there) = (sides.here.modified, sides.there.modified);
    let newer = |is: bool| if is { " (newer)" } else { "" };
    let names = match sides.there.names {
        0 | 1 => String::new(),
        n => format!(", {n} names"),
    };
    format!(
        "Here: {}{} · there: {}{}{names}",
        side(sides.here),
        newer(here.zip(there).is_some_and(|(here, there)| here > there)),
        side(sides.there),
        newer(here.zip(there).is_some_and(|(here, there)| there > here)),
    )
}

/// Says which of the files there have other names (hard links), and
/// asks whether such a file is written into, so that its other names
/// get the new content too. It also asks when a folder is put into a
/// folder: what the files in that one are is not looked at before.
/// Nothing is drawn when neither is so.
fn other_names(ui: &mut Ui, about: &Clashing<'_>, into: &mut bool) {
    // A link takes a name over, and is written into nothing.
    if about.links() {
        return;
    }
    let sides = about.sides;
    let linked = (sides.iter())
        .filter(|sides| sides.there.names > 1 && !sides.here.folder)
        .count();
    let folders = (sides.iter()).any(|sides| sides.here.folder && sides.there.folder);
    if linked == 0 && !folders {
        return;
    }
    ui.add_space(4.0);
    if linked > 0 {
        ui.label(match (linked, sides.len()) {
            (1, 1) => "The file there has other names (hard links).".to_owned(),
            (1, _) => "One of the files there has other names (hard links).".to_owned(),
            (n, _) => format!("{n} of the files there have other names (hard links)."),
        });
        ui.weak(
            "Replaced, it is a new file under this name, and the other names keep the old one.",
        );
    }
    ui.checkbox(into, "Write into files that have other names")
        .on_hover_text(
            "A file there that has other names stays the same file and gets the new \
             content, so each of its names has it. That cannot be undone. Not ticked, the \
             new file takes this name only, and the other names keep the old file",
        );
}

/// How many rows of names are shown at once when each is asked about.
const ROWS_SHOWN: f32 = 6.0;

/// The question about names that are there, one answer for each name.
fn clash_each(
    ui: &mut Ui,
    about: &Clashing<'_>,
    each: &mut [Clash],
    choosing: &mut bool,
    into: &mut bool,
) -> Answer {
    let there = about.there;
    ui.label(match there.len() {
        1 => format!("This name is already in {}:", folder_name(about.to)),
        n => format!(
            "These {n} names are already in {}. Choose for each:",
            folder_name(about.to)
        ),
    });
    const CHOICES: [(Clash, &str, &str); 4] = [
        (
            Clash::Skip,
            "Skip",
            "Leave what is there, and leave this where it is",
        ),
        (
            Clash::Replace,
            "Replace",
            "It takes the place of the file there. A folder is put into the folder there",
        ),
        (
            Clash::Newer,
            "If newer",
            "It takes the place of the file there only when it was changed later. Of a \
             folder, each file that is newer than the one there",
        ),
        (
            Clash::KeepBoth,
            "Keep both",
            "It arrives under another name, as in notes (2).txt",
        ),
    ];
    if there.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.weak("All of them:");
            for (clash, label, hint) in [
                (Clash::Skip, "Skip all", CHOICES[0].2),
                (Clash::Replace, "Replace all", CHOICES[1].2),
                (Clash::Newer, "All if newer", CHOICES[2].2),
                (Clash::KeepBoth, "Keep all both", CHOICES[3].2),
            ] {
                if ui.button(label).on_hover_text(hint).clicked() {
                    each.fill(clash);
                }
            }
        });
    }
    ui.add_space(4.0);
    let line = ui.text_style_height(&egui::TextStyle::Body);
    let row = ui.spacing().interact_size.y.max(line) + ui.spacing().item_spacing.y + line;
    egui::ScrollArea::vertical()
        .max_height(ROWS_SHOWN * (row + ui.spacing().item_spacing.y))
        .auto_shrink([false, true])
        .show_rows(ui, row, there.len(), |ui, rows| {
            for n in rows {
                ui.horizontal(|ui| {
                    for (clash, label, hint) in CHOICES {
                        ui.selectable_value(&mut each[n], clash, label)
                            .on_hover_text(hint);
                    }
                    let name = RichText::new(&there[n]).strong();
                    ui.add(egui::Label::new(name).truncate());
                });
                let sides = about.sides.get(n).copied().unwrap_or_default();
                let known = RichText::new(sides_text(&sides)).weak();
                ui.add(egui::Label::new(known).truncate());
            }
        });
    other_names(ui, about, into);
    ui.add_space(4.0);
    let mut answer = Answer::Open;
    ui.horizontal(|ui| {
        if ui.button(about.go()).clicked() {
            let each = there.iter().cloned().zip(each.iter().copied()).collect();
            answer = Answer::Do(about.job(How {
                each,
                ..How::default()
            }));
        }
        if ui
            .button("One answer for all")
            .on_hover_text("Back to one answer for all of these names")
            .clicked()
        {
            *choosing = false;
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}

/// The question about names that are there, one answer for all.
fn clash(ui: &mut Ui, about: &Clashing<'_>, choosing: &mut bool, into: &mut bool) -> Answer {
    let (from, to, there) = (about.from, about.to, about.there);
    ui.label(match there.len() {
        1 => format!("This name is already in {}:", folder_name(to)),
        n => format!("These {n} names are already in {}:", folder_name(to)),
    });
    names(ui, there.iter().cloned());
    ui.add_space(4.0);
    let rest = from.len() - there.len().min(from.len());
    if rest > 0 {
        let verb = about.done();
        ui.weak(match rest {
            1 => format!("The other one is {verb} whatever you choose."),
            n => format!("The other {n} are {verb} whatever you choose."),
        });
    }
    other_names(ui, about, into);
    let mut answer = Answer::Open;
    let job = |clash: Clash| about.job(clash.into());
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
        let older = ui.button("Replace older").on_hover_text(
            "As Replace, but a file only takes the place of one that was changed earlier. \
             A file there that is as new or newer stays, and the one here stays where it is",
        );
        if older.clicked() {
            answer = Answer::Do(job(Clash::Newer));
        }
        let each = ui.button("Choose for each…").on_hover_text(
            "Say for each name what happens, and see how large and how old both are",
        );
        if each.clicked() {
            *choosing = true;
        }
        if ui.button("Cancel").clicked() {
            answer = Answer::Cancel;
        }
    });
    answer
}
