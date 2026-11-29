//! The trash of the system, tried for real: a file goes into it, is
//! listed, is put back, goes again and is deleted from it.
//!
//! It is not run unless `FFSS_TRASH=1` is set, since it uses the trash
//! of whoever runs it. What it puts there it takes out again.
//!
//! ```sh
//! FFSS_TRASH=1 cargo test -p ffss-core --test trash_live
//! ```

use ffss_core::ops::{self, Job, Outcome, Progress};
use ffss_core::trashed;

fn done(job: Job) -> Outcome {
    ops::run(&job, &Progress::default())
}

#[test]
fn a_file_goes_to_the_trash_is_listed_and_is_put_back_or_deleted() {
    if std::env::var_os("FFSS_TRASH").is_none() || !trashed::READABLE {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ffss trash test.txt");
    std::fs::write(&path, "kept").unwrap();
    let out = done(Job::Trash(vec![path.clone()]));
    assert!(out.is_clean(), "{out:?}");
    assert!(!path.exists());

    let listed = || -> Vec<trashed::Item> {
        let all = trashed::list().unwrap();
        all.into_iter().filter(|item| item.was() == path).collect()
    };
    let found = listed();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].shown(), "ffss trash test.txt");
    assert_eq!(found[0].folder, dir.path());
    // It says when it went: within the last minute.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!((now - found[0].when).abs() < 60, "{} {now}", found[0].when);

    // While something is where it was, it stays in the trash.
    std::fs::write(&path, "new").unwrap();
    let out = done(Job::PutBack(found.clone()));
    assert_eq!(
        out.errors,
        ["ffss trash test.txt is there again, so it was left in the trash"]
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
    std::fs::remove_file(&path).unwrap();

    let job = Job::PutBack(found);
    let out = done(job.clone());
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.summary(&job), "Took 1 item out of the trash");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
    assert!(listed().is_empty());

    // Putting it back is undone by the trash, and from there it is
    // deleted for good.
    let out = done(out.undo.expect("an undo"));
    assert!(out.is_clean(), "{out:?}");
    let job = Job::Purge(listed());
    let out = done(job.clone());
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.summary(&job), "Deleted 1 item from the trash");
    assert!(listed().is_empty() && !path.exists());
}

/// Emptying takes everything, so it is asked for by a word of its own.
#[test]
fn the_trash_is_emptied() {
    if std::env::var_os("FFSS_TRASH").is_none_or(|v| v != "empty") || !trashed::READABLE {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ffss trash test.txt");
    std::fs::write(&path, "").unwrap();
    assert!(done(Job::Trash(vec![path])).is_clean());
    assert!(!trashed::list().unwrap().is_empty());
    let out = done(Job::EmptyTrash);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.summary(&Job::EmptyTrash), "Emptied the trash");
    assert!(trashed::list().unwrap().is_empty());
}
