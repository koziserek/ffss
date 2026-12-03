//! What a Preview pane shows of a text that is more than its letters:
//! code in the colours of its language with its lines numbered
//! ([`text`]), a Markdown file as the page it describes ([`page`]), and
//! an XML file as a tree whose elements fold ([`tree`]).
//!
//! `ffss-core` has read the file by then (`preview::Look`); this only
//! draws. Every colour comes from the theme: the parts of code have
//! slots of their own there (`theme::CodeColors`).
//!
//! A page has links. One to another file is followed in the pane
//! itself: [`Browse`] keeps the way that was gone, so that there is a
//! way back, and it ends when the cursor of the Files pane moves on.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::text::LayoutJob;
use egui::{Color32, FontId, RichText, TextFormat, TextStyle, Ui};
use egui_tiles::TileId;
use ffss_core::preview::code::{Code, Token};
use ffss_core::preview::markdown::{self, Block, Inline, Page, Target};
use ffss_core::preview::xml::{Kind, Tree};
use ffss_core::preview::{Picture, Preview};
use ffss_ui::fonts;
use ffss_ui::theme::{self, CodeColors};

use crate::state::{AppState, Shown};

/// The colour of a part of code.
fn colour(token: Token, code: &CodeColors, plain: Color32) -> Color32 {
    match token {
        Token::Plain => plain,
        Token::Comment => code.comment,
        Token::Keyword => code.keyword,
        Token::String => code.string,
        Token::Number => code.number,
        Token::Type => code.kind,
        Token::Function => code.function,
        Token::Tag => code.tag,
        Token::Attribute => code.attribute,
    }
}

/// Adds the bytes `from..to` of `text` to `job`, each part in the colour
/// of what `code` says it is. `lead` is the room before the first part.
fn coloured(
    job: &mut LayoutJob,
    text: &str,
    (from, to): (usize, usize),
    code: Option<&Code>,
    font: &FontId,
    (colors, plain): (&CodeColors, Color32),
    lead: f32,
) {
    let mut lead = lead;
    let mut put = |job: &mut LayoutJob, part: &str, color: Color32| {
        if !part.is_empty() {
            job.append(part, lead, TextFormat::simple(font.clone(), color));
            lead = 0.0;
        }
    };
    let mut at = from;
    for (start, span) in code.into_iter().flat_map(|code| code.within(from, to)) {
        let (start, end) = (start.max(from), (span.end as usize).min(to));
        // A span never ends inside a character, but a text that changed
        // under its spans must not stop the window.
        let Some(part) = text.get(start..end) else {
            break;
        };
        put(job, part, colour(span.token, colors, plain));
        at = end;
    }
    if let Some(rest) = text.get(at..to) {
        put(job, rest, plain);
    }
    if job.text.is_empty() {
        // A row keeps its height.
        job.append(" ", lead, TextFormat::simple(font.clone(), plain));
    }
}

/// Where the lines of a text start, and how many characters the longest
/// has.
struct Lines {
    /// The reading of the text they are of (`preview::next_id`).
    of: u64,
    starts: Vec<u32>,
    widest: usize,
}

/// The lines of `text`, worked out once for a text that a pane shows.
fn lines(ui: &Ui, id: egui::Id, of: u64, text: &str) -> Arc<Lines> {
    if let Some(kept) = ui.data(|d| d.get_temp::<Arc<Lines>>(id))
        && kept.of == of
    {
        return kept;
    }
    let mut starts = vec![0];
    starts.extend(
        (text.match_indices('\n'))
            .map(|(at, _)| at as u32 + 1)
            .filter(|at| (*at as usize) < text.len()),
    );
    let widest = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    let lines = Arc::new(Lines { of, starts, widest });
    ui.data_mut(|d| d.insert_temp(id, lines.clone()));
    lines
}

/// A text with its lines numbered, each part in the colour of what
/// `code` says it is. Only the lines on screen are laid out, so a long
/// file costs no more than a short one. `read` is the number of the
/// reading of the text.
pub fn text(ui: &mut Ui, own: TileId, read: u64, text: &str, code: Option<&Code>) {
    let lines = lines(ui, egui::Id::unique(("preview-lines", own)), read, text);
    let font = TextStyle::Monospace.resolve(ui.style());
    let (row, wide) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let colors = theme::colors(ui.ctx());
    let plain = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let digits = lines.starts.len().to_string().len();
    let gutter = (digits + 2) as f32 * wide;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both()
            .id_salt("preview-text")
            .auto_shrink([false, false])
            .show_rows(ui, row, lines.starts.len(), |ui, shown| {
                // As wide as the longest line, whichever lines show: the
                // bar below must not change as the text is scrolled.
                ui.set_min_width(gutter + (lines.widest + 1) as f32 * wide);
                for n in shown {
                    let from = lines.starts[n] as usize;
                    let to = (lines.starts.get(n + 1)).map_or(text.len(), |next| *next as usize);
                    let to = from + text[from..to].trim_end_matches(['\n', '\r']).len();
                    let mut job = LayoutJob::default();
                    let ink = (&colors.code, plain);
                    coloured(&mut job, text, (from, to), code, &font, ink, gutter);
                    let line = ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                    // The number is painted, not text: what is selected
                    // and copied is the file's own.
                    ui.painter().text(
                        egui::pos2(line.rect.left() + gutter - 2.0 * wide, line.rect.top()),
                        egui::Align2::RIGHT_TOP,
                        n + 1,
                        font.clone(),
                        weak,
                    );
                }
            });
    });
}

/// The way a Preview pane went by the links of pages, from the file the
/// cursor is on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Browse {
    /// The files it showed, the one the cursor is on first.
    trail: Vec<PathBuf>,
    /// Which of them it shows.
    at: usize,
    /// The heading to bring into view when the page is drawn.
    jump: Option<String>,
}

impl Browse {
    fn id(own: TileId) -> egui::Id {
        egui::Id::unique(("preview-browse", own))
    }

    /// The way the pane of `own` went from the file at `from`. It
    /// starts anew when the cursor is on another file.
    pub fn of(ui: &Ui, own: TileId, from: &Path) -> Browse {
        match ui.data(|d| d.get_temp::<Browse>(Browse::id(own))) {
            Some(browse) if browse.trail.first().is_some_and(|first| first == from) => browse,
            _ => Browse {
                trail: vec![from.to_owned()],
                at: 0,
                jump: None,
            },
        }
    }

    pub fn keep(&self, ui: &Ui, own: TileId) {
        ui.data_mut(|d| d.insert_temp(Browse::id(own), self.clone()));
    }

    /// The file the pane shows.
    pub fn shown(&self) -> &Path {
        &self.trail[self.at]
    }

    /// The file the cursor is on, when the pane shows another.
    pub fn left(&self) -> Option<&Path> {
        (self.shown() != self.trail[0]).then(|| self.trail[0].as_path())
    }

    /// The file before the one shown, and the one after it.
    pub fn back(&self) -> Option<&Path> {
        let before = self.at.checked_sub(1)?;
        Some(&self.trail[before])
    }

    pub fn forward(&self) -> Option<&Path> {
        self.trail.get(self.at + 1).map(PathBuf::as_path)
    }

    pub fn go_back(&mut self) {
        self.at = self.at.saturating_sub(1);
        self.jump = None;
    }

    pub fn go_forward(&mut self) {
        self.at = (self.at + 1).min(self.trail.len() - 1);
        self.jump = None;
    }

    /// The heading to bring into view, which is asked for once.
    pub fn take_jump(&mut self) -> Option<String> {
        self.jump.take()
    }

    /// Brings the heading `anchor` of the page that shows into view.
    pub fn jump_to(&mut self, anchor: String) {
        self.jump = Some(anchor);
    }

    /// Follows a link to the file at `path`, and to the heading
    /// `anchor` in it.
    pub fn follow(&mut self, path: PathBuf, anchor: Option<String>) {
        if path != self.shown() {
            self.trail.truncate(self.at + 1);
            self.trail.push(path);
            self.at += 1;
        }
        self.jump = anchor;
    }
}

/// The pictures of the page a pane shows, as the graphics card has
/// them.
#[derive(Default)]
struct Pictures {
    /// The reading of the page they are of.
    of: u64,
    /// Each with the reading of the picture it was made of.
    all: HashMap<PathBuf, (u64, egui::TextureHandle)>,
}

/// A page while it is drawn.
struct Drawing<'a> {
    own: TileId,
    /// The file the page is.
    file: &'a Path,
    state: &'a mut AppState,
    colors: Arc<theme::Colors>,
    pictures: Arc<Mutex<Pictures>>,
    /// The heading to bring into view, until it was.
    jump: Option<&'a str>,
    /// Where the link leads that was clicked.
    asked: Option<Target>,
    /// A number for each block that is drawn, to tell the ones that
    /// scroll apart: the same for a block in every frame.
    count: usize,
}

/// How much larger than the text a heading of each level is.
const HEADINGS: [f32; 6] = [1.7, 1.4, 1.2, 1.1, 1.0, 1.0];

/// A Markdown file as the page it describes. `jump` is the heading to
/// bring into view, and `read` the number of the reading of the file.
/// Says where a link leads that was clicked.
pub fn page(
    ui: &mut Ui,
    own: TileId,
    read: u64,
    file: &Path,
    page: &Page,
    state: &mut AppState,
    jump: Option<&str>,
) -> Option<Target> {
    let id = egui::Id::unique(("preview-page-pictures", own));
    let pictures = ui.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Pictures>>>(id)
            .clone()
    });
    {
        let mut pictures = pictures.lock().expect("no panic while it is held");
        if pictures.of != read {
            *pictures = Pictures {
                of: read,
                all: HashMap::new(),
            };
        }
    }
    let mut drawing = Drawing {
        own,
        file,
        state,
        colors: theme::colors(ui.ctx()),
        pictures,
        jump,
        asked: None,
        count: 0,
    };
    let id = egui::Id::unique(("preview-page-heights", own));
    let heights = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Heights>>>(id).clone());
    let mut heights = heights.lock().expect("no panic while it is held");
    egui::ScrollArea::vertical()
        // Each file is scrolled on its own: the way back leads to where
        // the page was left.
        .id_salt(("preview-page", file))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let width = ui.available_width();
            if heights.of != read || (heights.width - width).abs() > 0.5 {
                *heights = Heights {
                    of: read,
                    width,
                    all: vec![None; page.blocks.len()],
                };
            }
            let gap = ui.spacing().item_spacing.y;
            for (n, block) in page.blocks.iter().enumerate() {
                if n > 0 {
                    ui.add_space(BETWEEN);
                }
                let top = ui.cursor().top();
                let wanted =
                    matches!(block, Block::Heading { anchor, .. } if jump == Some(anchor.as_str()));
                // A block that is not on screen takes its room and is
                // not drawn: a long page costs what shows of it.
                if let Some(height) = heights.all[n]
                    && !wanted
                {
                    let size = egui::vec2(width, (height - gap).max(0.0));
                    let rect = egui::Rect::from_min_size(egui::pos2(ui.cursor().left(), top), size);
                    if !ui.is_rect_visible(rect) {
                        ui.allocate_rect(rect, egui::Sense::hover());
                        drawing.keep_pictures(block);
                        continue;
                    }
                }
                drawing.count = n << 12;
                drawing.block(ui, block);
                heights.all[n] = Some(ui.cursor().top() - top);
            }
            ui.add_space(12.0);
        });
    drawing.asked
}

/// How high the blocks of the page a pane shows were drawn, for the
/// width they were drawn at.
#[derive(Default)]
struct Heights {
    /// The reading of the page they are of.
    of: u64,
    width: f32,
    /// None for a block that was not drawn yet.
    all: Vec<Option<f32>>,
}

/// The room between two blocks of a page.
const BETWEEN: f32 = 8.0;

impl Drawing<'_> {
    /// Asks for the pictures of a block that is not drawn: a picture
    /// that nothing asks for is let go, and the page would change its
    /// height when it is read again.
    fn keep_pictures(&mut self, block: &Block) {
        let pieces = |drawing: &mut Self, pieces: &[Inline]| {
            for piece in pieces {
                if let Inline::Image { source, .. } = piece
                    && let Target::File { path, .. } = markdown::target(drawing.file, source)
                {
                    drawing.state.preview_of(&path);
                }
            }
        };
        match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => pieces(self, text),
            Block::Quote(blocks) => blocks.iter().for_each(|block| self.keep_pictures(block)),
            Block::List { items, .. } => {
                for block in items.iter().flat_map(|item| &item.blocks) {
                    self.keep_pictures(block);
                }
            }
            Block::Table { head, rows, .. } => {
                for cell in head.iter().chain(rows.iter().flatten()) {
                    pieces(self, cell);
                }
            }
            Block::Code { .. } | Block::Rule => {}
        }
    }

    fn blocks(&mut self, ui: &mut Ui, blocks: &[Block]) {
        for (n, block) in blocks.iter().enumerate() {
            if n > 0 {
                ui.add_space(BETWEEN);
            }
            self.count += 1;
            self.block(ui, block);
        }
    }

    fn block(&mut self, ui: &mut Ui, block: &Block) {
        match block {
            Block::Heading {
                level,
                text,
                anchor,
            } => {
                let body = TextStyle::Body.resolve(ui.style()).size;
                let larger = HEADINGS[usize::from(level.clamp(&1, &6) - 1)];
                let size = fonts::nearest_size(ui.ctx(), body * larger);
                if *level <= 2 {
                    ui.add_space(4.0);
                }
                let top = ui.cursor().top();
                self.line(ui, text, Some(size));
                if *level <= 2 {
                    ui.separator();
                }
                if self.jump == Some(anchor.as_str()) {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(ui.max_rect().left(), top),
                        egui::vec2(1.0, ui.clip_rect().height()),
                    );
                    ui.scroll_to_rect(rect, Some(egui::Align::TOP));
                }
            }
            Block::Paragraph(text) => self.line(ui, text, None),
            Block::Code { text, code } => self.code(ui, text, code.as_ref()),
            Block::Quote(blocks) => {
                let frame = egui::Frame::new().inner_margin(egui::Margin {
                    left: 14,
                    ..Default::default()
                });
                let drawn = frame.show(ui, |ui| self.blocks(ui, blocks)).response.rect;
                let bar = egui::Stroke::new(3.0, ui.visuals().weak_text_color());
                (ui.painter()).vline(drawn.left() + 3.0, drawn.y_range(), bar);
            }
            Block::List { first, items } => {
                for (n, item) in items.iter().enumerate() {
                    let mark = match (item.done, first) {
                        (Some(true), _) => "☑".to_owned(),
                        (Some(false), _) => "☐".to_owned(),
                        (None, Some(first)) => format!("{}.", first + n as u64),
                        (None, None) => "•".to_owned(),
                    };
                    ui.horizontal_top(|ui| {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(mark).weak()).selectable(false));
                        ui.vertical(|ui| self.blocks(ui, &item.blocks));
                    });
                }
            }
            Block::Table { head, rows, .. } => {
                let id = ("preview-table", self.own, self.count);
                egui::ScrollArea::horizontal()
                    .id_salt(id)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let frame = egui::Frame::new()
                            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                            .corner_radius(4)
                            .inner_margin(6);
                        frame.show(ui, |ui| {
                            egui::Grid::new(id)
                                .striped(true)
                                .spacing(egui::vec2(16.0, 6.0))
                                .show(ui, |ui| {
                                    for cell in head {
                                        ui.horizontal(|ui| self.pieces(ui, cell, None, true));
                                    }
                                    ui.end_row();
                                    for row in rows {
                                        for cell in row {
                                            ui.horizontal(|ui| self.pieces(ui, cell, None, false));
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    });
            }
            Block::Rule => {
                ui.separator();
            }
        }
    }

    /// A block of code: as it was typed, in the colours of its
    /// language, on the ground that the theme has for code.
    fn code(&mut self, ui: &mut Ui, text: &str, code: Option<&Code>) {
        let font = TextStyle::Monospace.resolve(ui.style());
        let mut job = LayoutJob::default();
        let ink = (&self.colors.code, ui.visuals().text_color());
        coloured(&mut job, text, (0, text.len()), code, &font, ink, 0.0);
        egui::Frame::new()
            .fill(ui.visuals().code_bg_color)
            .corner_radius(4)
            .inner_margin(8)
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt(("preview-code", self.own, self.count))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                    });
            });
    }

    /// The text of a paragraph or a heading, broken where the pane
    /// ends.
    fn line(&mut self, ui: &mut Ui, pieces: &[Inline], size: Option<f32>) {
        let font = match size {
            Some(size) => FontId::new(size, TextStyle::Body.resolve(ui.style()).family),
            None => TextStyle::Body.resolve(ui.style()),
        };
        let row = ui.fonts_mut(|f| f.row_height(&font));
        ui.horizontal_wrapped(|ui| {
            ui.set_row_height(row);
            self.pieces(ui, pieces, size, size.is_some());
        });
    }

    /// The pieces of a text, one after the other.
    fn pieces(&mut self, ui: &mut Ui, pieces: &[Inline], size: Option<f32>, strong: bool) {
        ui.spacing_mut().item_spacing.x = 0.0;
        for piece in pieces {
            match piece {
                Inline::Text { text, style, link } => {
                    let mut rich = RichText::new(text);
                    if let Some(size) = size {
                        rich = rich.size(size);
                    }
                    if style.strong || strong {
                        rich = rich.strong();
                    }
                    if style.emphasis {
                        rich = rich.italics();
                    }
                    if style.strike {
                        rich = rich.strikethrough();
                    }
                    if style.code {
                        rich = rich.code();
                    }
                    match link {
                        Some(to) => {
                            if ui.link(rich).on_hover_text(&**to).clicked() {
                                self.follow(to);
                            }
                        }
                        None => {
                            ui.label(rich);
                        }
                    }
                }
                Inline::Image {
                    source,
                    words,
                    link,
                } => self.image(ui, source, words, link.as_deref()),
                Inline::Break => ui.end_row(),
            }
        }
    }

    fn follow(&mut self, link: &str) {
        self.asked = Some(markdown::target(self.file, link));
    }

    /// A picture of the page: itself when it is a file that can be
    /// read, no wider than the page, and its words otherwise. Nothing
    /// is fetched from the web for a look at a file.
    fn image(&mut self, ui: &mut Ui, source: &str, words: &str, link: Option<&str>) {
        let named = match words.trim() {
            "" => "🖼".to_owned(),
            words => format!("🖼 {words}"),
        };
        let Target::File { path, .. } = markdown::target(self.file, source) else {
            // Its words lead to where the picture is, or to where the
            // page says a click on it leads.
            if (ui.link(named))
                .on_hover_text(link.unwrap_or(source))
                .clicked()
            {
                self.follow(link.unwrap_or(source));
            }
            return;
        };
        let picture = match self.state.preview_of(&path) {
            Shown::Reading => {
                ui.spinner();
                return;
            }
            Shown::Ready(Preview::Image(picture)) => picture,
            _ => {
                let said = ui.weak(named).on_hover_text(format!(
                    "{} is not a picture that can be shown",
                    path.display()
                ));
                if said.clicked()
                    && let Some(link) = link
                {
                    self.follow(link);
                }
                return;
            }
        };
        let texture = self.texture(ui, &path, &picture);
        // As large as it is, as far as the page has room.
        let size = egui::vec2(picture.width as f32, picture.height as f32);
        let room = (ui.max_rect().width() - 4.0).max(16.0);
        let size = size * (room / size.x).min(1.0);
        let image = egui::Image::new(egui::load::SizedTexture::new(texture.id(), size));
        let sense = match link {
            Some(_) => egui::Sense::click(),
            None => egui::Sense::hover(),
        };
        let mut shown = ui.add(image.sense(sense));
        if !words.is_empty() {
            shown = shown.on_hover_text(words);
        }
        if shown.clicked()
            && let Some(link) = link
        {
            self.follow(link);
        }
    }

    /// The picture at `path` as the graphics card has it, made once for
    /// the pixels that were read.
    fn texture(&mut self, ui: &Ui, path: &Path, picture: &Picture) -> egui::TextureHandle {
        let mut pictures = self.pictures.lock().expect("no panic while it is held");
        if let Some((of, texture)) = pictures.all.get(path)
            && *of == picture.id
        {
            return texture.clone();
        }
        let size = [picture.width as usize, picture.height as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
        let texture = (ui.ctx()).load_texture("page-picture", image, Default::default());
        (pictures.all).insert(path.to_owned(), (picture.id, texture.clone()));
        texture
    }
}

/// One row of a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// The node at this place, or the start of it for an element with
    /// more inside.
    Node(u32),
    /// The end of the element at this place.
    End(u32),
}

/// Which elements of the tree a pane shows are folded, and the rows
/// that leaves.
#[derive(Default)]
struct Folds {
    /// The reading of the tree they are of.
    of: u64,
    folded: HashSet<u32>,
    rows: Arc<Vec<Row>>,
}

/// The rows of `tree` with the elements of `folded` shut.
fn rows(tree: &Tree, folded: &HashSet<u32>) -> Vec<Row> {
    let mut rows = Vec::new();
    // The elements that are open, to end each after what is in it.
    let mut open: Vec<u32> = Vec::new();
    let mut at = 0u32;
    while (at as usize) < tree.nodes.len() {
        while let Some(last) = open.last().copied()
            && tree.nodes[last as usize].end <= at
        {
            rows.push(Row::End(last));
            open.pop();
        }
        rows.push(Row::Node(at));
        let node = &tree.nodes[at as usize];
        if node.end > at + 1 {
            if folded.contains(&at) {
                at = node.end;
                continue;
            }
            open.push(at);
        }
        at += 1;
    }
    rows.extend(open.into_iter().rev().map(Row::End));
    rows
}

/// What the buttons over a tree are called.
pub const FOLD_ALL: &str = "Fold all";
pub const UNFOLD_ALL: &str = "Unfold all";

/// An XML file as a tree: an element on each row, what is in it one
/// step further in, and a click on an element folds it. `read` is the
/// number of the reading of the file.
pub fn tree(ui: &mut Ui, own: TileId, read: u64, tree: &Tree) {
    let id = egui::Id::unique(("preview-tree", own));
    let folds = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Folds>>>(id).clone());
    let mut folds = folds.lock().expect("no panic while it is held");
    if folds.of != read {
        *folds = Folds {
            of: read,
            folded: HashSet::new(),
            rows: Arc::new(rows(tree, &HashSet::new())),
        };
    }
    let holds = |at: usize| tree.nodes[at].end as usize > at + 1;
    ui.horizontal(|ui| {
        let elements = (tree.nodes.iter())
            .filter(|node| matches!(node.kind, Kind::Element { .. }))
            .count();
        ui.weak(match elements {
            1 => "XML, 1 element".to_owned(),
            n => format!("XML, {} elements", ffss_core::size::thousands(n as u64)),
        });
        let mut change = None;
        if ui.small_button(FOLD_ALL).clicked() {
            // The outermost ones stay open: all shut says nothing.
            let inner = |at: &usize| tree.nodes[*at].depth > 0 && holds(*at);
            change = Some(
                (0..tree.nodes.len())
                    .filter(inner)
                    .map(|at| at as u32)
                    .collect(),
            );
        }
        if ui.small_button(UNFOLD_ALL).clicked() {
            change = Some(HashSet::new());
        }
        if let Some(folded) = change {
            folds.rows = Arc::new(rows(tree, &folded));
            folds.folded = folded;
        }
    });
    ui.separator();
    let font = TextStyle::Monospace.resolve(ui.style());
    let (row, wide) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let colors = theme::colors(ui.ctx());
    let code = &colors.code;
    let plain = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let shown = folds.rows.clone();
    let mut toggled = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both()
            .id_salt("preview-tree")
            .auto_shrink([false, false])
            .show_rows(ui, row, shown.len(), |ui, range| {
                for n in range {
                    let (at, ends) = match shown[n] {
                        Row::Node(at) => (at as usize, false),
                        Row::End(at) => (at as usize, true),
                    };
                    let node = &tree.nodes[at];
                    let folded = folds.folded.contains(&(at as u32));
                    let mut job = LayoutJob::default();
                    let mut lead = f32::from(node.depth) * 2.0 * wide;
                    let mut put = |text: &str, color: Color32| {
                        job.append(text, lead, TextFormat::simple(font.clone(), color));
                        lead = 0.0;
                    };
                    // The sign that an element folds, and room in its
                    // place for what does not.
                    let folds_here = !ends && holds(at);
                    put(
                        match (folds_here, folded) {
                            (false, _) => "  ",
                            (true, false) => "⏷ ",
                            (true, true) => "⏵ ",
                        },
                        weak,
                    );
                    match &node.kind {
                        Kind::Element { name, .. } if ends => {
                            put("</", weak);
                            put(name, code.tag);
                            put(">", weak);
                        }
                        Kind::Element {
                            name,
                            attributes,
                            text,
                        } => {
                            put("<", weak);
                            put(name, code.tag);
                            for (name, value) in attributes {
                                put(" ", weak);
                                put(name, code.attribute);
                                put("=", weak);
                                put(&format!("\"{value}\""), code.string);
                            }
                            let inside = node.end as usize - at - 1;
                            match (text, inside) {
                                (None, 0) => put("/>", weak),
                                (Some(text), _) => {
                                    put(">", weak);
                                    put(text, plain);
                                    put("</", weak);
                                    put(name, code.tag);
                                    put(">", weak);
                                }
                                (None, _) if folded => {
                                    put(">", weak);
                                    put(" … ", weak);
                                    put("</", weak);
                                    put(name, code.tag);
                                    put(">", weak);
                                    put(&format!("  {inside} inside"), code.comment);
                                }
                                (None, _) => put(">", weak),
                            }
                        }
                        Kind::Text(text) => put(text, plain),
                        Kind::Comment(text) => put(&format!("<!-- {text} -->"), code.comment),
                        Kind::Instruction(text) => put(&format!("<?{text}?>"), code.keyword),
                    }
                    let label = egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend);
                    match folds_here {
                        true => {
                            let hint = match folded {
                                true => "Click to show what is in it",
                                false => "Click to fold it",
                            };
                            let row = ui.add(label.sense(egui::Sense::click()));
                            if row.on_hover_text(hint).clicked() {
                                toggled = Some(at as u32);
                            }
                        }
                        false => {
                            ui.add(label);
                        }
                    }
                }
            });
    });
    if let Some(at) = toggled {
        if !folds.folded.remove(&at) {
            folds.folded.insert(at);
        }
        folds.rows = Arc::new(rows(tree, &folds.folded));
    }
}

#[cfg(test)]
mod tests {
    use super::page as page_of;
    use super::*;

    /// Draws one frame of a pane with `add` in it.
    fn frame(ctx: &egui::Context, add: impl FnMut(&mut Ui)) {
        let mut output = ctx.run_ui(Default::default(), add);
        output.textures_delta.clear();
    }

    #[test]
    fn a_page_is_not_drawn_with_what_was_kept_of_the_one_before_it() {
        // Issue 90: one file after another in the same pane, each let go
        // before the next is read, so that the next may be kept where
        // the last one was. A short page and then a longer one ended the
        // app: the heights of two blocks were taken for those of four.
        let own = TileId::from_u64(9);
        let ctx = egui::Context::default();
        let mut state = AppState::default();
        let (short, long) = ("# a\n\nb\n", "# a\n\nb\n\nc\n\nd\n");
        for text in [short, short, long].into_iter().cycle().take(60) {
            let read = ffss_core::preview::next_id();
            let page = Arc::new(markdown::page(text));
            frame(&ctx, |ui| {
                page_of(
                    ui,
                    own,
                    read,
                    Path::new("/a/page.md"),
                    &page,
                    &mut state,
                    None,
                );
            });
        }
        // The same for a tree: its rows are those of the file shown.
        let (short, long) = ("<a/>", "<a><b><c/><d/></b><e>text</e></a>");
        for text in [long, long, short].into_iter().cycle().take(60) {
            let read = ffss_core::preview::next_id();
            let nodes = Arc::new(ffss_core::preview::xml::tree(text).unwrap());
            frame(&ctx, |ui| tree(ui, own, read, &nodes));
        }
    }

    #[test]
    fn a_folded_element_leaves_one_row() {
        let tree = ffss_core::preview::xml::tree("<a><b><c/><d/></b><e>text</e></a>").unwrap();
        use Row::*;
        assert_eq!(
            rows(&tree, &HashSet::new()),
            [Node(0), Node(1), Node(2), Node(3), End(1), Node(4), End(0)]
        );
        assert_eq!(
            rows(&tree, &HashSet::from([1])),
            [Node(0), Node(1), Node(4), End(0)]
        );
        assert_eq!(rows(&tree, &HashSet::from([0, 1])), [Node(0)]);
    }

    #[test]
    fn the_way_by_links_has_a_way_back() {
        let own = TileId::from_u64(7);
        let mut seen = Vec::new();
        egui::__run_test_ui(|ui| {
            let mut browse = Browse::of(ui, own, Path::new("/a/index.md"));
            assert_eq!((browse.left(), browse.back()), (None, None));
            browse.follow("/a/one.md".into(), Some("top".into()));
            assert_eq!(browse.take_jump().as_deref(), Some("top"));
            browse.follow("/a/two.md".into(), None);
            browse.go_back();
            browse.keep(ui, own);
            // It is kept while the cursor stays where it is.
            let kept = Browse::of(ui, own, Path::new("/a/index.md"));
            assert_eq!(kept, browse);
            seen = vec![
                kept.shown().to_owned(),
                kept.back().unwrap().to_owned(),
                kept.forward().unwrap().to_owned(),
                kept.left().unwrap().to_owned(),
            ];
            // A link to a heading of the page it shows goes nowhere.
            let mut same = kept.clone();
            same.follow("/a/one.md".into(), Some("end".into()));
            assert_eq!(
                (same.shown(), same.forward()),
                (kept.shown(), kept.forward())
            );
            // A new link from the middle of the way ends what was after
            // it.
            same.follow("/a/three.md".into(), None);
            assert_eq!(same.forward(), None);
            assert_eq!(same.back(), Some(Path::new("/a/one.md")));
            // Back at the file the cursor is on, no other is shown.
            same.follow("/a/index.md".into(), None);
            assert_eq!(same.left(), None);
            // On another file the way starts anew.
            let other = Browse::of(ui, own, Path::new("/a/other.md"));
            assert_eq!(
                (other.shown(), other.left()),
                (Path::new("/a/other.md"), None)
            );
        });
        assert_eq!(
            seen,
            ["/a/one.md", "/a/index.md", "/a/two.md", "/a/index.md"].map(PathBuf::from)
        );
    }
}
