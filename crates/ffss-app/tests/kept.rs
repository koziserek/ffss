//! The files kept for Undo, their limits and the freeing of them, in
//! the window. A program of its own: where files are kept is set for
//! a whole program, and freeing them takes all of them away.

use std::path::Path;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;
use ffss_app::state::Action;
use ffss_core::ops::{Clash, Job};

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

/// Whether a file named `name` is anywhere under `dir`.
fn holds(dir: &Path, name: &str) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let path = entry.path();
            entry.file_name() == name || (path.is_dir() && holds(&path, name))
        })
}

#[test]
fn kept_files_are_shown_limited_and_freed() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_owned();
    let aside = at.join("aside");
    ffss_core::kept::set_root(ffss_core::kept::Root::At(aside.clone()));
    std::fs::create_dir(at.join("letters")).unwrap();
    std::fs::write(at.join("notes.txt"), "buy milk\n").unwrap();
    std::fs::write(at.join("letters/notes.txt"), "old").unwrap();
    let start = at.clone();
    let mut h = Harness::builder()
        .with_size([1280.0, 800.0])
        .build_eframe(move |cc| {
            cc.egui_ctx.set_visuals(ffss_ui::theme::dark());
            FfssApp::new(&start)
        });
    wait_for(&mut h, "notes.txt");

    // Before anything is kept, the question says so.
    h.state_mut().run(Action::AskKept);
    wait_for(&mut h, "Nothing is kept now.");
    h.get_by_label("Cancel").click();
    h.run_steps(2);

    // A copy replaces a file, which is kept.
    h.state_mut().state.start(Job::Copy {
        from: vec![at.join("notes.txt")],
        to: at.join("letters"),
        how: Clash::Replace.into(),
    });
    wait_for(&mut h, "Copied 1 item to letters");
    assert!(holds(&aside, "notes.txt"));
    h.state_mut().run(Action::AskKept);
    wait_for(&mut h, "Kept now on");
    wait_for(&mut h, ": 3 B");

    // What is no number is said, and cannot be applied.
    h.get_by_label("Percent").click();
    h.run_steps(2);
    h.get_by_label("Percent").type_text("x");
    wait_for(&mut h, "A limit is a whole number");
    h.state_mut().state.dialog = Some(ffss_app::dialogs::Dialog::Kept {
        gigabytes: "50".into(),
        percent: String::new(),
        keep: false,
        days: "30".into(),
    });
    h.run_steps(2);
    h.get_by_label("Apply").click();
    h.run_steps(3);
    let limits = h.state().state.kept_limits;
    assert_eq!((limits.gigabytes, limits.percent), (Some(50), None));
    // The same question has the history kept for the next time, and
    // says for how many days.
    h.state_mut().state.dialog = Some(ffss_app::dialogs::Dialog::Kept {
        gigabytes: "50".into(),
        percent: String::new(),
        keep: false,
        days: "7".into(),
    });
    h.run_steps(2);
    h.get_by_label("Keep the history when ffss closes").click();
    h.run_steps(2);
    h.get_by_label("Apply").click();
    wait_for(&mut h, "The history is kept when ffss closes");
    assert!(h.state().state.keep_history);
    assert_eq!(h.state().state.history_days, Some(7));
    // It is far from that, so the file stays kept.
    h.run_steps(10);
    assert!(holds(&aside, "notes.txt"));
    assert!(h.state().state.history.to_undo().is_some());

    // Freed, the change cannot be undone any more, and stays done.
    h.state_mut().run(Action::AskKept);
    wait_for(&mut h, "Free them now");
    h.get_by_label("Free them now").click();
    wait_for(&mut h, "Freed the files kept for 1 change");
    let history = &h.state().state.history;
    assert_eq!(history.to_undo(), None);
    assert!(history.steps()[1].is_freed() && history.steps()[1].is_final());
    for _ in 0..200 {
        if !holds(&aside, "notes.txt") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!holds(&aside, "notes.txt"));
    h.state_mut().run(Action::Undo);
    wait_for(&mut h, "Nothing to undo");
    assert_eq!(
        std::fs::read_to_string(at.join("letters/notes.txt")).unwrap(),
        "buy milk\n"
    );
}
