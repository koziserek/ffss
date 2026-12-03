//! Help > Report issue or idea…: a report written with the user, which
//! they send themselves.
//!
//! The window asks what kind of report it is, for a title and for what
//! happened, and adds what the user would otherwise have to look up: the
//! app's version and the system it runs on, and the note of the last
//! crash when there is one ([`crate::crash`]). It can take a picture of
//! the main window, on which the user marks what they mean by drawing
//! over it.
//!
//! Nothing is sent from here. "Open in browser" opens the page of a new
//! issue on GitHub, at the page of issues the app gives, with the title and the text
//! filled in, where the user reads it, signs in and sends it. A link
//! cannot carry a picture, so the picture goes onto the clipboard, and
//! the text says where to paste it. A text too long for a link goes onto
//! the clipboard too.
//!
//! An issue is public, and the window says so: the user's own files and
//! folders are not put in by the app, and the user sees all that is.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
// The clock of a browser where the app is a page, the system's elsewhere.
use web_time::{Duration, Instant};

use egui::{Color32, ColorImage, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2};

/// The longest link to a new issue that is opened. GitHub refuses one
/// that is much longer, and some browsers cut it.
const MAX_LINK: usize = 8000;
/// How long the window waits for its picture before it gives up.
const PICTURE_WAIT: Duration = Duration::from_secs(3);
/// The widest a picture is shown in the window, in points.
const PICTURE_WIDTH: f32 = 560.0;
/// The tallest a picture is shown in the window, in points.
const PICTURE_HEIGHT: f32 = 300.0;
/// How thick a mark on the picture is, in points as it is shown.
const MARK_WIDTH: f32 = 3.0;

/// What a report is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// Something that went wrong.
    #[default]
    Problem,
    /// Something the app could do.
    Idea,
}

impl Kind {
    /// What the text starts as, for the user to fill in.
    fn template(self) -> &'static str {
        match self {
            Kind::Problem => "What I did:\n\n\nWhat happened:\n\n\nWhat I expected:\n\n",
            Kind::Idea => "What I would like:\n\n\nWhat it is for:\n\n",
        }
    }

    /// The label GitHub gives such an issue in a new repository. It is
    /// only set when the one who sends it may set labels.
    fn label(self) -> &'static str {
        match self {
            Kind::Problem => "bug",
            Kind::Idea => "enhancement",
        }
    }
}

/// A picture of the main window, and the marks drawn on it.
struct Picture {
    image: Arc<ColorImage>,
    texture: Option<TextureHandle>,
    /// Each mark is a line through these points, in pixels of `image`.
    marks: Vec<Vec<Pos2>>,
    /// How wide it was last shown, in points.
    shown: f32,
}

impl Picture {
    /// The picture with its marks drawn into it, as it goes onto the
    /// clipboard. A mark is as thick on it as where it was drawn.
    fn marked(&self, color: Color32) -> ColorImage {
        let radius = MARK_WIDTH / 2.0 * self.image.size[0] as f32 / self.shown.max(1.0);
        self.marked_with(color, radius.max(1.0))
    }

    fn marked_with(&self, color: Color32, radius: f32) -> ColorImage {
        let mut image = (*self.image).clone();
        for mark in &self.marks {
            for pair in mark.windows(2) {
                line(&mut image, pair[0], pair[1], radius, color);
            }
            if let [one] = mark.as_slice() {
                line(&mut image, *one, *one, radius, color);
            }
        }
        image
    }
}

/// A picture that is to be asked for, or was and has not come yet.
struct Waiting {
    since: Instant,
    /// Where it comes, once it was asked for.
    image: Option<Arc<Mutex<Option<Arc<ColorImage>>>>>,
}

/// What the window did that the app is to tell the user about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Info(String),
    Error(String),
}

/// The Report issue or idea window.
#[derive(Default)]
pub struct ReportWindow {
    /// Whether it is open. It stays open, out of sight, while the
    /// picture of the main window is taken.
    pub open: bool,
    kind: Kind,
    title: String,
    text: String,
    add_system: bool,
    add_note: bool,
    /// The newest crash note, read when the window opens.
    note: Option<(PathBuf, String)>,
    picture: Option<Picture>,
    waiting: Option<Waiting>,
    /// The title is to take the keys: the window was just opened.
    focus_title: bool,
}

impl ReportWindow {
    /// Opens the window, or closes it when it is open.
    pub fn toggle(&mut self) {
        if self.open {
            self.open = false;
        } else {
            self.open_new();
        }
    }

    /// Opens the window. What was written before it was closed is kept.
    pub fn open_new(&mut self) {
        self.open = true;
        self.focus_title = true;
        if self.text.trim().is_empty() {
            self.text = self.kind.template().to_owned();
        }
        self.note = crate::crash::newest_note();
        if self.title.is_empty() {
            self.add_system = true;
            // The note goes in by itself when the last run stopped with
            // one: that is most likely what the report is about.
            let crashed = crate::crash::last().is_some_and(|l| l.note.is_some());
            self.add_note = crashed && self.note.is_some();
            if crashed && self.kind == Kind::Problem {
                self.title = "The app stopped by itself".to_owned();
            }
        }
    }

    /// Draws the window, when it is open. `issues` is the page of the
    /// app's issues on GitHub (`https://github.com/owner/repo/issues`).
    /// What it did that the user is to be told comes back.
    pub fn show(&mut self, ctx: &egui::Context, issues: &str) -> Option<Said> {
        if let Some(said) = self.take_picture(ctx) {
            return Some(said);
        }
        if !self.open || self.waiting.is_some() {
            return None;
        }
        let mut said = None;
        let mut open = true;
        egui::Window::new("Report issue or idea")
            .open(&mut open)
            .collapsible(false)
            .default_width(600.0)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(crate::widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                said = self.contents(ui, issues);
            });
        self.open &= open;
        said
    }

    fn contents(&mut self, ui: &mut egui::Ui, issues: &str) -> Option<Said> {
        let mut said = None;
        ui.horizontal(|ui| {
            let before = self.kind;
            ui.selectable_value(&mut self.kind, Kind::Problem, "A problem");
            ui.selectable_value(&mut self.kind, Kind::Idea, "An idea");
            // The other kind's text, untouched, gives way to this kind's.
            if before != self.kind && self.text.trim() == before.template().trim() {
                self.text = self.kind.template().to_owned();
            }
        });
        ui.add_space(4.0);
        let title = ui.add(
            egui::TextEdit::singleline(&mut self.title)
                .hint_text("Title: what it is about, in a few words")
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.focus_title) {
            title.request_focus();
        }
        egui::ScrollArea::vertical()
            .id_salt("report.text")
            .max_height(220.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.text)
                        .desired_rows(9)
                        .desired_width(f32::INFINITY),
                );
            });
        ui.add_space(4.0);
        ui.checkbox(&mut self.add_system, "Add the version and the system")
            .on_hover_text(system());
        if let Some((path, _)) = &self.note {
            ui.checkbox(&mut self.add_note, "Add the note of the last crash")
                .on_hover_text(path.display().to_string());
        }
        ui.add_space(4.0);
        said = said.or(self.picture_ui(ui));
        ui.add_space(4.0);
        ui.weak(
            "An issue is public: leave out the names of files and folders you would not \
             show, and passwords. Nothing is sent from here: the issue opens in your \
             browser, where you read it and send it.",
        );
        ui.separator();
        ui.horizontal(|ui| {
            let ready = !self.title.trim().is_empty();
            let send = ui
                .add_enabled(ready, egui::Button::new("Open in browser"))
                .on_disabled_hover_text("Give the report a title first");
            if send.clicked() {
                said = Some(self.send(ui.ctx(), issues));
            }
            if ui.button("Copy text").clicked() {
                ui.ctx().copy_text(self.body(false));
                said = Some(Said::Info(
                    "The text of the report is on the clipboard".into(),
                ));
            }
            if ui.button("Cancel").clicked() {
                self.open = false;
            }
        });
        said
    }

    /// The part of the window about the picture.
    fn picture_ui(&mut self, ui: &mut egui::Ui) -> Option<Said> {
        let mut said = None;
        let Some(picture) = &mut self.picture else {
            if ui.button("Take a picture of the window").clicked() {
                self.ask_picture(ui.ctx());
            }
            return None;
        };
        let texture = picture.texture.get_or_insert_with(|| {
            let image = (*picture.image).clone();
            ui.ctx()
                .load_texture("report.picture", image, egui::TextureOptions::LINEAR)
        });
        let [w, h] = picture.image.size;
        let width = shown_width(ui, picture.image.size);
        picture.shown = width;
        let size = Vec2::new(width, width * h as f32 / w.max(1) as f32);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
        ui.painter().rect_stroke(
            rect,
            0.0,
            ui.visuals().widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Outside,
        );
        // From a point on screen to a pixel of the picture, and back.
        let scale = w as f32 / rect.width();
        let to_image = |p: Pos2| ((p - rect.min) * scale).to_pos2();
        let to_screen = |p: Pos2| rect.min + p.to_vec2() / scale;
        if response.drag_started() || response.clicked() {
            picture.marks.push(Vec::new());
        }
        if (response.dragged() || response.clicked())
            && let Some(p) = response.interact_pointer_pos()
            && let Some(mark) = picture.marks.last_mut()
        {
            let p = to_image(rect.clamp(p));
            if mark.last() != Some(&p) {
                mark.push(p);
            }
        }
        let color = mark_color(ui);
        let stroke = Stroke::new(MARK_WIDTH, color);
        for mark in &picture.marks {
            let points: Vec<Pos2> = mark.iter().map(|&p| to_screen(p)).collect();
            match points.as_slice() {
                [one] => ui.painter().circle_filled(*one, MARK_WIDTH / 2.0, color),
                _ => ui.painter().line(points, stroke),
            };
        }
        ui.weak("Draw on the picture to mark what you mean.");
        ui.horizontal(|ui| {
            if ui.button("Copy picture").clicked() {
                if let Some(p) = &self.picture {
                    ui.ctx().copy_image(p.marked(mark_color(ui)));
                }
                said = Some(Said::Info("The picture is on the clipboard".into()));
            }
            let marked = self.picture.as_ref().is_some_and(|p| !p.marks.is_empty());
            if ui
                .add_enabled(marked, egui::Button::new("Clear marks"))
                .clicked()
                && let Some(p) = &mut self.picture
            {
                p.marks.clear();
            }
            if ui.button("Take it again").clicked() {
                self.ask_picture(ui.ctx());
            }
            if ui.button("Leave out the picture").clicked() {
                self.picture = None;
            }
        });
        said
    }

    /// Asks for a picture of the main window. The window is out of sight
    /// until it comes, so as not to be in it: the picture is asked for
    /// in the next frame, the first one drawn without the window.
    fn ask_picture(&mut self, ctx: &egui::Context) {
        self.waiting = Some(Waiting {
            since: Instant::now(),
            image: None,
        });
        ctx.request_repaint();
    }

    /// Takes the picture that was asked for once it is there.
    fn take_picture(&mut self, ctx: &egui::Context) -> Option<Said> {
        let waiting = self.waiting.as_mut()?;
        let Some(slot) = &waiting.image else {
            // This frame is drawn without the window: the picture is of it.
            let slot = Arc::new(Mutex::new(None));
            let to = slot.clone();
            let repaint = ctx.clone();
            ctx.send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |shot| {
                    *to.lock().unwrap_or_else(|e| e.into_inner()) = Some(shot);
                    repaint.request_repaint_of(egui::ViewportId::ROOT);
                })),
            );
            waiting.image = Some(slot);
            waiting.since = Instant::now();
            return None;
        };
        let image = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(image) = image {
            self.waiting = None;
            self.picture = Some(Picture {
                image,
                texture: None,
                marks: Vec::new(),
                shown: PICTURE_WIDTH,
            });
            return None;
        }
        if waiting.since.elapsed() > PICTURE_WAIT {
            self.waiting = None;
            return Some(Said::Error(
                "Could not take a picture of the window: the graphics card gave none. \
                 Take one with the system's own tool and paste it into the issue."
                    .into(),
            ));
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        None
    }

    /// Opens the new issue in the browser, and puts on the clipboard what
    /// a link cannot carry.
    fn send(&mut self, ctx: &egui::Context, issues: &str) -> Said {
        let has_picture = self.picture.is_some();
        let body = self.body(has_picture);
        let link = new_issue_link(issues, self.kind, self.title.trim(), &body);
        let (link, said) = match link {
            Some(link) => {
                if let Some(picture) = &self.picture {
                    ctx.copy_image(picture.marked(mark_color_of(ctx)));
                }
                let said = match has_picture {
                    true => {
                        "The issue is open in your browser. The picture is on the \
                             clipboard: paste it into the text there, then send it."
                    }
                    false => "The issue is open in your browser: read it there and send it.",
                };
                (link, said)
            }
            None => {
                // Too long for a link: the text goes by the clipboard,
                // and the picture is left for the user to copy after it.
                ctx.copy_text(self.body(false));
                let paste = "<!-- The text of the report is on the clipboard: paste it here. -->";
                let link = new_issue_link(issues, self.kind, self.title.trim(), paste)
                    .expect("a short text fits in a link");
                let said = match has_picture {
                    true => {
                        "The issue is open in your browser. The text was too long for \
                             the link and is on the clipboard: paste it there, then Copy \
                             picture and paste that too."
                    }
                    false => {
                        "The issue is open in your browser. The text was too long for \
                              the link and is on the clipboard: paste it there, then send it."
                    }
                };
                (link, said)
            }
        };
        ctx.open_url(egui::OpenUrl::new_tab(link));
        // The next report starts afresh.
        *self = ReportWindow {
            kind: self.kind,
            ..ReportWindow::default()
        };
        Said::Info(said.into())
    }

    /// The text of the issue. `picture` says where the picture is to be
    /// pasted.
    fn body(&self, picture: bool) -> String {
        let note = self.add_note.then_some(()).and(self.note.as_ref());
        let system = self.add_system.then(system);
        let mut body = compose(&self.text, system.as_deref(), note.map(|n| &n.1), picture);
        // A long note is cut to fit in a link, from its end: its first
        // lines say what happened and where.
        if let Some((path, text)) = note {
            let mut keep = text.len();
            while encoded_len(&body) > MAX_LINK - 600 && keep > 0 {
                keep = text[..keep].rfind('\n').unwrap_or(0);
                let cut = format!(
                    "{}\n… the rest is in {} on the machine it happened on.",
                    &text[..keep],
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                body = compose(&self.text, system.as_deref(), Some(&cut), picture);
            }
        }
        body
    }
}

/// How wide a picture of `size` pixels is shown in the window.
fn shown_width(ui: &egui::Ui, [w, h]: [usize; 2]) -> f32 {
    let aspect = w.max(1) as f32 / h.max(1) as f32;
    (ui.available_width().min(PICTURE_WIDTH)).min(PICTURE_HEIGHT * aspect)
}

/// The text of an issue, made of what the user wrote and what is added
/// to it.
fn compose(text: &str, system: Option<&str>, note: Option<&String>, picture: bool) -> String {
    let mut body = text.trim_end().to_owned();
    body.push_str("\n\n");
    if picture {
        body.push_str("<!-- The picture of the window is on the clipboard: paste it here. -->\n\n");
    }
    if system.is_some() || note.is_some() {
        body.push_str("---\n");
    }
    if let Some(system) = system {
        body.push_str(system);
        body.push_str("\n\n");
    }
    if let Some(note) = note {
        let fence = if note.contains("```") { "~~~~" } else { "```" };
        body.push_str("<details><summary>The note of the last crash</summary>\n\n");
        body.push_str(&format!(
            "{fence}\n{}\n{fence}\n\n</details>\n",
            note.trim_end()
        ));
    }
    body.trim_end().to_owned() + "\n"
}

/// The version of the app and what it runs on, as a report gives them.
pub fn system() -> String {
    let mut lines = vec![crate::app::version_line()];
    if cfg!(all(unix, not(target_os = "macos"))) {
        let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        let session = var("XDG_SESSION_TYPE");
        let desktop = var("XDG_CURRENT_DESKTOP");
        match (session, desktop) {
            (Some(s), Some(d)) => lines.push(format!("Desktop: {d} on {s}")),
            (Some(s), None) => lines.push(format!("Desktop: {s}")),
            (None, Some(d)) => lines.push(format!("Desktop: {d}")),
            (None, None) => {}
        }
        if var("FLATPAK_ID").is_some() {
            lines.push("Installed as a Flatpak".into());
        }
    }
    if let Some(graphics) = crate::crash::graphics() {
        lines.push(format!("Graphics: {graphics}"));
    }
    lines.join("  \n")
}

/// The link that opens a new issue with this title and text, or `None`
/// when it would be too long for a browser to open.
pub fn new_issue_link(issues: &str, kind: Kind, title: &str, body: &str) -> Option<String> {
    let link = format!(
        "{}/new?title={}&body={}&labels={}",
        issues.trim_end_matches('/'),
        encode(title),
        encode(body),
        kind.label()
    );
    (link.len() <= MAX_LINK).then_some(link)
}

/// `text` as it is written in a link: each byte that is not a letter, a
/// digit or one of `-._~` as `%` and two hex digits.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn encoded_len(text: &str) -> usize {
    text.bytes()
        .map(
            |b| match b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                true => 1,
                false => 3,
            },
        )
        .sum()
}

/// The colour marks are drawn in: the colour of errors, which stands out
/// on any picture of the app.
fn mark_color(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color
}

fn mark_color_of(ctx: &egui::Context) -> Color32 {
    ctx.global_style().visuals.error_fg_color
}

/// Draws a line of round ends from `a` to `b` into `image`.
fn line(image: &mut ColorImage, a: Pos2, b: Pos2, radius: f32, color: Color32) {
    let [w, h] = image.size;
    let steps = (a.distance(b) / (radius / 2.0).max(0.5)).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let c = a.lerp(b, i as f32 / steps as f32);
        let (x0, x1) = (
            (c.x - radius).floor().max(0.0) as usize,
            (c.x + radius).ceil() as usize,
        );
        let (y0, y1) = (
            (c.y - radius).floor().max(0.0) as usize,
            (c.y + radius).ceil() as usize,
        );
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                let d = Pos2::new(x as f32 + 0.5, y as f32 + 0.5).distance(c);
                if d <= radius {
                    image.pixels[y * w + x] = color;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_carries_the_title_and_the_text_written_for_a_link() {
        let link = new_issue_link(
            "https://github.com/anna/app/issues/",
            Kind::Problem,
            "Paste & go fails",
            "Line one\nZażółć 100%",
        )
        .unwrap();
        assert_eq!(
            link,
            "https://github.com/anna/app/issues/new?title=Paste%20%26%20go%20fails\
             &body=Line%20one%0AZa%C5%BC%C3%B3%C5%82%C4%87%20100%25&labels=bug"
        );
    }

    #[test]
    fn an_idea_is_labelled_as_one() {
        let link = new_issue_link("https://x/issues", Kind::Idea, "t", "b").unwrap();
        assert!(link.ends_with("&labels=enhancement"));
    }

    #[test]
    fn a_text_too_long_for_a_link_gives_none() {
        let long = "ą".repeat(MAX_LINK);
        assert_eq!(
            new_issue_link("https://x/issues", Kind::Problem, "t", &long),
            None
        );
    }

    #[test]
    fn the_counted_length_is_that_of_the_text_in_a_link() {
        for text in ["", "abc-._~", "a b\nc", "Zażółć & ~ %"] {
            assert_eq!(encoded_len(text), encode(text).len(), "{text}");
        }
    }

    #[test]
    fn the_text_says_where_the_picture_goes_and_adds_the_system_and_the_note() {
        let note = "panicked at x.rs:1\nbacktrace".to_owned();
        let body = compose(
            "What I did:\nthis\n\n",
            Some("app 1.0, linux x86_64"),
            Some(&note),
            true,
        );
        assert_eq!(
            body,
            "What I did:\nthis\n\n\
             <!-- The picture of the window is on the clipboard: paste it here. -->\n\n\
             ---\napp 1.0, linux x86_64\n\n\
             <details><summary>The note of the last crash</summary>\n\n\
             ```\npanicked at x.rs:1\nbacktrace\n```\n\n</details>\n"
        );
        assert_eq!(compose("Only this", None, None, false), "Only this\n");
    }

    #[test]
    fn a_long_note_is_cut_to_fit_in_a_link_and_says_where_the_rest_is() {
        let text: String = (0..2000)
            .map(|i| format!("frame {i} at somewhere.rs\n"))
            .collect();
        let report = ReportWindow {
            title: "Crash".into(),
            text: "It stopped".into(),
            add_note: true,
            note: Some((PathBuf::from("/c/crashes/2026-11-29.txt"), text)),
            ..ReportWindow::default()
        };
        let body = report.body(false);
        assert!(body.contains("frame 0 at somewhere.rs"));
        assert!(!body.contains("frame 1999 "));
        assert!(body.contains("the rest is in 2026-11-29.txt"));
        assert!(
            new_issue_link(
                "https://github.com/a/b/issues",
                Kind::Problem,
                "Crash",
                &body
            )
            .is_some()
        );
    }

    #[test]
    fn a_mark_is_drawn_into_the_picture() {
        let image = Arc::new(ColorImage::filled([20, 10], Color32::BLACK));
        let picture = Picture {
            image,
            texture: None,
            marks: vec![vec![Pos2::new(2.0, 5.0), Pos2::new(17.0, 5.0)]],
            shown: 20.0,
        };
        let marked = picture.marked_with(Color32::RED, 1.5);
        let at = |x: usize, y: usize| marked.pixels[y * 20 + x];
        assert_eq!(at(10, 5), Color32::RED);
        assert_eq!(at(2, 5), Color32::RED);
        assert_eq!(at(10, 0), Color32::BLACK);
        assert_eq!(at(19, 9), Color32::BLACK);
    }
}
