//! The History pane: every change to files made since ffss started, the
//! newest first, drawn as the tree it is. A change made after an undo
//! starts a branch of its own, and the line of each branch runs down
//! to the change it started from. The dot of the change the files are
//! at is filled in the accent colour, and a change that is undone has
//! a hollow one.
//!
//! A click picks a change, and the bar then says how many changes are
//! undone and done again on the way to it. "Go there", or a double
//! click, takes the files to it, one task after the other. The bar
//! also says how much room the kept files take: see `kept.rs` of the
//! core. Its checkbox has the history kept when ffss closes, for the
//! next time: see `journal.rs` of the core.

use egui::{Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use ffss_core::history::{History, Row, Step};
use ffss_core::size;
use ffss_ui::shell::Head;
use ffss_ui::theme;

use crate::state::{Action, AppState};

/// How wide the lane of one branch is drawn.
const LANE: f32 = 14.0;

pub fn ui(mut head: Head<'_>, state: &mut AppState) {
    let at = state.history.at();
    let picked = state.history_picked;
    let bar = head.bar();
    match picked {
        Some(to) if to != at => {
            let go = bar
                .button("Go there")
                .on_hover_text("Take the files to the change that is picked");
            if go.clicked() {
                state.request(Action::HistoryGo(to));
            }
            let (undone, redone) = state.history.way_to(to);
            bar.weak(way_words(undone, redone));
        }
        _ => {
            bar.add_enabled(false, egui::Button::new("Go there"))
                .on_disabled_hover_text("Click a change to pick it first");
        }
    }
    let kept: u64 = state.kept.iter().map(|usage| usage.bytes).sum();
    if kept > 0 {
        let room = bar
            .button(format!("Kept: {}", size::human(kept)))
            .on_hover_text(
                "The room that the files kept for undo take. Click to set how much they may take",
            );
        if room.clicked() {
            state.request(Action::AskKept);
        }
    }
    let mut keep = state.keep_history;
    let kept = bar
        .checkbox(&mut keep, "Keep when ffss closes")
        .on_hover_text(crate::KEEP_HINT);
    if kept.changed() {
        state.request(Action::ToggleKeepHistory);
    }
    let ui = &mut head.body();
    if state.history.steps().len() < 2 {
        ui.weak(match state.keep_history {
            true => "Each change to files is listed here once it is made, to go back to.",
            false => {
                "Each change to files is listed here once it is made, to go back to. \
                 The list starts empty each time ffss starts."
            }
        });
        return;
    }
    let rows = state.history.rows();
    let lanes = rows.iter().map(lanes_of).max().unwrap_or(1);
    let mut pick = None;
    let mut go = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The lines of the branches go from one line to the next.
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in &rows {
                let step = &state.history.steps()[row.step];
                let r = line(ui, &state.history, row, step, lanes, picked);
                if r.clicked() {
                    pick = Some(row.step);
                }
                if r.double_clicked() {
                    go = Some(row.step);
                }
            }
        });
    if pick.is_some() {
        state.history_picked = pick;
    }
    if let Some(to) = go {
        state.request(Action::HistoryGo(to));
    }
}

/// How many lanes a line of the tree has something in.
fn lanes_of(row: &Row) -> usize {
    let others = row.joins.iter().chain(&row.through).max();
    row.lane.max(others.copied().unwrap_or(0)) + 1
}

/// What the way to the picked change is, in words.
pub fn way_words(undone: usize, redone: usize) -> String {
    let changes = |n: usize| match n {
        1 => "1 change".to_owned(),
        n => format!("{n} changes"),
    };
    match (undone, redone) {
        (0, 0) => "Nothing on the way there can be undone or done again".to_owned(),
        (undone, 0) => format!("Undoes {}", changes(undone)),
        (0, redone) => format!("Does {} again", changes(redone)),
        (undone, redone) => format!("Undoes {} and does {redone} again", changes(undone)),
    }
}

/// What is said after the name of a change, about how it is.
fn mark(history: &History, id: usize, step: &Step) -> Option<&'static str> {
    if step.is_freed() {
        Some("its kept files were let go of")
    } else if step.is_final() {
        Some("cannot be undone")
    } else if step.is_lost() {
        Some("undone, cannot be done again")
    } else if step.is_undone() {
        Some("undone")
    } else if history.at() == id {
        Some("the files are here")
    } else {
        None
    }
}

/// One line of the tree: the lines of the branches, the dot of the
/// change, its name to click, when it was made and how it is.
fn line(
    ui: &mut Ui,
    history: &History,
    row: &Row,
    step: &Step,
    lanes: usize,
    picked: Option<usize>,
) -> egui::Response {
    let here = history.at() == row.step;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let high = ui.spacing().interact_size.y;
        let (rect, _) = ui.allocate_exact_size(vec2(lanes as f32 * LANE, high), Sense::hover());
        tree(ui, rect, row, step.is_undone(), here);
        let name = match step.parent {
            None => "Start, before any change".to_owned(),
            Some(_) => step.title.clone(),
        };
        let name = match step.is_undone() {
            true => RichText::new(name).weak(),
            false => RichText::new(name),
        };
        let on = picked == Some(row.step);
        let r = ui.add(egui::Button::selectable(on, name).truncate());
        if step.parent.is_some() {
            let when = chrono::DateTime::<chrono::Local>::from(step.when);
            ui.weak(when.format("%H:%M:%S").to_string());
        }
        if let Some(mark) = mark(history, row.step, step) {
            ui.weak(mark);
        }
        r
    })
    .inner
}

/// Draws the part of the tree that is beside one change.
fn tree(ui: &Ui, rect: Rect, row: &Row, undone: bool, here: bool) {
    let colors = theme::colors(ui.ctx());
    let weak = ui.visuals().weak_text_color();
    let stroke = Stroke::new(1.5, weak);
    let x = |lane: usize| rect.left() + LANE / 2.0 + lane as f32 * LANE;
    // A little over the edge, so that the lines of two lines meet.
    let (top, bottom, mid) = (rect.top() - 1.0, rect.bottom() + 1.0, rect.center().y);
    let paint = ui.painter();
    let seg = |from: Pos2, to: Pos2| paint.line_segment([from, to], stroke);
    for lane in &row.through {
        seg(pos2(x(*lane), top), pos2(x(*lane), bottom));
    }
    let dot = pos2(x(row.lane), mid);
    if row.above {
        seg(pos2(dot.x, top), dot);
    }
    if row.below {
        seg(dot, pos2(dot.x, bottom));
    }
    // A branch that started here comes down its lane and turns in.
    for lane in &row.joins {
        seg(pos2(x(*lane), top), pos2(x(*lane), mid));
        seg(pos2(x(*lane), mid), dot);
    }
    let fill = match (here, undone) {
        (true, _) => colors.accent,
        (false, true) => ui.visuals().panel_fill,
        (false, false) => ui.visuals().text_color(),
    };
    let edge = match (here, undone) {
        (false, true) => stroke,
        _ => Stroke::new(1.5, fill),
    };
    paint.circle(dot, 4.0, fill, edge);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_to_a_change_is_said_in_words() {
        assert_eq!(way_words(1, 0), "Undoes 1 change");
        assert_eq!(way_words(0, 2), "Does 2 changes again");
        assert_eq!(way_words(3, 1), "Undoes 3 changes and does 1 again");
        assert!(way_words(0, 0).starts_with("Nothing"));
    }
}
