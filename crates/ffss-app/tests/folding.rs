//! Files of the same name listed as one row of a Files pane: what the
//! row shows, which file leads it, and that what is done to the row is
//! done to all its files.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::panes::{FilesPane, Pane};
use ffss_app::state::Action;

/// A folder of a shoot: one photo with its raw file and its notes, one
/// photo alone, and a text.
fn shoot() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join("IMG_1.CR2"), "the raw file, which is the largest").unwrap();
    std::fs::write(at.join("IMG_1.JPG"), "the picture").unwrap();
    std::fs::write(at.join("IMG_1.xmp"), "notes").unwrap();
    std::fs::write(at.join("IMG_2.JPG"), "another").unwrap();
    std::fs::write(at.join("notes.txt"), "buy film").unwrap();
    dir
}

fn harness(dir: &Path) -> Harness<'static, FfssApp> {
    static KEPT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let kept = KEPT.get_or_init(|| tempfile::tempdir().unwrap());
    ffss_core::kept::set_root(ffss_core::kept::Root::At(kept.path().to_owned()));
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

fn wait_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..300 {
        h.run_steps(3);
        if shown(h, text) {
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

fn files_pane(h: &Harness<'static, FfssApp>) -> FilesPane {
    (h.state().desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .find_map(|tile| match tile {
            egui_tiles::Tile::Pane(Pane::Files(pane)) => Some(pane.clone()),
            _ => None,
        })
        .expect("a Files pane")
}

/// The app in the folder of a shoot, with its Files pane folding.
fn folding(at: &Path) -> Harness<'static, FfssApp> {
    let mut h = harness(at);
    wait_for(&mut h, "notes.txt");
    assert!(shown(&h, "IMG_1.CR2"));
    h.state_mut().run(Action::ToggleFold);
    wait_for(&mut h, "IMG_1.JPG  +2");
    h
}

fn targets(h: &Harness<'static, FfssApp>) -> Vec<PathBuf> {
    let mut paths = h.state().state.targets.clone();
    paths.sort();
    paths
}

#[test]
fn files_of_one_name_are_one_row_that_stands_for_all_of_them() {
    let dir = shoot();
    let at = dir.path().to_owned();
    let mut h = folding(&at);
    // The picture leads, and the other two have no row.
    assert!(!shown(&h, "IMG_1.CR2"));
    assert!(!shown(&h, "IMG_1.xmp"));
    assert!(shown(&h, "folded from 5 files"));
    assert!(shown(
        &h,
        "This pane lists files of the same name as one row"
    ));
    h.key_press(Key::Home);
    h.run_steps(3);
    assert_eq!(
        targets(&h),
        [
            at.join("IMG_1.CR2"),
            at.join("IMG_1.JPG"),
            at.join("IMG_1.xmp")
        ]
    );
    assert_eq!(h.state().state.target_rows, 1);
    // Selected with the row after it, the files of both.
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(targets(&h).len(), 4);
    assert_eq!(h.state().state.target_rows, 2);
    // Off again, every file has its row.
    h.state_mut().run(Action::ToggleFold);
    wait_for(&mut h, "IMG_1.CR2");
    assert!(shown(&h, "This pane lists every file by itself"));
    assert!(!shown(&h, "folded from"));
}

#[test]
fn a_row_is_opened_and_folded_again() {
    let dir = shoot();
    let at = dir.path().to_owned();
    let mut h = folding(&at);
    h.key_press(Key::Home);
    h.run_steps(3);
    h.state_mut().run(Action::ToggleUnfold);
    wait_for(&mut h, "IMG_1.CR2");
    assert!(shown(&h, "IMG_1.xmp"));
    // With the cursor on any of its files it is folded again.
    h.state_mut().run(Action::ToggleUnfold);
    wait_for(&mut h, "IMG_1.JPG  +2");
    assert!(!shown(&h, "IMG_1.CR2"));
    // A file alone with its name has nothing to open.
    h.key_press(Key::End);
    h.run_steps(3);
    h.state_mut().run(Action::ToggleUnfold);
    wait_for(
        &mut h,
        "The cursor is on a file that is alone with its name",
    );
    // And a pane that folds nothing says where to turn it on.
    h.state_mut().run(Action::ToggleFold);
    h.run_steps(3);
    h.state_mut().run(Action::ToggleUnfold);
    wait_for(&mut h, "This pane folds no files");
}

#[test]
fn the_endings_that_lead_a_row_are_the_user_s() {
    let dir = shoot();
    let at = dir.path().to_owned();
    let mut h = folding(&at);
    h.state_mut().run(Action::AskFoldLead);
    wait_for(&mut h, "Endings that lead a folded row");
    // The usual ones are in the box, and another list is typed.
    let usual = ffss_core::folded::usual_lead();
    h.get_by_label("Endings").type_text("cr2, jpg");
    h.run_steps(3);
    h.get_by_label("The usual ones").click();
    h.run_steps(3);
    h.get_by_label("For all panes that never said").click();
    h.run_steps(3);
    assert_eq!(h.state().state.fold_lead, usual);
    // For this pane alone the raw file leads.
    let lead = vec!["cr2".to_owned()];
    h.state_mut().run(Action::SetFoldLead {
        lead: lead.clone(),
        usual: false,
    });
    wait_for(&mut h, "IMG_1.CR2  +2");
    assert!(!shown(&h, "IMG_1.JPG"));
    assert_eq!(files_pane(&h).lead, Some(lead));
    // Said as is usual, the pane goes by what is usual again.
    h.state_mut().run(Action::SetFoldLead {
        lead: usual,
        usual: false,
    });
    wait_for(&mut h, "IMG_1.JPG  +2");
    assert_eq!(files_pane(&h).lead, None);
    // And the question is answered for this pane with Enter's button.
    h.state_mut().run(Action::AskFoldLead);
    wait_for(&mut h, "For this pane");
    h.get_by_label("For this pane").click();
    wait_for(&mut h, "In this pane a folded row is led by: jpg");
}

#[test]
fn a_folded_row_is_renamed_with_all_its_files() {
    let dir = shoot();
    let at = dir.path().to_owned();
    let mut h = folding(&at);
    h.key_press(Key::Home);
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::F6);
    wait_for(
        &mut h,
        "New name for IMG_1.JPG and the 2 files folded with it:",
    );
    h.get_by_label("Name").type_text("beach");
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_until(&mut h, "the rename", || at.join("beach.xmp").exists());
    assert!(at.join("beach.JPG").exists() && at.join("beach.CR2").exists());
    assert!(!at.join("IMG_1.CR2").exists());
    wait_for(&mut h, "beach.JPG  +2");
    // Undo gives all three their names back.
    h.state_mut().run(Action::Undo);
    wait_until(&mut h, "the undo", || at.join("IMG_1.xmp").exists());
    assert!(at.join("IMG_1.JPG").exists() && !at.join("beach.CR2").exists());
}

#[test]
fn deleting_a_folded_row_names_each_of_its_files_first() {
    let dir = shoot();
    let at = dir.path().to_owned();
    let mut h = folding(&at);
    h.key_press(Key::Home);
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Delete);
    wait_for(&mut h, "Delete these 3 items for good?");
    assert!(shown(&h, "IMG_1.CR2") && shown(&h, "IMG_1.xmp"));
    h.get_by_label("Delete").click();
    wait_until(&mut h, "the delete", || !at.join("IMG_1.CR2").exists());
    assert!(!at.join("IMG_1.JPG").exists() && !at.join("IMG_1.xmp").exists());
    assert!(at.join("IMG_2.JPG").exists());
}

#[test]
fn a_filter_keeps_the_row_of_a_file_it_keeps() {
    let dir = shoot();
    let at = dir.path().to_owned();
    let mut h = folding(&at);
    h.key_press_modifiers(Modifiers::COMMAND, Key::I);
    h.run_steps(3);
    for c in "*.xmp".chars() {
        h.event(egui::Event::Text(c.into()));
        h.run_steps(2);
    }
    h.run_steps(6);
    assert_eq!(files_pane(&h).filter, "*.xmp");
    // Only the notes match: their row is listed, led by the picture.
    assert!(shown(&h, "IMG_1.JPG  +2"));
    assert!(!shown(&h, "IMG_2.JPG"));
    // What is folded away is not counted as left out.
    assert!(shown(&h, "4 not matching") || shown(&h, "4 hidden or not matching"));
}
