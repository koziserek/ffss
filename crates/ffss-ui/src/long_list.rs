//! A list in a menu that can be longer than the window: the sources of a
//! project, the tables of a database, the columns of a table.
//!
//! A menu is as tall as what is in it, and what goes past the edge of the
//! window cannot be reached. So a list that grows with the project goes
//! through here: it is never taller than [`MAX_HEIGHT`], scrolls past
//! that, and from [`FIND_FROM`] entries on has a Find box over it that
//! narrows it to the names holding what is typed. Only the rows in sight
//! are drawn, so a database of thousands of tables costs no more than one
//! of twenty.
//!
//! A menu closes on any click inside it unless it is told otherwise, and
//! that would close it on a click into the Find box or on the scroll bar.
//! So the menu that holds such a list is made with [`menu`], [`submenu`]
//! or [`STAYS`], and what is picked in it closes it with `ui.close()`;
//! [`pick`] does so itself.

use egui::containers::menu::{MenuButton, MenuConfig, SubMenuButton};
use egui::{InnerResponse, PopupCloseBehavior, RichText, TextStyle, Ui, UiBuilder, vec2};

/// The tallest a list gets before it scrolls.
pub const MAX_HEIGHT: f32 = 320.0;

/// A list of this many entries or more has a Find box.
pub const FIND_FROM: usize = 12;

/// The widest a list makes its menu for the sake of a long name.
const MAX_WIDTH: f32 = 480.0;

/// What a menu with a long list in it does on a click: it stays open
/// unless the click is outside it.
pub const STAYS: PopupCloseBehavior = PopupCloseBehavior::CloseOnClickOutside;

fn stays() -> MenuConfig {
    MenuConfig::new().close_behavior(STAYS)
}

/// As `Ui::menu_button`, for a menu that holds a long list: a click into
/// its Find box or on its scroll bar leaves it open. What is picked in
/// it has to close it.
pub fn menu<'a, R>(
    ui: &mut Ui,
    label: impl egui::IntoAtoms<'a>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    let (response, inner) = MenuButton::new(label).config(stays()).ui(ui, contents);
    InnerResponse::new(inner.map(|i| i.inner), response)
}

/// As [`menu`], for a menu inside another menu.
pub fn submenu<'a, R>(
    ui: &mut Ui,
    label: impl egui::IntoAtoms<'a>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    let (response, inner) = SubMenuButton::new(label).config(stays()).ui(ui, contents);
    InnerResponse::new(inner.map(|i| i.inner), response)
}

/// What a list keeps while its menu is open.
#[derive(Clone, Default)]
struct Kept {
    /// What is typed in the Find box.
    find: String,
    /// The frame the list was last drawn in: a gap means the menu was
    /// closed and is open again.
    seen: u64,
    /// The Find box is still to get the keyboard: the menu has just
    /// opened.
    focus: bool,
}

/// The entries of `names` as buttons; the one clicked, which also closes
/// the menu. Enter in the Find box picks the first that is left.
pub fn pick<S: AsRef<str>>(ui: &mut Ui, salt: impl egui::AsIdSalt, names: &[S]) -> Option<usize> {
    let mut picked = None;
    let entered = list(ui, salt, names, |ui, i| {
        if ui.button(names[i].as_ref()).clicked() {
            picked = Some(i);
        }
    });
    let picked = picked.or(entered);
    if picked.is_some() {
        ui.close();
    }
    picked
}

/// A row for each entry of `names`, drawn by `row`, which gets the place
/// of the entry in `names`: for rows that are more than a button, such as
/// one with a hint or a menu of its own. A row that picks something
/// closes the menu itself.
pub fn rows<S: AsRef<str>>(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    names: &[S],
    row: impl FnMut(&mut Ui, usize),
) {
    list(ui, salt, names, row);
}

/// Draws the list. Gives the first entry that is left when Enter is
/// pressed in the Find box.
fn list<S: AsRef<str>>(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    names: &[S],
    mut row: impl FnMut(&mut Ui, usize),
) -> Option<usize> {
    if names.is_empty() {
        return None;
    }
    let id = ui.scope_id().with("long-list").with(salt);
    let frame = ui.ctx().cumulative_frame_nr();
    let mut kept: Kept = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    // A menu that opens again starts with the whole list.
    let opened = kept.seen + 1 < frame;
    if opened {
        kept.find.clear();
        kept.focus = true;
    }
    kept.seen = frame;

    // The menu is as wide as its longest name from the start, so it does
    // not change its width as longer names scroll into sight.
    let longest = names
        .iter()
        .map(|n| n.as_ref())
        .max_by_key(|n| n.chars().count())
        .unwrap_or_default();
    let font = TextStyle::Button.resolve(ui.style());
    let text_width = ui
        .painter()
        .layout_no_wrap(longest.to_owned(), font, ui.visuals().text_color())
        .size()
        .x;
    let padding = ui.spacing().button_padding;
    // Room for the arrow of a row that opens a menu, and the scroll bar.
    let extra = ui.spacing().icon_width + ui.spacing().scroll.bar_width + 4.0 * padding.x;
    let width = (text_width + extra).min(MAX_WIDTH);
    ui.set_min_width(width);

    let finds = names.len() >= FIND_FROM;
    let mut entered = false;
    if finds {
        let hint = format!("Find among {}", names.len());
        let r = ui
            .add(
                egui::TextEdit::singleline(&mut kept.find)
                    .hint_text(hint)
                    .desired_width(width),
            )
            .accessible_name("Find in list")
            .on_hover_text("Type a part of a name to shorten the list. Enter picks the first.");
        // A menu is laid out once out of sight before it shows, and
        // nothing can have the keyboard then.
        if kept.focus && !ui.is_sizing_pass() {
            r.request_focus();
            kept.focus = false;
        }
        entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // The click that opens a menu inside a menu takes the keyboard
        // from the box again. What is typed with the pointer on this
        // menu, and the keyboard nowhere, is meant for the box all the
        // same.
        let here = (ui.ctx().pointer_hover_pos())
            .and_then(|at| ui.ctx().layer_id_at(at))
            .is_some_and(|layer| layer == ui.layer_id());
        if here && ui.memory(|m| m.focused().is_none()) {
            let typed: String = ui.input(|i| {
                let text = i.events.iter().filter_map(|e| match e {
                    egui::Event::Text(t) => Some(t.as_str()),
                    _ => None,
                });
                text.collect()
            });
            if !typed.is_empty() {
                kept.find.push_str(&typed);
                r.request_focus();
                // The rest is typed after it, not before.
                let end = egui::text::CCursor::new(kept.find.chars().count());
                let mut state = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
                let range = egui::text::CCursorRange::one(end);
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), r.id);
            }
        }
    }
    let needle = kept.find.trim().to_lowercase();
    let left: Vec<usize> = (0..names.len())
        .filter(|i| needle.is_empty() || names[*i].as_ref().to_lowercase().contains(&needle))
        .collect();

    // As wide as the menu is so far, and no wider: a scroll area takes all
    // the room it is offered, which in a menu is most of the window.
    let across = ui.min_rect().width().max(width);
    let height = (ui.text_style_height(&TextStyle::Button) + 2.0 * padding.y)
        .max(ui.spacing().interact_size.y);
    // A list with a Find box keeps its height while it is narrowed. A
    // menu that shrank would move, and the next click would miss it.
    let gap = ui.spacing().item_spacing.y;
    let whole = (names.len() as f32 * (height + gap) - gap).min(MAX_HEIGHT);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(whole)
        .auto_shrink([true, !finds])
        .show_rows(ui, height, left.len(), |ui, range| {
            for at in range {
                let i = left[at];
                // Every row is exactly as high as the scroll area counts
                // it, whatever is drawn in it.
                let (rect, _) = ui.allocate_exact_size(vec2(across, height), egui::Sense::hover());
                let layout = egui::Layout::top_down_justified(egui::Align::Min);
                let mut at_row =
                    ui.new_child(UiBuilder::new().id_salt(i).max_rect(rect).layout(layout));
                row(&mut at_row, i);
            }
        });
    if finds {
        let says = match left.len() {
            0 => format!("No name holds \"{}\"", kept.find.trim()),
            n if n == names.len() => format!("{n} in all"),
            n => format!("{n} of {}", names.len()),
        };
        ui.label(RichText::new(says).small().weak());
    }
    ui.data_mut(|d| d.insert_temp(id, kept));
    entered.then(|| left.first().copied()).flatten()
}
