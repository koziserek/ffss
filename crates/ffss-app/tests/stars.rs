//! Stars given to files with the keys, from the menus and in the Preview
//! pane, a file that is rejected, and selecting by either. The files are
//! photos, so each gets a notes file beside it that keeps its stars
//! (`tests/sidecars.rs`), whatever the disk keeps on a file: `a.xmp`
//! is there from the start, and is given what `a.jpg` is given.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::commands::Cmd;
use ffss_app::panes::Pane;
use ffss_app::state::{Action, Rate, Select};
use ffss_core::tags::{self, Grade};
use ffss_ui::keymap::Command as _;

/// A folder of three photos, the first with a notes file.
fn photos() -> Option<tempfile::TempDir> {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(dir.path().join(name), name).unwrap();
    }
    let kept = tags::rate(&dir.path().join("a.jpg"), Grade::stars(1)).is_ok()
        && tags::rate(&dir.path().join("a.jpg"), Grade::stars(0)).is_ok();
    kept.then_some(dir)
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

fn wait_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..300 {
        h.run_steps(3);
        if h.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{text:?} was never shown");
}

fn wait_until(h: &mut Harness<'static, FfssApp>, what: &str, done: impl Fn() -> bool) {
    for _ in 0..300 {
        h.run_steps(3);
        if done() {
            h.run_steps(3);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never happened: {what}");
}

fn selected(h: &Harness<'static, FfssApp>) -> BTreeSet<String> {
    let app = h.state();
    let tile = app.state.active_files.expect("a Files pane");
    (app.desk.trees())
        .find_map(|tree| match tree.tiles.get(tile) {
            Some(egui_tiles::Tile::Pane(Pane::Files(pane))) => Some(pane.selected.clone()),
            _ => None,
        })
        .expect("the Files pane")
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|n| n.to_string()).collect()
}

#[test]
fn the_keys_give_stars_to_what_the_cursor_is_on_and_undo_takes_them_back() {
    let Some(dir) = photos() else { return };
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "c.jpg");
    h.key_press(Key::Home);
    h.run_steps(2);
    let grade = |name: &str| tags::of(&at.join(name)).grade();
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::Num4);
    wait_until(&mut h, "four stars", || grade("a.jpg") == Grade::stars(4));
    wait_for(&mut h, "Rated 1 item: 4 stars");
    // The list shows them, and so does the Preview pane, in words.
    wait_for(&mut h, "★★★★");
    // One more, and one less.
    h.state_mut().run(Action::Rate(Rate::More));
    wait_until(&mut h, "five stars", || grade("a.jpg") == Grade::stars(5));
    h.state_mut().run(Action::Rate(Rate::Less));
    wait_until(&mut h, "four again", || grade("a.jpg") == Grade::stars(4));
    // Rejected, with its key: the stars go.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::X);
    wait_until(&mut h, "rejected", || grade("a.jpg") == Grade::Rejected);
    wait_for(&mut h, "Rated 1 item: rejected");
    wait_for(&mut h, "Rejected");
    h.state_mut().run(Action::Undo);
    wait_until(&mut h, "undone", || grade("a.jpg") == Grade::stars(4));
    // Every selected file gets them.
    h.state_mut().run(Action::Select(Select::All));
    h.run_steps(3);
    h.state_mut()
        .run(Cmd::Rate(Rate::To(Grade::stars(2))).action());
    wait_until(&mut h, "all three", || grade("c.jpg") == Grade::stars(2));
    assert_eq!(grade("b.jpg"), Grade::stars(2));
    wait_for(&mut h, "Rated 4 items: 2 stars");
}

#[test]
fn files_are_selected_by_their_stars_and_by_being_rejected() {
    let Some(dir) = photos() else { return };
    let at = dir.path().to_owned();
    tags::rate(&at.join("a.jpg"), Grade::stars(5)).unwrap();
    tags::rate(&at.join("b.jpg"), Grade::stars(3)).unwrap();
    tags::rate(&at.join("c.jpg"), Grade::Rejected).unwrap();
    let mut h = harness(&at);
    wait_for(&mut h, "c.jpg");
    h.state_mut().run(Action::Select(Select::Stars(3)));
    // The notes file of a photo has its stars: it goes where the
    // photo goes.
    wait_for(&mut h, "4 with 3 stars or more selected");
    assert_eq!(selected(&h), names(&["a.jpg", "a.xmp", "b.jpg", "b.xmp"]));
    h.state_mut().run(Action::Select(Select::Stars(5)));
    wait_for(&mut h, "2 with 5 stars selected");
    assert_eq!(selected(&h), names(&["a.jpg", "a.xmp"]));
    h.state_mut().run(Action::Select(Select::Rejected));
    wait_for(&mut h, "2 rejected selected");
    assert_eq!(selected(&h), names(&["c.jpg", "c.xmp"]));
    h.state_mut().run(Action::Rate(Rate::To(Grade::stars(0))));
    let grade = || tags::of(&at.join("c.jpg")).grade();
    wait_until(&mut h, "no more rejected", || grade() == Grade::stars(0));
    h.state_mut().run(Action::Select(Select::Rejected));
    wait_for(&mut h, "Nothing rejected is listed here");
    h.state_mut().run(Action::Select(Select::Stars(1)));
    wait_for(&mut h, "4 with a star or more selected");
}

#[test]
fn the_preview_pane_shows_the_stars_and_a_click_gives_them() {
    let Some(dir) = photos() else { return };
    let at = dir.path().to_owned();
    let mut h = harness(&at);
    wait_for(&mut h, "c.jpg");
    h.key_press(Key::Home);
    h.run_steps(3);
    let grade = || tags::of(&at.join("a.jpg")).grade();
    // The mark for rejected is in the header of the Preview pane.
    wait_for(&mut h, "✖");
    h.get_by_label("✖").click();
    wait_until(&mut h, "rejected", || grade() == Grade::Rejected);
    // Its stars are five labels: the third gives three.
    let stars: Vec<_> = h.query_all_by_label("★").collect();
    assert_eq!(stars.len(), 5);
    stars[2].click();
    wait_until(&mut h, "three stars", || grade() == Grade::stars(3));
    // A click on the last star it has takes them away.
    h.run_steps(6);
    let stars: Vec<_> = h.query_all_by_label("★").collect();
    stars[2].click();
    wait_until(&mut h, "none", || grade() == Grade::stars(0));
}

#[test]
fn every_grade_has_a_command_with_a_name_and_keys() {
    let all = Cmd::all();
    for stars in 0..=5 {
        let cmd = Cmd::Rate(Rate::To(Grade::stars(stars)));
        assert!(all.contains(&cmd));
        assert_eq!(cmd.id(), format!("stars.{stars}"));
        assert!(cmd.label().starts_with("Stars: "), "{}", cmd.label());
        assert_eq!(cmd.defaults().len(), 1);
    }
    assert_eq!(Cmd::Rate(Rate::To(Grade::Rejected)).id(), "stars.reject");
    assert_eq!(Cmd::Rate(Rate::More).id(), "stars.more");
    assert!(Cmd::Rate(Rate::Less).defaults().is_empty());
    assert_eq!(Cmd::Select(Select::Stars(4)).id(), "select.stars_4");
    assert_eq!(
        Cmd::Select(Select::Stars(4)).label(),
        "Select what has 4 stars or more"
    );
}
