//! A WebDAV server, tried on the test server of [`super::server`].

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use super::super::{Answers, Ask, Need, connect, typed};
use super::server::serve;
use crate::ops::{self, Clash, Job, Outcome, Progress};

fn done(job: Job) -> Outcome {
    ops::run(&job, &Progress::default())
}

fn text(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let listing = crate::list::read(dir).unwrap();
    let mut names: Vec<_> = listing.entries.iter().map(|e| e.name.clone()).collect();
    names.sort();
    names
}

/// A folder served over WebDAV, with a few things in it, and a folder of
/// the disk beside it.
fn served(password: Option<&str>) -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let kept = tempfile::tempdir().unwrap();
    let root = kept.path().join("served");
    let disk = kept.path().join("disk");
    fs::create_dir_all(root.join("docs/deep")).unwrap();
    fs::create_dir_all(&disk).unwrap();
    fs::write(root.join("a b.txt"), "alpha").unwrap();
    fs::write(root.join("docs/deep/c.txt"), "gamma").unwrap();
    fs::write(disk.join("local.txt"), "from here").unwrap();
    let port = serve(&root, password);
    let user = password.map_or(String::new(), |_| "anna@".to_owned());
    let far = typed(&format!("dav://{user}127.0.0.1:{port}/")).unwrap();
    (kept, root, disk, far)
}

#[test]
fn a_typed_web_address_is_a_webdav_server() {
    let far = typed("https://anna@cloud.example.com/remote.php/dav/files/anna/").unwrap();
    assert_eq!(
        far,
        Path::new("davs://anna@cloud.example.com/remote.php/dav/files/anna")
    );
    assert!(typed("webdav://nas/share").is_some());
}

#[test]
fn files_on_a_webdav_server_are_listed_copied_renamed_and_deleted() {
    let (_kept, root, disk, far) = served(None);
    assert_eq!(names(&far), ["a b.txt", "docs"]);
    let listing = crate::list::read(&far).unwrap();
    let a = listing
        .entries
        .iter()
        .find(|e| e.name == "a b.txt")
        .unwrap();
    assert_eq!(a.size, Some(5));
    assert!(a.modified.is_some());
    assert_eq!(names(&far.join("docs").join("deep")), ["c.txt"]);
    let said = crate::list::read(&far.join("gone")).unwrap_err();
    assert!(said.contains("is not there any more"), "{said}");

    // To the server and back, a folder with all that is in it.
    let copy = |from: &[PathBuf], to: &Path| Job::Copy {
        from: from.to_vec(),
        to: to.to_owned(),
        how: Clash::Skip.into(),
    };
    let out = done(copy(&[disk.join("local.txt")], &far.join("docs")));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(root.join("docs/local.txt")), "from here");
    let out = done(copy(&[far.join("docs"), far.join("a b.txt")], &disk));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(disk.join("docs/deep/c.txt")), "gamma");
    assert_eq!(text(disk.join("a b.txt")), "alpha");
    // What is written is not left on this machine either.
    let spooled = fs::read_dir(std::env::temp_dir()).unwrap().flatten();
    let mine = format!("ffss-put-{}-", std::process::id());
    let left: Vec<_> = spooled
        .filter(|e| e.file_name().to_string_lossy().starts_with(&mine))
        .collect();
    assert!(left.is_empty(), "{left:?}");

    // Replaced, after the question that the app asks.
    fs::write(disk.join("a b.txt"), "newer").unwrap();
    let out = done(Job::Copy {
        from: vec![disk.join("a b.txt")],
        to: far.clone(),
        how: Clash::Replace.into(),
    });
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(root.join("a b.txt")), "newer");

    let out = done(Job::Rename {
        path: far.join("a b.txt"),
        name: "z.txt".into(),
    });
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(root.join("z.txt")), "newer");
    let out = done(Job::Rename {
        path: far.join("z.txt"),
        name: "docs".into(),
    });
    assert!(out.errors[0].contains("docs is already there"), "{out:?}");
    let out = done(Job::NewFolder {
        dir: far.clone(),
        name: "new".into(),
    });
    assert!(out.is_clean(), "{out:?}");
    assert!(root.join("new").is_dir());
    let out = done(Job::Delete(vec![far.join("docs"), far.join("z.txt")]));
    assert!(out.is_clean(), "{out:?}");
    assert!(!root.join("docs").exists() && !root.join("z.txt").exists());
    assert_eq!(names(&far), ["new"]);
}

#[test]
fn a_webdav_server_with_a_name_asks_for_the_password() {
    let (_kept, _root, _disk, far) = served(Some("sesame"));
    let (server, _) = super::super::at(&far).unwrap();
    let ask = |wrong| {
        Need::Ask(Ask::Password {
            user: "anna".into(),
            wrong,
        })
    };
    assert_eq!(connect(&server, &Answers::default()), Err(ask(false)));
    let with = |password: &str| Answers {
        password: Some(password.into()),
        ..Default::default()
    };
    assert_eq!(connect(&server, &with("wrong")), Err(ask(true)));
    assert_eq!(connect(&server, &with("sesame")), Ok(()));
    assert_eq!(names(&far), ["a b.txt", "docs"]);
}

#[test]
fn a_webdav_server_without_a_name_says_to_give_one_when_it_wants_one() {
    let (_kept, _root, _disk, far) = served(Some("sesame"));
    let far = PathBuf::from(far.to_string_lossy().replace("anna@", ""));
    let (server, _) = super::super::at(&far).unwrap();
    let Err(Need::Failed(why)) = connect(&server, &Answers::default()) else {
        panic!("signed in without a name");
    };
    assert!(why.contains("dav://name@127.0.0.1"), "{why}");
}

#[test]
fn a_copy_from_a_server_that_went_silent_is_stopped() {
    let (_kept, root, disk, far) = served(None);
    fs::write(root.join("stalls.bin"), vec![1; 600_000]).unwrap();
    let job = Job::Copy {
        from: vec![far.join("stalls.bin")],
        to: disk.clone(),
        how: Clash::Skip.into(),
    };
    let progress = Progress::default();
    std::thread::scope(|scope| {
        let copy = scope.spawn(|| ops::run(&job, &progress));
        while progress.bytes.load(Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        progress.stop.store(true, Relaxed);
        let asked = Instant::now();
        let out = copy.join().unwrap();
        assert!(asked.elapsed() < Duration::from_secs(10));
        assert!(out.stopped && out.errors.is_empty(), "{out:?}");
    });
    // Nothing is left of what came.
    assert_eq!(names(&disk), ["local.txt"]);
}
