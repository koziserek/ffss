//! The menus of the bar at the top of the window, opened and used with
//! the mouse as a person does: each one opens, and what is picked in it
//! is done.

use std::path::Path;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ffss_app::FfssApp;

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

fn shown(h: &Harness<'static, FfssApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens the menu `menu` of the bar at the top.
fn open(h: &mut Harness<'static, FfssApp>, menu: &str) {
    h.get_by_role_and_label(Role::Button, menu).click();
    h.run_steps(3);
}

/// Clicks the entry of the open menu whose name starts with `label`: its
/// keys may follow it. The menu hangs from the bar at the top, over what
/// is under it, so of two of that name it is the higher one.
fn pick(h: &mut Harness<'static, FfssApp>, label: &str) {
    let item = (h.query_all_by_label_contains(label))
        .filter(|n| {
            (n.accesskit_node().label())
                .is_some_and(|l| l == label || l.starts_with(&format!("{label} ")))
        })
        .filter(|n| n.rect().top() > 24.0)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap_or_else(|| panic!("no {label:?} in the menu"));
    item.click();
    h.run_steps(3);
}

/// A folder with a hidden file, a file and a folder in it.
fn sample() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".hidden"), "").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "buy milk\n").unwrap();
    std::fs::create_dir(dir.path().join("letters")).unwrap();
    dir
}

fn wait_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..200 {
        h.run_steps(3);
        if shown(h, text) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{text:?} was never shown");
}

#[test]
fn every_menu_of_the_bar_opens_with_its_entries() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "notes.txt");
    for (menu, entry) in [
        ("File", "Read the folder again"),
        ("Edit", "Select all"),
        ("Go", "Connect to a server…"),
        ("View", "Show hidden files"),
        ("Help", "Licences"),
    ] {
        open(&mut h, menu);
        assert!(shown(&h, entry), "{menu} has no {entry:?}");
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
    }
}

#[test]
fn the_view_menu_shows_hidden_files_and_hides_them_again() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "notes.txt");
    assert!(!shown(&h, ".hidden"));
    open(&mut h, "View");
    pick(&mut h, "Show hidden files");
    wait_for(&mut h, ".hidden");
    open(&mut h, "View");
    pick(&mut h, "Show hidden files");
    h.run_steps(5);
    assert!(!shown(&h, ".hidden"));
}

#[test]
fn the_go_menu_goes_up_back_and_forward() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "notes.txt");
    let letters = dir.path().join("letters");
    h.state_mut().run(ffss_app::state::Action::Go {
        tile: None,
        to: letters.clone(),
    });
    h.run_steps(5);
    let at = |h: &Harness<'static, FfssApp>| h.state().state.active_dir.clone().unwrap();
    for (entry, to) in [
        ("Back", dir.path()),
        ("Forward", letters.as_path()),
        ("Up", dir.path()),
    ] {
        open(&mut h, "Go");
        pick(&mut h, entry);
        h.run_steps(5);
        assert_eq!(at(&h), to, "{entry}");
    }
    open(&mut h, "Go");
    pick(&mut h, "Add to the bookmarks");
    assert!(h.state().state.bookmarks.contains(&dir.path().to_owned()));
    open(&mut h, "Go");
    pick(&mut h, "Take out of the bookmarks");
    assert!(!h.state().state.bookmarks.contains(&dir.path().to_owned()));
}

#[test]
fn the_view_menu_chooses_a_theme_and_zooms() {
    let dir = sample();
    let mut h = harness(dir.path());
    let other = (ffss_ui::theme::builtins().iter())
        .map(|t| t.name.clone())
        .find(|n| n != h.state().themes.chosen())
        .unwrap();
    open(&mut h, "View");
    h.get_by_label_contains("Theme").hover();
    h.run_steps(3);
    h.get_by_role_and_label(Role::RadioButton, &other).click();
    h.run_steps(3);
    assert_eq!(h.state().themes.chosen(), other);

    let zoom = |h: &Harness<'static, FfssApp>| h.ctx.zoom_factor();
    let was = zoom(&h);
    for (step, bigger) in [("Zoom in", true), ("Zoom out", false)] {
        open(&mut h, "View");
        h.get_by_role_and_label(Role::Button, "Zoom").hover();
        h.run_steps(3);
        pick(&mut h, step);
        h.run_steps(3);
        assert_eq!(zoom(&h) > was, bigger, "{step}");
        // Back to where it was, with Reset.
        open(&mut h, "View");
        h.get_by_role_and_label(Role::Button, "Zoom").hover();
        h.run_steps(3);
        pick(&mut h, "Reset zoom");
        h.run_steps(3);
        assert_eq!(zoom(&h), was, "{step}");
    }
}

#[test]
fn the_view_menu_turns_diagnostics_on_and_off() {
    let dir = sample();
    let mut h = harness(dir.path());
    open(&mut h, "View");
    h.get_by_role_and_label(Role::CheckBox, "Diagnostics")
        .click();
    h.run_steps(3);
    assert!(h.state().state.diagnostics.is_on());
    h.run_steps(3);
    open(&mut h, "View");
    h.get_by_role_and_label(Role::CheckBox, "Diagnostics")
        .click();
    h.run_steps(3);
    assert!(!h.state().state.diagnostics.is_on());
}

#[test]
fn the_view_menu_opens_workspaces_and_panes() {
    let dir = sample();
    let mut h = harness(dir.path());
    let workspaces = |h: &Harness<'static, FfssApp>| h.state().desk.workspaces.len();
    let before = workspaces(&h);
    open(&mut h, "View");
    pick(&mut h, "New empty workspace");
    assert_eq!(workspaces(&h), before + 1);
    assert!(shown(&h, "Empty workspace"));
    open(&mut h, "View");
    pick(&mut h, "Close workspace");
    assert_eq!(workspaces(&h), before);
    open(&mut h, "View");
    pick(&mut h, "New workspace");
    assert_eq!(workspaces(&h), before + 1);
    open(&mut h, "View");
    pick(&mut h, "Reset layout");
    open(&mut h, "View");
    pick(&mut h, "Tasks");
    assert!(shown(&h, "Nothing is being copied, moved or deleted."));
}
