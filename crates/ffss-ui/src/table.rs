//! A table of rows and columns of text: the result of a query, the rows
//! of a file, a list with several things to say about each entry.
//!
//! The app says what the columns are ([`Column`]) and gives the text of
//! a cell when it is asked ([`Rows`]); the table draws only the cells in
//! sight, so a million rows and three hundred columns cost no more than
//! what fits on the screen. From the table the user gets:
//!
//! - cells picked with the mouse or the arrows, as a block, and copied
//!   as text that a spreadsheet takes (tabs between cells);
//! - the rows ordered by a column, by a click on its heading;
//! - columns made wider and narrower at the edge of a heading, moved by
//!   dragging a heading, and hidden from the menu of the headings;
//! - a value too long for its cell shown whole under the pointer, and in
//!   a window of its own on a double click.
//!
//! What the user set up (widths, order, hidden columns, the ordering) is
//! in a [`TableState`] that the app owns and can keep between runs. It
//! names columns by their [`Column::key`], so it still fits when the
//! columns of the table change.
//!
//! Nothing here changes the data. A table knows two ways to count: a row
//! and a column of the app's ([`Cell`]), and a place on the screen, which
//! differs once the rows are ordered or the columns moved.
//! [`TableOutput::row`] and [`TableOutput::column`] turn a place into
//! the app's own.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::ops::RangeInclusive;
use std::sync::Arc;

use egui::{
    Align2, Color32, FontId, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Ui, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::theme;

/// A column of a table.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Column {
    /// What the user's setup knows the column by. It stays the same when
    /// the heading is worded anew.
    pub key: String,
    /// The heading.
    pub name: String,
    /// A second, smaller line under the heading, as the type of the
    /// values. Empty for none.
    pub note: String,
    /// The values are numbers: they stand at the right of their cells
    /// and are ordered by their size.
    pub number: bool,
}

impl Column {
    /// A column of text whose key is its heading.
    pub fn new(name: impl Into<String>) -> Column {
        let name = name.into();
        Column {
            key: name.clone(),
            name,
            note: String::new(),
            number: false,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Column {
        self.key = key.into();
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Column {
        self.note = note.into();
        self
    }

    pub fn number(mut self, number: bool) -> Column {
        self.number = number;
        self
    }
}

/// The rows of a table, asked cell by cell for what is in sight.
pub trait Rows {
    /// How many rows there are.
    fn count(&self) -> usize;

    /// What the cell says. None is a cell without a value, which the
    /// table draws as the word the app has for it ([`Table::null`]).
    fn text(&self, row: usize, column: usize) -> Option<Cow<'_, str>>;

    /// A background of the cell's own, as a mark the user left on it.
    fn fill(&self, _row: usize, _column: usize) -> Option<Color32> {
        None
    }

    /// A colour for the cell's text other than the usual.
    fn ink(&self, _row: usize, _column: usize) -> Option<Color32> {
        None
    }
}

impl<R: AsRef<[Option<String>]>> Rows for Vec<R> {
    fn count(&self) -> usize {
        self.len()
    }

    fn text(&self, row: usize, column: usize) -> Option<Cow<'_, str>> {
        let cell = self.get(row)?.as_ref().get(column)?;
        cell.as_deref().map(Cow::Borrowed)
    }
}

impl<R: AsRef<[Option<String>]>> Rows for &[R] {
    fn count(&self) -> usize {
        self.len()
    }

    fn text(&self, row: usize, column: usize) -> Option<Cow<'_, str>> {
        let cell = self.get(row)?.as_ref().get(column)?;
        cell.as_deref().map(Cow::Borrowed)
    }
}

/// A cell as the app counts: a row of [`Rows`] and a column of the
/// columns given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
}

/// The column the rows are ordered by.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sort {
    /// The [`Column::key`].
    pub key: String,
    /// The greatest first.
    #[serde(default)]
    pub descending: bool,
}

/// The block of cells that is picked, as places on the screen: rows
/// from the top as they are ordered, columns from the left as they are
/// shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub rows: RangeInclusive<usize>,
    pub columns: RangeInclusive<usize>,
}

/// A place on the screen: a row from the top, a column from the left.
type Place = (usize, usize);

/// The cell first pressed and the one the pointer or the arrows went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Picked {
    anchor: Place,
    head: Place,
}

/// What a table works out and keeps while nothing it depends on
/// changes, and what is going on with the mouse. None of it is saved.
#[derive(Debug, Clone, Default)]
struct Work {
    /// Says what `order` was worked out for.
    order_for: u64,
    /// The rows in the order they are shown, where the table orders them.
    order: Option<Arc<Vec<u32>>>,
    /// Says what `usual` was worked out for.
    usual_for: u64,
    /// How wide each column is until the user says otherwise.
    usual: Arc<Vec<f32>>,
    /// A heading that is dragged: its place, and the place it would go.
    moving: Option<(usize, usize)>,
    /// The cell whose value is shown in a window of its own.
    shown: Option<Cell>,
}

impl PartialEq for Work {
    /// Two states are the same when what the user set up is.
    fn eq(&self, _: &Work) -> bool {
        true
    }
}

/// What the user set up in a table, and what is picked in it. The app
/// owns it, one for each table, and can keep it between runs: what is
/// picked is not written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableState {
    /// The widths the user gave, by the key of the column.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    widths: BTreeMap<String, f32>,
    /// The keys in the order the user put the columns. A column that is
    /// not named comes after those that are, in the app's order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    order: Vec<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    hidden: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sort: Option<Sort>,
    #[serde(skip)]
    picked: Option<Picked>,
    #[serde(skip)]
    work: Work,
}

impl TableState {
    /// The column the rows are ordered by.
    pub fn sort(&self) -> Option<&Sort> {
        self.sort.as_ref()
    }

    /// Orders the rows by a column, or by none.
    pub fn set_sort(&mut self, sort: Option<Sort>) {
        if self.sort != sort {
            self.sort = sort;
            self.picked = None;
        }
    }

    /// The block of cells that is picked.
    pub fn selection(&self) -> Option<Selection> {
        let p = self.picked?;
        let span = |a: usize, b: usize| a.min(b)..=a.max(b);
        Some(Selection {
            rows: span(p.anchor.0, p.head.0),
            columns: span(p.anchor.1, p.head.1),
        })
    }

    /// Picks a block of cells, or none.
    pub fn select(&mut self, selection: Option<Selection>) {
        self.picked = selection.map(|s| Picked {
            anchor: (*s.rows.start(), *s.columns.start()),
            head: (*s.rows.end(), *s.columns.end()),
        });
    }

    /// Whether the user hid the column with this key.
    pub fn is_hidden(&self, key: &str) -> bool {
        self.hidden.contains(key)
    }

    /// The width the user gave the column with this key.
    pub fn width(&self, key: &str) -> Option<f32> {
        self.widths.get(key).copied()
    }

    /// Whether the user set nothing up: every column is shown, in the
    /// app's order, as wide as usual, and the rows are not ordered.
    pub fn is_usual(&self) -> bool {
        self.widths.is_empty()
            && self.order.is_empty()
            && self.hidden.is_empty()
            && self.sort.is_none()
    }

    /// Which of `columns` are shown, from the left.
    fn shown(&self, columns: &[Column]) -> Vec<usize> {
        self.arranged(columns)
            .into_iter()
            .filter(|c| !self.hidden.contains(&columns[*c].key))
            .collect()
    }

    /// All of `columns` in the order the user put them, the hidden ones
    /// too.
    fn arranged(&self, columns: &[Column]) -> Vec<usize> {
        let place = |key: &str| self.order.iter().position(|k| k == key);
        let mut all: Vec<usize> = (0..columns.len()).collect();
        // Stable: columns the user never moved keep the app's order.
        all.sort_by_key(|c| place(&columns[*c].key).unwrap_or(usize::MAX));
        all
    }

    /// Moves the shown column at the place `from` to the place `to`
    /// among the shown ones; `to` counts the places before the move, and
    /// one past the last puts it at the end.
    fn move_column(&mut self, columns: &[Column], from: usize, to: usize) {
        let shown = self.shown(columns);
        let Some(&moved) = shown.get(from) else {
            return;
        };
        if to == from || to == from + 1 {
            return;
        }
        let mut all = self.arranged(columns);
        all.retain(|c| *c != moved);
        // Before the column that is at `to` now, or after the last shown.
        let at = match shown.get(to) {
            Some(before) => all.iter().position(|c| c == before),
            None => (shown.last())
                .and_then(|last| all.iter().position(|c| c == last))
                .map(|i| i + 1),
        };
        all.insert(at.unwrap_or(all.len()).min(all.len()), moved);
        self.order = all.iter().map(|c| columns[*c].key.clone()).collect();
        self.picked = None;
    }
}

/// How the rows get their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sorting {
    /// A click on a heading does nothing.
    Off,
    /// The table orders the rows it is given.
    Here,
    /// The app orders the rows: the table only notes the column in
    /// [`TableState::sort`], and the app gives the rows in that order.
    ByApp,
}

/// What ordering a text or a number is compared by.
#[derive(Debug, PartialEq, PartialOrd)]
enum SortKey {
    /// A number sorts before a text that is none.
    Number(f64),
    Text(String),
}

/// The rows in the order of the values of `column`. Cells without a
/// value come last either way, and rows that are equal keep their order.
fn ordered(rows: &dyn Rows, column: usize, number: bool, descending: bool) -> Vec<u32> {
    let key = |row: usize| -> Option<SortKey> {
        let text = rows.text(row, column)?;
        let as_number = number.then(|| text.trim().parse::<f64>().ok()).flatten();
        Some(match as_number.filter(|n| !n.is_nan()) {
            Some(n) => SortKey::Number(n),
            None => SortKey::Text(text.to_lowercase()),
        })
    };
    let keys: Vec<Option<SortKey>> = (0..rows.count()).map(key).collect();
    let mut order: Vec<u32> = (0..rows.count() as u32).collect();
    order.sort_by(|a, b| {
        use std::cmp::Ordering::{Equal, Greater, Less};
        match (&keys[*a as usize], &keys[*b as usize]) {
            (None, None) => Equal,
            (None, Some(_)) => Greater,
            (Some(_), None) => Less,
            (Some(a), Some(b)) => {
                let by = a.partial_cmp(b).unwrap_or(Equal);
                if descending { by.reverse() } else { by }
            }
        }
    });
    order
}

/// A value on one line: a tab or a line break in it would start a new
/// cell where the text is pasted.
fn on_one_line(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

/// The cells of `selection` as text: a line for each row, tabs between
/// the cells, with the headings first when `names` is set. One cell
/// alone is its value as it is.
fn block_text(
    columns: &[Column],
    rows: &dyn Rows,
    shown: &[usize],
    order: Option<&[u32]>,
    selection: &Selection,
    names: bool,
) -> String {
    let source = |place: usize| order.map_or(place, |o| o[place] as usize);
    let picked: Vec<usize> = (selection.columns.clone())
        .filter_map(|c| shown.get(c).copied())
        .collect();
    let last = (*selection.rows.end()).min(rows.count().saturating_sub(1));
    let first = *selection.rows.start();
    if rows.count() == 0 || first > last {
        return match names {
            true => picked
                .iter()
                .map(|c| on_one_line(&columns[*c].name))
                .collect::<Vec<_>>()
                .join("\t"),
            false => String::new(),
        };
    }
    if !names && first == last && picked.len() == 1 {
        return (rows.text(source(first), picked[0])).map_or(String::new(), Cow::into_owned);
    }
    let mut out = String::new();
    if names {
        let line: Vec<String> = (picked.iter())
            .map(|c| on_one_line(&columns[*c].name))
            .collect();
        out.push_str(&line.join("\t"));
        out.push('\n');
    }
    for place in first..=last {
        let row = source(place);
        for (i, column) in picked.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            if let Some(text) = rows.text(row, *column) {
                out.push_str(&on_one_line(&text));
            }
        }
        if place < last {
            out.push('\n');
        }
    }
    out
}

/// No more of a value than this is laid out in a cell: the rest could
/// not be seen in it, and a value can be a whole document.
const MOST_IN_CELL: usize = 300;

/// What a cell draws of a value: its first line, and not all of a long
/// one. Says whether something was left out.
fn in_cell(text: &str) -> (Cow<'_, str>, bool) {
    let line = text.split(['\n', '\r']).next().unwrap_or_default();
    let cut = match line.char_indices().nth(MOST_IN_CELL) {
        Some((at, _)) => &line[..at],
        None => line,
    };
    match cut.len() < text.len() {
        true => (Cow::Owned(format!("{cut}…")), true),
        false => (Cow::Borrowed(text), false),
    }
}

/// How narrow and how wide the user can make a column.
const NARROWEST: f32 = 24.0;
const WIDEST: f32 = 2000.0;
/// How wide a column is at most before the user says so.
const USUAL_WIDEST: f32 = 420.0;
/// How many rows from the top the usual width of a column is read from.
const ROWS_MEASURED: usize = 200;
/// The room between the edge of a cell and its text.
const PAD: f32 = 6.0;

fn hash_of(of: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// How wide each column is until the user says otherwise: as wide as
/// its heading and the values of its first rows, counted in letters of
/// `letter` width.
fn usual_widths(columns: &[Column], rows: &dyn Rows, letter: f32) -> Vec<f32> {
    let measured = rows.count().min(ROWS_MEASURED);
    (columns.iter().enumerate())
        .map(|(c, column)| {
            let values = (0..measured)
                .filter_map(|row| rows.text(row, c))
                .map(|text| in_cell(&text).0.chars().count());
            // The heading has an arrow beside it when the rows are
            // ordered by it.
            let heading = column.name.chars().count() + 2;
            let letters = values.chain([heading, column.note.chars().count()]).max();
            (letters.unwrap_or(4) as f32 * letter + 2.0 * PAD).clamp(48.0, USUAL_WIDEST)
        })
        .collect()
}

/// What happened in a table in a frame.
pub struct TableOutput {
    /// The cells of the table as one widget: it has the keyboard while
    /// the table is the one worked in.
    pub response: Response,
    /// What the user set up has changed, and is worth saving.
    pub changed: bool,
    /// The cell that was clicked.
    pub clicked: Option<Cell>,
    /// The cell that was double-clicked.
    pub double_clicked: Option<Cell>,
    /// What was copied, as it went to the clipboard.
    pub copied: Option<String>,
    /// How tall a row is drawn.
    pub row_height: f32,
    order: Option<Arc<Vec<u32>>>,
    shown: Vec<usize>,
}

impl TableOutput {
    /// The app's row that is drawn at the place `at` from the top.
    pub fn row(&self, at: usize) -> usize {
        match &self.order {
            Some(order) => order.get(at).map_or(at, |row| *row as usize),
            None => at,
        }
    }

    /// The app's column that is drawn at the place `at` from the left.
    pub fn column(&self, at: usize) -> Option<usize> {
        self.shown.get(at).copied()
    }
}

/// What the app adds to the menu of the cells.
type Menu<'a> = &'a mut dyn FnMut(&mut Ui, &Selection);

/// A table. Made with [`Table::new`], set up with the methods, and
/// drawn with [`Table::show`].
pub struct Table<'a> {
    id: Id,
    columns: &'a [Column],
    rows: &'a dyn Rows,
    state: &'a mut TableState,
    name: &'a str,
    null: &'a str,
    numbered: bool,
    striped: bool,
    sorting: Sorting,
    stamp: u64,
    scroll_to: Option<usize>,
    menu: Option<Menu<'a>>,
    font: Option<FontId>,
}

impl<'a> Table<'a> {
    /// A table of `rows` under `columns`. `id` tells it from the other
    /// tables of the window.
    pub fn new(
        id: Id,
        columns: &'a [Column],
        rows: &'a dyn Rows,
        state: &'a mut TableState,
    ) -> Table<'a> {
        Table {
            id,
            columns,
            rows,
            state,
            name: "Table",
            null: "",
            numbered: true,
            striped: true,
            sorting: Sorting::Here,
            stamp: 0,
            scroll_to: None,
            menu: None,
            font: None,
        }
    }

    /// What the table is called, for a screen reader and for the window
    /// of a value.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    /// What a cell without a value says, in the colour of weak text.
    pub fn null(mut self, null: &'a str) -> Self {
        self.null = null;
        self
    }

    /// Whether the number of each row stands before it. A click on a
    /// number picks the row.
    pub fn numbered(mut self, numbered: bool) -> Self {
        self.numbered = numbered;
        self
    }

    /// Whether every other row has a faint background.
    pub fn striped(mut self, striped: bool) -> Self {
        self.striped = striped;
        self
    }

    /// How the rows get their order on a click on a heading.
    pub fn sorting(mut self, sorting: Sorting) -> Self {
        self.sorting = sorting;
        self
    }

    /// A number that changes when the rows do. The order of the rows
    /// and the usual widths are worked out again when it changes, or the
    /// number of rows does; without it, rows that change in place keep
    /// the order they had.
    pub fn stamp(mut self, stamp: u64) -> Self {
        self.stamp = stamp;
        self
    }

    /// Brings the row at this place from the top into sight.
    pub fn scroll_to(mut self, place: Option<usize>) -> Self {
        self.scroll_to = place;
        self
    }

    /// Entries of the app's own in the menu of the cells, under Copy.
    pub fn menu(mut self, menu: Menu<'a>) -> Self {
        self.menu = Some(menu);
        self
    }

    /// The font of the cells, where it is not the font of text.
    pub fn font(mut self, font: FontId) -> Self {
        self.font = Some(font);
        self
    }

    /// Draws the table in all the room there is.
    pub fn show(self, ui: &mut Ui) -> TableOutput {
        let Table {
            id,
            columns,
            rows,
            state,
            name,
            null,
            numbered,
            striped,
            sorting,
            stamp,
            scroll_to,
            mut menu,
            font,
        } = self;
        let before = (
            state.widths.clone(),
            state.order.clone(),
            state.hidden.clone(),
            state.sort.clone(),
        );
        let count = rows.count();
        let font = font.unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
        let small = egui::TextStyle::Small.resolve(ui.style());
        let letter = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let line = ui.fonts_mut(|f| f.row_height(&font));
        let row_height = line + 4.0;
        let noted = columns.iter().any(|c| !c.note.is_empty());
        let head_height = match noted {
            true => line + ui.fonts_mut(|f| f.row_height(&small)) + 6.0,
            false => row_height + 2.0,
        };
        let numbers_width = match numbered {
            true => count.max(1).to_string().len().max(2) as f32 * letter + 2.0 * PAD,
            false => 0.0,
        };

        // The rows in their order, where the table orders them.
        let sort_column = (state.sort.as_ref())
            .and_then(|s| Some((columns.iter().position(|c| c.key == s.key)?, s.descending)));
        let order = match (sorting, sort_column) {
            (Sorting::Here, Some((column, descending))) => {
                let key = hash_of((&columns[column].key, descending, count, stamp));
                if state.work.order_for != key || state.work.order.is_none() {
                    let order = ordered(rows, column, columns[column].number, descending);
                    state.work.order = Some(Arc::new(order));
                    state.work.order_for = key;
                }
                state.work.order.clone()
            }
            _ => {
                state.work.order = None;
                None
            }
        };
        let source = |place: usize| match &order {
            Some(order) => order.get(place).map_or(place, |row| *row as usize),
            None => place,
        };

        // The columns in sight, and how wide each is.
        let usual_key = hash_of((columns, count.min(ROWS_MEASURED), stamp, letter.to_bits()));
        if state.work.usual_for != usual_key || state.work.usual.len() != columns.len() {
            state.work.usual = Arc::new(usual_widths(columns, rows, letter));
            state.work.usual_for = usual_key;
        }
        let usual = state.work.usual.clone();
        let shown = state.shown(columns);
        let widths: Vec<f32> = (shown.iter())
            .map(|c| state.width(&columns[*c].key).unwrap_or(usual[*c]))
            .collect();
        // Where each column starts, and where the last ends.
        let mut starts = Vec::with_capacity(widths.len() + 1);
        let mut across = 0.0;
        for width in &widths {
            starts.push(across);
            across += width;
        }
        starts.push(across);

        // What is picked has to be there.
        if let Some(p) = &mut state.picked {
            if count == 0 || shown.is_empty() {
                state.picked = None;
            } else {
                for place in [&mut p.anchor, &mut p.head] {
                    place.0 = place.0.min(count - 1);
                    place.1 = place.1.min(shown.len() - 1);
                }
            }
        }

        let colors = theme::colors(ui.ctx());
        let mut out = TableOutput {
            response: ui.response(),
            changed: false,
            clicked: None,
            double_clicked: None,
            copied: None,
            row_height,
            order: order.clone(),
            shown: shown.clone(),
        };
        let mut copy: Option<bool> = None;

        egui::ScrollArea::both()
            .id_salt(id)
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let origin = ui.max_rect().min;
                let size = vec2(
                    numbers_width + across,
                    head_height + count as f32 * row_height,
                );
                ui.allocate_rect(Rect::from_min_size(origin, size), Sense::hover());
                // What of the table is on the screen: the headings stay
                // at its top and the numbers at its left while the cells
                // scroll under them.
                let view = viewport.translate(origin.to_vec2());
                let head = Rect::from_min_max(view.min, pos2(view.max.x, view.min.y + head_height));
                let numbers = Rect::from_min_max(
                    pos2(view.min.x, head.max.y),
                    pos2(view.min.x + numbers_width, view.max.y),
                );
                let body = Rect::from_min_max(pos2(numbers.max.x, head.max.y), view.max);
                let left = origin.x + numbers_width;
                let top = origin.y + head_height;
                let cell_rect = |(row, column): Place| {
                    Rect::from_min_max(
                        pos2(left + starts[column], top + row as f32 * row_height),
                        pos2(left + starts[column + 1], top + (row + 1) as f32 * row_height),
                    )
                };
                // The rows and the columns that have a part in sight.
                let first_row = ((body.top() - top) / row_height).floor().max(0.0) as usize;
                let last_row = (((body.bottom() - top) / row_height).ceil().max(0.0) as usize)
                    .min(count);
                let first_column = starts[..shown.len()]
                    .partition_point(|start| left + start + 0.0 <= body.left())
                    .saturating_sub(1);
                let last_column =
                    starts[..shown.len()].partition_point(|start| left + start < body.right());
                // The place under a point of the cells.
                let place_at = |pos: Pos2| -> Option<Place> {
                    if count == 0 || shown.is_empty() {
                        return None;
                    }
                    let row = (((pos.y - top) / row_height).floor().max(0.0) as usize)
                        .min(count - 1);
                    let x = pos.x - left;
                    let column = (starts[1..shown.len()].partition_point(|start| *start <= x))
                        .min(shown.len() - 1);
                    Some((row, column))
                };

                if let Some(place) = scroll_to.filter(|place| *place < count) {
                    let mut rect = cell_rect((place, 0));
                    rect.min.y -= head_height;
                    rect.max.x = rect.min.x;
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }

                // The cells as one widget.
                let cells = numbers.union(body);
                let r = ui.interact(cells, id.with("cells"), Sense::click_and_drag());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Table, true, name));
                let pointer = r.interact_pointer_pos();
                let pressed = ui.input(|i| i.pointer.any_pressed());
                let extend = ui.input(|i| i.modifiers.shift);
                if let (true, true, Some(pos)) = (r.is_pointer_button_down_on(), pressed, pointer)
                    && let Some(at) = place_at(pos)
                {
                    r.request_focus();
                    let secondary = ui.input(|i| i.pointer.secondary_down());
                    let on_number = pos.x < numbers.right();
                    let inside = state.selection().is_some_and(|s| {
                        s.rows.contains(&at.0) && (on_number || s.columns.contains(&at.1))
                    });
                    if secondary && inside {
                        // The menu is for what is picked already.
                    } else if on_number {
                        // A number picks its row, and with Shift the
                        // rows from the one picked before.
                        let from = (state.picked.filter(|_| extend)).map_or(at.0, |p| p.anchor.0);
                        state.picked = Some(Picked {
                            anchor: (from, 0),
                            head: (at.0, shown.len() - 1),
                        });
                    } else {
                        let anchor = (state.picked.filter(|_| extend)).map_or(at, |p| p.anchor);
                        state.picked = Some(Picked { anchor, head: at });
                    }
                }
                if r.dragged_by(egui::PointerButton::Primary)
                    && let (Some(pos), Some(p)) = (pointer, &mut state.picked)
                    && let Some(at) = place_at(pos)
                {
                    // A drag that started on a number picks whole rows.
                    let rows_only = p.anchor.1 == 0
                        && p.head.1 == shown.len() - 1
                        && pos.x < numbers.right();
                    p.head = match rows_only {
                        true => (at.0, shown.len() - 1),
                        false => at,
                    };
                    // Past an edge the table follows the pointer.
                    let past = |at: f32, range: egui::Rangef| match () {
                        () if at < range.min => row_height,
                        () if at > range.max => -row_height,
                        () => 0.0,
                    };
                    let delta = vec2(past(pos.x, body.x_range()), past(pos.y, body.y_range()));
                    if delta != egui::Vec2::ZERO {
                        ui.scroll_with_delta(delta);
                    }
                }
                let place_to_cell = |at: Place| Cell {
                    row: source(at.0),
                    column: shown[at.1],
                };
                if let Some(at) = pointer.and_then(&place_at) {
                    if r.clicked() {
                        out.clicked = Some(place_to_cell(at));
                    }
                    if r.double_clicked() && pointer.is_some_and(|p| p.x >= numbers.right()) {
                        out.double_clicked = Some(place_to_cell(at));
                        state.work.shown = Some(place_to_cell(at));
                    }
                }

                // The keys, while the table has the keyboard.
                if r.has_focus() && count > 0 && !shown.is_empty() {
                    let arrows = egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    };
                    ui.memory_mut(|m| m.set_focus_lock_filter(r.id, arrows));
                    let page = ((body.height() / row_height).floor() as usize).max(1);
                    let moved = ui.input_mut(|i| {
                        let mut step: Option<(isize, isize)> = None;
                        let mut to: Option<Place> = None;
                        let head = state.picked.map_or((0, 0), |p| p.head);
                        let ends = (count - 1, shown.len() - 1);
                        let all = i.modifiers.command;
                        for (key, by) in [
                            (Key::ArrowUp, (-1, 0)),
                            (Key::ArrowDown, (1, 0)),
                            (Key::ArrowLeft, (0, -1)),
                            (Key::ArrowRight, (0, 1)),
                            (Key::PageUp, (-(page as isize), 0)),
                            (Key::PageDown, (page as isize, 0)),
                        ] {
                            if i.key_pressed(key) {
                                step = Some(by);
                            }
                        }
                        if i.key_pressed(Key::Home) {
                            to = Some(if all { (0, 0) } else { (head.0, 0) });
                        }
                        if i.key_pressed(Key::End) {
                            to = Some(if all { ends } else { (head.0, ends.1) });
                        }
                        if i.consume_key(Modifiers::COMMAND, Key::A) {
                            state.picked = Some(Picked {
                                anchor: (0, 0),
                                head: ends,
                            });
                        }
                        let to = to.or(step.map(|(rows, columns)| {
                            (
                                head.0.saturating_add_signed(rows).min(ends.0),
                                head.1.saturating_add_signed(columns).min(ends.1),
                            )
                        }));
                        to.map(|to| (to, i.modifiers.shift))
                    });
                    if let Some((to, extend)) = moved {
                        let anchor = (state.picked.filter(|_| extend)).map_or(to, |p| p.anchor);
                        state.picked = Some(Picked { anchor, head: to });
                        // Into sight, clear of the headings and numbers.
                        let mut rect = cell_rect(to);
                        rect.min -= vec2(numbers_width, head_height);
                        ui.scroll_to_rect(rect, None);
                    }
                    if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                        copy = Some(false);
                    }
                }

                // The cells.
                let visuals = ui.visuals().clone();
                let selection = state.selection();
                let picked_fill = visuals.selection.bg_fill.gamma_multiply(0.55);
                let text_color = visuals.text_color();
                let weak = visuals.weak_text_color();
                let painter = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
                let mut cut_under_pointer: Option<String> = None;
                let hover = r.hover_pos().filter(|p| body.contains(*p));
                for place in first_row..last_row {
                    let row = source(place);
                    let y = top + place as f32 * row_height;
                    let across_row =
                        Rect::from_min_max(pos2(body.left(), y), pos2(body.right(), y + row_height));
                    if striped && place % 2 == 1 {
                        painter.rect_filled(across_row, 0.0, visuals.faint_bg_color);
                    }
                    let in_sight = shown.iter().enumerate();
                    let in_sight = in_sight.take(last_column).skip(first_column);
                    for (at, &column) in in_sight {
                        let rect = cell_rect((place, at));
                        if let Some(fill) = rows.fill(row, column) {
                            painter.rect_filled(rect, 0.0, fill);
                        }
                        let picked = (selection.as_ref())
                            .is_some_and(|s| s.rows.contains(&place) && s.columns.contains(&at));
                        if picked {
                            painter.rect_filled(rect, 0.0, picked_fill);
                        }
                        let value = rows.text(row, column);
                        let (text, cut, color) = match &value {
                            Some(text) => {
                                let (text, cut) = in_cell(text);
                                (text, cut, rows.ink(row, column).unwrap_or(text_color))
                            }
                            None => (Cow::Borrowed(null), false, weak),
                        };
                        if text.is_empty() {
                            continue;
                        }
                        let galley = painter.layout_no_wrap(text.into_owned(), font.clone(), color);
                        let room = rect.width() - 2.0 * PAD;
                        let wide = galley.size().x > room;
                        // A number stands at the right, unless it is too
                        // long: then its start is what is read.
                        let x = match columns[column].number && !wide {
                            true => rect.right() - PAD - galley.size().x,
                            false => rect.left() + PAD,
                        };
                        let inner = rect.shrink2(vec2(PAD - 2.0, 0.0));
                        (painter.with_clip_rect(inner.intersect(painter.clip_rect())))
                            .galley(pos2(x, y + 2.0), galley, color);
                        if (wide || cut)
                            && hover.is_some_and(|p| rect.contains(p))
                            && let Some(value) = &value
                        {
                            cut_under_pointer = Some(value.chars().take(2000).collect());
                        }
                    }
                }
                // The cell the arrows are at.
                if let Some(p) = state.picked
                    && r.has_focus()
                {
                    let stroke = egui::Stroke::new(1.0, colors.accent);
                    painter.rect_stroke(
                        cell_rect(p.head).shrink(0.5),
                        0.0,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                }

                // The numbers of the rows.
                if numbered {
                    let painter = ui
                        .painter()
                        .with_clip_rect(numbers.intersect(ui.clip_rect()));
                    for place in first_row..last_row {
                        let y = top + place as f32 * row_height;
                        let rect = Rect::from_min_max(
                            pos2(numbers.left(), y),
                            pos2(numbers.right(), y + row_height),
                        );
                        let whole = (selection.as_ref()).is_some_and(|s| {
                            s.rows.contains(&place)
                                && *s.columns.start() == 0
                                && *s.columns.end() + 1 == shown.len()
                        });
                        if whole {
                            painter.rect_filled(rect, 0.0, picked_fill);
                        }
                        painter.text(
                            pos2(rect.right() - PAD, y + 2.0),
                            Align2::RIGHT_TOP,
                            source(place) + 1,
                            font.clone(),
                            weak,
                        );
                    }
                    painter.vline(
                        numbers.right(),
                        numbers.y_range(),
                        visuals.widgets.noninteractive.bg_stroke,
                    );
                }

                // The headings.
                let painter = ui.painter().with_clip_rect(head.intersect(ui.clip_rect()));
                painter.hline(
                    head.x_range(),
                    head.bottom(),
                    visuals.widgets.noninteractive.bg_stroke,
                );
                if numbered {
                    let corner =
                        Rect::from_min_max(head.min, pos2(numbers.right(), head.bottom()));
                    let all = ui
                        .interact(corner, id.with("corner"), Sense::click())
                        .on_hover_text("Pick every cell");
                    painter.text(
                        pos2(corner.right() - PAD, corner.center().y),
                        Align2::RIGHT_CENTER,
                        "#",
                        font.clone(),
                        weak,
                    );
                    if all.clicked() && count > 0 && !shown.is_empty() {
                        state.picked = Some(Picked {
                            anchor: (0, 0),
                            head: (count - 1, shown.len() - 1),
                        });
                        r.request_focus();
                    }
                }
                let headings = Rect::from_min_max(pos2(body.left(), head.top()), head.max);
                let head_painter = painter.with_clip_rect(headings.intersect(painter.clip_rect()));
                let mut act: Option<HeadAct> = None;
                for at in first_column..last_column {
                    let column = &columns[shown[at]];
                    let rect = Rect::from_min_max(
                        pos2(left + starts[at], head.top()),
                        pos2(left + starts[at + 1], head.bottom()),
                    );
                    let sense = Sense::click_and_drag();
                    let hr = ui.interact(rect.intersect(headings), id.with(("head", &column.key)), sense);
                    hr.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, &column.name)
                    });
                    let sorted = (state.sort.as_ref())
                        .filter(|s| s.key == column.key)
                        .map(|s| s.descending);
                    let label = match sorted {
                        Some(false) => format!("{} ⏶", column.name),
                        Some(true) => format!("{} ⏷", column.name),
                        None => column.name.clone(),
                    };
                    let inner = rect.shrink2(vec2(PAD - 2.0, 0.0));
                    let clipped = head_painter.with_clip_rect(inner.intersect(head_painter.clip_rect()));
                    let strong = visuals.strong_text_color();
                    let name = clipped.layout_no_wrap(label, font.clone(), strong);
                    let right = column.number && name.size().x <= rect.width() - 2.0 * PAD;
                    let x = |width: f32| match right {
                        true => rect.right() - PAD - width,
                        false => rect.left() + PAD,
                    };
                    let name_y = match noted {
                        true => rect.top() + 2.0,
                        false => rect.center().y - name.size().y / 2.0,
                    };
                    let name_height = name.size().y;
                    clipped.galley(pos2(x(name.size().x), name_y), name, strong);
                    if !column.note.is_empty() {
                        let note = clipped.layout_no_wrap(column.note.clone(), small.clone(), weak);
                        clipped.galley(pos2(x(note.size().x), name_y + name_height), note, weak);
                    }
                    if hr.hovered() && !hr.dragged() {
                        head_painter.rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill.gamma_multiply(0.3));
                    }
                    let hint = match sorting {
                        Sorting::Off => "Drag to move the column; right-click for more",
                        _ => "Click to order the rows by this column; drag to move it; right-click for more",
                    };
                    let said = match column.note.is_empty() {
                        true => format!("{}\n{hint}", column.name),
                        false => format!("{} ({})\n{hint}", column.name, column.note),
                    };
                    let hr = hr.on_hover_text(said);
                    if hr.clicked() && sorting != Sorting::Off {
                        act = Some(HeadAct::Sort(at));
                    }
                    if hr.dragged()
                        && let Some(pos) = hr.interact_pointer_pos()
                    {
                        // The place whose middle the pointer has passed.
                        let x = pos.x - left;
                        let to = (0..shown.len())
                            .filter(|c| (starts[*c] + starts[*c + 1]) / 2.0 < x)
                            .count();
                        state.work.moving = Some((at, to));
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    if hr.drag_stopped()
                        && let Some((from, to)) = state.work.moving.take()
                    {
                        act = Some(HeadAct::Move(from, to));
                    }
                    hr.context_menu(|ui| {
                        if let Some(asked) = head_menu(ui, columns, state, shown[at]) {
                            act = Some(asked);
                        }
                    });
                }
                if let Some((from, to)) = state.work.moving
                    && to != from
                    && to != from + 1
                {
                    let x = left + starts[to.min(shown.len())];
                    let stroke = egui::Stroke::new(2.0, colors.accent);
                    head_painter.vline(x, head.y_range(), stroke);
                }
                // The edges between the headings, over the headings.
                for at in first_column..last_column {
                    let key = &columns[shown[at]].key;
                    let x = left + starts[at + 1];
                    let grip = Rect::from_min_max(pos2(x - 3.0, head.top()), pos2(x + 3.0, head.bottom()));
                    if !headings.intersects(grip) {
                        continue;
                    }
                    let edge = ui
                        .interact(grip.intersect(headings.expand2(vec2(3.0, 0.0))), id.with(("edge", key)), Sense::click_and_drag())
                        .on_hover_text("Drag to make the column wider or narrower; double-click for its usual width");
                    if edge.hovered() || edge.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    let line = match edge.hovered() || edge.dragged() {
                        true => egui::Stroke::new(2.0, colors.accent),
                        false => visuals.widgets.noninteractive.bg_stroke,
                    };
                    head_painter.vline(x, head.y_range(), line);
                    if edge.dragged() {
                        let width = (widths[at] + edge.drag_delta().x).clamp(NARROWEST, WIDEST);
                        state.widths.insert(key.clone(), width);
                    }
                    if edge.double_clicked() {
                        state.widths.remove(key);
                    }
                }
                match act {
                    Some(HeadAct::Sort(at)) => {
                        let key = &columns[shown[at]].key;
                        let next = match state.sort.as_ref().filter(|s| &s.key == key) {
                            None => Some(false),
                            Some(s) if !s.descending => Some(true),
                            Some(_) => None,
                        };
                        state.set_sort(next.map(|descending| Sort {
                            key: key.clone(),
                            descending,
                        }));
                    }
                    Some(HeadAct::Move(from, to)) => state.move_column(columns, from, to),
                    Some(HeadAct::Hide(column)) => {
                        state.hidden.insert(columns[column].key.clone());
                        state.picked = None;
                    }
                    Some(HeadAct::Show(column)) => {
                        state.hidden.remove(&columns[column].key);
                        state.picked = None;
                    }
                    Some(HeadAct::ShowAll) => {
                        state.hidden.clear();
                        state.picked = None;
                    }
                    Some(HeadAct::Usual) => {
                        state.widths.clear();
                        state.order.clear();
                        state.picked = None;
                    }
                    None => {}
                }

                // The menu of the cells.
                let selection = state.selection();
                r.context_menu(|ui| {
                    let Some(selection) = &selection else {
                        ui.weak("Nothing is picked");
                        return;
                    };
                    if ui.button("Copy").clicked() {
                        copy = Some(false);
                        ui.close();
                    }
                    if ui.button("Copy with headings").clicked() {
                        copy = Some(true);
                        ui.close();
                    }
                    if let Some(menu) = menu.as_mut() {
                        ui.separator();
                        menu(ui, selection);
                    }
                });
                out.response = match cut_under_pointer {
                    Some(value) => r.on_hover_text(value),
                    None => r,
                };
            });

        if let (Some(names), Some(selection)) = (copy, state.selection()) {
            let text = block_text(
                columns,
                rows,
                &shown,
                order.as_deref().map(|o| &o[..]),
                &selection,
                names,
            );
            ui.ctx().copy_text(text.clone());
            out.copied = Some(text);
        }
        value_window(ui.ctx(), id, name, columns, rows, &mut state.work.shown);
        let after = (&state.widths, &state.order, &state.hidden, &state.sort);
        out.changed = (&before.0, &before.1, &before.2, &before.3) != after;
        out
    }
}

/// What the user asked of the headings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeadAct {
    /// Order the rows by the column at this place.
    Sort(usize),
    /// Move the column at the first place to the second.
    Move(usize, usize),
    Hide(usize),
    Show(usize),
    ShowAll,
    /// The widths and the order as they were before the user changed
    /// them.
    Usual,
}

/// The menu of a heading: hiding its column, and bringing back what was
/// hidden or changed.
fn head_menu(
    ui: &mut Ui,
    columns: &[Column],
    state: &TableState,
    column: usize,
) -> Option<HeadAct> {
    let mut act = None;
    let shown = columns.len() - columns.iter().filter(|c| state.is_hidden(&c.key)).count();
    let hide = format!("Hide \"{}\"", columns[column].name);
    if ui.add_enabled(shown > 1, egui::Button::new(hide)).clicked() {
        act = Some(HeadAct::Hide(column));
        ui.close();
    }
    crate::long_list::submenu(ui, "Columns", |ui| {
        let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
        crate::long_list::rows(ui, "table-columns", &names, |ui, c| {
            let mut on = !state.is_hidden(&columns[c].key);
            // The last column in sight stays.
            let can = !on || shown > 1;
            if ui
                .add_enabled(can, egui::Checkbox::new(&mut on, names[c]))
                .changed()
            {
                act = Some(match on {
                    true => HeadAct::Show(c),
                    false => HeadAct::Hide(c),
                });
            }
        });
    });
    if ui
        .add_enabled(
            !state.hidden.is_empty(),
            egui::Button::new("Show all columns"),
        )
        .clicked()
    {
        act = Some(HeadAct::ShowAll);
        ui.close();
    }
    let changed = !state.widths.is_empty() || !state.order.is_empty();
    if ui
        .add_enabled(changed, egui::Button::new("Usual widths and order"))
        .clicked()
    {
        act = Some(HeadAct::Usual);
        ui.close();
    }
    act
}

/// The window that shows one value whole.
fn value_window(
    ctx: &egui::Context,
    id: Id,
    name: &str,
    columns: &[Column],
    rows: &dyn Rows,
    shown: &mut Option<Cell>,
) {
    let Some(cell) = *shown else { return };
    let Some(column) = columns.get(cell.column).filter(|_| cell.row < rows.count()) else {
        *shown = None;
        return;
    };
    let value = rows.text(cell.row, cell.column);
    let mut open = true;
    egui::Window::new(format!("{}, row {}", column.name, cell.row + 1))
        .id(id.with("value"))
        .open(&mut open)
        .collapsible(false)
        .default_size([480.0, 320.0])
        .default_pos(crate::widgets::dialog_pos(ctx))
        .pivot(Align2::CENTER_TOP)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.weak(name);
                if let Some(value) = &value {
                    ui.weak(match value.chars().count() {
                        1 => "1 letter".to_owned(),
                        n => format!("{n} letters"),
                    });
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(value.to_string());
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| match &value {
                    Some(value) => {
                        let mut text: &str = value;
                        ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .code_editor()
                                .desired_width(f32::INFINITY),
                        );
                    }
                    None => {
                        ui.weak("The cell has no value.");
                    }
                });
        });
    if !open {
        *shown = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns() -> Vec<Column> {
        vec![
            Column::new("name"),
            Column::new("Amount")
                .key("amount")
                .number(true)
                .note("decimal"),
            Column::new("city"),
        ]
    }

    fn rows() -> Vec<Vec<Option<String>>> {
        let row = |a: &str, b: Option<&str>, c: &str| {
            vec![Some(a.to_owned()), b.map(str::to_owned), Some(c.to_owned())]
        };
        vec![
            row("beta", Some("10"), "Oslo"),
            row("Alpha", Some("9"), "Rome"),
            row("gamma", None, "Bern"),
            row("delta", Some("-2.5"), "Rome"),
        ]
    }

    #[test]
    fn rows_are_ordered_by_text_and_by_size_with_empty_cells_last() {
        let rows = rows();
        assert_eq!(ordered(&rows, 0, false, false), [1, 0, 3, 2]);
        assert_eq!(ordered(&rows, 0, false, true), [2, 3, 0, 1]);
        // As numbers 9 comes before 10; as text it would not.
        assert_eq!(ordered(&rows, 1, true, false), [3, 1, 0, 2]);
        assert_eq!(ordered(&rows, 1, true, true), [0, 1, 3, 2]);
        assert_eq!(ordered(&rows, 1, false, false), [3, 0, 1, 2]);
        // Equal values keep the order of the rows.
        assert_eq!(ordered(&rows, 2, false, false), [2, 0, 1, 3]);
        // What is no number in a column of numbers comes after them.
        let mixed = vec![vec![Some("x".to_owned())], vec![Some("3".to_owned())]];
        assert_eq!(ordered(&mixed, 0, true, false), [1, 0]);
    }

    #[test]
    fn a_block_is_copied_with_tabs_between_its_cells() {
        let (columns, rows) = (columns(), rows());
        let shown = [0, 1, 2];
        let block = |rows_: RangeInclusive<usize>, columns_: RangeInclusive<usize>| Selection {
            rows: rows_,
            columns: columns_,
        };
        let text = |s: &Selection, names| block_text(&columns, &rows, &shown, None, s, names);
        assert_eq!(text(&block(0..=1, 0..=1), false), "beta\t10\nAlpha\t9");
        assert_eq!(
            text(&block(2..=2, 0..=2), true),
            "name\tAmount\tcity\ngamma\t\tBern"
        );
        // One cell alone is copied as it is.
        assert_eq!(text(&block(1..=1, 2..=2), false), "Rome");
        assert_eq!(text(&block(2..=2, 1..=1), false), "");
        // In the order on the screen, and of the columns in sight.
        let order = [3u32, 1, 0, 2];
        let by_place = block_text(
            &columns,
            &rows,
            &[2, 0],
            Some(&order),
            &block(0..=1, 0..=1),
            false,
        );
        assert_eq!(by_place, "Rome\tdelta\nRome\tAlpha");
        // A selection past the rows there are is cut to them.
        assert_eq!(text(&block(3..=9, 0..=0), false), "delta");
        let none: Vec<Vec<Option<String>>> = Vec::new();
        assert_eq!(
            block_text(&columns, &none, &shown, None, &block(0..=0, 0..=1), true),
            "name\tAmount"
        );
        assert_eq!(
            block_text(&columns, &none, &shown, None, &block(0..=0, 0..=1), false),
            ""
        );
    }

    #[test]
    fn a_line_break_in_a_value_does_not_start_a_row() {
        let columns = vec![Column::new("a"), Column::new("b")];
        let rows = vec![vec![
            Some("one\ntwo\tthree".to_owned()),
            Some("x".to_owned()),
        ]];
        let all = Selection {
            rows: 0..=0,
            columns: 0..=1,
        };
        assert_eq!(
            block_text(&columns, &rows, &[0, 1], None, &all, false),
            "one two three\tx"
        );
        let one = Selection {
            rows: 0..=0,
            columns: 0..=0,
        };
        assert_eq!(
            block_text(&columns, &rows, &[0, 1], None, &one, false),
            "one\ntwo\tthree"
        );
    }

    #[test]
    fn a_cell_draws_the_first_line_of_a_value_and_not_all_of_a_long_one() {
        assert_eq!(in_cell("short"), (Cow::Borrowed("short"), false));
        assert_eq!(in_cell("one\ntwo"), (Cow::Owned("one…".to_owned()), true));
        let long = "ż".repeat(MOST_IN_CELL + 5);
        let (text, cut) = in_cell(&long);
        assert!(cut);
        assert_eq!(text.chars().count(), MOST_IN_CELL + 1);
        assert_eq!(in_cell(""), (Cow::Borrowed(""), false));
    }

    #[test]
    fn columns_are_moved_and_hidden_by_their_keys() {
        let columns = columns();
        let mut state = TableState::default();
        assert!(state.is_usual());
        assert_eq!(state.shown(&columns), [0, 1, 2]);
        // The last to the front.
        state.move_column(&columns, 2, 0);
        assert_eq!(state.shown(&columns), [2, 0, 1]);
        // The first to the end.
        state.move_column(&columns, 0, 3);
        assert_eq!(state.shown(&columns), [0, 1, 2]);
        // To where it is, on either side, is no move.
        let before = state.clone();
        state.move_column(&columns, 1, 1);
        state.move_column(&columns, 1, 2);
        state.move_column(&columns, 9, 0);
        assert_eq!(state.order, before.order);

        // A hidden column keeps its place for when it is shown again.
        state.hidden.insert("amount".to_owned());
        assert_eq!(state.shown(&columns), [0, 2]);
        state.move_column(&columns, 1, 0);
        assert_eq!(state.shown(&columns), [2, 0]);
        state.hidden.clear();
        assert_eq!(state.shown(&columns), [2, 0, 1]);

        // A column the setup does not know comes last, and a key no
        // column has is passed over.
        let mut more = columns.clone();
        more.push(Column::new("new"));
        more.remove(0);
        assert_eq!(state.shown(&more), [1, 0, 2]);
    }

    #[test]
    fn what_the_user_set_up_is_kept_and_what_is_picked_is_not() {
        let columns = columns();
        let mut state = TableState::default();
        assert_eq!(serde_json::to_string(&state).unwrap(), "{}");
        state.widths.insert("amount".to_owned(), 120.0);
        state.hidden.insert("city".to_owned());
        state.move_column(&columns, 1, 0);
        state.set_sort(Some(Sort {
            key: "amount".to_owned(),
            descending: true,
        }));
        state.select(Some(Selection {
            rows: 1..=2,
            columns: 0..=1,
        }));
        assert_eq!(state.selection().unwrap().rows, 1..=2);
        let json = serde_json::to_string(&state).unwrap();
        let back: TableState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.width("amount"), Some(120.0));
        assert!(back.is_hidden("city") && !back.is_hidden("name"));
        assert_eq!(back.sort(), state.sort());
        assert_eq!(back.shown(&columns), [1, 0]);
        assert_eq!(back.selection(), None);
        assert!(!back.is_usual());
        // A setup written before a field was there still reads.
        let old: TableState = serde_json::from_str(r#"{"sort":{"key":"name"}}"#).unwrap();
        assert!(!old.sort().unwrap().descending);
        // Another ordering lets go of what is picked: it would be other
        // rows now.
        state.set_sort(None);
        assert_eq!(state.selection(), None);
    }

    #[test]
    fn a_column_is_as_wide_as_its_heading_and_its_first_values() {
        let (columns, mut rows) = (columns(), rows());
        let widths = usual_widths(&columns, &rows, 10.0);
        // "Amount" and its arrow: eight letters.
        assert_eq!(widths[1], 8.0 * 10.0 + 2.0 * PAD);
        rows[0][0] = Some("a".repeat(1000));
        let widths = usual_widths(&columns, &rows, 10.0);
        assert_eq!(widths[0], USUAL_WIDEST);
        let none: Vec<Vec<Option<String>>> = Vec::new();
        assert_eq!(usual_widths(&[Column::new("a")], &none, 10.0), [48.0]);
    }
}
