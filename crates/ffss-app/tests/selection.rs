//! Names selected in a Files pane with the mouse: a click picks one, Ctrl
//! (Cmd on a Mac) adds or takes one out, and Shift takes all from where
//! the range starts.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use egui::Modifiers;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::panes::Pane;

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
    for _ in 0..200 {
        h.run_steps(3);
        if h.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{text:?} was never shown");
}

/// What is selected in the Files pane that is used.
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

fn click(h: &mut Harness<'static, FfssApp>, name: &str, modifiers: Modifiers) {
    let at = (h.query_all_by_label_contains(name).next())
        .unwrap_or_else(|| panic!("{name:?} is not shown"))
        .rect()
        .center();
    h.hover_at(at);
    h.step();
    // The keys are held from before the press to after the release.
    h.event(egui::Event::ModifiersChanged(modifiers));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
        h.step();
    }
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(3);
}

#[test]
fn the_mouse_selects_one_some_or_a_range() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"] {
        std::fs::write(dir.path().join(name), name).unwrap();
    }
    let mut h = harness(dir.path());
    wait_for(&mut h, "e.txt");
    // A plain click only moves the cursor there.
    click(&mut h, "b.txt", Modifiers::NONE);
    assert!(selected(&h).is_empty());
    click(&mut h, "b.txt", Modifiers::COMMAND);
    click(&mut h, "d.txt", Modifiers::COMMAND);
    assert_eq!(selected(&h), names(&["b.txt", "d.txt"]));
    // Ctrl again takes it out.
    click(&mut h, "b.txt", Modifiers::COMMAND);
    assert_eq!(selected(&h), names(&["d.txt"]));
    // Shift takes all from the last one Ctrl clicked, even one taken out.
    click(&mut h, "a.txt", Modifiers::SHIFT);
    assert_eq!(selected(&h), names(&["a.txt", "b.txt"]));
    // The range still starts there, so it can go the other way too.
    click(&mut h, "e.txt", Modifiers::SHIFT);
    assert_eq!(selected(&h), names(&["b.txt", "c.txt", "d.txt", "e.txt"]));
    // And a plain click lets all go.
    click(&mut h, "c.txt", Modifiers::NONE);
    assert!(selected(&h).is_empty());
}
