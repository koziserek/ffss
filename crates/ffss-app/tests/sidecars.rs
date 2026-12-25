//! The notes files beside photos (`ffss_core::sidecar`) in the window:
//! stars given with a key go into one and the cursor goes on, a pane
//! lists only what has some stars, and two notes files of one photo
//! that say different things are marked and brought in sync.

use std::path::Path;
use std::time::{Duration, SystemTime};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::commands::Cmd;
use ffss_app::state::{Action, Select};
use ffss_core::tags::{self, Grade};
use ffss_core::xmp::{self, Field};
use ffss_ui::keymap::Command as _;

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

/// Waits until a label that contains `text` is shown, or with `shown`
/// false until none is.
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

/// Waits until the cursor is on `path`: a file has its stars before the
/// window has heard of it and the cursor has gone on.
fn wait_cursor(h: &mut Harness<'static, FfssApp>, path: &Path) {
    for _ in 0..300 {
        h.run_steps(3);
        if h.state().state.targets == [path] {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the cursor never came to {}", path.display());
}

#[test]
fn stars_go_into_a_notes_file_and_a_pane_lists_only_what_has_them() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    for name in ["IMG_1.CR2", "IMG_2.CR2", "IMG_3.CR2"] {
        std::fs::write(at.join(name), name).unwrap();
    }
    let mut h = harness(&at);
    wait_shown(&mut h, "IMG_3.CR2", true);
    h.state_mut().run(Cmd::RateAdvance.action());
    wait_shown(&mut h, "The cursor goes to the next file", true);
    h.key_press(Key::Home);
    h.run_steps(3);
    let grade = |name: &str| tags::of(&at.join(name)).grade();
    let keys = Modifiers::COMMAND | Modifiers::ALT;
    // Three stars for the first, and the cursor is on the second.
    wait_cursor(&mut h, &at.join("IMG_1.CR2"));
    h.key_press_modifiers(keys, Key::Num3);
    wait_until(&mut h, "three stars", || {
        grade("IMG_1.CR2") == Grade::stars(3)
    });
    let seen = tags::of(&at.join("IMG_1.CR2")).notes.expect("a notes file");
    assert_eq!(seen.notes.rating, Some(3));
    assert_eq!(seen.files.len(), 1);
    wait_cursor(&mut h, &at.join("IMG_2.CR2"));
    h.key_press_modifiers(keys, Key::Num5);
    wait_until(&mut h, "five stars", || {
        grade("IMG_2.CR2") == Grade::stars(5)
    });
    wait_cursor(&mut h, &at.join("IMG_3.CR2"));
    h.key_press_modifiers(keys, Key::X);
    wait_until(&mut h, "rejected", || grade("IMG_3.CR2") == Grade::Rejected);
    assert_eq!(grade("IMG_1.CR2"), Grade::stars(3));

    // Only what has four stars or more: the second and its notes file.
    h.state_mut().run(Action::Only(Some(Select::Stars(4))));
    wait_shown(&mut h, "IMG_1.CR2", false);
    wait_shown(&mut h, "IMG_2.CR2", true);
    wait_shown(&mut h, "Stars: ★★★★ or more", true);
    wait_shown(&mut h, "not listed", true);
    h.state_mut().run(Action::Only(Some(Select::Rejected)));
    wait_shown(&mut h, "IMG_2.CR2", false);
    wait_shown(&mut h, "IMG_3.CR2", true);
    // Clear filter on the bar lists everything again.
    wait_shown(&mut h, "Stars: Rejected", true);
    h.get_by_label("Clear filter").click();
    wait_shown(&mut h, "IMG_1.CR2", true);
    h.state_mut().run(Action::Only(Some(Select::Stars(1))));
    wait_shown(&mut h, "IMG_3.CR2", false);
    h.state_mut().run(Cmd::Only(None).action());
    wait_shown(&mut h, "IMG_3.CR2", true);
}

#[test]
fn two_notes_files_that_differ_are_marked_and_brought_in_sync() {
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
    // The one changed last counts, and the row says that they differ.
    wait_shown(&mut h, "≠ ★★★★", true);
    assert_eq!(std::fs::read_to_string(&short).unwrap(), with(2));
    h.key_press(Key::Home);
    h.run_steps(3);
    h.state_mut().run(Cmd::SyncNotes.action());
    wait_shown(&mut h, "Brought the notes files of 1 item in sync", true);
    wait_shown(&mut h, "≠", false);
    let stars = |file: &Path| {
        xmp::read(&std::fs::read_to_string(file).unwrap())
            .unwrap()
            .rating
    };
    assert_eq!((stars(&short), stars(&full)), (Some(4), Some(4)));
    // Stars that are given go to both.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::Num1);
    wait_until(&mut h, "one star in both", || {
        (stars(&short), stars(&full)) == (Some(1), Some(1))
    });
}

#[test]
fn the_commands_for_notes_files_have_names_and_say_what_they_did() {
    let all = Cmd::all();
    for (cmd, id) in [
        (Cmd::RateAdvance, "stars.advance"),
        (Cmd::Only(None), "only.all"),
        (Cmd::Only(Some(Select::Rejected)), "only.rejected"),
        (Cmd::Only(Some(Select::Stars(3))), "only.stars_3"),
        (Cmd::NotesName, "notes.name"),
        (Cmd::NotesBoth, "notes.both"),
        (Cmd::SyncNotes, "notes.sync"),
    ] {
        assert!(all.contains(&cmd));
        assert_eq!(cmd.id(), id);
        assert!(!cmd.label().is_empty());
    }
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    h.state_mut().run(Cmd::SyncNotes.action());
    wait_shown(&mut h, "Nothing is selected to bring", true);
    // How new notes files are made is for the whole program, so it is
    // put back at once: the other tests make some.
    use ffss_core::sidecar::{Style, way};
    h.state_mut().run(Cmd::NotesBoth.action());
    wait_shown(&mut h, "gets notes files under both names", true);
    assert!(way().both && h.state().state.notes_way.both);
    h.state_mut().run(Cmd::NotesBoth.action());
    wait_shown(&mut h, "gets one notes file", true);
    assert!(!way().both);
    assert_eq!(way().style, Style::Short);
}
