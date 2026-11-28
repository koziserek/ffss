//! The Files pane: one folder as a list of names with sizes and dates.
//!
//! Its header goes back, forward and up, and shows the path as buttons,
//! one for each folder on the way. A click on a column's heading orders
//! the list by it. The arrow keys move the cursor, Enter goes into a
//! folder or opens a file, and Backspace goes up.
//!
//! A mouse's back and forward buttons go back and forward in the pane
//! under the pointer. So does a swipe with two fingers on a touchpad:
//! the list follows the fingers and the folder before or after it slides
//! in beside it, as far as the system says where the fingers are (see
//! `ffss_ui::swipe`). The rows of both are marked in the accent colour,
//! the more the further the swipe is on its way.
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
//! that is in it. What is done to files is done the same in a ZIP
//! archive; the other kinds are read only, and say so above the list.
//!
//! Space selects the entry under the cursor and goes to the next, Shift
//! with an arrow or a click selects a range, Ctrl with a click one more,
//! and Esc none. What is selected is what Copy, Cut, the trash and Delete
//! act on; with nothing selected they act on the entry under the cursor.
//!
//! A file with hard links, that is with names in other folders too, has
//! an icon of its own, and its menu lists the other names to go to. On
//! Linux and macOS they are looked for while the menu is open: see
//! `ffss_core::hardlinks`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use egui::{Key, Modifiers, PointerButton, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_tiles::TileId;
use ffss_core::{Entry, Listing, Sort, SortBy, archive, hardlinks, list, places, size};
use ffss_ui::shell::Head;
use ffss_ui::swipe::{self, Went};
use ffss_ui::{fonts, long_list, widgets};

use crate::commands::Cmd;
use crate::panes::{FilesPane, counted, entry_icon, when};
use crate::state::{Action, AppState, Dragged, Folder, Select, drop_on};
use crate::vim::{self, Ask};

/// How long a pause may be between two letters of a name typed to jump
/// to it, in seconds. After it the next letter starts a new name.
const TYPING_PAUSE: f64 = 1.0;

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
    order: Arc<Vec<usize>>,
    /// The order of a large folder, which is worked out beside the
    /// window: until it is there, `order` is what can be shown already.
    coming: Option<Arc<std::sync::OnceLock<Vec<usize>>>>,
}

/// A folder of more entries than this is ordered beside the window, so
/// that the window never waits for it.
const ORDERED_BESIDE: usize = 20_000;

fn listed(ui: &Ui, tile: TileId, listing: &Arc<Listing>, pane: &FilesPane) -> Arc<Vec<usize>> {
    let id = egui::Id::unique(("files-listed", tile));
    ordered(
        ui,
        id,
        listing,
        (pane.sort, pane.hidden, pane.filter.clone()),
    )
}

/// How large each folder in `listing` is with all that is under it, as
/// far as a table of names knows: kept while the listing and the tables
/// stay the same.
fn sizes_of_folders(
    ui: &Ui,
    tile: TileId,
    listing: &Arc<Listing>,
    state: &AppState,
) -> Arc<HashMap<std::ffi::OsString, u64>> {
    type Kept = (Arc<Listing>, u64, Arc<HashMap<std::ffi::OsString, u64>>);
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
fn ordered(
    ui: &Ui,
    id: egui::Id,
    listing: &Arc<Listing>,
    of: (Sort, bool, String),
) -> Arc<Vec<usize>> {
    let kept = ui.data(|d| d.get_temp::<Listed>(id));
    if let Some(mut kept) = kept.clone()
        && Arc::ptr_eq(&kept.listing, listing)
        && kept.of == of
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
        let order = list::order(&listing.entries, of.0, of.1, &of.2);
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
        let (listing, of, found, ctx) = (
            listing.clone(),
            of.clone(),
            coming.clone(),
            ui.ctx().clone(),
        );
        std::thread::spawn(move || {
            let _ = found.set(list::order(&listing.entries, of.0, of.1, &of.2));
            ctx.request_repaint();
        });
        (meanwhile, Some(coming))
    };
    let kept = Listed {
        listing: listing.clone(),
        of,
        order: order.clone(),
        coming,
    };
    ui.data_mut(|d| d.insert_temp(id, kept));
    order
}

pub fn ui(mut head: Head<'_>, tile: TileId, pane: &mut FilesPane, state: &mut AppState) {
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

    header(head.bar(), tile, pane, state);
    let mut body = head.body();
    let area = body.max_rect();
    // Where a pane that is locked to this one finds it.
    let drawn = (body.ctx().viewport_id(), area);
    let over = (body.input(|i| i.pointer.latest_pos())).is_some_and(|p| area.contains(p));
    // A mouse's own back and forward buttons, over this pane.
    if over {
        let (back, forward) = body.input(|i| {
            let pressed = |b| i.pointer.button_pressed(b);
            (
                pressed(PointerButton::Extra1),
                pressed(PointerButton::Extra2),
            )
        });
        if back {
            pane.go_back();
        }
        if forward {
            pane.go_forward();
        }
        state.drop_dir = Some(pane.dir.clone());
    }
    // Two fingers slide the list aside, and the folder before or after it in.
    let (can_back, can_forward) = (!pane.back.is_empty(), !pane.forward.is_empty());
    let id = egui::Id::unique(("files-swipe", tile));
    let slide = swipe::track(&body, id, area, can_back, can_forward);
    match slide.went {
        Some(Went::Back) => drop(pane.go_back()),
        Some(Went::Forward) => drop(pane.go_forward()),
        None => {}
    }
    let clip = area.intersect(body.clip_rect());
    // What moves is marked, the more the further the swipe is on its way.
    let mark = (slide.progress > 0.0).then(|| {
        ffss_ui::theme::colors(body.ctx())
            .accent
            .gamma_multiply(0.3 * slide.progress)
    });
    if let Some(way) = slide.beside() {
        let by = match way {
            Went::Back => slide.offset - area.width(),
            Went::Forward => slide.offset + area.width(),
        };
        let beside = area.translate(egui::vec2(by, 0.0));
        let at = Beside {
            way,
            rect: beside,
            clip,
            mark,
        };
        peek(&body, tile, pane, state, at);
    }
    let moved = area.translate(egui::vec2(slide.offset, 0.0));
    let mut slid = body.new_child(egui::UiBuilder::new().id_salt("slid").max_rect(moved));
    slid.set_clip_rect(clip);
    let ui = &mut slid;

    let listing = match state.folder(&pane.dir) {
        Folder::Reading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!("Reading {}…", pane.dir.display()));
            });
            None
        }
        Folder::Failed(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            if pane.dir.parent().is_some() && ui.button("Go up").clicked() {
                pane.go_up();
            }
            None
        }
        Folder::Ready(listing) => Some(listing),
    };
    let Some(listing) = listing else {
        (state.sources).show(tile, &pane.dir, pane.hidden, None, drawn);
        if active {
            state.active_dir = Some(pane.dir.clone());
            state.active_hidden = pane.hidden;
            state.active_archive = None;
            state.picked = None;
            state.targets.clear();
        }
        return;
    };
    let order = listed(ui, tile, &listing, pane);
    let folder_sizes = sizes_of_folders(ui, tile, &listing, state);
    let entries: Vec<&Entry> = order.iter().map(|i| &listing.entries[*i]).collect();
    let names = |range: std::ops::RangeInclusive<usize>| {
        (entries[range].iter().map(|e| e.name.clone())).collect::<std::collections::BTreeSet<_>>()
    };
    match pane.select.take() {
        Some(Select::All) => pane.selected = entries.iter().map(|e| e.name.clone()).collect(),
        Some(Select::None) => pane.selected.clear(),
        Some(Select::Invert) => {
            pane.selected = (entries.iter())
                .filter(|e| !pane.selected.contains(&e.name))
                .map(|e| e.name.clone())
                .collect()
        }
        None => {}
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
        let left_out = listing.entries.len() - entries.len();
        if left_out > 0 {
            let why = match (pane.filter.trim().is_empty(), pane.hidden) {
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

    let mut at = (pane.cursor.as_deref()).and_then(|c| entries.iter().position(|e| e.name == c));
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
                at = Some(to);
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
    if keys && !entries.is_empty() {
        let last = entries.len() - 1;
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
                    let from = on.unwrap_or(0);
                    match vim::find(names, &pane.keys.found, from, forward, on.is_none()) {
                        Some(to) => moved = Some(to),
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
                    .and_then(|a| entries.iter().position(|e| e.name == a))
                    .or(at)
                    .unwrap_or(to);
                pane.anchor = Some(entries[from].name.clone());
                pane.selected = names(from.min(to)..=from.max(to));
            } else {
                pane.anchor = None;
            }
            at = Some(to);
            pane.cursor = Some(entries[to].name.clone());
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
                let name = entries[i].name.clone();
                pane.selected = [name.clone()].into();
                pane.anchor = Some(name.clone());
                pane.cursor = Some(name);
                at = Some(i);
            }
        }
        // Space takes the entry into the selection, or out of it, and
        // goes on to the next, so that holding it selects a run.
        if (!typing && pressed(ui, Key::Space)) || pressed(ui, Key::Insert) {
            let i = at.unwrap_or(0);
            let name = &entries[i].name;
            if !pane.selected.remove(name) {
                pane.selected.insert(name.clone());
            }
            let next = (i + 1).min(last);
            at = Some(next);
            pane.cursor = Some(entries[next].name.clone());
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
    let has_clip = state.clip.is_some();
    let bookmarks = &state.bookmarks;
    let mut sort = pane.sort;
    let mut asked: Vec<Action> = Vec::new();
    // The file whose other names a menu lists in this frame, and the
    // search for them as it was when the frame began.
    let mut names_of: Option<PathBuf> = None;
    let names_now = (state.other_names.as_ref()).map(|n| (n.path.clone(), n.search.clone()));
    let row = row_height(ui);
    // The size and the date are as wide as their longest text; the name
    // takes the rest, and is cut where it does not fit.
    let wide = |ui: &Ui, text: &str| {
        let font = fonts::list_font(ui.style());
        let color = ui.visuals().text_color();
        (ui.painter()
            .layout_no_wrap(text.to_owned(), font, color)
            .size()
            .x
            + 8.0)
            .ceil()
    };
    let (size_width, date_width) = (wide(ui, "1023.9 MB"), wide(ui, "2026-11-28 23:59"));
    let list_font = fonts::list_font(ui.style());
    let mark_painter = ui.painter().clone();
    let mut shown_rows = egui::Rect::NOTHING;
    let mut table = TableBuilder::new(ui)
        .id_salt(("files", tile))
        .striped(true)
        .sense(egui::Sense::click_and_drag())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink([false, false])
        .column(Column::remainder().at_least(80.0).clip(true))
        .column(Column::exact(size_width))
        .column(Column::exact(date_width));
    if std::mem::take(&mut pane.reveal)
        && let Some(i) = at
    {
        table = table.scroll_to_row(i, None);
    }
    table
        .header(row, |mut header| {
            for (by, label) in [
                (SortBy::Name, "Name"),
                (SortBy::Size, "Size"),
                (SortBy::Modified, "Changed"),
            ] {
                header.col(|ui| heading(ui, &mut sort, by, label));
            }
        })
        .body(|body| {
            body.rows(row, entries.len(), |mut row| {
                let i = row.index();
                let entry = entries[i];
                row.set_selected(at == Some(i));
                row.col(|ui| {
                    let selected = pane.selected.contains(&entry.name);
                    let icon = if selected { "✔" } else { entry_icon(entry) };
                    let color = match (selected, entry.hidden) {
                        (true, _) => marked,
                        (false, true) => ui.visuals().weak_text_color(),
                        (false, false) => ui.visuals().text_color(),
                    };
                    let name = icon_and_name(ui, icon, &entry.name, color);
                    let r = ui.add(egui::Label::new(name).selectable(false).truncate());
                    if entry.names > 1 {
                        r.on_hover_text(format!(
                            "This file has {} names: it is in other places too. \
                             Right-click to go to them.",
                            entry.names
                        ));
                    }
                });
                row.col(|ui| {
                    // The column that is not cut to its cell: what the list shows.
                    shown_rows = ui.clip_rect();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // A folder is as large as all that is under
                        // it, where the table of names knows it.
                        let under = match entry.is_folder() && !entry.link {
                            true => folder_sizes.get(&entry.file_name).copied(),
                            false => None,
                        };
                        let text = entry.size.or(under).map(size::human).unwrap_or_default();
                        let text = RichText::new(text).weak().font(list_font.clone());
                        let r = ui.add(egui::Label::new(text).selectable(false));
                        if under.is_some() {
                            r.on_hover_text(
                                "With all that is in it, as it was when the names of your \
                                 files were last read. F5 reads them again",
                            );
                        }
                    });
                });
                row.col(|ui| {
                    let text = entry.modified.map(when).unwrap_or_default();
                    let text = RichText::new(text).weak().font(list_font.clone());
                    ui.add(egui::Label::new(text).selectable(false));
                });
                let r = row.response();
                if let Some(mark) = mark {
                    mark_painter
                        .with_clip_rect(shown_rows)
                        .rect_filled(r.rect, 0.0, mark);
                }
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
                // Files are dropped into a ZIP archive as into a folder.
                let zip = archive::Format::of_name(&entry.name) == Some(archive::Format::Zip);
                if entry.is_folder() || (zip && entry.kind == ffss_core::Kind::File) {
                    asked.extend(drop_on(&r, &path, air.as_ref(), &mut drop_hint));
                }
                if r.middle_clicked() && entry.is_folder() {
                    asked.push(Action::GoInNewPane(path.clone()));
                }
                r.context_menu(|ui| {
                    // An archive opens as the folder it is, and still
                    // has a program of its own.
                    let archive = is_archive(entry);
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
                    }
                    item(ui, "Rename…", Cmd::Rename);
                    item(ui, "Move to the trash", Cmd::Trash);
                    item(ui, "Delete for good…", Cmd::Delete);
                    ui.separator();
                    item(ui, "Open with…", Cmd::OpenWith);
                    item(ui, "Properties…", Cmd::Properties);
                    ui.separator();
                    item(ui, "New folder…", Cmd::NewFolder);
                    item(ui, "New file…", Cmd::NewFile);
                    item(ui, "Pack into a ZIP archive…", Cmd::Pack);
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
    if let Some(path) = names_of {
        state.other_names(&path, ui.ctx().cumulative_frame_nr());
    }
    if let Some(i) = drag_from {
        // The selection goes along when the row is part of it, else the
        // row alone.
        let name = &entries[i].name;
        let paths = match pane.selected.contains(name) {
            true => (entries.iter())
                .filter(|e| pane.selected.contains(&e.name))
                .map(|e| e.path_in(&pane.dir))
                .collect(),
            false => vec![entries[i].path_in(&pane.dir)],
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
        let name = entries[i].name.clone();
        if held.shift {
            // From where the range starts, or from the cursor, to here.
            let from = (pane.anchor.as_deref())
                .and_then(|a| entries.iter().position(|e| e.name == a))
                .or(at)
                .unwrap_or(i);
            pane.anchor = Some(entries[from].name.clone());
            pane.selected = names(from.min(i)..=from.max(i));
        } else if held.command {
            if !pane.selected.remove(&name) {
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
        if !pane.selected.contains(&entries[i].name) {
            pane.selected.clear();
        }
        pane.cursor = Some(entries[i].name.clone());
        at = Some(i);
    }
    // What the panes go by that are locked to this one, and, of the one
    // last used, the ones that follow.
    let picked = at.map(|i| (entries[i].path_in(&pane.dir), entries[i].clone()));
    if active {
        state.active_dir = Some(pane.dir.clone());
        state.active_hidden = pane.hidden;
        state.active_archive = listing.archive.clone();
        state.picked = picked.clone();
        state.targets = match pane.selected.is_empty() {
            true => at
                .map(|i| entries[i].path_in(&pane.dir))
                .into_iter()
                .collect(),
            false => (entries.iter())
                .filter(|e| pane.selected.contains(&e.name))
                .map(|e| e.path_in(&pane.dir))
                .collect(),
        };
    }
    (state.sources).show(tile, &pane.dir, pane.hidden, picked, drawn);
    for action in asked {
        state.request(action);
    }
    if let Some(i) = enter {
        let entry = entries[i];
        let path = entry.path_in(&pane.dir);
        // Enter goes into an archive as into a folder.
        match entry.is_folder() || is_archive(entry) {
            true => pane.go(path),
            false => state.request(Action::Open(path)),
        }
    } else if let Some(path) = go_into {
        pane.go(path);
    } else if go_up {
        pane.go_up();
    }
}

/// Where the folder beside the list is drawn, and how it is marked.
struct Beside {
    way: Went,
    rect: egui::Rect,
    clip: egui::Rect,
    mark: Option<egui::Color32>,
}

/// The folder beside the list while two fingers slide it aside: the one
/// gone back or forward to, and as many of its names as fit. Painted, not
/// made of widgets: it is only a picture until the fingers lift.
fn peek(ui: &Ui, tile: TileId, pane: &FilesPane, state: &mut AppState, at: Beside) {
    let Beside {
        way,
        rect,
        clip,
        mark,
    } = at;
    let (dir, arrow, edge) = match way {
        Went::Back => (pane.back.last(), "⏴", rect.right()),
        Went::Forward => (pane.forward.last(), "⏵", rect.left()),
    };
    let Some(dir) = dir else { return };
    let painter = ui.painter().with_clip_rect(clip);
    let v = ui.visuals();
    painter.rect_filled(rect, 0.0, v.panel_fill);
    painter.vline(edge, rect.y_range(), v.widgets.noninteractive.bg_stroke);
    let row = row_height(ui);
    let left = rect.left() + 4.0;
    let name =
        (places::crumbs(dir).pop().map(|c| c.name)).unwrap_or_else(|| dir.display().to_string());
    painter.text(
        egui::pos2(left, rect.top() + row / 2.0),
        egui::Align2::LEFT_CENTER,
        format!("{arrow} {name}"),
        egui::TextStyle::Body.resolve(ui.style()),
        v.strong_text_color(),
    );
    let Folder::Ready(listing) = state.folder(dir) else {
        return;
    };
    let order = ordered(
        ui,
        egui::Id::unique(("files-peek", tile)),
        &listing,
        (pane.sort, pane.hidden, String::new()),
    );
    let font = fonts::list_font(ui.style());
    let mut y = rect.top() + row * 1.5;
    for entry in order.iter().map(|i| &listing.entries[*i]) {
        if y > rect.bottom() {
            break;
        }
        let color = match entry.hidden {
            true => v.weak_text_color(),
            false => v.text_color(),
        };
        if let Some(mark) = mark {
            let at = egui::Rect::from_x_y_ranges(rect.x_range(), y..=y + row);
            painter.rect_filled(at, 0.0, mark);
        }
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

/// Whether `entry` is a file that its name says is an archive, which
/// opens as a folder.
pub fn is_archive(entry: &Entry) -> bool {
    entry.kind == ffss_core::Kind::File && archive::Format::of_name(&entry.name).is_some()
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

fn row_height(ui: &Ui) -> f32 {
    let font = fonts::list_font(ui.style());
    ui.fonts_mut(|f| f.row_height(&font)) + 6.0
}

/// A column's heading: a click orders the list by it, a second one turns
/// the order round.
fn heading(ui: &mut Ui, sort: &mut Sort, by: SortBy, label: &str) {
    let on = sort.by == by;
    let text = match (on, sort.descending) {
        (true, false) => format!("{label} ⏶"),
        (true, true) => format!("{label} ⏷"),
        (false, _) => label.to_owned(),
    };
    let button = egui::Button::new(RichText::new(text).strong()).frame(false);
    let r = ui
        .add(button)
        .on_hover_text(format!("Order by {}", label.to_lowercase()));
    r.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Order by {label}"))
    });
    if r.clicked() {
        *sort = Sort {
            by,
            // Sizes and dates start with the largest and the newest.
            descending: match on {
                true => !sort.descending,
                false => by != SortBy::Name,
            },
        };
    }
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
    if button(ui, pane.dir.parent().is_some(), "⏶", "Up", up) {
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
        "List only the names that contain a text",
    );
    if shown.open {
        widgets::filter_box(ui, &mut pane.filter, 110.0, shown.focus || asked);
    }
}

/// An icon and a name as one text, with the name at the same place
/// whatever the icon is: the mark of a selected row is narrower than
/// the picture of a folder, and the name must not jump when a row is
/// selected.
fn icon_and_name(ui: &Ui, icon: &str, name: &str, color: egui::Color32) -> egui::text::LayoutJob {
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
