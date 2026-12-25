//! The Compare pane: the folders of two Files panes held against each
//! other, and made the same; or two files, line by line.
//!
//! Folders: the left side is the Files pane commands act on, the right
//! side the other Files pane, the one a copy to the other pane goes to. Each name that differs
//! is a row with an arrow that says which way it is copied when the two
//! are made the same: what is missing or older on one side gets the
//! other side's, and what differs otherwise waits for a click on its
//! arrow. **Make them the same** starts the copies as tasks, which can be
//! undone as any copy. The folders are read beside the window
//! (`ffss_core::compare`), with a way to stop.
//!
//! Files: two files that are selected, or the one under the cursor here
//! and the one under the cursor of the other Files pane, are read beside
//! the window and shown line by line (`ffss_core::diff`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};

use egui::{Color32, RichText};
use egui_extras::{Column, TableBuilder};
use ffss_core::compare::{self, Differs, Options, Progress, Row, Way};
use ffss_core::diff::{self, Diff, Line};
use ffss_core::size;
use ffss_ui::fonts;
use ffss_ui::shell::Head;
use serde::{Deserialize, Serialize};

use crate::files;
use crate::panes::when;
use crate::state::{Action, AppState};

/// What a Compare pane holds against what, and how it draws.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ComparePane {
    /// The folders inside are compared too, all the way down.
    #[serde(default)]
    pub subfolders: bool,
    /// Files of the same age and size are read and compared byte for
    /// byte.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub content: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Names that are the same on both sides are listed too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_same: bool,
    /// What is compared now, or was last.
    #[serde(skip)]
    pub run: Option<Run>,
}

/// One comparison, as it goes beside the window.
#[derive(Debug, Clone)]
pub enum Run {
    Folders(Arc<Folders>),
    Files(Arc<Files>),
}

impl PartialEq for Run {
    fn eq(&self, other: &Run) -> bool {
        match (self, other) {
            (Run::Folders(a), Run::Folders(b)) => Arc::ptr_eq(a, b),
            (Run::Files(a), Run::Files(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Two folders, held against each other beside the window.
#[derive(Debug)]
pub struct Folders {
    pub left: PathBuf,
    pub right: PathBuf,
    pub progress: Progress,
    pub found: OnceLock<Result<Vec<Row>, String>>,
    /// The ways the user chose by a click, by path.
    pub ways: std::sync::Mutex<HashMap<PathBuf, Way>>,
}

/// Two files, held against each other beside the window.
#[derive(Debug)]
pub struct Files {
    pub left: PathBuf,
    pub right: PathBuf,
    pub found: OnceLock<Result<Diff, String>>,
}

impl ComparePane {
    fn options(&self) -> Options {
        Options {
            subfolders: self.subfolders,
            content: self.content,
            hidden: self.hidden,
        }
    }
}

/// Starts holding the folder `left` against `right` in `pane`.
pub fn folders(pane: &mut ComparePane, left: PathBuf, right: PathBuf, state: &AppState) {
    let run = Arc::new(Folders {
        left,
        right,
        progress: Progress::default(),
        found: OnceLock::new(),
        ways: Default::default(),
    });
    let (job, options, wake) = (run.clone(), pane.options(), state.wake.clone());
    std::thread::spawn(move || {
        let found = compare::compare(&job.left, &job.right, options, &job.progress);
        let _ = job.found.set(found);
        wake.call();
    });
    pane.run = Some(Run::Folders(run));
}

/// Starts holding the file `left` against `right` in `pane`.
pub fn files(pane: &mut ComparePane, left: PathBuf, right: PathBuf, state: &AppState) {
    let run = Arc::new(Files {
        left,
        right,
        found: OnceLock::new(),
    });
    let (job, wake) = (run.clone(), state.wake.clone());
    std::thread::spawn(move || {
        let _ = job.found.set(diff::files(&job.left, &job.right));
        wake.call();
    });
    pane.run = Some(Run::Files(run));
}

pub fn ui(
    mut head: Head<'_>,
    tile: egui_tiles::TileId,
    pane: &mut ComparePane,
    state: &mut AppState,
) {
    let bar = head.bar();
    if bar
        .button("Compare folders")
        .on_hover_text(
            "Holds the folder of this Files pane against the folder of the other Files pane",
        )
        .clicked()
    {
        state.request(Action::CompareFolders(Some(tile)));
    }
    if bar
        .button("Compare files")
        .on_hover_text(
            "Holds two selected files against each other, line by line: or the file under \
             the cursor against the one under the cursor of the other Files pane",
        )
        .clicked()
    {
        state.request(Action::CompareFiles(Some(tile)));
    }
    bar.separator();
    let mut again = false;
    again |= (bar.checkbox(&mut pane.subfolders, "Subfolders"))
        .on_hover_text("Compares what is in the folders inside too, all the way down")
        .changed();
    again |= (bar.checkbox(&mut pane.content, "Content"))
        .on_hover_text(
            "Reads files of the same age and size and compares them byte for byte. \
             Takes as long as reading them",
        )
        .changed();
    again |= (bar.checkbox(&mut pane.hidden, "Hidden"))
        .on_hover_text("Compares the names that start with a dot too")
        .changed();
    bar.checkbox(&mut pane.show_same, "Same too")
        .on_hover_text("Lists the files that are the same on both sides too");
    if again && let Some(Run::Folders(run)) = &pane.run {
        let (left, right) = (run.left.clone(), run.right.clone());
        folders(pane, left, right, state);
    }
    let ui = &mut head.body();
    match pane.run.clone() {
        None => {
            ui.weak(
                "Compare folders holds the folder of this Files pane against the other Files \
                 pane's, and makes them the same. Compare files shows two files line by line.",
            );
        }
        Some(Run::Folders(run)) => folders_ui(ui, pane, &run, state),
        Some(Run::Files(run)) => files_ui(ui, &run),
    }
}

/// The arrow that stands for a way.
fn arrow(way: Way) -> &'static str {
    match way {
        Way::ToRight => "⏵",
        Way::ToLeft => "⏴",
        Way::Skip => "·",
    }
}

fn says(differs: Differs) -> &'static str {
    match differs {
        Differs::OnlyLeft => "only on the left",
        Differs::OnlyRight => "only on the right",
        Differs::LeftNewer => "newer on the left",
        Differs::RightNewer => "newer on the right",
        Differs::Unlike => "same age, other content",
        Differs::Kinds => "a folder on one side, a file on the other",
        Differs::Same => "the same",
    }
}

fn side_text(side: Option<compare::Side>) -> (String, String) {
    match side {
        None => (String::new(), String::new()),
        Some(side) => (
            match (side.folder, side.size) {
                (true, _) => "folder".into(),
                (false, Some(bytes)) => size::human(bytes),
                (false, None) => String::new(),
            },
            side.modified.map(when).unwrap_or_default(),
        ),
    }
}

fn folders_ui(ui: &mut egui::Ui, pane: &mut ComparePane, run: &Arc<Folders>, state: &mut AppState) {
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(run.left.display().to_string()).strong()).truncate());
        ui.label("↔");
        ui.add(
            egui::Label::new(RichText::new(run.right.display().to_string()).strong()).truncate(),
        );
    });
    let rows = match run.found.get() {
        None => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!(
                    "Comparing: {} names so far…",
                    size::thousands(run.progress.seen.load(Relaxed))
                ));
                if ui.button("Stop").clicked() {
                    run.progress.stop.store(true, Relaxed);
                }
            });
            return;
        }
        Some(Err(why)) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            return;
        }
        Some(Ok(rows)) => rows,
    };
    let mut ways = run.ways.lock().unwrap_or_else(|e| e.into_inner());
    let way_of = |ways: &HashMap<PathBuf, Way>, row: &Row| {
        ways.get(&row.path).copied().unwrap_or(row.differs.way())
    };
    let differ = rows.iter().filter(|r| r.differs != Differs::Same).count();
    let (mut right, mut left) = (0, 0);
    for row in rows {
        match way_of(&ways, row) {
            Way::ToRight => right += 1,
            Way::ToLeft => left += 1,
            Way::Skip => {}
        }
    }
    ui.horizontal(|ui| {
        ui.weak(match differ {
            0 => "The two folders are the same.".to_owned(),
            1 => "1 name differs. Click an arrow to change which way it is copied.".to_owned(),
            n => format!(
                "{} names differ. Click an arrow to change which way it is copied.",
                size::thousands(n as u64)
            ),
        });
    });
    ui.horizontal(|ui| {
        let label = format!("Make them the same: {right} to the right, {left} to the left");
        if ui
            .add_enabled(right + left > 0, egui::Button::new(label))
            .on_hover_text(
                "Copies each file the way its arrow points, as a task. A file that is there is \
                 replaced, and the copy can be undone as any other",
            )
            .clicked()
        {
            let chosen: Vec<_> = rows.iter().map(|r| (r, way_of(&ways, r))).collect();
            let jobs = compare::jobs(&run.left, &run.right, &chosen, state.verify);
            state.request(Action::StartAll(jobs));
        }
        if ui.button("Compare again").clicked() {
            state.request(Action::CompareAgain(run.left.clone(), run.right.clone()));
        }
        if ui
            .small_button("All to the right")
            .on_hover_text("Copy every name that differs to the right")
            .clicked()
        {
            for row in rows
                .iter()
                .filter(|r| r.differs != Differs::Same && r.left.is_some())
            {
                ways.insert(row.path.clone(), Way::ToRight);
            }
        }
        if ui
            .small_button("All to the left")
            .on_hover_text("Copy every name that differs to the left")
            .clicked()
        {
            for row in rows
                .iter()
                .filter(|r| r.differs != Differs::Same && r.right.is_some())
            {
                ways.insert(row.path.clone(), Way::ToLeft);
            }
        }
        if ui
            .small_button("Reset")
            .on_hover_text("The ways that are offered first")
            .clicked()
        {
            ways.clear();
        }
    });
    let shown: Vec<&Row> = (rows.iter())
        .filter(|r| pane.show_same || r.differs != Differs::Same)
        .collect();
    if shown.is_empty() {
        return;
    }
    let height = files::row_height(ui);
    let (size_width, date_width) = files::size_and_date_width(ui);
    let font = fonts::list_font(ui.style());
    let warn = ui.visuals().warn_fg_color;
    let mut flip = None;
    let mut open = None;
    TableBuilder::new(ui)
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink([false, false])
        .column(Column::remainder().at_least(120.0).clip(true))
        .column(Column::exact(size_width))
        .column(Column::exact(date_width))
        .column(Column::exact(36.0))
        .column(Column::exact(size_width))
        .column(Column::exact(date_width))
        .header(height, |mut header| {
            for title in ["Name", "Left", "", "", "Right", ""] {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(height, shown.len(), |mut table_row| {
                let row = shown[table_row.index()];
                let way = way_of(&ways, row);
                let (ls, ld) = side_text(row.left);
                let (rs, rd) = side_text(row.right);
                table_row.col(|ui| {
                    let name = RichText::new(row.path.display().to_string()).font(font.clone());
                    let name = match row.differs {
                        Differs::Unlike | Differs::Kinds => name.color(warn),
                        _ => name,
                    };
                    let r = ui
                        .add(
                            egui::Label::new(name)
                                .truncate()
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_text(says(row.differs));
                    if r.double_clicked()
                        && row.left.is_some_and(|s| !s.folder)
                        && row.right.is_some_and(|s| !s.folder)
                    {
                        open = Some(row.path.clone());
                    }
                });
                let newer = |mine: Differs| row.differs == mine;
                let strong = |ui: &mut egui::Ui, text: String, on: bool| {
                    let text = RichText::new(text).font(font.clone());
                    ui.label(if on { text.strong() } else { text.weak() });
                };
                table_row.col(|ui| strong(ui, ls, true));
                table_row.col(|ui| strong(ui, ld, newer(Differs::LeftNewer)));
                table_row.col(|ui| {
                    if row.differs != Differs::Same
                        && ui
                            .button(arrow(way))
                            .on_hover_text("Which way it is copied: click to change")
                            .clicked()
                    {
                        flip = Some((row, way));
                    }
                });
                table_row.col(|ui| strong(ui, rs, true));
                table_row.col(|ui| strong(ui, rd, newer(Differs::RightNewer)));
            });
        });
    if let Some((row, way)) = flip {
        // Round the ways that can be: a side that has nothing gives nothing.
        let order = [Way::ToRight, Way::ToLeft, Way::Skip];
        let at = order.iter().position(|w| *w == way).unwrap_or(0);
        let next = (1..=3)
            .map(|step| order[(at + step) % 3])
            .find(|w| match w {
                Way::ToRight => row.left.is_some(),
                Way::ToLeft => row.right.is_some(),
                Way::Skip => true,
            })
            .unwrap_or(Way::Skip);
        ways.insert(row.path.clone(), next);
    }
    drop(ways);
    if let Some(path) = open {
        files(pane, run.left.join(&path), run.right.join(&path), state);
    }
}

fn files_ui(ui: &mut egui::Ui, run: &Arc<Files>) {
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(run.left.display().to_string()).strong()).truncate());
        ui.label("↔");
        ui.add(
            egui::Label::new(RichText::new(run.right.display().to_string()).strong()).truncate(),
        );
    });
    let lines = match run.found.get() {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Reading the two files…");
            });
            return;
        }
        Some(Err(why)) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            return;
        }
        Some(Ok(Diff::Same)) => {
            ui.label("The two files are the same, byte for byte.");
            return;
        }
        Some(Ok(Diff::Bytes { at, sizes })) => {
            ui.label(format!(
                "The two files are not both text. They differ from byte {} on. \
                 The left one is {}, the right one {}.",
                size::thousands(*at),
                size::human(sizes.0),
                size::human(sizes.1)
            ));
            return;
        }
        Some(Ok(Diff::Text { lines, gone, came })) => {
            ui.weak(format!(
                "{} lines only on the left, {} only on the right",
                size::thousands(*gone as u64),
                size::thousands(*came as u64)
            ));
            lines
        }
    };
    let colors = ffss_ui::theme::colors(ui.ctx());
    let tint = |c: Color32| c.gamma_multiply(0.25);
    let (red, green) = (colors.terminal[1], colors.terminal[2]);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let height = ui.fonts_mut(|f| f.row_height(&font)) + 2.0;
    let number_width = 6.0 * ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show_rows(ui, height, lines.len(), |ui, range| {
            for line in &lines[range] {
                let (a, b, mark, text, fill) = match line {
                    Line::Same(a, b, text) => {
                        (a.to_string(), b.to_string(), " ", text.as_str(), None)
                    }
                    Line::Gone(a, text) => {
                        (a.to_string(), String::new(), "-", text.as_str(), Some(red))
                    }
                    Line::Came(b, text) => (
                        String::new(),
                        b.to_string(),
                        "+",
                        text.as_str(),
                        Some(green),
                    ),
                    Line::Skipped(n) => {
                        ui.weak(format!(
                            "··· {} lines the same ···",
                            size::thousands(*n as u64)
                        ));
                        continue;
                    }
                };
                // The colour goes under the text, in the place kept here.
                let under = ui.painter().add(egui::Shape::Noop);
                let rect = ui
                    .horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for number in [a, b] {
                            ui.add_sized(
                                [number_width, height],
                                egui::Label::new(RichText::new(number).font(font.clone()).weak()),
                            );
                        }
                        ui.label(RichText::new(format!("{mark} {text}")).font(font.clone()));
                    })
                    .response
                    .rect;
                if let Some(fill) = fill {
                    let full = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), rect.y_range());
                    let shape = egui::Shape::rect_filled(full, 0.0, tint(fill));
                    ui.painter().set(under, shape);
                }
            }
        });
}
