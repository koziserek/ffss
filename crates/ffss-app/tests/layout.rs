//! The layout of a workspace changed with the mouse, as a person does it:
//! the ☰ menu of a panel, the menu and the clicks of a tab, and a
//! workspace with no pane left in it.

use std::path::Path;

use egui::accesskit::Role;
use egui::{Key, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ffss_app::FfssApp;
use ffss_app::panes::PaneKind;
use ffss_ui::pane::Pane as _;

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

/// Clicks the entry of the menu that is open called `label`: its keys may
/// follow the name ("Split right Ctrl+Right"). A menu is under the tabs,
/// where the buttons of the same name that close a tab are not.
fn click(h: &mut Harness<'static, FfssApp>, label: &str) {
    let named = |l: &str| {
        l == label
            || (l.strip_prefix(label))
                .and_then(|rest| rest.strip_prefix(' '))
                .is_some_and(|keys| keys.starts_with(|c: char| !c.is_lowercase()))
    };
    let item = (h.query_all_by_role(Role::Button))
        .filter(|n| n.accesskit_node().label().is_some_and(|l| named(&l)))
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap_or_else(|| panic!("no {label:?} in the menu"));
    item.click();
    h.run_steps(4);
}

/// The kinds of the panes in the workspace that shows.
fn kinds(h: &Harness<'static, FfssApp>) -> Vec<PaneKind> {
    let desk = &h.state().desk;
    let tree = &desk.workspaces[desk.active].tree;
    (tree.tiles.tiles())
        .filter_map(|t| match t {
            egui_tiles::Tile::Pane(p) => Some(p.kind()),
            _ => None,
        })
        .collect()
}

fn count(h: &Harness<'static, FfssApp>, kind: PaneKind) -> usize {
    kinds(h).into_iter().filter(|k| *k == kind).count()
}

/// The panels side by side in the workspace that shows: the tab groups.
fn panels(h: &Harness<'static, FfssApp>) -> usize {
    let desk = &h.state().desk;
    let tree = &desk.workspaces[desk.active].tree;
    (tree.tiles.tiles())
        .filter(|t| {
            matches!(
                t,
                egui_tiles::Tile::Container(egui_tiles::Container::Tabs(_))
            )
        })
        .count()
}

/// Opens the ☰ menu of the panel that holds the first Files pane: the
/// first one to the right of its tab, at the end of the line under the
/// tabs.
fn files_menu(h: &mut Harness<'static, FfssApp>) {
    let tab = (h.query_all_by_label_contains("📁 .tmp"))
        .map(|n| n.rect())
        .min_by(|a, b| a.left().total_cmp(&b.left()))
        .expect("the tab of a Files pane");
    let menu = (h.query_all_by_label("Pane menu"))
        .filter(|n| n.rect().left() > tab.left())
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .expect("the ☰ of the Files pane's panel");
    menu.click();
    h.run_steps(4);
}

fn sample() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "buy milk\n").unwrap();
    dir
}

#[test]
fn the_panel_menu_splits_maximizes_and_restores() {
    let dir = sample();
    let mut h = harness(dir.path());
    let before = panels(&h);
    files_menu(&mut h);
    assert!(shown(&h, "Split down"));
    click(&mut h, "Split right");
    assert_eq!(count(&h, PaneKind::Files), 2);
    assert_eq!(panels(&h), before + 1);

    files_menu(&mut h);
    click(&mut h, "Maximize");
    files_menu(&mut h);
    // Merging is not offered while one panel fills the workspace.
    let merge = h.get_by_label_contains("Merge with next panel");
    assert!(merge.accesskit_node().is_disabled());
    click(&mut h, "Restore layout");
    files_menu(&mut h);
    assert!(shown(&h, "Maximize"));
    h.key_press(Key::Escape);
    h.run_steps(3);

    files_menu(&mut h);
    click(&mut h, "Split down");
    assert_eq!(count(&h, PaneKind::Files), 3);
}

#[test]
fn the_panel_menu_duplicates_a_tab_and_closes_the_others() {
    let dir = sample();
    let mut h = harness(dir.path());
    let before = kinds(&h).len();
    files_menu(&mut h);
    // A panel with one tab has no others to close.
    assert!(
        h.get_by_label_contains("Close other tabs")
            .accesskit_node()
            .is_disabled()
    );
    click(&mut h, "Duplicate as tab");
    assert_eq!(count(&h, PaneKind::Files), 2);
    assert_eq!(kinds(&h).len(), before + 1);

    files_menu(&mut h);
    click(&mut h, "Close other tabs");
    assert_eq!(count(&h, PaneKind::Files), 1);
    assert_eq!(kinds(&h).len(), before);
}

#[test]
fn the_panel_menu_merges_with_the_next_panel_and_closes_a_pane() {
    let dir = sample();
    let mut h = harness(dir.path());
    let before = (kinds(&h).len(), panels(&h));
    files_menu(&mut h);
    click(&mut h, "Merge with next panel");
    assert_eq!(kinds(&h).len(), before.0);
    assert_eq!(panels(&h), before.1 - 1);

    files_menu(&mut h);
    click(&mut h, "Close");
    assert_eq!(count(&h, PaneKind::Files), 0);
    assert_eq!(kinds(&h).len(), before.0 - 1);
}

#[test]
fn a_pane_is_moved_to_a_drawer_from_the_panel_menu() {
    let everywhere = |h: &Harness<'static, FfssApp>| {
        (h.state().desk.trees())
            .flat_map(|t| t.tiles.tiles())
            .filter(|t| matches!(t, egui_tiles::Tile::Pane(p) if p.kind() == PaneKind::Files))
            .count()
    };
    let dir = sample();
    let mut h = harness(dir.path());
    let before = everywhere(&h);
    files_menu(&mut h);
    click(&mut h, "Move to bottom drawer");
    // It left the workspace for the drawer, and is still there.
    assert_eq!(count(&h, PaneKind::Files), 0);
    assert_eq!(everywhere(&h), before);
}

#[test]
fn a_tab_is_named_from_its_menu_and_the_name_is_taken_away_again() {
    let dir = sample();
    let mut h = harness(dir.path());
    h.get_by_label_contains("📁 .tmp").click_secondary();
    h.run_steps(4);
    // The cursor is in the name already.
    h.get_by_role_and_label(Role::TextInput, "Tab name")
        .type_text("Shopping");
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(shown(&h, "📁 Shopping"));
    assert!(!shown(&h, "Tab name"), "Enter closes the menu");

    h.get_by_label_contains("📁 Shopping").click_secondary();
    h.run_steps(4);
    for _ in 0.."Shopping".len() {
        h.key_press(Key::Backspace);
    }
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(4);
    assert!(shown(&h, "📁 .tmp"));
}

#[test]
fn a_tab_s_menu_maximizes_and_closes_it() {
    let dir = sample();
    let mut h = harness(dir.path());
    let before = kinds(&h).len();
    h.get_by_label_contains("📁 .tmp").click_secondary();
    h.run_steps(4);
    click(&mut h, "Maximize");
    h.get_by_label_contains("📁 .tmp").click_secondary();
    h.run_steps(4);
    click(&mut h, "Restore layout");
    h.get_by_label_contains("📁 .tmp").click_secondary();
    h.run_steps(4);
    click(&mut h, "Close tab");
    assert_eq!(kinds(&h).len(), before - 1);
}

/// Presses `button` on the tab of the Files pane, a frame between the
/// press and letting go, as a hand does.
fn press(h: &mut Harness<'static, FfssApp>, button: PointerButton) {
    let at = h.get_by_label_contains("📁 .tmp").rect().center();
    h.hover_at(at);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(4);
}

#[test]
fn a_middle_click_on_a_tab_closes_it() {
    let dir = sample();
    let mut h = harness(dir.path());
    let before = kinds(&h).len();
    press(&mut h, PointerButton::Middle);
    assert_eq!(kinds(&h).len(), before - 1);
    assert_eq!(count(&h, PaneKind::Files), 0);
}

#[test]
fn a_workspace_with_no_pane_says_so_and_one_is_added_with_a_right_click() {
    let dir = sample();
    let mut h = harness(dir.path());
    // Every pane closed, one after the other, with a middle click.
    for _ in 0..20 {
        let Some(tab) = (h.query_all_by_label("Close")).next() else {
            break;
        };
        tab.click();
        h.run_steps(3);
    }
    assert!(kinds(&h).is_empty(), "{:?} are left", kinds(&h));
    assert!(shown(&h, "Empty workspace"));
    h.get_by_label("Empty workspace").click_secondary();
    h.run_steps(4);
    let files = (h.query_all_by_role(Role::Button))
        .find(|n| (n.accesskit_node().label()).is_some_and(|l| l.contains("Files")))
        .expect("Files among the kinds of pane");
    files.click();
    h.run_steps(4);
    assert_eq!(kinds(&h), vec![PaneKind::Files]);
}

fn workspace_names(h: &Harness<'static, FfssApp>) -> Vec<String> {
    (h.state().desk.workspaces.iter())
        .map(|w| w.name.clone())
        .collect()
}

#[test]
fn a_workspace_is_renamed_and_closed_from_the_menu_of_its_tab() {
    let dir = sample();
    let mut h = harness(dir.path());
    let first = workspace_names(&h)[0].clone();
    h.get_by_role_and_label(Role::Button, &first)
        .click_secondary();
    h.run_steps(4);
    click(&mut h, "Rename");
    for _ in 0..first.len() {
        h.key_press(Key::Backspace);
        h.step();
    }
    h.get_by_role(Role::TextInput).type_text("Harbour");
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!(workspace_names(&h)[0], "Harbour");

    // Escape gives the name back, and so does an empty one.
    for leave in [Key::Escape, Key::Enter] {
        h.get_by_role_and_label(Role::Button, "Harbour")
            .click_secondary();
        h.run_steps(4);
        click(&mut h, "Rename");
        // The cursor may be where an earlier rename left it.
        h.key_press(Key::End);
        h.step();
        for _ in 0.."Harbour".len() {
            h.key_press(Key::Backspace);
            h.step();
        }
        if leave == Key::Escape {
            h.get_by_role(Role::TextInput).type_text("Gone");
            h.run_steps(2);
        }
        h.key_press(leave);
        h.run_steps(4);
        assert_eq!(workspace_names(&h)[0], "Harbour", "{leave:?}");
    }

    let before = workspace_names(&h).len();
    h.get_by_role_and_label(Role::Button, "Harbour")
        .click_secondary();
    h.run_steps(4);
    click(&mut h, "Close workspace");
    assert_eq!(workspace_names(&h).len(), before - 1);
    assert!(!workspace_names(&h).contains(&"Harbour".to_owned()));
}

#[test]
fn a_pane_is_added_from_the_list_of_the_kinds_of_pane() {
    let dir = sample();
    let mut h = harness(dir.path());
    let before = count(&h, PaneKind::Trash);
    h.state_mut().run(ffss_app::state::Action::NewPane);
    h.run_steps(4);
    // Each kind is in the list, with its icon in a column of its own.
    assert!(shown(&h, "Trash"));
    h.get_by_role(Role::TextInput).type_text("Trash");
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!(count(&h, PaneKind::Trash), before + 1);
}

#[test]
fn a_drawer_is_split_and_merged_from_its_panel_menu() {
    use ffss_app::state::Action;
    use ffss_ui::drawers::Edge;
    use ffss_ui::shell::Ask;
    let dir = sample();
    let mut h = harness(dir.path());
    let (edge, kind) = (Edge::Left, PaneKind::Tasks);
    (h.state_mut()).run(Action::Shell(Ask::AddToDrawer { edge, kind }));
    h.run_steps(4);
    let drawer_panels = |h: &Harness<'static, FfssApp>| {
        let tree = &h.state().desk.drawers.get(edge).tree;
        let panes = (tree.tiles.tiles())
            .filter(|t| matches!(t, egui_tiles::Tile::Pane(_)))
            .count();
        let panels = (tree.tiles.tiles())
            .filter(|t| {
                matches!(
                    t,
                    egui_tiles::Tile::Container(egui_tiles::Container::Tabs(_))
                )
            })
            .count();
        (panes, panels)
    };
    // The ☰ furthest left is the drawer's: it lies at the window's edge.
    let drawer_menu = |h: &mut Harness<'static, FfssApp>| {
        let menu = (h.query_all_by_label("Pane menu"))
            .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .expect("the ☰ of the drawer");
        menu.click();
        h.run_steps(4);
    };
    let workspace = panels(&h);
    assert_eq!(drawer_panels(&h), (1, 1));
    drawer_menu(&mut h);
    click(&mut h, "Split down");
    assert_eq!(drawer_panels(&h), (2, 2));
    // The workspace beside it is as it was.
    assert_eq!(panels(&h), workspace);
    drawer_menu(&mut h);
    click(&mut h, "Merge with next panel");
    assert_eq!(drawer_panels(&h), (2, 1));
}
