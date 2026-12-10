//! Copy to…: a copy that is asked about first. The dialogue says which
//! Files panes the selected files go to, whether copies, hard links or
//! links are made of them, whether the folders are done one by one, what
//! happens to names that are already there, and whether a report of it
//! all is shown at the end or written to a file. A name filter, such as
//! `*.jpg`, copies only the files whose names match, also those in
//! folders (`ffss_core::only`); it is typed each time, and not kept.
//!
//! Before anything is copied, the room of each disk copied to is held
//! against what goes there (`ffss_core::disks::short`): where it is less,
//! the user is asked whether that folder is copied to all the same.
//!
//! The plain copy to the other pane stays as it is: this is a command of
//! its own, for the user who gives it a key.
//!
//! What the dialogue asks for is an [`Order`]. Each folder of it is a
//! task of its own, started as any copy is (`AppState::copy_to`): the
//! names that are there are looked for first, and asked about with the
//! same question a paste asks, where the order says to ask. The tasks of
//! one order are held together as a [`Batch`], and when the last of them
//! is over, the batch is a report (`ffss_core::report`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use egui::{RichText, Ui};
use ffss_core::ops::{Clash, How, Job, Outcome};
use ffss_core::report::{Deed, Met, Part, Report, Seen};
use serde::{Deserialize, Serialize};

use crate::panes::folder_name;
use crate::state::{AppState, Sides};

/// What happens to the names that are already in a folder copied to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Conflict {
    /// The user is asked, before the copy starts, for all of them or
    /// for each.
    #[default]
    Ask,
    Skip,
    Replace,
    /// Replaced when what is there is older.
    Newer,
    KeepBoth,
}

impl Conflict {
    const ALL: [Conflict; 5] = [
        Conflict::Ask,
        Conflict::Skip,
        Conflict::Replace,
        Conflict::Newer,
        Conflict::KeepBoth,
    ];

    /// What is done without a question. None when the user is asked.
    pub fn clash(self) -> Option<Clash> {
        match self {
            Conflict::Ask => None,
            Conflict::Skip => Some(Clash::Skip),
            Conflict::Replace => Some(Clash::Replace),
            Conflict::Newer => Some(Clash::Newer),
            Conflict::KeepBoth => Some(Clash::KeepBoth),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Conflict::Ask => "Ask",
            Conflict::Skip => "Skip",
            Conflict::Replace => "Overwrite",
            Conflict::Newer => "Overwrite older",
            Conflict::KeepBoth => "Keep both",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Conflict::Ask => {
                "Before anything is copied, the names that are already there are listed for \
                 each folder, and you say what happens to them: to all, or to each"
            }
            Conflict::Skip => "What is there stays, and that one is not copied",
            Conflict::Replace => {
                "A file takes the place of the file there. A folder is put into the folder \
                 there, and what else is in that one stays"
            }
            Conflict::Newer => {
                "As Overwrite, but a file only takes the place of one that was changed \
                 earlier. A file there that is as new or newer stays"
            }
            Conflict::KeepBoth => "What arrives gets another name, as in notes (2).txt",
        }
    }
}

/// What the dialogue was set to: kept for the next time it opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub deed: Deed,
    pub conflict: Conflict,
    /// Whether the folders are copied to one after the other, each
    /// waiting for the copies before it.
    pub one_by_one: bool,
    /// Whether each copy is read again and held against its file.
    pub verify: bool,
    /// Whether the report is shown in a window at the end.
    pub show_report: bool,
    /// Whether the report is written to a file in the folder copied
    /// from, and in each folder copied to.
    pub report_at_origin: bool,
    pub report_at_targets: bool,
    /// Whether there is a report only of a copy in which a name was
    /// already there or something went wrong.
    pub report_only_notable: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            deed: Deed::Copy,
            conflict: Conflict::Ask,
            one_by_one: false,
            verify: false,
            show_report: true,
            report_at_origin: false,
            report_at_targets: false,
            report_only_notable: false,
        }
    }
}

/// What goes with one folder of an order on its way to being a task:
/// through the look for names that are there, and through the question
/// about them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The batch the task belongs to.
    pub batch: u64,
    pub deed: Deed,
    pub conflict: Conflict,
    pub one_by_one: bool,
    pub verify: bool,
    /// The folder the files are moved into, when they are moved: the
    /// last of the order. The others get a copy.
    pub move_to: Option<PathBuf>,
    /// The name filter: only the files whose names match go. Empty, all
    /// do.
    pub only: String,
}

impl Plan {
    /// Whether the files are moved into the folder `to`.
    pub fn moves(&self, to: &Path) -> bool {
        self.move_to.as_deref() == Some(to)
    }

    /// The job that makes of `from` in `to` what the plan says.
    pub fn job(&self, from: Vec<PathBuf>, to: PathBuf, how: How) -> Job {
        let how = How {
            only: self.only.clone(),
            ..how
        };
        match self.deed {
            Deed::Move if self.moves(&to) => Job::Move { from, to, how },
            Deed::Copy | Deed::Move => Job::Copy { from, to, how },
            Deed::Link | Deed::HardLink => Job::Link {
                from,
                to,
                hard: self.deed == Deed::HardLink,
                how,
            },
        }
    }
}

/// A folder the dialogue offers to copy to: the folder of a Files pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub dir: PathBuf,
    /// The name of the pane.
    pub label: String,
    /// Where the pane is, when it is not in the workspace or window the
    /// files are copied from: `Workspace Work`, `Left drawer`.
    pub group: Option<String>,
    /// Whether it is a bookmark that no Files pane shows.
    pub bookmark: bool,
    pub ticked: bool,
    /// Whether the folder is in an archive or on a server, where no
    /// link can be made.
    pub no_links: bool,
    /// Whether the folder is in an archive, where a name filter does
    /// not reach.
    pub archive: bool,
}

impl Target {
    /// Why nothing can go to it as the dialogue is set, if it cannot.
    fn refused(&self, links: bool, filtered: bool) -> Option<&'static str> {
        if links && self.no_links {
            return Some(
                "A link can only be made in a folder on a disk of this computer: this one \
                 is in an archive or on a server",
            );
        }
        if filtered && self.archive {
            return Some("A name filter does not reach into an archive: this folder is in one");
        }
        None
    }
}

/// The dialogue as it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyTo {
    pub from: Vec<PathBuf>,
    /// The folder they are in.
    pub origin: PathBuf,
    pub targets: Vec<Target>,
    /// Whether the panes of other workspaces, of drawers and of other
    /// windows are listed, and whether the bookmarks are.
    pub unfolded: bool,
    pub bookmarks_unfolded: bool,
    /// The path of one more folder, as it is typed.
    pub typed: String,
    pub choices: Choices,
    /// The name filter, as it is typed: `*.jpg;*.png`.
    pub only: String,
    /// Whether the files are in an archive, where a name filter does
    /// not reach.
    pub in_archive: bool,
}

impl CopyTo {
    pub fn new(
        from: Vec<PathBuf>,
        origin: PathBuf,
        targets: Vec<Target>,
        choices: Choices,
    ) -> CopyTo {
        // One that is ticked is not hidden in the fold.
        let unfolded = targets.iter().any(|t| t.ticked && t.group.is_some());
        CopyTo {
            from,
            origin,
            targets,
            unfolded,
            bookmarks_unfolded: false,
            typed: String::new(),
            choices,
            only: String::new(),
            in_archive: false,
        }
    }

    /// Whether only the files whose names match are copied.
    fn filtered(&self) -> bool {
        !self.only.trim().is_empty() && !self.in_archive
    }

    /// The folders that are ticked and can take what is to be made, and
    /// the one that is typed, in the order they are listed.
    fn chosen(&self) -> Vec<PathBuf> {
        let (links, filtered) = (self.choices.deed.links(), self.filtered());
        let mut chosen: Vec<PathBuf> = (self.targets.iter())
            .filter(|t| t.ticked && t.refused(links, filtered).is_none())
            .map(|t| t.dir.clone())
            .collect();
        if !self.typed.trim().is_empty() {
            let typed = crate::dialogs::typed_path(&self.origin, &self.typed);
            if typed != self.origin && !chosen.contains(&typed) {
                chosen.push(typed);
            }
        }
        chosen
    }
}

/// What the dialogue asks for when its button is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub from: Vec<PathBuf>,
    pub to: Vec<PathBuf>,
    pub choices: Choices,
    /// The name filter: only the files whose names match go.
    pub only: String,
}

/// What the user did with the dialogue in this frame.
pub enum Said {
    Open,
    Cancel,
    Go(Order),
}

/// One row of the list of folders.
fn target_row(ui: &mut Ui, target: &mut Target, links: bool, filtered: bool) {
    let refused = target.refused(links, filtered);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(refused.is_none(), |ui| {
            let mut ticked = target.ticked && refused.is_none();
            let tick = ui
                .checkbox(&mut ticked, &target.label)
                .on_disabled_hover_text(refused.unwrap_or_default());
            if tick.changed() {
                target.ticked = ticked;
            }
        });
        let path = RichText::new(target.dir.display().to_string()).weak();
        ui.add(egui::Label::new(path).truncate());
    });
}

/// Draws the dialogue.
pub fn ui(ui: &mut Ui, dialog: &mut CopyTo) -> Said {
    ui.set_min_width(420.0);
    ui.label(match dialog.from.as_slice() {
        [one] => format!("{} from {}", folder_name(one), folder_name(&dialog.origin)),
        many => format!("{} items from {}", many.len(), folder_name(&dialog.origin)),
    });
    ui.add_space(6.0);

    let (links, filtered) = (dialog.choices.deed.links(), dialog.filtered());
    ui.label(RichText::new("To the folders of these panes").strong());
    let near = |t: &Target| t.group.is_none() && !t.bookmark;
    let far = |t: &Target| t.group.is_some() && !t.bookmark;
    if !dialog.targets.iter().any(near) {
        ui.weak("No other Files pane here shows another folder.");
    }
    for target in dialog.targets.iter_mut().filter(|t| near(t)) {
        target_row(ui, target, links, filtered);
    }
    let bookmarks = dialog.targets.iter().filter(|t| t.bookmark).count();
    let far = dialog.targets.iter().filter(|t| far(t)).count();
    if far > 0 {
        let arrow = if dialog.unfolded { "⏷" } else { "⏵" };
        let fold = format!("{arrow} Other workspaces, drawers and windows ({far})");
        if ui
            .selectable_label(false, fold)
            .on_hover_text("The Files panes that are not in this workspace or window")
            .clicked()
        {
            dialog.unfolded = !dialog.unfolded;
        }
    }
    if far > 0 && dialog.unfolded {
        let mut group = None;
        egui::ScrollArea::vertical()
            .max_height(180.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let far = |t: &&mut Target| t.group.is_some() && !t.bookmark;
                for target in dialog.targets.iter_mut().filter(far) {
                    if group != target.group {
                        group = target.group.clone();
                        ui.weak(group.as_deref().unwrap_or_default());
                    }
                    ui.indent(("copy-to", target.dir.clone()), |ui| {
                        target_row(ui, target, links, filtered)
                    });
                }
            });
    }
    if bookmarks > 0 {
        let arrow = if dialog.bookmarks_unfolded {
            "⏷"
        } else {
            "⏵"
        };
        let fold = format!("{arrow} Bookmarks ({bookmarks})");
        if ui
            .selectable_label(false, fold)
            .on_hover_text("The bookmarked folders that no Files pane shows")
            .clicked()
        {
            dialog.bookmarks_unfolded = !dialog.bookmarks_unfolded;
        }
    }
    if bookmarks > 0 && dialog.bookmarks_unfolded {
        egui::ScrollArea::vertical()
            .id_salt("copy-to-bookmarks")
            .max_height(140.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for target in dialog.targets.iter_mut().filter(|t| t.bookmark) {
                    ui.indent(("copy-to-bookmark", target.dir.clone()), |ui| {
                        target_row(ui, target, links, filtered)
                    });
                }
            });
    }
    ui.horizontal(|ui| {
        ui.label("Another folder:");
        ui.add(
            egui::TextEdit::singleline(&mut dialog.typed)
                .hint_text("A path, if there is one more")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text(
            "The path of one more folder to copy to. One that does not start at the root \
             starts in the folder the files are in; ~ is your home folder",
        );
    });
    ui.horizontal(|ui| {
        ui.label("Only names like:");
        ui.add_enabled(
            !dialog.in_archive,
            egui::TextEdit::singleline(&mut dialog.only)
                .hint_text("*.jpg;*.png, or empty for all")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text(
            "Only the files whose names match go, also those in folders, and a folder only \
             when it holds one. * is any run of letters, ? is one; a text without either is \
             looked for anywhere in the name. Several go with ; between them",
        )
        .on_disabled_hover_text(
            "A name filter does not reach into an archive, and these files are in one",
        );
    });
    ui.add_space(6.0);

    let choices = &mut dialog.choices;
    ui.label(RichText::new("Make").strong());
    ui.horizontal(|ui| {
        for (deed, label, hint) in [
            (Deed::Copy, "Copies", "A copy of each file and folder"),
            (
                Deed::Move,
                "Move",
                "They go there, and are gone from here. Into several folders, a copy goes \
                 into each but the last one, and they are moved into that one once every \
                 copy is there. If a copy fails, nothing is moved",
            ),
            (
                Deed::HardLink,
                "Hard links",
                "A second name of each file, on the same disk: the file is there for as long \
                 as one of its names is. A folder is made again there, with a hard link to \
                 each file in it",
            ),
            (
                Deed::Link,
                "Links",
                "A link that leads to each file and folder where it is now",
            ),
        ] {
            ui.radio_value(&mut choices.deed, deed, label)
                .on_hover_text(hint);
        }
    });
    ui.add_space(6.0);

    ui.label(RichText::new("Names that are already there").strong());
    ui.horizontal_wrapped(|ui| {
        for conflict in Conflict::ALL {
            ui.radio_value(&mut choices.conflict, conflict, conflict.label())
                .on_hover_text(conflict.hint());
        }
    });
    ui.add_space(6.0);

    ui.add_enabled_ui(!choices.deed.links(), |ui| {
        ui.checkbox(&mut choices.one_by_one, "One by one")
            .on_hover_text(
                "The folders are copied to one after the other, and the first waits for the \
                 copies that run already. Not ticked, all of them are copied to at once",
            );
        ui.checkbox(&mut choices.verify, "Read each copy again to check it")
            .on_hover_text(
                "Each copy is read again from the disk and compared with its file. That \
                 takes about as long again as the copy",
            );
    });
    ui.add_space(6.0);

    ui.label(RichText::new("Report").strong()).on_hover_text(
        "How much went where and how long it took, the names that were already there \
             and what happened to each, and what went wrong",
    );
    ui.checkbox(&mut choices.show_report, "Show it at the end");
    ui.checkbox(
        &mut choices.report_at_origin,
        format!("Write it to a file in {}", folder_name(&dialog.origin)),
    );
    ui.checkbox(
        &mut choices.report_at_targets,
        "Write it to a file in each folder copied to",
    );
    let any = choices.show_report || choices.report_at_origin || choices.report_at_targets;
    ui.add_enabled_ui(any, |ui| {
        ui.checkbox(
            &mut choices.report_only_notable,
            "Only when a name was already there or something went wrong",
        )
        .on_hover_text("A copy that met nothing and did all that was asked has no report");
    });
    ui.add_space(8.0);

    let to = dialog.chosen();
    let mut said = Said::Open;
    ui.horizontal(|ui| {
        let go = match (dialog.choices.deed, to.len()) {
            (deed, 0 | 1) => deed.verb().to_owned(),
            (deed, n) => format!("{} to {n} folders", deed.verb()),
        };
        let button = ui
            .add_enabled(!to.is_empty(), egui::Button::new(go))
            .on_disabled_hover_text("Tick a folder to copy to, or type the path of one");
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if button.clicked() || (enter && !to.is_empty()) {
            said = Said::Go(Order {
                from: dialog.from.clone(),
                to: to.clone(),
                choices: dialog.choices.clone(),
                only: match dialog.filtered() {
                    true => dialog.only.trim().to_owned(),
                    false => String::new(),
                },
            });
        }
        if ui.button("Cancel").clicked() {
            said = Said::Cancel;
        }
    });
    said
}

/// How far one folder of a batch is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// The names that are there are looked for, or asked about.
    Asked,
    /// The task of this number does it.
    Task(u64),
    /// The files are moved here once the copies into the other folders
    /// are there: this job does it then.
    Held(Job),
    /// It is over: how it ended, the bytes it copied and how long it
    /// ran. Without an outcome it never started.
    Over(Option<Outcome>, u64, Duration),
}

/// One folder of a batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    pub to: PathBuf,
    pub stage: Stage,
    /// The names that were there before it started, what is known of
    /// the two that have each, and what was to happen to each.
    pub met: Vec<Met>,
}

/// The tasks of one order, until the last of them is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub id: u64,
    pub from: Vec<PathBuf>,
    pub choices: Choices,
    /// The name filter it was given.
    pub only: String,
    /// The folder the files are moved into, when they are moved.
    pub move_to: Option<PathBuf>,
    pub started: SystemTime,
    pub begun: Instant,
    pub legs: Vec<Leg>,
}

impl Batch {
    pub fn new(id: u64, order: &Order) -> Batch {
        Batch {
            id,
            from: order.from.clone(),
            choices: order.choices.clone(),
            only: order.only.clone(),
            move_to: match order.choices.deed {
                Deed::Move => order.to.last().cloned(),
                _ => None,
            },
            started: SystemTime::now(),
            begun: Instant::now(),
            legs: (order.to.iter())
                .map(|to| Leg {
                    to: to.clone(),
                    stage: Stage::Asked,
                    met: Vec::new(),
                })
                .collect(),
        }
    }

    /// The folder `to` of the batch that has no task yet.
    pub fn asked(&mut self, to: &Path) -> Option<&mut Leg> {
        (self.legs.iter_mut()).find(|leg| leg.to == to && leg.stage == Stage::Asked)
    }

    /// The folder that the task `id` does.
    pub fn of_task(&mut self, id: u64) -> Option<&mut Leg> {
        (self.legs.iter_mut()).find(|leg| leg.stage == Stage::Task(id))
    }

    /// The job that moves the files, when it waits for nothing any
    /// more: every other folder is over. `Err` with the job when a copy
    /// into one of them did not do all it was asked, so that the files
    /// must stay where they are.
    pub fn release(&mut self) -> Option<Result<Job, Job>> {
        let others_over =
            (self.legs.iter()).all(|leg| matches!(leg.stage, Stage::Over(..) | Stage::Held(_)));
        if !others_over {
            return None;
        }
        let whole = (self.legs.iter()).all(|leg| match &leg.stage {
            Stage::Over(Some(out), ..) => out.is_clean(),
            Stage::Over(None, ..) => false,
            _ => true,
        });
        let held = (self.legs.iter_mut()).find(|leg| matches!(leg.stage, Stage::Held(_)))?;
        let Stage::Held(job) = std::mem::replace(&mut held.stage, Stage::Asked) else {
            return None;
        };
        Some(match whole {
            true => Ok(job),
            false => {
                held.stage = Stage::Over(None, 0, Duration::ZERO);
                Err(job)
            }
        })
    }

    /// Whether every folder is over.
    pub fn is_over(&self) -> bool {
        (self.legs.iter()).all(|leg| matches!(leg.stage, Stage::Over(..)))
    }

    /// Whether anything of it was started: a batch whose every question
    /// was cancelled has nothing to report.
    pub fn did_something(&self) -> bool {
        (self.legs.iter()).any(|leg| matches!(leg.stage, Stage::Over(Some(_), ..)))
    }

    /// The report of the batch, which is over.
    pub fn report(&self) -> Report {
        Report {
            deed: self.choices.deed,
            from: self.from.clone(),
            parts: (self.legs.iter())
                .map(|leg| {
                    let (outcome, bytes, took) = match &leg.stage {
                        Stage::Over(outcome, bytes, took) => (outcome.clone(), *bytes, *took),
                        _ => (None, 0, Duration::ZERO),
                    };
                    let moved = self.move_to.as_ref() == Some(&leg.to);
                    Part {
                        to: leg.to.clone(),
                        deed: match self.choices.deed {
                            Deed::Move if !moved => Deed::Copy,
                            deed => deed,
                        },
                        outcome,
                        bytes,
                        took,
                        met: leg.met.clone(),
                    }
                })
                .collect(),
            started: self.started,
            took: self.begun.elapsed(),
            verified: self.choices.verify,
            only: self.only.clone(),
        }
    }
}

/// The names that were there, with what `how` does to each.
pub fn met(names: &[String], sides: &[Sides], how: &How) -> Vec<Met> {
    (names.iter().enumerate())
        .map(|(n, name)| {
            let sides = sides.get(n).copied().unwrap_or_default();
            let seen = |side: crate::state::Side| Seen {
                size: side.size,
                modified: side.modified,
            };
            Met {
                name: name.clone(),
                chose: how.of(name),
                here: seen(sides.here),
                there: seen(sides.there),
            }
        })
        .collect()
}

/// A report that is shown in a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub id: u64,
    pub title: String,
    pub text: String,
}

/// How tall the text of a report is shown at most: the rest is scrolled
/// to.
const REPORT_SHOWN: f32 = 440.0;

/// Draws the reports that are open, each in a window of its own.
pub fn show_reports(ctx: &egui::Context, state: &mut AppState) {
    let mut closed = Vec::new();
    let mut copied = None;
    for shown in &state.reports {
        let mut open = true;
        let mut close = false;
        egui::Window::new(&shown.title)
            .id(egui::Id::unique(("copy-report", shown.id)))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ffss_ui::widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                egui::ScrollArea::both()
                    .max_height(REPORT_SHOWN)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // Each line a label of its own: a long report is
                        // laid out by its lines, and a test finds one.
                        for line in shown.text.lines() {
                            let text = RichText::new(line).monospace();
                            ui.add(egui::Label::new(text).extend());
                        }
                    });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .button("Copy the text")
                        .on_hover_text("Put the whole report on the clipboard")
                        .clicked()
                    {
                        copied = Some(shown.text.clone());
                    }
                    if ui.button("Close the report").clicked() {
                        close = true;
                    }
                });
            });
        if !open || close {
            closed.push(shown.id);
        }
    }
    if let Some(text) = copied {
        state.to_clipboard = Some(text);
        state.info("The report is on the clipboard");
    }
    state.reports.retain(|shown| !closed.contains(&shown.id));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order() -> Order {
        Order {
            from: vec!["/a/one.txt".into()],
            to: vec!["/b".into(), "/c".into()],
            choices: Choices::default(),
            only: String::new(),
        }
    }

    #[test]
    fn a_batch_is_over_when_each_of_its_folders_is() {
        let mut batch = Batch::new(1, &order());
        assert!(!batch.is_over());
        batch.asked(Path::new("/b")).unwrap().stage = Stage::Task(7);
        assert!(batch.asked(Path::new("/b")).is_none());
        let done = Outcome {
            done: 1,
            ..Outcome::default()
        };
        batch.of_task(7).unwrap().stage = Stage::Over(Some(done), 5, Duration::from_secs(1));
        assert!(!batch.is_over());
        // The question about the other one was cancelled.
        batch.asked(Path::new("/c")).unwrap().stage = Stage::Over(None, 0, Duration::ZERO);
        assert!(batch.is_over() && batch.did_something());
        let report = batch.report();
        assert_eq!(report.parts.len(), 2);
        assert_eq!(report.parts[0].bytes, 5);
        assert!(report.text().contains("To /c\n  Not started."));
    }

    #[test]
    fn files_are_moved_only_once_every_copy_of_them_is_there() {
        let mut order = order();
        order.choices.deed = Deed::Move;
        let moving = || Job::Move {
            from: order.from.clone(),
            to: "/c".into(),
            how: Clash::Skip.into(),
        };
        let over = |errors: Vec<String>| {
            let out = Outcome {
                done: 1,
                errors,
                ..Outcome::default()
            };
            Stage::Over(Some(out), 0, Duration::ZERO)
        };
        // The move waits while the copy runs, and goes when it is there.
        let mut batch = Batch::new(1, &order);
        assert_eq!(batch.move_to, Some("/c".into()));
        batch.legs[0].stage = Stage::Task(1);
        batch.legs[1].stage = Stage::Held(moving());
        assert_eq!(batch.release(), None);
        batch.legs[0].stage = over(Vec::new());
        assert_eq!(batch.release(), Some(Ok(moving())));
        assert_eq!(batch.release(), None);
        // After a copy that failed, the files stay where they are.
        let mut batch = Batch::new(1, &order);
        batch.legs[0].stage = over(vec!["no room".into()]);
        batch.legs[1].stage = Stage::Held(moving());
        assert_eq!(batch.release(), Some(Err(moving())));
        assert!(batch.is_over());
        let report = batch.report();
        assert_eq!(report.parts[0].deed, Deed::Copy);
        assert_eq!(report.parts[1].deed, Deed::Move);
        assert!(report.text().starts_with("Move report\n"));
    }

    #[test]
    fn the_names_that_were_there_are_noted_with_what_was_chosen_for_each() {
        let how = How {
            clash: Clash::Skip,
            each: vec![("b.txt".into(), Clash::Replace)],
            ..How::default()
        };
        let names = ["a.txt".to_owned(), "b.txt".to_owned()];
        let met = met(&names, &[], &how);
        assert_eq!(met[0].chose, Clash::Skip);
        assert_eq!(met[1].chose, Clash::Replace);
    }

    #[test]
    fn choices_saved_before_a_choice_was_added_still_read() {
        let read: Choices = ron::from_str("(deed: HardLink, one_by_one: true)").unwrap();
        assert_eq!(read.deed, Deed::HardLink);
        assert!(read.one_by_one && read.show_report);
        assert_eq!(read.conflict, Conflict::Ask);
    }

    #[test]
    fn a_plan_makes_the_job_of_its_deed() {
        let plan = |deed| Plan {
            batch: 1,
            deed,
            conflict: Conflict::Skip,
            one_by_one: false,
            verify: false,
            move_to: Some("/c".into()),
            only: "*.jpg".into(),
        };
        let job = |deed| plan(deed).job(vec!["/a/x".into()], "/b".into(), Clash::Skip.into());
        assert!(matches!(job(Deed::Copy), Job::Copy { .. }));
        assert!(matches!(job(Deed::Link), Job::Link { hard: false, .. }));
        assert!(matches!(job(Deed::HardLink), Job::Link { hard: true, .. }));
        // A move is a copy into every folder but the one moved into.
        assert!(matches!(job(Deed::Move), Job::Copy { .. }));
        let last = plan(Deed::Move).job(vec!["/a/x".into()], "/c".into(), Clash::Skip.into());
        assert!(matches!(last, Job::Move { .. }));
        // The name filter goes with each job.
        let Job::Copy { how, .. } = job(Deed::Copy) else {
            unreachable!()
        };
        assert_eq!(how.only, "*.jpg");
    }
}
