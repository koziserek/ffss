//! The Checksums window: the checksums of the selected files, made
//! beside the window (`ffss_core::checksum`), to copy or to save as a
//! list beside them; and the files a list names, checked against it.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use egui::RichText;
use ffss_core::checksum::{self, Algo, Checked, Progress};
use ffss_core::size;

use crate::state::AppState;

/// What one run makes or checks.
#[derive(Debug)]
enum Asked {
    Make(Vec<PathBuf>),
    Check(PathBuf),
}

/// A row of what was found: a name, and its checksum or how it held.
#[derive(Debug, Clone)]
enum Row {
    Made(String, Result<String, String>),
    Checked(Checked),
}

#[derive(Debug)]
struct Run {
    asked: Asked,
    algo: Algo,
    progress: Progress,
    rows: Mutex<Vec<Row>>,
    done: AtomicBool,
    error: Mutex<Option<String>>,
}

/// The window, and what it shows.
#[derive(Default)]
pub struct ChecksumsWindow {
    pub open: bool,
    algo: Algo,
    run: Option<Arc<Run>>,
    /// What saving the list said.
    saved: Arc<Mutex<Option<Result<String, String>>>>,
}

/// The names `paths` are listed under: as their names when all are in
/// one folder, else as paths under the folder of the first.
fn listed_names(paths: &[PathBuf]) -> (PathBuf, Vec<String>) {
    let dir = (paths.first().and_then(|p| p.parent()))
        .unwrap_or(Path::new("/"))
        .to_owned();
    let names = (paths.iter())
        .map(|p| match p.strip_prefix(&dir) {
            Ok(under) => under.to_string_lossy().replace('\\', "/"),
            Err(_) => p.display().to_string(),
        })
        .collect();
    (dir, names)
}

impl ChecksumsWindow {
    /// Makes the checksums of `paths`, files, and shows them.
    pub fn make(&mut self, paths: Vec<PathBuf>, state: &AppState) {
        self.start(Asked::Make(paths), state);
    }

    /// Checks the files the list at `list` names, and shows how each
    /// held.
    pub fn check(&mut self, list: PathBuf, state: &AppState) {
        self.start(Asked::Check(list), state);
    }

    fn start(&mut self, asked: Asked, state: &AppState) {
        if let Some(run) = &self.run {
            run.progress.stop.store(true, Relaxed);
        }
        *self.saved.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let run = Arc::new(Run {
            asked,
            algo: self.algo,
            progress: Progress::default(),
            rows: Mutex::default(),
            done: AtomicBool::new(false),
            error: Mutex::default(),
        });
        let (job, wake) = (run.clone(), state.wake.clone());
        std::thread::spawn(move || {
            let push = |row| job.rows.lock().unwrap_or_else(|e| e.into_inner()).push(row);
            match &job.asked {
                Asked::Make(paths) => {
                    let (_, names) = listed_names(paths);
                    for (path, name) in paths.iter().zip(names) {
                        if job.progress.stop.load(Relaxed) {
                            break;
                        }
                        push(Row::Made(
                            name,
                            checksum::of_file(path, job.algo, &job.progress),
                        ));
                        wake.call();
                    }
                }
                Asked::Check(list) => {
                    let went = checksum::check(list, &job.progress, |c| {
                        push(Row::Checked(c));
                        wake.call();
                    });
                    if let Err(why) = went {
                        *job.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                    }
                }
            }
            job.done.store(true, Relaxed);
            wake.call();
        });
        self.run = Some(run);
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &mut AppState) {
        if !self.open {
            if let Some(run) = self.run.take() {
                run.progress.stop.store(true, Relaxed);
            }
            return;
        }
        let mut open = true;
        let mut again = None;
        egui::Window::new("Checksums")
            .open(&mut open)
            .collapsible(false)
            .default_size([640.0, 360.0])
            .show(ctx, |ui| {
                let Some(run) = self.run.clone() else {
                    ui.weak("Select files and ask for their checksums.");
                    return;
                };
                let done = run.done.load(Relaxed);
                let rows = run.rows.lock().unwrap_or_else(|e| e.into_inner()).clone();
                ui.horizontal(|ui| {
                    if let Asked::Make(paths) = &run.asked {
                        let before = self.algo;
                        egui::ComboBox::from_id_salt("checksum-kind")
                            .selected_text(self.algo.label())
                            .show_ui(ui, |ui| {
                                for algo in Algo::ALL {
                                    ui.selectable_value(&mut self.algo, algo, algo.label());
                                }
                            });
                        if self.algo != before {
                            again = Some(paths.clone());
                        }
                    }
                    let read = size::human(run.progress.bytes.load(Relaxed));
                    match done {
                        false => {
                            ui.spinner();
                            ui.weak(format!("Reading: {read} so far…"));
                            if ui.button("Stop").clicked() {
                                run.progress.stop.store(true, Relaxed);
                            }
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(200));
                        }
                        true => {
                            ui.weak(format!("{read} read"));
                        }
                    }
                });
                if let Some(why) = run.error.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    ui.colored_label(ui.visuals().error_fg_color, why);
                }
                if let Asked::Check(list) = &run.asked {
                    let good = (rows.iter())
                        .filter(|r| matches!(r, Row::Checked(c) if c.went == Ok(true)))
                        .count();
                    let bad = rows.len() - good;
                    ui.label(format!(
                        "{}: {good} as listed, {bad} not",
                        list.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
                let mono = egui::TextStyle::Monospace.resolve(ui.style());
                let ok = ffss_ui::theme::colors(ui.ctx()).ok;
                let error = ui.visuals().error_fg_color;
                egui::ScrollArea::both()
                    .max_height(260.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("checksums").striped(true).show(ui, |ui| {
                            for row in &rows {
                                match row {
                                    Row::Made(name, Ok(hash)) => {
                                        ui.label(RichText::new(hash).font(mono.clone()));
                                        ui.label(name);
                                    }
                                    Row::Made(name, Err(why)) => {
                                        ui.colored_label(error, why);
                                        ui.label(name);
                                    }
                                    Row::Checked(c) => {
                                        match &c.went {
                                            Ok(true) => ui.colored_label(ok, "✔ as listed"),
                                            Ok(false) => ui.colored_label(error, "✖ differs"),
                                            Err(why) => ui.colored_label(error, why),
                                        };
                                        ui.label(&c.name);
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    });
                let Asked::Make(paths) = &run.asked else {
                    return;
                };
                let sums: Vec<(String, String)> = (rows.iter())
                    .filter_map(|row| match row {
                        Row::Made(name, Ok(hash)) => Some((hash.clone(), name.clone())),
                        _ => None,
                    })
                    .collect();
                ui.horizontal(|ui| {
                    let all = done && !sums.is_empty();
                    if ui.add_enabled(all, egui::Button::new("Copy")).clicked() {
                        ui.ctx().copy_text(checksum::list(&sums));
                    }
                    let (dir, _) = listed_names(paths);
                    let name = match paths.as_slice() {
                        [one] => format!(
                            "{}.{}",
                            one.file_name().unwrap_or_default().to_string_lossy(),
                            run.algo.ending()
                        ),
                        _ => run.algo.list_name().to_owned(),
                    };
                    let label = format!("Save as {name}");
                    if ui
                        .add_enabled(all, egui::Button::new(label))
                        .on_hover_text(
                            "Writes the list beside the files. A file of that name is not replaced",
                        )
                        .clicked()
                    {
                        let (saved, wake, text) = (
                            self.saved.clone(),
                            state.wake.clone(),
                            checksum::list(&sums),
                        );
                        let to = dir.join(&name);
                        std::thread::spawn(move || {
                            use std::io::Write as _;
                            let went = std::fs::File::create_new(&to)
                                .and_then(|mut f| f.write_all(text.as_bytes()))
                                .map(|_| format!("Saved {}", to.display()))
                                .map_err(|e| match e.kind() {
                                    std::io::ErrorKind::AlreadyExists => format!(
                                        "{} is already there: it was not replaced",
                                        to.display()
                                    ),
                                    _ => format!("Could not write {}: {e}", to.display()),
                                });
                            *saved.lock().unwrap_or_else(|e| e.into_inner()) = Some(went);
                            wake.call();
                        });
                    }
                });
                match self
                    .saved
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                {
                    Some(Ok(said)) => drop(ui.weak(said)),
                    Some(Err(why)) => drop(ui.colored_label(error, why)),
                    None => {}
                }
            });
        if let Some(paths) = again {
            self.make(paths, state);
        }
        self.open &= open;
    }
}
