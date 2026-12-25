//! The Metadata pane: the notes of the file under the cursor are typed
//! there and kept in the notes file beside a photo, the tags of any
//! file too, a piece of music says what it is, and two notes files that
//! say different things are brought in sync with a button. Edit > Tags…
//! gives what is selected a tag, or takes one off.

use std::path::Path;
use std::time::{Duration, SystemTime};

use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::commands::Cmd;
use ffss_app::panes::{Pane, PaneKind};
use ffss_core::tags;
use ffss_core::xmp::{self, Field};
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

fn wait_shown(h: &mut Harness<'static, FfssApp>, text: &str, shown: bool) {
    for _ in 0..300 {
        h.run_steps(3);
        if h.query_all_by_label_contains(text).next().is_some() == shown {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "{text:?} was never {}",
        if shown { "shown" } else { "gone" }
    );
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

/// Undoes the last change. The disk has a change a moment before the
/// window has heard that it is made, and only then can it be undone.
fn undo(h: &mut Harness<'static, FfssApp>) {
    for _ in 0..300 {
        if h.state().state.running() == 0 {
            h.state_mut().run(ffss_app::state::Action::Undo);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
        h.run_steps(3);
    }
    panic!("the last change never ended");
}

/// Types `text` into the box called `name` and leaves it with Enter.
fn fill(h: &mut Harness<'static, FfssApp>, name: &str, text: &str) {
    let field = h.get_by_role_and_label(Role::TextInput, name);
    field.focus();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, name)
        .type_text(text);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
}

/// A second of silence as a WAV file.
fn wav(path: &Path) {
    let (rate, samples) = (8000u32, 8000u32);
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + samples * 2).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((samples * 2).to_le_bytes());
    bytes.resize(bytes.len() + (samples * 2) as usize, 0);
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn the_notes_of_a_photo_are_typed_and_music_says_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    std::fs::write(at.join("a.jpg"), "no picture").unwrap();
    std::fs::write(at.join("b.txt"), "text").unwrap();
    wav(&at.join("c.wav"));
    let mut h = harness(&at);
    wait_shown(&mut h, "c.wav", true);
    h.state_mut().run(Cmd::ShowMetadata.action());
    h.run_steps(3);
    let kinds: Vec<PaneKind> = (h.state().desk.trees())
        .flat_map(|tree| tree.tiles.tiles())
        .filter_map(|tile| match tile {
            egui_tiles::Tile::Pane(pane) => Some(pane.kind()),
            _ => None,
        })
        .collect();
    assert!(kinds.contains(&PaneKind::Metadata));
    assert_eq!(Pane::new(PaneKind::Metadata).default_title(), "Metadata");

    // The photo: its notes are typed, and kept in a notes file.
    h.key_press(Key::Home);
    wait_shown(&mut h, "Tags", true);
    wait_shown(&mut h, "The file says nothing of itself", true);
    let notes = || tags::of(&at.join("a.jpg")).notes.map(|seen| seen.notes);
    fill(&mut h, "Title", "Dawn");
    wait_until(&mut h, "a title", || {
        notes().is_some_and(|notes| notes.title.as_deref() == Some("Dawn"))
    });
    wait_shown(&mut h, "Changed the notes of 1 item", true);
    wait_shown(&mut h, "Kept in a.xmp", true);
    // Its tags are its keywords.
    fill(&mut h, "Tags", "sea; sky");
    wait_until(&mut h, "keywords", || {
        notes().is_some_and(|notes| notes.keywords == ["sea", "sky"])
    });
    // The box says them as they are kept.
    h.run_steps(6);
    let shown = h.get_by_role_and_label(Role::TextInput, "Tags");
    assert_eq!(shown.value().as_deref(), Some("sea, sky"));
    // Its stars, as in the Preview pane: the fifth of the pane's own.
    let stars: Vec<_> = h.query_all_by_label("★").collect();
    stars.last().unwrap().click();
    wait_until(&mut h, "five stars", || {
        notes().is_some_and(|notes| notes.rating == Some(5))
    });
    // Undo takes the stars back, and then the keywords.
    undo(&mut h);
    wait_until(&mut h, "no stars", || {
        notes().is_some_and(|notes| notes.rating == Some(0))
    });
    undo(&mut h);
    wait_until(&mut h, "no keywords", || {
        notes().is_some_and(|notes| notes.keywords.is_empty())
    });

    // A text has tags too, where the disk keeps them, but no title.
    let text = at.join("b.txt");
    for _ in 0..4 {
        let on = h
            .state()
            .state
            .picked
            .as_ref()
            .map(|(path, _)| path.clone());
        if on.as_deref() == Some(text.as_path()) {
            break;
        }
        h.key_press(Key::ArrowDown);
        h.run_steps(3);
    }
    wait_shown(&mut h, "This file is no photo", true);
    match tags::can_tag(&text) {
        Ok(()) => {
            fill(&mut h, "Tags", "work, draft");
            wait_until(&mut h, "tags of a text, or a word why not", || {
                tags::of(&text).given() == ["work", "draft"] || h_said_no_tags(&text)
            });
        }
        // Windows keeps no tags on a text, and says so.
        Err(why) => wait_shown(&mut h, why, true),
    }

    // The music says what it is; it keeps no title of ffss.
    h.key_press(Key::End);
    wait_shown(&mut h, "The music says", true);
    wait_shown(&mut h, "0:01", true);
    wait_shown(&mut h, "1, mono", true);
    wait_shown(&mut h, "This file is no photo", true);
    assert!(
        h.query_by_role_and_label(Role::TextInput, "Title")
            .is_none()
    );
}

#[test]
fn two_notes_files_are_brought_in_sync_from_the_pane() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    std::fs::write(at.join("IMG_1.CR2"), "raw").unwrap();
    let with = |stars| xmp::set(&xmp::empty(), &Field::Rating(stars)).unwrap();
    let (short, full) = (at.join("IMG_1.xmp"), at.join("IMG_1.CR2.xmp"));
    std::fs::write(&short, with(2)).unwrap();
    std::fs::write(&full, with(4)).unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(&short).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    let mut h = harness(&at);
    wait_shown(&mut h, "IMG_1.CR2.xmp", true);
    h.state_mut().run(Cmd::ShowMetadata.action());
    h.key_press(Key::Home);
    wait_shown(&mut h, "Kept in IMG_1.CR2.xmp and IMG_1.xmp", true);
    wait_shown(&mut h, "The two say different things", true);
    h.get_by_label("Bring in sync").click();
    wait_shown(&mut h, "The two say different things", false);
    let stars = |file: &Path| {
        xmp::read(&std::fs::read_to_string(file).unwrap())
            .unwrap()
            .rating
    };
    assert_eq!((stars(&short), stars(&full)), (Some(4), Some(4)));
}

#[test]
fn the_files_of_a_folded_row_are_named_and_get_the_notes_too() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    std::fs::write(at.join("IMG_1.jpg"), "no picture").unwrap();
    std::fs::write(at.join("IMG_1.CR2"), "raw file").unwrap();
    let mut h = harness(&at);
    wait_shown(&mut h, "IMG_1.jpg", true);
    h.state_mut().run(Cmd::ToggleFold.action());
    h.state_mut().run(Cmd::ShowMetadata.action());
    h.key_press(Key::Home);
    wait_shown(&mut h, "In its row", true);
    wait_shown(&mut h, "IMG_1.CR2", true);
    wait_shown(&mut h, "8 B", true);
    fill(&mut h, "Title", "Dawn");
    wait_shown(&mut h, "Changed the notes of 2 items", true);
    // The two share one notes file.
    let title = |name: &str| {
        tags::of(&at.join(name))
            .notes
            .and_then(|seen| seen.notes.title)
    };
    assert_eq!(title("IMG_1.CR2").as_deref(), Some("Dawn"));
    assert_eq!(title("IMG_1.jpg").as_deref(), Some("Dawn"));
    assert!(at.join("IMG_1.xmp").is_file());
}

/// Whether the disk of `path` keeps no tags, so that none can be given
/// to a text there.
fn h_said_no_tags(path: &Path) -> bool {
    !cfg!(any(target_os = "linux", target_os = "macos"))
        || ffss_core::tags::retag(path, &["probe".to_owned()]).is_err()
}

#[test]
fn edit_tags_gives_the_selection_a_tag_and_takes_one_off() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(at.join(name), "text").unwrap();
    }
    if h_said_no_tags(&at.join("c.txt")) {
        return;
    }
    let _ = ffss_core::tags::retag(&at.join("c.txt"), &[]);
    let mut h = harness(&at);
    wait_shown(&mut h, "c.txt", true);
    h.key_press(Key::Home);
    h.state_mut()
        .run(Cmd::Select(ffss_app::state::Select::All).action());
    h.run_steps(3);
    h.state_mut().run(Cmd::Tag.action());
    wait_shown(&mut h, "The tags of these 3 items", true);
    wait_shown(&mut h, "None", true);
    h.get_by_role_and_label(Role::TextInput, "New tag").focus();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "New tag")
        .type_text("trip, Work");
    h.run_steps(2);
    h.key_press(Key::Enter);
    let given = |name: &str| tags::of(&at.join(name)).given();
    wait_until(&mut h, "two tags on each", || {
        ["a.txt", "b.txt", "c.txt"]
            .iter()
            .all(|name| given(name) == ["trip", "Work"])
    });
    // The question stays open, and lists what they have.
    wait_shown(&mut h, "Take off trip", true);
    h.get_by_label("Take off trip").click();
    wait_until(&mut h, "one tag on each", || {
        ["a.txt", "b.txt", "c.txt"]
            .iter()
            .all(|name| given(name) == ["Work"])
    });
    wait_shown(&mut h, "Take off trip", false);
    // Undo gives it back.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().state.dialog.is_none());
    undo(&mut h);
    wait_until(&mut h, "the tag back", || {
        given("b.txt") == ["trip", "Work"]
    });
}

#[test]
fn a_folder_and_a_file_say_what_they_are_and_open_their_properties() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    std::fs::create_dir(at.join("Trip")).unwrap();
    std::fs::write(at.join("Trip/a.txt"), "a").unwrap();
    std::fs::write(at.join("Trip/b.txt"), "b").unwrap();
    std::fs::write(at.join("z.txt"), "twelve bytes").unwrap();
    let mut h = harness(&at);
    wait_shown(&mut h, "z.txt", true);
    h.state_mut().run(Cmd::ShowMetadata.action());
    // A folder: what it holds, and no notes of a photo.
    h.key_press(Key::Home);
    wait_shown(&mut h, "The folder", true);
    wait_shown(&mut h, "2 items", true);
    wait_shown(&mut h, "Who may use it", true);
    assert!(h.query_by_label_contains("This file is no photo").is_none());
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        assert!(h.query_by_role_and_label(Role::TextInput, "Tags").is_some());
    }
    // A file: its size.
    h.key_press(Key::End);
    wait_shown(&mut h, "The file", true);
    wait_shown(&mut h, "12 B (12 bytes)", true);
    // The button opens the Properties, which change them.
    h.get_by_label("Properties…").click();
    h.run_steps(3);
    for _ in 0..300 {
        if h_dialog(&h).is_some_and(|path| path.ends_with("z.txt")) {
            break;
        }
        h.run_steps(3);
    }
    assert!(h_dialog(&h).is_some_and(|path| path.ends_with("z.txt")));
}

/// The path whose Properties are open, if they are.
fn h_dialog(h: &Harness<'static, FfssApp>) -> Option<std::path::PathBuf> {
    match &h.state().state.dialog {
        Some(ffss_app::dialogs::Dialog::Properties { path, .. }) => Some(path.clone()),
        _ => None,
    }
}
