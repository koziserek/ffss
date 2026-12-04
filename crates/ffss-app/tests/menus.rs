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

/// Opens the submenu `name` of the open menu, as the pointer over it does.
fn within(h: &mut Harness<'static, FfssApp>, name: &str) {
    h.get_by_role_and_label(Role::Button, name).hover();
    h.run_steps(3);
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
fn the_help_menu_turns_diagnostics_on_and_off() {
    let dir = sample();
    let mut h = harness(dir.path());
    open(&mut h, "Help");
    h.get_by_role_and_label(Role::CheckBox, "Diagnostics")
        .click();
    h.run_steps(3);
    assert!(h.state().state.diagnostics.is_on());
    h.run_steps(3);
    open(&mut h, "Help");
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
    within(&mut h, "Workspaces");
    pick(&mut h, "New empty workspace");
    assert_eq!(workspaces(&h), before + 1);
    assert!(shown(&h, "Empty workspace"));
    open(&mut h, "View");
    within(&mut h, "Workspaces");
    pick(&mut h, "Close workspace");
    assert_eq!(workspaces(&h), before);
    open(&mut h, "View");
    within(&mut h, "Workspaces");
    pick(&mut h, "New workspace");
    assert_eq!(workspaces(&h), before + 1);
    open(&mut h, "View");
    within(&mut h, "Workspaces");
    pick(&mut h, "Reset layout");
    open(&mut h, "View");
    pick(&mut h, "Tasks");
    assert!(shown(&h, "Nothing is being copied, moved or deleted."));
}

#[test]
fn the_view_menu_shows_and_hides_a_drawer_with_its_tick() {
    use ffss_ui::drawers::Edge;
    let dir = sample();
    let mut h = harness(dir.path());
    let open_now = |h: &Harness<'static, FfssApp>| h.state().desk.drawers.get(Edge::Left).open;
    assert!(!open_now(&h));
    for want in [true, false] {
        open(&mut h, "View");
        within(&mut h, "Show or hide");
        // Its keys follow its name.
        (h.query_all_by_role(Role::CheckBox))
            .find(|n| (n.accesskit_node().label()).is_some_and(|l| l.starts_with("Left drawer")))
            .expect("a tick for the left drawer")
            .click();
        h.run_steps(5);
        assert_eq!(open_now(&h), want, "after the tick");
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
    }
}

#[test]
fn the_view_menu_shows_dot_dot_with_its_tick() {
    let dir = sample();
    let mut h = harness(dir.path());
    wait_for(&mut h, "notes.txt");
    let on = |h: &Harness<'static, FfssApp>| h.state().state.parent_row;
    assert!(!on(&h));
    for want in [true, false] {
        open(&mut h, "View");
        within(&mut h, "Files panes");
        // Its keys, if it has any, follow its name.
        (h.query_all_by_role(Role::CheckBox))
            .find(|n| {
                (n.accesskit_node().label())
                    .is_some_and(|l| l.starts_with("Show \"..\" at the top"))
            })
            .expect("a tick for \"..\"")
            .click();
        h.run_steps(5);
        assert_eq!(on(&h), want, "after the tick");
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
    }
}

/// The picture the window asked for in the last frame, if it asked:
/// the test stands in for the graphics card, which gives it.
fn give_picture(h: &mut Harness<'static, FfssApp>) -> bool {
    let asked = (h.output().viewport_output.values())
        .flat_map(|v| v.commands.iter())
        .find_map(|c| match c {
            egui::ViewportCommand::Screenshot(callback) => Some(callback.clone()),
            _ => None,
        });
    let Some(callback) = asked else {
        return false;
    };
    let image = egui::ColorImage::filled([64, 40], egui::Color32::DARK_BLUE);
    callback.complete(std::sync::Arc::new(image));
    true
}

/// The report window, open.
fn report(h: &mut Harness<'static, FfssApp>) {
    open(h, "Help");
    pick(h, "Report issue or idea…");
    assert!(shown(h, "An issue is public"));
}

#[test]
fn a_picture_of_the_window_is_taken_marked_and_copied_into_a_report() {
    let dir = sample();
    let mut h = harness(dir.path());
    report(&mut h);
    h.get_by_label("Take a picture of the window").click();
    let mut given = false;
    for _ in 0..20 {
        h.step();
        if give_picture(&mut h) {
            given = true;
            break;
        }
    }
    assert!(given, "the window never asked for a picture");
    h.run_steps(5);
    assert!(shown(&h, "Draw on the picture to mark what you mean."));
    assert!(
        h.get_by_label("Clear marks").accesskit_node().is_disabled(),
        "nothing is marked yet"
    );

    // A line drawn across the picture marks it.
    let picture = (h.query_all_by_role(Role::Image).next())
        .map(|n| n.rect())
        .unwrap_or_else(|| {
            let hint = h.get_by_label("Draw on the picture to mark what you mean.");
            let r = hint.rect();
            egui::Rect::from_min_max(r.left_top() - egui::vec2(0.0, 60.0), r.left_top())
        });
    let from = picture.left_center() + egui::vec2(10.0, 0.0);
    h.hover_at(from);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for i in 1..=6 {
        h.hover_at(from + egui::vec2(8.0 * i as f32, 2.0 * i as f32));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: from + egui::vec2(48.0, 12.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(3);
    assert!(!h.get_by_label("Clear marks").accesskit_node().is_disabled());

    // The picture goes to the clipboard with its marks.
    h.get_by_label("Copy picture").click();
    h.step();
    let copied = (h.output().platform_output.commands.iter())
        .any(|c| matches!(c, egui::OutputCommand::CopyImage(_)));
    assert!(copied, "no picture was copied");
    h.run_steps(3);
    h.get_by_label("Clear marks").click();
    h.run_steps(3);
    assert!(h.get_by_label("Clear marks").accesskit_node().is_disabled());

    // Sent with a title, the issue opens and the picture is on the
    // clipboard for it.
    h.get_by_role(Role::TextInput).focus();
    h.run_steps(2);
    h.get_by_role(Role::TextInput).type_text("A picture");
    h.run_steps(3);
    assert!(
        !h.get_by_label("Open in browser")
            .accesskit_node()
            .is_disabled(),
        "the report has a title"
    );
    h.get_by_label("Open in browser").click();
    h.step();
    let commands = &h.output().platform_output.commands;
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_)))
    );
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyImage(_)))
    );
    h.run_steps(3);
    let said = h.state().state.status.clone().expect("a line about it").0;
    assert!(said.contains("The picture is on the clipboard"), "{said}");
}

#[test]
fn a_picture_that_is_left_out_or_taken_again_and_the_text_copied() {
    let dir = sample();
    let mut h = harness(dir.path());
    report(&mut h);
    h.get_by_label("Take a picture of the window").click();
    for _ in 0..20 {
        h.step();
        if give_picture(&mut h) {
            break;
        }
    }
    h.run_steps(5);
    h.get_by_label("Take it again").click();
    for _ in 0..20 {
        h.step();
        if give_picture(&mut h) {
            break;
        }
    }
    h.run_steps(5);
    assert!(shown(&h, "Draw on the picture"));
    h.get_by_label("Leave out the picture").click();
    h.run_steps(3);
    assert!(shown(&h, "Take a picture of the window"));

    h.get_by_label("Copy text").click();
    h.step();
    let copied = (h.output().platform_output.commands.iter())
        .any(|c| matches!(c, egui::OutputCommand::CopyText(_)));
    assert!(copied);
    h.run_steps(3);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!shown(&h, "An issue is public"));
}

#[test]
fn a_picture_the_graphics_card_never_gives_is_said_to_be_missing() {
    let dir = sample();
    let mut h = harness(dir.path());
    report(&mut h);
    h.get_by_label("Take a picture of the window").click();
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(10) {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        if let Some((said, _)) = h.state().state.status.clone()
            && said.starts_with("Could not take a picture of the window")
        {
            return;
        }
    }
    panic!("the missing picture was never said");
}
