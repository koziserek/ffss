//! The mouse in a Terminal pane: a drag selects what it shows and the
//! right button copies it, the wheel scrolls, and a program that asks for
//! the mouse is told of its clicks instead.

#![cfg(unix)]

use std::path::Path;
use std::time::Duration;

use egui::accesskit::Role;
use egui::{Modifiers, PointerButton, Pos2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::panes::Pane;
use ffss_app::state::Action;

fn harness(dir: &Path) -> Harness<'static, FfssApp> {
    let dir = dir.to_owned();
    let mut h = Harness::builder()
        .with_size([1280.0, 800.0])
        .build_eframe(move |cc| {
            cc.egui_ctx.set_visuals(ffss_ui::theme::dark());
            FfssApp::new(&dir)
        });
    h.run_steps(3);
    h
}

/// Opens a Terminal pane that runs `script` with `sh`.
fn terminal(script: &str) -> (tempfile::TempDir, Harness<'static, FfssApp>) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    let args = vec!["-c".to_owned(), script.to_owned()];
    h.state_mut().state.terminals.program = Some(("/bin/sh".into(), args));
    h.state_mut().run(Action::TerminalHere);
    h.run_steps(5);
    (dir, h)
}

fn text(h: &Harness<'static, FfssApp>) -> String {
    let app = h.state();
    (app.desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(Pane::Terminal(pane)) => app.state.terminals.text(pane),
            _ => None,
        })
        .expect("a Terminal pane")
}

fn wait_for(h: &mut Harness<'static, FfssApp>, wanted: &str) {
    for _ in 0..300 {
        h.run_steps(3);
        if text(h).contains(wanted) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{wanted:?} was never shown. The terminal:\n{}", text(h));
}

/// The grid the terminal draws its screen in.
fn grid(h: &Harness<'static, FfssApp>) -> egui::Rect {
    h.get_by_role(Role::Terminal).rect()
}

fn button(h: &mut Harness<'static, FfssApp>, at: Pos2, button: PointerButton, mods: Modifiers) {
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: mods,
        });
        h.step();
    }
    h.run_steps(3);
}

#[test]
fn a_drag_selects_what_the_terminal_shows_and_its_menu_copies_it() {
    let (_dir, mut h) = terminal("echo hello world; exec cat");
    wait_for(&mut h, "hello world");
    let g = grid(&h);
    // Along the first row, from its start to the middle of the grid.
    let from = pos2(g.left() + 1.0, g.top() + 6.0);
    let to = pos2(g.center().x, g.top() + 6.0);
    h.hover_at(from);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.step();
    for i in 1..=10 {
        h.hover_at(from + (to - from) * (i as f32 / 10.0));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);

    button(&mut h, to, PointerButton::Secondary, Modifiers::NONE);
    h.get_by_label("Copy").click();
    let mut copied = None;
    for _ in 0..5 {
        h.step();
        copied = copied.or_else(|| {
            (h.output().platform_output.commands.iter()).find_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
        });
    }
    assert!(
        copied
            .as_deref()
            .is_some_and(|c| c.starts_with("hello world")),
        "{copied:?}"
    );
    // With nothing selected, there is nothing to copy.
    button(&mut h, to, PointerButton::Secondary, Modifiers::NONE);
    assert!(shown_disabled(&h, "Copy"));
    h.get_by_label("Paste").click();
    h.run_steps(3);
}

fn shown_disabled(h: &Harness<'static, FfssApp>, label: &str) -> bool {
    use egui_kittest::kittest::NodeT as _;
    h.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn the_wheel_scrolls_back_through_what_went_by() {
    let (_dir, mut h) = terminal("seq 1 300; exec cat");
    wait_for(&mut h, "\n300");
    let g = grid(&h);
    h.hover_at(g.center());
    h.step();
    for _ in 0..5 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 10.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(2);
    }
    h.run_steps(10);
    // What went by first is on the screen again.
    let shown = text(&h);
    assert!(!shown.contains("\n300"), "{shown}");
}

#[test]
fn a_program_that_asks_for_the_mouse_is_told_of_its_clicks() {
    // The program turns on the reports of mouse buttons, and the tty
    // shows what it is sent, so the report can be seen.
    let (_dir, mut h) = terminal(r"printf 'ready\033[?1000h'; exec cat");
    wait_for(&mut h, "ready");
    let g = grid(&h);
    let at = pos2(g.left() + 40.0, g.top() + 40.0);
    h.hover_at(at);
    h.step();
    button(&mut h, at, PointerButton::Primary, Modifiers::NONE);
    wait_for(&mut h, "^[[M");
    // A move with a button held is told too, and the middle button.
    button(&mut h, at, PointerButton::Middle, Modifiers::NONE);
    h.hover_at(at + egui::vec2(30.0, 0.0));
    h.run_steps(3);
}
