//! The kept files where a run of the app has them: in the folder of
//! the user's data, and at the top of another disk. One test, in a
//! program of its own, since where files are kept is set for a whole
//! program.

use std::fs;
use std::path::{Path, PathBuf};

use ffss_core::history::History;
use ffss_core::journal;
use ffss_core::kept::{self, Root};
use ffss_core::ops::{Clash, Job, Progress, run};

fn text(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

/// Copies a file over another in `at`, undoes it, and gives the place
/// the copy was kept at, if the copy could be undone.
fn replace_and_undo(at: &Path) -> Option<PathBuf> {
    fs::create_dir_all(at.join("to")).unwrap();
    fs::write(at.join("a.txt"), "new").unwrap();
    fs::write(at.join("to/a.txt"), "old").unwrap();
    let out = run(
        &Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            how: Clash::Replace.into(),
        },
        &Progress::default(),
    );
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(at.join("to/a.txt")), "new");
    let undo = out.undo?;
    let Job::Restore(back) = &undo else {
        panic!("a job that puts things back: {undo:?}");
    };
    let aside = back[0].1.clone();
    let out = run(&undo, &Progress::default());
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(at.join("to/a.txt")), "old");
    assert_eq!(text(&aside), "new");
    Some(aside)
}

/// A folder on another disk than `beside` that can be written to, if
/// this machine has one: the memory disk of Linux.
fn on_another_disk(beside: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let shm = Path::new("/dev/shm");
        let other = fs::metadata(shm).ok()?.dev() != fs::metadata(beside).ok()?.dev();
        let dir = shm.join(format!("ffss-kept-live-{}", std::process::id()));
        (other && fs::create_dir(&dir).is_ok()).then_some(dir)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = beside;
        None
    }
}

#[test]
fn files_are_kept_for_this_run_and_those_of_a_run_that_is_over_are_taken_away() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    // The folder of the user's data, for this program only.
    // SAFETY: this is the only test of this program, and nothing else
    // runs yet.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", at.join("data"));
        std::env::set_var("HOME", at.join("home"));
        std::env::set_var("LOCALAPPDATA", at.join("data"));
    }
    let home = if cfg!(target_os = "macos") {
        at.join("home/Library/Application Support/ffss/kept")
    } else {
        at.join("data/ffss/kept")
    };

    // Until it is said, nothing is kept, and a replaced file is gone.
    assert_eq!(replace_and_undo(&at.join("early")), None);
    assert!(!home.exists());

    kept::set_root(Root::Auto);
    // What a run that is over left behind: its files here and on
    // another disk, and a line that names a folder that is not its own.
    fs::create_dir_all(home.join("77-abc")).unwrap();
    fs::write(home.join("77-abc/old.txt"), "left behind").unwrap();
    fs::create_dir_all(at.join("usb/.ffss-kept-1/77-abc/5")).unwrap();
    fs::create_dir_all(at.join("precious")).unwrap();
    fs::write(at.join("precious/thesis.txt"), "years of work").unwrap();
    fs::write(home.join("77-abc.lock"), "").unwrap();
    let lines = [
        home.join("77-abc"),
        at.join("usb/.ffss-kept-1/77-abc"),
        at.join("precious"),
    ];
    let list: String = (lines.iter())
        .map(|line| format!("{}\n", line.display()))
        .collect();
    fs::write(home.join("77-abc.dirs"), list).unwrap();

    // On the disk of the data, the kept files are in the data.
    let aside = replace_and_undo(&at.join("work")).expect("an undo");
    assert!(aside.starts_with(&home), "{aside:?}");

    // On another disk, they are at the top of that disk.
    let far = on_another_disk(at);
    let far_kept = far.as_deref().map(|far| {
        let aside = replace_and_undo(far).expect("an undo on another disk");
        assert!(!aside.starts_with(&home), "{aside:?}");
        let all = far.parent().unwrap().join(
            aside
                .strip_prefix(far.parent().unwrap())
                .unwrap()
                .iter()
                .next()
                .unwrap(),
        );
        assert!(
            all.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(".ffss-kept-"),
            "{aside:?}"
        );
        all
    });

    // Another run that is over, whose files a kept history still needs.
    fs::create_dir_all(home.join("88-def/3")).unwrap();
    fs::write(home.join("88-def/3/doc.txt"), "replaced last week").unwrap();
    fs::write(home.join("88-def.lock"), "").unwrap();
    let line = format!("{}\n", home.join("88-def").display());
    fs::write(home.join("88-def.dirs"), line).unwrap();
    kept::spare(&["88-def".to_owned()]);

    kept::sweep();
    // The run that is over has nothing left, on either disk.
    assert!(!home.join("77-abc").exists());
    assert!(!home.join("77-abc.lock").exists());
    assert!(!home.join("77-abc.dirs").exists());
    assert!(!at.join("usb/.ffss-kept-1").exists());
    // What its list named that was never its own is untouched.
    assert_eq!(text(at.join("precious/thesis.txt")), "years of work");
    // And what this run keeps is still there.
    assert_eq!(text(&aside), "new");

    // The run that a history needs was spared, and this run goes on
    // using its files. A name that leads elsewhere, and a run with
    // nothing left, are not taken on.
    let old = home.join("88-def/3/doc.txt");
    assert_eq!(text(&old), "replaced last week");
    let asked = ["88-def", "../precious", "99-none"].map(str::to_owned);
    kept::adopt(&asked);
    assert!(kept::runs().contains(&asked[0]));
    assert!(!kept::runs().contains(&asked[1]) && !kept::runs().contains(&asked[2]));
    assert_eq!(kept::slot_of(&old), Some(home.join("88-def/3")));
    let counted = kept::usage();
    let of_old = counted.iter().find(|u| u.folder == home.join("88-def"));
    assert_eq!(of_old.map(|u| u.bytes), Some(18));

    // A history that needs that file is written with the runs it
    // needs, and read again.
    let mut history = History::new();
    let back = Job::Restore(vec![(old.clone(), at.join("doc.txt"))]);
    history.record("Copy doc.txt".to_owned(), Some(back));
    journal::save(&history, journal::turn());
    let spared = text(home.join("spared"));
    assert!(spared.lines().any(|run| run == "88-def"), "{spared}");
    assert_eq!(spared.lines().count(), 2, "{spared}");
    let read = journal::load(Some(30)).expect("the history");
    assert_eq!(read.steps().len(), 2);
    assert_eq!(read.steps()[1].title, "Copy doc.txt");
    assert!(old.exists());
    // Read with no days allowed, the step is too old: it is forgotten
    // and the file kept for it goes.
    let read = journal::load(Some(0)).expect("the history");
    assert_eq!(read.steps().len(), 1);
    assert!(!old.exists());
    // Once the history is not kept any more, the next sweep takes the
    // old run away.
    journal::forget(journal::turn());
    assert!(!home.join("history.json").exists());
    assert!(!home.join("spared").exists());
    assert!(journal::load(None).is_none());
    kept::sweep();
    assert!(!home.join("88-def").exists());
    assert!(!home.join("88-def.lock").exists());
    assert_eq!(text(&aside), "new");

    // Nothing of this test stays on the other disk.
    if let (Some(far), Some(all)) = (far, far_kept) {
        fs::remove_dir_all(far).unwrap();
        fs::remove_dir_all(all).unwrap();
    }
}
