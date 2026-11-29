//! Jobs on the trash of the system, tried for real, in a trash made for
//! the test: files go into it and are taken out by the job that undoes
//! that, the ones that cannot go or come back are named, and what is put
//! back twice or over a file goes only once or not at all.
//!
//! The test runs again as a program of its own whose home and data
//! folders are folders made for it, so the trash is never anybody's. The
//! test that is run is the one that starts that program; the one that
//! does the work is ignored unless it is started so.

#![cfg(all(unix, not(target_os = "macos")))]

use std::path::Path;

use ffss_core::ops::{self, Job, Outcome, Progress};
use ffss_core::trashed;

/// Set for the program the test starts, which does the work.
const INSIDE: &str = "FFSS_TRASH_JOBS_TEST";

#[test]
fn jobs_on_a_trash_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("home/.local/share");
    std::fs::create_dir_all(&data).unwrap();
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "inside", "--test-threads=1"])
        .env(INSIDE, dir.path())
        .env("HOME", dir.path().join("home"))
        .env("XDG_DATA_HOME", &data)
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
        let said = format!("\nThe jobs on the trash were not tried: {why}\n");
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
    (listed().into_iter())
        .filter(|item| !item.folder.starts_with(base))
        .map(|item| item.folder.join(&item.name).display().to_string())
        .collect()
}

fn done(job: &Job) -> Outcome {
    ops::run(job, &Progress::default())
}

fn listed() -> Vec<trashed::Item> {
    trashed::list().unwrap()
}

#[test]
#[ignore = "started by jobs_on_a_trash_of_its_own"]
fn inside() {
    let Some(base) = std::env::var_os(INSIDE) else {
        return;
    };
    let base = Path::new(&base);
    // The test empties the trash: with anything in it already, from
    // another drive, it does not start.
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
    let a = work.join("a.txt");
    let b = work.join("b.txt");
    let gone = work.join("never was.txt");
    assert!(listed().is_empty());

    // One that is not there is named, and the others still go.
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();
    let job = Job::Trash(vec![a.clone(), gone.clone(), b.clone()]);
    let out = done(&job);
    assert_eq!(out.done, 2, "{out:?}");
    assert_eq!(
        out.errors,
        ["Could not move never was.txt to the trash: it is not there any more"]
    );
    assert!(!a.exists() && !b.exists());
    assert_eq!(listed().len(), 2);

    // The job that undoes it takes them out again. One that was never
    // in the trash is named, and the others still come out.
    let undo = out.undo.clone().expect("a trash is undone");
    assert_eq!(undo, Job::Untrash(vec![a.clone(), b.clone()]));
    let out = done(&Job::Untrash(vec![a.clone(), gone.clone(), b.clone()]));
    assert_eq!(out.done, 2, "{out:?}");
    assert_eq!(
        out.errors,
        ["never was.txt is not in the trash any more"],
        "{out:?}"
    );
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
    assert!(listed().is_empty());
    // And taking them out is undone by the trash again.
    assert_eq!(out.undo, Some(Job::Trash(vec![a.clone(), b.clone()])));

    // A file made where one was trashed keeps it in the trash.
    let out = done(&Job::Trash(vec![a.clone()]));
    assert!(out.is_clean(), "{out:?}");
    std::fs::write(&a, "new").unwrap();
    let out = done(&out.undo.unwrap());
    assert_eq!(out.done, 0);
    assert_eq!(
        out.errors,
        ["a.txt is there again, so it was left in the trash"]
    );
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
    // Nothing found, nothing undone.
    assert_eq!(out.undo, None);

    // Two in the trash that were the same file: only one goes back, and
    // the other finds it there.
    std::fs::remove_file(&a).unwrap();
    let mut items = listed();
    assert_eq!(items.len(), 1);
    std::fs::write(&a, "second").unwrap();
    assert!(done(&Job::Trash(vec![a.clone()])).is_clean());
    items = listed();
    assert_eq!(items.len(), 2);
    let job = Job::PutBack(items.clone());
    let out = done(&job);
    assert_eq!(out.done, 1, "{out:?}");
    assert_eq!(
        out.errors,
        ["a.txt is there again, so it was left in the trash"]
    );
    // The one put there last comes first, and so goes back.
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "second");
    assert_eq!(out.undo, Some(Job::Trash(vec![a.clone()])));

    // What is not in the trash any more is not deleted from it.
    let left = listed();
    assert_eq!(left.len(), 1);
    let job = Job::Purge(left.clone());
    let out = done(&job);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.summary(&job), "Deleted 1 item from the trash");
    let out = done(&Job::Purge(left));
    assert_eq!(out.done, 0);
    assert_eq!(out.errors.len(), 1, "{out:?}");
    assert!(out.errors[0].starts_with("Could not delete a.txt from the trash"));

    // Emptying takes everything, a folder with what is in it too.
    let folder = work.join("folder");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("inside.txt"), "").unwrap();
    assert!(done(&Job::Trash(vec![a.clone(), b.clone(), folder.clone()])).is_clean());
    assert_eq!(listed().len(), 3);
    // It empties every trash, so nothing else may have come into one.
    assert_eq!(not_ours(base), Vec::<String>::new());
    let out = done(&Job::EmptyTrash);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.summary(&Job::EmptyTrash), "Emptied the trash");
    assert!(listed().is_empty());
    assert!(!a.exists() && !b.exists() && !folder.exists());

    // An empty trash is emptied with nothing to say.
    assert!(done(&Job::EmptyTrash).is_clean());
}
