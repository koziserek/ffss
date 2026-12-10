//! The Files pane: one folder as a list of names with sizes and dates.
//!
//! Its header goes back, forward and up, and shows the path as buttons,
//! one for each folder on the way. A click on a column's heading orders
//! the list by it, folders by how large they are with all that is in
//! them where that is known. Folders are listed before the files or
//! among them, as the pane was told or as is usual. The edge between
//! two headings is dragged to make a column wider or narrower, a
//! heading is dragged to put its column at another place, and the
//! right-click menu of the headings hides a column and shows it again;
//! the pane keeps all three.
//! The arrow keys move the cursor, Enter goes into a
//! folder or opens a file, and Backspace goes up.
//! Where the user wants it (the right-click menu of the headings, or
//! the command search), the list
//! starts with a row named `..`, whatever its order: Enter or a double
//! click on it goes up, and what is dropped on it goes into the folder
//! up there. It is never selected, so Copy, the trash and the others
//! never take it; a list of many folders (the flat view, what a search
//! sent) has none.
//! The cursor's bar is drawn only in the Files pane that is used, the
//! one the keys go to; the others keep their cursor without it.
//!
//! A mouse's back and forward buttons go back and forward in the pane
//! under the pointer.
//!
//! Two fingers moved sideways on a touchpad go up and down the folders:
//! to the right up to the folder this one is in, as far as the root, and
//! to the left into the folder under the cursor, which after going up is
//! the one that was left (see `FilesPane::below`). With Ctrl held (⌘ on a
//! Mac) they go back and forward instead, and the user can swap the two.
//! The list follows the fingers and the folder gone to slides in beside
//! it as a page of its own, with its name and path at the top, as far as
//! the system says where the fingers are (see `ffss_ui::swipe`). A label
//! over the pane and an arrow on the edge between the two say where the
//! swipe leads; both take the colour of a selected row once lifting the
//! fingers goes there, and the page that is left fades.
//!
//! Typing letters moves the cursor to the first name that starts with
//! them; a pause starts over. With the vim keys turned on, letters are
//! keys instead, and `/` finds a name: see `vim`.
//!
//! Rows can be dragged: onto a folder, into another Files pane, onto a
//! place or a part of the path. That moves them, and copies them with
//! Ctrl held. Files dropped from another program are copied into the
//! pane they are dropped on.
//!
//! An archive is a folder: Enter goes into one, and into an archive
//! that is in it. What is done to files is done the same in a ZIP, 7z
//! or TAR archive; the other kinds are read only, and say so above the
//! list.
//!
//! Space selects the entry under the cursor and goes to the next, Shift
//! with an arrow or a click selects a range, Ctrl with a click one more,
//! and Esc none. `+` asks for a pattern such as `*.jpg` and selects the
//! names that match it, and `-` takes them out of the selection (see
//! `ffss_core::pattern`). The filter keeps the names that match such a
//! pattern, or that contain a text: Ctrl+I opens its box. What is selected is what Copy, Cut, the trash and Delete
//! act on; with nothing selected they act on the entry under the cursor.
//!
//! A file with hard links, that is with names in other folders too, has
//! an icon of its own, and its menu lists the other names to go to. On
//! Linux and macOS they are looked for while the menu is open: see
//! `ffss_core::hardlinks`.
//!
//! The menu of a row also has what the desktop offers for the files it
//! is about, where there is one (`ffss_core::offers`): the programs that
//! open them, and the actions other programs added for them. They are
//! looked up when the menu opens, in the background, and are in the menu
//! a moment after it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use egui::{Key, Modifiers, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_tiles::TileId;
use ffss_core::folded::Folded;
use ffss_core::list::FolderSizes;
use ffss_core::pattern::Pattern;
use ffss_core::{Entry, Listing, Sort, SortBy, archive, hardlinks, list, places, size};
use ffss_ui::shell::Head;
use ffss_ui::swipe::{self, Slide, Ways, Went};
use ffss_ui::{fonts, long_list, widgets};

use crate::commands::Cmd;
use crate::panes::{Col, Columns, FilesPane, NewColumns, counted, entry_icon, folder_name, when};
use crate::state::{Action, AppState, Dragged, Folder, Rate, Select, drop_on};
use crate::tags;
use crate::vim::{self, Ask};
use ffss_core::tags::Grade;

/// How long a pause may be between two letters of a name typed to jump
/// to it, in seconds. After it the next letter starts a new name.
const TYPING_PAUSE: f64 = 1.0;

/// How wide the names of a list stay at least for the tags to have a
/// column beside them.
const NAME_BESIDE_TAGS: f32 = 120.0;

/// The name of the row that goes up to the folder this one is in, where
/// the user wants one (`AppState::parent_row`). No entry has this name,
/// so a cursor on it is a cursor on that row.
pub(crate) const UP: &str = "..";

/// The names of the files that have the stars a selection asked for,
/// once the disk was asked about each.
type ByStars = std::sync::OnceLock<std::collections::BTreeSet<String>>;

/// The start of a name that is being typed to jump to it, and when its
/// last letter came.
#[derive(Clone, Default)]
struct Typed {
    text: String,
    at: f64,
}

/// The entries of a folder in the order a pane lists them, kept while the
/// folder and the pane's order, filter and hidden files stay the same:
/// ordering a large folder again for every frame would hold up the window.
#[derive(Clone)]
struct Listed {
    /// The listing itself is kept, not only where it is: a folder that
    /// is read again may land where the old one was, with other entries.
    listing: Arc<Listing>,
    of: (Sort, bool, String),
    /// The sizes of the folders it was ordered with, which matter only
    /// while it is ordered by size.
    sizes: Arc<FolderSizes>,
    order: Arc<Vec<usize>>,
    /// The order of a large folder, which is worked out beside the
    /// window: until it is there, `order` is what can be shown already.
    coming: Option<Arc<std::sync::OnceLock<Vec<usize>>>>,
}

/// A folder of more entries than this is ordered beside the window, so
/// that the window never waits for it.
const ORDERED_BESIDE: usize = 20_000;

fn listed(
    ui: &Ui,
    tile: TileId,
    listing: &Arc<Listing>,
    pane: &FilesPane,
    folders_first: bool,
    sizes: &Arc<FolderSizes>,
) -> Arc<Vec<usize>> {
    let id = egui::Id::unique(("files-listed", tile));
    ordered(
        ui,
        id,
        listing,
        (pane.order(folders_first), pane.hidden, pane.filter.clone()),
        sizes,
    )
}

/// The rows of `order` that a pane lists which lists only what is
/// rejected, or what has some stars or more (`FilesPane::only`), and
/// whether the disk is still being asked.
///
/// What the rows show is only known of the rows that were drawn, so
/// every file of the folder is asked about, beside the window, once
/// for each reading of the folder. Until the answer is there, the rows
/// are those of the answer before it: a file that was just given stars
/// does not make the list jump.
fn only_by_stars(
    ui: &Ui,
    tile: TileId,
    listing: &Arc<Listing>,
    pane: &FilesPane,
    order: Arc<Vec<usize>>,
) -> (Arc<Vec<usize>>, bool) {
    type Names = Arc<std::collections::BTreeSet<String>>;
    type Found = Arc<std::sync::OnceLock<Names>>;
    type Rows = Arc<Vec<usize>>;
    #[derive(Clone)]
    struct Kept {
        listing: Arc<Listing>,
        by: Select,
        found: Found,
        /// The answer before this one, for the same question.
        last: Option<Names>,
        /// The rows that were given, for the order and the names they
        /// were made of.
        rows: Option<(Rows, Names, Rows)>,
    }
    let id = egui::Id::unique(("files-only", tile));
    let Some(by) = pane.only else {
        ui.data_mut(|d| d.remove::<Kept>(id));
        return (order, false);
    };
    let mut kept = ui.data(|d| d.get_temp::<Kept>(id));
    let asked = (kept.as_ref()).is_some_and(|k| Arc::ptr_eq(&k.listing, listing) && k.by == by);
    if !asked {
        let last = kept
            .as_ref()
            .filter(|k| k.by == by && k.listing.dir == listing.dir);
        let last = last.and_then(|k| k.found.get().cloned().or(k.last.clone()));
        let found: Found = Default::default();
        let (ctx, listing, to) = (ui.ctx().clone(), listing.clone(), found.clone());
        kept = Some(Kept {
            listing: listing.clone(),
            by,
            found,
            last,
            rows: None,
        });
        ffss_ui::diagnostics::count_background();
        std::thread::spawn(move || {
            let has = |entry: &&Entry| {
                let given = ffss_core::tags::of(&entry.path_in(&listing.dir));
                match by {
                    Select::Stars(stars) => given.grade().whole() >= stars,
                    _ => given.rejected(),
                }
            };
            let can = listing.archive.is_none() && !ffss_core::remote::is_inside(&listing.dir);
            let names = (listing.entries.iter())
                .filter(|entry| can && !entry.is_folder())
                .filter(has)
                .map(|entry| entry.name.clone())
                .collect();
            let _ = to.set(Arc::new(names));
            ctx.request_repaint();
        });
    }
    let Some(mut kept) = kept else {
        return (order, false);
    };
    let reading = kept.found.get().is_none();
    let names = kept.found.get().cloned().or(kept.last.clone());
    let rows = match (&names, &kept.rows) {
        (None, _) => Arc::new(Vec::new()),
        (Some(names), Some((of, from, rows)))
            if Arc::ptr_eq(of, &order) && Arc::ptr_eq(from, names) =>
        {
            rows.clone()
        }
        (Some(names), _) => {
            let rows: Vec<usize> = (order.iter().copied())
                .filter(|at| names.contains(&listing.entries[*at].name))
                .collect();
            let rows = Arc::new(rows);
            kept.rows = Some((order, names.clone(), rows.clone()));
            rows
        }
    };
    ui.data_mut(|d| d.insert_temp(id, kept));
    (rows, reading)
}

/// How large each folder in `listing` is with all that is under it, as
/// far as a table of names knows: kept while the listing and the tables
/// stay the same.
fn sizes_of_folders(
    ui: &Ui,
    tile: TileId,
    listing: &Arc<Listing>,
    state: &AppState,
) -> Arc<FolderSizes> {
    type Kept = (Arc<Listing>, u64, Arc<FolderSizes>);
    let id = egui::Id::unique(("files-folder-sizes", tile));
    let stamp = state.names.stamp();
    if let Some((of, at, sizes)) = ui.data(|d| d.get_temp::<Kept>(id))
        && Arc::ptr_eq(&of, listing)
        && at == stamp
    {
        return sizes;
    }
    let sizes = match (&listing.archive, state.names.of(&listing.dir)) {
        (None, Some(table)) => table.folder_sizes(&listing.dir),
        _ => HashMap::new(),
    };
    let sizes = Arc::new(sizes);
    ui.data_mut(|d| d.insert_temp::<Kept>(id, (listing.clone(), stamp, sizes.clone())));
    sizes
}

/// The entries of `listing` in the order `of` says, kept under `id`.
/// Folders are as large as `sizes` says when they are ordered by size.
fn ordered(
    ui: &Ui,
    id: egui::Id,
    listing: &Arc<Listing>,
    of: (Sort, bool, String),
    sizes: &Arc<FolderSizes>,
) -> Arc<Vec<usize>> {
    let kept = ui.data(|d| d.get_temp::<Listed>(id));
    let same_sizes = |kept: &Listed| {
        of.0.by != SortBy::Size
            || Arc::ptr_eq(&kept.sizes, sizes)
            || (kept.sizes.is_empty() && sizes.is_empty())
    };
    if let Some(mut kept) = kept.clone()
        && Arc::ptr_eq(&kept.listing, listing)
        && kept.of == of
        && same_sizes(&kept)
    {
        // The order that was being worked out may be there by now.
        if let Some(order) = kept.coming.as_ref().and_then(|coming| coming.get()) {
            kept.order = Arc::new(order.clone());
            kept.coming = None;
            ui.data_mut(|d| d.insert_temp(id, kept.clone()));
        }
        return kept.order;
    }
    let (order, coming) = if listing.entries.len() < ORDERED_BESIDE {
        let order = list::order_with_sizes(&listing.entries, of.0, of.1, &of.2, sizes);
        (Arc::new(order), None)
    } else {
        // Until the order is there: the order of the same folder a
        // moment ago, when only more of its details are known now, which
        // keeps the rows where they are while a folder is being read;
        // else the entries as they were read.
        let before = kept.filter(|kept| {
            kept.of == of
                && kept.listing.dir == listing.dir
                && kept.listing.entries.len() == listing.entries.len()
                && !kept.listing.complete
        });
        let meanwhile = match before {
            Some(before) => before.order,
            None => Arc::new(list::unordered(&listing.entries, of.1, &of.2)),
        };
        let coming = Arc::new(std::sync::OnceLock::new());
        let (listing, of, sizes, found, ctx) = (
            listing.clone(),
            of.clone(),
            sizes.clone(),
            coming.clone(),
            ui.ctx().clone(),
        );
        std::thread::spawn(move || {
            let order = list::order_with_sizes(&listing.entries, of.0, of.1, &of.2, &sizes);
            let _ = found.set(order);
            ctx.request_repaint();
        });
        (meanwhile, Some(coming))
    };
    let kept = Listed {
        listing: listing.clone(),
        of,
        sizes: sizes.clone(),
        order: order.clone(),
        coming,
    };
    ui.data_mut(|d| d.insert_temp(id, kept));
    order
}

/// The rows of `listing` with the files of one name folded
/// (`ffss_core::folded`), kept while the list, its order, the endings
/// that lead and the rows the user opened stay the same. `order` is
/// what the pane lists without folding.
fn folded_rows(
    ui: &Ui,
    tile: TileId,
    listing: &Arc<Listing>,
    pane: &FilesPane,
    state: &AppState,
    order: &Arc<Vec<usize>>,
    sizes: &Arc<FolderSizes>,
) -> Arc<Folded> {
    type Kept = (
        Arc<Vec<usize>>,
        Arc<Vec<usize>>,
        Vec<String>,
        std::collections::BTreeSet<String>,
        Arc<Folded>,
    );
    // A filter keeps a row when it keeps one of its files, so the
    // files are folded as they are without the filter.
    let all = match Pattern::new(&pane.filter).is_empty() {
        true => order.clone(),
        false => ordered(
            ui,
            egui::Id::unique(("files-listed-unfiltered", tile)),
            listing,
            (pane.order(state.folders_first), pane.hidden, String::new()),
            sizes,
        ),
    };
    let lead = pane.lead.as_ref().unwrap_or(&state.fold_lead);
    let id = egui::Id::unique(("files-folded", tile));
    if let Some(kept) = ui.data(|d| d.get_temp::<Kept>(id))
        && Arc::ptr_eq(&kept.0, &all)
        && Arc::ptr_eq(&kept.1, order)
        && kept.2 == *lead
        && kept.3 == pane.unfolded
    {
        return kept.4;
    }
    let folded = Arc::new(ffss_core::folded::fold(
        &listing.entries,
        &all,
        order,
        lead,
        &pane.unfolded,
    ));
    let kept: Kept = (
        all,
        order.clone(),
        lead.clone(),
        pane.unfolded.clone(),
        folded.clone(),
    );
    ui.data_mut(|d| d.insert_temp(id, kept));
    folded
}

/// What the pane lists: its folder, or the files of many folders.
fn shown_folder(pane: &FilesPane, state: &mut AppState) -> Folder {
    match &pane.flat {
        Some(flat) => flat.folder(),
        None => state.folder(&pane.dir),
    }
}

pub fn ui(mut head: Head<'_>, tile: TileId, pane: &mut FilesPane, state: &mut AppState) {
    // A pane just made shows the columns the user chose for new ones.
    if std::mem::take(&mut pane.fresh.0) {
        state.new_columns.give(pane);
    }
    // The pane that was clicked last is the one Places, Parent, Preview
    // and the commands under Go work with. The first one drawn is, until
    // one is clicked.
    // So is the first one drawn when that pane is no longer shown, as
    // after a change of workspace.
    let frame = head.bar().ctx().cumulative_frame_nr();
    let gone = state.active_files != Some(tile) && state.active_seen + 1 < frame;
    if state.shell.focused_pane == Some(tile) || state.active_files.is_none() || gone {
        state.active_files = Some(tile);
    }
    let active = state.active_files == Some(tile);
    if active {
        state.active_seen = frame;
    }

    // In focus mode the line of controls is not drawn.
    let bare = head.hidden();
    if !bare {
        header(head.bar(), tile, pane, state);
    }
    let mut body = head.body();
    let area = body.max_rect();
    // Where a pane that is locked to this one finds it.
    let drawn = (body.ctx().viewport_id(), area);
    let over = (body.input(|i| i.pointer.latest_pos())).is_some_and(|p| area.contains(p));
    // A mouse button that is a shortcut, such as back and forward, acts on
    // the pane under the mouse: see `mouse_shortcuts` in `lib.rs`.
    if over {
        state.pointer_files = Some(tile);
        state.drop_dir = Some(pane.dir.clone());
    }
    // Two fingers slide the list aside, and the folder they lead to in:
    // up and down the folders, or with Ctrl held back and forward, or
    // the other way round for the user who swapped them.
    // A list of many folders is left with its folder, and read again
    // after F5 and each task.
    if let Some(flat) = &pane.flat {
        if flat.dir != pane.dir {
            pane.flat = None;
        } else if let Some(new) = flat.renewed(pane.hidden, state.flat_round, &state.wake) {
            pane.flat = Some(new);
        }
    }
    let below = match shown_folder(pane, state) {
        Folder::Ready(listing) => pane.below(&listing),
        _ => None,
    };
    let ways = |history: bool| match history {
        true => Ways {
            back: !pane.back.is_empty(),
            forward: !pane.forward.is_empty(),
        },
        false => Ways {
            back: places::parent(&pane.dir).is_some(),
            forward: below.is_some(),
        },
    };
    let swapped = state.swipe_history;
    let id = egui::Id::unique(("files-swipe", tile));
    let slide = swipe::track(&body, id, area, ways(swapped), ways(!swapped));
    let history = slide.held != swapped;
    // The folder that a swipe left, while it slides away.
    let left_id = egui::Id::unique(("files-swipe-left", tile));
    if let Some(way) = slide.went {
        let from = pane.dir.clone();
        match (history, way) {
            (true, Went::Back) => drop(pane.go_back()),
            (true, Went::Forward) => drop(pane.go_forward()),
            (false, Went::Back) => drop(pane.go_up()),
            (false, Went::Forward) => {
                if let Some(to) = below.clone() {
                    pane.go(to);
                }
            }
        }
        body.data_mut(|d| d.insert_temp(left_id, from));
    }
    let clip = area.intersect(body.clip_rect());
    if let Some(way) = slide.beside() {
        let lead = match slide.left {
            true => (body.data(|d| d.get_temp::<PathBuf>(left_id))).map(|dir| Lead {
                dir,
                arrow: "",
                says: "",
            }),
            false => Lead::of(pane, below.as_ref(), history, way),
        };
        if let Some(lead) = lead {
            let by = match way {
                Went::Back => slide.offset - area.width(),
                Went::Forward => slide.offset + area.width(),
            };
            let at = Beside {
                rect: area.translate(egui::vec2(by, 0.0)),
                clip,
                faded: slide.left,
            };
            peek(&body, tile, pane, state, &lead.dir, at);
            marks(&body, id, (area, clip), &slide, &lead);
        }
    }
    let moved = area.translate(egui::vec2(slide.offset, 0.0));
    let mut slid = body.new_child(egui::UiBuilder::new().id_salt("slid").max_rect(moved));
    slid.set_clip_rect(clip);
    let ui = &mut slid;

    if let Some(flat) = &pane.flat {
        let mut leave = false;
        ui.horizontal(|ui| {
            let hover = match flat.source {
                crate::flat::Source::Tree => {
                    "The files of this folder and of every folder below it. A click lists this folder alone again"
                }
                crate::flat::Source::Found(_) => {
                    "What the search found, from the folders it is in. A click lists this folder alone"
                }
            };
            leave = ui.button(flat.label()).on_hover_text(hover).clicked();
            if let Some(note) = flat.note() {
                ui.weak(note);
            }
        });
        if leave {
            pane.flat = None;
            pane.selected.clear();
            pane.cursor = None;
        }
    }
    let listing = match shown_folder(pane, state) {
        Folder::Reading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!("Reading {}…", pane.dir.display()));
            });
            None
        }
        Folder::Failed(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            if places::parent(&pane.dir).is_some() && ui.button("Go up").clicked() {
                pane.go_up();
            }
            // A server is asked again, and with it for what it needs
            // to be signed in to.
            if ffss_core::remote::is_inside(&pane.dir) && ui.button("Try again").clicked() {
                state.request(Action::Reload);
            }
            None
        }
        Folder::Ready(listing) => Some(listing),
    };
    let Some(listing) = listing else {
        (state.sources).show(tile, &pane.dir, pane.hidden, None, vec![], drawn);
        if active {
            state.active_dir = Some(pane.dir.clone());
            state.active_hidden = pane.hidden;
            state.active_archive = None;
            state.picked = None;
            state.around.clear();
            state.targets.clear();
        }
        return;
    };
    let folder_sizes = sizes_of_folders(ui, tile, &listing, state);
    let order = listed(ui, tile, &listing, pane, state.folders_first, &folder_sizes);
    let (order, reading_stars) = only_by_stars(ui, tile, &listing, pane, order);
    // Files of one name are one row where the pane folds them: then
    // the rows are the leading files.
    let folded =
        (pane.fold).then(|| folded_rows(ui, tile, &listing, pane, state, &order, &folder_sizes));
    // Where each row's entry is among the entries.
    let places: &[usize] = match &folded {
        Some(folded) => &folded.rows,
        None => &order,
    };
    let entries: Vec<&Entry> = places.iter().map(|i| &listing.entries[*i]).collect();
    // The row under the cursor is opened, or folded again, for the
    // frames after this one.
    if std::mem::take(&mut pane.unfold)
        && let Some(folded) = &folded
    {
        let at = (pane.cursor.as_ref()).and_then(|c| entries.iter().position(|e| e.name == *c));
        match at.and_then(|at| folded.name(places[at])) {
            Some(name) => {
                if !pane.unfolded.remove(name) {
                    pane.unfolded.insert(name.to_owned());
                }
                ui.ctx().request_repaint();
            }
            None => state.info("The cursor is on a file that is alone with its name"),
        }
    }
    // The other files of a row, and all the files of the rows that are
    // selected: what is done to a folded row is done to all its files.
    let dir = pane.dir.clone();
    let others_of = |at: usize| -> Vec<PathBuf> {
        let Some(folded) = &folded else {
            return Vec::new();
        };
        (folded.with(places[at]).iter())
            .map(|i| listing.entries[*i].path_in(&dir))
            .collect()
    };
    let row_paths = |at: usize| -> Vec<PathBuf> {
        let mut paths = vec![entries[at].path_in(&dir)];
        paths.extend(others_of(at));
        paths
    };
    let paths_of = |selected: &std::collections::BTreeSet<String>| -> Vec<PathBuf> {
        (entries.iter().enumerate())
            .filter(|(_, e)| selected.contains(&e.name))
            .flat_map(|(at, _)| row_paths(at))
            .collect()
    };
    // The row `..` comes first, whatever the order, where the user wants
    // it and there is a folder to go up to. A list of many folders has
    // none: its own button leads back to the folder.
    let up = places::parent(&pane.dir).filter(|_| state.parent_row && pane.flat.is_none());
    let lead = usize::from(up.is_some());
    // The rows of the list are its entries after that row.
    let rows = entries.len() + lead;
    let entry_of = |row: usize| row.checked_sub(lead).map(|i| entries[i]);
    let row_name = |row: usize| entry_of(row).map_or(UP, |e| e.name.as_str()).to_owned();
    let row_of = |name: &str| match lead == 1 && name == UP {
        true => Some(0),
        false => (entries.iter().position(|e| e.name == name)).map(|i| i + lead),
    };
    // The names of a range of rows, which is what selecting them selects:
    // the row `..` is never selected.
    let names = |range: std::ops::RangeInclusive<usize>| {
        (range.filter_map(entry_of).map(|e| e.name.clone()))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let by_stars = egui::Id::unique(("files-by-stars", tile));
    match pane.select.take() {
        Some(Select::All) => pane.selected = entries.iter().map(|e| e.name.clone()).collect(),
        Some(Select::None) => pane.selected.clear(),
        Some(Select::Invert) => {
            pane.selected = (entries.iter())
                .filter(|e| !pane.selected.contains(&e.name))
                .map(|e| e.name.clone())
                .collect()
        }
        Some(Select::SameEnding) => {
            let under = (pane.cursor.as_ref()).and_then(|c| entries.iter().find(|e| e.name == *c));
            match under {
                None => state.info("The cursor is on nothing to take the ending of"),
                Some(under) => {
                    let (folder, ending) = (under.is_folder(), under.extension());
                    let same: Vec<String> = (entries.iter())
                        .filter(|e| e.is_folder() == folder && e.extension() == ending)
                        .map(|e| e.name.clone())
                        .collect();
                    let said = match (folder, &ending) {
                        (true, _) => format!("{} folders selected", same.len()),
                        (false, Some(ending)) => format!("{} .{ending} files selected", same.len()),
                        (false, None) => format!("{} files without an ending selected", same.len()),
                    };
                    pane.selected.extend(same);
                    state.info(said);
                }
            }
        }
        Some(Select::Kept) => {
            let kept: std::collections::HashSet<&std::path::Path> =
                state.kept_selection.iter().map(|p| p.as_path()).collect();
            let here: std::collections::BTreeSet<String> = (entries.iter())
                .filter(|e| kept.contains(e.path_in(&pane.dir).as_path()))
                .map(|e| e.name.clone())
                .collect();
            let said = match (here.len(), kept.len()) {
                (0, 0) => "No selection was kept: keep one first".to_owned(),
                (0, n) => format!("None of the {n} kept is in this folder"),
                (here, n) => format!("{here} of the {n} kept selected"),
            };
            pane.selected = here;
            state.info(said);
        }
        Some(by @ (Select::Rejected | Select::Stars(_))) => {
            // Asked of the disk for every file that is listed, since
            // what the rows show is only known of the rows that were
            // drawn: so beside the window, and selected when the
            // answer is there.
            let paths: Vec<(String, PathBuf)> = (entries.iter())
                .map(|e| (e.name.clone(), e.path_in(&pane.dir)))
                .collect();
            let found: Arc<ByStars> = Default::default();
            ui.data_mut(|d| d.insert_temp(by_stars, (by, pane.dir.clone(), found.clone())));
            let ctx = ui.ctx().clone();
            ffss_ui::diagnostics::count_background();
            std::thread::spawn(move || {
                let has = |path: &std::path::Path| {
                    let given = ffss_core::tags::of(path);
                    match by {
                        Select::Stars(stars) => given.grade().whole() >= stars,
                        _ => given.rejected(),
                    }
                };
                let names = (paths.into_iter())
                    .filter(|(_, path)| has(path))
                    .map(|(name, _)| name)
                    .collect();
                let _ = found.set(names);
                ctx.request_repaint();
            });
        }
        None => {}
    }
    // The files that were asked for by their stars, once the disk
    // said which they are. In another folder by now, they are let go.
    if let Some((by, dir, found)) =
        ui.data(|d| d.get_temp::<(Select, PathBuf, Arc<ByStars>)>(by_stars))
        && let Some(found) = found.get()
    {
        ui.data_mut(|d| d.remove::<(Select, PathBuf, Arc<ByStars>)>(by_stars));
        if dir == pane.dir {
            let what = match by {
                Select::Stars(1) => "with a star or more".to_owned(),
                Select::Stars(5) => "with 5 stars".to_owned(),
                Select::Stars(stars) => format!("with {stars} stars or more"),
                _ => "rejected".to_owned(),
            };
            state.info(match found.len() {
                0 => format!("Nothing {what} is listed here"),
                n => format!("{n} {what} selected"),
            });
            pane.selected = found.clone();
        }
    }
    if let Some((text, add)) = pane.matching.take() {
        let said = select_matching(pane, &entries, &text, add);
        state.info(said);
    }
    // What a task made in this folder gets the cursor: the copy that was
    // pasted, the file under its new name, the new folder.
    if active
        && let Some(made) = state.arrived.take()
        && made.parent() == Some(pane.dir.as_path())
        && let Some(name) = made.file_name()
    {
        pane.cursor = Some(name.to_string_lossy().into_owned());
        pane.reveal = true;
    }

    // What the list holds, and what could not be read of it.
    ui.horizontal(|ui| {
        ui.weak(counted(&entries));
        if let Some(folded) = folded.as_ref().filter(|folded| folded.any()) {
            ui.weak(format!(
                "· folded from {} files",
                size::thousands(folded.files as u64)
            ))
            .on_hover_text(
                "Files of the same name are listed as one row here, and what is done to a \
                 row is done to all its files. View > Files panes turns that off",
            );
        }
        // The names are listed before the sizes and dates are known.
        if !listing.complete {
            ui.spinner();
            ui.weak("reading sizes and dates…");
        }
        // The start of a name that is being typed to jump to it.
        let typed = ui.data(|d| d.get_temp::<Typed>(egui::Id::unique(("files-typed", tile))));
        if let Some(typed) = typed.filter(|t| ui.input(|i| i.time) - t.at < TYPING_PAUSE) {
            ui.label(format!("· typed: {}", typed.text));
        }
        find_box(ui, pane, &entries);
        if bare {
            bare_filter(ui, tile, pane);
        }
        if pane.keys.visual {
            ui.label("· selecting with the cursor");
        }
        let waiting = pane.keys.waiting();
        if !waiting.is_empty() {
            ui.label(format!("· keys: {waiting}"));
        }
        if !pane.selected.is_empty() {
            let n = entries
                .iter()
                .filter(|e| pane.selected.contains(&e.name))
                .count();
            ui.label(format!("· {} selected", size::thousands(n as u64)));
        }
        if let Some(by) = pane.only {
            let what = match by {
                Select::Stars(stars) => format!("only {} or more", "★".repeat(stars.into())),
                _ => "only what is rejected".to_owned(),
            };
            let r = ui.selectable_label(true, format!("· {what}"));
            if r.on_hover_text("A click lists everything again").clicked() {
                pane.only = None;
            }
            if reading_stars {
                ui.weak("· reading the stars…");
            }
        }
        // What a folded row stands for is listed, though it has no row.
        let listed = folded.as_ref().map_or(entries.len(), |folded| folded.files);
        let left_out = listing.entries.len() - listed;
        if left_out > 0 {
            let why = match (Pattern::new(&pane.filter).is_empty(), pane.hidden) {
                _ if pane.only.is_some() => "not listed",
                (true, _) => "hidden",
                (false, true) => "not matching",
                (false, false) => "hidden or not matching",
            };
            ui.weak(format!("· {} {why}", size::thousands(left_out as u64)));
        }
        // An archive is a folder like any other, but for what cannot be
        // done in it.
        if let Some(within) = &listing.archive {
            match &within.read_only {
                Some(why) => drop(ui.weak("· archive, read only").on_hover_text(why)),
                None => drop(ui.weak("· archive")),
            }
        }
        if listing.unreadable > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("· {} could not be read", listing.unreadable),
            );
        }
        if state.folders.is_reading(&pane.dir) {
            ui.spinner();
        }
    });

    // Where the cursor is, as a row of the list.
    let mut at = (pane.cursor.as_deref()).and_then(row_of);
    let mut enter = None;
    let mut go_up = false;
    // The keys are this pane's while it is the one worked with and
    // nothing is being typed, so the arrows work from the start.
    let keys = active && !state.modal && !ui.ctx().egui_wants_keyboard_input();
    // Letters jump to the first name that starts with them.
    let typed_id = egui::Id::unique(("files-typed", tile));
    let now = ui.input(|i| i.time);
    let mut typed = ui
        .data(|d| d.get_temp::<Typed>(typed_id))
        .filter(|t| now - t.at < TYPING_PAUSE)
        .unwrap_or_default();
    let letters: String = match keys {
        true => ui.input(|i| {
            // With Ctrl or Alt held, letters are commands.
            let plain = !(i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt);
            (i.events.iter())
                .filter_map(|e| match e {
                    egui::Event::Text(text) if plain => Some(text.as_str()),
                    _ => None,
                })
                .collect()
        }),
        false => String::new(),
    };
    // With the vim keys on, letters are keys: what they ask for.
    let vim = state.vim;
    let mut asks: Vec<Ask> = Vec::new();
    // Stars were given with a key: on to the next row.
    if std::mem::take(&mut pane.advance) {
        asks.push(Ask::Down(1));
    }
    if vim {
        for c in letters.chars() {
            asks.extend(pane.keys.press(c, now));
            // What follows is typed into the box that opens.
            if asks.last() == Some(&Ask::Find) {
                break;
            }
        }
        // Esc first drops the keys that wait for more, then ends the
        // selecting with the cursor, and only then selects nothing.
        if keys
            && ui.input(|i| i.key_pressed(Key::Escape))
            && (pane.keys.forget() || std::mem::take(&mut pane.keys.visual))
        {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
    }
    if keys && !entries.is_empty() && !vim {
        // A space selects, unless it is inside a name being typed.
        let letters = match typed.text.is_empty() {
            true => letters.trim_start().to_owned(),
            false => letters,
        };
        if !letters.is_empty() {
            typed.text.push_str(&letters.to_lowercase());
            typed.at = now;
            let found =
                (entries.iter()).position(|e| e.name.to_lowercase().starts_with(&typed.text));
            if let Some(to) = found {
                at = Some(to + lead);
                pane.cursor = Some(entries[to].name.clone());
                pane.reveal = true;
            }
            ui.data_mut(|d| d.insert_temp(typed_id, typed.clone()));
        }
    }
    let typing = !typed.text.is_empty();
    if typing {
        // The letters are shown while they count, and go after the pause.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(TYPING_PAUSE));
    }
    if keys && rows > 0 {
        let last = rows - 1;
        let page = (ui.available_height() / row_height(ui)).floor().max(1.0) as usize;
        // With Shift an arrow selects from where it started to where it is.
        let shift = ui.input(|i| i.modifiers.shift);
        let pressed = |ui: &Ui, key| {
            ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, key) || i.consume_key(Modifiers::SHIFT, key)
            })
        };
        let mut moved = if pressed(ui, Key::ArrowDown) {
            Some(at.map_or(0, |i| (i + 1).min(last)))
        } else if pressed(ui, Key::ArrowUp) {
            Some(at.map_or(last, |i| i.saturating_sub(1)))
        } else if pressed(ui, Key::PageDown) {
            Some(at.map_or(0, |i| (i + page).min(last)))
        } else if pressed(ui, Key::PageUp) {
            Some(at.map_or(0, |i| i.saturating_sub(page)))
        } else if pressed(ui, Key::Home) {
            Some(0)
        } else if pressed(ui, Key::End) {
            Some(last)
        } else {
            None
        };
        if vim {
            // Ctrl itself, also on a Mac, as in vim.
            let ctrl = |ui: &Ui, key| {
                ui.input_mut(|i| {
                    i.consume_key(Modifiers::CTRL, key)
                        || (!cfg!(target_os = "macos") && i.consume_key(Modifiers::COMMAND, key))
                })
            };
            let half = (page / 2).max(1);
            for (key, down, by) in [
                (Key::D, true, half),
                (Key::U, false, half),
                (Key::F, true, page),
                (Key::B, false, page),
            ] {
                if ctrl(ui, key) {
                    moved = Some(match down {
                        true => at.map_or(0, |i| (i + by).min(last)),
                        false => at.map_or(0, |i| i.saturating_sub(by)),
                    });
                }
            }
        }
        for ask in &asks {
            let on = moved.or(at);
            let names = entries.iter().map(|e| e.name.as_str());
            match *ask {
                Ask::Down(n) => moved = Some(on.map_or(0, |i| i.saturating_add(n).min(last))),
                Ask::Up(n) => moved = Some(on.map_or(last, |i| i.saturating_sub(n))),
                Ask::First => moved = Some(0),
                Ask::Last => moved = Some(last),
                Ask::Line(n) => moved = Some(n.saturating_sub(1).min(last)),
                Ask::Next | Ask::Previous if pane.keys.found.is_empty() => {
                    state.info("Nothing was looked for yet: / finds a name");
                }
                Ask::Next | Ask::Previous => {
                    let forward = *ask == Ask::Next;
                    // From the row `..` as from before the first entry.
                    let entry = on.and_then(|r| r.checked_sub(lead));
                    let from = entry.unwrap_or(0);
                    match vim::find(names, &pane.keys.found, from, forward, entry.is_none()) {
                        Some(to) => moved = Some(to + lead),
                        None => state.info(format!(
                            "No name in this folder contains \"{}\"",
                            pane.keys.found
                        )),
                    }
                }
                _ => {}
            }
        }
        // While selecting with the cursor, it selects as with Shift.
        let shift = shift || pane.keys.visual;
        if let Some(to) = moved {
            if shift {
                let from = (pane.anchor.as_deref())
                    .and_then(row_of)
                    .or(at)
                    .unwrap_or(to);
                pane.anchor = Some(row_name(from));
                pane.selected = names(from.min(to)..=from.max(to));
            } else {
                pane.anchor = None;
            }
            at = Some(to);
            pane.cursor = Some(row_name(to));
            pane.reveal = true;
        }
        if pressed(ui, Key::Enter) {
            enter = at;
        }
        if asks.contains(&Ask::Visual) {
            pane.keys.visual = !pane.keys.visual;
            if pane.keys.visual {
                // From the entry under the cursor, which is selected.
                let i = at.unwrap_or(0);
                let name = row_name(i);
                pane.selected = names(i..=i);
                pane.anchor = Some(name.clone());
                pane.cursor = Some(name);
                at = Some(i);
            }
        }
        // Space takes the entry into the selection, or out of it, and
        // goes on to the next, so that holding it selects a run.
        if (!typing && pressed(ui, Key::Space)) || pressed(ui, Key::Insert) {
            // The row `..` is passed over: it is never selected.
            let i = at.unwrap_or(0);
            if let Some(entry) = entry_of(i)
                && !pane.selected.remove(&entry.name)
            {
                pane.selected.insert(entry.name.clone());
            }
            let next = (i + 1).min(last);
            at = Some(next);
            pane.cursor = Some(row_name(next));
            pane.reveal = true;
        }
        if !pane.selected.is_empty() && pressed(ui, Key::Escape) {
            pane.selected.clear();
            pane.anchor = None;
        }
    }
    if keys && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) {
        go_up = true;
    }
    // What the vim keys ask for that needs no entry: it works in an
    // empty folder too.
    for ask in asks {
        let cmd = match ask {
            Ask::Find => {
                pane.keys.find = Some(vim::Finding {
                    text: String::new(),
                    from: pane.cursor.clone(),
                    focus: true,
                });
                ui.ctx().request_repaint();
                continue;
            }
            Ask::Filter => {
                pane.ask_filter = true;
                ui.ctx().request_repaint();
                continue;
            }
            Ask::Back => Cmd::GoBack,
            Ask::Forward => Cmd::GoForward,
            Ask::Home => Cmd::GoHome,
            Ask::PreviousPane => Cmd::PreviousFilesPane,
            Ask::NextPane => Cmd::NextFilesPane,
            Ask::Copy => Cmd::Copy,
            Ask::Cut => Cmd::Cut,
            Ask::Paste => Cmd::Paste,
            Ask::Trash => Cmd::Trash,
            Ask::Rename => Cmd::Rename,
            Ask::Undo => Cmd::Undo,
            Ask::Redo => Cmd::Redo,
            Ask::Earlier => Cmd::HistoryEarlier,
            Ask::Later => Cmd::HistoryLater,
            Ask::Hidden => Cmd::ToggleHidden,
            Ask::Commands => Cmd::OpenSearch,
            _ => continue,
        };
        // What was selected with the cursor is taken: that is over.
        if matches!(ask, Ask::Copy | Ask::Cut | Ask::Trash) {
            pane.keys.visual = false;
        }
        state.request(cmd.action());
    }

    let mut clicked = None;
    let mut drag_from = None;
    let mut drop_hint = None;
    let air = state.air.clone();
    let mut menu_on = None;
    let mut go_into = None;
    let held = ui.input(|i| i.modifiers);
    let marked = ui.visuals().warn_fg_color;
    let keys = &state.keymap;
    let key_of = |cmd: Cmd| keys.text(cmd);
    let own_commands = crate::usercmds::offered(state);
    let has_clip = state.clip.is_some();
    let bookmarks = &state.bookmarks;
    let mut sort = pane.sort;
    let mut asked: Vec<Action> = Vec::new();
    // The file whose other names a menu lists in this frame, and the
    // search for them as it was when the frame began.
    let mut names_of: Option<PathBuf> = None;
    let names_now = (state.other_names.as_ref()).map(|n| (n.path.clone(), n.search.clone()));
    // The files a menu asks the desktop about in this frame, and what
    // was found for the files asked about before.
    let mut offers_of: Option<Vec<PathBuf>> = None;
    let offers_now = (state.offered.as_ref()).map(|o| (o.files.clone(), o.found.clone()));
    // The desktop's programs cannot reach into an archive or a server.
    let on_disk = !archive::is_inside(&pane.dir) && !ffss_core::remote::is_inside(&pane.dir);
    let has_desktop = on_disk && state.desktop.is_there();
    let has_actions = state.actions_row;
    let row = row_height(ui);
    // The size and the date are as wide as their longest text, or as the
    // user made them; the name takes the rest, and is cut where it does
    // not fit. The user can leave out either of them.
    let (size_usual, date_usual) = size_and_date_width(ui);
    let mut columns = pane.columns;
    let mut tags_on = pane.tags;
    let mut parent_row = state.parent_row;
    let for_new = state.new_columns;
    let mut make_usual = false;
    let size_width = columns.size_width.unwrap_or(size_usual);
    let date_width = columns.changed_width.unwrap_or(date_usual);
    // The tags have a column where the pane shows them: wide enough
    // for five stars and a tag, and the rest is told under the
    // pointer. A pane too narrow to keep room for the names beside it
    // leaves the column out.
    let tags_width = (columns.tags_width).unwrap_or_else(|| list_width(ui, "★★★★★ holiday"));
    let beside = [
        (!columns.no_size, size_width),
        (!columns.no_changed, date_width),
    ];
    let beside: f32 = beside.iter().filter(|(on, _)| *on).map(|(_, w)| w).sum();
    let full = ui.available_width();
    let with_tags = pane.tags && full - beside - tags_width >= NAME_BESIDE_TAGS;
    // The columns from left to right, with their widths: the name has
    // what the others leave.
    let mut shown: Vec<(Col, f32)> = (columns.order.iter())
        .filter_map(|col| match col {
            Col::Name => Some((col, 0.0)),
            Col::Size => (!columns.no_size).then_some((col, size_width)),
            Col::Changed => (!columns.no_changed).then_some((col, date_width)),
            Col::Tags => with_tags.then_some((col, tags_width)),
        })
        .collect();
    // The name keeps this much room, whatever widths were set while
    // the pane was wider.
    let name_floor = match with_tags {
        true => NAME_BESIDE_TAGS,
        false => NAME_AT_LEAST,
    };
    let spacing = ui.spacing().item_spacing.x;
    let name_width = fit(&mut shown, full, spacing, name_floor);
    // The heading of each column, for the edges and the headings that
    // are dragged.
    let mut cells: Vec<(Col, egui::Response)> = Vec::new();
    let (tags_of, wake) = (&state.tags, &state.wake);
    let colors = ffss_ui::theme::colors(ui.ctx());
    // The colours the user gave to kinds of file.
    let tints = state.kinds.tints(ui, &state.desktop, &state.wake);
    let list_font = fonts::list_font(ui.style());
    let mut table = TableBuilder::new(ui)
        .id_salt(("files", tile))
        .striped(true)
        .sense(egui::Sense::click_and_drag())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink([false, false]);
    for (col, width) in &shown {
        table = table.column(match col {
            Col::Name => Column::remainder().at_least(NAME_AT_LEAST).clip(true),
            _ => Column::exact(*width).clip(true),
        });
    }
    if std::mem::take(&mut pane.reveal)
        && let Some(i) = at
    {
        table = table.scroll_to_row(i, None);
    }
    table
        .header(row, |mut header| {
            let mut menu = |r: &egui::Response| {
                r.context_menu(|ui| {
                    make_usual |=
                        columns_menu(ui, &mut columns, &mut tags_on, &mut parent_row, &for_new);
                });
            };
            for (col, _) in &shown {
                let mut inner = None;
                let (_, r) = header.col(|ui| {
                    let r = match col {
                        Col::Name => heading(ui, &mut sort, SortBy::Name, "Name"),
                        Col::Size => heading(ui, &mut sort, SortBy::Size, "Size"),
                        Col::Changed => heading(ui, &mut sort, SortBy::Modified, "Changed"),
                        Col::Tags => {
                            let label = egui::Label::new(RichText::new("Tags").strong())
                                .selectable(false)
                                .sense(egui::Sense::click_and_drag());
                            ui.add(label).on_hover_text(
                                "The tags and stars that other programs gave a file. \
                                 Right-click the headings to take the column away, \
                                 drag one to move its column",
                            )
                        }
                    };
                    menu(&r);
                    inner = Some(r);
                });
                menu(&r);
                cells.extend(inner.map(|r| (*col, r)));
            }
        })
        .body(|body| {
            body.rows(row, rows, |mut row| {
                let i = row.index();
                // The bar is drawn in the pane that is used only, so that it
                // shows which one the keys go to.
                let on_bar = active && at == Some(i);
                row.set_selected(on_bar);
                let Some(entry) = entry_of(i) else {
                    // The row `..`: a name and nothing beside it. It goes
                    // up, and what is dropped on it goes there.
                    let Some(up) = &up else { return };
                    for (col, _) in &shown {
                        row.col(|ui| {
                            if *col == Col::Name {
                                let color = ui.visuals().text_color();
                                let name = icon_and_name(ui, "📁", UP, color);
                                ui.add(egui::Label::new(name).selectable(false).truncate());
                            }
                        });
                    }
                    let r = row.response().on_hover_text(format!(
                        "Up to the folder this one is in: {}",
                        up.display()
                    ));
                    if r.clicked() {
                        clicked = Some(i);
                    }
                    if r.double_clicked() {
                        enter = Some(i);
                    }
                    if r.middle_clicked() {
                        asked.push(Action::GoInNewPane(up.clone()));
                    }
                    asked.extend(drop_on(&r, up, air.as_ref(), &mut drop_hint));
                    return;
                };
                // Weak text is chosen to show on a pane. On the bar it
                // has the colour of the bar's text, which shows there in
                // every theme.
                let weak = |ui: &Ui| match on_bar {
                    true => ui.visuals().text_color(),
                    false => ui.visuals().weak_text_color(),
                };
                for (col, _) in &shown {
                    match col {
                        Col::Name => {
                            row.col(|ui| {
                                let selected = pane.selected.contains(&entry.name);
                                let icon = if selected { "✔" } else { entry_icon(entry) };
                                let color = match (selected, entry.hidden) {
                                    (true, _) => marked,
                                    (false, true) => weak(ui),
                                    // A colour of the user's is chosen to show on
                                    // a pane, not on the bar.
                                    (false, false) => (tints.of(&entry.name, entry.is_folder()))
                                        .filter(|_| !on_bar)
                                        .unwrap_or(ui.visuals().text_color()),
                                };
                                let mut name = icon_and_name(ui, icon, &entry.name, color);
                                // How many more files the row stands for.
                                let more = i.checked_sub(lead).map(others_of).unwrap_or_default();
                                if !more.is_empty() {
                                    let font = fonts::list_font(ui.style());
                                    let format = egui::TextFormat::simple(font, weak(ui));
                                    name.append(&format!("  +{}", more.len()), 0.0, format);
                                }
                                let mut r =
                                    ui.add(egui::Label::new(name).selectable(false).truncate());
                                if !more.is_empty() {
                                    let names: Vec<String> =
                                        more.iter().map(|path| folder_name(path)).collect();
                                    r = r.on_hover_text(format!(
                                        "Folded with it: {}. What is done to this row is done \
                                         to them too",
                                        names.join(", ")
                                    ));
                                }
                                if entry.names > 1 {
                                    r.on_hover_text(format!(
                                        "This file has {} names: it is in other places too. \
                             Right-click to go to them.",
                                        entry.names
                                    ));
                                }
                            });
                        }
                        Col::Size => {
                            row.col(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        // A folder is as large as all that is under
                                        // it, where the table of names knows it.
                                        let under = match entry.size {
                                            Some(_) => None,
                                            None => list::size_of(entry, &folder_sizes),
                                        };
                                        let text = entry
                                            .size
                                            .or(under)
                                            .map(size::human)
                                            .unwrap_or_default();
                                        let text = RichText::new(text)
                                            .color(weak(ui))
                                            .font(list_font.clone());
                                        let r = ui.add(egui::Label::new(text).selectable(false));
                                        if under.is_some() {
                                            r.on_hover_text(
                                    "With all that is in it, as it was when the names of your \
                                 files were last read. F5 reads them again",
                                );
                                        }
                                    },
                                );
                            });
                        }
                        Col::Changed => {
                            row.col(|ui| {
                                let text = entry.modified.map(when).unwrap_or_default();
                                let text =
                                    RichText::new(text).color(weak(ui)).font(list_font.clone());
                                ui.add(egui::Label::new(text).selectable(false).truncate());
                            });
                        }
                        Col::Tags => {
                            row.col(|ui| {
                                // Asked for here, so only for the rows that
                                // are drawn.
                                let given = tags_of.of(&listing, entry, wake);
                                let Some(given) = given.filter(|given| !given.is_empty()) else {
                                    return;
                                };
                                ui.spacing_mut().item_spacing.x = 3.0;
                                tags::dots(ui, &given, &colors);
                                let differ = given.notes.as_ref().is_some_and(|n| n.differ);
                                let differ = differ.then(|| tags::DIFFER.to_owned());
                                let text =
                                    [differ.unwrap_or_default(), given.stars(), given.names()];
                                let text = text.iter().filter(|part| !part.is_empty());
                                let text = text.cloned().collect::<Vec<_>>().join(" ");
                                let text =
                                    RichText::new(text).color(weak(ui)).font(list_font.clone());
                                ui.add(egui::Label::new(text).selectable(false).truncate())
                                    .on_hover_text(tags::in_words(&given));
                            });
                        }
                    }
                }
                let r = row.response();
                if r.clicked() {
                    clicked = Some(i);
                }
                if r.secondary_clicked() {
                    menu_on = Some(i);
                }
                if r.double_clicked() {
                    enter = Some(i);
                }
                let path = entry.path_in(&pane.dir);
                if r.drag_started() {
                    drag_from = Some(i);
                }
                // Files are dropped into an archive that can be changed
                // as into a folder.
                let takes =
                    (archive::Format::of_name(&entry.name)).is_some_and(archive::Format::writable);
                if entry.is_folder() || (takes && entry.kind == ffss_core::Kind::File) {
                    asked.extend(drop_on(&r, &path, air.as_ref(), &mut drop_hint));
                }
                if r.middle_clicked() && entry.is_folder() {
                    asked.push(Action::GoInNewPane(path.clone()));
                }
                r.context_menu(|ui| {
                    // An archive opens as the folder it is, and still
                    // has a program of its own.
                    let archive = opens_as_folder(entry, &pane.dir) && !entry.is_folder();
                    if (entry.is_folder() || archive) && ui.button("Open").clicked() {
                        enter = Some(i);
                    }
                    if (entry.is_folder() || archive) && ui.button("Open in a new pane").clicked() {
                        asked.push(Action::GoInNewPane(path.clone()));
                    }
                    if !entry.is_folder() {
                        if ui.button("Open with its usual program").clicked() {
                            asked.push(Action::Open(path.clone()));
                        }
                        let runs = entry.program || ffss_core::run::is_shell_script(&entry.name);
                        if runs
                            && on_disk
                            && widgets::menu_item(ui, "Run in a terminal", key_of(Cmd::Run))
                        {
                            asked.push(Action::Run(path.clone()));
                        }
                        if !archive
                            && ui
                                .button("Open as a folder")
                                .on_hover_text(
                                    "For a file that is an archive under another name, \
                                     as many documents are",
                                )
                                .clicked()
                        {
                            go_into = Some(path.clone());
                        }
                    }
                    if has_desktop {
                        // The menu is about the selection if this entry
                        // is part of it, else about this entry alone.
                        let files: Vec<PathBuf> = match pane.selected.contains(&entry.name) {
                            true => paths_of(&pane.selected),
                            false => row_paths(i - lead),
                        };
                        let found = (offers_now.as_ref())
                            .filter(|(of, _)| *of == files)
                            .and_then(|(_, found)| found.get());
                        asked.extend(offered(ui, found, &files, has_actions));
                        offers_of = Some(files);
                    }
                    if entry.names > 1 {
                        names_of = Some(path.clone());
                        let search = (names_now.as_ref())
                            .filter(|(of, _)| *of == path)
                            .map(|(_, search)| search.as_ref());
                        let label = format!("Other names ({})", entry.names - 1);
                        long_list::submenu(ui, label, |ui| {
                            if let Some(to) = other_names(ui, search) {
                                asked.push(Action::GoToPath(to));
                            }
                        });
                    }
                    if entry.is_folder() {
                        let label = match bookmarks.contains(&path) {
                            true => "Take out of the bookmarks",
                            false => "Add to the bookmarks",
                        };
                        if ui.button(label).clicked() {
                            asked.push(Action::ToggleBookmarkAt(path.clone()));
                        }
                    }
                    ui.separator();
                    let mut item = |ui: &mut Ui, label: &str, cmd: Cmd| {
                        if widgets::menu_item(ui, label, key_of(cmd)) {
                            asked.push(cmd.action());
                        }
                    };
                    item(ui, "Copy", Cmd::Copy);
                    item(ui, "Cut", Cmd::Cut);
                    if has_clip {
                        item(ui, "Paste into this folder", Cmd::Paste);
                        item(ui, "Paste as a link", Cmd::PasteLink);
                        item(ui, "Paste as a hard link", Cmd::PasteHardLink);
                    }
                    item(ui, "Rename…", Cmd::Rename);
                    item(ui, "Move to the trash", Cmd::Trash);
                    item(ui, "Delete for good…", Cmd::Delete);
                    ui.separator();
                    item(ui, "Open with…", Cmd::OpenWith);
                    item(ui, "Properties…", Cmd::Properties);
                    if (folded.as_ref())
                        .is_some_and(|folded| folded.name(places[i - lead]).is_some())
                    {
                        item(ui, "Open this row, or fold it again", Cmd::Unfold);
                    }
                    if crate::tags::usual() {
                        ui.menu_button("Stars", |ui| {
                            for stars in (0..=5).rev() {
                                let label = match stars {
                                    0 => "No stars".to_owned(),
                                    stars => "★".repeat(stars),
                                };
                                let grade = Grade::stars(stars as u8);
                                item(ui, &label, Cmd::Rate(Rate::To(grade)));
                            }
                            item(ui, "Rejected", Cmd::Rate(Rate::To(Grade::Rejected)));
                        });
                        item(ui, "Tags…", Cmd::Tag);
                    }
                    if !entry.is_folder() {
                        item(ui, "Checksums…", Cmd::Checksums);
                    }
                    if ffss_core::checksum::is_list(&path) {
                        item(ui, "Check the files it lists", Cmd::CheckChecksums);
                    }
                    ui.separator();
                    item(ui, "New folder…", Cmd::NewFolder);
                    item(ui, "New file…", Cmd::NewFile);
                    item(ui, "Pack into an archive…", Cmd::Pack);
                    crate::usercmds::submenu(ui, &own_commands, &mut asked);
                    ui.separator();
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                    }
                    if ui.button("Copy name").clicked() {
                        ui.ctx().copy_text(entry.name.clone());
                    }
                });
            });
        });

    pane.sort = sort;
    drag_edges(
        ui,
        tile,
        &shown,
        &cells,
        name_width - name_floor,
        &mut columns,
    );
    drag_headings(ui, &shown, &cells, &mut columns);
    if tags_on != pane.tags {
        pane.tags = tags_on;
    }
    if parent_row != state.parent_row {
        asked.push(Action::ToggleParentRow);
    }
    pane.columns = columns;
    if make_usual {
        state.new_columns = NewColumns::of(pane);
        state.info("New Files panes start with the columns of this one");
    }
    if let Some(path) = names_of {
        state.other_names(&path, ui.ctx().cumulative_frame_nr());
    }
    if let Some(files) = offers_of {
        state.offers(files, ui.ctx().cumulative_frame_nr());
    }
    if let Some(entry) = drag_from.and_then(entry_of) {
        // The selection goes along when the row is part of it, else the
        // row alone.
        let name = &entry.name;
        let paths = match pane.selected.contains(name) {
            true => paths_of(&pane.selected),
            false => (drag_from.and_then(|row| row.checked_sub(lead)))
                .map(row_paths)
                .unwrap_or_default(),
        };
        egui::DragAndDrop::set_payload(ui.ctx(), Dragged { paths });
    }
    // Anywhere else in the pane is its folder.
    if over
        && drop_hint.is_none()
        && asked.is_empty()
        && let Some(air) = &air
        && air.dragged.fits(&pane.dir)
    {
        drop_hint = Some(pane.dir.clone());
        if air.released {
            egui::DragAndDrop::clear_payload(ui.ctx());
            asked.push(Action::Transfer {
                from: air.dragged.paths.clone(),
                to: pane.dir.clone(),
                moving: air.moving,
            });
        }
    }
    if drop_hint.is_some() {
        state.drop_hint = drop_hint;
    }
    if let Some(i) = clicked {
        let name = row_name(i);
        if held.shift {
            // From where the range starts, or from the cursor, to here.
            let from = (pane.anchor.as_deref())
                .and_then(row_of)
                .or(at)
                .unwrap_or(i);
            pane.anchor = Some(row_name(from));
            pane.selected = names(from.min(i)..=from.max(i));
        } else if held.command {
            // The row `..` is never selected.
            if entry_of(i).is_some() && !pane.selected.remove(&name) {
                pane.selected.insert(name.clone());
            }
            pane.anchor = Some(name.clone());
        } else {
            pane.selected.clear();
            pane.anchor = Some(name.clone());
        }
        pane.keys.visual = false;
        pane.cursor = Some(name);
        at = Some(i);
    }
    if let Some(i) = menu_on {
        // The menu is about what was clicked: the selection if that is
        // part of it, else this entry alone.
        let name = row_name(i);
        if !pane.selected.contains(&name) {
            pane.selected.clear();
        }
        pane.cursor = Some(name);
        at = Some(i);
    }
    // What the panes go by that are locked to this one, and, of the one
    // last used, the ones that follow.
    // The row `..` is none of them.
    let picked = (at.and_then(entry_of)).map(|e| (e.path_in(&pane.dir), e.clone()));
    // The files before and after it, which a preview reads ahead. Not
    // in an archive or on a server, where reading one costs more than
    // waiting for it.
    let around: Vec<PathBuf> = match (at.and_then(|r| r.checked_sub(lead)), on_disk) {
        (Some(i), true) => {
            let file = |e: &&&Entry| e.kind == ffss_core::Kind::File;
            // A few rows each way: a long run of folders has none.
            let after = entries[i + 1..].iter().take(64).find(file);
            let before = entries[..i].iter().rev().take(64).find(file);
            (after.into_iter().chain(before))
                .map(|e| e.path_in(&pane.dir))
                .collect()
        }
        _ => Vec::new(),
    };
    if active {
        state.active_dir = Some(pane.dir.clone());
        state.active_hidden = pane.hidden;
        state.active_archive = listing.archive.clone();
        state.picked = picked.clone();
        state.around = around.clone();
        // The row under the cursor, as a row of the entries.
        let under = at.and_then(|row| row.checked_sub(lead));
        state.picked_with = under.map(others_of).unwrap_or_default();
        state.picked_with_sizes = match (&folded, under) {
            (Some(folded), Some(at)) => (folded.with(places[at]).iter())
                .map(|i| listing.entries[*i].size)
                .collect(),
            _ => Vec::new(),
        };
        state.targets = match pane.selected.is_empty() {
            true => under.map(row_paths).unwrap_or_default(),
            false => paths_of(&pane.selected),
        };
        state.target_rows = match pane.selected.is_empty() {
            true => usize::from(under.is_some()),
            false => (entries.iter())
                .filter(|e| pane.selected.contains(&e.name))
                .count(),
        };
    }
    (state.sources).show(tile, &pane.dir, pane.hidden, picked, around, drawn);
    for action in asked {
        state.request(action);
    }
    if let Some(i) = enter {
        // Enter goes into an archive as into a folder, and runs a
        // program, which it reads the start of first. On the row `..`
        // it goes up.
        match entry_of(i) {
            None => drop(pane.go_up()),
            Some(entry) => {
                let path = entry.path_in(&pane.dir);
                match opens_as_folder(entry, &pane.dir) {
                    true => pane.go(path),
                    false if entry.program => state.request(Action::Enter(path)),
                    false => state.request(Action::Open(path)),
                }
            }
        }
    } else if let Some(path) = go_into {
        pane.go(path);
    } else if go_up {
        pane.go_up();
    }
}

/// Where a swipe leads: the folder, the arrow for the way there, and
/// the words before its name. Without words it is the folder a swipe
/// left.
struct Lead {
    dir: PathBuf,
    arrow: &'static str,
    says: &'static str,
}

impl Lead {
    /// Where a swipe `way` leads from `pane`: through the folders shown
    /// before with `history`, else up and down the folders, down into
    /// `below`.
    fn of(pane: &FilesPane, below: Option<&PathBuf>, history: bool, way: Went) -> Option<Lead> {
        let (dir, arrow, says) = match (history, way) {
            (true, Went::Back) => (pane.back.last().cloned(), "⏴", "Back to"),
            (true, Went::Forward) => (pane.forward.last().cloned(), "⏵", "Forward to"),
            (false, Went::Back) => (places::parent(&pane.dir), "⏶", "Up to"),
            (false, Went::Forward) => (below.cloned(), "⏷", "Into"),
        };
        Some(Lead {
            dir: dir?,
            arrow,
            says,
        })
    }

    /// The folder's name as the path bar has it.
    fn name(&self) -> String {
        (places::crumbs(&self.dir).pop().map(|c| c.name))
            .unwrap_or_else(|| self.dir.display().to_string())
    }
}

/// How much of a page that is left shows through its fading, at most.
const FADE: f32 = 0.55;

/// Where the folder beside the list is drawn.
struct Beside {
    rect: egui::Rect,
    clip: egui::Rect,
    /// It is the folder that was left, and fades.
    faded: bool,
}

/// The folder beside the list while two fingers slide it aside, as a
/// page of its own: its name and its path at the top, and as many of its
/// names as fit. Painted, not made of widgets: it is only a picture
/// until the fingers lift.
fn peek(
    ui: &Ui,
    tile: TileId,
    pane: &FilesPane,
    state: &mut AppState,
    dir: &std::path::Path,
    at: Beside,
) {
    let Beside { rect, clip, faded } = at;
    let painter = ui.painter().with_clip_rect(clip);
    let v = ui.visuals();
    painter.rect_filled(rect, 0.0, v.panel_fill);
    let row = row_height(ui);
    let left = rect.left() + 8.0;
    // The top of the page: where it is, as the path bar would say it.
    let top = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + 2.0 * row));
    painter.rect_filled(top, 0.0, v.faint_bg_color);
    painter.hline(
        rect.x_range(),
        top.bottom(),
        v.widgets.noninteractive.bg_stroke,
    );
    let name = (places::crumbs(dir).pop().map(|c| c.name)).unwrap_or_default();
    painter.text(
        egui::pos2(left, top.top() + row * 0.5),
        egui::Align2::LEFT_CENTER,
        format!("📁 {name}"),
        egui::TextStyle::Body.resolve(ui.style()),
        v.strong_text_color(),
    );
    painter.text(
        egui::pos2(left, top.top() + row * 1.5),
        egui::Align2::LEFT_CENTER,
        dir.display().to_string(),
        egui::TextStyle::Small.resolve(ui.style()),
        v.weak_text_color(),
    );
    if let Folder::Ready(listing) = state.folder(dir) {
        let order = ordered(
            ui,
            egui::Id::unique(("files-peek", tile)),
            &listing,
            (pane.order(state.folders_first), pane.hidden, String::new()),
            &Arc::default(),
        );
        let font = fonts::list_font(ui.style());
        let tints = state.kinds.tints(ui, &state.desktop, &state.wake);
        let mut y = top.bottom() + 2.0;
        for entry in order.iter().map(|i| &listing.entries[*i]) {
            if y > rect.bottom() {
                break;
            }
            let color = match entry.hidden {
                true => v.weak_text_color(),
                false => (tints.of(&entry.name, entry.is_folder())).unwrap_or(v.text_color()),
            };
            painter.text(
                egui::pos2(left, y + row / 2.0),
                egui::Align2::LEFT_CENTER,
                format!("{} {}", entry_icon(entry), entry.name),
                font.clone(),
                color,
            );
            y += row;
        }
    }
    if faded {
        painter.rect_filled(rect, 0.0, v.panel_fill.gamma_multiply(FADE));
    }
}

/// What says that a swipe turns a page, drawn over the pane's `area`
/// as far as `clip` shows it:
/// a shadow and a line where the two pages meet, an arrow on that line,
/// and a label at the top that says where the swipe leads. The page that
/// is left fades the further the swipe is on its way; the arrow and the
/// label take the colour of a selected row once lifting the fingers goes
/// there.
///
/// On a layer above the pane, since the list is drawn after this.
fn marks(
    ui: &Ui,
    id: egui::Id,
    (area, clip): (egui::Rect, egui::Rect),
    slide: &Slide,
    lead: &Lead,
) {
    let (Some(edge), Some(way)) = (slide.edge(area), slide.beside()) else {
        return;
    };
    let layer = egui::LayerId::new(egui::Order::Middle, id.with("marks"));
    let painter = ui.ctx().layer_painter(layer).with_clip_rect(clip);
    let v = ui.visuals();
    let accent = ffss_ui::theme::colors(ui.ctx()).accent;
    // The page that is left is on this side of the edge: the list itself
    // until the fingers lift, and after that the picture of it.
    let to_right = (way == Went::Back) != slide.left;
    let side = if to_right { 1.0 } else { -1.0 };
    if !slide.left {
        let x = match to_right {
            true => edge..=area.right(),
            false => area.left()..=edge,
        };
        let over = egui::Rect::from_x_y_ranges(x, area.y_range());
        let fade = v.panel_fill.gamma_multiply(FADE * slide.progress);
        painter.rect_filled(over, 0.0, fade);
    }
    // The page that comes in lies above it, and casts a shadow on it.
    let depth = match slide.left {
        true => 1.0,
        false => 0.4 + 0.6 * slide.progress,
    };
    let dark = v.window_shadow.color.gamma_multiply(depth);
    let far = edge + side * 2.0 * row_height(ui);
    let mut shadow = egui::Mesh::default();
    for (x, color) in [(edge, dark), (far, egui::Color32::TRANSPARENT)] {
        shadow.colored_vertex(egui::pos2(x, area.top()), color);
        shadow.colored_vertex(egui::pos2(x, area.bottom()), color);
    }
    shadow.add_triangle(0, 1, 2);
    shadow.add_triangle(1, 2, 3);
    painter.add(egui::Shape::mesh(shadow));
    painter.vline(edge, area.y_range(), egui::Stroke::new(2.0, accent));
    if slide.left {
        return;
    }
    // Where it leads, in the colour of a selected row once it goes there.
    let ready = slide.progress >= 1.0;
    let (fill, text, line) = match ready {
        true => (v.selection.bg_fill, v.selection.stroke.color, accent),
        false => (v.window_fill, v.strong_text_color(), accent),
    };
    let stroke = egui::Stroke::new(1.5, line);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let row = row_height(ui);
    // The arrow rides on the edge, and grows as the swipe goes on.
    let radius = row * (0.6 + 0.3 * slide.progress);
    let room = area.shrink(radius + 4.0);
    let middle = egui::pos2(
        edge.clamp(room.left(), room.right().max(room.left())),
        area.center().y,
    );
    painter.circle(middle, radius, fill, stroke);
    let mut big = font.clone();
    big.size *= 1.0 + 0.4 * slide.progress;
    painter.text(middle, egui::Align2::CENTER_CENTER, lead.arrow, big, text);
    // The label stays where it is, so that it can be read.
    let says = format!("{} {} {}", lead.arrow, lead.says, lead.name());
    let galley = painter.layout_no_wrap(says, font, text);
    let size = galley.size() + egui::vec2(2.0 * row, 0.5 * row);
    let at = egui::Rect::from_center_size(
        egui::pos2(area.center().x, area.top() + 3.0 * row + size.y / 2.0),
        size,
    );
    painter.rect(at, size.y / 2.0, fill, stroke, egui::StrokeKind::Inside);
    painter.galley(at.center() - galley.size() / 2.0, galley, text);
}

/// The part of a menu with what the desktop offers for `files`: the
/// programs that open them, and the actions other programs added for
/// them (the latter only with `actions`: a desktop may have none at
/// all). What was picked is to be started with the files.
///
/// Both menus are there from the first frame, also while `offers` is
/// still looked up: a row that came a moment later would move the rows
/// under it away from the pointer.
fn offered(
    ui: &mut Ui,
    offers: Option<&ffss_core::offers::Offers>,
    files: &[PathBuf],
    actions: bool,
) -> Option<Action> {
    let mut picked: Option<&ffss_core::offers::Run> = None;
    let mut another = false;
    let looking = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Looking…");
        });
    };
    long_list::submenu(ui, "Open with", |ui| {
        match offers {
            None => looking(ui),
            Some(offers) if offers.programs.is_empty() => {}
            Some(offers) => {
                let names: Vec<&str> = offers.programs.iter().map(|p| p.name.as_str()).collect();
                if let Some(i) = long_list::pick(ui, "open-with", &names) {
                    picked = Some(&offers.programs[i]);
                }
                ui.separator();
            }
        }
        if ui.button("Another program…").clicked() {
            another = true;
            ui.close();
        }
    });
    if actions {
        ui.menu_button("Actions", |ui| {
            let Some(offers) = offers else {
                return looking(ui);
            };
            if offers.actions.is_empty() {
                ui.weak("The desktop has none for this");
            }
            // The menus inside the menu, each where its first action is.
            let mut done: Vec<&str> = Vec::new();
            for action in &offers.actions {
                match action.submenu.as_deref() {
                    None => {
                        if ui.button(&action.run.name).clicked() {
                            picked = Some(&action.run);
                        }
                    }
                    Some(name) if done.contains(&name) => {}
                    Some(name) => {
                        done.push(name);
                        ui.menu_button(name, |ui| {
                            let inside = (offers.actions.iter())
                                .filter(|a| a.submenu.as_deref() == Some(name));
                            for action in inside {
                                if ui.button(&action.run.name).clicked() {
                                    picked = Some(&action.run);
                                }
                            }
                        });
                    }
                }
            }
        });
    }
    if another {
        return Some(Cmd::OpenWith.action());
    }
    picked.map(|run| Action::StartWith {
        run: run.clone(),
        files: files.to_vec(),
    })
}

/// Whether `entry` is a file that its name says is an archive, which
/// opens as a folder.
pub fn is_archive(entry: &Entry) -> bool {
    entry.kind == ffss_core::Kind::File && archive::Format::of_name(&entry.name).is_some()
}

/// Whether going into `entry` of the folder `dir` shows a folder: it is
/// one, or an archive. An archive on a server is a file like any other,
/// to be opened or copied here first.
pub fn opens_as_folder(entry: &Entry, dir: &std::path::Path) -> bool {
    entry.is_folder() || (is_archive(entry) && !ffss_core::remote::is_inside(dir))
}

/// Selects the names of `entries` that match the pattern `text`, or with
/// `add` unset takes them out of the selection, and says how many they
/// were. Only what is listed counts: not what a filter leaves out.
fn select_matching(pane: &mut FilesPane, entries: &[&Entry], text: &str, add: bool) -> String {
    let pattern = Pattern::new(text);
    let text = text.trim();
    let mut changed = 0u64;
    for entry in entries.iter().filter(|e| pattern.matches(&e.name)) {
        changed += match add {
            true => {
                pane.selected.insert(entry.name.clone());
                1
            }
            false => pane.selected.remove(&entry.name) as u64,
        };
    }
    pane.anchor = None;
    match (add, changed) {
        (true, 0) => format!("No name in this folder matches {text}"),
        (true, 1) => format!("1 name matches {text} and is selected"),
        (true, n) => format!("{} names match {text} and are selected", size::thousands(n)),
        (false, 0) => format!("Nothing that is selected matches {text}"),
        (false, 1) => format!("1 name that matches {text} is no longer selected"),
        (false, n) => format!(
            "{} names that match {text} are no longer selected",
            size::thousands(n)
        ),
    }
}

/// The box a name to find is typed into, after `/` with the vim keys on.
/// The cursor goes to the first name that contains the text, as it is
/// typed. Enter leaves it there, and Esc puts it back where it was.
fn find_box(ui: &mut Ui, pane: &mut FilesPane, entries: &[&Entry]) {
    let Some(finding) = &mut pane.keys.find else {
        return;
    };
    ui.label("· find:");
    let r = ui.add(
        egui::TextEdit::singleline(&mut finding.text)
            .hint_text("Find a name…")
            .desired_width(120.0),
    );
    if std::mem::take(&mut finding.focus) {
        r.request_focus();
    }
    if r.changed() {
        let from = (finding.from.as_deref())
            .and_then(|c| entries.iter().position(|e| e.name == c))
            .unwrap_or(0);
        let names = entries.iter().map(|e| e.name.as_str());
        pane.cursor = match vim::find(names, &finding.text, from, true, true) {
            Some(to) => Some(entries[to].name.clone()),
            None => finding.from.clone(),
        };
        pane.reveal = true;
    }
    if r.lost_focus() {
        // The keys that closed the box are not the pane's as well: Enter
        // would go into the folder that was found.
        let (kept, left) = ui.input_mut(|i| {
            let kept = i.consume_key(Modifiers::NONE, Key::Enter);
            (kept, i.consume_key(Modifiers::NONE, Key::Escape))
        });
        if left && !kept {
            pane.cursor = finding.from.clone();
            pane.reveal = true;
        } else if !finding.text.is_empty() {
            pane.keys.found = std::mem::take(&mut finding.text);
        }
        pane.keys.find = None;
    }
}

/// The other names of a file, as far as `search` has found them, each a
/// button that goes to it; the one clicked. No search is there yet in the
/// first frame the menu is open.
fn other_names(ui: &mut Ui, search: Option<&hardlinks::Search>) -> Option<PathBuf> {
    let Some(search) = search else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Looking for them…");
        });
        return None;
    };
    let found = search.found();
    let labels: Vec<String> = (found.iter())
        .map(|p| match hardlinks::in_trash(p) {
            true => format!("{} (in the trash)", p.display()),
            false => p.display().to_string(),
        })
        .collect();
    let mut picked = None;
    long_list::rows(ui, "other-names", &labels, |ui, i| {
        let r = ui.button(&labels[i]).on_hover_text("Show it in its folder");
        if r.clicked() {
            picked = Some(found[i].clone());
            ui.close();
        }
    });
    let folders = search.folders.load(Relaxed);
    let unreadable = search.unreadable.load(Relaxed);
    let missing = search
        .wanted
        .load(Relaxed)
        .saturating_sub(found.len() as u64);
    if let Some(e) = search.error() {
        ui.colored_label(ui.visuals().error_fg_color, e);
    } else if !search.is_done() {
        ui.horizontal(|ui| {
            ui.spinner();
            let folders = match folders {
                1 => "1 folder".to_owned(),
                n => format!("{n} folders"),
            };
            ui.weak(format!("Looking… {folders} so far"));
        });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    } else if missing > 0 {
        let said = match missing {
            1 => "1 name was not found".to_owned(),
            n => format!("{n} names were not found"),
        };
        let why = match unreadable {
            0 => String::new(),
            1 => ": 1 folder could not be read".to_owned(),
            n => format!(": {n} folders could not be read"),
        };
        ui.weak(format!("{said}{why}."));
    }
    picked
}

pub(crate) fn row_height(ui: &Ui) -> f32 {
    let font = fonts::list_font(ui.style());
    ui.fonts_mut(|f| f.row_height(&font)) + 6.0
}

/// How wide the columns of the size and of the date are: as wide as
/// their longest text.
pub(crate) fn size_and_date_width(ui: &Ui) -> (f32, f32) {
    (
        list_width(ui, "1023.9 MB"),
        list_width(ui, "2026-11-28 23:59"),
    )
}

/// How wide a column of a list is that holds `text` at its longest.
fn list_width(ui: &Ui, text: &str) -> f32 {
    let font = fonts::list_font(ui.style());
    let color = ui.visuals().text_color();
    (ui.painter()
        .layout_no_wrap(text.to_owned(), font, color)
        .size()
        .x
        + 8.0)
        .ceil()
}

/// The heading of a column that a list can be ordered by, with an arrow
/// while it is: `descending` is which way, or None while the list is
/// ordered by something else. `named` is what it is called for a screen
/// reader. Says whether it was clicked.
pub(crate) fn column_heading(
    ui: &mut Ui,
    label: &str,
    descending: Option<bool>,
    named: String,
) -> bool {
    column_heading_response(ui, label, descending, named, false).clicked()
}

/// As [`column_heading`], with all that happened to it. `moves` is
/// whether the heading can be dragged to move its column.
fn column_heading_response(
    ui: &mut Ui,
    label: &str,
    descending: Option<bool>,
    named: String,
    moves: bool,
) -> egui::Response {
    let text = match descending {
        Some(false) => format!("{label} ⏶"),
        Some(true) => format!("{label} ⏷"),
        None => label.to_owned(),
    };
    let button = egui::Button::new(RichText::new(text).strong()).frame(false);
    let (sense, more) = match moves {
        true => (egui::Sense::click_and_drag(), "; drag to move the column"),
        false => (egui::Sense::click(), ""),
    };
    let r = (ui.add(button.sense(sense)))
        .on_hover_text(format!("Order by {}{more}", label.to_lowercase()));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
    r
}

/// The name keeps at least this much room whatever the other columns take.
const NAME_AT_LEAST: f32 = 80.0;
/// How narrow and how wide the user can make a column beside the names.
const COLUMN_AT_LEAST: f32 = 32.0;
const COLUMN_AT_MOST: f32 = 600.0;

/// Makes the columns beside the names narrower where the pane is too
/// narrow for them and for `name_floor` of the names: each by the same
/// share, and none under what the user can make it. `full` is the width
/// of the pane and `spacing` what lies between two columns. Says how
/// wide the names are then.
fn fit(shown: &mut [(Col, f32)], full: f32, spacing: f32, name_floor: f32) -> f32 {
    let gaps = spacing * shown.len().saturating_sub(1) as f32;
    let beside = |shown: &[(Col, f32)]| -> f32 {
        let beside = shown.iter().filter(|(col, _)| *col != Col::Name);
        beside.map(|(_, width)| width).sum()
    };
    let have = (full - gaps - name_floor).max(0.0);
    let want = beside(shown);
    if want > have {
        for (col, width) in shown.iter_mut() {
            if *col != Col::Name {
                *width = (*width * have / want).max(COLUMN_AT_LEAST).floor();
            }
        }
    }
    full - gaps - beside(shown)
}

/// A column's width while its edge is dragged: how wide it was when
/// the drag began, and how much the names could give it then.
#[derive(Clone, Copy)]
struct EdgeDrag {
    width: f32,
    room: f32,
}

/// The edge between two headings is dragged to make a column wider or
/// narrower, and the name takes or gives the room: the column on the
/// far side of the edge from the names is the one that changes, so the
/// edge stays under the pointer. A double click makes the column as
/// wide as it was at first. `room` is how much the names can give.
fn drag_edges(
    ui: &Ui,
    tile: TileId,
    shown: &[(Col, f32)],
    cells: &[(Col, egui::Response)],
    room: f32,
    columns: &mut Columns,
) {
    let spacing = ui.spacing().item_spacing.x;
    let grab = ui.style().interaction.resize_grab_radius_side;
    let name_at = shown.iter().position(|(col, _)| *col == Col::Name);
    let name_at = name_at.unwrap_or(0);
    for (at, (_, heading)) in cells.iter().enumerate().skip(1) {
        // Left of the names an edge belongs to the column before it,
        // right of them to the column after it.
        let (mine, wider_to) = match at <= name_at {
            true => (at - 1, 1.0),
            false => (at, -1.0),
        };
        let Some((col, drawn)) = shown.get(mine).copied() else {
            continue;
        };
        // The cell of the heading starts where the column does.
        let cell = heading.rect;
        let x = cell.left() - spacing / 2.0;
        let line = egui::Rect::from_x_y_ranges(x - grab..=x + grab, cell.y_range());
        let id = egui::Id::unique(("files-column-edge", tile, col as u8));
        let r = ui
            .interact(line, id, egui::Sense::click_and_drag())
            .on_hover_text(
                "Drag to make the column wider or narrower; double-click for its usual width",
            );
        let width = match col {
            Col::Size => &mut columns.size_width,
            Col::Changed => &mut columns.changed_width,
            Col::Tags => &mut columns.tags_width,
            Col::Name => continue,
        };
        if r.drag_started() {
            let began = EdgeDrag { width: drawn, room };
            ui.data_mut(|d| d.insert_temp(id, began));
        }
        let began = ui.data(|d| d.get_temp::<EdgeDrag>(id));
        let pointer = ui.input(|i| Some((i.pointer.press_origin()?, i.pointer.latest_pos()?)));
        if r.double_clicked() {
            *width = None;
        } else if r.dragged()
            && let Some(began) = began
            && let Some((from, now)) = pointer
        {
            // From where the drag began, not from the frame before: the
            // edge is under the pointer again when it comes back from
            // further than the column can go.
            let most = (began.width + began.room.max(0.0)).min(COLUMN_AT_MOST);
            let next = began.width + wider_to * (now.x - from.x);
            *width = Some(next.clamp(COLUMN_AT_LEAST.min(most), most).round());
        }
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            let stroke = match r.dragged() {
                true => ui.visuals().widgets.active.bg_stroke,
                false => ui.visuals().widgets.hovered.bg_stroke,
            };
            (ui.painter()).vline(x, cell.y_range(), stroke);
        }
    }
}

/// A heading is dragged sideways to put its column at another place:
/// a line shows where it goes when it is let go.
fn drag_headings(
    ui: &Ui,
    shown: &[(Col, f32)],
    cells: &[(Col, egui::Response)],
    columns: &mut Columns,
) {
    let Some((col, r)) = cells.iter().find(|(_, r)| r.dragged() || r.drag_stopped()) else {
        return;
    };
    let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) else {
        return;
    };
    // Where each column starts: the cell of a heading starts there.
    let starts: Vec<f32> = cells.iter().map(|(_, r)| r.rect.left()).collect();
    let spacing = ui.spacing().item_spacing.x;
    let end = ui.max_rect().right() + spacing;
    let ends = starts.iter().skip(1).copied().chain([end]);
    let middles = starts
        .iter()
        .zip(ends)
        .map(|(start, end)| (start + end) / 2.0);
    // The column goes before the first one whose middle is right of
    // the pointer.
    let before = middles.take_while(|middle| *middle < pointer.x).count();
    let own = shown.iter().position(|(c, _)| c == col);
    // Before itself and before the next one is where it is already.
    let moves = own.is_some_and(|own| before != own && before != own + 1);
    if r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if moves {
            let x = starts.get(before).copied().unwrap_or(end) - spacing / 2.0;
            let stroke = egui::Stroke::new(2.0, ui.visuals().selection.bg_fill);
            (ui.painter()).vline(x, r.rect.y_range(), stroke);
        }
    } else if moves {
        // After the last column that is shown, it goes before the one
        // that comes next among those that are not, if there is one.
        let order: Vec<Col> = columns.order.iter().filter(|c| c != col).collect();
        let after_last = || {
            let (last, _) = shown.iter().rfind(|(c, _)| c != col)?;
            let at = order.iter().position(|c| c == last)?;
            order.get(at + 1).copied()
        };
        let before = match shown.get(before) {
            Some((before, _)) => Some(*before),
            None => after_last(),
        };
        columns.order.put(*col, before);
    }
}

/// What the right-click menu on the headings of a Files pane holds:
/// which columns are shown, the widths back as they were at first, and
/// the columns of new Files panes (`for_new`) taken or given. True when
/// the user asked that new panes start with the columns of this one.
fn columns_menu(
    ui: &mut Ui,
    columns: &mut Columns,
    tags: &mut bool,
    parent_row: &mut bool,
    for_new: &NewColumns,
) -> bool {
    ui.add_enabled(false, egui::Checkbox::new(&mut true, "Name"));
    let mut size = !columns.no_size;
    if ui.checkbox(&mut size, "Size").changed() {
        columns.no_size = !size;
    }
    let mut changed = !columns.no_changed;
    if ui.checkbox(&mut changed, "Changed").changed() {
        columns.no_changed = !changed;
    }
    ui.checkbox(tags, "Tags and stars");
    ui.separator();
    ui.checkbox(parent_row, "\"..\" at the top, in every pane")
        .on_hover_text(
            "A first row that goes up to the folder this one is in, \
             whatever the order. It is never selected",
        );
    ui.separator();
    let widths_set = columns.size_width.is_some()
        || columns.changed_width.is_some()
        || columns.tags_width.is_some();
    if ui
        .add_enabled(widths_set, egui::Button::new("Usual widths"))
        .clicked()
    {
        columns.size_width = None;
        columns.changed_width = None;
        columns.tags_width = None;
        ui.close();
    }
    if ui
        .add_enabled(
            !columns.is_usual() || *tags != crate::tags::usual(),
            egui::Button::new("Show all columns as at first"),
        )
        .clicked()
    {
        *columns = Columns::default();
        *tags = crate::tags::usual();
        ui.close();
    }
    ui.separator();
    let now = NewColumns {
        columns: *columns,
        tags: *tags,
    };
    let differ = now != *for_new;
    if ui
        .add_enabled(differ, egui::Button::new("Columns as in new panes"))
        .on_hover_text("The columns and widths that a Files pane starts with")
        .clicked()
    {
        *columns = for_new.columns;
        *tags = for_new.tags;
        ui.close();
    }
    let asked = ui
        .add_enabled(differ, egui::Button::new("Use these columns for new panes"))
        .on_hover_text(
            "Files panes opened from now on start with these columns and widths. \
             View > Files panes > Columns of new Files panes changes them too",
        )
        .clicked();
    if asked {
        ui.close();
    }
    asked
}

/// A column's heading: a click orders the list by it, a second one turns
/// the order round.
fn heading(ui: &mut Ui, sort: &mut Sort, by: SortBy, label: &str) -> egui::Response {
    let on = sort.by == by;
    let named = format!("Order by {label}");
    let r = column_heading_response(ui, label, on.then_some(sort.descending), named, true);
    if r.clicked() {
        *sort = Sort {
            mixed: sort.mixed,
            by,
            // Sizes and dates start with the largest and the newest.
            descending: match on {
                true => !sort.descending,
                false => by != SortBy::Name,
            },
        };
    }
    r
}

/// The pane's controls: back, forward and up, the path, and what narrows
/// the list.
fn header(ui: &mut Ui, tile: TileId, pane: &mut FilesPane, state: &mut AppState) {
    let keys = &state.keymap;
    let hint = |what: &str, cmd: Cmd| match keys.text(cmd) {
        k if k.is_empty() => what.to_owned(),
        k => format!("{what} ({k})"),
    };
    let button = |ui: &mut Ui, enabled: bool, icon: &str, label: &str, hover: String| {
        let r = ui.add_enabled(enabled, egui::Button::new(icon));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        r.on_hover_text(hover).clicked()
    };
    if button(
        ui,
        !pane.back.is_empty(),
        "⏴",
        "Back",
        hint("Back", Cmd::GoBack),
    ) {
        pane.go_back();
    }
    let forward = hint("Forward", Cmd::GoForward);
    if button(ui, !pane.forward.is_empty(), "⏵", "Forward", forward) {
        pane.go_forward();
    }
    let up = hint("Up to the folder this one is in", Cmd::GoUp);
    if button(ui, places::parent(&pane.dir).is_some(), "⏶", "Up", up) {
        pane.go_up();
    }

    // The path, a button for each folder on the way.
    let mut go: Option<PathBuf> = None;
    let mut dropped = Vec::new();
    let crumbs = places::crumbs(&pane.dir);
    let last = crumbs.len().saturating_sub(1);
    ui.spacing_mut().item_spacing.x = 2.0;
    for (i, crumb) in crumbs.iter().enumerate() {
        let text = match i == last {
            true => RichText::new(&crumb.name).strong(),
            false => RichText::new(&crumb.name),
        };
        let r = ui
            .add(egui::Button::new(text).frame(false))
            .on_hover_text(crumb.path.display().to_string());
        if r.clicked() && i != last {
            go = Some(crumb.path.clone());
        }
        if let Some(action) = drop_on(&r, &crumb.path, state.air.as_ref(), &mut state.drop_hint) {
            dropped.push(action);
        }
        r.context_menu(|ui| {
            if ui.button("Copy path").clicked() {
                ui.ctx().copy_text(crumb.path.display().to_string());
            }
        });
        // The root's own name is the separator already.
        if i != last && crumb.name != std::path::MAIN_SEPARATOR.to_string() {
            ui.weak(std::path::MAIN_SEPARATOR.to_string());
        }
    }
    if let Some(to) = go {
        pane.go(to);
    }
    state.pending.extend(dropped);
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.add_space(4.0);

    // The star is lit while this folder is among the bookmarks.
    let bookmark = state.bookmarks.contains(&pane.dir);
    let star = hint(
        match bookmark {
            true => "Take this folder out of the bookmarks",
            false => "Add this folder to the bookmarks, at the top of Places",
        },
        Cmd::Bookmark,
    );
    let r = ui.selectable_label(bookmark, if bookmark { "★" } else { "☆" });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Bookmark"));
    if r.on_hover_text(star).clicked() {
        state
            .pending
            .push(Action::ToggleBookmarkAt(pane.dir.clone()));
    }
    let keys = &state.keymap;
    let hint = |what: &str, cmd: Cmd| match keys.text(cmd) {
        k if k.is_empty() => what.to_owned(),
        k => format!("{what} ({k})"),
    };
    let hidden = hint("List hidden files too", Cmd::ToggleHidden);
    let r = ui.selectable_label(pane.hidden, "👁");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Show hidden files"));
    if r.on_hover_text(hidden).clicked() {
        pane.hidden = !pane.hidden;
    }
    // The box takes room a narrow pane is short of, so it is there only
    // while it is asked for or holds text.
    let id = ui.scope_id().with(("files-filter", tile));
    // A key asked for the box: it opens, and takes what is typed.
    let asked = std::mem::take(&mut pane.ask_filter);
    if asked {
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    let shown = widgets::filter_toggle(
        ui,
        id,
        &mut pane.filter,
        &hint(
            "List only the names that contain a text, or match a pattern such as *.jpg",
            Cmd::Filter,
        ),
    );
    if shown.open {
        widgets::filter_box(ui, &mut pane.filter, 110.0, shown.focus || asked);
    }
}

/// The filter's box in focus mode, where the header that has it is not
/// drawn: in the line of the count, while a key asked for it, it is typed
/// into or it holds text.
fn bare_filter(ui: &mut Ui, tile: TileId, pane: &mut FilesPane) {
    let id = egui::Id::unique(("files-filter-bare", tile));
    let asked = std::mem::take(&mut pane.ask_filter);
    let typing = ui.data(|d| d.get_temp(id).unwrap_or(false));
    if !asked && !typing && pane.filter.is_empty() {
        return;
    }
    ui.label("· filter:");
    let r = widgets::filter_box(ui, &mut pane.filter, 110.0, asked);
    let typing = asked || r.has_focus();
    ui.data_mut(|d| d.insert_temp(id, typing));
}

/// An icon and a name as one text, with the name at the same place
/// whatever the icon is: the mark of a selected row is narrower than
/// the picture of a folder, and the name must not jump when a row is
/// selected.
pub(crate) fn icon_and_name(
    ui: &Ui,
    icon: &str,
    name: &str,
    color: egui::Color32,
) -> egui::text::LayoutJob {
    let font = fonts::list_font(ui.style());
    let (wide, space) = ui.fonts_mut(|f| {
        let wide: f32 = icon.chars().map(|c| f.glyph_width(&font, c)).sum();
        (wide, f.glyph_width(&font, ' '))
    });
    // Room for the widest of the icons, and a space.
    let room = (font.size * 1.25).max(wide) + space;
    let format = egui::TextFormat::simple(font, color);
    let mut job = egui::text::LayoutJob::default();
    job.append(icon, 0.0, format.clone());
    // The space is part of the text, as it is read aloud and searched.
    job.append(&format!(" {name}"), room - wide - space, format);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stays_where_it_is_when_its_row_is_selected() {
        egui::__run_test_ui(|ui| {
            // Where the first letter of the name starts.
            let start = |icon: &str| {
                let job = icon_and_name(ui, icon, "notes.txt", egui::Color32::WHITE);
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                let glyphs = &galley.rows[0].glyphs;
                glyphs.iter().find(|g| g.chr == 'n').unwrap().pos.x
            };
            let marked = start("✔");
            for icon in ["📁", "📄", "📑", "🔗"] {
                assert_eq!(start(icon), marked, "after {icon}");
            }
        });
    }
}
