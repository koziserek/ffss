//! What a run leaves when it stops by itself, and what the next run says
//! of it, tried with real runs: the test starts itself again three times
//! as a program of its own, with a folder for settings made for it. The
//! first run panics on a thread and ends without closing, the second
//! finds what it left and closes as it should, and the third finds
//! nothing to say.

use std::path::Path;

use ffss_ui::crash::{self, Trouble};

/// Set for the programs the test starts: which step they are.
const STEP: &str = "FFSS_CRASH_TEST_STEP";
/// And the folder they keep their settings in.
const FOLDER: &str = "FFSS_CRASH_TEST_FOLDER";

#[test]
fn a_run_that_stops_by_itself_is_told_of_by_the_next() {
    let dir = tempfile::tempdir().unwrap();
    for step in ["stops", "after", "again"] {
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "inside", "--test-threads=1"])
            .env(STEP, step)
            .env(FOLDER, dir.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "{step}:\n{said}\n{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}

#[test]
#[ignore = "started by a_run_that_stops_by_itself_is_told_of_by_the_next"]
fn inside() {
    let (Some(step), Some(folder)) = (std::env::var_os(STEP), std::env::var_os(FOLDER)) else {
        return;
    };
    ffss_ui::folders::set_own(Path::new(&folder).to_owned());
    crash::install();
    let notes = crash::folder().expect("a folder for the notes");
    assert!(notes.starts_with(&folder));
    let ctx = egui::Context::default();
    match step.to_str().unwrap() {
        "stops" => {
            assert_eq!(crash::last(), None);
            assert!(crash::newest_note().is_none());
            // A thread that panics is written down, and the window goes
            // on and says so.
            let died = std::thread::Builder::new()
                .name("worker".into())
                .spawn(|| panic!("the disk is on fire. Really:"))
                .unwrap()
                .join();
            assert!(died.is_err());
            let (_, text) = crash::newest_note().expect("a note");
            assert!(text.contains("A panic on the thread `worker`"), "{text}");
            assert!(text.contains("the disk is on fire"), "{text}");
            assert!(text.contains("Graphics: not known yet"), "{text}");
            let said = crash::frame(&ctx);
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(said[0].contains("the disk is on fire. Really."), "{said:?}");
            // Each trouble is said once until it is taken.
            assert!(crash::take_trouble().is_empty());
            // The window could not go on either: that is noted too, and
            // the run ends without closing.
            crash::failed("no window today");
            let (_, text) = crash::newest_note().unwrap();
            assert!(text.contains("no window today"), "{text}");
        }
        "after" => {
            let last = crash::last().expect("the last run did not close");
            assert!(last.note.is_some(), "{last:?}");
            assert_eq!(last.what.as_deref(), Some("no window today"));
            assert!(
                last.text()
                    .contains("The app stopped by itself last time: no window today")
            );
            // It is said in the first frame, and only then.
            let said = crash::frame(&ctx);
            assert_eq!(said, [last.text()]);
            assert!(crash::frame(&ctx).is_empty());
            // What the window says for each trouble.
            for (t, words) in [
                (Trouble::OutOfMemory, "ran out of memory"),
                (Trouble::Graphics("a shader".into()), "refused something"),
                (
                    Trouble::Lost("unplugged".into()),
                    "stopped answering (unplugged)",
                ),
                (Trouble::Panic("oops".into()), "an error of its own: oops"),
            ] {
                let said = crash::say(&t);
                assert!(said.contains(words), "{said}");
                assert!(said.contains("written down in"), "{said}");
            }
            // Textures stay within what the card can, and the app's own
            // limit.
            let mut raw = egui::RawInput {
                max_texture_side: Some(16384),
                ..Default::default()
            };
            crash::limit_textures(&mut raw);
            assert_eq!(raw.max_texture_side, Some(crash::TEXTURE_SIDE));
            let mut raw = egui::RawInput::default();
            crash::limit_textures(&mut raw);
            assert_eq!(raw.max_texture_side, Some(crash::TEXTURE_SIDE));
            assert!(!crash::graphics_lost());
            assert_eq!(crash::graphics(), None);
            crash::closed();
        }
        "again" => {
            // The run before closed: there is nothing to say.
            assert_eq!(crash::last(), None);
            assert!(crash::frame(&ctx).is_empty());
            crash::closed();
        }
        other => panic!("no step {other}"),
    }
}

#[test]
fn a_run_that_was_killed_is_told_of_without_a_note() {
    let last = crash::Last {
        note: None,
        what: None,
    };
    assert!(last.text().contains("could write no note"));
    let last = crash::Last {
        note: Some("/tmp/note.txt".into()),
        what: None,
    };
    assert!(last.text().contains("Its note is /tmp/note.txt"));
}
