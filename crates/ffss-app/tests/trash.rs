//! The Trash pane, driven as a person would: files go to the trash, are
//! listed there, selected, put back, and deleted from it for good.
//!
//! The trash is the one of the system, so the test runs again as a
//! program of its own whose home and data folders are folders made for
//! it: what it puts in the trash and takes out is never anybody's. The
//! test that is run is the one that starts that program; the one that
//! does the work is ignored unless it is started so.

#![cfg(all(unix, not(target_os = "macos")))]

use std::path::Path;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ffss_app::FfssApp;
use ffss_app::panes::PaneKind;
use ffss_app::state::Action;
use ffss_core::ops::Job;
use ffss_core::trashed;
use ffss_ui::shell::Ask;

/// Set for the program the test starts, which does the work.
const INSIDE: &str = "FFSS_TRASH_PANE_TEST";

#[test]
fn the_trash_pane_lists_puts_back_and_deletes_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".local/share")).unwrap();
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "inside", "--test-threads=1"])
        .env(INSIDE, dir.path())
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    if let Ok(why) = std::fs::read_to_string(dir.path().join(NOT_RUN)) {
        // Past the capture of the test's output, so that it is seen.
        use std::io::Write as _;
        let said = format!("\nThe Trash pane was not tried: {why}\n");
        std::io::stderr().write_all(said.as_bytes()).unwrap();
    }
}

/// Written by the program the test starts when it may not go on.
const NOT_RUN: &str = "not run";

/// What is in the trash that this test did not put there. A home of its
/// own moves only the trash of the home: a drive mounted elsewhere keeps
/// a trash of its own (`.Trash-1000` at its top), which is listed too,
/// and none of it may be touched.
fn not_ours(base: &Path) -> Vec<String> {
    (trashed::list().unwrap().into_iter())
        .filter(|item| !item.folder.starts_with(base))
        .map(|item| item.folder.join(&item.name).display().to_string())
        .collect()
}

fn shown(h: &Harness<'static, FfssApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Draws until `text` is shown: the trash is read in the background.
fn wait_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..500 {
        h.run_steps(3);
        if shown(h, text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{text:?} was never shown");
}

/// Draws until `done`: a task on files runs in the background.
fn wait_until(h: &mut Harness<'static, FfssApp>, what: &str, done: impl Fn() -> bool) {
    for _ in 0..500 {
        h.run_steps(3);
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what} never happened");
}

/// The button of the trash pane called `label`: the bar's comes first,
/// before the one in a row's menu.
fn button<'a>(h: &'a Harness<'static, FfssApp>, label: &'a str) -> egui_kittest::Node<'a> {
    (h.query_all_by_label(label))
        .next()
        .unwrap_or_else(|| panic!("no {label:?}"))
}

#[test]
#[ignore = "started by the_trash_pane_lists_puts_back_and_deletes_for_good"]
fn inside() {
    let Some(base) = std::env::var_os(INSIDE) else {
        return;
    };
    let base = Path::new(&base);
    // The test deletes from the trash and empties it: with anything in it
    // already, from another drive, it does not start.
    let others = not_ours(base);
    if !others.is_empty() {
        let why = format!(
            "a trash on another drive holds {} (and {} more), which this test must not delete",
            others[0],
            others.len() - 1
        );
        std::fs::write(base.join(NOT_RUN), why).unwrap();
        return;
    }
    let work = base.join("work");
    std::fs::create_dir_all(&work).unwrap();
    for name in ["apple.txt", "pear.txt", "plum.txt"] {
        std::fs::write(work.join(name), name).unwrap();
    }

    let mut h = Harness::builder().with_size([1280.0, 800.0]).build_eframe({
        let work = work.clone();
        move |cc| {
            cc.egui_ctx.set_visuals(ffss_ui::theme::dark());
            FfssApp::new(&work)
        }
    });
    h.run_steps(3);
    let kind = PaneKind::Trash;
    h.state_mut()
        .run(Action::Shell(Ask::AddPane { kind, into: None }));
    wait_for(&mut h, "The trash is empty.");
    assert!(
        button(&h, "Empty the trash…")
            .accesskit_node()
            .is_disabled()
    );

    // Three files go to the trash, and are listed there with where they
    // were.
    let names = ["apple.txt", "pear.txt", "plum.txt"].map(|n| work.join(n));
    h.state_mut().run(Action::Start(Job::Trash(names.to_vec())));
    wait_until(&mut h, "the trashing", || names.iter().all(|p| !p.exists()));
    wait_for(&mut h, "3 items. Click one to select it.");
    assert!(shown(&h, &format!("from {}", work.display())));
    assert!(button(&h, "Put back").accesskit_node().is_disabled());

    // One is selected, and put back with the button of the bar.
    h.get_by_label("apple.txt").click();
    h.run_steps(3);
    assert!(shown(&h, "1 of 3 selected"));
    // A second click takes it out of the selection again.
    h.get_by_label("apple.txt").click();
    h.run_steps(3);
    assert!(shown(&h, "3 items."));
    h.get_by_label("apple.txt").click();
    h.run_steps(3);
    button(&h, "Put back").click();
    wait_until(&mut h, "apple.txt back", || work.join("apple.txt").exists());
    wait_for(&mut h, "2 items.");

    // Another is put back from its own menu.
    h.get_by_label("pear.txt").click_secondary();
    h.run_steps(3);
    (h.query_all_by_label("Put back")).last().unwrap().click();
    wait_until(&mut h, "pear.txt back", || work.join("pear.txt").exists());
    wait_for(&mut h, "1 item. Click one to select it.");

    // Its menu also shows the folder it was in.
    h.get_by_label("plum.txt").click_secondary();
    h.run_steps(3);
    h.get_by_label("Show the folder it was in").click();
    h.run_steps(3);
    assert_eq!(h.state().state.active_dir.as_deref(), Some(work.as_path()));
    // The Files pane came to the front; the Trash pane's tab brings it
    // back.
    h.get_by_label_contains("🗑 Trash").click();
    h.run_steps(3);

    // Deleting it for good asks first.
    h.get_by_label("plum.txt").click_secondary();
    h.run_steps(3);
    (h.query_all_by_label("Delete for good…"))
        .last()
        .unwrap()
        .click();
    wait_for(&mut h, "Delete this from the trash, for good?");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(shown(&h, "1 item."));
    h.get_by_label("plum.txt").click();
    h.run_steps(3);
    button(&h, "Delete for good…").click();
    wait_for(&mut h, "Delete this from the trash, for good?");
    h.get_by_label("Delete").click();
    wait_for(&mut h, "The trash is empty.");
    assert!(!work.join("plum.txt").exists());

    // Emptying the whole trash asks too. It empties every trash, so
    // nothing else may have come into one since the start.
    assert_eq!(not_ours(base), Vec::<String>::new());
    let again = [work.join("apple.txt"), work.join("pear.txt")];
    h.state_mut().run(Action::Start(Job::Trash(again.to_vec())));
    wait_for(&mut h, "2 items.");
    button(&h, "Empty the trash…").click();
    wait_for(&mut h, "Delete everything in the trash, for good?");
    (h.query_all_by_label("Empty the trash"))
        .last()
        .unwrap()
        .click();
    wait_for(&mut h, "The trash is empty.");
    assert!(again.iter().all(|p| !p.exists()));
}
