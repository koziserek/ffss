//! The whole window, driven as a person would: each test starts the app
//! in a folder made for it, clicks and types, and looks at what is shown.

use std::path::Path;
use std::time::Duration;

use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::state::Action;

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
