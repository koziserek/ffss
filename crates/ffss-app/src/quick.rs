//! The quick filter of a Files pane: a bar over the list that narrows it
//! down by a text, by stars and by a tag, all at once.
//!
//! The text is held against the names. It matches loosely as it starts:
//! a name is kept when it has the letters of the text in their order,
//! with anything between them, so `bch24` keeps `beach 2024.jpg`
//! (`ffss_core::pattern`, `Pattern::fuzzy`). The pane can be made to
//! match exactly, as a part of a name, and so can all panes that do not
//! say for themselves. A text with `*` or `?` is a pattern either way.
//!
//! The stars keep what has that many or more, or only what is rejected.
//! The tag keeps what has a tag, what has none, or what has one tag of
//! those the files of the folder have. A tag is what the system keeps
//! on a file (`ffss_core::tags`) and the label and the keywords of the
//! notes file beside a photo; `Rejected` is not one here, since it says
//! the same as the stars. A notes file has the tags written in it, so
//! it is listed beside its photo, but the list of tags to pick from
//! counts the photo alone.
//!
//! Stars and tags are a question to the disk for each file, so they
//! are asked for every file of the folder only when the filter asks
//! about them, or its list of tags is opened: beside the window, once
//! for each reading of the folder. Folders have neither, and are not
//! listed while the filter asks for stars or a tag.
//!
//! The text belongs to the folder it was typed for and is taken away
//! when the pane goes to another one; the stars and the tag stay, as a
//! way of looking at each folder that is gone to.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use egui::Ui;
use egui_tiles::TileId;
use ffss_core::Listing;
use ffss_core::tags::{Grade, REJECTED, Tags};

use crate::commands::Cmd;
use crate::panes::FilesPane;
use crate::state::{AppState, Select};

/// Which files a tag filter keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagIs {
    /// Those with a tag, whichever.
    Any,
    /// Those with no tag.
    None,
    /// Those with this tag, whatever the case of its letters.
    Named(String),
}

impl TagIs {
    /// Whether a file with `tags` is kept.
    pub fn keeps(&self, tags: &[String]) -> bool {
        match self {
            TagIs::Any => !tags.is_empty(),
            TagIs::None => tags.is_empty(),
            TagIs::Named(name) => tags.iter().any(|tag| same_tag(tag, name)),
        }
    }

    fn label(&self) -> String {
        match self {
            TagIs::Any => "With a tag".to_owned(),
            TagIs::None => "Without a tag".to_owned(),
            TagIs::Named(name) => format!("Tag: {name}"),
        }
    }
}

/// Whether two names are of the same tag: the case of the letters and
/// spaces around it do not count.
fn same_tag(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The tags of a file as the filter sees them (see the module), each
/// once.
pub fn tags_of(given: &Tags) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        let name = name.trim();
        if !name.is_empty()
            && !same_tag(name, REJECTED)
            && !tags.iter().any(|has| same_tag(has, name))
        {
            tags.push(name.to_owned());
        }
    };
    for tag in &given.tags {
        add(&tag.name);
    }
    if let Some(seen) = &given.notes {
        if let Some(label) = &seen.notes.label {
            add(label);
        }
        for keyword in &seen.notes.keywords {
            add(keyword);
        }
    }
    tags
}

/// Whether a file of `grade` is kept by the stars `by` asks for.
pub fn grade_keeps(by: Select, grade: Grade) -> bool {
    match by {
        Select::Stars(stars) => grade.whole() >= stars,
        Select::Rejected => grade == Grade::Rejected,
        _ => true,
    }
}

/// What a file was given, as far as the filter asks.
#[derive(Debug, Clone)]
struct Noted {
    grade: Grade,
    tags: Vec<String>,
    /// The file is a notes file beside a photo: it has the photo's
    /// tags, and is not counted again for them.
    notes: bool,
}

/// What the files of a folder were given, by their names, and the tags
/// among them with how many files have each, in the order of their
/// names.
#[derive(Debug, Default)]
struct Notes {
    of: HashMap<String, Noted>,
    tags: Vec<(String, usize)>,
}

impl Notes {
    fn read(listing: &Listing) -> Notes {
        let can = listing.archive.is_none() && !ffss_core::remote::is_inside(&listing.dir);
        let of: HashMap<String, Noted> = (listing.entries.iter())
            .filter(|entry| can && !entry.is_folder())
            .map(|entry| {
                let path = entry.path_in(&listing.dir);
                let given = ffss_core::tags::of(&path);
                let noted = Noted {
                    grade: given.grade(),
                    tags: tags_of(&given),
                    notes: ffss_core::sidecar::is_notes(&path),
                };
                (entry.name.clone(), noted)
            })
            .collect();
        // Each tag under the way the first file by name writes it,
        // counted whatever the case of its letters.
        let mut counted: BTreeMap<String, (String, usize)> = BTreeMap::new();
        let mut files: Vec<(&String, &Noted)> = of.iter().filter(|(_, n)| !n.notes).collect();
        files.sort_unstable_by_key(|(name, _)| *name);
        for (_, noted) in files {
            for tag in &noted.tags {
                let had = counted.entry(tag.to_lowercase());
                had.or_insert_with(|| (tag.clone(), 0)).1 += 1;
            }
        }
        Notes {
            of,
            tags: counted.into_values().collect(),
        }
    }
}

/// What the rows of a pane are once its stars and tag were asked about,
/// and what the bar shows of them.
pub struct Found {
    pub rows: Arc<Vec<usize>>,
    /// The disk is still being asked: the rows are those of the answer
    /// before, or none.
    pub reading: bool,
    /// The tags the files of the folder have, with how many have each,
    /// where they were asked for.
    tags: Option<Arc<Notes>>,
}

/// The rows of `order` that the stars and the tag of the pane keep. See
/// the module.
///
/// Until the disk answered, the rows are those of the answer before it
/// for the same folder: a file that was just given stars does not make
/// the list jump.
pub fn rows(
    ui: &Ui,
    tile: TileId,
    listing: &Arc<Listing>,
    pane: &FilesPane,
    order: Arc<Vec<usize>>,
) -> Found {
    type Answer = Arc<OnceLock<Arc<Notes>>>;
    type Rows = Arc<Vec<usize>>;
    /// What the rows were made of, and the rows.
    type Made = (Rows, Arc<Notes>, Option<Select>, Option<TagIs>, Rows);
    #[derive(Clone)]
    struct Kept {
        listing: Arc<Listing>,
        answer: Answer,
        /// The answer before this one, for the same folder.
        last: Option<Arc<Notes>>,
        made: Option<Made>,
    }
    let id = egui::Id::unique(("files-quick", tile));
    let filters = pane.only.is_some() || pane.tag.is_some();
    if !filters && !pane.want_tags {
        ui.data_mut(|d| d.remove::<Kept>(id));
        return Found {
            rows: order,
            reading: false,
            tags: None,
        };
    }
    let mut kept = ui.data(|d| d.get_temp::<Kept>(id));
    if !kept
        .as_ref()
        .is_some_and(|k| Arc::ptr_eq(&k.listing, listing))
    {
        let last = (kept.as_ref())
            .filter(|k| k.listing.dir == listing.dir)
            .and_then(|k| k.answer.get().cloned().or(k.last.clone()));
        let answer: Answer = Default::default();
        let (ctx, read, to) = (ui.ctx().clone(), listing.clone(), answer.clone());
        ffss_ui::diagnostics::count_background();
        std::thread::spawn(move || {
            let _ = to.set(Arc::new(Notes::read(&read)));
            ctx.request_repaint();
        });
        kept = Some(Kept {
            listing: listing.clone(),
            answer,
            last,
            made: None,
        });
    }
    let Some(mut kept) = kept else {
        unreachable!("kept was just made");
    };
    let reading = kept.answer.get().is_none();
    let notes = kept.answer.get().cloned().or(kept.last.clone());
    let rows = match (&notes, &kept.made) {
        _ if !filters => order,
        (None, _) => Arc::new(Vec::new()),
        (Some(notes), Some((of, from, only, tag, rows)))
            if Arc::ptr_eq(of, &order)
                && Arc::ptr_eq(from, notes)
                && *only == pane.only
                && *tag == pane.tag =>
        {
            rows.clone()
        }
        (Some(notes), _) => {
            let keeps = |noted: &Noted| {
                pane.only.is_none_or(|by| grade_keeps(by, noted.grade))
                    && pane.tag.as_ref().is_none_or(|tag| tag.keeps(&noted.tags))
            };
            let rows: Vec<usize> = (order.iter().copied())
                .filter(|at| (notes.of.get(&listing.entries[*at].name)).is_some_and(keeps))
                .collect();
            let rows = Arc::new(rows);
            let made = (order, notes.clone(), pane.only, pane.tag.clone());
            kept.made = Some((made.0, made.1, made.2, made.3, rows.clone()));
            rows
        }
    };
    ui.data_mut(|d| d.insert_temp(id, kept));
    Found {
        rows,
        reading,
        tags: notes,
    }
}

/// What the status line says after the filter of a pane, `whose`, was
/// made to match `exact`ly or loosely.
pub fn said_of(exact: bool, whose: &str) -> String {
    match exact {
        true => format!("{whose} matches exactly: a part of a name, or a pattern such as *.jpg"),
        false => format!("{whose} matches loosely: the letters typed, in their order"),
    }
}

/// The stars a pane lists only, as the bar says them.
fn stars_label(only: Option<Select>) -> String {
    match only {
        Some(Select::Stars(5)) => "★★★★★".to_owned(),
        Some(Select::Stars(stars)) => format!("{} or more", "★".repeat(stars.into())),
        Some(_) => "Rejected".to_owned(),
        None => "Any stars".to_owned(),
    }
}

/// Whether the bar of the pane is shown: it was opened, or it filters.
pub fn shown(pane: &FilesPane) -> bool {
    pane.quick || pane.filtered()
}

/// The bar of the quick filter, over the list: the box of the text,
/// whether it matches exactly, the stars and the tag. `found` is what
/// the rows were made with.
pub fn bar(ui: &mut Ui, tile: TileId, pane: &mut FilesPane, state: &AppState, found: &Found) {
    // A key asked for the box: the bar opens, and the box takes what is
    // typed.
    // A click that opened it would take the keys away from the box
    // again as the button is let go, so the box waits for that.
    if pane.ask_filter {
        pane.quick = true;
    }
    let clicking = ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
    let focus = pane.ask_filter && !clicking;
    if focus {
        pane.ask_filter = false;
    } else if pane.ask_filter {
        ui.ctx().request_repaint();
    }
    if !shown(pane) {
        pane.want_tags = false;
        return;
    }
    let keys = &state.keymap;
    let hint = |what: &str, cmd: Cmd| match keys.text(cmd) {
        k if k.is_empty() => what.to_owned(),
        k => format!("{what} ({k})"),
    };
    let before = (pane.filter.clone(), pane.exact, pane.only, pane.tag.clone());
    let exact = pane.filter_exact(state.filter_exact);
    ui.horizontal_wrapped(|ui| {
        let hint_text = match exact {
            true => "Filter: part of a name…",
            false => "Filter…",
        };
        let r = ui.add(
            egui::TextEdit::singleline(&mut pane.filter)
                .hint_text(hint_text)
                .desired_width(150.0),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter"));
        if focus {
            r.request_focus();
        }
        // Esc in an empty box closes the bar, when it filters nothing.
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) && !pane.filtered() {
            pane.quick = false;
        }
        let (word, about) = match exact {
            true => (
                "Exact",
                "Matches a part of a name, or a pattern such as *.jpg. A click makes it match \
                 loosely, the letters typed in their order",
            ),
            false => (
                "Fuzzy",
                "Matches the letters typed in their order, with anything between them: bch24 \
                 keeps beach 2024.jpg. A click makes it match exactly",
            ),
        };
        let r = ui.selectable_label(exact, word);
        let named = format!("Filter matching: {word}");
        r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
        if r.on_hover_text(hint(about, Cmd::FilterExact)).clicked() {
            pane.exact = Some(!exact);
        }

        let stars = egui::ComboBox::from_id_salt(("quick-stars", tile))
            .selected_text(stars_label(pane.only))
            .width(0.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut pane.only, None, "Any stars");
                for stars in 1..=5u8 {
                    let by = Some(Select::Stars(stars));
                    ui.selectable_value(&mut pane.only, by, stars_label(by));
                }
                let rejected = Some(Select::Rejected);
                ui.selectable_value(&mut pane.only, rejected, "Rejected");
            });
        let named = format!("Stars: {}", stars_label(pane.only));
        (stars.response)
            .widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &named));
        stars
            .response
            .on_hover_text("List only what has this many stars or more, or what is rejected");

        let tag_label = pane
            .tag
            .as_ref()
            .map_or("Any tags".to_owned(), TagIs::label);
        let tags = egui::ComboBox::from_id_salt(("quick-tag", tile))
            .selected_text(&tag_label)
            .width(0.0)
            .height(320.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut pane.tag, None, "Any tags");
                ui.selectable_value(&mut pane.tag, Some(TagIs::Any), "With a tag");
                ui.selectable_value(&mut pane.tag, Some(TagIs::None), "Without a tag");
                ui.separator();
                let known = found.tags.as_ref().map(|notes| notes.tags.as_slice());
                match known {
                    Some([]) if !found.reading => drop(ui.weak("No file here has a tag")),
                    Some(tags) => {
                        for (name, files) in tags {
                            let is = Some(TagIs::Named(name.clone()));
                            let label =
                                format!("{name}  ({})", ffss_core::size::thousands(*files as u64));
                            ui.selectable_value(&mut pane.tag, is, label);
                        }
                    }
                    None => {}
                }
                // One that was picked in another folder, where no file
                // here has it.
                if let Some(TagIs::Named(name)) = pane.tag.clone()
                    && !known
                        .unwrap_or_default()
                        .iter()
                        .any(|(has, _)| same_tag(has, &name))
                {
                    let label = format!("{name}  (0)");
                    ui.selectable_value(&mut pane.tag, Some(TagIs::Named(name)), label);
                }
                if found.reading {
                    ui.weak("Reading the tags…");
                }
            });
        // The tags of the folder are read once the list is opened.
        if tags.inner.is_some() && !pane.want_tags {
            pane.want_tags = true;
            ui.ctx().request_repaint();
        }
        let named = tag_label.clone();
        (tags.response)
            .widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &named));
        tags.response.on_hover_text(
            "List only what has a tag, what has none, or what has one of the tags here. The \
                 label and keywords of a photo's notes file count as tags",
        );

        let r = ui.button("Clear filter");
        let r = r.on_hover_text(hint(
            "Take the filter away and close its bar",
            Cmd::ClearFilter,
        ));
        if r.clicked() {
            pane.clear_filter();
        }
        // After the button, which would else move away from under the
        // pointer when the reading ends.
        if found.reading && (pane.only.is_some() || pane.tag.is_some()) {
            ui.spinner();
        }
    });
    if before != (pane.filter.clone(), pane.exact, pane.only, pane.tag.clone()) {
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ffss_core::tags::Tag;

    #[test]
    fn a_tag_filter_keeps_what_has_any_none_or_the_one_asked_for() {
        let tags = vec!["Holiday".to_owned(), "Anna".to_owned()];
        let none: Vec<String> = Vec::new();
        assert!(TagIs::Any.keeps(&tags));
        assert!(!TagIs::Any.keeps(&none));
        assert!(TagIs::None.keeps(&none));
        assert!(!TagIs::None.keeps(&tags));
        assert!(TagIs::Named("holiday".into()).keeps(&tags));
        assert!(TagIs::Named(" ANNA ".into()).keeps(&tags));
        assert!(!TagIs::Named("Hol".into()).keeps(&tags));
    }

    #[test]
    fn the_tags_of_a_file_are_its_own_and_its_notes_but_not_rejected() {
        let tag = |name: &str| Tag {
            name: name.to_owned(),
            color: None,
        };
        let mut given = Tags {
            tags: vec![tag("Red"), tag("Rejected"), tag("red")],
            ..Default::default()
        };
        assert_eq!(tags_of(&given), ["Red"]);
        let notes = ffss_core::xmp::Notes {
            label: Some("Green".into()),
            keywords: vec!["beach".into(), "RED".into(), " ".into()],
            ..Default::default()
        };
        given.notes = Some(Box::new(ffss_core::sidecar::Seen {
            notes,
            differ: false,
            files: Vec::new(),
        }));
        assert_eq!(tags_of(&given), ["Red", "Green", "beach"]);
        assert!(tags_of(&Tags::default()).is_empty());
    }

    #[test]
    fn stars_keep_what_has_as_many_or_more_and_rejected_only_what_is() {
        assert!(grade_keeps(Select::Stars(3), Grade::stars(3)));
        assert!(grade_keeps(Select::Stars(3), Grade::stars(5)));
        assert!(!grade_keeps(Select::Stars(3), Grade::stars(2)));
        assert!(!grade_keeps(Select::Stars(1), Grade::Rejected));
        assert!(grade_keeps(Select::Rejected, Grade::Rejected));
        assert!(!grade_keeps(Select::Rejected, Grade::stars(0)));
    }
}
