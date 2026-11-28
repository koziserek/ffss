//! The grip a row of a list is moved by: drag it and the row goes where
//! the line shows, or focus it and press an arrow key.
//!
//! It is painted, not a glyph of a font, so it looks the same with
//! Terminus, which has few glyphs, and sits in the middle of its row at
//! every size.
//!
//! A list draws one [`grip`] at the start of each row and tells
//! [`Rows`] where the row ended up. After the last row [`Rows::moved`]
//! draws the line a dragged row would land on and says which row went
//! where, so the list itself decides how to carry the move out.

use egui::{CursorIcon, Id, Key, Rect, Response, Sense, Stroke, Ui, Vec2};

/// What a grip asks for this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    /// An arrow key: one place up or down.
    Step { up: bool },
    /// It is held, and the row follows the pointer.
    Held,
    /// It was let go of.
    Dropped,
}

/// The rows of one list this frame, and the grip that is in use.
#[derive(Default)]
pub struct Rows {
    rows: Vec<Rect>,
    asks: Option<(usize, Asks)>,
}

impl Rows {
    /// Draws the grip of the next row. `name` is what the row is called,
    /// for the hint and for a screen reader. Call it first in the row,
    /// and [`Rows::row`] when the row is drawn.
    pub fn grip(&mut self, ui: &mut Ui, id: Id, name: &str) -> Response {
        let at = self.rows.len();
        let label = format!("Move {name}");
        let r = grip(ui, id, &label);
        if r.has_focus() {
            for (key, up) in [(Key::ArrowUp, true), (Key::ArrowDown, false)] {
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    self.asks = Some((at, Asks::Step { up }));
                }
            }
        }
        if r.drag_stopped() {
            self.asks = Some((at, Asks::Dropped));
        } else if r.dragged() {
            self.asks = Some((at, Asks::Held));
        }
        r
    }

    /// Where the row whose grip was drawn last ended up.
    pub fn row(&mut self, rect: Rect) {
        self.rows.push(rect);
    }

    /// Draws the line a held row would land on. Says which row goes to
    /// which place, both counted from 0, once a row is let go of or an
    /// arrow key moved it.
    pub fn moved(self, ui: &Ui) -> Option<(usize, usize)> {
        let (from, asks) = self.asks?;
        let last = self.rows.len().checked_sub(1)?;
        if let Asks::Step { up } = asks {
            let to = if up { from.checked_sub(1)? } else { from + 1 };
            return (to <= last).then_some((from, to));
        }
        let pointer = ui.ctx().pointer_interact_pos()?;
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        // The gap the pointer is nearest to: before row 0, between two
        // rows, or after the last one.
        let gap = self
            .rows
            .iter()
            .filter(|r| r.center().y < pointer.y)
            .count();
        let to = if gap > from { gap - 1 } else { gap };
        // As wide as the list, not as the row's own text.
        let across = |r: Rect| Rect::from_x_y_ranges(ui.max_rect().x_range(), r.y_range());
        let held = across(self.rows[from]);
        let visuals = ui.visuals();
        ui.painter()
            .rect_filled(held, 2.0, visuals.selection.bg_fill.gamma_multiply(0.35));
        if to == from {
            return None;
        }
        if asks == Asks::Dropped {
            return Some((from, to));
        }
        let y = match self.rows.get(gap) {
            Some(below) if gap > 0 => (self.rows[gap - 1].bottom() + below.top()) / 2.0,
            Some(first) => first.top(),
            None => self.rows[last].bottom(),
        };
        ui.painter().hline(
            held.x_range(),
            y,
            Stroke::new(2.0, visuals.selection.stroke.color),
        );
        None
    }
}

/// One grip, as wide as a small button and as high as a row.
fn grip(ui: &mut Ui, id: Id, label: &str) -> Response {
    let height = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, height), Sense::hover());
    let r = ui.interact(rect, id, Sense::click_and_drag());
    // The arrow keys move the row, not the focus to the next widget.
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let active = r.hovered() || r.dragged() || r.has_focus();
        let visuals = ui.visuals();
        let color = if active {
            visuals.strong_text_color()
        } else {
            visuals.weak_text_color()
        };
        if r.has_focus() {
            ui.painter().rect_stroke(
                rect,
                2.0,
                visuals.selection.stroke,
                egui::StrokeKind::Inside,
            );
        }
        paint(ui.painter(), rect, color);
    }
    if r.dragged() {
        r
    } else {
        r.on_hover_cursor(CursorIcon::Grab).on_hover_text(format!(
            "{label}: drag it, or focus it and press the up or down arrow key"
        ))
    }
}

/// Paints the grip in the middle of `rect`: two columns of three dots,
/// the mark most lists use for "drag me".
fn paint(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let c = rect.center();
    for dx in [-2.5, 2.5] {
        for dy in [-5.0, 0.0, 5.0] {
            painter.circle_filled(c + Vec2::new(dx, dy), 1.25, color);
        }
    }
}
