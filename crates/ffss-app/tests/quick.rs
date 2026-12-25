//! The quick filter of a Files pane (`quick.rs` of the app): a text
//! that matches loosely or exactly, the stars, and a tag, on a bar over
//! the list.

use std::path::Path;
use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::commands::Cmd;
use ffss_app::panes::{FilesPane, Pane};
use ffss_app::quick::TagIs;
use ffss_app::state::{Action, Select};
use ffss_core::xmp::{self, Field};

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

/// Waits until a label that contains `text` is shown, or with `is`
/// false until none is.
fn wait_shown(h: &mut Harness<'static, FfssApp>, text: &str, is: bool) {
    for _ in 0..300 {
        h.run_steps(3);
        if shown(h, text) == is {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{text:?} was never {}", if is { "shown" } else { "gone" });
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

fn type_text(h: &mut Harness<'static, FfssApp>, text: &str) {
    for c in text.chars() {
        h.event(egui::Event::Text(c.into()));
        h.run_steps(2);
    }
    h.run_steps(3);
}

#[test]
fn the_text_matches_loosely_and_exactly_and_clear_takes_it_away() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["beach 2024.jpg", "bread.txt", "notes.txt"] {
        std::fs::write(dir.path().join(name), name).unwrap();
    }
    let mut h = harness(dir.path());
    wait_shown(&mut h, "notes.txt", true);
    assert!(
        h.query_by_label("Filter").is_none(),
        "the bar starts closed"
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::I);
    h.run_steps(3);
    assert!(h.query_by_label("Filter").is_some(), "the bar is open");
    // Loosely, as it starts: the letters in their order.
    type_text(&mut h, "bch24");
    wait_shown(&mut h, "beach 2024.jpg", true);
    assert!(!shown(&h, "bread.txt"));
    assert!(!shown(&h, "notes.txt"));
    assert!(shown(&h, "2 hidden or not matching") || shown(&h, "2 not matching"));

    // Exactly: no name has that text in it.
    h.get_by_label("Filter matching: Fuzzy").click();
    wait_shown(&mut h, "beach 2024.jpg", false);
    assert_eq!(files_pane(&h).exact, Some(true));
    assert!(shown(&h, "Filter matching: Exact"));
    // And back with the command.
    h.state_mut().run(Cmd::FilterExact.action());
    wait_shown(&mut h, "beach 2024.jpg", true);
    assert_eq!(files_pane(&h).exact, Some(false));

    // Clear filter takes the text away and closes the bar.
    h.get_by_label("Clear filter").click();
    wait_shown(&mut h, "notes.txt", true);
    assert!(shown(&h, "bread.txt"));
    assert_eq!(files_pane(&h).filter, "");
    assert!(h.query_by_label("Filter").is_none(), "the bar is closed");
}

#[test]
fn panes_that_never_said_match_as_the_user_made_usual() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["beach.jpg", "notes.txt"] {
        std::fs::write(dir.path().join(name), name).unwrap();
    }
    let mut h = harness(dir.path());
    wait_shown(&mut h, "notes.txt", true);
    assert!(!h.state().state.filter_exact);
    h.state_mut().run(Cmd::FilterExactUsual.action());
    h.run_steps(3);
    assert!(h.state().state.filter_exact);
    wait_shown(&mut h, "matches exactly", true);
    h.state_mut().run(Action::AskFilter);
    h.run_steps(3);
    type_text(&mut h, "bjg");
    wait_shown(&mut h, "beach.jpg", false);
    assert!(shown(&h, "Filter matching: Exact"));
    // A text with a star is a pattern either way.
    h.state_mut().run(Cmd::ClearFilter.action());
    h.state_mut().run(Cmd::FilterExactUsual.action());
    h.state_mut().run(Action::AskFilter);
    h.run_steps(3);
    type_text(&mut h, "*.txt");
    wait_shown(&mut h, "beach.jpg", false);
    assert!(shown(&h, "notes.txt"));
}

/// A photo with a notes file beside it that gives it `stars` and
/// `keywords`.
fn photo(dir: &Path, name: &str, stars: i8, keywords: &[&str]) {
    std::fs::write(dir.join(format!("{name}.JPG")), name).unwrap();
    let notes = xmp::set(&xmp::empty(), &Field::Rating(stars)).unwrap();
    let keywords = keywords.iter().map(|k| k.to_string()).collect();
    let notes = xmp::set(&notes, &Field::Keywords(keywords)).unwrap();
    std::fs::write(dir.join(format!("{name}.xmp")), notes).unwrap();
}

#[test]
fn the_tag_and_the_stars_keep_what_has_them_together_with_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    photo(at, "IMG_1", 3, &["beach"]);
    photo(at, "IMG_2", 5, &["Anna", "Beach"]);
    std::fs::write(at.join("IMG_3.JPG"), "none").unwrap();
    std::fs::create_dir(at.join("sub_x")).unwrap();
    let mut h = harness(at);
    wait_shown(&mut h, "IMG_3.JPG", true);

    h.state_mut().run(Cmd::OnlyTag(Some(true)).action());
    wait_shown(&mut h, "IMG_3.JPG", false);
    // Nothing is listed until the tags are read.
    wait_shown(&mut h, "IMG_1.JPG", true);
    assert!(shown(&h, "IMG_2.JPG"));
    // A folder has none. A notes file has the tags written in it, so
    // it stays beside its photo.
    assert!(!shown(&h, "sub_x"), "a folder");
    assert!(shown(&h, "IMG_1.xmp"), "a notes file");
    assert!(shown(&h, "With a tag"));
    h.state_mut().run(Cmd::OnlyTag(Some(false)).action());
    wait_shown(&mut h, "IMG_3.JPG", true);
    assert!(!shown(&h, "IMG_1.JPG"));

    // The list of tags is those of the folder, each counted once
    // whatever the case of its letters.
    h.get_by_label("Without a tag").click();
    wait_shown(&mut h, "beach  (2)", true);
    assert!(shown(&h, "Anna  (1)"));
    h.get_by_label("beach  (2)").click();
    wait_shown(&mut h, "IMG_3.JPG", false);
    assert_eq!(files_pane(&h).tag, Some(TagIs::Named("beach".into())));
    assert!(shown(&h, "IMG_1.JPG") && shown(&h, "IMG_2.JPG"));

    // With four stars or more, only the second has both.
    h.state_mut().run(Action::Only(Some(Select::Stars(4))));
    wait_shown(&mut h, "IMG_1.JPG", false);
    assert!(shown(&h, "IMG_2.JPG"));
    assert!(shown(&h, "Stars: ★★★★ or more"));
    // And a text that it does not match leaves nothing.
    h.state_mut().run(Action::AskFilter);
    h.run_steps(3);
    type_text(&mut h, "img1");
    wait_shown(&mut h, "IMG_2.JPG", false);

    // The stars and the tag stay in another folder; the text does not.
    let to = at.join("sub_x");
    h.state_mut().run(Action::Go { tile: None, to });
    h.run_steps(3);
    let pane = files_pane(&h);
    assert_eq!(pane.filter, "");
    assert_eq!(pane.tag, Some(TagIs::Named("beach".into())));
    assert_eq!(pane.only, Some(Select::Stars(4)));
    h.state_mut().run(Action::GoBack);
    h.state_mut().run(Action::OnlyTag(None));
    h.state_mut().run(Action::Only(None));
    wait_shown(&mut h, "IMG_3.JPG", true);
    assert!(shown(&h, "sub_x"));
    // With nothing left to filter, the bar has gone with the folder.
    assert!(h.query_by_label("Filter").is_none());
    h.state_mut().run(Cmd::ClearFilter.action());
    wait_shown(&mut h, "This pane has no filter to take away", true);
}
