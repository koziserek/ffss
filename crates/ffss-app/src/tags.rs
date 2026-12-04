//! The tags and stars of the files that a Files pane shows, read beside
//! the window.
//!
//! Reading them is a question to the disk for each file (see
//! `ffss_core::tags`), so only the rows that are drawn are asked about,
//! each once for a reading of its folder, and on a thread of its own: a
//! disk that does not answer holds up the tags and nothing else. A
//! folder that changed is read again by the app, and its rows are asked
//! about again then; until the answer is there, a row shows what it
//! showed before.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use ffss_core::tags::{Color, Grade, Tags};
use ffss_core::{Entry, Listing, remote};
use ffss_ui::theme::Colors;

use crate::state::Wake;

/// What is known of more folders than this is forgotten, and asked
/// again where it is shown.
const FOLDERS_KEPT: usize = 32;

/// The tags that were read, and what was asked for.
#[derive(Default)]
pub struct Read {
    known: Arc<Mutex<Known>>,
    /// Counts the times the folders were read again: a file that a
    /// pane asks about by itself is asked about once for each.
    round: AtomicU64,
    /// Where the thread that reads takes its paths from: started with
    /// the first one.
    ask: OnceLock<Sender<(PathBuf, Wake)>>,
}

#[derive(Default)]
struct Known {
    tags: HashMap<PathBuf, Arc<Tags>>,
    /// For each folder, the reading of it that rows were asked about,
    /// and which of them. The listing itself is kept, not only where
    /// it is: a folder that is read again may land where the old one
    /// was.
    asked: HashMap<PathBuf, (Arc<Listing>, HashSet<OsString>)>,
    /// The files that were asked about by themselves, each with the
    /// round it was asked in.
    alone: HashMap<PathBuf, u64>,
}

/// What is known of more files than this that were asked about by
/// themselves is forgotten.
const ALONE_KEPT: usize = 256;

impl Read {
    /// The tags of `entry` in `listing` as far as they are known, and
    /// asks for them when this reading of the folder was not asked yet:
    /// `wake` is called when they are there. None for a file that
    /// cannot have any.
    pub fn of(&self, listing: &Arc<Listing>, entry: &Entry, wake: &Wake) -> Option<Arc<Tags>> {
        if !can_have(listing) {
            return None;
        }
        let path = entry.path_in(&listing.dir);
        let mut known = self.known.lock().ok()?;
        if known.asked.len() > FOLDERS_KEPT {
            known.asked.clear();
            known.alone.clear();
            known.tags.clear();
        }
        let asked = known
            .asked
            .entry(listing.dir.clone())
            .or_insert_with(|| (listing.clone(), HashSet::new()));
        if !Arc::ptr_eq(&asked.0, listing) {
            *asked = (listing.clone(), HashSet::new());
        }
        if asked.1.insert(entry.file_name.clone()) {
            let ask = self.ask.get_or_init(|| reader(self.known.clone()));
            let _ = ask.send((path.clone(), wake.clone()));
        }
        known.tags.get(&path).cloned()
    }
}

impl Read {
    /// The tags of the file at `path` as far as they are known, for a
    /// pane that shows one file and not a folder: asked for once, and
    /// once more after each time the folders were read again. `wake`
    /// is called when they are there.
    pub fn at(&self, path: &Path, wake: &Wake) -> Option<Arc<Tags>> {
        let round = self.round.load(Relaxed);
        let mut known = self.known.lock().ok()?;
        if known.alone.len() > ALONE_KEPT {
            known.alone.clear();
        }
        if known.alone.insert(path.to_owned(), round) != Some(round) {
            let ask = self.ask.get_or_init(|| reader(self.known.clone()));
            let _ = ask.send((path.to_owned(), wake.clone()));
        }
        known.tags.get(path).cloned()
    }

    /// The folders were read again: what a file by itself was given
    /// may have changed.
    pub fn again(&self) {
        self.round.fetch_add(1, Relaxed);
    }
}

/// Why the file at `path` cannot be given stars, when it cannot: the
/// file is on a server or in an archive.
pub fn can_rate(path: &Path) -> Result<(), &'static str> {
    if remote::is_inside(path) {
        return Err("A file on a server keeps no stars");
    }
    if ffss_core::archive::is_inside(path) {
        return Err("A file in an archive keeps no stars");
    }
    Ok(())
}

/// Whether the files of `listing` are on a disk that may keep tags.
fn can_have(listing: &Listing) -> bool {
    listing.archive.is_none() && !remote::is_inside(&listing.dir)
}

/// Starts the thread that reads the tags of the paths it is sent, and
/// gives where to send them.
fn reader(known: Arc<Mutex<Known>>) -> Sender<(PathBuf, Wake)> {
    let (tx, rx) = channel::<(PathBuf, Wake)>();
    ffss_ui::diagnostics::count_background();
    std::thread::spawn(move || {
        for (path, wake) in rx {
            let tags = Arc::new(ffss_core::tags::of(&path));
            let Ok(mut known) = known.lock() else {
                return;
            };
            let old = known.tags.insert(path, tags.clone());
            drop(known);
            // Only what changes a row asks for a new frame: a file
            // without tags shows as it did before it was asked about.
            let before = old.is_some_and(|old| !old.is_empty());
            if before || !tags.is_empty() {
                wake.call();
            }
        }
    });
    tx
}

/// The colour a tag of `color` is drawn in: the one a terminal has for
/// it in the theme, and for orange the one between its red and yellow.
pub fn color(colors: &Colors, color: Color) -> egui::Color32 {
    let term = colors.terminal;
    match color {
        Color::Grey => term[8],
        Color::Green => term[2],
        Color::Purple => term[5],
        Color::Blue => term[4],
        Color::Yellow => term[3],
        Color::Red => term[1],
        Color::Orange => term[1].lerp_to_gamma(term[3], 0.5),
    }
}

/// What a row or the Properties say about `tags` in full, a line for
/// each of the tags, the stars and the comment that are there.
pub fn in_words(tags: &Tags) -> String {
    let mut lines = Vec::new();
    if !tags.tags.is_empty() {
        lines.push(format!("Tags: {}", tags.names()));
    }
    if tags.rating > 0 {
        lines.push(format!("Stars: {}", stars_of_five(tags)));
    }
    if tags.rejected() {
        lines.push("Rejected".to_owned());
    }
    if let Some(comment) = &tags.comment {
        lines.push(format!("Comment: {comment}"));
    }
    if let Some(seen) = &tags.notes {
        let notes = &seen.notes;
        let said = [
            ("Label", notes.label.clone()),
            ("Title", notes.title.clone()),
            ("Description", notes.description.clone()),
            (
                "Keywords",
                Some(notes.keywords.join(", ")).filter(|k| !k.is_empty()),
            ),
        ];
        for (what, text) in said {
            if let Some(text) = text {
                lines.push(format!("{what}: {text}"));
            }
        }
        if seen.differ {
            lines.push(DIFFER_HINT.to_owned());
        }
    }
    lines.join("\n")
}

/// The stars as a number: `4 of 5`, `3.5 of 5`.
pub fn stars_of_five(tags: &Tags) -> String {
    match tags.rating % 2 {
        0 => format!("{} of 5", tags.rating / 2),
        _ => format!("{}.5 of 5", tags.rating / 2),
    }
}

/// A dot for each tag that has a colour, in a row.
pub fn dots(ui: &mut egui::Ui, tags: &Tags, colors: &Colors) {
    let across = (ui.text_style_height(&egui::TextStyle::Body) * 0.6).round();
    for tag in &tags.tags {
        if let Some(of) = tag.color {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(across), egui::Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), across / 2.0, color(colors, of));
        }
    }
}

/// The mark of a file whose two notes files say different things.
pub const DIFFER: &str = "≠";

/// What that mark means, and what puts it right.
pub const DIFFER_HINT: &str = "Its two notes files say different things: what the one changed \
                               last says is shown. \"Notes files: bring in sync\" makes them \
                               the same";

/// The mark of a file that is rejected, on its button.
pub const REJECT: &str = "✖";

/// What a click on the star `star` of five asks for when the file has
/// `now`: that many stars, or none when it has just that many.
pub fn clicked(now: Grade, star: u8) -> Grade {
    match now == Grade::stars(star) {
        true => Grade::stars(0),
        false => Grade::stars(star),
    }
}

/// The mark for rejected and five stars in a row, to click: the stars
/// the file has are in the colour of the text and the others faint. A
/// click on a star gives that many, a click on the last star it has
/// takes them all away, and the mark rejects the file or takes that
/// back. Gives the grade that was asked for, if one was.
pub fn pick(ui: &mut egui::Ui, now: Grade) -> Option<Grade> {
    let mut asked = None;
    let rejected = now == Grade::Rejected;
    let reject = ui
        .selectable_label(rejected, REJECT)
        .on_hover_text(match rejected {
            true => "Rejected. A click takes that back",
            false => "Reject it",
        });
    if reject.clicked() {
        asked = Some(match rejected {
            true => Grade::stars(0),
            false => Grade::Rejected,
        });
    }
    let (strong, faint) = (
        ui.visuals().strong_text_color(),
        ui.visuals().weak_text_color(),
    );
    ui.spacing_mut().item_spacing.x = 0.0;
    for star in 1..=5 {
        let has = !rejected && now.whole() >= star;
        let text = egui::RichText::new("★").color(if has { strong } else { faint });
        let label = egui::Label::new(text).sense(egui::Sense::click());
        let hint = match (now == Grade::stars(star), star) {
            (true, _) => "Take the stars away".to_owned(),
            (false, 1) => "1 star".to_owned(),
            (false, stars) => format!("{stars} stars"),
        };
        if ui.add(label).on_hover_text(hint).clicked() {
            asked = Some(clicked(now, star));
        }
    }
    asked
}

/// Whether tags are shown in a Files pane that never said. Every
/// system has them: where it keeps none on a file, the notes file
/// beside a photo keeps its stars.
pub fn usual() -> bool {
    true
}
