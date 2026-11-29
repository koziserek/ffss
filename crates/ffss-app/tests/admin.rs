//! The second ffss that does one job as the administrator, started as
//! the user it is: the tests have no one to ask for a password. What is
//! tried is the way a job goes to it and comes back.

use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use ffss_core::admin::{self, How};
use ffss_core::ops::{Clash, Job, Progress};

/// The program the tests of this crate are built beside.
fn ffss() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_ffss-app"))
}

#[test]
fn a_job_is_done_by_a_second_ffss_that_says_how_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    // A name with what a command line could trip over.
    let name = match cfg!(windows) {
        // Windows keeps the quote out of a name.
        true => "it's a note & more.txt",
        false => "it's a \"note\" & more.txt",
    };
    std::fs::write(at.join(name), "hello").unwrap();
    std::fs::create_dir(at.join("to")).unwrap();
    let job = Job::Copy {
        from: vec![at.join(name)],
        to: at.join("to"),
        how: Clash::Skip.into(),
    };
    let progress = Progress::default();
    let out = admin::run_with(How::Plain, ffss(), &job, &progress);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.made, [at.join("to").join(name)]);
    assert_eq!(std::fs::read_to_string(&out.made[0]).unwrap(), "hello");
    assert_eq!(out.summary(&job), "Copied 1 item to to");
    // It can be undone as any copy can.
    assert_eq!(out.undo, Some(Job::Trash(out.made.clone())));
    // How far it came arrived too.
    assert_eq!(progress.items_total.load(Relaxed), 1);
}

#[test]
fn what_went_wrong_for_the_second_ffss_comes_back_as_it_said_it() {
    let dir = tempfile::tempdir().unwrap();
    let job = Job::Delete(vec![dir.path().join("gone")]);
    let out = admin::run_with(How::Plain, ffss(), &job, &Progress::default());
    assert_eq!(out.done, 0);
    assert!(
        out.errors[0].starts_with("Could not delete gone: "),
        "{out:?}"
    );
    // The trash is each user's own, so that is refused before it starts.
    let trash = Job::Trash(vec![dir.path().join("gone")]);
    let out = admin::run_with(How::Plain, ffss(), &trash, &Progress::default());
    assert!(
        out.errors[0].contains("The trash is each user's own"),
        "{out:?}"
    );
}

#[test]
fn a_job_that_does_not_arrive_whole_changes_nothing() {
    let said = std::process::Command::new(ffss())
        .args([admin::FLAG, "not a job"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&said.stdout);
    assert!(said.starts_with("o {"), "{said}");
    assert!(said.contains("did not arrive whole"), "{said}");
}
