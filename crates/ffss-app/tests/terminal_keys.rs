//! Keys, colours and words of a program in a Terminal pane: the keys
//! that have no letter reach the program as their sequences, Shift with
//! Page Up and Down scrolls, what a program styles is drawn so, and its
//! title and what it copies reach the window.

#![cfg(unix)]

use std::path::Path;
use std::time::Duration;

use egui::{Key, Modifiers};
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

/// Opens a Terminal pane that runs `program` with `args`.
fn terminal(program: &str, args: &[&str]) -> (tempfile::TempDir, Harness<'static, FfssApp>) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    let args = args.iter().map(|a| (*a).to_owned()).collect();
    h.state_mut().state.terminals.program = Some((program.into(), args));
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
        .unwrap_or_default()
}

fn shown(h: &Harness<'static, FfssApp>, label: &str) -> bool {
    h.query_all_by_label_contains(label).next().is_some()
}

/// Draws until `done`, which is said in the panic if it never is.
fn wait_until(
    h: &mut Harness<'static, FfssApp>,
    what: &str,
    done: impl Fn(&Harness<'static, FfssApp>) -> bool,
) {
    for _ in 0..300 {
        h.run_steps(3);
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what} never happened. The terminal:\n{}", text(h));
}

fn wait_for(h: &mut Harness<'static, FfssApp>, wanted: &str) {
    wait_until(h, &format!("{wanted:?}"), |h| text(h).contains(wanted));
}

fn press(h: &mut Harness<'static, FfssApp>, mods: Modifiers, key: Key) {
    h.key_press_modifiers(mods, key);
    h.run_steps(2);
}

const CTRL: Modifiers = Modifiers::COMMAND;

/// Draws a frame at a time until `found` finds something in what the
/// window was asked to do, which it gives.
fn wait_for_output<T>(
    h: &mut Harness<'static, FfssApp>,
    what: &str,
    found: impl Fn(&egui::FullOutput) -> Option<T>,
) -> T {
    for _ in 0..300 {
        h.step();
        if let Some(it) = found(h.output()) {
            return it;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{what} never happened. The terminal:\n{}", text(h));
}

#[test]
fn keys_without_a_letter_reach_the_program_as_their_sequences() {
    // `cat -v` writes what it was sent as text: `^[` for Escape.
    let (_dir, mut h) = terminal("/bin/sh", &["-c", "echo ready; exec cat -v"]);
    wait_for(&mut h, "ready");
    for key in [
        Key::Tab,
        Key::ArrowDown,
        Key::ArrowRight,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Insert,
    ] {
        press(&mut h, Modifiers::NONE, key);
    }
    // With Ctrl, a key of a sign is the control character it stands for.
    // Ctrl itself: on a Mac, Cmd is the app's and not the shell's.
    for key in [Key::Minus, Key::CloseBracket, Key::Slash] {
        press(&mut h, Modifiers::CTRL, key);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    for sent in ["^[[B", "^[[C", "^[[5~^[[6~^[[2~", "^_^]^_"] {
        wait_for(&mut h, sent);
    }
    // What a way of typing gives is typed, as what is cut is Ctrl+X but
    // on a Mac, where Cmd+X is the app's.
    let mac = cfg!(target_os = "macos");
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("ä".into())));
    h.event(egui::Event::Cut);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    match mac {
        // The cat of a Mac writes the letter as it is: once as it is
        // typed and once from cat, with nothing after it.
        true => wait_until(&mut h, "the letter", |h| text(h).contains("ä\nä")),
        false => wait_for(&mut h, "M-CM-$^X"),
    }
    // Ctrl+Shift+C with nothing selected copies nothing.
    press(&mut h, CTRL | Modifiers::SHIFT, Key::C);
    // And Ctrl+C with nothing selected stops the program. Elsewhere the
    // window hands it over as a copy; on a Mac it is Ctrl and the key.
    match mac {
        true => press(&mut h, Modifiers::CTRL, Key::C),
        false => h.event(egui::Event::Copy),
    }
    wait_until(&mut h, "the end of the program", |h| {
        shown(h, "The shell ended")
    });
    // It is started again from the bar.
    h.get_by_label("Start again").click();
    wait_until(&mut h, "a new program", |h| !shown(h, "The shell ended"));
    wait_for(&mut h, "ready");
}

#[test]
fn shift_with_page_up_and_down_scrolls_what_went_by() {
    let (_dir, mut h) = terminal("/bin/sh", &["-c", "seq 1 300; exec cat"]);
    wait_for(&mut h, "\n300");
    for _ in 0..3 {
        press(&mut h, Modifiers::SHIFT, Key::PageUp);
    }
    h.run_steps(3);
    assert!(!text(&h).contains("\n300"), "{}", text(&h));
    for _ in 0..3 {
        press(&mut h, Modifiers::SHIFT, Key::PageDown);
    }
    wait_for(&mut h, "\n300");
}

#[test]
fn what_a_program_styles_is_drawn_and_its_title_and_copies_reach_the_window() {
    // A title, something to copy ("hello"), a bell, text in each style
    // and colour, a letter with a mark over it, and the cursor as a line
    // under the letter and then as a bar beside it.
    let script = concat!(
        r"echo ready; read go;",
        r"printf '\033]0;the title of it\007\033]52;c;aGVsbG8=\007\007';",
        r"printf '\033[1mbold\033[0m \033[1;31mred\033[0m \033[38;2;10;20;30mrgb\033[0m ';",
        r"printf '\033[2mdim\033[0m \033[3;4;9mfancy\033[0m e\314\201 marked\033[4 q';",
        r"read line; printf '\033[6 q beam'; exec cat",
    );
    let (_dir, mut h) = terminal("/bin/sh", &["-c", script]);
    // It goes on once a line is typed, so that each frame from then on
    // is looked at for what it copies.
    wait_for(&mut h, "ready");
    h.key_press(Key::Enter);
    let copied = wait_for_output(&mut h, "a copy", |out| {
        (out.platform_output.commands.iter()).find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
    });
    assert_eq!(copied, "hello");
    wait_for(&mut h, "marked");
    wait_until(&mut h, "the title", |h| shown(h, "the title of it"));
    assert!(text(&h).contains("bold red rgb dim fancy"), "{}", text(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for(&mut h, "beam");
    h.run_steps(5);
}

#[test]
fn a_program_that_cannot_start_says_why_and_is_tried_again() {
    let (_dir, mut h) = terminal("/no/such/program/of/ffss", &[]);
    wait_until(&mut h, "the button to try again", |h| shown(h, "Try again"));
    h.get_by_label("Try again").click();
    h.run_steps(5);
    assert!(shown(&h, "Try again"));
}

#[test]
fn ctrl_shift_up_takes_the_keys_from_the_terminal_back_to_the_app() {
    let (_dir, mut h) = terminal("/bin/sh", &["-c", "echo ready; exec cat"]);
    wait_for(&mut h, "ready");
    let focused = |h: &Harness<'static, FfssApp>| h.ctx.memory(|m| m.focused());
    let held = focused(&h).expect("a new terminal has the keys");
    assert!(h.state().state.terminals.has(held));
    h.event(egui::Event::Text("before".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for(&mut h, "before\nbefore");
    press(&mut h, CTRL | Modifiers::SHIFT, Key::ArrowUp);
    assert_eq!(focused(&h), None);
    // What is typed now is not the shell's, and a shortcut without
    // Shift is the app's again: Ctrl+H shows the hidden files.
    let hidden = |h: &Harness<'static, FfssApp>| {
        let app = h.state();
        let tile = app.state.active_files.unwrap();
        (app.desk.trees())
            .find_map(|tree| match tree.tiles.get(tile) {
                Some(egui_tiles::Tile::Pane(Pane::Files(files))) => Some(files.hidden),
                _ => None,
            })
            .unwrap()
    };
    let was = hidden(&h);
    h.event(egui::Event::Text("after".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, CTRL, Key::H);
    h.run_steps(5);
    assert!(!text(&h).contains("after"), "{}", text(&h));
    assert_ne!(hidden(&h), was);
}

#[test]
fn a_command_the_user_lets_through_works_while_the_terminal_has_the_keys() {
    let (_dir, mut h) = terminal("/bin/sh", &["-c", "echo ready; exec cat"]);
    wait_for(&mut h, "ready");
    let hidden = |h: &Harness<'static, FfssApp>| {
        let app = h.state();
        let tile = app.state.active_files.unwrap();
        (app.desk.trees())
            .find_map(|tree| match tree.tiles.get(tile) {
                Some(egui_tiles::Tile::Pane(Pane::Files(files))) => Some(files.hidden),
                _ => None,
            })
            .unwrap()
    };
    let was = hidden(&h);
    // Ctrl+H is the shell's at first.
    press(&mut h, CTRL, Key::H);
    assert_eq!(hidden(&h), was);
    // Once the user ticks it, it shows the hidden files from the
    // terminal, and the terminal keeps the keys.
    (h.state_mut().state.keymap).set_passes(ffss_app::commands::Cmd::ToggleHidden, true);
    press(&mut h, CTRL, Key::H);
    h.run_steps(3);
    assert_ne!(hidden(&h), was);
    let held = h.ctx.memory(|m| m.focused());
    assert!(held.is_some_and(|id| h.state().state.terminals.has(id)));
}
