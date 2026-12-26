//! The whole window, driven as a person would: each test starts the app
//! in a folder made for it, clicks and types, and looks at what is shown.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::state::Action;

/// The Ctrl key itself. On a Mac it is not the key of the app's commands
/// (that is Cmd), and the vim keys and the shell of a terminal want it.
const CTRL: Modifiers = match cfg!(target_os = "macos") {
    true => Modifiers::CTRL,
    false => Modifiers::COMMAND,
};

/// A folder with two folders and two files in it.
fn sample() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::create_dir(at.join("letters")).unwrap();
    std::fs::create_dir(at.join("photos")).unwrap();
    std::fs::write(at.join("letters/to-anna.txt"), "Dear Anna,\n").unwrap();
    std::fs::write(at.join("budget.csv"), "month,spent\njanuary,120\n").unwrap();
    std::fs::write(at.join("notes.txt"), "buy milk\n").unwrap();
    dir
}

/// Where the tests keep the files that a copy replaces, so that none
/// of them lands in the folders of whoever runs the tests.
fn keep_files_here() {
    static KEPT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = KEPT.get_or_init(|| tempfile::tempdir().unwrap());
    ffss_core::kept::set_root(ffss_core::kept::Root::At(dir.path().to_owned()));
}

fn harness(dir: &Path) -> Harness<'static, FfssApp> {
    // The time of a frame as the test library has it.
    harness_stepping(dir, 0.25)
}

/// As [`harness`], with frames that are `step` seconds apart: two
/// clicks are a double click only when little time is between them.
fn harness_stepping(dir: &Path, step: f32) -> Harness<'static, FfssApp> {
    keep_files_here();
    let dir = dir.to_owned();
    let mut h = Harness::builder()
        .with_step_dt(step)
        .with_size([1280.0, 800.0])
        .build_eframe(move |cc| {
            cc.egui_ctx.set_visuals(ffss_ui::theme::dark());
            FfssApp::new(&dir)
        });
    h.run_steps(3);
    h
}

/// Draws until `text` is shown: a folder is read in the background, so
/// it is there a little after it was asked for.
fn wait_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..200 {
        // Steps, not a run to rest: a folder being read keeps drawing.
        h.run_steps(3);
        if h.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{text:?} was never shown");
}

fn shown(h: &Harness<'static, FfssApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn the_folder_it_starts_in_is_listed() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    for name in ["letters", "photos", "notes.txt"] {
        assert!(shown(&h, name), "{name} is not listed");
    }
}

#[test]
fn enter_goes_into_a_folder_and_backspace_comes_back() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // Folders come first, so the first row is "letters".
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(dir.path().join("letters").as_path())
    );
    h.key_press(Key::Backspace);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(dir.path()));
}

#[test]
fn back_and_forward_follow_where_it_went() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    h.state_mut().run(Action::GoBack);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::GoForward);
    wait_for(&mut h, "to-anna.txt");
}

#[test]
fn the_mouse_s_back_and_forward_buttons_go_back_and_forward() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    let over = middle_of(&h, "to-anna.txt");
    h.hover_at(over);
    h.run_steps(2);
    let press = |h: &mut Harness<'static, FfssApp>, button| {
        let events = [true, false].map(|pressed| egui::Event::PointerButton {
            pos: over,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        from_the_window(h, events.into());
    };
    press(&mut h, egui::PointerButton::Extra1);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(dir.path()));
    press(&mut h, egui::PointerButton::Extra2);
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(dir.path().join("letters").as_path())
    );
}

/// Hands `events` to the app as the window does, before egui sees them:
/// the harness leaves that step out.
fn from_the_window(h: &mut Harness<'static, FfssApp>, events: Vec<egui::Event>) {
    use eframe::App as _;
    let ctx = h.ctx.clone();
    let mut raw = egui::RawInput {
        events,
        ..Default::default()
    };
    h.state_mut().raw_input_hook(&ctx, &mut raw);
    for e in raw.events {
        h.event(e);
    }
}

#[test]
fn a_mouse_chord_runs_its_command_and_opens_no_menu() {
    use egui::PointerButton::{Extra1, Secondary};
    use ffss_ui::keymap::MouseShortcut;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    // Back is now the right button held with 4, and 4 alone nothing.
    let chord = MouseShortcut::new(Modifiers::NONE, Extra1).holding_right();
    (h.state_mut().state.keymap).set_mouse(ffss_app::commands::Cmd::GoBack, vec![chord]);
    let over = middle_of(&h, "to-anna.txt");
    h.hover_at(over);
    h.run_steps(2);
    let button = |button, pressed| egui::Event::PointerButton {
        pos: over,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    from_the_window(&mut h, vec![button(Extra1, true), button(Extra1, false)]);
    h.run_steps(3);
    assert!(shown(&h, "to-anna.txt"), "4 alone does not go back");

    from_the_window(&mut h, vec![button(Secondary, true)]);
    h.run_steps(1);
    from_the_window(&mut h, vec![button(Extra1, true)]);
    h.run_steps(1);
    // The right button let go before 4: still no menu.
    from_the_window(&mut h, vec![button(Secondary, false)]);
    h.run_steps(1);
    from_the_window(&mut h, vec![button(Extra1, false)]);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(dir.path()));
    assert!(!egui::Popup::is_any_open(&h.ctx), "no context menu");

    // The right button alone still opens the menu.
    let at = middle_of(&h, "budget.csv");
    h.hover_at(at);
    h.run_steps(2);
    let right = |pressed| egui::Event::PointerButton {
        pos: at,
        button: Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    from_the_window(&mut h, vec![right(true)]);
    h.run_steps(1);
    from_the_window(&mut h, vec![right(false)]);
    h.run_steps(3);
    assert!(egui::Popup::is_any_open(&h.ctx), "the context menu");
}

#[test]
fn the_right_button_held_shows_the_drawers_and_the_tab_bars_from_the_start() {
    use egui::PointerButton::{Extra1, Extra2, Middle, Secondary};
    use ffss_ui::drawers::Edge;
    use ffss_ui::shell::Bar;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let over = middle_of(&h, "budget.csv");
    h.hover_at(over);
    h.run_steps(2);
    let button = |button, pressed| egui::Event::PointerButton {
        pos: over,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let s = |pressed| egui::Event::Key {
        key: Key::S,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    from_the_window(&mut h, vec![button(Secondary, true)]);
    h.run_steps(1);
    for (side, edge) in [
        (Extra1, Edge::Left),
        (Extra2, Edge::Right),
        (Middle, Edge::Bottom),
    ] {
        let before = h.state().desk.drawers.get(edge).open;
        for now in [!before, before] {
            from_the_window(&mut h, vec![button(side, true), button(side, false)]);
            h.run_steps(3);
            assert_eq!(h.state().desk.drawers.get(edge).open, now, "{edge:?}");
        }
    }
    let before = h.state().state.shell.shows(Bar::Tabs);
    from_the_window(
        &mut h,
        vec![s(true), egui::Event::Text("s".into()), s(false)],
    );
    h.run_steps(3);
    assert_ne!(h.state().state.shell.shows(Bar::Tabs), before);
    from_the_window(&mut h, vec![button(Secondary, false)]);
    h.run_steps(3);
    assert!(!egui::Popup::is_any_open(&h.ctx), "no context menu");
}

#[test]
fn a_key_pressed_with_the_right_button_held_runs_its_command_and_opens_no_menu() {
    use egui::PointerButton::Secondary;
    use ffss_ui::keymap::Shortcut;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    let chord = Shortcut::RightKey(egui::KeyboardShortcut::new(Modifiers::NONE, Key::B));
    (h.state_mut().state.keymap).assign(ffss_app::commands::Cmd::GoBack, None, chord);
    let over = middle_of(&h, "to-anna.txt");
    h.hover_at(over);
    h.run_steps(2);
    let right = |pressed| egui::Event::PointerButton {
        pos: over,
        button: Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let b = |pressed| egui::Event::Key {
        key: Key::B,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    from_the_window(&mut h, vec![right(true)]);
    h.run_steps(1);
    from_the_window(&mut h, vec![b(true), egui::Event::Text("b".into())]);
    h.run_steps(1);
    from_the_window(&mut h, vec![b(false)]);
    h.run_steps(1);
    from_the_window(&mut h, vec![right(false)]);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(dir.path()));
    assert!(!egui::Popup::is_any_open(&h.ctx), "no context menu");
}

/// Two fingers moved sideways over the Files pane and lifted: to the
/// right with `by` above zero.
fn swipe(h: &mut Harness<'static, FfssApp>, by: f32, modifiers: Modifiers) {
    let fingers = |x, phase| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(x, 0.0),
        phase,
        source: egui::MouseWheelSource::Trackpad,
        modifiers,
    };
    h.event(fingers(by, egui::TouchPhase::Start));
    for _ in 0..10 {
        h.event(fingers(by, egui::TouchPhase::Move));
        h.run_steps(1);
    }
    h.event(fingers(0.0, egui::TouchPhase::End));
    // Until the page that came in is at rest.
    h.run_steps(60);
}

/// In `letters`, then in `photos`: back leads to one folder and up to
/// another. The pointer is over the Files pane.
fn in_photos_after_letters(dir: &Path) -> Harness<'static, FfssApp> {
    std::fs::write(dir.join("photos/cat.txt"), "a cat\n").unwrap();
    let mut h = harness(dir);
    wait_for(&mut h, "budget.csv");
    for to in ["letters", "photos"] {
        let to = dir.join(to);
        h.state_mut().run(Action::Go { tile: None, to });
        h.run_steps(3);
    }
    wait_for(&mut h, "cat.txt");
    h.hover_at(middle_of(&h, "cat.txt"));
    h.run_steps(2);
    h
}

fn active_dir(h: &Harness<'static, FfssApp>) -> PathBuf {
    h.state().state.active_dir.clone().unwrap()
}

#[test]
fn two_fingers_swiped_sideways_go_up_and_down_the_folders() {
    let dir = sample();
    // Started in a folder: there is nowhere to go back to, only up.
    let mut h = harness(&dir.path().join("letters"));
    wait_for(&mut h, "to-anna.txt");
    h.hover_at(middle_of(&h, "to-anna.txt"));
    h.run_steps(2);
    let fingers = |x, phase| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(x, 0.0),
        phase,
        source: egui::MouseWheelSource::Trackpad,
        modifiers: Modifiers::NONE,
    };
    h.event(fingers(20.0, egui::TouchPhase::Start));
    for _ in 0..10 {
        h.event(fingers(30.0, egui::TouchPhase::Move));
        h.run_steps(1);
    }
    // Still where it was while the fingers are down.
    assert_eq!(active_dir(&h), dir.path().join("letters"));
    h.event(fingers(0.0, egui::TouchPhase::End));
    wait_for(&mut h, "budget.csv");
    assert_eq!(active_dir(&h), dir.path());
    // The cursor is on the folder that was left: to the left goes into it.
    h.run_steps(60);
    swipe(&mut h, -30.0, Modifiers::NONE);
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(active_dir(&h), dir.path().join("letters"));
    // And from a folder that was gone into, up all the way to the root.
    let mut ups = 0;
    while active_dir(&h).parent().is_some() {
        swipe(&mut h, 30.0, Modifiers::NONE);
        ups += 1;
        assert!(ups < 100, "never at the root: {:?}", active_dir(&h));
    }
    // There it only gives a little.
    let root = active_dir(&h);
    swipe(&mut h, 30.0, Modifiers::NONE);
    assert_eq!(active_dir(&h), root);
}

#[test]
fn two_fingers_go_down_into_the_folder_under_the_cursor() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.hover_at(middle_of(&h, "budget.csv"));
    h.run_steps(2);
    // With the cursor nowhere there is no folder to go into.
    swipe(&mut h, -30.0, Modifiers::NONE);
    assert_eq!(active_dir(&h), dir.path());
    // letters, then photos.
    for _ in 0..2 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    swipe(&mut h, -30.0, Modifiers::NONE);
    assert_eq!(active_dir(&h), dir.path().join("photos"));
}

#[test]
fn two_fingers_with_ctrl_held_go_back_and_forward() {
    let dir = sample();
    let mut h = in_photos_after_letters(dir.path());
    swipe(&mut h, 30.0, Modifiers::COMMAND);
    assert_eq!(active_dir(&h), dir.path().join("letters"));
    swipe(&mut h, -30.0, Modifiers::COMMAND);
    assert_eq!(active_dir(&h), dir.path().join("photos"));
    // The interface was not zoomed by it.
    assert_eq!(h.ctx.zoom_factor(), 1.0);
    // Without the key the same swipe goes up.
    swipe(&mut h, 30.0, Modifiers::NONE);
    assert_eq!(active_dir(&h), dir.path());
}

#[test]
fn what_two_fingers_do_with_and_without_ctrl_can_be_swapped() {
    let dir = sample();
    let mut h = in_photos_after_letters(dir.path());
    assert!(!h.state().state.swipe_history);
    h.state_mut().run(Action::ToggleSwipe);
    assert!(h.state().state.swipe_history);
    swipe(&mut h, 30.0, Modifiers::NONE);
    assert_eq!(active_dir(&h), dir.path().join("letters"));
    swipe(&mut h, 30.0, Modifiers::COMMAND);
    assert_eq!(active_dir(&h), dir.path());
}

#[test]
fn a_file_under_the_cursor_is_previewed() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // letters, photos, then budget.csv.
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    wait_for(&mut h, "january,120");
}

#[test]
fn the_search_finds_a_command() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::F3);
    h.run_steps(3);
    assert!(shown(&h, "Keyboard shortcuts"), "the search did not open");
}

#[test]
fn every_workspace_draws() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    for name in ["Columns", "Two panes", "Browse"] {
        h.get_by_label(name).click();
        wait_for(&mut h, "budget.csv");
    }
}

/// Draws until `done` says so: a task on files runs in the background.
fn wait_until(h: &mut Harness<'static, FfssApp>, what: &str, done: impl Fn() -> bool) {
    for _ in 0..300 {
        h.run_steps(3);
        if done() {
            // And once more, for the folder that is read again.
            h.run_steps(3);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never happened: {what}");
}

fn text(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn selected_files_are_copied_to_where_they_are_pasted() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The cursor goes to budget.csv, and Space takes it and notes.txt.
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    for _ in 0..2 {
        h.key_press(Key::Space);
        h.run_steps(2);
    }
    assert!(shown(&h, "2 selected"));
    assert_eq!(
        h.state().state.targets,
        [at.join("budget.csv"), at.join("notes.txt")]
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::C);
    h.run_steps(2);
    // Into "letters", the first row, and paste there.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    wait_until(&mut h, "the copy", || {
        at.join("letters/notes.txt").exists() && at.join("letters/budget.csv").exists()
    });
    wait_for(&mut h, "Copied 2 items to letters");
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
    // What was copied is still where it was, and the new files are listed.
    assert!(at.join("notes.txt").exists());
    wait_for(&mut h, "notes.txt");
}

#[test]
fn cut_and_paste_moves_and_asks_about_a_name_that_is_there() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "old").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The cursor goes to notes.txt, the last row.
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::X);
    h.run_steps(2);
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    wait_for(&mut h, "This name is already in letters:");
    // Nothing moved while the question is open.
    assert!(at.join("notes.txt").exists());
    h.get_by_label("Keep both").click();
    wait_until(&mut h, "the move", || !at.join("notes.txt").exists());
    assert_eq!(text(at.join("letters/notes.txt")), "old");
    assert_eq!(text(at.join("letters/notes (2).txt")), "buy milk\n");
    // What was cut is pasted once.
    assert!(h.state().state.clip.is_none());
}

/// Cuts `notes.txt` and pastes it into `letters`, where a file of that
/// name is, so that the question about the name is open.
fn paste_onto_a_name_that_is_there(h: &mut Harness<'static, FfssApp>) {
    wait_for(h, "budget.csv");
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::X);
    h.run_steps(2);
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(h, "to-anna.txt");
    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    wait_for(h, "This name is already in letters:");
}

/// Sets when the file at `path` was last changed, in seconds since 1970.
fn aged(path: impl AsRef<Path>, secs: u64) {
    let at = std::time::UNIX_EPOCH + Duration::from_secs(secs);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(at).unwrap();
}

#[test]
fn a_name_that_is_there_is_replaced_only_by_a_newer_file() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "newer there").unwrap();
    aged(at.join("notes.txt"), 1_000_000_000);
    let mut h = harness(&at);
    paste_onto_a_name_that_is_there(&mut h);
    h.get_by_label("Replace older").click();
    // The one there is newer: it stays, and the one here stays here.
    wait_for(&mut h, "1 already there and left alone");
    assert_eq!(text(at.join("letters/notes.txt")), "newer there");
    assert_eq!(text(at.join("notes.txt")), "buy milk\n");
    // Once it is older, it is replaced.
    aged(at.join("letters/notes.txt"), 900_000_000);
    let from = vec![at.join("notes.txt")];
    (h.state_mut().state).transfer(from, at.join("letters"), true);
    wait_for(&mut h, "This name is already in letters:");
    h.get_by_label("Replace older").click();
    wait_until(&mut h, "the move", || !at.join("notes.txt").exists());
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
}

#[test]
fn a_file_there_with_other_names_is_said_and_written_into_when_ticked() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "old").unwrap();
    std::fs::hard_link(at.join("letters/notes.txt"), at.join("letters/same.txt")).unwrap();
    let mut h = harness(&at);
    paste_onto_a_name_that_is_there(&mut h);
    wait_for(&mut h, "The file there has other names (hard links).");
    h.get_by_label("Write into files that have other names")
        .click();
    h.run_steps(2);
    h.get_by_label("Replace").click();
    wait_until(&mut h, "the move", || !at.join("notes.txt").exists());
    // Both names are the file that was moved there.
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
    assert_eq!(text(at.join("letters/same.txt")), "buy milk\n");
}

#[test]
fn a_file_there_with_other_names_is_replaced_under_its_name_only() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "old").unwrap();
    std::fs::hard_link(at.join("letters/notes.txt"), at.join("letters/same.txt")).unwrap();
    let mut h = harness(&at);
    paste_onto_a_name_that_is_there(&mut h);
    wait_for(&mut h, "The file there has other names (hard links).");
    h.get_by_label("Replace").click();
    wait_until(&mut h, "the move", || !at.join("notes.txt").exists());
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
    assert_eq!(text(at.join("letters/same.txt")), "old");
}

#[test]
fn each_name_that_is_there_is_asked_about_by_itself() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "old").unwrap();
    std::fs::write(at.join("letters/budget.csv"), "old").unwrap();
    aged(at.join("letters/notes.txt"), 1_000_000_000);
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let from = vec![at.join("budget.csv"), at.join("notes.txt")];
    (h.state_mut().state).transfer(from, at.join("letters"), false);
    wait_for(&mut h, "These 2 names are already in letters:");
    h.get_by_label("Choose for each…").click();
    wait_for(&mut h, "Choose for each:");
    // Both files are described, and the newer one is marked.
    wait_for(&mut h, "(newer) · there: 3 B, 2001-09-0");
    // All are replaced, but one, which is kept beside the one there.
    h.get_by_label("Replace all").click();
    h.run_steps(2);
    let both: Vec<_> = h.query_all_by_label("Keep both").collect();
    assert_eq!(both.len(), 2);
    both[0].click();
    h.run_steps(2);
    h.get_by_label("Copy them").click();
    wait_until(&mut h, "the copy", || {
        at.join("letters/budget (2).csv").exists() && text(at.join("letters/notes.txt")) != "old"
    });
    assert_eq!(text(at.join("letters/budget.csv")), "old");
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
    // Undo brings back the file that was replaced, and takes the copy
    // beside the other one away.
    wait_for(&mut h, "Copied 2 items to letters");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    wait_for(&mut h, "Undone: Copy 2 items to letters");
    assert_eq!(text(at.join("letters/notes.txt")), "old");
    assert!(!at.join("letters/budget (2).csv").exists());
    // And Redo replaces it again.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    wait_for(&mut h, "Done again: Copy 2 items to letters");
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
    assert!(at.join("letters/budget (2).csv").exists());
    // The one answer for all is a click away again, and Esc leaves it.
    let from = vec![at.join("notes.txt")];
    (h.state_mut().state).transfer(from, at.join("letters"), false);
    wait_for(&mut h, "This name is already in letters:");
    h.get_by_label("Choose for each…").click();
    wait_for(&mut h, "If newer");
    h.get_by_label("One answer for all").click();
    wait_for(&mut h, "Skip them");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "Skip them"));
}

#[test]
fn copies_wait_for_one_another_and_a_task_is_paused_and_resumed() {
    use ffss_core::ops::{Clash, Job};
    let dir = sample();
    let at = dir.path().to_owned();
    // Many files, the last of which shows whether the copy went on.
    std::fs::create_dir(at.join("many")).unwrap();
    let many: Vec<PathBuf> = (0..200)
        .map(|n| {
            let file = at.join(format!("many/{n}.txt"));
            std::fs::write(&file, "one of many").unwrap();
            file
        })
        .collect();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ShowTasks);
    wait_for(&mut h, "Nothing is being copied, moved or deleted.");
    h.get_by_label("One at a time").click();
    h.run_steps(2);
    assert!(h.state().state.queue);
    // Paused before it starts: paused just after, it could be over
    // first on a busy machine, and nothing would wait for it.
    let state = &mut h.state_mut().state;
    state.start_paused(Job::Copy {
        from: many,
        to: at.join("photos"),
        how: Clash::Skip.into(),
    });
    state.start(Job::Copy {
        from: vec![at.join("notes.txt")],
        to: at.join("letters"),
        how: Clash::Skip.into(),
    });
    wait_for(&mut h, "Waits for the copies before it");
    wait_for(&mut h, "Paused");
    // Neither goes on while the first one waits.
    std::thread::sleep(Duration::from_millis(100));
    h.run_steps(3);
    assert!(!at.join("photos/199.txt").exists());
    assert!(!at.join("letters/notes.txt").exists());
    h.get_by_label("Resume").click();
    wait_until(&mut h, "both copies", || {
        at.join("photos/199.txt").exists() && at.join("letters/notes.txt").exists()
    });
    wait_for(&mut h, "Copied 1 item to letters");
    assert!(!shown(&h, "Waits for the copies before it"));
    // One that waits can be started at once, or taken off the list.
    let state = &mut h.state_mut().state;
    state.clear_tasks();
    let copy = |name: &str| Job::Copy {
        from: vec![at.join(name)],
        to: at.join("photos"),
        how: Clash::Skip.into(),
    };
    state.start_paused(Job::Copy {
        from: (0..200).map(|n| at.join(format!("many/{n}.txt"))).collect(),
        to: at.join("letters"),
        how: Clash::Skip.into(),
    });
    state.start(copy("notes.txt"));
    wait_for(&mut h, "Start now");
    h.get_by_label("Start now").click();
    wait_until(&mut h, "the copy that did not wait", || {
        at.join("photos/notes.txt").exists()
    });
    // Its task has ended too: the file is there a moment before the
    // task says so, and what it says then would take the place of what
    // the status line says next.
    wait_for(&mut h, "Copied 1 item to photos");
    h.state_mut().state.start(copy("budget.csv"));
    wait_for(&mut h, "Remove");
    h.get_by_label("Remove").click();
    wait_for(&mut h, "Not started: Copy budget.csv to photos");
    h.get_by_label("Resume").click();
    wait_until(&mut h, "the first copy", || {
        at.join("letters/199.txt").exists()
    });
    assert!(!at.join("photos/budget.csv").exists());
}

#[test]
fn f2_renames_what_the_cursor_is_on() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press(Key::F2);
    wait_for(&mut h, "New name for notes.txt:");
    // The name without its ending is selected, so typing keeps ".txt".
    h.get_by_label("Name").type_text("shopping");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_until(&mut h, "the rename", || at.join("shopping.txt").exists());
    assert!(!at.join("notes.txt").exists());
    wait_for(&mut h, "Renamed to shopping.txt");
    // The cursor is on the file under its new name.
    for _ in 0..200 {
        h.run_steps(3);
        if h.state().state.targets == [at.join("shopping.txt")] {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the cursor is on {:?}", h.state().state.targets);
}

#[test]
fn a_new_folder_is_made_with_the_name_typed() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::N);
    wait_for(&mut h, "Name of the new folder in");
    h.get_by_label("Name").type_text("music");
    h.run_steps(2);
    h.get_by_label("Make folder").click();
    wait_until(&mut h, "the folder", || at.join("music").is_dir());
    wait_for(&mut h, "Made the folder music");
}

#[test]
fn deleting_for_good_asks_first() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The cursor goes to "letters", a folder with a file in it.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Delete);
    wait_for(&mut h, "Delete this for good?");
    // Esc closes the question and nothing is gone.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "Delete this for good?"));
    assert!(at.join("letters/to-anna.txt").exists());
    h.key_press_modifiers(Modifiers::SHIFT, Key::Delete);
    wait_for(&mut h, "Delete this for good?");
    h.get_by_label("Delete").click();
    wait_until(&mut h, "the delete", || !at.join("letters").exists());
    wait_for(&mut h, "Deleted 1 item");
    // The task is listed in the Tasks pane.
    h.state_mut().run(Action::ShowTasks);
    wait_for(&mut h, "Delete letters");
    h.get_by_label("Clear finished").click();
    wait_for(&mut h, "Nothing is being copied, moved or deleted.");
}

#[test]
fn shift_and_the_arrows_select_a_range_and_esc_none() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::Home);
    h.run_steps(2);
    for _ in 0..2 {
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
        h.run_steps(2);
    }
    assert_eq!(
        h.state().state.targets,
        [at.join("letters"), at.join("photos"), at.join("budget.csv")]
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(3);
    assert!(shown(&h, "4 selected"));
    h.key_press(Key::Escape);
    h.run_steps(2);
    // With nothing selected, a command acts on what the cursor is on.
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
}

#[test]
fn typing_letters_jumps_to_the_name_that_starts_with_them() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.event(egui::Event::Text("n".into()));
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    assert!(shown(&h, "typed: n"));
    // A second letter narrows it: "ph" is photos, not notes.
    std::thread::sleep(Duration::from_millis(1100));
    h.run_steps(2);
    h.event(egui::Event::Text("p".into()));
    h.event(egui::Event::Text("h".into()));
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("photos")]);
}

#[test]
fn a_folder_is_bookmarked_and_listed_among_the_recent_ones() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    wait_for(
        &mut h,
        "letters is a bookmark now, listed at the top of Places",
    );
    assert_eq!(h.state().state.bookmarks, [at.join("letters")]);
    // The folder that was left is the recent one to go back to.
    assert_eq!(h.state().state.recent, [at.join("letters"), at.clone()]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    // The list offers the folder that was left, by its path.
    wait_for(&mut h, &at.display().to_string());
    h.key_press(Key::Enter);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    // And the bookmark leads back.
    h.get_by_label_contains("★ letters").click();
    wait_for(&mut h, "to-anna.txt");
}

#[test]
fn a_path_that_is_typed_is_gone_to() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press_modifiers(Modifiers::COMMAND, Key::L);
    wait_for(&mut h, "The path of a folder");
    // The box starts as the folder that shows, to type on from.
    h.get_by_label("Path").type_text("nowhere");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "There is nothing at");
    h.key_press(Key::Escape);
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::L);
    wait_for(&mut h, "The path of a folder");
    h.get_by_label("Path").type_text("letters/to-anna.txt");
    h.run_steps(2);
    h.key_press(Key::Enter);
    // A file is shown in its folder, with the cursor on it.
    wait_for(&mut h, "Dear Anna");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("letters").as_path())
    );
}

#[test]
fn a_file_another_program_makes_shows_by_itself() {
    let dir = sample();
    // As the system writes it: the changes are told by that path.
    let at = std::fs::canonicalize(dir.path()).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    std::fs::write(at.join("arrived.txt"), "").unwrap();
    wait_for(&mut h, "arrived.txt");
}

/// Where the middle of the first thing with `label` in it is drawn.
fn middle_of(h: &Harness<'static, FfssApp>, label: &str) -> egui::Pos2 {
    let node = (h.query_all_by_label_contains(label).next())
        .unwrap_or_else(|| panic!("{label:?} is not shown"));
    node.rect().center()
}

/// Drags with the mouse from one place to another, in steps as a hand does.
fn drag(h: &mut Harness<'static, FfssApp>, from: egui::Pos2, to: egui::Pos2, modifiers: Modifiers) {
    h.hover_at(from);
    h.run_steps(2);
    h.drag_at(from);
    h.run_steps(2);
    for step in 1..=5 {
        h.hover_at(from + (to - from) * (step as f32 / 5.0));
        h.run_steps(2);
    }
    let release = egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers,
    };
    h.event_modifiers(release, modifiers);
    h.run_steps(2);
}

#[test]
fn a_file_dragged_onto_a_folder_is_moved_into_it() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let (from, to) = (middle_of(&h, "notes.txt"), middle_of(&h, "📁 photos"));
    drag(&mut h, from, to, Modifiers::NONE);
    wait_until(&mut h, "the move", || at.join("photos/notes.txt").exists());
    assert!(!at.join("notes.txt").exists());
    wait_for(&mut h, "Moved 1 item to photos");
}

#[test]
fn the_selection_is_dragged_whole_and_ctrl_copies_it() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // budget.csv and notes.txt are selected, and one of them is dragged.
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    for _ in 0..2 {
        h.key_press(Key::Space);
        h.run_steps(2);
    }
    let (from, to) = (middle_of(&h, "✔ notes.txt"), middle_of(&h, "📁 letters"));
    drag(&mut h, from, to, Modifiers::COMMAND);
    wait_until(&mut h, "the copy", || {
        at.join("letters/notes.txt").exists() && at.join("letters/budget.csv").exists()
    });
    // A copy leaves them where they were.
    assert!(at.join("notes.txt").exists() && at.join("budget.csv").exists());
}

#[test]
fn a_drop_where_the_file_already_is_does_nothing() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let (from, to) = (middle_of(&h, "notes.txt"), middle_of(&h, "budget.csv"));
    drag(&mut h, from, to, Modifiers::NONE);
    h.run_steps(5);
    assert!(at.join("notes.txt").exists());
    assert!(h.state().state.tasks.is_empty());
    assert!(h.state().state.dialog.is_none());
}

/// A file as another program hands it over.
#[derive(Debug)]
struct Handed(std::path::PathBuf);

impl egui::DroppedFile for Handed {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn files_dropped_from_another_program_are_copied_into_the_folder() {
    let dir = sample();
    let at = dir.path().to_owned();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("photo.jpg"), "pixels").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let file = std::sync::Arc::new(Handed(outside.path().join("photo.jpg")));
    h.input_mut().dropped_files.push(file);
    h.run_steps(2);
    h.input_mut().dropped_files.clear();
    wait_until(&mut h, "the copy", || at.join("photo.jpg").exists());
    // It was copied, not taken away from where it came from.
    assert!(outside.path().join("photo.jpg").exists());
    wait_for(&mut h, "photo.jpg");
}

#[test]
fn files_held_over_a_folder_from_outside_are_named_and_dropped_into_it() {
    // What Wayland's drag and drop tells the window: there, the files
    // are in the air with no mouse button held as far as egui knows.
    let dir = sample();
    let at = dir.path().to_owned();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("photo.jpg"), "pixels").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let over = middle_of(&h, "📁 photos");
    h.state_mut().state.outside = Some(ffss_app::state::Outside {
        paths: vec![outside.path().join("photo.jpg")],
        own: false,
        moving: false,
        dropped: false,
    });
    h.hover_at(over);
    h.run_steps(3);
    assert!(shown(&h, "Copy 1 item to photos"));
    assert!(!at.join("photos/photo.jpg").exists());

    (h.state_mut().state.outside.as_mut().unwrap()).dropped = true;
    h.run_steps(1);
    h.state_mut().state.outside = None;
    wait_until(&mut h, "the copy", || at.join("photos/photo.jpg").exists());
    assert!(outside.path().join("photo.jpg").exists());
    assert!(!shown(&h, "Copy 1 item to photos"));
}

#[test]
fn its_own_files_back_from_the_compositor_move_or_copy_with_ctrl() {
    // On Wayland a drag in ffss is handed to the compositor as it
    // starts, and comes back as files from outside marked as its own:
    // then ffss's rule holds, a move, or a copy with Ctrl held.
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let over = middle_of(&h, "📁 photos");
    h.state_mut().state.outside = Some(ffss_app::state::Outside {
        paths: vec![at.join("notes.txt")],
        own: true,
        moving: true,
        dropped: false,
    });
    h.hover_at(over);
    h.run_steps(3);
    assert!(shown(&h, "Move 1 item to photos"));

    h.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    h.run_steps(2);
    assert!(shown(&h, "Copy 1 item to photos"));

    // Whatever the compositor settled on.
    let outside = h.state_mut().state.outside.as_mut().unwrap();
    outside.moving = true;
    outside.dropped = true;
    h.run_steps(1);
    h.state_mut().state.outside = None;
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    wait_until(&mut h, "the copy", || at.join("photos/notes.txt").exists());
    assert!(at.join("notes.txt").exists());
}

#[test]
fn the_star_adds_the_folder_to_the_bookmarks_and_takes_it_out() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.get_by_label("Bookmark").click();
    h.run_steps(3);
    assert_eq!(h.state().state.bookmarks, std::slice::from_ref(&at));
    // It is listed in Places under its own heading.
    assert!(shown(&h, "Bookmarks"));
    h.get_by_label("Bookmark").click();
    h.run_steps(3);
    assert!(h.state().state.bookmarks.is_empty());
    assert!(!shown(&h, "Bookmarks"));
}

/// Types `text` as a keyboard would, a letter to a frame.
fn type_keys(h: &mut Harness<'static, FfssApp>, text: &str) {
    for c in text.chars() {
        h.event(egui::Event::Text(c.into()));
        h.run_steps(2);
    }
}

#[test]
fn vim_keys_are_off_until_asked_for_and_then_letters_move() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    assert!(!h.state().state.vim);
    h.state_mut().run(Action::ToggleVim);
    assert!(h.state().state.vim);
    // j is down, not the start of a name: no name here starts with it.
    type_keys(&mut h, "j");
    assert_eq!(h.state().state.targets, [at.join("letters")]);
    assert!(!shown(&h, "typed:"));
    type_keys(&mut h, "G");
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    type_keys(&mut h, "k");
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    type_keys(&mut h, "g");
    assert!(shown(&h, "keys: g"));
    type_keys(&mut h, "g2j");
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    type_keys(&mut h, "3G");
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    // h and l are not the parent folder and into one: with one Files
    // pane they go nowhere.
    type_keys(&mut h, "gghl");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    assert_eq!(h.state().state.targets, [at.join("letters")]);
    // Off again, and n is the start of notes.txt.
    h.state_mut().run(Action::ToggleVim);
    type_keys(&mut h, "n");
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
}

#[test]
fn vim_keys_h_and_l_go_to_the_files_pane_before_and_the_next_one() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleVim);
    let first = h.state().state.active_files;
    h.state_mut().run(Action::GoInNewPane(at.join("letters")));
    wait_for(&mut h, "to-anna.txt");
    let second = h.state().state.active_files;
    assert_ne!(first, second);
    let dir_is = |h: &Harness<'static, FfssApp>| h.state().state.active_dir.clone();
    // The folder of a tab that was hidden is read again when it shows,
    // and the pane takes no keys until it is listed: so each step waits
    // for the list before the next key.
    type_keys(&mut h, "h");
    assert_eq!(h.state().state.active_files, first);
    assert_eq!(dir_is(&h).as_deref(), Some(at.as_path()));
    wait_for(&mut h, "budget.csv");
    type_keys(&mut h, "l");
    assert_eq!(h.state().state.active_files, second);
    assert_eq!(dir_is(&h).as_deref(), Some(at.join("letters").as_path()));
    wait_for(&mut h, "to-anna.txt");
    // Round the end: after the last one is the first again.
    type_keys(&mut h, "l");
    assert_eq!(h.state().state.active_files, first);
    wait_for(&mut h, "budget.csv");
    // The keys now go to the pane that was stepped to: gg moves its cursor.
    type_keys(&mut h, "l");
    wait_for(&mut h, "to-anna.txt");
    type_keys(&mut h, "gg");
    assert_eq!(h.state().state.targets, [at.join("letters/to-anna.txt")]);
}

#[test]
fn vim_keys_select_with_the_cursor_and_copy_and_paste() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleVim);
    // From budget.csv down to notes.txt.
    type_keys(&mut h, "3Gv");
    assert!(shown(&h, "selecting with the cursor"));
    type_keys(&mut h, "j");
    assert_eq!(
        h.state().state.targets,
        [at.join("budget.csv"), at.join("notes.txt")]
    );
    // yy as in ranger: the second y does nothing.
    type_keys(&mut h, "yy");
    assert!(!shown(&h, "selecting with the cursor"));
    let clip = h.state().state.clip.clone().expect("copied");
    assert_eq!(clip.paths, [at.join("budget.csv"), at.join("notes.txt")]);
    assert!(!clip.cut);
    // Esc selects nothing; then into photos, and paste.
    h.key_press(Key::Escape);
    h.run_steps(2);
    type_keys(&mut h, "ggj");
    h.key_press(Key::Enter);
    wait_for(&mut h, "Nothing here");
    type_keys(&mut h, "pp");
    wait_until(&mut h, "the copies", || {
        at.join("photos/budget.csv").exists() && at.join("photos/notes.txt").exists()
    });
    h.run_steps(5);
    // One paste, so nothing was there to ask about.
    assert!(h.state().state.dialog.is_none());
    assert!(at.join("budget.csv").exists());
    // d cuts, as in lf: what is cut is moved by the paste.
    wait_for(&mut h, "notes.txt");
    type_keys(&mut h, "ggd");
    assert!(h.state().state.clip.as_ref().is_some_and(|c| c.cut));
}

#[test]
fn vim_keys_find_a_name_with_a_slash() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleVim);
    type_keys(&mut h, "gg/");
    h.run_steps(2);
    // Typed into the box: the cursor follows.
    h.event(egui::Event::Text("ot".into()));
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("photos")]);
    h.key_press(Key::Enter);
    h.run_steps(3);
    // Enter closed the box, and did not go into photos.
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    assert_eq!(h.state().state.targets, [at.join("photos")]);
    type_keys(&mut h, "n");
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    type_keys(&mut h, "n");
    assert_eq!(h.state().state.targets, [at.join("photos")]);
    type_keys(&mut h, "N");
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    // Esc puts the cursor back where it was.
    type_keys(&mut h, "/");
    h.run_steps(2);
    h.event(egui::Event::Text("bud".into()));
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
}

#[test]
fn vim_keys_take_ctrl_d_from_the_bookmarks_only_while_they_are_on() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleVim);
    type_keys(&mut h, "gg");
    h.key_press_modifiers(CTRL, Key::D);
    h.run_steps(3);
    assert!(h.state().state.bookmarks.is_empty());
    // Half a page is more than the four entries: the last one.
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    h.key_press_modifiers(CTRL, Key::U);
    h.run_steps(3);
    assert_eq!(h.state().state.targets, [at.join("letters")]);
    h.state_mut().run(Action::ToggleVim);
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run_steps(3);
    assert_eq!(h.state().state.bookmarks, std::slice::from_ref(&at));
}

#[test]
fn a_file_with_hard_links_lists_its_other_names_to_go_to() {
    let dir = sample();
    // As the system names it: the other names are found by that path.
    let at = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::hard_link(at.join("notes.txt"), at.join("letters/kept.txt")).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "notes.txt");
    // Its icon says so, and so does its menu.
    assert!(shown(&h, "📑 notes.txt"), "notes.txt has no mark");
    assert!(shown(&h, "📄 budget.csv"), "budget.csv has a mark");
    let row = middle_of(&h, "notes.txt");
    h.hover_at(row);
    h.run_steps(2);
    let click = |pressed| egui::Event::PointerButton {
        pos: row,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(click(true));
    h.event(click(false));
    wait_for(&mut h, "Other names (1)");
    h.get_by_label_contains("Other names (1)").click();
    let other = at.join("letters/kept.txt").display().to_string();
    wait_for(&mut h, &other);
    h.get_by_label(&other).click();
    // It is shown in its folder, with the cursor on it.
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("letters").as_path())
    );
    let picked = h.state().state.picked.as_ref().map(|(p, _)| p.clone());
    assert_eq!(picked, Some(at.join("letters/kept.txt")));
}

/// A desktop made for a test: a program that opens text files, and a
/// service menu with one action for any file and one for pictures. What
/// they do is leave a file beside the one they were started with.
#[cfg(unix)]
fn desktop(at: &Path) -> ffss_core::offers::Sources {
    let write = |path: &str, text: &str| {
        let path = at.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "share/mime/globs2",
        "50:text/plain:*.txt\n50:image/png:*.png\n",
    );
    write(
        "share/applications/editor.desktop",
        "[Desktop Entry]\nType=Application\nName=An editor\nMimeType=text/plain;\n\
         Exec=sh -c ': > \"$1.edited\"' _ %f\n",
    );
    write(
        "share/kio/servicemenus/mark.desktop",
        "[Desktop Entry]\nType=Service\nMimeType=all/allfiles;\nActions=mark;\n\
         X-KDE-Submenu=Marks\n\
         [Desktop Action mark]\nName=Mark as done\nExec=touch %f.done\n",
    );
    write(
        "share/kio/servicemenus/resize.desktop",
        "[Desktop Entry]\nType=Service\nMimeType=image/*;\nActions=half;\n\
         [Desktop Action half]\nName=To half the size\nExec=true %f\n",
    );
    ffss_core::offers::Sources {
        data: vec![at.join("share")],
        ..Default::default()
    }
}

/// Opens the menu of the row `name` with the right button.
#[cfg(unix)]
fn menu_of(h: &mut Harness<'static, FfssApp>, name: &str) {
    let row = middle_of(h, name);
    h.hover_at(row);
    h.run_steps(2);
    let click = |pressed| egui::Event::PointerButton {
        pos: row,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(click(true));
    h.event(click(false));
}

#[cfg(unix)]
#[test]
fn the_menu_of_a_file_runs_an_action_of_the_desktop() {
    let dir = sample();
    let desk = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    let _ = (h.state().state.desktop.sources).set(desktop(desk.path()));
    wait_for(&mut h, "notes.txt");
    menu_of(&mut h, "notes.txt");
    wait_for(&mut h, "Actions");
    h.get_by_label("Actions").click();
    wait_for(&mut h, "Marks");
    // Only what is for a text file.
    assert!(!shown(&h, "To half the size"));
    h.get_by_label("Marks").click();
    wait_for(&mut h, "Mark as done");
    h.get_by_label("Mark as done").click();
    // The action ran with the file, and the menu is closed.
    wait_for(&mut h, "notes.txt.done");
    assert!(dir.path().join("notes.txt.done").exists());
    assert!(!shown(&h, "Mark as done"));
}

#[cfg(unix)]
#[test]
fn the_menu_of_a_file_lists_the_programs_that_open_it() {
    let dir = sample();
    let desk = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("blob.bin"), [0u8, 1, 2]).unwrap();
    let mut h = harness(dir.path());
    let _ = (h.state().state.desktop.sources).set(desktop(desk.path()));
    wait_for(&mut h, "notes.txt");
    // Nothing is listed for a kind of file no program is for.
    menu_of(&mut h, "blob.bin");
    wait_for(&mut h, "Actions");
    h.get_by_label("Open with").click();
    wait_for(&mut h, "Another program…");
    for _ in 0..50 {
        h.run_steps(3);
        if !shown(&h, "Looking…") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!shown(&h, "Looking…") && !shown(&h, "An editor"));
    h.key_press(Key::Escape);
    h.run_steps(3);
    menu_of(&mut h, "notes.txt");
    wait_for(&mut h, "Actions");
    h.get_by_label("Open with").click();
    wait_for(&mut h, "An editor");
    assert!(shown(&h, "Another program…"));
    h.get_by_label("An editor").click();
    wait_for(&mut h, "notes.txt.edited");
    assert!(dir.path().join("notes.txt.edited").exists());
}

#[test]
fn the_licences_window_shows_ffss_s_licence_and_each_component_s() {
    use egui::accesskit::Role;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.get_by_label("Help").click();
    h.run_steps(3);
    h.get_by_label_contains("Licences").click();
    h.run_steps(3);
    // ffss's own licence comes first.
    assert!(shown(&h, "Jakub Sadowski"));
    h.get_by_label_contains("Other components").click();
    h.run_steps(3);
    // A library, with the text of its licence and not only its name.
    let filter = |h: &mut Harness<'static, FfssApp>, text: &str| {
        h.get_by_role(Role::TextInput).focus();
        h.run_steps(3);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run_steps(3);
        h.get_by_role(Role::TextInput).type_text(text);
        h.run_steps(3);
    };
    filter(&mut h, "egui_tiles");
    h.get_by_label_contains("egui_tiles 0").click();
    h.run_steps(3);
    assert!(shown(&h, "Permission is hereby granted"));
    // The fonts the app comes with are in the same list.
    for (font, holder) in [
        ("Iosevka", "Renzhi Li"),
        ("IBM Plex Mono", "IBM Corp."),
        ("Terminus TTF", "Dimitar Toshkov Zhekov"),
    ] {
        filter(&mut h, font);
        h.get_by_label_contains(&format!("{font} ")).click();
        h.run_steps(3);
        assert!(shown(&h, &format!("By: {holder}")), "{font}");
        assert!(shown(&h, "SIL OPEN FONT LICENSE"), "{font}");
    }
}

#[test]
fn a_report_opens_as_a_new_issue_with_its_title_text_and_version() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.get_by_label("Help").click();
    h.run_steps(3);
    h.get_by_label_contains("Report issue or idea").click();
    h.run_steps(3);
    assert!(shown(&h, "An issue is public"));
    // The title has the keys when the window opens.
    type_keys(&mut h, "Tabs & splits");
    // The text the user fills in follows the kind while it is untouched.
    h.get_by_label("An idea").click();
    h.run_steps(3);
    h.get_by_label("Open in browser").click();
    h.step();
    let opened: Vec<String> = (h.output().platform_output.commands.iter())
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    let [link] = opened.as_slice() else {
        panic!("one link is opened, not {opened:?}");
    };
    assert!(link.starts_with(&format!(
        "{}/new?title=Tabs%20%26%20splits&body=",
        ffss_app::ISSUES
    )));
    assert!(link.contains("What%20I%20would%20like"));
    // What it runs on is added.
    assert!(link.contains(std::env::consts::OS));
    assert!(link.ends_with("&labels=enhancement"));
    h.run_steps(3);
    // The window closes, and the status bar says where to send it.
    assert!(!shown(&h, "An issue is public"));
    let said = h.state().state.status.clone().expect("a line about it").0;
    assert!(said.contains("open in your browser"), "{said}");
}

#[test]
fn the_font_menu_offers_iosevka_and_plex_and_the_list_is_still_drawn() {
    use ffss_ui::fonts::FontChoice;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    for (label, choice) in [
        ("Iosevka", FontChoice::Iosevka),
        ("IBM Plex", FontChoice::Plex),
    ] {
        h.get_by_label("View").click();
        h.run_steps(3);
        h.get_by_label("Font").click();
        h.run_steps(3);
        h.get_by_label_contains(label).click();
        h.run_steps(3);
        assert_eq!(h.state().font, choice);
        wait_for(&mut h, "budget.csv");
        assert!(shown(&h, "notes.txt"));
    }
}
/// Packs `letters` and `notes.txt` of [`sample`] into `box.zip` beside
/// them.
fn with_archive(at: &Path) -> std::path::PathBuf {
    use ffss_core::ops::{Job, Progress, run};
    let zip = at.join("box.zip");
    let job = Job::Pack {
        from: vec![at.join("letters"), at.join("notes.txt")],
        to: zip.clone(),
    };
    let out = run(&job, &Progress::default());
    assert!(out.is_clean(), "{out:?}");
    zip
}

/// The names in a folder, on the disk or in an archive.
fn names(dir: &Path) -> Vec<String> {
    let listing = ffss_core::list::read(dir).unwrap();
    let mut names: Vec<_> = listing.entries.into_iter().map(|e| e.name).collect();
    names.sort();
    names
}

#[test]
fn enter_goes_into_an_archive_as_into_a_folder() {
    let dir = sample();
    let at = dir.path().to_owned();
    let zip = with_archive(&at);
    let mut h = harness(&at);
    wait_for(&mut h, "box.zip");
    // letters, photos, then box.zip. The Preview pane lists what is in
    // it before it is gone into.
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    wait_for(&mut h, "Archive ·");
    h.key_press(Key::Enter);
    wait_for(&mut h, "· archive");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(zip.as_path()));
    // Into "letters" in it, where the file is previewed as on the disk.
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(zip.join("letters").as_path())
    );
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    wait_for(&mut h, "Dear Anna,");
    // Backspace goes up, out of the archive in the end.
    // The archive is listed again before the next key: a key pressed
    // while a folder is still being read is not taken.
    h.key_press(Key::Backspace);
    wait_for(&mut h, "· archive");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(zip.as_path()));
    h.key_press(Key::Backspace);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
}

#[test]
fn a_file_is_pasted_into_a_zip_archive_and_deleted_from_it() {
    let dir = sample();
    let at = dir.path().to_owned();
    let zip = with_archive(&at);
    let mut h = harness(&at);
    wait_for(&mut h, "box.zip");
    // The cursor goes to budget.csv, the row after box.zip.
    for _ in 0..4 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::C);
    h.run_steps(2);
    h.key_press(Key::ArrowUp);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "· archive");
    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    wait_for(&mut h, "Copied 1 item to box.zip");
    assert_eq!(names(&zip), ["budget.csv", "letters", "notes.txt"]);
    // The cursor is on what arrived. The key for the trash asks first
    // here, since an archive has none.
    for _ in 0..200 {
        h.run_steps(3);
        if h.state().state.targets == [zip.join("budget.csv")] {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(h.state().state.targets, [zip.join("budget.csv")]);
    h.key_press(Key::Delete);
    wait_for(&mut h, "An archive has no trash");
    assert_eq!(names(&zip), ["budget.csv", "letters", "notes.txt"]);
    h.get_by_label("Delete").click();
    wait_for(&mut h, "Deleted 1 item");
    assert_eq!(names(&zip), ["letters", "notes.txt"]);
    // The file on the disk was only copied.
    assert!(at.join("budget.csv").exists());
}

#[test]
fn what_is_selected_is_packed_into_a_new_archive() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The cursor goes to "letters".
    h.key_press(Key::Home);
    h.run_steps(2);
    h.state_mut().run(Action::AskPack);
    wait_for(&mut h, "Name of the archive for letters:");
    h.key_press(Key::Enter);
    wait_for(&mut h, "Packed 1 item into letters.zip");
    assert_eq!(names(&at.join("letters.zip/letters")), ["to-anna.txt"]);
    assert!(at.join("letters/to-anna.txt").exists());
}

#[test]
fn an_archive_that_can_only_be_read_says_so() {
    let dir = sample();
    let at = dir.path().to_owned();
    let made = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ffss-core/tests/archives/sample.rar"
    );
    std::fs::copy(made, at.join("box.rar")).unwrap();
    let before = std::fs::read(at.join("box.rar")).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "box.rar");
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    wait_for(&mut h, "· archive, read only");
    assert!(shown(&h, "hello.txt"));
    // A rename is asked for, and answered with why it cannot be.
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press(Key::F2);
    wait_for(&mut h, "New name for hello.txt:");
    h.get_by_label("Name").type_text("bye");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "box.rar can only be read");
    assert_eq!(std::fs::read(at.join("box.rar")).unwrap(), before);
}

#[test]
fn what_is_selected_is_packed_into_the_kind_of_archive_that_is_chosen() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::Home);
    h.run_steps(2);
    h.state_mut().run(Action::AskPack);
    wait_for(&mut h, "Name of the archive for letters:");
    // The kind that is chosen is the ending of the name.
    h.get_by_label("tar.gz").click();
    h.run_steps(2);
    let Some(ffss_app::dialogs::Dialog::Pack { name, .. }) = &h.state().state.dialog else {
        panic!("asks for the name");
    };
    assert_eq!(name, "letters.tar.gz");
    h.get_by_label("7z").click();
    h.run_steps(2);
    h.get_by_label("tar.xz").click();
    h.run_steps(2);
    h.get_by_label("Pack").click();
    wait_for(&mut h, "Packed 1 item into letters.tar.xz");
    assert_eq!(names(&at.join("letters.tar.xz/letters")), ["to-anna.txt"]);
    // It is what its name says, and changed like a folder.
    let start = std::fs::read(at.join("letters.tar.xz")).unwrap();
    assert_eq!(&start[..6], b"\xfd7zXZ\0");
    wait_for(&mut h, "letters.tar.xz");
}

#[test]
fn a_new_archive_is_locked_with_the_password_that_is_typed_twice() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::Home);
    h.run_steps(2);
    h.state_mut().run(Action::AskPack);
    wait_for(&mut h, "A password to lock it with, or none:");
    // The second box comes with the first letter of a password.
    assert!(!shown(&h, "The password again:"));
    h.get_by_label("Password").click();
    h.run_steps(2);
    h.get_by_label("Password").type_text("open sesame");
    wait_for(&mut h, "The password again:");
    h.get_by_label("Password again").click();
    h.run_steps(2);
    h.get_by_label("Password again").type_text("open sesam");
    wait_for(&mut h, "The two are not the same.");
    h.get_by_label("Pack").click();
    h.run_steps(3);
    assert!(!at.join("letters.zip").exists());
    h.get_by_label("Password again").click();
    h.run_steps(2);
    h.key_press(Key::End);
    h.run_steps(2);
    h.get_by_label("Password again").type_text("e");
    h.run_steps(2);
    assert!(!shown(&h, "The two are not the same."));
    // A kind without a lock says so, and is not packed either.
    h.get_by_label("tar.gz").click();
    wait_for(&mut h, "Only a ZIP or a 7z archive can be locked");
    h.get_by_label("Pack").click();
    h.run_steps(3);
    assert!(!at.join("letters.tar.gz").exists());
    h.get_by_label("7z").click();
    h.run_steps(2);
    h.get_by_label("Pack").click();
    wait_for(&mut h, "Packed 1 item into letters.7z");
    let archive = at.join("letters.7z");
    assert_eq!(names(&archive.join("letters")), ["to-anna.txt"]);
    // Without the password not even its names show.
    ffss_core::archive::forget(&archive);
    let said = ffss_core::list::read(&archive).unwrap_err();
    assert!(said.contains("it is locked with a password"), "{said}");
    assert_eq!(
        ffss_core::archive::unlock(&archive, "open sesame"),
        Ok(true)
    );
    ffss_core::archive::forget(&archive);
}

#[test]
fn a_locked_archive_asks_for_its_password() {
    let dir = sample();
    let at = dir.path().to_owned();
    let made = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ffss-core/tests/archives/locked.zip"
    );
    let zip = at.join("box.zip");
    std::fs::copy(made, &zip).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "box.zip");
    // The cursor goes to the archive, and Enter into it.
    h.state_mut().run(Action::GoToPath(zip.clone()));
    wait_for(&mut h, "hello.txt");
    h.key_press(Key::Enter);
    wait_for(&mut h, "· archive");
    // The names show. The file under the cursor is read for its preview,
    // and that asks.
    h.key_press(Key::End);
    wait_for(&mut h, "The password of box.zip:");
    // Closed without an answer, it is not asked again by itself.
    h.key_press(Key::Escape);
    h.run_steps(3);
    h.key_press(Key::Home);
    h.run_steps(3);
    h.key_press(Key::End);
    wait_for(&mut h, "it is locked with a password");
    assert!(h.state().state.dialog.is_none());
    // It is asked for again from the menu.
    h.state_mut().run(Action::AskUnlock);
    wait_for(&mut h, "The password of box.zip:");
    h.get_by_label("Password").type_text("open says me");
    h.run_steps(2);
    h.get_by_label("Unlock").click();
    wait_for(&mut h, "That password was not taken.");
    h.get_by_label("Password").type_text("open sesame");
    h.run_steps(2);
    h.get_by_label("Unlock").click();
    wait_for(&mut h, "box.zip is unlocked");
    wait_for(&mut h, "Hello from the archive");
    ffss_core::archive::forget(&zip);
}

/// Opens a Terminal pane that runs `program`, and waits for it to take
/// the keys. The tests name a plain shell, whatever the shell of whoever
/// runs them is.
#[cfg(unix)]
fn open_terminal(h: &mut Harness<'static, FfssApp>, program: &str, args: &[&str]) {
    let args = args.iter().map(|a| a.to_string()).collect();
    h.state_mut().state.terminals.program = Some((program.into(), args));
    h.state_mut().run(Action::TerminalHere);
    wait_until(h, "the shell starts", || true);
    wait_for(h, "Terminal\n");
}

/// What the Terminal pane shows.
#[cfg(unix)]
fn terminal_text(h: &Harness<'static, FfssApp>) -> String {
    use ffss_app::panes::Pane;
    let app = h.state();
    (app.desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(Pane::Terminal(pane)) => app.state.terminals.text(pane),
            _ => None,
        })
        .expect("a Terminal pane")
}

/// Draws until the terminal shows `text`: the shell answers a little
/// after it was asked.
#[cfg(unix)]
fn wait_for_terminal(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..300 {
        h.run_steps(3);
        if terminal_text(h).contains(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "{text:?} was never shown. The terminal:\n{}",
        terminal_text(h)
    );
}

#[cfg(unix)]
#[test]
fn a_terminal_opens_in_the_folder_of_the_files_pane_and_runs_what_is_typed() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    open_terminal(&mut h, "/bin/sh", &[]);
    // The shell is in the folder that the Files pane shows.
    type_keys(&mut h, "ls -d p*; echo $((6*7))x");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "42x");
    assert!(
        terminal_text(&h).contains("\nphotos\n"),
        "{}",
        terminal_text(&h)
    );
    // What it shows can be read out, as the rest of the window can.
    assert!(shown(&h, "42x"));
    // What is pasted is typed for the shell.
    h.event(egui::Event::Paste("echo past''ed".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "\npasted");
}

#[cfg(unix)]
#[test]
fn keys_are_the_shell_s_while_a_terminal_has_them_but_for_ctrl_and_shift() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    // A program that writes each key it gets as text: `^[` for Escape.
    // It is started by the shell, which finds it wherever the system
    // keeps it: only `/bin/sh` is at the same path everywhere.
    open_terminal(&mut h, "/bin/sh", &["-c", "exec cat -v"]);
    // F2 renames in a Files pane, Delete moves to the trash, Ctrl+L asks
    // for a path and the arrows move the cursor. Here they are keys for
    // the program, which writes out what it was sent.
    h.key_press(Key::F2);
    h.run_steps(3);
    h.key_press(Key::Delete);
    h.run_steps(3);
    h.key_press_modifiers(CTRL, Key::L);
    h.run_steps(3);
    type_keys(&mut h, "a");
    h.key_press(Key::ArrowLeft);
    h.run_steps(3);
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "\n^[OQ^[[3~^La^[[D");
    assert!(h.state().state.dialog.is_none());
    assert!(dir.path().join("letters").exists());
    // Ctrl+Shift+P still opens the search for a command.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    h.run_steps(3);
    assert!(shown(&h, "Keyboard shortcuts"), "the search did not open");
}

#[cfg(unix)]
#[test]
fn a_shell_that_ended_starts_again_and_goes_with_its_pane() {
    use ffss_ui::layout::PaneOp;
    use ffss_ui::shell::Ask;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    open_terminal(&mut h, "/bin/sh", &[]);
    type_keys(&mut h, "echo first; exit 3");
    h.key_press(Key::Enter);
    wait_for(&mut h, "The shell ended with code 3.");
    // What it wrote stays to be read.
    wait_for_terminal(&mut h, "\nfirst");
    // Enter starts a new one in the same folder.
    h.key_press(Key::Enter);
    wait_until(&mut h, "a new shell", || true);
    type_keys(&mut h, "echo sec''ond");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "\nsecond");
    assert!(!shown(&h, "The shell ended"));
    assert_eq!(h.state().state.terminals.len(), 1);
    // Closing the pane ends the shell.
    let close = Ask::Pane {
        op: PaneOp::Close,
        tile: None,
    };
    h.state_mut().run(Action::Shell(close));
    h.run_steps(3);
    assert!(h.state().state.terminals.is_empty());
}

/// The Terminal pane, as it would be saved.
#[cfg(target_os = "linux")]
fn terminal_pane(h: &Harness<'static, FfssApp>) -> ffss_app::terminal::TerminalPane {
    use ffss_app::panes::Pane;
    (h.state().desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(Pane::Terminal(pane)) => Some(pane.clone()),
            _ => None,
        })
        .expect("a Terminal pane")
}

#[cfg(target_os = "linux")]
#[test]
fn a_terminal_comes_back_in_its_folder_with_its_text_and_offers_its_program_again() {
    use ffss_app::panes::Pane;
    let dir = sample();
    let kept = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    h.state_mut().state.terminals.folder = Some(kept.path().to_owned());
    wait_for(&mut h, "budget.csv");
    open_terminal(&mut h, "/bin/sh", &[]);
    type_keys(
        &mut h,
        "cd photos; echo before-$((6*7)); sh -c 'echo hi-$((40+2)); read x'",
    );
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "\nhi-42");
    // ffss closes: the pane notes the folder of its shell and what runs
    // in it, and what it shows is kept in a file of its own.
    h.state_mut().keep_terminals();
    let pane = terminal_pane(&h);
    let photos = dir.path().join("photos").canonicalize().unwrap();
    assert_eq!(pane.dir.as_ref(), Some(&photos));
    let was = ["sh", "-c", "echo hi-$((40+2)); read x"].map(String::from);
    assert_eq!(pane.was.as_deref(), Some(&was[..]));
    let name = pane.kept.clone().expect("a file for the text");
    let text = std::fs::read_to_string(kept.path().join(&name)).unwrap();
    assert!(text.contains("before-42"), "{text:?}");

    // The next run: the pane as it was saved, with a new shell.
    let json = serde_json::to_string(&pane).unwrap();
    let saved: ffss_app::terminal::TerminalPane = serde_json::from_str(&json).unwrap();
    for tree in h.state_mut().desk.trees_mut() {
        for (_, tile) in tree.tiles.iter_mut() {
            if let egui_tiles::Tile::Pane(Pane::Terminal(pane)) = tile {
                *pane = saved.clone();
            }
        }
    }
    wait_for(&mut h, "was running when ffss closed.");
    wait_for_terminal(&mut h, "before-42");
    // The program is not run until the user asks.
    assert_eq!(terminal_text(&h).matches("\nhi-42").count(), 1);
    h.get_by_label("Run again").click();
    for _ in 0..300 {
        h.run_steps(3);
        if terminal_text(&h).matches("\nhi-42").count() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        terminal_text(&h).matches("\nhi-42").count(),
        2,
        "{}",
        terminal_text(&h)
    );
    assert!(!shown(&h, "was running when ffss closed."));
    // The new shell is in the folder the last one was in.
    h.key_press(Key::Enter);
    type_keys(&mut h, "pwd");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, &format!("\n{}", photos.display()));

    // With the text no longer kept, its file goes.
    h.state_mut().run(Action::ToggleKeepTerminalText);
    h.state_mut().keep_terminals();
    assert_eq!(terminal_pane(&h).kept, None);
    assert!(!kept.path().join(&name).exists());
}

#[cfg(unix)]
#[test]
fn enter_runs_a_program_in_a_terminal_and_a_shell_follows_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = sample();
    let script = dir.path().join("zz-run.sh");
    std::fs::write(&script, "#!/bin/sh\necho ran-$((6*7))\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "zz-run.sh");
    // Once the shell is asked for, it is a plain one, whatever the shell
    // of whoever runs the tests is.
    h.state_mut().state.terminals.program = Some(("/bin/sh".into(), vec![]));
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "zz-run.sh ended.");
    wait_for_terminal(&mut h, "ran-42");
    // A shell takes its place in the same folder.
    h.get_by_label("Open a shell").click();
    wait_until(&mut h, "a shell", || true);
    type_keys(&mut h, "ls -d p*; echo sh''ell");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "\nshell");
    assert!(
        terminal_text(&h).contains("\nphotos\n"),
        "{}",
        terminal_text(&h)
    );
}

#[cfg(unix)]
#[test]
fn a_shell_script_that_is_not_marked_as_a_program_is_run_by_sh() {
    let dir = sample();
    let script = dir.path().join("plain.sh");
    std::fs::write(&script, "echo plain-$((2+3)); exit 3\n").unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "plain.sh");
    h.state_mut().run(Action::Run(script));
    wait_for(&mut h, "plain.sh ended with code 3.");
    wait_for_terminal(&mut h, "plain-5");
    // A folder is not run.
    h.state_mut().run(Action::Run(dir.path().join("photos")));
    wait_for(&mut h, "photos is not a file that can be run");
}

#[test]
fn an_application_of_macos_is_run_from_its_menu_and_by_the_keys() {
    let mac = cfg!(target_os = "macos");
    let dir = sample();
    // It has nothing in it, so that the test starts no program.
    std::fs::create_dir(dir.path().join("Empty.app")).unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "Empty.app");
    h.get_by_label_contains("Empty.app").click_secondary();
    h.run_steps(4);
    // Elsewhere it is a folder like any other.
    assert_eq!(h.query_by_label_contains("Run the app").is_some(), mac);
    assert_eq!(h.query_by_label("Open as a folder").is_some(), mac);
    h.key_press(Key::Escape);
    h.run_steps(4);
    // The cursor went to it with the menu. On a Mac the key is Cmd.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
    wait_for(
        &mut h,
        match mac {
            true => "Could not run",
            false => "Empty.app is not a file that can be run",
        },
    );
}

/// How many Terminal panes there are.
#[cfg(unix)]
fn terminal_panes(h: &Harness<'static, FfssApp>) -> usize {
    use ffss_app::panes::Pane;
    (h.state().desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .filter(|tile| matches!(tile, egui_tiles::Tile::Pane(Pane::Terminal(_))))
        .count()
}

#[cfg(unix)]
#[test]
fn a_terminal_closes_when_its_command_ends_well_and_stays_when_it_fails() {
    let dir = sample();
    let good = dir.path().join("good.sh");
    std::fs::write(&good, "echo good\n").unwrap();
    let bad = dir.path().join("bad.sh");
    std::fs::write(&bad, "echo bad; exit 3\n").unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "good.sh");
    assert_eq!(terminal_panes(&h), 0);

    // With the option on for every terminal, one that ends well goes.
    h.state_mut().run(Action::ToggleCloseDoneTerminals);
    assert!(h.state().state.close_done_terminals);
    h.state_mut().run(Action::Run(good));
    wait_for(&mut h, "good.sh ended, and its terminal closed");
    wait_until(&mut h, "the terminal closed", || true);
    assert_eq!(terminal_panes(&h), 0);
    assert!(h.state().state.terminals.is_empty());

    // One that fails stays, with what it wrote.
    h.state_mut().run(Action::Run(bad));
    wait_for(&mut h, "bad.sh ended with code 3.");
    wait_for_terminal(&mut h, "bad");
    assert_eq!(terminal_panes(&h), 1);
}

#[cfg(unix)]
#[test]
fn the_tick_of_a_terminal_closes_it_when_the_option_is_off() {
    let dir = sample();
    // It waits for a file, so that the tick is set while it runs.
    let wait = dir.path().join("wait.sh");
    std::fs::write(&wait, "while [ ! -e go ]; do sleep 0.05; done\n").unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "wait.sh");
    assert!(!h.state().state.close_done_terminals);
    h.state_mut().run(Action::Run(wait));
    wait_for(&mut h, "Close when done");
    h.get_by_label("Close when done").click();
    h.run_steps(2);
    std::fs::write(dir.path().join("go"), "").unwrap();
    wait_for(&mut h, "wait.sh ended, and its terminal closed");
    wait_until(&mut h, "the terminal closed", || true);
    assert_eq!(terminal_panes(&h), 0);
}

#[test]
fn many_selected_files_are_renamed_at_once_and_undone() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // budget.csv and notes.txt.
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    for _ in 0..2 {
        h.key_press(Key::Space);
        h.run_steps(2);
    }
    h.key_press(Key::F2);
    wait_for(&mut h, "New names for these 2 items.");
    h.get_by_label("Replace with").click();
    h.run_steps(2);
    h.get_by_label("Replace with").type_text("file {n}");
    h.run_steps(2);
    assert!(shown(&h, "notes.txt becomes file 2.txt"));
    h.get_by_label("Rename 2").click();
    wait_until(&mut h, "the renames", || {
        at.join("file 1.csv").exists() && at.join("file 2.txt").exists()
    });
    wait_for(&mut h, "Renamed 2 items");
    assert_eq!(text(at.join("file 2.txt")), "buy milk\n");
    // Ctrl+Z gives them their names back.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    wait_until(&mut h, "the undo", || {
        at.join("budget.csv").exists() && at.join("notes.txt").exists()
    });
    assert!(!at.join("file 1.csv").exists());
    // And Ctrl+Shift+Z gives them the new names again.
    assert_eq!(h.state().state.history.to_undo(), None);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    wait_until(&mut h, "the redo", || {
        at.join("file 1.csv").exists() && at.join("file 2.txt").exists()
    });
    assert!(!at.join("budget.csv").exists());
}

#[test]
fn changes_are_undone_and_redone_one_by_one_and_a_new_one_starts_a_branch() {
    use ffss_core::ops::Job;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let rename = |h: &mut Harness<'static, FfssApp>, from: &str, to: &str| {
        h.state_mut().state.start(Job::Rename {
            path: at.join(from),
            name: to.to_owned(),
        });
        wait_for(h, &format!("Renamed to {to}"));
    };
    let run = |h: &mut Harness<'static, FfssApp>, action: Action, said: &str| {
        h.state_mut().run(action);
        wait_for(h, said);
    };
    let there = |name: &str| {
        let all = ["notes.txt", "a.txt", "b.txt", "c.txt", "d.txt"];
        (all.iter()).all(|n| at.join(n).exists() == (*n == name))
    };
    rename(&mut h, "notes.txt", "a.txt");
    rename(&mut h, "a.txt", "b.txt");
    rename(&mut h, "b.txt", "c.txt");
    // Each Undo takes one more of them back, and Redo does it again.
    run(&mut h, Action::Undo, "Undone: Rename b.txt to c.txt");
    run(&mut h, Action::Undo, "Undone: Rename a.txt to b.txt");
    assert!(there("a.txt"));
    run(&mut h, Action::Redo, "Done again: Rename a.txt to b.txt");
    assert!(there("b.txt"));
    run(&mut h, Action::Undo, "Undone: Rename a.txt to b.txt");
    // A new change after that: there is nothing to do again.
    rename(&mut h, "a.txt", "d.txt");
    run(&mut h, Action::Redo, "Nothing to redo");
    assert!(there("d.txt"));
    // What was undone before it is still there to go to: the change
    // made before this one was the rename to c.txt, on the other branch.
    run(
        &mut h,
        Action::HistoryEarlier,
        "Done again: Rename b.txt to c.txt",
    );
    assert!(there("c.txt"));
    assert_eq!(text(at.join("c.txt")), "buy milk\n");
    run(
        &mut h,
        Action::HistoryLater,
        "Done again: Rename a.txt to d.txt",
    );
    assert!(there("d.txt"));
    // And all the way back to the start.
    run(&mut h, Action::Undo, "Undone: Rename a.txt to d.txt");
    run(&mut h, Action::Undo, "Undone: Rename notes.txt to a.txt");
    assert!(there("notes.txt"));
    run(&mut h, Action::Undo, "Nothing to undo");
    run(&mut h, Action::HistoryEarlier, "This is the start");
}

#[test]
fn the_history_pane_draws_the_branches_and_goes_to_the_change_that_is_picked() {
    use ffss_core::ops::Job;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let rename = |h: &mut Harness<'static, FfssApp>, from: &str, to: &str| {
        h.state_mut().state.start(Job::Rename {
            path: at.join(from),
            name: to.to_owned(),
        });
        wait_for(h, &format!("Renamed to {to}"));
    };
    // Two renames, the second undone, and another one in its place:
    // that one is on a branch of its own.
    rename(&mut h, "notes.txt", "a.txt");
    rename(&mut h, "a.txt", "b.txt");
    h.state_mut().run(Action::Undo);
    wait_for(&mut h, "Undone: Rename a.txt to b.txt");
    rename(&mut h, "a.txt", "d.txt");
    h.state_mut().run(Action::ShowHistory);
    wait_for(&mut h, "Start, before any change");
    assert!(shown(&h, "the files are here"));
    assert!(shown(&h, "undone"));
    let rows = h.state().state.history.rows();
    let lanes: Vec<(usize, usize)> = rows.iter().map(|row| (row.step, row.lane)).collect();
    assert_eq!(lanes, [(3, 0), (2, 1), (1, 0), (0, 0)]);
    // The one that was undone is picked: the way to it is said first.
    h.get_by_label("Rename a.txt to b.txt").click();
    wait_for(&mut h, "Undoes 1 change and does 1 again");
    assert!(at.join("d.txt").exists());
    h.get_by_label("Go there").click();
    wait_for(&mut h, "Done again: Rename a.txt to b.txt");
    assert!(at.join("b.txt").exists() && !at.join("d.txt").exists());
    // And all the way back, from the line of the start.
    h.get_by_label("Start, before any change").click();
    wait_for(&mut h, "Undoes 2 changes");
    h.get_by_label("Go there").click();
    wait_for(&mut h, "Undone: Rename notes.txt to a.txt");
    assert!(at.join("notes.txt").exists() && !at.join("a.txt").exists());
    assert_eq!(h.state().state.history.at(), 0);
}

#[test]
fn a_history_that_is_kept_is_there_again_the_next_time() {
    use ffss_core::journal;
    use ffss_core::ops::Job;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleKeepHistory);
    wait_for(&mut h, "The history is kept when ffss closes");
    for (from, to) in [("notes.txt", "a.txt"), ("a.txt", "b.txt")] {
        h.state_mut().state.start(Job::Rename {
            path: at.join(from),
            name: to.to_owned(),
        });
        wait_for(&mut h, &format!("Renamed to {to}"));
    }
    h.state_mut().run(Action::Undo);
    wait_for(&mut h, "Undone: Rename a.txt to b.txt");
    // It is written beside the kept files, as it is now. Each change
    // writes it on a thread of its own: the file of the first rename is
    // at its step as well, and those of the second rename and of the
    // undo may come after it. Only with all three steps is it the last
    // one, which no history written before it can take the place of.
    let file = ffss_core::kept::home().unwrap().join("history.json");
    wait_until(&mut h, "the history in its file", || {
        journal::load(None).is_some_and(|history| history.at() == 1 && history.steps().len() == 3)
    });
    drop(h);

    // The next time, with the history kept, it is read again, and what
    // was undone is done again from it.
    let mut h = harness(&at);
    wait_for(&mut h, "a.txt");
    assert_eq!(h.state().state.history.steps().len(), 1);
    h.state_mut().state.keep_history = true;
    h.state_mut().state.load_history();
    wait_for(&mut h, "The history of last time is here: 2 changes");
    h.state_mut().run(Action::ShowHistory);
    wait_for(&mut h, "Rename notes.txt to a.txt");
    h.state_mut().run(Action::Redo);
    wait_for(&mut h, "Done again: Rename a.txt to b.txt");
    assert!(at.join("b.txt").exists() && !at.join("a.txt").exists());

    // Not kept any more: the file goes, and the next time starts empty.
    h.get_by_label("Keep when ffss closes").click();
    wait_for(&mut h, "The history starts empty the next time");
    wait_until(&mut h, "the file to go", || !file.exists());
    assert!(!h.state().state.keep_history);
    assert!(journal::load(None).is_none());
}

#[test]
fn a_change_that_cannot_be_undone_is_gone_past_by_undo() {
    use ffss_core::ops::Job;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.start(Job::Rename {
        path: at.join("notes.txt"),
        name: "a.txt".to_owned(),
    });
    wait_for(&mut h, "Renamed to a.txt");
    h.state_mut()
        .state
        .start(Job::Delete(vec![at.join("budget.csv")]));
    wait_for(&mut h, "Deleted 1 item");
    // The delete stays done; the rename before it is taken back.
    h.state_mut().run(Action::Undo);
    wait_for(&mut h, "Undone: Rename notes.txt to a.txt");
    assert!(at.join("notes.txt").exists());
    assert!(!at.join("budget.csv").exists());
    let history = &h.state().state.history;
    assert!(history.steps()[2].is_final());
    assert_eq!(history.at(), 0);
}

#[test]
fn a_new_empty_file_is_made_with_the_name_typed() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::N);
    wait_for(&mut h, "Name of the new file in");
    h.get_by_label("Name").type_text("todo");
    h.run_steps(2);
    h.get_by_label("Make file").click();
    wait_until(&mut h, "the file", || at.join("todo.txt").is_file());
    wait_for(&mut h, "Made the file todo.txt");
    assert_eq!(text(at.join("todo.txt")), "");
}

#[cfg(unix)]
#[test]
fn properties_show_a_file_and_change_who_may_run_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = sample();
    let at = dir.path().to_owned();
    let notes = at.join("notes.txt");
    std::fs::set_permissions(&notes, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::ALT, Key::Enter);
    wait_for(&mut h, "Who may use it: rw-r--r--");
    assert!(shown(&h, "9 B (9 bytes)"));
    h.get_by_label("Owner may run").click();
    h.run_steps(2);
    assert!(shown(&h, "Who may use it: rwxr--r--"));
    h.get_by_label("Apply").click();
    let mode = || std::fs::metadata(&notes).unwrap().permissions().mode() & 0o777;
    wait_until(&mut h, "the change", || mode() == 0o744);
}

#[test]
fn a_picture_under_the_cursor_is_previewed() {
    let dir = sample();
    // A picture of one pixel.
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDAT\x78\x9c\x63\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99\x3d\x1d\0\0\0\0IEND\xaeB`\x82";
    std::fs::write(dir.path().join("dot.png"), png).unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "dot.png");
    // letters, photos, budget.csv, then dot.png.
    for _ in 0..4 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    wait_for(&mut h, "1 × 1 pixels");
}

#[test]
fn a_part_of_a_name_is_searched_in_every_folder_and_gone_to() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The names under the folder are read beside the window.
    h.state_mut().state.read_names_of(&at);
    // A folder now says how large it is with what is in it: the letter.
    wait_for(&mut h, "11 B");
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    // The keys are in the text box of the pane.
    type_keys(&mut h, "ANNA to");
    wait_for(&mut h, "1 found");
    h.get_by_label_contains("to-anna.txt").click();
    // It is shown in its folder, with the cursor on it.
    wait_for(&mut h, "Dear Anna");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("letters").as_path())
    );
    let picked = h.state().state.picked.as_ref().map(|(p, _)| p.clone());
    assert_eq!(picked, Some(at.join("letters/to-anna.txt")));
}

#[test]
fn what_a_search_found_is_a_table_ordered_by_a_click_on_a_heading() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "*.txt");
    wait_for(&mut h, "2 found");
    // Each has its folder, its size and when it was changed in columns.
    // A folder too long for its column keeps its end, so the name of
    // the folder is under the heading whatever the path to it is.
    let folders = (h.get_by_label("Order what was found by Folder").rect()).left();
    let letter = (h.query_all_by_label_contains("letters"))
        .any(|node| (node.rect().left() - folders).abs() < 30.0);
    assert!(letter, "the folder of the letter is not shown");
    let headings = ["Name", "Folder", "Size", "Changed"];
    for heading in headings {
        let label = format!("Order what was found by {heading}");
        assert!(shown(&h, &label), "no heading for {heading}");
    }
    // The largest first: the letter has 11 bytes, the notes 9. The
    // rows of the Search pane are meant: the Files pane lists notes.txt
    // too.
    h.get_by_label("Order what was found by Size").click();
    wait_for_rows(&mut h, &["to-anna.txt", "notes.txt"]);
    // A second click turns the order round.
    h.get_by_label("Order what was found by Size").click();
    wait_for_rows(&mut h, &["notes.txt", "to-anna.txt"]);
    h.get_by_label("Order what was found by Name").click();
    wait_for_rows(&mut h, &["notes.txt", "to-anna.txt"]);
    // By folder, the last first: the letter is in the folder below the
    // one of the notes.
    h.get_by_label("Order what was found by Folder").click();
    wait_for_rows(&mut h, &["notes.txt", "to-anna.txt"]);
    h.get_by_label("Order what was found by Folder").click();
    wait_for_rows(&mut h, &["to-anna.txt", "notes.txt"]);
}

/// Takes what is typed out of the text box that has the keys.
fn clear_text(h: &mut Harness<'static, FfssApp>, letters: usize) {
    for _ in 0..letters {
        h.key_press(Key::Backspace);
        h.run_steps(2);
    }
}

#[test]
fn a_search_takes_patterns_limits_and_a_regular_expression() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("photos/rome.jpg"), vec![1; 2000]).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    // A pattern for the whole name.
    type_keys(&mut h, "*.txt");
    wait_for(&mut h, "2 found");
    clear_text(&mut h, 5);
    // A limit that is typed, with a word.
    type_keys(&mut h, "o size:>1kb");
    wait_for(&mut h, "1 found");
    assert!(shown(&h, "rome.jpg"));
    clear_text(&mut h, 11);
    // One that is not understood says so, and how it is written.
    type_keys(&mut h, "size:big");
    wait_for(&mut h, "size:big is not a size");
    clear_text(&mut h, 8);
    wait_for(&mut h, "names under");
    // A limit from the lists needs no text.
    h.get_by_value("Any kind").click();
    h.run_steps(3);
    h.get_by_label("Folders").click();
    wait_for(&mut h, "2 found");
    assert!(shown(&h, "letters") && shown(&h, "photos"));
    h.get_by_value("Folders").click();
    h.run_steps(3);
    h.get_by_label("Any kind").click();
    wait_for(&mut h, "names under");
    // Both texts as regular expressions.
    h.get_by_label("Regex").click();
    h.run_steps(2);
    // The keys go back to the box for the name.
    h.state_mut().state.search_asked = true;
    h.run_steps(2);
    type_keys(&mut h, "^(notes|budget)\\.");
    wait_for(&mut h, "2 found");
    type_keys(&mut h, "(");
    wait_for(&mut h, "is not a regular expression");
}

#[test]
fn a_text_is_searched_inside_the_files_that_were_found() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/to-ben.txt"), "Hello Ben,\nhow is ANNA?\n").unwrap();
    std::fs::write(at.join("photos/anna.bin"), b"\0\0anna").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    // Files are read only when that is asked for: the box for the text
    // is not there before, and the tick gives it the keys.
    assert!(!shown(&h, "Text inside files"));
    h.get_by_label("Inside files").click();
    h.run_steps(3);
    type_keys(&mut h, "anna");
    // Every file is read: two letters have it, and a file that is not
    // text is left out.
    wait_for(&mut h, "2 found in 5 files");
    assert!(shown(&h, "to-anna.txt") && shown(&h, "1: Dear Anna,"));
    assert!(shown(&h, "to-ben.txt") && shown(&h, "2: how is ANNA?"));
    assert!(!shown(&h, "anna.bin"));
    // What is asked of the name says which files are read.
    h.state_mut().state.search_asked = true;
    h.run_steps(2);
    type_keys(&mut h, "*ben*");
    wait_for(&mut h, "1 found in 1 file");
    assert!(!shown(&h, "to-anna.txt"));
    // Without the tick the text is not looked for any more, and the
    // names are searched as before.
    h.get_by_label("Inside files").click();
    // What was found by reading stays listed until the names are
    // looked through.
    for _ in 0..300 {
        h.run_steps(3);
        if !shown(&h, "found in") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    wait_for(&mut h, "1 found");
    assert!(!shown(&h, "found in") && !shown(&h, "2: how is ANNA?"));
    h.get_by_label_contains("to-ben.txt").click();
    wait_for(&mut h, "Hello Ben");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("letters").as_path())
    );
}

/// Where the row of `name` is in the table of the Search pane, from
/// the top: the Files pane lists names too.
fn search_row(h: &Harness<'static, FfssApp>, name: &str) -> Option<f32> {
    let heading = h.query_by_label("Order what was found by Name")?;
    let heading = heading.rect().left();
    (h.query_all_by_label_contains(name))
        .map(|node| node.rect())
        .filter(|rect| (rect.left() - heading).abs() < 30.0)
        .map(|rect| rect.center().y)
        .next()
}

/// Draws until the table of the Search pane has the rows of `names`,
/// one under the other in this order. A search runs beside the window:
/// what it found is there a little after it was asked for, and what
/// was found before stays listed until then.
fn wait_for_rows(h: &mut Harness<'static, FfssApp>, names: &[&str]) {
    for _ in 0..300 {
        h.run_steps(3);
        let rows: Option<Vec<f32>> = names.iter().map(|name| search_row(h, name)).collect();
        if rows.is_some_and(|rows| rows.is_sorted_by(|a, b| a < b)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the rows {names:?} were never listed in this order");
}

/// Draws until the table of the Search pane has no row of `name`.
fn wait_for_no_row(h: &mut Harness<'static, FfssApp>, name: &str) {
    for _ in 0..300 {
        h.run_steps(3);
        if search_row(h, name).is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the row {name:?} stayed listed");
}

#[test]
fn the_best_fit_is_first_and_marks_on_letters_do_not_matter() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("photos/old notes.txt"), "").unwrap();
    std::fs::write(at.join("photos/keynotes.txt"), "").unwrap();
    std::fs::write(at.join("photos/N\u{f4}tes de Paris.txt"), "").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "notes");
    wait_for(&mut h, "4 found");
    // The name that is the word, the one that starts with it whatever
    // marks its letters have, the one with a word that starts with it,
    // and the one that has it inside.
    // With its icon before it, a name is not a part of another.
    let (notes, key) = ("\u{1f4c4} notes.txt", "\u{1f4c4} keynotes.txt");
    wait_for_rows(&mut h, &[notes, "tes de Paris.txt", "old notes.txt", key]);
    // A heading orders it, and a third click is the best fit again.
    h.get_by_label("Order what was found by Name").click();
    wait_for_rows(&mut h, &[key, notes]);
    h.get_by_label("Order what was found by Name").click();
    wait_for_rows(&mut h, &[notes, key]);
    h.get_by_label("Order what was found by Name").click();
    wait_for_rows(&mut h, &[notes, "old notes.txt", key]);
    // A word in a folder above, with one in the name.
    h.state_mut().state.search_asked = true;
    h.run_steps(2);
    clear_text(&mut h, 5);
    type_keys(&mut h, "photos key");
    wait_for_rows(&mut h, &[key]);
    wait_for(&mut h, "1 found");
    // Turned round, and either of two.
    clear_text(&mut h, 10);
    type_keys(&mut h, "notes -old -key");
    wait_for_no_row(&mut h, key);
    wait_for_rows(&mut h, &[notes, "tes de Paris.txt"]);
    wait_for(&mut h, "2 found");
    clear_text(&mut h, 15);
    type_keys(&mut h, "budget|anna");
    wait_for_rows(&mut h, &["budget.csv"]);
    wait_for_rows(&mut h, &["to-anna.txt"]);
    wait_for(&mut h, "2 found");
}

#[test]
fn names_that_are_close_are_listed_when_nothing_is_found() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    // Two letters the wrong way round.
    type_keys(&mut h, "budegt");
    wait_for(
        &mut h,
        "Nothing has this in its name. 1 name is close to it:",
    );
    wait_for_rows(&mut h, &["budget.csv"]);
    // In quotes it is taken as it is written.
    clear_text(&mut h, 6);
    type_keys(&mut h, "\"budegt\"");
    wait_for(&mut h, "Nothing was found.");
}

#[test]
fn a_search_is_kept_to_a_folder_and_passes_over_others() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("photos/list.txt"), "").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    wait_for(&mut h, "11 B");
    // Asked for from the folder a Files pane shows.
    h.state_mut().state.active_dir = Some(at.join("letters"));
    h.state_mut().run(Action::SearchHere);
    wait_for(&mut h, "In letters");
    type_keys(&mut h, "txt");
    wait_for_rows(&mut h, &["to-anna.txt"]);
    wait_for_no_row(&mut h, "notes.txt");
    wait_for(&mut h, "1 found");
    // A click on the folder looks everywhere again.
    h.get_by_label_contains("In letters").click();
    wait_for(&mut h, "3 found");
    // What is in folders the user named is counted and not listed.
    h.state_mut().state.searches.skip = "Letters, .git".to_owned();
    wait_for(
        &mut h,
        "2 found \u{b7} 1 more in folders that are passed over",
    );
    h.get_by_label("List those too").click();
    wait_for(&mut h, "3 found");
    assert!(!shown(&h, "passed over"));
}

#[test]
fn a_search_is_saved_and_asked_again_from_the_menu() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "*.txt");
    wait_for(&mut h, "2 found");
    h.get_by_label("Searches").click();
    h.run_steps(3);
    h.get_by_label("Save this search").click();
    h.run_steps(3);
    assert_eq!(h.state().state.searches.saved.len(), 1);
    // Going to what was found makes it one of those used lately.
    h.state_mut().state.search_asked = true;
    h.run_steps(2);
    clear_text(&mut h, 5);
    type_keys(&mut h, "anna");
    wait_for(&mut h, "1 found");
    h.get_by_label_contains("to-anna.txt").click();
    wait_for(&mut h, "Dear Anna");
    let lately: Vec<String> = (h.state().state.searches.recent.iter())
        .map(|kept| kept.text.clone())
        .collect();
    assert_eq!(lately, ["anna"]);
    // The saved one is asked again from the menu.
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "1 found");
    h.get_by_label("Searches").click();
    h.run_steps(3);
    assert!(shown(&h, "Used lately"));
    h.get_by_label("*.txt").click();
    wait_for(&mut h, "2 found");
    // And taken off the list there.
    h.get_by_label("Searches").click();
    h.run_steps(3);
    h.get_by_label("Forget the saved search *.txt").click();
    h.run_steps(3);
    assert!(h.state().state.searches.saved.is_empty());
}

#[test]
fn more_of_what_was_found_is_listed_when_asked_for() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::create_dir(at.join("many")).unwrap();
    for i in 0..2100 {
        std::fs::write(at.join(format!("many/bulk {i}.dat")), vec![0; i % 7]).unwrap();
    }
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "bulk");
    wait_for(&mut h, "2\u{202f}100 found, the first 2\u{202f}000 listed");
    h.get_by_label("List more").click();
    // All of them are listed a moment later, and no more can be.
    for _ in 0..200 {
        h.run_steps(3);
        if !shown(&h, "listed") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(shown(&h, "2\u{202f}100 found") && !shown(&h, "List more"));
}

/// As [`wait_for`], for as long as the system may take to tell of a
/// file that changed.
fn wait_long_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..15 {
        h.run_steps(3);
        if h.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    wait_for(h, text);
}

#[test]
fn a_search_shows_what_another_program_does_to_files_as_it_happens() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "anna");
    wait_for(&mut h, "1 found");
    // Made in a folder that no pane shows, and by nothing the app did.
    std::fs::create_dir(at.join("photos/2027")).unwrap();
    std::fs::write(at.join("photos/2027/anna at the sea.jpg"), "jpeg").unwrap();
    wait_long_for(&mut h, "2 found");
    assert!(shown(&h, "anna at the sea.jpg"));
    std::fs::remove_dir_all(at.join("photos/2027")).unwrap();
    wait_long_for(&mut h, "1 found");
    assert!(!shown(&h, "anna at the sea.jpg"));
}

#[test]
fn a_search_is_switched_between_the_home_folder_and_all_disks() {
    let dir = sample();
    let at = dir.path().to_owned();
    // Another disk, with a letter to Anna of its own.
    let disk = tempfile::tempdir().unwrap();
    std::fs::write(disk.path().join("anna-on-a-disk.txt"), "Dear Anna").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.names.disks = Some(vec![disk.path().to_owned()]);
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "anna");
    wait_for(&mut h, "1 found");
    assert!(!shown(&h, "anna-on-a-disk.txt"));
    // Asked for again while it has the keys, the search is in all disks.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    wait_for(&mut h, "2 found");
    assert!(shown(&h, "anna-on-a-disk.txt"));
    // And once more, in the home folder again.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    wait_for(&mut h, "1 found");
    // The box of the pane does the same.
    h.get_by_label("All disks").click();
    wait_for(&mut h, "2 found");
    h.get_by_label("All disks").click();
    wait_for(&mut h, "1 found");
    // The usual choice is the user's: a pane that was not told otherwise
    // goes by it.
    h.state_mut().run(Action::ToggleSearchAll);
    wait_for(&mut h, "2 found");
    assert!(h.state().state.names.all);
}

#[test]
fn a_disk_put_in_after_the_disks_were_read_is_read_too() {
    let dir = sample();
    let at = dir.path().to_owned();
    let first = tempfile::tempdir().unwrap();
    std::fs::write(first.path().join("anna-on-a-disk.txt"), "Dear Anna").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.names.all = true;
    h.state_mut().state.names.disks = Some(vec![first.path().to_owned()]);
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "anna");
    wait_for(&mut h, "2 found");
    // A disk is put in, and the first one taken out.
    let second = tempfile::tempdir().unwrap();
    std::fs::write(second.path().join("anna-on-a-stick.txt"), "Dear Anna").unwrap();
    h.state_mut().state.names.disks = Some(vec![second.path().to_owned()]);
    h.state_mut().run(Action::Reload);
    let roots = |h: &Harness<'static, FfssApp>| -> Vec<PathBuf> {
        (h.state().state.names.tables().iter())
            .map(|table| table.root().to_owned())
            .collect()
    };
    for _ in 0..400 {
        h.run_steps(2);
        if roots(&h).contains(&second.path().to_owned()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let now = roots(&h);
    assert!(now.contains(&second.path().to_owned()), "{now:?}");
    assert!(!now.contains(&first.path().to_owned()), "{now:?}");
    assert!(now.contains(&at), "{now:?}");
}

#[test]
fn the_other_names_of_a_file_are_known_from_the_table_of_names() {
    let dir = sample();
    let at = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::hard_link(at.join("notes.txt"), at.join("letters/kept.txt")).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "notes.txt");
    h.state_mut().state.read_names_of(&at);
    for _ in 0..200 {
        h.run_steps(2);
        if !h.state().state.names.tables().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let frame = 1;
    let search = h
        .state_mut()
        .state
        .other_names(&at.join("notes.txt"), frame);
    for _ in 0..200 {
        if search.is_done() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(search.found(), [at.join("letters/kept.txt")]);
    // No folder was looked through for it. Windows keeps the list of a
    // file's names itself, and counts the asking as one folder.
    #[cfg(unix)]
    assert_eq!(search.folders.load(std::sync::atomic::Ordering::Relaxed), 0);
}

/// The link of the first pane of `kind` in the workspace that shows.
fn link_of(
    h: &Harness<'static, FfssApp>,
    kind: ffss_app::panes::PaneKind,
) -> ffss_app::panes::Link {
    use ffss_ui::pane::Pane as _;
    let desk = &h.state().desk;
    let tree = &desk.workspaces[desk.active].tree;
    (tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(pane) if pane.kind() == kind => pane.link(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {kind:?} pane"))
}

/// Opens a second Files pane beside the first one, in the same folder.
/// Returns the tiles of both, the first one first.
fn two_files_panes(h: &mut Harness<'static, FfssApp>) -> (egui_tiles::TileId, egui_tiles::TileId) {
    use ffss_ui::layout::PaneOp;
    use ffss_ui::shell::Ask;
    let first = h.state().state.active_files.expect("a Files pane");
    let split = Ask::Pane {
        op: PaneOp::SplitRight,
        tile: Some(first),
    };
    h.state_mut().run(Action::Shell(split));
    h.run_steps(3);
    let order = h.state().state.sources.order.clone();
    assert_eq!(order.len(), 2, "{order:?}");
    assert_eq!(order[0], first);
    (first, order[1])
}

/// Makes the Files pane of `tile` the one that is used, as a click in it
/// does.
fn use_pane(h: &mut Harness<'static, FfssApp>, tile: egui_tiles::TileId) {
    h.state_mut().state.shell.focused_pane = Some(tile);
    h.run_steps(3);
    assert_eq!(h.state().state.active_files, Some(tile));
}

/// The bars drawn in the colour of the selection in the last frame.
fn bars(h: &Harness<'static, FfssApp>) -> Vec<egui::Rect> {
    fn walk(shape: &egui::Shape, fill: egui::Color32, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
            egui::Shape::Vec(all) => all.iter().for_each(|s| walk(s, fill, out)),
            _ => {}
        }
    }
    let fill = ffss_ui::theme::dark().selection.bg_fill;
    let mut out = Vec::new();
    for clipped in &h.output().shapes {
        walk(&clipped.shape, fill, &mut out);
    }
    out
}

#[test]
fn only_the_files_pane_that_is_used_shows_its_cursor() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let (first, second) = two_files_panes(&mut h);
    // Each pane gets a cursor of its own, on notes.txt.
    for tile in [second, first] {
        use_pane(&mut h, tile);
        type_keys(&mut h, "n");
        h.run_steps(3);
    }
    // Where notes.txt is in each pane, the first one first.
    let names = |h: &Harness<'static, FfssApp>| {
        let mut at: Vec<egui::Pos2> = (h.query_all_by_label_contains("notes.txt"))
            .map(|n| n.rect().center())
            .collect();
        // The Preview, on the right, says the name too.
        at.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert!(at.len() >= 2, "{at:?}");
        (at[0], at[1])
    };
    let on = |bars: &[egui::Rect], at: egui::Pos2| bars.iter().any(|b| b.contains(at));
    // The first is used: its bar is drawn, and not the other's.
    let (left, right) = names(&h);
    let drawn = bars(&h);
    assert!(
        on(&drawn, left),
        "no bar in the pane that is used: {drawn:?}"
    );
    assert!(!on(&drawn, right), "a bar in the other pane: {drawn:?}");
    // The bar moves with the pane that is used.
    use_pane(&mut h, second);
    let drawn = bars(&h);
    assert!(
        on(&drawn, right),
        "no bar in the pane that is used: {drawn:?}"
    );
    assert!(!on(&drawn, left), "a bar in the other pane: {drawn:?}");
}

#[test]
fn a_preview_locked_to_a_files_pane_stays_with_it_until_it_is_closed() {
    use ffss_app::panes::PaneKind;
    use ffss_ui::layout::PaneOp;
    use ffss_ui::shell::Ask;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let (first, second) = two_files_panes(&mut h);
    // The cursor of the second one goes to budget.csv, and the Preview
    // follows it there.
    use_pane(&mut h, second);
    for _ in 0..3 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    wait_for(&mut h, "january,120");
    assert_eq!(link_of(&h, PaneKind::Preview).lock, None);
    // Places and Preview both have the button: the Preview is on the right.
    let button = (h.query_all_by_label("🔗"))
        .max_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
        .expect("a 🔗 button");
    button.click();
    h.run_steps(3);
    assert!(shown(&h, ffss_app::panes::FOLLOW));
    // Both list the same folder, so the second is told apart by a number.
    let name = ffss_app::panes::folder_name(dir.path());
    h.get_by_label(&format!("{name} (2)")).click();
    h.run_steps(3);
    assert_eq!(link_of(&h, PaneKind::Preview).lock, Some(second));
    assert!(shown(&h, "🔒"), "the button does not say it is locked");
    // The first pane is used now, with its cursor on the folder letters:
    // a Preview that follows would list what is in it.
    use_pane(&mut h, first);
    h.key_press(Key::ArrowDown);
    h.run_steps(5);
    let picked = h.state().state.picked.as_ref().map(|(p, _)| p.clone());
    assert_eq!(picked, Some(dir.path().join("letters")));
    assert!(shown(&h, "january,120"));
    assert!(!shown(&h, "to-anna.txt"));
    // The pane it is locked to is closed: it follows again, and says so.
    let close = Ask::Pane {
        op: PaneOp::Close,
        tile: Some(second),
    };
    h.state_mut().run(Action::Shell(close));
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(link_of(&h, PaneKind::Preview).lock, None);
    let said = h.state().state.status.clone().expect("a line about it").0;
    assert!(said.contains("Preview was locked to was closed"), "{said}");
    assert!(!shown(&h, "🔒"));
}

#[test]
fn commands_lock_a_pane_to_the_files_pane_it_shows_and_the_lock_is_kept() {
    use ffss_app::panes::PaneKind;
    use ffss_ui::pane::Pane as _;
    use ffss_ui::shell::Ask;
    use ffss_ui::windows::{self, MoveTo};
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let files = h.state().state.active_files.expect("a Files pane");
    // Places and Preview could both be meant: which one is asked.
    h.state_mut().run(Action::ToggleLink);
    h.run_steps(3);
    assert!(h.state().link.open);
    assert!(shown(&h, "Preview: follow the Files pane last used"));
    let name = ffss_app::panes::folder_name(dir.path());
    h.get_by_label(&format!("Places: lock to {name}")).click();
    h.run_steps(3);
    assert!(!h.state().link.open);
    assert_eq!(link_of(&h, PaneKind::Places).lock, Some(files));
    assert_eq!(link_of(&h, PaneKind::Preview).lock, None);
    // The pane last clicked is the one meant.
    let preview = {
        let desk = &h.state().desk;
        let tree = &desk.workspaces[desk.active].tree;
        let is_preview = |(_, tile): &(_, &egui_tiles::Tile<ffss_app::panes::Pane>)| matches!(tile, egui_tiles::Tile::Pane(pane) if pane.kind() == PaneKind::Preview);
        *tree.tiles.iter().find(is_preview).expect("a Preview").0
    };
    h.state_mut().state.shell.focused_pane = Some(preview);
    h.state_mut().run(Action::ToggleLink);
    h.run_steps(3);
    assert_eq!(link_of(&h, PaneKind::Preview).lock, Some(files));
    let said = h.state().state.status.clone().expect("a line about it").0;
    assert_eq!(said, format!("Preview is locked to the Files pane {name}"));
    h.state_mut().run(Action::ToggleLink);
    h.run_steps(3);
    assert_eq!(link_of(&h, PaneKind::Preview).lock, None);
    h.state_mut().run(Action::ToggleLink);
    h.run_steps(3);
    // The locks are saved with the layout, and a copy of the workspace
    // has them among its own panes.
    let json = serde_json::to_string(&h.state().desk).unwrap();
    let back: ffss_ui::desk::Desk<ffss_app::panes::Pane> = serde_json::from_str(&json).unwrap();
    let locked = |tree: &egui_tiles::Tree<ffss_app::panes::Pane>| {
        (tree.tiles.tiles())
            .filter_map(|tile| match tile {
                egui_tiles::Tile::Pane(pane) => pane.link()?.lock,
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(locked(&back.workspaces[0].tree), [files, files]);
    // The Files pane goes to a window of its own, where it has another
    // tile: the locks go with it.
    let to_window = Ask::MovePane {
        tile: Some(files),
        to: MoveTo::NewWindow,
    };
    h.state_mut().run(Action::Shell(to_window));
    h.state_mut().run_pending();
    h.state_mut().follow_panes();
    let there = link_of(&h, PaneKind::Preview).lock.expect("still locked");
    assert_ne!(there, files);
    assert_eq!(windows::window_of(there), 1);
    assert_eq!(link_of(&h, PaneKind::Places).lock, Some(there));
    assert_eq!(h.state().state.sources.order, [there]);
}

fn focus_mode(h: &Harness<'static, FfssApp>) -> bool {
    h.state().state.shell.only_panes
}

#[test]
fn focus_mode_leaves_only_the_panes_and_the_same_keys_bring_the_bars_back() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // The menus, the workspaces, a tab, a pane's controls, the status bar.
    let bars = ["Help", "Two panes", "Tab bar", "Pane menu", "Ready"];
    for bar in bars {
        assert!(shown(&h, bar), "{bar} is not shown to begin with");
    }
    h.key_press(Key::F12);
    h.run_steps(3);
    assert!(focus_mode(&h));
    for bar in bars {
        assert!(!shown(&h, bar), "{bar} still shows in focus mode");
    }
    assert!(shown(&h, "budget.csv"), "the panes are gone too");
    h.key_press(Key::F12);
    h.run_steps(2);
    assert!(!focus_mode(&h));
    for bar in bars {
        assert!(shown(&h, bar), "{bar} did not come back");
    }
}

#[test]
fn each_bar_is_left_out_by_its_tick_under_view_and_comes_back() {
    use ffss_ui::shell::Bar;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // What shows of each bar, beside its tick: the line of the status
    // bar, a workspace, the room after the tabs, a pane's ☰.
    let bars = [
        (Bar::Status, "Ready"),
        (Bar::Workspaces, "Two panes"),
        (Bar::Tabs, "Tab bar"),
        (Bar::Tools, "Pane menu"),
    ];
    let tick = |h: &mut Harness<'static, FfssApp>, bar: Bar| {
        h.get_by_label("View").click();
        h.run_steps(3);
        h.get_by_label("Show or hide").hover();
        h.run_steps(3);
        // The label ends with the bar's shortcut, where it has one.
        h.get_by_label_contains(bar.name()).click();
        h.run_steps(3);
        // The menu is closed again, so that only the bars are looked at.
        if h.query_by_label("Focus mode").is_some() {
            h.key_press(Key::Escape);
            h.run_steps(3);
        }
        // It said how to get the bar back: the status line is looked
        // at as it is at rest.
        h.state_mut().state.status = None;
        h.run_steps(2);
    };
    let exactly =
        |h: &Harness<'static, FfssApp>, text: &str| h.query_all_by_label(text).count() > 0;
    for (bar, sign) in bars {
        assert!(exactly(&h, sign), "{sign} is not shown to begin with");
        tick(&mut h, bar);
        assert!(h.state().state.shell.hidden.is(bar), "{bar:?} is not noted");
        assert!(!exactly(&h, sign), "{sign} still shows");
        // The other bars stay, and so do the menus and the panes.
        for (other, sign) in bars {
            if other != bar {
                assert!(exactly(&h, sign), "{sign} went with {bar:?}");
            }
        }
        assert!(shown(&h, "Help") && shown(&h, "budget.csv"));
        tick(&mut h, bar);
        assert!(!h.state().state.shell.hidden.is(bar));
        assert!(exactly(&h, sign), "{sign} did not come back");
    }
}

#[test]
fn without_the_status_bar_what_it_says_shows_over_the_panes() {
    use ffss_ui::shell::Bar;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // It has no keys until the user gives it some.
    let keys = egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::B);
    let cmd = ffss_app::commands::Cmd::ToggleBar(Bar::Status);
    h.state_mut().state.keymap.assign(cmd, None, keys);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::B);
    h.run_steps(3);
    assert!(h.state().state.shell.hidden.is(Bar::Status));
    assert!(
        shown(&h, "Status bar hidden"),
        "it does not say where it went"
    );
    // Its tick under View > Show or hide shows the keys.
    h.get_by_label("View").click();
    h.run_steps(3);
    h.get_by_label("Show or hide").hover();
    h.run_steps(3);
    let said = ffss_ui::keymap::format(&keys);
    assert!(shown(&h, &said), "the tick does not show {said}");
    h.key_press(Key::Escape);
    h.run_steps(3);
    h.state_mut().state.info("Copied 2 files");
    h.run_steps(3);
    assert!(shown(&h, "Copied 2 files"));
    // Focus mode takes the rest away, and gives back only what the
    // user had not left out.
    h.state_mut().run(Action::ToggleFocus);
    h.run_steps(3);
    assert!(!shown(&h, "Help"));
    h.state_mut().run(Action::ToggleFocus);
    h.run_steps(3);
    assert!(shown(&h, "Help") && shown(&h, "Pane menu"));
    assert!(h.state().state.shell.hidden.is(Bar::Status));
    assert!(!shown(&h, "Ready"));
}

#[test]
fn keys_go_to_a_workspace_by_its_number_and_to_the_next_one_and_tab() {
    use ffss_app::panes::Pane;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let workspace = |h: &Harness<'static, FfssApp>| h.state().desk.active;
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num3);
    h.run_steps(3);
    assert_eq!(workspace(&h), 2);
    // After the last workspace comes the first.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::PageDown);
    h.run_steps(3);
    assert_eq!(workspace(&h), 0);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::PageUp);
    h.run_steps(3);
    assert_eq!(workspace(&h), 2);
    // There is no ninth one: it says so and stays.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    h.run_steps(3);
    assert_eq!(workspace(&h), 2);
    assert!(shown(&h, "There is no workspace 9"));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
    h.run_steps(3);
    assert_eq!(workspace(&h), 0);
    // The panel on the right has the tabs Preview, Tasks and Messages.
    let tile = |h: &Harness<'static, FfssApp>, is: fn(&Pane) -> bool| {
        let tree = &h.state().desk.workspaces[0].tree;
        let found = tree.tiles.iter().find_map(|(id, tile)| match tile {
            egui_tiles::Tile::Pane(pane) if is(pane) => Some(*id),
            _ => None,
        });
        found.expect("the pane is in the first workspace")
    };
    let preview = tile(&h, |p| matches!(p, Pane::Preview(_)));
    let tasks = tile(&h, |p| matches!(p, Pane::Tasks));
    let messages = tile(&h, |p| matches!(p, Pane::Messages));
    h.state_mut().state.shell.focused_pane = Some(preview);
    let acted_on = |h: &Harness<'static, FfssApp>| h.state().state.shell.focused_pane;
    h.key_press_modifiers(Modifiers::COMMAND, Key::PageDown);
    h.run_steps(3);
    assert_eq!(acted_on(&h), Some(tasks));
    assert_eq!(workspace(&h), 0, "the keys of the tabs moved the workspace");
    h.key_press_modifiers(Modifiers::COMMAND, Key::PageUp);
    h.key_press_modifiers(Modifiers::COMMAND, Key::PageUp);
    h.run_steps(3);
    assert_eq!(acted_on(&h), Some(messages));
}

#[test]
fn focus_mode_asks_for_the_window_to_be_full_screen_and_back() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // What the frame that was just drawn asked of the window.
    let asked = |h: &Harness<'static, FfssApp>, on| {
        let cmd = egui::ViewportCommand::Fullscreen(on);
        (h.output().viewport_output.values()).any(|v| v.commands.contains(&cmd))
    };
    for on in [true, false] {
        h.state_mut().run(Action::ToggleFocus);
        h.run_steps(1);
        assert!(asked(&h, on), "full screen was not set to {on}");
        h.run_steps(1);
        assert!(!asked(&h, on), "it was asked for a second time");
    }
}

#[test]
fn focus_mode_says_how_to_leave_it_and_esc_does_once_nothing_else_wants_it() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // The command search has it.
    h.key_press(Key::F3);
    h.run_steps(3);
    type_keys(&mut h, "focus mode");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(focus_mode(&h));
    // The status bar is hidden, so what it says shows over the panes.
    assert!(shown(&h, "Esc brings the bars back"));
    // Esc first selects nothing, as it does in a Files pane.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(3);
    assert_eq!(h.state().state.targets.len(), 4);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().state.targets.len(), 1);
    assert!(
        focus_mode(&h),
        "Esc left focus mode and the selection at once"
    );
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!focus_mode(&h));
    assert!(shown(&h, "File"));
}

#[cfg(unix)]
#[test]
fn esc_is_the_shell_s_in_focus_mode_while_a_terminal_has_the_keys() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    open_terminal(&mut h, "/bin/sh", &["-c", "exec cat -v"]);
    h.key_press(Key::F12);
    h.run_steps(3);
    assert!(focus_mode(&h));
    h.key_press(Key::Escape);
    h.run_steps(3);
    type_keys(&mut h, "a");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "^[a");
    assert!(focus_mode(&h), "Esc left focus mode from a terminal");
    // F12 still leaves it: the terminal does not take that key.
    h.key_press(Key::F12);
    h.run_steps(3);
    assert!(!focus_mode(&h));
}

#[test]
fn vim_keys_filter_the_list_in_focus_mode() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleVim);
    h.state_mut().run(Action::ToggleFocus);
    h.run_steps(3);
    type_keys(&mut h, "f");
    h.run_steps(3);
    type_keys(&mut h, "notes");
    h.run_steps(3);
    assert!(shown(&h, "notes.txt"));
    assert!(!shown(&h, "budget.csv"), "the list is not filtered");
}

#[test]
fn plus_selects_the_names_that_match_a_pattern_and_minus_takes_them_out() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("todo.TXT"), "call Anna\n").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The cursor is on notes.txt, so the question starts with its ending.
    h.event(egui::Event::Text("n".into()));
    h.run_steps(2);
    std::thread::sleep(Duration::from_millis(1100));
    // The key arrives with the character it types, as from a keyboard.
    h.event(egui::Event::Key {
        key: Key::Plus,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    h.event(egui::Event::Text("+".into()));
    wait_for(&mut h, "Select the names that match:");
    // The + opened the question, and was not typed as the start of a
    // name, nor into the question.
    assert!(!shown(&h, "typed: +"));
    h.key_press(Key::Enter);
    h.run_steps(3);
    wait_for(&mut h, "2 names match *.txt and are selected");
    assert_eq!(
        h.state().state.targets,
        [at.join("notes.txt"), at.join("todo.TXT")]
    );

    // All of the pattern is selected, so typing replaces it. Several
    // patterns add to what is selected, and so does a text without a
    // star, which is looked for anywhere in a name.
    h.key_press(Key::Plus);
    wait_for(&mut h, "Select the names that match:");
    h.get_by_label("Pattern").type_text("*.csv;ett");
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(
        h.state().state.targets,
        [
            at.join("letters"),
            at.join("budget.csv"),
            at.join("notes.txt"),
            at.join("todo.TXT")
        ]
    );

    // Minus takes the names that match out again, and offers the
    // patterns that were used before.
    h.key_press(Key::Minus);
    wait_for(&mut h, "Take the names out of the selection that match:");
    assert!(shown(&h, "Used lately:"));
    h.get_by_label("Pattern").type_text("*.t?t");
    h.run_steps(2);
    h.get_by_label("Deselect").click();
    h.run_steps(3);
    wait_for(&mut h, "2 names that match *.t?t are no longer selected");
    assert_eq!(
        h.state().state.targets,
        [at.join("letters"), at.join("budget.csv")]
    );

    // A pattern that no name matches selects nothing more, and says so.
    h.key_press(Key::Plus);
    wait_for(&mut h, "Select the names that match:");
    h.get_by_label("Pattern").type_text("*.jpg");
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    wait_for(&mut h, "No name in this folder matches *.jpg");
    assert_eq!(h.state().state.targets.len(), 2);
}

#[test]
fn the_filter_opens_with_its_keys_without_the_vim_keys_and_takes_a_pattern() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    assert!(!h.state().state.vim);
    h.key_press_modifiers(Modifiers::COMMAND, Key::I);
    h.run_steps(3);
    // The box has the keys: what is typed narrows the list, and is not
    // the start of a name to jump to.
    type_keys(&mut h, "*.csv");
    h.run_steps(3);
    assert!(shown(&h, "budget.csv"));
    assert!(!shown(&h, "notes.txt"), "the list is not filtered");
    assert!(!shown(&h, "letters"));
    assert!(shown(&h, "3 not matching") || shown(&h, "3 hidden or not matching"));
    // Select by pattern only takes what the filter lists.
    h.state_mut().run(Action::SelectMatching {
        pattern: "*".to_owned(),
        add: true,
    });
    h.run_steps(3);
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
}

#[test]
fn a_server_is_signed_in_to_and_files_go_there_and_back() {
    let dir = sample();
    let at = dir.path().to_owned();
    // A folder of this machine stands in for the server, and asks for
    // a password.
    let served = tempfile::tempdir().unwrap();
    std::fs::create_dir(served.path().join("inbox")).unwrap();
    std::fs::write(served.path().join("on-server.txt"), "far away\n").unwrap();
    let server = ffss_core::remote::serve_folder("ui-server", served.path(), Some("sesame"));
    let far = server.path("/");
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");

    // Going there asks for the password, and says when it is wrong.
    h.state_mut().run(Action::GoToPath(far.clone()));
    wait_for(&mut h, "The password of tester on ui-server");
    assert!(shown(&h, "Not signed in to ui-server yet"));
    h.get_by_label("Password").type_text("wrong");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "That password was not taken");
    h.get_by_label("Password").type_text("sesame");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "on-server.txt");
    wait_for(&mut h, "Signed in to ui-server");
    // The path bar starts at the server.
    assert!(shown(&h, "ui-server"));
    assert_eq!(active_dir(&h), far);

    // The file there is copied, and pasted here.
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::C);
    h.run_steps(2);
    h.state_mut().run(Action::GoToPath(at.clone()));
    wait_for(&mut h, "budget.csv");
    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    wait_until(&mut h, "the copy from the server", || {
        at.join("on-server.txt").exists()
    });
    assert_eq!(text(at.join("on-server.txt")), "far away\n");

    // A file from here is pasted into a folder there, and listed.
    h.key_press(Key::Home);
    h.run_steps(2);
    for _ in 0..2 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::C);
    h.run_steps(2);
    h.state_mut().run(Action::GoToPath(far.join("inbox")));
    h.run_steps(6);
    assert_eq!(active_dir(&h), far.join("inbox"));
    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    wait_until(&mut h, "the copy to the server", || {
        served.path().join("inbox/budget.csv").exists()
    });
    wait_for(&mut h, "Copied 1 item to inbox");
    wait_for(&mut h, "budget.csv");

    // There is no trash there: Delete asks, and then it is gone.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::Delete);
    wait_for(&mut h, "Delete this for good?");
    h.get_by_label("Delete").click();
    wait_until(&mut h, "the delete on the server", || {
        !served.path().join("inbox/budget.csv").exists()
    });

    // Up from a folder of the server is the server, and no further.
    h.key_press(Key::Backspace);
    wait_for(&mut h, "on-server.txt");
    assert_eq!(active_dir(&h), far);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert_eq!(active_dir(&h), far);
}

#[test]
fn a_server_seen_for_the_first_time_and_a_locked_key_are_asked_about() {
    use ffss_app::dialogs::Dialog;
    use ffss_core::remote::{Answers, Ask};
    let dir = sample();
    let served = tempfile::tempdir().unwrap();
    std::fs::write(served.path().join("on-server.txt"), "").unwrap();
    let server = ffss_core::remote::serve_folder("asking", served.path(), Some("sesame"));
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");

    // The key a server shows is named, to be compared, before anything
    // is sent to it.
    let trust = Ask::Trust {
        fingerprint: "SHA256:abcdefgh".into(),
        kind: "ssh-ed25519".into(),
    };
    h.state_mut().state.dialog = Some(Dialog::sign_in(server.clone(), trust, Answers::default()));
    wait_for(&mut h, "ffss has not signed in to asking before");
    assert!(shown(&h, "ssh-ed25519 SHA256:abcdefgh"));
    h.get_by_label("Trust and sign in").click();
    // Trusted, it goes on to what it needs next.
    wait_for(&mut h, "The password of tester on asking");
    let Some(Dialog::SignIn { answers, .. }) = &h.state().state.dialog else {
        panic!("asks for the password");
    };
    assert_eq!(answers.trust.as_deref(), Some("SHA256:abcdefgh"));
    h.key_press(Key::Escape);
    h.run_steps(3);

    // A key that is locked asks for its passphrase, or is left out.
    let locked = Ask::Passphrase {
        key: "/home/anna/.ssh/id_ed25519".into(),
        wrong: true,
    };
    h.state_mut().state.dialog = Some(Dialog::sign_in(server.clone(), locked, Answers::default()));
    wait_for(
        &mut h,
        "The passphrase of the key /home/anna/.ssh/id_ed25519",
    );
    assert!(shown(&h, "That passphrase was not taken"));
    h.get_by_label("Use a password instead").click();
    wait_for(&mut h, "The password of tester on asking");
    let Some(Dialog::SignIn { answers, .. }) = &h.state().state.dialog else {
        panic!("asks for the password");
    };
    assert!(answers.no_locked_keys);
}

/// A folder with pictures in it: `wide.ppm`, 2048 pixels wide and 1024
/// high, and three small ones of the newer kinds.
fn pictures() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ffss-core/tests/pictures");
    for name in ["quad.avif", "quad.heic", "quad.jxl"] {
        std::fs::copy(samples.join(name), dir.path().join(name)).unwrap();
    }
    let mut wide = b"P6\n2048 1024\n255\n".to_vec();
    for y in 0..1024u32 {
        for x in 0..2048u32 {
            wide.extend([(x / 8) as u8, (y / 4) as u8, 90]);
        }
    }
    std::fs::write(dir.path().join("wide.ppm"), wide).unwrap();
    dir
}

/// The tiles of the Preview panes of the workspace that shows, as they
/// lie there.
fn preview_tiles(h: &Harness<'static, FfssApp>) -> Vec<egui_tiles::TileId> {
    (h.state().state.views.panes().iter())
        .map(|pane| pane.tile)
        .collect()
}

/// What the first Preview pane of the workspace that shows is anchored
/// to, and the second.
fn anchors(h: &Harness<'static, FfssApp>) -> Vec<Option<egui_tiles::TileId>> {
    (h.state().state.views.panes().iter())
        .map(|pane| pane.anchor)
        .collect()
}

/// The view the Preview pane of `tile` shows its picture in.
fn view_of(h: &Harness<'static, FfssApp>, tile: egui_tiles::TileId) -> ffss_app::picture::View {
    let views = &h.state().state.views;
    views.kept(views.root_of(tile))
}

/// The middle of the picture in the Preview pane of `tile`.
fn picture_at(h: &Harness<'static, FfssApp>, tile: egui_tiles::TileId) -> egui::Pos2 {
    let drawn = h.state().state.views.drawn(tile).expect("it was drawn");
    drawn.rect.center() + egui::vec2(0.0, 20.0)
}

/// One notch of the wheel, away from the hand.
fn wheel(h: &mut Harness<'static, FfssApp>, notches: f32) {
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, notches),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
}

#[test]
fn the_pages_of_a_pdf_file_are_previewed_and_turned() {
    use ffss_app::panes::{PAGE_BACK, PAGE_ON};
    let dir = tempfile::tempdir().unwrap();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ffss-core/tests/pictures");
    std::fs::copy(samples.join("pages.pdf"), dir.path().join("pages.pdf")).unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "pages.pdf");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    // A page of 96 by 64 points is 34 by 23 millimetres.
    wait_for(&mut h, "Page 1 of 3 · 34 × 23 mm · PDF");
    let preview = preview_tiles(&h)[0];
    let at = picture_at(&h, preview);
    h.hover_at(at);
    h.run_steps(2);
    wheel(&mut h, 2.0);
    let zoomed = view_of(&h, preview);
    // The keys turn the pages, and so do the buttons, at the same zoom.
    h.key_press_modifiers(Modifiers::ALT, Key::PageDown);
    wait_for(&mut h, "Page 2 of 3");
    assert_eq!(view_of(&h, preview), zoomed);
    h.get_by_label(PAGE_ON).click();
    wait_for(&mut h, "Page 3 of 3 · 23 × 34 mm · PDF");
    // Past the last page is the last page.
    h.key_press_modifiers(Modifiers::ALT, Key::PageDown);
    h.run_steps(5);
    assert_eq!(h.state().state.page(&dir.path().join("pages.pdf")), 2);
    h.get_by_label(PAGE_BACK).click();
    wait_for(&mut h, "Page 2 of 3");
    h.key_press_modifiers(Modifiers::ALT, Key::PageUp);
    wait_for(&mut h, "Page 1 of 3");
}

#[test]
fn pictures_of_the_newer_kinds_are_previewed() {
    let dir = pictures();
    let mut h = harness(dir.path());
    wait_for(&mut h, "wide.ppm");
    // The cursor starts on quad.avif; quad.heic and quad.jxl follow.
    for kind in ["AVIF", "HEIC", "JPEG XL"] {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
        // A build without the HEIC decoder shows such a file as bytes.
        if kind != "HEIC" || cfg!(feature = "heic") {
            wait_for(&mut h, &format!("96 × 64 pixels · {kind}"));
        }
    }
}

#[test]
fn a_picture_is_zoomed_with_the_wheel_and_moved_with_the_mouse() {
    use ffss_app::picture::View;
    let dir = pictures();
    let mut h = harness(dir.path());
    wait_for(&mut h, "wide.ppm");
    for _ in 0..4 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    wait_for(&mut h, "2048 × 1024 pixels · PNM");
    let preview = preview_tiles(&h)[0];
    assert_eq!(view_of(&h, preview), View::default());
    // The wheel zooms in at the pointer, a step for each notch.
    let at = picture_at(&h, preview);
    h.hover_at(at);
    h.run_steps(2);
    wheel(&mut h, 2.0);
    let zoomed = view_of(&h, preview);
    assert!((zoomed.zoom - 1.5625).abs() < 1e-3, "{zoomed:?}");
    // The mouse drags the picture: to the right shows what is left.
    drag(&mut h, at, at + egui::vec2(40.0, 0.0), Modifiers::NONE);
    let moved = view_of(&h, preview);
    assert!(moved.centre.x < zoomed.centre.x, "{moved:?}");
    assert_eq!(moved.zoom, zoomed.zoom);
    // The buttons over the picture: each pixel as one of the screen,
    // which is larger than this pane shows the small picture read for
    // the preview, so all its pixels are read.
    h.get_by_label(ffss_app::panes::ACTUAL).click();
    h.run_steps(3);
    let path = dir.path().join("wide.ppm");
    assert!(view_of(&h, preview).zoom > 2.0);
    wait_until(&mut h, "all the pixels are read", || true);
    assert!(h.state().state.looks_closer(&path, 0));
    wait_for(&mut h, "100%");
    h.get_by_label(ffss_app::panes::FIT).click();
    h.run_steps(3);
    assert_eq!(view_of(&h, preview), View::default());
    // They are let go once the picture is whole again.
    h.run_steps(3);
    assert!(!h.state().state.looks_closer(&path, 0));
    // The keys do the same, and another picture starts whole.
    h.key_press_modifiers(Modifiers::ALT, Key::Num1);
    h.run_steps(3);
    assert!(view_of(&h, preview).zoom > 2.0);
    h.key_press_modifiers(Modifiers::ALT, Key::Minus);
    h.run_steps(3);
    h.key_press(Key::ArrowUp);
    wait_for(&mut h, "96 × 64 pixels · JPEG XL");
    assert_eq!(view_of(&h, preview), View::default());
}

#[test]
fn two_previews_anchored_to_one_another_zoom_and_move_together() {
    use ffss_app::panes::PaneKind;
    use ffss_app::picture::View;
    use ffss_ui::layout::PaneOp;
    use ffss_ui::shell::Ask;
    let dir = pictures();
    let mut h = harness(dir.path());
    wait_for(&mut h, "wide.ppm");
    for _ in 0..4 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    wait_for(&mut h, "2048 × 1024 pixels · PNM");
    // The Preview pane goes under the panel it is a tab of, and the
    // Tasks pane that shows there now becomes a second Preview pane.
    let second = preview_tiles(&h)[0];
    let split = Ask::Pane {
        op: PaneOp::SplitDown,
        tile: Some(second),
    };
    h.state_mut().run(Action::Shell(split));
    h.run_steps(3);
    let first = {
        use ffss_ui::pane::Pane as _;
        let desk = &h.state().desk;
        let tree = &desk.workspaces[desk.active].tree;
        let is_tasks = |(_, tile): &(_, &egui_tiles::Tile<ffss_app::panes::Pane>)| matches!(tile, egui_tiles::Tile::Pane(pane) if pane.kind() == PaneKind::Tasks);
        *tree.tiles.iter().find(is_tasks).expect("a Tasks pane").0
    };
    let pane = h.state_mut().desk.pane_mut(first).expect("the Tasks pane");
    *pane = ffss_app::panes::Pane::Preview(Default::default());
    h.run_steps(3);
    wait_for(&mut h, "2048 × 1024 pixels · PNM");
    assert_eq!(preview_tiles(&h), [first, second]);
    assert!(picture_at(&h, first).y < picture_at(&h, second).y);
    assert_eq!(anchors(&h), [None, None]);
    // Each zooms on its own.
    h.hover_at(picture_at(&h, first));
    h.run_steps(2);
    wheel(&mut h, 3.0);
    let zoomed = view_of(&h, first);
    assert!(zoomed.zoom > 1.9);
    assert_eq!(view_of(&h, second), View::default());
    // The ⚓ button of the second one anchors it to the first.
    let button = (h.query_all_by_label("⚓"))
        .max_by(|a, b| a.rect().center().y.total_cmp(&b.rect().center().y))
        .expect("a ⚓ button");
    button.click();
    h.run_steps(3);
    assert!(shown(&h, ffss_app::panes::ALONE));
    h.get_by_label("Preview · wide.ppm").click();
    h.run_steps(3);
    let anchored_to = |h: &Harness<'static, FfssApp>, tile| {
        let panes = h.state().state.views.panes();
        panes.iter().find(|p| p.tile == tile).expect("there").anchor
    };
    assert_eq!(anchored_to(&h, second), Some(first));
    let said = h.state().state.status.clone().expect("a line about it").0;
    assert!(
        said.contains("same zoom and place as Preview · wide.ppm"),
        "{said}"
    );
    // It shows its picture as the first does, and what moves the one
    // moves the other.
    assert_eq!(view_of(&h, second), zoomed);
    let at = picture_at(&h, second);
    drag(&mut h, at, at + egui::vec2(-30.0, 0.0), Modifiers::NONE);
    let moved = view_of(&h, first);
    assert!(moved.centre.x > zoomed.centre.x, "{moved:?}");
    assert_eq!(view_of(&h, second), moved);
    // Shared, the view stays when another picture comes.
    h.key_press(Key::ArrowUp);
    wait_for(&mut h, "96 × 64 pixels · JPEG XL");
    assert_eq!(view_of(&h, second).zoom, moved.zoom);
    // The command lets the pane last clicked go, where it is, and
    // anchors it again.
    h.state_mut().state.shell.focused_pane = Some(second);
    h.state_mut().run(Action::ToggleAnchor);
    h.run_steps(3);
    assert_eq!(anchored_to(&h, second), None);
    h.hover_at(picture_at(&h, first));
    h.run_steps(2);
    wheel(&mut h, -1.0);
    assert!(view_of(&h, first).zoom < view_of(&h, second).zoom);
    h.state_mut().run(Action::ToggleAnchor);
    h.run_steps(3);
    assert_eq!(anchored_to(&h, second), Some(first));
    // The anchor is saved with the layout.
    let json = serde_json::to_string(&h.state().desk).unwrap();
    assert!(json.contains(r#""anchor":"#), "{json}");
    // When the first one is closed, the second is on its own again.
    let close = Ask::Pane {
        op: PaneOp::Close,
        tile: Some(first),
    };
    h.state_mut().run(Action::Shell(close));
    h.run_steps(3);
    assert_eq!(preview_tiles(&h), [second]);
    assert_eq!(anchored_to(&h, second), None);
    let said = h.state().state.status.clone().expect("a line about it").0;
    assert!(said.contains("was anchored to was closed"), "{said}");
    assert_eq!(link_of(&h, PaneKind::Preview).lock, None);
}

/// Opens the list of bookmarks with the folders of the sample as its
/// two bookmarks: letters is 1 and photos is 2.
fn bookmark_list(h: &mut Harness<'static, FfssApp>, at: &Path) {
    h.state_mut().state.bookmarks = vec![at.join("letters"), at.join("photos")];
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    wait_for(h, "Go to the same folder as in pane:");
    assert!(shown(h, "1 letters") && shown(h, "2 photos"));
}

#[test]
fn a_number_goes_to_its_bookmark_without_enter() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    bookmark_list(&mut h, &at);
    type_keys(&mut h, "2");
    h.run_steps(3);
    assert!(!h.state().bookmark_list.open);
    let photos = at.join("photos");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(photos.as_path())
    );
}

#[test]
fn letters_narrow_the_bookmarks_and_wait_for_enter_until_told_not_to() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // A bookmark is found by its whole path, and the path of the sample
    // is made of letters that differ from run to run: = and + are in
    // none, so each of them leaves one bookmark whatever the path is.
    for (folder, file) in [("to=do", "monday.txt"), ("in+out", "ledger.txt")] {
        std::fs::create_dir(at.join(folder)).unwrap();
        std::fs::write(at.join(folder).join(file), "").unwrap();
    }
    let open = |h: &mut Harness<'static, FfssApp>| {
        h.state_mut().state.bookmarks = vec![at.join("to=do"), at.join("in+out")];
        h.key_press_modifiers(Modifiers::COMMAND, Key::G);
        wait_for(h, "1 to=do");
        assert!(shown(h, "2 in+out"));
    };
    open(&mut h);
    type_keys(&mut h, "=");
    h.run_steps(3);
    // One is left, and it is still asked for with Enter.
    assert!(shown(&h, "1 to=do") && !shown(&h, "2 in+out"));
    assert!(h.state().bookmark_list.open);
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    h.key_press(Key::Enter);
    wait_for(&mut h, "monday.txt");
    assert!(!h.state().bookmark_list.open);

    // The box at the foot of the list lets typing go there by itself.
    open(&mut h);
    h.get_by_label("Go at once when typing leaves one").click();
    h.run_steps(3);
    assert!(h.state().state.go_when_alone);
    type_keys(&mut h, "+");
    wait_for(&mut h, "ledger.txt");
    assert!(!h.state().bookmark_list.open);
    let there = at.join("in+out");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(there.as_path()));
}

#[test]
fn the_arrows_and_the_mouse_choose_a_bookmark() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    bookmark_list(&mut h, &at);
    // The cursor starts on the first bookmark, not on line 0.
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    let photos = at.join("photos");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(photos.as_path())
    );
    bookmark_list(&mut h, &at);
    h.get_by_label_contains("1 letters").click();
    wait_for(&mut h, "to-anna.txt");
    assert!(!h.state().bookmark_list.open);
}

#[test]
fn zero_unfolds_into_the_other_files_panes_to_show_the_folder_of_one() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // With one Files pane there is nothing to unfold, and 0 does nothing.
    bookmark_list(&mut h, &at);
    assert!(shown(&h, "no other Files pane is open"));
    type_keys(&mut h, "0");
    assert!(h.state().bookmark_list.open && shown(&h, "1 letters"));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!h.state().bookmark_list.open);

    let (first, second) = two_files_panes(&mut h);
    let photos = at.join("photos");
    let go = Action::Go {
        tile: Some(second),
        to: photos.clone(),
    };
    h.state_mut().run(go);
    use_pane(&mut h, first);
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    bookmark_list(&mut h, &at);
    // 0 shows the other pane in place of the bookmarks, as number 1.
    type_keys(&mut h, "0");
    assert!(shown(&h, "1 photos") && !shown(&h, "1 letters"));
    // Backspace is the way back, and 0 and 1 the way there.
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert!(shown(&h, "1 letters"));
    type_keys(&mut h, "01");
    h.run_steps(3);
    assert!(!h.state().bookmark_list.open);
    assert_eq!(h.state().state.active_files, Some(first));
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(photos.as_path())
    );
}

fn drawer_keys(h: &mut Harness<'static, FfssApp>, key: Key) {
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, key);
    // It slides, which takes a few frames.
    h.run_steps(8);
}

#[test]
fn ctrl_shift_and_an_arrow_slide_a_drawer_in_and_out_again() {
    use ffss_app::panes::PaneKind;
    use ffss_ui::drawers::Edge;
    use ffss_ui::shell::Ask;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let open = |h: &Harness<'static, FfssApp>, edge| h.state().desk.drawers.get(edge).open;
    let files = h.state().state.active_files;
    // Empty, it offers the kinds of pane.
    drawer_keys(&mut h, Key::ArrowDown);
    assert!(open(&h, Edge::Bottom));
    assert!(shown(&h, "The bottom drawer is empty"));
    let (edge, kind) = (Edge::Bottom, PaneKind::Tasks);
    (h.state_mut()).run(Action::Shell(Ask::AddToDrawer { edge, kind }));
    h.run_steps(3);
    let nothing = "Nothing is being copied, moved or deleted.";
    assert!(shown(&h, nothing));
    assert!(!shown(&h, "The bottom drawer is empty"));
    // The workspace is still there beside it.
    assert!(shown(&h, "budget.csv"));
    // The same keys hide it. It keeps its pane.
    drawer_keys(&mut h, Key::ArrowDown);
    assert!(!open(&h, Edge::Bottom));
    assert!(!shown(&h, nothing));
    drawer_keys(&mut h, Key::ArrowDown);
    assert!(shown(&h, nothing));
    // Each edge has its own keys, and the three show together.
    drawer_keys(&mut h, Key::ArrowLeft);
    drawer_keys(&mut h, Key::ArrowRight);
    assert!(open(&h, Edge::Left) && open(&h, Edge::Right) && open(&h, Edge::Bottom));
    assert!(shown(&h, "The left drawer is empty"));
    assert!(shown(&h, "The right drawer is empty"));
    assert!(shown(&h, nothing) && shown(&h, "budget.csv"));
    // Each lies at its edge, with the workspace in the room they leave.
    let at = |text: &str| middle_of(&h, text);
    let (left, right) = (
        at("The left drawer is empty"),
        at("The right drawer is empty"),
    );
    let (bottom, list) = (at(nothing), at("budget.csv"));
    assert!(left.x < list.x && list.x < right.x, "{left} {list} {right}");
    assert!(
        left.x < bottom.x && bottom.x < right.x,
        "{left} {bottom} {right}"
    );
    assert!(list.y < bottom.y, "{list} {bottom}");
    for key in [Key::ArrowLeft, Key::ArrowRight, Key::ArrowDown] {
        drawer_keys(&mut h, key);
    }
    assert!(Edge::ALL.into_iter().all(|edge| !open(&h, edge)));
    // The Files pane is the one the keys go to again.
    assert_eq!(h.state().state.active_files, files);
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    let picked = h.state().state.picked.as_ref().map(|(p, _)| p.clone());
    assert_eq!(picked, Some(dir.path().join("letters")));
}

#[test]
fn a_drawer_shows_in_focus_mode_and_its_pane_is_found_while_it_is_hidden() {
    use ffss_app::panes::PaneKind;
    use ffss_ui::drawers::Edge;
    use ffss_ui::pane::Pane as _;
    use ffss_ui::shell::Ask;
    use ffss_ui::windows::MoveTo;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // The Tasks pane, a tab that does not show, goes to the right drawer.
    let edge = Edge::Right;
    let tasks = {
        let desk = &h.state().desk;
        let tree = &desk.workspaces[desk.active].tree;
        let is_tasks = |(_, tile): &(_, &egui_tiles::Tile<ffss_app::panes::Pane>)| matches!(tile, egui_tiles::Tile::Pane(pane) if pane.kind() == PaneKind::Tasks);
        *tree.tiles.iter().find(is_tasks).expect("a Tasks pane").0
    };
    let nothing = "Nothing is being copied, moved or deleted.";
    assert!(!shown(&h, nothing));
    let to_drawer = Ask::MovePane {
        tile: Some(tasks),
        to: MoveTo::Drawer(edge),
    };
    h.state_mut().run(Action::Shell(to_drawer));
    h.run_steps(8);
    assert!(shown(&h, nothing));
    drawer_keys(&mut h, Key::ArrowRight);
    assert!(!shown(&h, nothing));
    // Asked for, the Tasks pane of the drawer slides in: no second one.
    h.state_mut().run(Action::ShowTasks);
    h.run_steps(8);
    assert!(h.state().desk.drawers.get(edge).open);
    assert!(shown(&h, nothing));
    let tasks = (h.state().desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .filter(|tile| matches!(tile, egui_tiles::Tile::Pane(ffss_app::panes::Pane::Tasks)))
        .count();
    assert_eq!(tasks, 1);
    // Focus mode hides the bars, not the drawer, and its keys still work.
    h.state_mut().run(Action::ToggleFocus);
    h.run_steps(3);
    assert!(focus_mode(&h));
    assert!(!shown(&h, "Help") && shown(&h, nothing));
    drawer_keys(&mut h, Key::ArrowRight);
    assert!(!shown(&h, nothing) && shown(&h, "budget.csv"));
    drawer_keys(&mut h, Key::ArrowRight);
    assert!(shown(&h, nothing));
}

#[test]
fn a_files_pane_in_a_drawer_is_still_the_one_a_locked_pane_goes_by() {
    use ffss_app::panes::PaneKind;
    use ffss_ui::drawers::Edge;
    use ffss_ui::shell::Ask;
    use ffss_ui::windows::MoveTo;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let (first, second) = two_files_panes(&mut h);
    use_pane(&mut h, second);
    h.state_mut().state.shell.focused_pane = None;
    h.state_mut().run(Action::ToggleLink);
    h.run_steps(3);
    let name = ffss_app::panes::folder_name(dir.path());
    h.get_by_label(&format!("Preview: lock to {name} (2)"))
        .click();
    h.run_steps(3);
    assert_eq!(link_of(&h, PaneKind::Preview).lock, Some(second));
    // It goes to the left drawer, where it has another tile: the lock
    // goes with it.
    let to_drawer = Ask::MovePane {
        tile: Some(second),
        to: MoveTo::Drawer(Edge::Left),
    };
    h.state_mut().run(Action::Shell(to_drawer));
    h.run_steps(8);
    let there = link_of(&h, PaneKind::Preview).lock.expect("still locked");
    assert_eq!(Edge::of_tile(there), Some(Edge::Left));
    assert!(h.state().state.sources.order.contains(&there));
    // The drawer is hidden: the pane was not closed, and the lock stays.
    drawer_keys(&mut h, Key::ArrowLeft);
    h.run_steps(3);
    assert!(!h.state().desk.drawers.get(Edge::Left).open);
    assert_eq!(link_of(&h, PaneKind::Preview).lock, Some(there));
    // The Files pane that shows is the one commands go to.
    h.run_steps(3);
    assert_eq!(h.state().state.active_files, Some(first));
}

#[cfg(unix)]
#[test]
fn a_terminal_in_the_bottom_drawer_takes_the_keys_when_it_slides_in() {
    use ffss_ui::drawers::Edge;
    use ffss_ui::shell::Ask;
    use ffss_ui::windows::MoveTo;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    open_terminal(&mut h, "/bin/sh", &[]);
    let to_drawer = Ask::MovePane {
        tile: None,
        to: MoveTo::Drawer(Edge::Bottom),
    };
    h.state_mut().run(Action::Shell(to_drawer));
    h.run_steps(8);
    let open = |h: &Harness<'static, FfssApp>| h.state().desk.drawers.get(Edge::Bottom).open;
    assert!(open(&h));
    type_keys(&mut h, "echo $((6*7))x");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "42x");
    // Its keys hide it though the shell has the keys, and the shell
    // goes on running.
    drawer_keys(&mut h, Key::ArrowDown);
    assert!(!open(&h));
    assert_eq!(h.state().state.terminals.len(), 1);
    // What is typed now is not the shell's: the cursor of the Files
    // pane moves. The Files pane has the keys once no widget holds
    // them and nothing asks a question.
    let files_have_keys = |h: &Harness<'static, FfssApp>| {
        h.ctx.memory(|m| m.focused()).is_none() && !h.state().state.modal
    };
    for _ in 0..50 {
        if files_have_keys(&h) {
            break;
        }
        h.run_steps(1);
    }
    assert!(
        files_have_keys(&h),
        "the Files pane never got the keys: focus {:?}, a question open: {}, said: {:?}",
        h.ctx.memory(|m| m.focused()),
        h.state().state.modal,
        h.state().state.status,
    );
    h.key_press(Key::ArrowDown);
    let picked =
        |h: &Harness<'static, FfssApp>| (h.state().state.picked.as_ref()).map(|(p, _)| p.clone());
    for _ in 0..20 {
        h.run_steps(1);
        if picked(&h).is_some() {
            break;
        }
    }
    assert_eq!(
        picked(&h),
        Some(dir.path().join("letters")),
        "focus {:?}, a question open: {}, said: {:?}",
        h.ctx.memory(|m| m.focused()),
        h.state().state.modal,
        h.state().state.status,
    );
    // Back, it is typed in at once.
    drawer_keys(&mut h, Key::ArrowDown);
    assert!(open(&h));
    type_keys(&mut h, "echo $((5*5))y");
    h.key_press(Key::Enter);
    wait_for_terminal(&mut h, "25y");
}

/// Copies `name` of the sample folder and goes into its folder `photos`.
fn copy_and_go_into_photos(h: &mut Harness<'static, FfssApp>, at: &Path, name: &str) {
    wait_for(h, "budget.csv");
    h.state_mut().run(Action::GoToPath(at.join(name)));
    wait_until(h, "the cursor", || true);
    for _ in 0..200 {
        h.run_steps(3);
        if h.state().state.targets == [at.join(name)] {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(h.state().state.targets, [at.join(name)]);
    h.state_mut().run(Action::Copy);
    h.run_steps(2);
    h.state_mut().run(Action::Go {
        tile: None,
        to: at.join("photos"),
    });
    for _ in 0..200 {
        h.run_steps(3);
        if h.state().state.active_dir.as_deref() == Some(at.join("photos").as_path()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("photos is not shown");
}

#[cfg(unix)]
#[test]
fn what_was_copied_is_pasted_as_a_link_that_leads_to_it() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    copy_and_go_into_photos(&mut h, &at, "notes.txt");
    h.state_mut().run(Action::PasteLink { hard: false });
    wait_for(&mut h, "Made a link to 1 item in photos");
    let link = at.join("photos/notes.txt");
    assert_eq!(std::fs::read_link(&link).unwrap(), at.join("notes.txt"));
    assert_eq!(text(&link), "buy milk\n");
    // The command is found by its name, as every command is.
    use ffss_ui::keymap::Command as _;
    let labels: Vec<String> = ffss_app::commands::Cmd::all()
        .into_iter()
        .map(|c| c.label())
        .collect();
    assert!(labels.iter().any(|l| l.starts_with("Paste a link")));
    assert!(labels.iter().any(|l| l.starts_with("Paste a hard link")));
}

#[test]
fn what_was_copied_is_pasted_as_a_second_name_of_the_same_file() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    copy_and_go_into_photos(&mut h, &at, "notes.txt");
    h.state_mut().run(Action::PasteLink { hard: true });
    wait_for(&mut h, "Made a link to 1 item in photos");
    // What is written under one name is read under the other.
    std::fs::write(at.join("photos/notes.txt"), "buy bread\n").unwrap();
    assert_eq!(text(at.join("notes.txt")), "buy bread\n");
}

#[test]
fn properties_change_the_date_a_file_was_changed() {
    let dir = sample();
    let at = dir.path().to_owned();
    let notes = at.join("notes.txt");
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::ALT, Key::Enter);
    wait_for(&mut h, "9 B (9 bytes)");
    // What is no date is said, and cannot be applied.
    let typed = |h: &mut Harness<'static, FfssApp>, date: &str| {
        let Some(ffss_app::dialogs::Dialog::Properties { edits, .. }) =
            &mut h.state_mut().state.dialog
        else {
            panic!("the Properties are not open");
        };
        edits.modified = date.to_owned();
        h.run_steps(2);
    };
    assert!(shown(&h, "Date changed"));
    typed(&mut h, "last week");
    wait_for(&mut h, "Changed is not a date");
    typed(&mut h, "2001-09-09 03:46:40");
    assert!(!shown(&h, "Changed is not a date"));
    h.get_by_label("Apply").click();
    wait_for(&mut h, "Changed the dates of notes.txt");
    let then = ffss_core::info::when_typed("2001-09-09 03:46:40").unwrap();
    assert_eq!(std::fs::metadata(&notes).unwrap().modified().unwrap(), then);
    // And it is undone.
    h.state_mut().run(Action::Undo);
    wait_until(&mut h, "the date to go back", || {
        std::fs::metadata(&notes).unwrap().modified().unwrap() != then
    });
}

#[test]
fn the_trash_pane_lists_the_trash_and_asks_before_it_is_emptied() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ShowTrash);
    // The trash is of whoever runs the tests, so it is only looked at.
    wait_for(&mut h, "Empty the trash…");
    assert!(shown(&h, "Put back"));
    h.state_mut().run(Action::AskEmptyTrash);
    wait_for(&mut h, "Delete everything in the trash, for good?");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!shown(&h, "Delete everything in the trash, for good?"));
    assert_eq!(h.state().state.running(), 0);
}

#[test]
fn what_the_user_may_not_do_is_asked_about_before_the_administrator_does_it() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let job = ffss_core::ops::Job::Delete(vec![at.join("notes.txt")]);
    h.state_mut().state.dialog = Some(ffss_app::dialogs::Dialog::AsAdmin {
        job,
        why: "Could not delete notes.txt: Permission denied (os error 13)".into(),
    });
    wait_for(&mut h, "The administrator of this computer may.");
    assert!(shown(&h, "Delete notes.txt"));
    assert!(shown(&h, "Do it as the administrator"));
    // Nothing is done until it is said.
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(at.join("notes.txt").exists());
    assert_eq!(h.state().state.running(), 0);
}

#[test]
fn the_status_line_says_how_much_room_the_disk_has() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    wait_for(&mut h, " free");
}

/// A folder of 1000 bytes: `films` with 400 and 200, `docs` with 300 in
/// `tax` and 10 beside it, a song of 80 and three small files.
fn sized() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::create_dir_all(at.join("docs/tax")).unwrap();
    std::fs::create_dir(at.join("films")).unwrap();
    let files = [
        ("films/long.mkv", 400),
        ("films/short.mkv", 200),
        ("docs/tax/2026.pdf", 300),
        ("docs/letter.txt", 10),
        ("song.flac", 80),
        ("a.txt", 1),
        ("b.txt", 2),
        ("c.txt", 7),
    ];
    for (name, bytes) in files {
        std::fs::write(at.join(name), vec![0; bytes]).unwrap();
    }
    dir
}

/// The Space pane that is open.
fn space_of(h: &Harness<'static, FfssApp>) -> ffss_app::space::SpacePane {
    let desk = &h.state().desk;
    let tree = &desk.workspaces[desk.active].tree;
    (tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(ffss_app::panes::Pane::Space(space)) => Some(space.clone()),
            _ => None,
        })
        .expect("a Space pane")
}

#[test]
fn the_space_pane_draws_what_takes_the_room_in_the_folder_and_looks_inside() {
    use ffss_app::space::Chart;
    let dir = sized();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "song.flac");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSpace);
    // The rings: each part of the folder is named with its size.
    wait_for(&mut h, "films, 600 B");
    assert_eq!(space_of(&h).chart, Chart::Rings);
    for part in ["docs, 310 B", "song.flac, 80 B", "1000 B · 6 entries"] {
        assert!(shown(&h, part), "{part} is not shown");
    }
    // The part under the pointer says how large it is, and its share.
    let over = middle_of(&h, "films, 600 B");
    h.hover_at(over);
    wait_for(&mut h, "60% of what is shown");
    assert!(shown(&h, "2 entries in it"));
    // A click on a folder looks inside it, here: the Files pane stays.
    h.get_by_label("films, 600 B").click();
    wait_for(&mut h, "long.mkv, 400 B");
    assert!(shown(&h, "short.mkv, 200 B"));
    assert_eq!(space_of(&h).at, Some(at.join("films")));
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    // Up goes back out.
    h.get_by_label("⬆ Up").click();
    wait_for(&mut h, "docs, 310 B");
    assert_eq!(space_of(&h).at, None);
    // The same as boxes: a folder's box holds those of what is in it.
    h.get_by_label("Boxes").click();
    wait_for(&mut h, "docs, 310 B");
    assert_eq!(space_of(&h).chart, Chart::Boxes);
    assert!(shown(&h, "song.flac, 80 B"));
    h.get_by_label("docs, 310 B").click();
    wait_for(&mut h, "tax, 300 B");
    assert_eq!(space_of(&h).at, Some(at.join("docs")));
    // Back to the folder of the Files pane.
    h.get_by_label("↩ Files pane").click();
    wait_for(&mut h, "docs, 310 B");
    assert_eq!(space_of(&h).at, None);
    // And as a list, the largest first.
    h.get_by_label("Bars").click();
    wait_for(&mut h, "films, 600 B");
    let down = |label: &str| middle_of(&h, label).y;
    assert!(down("films, 600 B") < down("docs, 310 B"));
    assert!(down("docs, 310 B") < down("song.flac, 80 B"));
    // A click on a file shows it in the Files pane, in its folder, and
    // the pane then draws that folder.
    h.get_by_label("docs, 310 B").click();
    wait_for(&mut h, "letter.txt, 10 B");
    h.get_by_label("letter.txt, 10 B").click();
    wait_until(&mut h, "the Files pane shows docs", || true);
    wait_for(&mut h, "tax, 300 B");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("docs").as_path())
    );
    // The cursor is on the file once its folder was read.
    let letter = at.join("docs/letter.txt");
    for _ in 0..300 {
        h.run_steps(3);
        if h.state().state.picked.as_ref().map(|(p, _)| p) == Some(&letter) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let picked = h.state().state.picked.as_ref().map(|(p, _)| p.clone());
    assert_eq!(picked, Some(letter));
    assert_eq!(space_of(&h).at, None);
    // And the Files pane is sent to a folder that was gone into here.
    h.get_by_label("tax, 300 B").click();
    wait_for(&mut h, "2026.pdf, 300 B");
    assert_eq!(space_of(&h).at, Some(at.join("docs/tax")));
    h.get_by_label("Show in Files").click();
    wait_until(&mut h, "the Files pane shows tax", || true);
    wait_for(&mut h, "2026.pdf, 300 B");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("docs/tax").as_path())
    );
    assert_eq!(space_of(&h).at, None);
    // The choice of picture is kept with the layout.
    let kept = serde_json::to_string(&ffss_app::panes::Pane::Space(space_of(&h))).unwrap();
    assert_eq!(kept, r#"{"kind":"Space","chart":"Bars"}"#);
}

#[test]
fn the_space_pane_says_why_a_folder_s_sizes_are_not_known() {
    let dir = sized();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "song.flac");
    // Only the names under `films` are read.
    h.state_mut().state.read_names_of(&at.join("films"));
    h.state_mut().run(Action::ShowSpace);
    wait_for(&mut h, "are not known: only what is under");
    assert!(shown(&h, "Read all disks"));
    // In the folder that was read, it draws.
    h.state_mut().run(Action::Go {
        tile: None,
        to: at.join("films"),
    });
    wait_for(&mut h, "long.mkv, 400 B");
}

#[test]
fn a_space_pane_locked_to_a_files_pane_takes_it_along() {
    let dir = sized();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "song.flac");
    let files = h.state().state.active_files.expect("a Files pane");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSpace);
    wait_for(&mut h, "films, 600 B");
    // Locked to the Files pane, as its 🔗 button does.
    {
        let desk = &mut h.state_mut().desk;
        let active = desk.active;
        for (_, tile) in desk.workspaces[active].tree.tiles.iter_mut() {
            if let egui_tiles::Tile::Pane(ffss_app::panes::Pane::Space(space)) = tile {
                space.link.lock = Some(files);
            }
        }
    }
    h.run_steps(3);
    // A click on a folder goes into it in both panes.
    h.get_by_label("films, 600 B").click();
    wait_for(&mut h, "long.mkv, 400 B");
    assert_eq!(
        h.state().state.active_dir.as_deref(),
        Some(at.join("films").as_path())
    );
    assert_eq!(space_of(&h).at, None);
    // And Up goes back out in both.
    h.get_by_label("⬆ Up").click();
    wait_for(&mut h, "docs, 310 B");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    assert_eq!(space_of(&h).at, None);
}

/// Notes `value` on `path` under `name`, as a program that tags files
/// does. False when the disk keeps no such notes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn note(path: &Path, name: &std::ffi::CStr, value: &[u8]) -> bool {
    rustix::fs::setxattr(path, name, value, rustix::fs::XattrFlags::empty()).is_ok()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn the_tags_and_stars_of_a_file_are_shown_in_the_list_and_the_properties() {
    let dir = sample();
    let at = dir.path().to_owned();
    // A disk that keeps no notes has no tags to show.
    if !note(&at.join("notes.txt"), c"user.xdg.tags", b"holiday,family") {
        return;
    }
    assert!(note(&at.join("notes.txt"), c"user.baloo.rating", b"8"));
    assert!(note(
        &at.join("notes.txt"),
        c"user.xdg.comment",
        b"For Anna"
    ));
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    wait_for(&mut h, "★★★★ holiday, family");
    // The column is taken away and brought back.
    h.state_mut().run(Action::ToggleTags);
    h.run_steps(3);
    assert!(!shown(&h, "holiday, family"));
    h.state_mut().run(Action::ToggleTags);
    wait_for(&mut h, "★★★★ holiday, family");
    // A tag given while the folder is shown comes by itself.
    assert!(note(&at.join("budget.csv"), c"user.xdg.tags", b"money"));
    wait_for(&mut h, "money");
    h.key_press(Key::End);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::ALT, Key::Enter);
    wait_for(&mut h, "★★★★ (4 of 5)");
    assert!(shown(&h, "For Anna"));
}

/// A folder with code, a page that leads to another page and to the
/// web, and an XML file: docs, then add.rs, index.md and ships.xml.
fn harbour() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::create_dir(at.join("docs")).unwrap();
    std::fs::write(
        at.join("add.rs"),
        "// Adds.\nfn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n",
    )
    .unwrap();
    std::fs::write(
        at.join("index.md"),
        "# Harbour log\n\nRead [the guide](docs/guide.md#set-up) or go to [the web](https://example.org/ships).\n\n\
         - [x] ships are **listed**\n\n```rust\nlet in_port = true;\n```\n",
    )
    .unwrap();
    std::fs::write(
        at.join("docs/guide.md"),
        "# Getting started\n\nBack to [the start](../index.md).\n\n## Set up\n\nRun it.\n",
    )
    .unwrap();
    std::fs::write(
        at.join("ships.xml"),
        "<?xml version=\"1.0\"?>\n<harbour>\n  <ship id=\"aurora\">\n    <name>Aurora</name>\n    \
         <flag>NO</flag>\n  </ship>\n</harbour>\n",
    )
    .unwrap();
    dir
}

/// Moves the cursor of the Files pane down `rows` rows.
fn down(h: &mut Harness<'static, FfssApp>, rows: usize) {
    for _ in 0..rows {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
}

#[test]
fn code_under_the_cursor_is_previewed_in_its_language() {
    let dir = harbour();
    let mut h = harness(dir.path());
    wait_for(&mut h, "ships.xml");
    // docs, then add.rs.
    down(&mut h, 2);
    wait_for(&mut h, "fn add(a: u32, b: u32) -> u32 {");
    // What is known of the file says its language.
    assert!(shown(&h, " · Rust"));
    // Each line is a row of its own.
    assert!(shown(&h, "// Adds."));
    assert!(!shown(&h, "// Adds.\nfn"));
}

#[test]
fn a_markdown_file_is_previewed_as_a_page_whose_links_are_followed() {
    use ffss_app::panes::{AS_TEXT, LINK_BACK};
    let dir = harbour();
    let mut h = harness(dir.path());
    wait_for(&mut h, "ships.xml");
    // The Files pane has a button to go back too.
    let backs = h.query_all_by_label(LINK_BACK).count();
    // docs, add.rs, then index.md.
    down(&mut h, 3);
    wait_for(&mut h, "Harbour log");
    // The page, not the text it is written as.
    assert!(!shown(&h, "# Harbour log"));
    assert!(shown(&h, "listed"));
    assert!(!shown(&h, "**listed**"));
    assert!(shown(&h, "let in_port = true;"));
    assert!(!shown(&h, "```"));

    // A link to another file is followed in the pane: the cursor stays.
    h.get_by_label("the guide").click();
    wait_for(&mut h, "Getting started");
    assert!(shown(&h, "Reached by a link from index.md"));
    assert!(shown(&h, "Run it."));
    assert_eq!(picked_name(&h).as_deref(), Some("index.md"));
    // There is a way back now, and from there forward again.
    assert_eq!(h.query_all_by_label(LINK_BACK).count(), backs + 1);
    rightmost(&h, LINK_BACK).click();
    wait_for(&mut h, "Harbour log");
    assert!(!shown(&h, "Reached by a link"));
    rightmost(&h, ffss_app::panes::LINK_FORWARD).click();
    wait_for(&mut h, "Getting started");
    // A link in the page that was reached leads on, here back to the
    // first one.
    h.get_by_label("the start").click();
    wait_for(&mut h, "Harbour log");
    assert!(!shown(&h, "Reached by a link"));

    // A place on the web is for the browser.
    h.get_by_label("the web").click();
    h.step();
    let opened: Vec<String> = (h.output().platform_output.commands.iter())
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, ["https://example.org/ships"]);

    // The text the page is written as, from the button and back by the
    // command.
    h.get_by_label(AS_TEXT).click();
    wait_for(&mut h, "# Harbour log");
    assert!(shown(&h, "- [x] ships are **listed**"));
    h.state_mut().run(Action::ToggleAsText);
    h.run_steps(3);
    assert!(!shown(&h, "# Harbour log"));
    assert!(shown(&h, "Harbour log"));

    // The way ends when the cursor moves on.
    h.get_by_label("the guide").click();
    wait_for(&mut h, "Getting started");
    down(&mut h, 1);
    wait_for(&mut h, "<harbour>");
    h.key_press(Key::ArrowUp);
    wait_for(&mut h, "Harbour log");
    assert!(!shown(&h, "Reached by a link"));
    assert_eq!(h.query_all_by_label(LINK_BACK).count(), backs);
}

/// The button called `label` that is furthest to the right: the one of
/// the Preview pane, where the Files pane has one of the same name.
fn rightmost<'a>(h: &'a Harness<'static, FfssApp>, label: &'a str) -> egui_kittest::Node<'a> {
    (h.query_all_by_label(label))
        .max_by(|a, b| a.rect().center().x.total_cmp(&b.rect().center().x))
        .unwrap_or_else(|| panic!("{label:?} is not shown"))
}

/// The name of what the cursor of the Files pane last used is on.
fn picked_name(h: &Harness<'static, FfssApp>) -> Option<String> {
    let picked = h.state().state.picked.as_ref()?;
    Some(picked.1.name.clone())
}

#[test]
fn an_xml_file_is_previewed_as_a_tree_that_folds() {
    use ffss_app::rich::{FOLD_ALL, UNFOLD_ALL};
    let dir = harbour();
    let mut h = harness(dir.path());
    wait_for(&mut h, "ships.xml");
    // docs, add.rs, index.md, then ships.xml.
    down(&mut h, 4);
    wait_for(&mut h, "<name>Aurora</name>");
    assert!(shown(&h, "XML, 4 elements"));
    assert!(shown(&h, "</harbour>"));
    // A click on an element folds it, and says how much is in it.
    h.get_by_label_contains("<ship id=\"aurora\">").click();
    h.run_steps(3);
    assert!(!shown(&h, "<name>Aurora</name>"));
    assert!(shown(&h, "<ship id=\"aurora\"> … </ship>  2 inside"));
    h.get_by_label_contains("<ship id=\"aurora\">").click();
    h.run_steps(3);
    assert!(shown(&h, "<name>Aurora</name>"));
    // All at once: the outermost element stays open.
    h.get_by_label(FOLD_ALL).click();
    h.run_steps(3);
    assert!(!shown(&h, "<name>Aurora</name>"));
    assert!(shown(&h, "</harbour>"));
    h.get_by_label(UNFOLD_ALL).click();
    h.run_steps(3);
    assert!(shown(&h, "<flag>NO</flag>"));
    // The text of the file, as it was written.
    h.get_by_label(ffss_app::panes::AS_TEXT).click();
    wait_for(&mut h, "<?xml version=\"1.0\"?>");
    assert!(!shown(&h, UNFOLD_ALL));
}

/// Types `text` into the text box called `label`, as after a click
/// into it.
fn type_into(h: &mut Harness<'static, FfssApp>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    h.run_steps(3);
    h.get_by_label(label).type_text(text);
    h.run_steps(3);
}

/// A program made for a test: started with a file, it leaves an empty
/// file beside it whose name ends in `.<mark>`. Not for macOS, where a
/// program is named as an application and not as a command, so the
/// tests that open a file with one are not run there.
#[cfg(all(unix, not(target_os = "macos")))]
fn marking_program(at: &Path, mark: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let program = at.join(format!("mark-{mark}"));
    std::fs::write(&program, format!("#!/bin/sh\n: > \"$1.{mark}\"\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program.display().to_string()
}

/// Puts the cursor on the row `name` of the list and presses Enter.
#[cfg(all(unix, not(target_os = "macos")))]
fn open_row(h: &mut Harness<'static, FfssApp>, name: &str) {
    click_row(h, name);
    h.key_press(Key::Enter);
}

/// Puts the cursor on the row `name` of the list.
#[cfg(all(unix, not(target_os = "macos")))]
fn click_row(h: &mut Harness<'static, FfssApp>, name: &str) {
    let row = middle_of(h, name);
    h.hover_at(row);
    h.run_steps(2);
    let click = |pressed| egui::Event::PointerButton {
        pos: row,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(click(true));
    h.event(click(false));
    h.run_steps(3);
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_row_of_file_types_names_the_program_a_file_is_opened_with() {
    let dir = sample();
    let tools = tempfile::tempdir().unwrap();
    let program = marking_program(tools.path(), "seen");
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.get_by_label("Edit").click();
    h.run_steps(3);
    h.get_by_label_contains("File types").click();
    wait_for(&mut h, "No rows yet.");
    h.get_by_label("Add a row").click();
    h.run_steps(3);
    type_into(&mut h, "Files of row 1", "csv");
    h.run_steps(3);
    type_into(&mut h, "Program of row 1", &program);
    h.run_steps(3);
    // What the table says about a name is told before a file is opened.
    type_into(&mut h, "Try a name", "sums.CSV");
    wait_for(&mut h, "Row 1 opens it with");
    {
        let rows = h.state().state.kinds.openers();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].kinds.as_str(), rows[0].value.as_str()),
            ("csv", program.as_str())
        );
    }
    // The window is closed, and the file opened as any file is.
    h.state_mut().run(Action::OpenKinds);
    h.run_steps(3);
    open_row(&mut h, "budget.csv");
    wait_for(&mut h, "budget.csv.seen");
    assert!(dir.path().join("budget.csv.seen").exists());
    // A row can be taken away again.
    h.state_mut().run(Action::OpenKinds);
    wait_for(&mut h, "Remove");
    h.get_by_label("Remove").click();
    wait_for(&mut h, "No rows yet.");
    assert!(h.state().state.kinds.openers().is_empty());
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_row_for_a_type_opens_with_a_program_of_the_desktop() {
    use ffss_core::by_kind::Rule;
    let dir = sample();
    let desk = tempfile::tempdir().unwrap();
    let tools = tempfile::tempdir().unwrap();
    let program = marking_program(tools.path(), "first");
    let mut h = harness(dir.path());
    let _ = (h.state().state.desktop.sources).set(desktop(desk.path()));
    // The first row that names a file counts: the one for the name of
    // one file, above the one for every text file.
    let rows = vec![
        Rule::new("notes.*", &program),
        Rule::new("text/plain", "editor.desktop"),
    ];
    h.state_mut().state.kinds.set(rows, Vec::new());
    wait_for(&mut h, "budget.csv");
    // A file with no end to its name is text by what is in it.
    std::fs::write(dir.path().join("README"), "Read me first.\n").unwrap();
    wait_for(&mut h, "README");
    open_row(&mut h, "README");
    wait_for(&mut h, "README.edited");
    open_row(&mut h, "notes.txt");
    wait_for(&mut h, "notes.txt.first");
    assert!(!dir.path().join("notes.txt.edited").exists());
    // The window offers the programs of the desktop by their names.
    h.state_mut().run(Action::OpenKinds);
    wait_for(&mut h, "An editor");
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn open_with_can_be_kept_for_every_file_of_the_kind() {
    let dir = sample();
    let tools = tempfile::tempdir().unwrap();
    let program = marking_program(tools.path(), "kept");
    std::fs::write(dir.path().join("other.csv"), "a,b\n").unwrap();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    click_row(&mut h, "budget.csv");
    h.state_mut().run(Action::AskOpenWith);
    wait_for(&mut h, "Always open files that end in .csv with it");
    h.get_by_label("Always open files that end in .csv with it")
        .click();
    h.run_steps(3);
    type_into(&mut h, "Program", &program);
    h.run_steps(3);
    h.get_by_label("Open").click();
    wait_for(&mut h, "budget.csv.kept");
    {
        let rows = h.state().state.kinds.openers();
        assert_eq!(
            (rows[0].kinds.as_str(), rows[0].value.as_str()),
            ("*.csv", program.as_str())
        );
    }
    // Another file of the kind is opened with it by Enter alone.
    open_row(&mut h, "other.csv");
    wait_for(&mut h, "other.csv.kept");
}

#[test]
fn the_colours_of_file_types_are_chosen_row_by_row() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::OpenKinds);
    wait_for(&mut h, "Colours");
    h.get_by_label("Colours").click();
    wait_for(&mut h, "Add the usual colours");
    h.get_by_label("Add the usual colours").click();
    wait_for(&mut h, "Files of row 7");
    // A second click adds nothing that is there.
    h.get_by_label("Add the usual colours").click();
    h.run_steps(3);
    assert_eq!(h.state().state.kinds.colors().len(), 7);
    assert!(shown(&h, "Colour of row 1: Blue") && shown(&h, "Colour of row 2: Magenta"));
    // Folders are the first row, pictures the second.
    type_into(&mut h, "Try a name", "beach.png");
    wait_for(&mut h, "Row 2 shows it like this:");
    // The list is still drawn with the table in use.
    h.state_mut().run(Action::OpenKinds);
    h.run_steps(3);
    assert!(shown(&h, "letters") && shown(&h, "budget.csv"));
}

#[test]
fn the_setup_is_written_to_a_file_and_taken_from_it_again() {
    use ffss_app::setup::FILE_NAME;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.bookmarks = vec![dir.path().join("photos")];
    h.state_mut().state.vim = true;
    h.get_by_label("Edit").click();
    h.run_steps(3);
    h.get_by_label_contains("Export setup…").click();
    h.run_steps(3);
    // The file is offered in the folder that shows.
    h.get_by_label("Export setup").click();
    wait_for(&mut h, "The setup is in");
    let file = dir.path().join(FILE_NAME);
    let first = std::fs::read_to_string(&file).unwrap();
    assert!(first.contains("\"ffss_setup\": 1"));
    // A file that is there is not replaced without a question.
    h.state_mut()
        .state
        .bookmarks
        .push(dir.path().join("letters"));
    h.get_by_label("Export setup").click();
    wait_for(&mut h, "is there already");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), first);
    h.get_by_label("Replace it").click();
    wait_for(&mut h, "The setup is in");
    let second = std::fs::read_to_string(&file).unwrap();
    assert_ne!(second, first);
    // Nothing is left beside it of the writing.
    let names = std::fs::read_dir(dir.path()).unwrap();
    assert!(
        names
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains("ffss-part"))
    );

    // The setup changes, and the file brings back the parts asked for.
    h.state_mut().state.bookmarks.clear();
    h.state_mut().state.vim = false;
    h.get_by_label("Import").click();
    h.run_steps(3);
    h.get_by_label("Read the file").click();
    wait_for(&mut h, "Bookmarks: 2 folders");
    assert!(shown(&h, "Workspaces, windows and drawers: 3 workspaces"));
    assert!(shown(&h, "written by ffss"));
    // All but the settings.
    h.get_by_label_contains("Settings: ").click();
    h.run_steps(3);
    h.get_by_label("Take what is ticked").click();
    wait_for(&mut h, "Taken from");
    assert_eq!(h.state().state.bookmarks.len(), 2);
    assert!(!h.state().state.vim, "the settings were not ticked");
    // The panes of the file's layout are drawn and read their folders.
    wait_for(&mut h, "budget.csv");
    h.get_by_label("Put back what was before").click();
    wait_for(&mut h, "as it was before the file");
    assert!(h.state().state.bookmarks.is_empty());
}

#[test]
fn a_file_that_is_no_setup_is_not_taken_from() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    std::fs::write(dir.path().join("other.json"), "{\"name\": \"x\"}").unwrap();
    wait_for(&mut h, "other.json");
    // The cursor is on a file that could be one: it is read at once.
    for _ in 0..5 {
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
    }
    let picked = h.state().state.picked.clone();
    assert_eq!(picked.unwrap().0, dir.path().join("other.json"));
    h.state_mut().run(Action::AskImportSetup);
    wait_for(&mut h, "not a setup of ffss");
    assert!(!shown(&h, "Take what is ticked"));
}

/// The first Files pane, as the user set it.
fn files_pane_of(h: &Harness<'static, FfssApp>) -> ffss_app::panes::FilesPane {
    use ffss_app::panes::Pane;
    let app = h.state();
    (app.desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(Pane::Files(pane)) => Some(pane.clone()),
            _ => None,
        })
        .expect("a Files pane")
}

/// The columns of the first Files pane, as the user set them.
fn columns_of(h: &Harness<'static, FfssApp>) -> ffss_app::panes::Columns {
    files_pane_of(h).columns
}

#[test]
fn the_menu_of_the_headings_hides_a_column_and_shows_it_again() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let heading = middle_of(&h, "Order by Size");
    let menu = |h: &mut Harness<'static, FfssApp>| {
        h.hover_at(heading);
        h.run_steps(2);
        let click = |pressed| egui::Event::PointerButton {
            pos: heading,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.event(click(true));
        h.event(click(false));
        h.run_steps(3);
    };
    menu(&mut h);
    h.get_by_label("Size").click();
    h.run_steps(3);
    assert!(columns_of(&h).no_size);
    assert!(!shown(&h, "Order by Size"));
    // The menu is on the headings that are left, and shows it again.
    let heading = middle_of(&h, "Order by Changed");
    h.hover_at(heading);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: heading,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    h.get_by_label("Size").click();
    h.run_steps(3);
    assert!(!columns_of(&h).no_size);
    assert!(shown(&h, "Order by Size"));
}

/// Presses the mouse at `from` and moves it by `by` sideways, in
/// steps of a few pixels as a hand does. It is still held after.
fn press_and_move(h: &mut Harness<'static, FfssApp>, from: egui::Pos2, by: f32) {
    h.hover_at(from);
    h.run_steps(2);
    h.drag_at(from);
    h.run_steps(2);
    move_held(h, from, by);
}

/// Moves the held mouse from `from` by `by` sideways.
fn move_held(h: &mut Harness<'static, FfssApp>, from: egui::Pos2, by: f32) {
    let steps = (by.abs() / 7.0).ceil().max(1.0) as usize;
    for step in 1..=steps {
        h.hover_at(from + egui::vec2(by * step as f32 / steps as f32, 0.0));
        h.run_steps(1);
    }
    // And held still, as a hand is before it lets go.
    h.run_steps(3);
}

fn let_go(h: &mut Harness<'static, FfssApp>, at: egui::Pos2) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
}

/// Where the heading of a column starts.
fn left_of(h: &Harness<'static, FfssApp>, label: &str) -> f32 {
    h.get_by_label(label).rect().left()
}

#[test]
fn the_columns_of_a_pane_become_those_of_new_panes() {
    use ffss_app::panes::Pane;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let heading = middle_of(&h, "Order by Size");
    let menu = |h: &mut Harness<'static, FfssApp>, at: egui::Pos2| {
        h.hover_at(at);
        h.run_steps(2);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(3);
    };
    menu(&mut h, heading);
    h.get_by_label("Size").click();
    h.run_steps(3);
    // The menu closed with the change; it is opened on the date now.
    let heading = middle_of(&h, "Order by Changed");
    menu(&mut h, heading);
    h.get_by_label("Use these columns for new panes").click();
    h.run_steps(3);
    let new = h.state().state.new_columns;
    assert!(new.columns.no_size && !new.columns.no_changed);
    // A pane opened now starts without the size.
    h.state_mut().run(Action::GoInNewPane(at.join("letters")));
    wait_for(&mut h, "to-anna.txt");
    let tile = h.state().state.active_files.expect("a Files pane in use");
    let columns = match h.state_mut().desk.pane_mut(tile) {
        Some(Pane::Files(pane)) => pane.columns,
        _ => panic!("a Files pane"),
    };
    assert!(columns.no_size);
    assert!(!shown(&h, "Order by Size"));
    // Through the command too, from a pane that shows them all again.
    if let Some(Pane::Files(pane)) = h.state_mut().desk.pane_mut(tile) {
        pane.columns = Default::default();
    }
    h.state_mut().run(Action::ColumnsForNewPanes);
    h.run_steps(3);
    assert!(!h.state().state.new_columns.columns.no_size);
}

#[test]
fn the_edge_of_a_heading_stays_under_the_pointer_while_it_is_dragged() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let size = h.get_by_label("Order by Size").rect();
    let changed = h.get_by_label("Order by Changed").rect();
    // The edge between the size and the date, a little left of the date.
    let edge = egui::pos2(changed.left() - 4.0, changed.center().y);
    assert!(edge.x > size.right());
    press_and_move(&mut h, edge, -60.0);
    let at = |h: &Harness<'static, FfssApp>| left_of(h, "Order by Changed") - changed.left();
    assert!((at(&h) + 60.0).abs() <= 1.0, "the edge moved {}", at(&h));
    let wide = columns_of(&h).changed_width.expect("a width the user set");
    // Held still, it stays as it is.
    h.run_steps(5);
    assert_eq!(columns_of(&h).changed_width, Some(wide));
    // Back to the right it is narrower again, and narrower than at first.
    move_held(&mut h, edge - egui::vec2(60.0, 0.0), 90.0);
    assert!((at(&h) - 30.0).abs() <= 1.0, "the edge moved {}", at(&h));
    let_go(&mut h, edge + egui::vec2(30.0, 0.0));
    let narrow = columns_of(&h).changed_width.unwrap();
    assert!((wide - narrow - 90.0).abs() <= 1.0, "{wide} and {narrow}");
    // The column of the size was not made wider or narrower by it.
    assert_eq!(columns_of(&h).size_width, None);
}

#[test]
fn an_edge_dragged_further_than_its_column_goes_comes_back_with_the_pointer() {
    let dir = sample();
    let mut h = harness_stepping(dir.path(), 1.0 / 60.0);
    wait_for(&mut h, "budget.csv");
    let size = h.get_by_label("Order by Size").rect();
    let edge = egui::pos2(size.left() - 4.0, size.center().y);
    // Far over the names: they keep some room, and the tags their column.
    press_and_move(&mut h, edge, -(edge.x - 20.0));
    let name = h.get_by_label("Order by Name").rect();
    let left = left_of(&h, "Order by Size");
    assert!(left - name.left() >= 80.0, "the names have {left} at most");
    // Where the system has tags, they are shown at first.
    let tags = files_pane_of(&h).tags;
    assert_eq!(shown(&h, "Tags"), tags, "the tags lost their column");
    // And back to 50 left of where it was: the edge is there again.
    move_held(&mut h, egui::pos2(20.0, edge.y), edge.x - 20.0 - 50.0);
    let moved = left_of(&h, "Order by Size") - size.left();
    assert!((moved + 50.0).abs() <= 1.0, "the edge moved {moved}");
    let_go(&mut h, edge - egui::vec2(50.0, 0.0));
    // A double click makes the column as wide as at first.
    let edge = edge - egui::vec2(50.0, 0.0);
    h.hover_at(edge);
    h.run_steps(2);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: edge,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    assert_eq!(columns_of(&h).size_width, None);
    assert_eq!(left_of(&h, "Order by Size"), size.left());
}

#[test]
fn a_heading_is_dragged_to_put_its_column_at_another_place() {
    use ffss_app::panes::Col;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // Without the tags, which not every system has a column for: a
    // column that is not shown keeps its place among the others.
    if files_pane_of(&h).tags {
        h.state_mut().run(Action::ToggleTags);
        h.run_steps(3);
    }
    let order = |h: &Harness<'static, FfssApp>| columns_of(h).order.iter().collect::<Vec<_>>();
    assert_eq!(order(&h), [Col::Name, Col::Size, Col::Changed, Col::Tags]);
    // The size is dragged over the date, to the right half of it.
    let from = middle_of(&h, "Order by Size");
    let over = h.get_by_label("Order by Changed").rect();
    press_and_move(&mut h, from, over.right() + 60.0 - from.x);
    let_go(&mut h, egui::pos2(over.right() + 60.0, from.y));
    assert_eq!(order(&h), [Col::Name, Col::Changed, Col::Size, Col::Tags]);
    assert!(left_of(&h, "Order by Changed") < left_of(&h, "Order by Size"));
    // The list was not ordered by size on the way: that takes a click.
    assert_eq!(files_pane_of(&h).sort, ffss_core::Sort::default());
    // A heading let go where it was stays, and so does one let go
    // over its own column.
    let from = middle_of(&h, "Order by Size");
    press_and_move(&mut h, from, 12.0);
    let_go(&mut h, from + egui::vec2(12.0, 0.0));
    assert_eq!(order(&h), [Col::Name, Col::Changed, Col::Size, Col::Tags]);
    // The names go to the far right, and are still what takes the room.
    let from = middle_of(&h, "Order by Name");
    press_and_move(&mut h, from, 1270.0 - from.x);
    let_go(&mut h, egui::pos2(1270.0, from.y));
    assert_eq!(order(&h), [Col::Changed, Col::Size, Col::Name, Col::Tags]);
    let changed = h.get_by_label("Order by Changed").rect();
    assert!(changed.left() < left_of(&h, "Order by Name"));
    // Left of the names, the edge on the right of a column is dragged.
    let size = left_of(&h, "Order by Size");
    let edge = egui::pos2(size - 4.0, changed.center().y);
    press_and_move(&mut h, edge, 40.0);
    let_go(&mut h, edge + egui::vec2(40.0, 0.0));
    assert!((left_of(&h, "Order by Size") - size - 40.0).abs() <= 1.0);
    assert_eq!(left_of(&h, "Order by Changed"), changed.left());
    assert!(columns_of(&h).changed_width.is_some());
    assert_eq!(columns_of(&h).size_width, None);
    // The menu of the headings puts all as it was at first.
    let heading = middle_of(&h, "Order by Size");
    h.hover_at(heading);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: heading,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    h.get_by_label("Show all columns as at first").click();
    h.run_steps(3);
    assert!(columns_of(&h).is_usual());
}

/// How far down a name is listed.
fn row_of(h: &Harness<'static, FfssApp>, name: &str) -> f32 {
    middle_of(h, name).y
}

#[test]
fn folders_are_listed_first_or_among_the_files() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let first = |h: &Harness<'static, FfssApp>| row_of(h, "📁 photos") < row_of(h, "budget.csv");
    assert!(first(&h));
    // This pane has them among the files.
    h.state_mut().run(Action::ToggleFoldersFirst);
    h.run_steps(3);
    assert!(!first(&h));
    assert!(row_of(&h, "📁 letters") < row_of(&h, "notes.txt"));
    assert!(shown(&h, "This pane lists folders among the files"));
    // What is usual changes, and the pane keeps what it was told.
    h.state_mut().run(Action::ToggleFoldersFirstUsual);
    h.run_steps(3);
    assert!(!h.state().state.folders_first);
    assert!(!first(&h));
    // Told to list them first, it does while the others do not.
    h.state_mut().run(Action::ToggleFoldersFirst);
    h.run_steps(3);
    assert!(first(&h));
    // And a pane that does as is usual goes by what is usual.
    h.state_mut().run(Action::ToggleFoldersFirstUsual);
    h.run_steps(3);
    h.state_mut().run(Action::ToggleFoldersFirst);
    h.run_steps(3);
    assert!(!first(&h));
    h.state_mut().run(Action::ToggleFoldersFirst);
    h.state_mut().run(Action::ToggleFoldersFirstUsual);
    h.run_steps(3);
    assert!(!first(&h));
}

#[test]
fn a_row_named_two_dots_goes_up_and_is_never_selected() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // Off until the user asks for it.
    assert!(!shown(&h, "📁 .."));
    // The menu of the headings turns it on.
    let heading = middle_of(&h, "Order by Size");
    h.hover_at(heading);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: heading,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    h.get_by_label("\"..\" at the top, in every pane").click();
    wait_for(&mut h, "📁 ..");
    assert!(h.state().state.parent_row);
    h.key_press(Key::Escape);
    h.run_steps(3);
    // First, whatever the order.
    assert!(row_of(&h, "📁 ..") < row_of(&h, "📁 letters"));
    h.state_mut().run(Action::ToggleFoldersFirst);
    h.run_steps(3);
    assert!(row_of(&h, "📁 ..") < row_of(&h, "budget.csv"));
    h.state_mut().run(Action::ToggleFoldersFirst);
    h.run_steps(3);
    // On it, the commands have nothing to act on.
    h.key_press(Key::Home);
    h.run_steps(2);
    assert!(h.state().state.targets.is_empty());
    assert!(h.state().state.picked.is_none());
    // Space selects nothing on it and goes on to the next row.
    h.key_press(Key::Space);
    h.run_steps(2);
    assert!(!shown(&h, "selected"));
    assert_eq!(h.state().state.targets, [at.join("letters")]);
    // A range from it leaves it out.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("letters")]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(3);
    assert!(shown(&h, "4 selected"));
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Enter on it goes up, with the cursor on the folder that was left.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "budget.csv");
    assert_eq!(h.state().state.active_dir.as_deref(), Some(at.as_path()));
    assert_eq!(h.state().state.targets, [at.join("letters")]);
    // And it goes when the user no longer wants it.
    h.state_mut().run(Action::ToggleParentRow);
    h.run_steps(3);
    assert!(!h.state().state.parent_row);
    assert!(shown(&h, "Files panes no longer start with"));
}

#[test]
fn a_shortcut_is_recorded_with_its_modifiers() {
    use ffss_ui::keymap::Command;
    use ffss_ui::shell::Bar;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    let cmd = ffss_app::commands::Cmd::ToggleBar(Bar::Status);
    h.state_mut().shortcuts_window.toggle();
    h.run_steps(3);
    // The filter has the cursor: leave only this command.
    h.event(egui::Event::Text(cmd.label()));
    h.run_steps(3);
    // The panes have ➕ buttons too; the window's row comes after them.
    h.query_all_by_label("➕").last().unwrap().click();
    h.run_steps(3);
    assert!(shown(&h, "Press keys…"), "it is not waiting for keys");
    let before = h.state().state.keymap.clone();
    // Ctrl comes as a key of its own first; it must not be taken alone.
    let ctrl = Modifiers::COMMAND;
    h.event_modifiers(
        egui::Event::Key {
            key: Key::ControlLeft,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: ctrl,
        },
        ctrl,
    );
    h.run_steps(3);
    assert!(shown(&h, "Press keys…"), "Ctrl alone ended the recording");
    assert_eq!(h.state().state.keymap, before, "Ctrl alone was recorded");
    h.key_press_modifiers(ctrl, Key::Y);
    h.run_steps(3);
    let keys = egui::KeyboardShortcut::new(ctrl, Key::Y);
    assert_eq!(h.state().state.keymap.bindings(cmd), vec![keys]);
    assert!(!shown(&h, "Press keys…"));
}

#[test]
fn the_function_key_bar_shows_what_the_keys_do_and_a_click_runs_one() {
    use ffss_ui::shell::Bar;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    // It is left out until it is asked for.
    assert!(h.state().state.shell.hidden.is(Bar::Keys));
    assert!(!shown(&h, "F2 Rename"));
    h.get_by_label("View").click();
    h.run_steps(3);
    h.get_by_label("Show or hide").hover();
    h.run_steps(3);
    h.get_by_label(Bar::Keys.name()).click();
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    for key in [
        "F1 Bookmarks",
        "F2 Rename",
        "F3 Commands",
        "F5 Copy to",
        "F6 Move to",
        "F7 New folder",
        "F8 Trash",
        "F9 Flat",
    ] {
        assert!(shown(&h, key), "{key} is not on the bar");
    }
    // A key that does nothing is there too, with only its name.
    assert_eq!(h.query_all_by_label("F10").count(), 1);
    // A changed key shows where it went.
    let f10 = egui::KeyboardShortcut::new(Modifiers::NONE, Key::F10);
    let cmd = ffss_app::commands::Cmd::NewFolder;
    h.state_mut().state.keymap.assign(cmd, None, f10);
    h.run_steps(2);
    assert!(shown(&h, "F10 New folder"));
    // A click does what the key does.
    h.key_press(Key::End);
    h.run_steps(2);
    h.get_by_label("F7 New folder").click();
    wait_for(&mut h, "Name of the new folder in");
}

#[test]
fn f5_and_f6_ask_where_to_and_f1_lists_the_bookmarks() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::End);
    h.run_steps(2);
    for (key, moving) in [(Key::F5, false), (Key::F6, true)] {
        h.key_press(key);
        let verb = if moving { "Move" } else { "Copy" };
        wait_for(&mut h, "To the folders of these panes");
        let does = h.query_all_by_label(verb).count();
        assert!(does > 0, "{key:?} does not offer to {verb}");
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(h.state().state.dialog.is_none());
    }
    h.key_press(Key::F1);
    h.run_steps(3);
    assert!(h.state().bookmark_list.open);
}

#[test]
fn the_function_key_bar_says_what_the_keys_do_with_shift_held() {
    use ffss_ui::shell::Bar;
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::ToggleBar(Bar::Keys));
    h.state_mut().state.keymap = ffss_app::commands::commander();
    h.run_steps(3);
    assert!(shown(&h, "F8 Trash"));
    h.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    h.run_steps(2);
    assert!(shown(&h, "Shift+F8 Delete"), "the Shift keys are not shown");
    assert!(!shown(&h, "F8 Trash"));
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
    assert!(shown(&h, "F8 Trash"));
}

#[test]
fn the_commander_preset_is_taken_and_f5_copies_to_the_other_files_pane() {
    use ffss_app::commands::{COMMANDER, Cmd, commander};
    use ffss_ui::keymap::USUAL;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // A key of the user's own, which no preset has.
    let f12 = egui::KeyboardShortcut::new(Modifiers::ALT, Key::F12);
    h.state_mut().state.keymap.assign(Cmd::Themes, None, f12);
    h.state_mut().run(Action::OpenShortcuts);
    h.run_steps(3);
    (h.get_all_by_role(egui::accesskit::Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("Your own keys"))
        .expect("no list of presets")
        .click();
    h.run_steps(3);
    assert!(shown(&h, USUAL));
    h.get_by_label(COMMANDER).click();
    h.run_steps(3);
    assert_eq!(h.state().state.keymap, commander());
    // The user's keys before it are kept, to take back.
    let kept = h.state().state.presets.get("Before Commander").cloned();
    assert!(kept.unwrap().keys.bindings(Cmd::Themes).contains(&f12));
    assert!(shown(&h, "kept as the preset"));
    h.state_mut().run(Action::OpenShortcuts);
    h.run_steps(3);
    // A second Files pane, in letters, and back to the first one.
    h.state_mut().run(Action::GoInNewPane(at.join("letters")));
    wait_for(&mut h, "to-anna.txt");
    h.state_mut().run(Action::StepFilesPane { forward: true });
    wait_for(&mut h, "budget.csv");
    h.run_steps(3);
    h.key_press(Key::End);
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    h.key_press(Key::F5);
    wait_until(&mut h, "the copy", || at.join("letters/notes.txt").exists());
    assert!(at.join("notes.txt").exists());
    // F6 moves it there.
    h.key_press(Key::Home);
    h.run_steps(2);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    h.key_press(Key::F6);
    wait_until(&mut h, "the move", || {
        at.join("letters/budget.csv").exists()
    });
    wait_until(&mut h, "the move", || !at.join("budget.csv").exists());
    // F7 asks for the name of a new folder.
    h.key_press(Key::F7);
    wait_for(&mut h, "Name of the new folder in");
}

#[test]
fn copying_to_the_other_pane_without_one_says_so() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::End);
    h.run_steps(2);
    h.state_mut().run(Action::ToOtherPane { moving: false });
    h.run_steps(2);
    assert!(shown(&h, "There is no other Files pane here"));
}

#[test]
fn the_compare_pane_makes_two_folders_the_same() {
    let dir = sample();
    let at = dir.path();
    std::fs::create_dir(at.join("a")).unwrap();
    std::fs::create_dir(at.join("b")).unwrap();
    std::fs::write(at.join("a/only-left.txt"), "left\n").unwrap();
    std::fs::write(at.join("b/only-right.txt"), "right\n").unwrap();
    let mut h = harness(at);
    wait_for(&mut h, "budget.csv");
    let (first, second) = two_files_panes(&mut h);
    for (tile, to) in [(second, "b"), (first, "a")] {
        h.state_mut().run(Action::Go {
            tile: Some(tile),
            to: at.join(to),
        });
        h.run_steps(3);
    }
    use_pane(&mut h, first);
    wait_for(&mut h, "only-left.txt");
    h.state_mut().run(Action::CompareFolders(None));
    wait_for(&mut h, "2 names differ");
    h.get_by_label("Make them the same: 1 to the right, 1 to the left")
        .click();
    wait_until(&mut h, "the copies", || {
        at.join("b/only-left.txt").exists() && at.join("a/only-right.txt").exists()
    });
    assert_eq!(text(at.join("b/only-left.txt")), "left\n");
    h.get_by_label("Compare again").click();
    wait_for(&mut h, "The two folders are the same");
}

#[test]
fn the_compare_pane_shows_two_selected_files_line_by_line() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join("one.txt"), "same\nleft\n").unwrap();
    std::fs::write(at.join("two.txt"), "same\nright\n").unwrap();
    let mut h = harness(at);
    wait_for(&mut h, "one.txt");
    h.state_mut()
        .run(Action::Select(ffss_app::state::Select::All));
    h.run_steps(3);
    h.state_mut().run(Action::CompareFiles(None));
    wait_for(&mut h, "1 lines only on the left, 1 only on the right");
    assert!(shown(&h, "- left"));
    assert!(shown(&h, "+ right"));
}

#[cfg(unix)]
#[test]
fn a_command_of_your_own_runs_with_the_file_under_the_cursor() {
    use ffss_core::usercmd::UserCommand;
    let dir = sample();
    let at = dir.path();
    let mut h = harness(at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::OpenUserCommands);
    h.run_steps(2);
    h.get_by_label("➕ Add a command").click();
    h.run_steps(2);
    let command = UserCommand {
        name: "Keep a copy".into(),
        line: "cp %f %d/copy-of-%n.bak".into(),
        terminal: false,
    };
    h.state_mut().state.user_commands = vec![command.clone()];
    ffss_app::usercmds::set_names(&[command]);
    h.state_mut().run(Action::OpenUserCommands);
    h.run_steps(2);
    h.key_press(Key::End);
    h.run_steps(3);
    h.state_mut().run(Action::RunUser(0));
    wait_until(&mut h, "the command", || {
        at.join("copy-of-notes.txt.bak").exists()
    });
    assert_eq!(text(at.join("copy-of-notes.txt.bak")), "buy milk\n");
    // It is a command of the command search too.
    use ffss_ui::keymap::Command as _;
    let all = ffss_app::commands::Cmd::all();
    assert!(all.iter().any(|c| c.label() == "Keep a copy"));
}

#[test]
fn many_files_are_renamed_by_a_regex_or_one_name_to_a_line() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join("IMG_0001.jpg"), "a").unwrap();
    std::fs::write(at.join("IMG_0002.jpg"), "b").unwrap();
    let mut h = harness(at);
    wait_for(&mut h, "IMG_0001.jpg");
    h.state_mut()
        .run(Action::Select(ffss_app::state::Select::All));
    h.run_steps(3);
    h.key_press(Key::F2);
    wait_for(&mut h, "New names for these 2 items.");
    h.get_by_label("Regex").click();
    h.get_by_label("Find").click();
    h.run_steps(2);
    h.get_by_label("Find").type_text(r"IMG_0*(\d+)");
    h.get_by_label("Replace with").click();
    h.run_steps(2);
    h.get_by_label("Replace with").type_text("rome $1");
    h.run_steps(2);
    assert!(shown(&h, "IMG_0002.jpg becomes rome 2.jpg"));
    // Written by hand, one to a line.
    h.get_by_label("One name to a line").click();
    h.run_steps(2);
    h.get_by_label("New names").click();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_label("New names")
        .type_text("first.jpg\nsecond.jpg");
    h.run_steps(2);
    assert!(shown(&h, "IMG_0002.jpg becomes second.jpg"));
    h.get_by_label("Rename 2").click();
    wait_until(&mut h, "the renames", || {
        at.join("first.jpg").exists() && at.join("second.jpg").exists()
    });
}

#[test]
fn checksums_are_made_saved_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join("abc.txt"), "abc").unwrap();
    let mut h = harness(at);
    wait_for(&mut h, "abc.txt");
    h.key_press(Key::End);
    h.run_steps(3);
    h.state_mut().run(Action::MakeChecksums);
    wait_for(
        &mut h,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    );
    h.get_by_label("Save as abc.txt.sha256").click();
    wait_until(&mut h, "the list", || at.join("abc.txt.sha256").exists());
    wait_for(&mut h, "abc.txt.sha256");
    // The cursor goes to the list once the folder lists it.
    let list = at.join("abc.txt.sha256");
    for _ in 0..200 {
        let on = h.state().state.picked.as_ref().map(|(p, _)| p.clone());
        if on.as_ref() == Some(&list) {
            break;
        }
        h.state_mut().run(Action::GoToPath(list.clone()));
        h.run_steps(3);
        std::thread::sleep(Duration::from_millis(10));
    }
    h.state_mut().run(Action::CheckChecksums);
    wait_for(&mut h, "1 as listed, 0 not");
}

#[test]
fn the_same_ending_is_selected_and_a_selection_is_kept_for_later() {
    use ffss_app::state::Select;
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    for name in ["a.jpg", "b.JPG", "c.png", "d.jpg"] {
        std::fs::write(at.join(name), "x").unwrap();
    }
    let mut h = harness(at);
    wait_for(&mut h, "a.jpg");
    h.key_press(Key::Home);
    h.run_steps(3);
    h.state_mut().run(Action::Select(Select::SameEnding));
    h.run_steps(3);
    wait_for(&mut h, "3 .jpg files selected");
    let jpgs = [at.join("a.jpg"), at.join("b.JPG"), at.join("d.jpg")];
    assert_eq!(h.state().state.targets, jpgs);
    h.state_mut().run(Action::KeepSelection);
    h.state_mut().run(Action::Select(Select::None));
    h.run_steps(3);
    h.state_mut().run(Action::Select(Select::Kept));
    h.run_steps(3);
    wait_for(&mut h, "3 of the 3 kept selected");
    assert_eq!(h.state().state.targets, jpgs);
}

#[test]
fn a_folder_gone_to_before_is_jumped_to_by_a_few_letters() {
    let dir = sample();
    let at = dir.path();
    let mut h = harness(at);
    wait_for(&mut h, "budget.csv");
    for to in ["letters", "photos"] {
        h.state_mut().run(Action::Go {
            tile: None,
            to: at.join(to),
        });
        h.run_steps(3);
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::J);
    h.run_steps(2);
    wait_for(&mut h, "Jump to a folder");
    type_keys(&mut h, "lett");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_for(&mut h, "to-anna.txt");
    assert_eq!(active_dir(&h), at.join("letters"));
}

#[test]
fn tab_given_to_the_next_files_pane_goes_there_and_moves_no_focus() {
    use ffss_app::commands::Cmd;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let tab = egui::KeyboardShortcut::new(egui::Modifiers::NONE, Key::Tab);
    (h.state_mut().state.keymap).assign(Cmd::NextFilesPane, None, tab);
    let first = h.state().state.active_files;
    h.state_mut().run(Action::GoInNewPane(at.join("letters")));
    wait_for(&mut h, "to-anna.txt");
    let second = h.state().state.active_files;
    assert_ne!(first, second);
    // egui moves its focus from widget to widget with Tab, before any
    // shortcut is looked at: the user's Tab is taken from it.
    let focused = |h: &Harness<'static, FfssApp>| h.ctx.memory(|m| m.focused());
    let before = focused(&h);
    h.key_press(Key::Tab);
    h.run_steps(2);
    assert_eq!(h.state().state.active_files, first);
    assert_eq!(focused(&h), before);
    h.key_press(Key::Tab);
    h.run_steps(2);
    assert_eq!(h.state().state.active_files, second);
    assert_eq!(focused(&h), before);
}

#[test]
fn the_flat_view_lists_the_files_of_every_folder_below() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::create_dir_all(at.join("letters/old")).unwrap();
    std::fs::write(at.join("letters/old/to-ben.txt"), "Dear Ben,\n").unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.key_press(Key::F9);
    wait_for(&mut h, "letters/old/to-ben.txt");
    assert!(shown(&h, "letters/to-anna.txt"));
    assert!(shown(&h, "Flat view ✖"));
    // A file in it is acted on where it is.
    h.state_mut()
        .run(Action::Select(ffss_app::state::Select::All));
    h.run_steps(3);
    let mut targets = h.state().state.targets.clone();
    targets.sort();
    assert_eq!(
        targets,
        [
            at.join("budget.csv"),
            at.join("letters/old/to-ben.txt"),
            at.join("letters/to-anna.txt"),
            at.join("notes.txt"),
        ]
    );
    // A file that a task makes is listed when the task ends.
    std::fs::write(at.join("photos/new.jpg"), "x").unwrap();
    h.state_mut().run(Action::Reload);
    wait_for(&mut h, "photos/new.jpg");
    h.get_by_label("Flat view ✖").click();
    h.run_steps(3);
    wait_for(&mut h, "letters");
    assert!(!shown(&h, "letters/to-anna.txt"));
}

#[test]
fn what_a_search_found_is_selected_and_shown_in_a_files_pane() {
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.read_names_of(&at);
    h.state_mut().run(Action::ShowSearch);
    wait_for(&mut h, "names under");
    type_keys(&mut h, "*.txt");
    wait_for(&mut h, "2 found");
    assert!(shown(&h, "Show all in a Files pane"));
    // Ctrl and a click select, and go nowhere; Shift and a click select
    // a range.
    h.get_by_label_contains("notes.txt")
        .click_modifiers(egui::Modifiers::COMMAND);
    wait_for(&mut h, "Show 1 in a Files pane");
    h.get_by_label_contains("to-anna.txt")
        .click_modifiers(egui::Modifiers::SHIFT);
    wait_for(&mut h, "Show 2 in a Files pane");
    h.get_by_label("Show 2 in a Files pane").click();
    // Listed from the folder that holds them both.
    wait_for(&mut h, "letters/to-anna.txt");
    assert!(shown(&h, "Found files ✖"));
    assert!(shown(&h, "notes.txt"));
    assert!(!shown(&h, "budget.csv"));
    assert_eq!(active_dir(&h), at);
    h.state_mut()
        .run(Action::Select(ffss_app::state::Select::All));
    h.run_steps(3);
    let mut targets = h.state().state.targets.clone();
    targets.sort();
    assert_eq!(
        targets,
        [at.join("letters/to-anna.txt"), at.join("notes.txt")]
    );
}

/// Three Files pane: the folder of the sample, `letters` and `photos`,
/// with the first in use, `photos` used before it, and the cursor on
/// `notes.txt`.
fn three_files_panes(at: &Path) -> Harness<'static, FfssApp> {
    let mut h = harness(at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::GoInNewPane(at.join("letters")));
    wait_for(&mut h, "to-anna.txt");
    h.state_mut().run(Action::GoInNewPane(at.join("photos")));
    h.run_steps(5);
    h.state_mut().run(Action::StepFilesPane { forward: true });
    wait_for(&mut h, "budget.csv");
    h.run_steps(3);
    h.key_press(Key::End);
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    h
}

/// The folders the Copy to dialogue offers, and which are ticked.
fn copy_to_targets(h: &Harness<'static, FfssApp>) -> Vec<(String, bool, Option<String>)> {
    match &h.state().state.dialog {
        Some(ffss_app::dialogs::Dialog::CopyTo(dialog)) => (dialog.targets.iter())
            .map(|t| (t.label.clone(), t.ticked, t.group.clone()))
            .collect(),
        other => panic!("the Copy to dialogue is not open: {other:?}"),
    }
}

/// The files in `dir` that are reports of a copy.
fn reports_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| names_report(path))
        .collect();
    found.sort();
    found
}

fn names_report(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    name.contains(" report 20") && name.ends_with(".txt")
}

#[test]
fn copy_to_copies_into_the_ticked_panes_and_reports_it() {
    use egui::accesskit::Role;
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "old").unwrap();
    aged(at.join("letters/notes.txt"), 1_000_000_000);
    let mut h = three_files_panes(&at);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "To the folders of these panes");
    assert!(shown(&h, "notes.txt from"));
    // The pane used before this one is ticked, and the other is listed.
    assert_eq!(
        copy_to_targets(&h),
        [
            ("letters".to_owned(), false, None),
            ("photos".to_owned(), true, None)
        ]
    );
    h.get_by_role_and_label(Role::CheckBox, "letters").click();
    h.run_steps(2);
    assert!(shown(&h, "Copy to 2 folders"));
    // What is there is overwritten, and the report is also written
    // where the file came from.
    h.get_by_role_and_label(Role::RadioButton, "Overwrite")
        .click();
    h.get_by_role_and_label(Role::CheckBox, "One by one")
        .click();
    let origin = at.file_name().unwrap().to_string_lossy().into_owned();
    h.get_by_label(&format!("Write it to a file in {origin}"))
        .click();
    h.run_steps(2);
    h.get_by_label("Copy to 2 folders").click();
    wait_until(&mut h, "both copies", || {
        at.join("photos/notes.txt").exists() && text(at.join("letters/notes.txt")) == "buy milk\n"
    });
    // The report shows in a window: what went where, and the name that
    // was there.
    wait_for(&mut h, "Copy report");
    wait_for(&mut h, "into 2 folders");
    assert!(shown(&h, &format!("To {}", at.join("letters").display())));
    assert!(shown(&h, "1 name was already there:"));
    assert!(shown(&h, "notes.txt: replaced"));
    assert!(shown(&h, "1 item copied"));
    // And is a file beside what was copied, and nowhere else.
    wait_until(&mut h, "the report", || reports_in(&at).len() == 1);
    let written = text(&reports_in(&at)[0]);
    assert!(written.starts_with("Copy report\n"), "{written}");
    assert!(written.contains("notes.txt: replaced"), "{written}");
    assert!(reports_in(&at.join("photos")).is_empty());
    h.get_by_label("Close the report").click();
    h.run_steps(3);
    assert!(!shown(&h, "into 2 folders"));
    // Each folder was a task of its own, and is undone by itself.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    wait_for(&mut h, "Undone: Copy notes.txt to ");
    // The dialogue opens as it was left, but for the panes.
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "To the folders of these panes");
    let choices = h.state().state.copy_choices.clone().unwrap();
    assert_eq!(choices.conflict, ffss_app::copyto::Conflict::Replace);
    assert!(choices.one_by_one && choices.report_at_origin && choices.show_report);
    assert_eq!(
        copy_to_targets(&h).iter().filter(|t| t.1).count(),
        1,
        "only the pane used before is ticked"
    );
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "To the folders of these panes"));
}

#[cfg(unix)]
#[test]
fn copy_to_makes_links_and_asks_about_each_folder_whose_names_are_there() {
    use egui::accesskit::Role;
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/notes.txt"), "old letters").unwrap();
    std::fs::write(at.join("photos/notes.txt"), "old photos").unwrap();
    let mut h = three_files_panes(&at);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "To the folders of these panes");
    h.get_by_role_and_label(Role::CheckBox, "letters").click();
    h.get_by_role_and_label(Role::RadioButton, "Links").click();
    h.get_by_label("Show it at the end").click();
    h.get_by_label("Write it to a file in each folder copied to")
        .click();
    h.run_steps(2);
    h.get_by_label("Link to 2 folders").click();
    // One question for each folder, one after the other.
    let is_link = |path: PathBuf| std::fs::symlink_metadata(path).unwrap().is_symlink();
    for _ in 0..2 {
        wait_for(&mut h, "This name is already in ");
        assert!(shown(&h, "Link: names already there"));
        // The first is replaced by the link, the second left alone.
        let first = !is_link(at.join("letters/notes.txt")) && !is_link(at.join("photos/notes.txt"));
        match first {
            true => h.get_by_label("Replace").click(),
            false => h.get_by_label("Skip them").click(),
        }
        h.run_steps(3);
    }
    let (letters, photos) = (at.join("letters"), at.join("photos"));
    wait_until(&mut h, "a report in each folder", || {
        reports_in(&letters).len() == 1 && reports_in(&photos).len() == 1
    });
    let linked = [&letters, &photos].map(|dir| is_link(dir.join("notes.txt")));
    assert_eq!(linked.iter().filter(|is| **is).count(), 1, "{linked:?}");
    let report = text(&reports_in(&letters)[0]);
    assert!(report.starts_with("Link report\n"), "{report}");
    assert!(report.contains("notes.txt: replaced"), "{report}");
    assert!(report.contains("notes.txt: left alone"), "{report}");
    assert!(report.contains("1 item linked"), "{report}");
    // It was asked not to be shown.
    h.run_steps(3);
    assert!(!shown(&h, "into 2 folders"));
}

#[test]
fn copy_to_lists_the_panes_of_other_workspaces_in_a_fold() {
    use egui::accesskit::Role;
    use ffss_ui::shell::Ask;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The Files pane of another workspace shows letters.
    h.state_mut().run(Action::Shell(Ask::Workspace(1)));
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::Go {
        tile: None,
        to: at.join("letters"),
    });
    wait_for(&mut h, "to-anna.txt");
    h.state_mut().run(Action::Shell(Ask::Workspace(0)));
    wait_for(&mut h, "budget.csv");
    h.run_steps(5);
    h.key_press(Key::End);
    h.run_steps(2);
    assert_eq!(h.state().state.targets, [at.join("notes.txt")]);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "To the folders of these panes");
    // Nothing is ticked: no other pane of this workspace shows another
    // folder. The one of the other workspace is in the fold.
    let targets = copy_to_targets(&h);
    assert_eq!(targets.len(), 1, "{targets:?}");
    assert!(!targets[0].1);
    assert!(targets[0].2.as_deref().unwrap().starts_with("Workspace "));
    assert!(shown(&h, "No other Files pane here shows another folder."));
    assert!(!shown(&h, "Workspace "));
    h.get_by_label_contains("Other workspaces, drawers and windows (1)")
        .click();
    wait_for(&mut h, "Workspace ");
    h.get_by_role_and_label(Role::CheckBox, "letters").click();
    h.run_steps(2);
    h.get_by_label("Copy").click();
    wait_until(&mut h, "the copy", || at.join("letters/notes.txt").exists());
    wait_for(&mut h, "Copy report");
}

#[test]
fn copy_to_with_nothing_selected_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    h.run_steps(5);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    h.run_steps(2);
    assert!(shown(&h, "Nothing is selected"));
    assert!(h.state().state.dialog.is_none());
}

#[test]
fn move_to_copies_into_every_folder_but_the_last_and_moves_into_that() {
    use egui::accesskit::Role;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = three_files_panes(&at);
    h.state_mut().run(Action::AskCopyTo { moving: true });
    wait_for(&mut h, "To the folders of these panes");
    h.get_by_role_and_label(Role::CheckBox, "letters").click();
    h.run_steps(2);
    // Only a copy in which something was there or went wrong is to be
    // reported: this one is not.
    h.get_by_label("Only when a name was already there or something went wrong")
        .click();
    h.run_steps(2);
    h.get_by_label("Move to 2 folders").click();
    wait_until(&mut h, "the move", || !at.join("notes.txt").exists());
    assert_eq!(text(at.join("letters/notes.txt")), "buy milk\n");
    assert_eq!(text(at.join("photos/notes.txt")), "buy milk\n");
    wait_for(&mut h, "Moved 1 item to photos");
    h.run_steps(5);
    assert!(!shown(&h, "Move report"));
    // Copy to opens set to copy again, and with the rest as it was. The
    // folder is read again after the move, a little later: the cursor
    // is put on a file once the one that went is no longer listed.
    for _ in 0..200 {
        h.key_press(Key::End);
        h.run_steps(3);
        let on = h.state().state.targets.clone();
        if !on.is_empty() && on.iter().all(|path| path.exists()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(h.state().state.targets, [at.join("budget.csv")]);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "To the folders of these panes");
    match &h.state().state.dialog {
        Some(ffss_app::dialogs::Dialog::CopyTo(dialog)) => {
            assert_eq!(dialog.choices.deed, ffss_core::report::Deed::Copy);
            assert!(dialog.choices.report_only_notable);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn files_stay_where_they_are_when_a_copy_before_the_move_fails() {
    use ffss_app::copyto::{Choices, Order};
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    // The first folder is not there, so nothing can be copied into it.
    let choices = Choices {
        deed: ffss_core::report::Deed::Move,
        ..Choices::default()
    };
    h.state_mut().state.copy_to(Order {
        from: vec![at.join("notes.txt")],
        to: vec![at.join("nowhere"), at.join("letters")],
        choices,
        only: String::new(),
    });
    wait_for(&mut h, "Not done: Move notes.txt to letters");
    assert!(at.join("notes.txt").exists());
    assert!(!at.join("letters/notes.txt").exists());
}

#[test]
fn copy_to_with_a_name_filter_copies_only_the_files_that_match() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::write(at.join("letters/list.csv"), "a,b\n").unwrap();
    std::fs::create_dir(at.join("letters/old")).unwrap();
    std::fs::write(at.join("letters/old/to-ben.txt"), "Dear Ben,\n").unwrap();
    let mut h = three_files_panes(&at);
    h.state_mut().state.targets = vec![at.join("letters"), at.join("budget.csv")];
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "Only names like:");
    if let Some(ffss_app::dialogs::Dialog::CopyTo(dialog)) = &mut h.state_mut().state.dialog {
        dialog.only = "*.csv".to_owned();
    }
    h.run_steps(2);
    h.get_by_label("Copy").click();
    wait_for(&mut h, "Copy report");
    assert!(shown(&h, "Only the files whose names match *.csv."));
    assert!(shown(&h, "2 items copied"));
    let copied = at.join("photos/letters");
    assert_eq!(text(copied.join("list.csv")), "a,b\n");
    assert!(at.join("photos/budget.csv").exists());
    assert!(!copied.join("to-anna.txt").exists());
    assert!(!copied.join("old").exists());
    // The filter is not kept for the next time.
    h.get_by_label("Close the report").click();
    h.run_steps(2);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "Only names like:");
    match &h.state().state.dialog {
        Some(ffss_app::dialogs::Dialog::CopyTo(dialog)) => assert!(dialog.only.is_empty()),
        other => panic!("{other:?}"),
    }
}

/// A disk of a few bytes, for each folder whose name starts with
/// `photos`; the room of the others is not known.
fn small_disk(dir: &Path) -> Option<(String, ffss_core::disks::Space)> {
    let name = dir.file_name()?.to_string_lossy();
    name.starts_with("photos").then(|| {
        let space = ffss_core::disks::Space {
            total: 100,
            free: 5,
        };
        ("small".to_owned(), space)
    })
}

#[test]
fn copy_to_asks_before_it_copies_to_a_disk_without_the_room() {
    use ffss_app::copyto::{Choices, Order};
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::create_dir(at.join("photos2")).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.disk_room = small_disk;
    let order = |to: Vec<PathBuf>| Order {
        from: vec![at.join("notes.txt")],
        to,
        choices: Choices::default(),
        only: String::new(),
    };
    // 9 bytes into two folders of a disk with 5 free.
    let to = vec![at.join("photos"), at.join("photos2"), at.join("letters")];
    h.state_mut().state.copy_to(order(to));
    wait_for(&mut h, "Not enough room");
    // Each folder is looked at on a thread of its own: either may ask
    // first.
    let asked = |h: &Harness<'static, FfssApp>| match &h.state().state.dialog {
        Some(ffss_app::dialogs::Dialog::NoRoom(_, checked)) => Some(checked.to.clone()),
        _ => None,
    };
    let first = asked(&h).unwrap();
    let name = first.file_name().unwrap().to_string_lossy().into_owned();
    assert!(shown(
        &h,
        &format!("The disk of {name} has 5 B free, and this needs 18 B.")
    ));
    assert!(shown(
        &h,
        "That is for the 2 folders on that disk that are copied to, together."
    ));
    h.get_by_label(&format!("Not to {name}")).click();
    let mut second = None;
    for _ in 0..300 {
        h.run_steps(3);
        second = asked(&h).filter(|to| *to != first);
        if second.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let second = second.expect("the other folder is asked about");
    h.get_by_label("Copy all the same").click();
    wait_for(&mut h, "Copy report");
    assert!(!first.join("notes.txt").exists());
    assert!(second.join("notes.txt").exists());
    assert!(at.join("letters/notes.txt").exists());
    assert!(shown(&h, &format!("To {}", first.display())));
    assert!(shown(&h, "Not started."));
    // Links take no room, and no question is asked.
    h.get_by_label("Close the report").click();
    let mut links = order(vec![first.clone()]);
    links.choices.deed = ffss_core::report::Deed::Link;
    h.state_mut().state.copy_to(links);
    wait_for(&mut h, "Link report");
}

#[test]
fn copy_to_takes_a_bookmark_and_a_path_that_is_typed() {
    use egui::accesskit::Role;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().state.bookmarks = vec![at.join("letters")];
    h.key_press(Key::End);
    h.run_steps(2);
    h.state_mut().run(Action::AskCopyTo { moving: false });
    wait_for(&mut h, "To the folders of these panes");
    // Nothing is ticked, so there is nothing to do yet.
    assert!(shown(&h, "No other Files pane here shows another folder."));
    h.get_by_label_contains("Bookmarks (1)").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::CheckBox, "letters").click();
    h.run_steps(2);
    if let Some(ffss_app::dialogs::Dialog::CopyTo(dialog)) = &mut h.state_mut().state.dialog {
        dialog.typed = "photos".to_owned();
    }
    h.run_steps(2);
    h.get_by_label("Copy to 2 folders").click();
    wait_until(&mut h, "both copies", || {
        at.join("letters/notes.txt").exists() && at.join("photos/notes.txt").exists()
    });
    wait_for(&mut h, "Copy report");
}

#[cfg(unix)]
#[test]
fn copy_to_hard_links_a_folder_as_a_folder_of_hard_links() {
    use ffss_app::copyto::{Choices, Order};
    use std::os::unix::fs::MetadataExt as _;
    let dir = sample();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    let choices = Choices {
        deed: ffss_core::report::Deed::HardLink,
        ..Choices::default()
    };
    h.state_mut().state.copy_to(Order {
        from: vec![at.join("letters")],
        to: vec![at.join("photos")],
        choices,
        only: String::new(),
    });
    wait_for(&mut h, "Hard link report");
    assert!(shown(&h, "1 item hard linked"));
    let (here, there) = (
        at.join("letters/to-anna.txt"),
        at.join("photos/letters/to-anna.txt"),
    );
    let ino = |path: &Path| std::fs::metadata(path).unwrap().ino();
    assert_eq!(ino(&here), ino(&there));
}

/// A photo with keywords in the notes file beside it, a vault of notes
/// that carry the same tag and link to the photo, and a calendar.
fn related() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join("beach.jpg"), b"not a real picture").unwrap();
    std::fs::write(
        at.join("beach.xmp"),
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">
   <dc:subject><rdf:Bag><rdf:li>lisbon</rdf:li><rdf:li>sea</rdf:li></rdf:Bag></dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#,
    )
    .unwrap();
    std::fs::write(
        at.join("trip.md"),
        "---\ndate: 2026-06-10\n---\n# Trip\nTo the sea in #lisbon, see [[beach.jpg]].\n",
    )
    .unwrap();
    std::fs::write(
        at.join("plans.ics"),
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Flight to Lisbon\r\n\
         DTSTART;VALUE=DATE:20260609\r\nCATEGORIES:lisbon\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    dir
}

/// Clicks the button under the page of sources. The page is as long as
/// what was found in the home of this computer, so the button is
/// brought into view first.
fn show_the_relations(h: &mut Harness<'static, FfssApp>) {
    h.get_by_label("Show the relations").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Show the relations").click();
}

/// The Relations pane that is open.
fn relations_of(h: &Harness<'static, FfssApp>) -> ffss_app::relations::RelationsPane {
    let desk = &h.state().desk;
    let tree = &desk.workspaces[desk.active].tree;
    (tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(ffss_app::panes::Pane::Relations(pane)) => Some(pane.clone()),
            _ => None,
        })
        .expect("a Relations pane")
}

#[test]
fn a_calendar_on_the_web_is_added_by_its_address() {
    use egui::accesskit::Role;
    use ffss_core::relations::SourceKind;
    let dir = related();
    let mut h = harness(dir.path());
    wait_for(&mut h, "trip.md");
    h.state_mut().run(Action::ShowRelations(None));
    wait_for(&mut h, ffss_app::relations::NO_SOURCES);
    // The kinds of calendars and the books are offered.
    for kind in [SourceKind::CalendarApp, SourceKind::Books] {
        assert!(shown(&h, kind.label()), "{} is not offered", kind.label());
    }
    // An address typed makes the source a calendar on the web.
    // The field of the page comes after the search box of the bar.
    let field = h.get_all_by_role(Role::TextInput).last();
    field.expect("no field for a path or an address").focus();
    h.run_steps(3);
    let field = h.get_all_by_role(Role::TextInput).last();
    (field.expect("no field for a path or an address"))
        .type_text("webcal://p01-calendars.icloud.com/published/2/abc");
    h.run_steps(3);
    wait_for(&mut h, "Secret address in iCal format");
    // The first "Add" is the one beside the field: those of what was
    // found on this computer follow it.
    h.query_all_by_label("Add")
        .next()
        .expect("the button beside the field")
        .click();
    h.run_steps(3);
    let sources = relations_of(&h).sources;
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].kind, SourceKind::CalendarWeb);
    assert_eq!(
        sources[0].path,
        std::path::PathBuf::from("webcal://p01-calendars.icloud.com/published/2/abc")
    );
}

#[test]
fn the_relations_pane_reads_its_sources_and_travels_by_a_tag() {
    use ffss_core::relations::SourceKind;
    let dir = related();
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "trip.md");
    h.state_mut().run(Action::ShowRelations(None));
    // It starts on the page of sources, and needs one first.
    wait_for(&mut h, ffss_app::relations::NO_SOURCES);
    // The folder of the Files pane, read as each kind it holds.
    let add = format!("Add the folder of the Files pane: {}", at.display());
    for kind in [SourceKind::Notes, SourceKind::Photos, SourceKind::Calendar] {
        // The choice of kind is below the sources there are, which are
        // named by their kind too, and above what was found in the
        // usual places of this computer's home, which may be too.
        let before = (relations_of(&h).sources.iter())
            .filter(|s| s.kind == kind)
            .count();
        let choice = h
            .query_all_by_label(kind.label())
            .nth(before)
            .expect("a choice of kind");
        choice.click();
        h.run_steps(2);
        h.get_by_label(&add).click();
        h.run_steps(2);
    }
    let kinds: Vec<SourceKind> = relations_of(&h).sources.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        [SourceKind::Notes, SourceKind::Photos, SourceKind::Calendar]
    );
    show_the_relations(&mut h);
    // The tag all three carry is the most given.
    wait_for(&mut h, "#lisbon 3");
    h.get_by_label("#lisbon 3").click();
    wait_for(&mut h, "Photo: beach.jpg");
    for dot in ["Note: Trip", "Event: Flight to Lisbon", "Tag #sea"] {
        wait_for(&mut h, dot);
    }
    // A click on the photo puts it in the middle: the note links to it.
    h.get_by_label("Photo: beach.jpg").click();
    wait_for(&mut h, "Show in Files");
    assert!(shown(&h, "links to"), "the note's link is not said");
    // Back goes to the tag.
    h.get_by_label("⏴ Back").click();
    wait_for(&mut h, "Tag #lisbon");
    // It says how many files it read.
    assert!(shown(&h, "files read"), "the count of files is not said");
    // A note written now is heard and read in, without being asked.
    std::fs::write(at.join("porto.md"), "# Porto\nAfter #lisbon.\n").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !shown(&h, "Note: Porto") {
        assert!(
            std::time::Instant::now() < deadline,
            "the new note was never shown"
        );
        h.run_steps(3);
        std::thread::sleep(Duration::from_millis(20));
    }
    // The sources are kept with the layout.
    let kept = serde_json::to_string(&ffss_app::panes::Pane::Relations(relations_of(&h))).unwrap();
    assert!(
        kept.contains(r#""kind":"Relations""#) && kept.contains("Calendar"),
        "{kept}"
    );
}

#[test]
fn a_search_in_the_relations_pane_finds_words_and_what_is_tied_to_them() {
    use ffss_app::relations::{RELATED_TOO, SEARCH};
    use ffss_core::relations::{Source, SourceKind};
    let dir = related();
    let at = dir.path().to_owned();
    std::fs::write(
        at.join("harbour.md"),
        "# Harbour\nFishing boats at dusk, in #lisbon.\n",
    )
    .unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "trip.md");
    h.state_mut().run(Action::ShowRelations(None));
    wait_for(&mut h, ffss_app::relations::NO_SOURCES);
    {
        let app = h.state_mut();
        let tree = &mut app.desk.workspaces[app.desk.active].tree;
        for tile in tree.tiles.tiles_mut() {
            if let egui_tiles::Tile::Pane(ffss_app::panes::Pane::Relations(pane)) = tile {
                pane.sources = [SourceKind::Notes, SourceKind::Photos, SourceKind::Calendar]
                    .map(|kind| Source {
                        kind,
                        path: at.clone(),
                        on: true,
                    })
                    .to_vec();
            }
        }
    }
    wait_for(&mut h, "#lisbon 4");
    // The command puts the cursor in the box of the pane.
    h.state_mut().run(Action::SearchRelations);
    h.run_steps(3);
    assert!(
        h.get_by_label(SEARCH).is_focused(),
        "the box has not the keys"
    );
    // A word that is only inside a note: the note, with its line.
    h.get_by_label(SEARCH).type_text("BOATS");
    wait_for(&mut h, "FOUND (1)");
    assert!(shown(&h, "Fishing boats at dusk, in #lisbon."));
    assert!(shown(&h, "Note: Harbour"), "the note is not on the ring");
    // And what shares its tag, each with the tag and the note.
    assert!(shown(&h, "TIED TO THOSE (3)"));
    assert!(shown(&h, "#lisbon, as Harbour"));
    for dot in ["Photo: beach.jpg", "Note: Trip", "Event: Flight to Lisbon"] {
        assert!(shown(&h, dot), "{dot} is not on the outer ring");
    }
    // Without those that are only tied to it.
    h.get_by_label(RELATED_TOO).click();
    for _ in 0..200 {
        h.run_steps(3);
        if !shown(&h, "TIED TO THOSE") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!shown(&h, "TIED TO THOSE") && !shown(&h, "Photo: beach.jpg"));
    assert!(!relations_of(&h).related);
    // A click on what was found travels to it, and Back returns to
    // the search.
    h.get_by_label("Harbour").click();
    wait_for(&mut h, "Show in Files");
    assert!(!shown(&h, "FOUND (1)"));
    h.get_by_label("⏴ Back").click();
    wait_for(&mut h, "FOUND (1)");
    // More words narrow it: a tag and a word, and a word nothing has.
    h.get_by_label(SEARCH).click();
    h.run_steps(3);
    h.get_by_label(SEARCH).type_text(" #lisbon");
    wait_for(&mut h, "tagged #lisbon");
    h.get_by_label(SEARCH).type_text(" tram");
    wait_for(&mut h, "NOTHING FOUND");
    // What cannot be asked is said.
    h.get_by_label(SEARCH).type_text(" kind:film");
    wait_for(&mut h, "film is no kind");
}

#[test]
fn names_of_two_sources_are_matched_by_hand_and_taken_apart() {
    use ffss_app::relations::{JOIN_EQUAL, OWN_NAMES, SAME_AS, SHOWN_AS};
    use ffss_core::relations::{Shown, Source, SourceKind};
    let dir = tempfile::tempdir().unwrap();
    let (notes, diary) = (dir.path().join("notes"), dir.path().join("diary"));
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::create_dir_all(&diary).unwrap();
    std::fs::write(notes.join("a.md"), "# A\n#people/anna #sea\n").unwrap();
    std::fs::write(notes.join("b.md"), "# B\n#people/anna\n").unwrap();
    std::fs::write(diary.join("c.md"), "# C\n#Anna-Kowalska #Sea\n").unwrap();
    let mut h = harness(dir.path());
    h.state_mut().run(Action::ShowRelations(None));
    wait_for(&mut h, ffss_app::relations::NO_SOURCES);
    {
        let app = h.state_mut();
        let tree = &mut app.desk.workspaces[app.desk.active].tree;
        for tile in tree.tiles.tiles_mut() {
            if let egui_tiles::Tile::Pane(ffss_app::panes::Pane::Relations(pane)) = tile {
                pane.sources = [&notes, &diary]
                    .map(|path| Source {
                        kind: SourceKind::Notes,
                        path: path.clone(),
                        on: true,
                    })
                    .to_vec();
            }
        }
    }
    // Equal names are one tag, whatever their case; the others are not.
    wait_for(&mut h, "#people/anna 2");
    assert!(shown(&h, "#sea 2") && shown(&h, "#Anna-Kowalska 1"));
    h.get_by_label("#people/anna 2").click();
    wait_for(&mut h, SAME_AS);
    // The name that is like it is offered, and makes one tag with it.
    h.get_by_label(SAME_AS).click();
    wait_for(&mut h, "#Anna-Kowalska");
    h.get_by_label("#Anna-Kowalska").click();
    wait_for(&mut h, "ALSO KNOWN AS (2)");
    wait_for(&mut h, "#people/anna 3");
    assert!(shown(&h, "are one tag now"), "the match is not said");
    assert_eq!(h.state().state.relations.matching().same.len(), 1);
    // It is called by the name the user chooses.
    h.get_by_label(SHOWN_AS).click();
    h.run_steps(3);
    // Its name is in the list of names too: the one of the menu is last.
    let choice = h
        .query_all_by_label("Anna-Kowalska")
        .last()
        .expect("a name");
    choice.click();
    wait_for(&mut h, "#Anna-Kowalska 3");
    // A name is taken out again: the tag of the other stays shown.
    let out = h.query_all_by_label("✖").next().expect("a way out");
    out.click();
    wait_for(&mut h, "is a tag of its own now");
    wait_for(&mut h, "#people/anna 2");
    assert!(h.state().state.relations.matching().same.is_empty());
    // A source that keeps its names to itself has a sea of its own.
    h.get_by_label("Sources").click();
    wait_for(&mut h, OWN_NAMES);
    let own = h.query_all_by_label(OWN_NAMES).nth(1).expect("the second");
    own.click();
    h.run_steps(2);
    assert_eq!(h.state().state.relations.matching().separate.len(), 1);
    show_the_relations(&mut h);
    wait_for(&mut h, "#Sea 1");
    assert!(shown(&h, "#sea 1"));
    // The menu says whether equal names are joined, and what a tag of
    // several names is called by.
    h.get_by_label("⚙").click();
    wait_for(&mut h, JOIN_EQUAL);
    h.get_by_label(JOIN_EQUAL).click();
    h.run_steps(2);
    if !shown(&h, Shown::Longest.label()) {
        h.get_by_label("⚙").click();
        wait_for(&mut h, Shown::Longest.label());
    }
    h.get_by_label(Shown::Longest.label()).click();
    h.run_steps(2);
    let matching = h.state().state.relations.matching();
    assert!(!matching.join_equal);
    assert_eq!(matching.shown, Shown::Longest);
}

/// Asks the window to close, as its button does.
fn close_window(h: &mut Harness<'static, FfssApp>) {
    let root = h.input_mut().viewports.entry(egui::ViewportId::ROOT);
    let events = &mut root.or_default().events;
    events.push(egui::ViewportEvent::Close);
    h.step();
    for viewport in h.input_mut().viewports.values_mut() {
        viewport.events.clear();
    }
}

#[test]
fn closing_asks_first_while_a_task_runs() {
    let dir = sample();
    let at = dir.path().to_owned();
    std::fs::create_dir(at.join("many")).unwrap();
    for n in 0..4000 {
        std::fs::write(at.join(format!("many/{n}")), "x").unwrap();
    }
    let mut h = harness(&at);
    wait_for(&mut h, "budget.csv");
    h.state_mut().run(Action::Start(ffss_core::ops::Job::Copy {
        from: vec![at.join("many")],
        to: at.join("photos"),
        how: ffss_core::ops::Clash::Skip.into(),
    }));
    assert_eq!(h.state().state.running(), 1);
    close_window(&mut h);
    wait_for(&mut h, "Closing stops what runs");
    assert!(!h.state().state.may_close);

    // Staying leaves the task alone, and closing is asked about again.
    h.get_by_label("Stay open").click();
    h.run_steps(2);
    assert!(!shown(&h, "Closing stops what runs"));
    assert!(!h.state().state.leaving);
    if h.state().state.running() > 0 {
        close_window(&mut h);
        h.run_steps(2);
    }
    if let Some(stop) = h.query_by_label("Stop and close") {
        stop.click();
    }
    for _ in 0..400 {
        h.run_steps(2);
        if h.state().state.running() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(h.state().state.running(), 0);
    // Nothing is left half copied.
    let left = std::fs::read_dir(at.join("photos/many"))
        .into_iter()
        .flatten();
    for name in left.flatten().map(|e| e.file_name()) {
        assert!(!name.to_string_lossy().contains("ffss-part"), "{name:?}");
    }
}

#[test]
fn two_lists_of_names_are_matched_side_by_side() {
    use ffss_app::relations::{CHOOSE, MATCH_TICKED, MATCHES, OWN_NAMES};
    use ffss_core::relations::{Source, SourceKind};
    let dir = tempfile::tempdir().unwrap();
    let (notes, diary) = (dir.path().join("notes"), dir.path().join("diary"));
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::create_dir_all(&diary).unwrap();
    std::fs::write(
        notes.join("a.md"),
        "# A\n#people/anna #people/tomek #people/ola\n",
    )
    .unwrap();
    std::fs::write(notes.join("b.md"), "# B\n#people/anna\n").unwrap();
    std::fs::write(diary.join("c.md"), "# C\n#Anna-Kowalska #Tomek\n").unwrap();
    let mut h = harness(dir.path());
    h.state_mut().run(Action::ShowRelations(None));
    wait_for(&mut h, ffss_app::relations::NO_SOURCES);
    {
        let app = h.state_mut();
        let tree = &mut app.desk.workspaces[app.desk.active].tree;
        for tile in tree.tiles.tiles_mut() {
            if let egui_tiles::Tile::Pane(ffss_app::panes::Pane::Relations(pane)) = tile {
                pane.sources = [&notes, &diary]
                    .map(|path| Source {
                        kind: SourceKind::Notes,
                        path: path.clone(),
                        on: true,
                    })
                    .to_vec();
            }
        }
    }
    wait_for(&mut h, "#people/anna 2");
    let matching = |h: &Harness<'static, FfssApp>| h.state().state.relations.matching();
    // The window starts with the people of the notes against the other
    // vault: one name is written the same, one starts the same.
    h.get_by_label(MATCHES).click();
    wait_for(&mut h, "Offered 2");
    assert!(shown(&h, "Without a match 1") && shown(&h, "Matched 0"));
    assert_eq!(matching(&h).pairs.len(), 1);
    assert_eq!(matching(&h).pairs[0].0.under, "people/");
    // The one written the same is ticked, and taken with the others
    // that are.
    h.get_by_label(&format!("{MATCH_TICKED} (1)")).click();
    wait_for(&mut h, "Matched 1");
    assert_eq!(matching(&h).same.len(), 1);
    // The other offer is refused, and not made again.
    h.get_by_label("Not the same").click();
    wait_for(&mut h, "Offered 0");
    assert_eq!(matching(&h).refused.len(), 1);
    // A name without a match is given one by hand.
    h.get_by_label("Without a match 2").click();
    h.run_steps(3);
    let choose = h.query_all_by_label(CHOOSE).next().expect("a choice");
    choose.click();
    wait_for(&mut h, "Anna-Kowalska");
    // What is typed goes to its field at once, and narrows the names.
    let others = h.query_all_by_label("Tomek").count();
    h.event(egui::Event::Text("kow".into()));
    h.run_steps(3);
    assert_eq!(h.query_all_by_label("Tomek").count() + 1, others);
    h.get_by_label("Anna-Kowalska").click();
    wait_for(&mut h, "Matched 2");
    assert_eq!(matching(&h).same.len(), 2);
    // And taken apart again.
    h.get_by_label("Matched 2").click();
    h.run_steps(3);
    let apart = h.query_all_by_label("Take apart").next().expect("a row");
    apart.click();
    wait_for(&mut h, "Matched 1");
    // A list keeps its names to itself; pairs of lists come and go.
    let own = h.query_all_by_label(OWN_NAMES).next().expect("a list");
    own.click();
    h.run_steps(3);
    assert_eq!(matching(&h).separate_lists.len(), 1);
    h.get_by_label("+ Another pair of lists").click();
    wait_for(&mut h, "Pair 2");
    assert_eq!(matching(&h).pairs.len(), 2);
    h.get_by_label("Forget this pair").click();
    h.run_steps(3);
    assert_eq!(matching(&h).pairs.len(), 1);
    // The button of the bar closes the window again.
    let bar = h.query_all_by_label(MATCHES).next().expect("the button");
    bar.click();
    // The window fades as it goes.
    h.run_steps(40);
    assert!(!shown(&h, "Offered 0"), "the window is still open");
}

#[test]
fn a_person_of_the_notes_is_offered_a_name_of_the_same_days() {
    use ffss_app::relations::MATCHES;
    use ffss_core::relations::{Source, SourceKind};
    let dir = tempfile::tempdir().unwrap();
    let (notes, diary) = (dir.path().join("notes"), dir.path().join("diary"));
    std::fs::create_dir_all(notes.join("People")).unwrap();
    std::fs::create_dir_all(&diary).unwrap();
    std::fs::write(notes.join("People/Anna Kowalska.md"), "My sister.\n").unwrap();
    for day in ["2026-06-14", "2026-06-15"] {
        std::fs::write(notes.join(format!("{day}.md")), "With [[Anna Kowalska]].\n").unwrap();
        std::fs::write(diary.join(format!("{day}.md")), "#AK at the sea\n").unwrap();
    }
    let mut h = harness(dir.path());
    h.state_mut().run(Action::ShowRelations(None));
    wait_for(&mut h, ffss_app::relations::NO_SOURCES);
    {
        let app = h.state_mut();
        let tree = &mut app.desk.workspaces[app.desk.active].tree;
        for tile in tree.tiles.tiles_mut() {
            if let egui_tiles::Tile::Pane(ffss_app::panes::Pane::Relations(pane)) = tile {
                pane.sources = [&notes, &diary]
                    .map(|path| Source {
                        kind: SourceKind::Notes,
                        path: path.clone(),
                        on: true,
                    })
                    .to_vec();
            }
        }
    }
    wait_for(&mut h, "#Anna Kowalska 3");
    // The people of the notes come first, against the other vault: the
    // names are written otherwise, but their things are on the same
    // days.
    h.get_by_label(MATCHES).click();
    wait_for(&mut h, "Offered 1");
    assert!(shown(&h, "on the same 2 days"));
    assert!(shown(&h, "People"), "the list of people is not chosen");
    h.get_by_label("Same").click();
    wait_for(&mut h, "Matched 1");
    assert_eq!(h.state().state.relations.matching().same.len(), 1);
}
