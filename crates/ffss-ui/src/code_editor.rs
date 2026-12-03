//! A box that code is written in: the parts of the text in the colours of
//! the theme, a list of suggestions that the app fills, problems
//! underlined, the numbers of the lines, and a bar to find a text and to
//! replace it.
//!
//! Nothing here knows a language. The app says what each part of a text
//! is ([`Span`], [`Ink`]), which words can follow at the cursor
//! ([`Complete`]) and where something is wrong ([`Problem`]); the editor
//! draws that and handles the keys. So one editor serves SQL, an
//! expression, a template and JSON, each with the app's own reader of it.
//!
//! The text is a `String` of the app's. What the editor keeps for itself
//! (the open list, the Find bar) lives in the memory of the window under
//! the editor's id, and is gone when the app stops.
//!
//! All places in a text are counted in bytes here, as `str` does, and not
//! in letters as the text box underneath does: [`Output::cursor`],
//! [`Span::end`], [`Suggestions::replace`] and [`Problem::range`] can be
//! used to cut the text with.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{
    Color32, FontId, Id, Key, KeyboardShortcut, Modifiers, Response, Stroke, TextFormat, Ui,
};

use crate::theme::{self, CodeColors};

/// What a part of a text is written in: a colour of the theme by what the
/// part is, or a colour of the app's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ink {
    /// The colour of text.
    Plain,
    Comment,
    /// A word of the language: `select`, `if`.
    Keyword,
    /// Text in quotes.
    String,
    /// A number, or a value with a name: `true`, `null`.
    Number,
    /// The name of a type.
    Type,
    Function,
    /// The name of a tag of markup, and the key of a value.
    Tag,
    /// The name of an attribute of a tag.
    Attribute,
    /// A colour the app has for something the theme has no slot for.
    Color(Color32),
}

impl Ink {
    fn color(self, code: &CodeColors, plain: Color32) -> Color32 {
        match self {
            Ink::Plain => plain,
            Ink::Comment => code.comment,
            Ink::Keyword => code.keyword,
            Ink::String => code.string,
            Ink::Number => code.number,
            Ink::Type => code.kind,
            Ink::Function => code.function,
            Ink::Tag => code.tag,
            Ink::Attribute => code.attribute,
            Ink::Color(color) => color,
        }
    }
}

/// A run of a text in one [`Ink`]: it goes from the end of the span
/// before it to `end`, in bytes of the text. What comes after the last
/// span is plain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub end: usize,
    pub ink: Ink,
}

/// Something wrong in the text, underlined in the colour of errors and
/// said when the pointer rests on it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Problem {
    /// The bytes that are wrong. An empty range marks the word it is in
    /// or next to, for a reader that only knows where it stopped.
    pub range: Range<usize>,
    pub message: String,
}

/// One entry of the list of suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// What the list shows.
    pub label: String,
    /// What is written into the text when it is taken.
    pub insert: String,
    /// What it is, shown beside the label: "column", "function".
    pub kind: String,
}

impl Suggestion {
    /// A suggestion that writes what it shows.
    pub fn new(label: impl Into<String>, kind: impl Into<String>) -> Suggestion {
        let label = label.into();
        Suggestion {
            insert: label.clone(),
            label,
            kind: kind.into(),
        }
    }

    /// Writes `insert` when taken, in place of the label.
    pub fn inserting(mut self, insert: impl Into<String>) -> Suggestion {
        self.insert = insert.into();
        self
    }
}

/// What can stand at the cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestions {
    /// The bytes of the text that a suggestion takes the place of: the
    /// part of a word typed so far.
    pub replace: Range<usize>,
    /// None closes the list.
    pub items: Vec<Suggestion>,
}

/// The app's part of the list of suggestions.
pub trait Complete {
    /// What can stand at `cursor`, a byte of `text`. `asked` is whether
    /// the user asked for the list with its key: then everything that
    /// fits is wanted, also where nothing is typed yet.
    fn suggest(&mut self, text: &str, cursor: usize, asked: bool) -> Suggestions;

    /// Whether the list opens by itself once `typed` is written. The
    /// usual answer is a letter of a word, and the dot between two names.
    fn opens_after(&self, typed: char) -> bool {
        is_word(typed) || typed == '.'
    }
}

impl<F: FnMut(&str, usize, bool) -> Suggestions> Complete for F {
    fn suggest(&mut self, text: &str, cursor: usize, asked: bool) -> Suggestions {
        self(text, cursor, asked)
    }
}

/// The keys of the editor, which the app can give from its own table of
/// shortcuts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    /// Opens the list of suggestions.
    pub suggest: Vec<KeyboardShortcut>,
    /// Opens the Find bar.
    pub find: Vec<KeyboardShortcut>,
    /// Opens the Find bar with the line to replace.
    pub replace: Vec<KeyboardShortcut>,
}

impl Default for Keys {
    fn default() -> Keys {
        // Cmd+H hides the app on a Mac.
        let replace = match cfg!(target_os = "macos") {
            true => KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, Key::F),
            false => KeyboardShortcut::new(Modifiers::COMMAND, Key::H),
        };
        Keys {
            suggest: vec![KeyboardShortcut::new(Modifiers::CTRL, Key::Space)],
            find: vec![KeyboardShortcut::new(Modifiers::COMMAND, Key::F)],
            replace: vec![replace],
        }
    }
}

/// What a text is searched for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Search {
    pub needle: String,
    /// Capital and small letters are told apart.
    pub case: bool,
    /// Only whole words are found.
    pub word: bool,
}

/// No more places than this are found and marked in one text: more would
/// make a long text slow to draw for a needle of one letter.
pub const MOST_FOUND: usize = 5000;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The greatest place at or before `at` that a letter of `text` starts
/// at.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// How many bytes of `text` from `at` on are `needle`, where capital and
/// small letters count as the same. `needle` is in small letters.
fn starts_folded(text: &str, at: usize, needle: &[char]) -> Option<usize> {
    let mut left = needle.iter();
    for (i, c) in text[at..].char_indices() {
        if left.as_slice().is_empty() {
            return Some(i);
        }
        for small in c.to_lowercase() {
            if left.next() != Some(&small) {
                return None;
            }
        }
    }
    left.as_slice().is_empty().then_some(text.len() - at)
}

/// Every place `search` is found in `text`, from the start, none inside
/// another, and [`MOST_FOUND`] at most.
pub fn find_all(text: &str, search: &Search) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if search.needle.is_empty() {
        return found;
    }
    let small: Vec<char> = search.needle.chars().flat_map(char::to_lowercase).collect();
    let whole = |r: &Range<usize>| {
        let before = text[..r.start].chars().next_back();
        let after = text[r.end..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    };
    let mut at = 0;
    while at < text.len() && found.len() < MOST_FOUND {
        let hit = match search.case {
            true => text[at..]
                .find(&search.needle)
                .map(|i| at + i..at + i + search.needle.len()),
            false => text[at..]
                .char_indices()
                .find_map(|(i, _)| Some((at + i, starts_folded(text, at + i, &small)?)))
                .map(|(start, len)| start..start + len),
        };
        let Some(hit) = hit else { break };
        if !search.word || whole(&hit) {
            at = hit.end;
            found.push(hit);
        } else {
            // The next place to try is one letter on.
            let step = text[hit.start..].chars().next().map_or(1, char::len_utf8);
            at = hit.start + step;
        }
    }
    found
}

/// `text` with `with` in each of the places `found`, which are in order
/// and apart, as [`find_all`] gives them.
pub fn replace_all(text: &str, found: &[Range<usize>], with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for r in found {
        out.push_str(&text[from..r.start]);
        out.push_str(with);
        from = r.end;
    }
    out.push_str(&text[from..]);
    out
}

/// The bytes a problem is drawn under: its own, or for an empty range
/// the word it is in or the one before it.
fn marked(text: &str, range: &Range<usize>) -> Range<usize> {
    let (start, end) = (floor(text, range.start), floor(text, range.end));
    if start < end {
        return start..end;
    }
    let ahead: usize = (text[start..].chars().take_while(|c| is_word(*c)))
        .map(char::len_utf8)
        .sum();
    let back = |from: usize, keep: fn(&char) -> bool| -> usize {
        (text[..from].chars().rev().take_while(keep))
            .map(char::len_utf8)
            .sum()
    };
    let behind = back(start, |c| is_word(*c));
    if ahead + behind > 0 {
        return start - behind..start + ahead;
    }
    // Not at a word: the sign it stands at, or at the end of the text the
    // last thing written.
    if let Some(c) = text[start..].chars().next().filter(|c| !c.is_whitespace()) {
        return start..start + c.len_utf8();
    }
    let end = start - back(start, |c| c.is_whitespace());
    let word = back(end, |c| is_word(*c));
    let sign = text[..end].chars().next_back().map_or(0, char::len_utf8);
    end - word.max(sign)..end
}

/// What a text is drawn with.
struct Look {
    font: FontId,
    plain: Color32,
    code: CodeColors,
    error: Color32,
    /// Behind a place that was found, and behind the one the Find bar is
    /// at.
    found: Color32,
    found_now: Color32,
}

impl Look {
    fn of(ui: &Ui) -> Look {
        let colors = theme::colors(ui.ctx());
        let visuals = ui.visuals();
        let field = visuals.extreme_bg_color;
        Look {
            font: egui::TextStyle::Monospace.resolve(ui.style()),
            plain: visuals.text_color(),
            code: colors.code.clone(),
            error: visuals.error_fg_color,
            found: theme::mix(field, colors.accent, 0.25),
            found_now: theme::mix(field, colors.accent, 0.6),
        }
    }
}

/// The text as it is drawn: each part in its ink, the problems
/// underlined, the places found on a background.
fn job(
    text: &str,
    spans: &[Span],
    problems: &[Range<usize>],
    found: &[Range<usize>],
    now: Option<usize>,
    look: &Look,
) -> LayoutJob {
    // Every place where the look of the text can change.
    let mut cuts: Vec<usize> = spans.iter().map(|s| s.end).collect();
    for r in problems.iter().chain(found) {
        cuts.extend([r.start, r.end]);
    }
    cuts.push(text.len());
    for cut in &mut cuts {
        *cut = floor(text, *cut);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut job = LayoutJob::default();
    let (mut from, mut span, mut hit) = (0, 0, 0);
    for to in cuts {
        if to <= from {
            continue;
        }
        while spans.get(span).is_some_and(|s| s.end <= from) {
            span += 1;
        }
        while found.get(hit).is_some_and(|r| r.end <= from) {
            hit += 1;
        }
        let ink = spans.get(span).map_or(Ink::Plain, |s| s.ink);
        let color = ink.color(&look.code, look.plain);
        let mut format = TextFormat::simple(look.font.clone(), color);
        if found.get(hit).is_some_and(|r| r.start <= from) {
            format.background = match now == Some(hit) {
                true => look.found_now,
                false => look.found,
            };
        }
        if problems.iter().any(|r| r.start <= from && from < r.end) {
            format.underline = Stroke::new(2.0, look.error);
        }
        job.append(&text[from..to], 0.0, format);
        from = to;
    }
    job
}

/// How many letters come before the byte `at` of `text`.
fn chars_to(text: &str, at: usize) -> usize {
    text[..floor(text, at)].chars().count()
}

/// The byte of `text` that its letter number `at` starts at.
fn byte_of(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(i, _)| i)
}

/// Puts the cursor of the editor `id` at the byte `at` of `text`: for an
/// app that wrote into the text itself, as on a drop.
pub fn set_cursor(ctx: &egui::Context, id: Id, text: &str, at: usize) {
    select(ctx, id, text, at..at);
}

/// Selects the bytes `range` of `text` in the editor `id`, with the
/// cursor at their end.
pub fn select(ctx: &egui::Context, id: Id, text: &str, range: Range<usize>) {
    select_towards(ctx, id, text, range, true);
}

/// Selects the bytes `range`, with the cursor at their end or at their
/// start.
fn select_towards(ctx: &egui::Context, id: Id, text: &str, range: Range<usize>, end: bool) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let from = CCursor::new(chars_to(text, range.start));
    let to = CCursor::new(chars_to(text, range.end));
    let mut cursors = CCursorRange::two(from, to);
    (cursors.primary, cursors.secondary) = match end {
        true => (to, from),
        false => (from, to),
    };
    state.cursor.set_char_range(Some(cursors));
    state.store(ctx, id);
}

/// The list of suggestions, as far as it is open.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Popup {
    open: bool,
    /// The user asked for it with the key.
    asked: bool,
    /// The user moved in it with the arrows: Enter then takes what is
    /// picked, and no longer starts a line.
    moved: bool,
    picked: usize,
    /// Where the list was last drawn. A press on it takes the keyboard
    /// from the editor before the click is whole, and the list has to
    /// stay for the click to land.
    rect: Option<egui::Rect>,
}

/// The Find bar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Find {
    open: bool,
    /// The line to replace is shown too.
    replacing: bool,
    search: Search,
    with: String,
    /// Which of the places found the bar is at.
    at: usize,
    /// The box of the needle is still to get the keyboard.
    focus: bool,
    /// What the last Replace all did, said beside the count.
    said: String,
}

/// What the editor worked out of a text, kept while the text is the
/// same: reading a long text again for every frame would be slow.
#[derive(Clone, Default)]
struct Laid {
    /// Says the text and what its colours depend on.
    text: u64,
    spans: Arc<Vec<Span>>,
    /// Says the text and the search.
    search: u64,
    found: Arc<Vec<Range<usize>>>,
}

fn hash_of(of: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// What colours a text: the app's reader of the language.
type Colour<'a> = &'a dyn Fn(&str) -> Vec<Span>;

/// The spans of `text` and the places the open Find bar finds in it,
/// from the last frame where nothing they depend on has changed.
fn laid(
    ctx: &egui::Context,
    id: Id,
    text: &str,
    colour: Option<(u64, Colour<'_>)>,
    find: &Find,
) -> Laid {
    let id = id.with("laid");
    let mut laid: Laid = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let text_key = hash_of((text, colour.map(|c| c.0)));
    let search_key = hash_of((text, find.open.then_some(&find.search)));
    if laid.text == text_key && laid.search == search_key {
        return laid;
    }
    if laid.text != text_key {
        laid.text = text_key;
        laid.spans = Arc::new(colour.map(|c| (c.1)(text)).unwrap_or_default());
    }
    if laid.search != search_key {
        laid.search = search_key;
        laid.found = Arc::new(match find.open {
            true => find_all(text, &find.search),
            false => Vec::new(),
        });
    }
    ctx.data_mut(|d| d.insert_temp(id, laid.clone()));
    laid
}

/// The text of an editor: the app's to change, or only to read.
enum Text<'a> {
    Edit(&'a mut String),
    Read(&'a str),
}

impl Text<'_> {
    fn as_str(&self) -> &str {
        match self {
            Text::Edit(text) => text,
            Text::Read(text) => text,
        }
    }
}

/// What the editor did in a frame, and where its text is drawn.
pub struct Output {
    /// The box of the text itself.
    pub response: Response,
    /// The text was changed: typed in, a suggestion taken, or replaced.
    pub changed: bool,
    /// What is selected, in bytes of the text, the smaller first; a
    /// cursor alone is an empty range. None while the editor has never
    /// had the keyboard.
    pub cursor: Option<Range<usize>>,
    /// The text as it is laid out, and where on the screen.
    pub galley: Arc<egui::Galley>,
    pub galley_pos: egui::Pos2,
}

impl Output {
    /// The byte of `text` that is drawn at `pos` on the screen: where a
    /// drop lands.
    pub fn byte_at(&self, text: &str, pos: egui::Pos2) -> usize {
        let cursor = self.galley.cursor_from_pos(pos - self.galley_pos);
        byte_of(text, cursor.index.0)
    }

    /// Where on the screen a cursor at the byte `at` of `text` is drawn.
    pub fn rect_at(&self, text: &str, at: usize) -> egui::Rect {
        (self.galley)
            .pos_from_cursor(CCursor::new(chars_to(text, at)))
            .translate(self.galley_pos.to_vec2())
    }

    /// What is selected of `text`.
    pub fn selected<'t>(&self, text: &'t str) -> &'t str {
        (self.cursor.clone())
            .and_then(|r| text.get(r))
            .unwrap_or_default()
    }
}

/// An editor of code. Made with [`CodeEditor::new`] for a text the user
/// changes or [`CodeEditor::read`] for one that is only shown, set up
/// with the methods, and drawn with [`CodeEditor::show`].
pub struct CodeEditor<'a> {
    id: Id,
    text: Text<'a>,
    colour: Option<(u64, Colour<'a>)>,
    problems: &'a [Problem],
    complete: Option<&'a mut dyn Complete>,
    keys: Keys,
    hint: String,
    fill: bool,
    rows: usize,
    wrap: Option<bool>,
    numbers: bool,
    finds: bool,
}

impl<'a> CodeEditor<'a> {
    /// An editor of `text`. `id` is the id of the text box, which the app
    /// can ask for the keyboard and give a cursor ([`set_cursor`]).
    pub fn new(id: Id, text: &'a mut String) -> CodeEditor<'a> {
        CodeEditor::of(id, Text::Edit(text))
    }

    /// A text that is shown and can be selected, searched and copied, and
    /// not changed.
    pub fn read(id: Id, text: &'a str) -> CodeEditor<'a> {
        CodeEditor::of(id, Text::Read(text))
    }

    fn of(id: Id, text: Text<'a>) -> CodeEditor<'a> {
        CodeEditor {
            id,
            text,
            colour: None,
            problems: &[],
            complete: None,
            keys: Keys::default(),
            hint: String::new(),
            fill: false,
            rows: 4,
            wrap: None,
            numbers: false,
            finds: true,
        }
    }

    /// Colours the text by what `read` says its parts are. `read` is
    /// asked again when the text changes or `language` does, which says
    /// whatever else the answer depends on, as the name of the language.
    pub fn colours(mut self, language: impl Hash, read: Colour<'a>) -> Self {
        self.colour = Some((hash_of(language), read));
        self
    }

    /// Underlines what is wrong.
    pub fn problems(mut self, problems: &'a [Problem]) -> Self {
        self.problems = problems;
        self
    }

    /// Offers suggestions while the user types, and when they ask.
    pub fn complete(mut self, complete: &'a mut dyn Complete) -> Self {
        self.complete = Some(complete);
        self
    }

    /// The keys of the editor, where they are not the usual ones.
    pub fn keys(mut self, keys: Keys) -> Self {
        self.keys = keys;
        self
    }

    /// What an empty editor says.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Takes all the room there is and scrolls inside it, as the only
    /// thing in a pane does. Without it the editor is as tall as its
    /// text, and [`CodeEditor::rows`] at least.
    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }

    /// How many lines tall an editor is that does not fill.
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows;
        self
    }

    /// Whether a line longer than the editor is wide goes on below. The
    /// usual is to wrap where the editor is as tall as its text, and to
    /// scroll sideways where it fills.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = Some(wrap);
        self
    }

    /// Shows the number of each line beside it.
    pub fn line_numbers(mut self, numbers: bool) -> Self {
        self.numbers = numbers;
        self
    }

    /// Whether the editor has a Find bar. It has one unless told not to.
    pub fn find(mut self, finds: bool) -> Self {
        self.finds = finds;
        self
    }

    /// Draws the editor.
    pub fn show(self, ui: &mut Ui) -> Output {
        let CodeEditor {
            id,
            mut text,
            colour,
            problems,
            mut complete,
            keys,
            hint,
            fill,
            rows,
            wrap,
            numbers,
            finds,
        } = self;
        let ctx = ui.ctx().clone();
        let (find_id, popup_id) = (id.with("find"), id.with("suggest"));
        let (needle_id, with_id) = (id.with("needle"), id.with("with"));
        let mut find: Find = ctx.data(|d| d.get_temp(find_id)).unwrap_or_default();
        let mut popup: Popup = ctx.data(|d| d.get_temp(popup_id)).unwrap_or_default();
        let focused = ctx.memory(|m| m.has_focus(id));
        let in_bar = ctx.memory(|m| m.has_focus(needle_id) || m.has_focus(with_id));
        let editable = matches!(text, Text::Edit(_));
        let (caret, selected) = cursor_of(&ctx, id, text.as_str());
        // Where a search starts: at what is selected, or at the cursor.
        let from = selected.as_ref().map_or(0, |r| r.start);
        let mut changed = false;
        // The place the Find bar is at is to be scrolled into sight.
        let mut reveal = false;

        // The keys that open the Find bar.
        if finds && (focused || in_bar) {
            let pressed = |keys: &[KeyboardShortcut]| {
                ui.input_mut(|i| keys.iter().any(|k| i.consume_shortcut(k)))
            };
            // The key that replaces is looked at first: on a Mac it is the
            // key that finds with one more key held. In a text that is
            // only read it does nothing.
            let replace = pressed(&keys.replace) && editable;
            if pressed(&keys.find) || replace {
                // What is selected is what is looked for.
                let picked = selected.clone().and_then(|r| text.as_str().get(r));
                if let Some(picked) = picked.filter(|p| !p.is_empty() && !p.contains('\n')) {
                    find.search.needle = picked.to_owned();
                }
                find.replacing = replace || (find.open && find.replacing);
                find.open = true;
                find.focus = true;
                find.said.clear();
                let found = laid(&ctx, id, text.as_str(), colour, &find).found;
                find.at = nearest(&found, from);
            }
        }

        let outer = ui.vertical(|ui| {
            if find.open {
                let before = find.search.clone();
                let found = laid(&ctx, id, text.as_str(), colour, &find).found;
                let act = find_bar(ui, (needle_id, with_id), &mut find, found.len(), editable);
                if find.search != before {
                    let found = laid(&ctx, id, text.as_str(), colour, &find).found;
                    find.at = nearest(&found, from);
                    find.said.clear();
                    reveal = true;
                }
                let count = found.len().max(1);
                match act {
                    Some(Act::Next) => find.at = (find.at + 1) % count,
                    Some(Act::Previous) => find.at = (find.at + count - 1) % count,
                    Some(Act::Close) => {
                        find.open = false;
                        ctx.memory_mut(|m| m.request_focus(id));
                        if let Some(r) = found.get(find.at) {
                            select(&ctx, id, text.as_str(), r.clone());
                        }
                        // Esc in the text itself would take away what is
                        // selected there: the place the bar was at.
                        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                    }
                    Some(Act::Replace) => {
                        if let (Text::Edit(text), Some(r)) = (&mut text, found.get(find.at)) {
                            text.replace_range(r.clone(), &find.with);
                            changed = true;
                        }
                    }
                    Some(Act::ReplaceAll) => {
                        if let Text::Edit(text) = &mut text
                            && !found.is_empty()
                        {
                            **text = replace_all(text, &found, &find.with);
                            find.said = match found.len() {
                                1 => "Replaced 1".to_owned(),
                                n => format!("Replaced {n}"),
                            };
                            changed = true;
                        }
                    }
                    None => {}
                }
                reveal |= act.is_some();
            }

            // The keys of the list, which the text box must not see.
            let mut asked_before = None;
            if let (Some(complete), Text::Edit(text)) = (complete.as_mut(), &mut text)
                && focused
            {
                if ui.input_mut(|i| keys.suggest.iter().any(|k| i.consume_shortcut(k))) {
                    popup = Popup {
                        open: true,
                        asked: true,
                        ..Popup::default()
                    };
                }
                if let (true, Some(caret)) = (popup.open, caret) {
                    let list = complete.suggest(text, caret, popup.asked);
                    if list.items.is_empty() {
                        popup.open = false;
                    } else {
                        let last = list.items.len() - 1;
                        popup.picked = popup.picked.min(last);
                        let take = ui.input_mut(|i| {
                            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                                popup.picked = (popup.picked + 1).min(last);
                                popup.moved = true;
                            }
                            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                                popup.picked = popup.picked.saturating_sub(1);
                                popup.moved = true;
                            }
                            if i.consume_key(Modifiers::NONE, Key::Escape) {
                                popup.open = false;
                            }
                            // Enter starts a line unless the user has
                            // shown that they are in the list.
                            let enters = popup.asked || popup.moved;
                            let take = (enters && i.consume_key(Modifiers::NONE, Key::Enter))
                                || i.consume_key(Modifiers::NONE, Key::Tab);
                            if !take && i.key_pressed(Key::Enter) {
                                popup.open = false;
                            }
                            take
                        });
                        if take && popup.open {
                            changed |= taken(&ctx, id, text, &list, popup.picked);
                            popup.open = false;
                        }
                        asked_before = Some((caret, list));
                    }
                }
            }

            let look = Look::of(ui);
            let wrap = wrap.unwrap_or(!fill);
            let under: Vec<Range<usize>> = (problems.iter())
                .map(|p| marked(text.as_str(), &p.range))
                .collect();
            let now = find.open.then_some(find.at);
            let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
                let text = text.as_str();
                let laid = laid(ui.ctx(), id, text, colour, &find);
                let mut job = job(text, &laid.spans, &under, &laid.found, now, &look);
                job.wrap.max_width = if wrap { width } else { f32::INFINITY };
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let lines = text.as_str().split('\n').count();
            let length = text.as_str().len();
            let mut draw = |ui: &mut Ui| {
                let room = ui.available_size();
                let gutter = numbers.then(|| {
                    let digit = ui.fonts_mut(|f| f.glyph_width(&look.font, '0'));
                    let digits = lines.to_string().len().max(2);
                    digits as f32 * digit + 12.0
                });
                let shown = ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let strip = gutter.map(|width| {
                        let size = egui::vec2(width, 0.0);
                        ui.allocate_exact_size(size, egui::Sense::hover()).0
                    });
                    let mut read;
                    let edit = match &mut text {
                        Text::Edit(text) => egui::TextEdit::multiline(*text),
                        Text::Read(text) => {
                            read = *text;
                            egui::TextEdit::multiline(&mut read)
                        }
                    };
                    let mut edit = edit
                        .id(id)
                        .code_editor()
                        .lock_focus(true)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint.clone())
                        .layouter(&mut layouter);
                    edit = match fill {
                        true => edit.min_size(room - egui::vec2(gutter.unwrap_or(0.0), 0.0)),
                        false => edit.desired_rows(rows),
                    };
                    (edit.show(ui), strip)
                });
                let (o, strip) = shown.inner;
                if let Some(strip) = strip {
                    line_numbers(ui, strip, &o, &look);
                }
                o
            };
            let o = match fill {
                true => {
                    egui::ScrollArea::both()
                        .id_salt(id.with("scroll"))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let o = draw(ui);
                            scroll_to_found(ui, id, &o, colour, &find, &mut reveal);
                            o
                        })
                        .inner
                }
                false => {
                    let o = draw(ui);
                    scroll_to_found(ui, id, &o, colour, &find, &mut reveal);
                    o
                }
            };
            let typed = o.response.changed();
            changed |= typed;
            // A text box that has just lost the keyboard to a click into
            // the list says no cursor: it is where it was.
            let caret = (o.cursor_range)
                .map(|r| byte_of(text.as_str(), r.primary.index.0))
                .or(caret.filter(|_| !typed));

            // What the list does after this frame's typing.
            if let (Some(complete), Text::Edit(text)) = (complete.as_mut(), &mut text) {
                if typed {
                    let grew = text.len() > length;
                    let last = caret.and_then(|at| text[..at].chars().next_back());
                    popup = Popup {
                        open: grew && last.is_some_and(|c| complete.opens_after(c)),
                        ..Popup::default()
                    };
                }
                let pressed = ui.input(|i| {
                    let busy = i.pointer.any_down() || i.pointer.any_released();
                    let at = i.pointer.interact_pos();
                    busy && at.is_some_and(|at| popup.rect.is_some_and(|r| r.contains(at)))
                });
                let here = o.response.has_focus() || focused || pressed;
                if let (true, true, Some(caret)) = (popup.open, here, caret) {
                    let list = match asked_before {
                        Some((at, list)) if at == caret && !typed => list,
                        _ => complete.suggest(text, caret, popup.asked),
                    };
                    if list.items.is_empty() {
                        popup.open = false;
                    } else {
                        popup.picked = popup.picked.min(list.items.len() - 1);
                        let at = (o
                            .galley
                            .pos_from_cursor(CCursor::new(chars_to(text, caret))))
                        .translate(o.galley_pos.to_vec2())
                        .left_bottom();
                        let (picked, rect) = suggestions(ui, popup_id, at, &list, &popup);
                        popup.rect = Some(rect);
                        if let Some(picked) = picked {
                            changed |= taken(&ctx, id, text, &list, picked);
                            popup.open = false;
                            o.response.request_focus();
                        }
                    }
                } else {
                    popup.open = false;
                }
                if popup.open {
                    // Esc closes the list and leaves the keyboard here.
                    let keeps = egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    };
                    ctx.memory_mut(|m| m.set_focus_lock_filter(id, keeps));
                }
            }

            // What is wrong under the pointer.
            let said = (o.response.hover_pos())
                .filter(|_| !popup.open)
                .map(|pos| o.galley.cursor_from_pos(pos - o.galley_pos))
                .map(|cursor| byte_of(text.as_str(), cursor.index.0))
                .and_then(|at| {
                    (problems.iter().zip(&under))
                        .find(|(_, r)| r.start <= at && at < r.end)
                        .map(|(p, _)| p.message.as_str())
                })
                .filter(|message| !message.is_empty());
            let response = match said {
                Some(message) => o.response.response.clone().on_hover_text(message),
                None => o.response.response.clone(),
            };

            let cursor = o.cursor_range.map(|r| {
                let chars = r.as_sorted_char_range();
                byte_of(text.as_str(), chars.start.0)..byte_of(text.as_str(), chars.end.0)
            });
            Output {
                response,
                changed,
                cursor,
                galley: o.galley,
                galley_pos: o.galley_pos,
            }
        });
        ctx.data_mut(|d| {
            d.insert_temp(find_id, find);
            d.insert_temp(popup_id, popup);
        });
        let mut out = outer.inner;
        if out.changed {
            out.response.mark_changed();
        }
        out
    }
}

/// The cursor of the editor `id` as bytes of `text`: where it is, and
/// what is selected with the smaller end first.
fn cursor_of(ctx: &egui::Context, id: Id, text: &str) -> (Option<usize>, Option<Range<usize>>) {
    let range = egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range());
    let caret = range.map(|r| byte_of(text, r.primary.index.0));
    let selected = range.map(|r| {
        let chars = r.as_sorted_char_range();
        byte_of(text, chars.start.0)..byte_of(text, chars.end.0)
    });
    (caret, selected)
}

/// Which of the places `found` the Find bar starts at: the first at or
/// after the cursor, or the first of all.
fn nearest(found: &[Range<usize>], caret: usize) -> usize {
    let at = found.partition_point(|r| r.start < caret);
    if at < found.len() { at } else { 0 }
}

/// Writes the suggestion `picked` of `list` into `text` and puts the
/// cursor after it. Says whether it did.
fn taken(
    ctx: &egui::Context,
    id: Id,
    text: &mut String,
    list: &Suggestions,
    picked: usize,
) -> bool {
    let Some(item) = list.items.get(picked) else {
        return false;
    };
    let range = list.replace.clone();
    if text.get(range.clone()).is_none() {
        return false;
    }
    text.replace_range(range.clone(), &item.insert);
    set_cursor(ctx, id, text, range.start + item.insert.len());
    true
}

/// The list of suggestions under the cursor. Gives the one clicked, and
/// where the list is.
fn suggestions(
    ui: &Ui,
    id: Id,
    at: egui::Pos2,
    list: &Suggestions,
    popup: &Popup,
) -> (Option<usize>, egui::Rect) {
    let mut clicked = None;
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(at + egui::vec2(0.0, 2.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(220.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        let layout = egui::Layout::top_down_justified(egui::Align::Min);
                        ui.with_layout(layout, |ui| {
                            for (i, item) in list.items.iter().enumerate() {
                                let kind = egui::RichText::new(&item.kind).weak();
                                let row = egui::Button::selectable(i == popup.picked, &item.label)
                                    .right_text(kind);
                                let r = ui.add(row);
                                if i == popup.picked && popup.moved {
                                    r.scroll_to_me(None);
                                }
                                if r.clicked() {
                                    clicked = Some(i);
                                }
                            }
                        });
                    });
            });
        });
    (clicked, area.response.rect)
}

/// The number of each line, in the strip left of the text.
fn line_numbers(ui: &Ui, strip: egui::Rect, o: &egui::text_edit::TextEditOutput, look: &Look) {
    let clip = ui.clip_rect();
    let painter = ui.painter();
    let color = ui.visuals().weak_text_color();
    let right = strip.right() - 6.0;
    let mut line = 0;
    let mut starts = true;
    for row in &o.galley.rows {
        // A long line that goes on below has one number, at its start.
        if std::mem::replace(&mut starts, row.ends_with_newline) {
            line += 1;
            let top = o.galley_pos.y + row.pos.y;
            if top > clip.bottom() {
                break;
            }
            if top + row.row.size.y >= clip.top() {
                painter.text(
                    egui::pos2(right, top),
                    egui::Align2::RIGHT_TOP,
                    line,
                    look.font.clone(),
                    color,
                );
            }
        }
    }
}

/// Brings the place the Find bar is at into sight and selects it, so
/// that the cursor is there when the bar closes.
fn scroll_to_found(
    ui: &Ui,
    id: Id,
    o: &egui::text_edit::TextEditOutput,
    colour: Option<(u64, Colour<'_>)>,
    find: &Find,
    reveal: &mut bool,
) {
    if !std::mem::take(reveal) || !find.open {
        return;
    }
    let text = o.galley.text();
    // As the text is now, after what was typed or replaced in this frame.
    let found = laid(ui.ctx(), id, text, colour, find).found;
    let Some(r) = found.get(find.at.min(found.len().saturating_sub(1))) else {
        return;
    };
    let from = o
        .galley
        .pos_from_cursor(CCursor::new(chars_to(text, r.start)));
    let to = o
        .galley
        .pos_from_cursor(CCursor::new(chars_to(text, r.end)));
    let rect = from.union(to).translate(o.galley_pos.to_vec2());
    ui.scroll_to_rect(rect.expand(24.0), None);
    // A text box without the keyboard keeps only where its cursor is.
    // That is the start of the place, so that a search from the cursor
    // finds this place again.
    select_towards(ui.ctx(), id, text, r.clone(), false);
}

/// What the user asked of the Find bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Next,
    Previous,
    Replace,
    ReplaceAll,
    Close,
}

/// The Find bar over the text: the needle, how it is held against the
/// text, how many places it is found in, and the line to replace.
fn find_bar(
    ui: &mut Ui,
    (needle_id, with_id): (Id, Id),
    find: &mut Find,
    count: usize,
    editable: bool,
) -> Option<Act> {
    let mut act = None;
    let enter = |ui: &Ui, r: &Response| r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let escape = |ui: &Ui, r: &Response| r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
    ui.horizontal(|ui| {
        let r = ui
            .add(
                egui::TextEdit::singleline(&mut find.search.needle)
                    .id(needle_id)
                    .hint_text("Find")
                    .desired_width(180.0),
            )
            .accessible_name("Find");
        if std::mem::take(&mut find.focus) {
            r.request_focus();
        }
        if enter(ui, &r) {
            act = Some(match ui.input(|i| i.modifiers.shift) {
                true => Act::Previous,
                false => Act::Next,
            });
            r.request_focus();
        }
        if escape(ui, &r) {
            act = Some(Act::Close);
        }
        ui.toggle_value(&mut find.search.case, "Aa")
            .on_hover_text("Tell capital and small letters apart");
        ui.toggle_value(&mut find.search.word, "\"w\"")
            .on_hover_text("Find whole words only");
        let says = match (find.search.needle.is_empty(), count) {
            (true, _) => String::new(),
            (false, 0) => "Not found".to_owned(),
            (false, n) if n >= MOST_FOUND => format!("{} of {n} or more", find.at.min(n - 1) + 1),
            (false, n) => format!("{} of {n}", find.at.min(n - 1) + 1),
        };
        ui.label(says);
        if !find.said.is_empty() {
            ui.weak(&find.said);
        }
        ui.add_enabled_ui(count > 0, |ui| {
            if ui
                .button("⏶")
                .on_hover_text("The place before (Shift+Enter)")
                .clicked()
            {
                act = Some(Act::Previous);
            }
            if ui
                .button("⏷")
                .on_hover_text("The next place (Enter)")
                .clicked()
            {
                act = Some(Act::Next);
            }
        });
        if ui
            .button("✖")
            .on_hover_text("Close the Find bar (Esc)")
            .clicked()
        {
            act = Some(Act::Close);
        }
    });
    if find.replacing && editable {
        ui.horizontal(|ui| {
            let r = ui
                .add(
                    egui::TextEdit::singleline(&mut find.with)
                        .id(with_id)
                        .hint_text("Replace with")
                        .desired_width(180.0),
                )
                .accessible_name("Replace with");
            if enter(ui, &r) {
                act = Some(Act::Replace);
                r.request_focus();
            }
            if escape(ui, &r) {
                act = Some(Act::Close);
            }
            ui.add_enabled_ui(count > 0, |ui| {
                if ui
                    .button("Replace")
                    .on_hover_text("Replace this place and go to the next (Enter)")
                    .clicked()
                {
                    act = Some(Act::Replace);
                }
                if ui
                    .button("Replace all")
                    .on_hover_text("Replace every place that is found")
                    .clicked()
                {
                    act = Some(Act::ReplaceAll);
                }
            });
        });
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(needle: &str, case: bool, word: bool) -> Search {
        Search {
            needle: needle.to_owned(),
            case,
            word,
        }
    }

    #[test]
    fn a_needle_is_found_with_and_without_its_capitals() {
        let text = "Select name, NAME from names";
        assert_eq!(
            find_all(text, &search("name", false, false)),
            [7..11, 13..17, 23..27]
        );
        assert_eq!(
            find_all(text, &search("name", true, false)),
            [7..11, 23..27]
        );
        assert_eq!(
            find_all(text, &search("name", false, true)),
            [7..11, 13..17]
        );
        assert_eq!(find_all(text, &search("", false, false)), []);
        assert_eq!(find_all(text, &search("order", false, false)), []);
    }

    #[test]
    fn letters_of_more_than_one_byte_are_found_whole() {
        let text = "Żółw i żółw, ŻÓŁW";
        let found = find_all(text, &search("żółw", false, false));
        assert_eq!(found.len(), 3);
        for r in &found {
            assert_eq!(text[r.clone()].to_lowercase(), "żółw");
        }
        assert_eq!(find_all(text, &search("żółw", true, false)).len(), 1);
        // A needle that ends inside the text's last letter is not there.
        assert_eq!(find_all("ab", &search("abc", false, false)), []);
        assert_eq!(find_all("aaa", &search("aa", false, false)).len(), 1);
    }

    #[test]
    fn no_more_places_are_found_than_the_most() {
        let text = "a".repeat(MOST_FOUND + 10);
        assert_eq!(find_all(&text, &search("a", true, false)).len(), MOST_FOUND);
    }

    #[test]
    fn every_place_found_is_replaced() {
        let text = "a = b and a = c";
        let found = find_all(text, &search("a", true, true));
        assert_eq!(replace_all(text, &found, "left"), "left = b and left = c");
        assert_eq!(replace_all(text, &[], "x"), text);
    }

    #[test]
    fn a_problem_without_a_length_marks_the_word_it_is_at() {
        let text = "select nme from t";
        assert_eq!(marked(text, &(7..7)), 7..10);
        assert_eq!(marked(text, &(9..9)), 7..10);
        assert_eq!(marked(text, &(10..10)), 7..10);
        assert_eq!(marked(text, &(7..9)), 7..9);
        // At a sign, the sign; past the end, the last word.
        assert_eq!(marked("a + + b", &(4..4)), 4..5);
        assert_eq!(marked("select a from  ", &(15..15)), 9..13);
        assert_eq!(marked("f(a,", &(4..4)), 3..4);
        assert_eq!(marked("", &(0..0)), 0..0);
        // A place past the end or inside a letter is not a panic.
        assert_eq!(marked("żó", &(1..1)), 0..4);
        assert_eq!(marked("ab", &(9..12)), 0..2);
    }

    fn look() -> Look {
        Look {
            font: FontId::monospace(12.0),
            plain: Color32::WHITE,
            code: theme::builtins()[0].colors().code,
            error: Color32::RED,
            found: Color32::DARK_BLUE,
            found_now: Color32::BLUE,
        }
    }

    #[test]
    fn a_text_is_cut_where_its_look_changes() {
        let look = look();
        let text = "select 'a' from t";
        let spans = [
            Span {
                end: 6,
                ink: Ink::Keyword,
            },
            Span {
                end: 7,
                ink: Ink::Plain,
            },
            Span {
                end: 10,
                ink: Ink::String,
            },
        ];
        let found = [8..9, 16..17];
        let wrong = [Range { start: 11, end: 15 }];
        let job = job(text, &spans, &wrong, &found, Some(1), &look);
        let parts: Vec<(&str, Color32)> = (job.sections.iter())
            .map(|s| {
                (
                    &text[s.byte_range.start.0..s.byte_range.end.0],
                    s.format.color,
                )
            })
            .collect();
        assert_eq!(
            parts,
            [
                ("select", look.code.keyword),
                (" ", look.plain),
                ("'", look.code.string),
                ("a", look.code.string),
                ("'", look.code.string),
                (" ", look.plain),
                ("from", look.plain),
                (" ", look.plain),
                ("t", look.plain),
            ]
        );
        let back: Vec<Color32> = job.sections.iter().map(|s| s.format.background).collect();
        assert_eq!(back[3], look.found);
        assert_eq!(back[8], look.found_now);
        assert_eq!(back[0], Color32::TRANSPARENT);
        assert_eq!(job.sections[6].format.underline.color, look.error);
        assert_eq!(job.sections[5].format.underline, Stroke::NONE);
    }

    fn job_of(text: &str, spans: &[Span], look: &Look) -> LayoutJob {
        job(text, spans, &[], &[], None, look)
    }

    #[test]
    fn spans_that_do_not_fit_the_text_are_drawn_all_the_same() {
        let look = look();
        // Ends past the text and inside a letter, as after a change the
        // reader has not seen yet: a letter has the ink of the span its
        // first byte is in.
        let spans = [
            Span {
                end: 1,
                ink: Ink::Color(Color32::GOLD),
            },
            Span {
                end: 90,
                ink: Ink::Comment,
            },
        ];
        let job = job("żó", &spans, &[], &[], None, &look);
        assert_eq!(job.text, "żó");
        assert_eq!(job.sections.len(), 1);
        assert_eq!(job.sections[0].format.color, Color32::GOLD);
        let job = job_of("a # b", &spans[1..], &look);
        assert_eq!(job.sections[0].format.color, look.code.comment);
        let inks = [
            Ink::Number,
            Ink::Type,
            Ink::Function,
            Ink::Tag,
            Ink::Attribute,
        ];
        let colors: std::collections::BTreeSet<[u8; 4]> = (inks.iter())
            .map(|ink| ink.color(&look.code, look.plain).to_array())
            .collect();
        assert_eq!(colors.len(), inks.len());
    }

    #[test]
    fn the_find_bar_starts_at_the_place_after_the_cursor() {
        let found = [2..4, 10..12, 20..22];
        assert_eq!(nearest(&found, 0), 0);
        assert_eq!(nearest(&found, 5), 1);
        assert_eq!(nearest(&found, 10), 1);
        assert_eq!(nearest(&found, 30), 0);
        assert_eq!(nearest(&[], 3), 0);
    }

    #[test]
    fn letters_and_bytes_are_counted_apart() {
        let text = "żółw x";
        assert_eq!(chars_to(text, 7), 4);
        assert_eq!(byte_of(text, 4), 7);
        assert_eq!(byte_of(text, 99), text.len());
        assert_eq!(chars_to(text, 99), 6);
    }
}
