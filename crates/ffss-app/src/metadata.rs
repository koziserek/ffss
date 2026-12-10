//! The Metadata pane: what is noted about the file the cursor of a
//! Files pane is on, and what the file says of itself.
//!
//! - Its stars, to give as in the Preview pane.
//! - Its tags, to change, for any file on a disk that keeps them
//!   (`ffss_core::tags::retag`). A photo's keywords are its tags: they
//!   are one box, written to both.
//! - Its label, title and description, to change. They are kept in the
//!   notes file beside a photo (`ffss_core::sidecar`), so only a photo,
//!   or a file that has a notes file, has them.
//!
//!   A change is written when its box is left or Enter is pressed, as
//!   a task that Undo takes back.
//! - Which notes files it has, and a button that brings two of them in
//!   sync when they say different things.
//! - What a photo says of how it was taken, and a piece of music of
//!   what it is (`ffss_core::meta`): read only, and read beside the
//!   window, once for each state of the file ([`Read`]).
//! - The other files of its row with how long each is, in a pane that
//!   folds files of the same name.
//!
//! It goes by a Files pane as the Preview pane does: the one last
//! used, or the one it is locked to.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use egui::RichText;
use ffss_core::list::Kind as EntryKind;
use ffss_core::meta::{self, Facts};
use ffss_core::tags::{self as given, Grade};
use ffss_core::xmp::{Field, Notes};
use ffss_ui::shell::Head;
use serde::{Deserialize, Serialize};

use crate::panes::Link;
use crate::state::{Action, AppState, Wake};

/// What a Metadata pane goes by, and the boxes it is typed into.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MetadataPane {
    /// Which Files pane it shows the cursor of.
    #[serde(flatten)]
    pub link: Link,
    #[serde(skip)]
    edit: Edit,
}

/// The notes of one file as they are typed.
#[derive(Debug, Clone, Default, PartialEq)]
struct Edit {
    path: Option<PathBuf>,
    /// What the notes files said when the boxes were filled, with what
    /// was written since.
    loaded: Notes,
    /// The tags the file had when the box was filled, with what was
    /// written since.
    loaded_tags: Vec<String>,
    label: String,
    title: String,
    description: String,
    tags: String,
    /// Whether one of the boxes has the keys: they are not filled
    /// again under the hands of whoever types.
    typing: bool,
}

impl Edit {
    fn fill(&mut self, path: &Path, notes: &Notes, tags: &[String]) {
        *self = Edit {
            path: Some(path.to_owned()),
            loaded: notes.clone(),
            loaded_tags: tags.to_vec(),
            label: notes.label.clone().unwrap_or_default(),
            title: notes.title.clone().unwrap_or_default(),
            description: notes.description.clone().unwrap_or_default(),
            tags: tags.join(", "),
            typing: false,
        };
    }
}

/// The tags of a text with commas or semicolons between them.
pub fn tags_of(text: &str) -> Vec<String> {
    given::cleaned(text.split(';'))
}

/// When a file was changed and how long it is: what it says of itself
/// is read again when either is another.
pub type Stamp = (Option<SystemTime>, Option<u64>);

/// What files say of themselves, read beside the window.
#[derive(Default)]
pub struct Read {
    known: Arc<Mutex<Known>>,
    ask: OnceLock<Sender<(PathBuf, Stamp, Wake)>>,
}

#[derive(Default)]
struct Known {
    said: HashMap<PathBuf, (Stamp, Option<Arc<Facts>>)>,
    asked: HashSet<(PathBuf, Stamp)>,
}

/// What is known of more files than this is forgotten.
const KEPT: usize = 256;

impl Read {
    /// What the file at `path` says of itself, as far as it was read:
    /// None while it is, and `wake` is called when it was.
    pub fn of(&self, path: &Path, stamp: Stamp, wake: &Wake) -> Option<Option<Arc<Facts>>> {
        let mut known = self.known.lock().ok()?;
        if let Some((of, said)) = known.said.get(path)
            && *of == stamp
        {
            return Some(said.clone());
        }
        if known.asked.len() > KEPT {
            known.asked.clear();
            known.said.clear();
        }
        if known.asked.insert((path.to_owned(), stamp)) {
            let ask = self.ask.get_or_init(|| reader(self.known.clone()));
            let _ = ask.send((path.to_owned(), stamp, wake.clone()));
        }
        None
    }
}

fn reader(known: Arc<Mutex<Known>>) -> Sender<(PathBuf, Stamp, Wake)> {
    let (tx, rx) = channel::<(PathBuf, Stamp, Wake)>();
    ffss_ui::diagnostics::count_background();
    std::thread::spawn(move || {
        for (path, stamp, wake) in rx {
            let said = meta::of(&path).map(Arc::new);
            let Ok(mut known) = known.lock() else {
                return;
            };
            known.said.insert(path, (stamp, said));
            drop(known);
            wake.call();
        }
    });
    tx
}

/// What the pane says where the cursor is on no file.
pub const NO_FILE: &str = "The cursor of the Files pane is on no file";

/// What it says of a file that keeps no notes.
pub const NO_NOTES: &str = "A title and a description are kept in the notes file beside a \
                            photo. This file is no photo and has no notes file";

pub fn ui(mut head: Head<'_>, pane: &mut MetadataPane, state: &mut AppState) {
    crate::panes::link_button(head.bar(), &mut pane.link, state);
    let shows = state.shown_to(pane.link);
    let picked = (shows.picked).filter(|(_, entry)| entry.kind == EntryKind::File);
    if let Some((_, entry)) = &picked {
        head.bar().label(RichText::new(&entry.name).strong());
    }
    let ui = &mut head.body();
    let Some((path, entry)) = picked else {
        ui.weak(NO_FILE);
        return;
    };
    if ffss_core::remote::is_inside(&path) {
        ui.weak("A file on a server keeps no notes here");
        return;
    }
    let given = state.tags.at(&path, &state.wake);
    let said = (state.facts).of(&path, (entry.modified, entry.size), &state.wake);
    let seen = given.as_ref().and_then(|given| given.notes.clone());
    let notes = seen.as_ref().map(|seen| seen.notes.clone());
    // The boxes say what the notes files say, but for what is being
    // typed.
    let now = notes.clone().unwrap_or_default();
    let tags_now = given
        .as_ref()
        .map(|given| given.given())
        .unwrap_or_default();
    let edit = &mut pane.edit;
    let other = edit.path.as_deref() != Some(path.as_path());
    let differ = !edit.loaded.same(&now) || edit.loaded_tags != tags_now;
    if other || (!edit.typing && given.is_some() && differ) {
        edit.fill(&path, &now, &tags_now);
    }
    let mut typing = false;
    // The files of its row, where the pane it goes by folds them.
    let with: Vec<PathBuf> = match state.picked.as_ref().map(|(picked, _)| picked) == Some(&path) {
        true => state.picked_with.clone(),
        false => Vec::new(),
    };
    let mut asked: Vec<Action> = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.weak("Stars");
                let grade = given
                    .as_ref()
                    .map_or(Grade::stars(0), |given| given.grade());
                if let Some(grade) = ui.scope(|ui| crate::tags::pick(ui, grade)).inner {
                    asked.push(Action::RateFiles(vec![path.clone()], grade));
                }
            });
            match given::can_tag(&path) {
                Ok(()) => {
                    egui::Grid::new("metadata-tags")
                        .num_columns(2)
                        .show(ui, |ui| {
                            let label = ui.weak("Tags");
                            let across = ui.available_width().max(80.0);
                            let r = ui
                                .add(
                                    egui::TextEdit::singleline(&mut edit.tags)
                                        .hint_text("With commas between them")
                                        .desired_width(across),
                                )
                                .labelled_by(label.id);
                            typing |= r.has_focus();
                            let tags = tags_of(&edit.tags);
                            if r.lost_focus() && tags != edit.loaded_tags {
                                edit.loaded_tags = tags.clone();
                                asked.push(Action::TagFiles(vec![path.clone()], tags));
                            }
                            ui.end_row();
                        });
                }
                Err(why) => {
                    ui.weak(why);
                }
            }
            if seen.is_some() || ffss_core::sidecar::kept_for(&path) {
                let mut wrote: Vec<Field> = Vec::new();
                egui::Grid::new("metadata-notes")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let mut row =
                            |ui: &mut egui::Ui,
                             name: &str,
                             hint: &str,
                             text: &mut String,
                             lines: usize,
                             field: &dyn Fn(&str) -> Field| {
                                let label = ui.weak(name);
                                let across = ui.available_width().max(80.0);
                                let edit = match lines {
                                    1 => egui::TextEdit::singleline(text),
                                    lines => egui::TextEdit::multiline(text).desired_rows(lines),
                                };
                                let r = ui
                                    .add(edit.hint_text(hint).desired_width(across))
                                    .labelled_by(label.id);
                                typing |= r.has_focus();
                                if r.lost_focus() {
                                    wrote.push(field(text));
                                }
                                ui.end_row();
                            };
                        row(ui, "Title", "", &mut edit.title, 1, &|text| {
                            Field::Title(text.to_owned())
                        });
                        row(ui, "Description", "", &mut edit.description, 2, &|text| {
                            Field::Description(text.to_owned())
                        });
                        row(
                            ui,
                            "Label",
                            "A colour, as Red, or a word of your own",
                            &mut edit.label,
                            1,
                            &|text| Field::Label(text.to_owned()),
                        );
                    });
                // Only what says something else than the notes files.
                wrote.retain(|field| !edit.loaded.clone().with(field).same(&edit.loaded));
                if !wrote.is_empty() {
                    edit.loaded = wrote.iter().fold(edit.loaded.clone(), Notes::with);
                    asked.push(Action::NoteFiles(vec![path.clone()], wrote));
                }
            } else {
                ui.weak(NO_NOTES);
            }
            if let Some(seen) = &seen {
                let names: Vec<String> = (seen.files.iter())
                    .filter_map(|file| Some(file.file_name()?.to_string_lossy().into_owned()))
                    .collect();
                ui.weak(format!("Kept in {}", names.join(" and ")));
                if seen.differ {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!(
                                "{} The two say different things: what {} says is shown",
                                crate::tags::DIFFER,
                                names.first().map(String::as_str).unwrap_or_default()
                            ),
                        );
                        if ui.button("Bring in sync").clicked() {
                            let job = ffss_core::ops::Job::SyncNotes(vec![path.clone()]);
                            asked.push(Action::Start(job));
                        }
                    });
                }
            }
            match &said {
                Some(Some(facts)) => {
                    ui.separator();
                    ui.strong(match facts.kind {
                        meta::Kind::Photo => "The photo says",
                        meta::Kind::Music => "The music says",
                    });
                    egui::Grid::new("metadata-facts")
                        .num_columns(2)
                        .show(ui, |ui| {
                            for (what, text) in &facts.lines {
                                ui.weak(*what);
                                ui.add(egui::Label::new(text).wrap());
                                ui.end_row();
                            }
                        });
                }
                Some(None) if meta::kind_of(&path).is_some() => {
                    ui.separator();
                    ui.weak("The file says nothing of itself");
                }
                Some(None) => {}
                None => {
                    ui.separator();
                    ui.weak("Reading…");
                }
            }
            if !with.is_empty() {
                ui.separator();
                ui.strong("In its row");
                egui::Grid::new("metadata-row")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for (at, other) in with.iter().enumerate() {
                            let Some(name) = other.file_name() else {
                                continue;
                            };
                            ui.label(name.to_string_lossy());
                            let size = state.picked_with_sizes.get(at).copied().flatten();
                            ui.weak(size.map(ffss_core::size::human).unwrap_or_default());
                            ui.end_row();
                        }
                    });
                ui.weak("Stars and notes that are given here are given to these too");
            }
        });
    pane.edit.typing = typing;
    for action in asked {
        state.request(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_parted_by_commas_and_the_boxes_filled_from_the_notes() {
        assert_eq!(tags_of(" sea, sky;;  dawn ,Sea"), ["sea", "sky", "dawn"]);
        let notes = Notes {
            rating: Some(3),
            label: Some("Red".to_owned()),
            title: Some("Dawn".to_owned()),
            description: None,
            keywords: vec!["sea".to_owned(), "sky".to_owned()],
        };
        let mut edit = Edit {
            typing: true,
            ..Default::default()
        };
        edit.fill(Path::new("/a/b.jpg"), &notes, &notes.keywords);
        assert_eq!(
            (edit.title.as_str(), edit.tags.as_str()),
            ("Dawn", "sea, sky")
        );
        assert_eq!(
            (edit.label.as_str(), edit.description.as_str()),
            ("Red", "")
        );
        assert!(!edit.typing && edit.loaded == notes && edit.loaded_tags == notes.keywords);
    }

    #[test]
    fn what_a_file_says_is_read_once_for_each_state_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "text").unwrap();
        let read = Read::default();
        let (tx, rx) = channel();
        let wake = Wake::new(move || {
            let _ = tx.send(());
        });
        let stamp: Stamp = (None, Some(4));
        assert_eq!(read.of(&path, stamp, &wake), None);
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(read.of(&path, stamp, &wake), Some(None));
        // Another length: asked again.
        assert_eq!(read.of(&path, (None, Some(5)), &wake), None);
    }
}
