//! The table, driven as a user does: picking cells with the mouse and
//! the arrows, copying, ordering by a heading, and setting up the
//! columns.

use egui::accesskit::Role;
use egui::{Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_ui::table::{Cell, Column, Selection, Sorting, Table, TableState};

/// What a test's window holds.
struct Held {
    columns: Vec<Column>,
    rows: Vec<Vec<Option<String>>>,
    state: TableState,
    sorting: Sorting,
    scroll_to: Option<usize>,
    /// What the table said last.
    clicked: Option<Cell>,
    double_clicked: Option<Cell>,
    copied: Option<String>,
    changes: usize,
    row_height: f32,
    /// The app's rows at the first places from the top.
    top: Vec<usize>,
    /// What the app's own entry of the menu was asked with.
    asked: Option<Selection>,
}

fn held(rows: Vec<Vec<Option<String>>>) -> Held {
    Held {
        columns: vec![
            Column::new("name"),
            Column::new("amount").number(true).note("decimal"),
            Column::new("city"),
        ],
        rows,
        state: TableState::default(),
        sorting: Sorting::Here,
        scroll_to: None,
        clicked: None,
        double_clicked: None,
        copied: None,
        changes: 0,
        row_height: 0.0,
        top: Vec::new(),
        asked: None,
    }
}

fn few() -> Vec<Vec<Option<String>>> {
    let row = |a: &str, b: Option<&str>, c: &str| {
        vec![Some(a.to_owned()), b.map(str::to_owned), Some(c.to_owned())]
    };
    vec![
        row("beta", Some("10"), "Oslo"),
        row("alpha", Some("9"), "Rome"),
        row("gamma", None, &"a long value ".repeat(40)),
        row("delta", Some("-2.5"), "Rome"),
    ]
}

fn harness(held: Held) -> Harness<'static, Held> {
    let mut h = Harness::builder() // Short frames, so that two clicks one after the other are a
        // double click.
        .with_step_dt(1.0 / 60.0)
        .with_size([640.0, 400.0])
        .build_ui_state(
            |ui, held: &mut Held| {
                let mut asked = None;
                let mut menu = |ui: &mut egui::Ui, selection: &Selection| {
                    if ui.button("Send to a note").clicked() {
                        asked = Some(selection.clone());
                    }
                };
                let id = egui::Id::unique("table");
                let out = Table::new(id, &held.columns, &held.rows, &mut held.state)
                    .name("People")
                    .null("null")
                    .sorting(held.sorting)
                    .scroll_to(held.scroll_to.take())
                    .menu(&mut menu)
                    .show(ui);
                held.clicked = out.clicked.or(held.clicked);
                held.double_clicked = out.double_clicked.or(held.double_clicked);
                held.copied = out.copied.clone().or(held.copied.take());
                held.changes += usize::from(out.changed);
                held.row_height = out.row_height;
                held.top = (0..held.rows.len().min(4)).map(|at| out.row(at)).collect();
                held.asked = asked.or(held.asked.take());
            },
            held,
        );
    h.run_steps(3);
    h
}

/// The middle of the cell at a place: a row from the top, a column from
/// the left.
fn cell(h: &Harness<'static, Held>, row: usize, column: &str) -> Pos2 {
    let cells = h.get_by_role_and_label(Role::Table, "People").rect();
    let heading = h.get_by_role_and_label(Role::ColumnHeader, column).rect();
    let y = cells.top() + (row as f32 + 0.5) * h.state().row_height;
    Pos2::new(heading.center().x, y)
}

/// The middle of the number before the row at a place.
fn number(h: &Harness<'static, Held>, row: usize) -> Pos2 {
    let cells = h.get_by_role_and_label(Role::Table, "People").rect();
    Pos2::new(cells.left() + 6.0, cell(h, row, "name").y)
}

fn button(h: &mut Harness<'static, Held>, at: Pos2, button: PointerButton, pressed: bool) {
    let modifiers = h.ctx.input(|i| i.modifiers);
    h.event(egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers,
    });
    h.run_steps(2);
}

fn click_with(h: &mut Harness<'static, Held>, at: Pos2, with: PointerButton) {
    h.hover_at(at);
    h.run_steps(2);
    button(h, at, with, true);
    button(h, at, with, false);
}

fn click(h: &mut Harness<'static, Held>, at: Pos2) {
    click_with(h, at, PointerButton::Primary);
}

/// Two clicks with no time between them.
fn double_click(h: &mut Harness<'static, Held>, at: Pos2) {
    h.hover_at(at);
    h.step();
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, Held>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run_steps(2);
    button(h, from, PointerButton::Primary, true);
    for step in 1..=8 {
        h.hover_at(from + (to - from) * (step as f32 / 8.0));
        h.run_steps(2);
    }
    button(h, to, PointerButton::Primary, false);
}

fn press(h: &mut Harness<'static, Held>, modifiers: Modifiers, key: Key) {
    h.key_press_modifiers(modifiers, key);
    h.run_steps(2);
}

fn copy(h: &mut Harness<'static, Held>) -> String {
    h.event(egui::Event::Copy);
    h.run_steps(2);
    h.state_mut().copied.take().expect("nothing was copied")
}

fn picked(
    h: &Harness<'static, Held>,
) -> (
    std::ops::RangeInclusive<usize>,
    std::ops::RangeInclusive<usize>,
) {
    let s = h.state().state.selection().expect("nothing is picked");
    (s.rows, s.columns)
}

#[test]
fn cells_are_picked_with_the_mouse_and_copied() {
    let mut h = harness(held(few()));
    let at = cell(&h, 1, "name");
    click(&mut h, at);
    assert_eq!(h.state().clicked, Some(Cell { row: 1, column: 0 }));
    assert_eq!(picked(&h), (1..=1, 0..=0));
    assert_eq!(copy(&mut h), "alpha");

    // A drag picks a block, whichever way it goes.
    let (from, to) = (cell(&h, 3, "amount"), cell(&h, 0, "name"));
    drag(&mut h, from, to);
    assert_eq!(picked(&h), (0..=3, 0..=1));
    assert_eq!(copy(&mut h), "beta\t10\nalpha\t9\ngamma\t\ndelta\t-2.5");

    // Shift and a click take all from where the block started.
    let at = cell(&h, 0, "name");
    click(&mut h, at);
    h.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    let at = cell(&h, 1, "amount");
    click(&mut h, at);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
    assert_eq!(picked(&h), (0..=1, 0..=1));
}

#[test]
fn a_number_picks_its_row_and_the_corner_every_cell() {
    let mut h = harness(held(few()));
    let at = number(&h, 1);
    click(&mut h, at);
    assert_eq!(picked(&h), (1..=1, 0..=2));
    assert_eq!(copy(&mut h), "alpha\t9\tRome");
    let (from, to) = (number(&h, 1), number(&h, 3));
    drag(&mut h, from, to);
    assert_eq!(picked(&h), (1..=3, 0..=2));

    let cells = h.get_by_role_and_label(Role::Table, "People").rect();
    click(&mut h, cells.left_top() + vec2(6.0, -8.0));
    assert_eq!(picked(&h), (0..=3, 0..=2));
}

#[test]
fn the_arrows_move_what_is_picked_and_shift_makes_it_a_block() {
    let mut h = harness(held(few()));
    let at = cell(&h, 0, "name");
    click(&mut h, at);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(picked(&h), (1..=1, 1..=1));
    press(&mut h, Modifiers::SHIFT, Key::ArrowDown);
    press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    assert_eq!(picked(&h), (1..=2, 1..=2));
    // Past the last row and column there is nothing to go to.
    for _ in 0..5 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    assert_eq!(picked(&h), (3..=3, 2..=2));
    press(&mut h, Modifiers::NONE, Key::Home);
    assert_eq!(picked(&h), (3..=3, 0..=0));
    press(&mut h, Modifiers::COMMAND, Key::Home);
    assert_eq!(picked(&h), (0..=0, 0..=0));
    press(&mut h, Modifiers::SHIFT, Key::End);
    assert_eq!(picked(&h), (0..=0, 0..=2));
    press(&mut h, Modifiers::COMMAND, Key::End);
    assert_eq!(picked(&h), (3..=3, 2..=2));
    press(&mut h, Modifiers::NONE, Key::PageUp);
    assert_eq!(picked(&h), (0..=0, 2..=2));
    press(&mut h, Modifiers::NONE, Key::PageDown);
    assert_eq!(picked(&h), (3..=3, 2..=2));
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(picked(&h), (2..=2, 1..=1));
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(picked(&h), (0..=3, 0..=2));
}

fn heading(h: &Harness<'static, Held>, name: &str) -> egui::Rect {
    h.get_by_role_and_label(Role::ColumnHeader, name).rect()
}

#[test]
fn a_click_on_a_heading_orders_the_rows() {
    let mut h = harness(held(few()));
    assert_eq!(h.state().top, [0, 1, 2, 3]);
    let at = heading(&h, "amount").center();
    click(&mut h, at);
    assert_eq!(h.state().top, [3, 1, 0, 2]);
    assert_eq!(h.state().changes, 1);
    // What is clicked and copied is what is on the screen there.
    let at = cell(&h, 0, "name");
    click(&mut h, at);
    assert_eq!(h.state().clicked, Some(Cell { row: 3, column: 0 }));
    assert_eq!(copy(&mut h), "delta");

    let at = heading(&h, "amount").center();
    click(&mut h, at);
    assert_eq!(h.state().top, [0, 1, 3, 2]);
    assert!(h.state().state.sort().unwrap().descending);
    // Another order lets go of what was picked.
    assert_eq!(h.state().state.selection(), None);
    click(&mut h, at);
    assert_eq!(h.state().top, [0, 1, 2, 3]);
    assert_eq!(h.state().state.sort(), None);
}

#[test]
fn an_app_that_orders_its_rows_is_only_told_the_column() {
    let mut start = held(few());
    start.sorting = Sorting::ByApp;
    let mut h = harness(start);
    let at = heading(&h, "name").center();
    click(&mut h, at);
    assert_eq!(h.state().state.sort().unwrap().key, "name");
    assert_eq!(h.state().top, [0, 1, 2, 3]);

    let mut start = held(few());
    start.sorting = Sorting::Off;
    let mut h = harness(start);
    let at = heading(&h, "name").center();
    click(&mut h, at);
    assert_eq!(h.state().state.sort(), None);
}

#[test]
fn the_edge_of_a_heading_makes_its_column_wider_and_narrower() {
    let mut h = harness(held(few()));
    let was = heading(&h, "name");
    let edge = was.right_center();
    drag(&mut h, edge, edge + vec2(60.0, 0.0));
    let now = heading(&h, "name");
    assert!(
        (now.width() - was.width() - 60.0).abs() < 2.0,
        "{was} {now}"
    );
    assert_eq!(h.state().state.width("name"), Some(now.width()));
    assert!(h.state().changes > 0);

    // A double click on the edge gives the usual width back.
    let edge = now.right_center();
    double_click(&mut h, edge);
    assert_eq!(h.state().state.width("name"), None);
    assert!((heading(&h, "name").width() - was.width()).abs() < 1.0);
    assert!(h.state().state.is_usual());
}

#[test]
fn a_heading_is_dragged_to_move_its_column() {
    let mut h = harness(held(few()));
    let (from, to) = (heading(&h, "city").center(), heading(&h, "name"));
    drag(&mut h, from, to.left_center() + vec2(4.0, 0.0));
    assert!(heading(&h, "city").left() < heading(&h, "name").left());
    assert!(!h.state().state.is_usual());
    // The cells follow their headings.
    let at = cell(&h, 1, "city");
    click(&mut h, at);
    assert_eq!(h.state().clicked, Some(Cell { row: 1, column: 2 }));
    assert_eq!(picked(&h), (1..=1, 0..=0));
    assert_eq!(copy(&mut h), "Rome");
}

#[test]
fn the_menu_of_a_heading_hides_a_column_and_brings_all_back() {
    let mut h = harness(held(few()));
    let at = heading(&h, "amount").center();
    click_with(&mut h, at, PointerButton::Secondary);
    h.get_by_label("Hide \"amount\"").click();
    h.run_steps(3);
    assert!(
        h.query_by_role_and_label(Role::ColumnHeader, "amount")
            .is_none()
    );
    assert!(h.state().state.is_hidden("amount"));
    let at = number(&h, 0);
    click(&mut h, at);
    assert_eq!(copy(&mut h), "beta\tOslo");

    let at = heading(&h, "name").center();
    click_with(&mut h, at, PointerButton::Secondary);
    h.get_by_label("Show all columns").click();
    h.run_steps(3);
    assert!(
        h.query_by_role_and_label(Role::ColumnHeader, "amount")
            .is_some()
    );

    // Widths and order go back to the usual from the same menu.
    let edge = heading(&h, "name").right_center();
    drag(&mut h, edge, edge + vec2(40.0, 0.0));
    let at = heading(&h, "name").center();
    click_with(&mut h, at, PointerButton::Secondary);
    h.get_by_label("Usual widths and order").click();
    h.run_steps(3);
    assert!(h.state().state.is_usual());
}

#[test]
fn the_menu_of_the_cells_copies_with_headings_and_has_the_apps_entries() {
    let mut h = harness(held(few()));
    let (from, to) = (cell(&h, 0, "name"), cell(&h, 1, "amount"));
    drag(&mut h, from, to);
    // The right button inside the block keeps the block.
    click_with(&mut h, from, PointerButton::Secondary);
    h.get_by_label("Copy with headings").click();
    h.run_steps(3);
    assert_eq!(
        h.state_mut().copied.take().as_deref(),
        Some("name\tamount\nbeta\t10\nalpha\t9")
    );
    // Outside the block it picks the cell it is on.
    let at = cell(&h, 3, "city");
    click_with(&mut h, at, PointerButton::Secondary);
    assert_eq!(picked(&h), (3..=3, 2..=2));
    h.get_by_label("Send to a note").click();
    h.run_steps(3);
    assert_eq!(h.state().asked.as_ref().unwrap().rows, 3..=3);
}

#[test]
fn a_double_click_shows_a_value_whole() {
    let mut h = harness(held(few()));
    let at = cell(&h, 2, "city");
    double_click(&mut h, at);
    assert_eq!(h.state().double_clicked, Some(Cell { row: 2, column: 2 }));
    h.run_steps(3);
    assert!(h.query_by_label("city, row 3").is_some());
    assert!(h.query_by_label("520 letters").is_some());
    // A cell without a value says so.
    let mut h = harness(held(few()));
    let at = cell(&h, 2, "amount");
    double_click(&mut h, at);
    h.run_steps(3);
    assert!(h.query_by_label("The cell has no value.").is_some());
}

#[test]
fn a_long_table_draws_the_rows_in_sight_and_goes_to_one_asked_for() {
    let rows: Vec<Vec<Option<String>>> = (0..100_000)
        .map(|n| vec![Some(format!("row {n}")), Some(n.to_string()), None])
        .collect();
    let mut h = harness(held(rows));
    h.state_mut().scroll_to = Some(70_000);
    h.run_steps(4);
    // The row asked for is in the middle of what is in sight.
    let cells = h.get_by_role_and_label(Role::Table, "People").rect();
    let name = heading(&h, "name").center().x;
    click(&mut h, Pos2::new(name, cells.center().y));
    let row = h.state().clicked.unwrap().row;
    assert!(row.abs_diff(70_000) <= 2, "row {row}");
    // The last row is reached with the keys.
    press(&mut h, Modifiers::COMMAND, Key::End);
    assert_eq!(picked(&h), (99_999..=99_999, 2..=2));
    assert_eq!(copy(&mut h), "");
}

#[test]
fn a_table_without_rows_has_its_headings_and_nothing_to_pick() {
    let mut h = harness(held(Vec::new()));
    let cells = h.get_by_role_and_label(Role::Table, "People").rect();
    click(&mut h, cells.center());
    assert_eq!(h.state().state.selection(), None);
    assert!(
        h.query_by_role_and_label(Role::ColumnHeader, "city")
            .is_some()
    );
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().state.selection(), None);
}
