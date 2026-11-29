//! Small things several panes and windows draw the same way.

use egui::Ui;

/// Where the top middle of a dialog goes when it first opens: under the
/// menu bar, in the middle of the window. From there it can be dragged.
pub fn dialog_pos(ctx: &egui::Context) -> egui::Pos2 {
    let screen = ctx.content_rect();
    egui::pos2(screen.center().x, screen.top() + 96.0)
}

/// How wide the end of a text is that fades out for want of room.
const FADE: f32 = 24.0;

/// One line of text in `room` at most. A text that is longer fades out at
/// its end and is shown whole when the pointer rests on it.
pub fn fading_label(ui: &mut Ui, text: &str, color: egui::Color32, room: f32) -> egui::Response {
    let font = egui::FontSelection::Default.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size = galley.size();
    let cut = size.x > room.max(FADE);
    let width = if cut { room.max(FADE) } else { size.x };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, size.y), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.galley(rect.min, galley, color);
        if cut {
            // The panel's own colour laid over the end, from nothing to all.
            let over = ui.visuals().panel_fill;
            let left = rect.right() - FADE;
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(egui::pos2(left, rect.top()), egui::Color32::TRANSPARENT);
            mesh.colored_vertex(egui::pos2(left, rect.bottom()), egui::Color32::TRANSPARENT);
            mesh.colored_vertex(rect.right_top(), over);
            mesh.colored_vertex(rect.right_bottom(), over);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            painter.add(mesh);
        }
    }
    match cut {
        true => response.on_hover_text(text),
        false => response,
    }
}

/// Whether a list's filter box is shown, and whether it has just come up
/// and so takes the keyboard.
pub struct FilterShown {
    pub open: bool,
    pub focus: bool,
}

/// The 🔍 that brings up a list's filter box and puts it away again,
/// clearing the text. The box stays for as long as it holds text; `id`
/// remembers that an empty one was asked for.
pub fn filter_toggle(ui: &mut Ui, id: egui::Id, filter: &mut String, hint: &str) -> FilterShown {
    let was_open = !filter.is_empty() || ui.data(|d| d.get_temp(id).unwrap_or(false));
    let mut open = was_open;
    if ui
        .selectable_label(open, "🔍")
        .on_hover_text(hint)
        .clicked()
    {
        open = !open;
        if !open {
            filter.clear();
        }
    }
    ui.data_mut(|d| d.insert_temp(id, open));
    FilterShown {
        open,
        focus: open && !was_open,
    }
}

/// The box a list's filter text is typed into.
pub fn filter_box(ui: &mut Ui, filter: &mut String, width: f32, focus: bool) -> egui::Response {
    let r = ui.add(
        egui::TextEdit::singleline(filter)
            .hint_text("Filter…")
            .desired_width(width),
    );
    if focus {
        r.request_focus();
    }
    r
}

/// A menu entry with the keys that do the same beside it. Returns
/// whether it was clicked.
pub fn menu_item<'a>(ui: &mut Ui, label: impl egui::IntoAtoms<'a>, keys: String) -> bool {
    ui.add(egui::Button::new(label).shortcut_text(keys))
        .clicked()
}

/// A tick in a menu with the keys that do the same beside it. Returns
/// whether it was clicked.
pub fn menu_tick(ui: &mut Ui, on: bool, label: &str, keys: String) -> bool {
    use egui::IntoAtoms as _;
    let mut on = on;
    let mut atoms = label.into_atoms();
    if !keys.is_empty() {
        atoms.push_right(egui::Atom::grow());
        atoms.push_right(egui::RichText::new(keys).weak());
    }
    ui.add(egui::Checkbox::new(&mut on, atoms)).changed()
}
