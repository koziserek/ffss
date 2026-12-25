//! Servers as folders, tried on a folder of this machine that stands in
//! for one.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::*;
use crate::ops::{self, Clash, Job, Outcome, Progress};

/// A folder that is served as the server `name`, with a few things in
/// it, and a folder of the disk beside it.
struct Fixture {
    _kept: tempfile::TempDir,
    name: &'static str,
    /// The folder on the disk that the server shows.
    served: PathBuf,
    /// A folder on the disk, as any other.
    disk: PathBuf,
    /// The path that names the server.
    far: PathBuf,
}

fn fixture(name: &'static str) -> Fixture {
    let kept = tempfile::tempdir().unwrap();
    let served = kept.path().join("served");
    let disk = kept.path().join("disk");
    fs::create_dir_all(served.join("docs/deep")).unwrap();
    fs::create_dir_all(served.join("home")).unwrap();
    fs::create_dir_all(&disk).unwrap();
    fs::write(served.join("a.txt"), "alpha").unwrap();
    fs::write(served.join("docs/b.txt"), "beta").unwrap();
    fs::write(served.join("docs/deep/c.txt"), "gamma").unwrap();
    fs::write(disk.join("local.txt"), "from here").unwrap();
    let server = serve_folder(name, &served, None);
    Fixture {
        _kept: kept,
        name,
        served,
        disk,
        far: server.path("/"),
    }
}

fn done(job: Job) -> Outcome {
    ops::run(&job, &Progress::default())
}

fn text(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

fn copy(from: &[PathBuf], to: &Path, clash: Clash) -> Job {
    Job::Copy {
        from: from.to_vec(),
        to: to.to_owned(),
        how: clash.into(),
    }
}

#[test]
fn a_path_names_a_server_and_a_place_on_it() {
    let (server, inner) = at(Path::new("sftp://anna@nas.local:2222/srv/photos")).unwrap();
    assert_eq!(server.scheme, Scheme::Sftp);
    assert_eq!(server.user.as_deref(), Some("anna"));
    assert_eq!(
        (server.host.as_str(), server.port),
        ("nas.local", Some(2222))
    );
    assert_eq!(inner, "/srv/photos");
    assert_eq!(server.name(), "anna@nas.local:2222");
    // The path is written back as it was read.
    assert_eq!(
        server.path(&inner),
        Path::new("sftp://anna@nas.local:2222/srv/photos")
    );
    // The server alone is its root, and a path goes up like any other.
    let root = Path::new("sftp://nas");
    assert_eq!(at(root).unwrap().1, "/");
    assert_eq!(at(&root.join("a").join("b")).unwrap().1, "/a/b");
    assert_eq!(root.join("a").join("b").parent(), Some(&*root.join("a")));
    assert_eq!(at(Path::new("sftp://nas/a/../b/./c")).unwrap().1, "/b/c");
    let v6 = at(Path::new("sftp://[::1]:22/x")).unwrap().0;
    assert_eq!((v6.host.as_str(), v6.port), ("::1", Some(22)));
    assert_eq!(v6.name(), "[::1]:22");
    // Paths of this machine, and what only looks like a server.
    for not in [
        "/home/anna",
        "sftp:",
        "sftp://",
        "docs/sftp:/x",
        "http://x/y",
    ] {
        assert_eq!(at(Path::new(not)), None, "{not}");
    }
    assert!(!is_inside(Path::new("test://nobody-serves-this/x")));
}

#[test]
fn a_typed_text_names_a_server() {
    let typed = |text: &str| typed(text).map(|p| p.to_string_lossy().into_owned());
    // The server alone is where the user starts on it.
    assert_eq!(typed("sftp://nas").as_deref(), Some("sftp://nas/~"));
    assert_eq!(
        typed(" ssh://anna@nas/ ").as_deref(),
        Some("sftp://anna@nas")
    );
    assert_eq!(
        typed("sftp://nas/srv/photos/").as_deref(),
        Some("sftp://nas/srv/photos")
    );
    assert_eq!(typed("/home/anna"), None);
    assert_eq!(typed("sftp://"), None);
}

#[test]
fn a_folder_on_a_server_is_listed_like_one_on_the_disk() {
    let f = fixture("listed");
    let listing = crate::list::read(&f.far).unwrap();
    assert!(listing.complete);
    let mut names: Vec<_> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["a.txt", "docs", "home"]);
    let a = listing.entries.iter().find(|e| e.name == "a.txt").unwrap();
    assert_eq!((a.kind, a.size), (Kind::File, Some(5)));
    assert!(a.modified.is_some());
    assert_eq!(a.path_in(&f.far), f.far.join("a.txt"));
    let docs = listing.entries.iter().find(|e| e.name == "docs").unwrap();
    assert_eq!((docs.kind, docs.size), (Kind::Folder, None));
    // A folder in it, by the path that an entry gives.
    let deeper = crate::list::read(&docs.path_in(&f.far).join("deep")).unwrap();
    assert_eq!(deeper.entries[0].name, "c.txt");
    // `~` is where the user starts there.
    fs::write(f.served.join("home/mine.txt"), "").unwrap();
    let home = crate::list::read(&f.far.join("~")).unwrap();
    assert_eq!(home.entries[0].name, "mine.txt");
    assert_eq!(home.dir, f.far.join("~"));
    // What is not there says so, and a file is not a folder.
    let said = crate::list::read(&f.far.join("gone")).unwrap_err();
    assert!(said.contains("is not there any more"), "{said}");
    assert!(crate::list::read(&f.far.join("a.txt")).is_err());
}

#[cfg(unix)]
#[test]
fn a_link_on_a_server_is_listed_as_what_it_leads_to() {
    let f = fixture("links");
    std::os::unix::fs::symlink("docs", f.served.join("to-docs")).unwrap();
    std::os::unix::fs::symlink("gone", f.served.join("broken")).unwrap();
    let listing = crate::list::read(&f.far).unwrap();
    let find = |name: &str| listing.entries.iter().find(|e| e.name == name).unwrap();
    assert_eq!(
        (find("to-docs").kind, find("to-docs").link),
        (Kind::Folder, true)
    );
    assert_eq!(
        (find("broken").kind, find("broken").link),
        (Kind::Other, true)
    );
    // Copied to the disk, a link stays a link to the same place.
    let out = done(copy(&[f.far.join("to-docs")], &f.disk, Clash::Skip));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(
        fs::read_link(f.disk.join("to-docs")).unwrap(),
        Path::new("docs")
    );
}

#[test]
fn files_are_copied_to_a_server_from_one_and_between_two() {
    let f = fixture("copied");
    let g = fixture("copied-too");
    // To the server.
    let out = done(copy(
        &[f.disk.join("local.txt")],
        &f.far.join("docs"),
        Clash::Skip,
    ));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.made, [f.far.join("docs").join("local.txt")]);
    assert_eq!(text(f.served.join("docs/local.txt")), "from here");
    // From it: a folder with all that is in it.
    let progress = Progress::default();
    let job = copy(
        &[f.far.join("docs"), f.far.join("a.txt")],
        &f.disk,
        Clash::Skip,
    );
    let out = ops::run(&job, &progress);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.done, 2);
    assert_eq!(text(f.disk.join("docs/deep/c.txt")), "gamma");
    assert_eq!(text(f.disk.join("a.txt")), "alpha");
    // Every byte was counted, and said to be there to count.
    assert_eq!(progress.bytes.load(Relaxed), 4 + 5 + 9 + 5);
    assert_eq!(progress.part(), 1.0);
    // From one server to another.
    let out = done(copy(
        &[f.far.join("docs")],
        &g.far.join("home"),
        Clash::Skip,
    ));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(g.served.join("home/docs/deep/c.txt")), "gamma");
    // A copy is as old as the file it was made from.
    let old = fs::metadata(f.served.join("a.txt"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(jobs::modified(&f.disk.join("a.txt")), Some(old));
    // No copy that is not whole is left anywhere.
    for dir in [&f.served, &f.disk, &g.served] {
        let left = walk(dir);
        assert!(!left.iter().any(|n| n.contains(".ffss-part")), "{left:?}");
    }
}

/// Every name under `dir`.
fn walk(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        names.push(entry.file_name().to_string_lossy().into_owned());
        if entry.path().is_dir() {
            names.extend(walk(&entry.path()));
        }
    }
    names
}

#[test]
fn a_name_that_is_there_is_skipped_kept_beside_or_replaced() {
    let f = fixture("clashing");
    fs::write(f.disk.join("a.txt"), "new").unwrap();
    let from = [f.disk.join("a.txt")];
    assert_eq!(ops::clashes(&from, &f.far), ["a.txt"]);
    assert!(ops::clashes(&from, &f.far.join("docs")).is_empty());
    let out = done(copy(&from, &f.far, Clash::Skip));
    assert_eq!((out.done, out.skipped), (0, 1));
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    let out = done(copy(&from, &f.far, Clash::KeepBoth));
    assert_eq!(out.made, [f.far.join("a (2).txt")]);
    assert_eq!(text(f.served.join("a (2).txt")), "new");
    let out = done(copy(&from, &f.far, Clash::Replace));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("a.txt")), "new");
    // A folder is put into the folder there.
    fs::create_dir(f.disk.join("docs")).unwrap();
    fs::write(f.disk.join("docs/b.txt"), "newer").unwrap();
    let out = done(copy(&[f.disk.join("docs")], &f.far, Clash::Replace));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("docs/b.txt")), "newer");
    assert_eq!(text(f.served.join("docs/deep/c.txt")), "gamma");
    // A file does not take the place of a folder.
    fs::write(f.disk.join("home"), "a file").unwrap();
    let out = done(copy(&[f.disk.join("home")], &f.far, Clash::Replace));
    assert!(out.errors[0].contains("is a folder there"), "{out:?}");
}

/// Sets when the file at `path` was last changed, in seconds since 1970.
fn aged(path: impl AsRef<Path>, secs: u64) {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(at).unwrap();
}

#[test]
fn only_a_newer_file_takes_the_place_of_the_one_on_the_server() {
    let f = fixture("newer");
    fs::create_dir(f.disk.join("docs")).unwrap();
    fs::write(f.disk.join("a.txt"), "newer here").unwrap();
    fs::write(f.disk.join("docs/b.txt"), "older here").unwrap();
    fs::write(f.disk.join("docs/new.txt"), "new").unwrap();
    aged(f.disk.join("a.txt"), 2_000);
    aged(f.served.join("a.txt"), 1_000);
    aged(f.disk.join("docs/b.txt"), 1_000);
    aged(f.served.join("docs/b.txt"), 2_000);
    let from = [f.disk.join("a.txt"), f.disk.join("docs")];
    let out = done(copy(&from, &f.far, Clash::Newer));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!((out.done, out.skipped), (2, 1));
    assert_eq!(text(f.served.join("a.txt")), "newer here");
    assert_eq!(text(f.served.join("docs/b.txt")), "beta");
    assert_eq!(text(f.served.join("docs/new.txt")), "new");
    // The other way, the file on the disk is the newer one and stays.
    let out = done(copy(&[f.far.join("a.txt")], &f.disk, Clash::Newer));
    assert_eq!((out.done, out.skipped), (0, 1));
    // Moved, what did not go stays where it was, with the rest.
    aged(f.disk.join("docs/b.txt"), 1_000);
    let out = done(Job::Move {
        from: vec![f.disk.join("docs")],
        to: f.far.clone(),
        how: Clash::Newer.into(),
    });
    assert!(out.errors[0].contains("stays here too"), "{out:?}");
    assert_eq!(text(f.disk.join("docs/b.txt")), "older here");
    assert_eq!(text(f.served.join("docs/b.txt")), "beta");
}

#[test]
fn a_copy_to_a_server_is_read_again_when_asked_to() {
    let f = fixture("verified");
    let big: Vec<u8> = (0..700_000u32).map(|i| (i % 239) as u8).collect();
    fs::write(f.disk.join("big.bin"), &big).unwrap();
    let progress = Progress::default();
    let job = Job::Copy {
        from: vec![f.disk.join("big.bin"), f.disk.join("local.txt")],
        to: f.far.clone(),
        how: ops::How {
            verify: true,
            ..Clash::Skip.into()
        },
    };
    let out = ops::run(&job, &progress);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(fs::read(f.served.join("big.bin")).unwrap(), big);
    let all = big.len() as u64 + 9;
    assert_eq!(progress.bytes.load(Relaxed), all);
    assert_eq!(progress.checked.load(Relaxed), all);
    assert_eq!(progress.part(), 1.0);
    // And back to the disk.
    let out = ops::run(
        &Job::Copy {
            from: vec![f.far.join("docs")],
            to: f.disk.clone(),
            how: ops::How {
                verify: true,
                ..Clash::Skip.into()
            },
        },
        &Progress::default(),
    );
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.disk.join("docs/deep/c.txt")), "gamma");
}

#[test]
fn a_copy_that_fails_halfway_leaves_the_file_that_was_there() {
    let f = fixture("failing");
    let big = vec![b'x'; 600 << 10];
    fs::write(f.disk.join("a.txt"), &big).unwrap();
    // The line drops after the first piece.
    test_server::room(f.name, 300 << 10);
    let out = done(copy(&[f.disk.join("a.txt")], &f.far, Clash::Replace));
    assert_eq!(out.done, 0);
    assert!(out.errors[0].contains("Could not copy a.txt"), "{out:?}");
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    assert_eq!(walk(&f.served).len(), 6, "{:?}", walk(&f.served));
    // And so does one that is stopped.
    test_server::room(f.name, u64::MAX);
    let progress = Progress::default();
    progress.stop.store(true, Relaxed);
    let out = ops::run(
        &copy(&[f.disk.join("a.txt")], &f.far, Clash::Replace),
        &progress,
    );
    assert!(out.stopped);
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    // Once the line holds, the whole file arrives.
    let out = done(copy(&[f.disk.join("a.txt")], &f.far, Clash::Replace));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(fs::read(f.served.join("a.txt")).unwrap(), big);
}

#[test]
fn a_move_is_a_rename_on_one_server_and_a_copy_between_machines() {
    let f = fixture("moved");
    let mv = |from: PathBuf, to: PathBuf| Job::Move {
        from: vec![from],
        to,
        how: Clash::Skip.into(),
    };
    let out = done(mv(f.far.join("a.txt"), f.far.join("docs")));
    assert!(out.is_clean(), "{out:?}");
    assert!(!f.served.join("a.txt").exists());
    assert_eq!(text(f.served.join("docs/a.txt")), "alpha");
    // Undone, it is back.
    let out = done(out.undo.unwrap());
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    // A folder cannot go into itself.
    let out = done(mv(f.far.join("docs"), f.far.join("docs").join("deep")));
    assert!(out.errors[0].contains("cannot go into itself"), "{out:?}");
    // To the disk: copied there and taken away here.
    let out = done(mv(f.far.join("docs"), f.disk.clone()));
    assert!(out.is_clean(), "{out:?}");
    assert!(!f.served.join("docs").exists());
    assert_eq!(text(f.disk.join("docs/deep/c.txt")), "gamma");
    // And back, by the undoing of it.
    let out = done(out.undo.unwrap());
    assert!(out.is_clean(), "{out:?}");
    assert!(!f.disk.join("docs").exists());
    assert_eq!(text(f.served.join("docs/deep/c.txt")), "gamma");
    // Where it is already, it stays.
    let out = done(mv(f.far.join("a.txt"), f.far.clone()));
    assert_eq!((out.done, out.skipped), (0, 1));
}

#[test]
fn things_on_a_server_are_renamed_made_and_deleted() {
    let f = fixture("changed");
    let out = done(Job::Rename {
        path: f.far.join("a.txt"),
        name: "z.txt".into(),
    });
    assert_eq!(out.made, [f.far.join("z.txt")]);
    assert_eq!(text(f.served.join("z.txt")), "alpha");
    let out = done(Job::Rename {
        path: f.far.join("z.txt"),
        name: "docs".into(),
    });
    assert!(out.errors[0].contains("docs is already there"), "{out:?}");
    let out = done(Job::RenameMany(vec![
        (f.far.join("z.txt"), "one.txt".into()),
        (f.far.join("docs"), "papers".into()),
    ]));
    assert!(out.is_clean(), "{out:?}");
    assert!(f.served.join("one.txt").exists() && f.served.join("papers").is_dir());
    let out = done(out.undo.unwrap());
    assert!(out.is_clean(), "{out:?}");
    assert!(f.served.join("z.txt").exists() && f.served.join("docs").is_dir());
    let out = done(Job::NewFolder {
        dir: f.far.clone(),
        name: "new".into(),
    });
    assert_eq!(out.made, [f.far.join("new")]);
    assert!(f.served.join("new").is_dir());
    let out = done(Job::NewFile {
        dir: f.far.join("new"),
        name: "empty.txt".into(),
    });
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("new/empty.txt")), "");
    let again = done(Job::NewFolder {
        dir: f.far.clone(),
        name: "new".into(),
    });
    assert!(
        again.errors[0].contains("new is already there"),
        "{again:?}"
    );
    // There is no trash there, and that is said.
    let out = done(Job::Trash(vec![f.far.join("z.txt")]));
    assert!(out.errors[0].contains("there is no trash"), "{out:?}");
    assert!(f.served.join("z.txt").exists());
    // A folder goes with all that is in it.
    let out = done(Job::Delete(vec![f.far.join("docs"), f.far.join("z.txt")]));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.done, 2);
    assert!(!f.served.join("docs").exists() && !f.served.join("z.txt").exists());
}

#[cfg(unix)]
#[test]
fn who_may_use_a_file_on_a_server_is_changed_and_changed_back() {
    use std::os::unix::fs::PermissionsExt as _;
    let f = fixture("modes");
    let mode = || {
        fs::metadata(f.served.join("a.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    fs::set_permissions(f.served.join("a.txt"), fs::Permissions::from_mode(0o644)).unwrap();
    let out = done(Job::Permissions {
        path: f.far.join("a.txt"),
        mode: 0o600,
    });
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(mode(), 0o600);
    assert_eq!(crate::info::of(&f.far.join("a.txt")).unwrap().mode, 0o600);
    done(out.undo.unwrap());
    assert_eq!(mode(), 0o644);
}

#[test]
fn a_file_on_a_server_is_previewed_described_and_fetched() {
    let f = fixture("read");
    let preview = crate::preview::read(&f.far.join("docs").join("b.txt")).unwrap();
    assert!(matches!(
        preview,
        crate::preview::Preview::Text { text, more: false, look, .. }
            if &*text == "beta" && look == Default::default()
    ));
    let info = crate::info::of(&f.far.join("docs")).unwrap();
    assert_eq!(
        (info.kind, info.size, info.inside),
        ("Folder", None, Some(2))
    );
    let info = crate::info::of(&f.far.join("a.txt")).unwrap();
    assert_eq!((info.kind, info.size), ("File", Some(5)));
    assert!(crate::info::of(&f.far.join("gone")).is_err());
    assert_eq!(exists(&f.far.join("a.txt")), Some(true));
    assert_eq!(exists(&f.far.join("gone")), Some(false));
    assert_eq!(is_folder(&f.far.join("docs")), Some(true));
    assert_eq!(is_folder(&f.far.join("a.txt")), Some(false));
    assert_eq!(exists(&f.disk), None);
    let temp = fetch(&f.far.join("a.txt")).unwrap();
    assert_eq!(text(&temp), "alpha");
    assert_eq!(temp.file_name().unwrap(), "a.txt");
    let _ = fs::remove_dir_all(temp.parent().unwrap());
}

#[test]
fn a_server_asks_for_a_password_once_and_is_reached_again_when_the_line_drops() {
    let kept = tempfile::tempdir().unwrap();
    fs::write(kept.path().join("a.txt"), "alpha").unwrap();
    let server = serve_folder("locked", kept.path(), Some("sesame"));
    let far = server.path("/");
    // Nothing is read before the password is given.
    let said = crate::list::read(&far).unwrap_err();
    assert!(said.contains("Not signed in to locked"), "{said}");
    let ask = |wrong| {
        Need::Ask(Ask::Password {
            user: "tester".into(),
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
    assert_eq!(crate::list::read(&far).unwrap().entries.len(), 1);
    // The line drops: what is asked next signs in again by itself, with
    // the password that was given.
    test_server::cut("locked");
    assert_eq!(crate::list::read(&far).unwrap().entries.len(), 1);
    // Signed out, it asks again.
    disconnect(&server);
    assert!(crate::list::read(&far).is_err());
    // What is secret is not written where a log may show it.
    assert!(!format!("{:?}", with("sesame")).contains("sesame"));
}

#[test]
fn what_cannot_be_done_on_a_server_is_refused_with_why() {
    let f = fixture("refusing");
    let a = f.far.join("a.txt");
    let said = |job: Job| {
        let out = done(job);
        assert_eq!(out.done, 0, "{out:?}");
        out.errors.join("\n")
    };
    let packed = said(Job::Pack {
        from: vec![a.clone()],
        to: f.disk.join("a.zip"),
    });
    assert!(packed.contains("cannot be packed there"), "{packed}");
    // There is no trash on a server; what is on the disk is not touched
    // by this test, so only the file of the server is asked for.
    let trashed = said(Job::Trash(vec![a.clone()]));
    assert!(trashed.contains("there is no trash"), "{trashed}");
    let linked = said(Job::Link {
        from: vec![a.clone()],
        to: f.disk.clone(),
        hard: false,
        how: crate::ops::How::keeping_both(),
    });
    assert!(linked.contains("A link can only be made on this computer"));
    let dated = said(Job::Dates {
        path: a.clone(),
        modified: None,
        accessed: None,
    });
    assert!(dated.contains("set by the server"), "{dated}");
    let owned = said(Job::Owner {
        path: a.clone(),
        user: Some("root".into()),
        group: None,
    });
    assert!(owned.contains("the server's own tools"), "{owned}");
    // Who may use what is not there cannot be changed.
    let mode = said(Job::Permissions {
        path: f.far.join("never was.txt"),
        mode: 0o600,
    });
    assert!(
        mode.contains("Could not change who may use never was.txt"),
        "{mode}"
    );
    // Nothing of it was changed.
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    assert!(!f.disk.join("a.zip").exists());
    // The trash and the disks are of this machine: a job on them is not
    // one for a server at all.
    assert!(run(&Job::EmptyTrash, &Progress::default()).is_none());
    // Nor is a pack, a link or a trash of the disk only.
    let disk = f.disk.join("local.txt");
    let pack = Job::Pack {
        from: vec![disk.clone()],
        to: f.disk.join("b.zip"),
    };
    assert!(run(&pack, &Progress::default()).is_none());
    let link = Job::Link {
        from: vec![disk],
        to: f.disk.join("elsewhere"),
        hard: false,
        how: crate::ops::How::keeping_both(),
    };
    assert!(run(&link, &Progress::default()).is_none());
}

#[test]
fn names_on_a_server_that_cannot_be_given_are_refused() {
    let f = fixture("named");
    let a = f.far.join("a.txt");
    let rename = |path: &PathBuf, name: &str| {
        done(Job::Rename {
            path: path.clone(),
            name: name.into(),
        })
    };
    // A name that is there already.
    let out = rename(&a, "docs");
    assert!(out.errors[0].contains("docs is already there"), "{out:?}");
    // The same name again is no change.
    let out = rename(&a, "a.txt");
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    // A name with a slash in it is not a name.
    let out = rename(&a, "x/y");
    assert_eq!(out.done, 0, "{out:?}");
    // What is not there is not renamed.
    let out = rename(&f.far.join("never was.txt"), "b.txt");
    assert_eq!(out.done, 0, "{out:?}");
    assert!(!out.errors.is_empty());
    // Many at once: names that are not names, and names that change
    // places, which a server cannot do in one go.
    let many = |names: &[(&PathBuf, &str)]| {
        let names = (names.iter()).map(|(p, n)| ((*p).clone(), (*n).to_owned()));
        done(Job::RenameMany(names.collect()))
    };
    let docs = f.far.join("docs");
    let out = many(&[(&a, "")]);
    assert_eq!(out.done, 0, "{out:?}");
    assert!(!out.errors.is_empty());
    let out = many(&[(&a, "docs"), (&docs, "a.txt")]);
    assert!(
        out.errors[0].contains("names cannot change places in one go"),
        "{out:?}"
    );
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    // One that fails is named, and the others are still renamed.
    let out = many(&[(&a, "z.txt"), (&f.far.join("gone.txt"), "y.txt")]);
    assert_eq!(out.done, 1, "{out:?}");
    assert_eq!(out.errors.len(), 1, "{out:?}");
    assert_eq!(text(f.served.join("z.txt")), "alpha");
    // And it is undone by giving the old name back.
    let out = done(out.undo.unwrap());
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("a.txt")), "alpha");
}

#[test]
fn what_is_put_back_on_or_off_a_server_goes_only_where_nothing_is() {
    let f = fixture("restored");
    let a = f.far.join("a.txt");
    // Something else is there now.
    let out = done(Job::Restore(vec![(a.clone(), f.far.join("docs"))]));
    assert!(
        out.errors[0].contains("something else is there now"),
        "{out:?}"
    );
    // It is not where it was put any more.
    let out = done(Job::Restore(vec![(
        f.far.join("gone.txt"),
        f.far.join("back.txt"),
    )]));
    assert!(
        out.errors[0].contains("not where it was put any more"),
        "{out:?}"
    );
    // From the server to the disk: copied there and taken away here,
    // a folder with what is in it too.
    let out = done(Job::Restore(vec![(
        f.far.join("docs"),
        f.disk.join("docs"),
    )]));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.disk.join("docs/deep/c.txt")), "gamma");
    assert!(!f.served.join("docs").exists());
    // And on one server, it is a rename.
    let out = done(Job::Restore(vec![(a.clone(), f.far.join("b.txt"))]));
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("b.txt")), "alpha");
}

#[test]
fn a_job_on_a_server_that_is_stopped_does_no_more() {
    let f = fixture("stopping");
    let stopped = Progress::default();
    stopped.stop.store(true, Relaxed);
    let a = f.far.join("a.txt");
    for job in [
        Job::Delete(vec![a.clone()]),
        Job::RenameMany(vec![(a.clone(), "b.txt".into())]),
        Job::Restore(vec![(a.clone(), f.far.join("b.txt"))]),
        copy(std::slice::from_ref(&a), &f.disk, Clash::Skip),
        Job::Move {
            from: vec![f.far.join("docs")],
            to: f.disk.clone(),
            how: Clash::Skip.into(),
        },
    ] {
        let out = ops::run(&job, &stopped);
        assert!(out.stopped, "{job:?}: {out:?}");
        assert_eq!(out.done, 0, "{job:?}: {out:?}");
    }
    assert_eq!(text(f.served.join("a.txt")), "alpha");
    assert!(f.served.join("docs/deep/c.txt").exists());
    assert!(!f.disk.join("a.txt").exists());
}

#[test]
fn what_cannot_be_deleted_on_a_server_is_named() {
    let f = fixture("undeletable");
    let out = done(Job::Delete(vec![
        f.far.join("never was.txt"),
        f.far.join("a.txt"),
    ]));
    assert_eq!(out.done, 1, "{out:?}");
    assert!(
        out.errors[0].starts_with("Could not delete never was.txt"),
        "{out:?}"
    );
    assert!(!f.served.join("a.txt").exists());
    // A copy to a server that is not served says so.
    let nowhere = Server {
        scheme: Scheme::Test,
        user: None,
        host: "never-served".into(),
        port: None,
    };
    let out = done(copy(
        &[f.disk.join("local.txt")],
        &nowhere.path("/"),
        Clash::Skip,
    ));
    assert_eq!(out.done, 0, "{out:?}");
    assert!(!out.errors.is_empty(), "{out:?}");
}

#[test]
fn a_name_filter_reaches_into_the_folders_of_a_server() {
    let f = fixture("filtered");
    fs::write(f.served.join("docs/deep/d.md"), "delta").unwrap();
    let only = |text: &str| ops::How {
        only: text.to_owned(),
        ..Clash::Skip.into()
    };
    // From the server.
    let progress = Progress::default();
    let job = Job::Copy {
        from: vec![f.far.join("docs"), f.far.join("a.txt")],
        to: f.disk.clone(),
        how: only("*.md"),
    };
    let out = ops::run(&job, &progress);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!((out.done, out.left_out), (1, 1));
    assert_eq!(text(f.disk.join("docs/deep/d.md")), "delta");
    assert!(!f.disk.join("docs/b.txt").exists());
    assert_eq!(progress.bytes_total.load(Relaxed), 5);
    // A folder with nothing that matches is not made.
    let out = done(Job::Copy {
        from: vec![f.far.join("docs")],
        to: f.disk.join("docs"),
        how: only("*.png"),
    });
    assert_eq!((out.done, out.left_out), (0, 1), "{out:?}");
    assert!(!f.disk.join("docs/docs").exists());
    // Moved on the server: what does not match stays.
    fs::create_dir(f.served.join("home/in")).unwrap();
    let out = done(Job::Move {
        from: vec![f.far.join("docs")],
        to: f.far.join("home/in"),
        how: only("c.txt"),
    });
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(text(f.served.join("home/in/docs/deep/c.txt")), "gamma");
    assert!(!f.served.join("docs/deep/c.txt").exists());
    assert_eq!(text(f.served.join("docs/deep/d.md")), "delta");
    assert_eq!(text(f.served.join("docs/b.txt")), "beta");
}

/// A server that means harm: its folder `docs` holds what it calls
/// `name`.
struct Hostile(&'static str);

impl Backend for Hostile {
    fn home(&self) -> String {
        "/".into()
    }
    fn alive(&self) -> bool {
        true
    }
    fn list(&self, dir: &str) -> io::Result<Vec<(String, Meta)>> {
        let name = if dir == "/docs" { self.0 } else { "docs" };
        Ok(vec![(name.to_owned(), self.meta(name)?)])
    }
    fn meta(&self, path: &str) -> io::Result<Meta> {
        let folder = matches!(path, "/" | "/docs" | "docs");
        Ok(Meta {
            kind: if folder { Kind::Folder } else { Kind::File },
            link: false,
            size: 4,
            modified: None,
            accessed: None,
            mode: None,
            owner: None,
            group: None,
        })
    }
    fn target(&self, path: &str) -> io::Result<Meta> {
        self.meta(path)
    }
    fn open(&self, _: &str) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(io::Cursor::new(b"harm")))
    }
    fn create(&self, _: &str) -> io::Result<Box<dyn Sink>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn make_folder(&self, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        assert!(path.starts_with("/docs") && !path.contains("/.."), "{path}");
        Ok(())
    }
    fn remove_folder(&self, path: &str) -> io::Result<()> {
        assert!(path.starts_with("/docs") && !path.contains("/.."), "{path}");
        Ok(())
    }
    fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn replace(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn read_link(&self, _: &str) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn link(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn set_mode(&self, _: &str, _: u32) -> io::Result<()> {
        Ok(())
    }
    fn set_modified(&self, _: &str, _: SystemTime) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_name_of_a_server_that_is_a_path_leads_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a/downloads");
    fs::create_dir_all(&to).unwrap();
    let outside = dir.path().join("outside.txt");
    let absolute: &'static str = String::leak(outside.to_string_lossy().into_owned());
    for (n, name) in ["../../../outside.txt", absolute].into_iter().enumerate() {
        let server = Server {
            scheme: Scheme::Sftp,
            user: None,
            host: format!("hostile-{n}.invalid"),
            port: None,
        };
        held(|h| {
            h.insert(
                server.clone(),
                Held {
                    backend: Arc::new(Hostile(name)),
                    answers: Answers::default(),
                },
            )
        });
        let out = done(copy(&[server.path("/docs")], &to, Clash::Replace));
        assert!(out.errors[0].contains("cannot be the name"), "{out:?}");
        assert!(!outside.exists());
        // It is not listed, and deleting the folder reaches nothing else.
        // `C:\x` can be the name of a file on a server, and goes as that.
        let listed = super::list(&server.path("/docs")).unwrap().unwrap();
        assert!(listed.entries.is_empty());
        assert_eq!(listed.unreadable, 1);
        fs::write(&outside, "not theirs").unwrap();
        let out = done(Job::Delete(vec![server.path("/docs")]));
        assert_eq!(out.is_clean(), !name.contains('/'), "{out:?}");
        assert_eq!(text(&outside), "not theirs");
        fs::remove_file(&outside).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_text_stays_here_and_is_said() {
    use std::os::unix::ffi::OsStrExt as _;
    let f = fixture("not-text");
    let photos = f.disk.join("photos");
    fs::create_dir(&photos).unwrap();
    fs::write(photos.join("ok.txt"), "ok").unwrap();
    let odd = photos.join(std::ffi::OsStr::from_bytes(b"caf\xe9.txt"));
    match fs::write(&odd, "precious") {
        // A disk can refuse such a name itself, as ZFS does when it is told
        // to take UTF-8 only: then there is none to lose.
        Err(e) if e.raw_os_error() == Some(libc::EILSEQ) => return,
        wrote => wrote.unwrap(),
    }
    for moving in [false, true] {
        let (from, to) = (vec![photos.clone()], f.far.join("home"));
        let how = Clash::Replace.into();
        let out = done(match moving {
            true => Job::Move { from, to, how },
            false => Job::Copy { from, to, how },
        });
        assert!(out.errors[0].contains("is not text"), "{out:?}");
        assert_eq!(text(f.served.join("home/photos/ok.txt")), "ok");
        assert_eq!(text(&odd), "precious");
        assert_eq!(text(photos.join("ok.txt")), "ok");
    }
}

#[test]
fn a_move_onto_the_same_folder_over_a_server_loses_nothing() {
    // The server is this machine, and another name of it is too.
    let f = fixture("same-one");
    let other = serve_folder("same-two", &f.served, None);
    connect(&other, &Answers::default()).unwrap();
    for from in [f.served.join("docs"), other.path("/docs")] {
        let out = done(Job::Move {
            from: vec![from],
            to: f.far.clone(),
            how: Clash::Replace.into(),
        });
        assert_eq!((out.done, out.skipped), (0, 1), "{out:?}");
        assert_eq!(text(f.served.join("docs/deep/c.txt")), "gamma");
    }
    assert!(
        fs::read_dir(&f.served)
            .unwrap()
            .flatten()
            .all(|e| { !e.file_name().to_string_lossy().starts_with(".ffss-same") })
    );
}
