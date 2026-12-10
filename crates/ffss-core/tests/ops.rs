//! The jobs on files when they cannot be done, or only in part: each says
//! why, does what it can, and leaves the rest as it was. And what every
//! job is called, in the list of tasks and once it is done.

use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use ffss_core::ops::{self, Clash, Job, Outcome, Progress};

fn done(job: &Job) -> Outcome {
    ops::run(job, &Progress::default())
}

/// The one thing a job could not do, said.
fn refused(job: Job) -> String {
    let out = done(&job);
    assert_eq!(out.done, 0, "{job:?}: {out:?}");
    match out.errors.as_slice() {
        [one] => one.clone(),
        many => panic!("{job:?}: {many:?}"),
    }
}

/// A folder with `a.txt`, `b.txt` and the folder `docs` with a file.
fn work() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    fs::write(at.join("a.txt"), "alpha").unwrap();
    fs::write(at.join("b.txt"), "beta").unwrap();
    fs::create_dir(at.join("docs")).unwrap();
    fs::write(at.join("docs/letter.txt"), "Dear Anna").unwrap();
    dir
}

#[test]
fn every_job_has_a_title() {
    let p = |name: &str| PathBuf::from("/home/anna").join(name);
    let two = vec![p("a.txt"), p("b.txt")];
    let cases = [
        (
            Job::Copy {
                from: two.clone(),
                to: p("docs"),
                how: Clash::Skip.into(),
            },
            "Copy 2 items to docs",
        ),
        (
            Job::Move {
                from: vec![p("a.txt")],
                to: p("docs"),
                how: Clash::Skip.into(),
            },
            "Move a.txt to docs",
        ),
        (Job::Trash(two.clone()), "Move 2 items to the trash"),
        (Job::Delete(vec![p("a.txt")]), "Delete a.txt"),
        (
            Job::Rename {
                path: p("a.txt"),
                name: "c.txt".into(),
            },
            "Rename a.txt to c.txt",
        ),
        (
            Job::NewFolder {
                dir: p(""),
                name: "new".into(),
            },
            "New folder new",
        ),
        (
            Job::NewFile {
                dir: p(""),
                name: "new.txt".into(),
            },
            "New file new.txt",
        ),
        (
            Job::RenameMany(vec![(p("a.txt"), "x".into()), (p("b.txt"), "y".into())]),
            "Rename 2 items",
        ),
        (
            Job::Restore(vec![(p("x.txt"), p("a.txt"))]),
            "Put a.txt back",
        ),
        (
            Job::Restore(vec![(p("x"), p("a")), (p("y"), p("b"))]),
            "Put 2 items back",
        ),
        (
            Job::Untrash(vec![p("a.txt")]),
            "Take a.txt out of the trash",
        ),
        (
            Job::Permissions {
                path: p("a.txt"),
                mode: 0o644,
            },
            "Change who may use a.txt",
        ),
        (
            Job::Pack {
                from: two.clone(),
                to: p("all.zip"),
            },
            "Pack 2 items into all.zip",
        ),
        (
            Job::Link {
                from: vec![p("a.txt")],
                to: p("docs"),
                hard: false,
                how: ffss_core::ops::How::keeping_both(),
            },
            "Make a link to a.txt in docs",
        ),
        (
            Job::Link {
                from: two.clone(),
                to: p("docs"),
                hard: true,
                how: ffss_core::ops::How::keeping_both(),
            },
            "Make a hard link to 2 items in docs",
        ),
        (
            Job::Dates {
                path: p("a.txt"),
                modified: None,
                accessed: None,
            },
            "Change the dates of a.txt",
        ),
        (
            Job::Owner {
                path: p("a.txt"),
                user: None,
                group: None,
            },
            "Change who a.txt belongs to",
        ),
        (Job::PutBack(Vec::new()), "Take 0 items out of the trash"),
        (Job::Purge(Vec::new()), "Delete 0 items from the trash"),
        (Job::EmptyTrash, "Empty the trash"),
        (
            Job::Eject(PathBuf::from("/media/anna/stick")),
            "Eject stick",
        ),
    ];
    for (job, title) in cases {
        assert_eq!(job.title(), title, "{job:?}");
    }
}

#[test]
fn a_name_that_cannot_be_given_is_refused() {
    let dir = work();
    let at = dir.path();
    let rename = |name: &str| Job::Rename {
        path: at.join("a.txt"),
        name: name.into(),
    };
    assert_eq!(refused(rename("")), "A name cannot be empty");
    assert_eq!(refused(rename("..")), ".. is not a name a file can have");
    #[cfg(unix)]
    assert_eq!(refused(rename("x/y")), "A name cannot contain /");
    assert_eq!(
        refused(rename("b.txt")),
        "Could not rename a.txt: b.txt is already there. Choose another name"
    );
    // The name it has already is no change.
    let out = done(&rename("a.txt"));
    assert!(out.is_clean(), "{out:?}");
    // One that is not there cannot be renamed.
    let said = refused(Job::Rename {
        path: at.join("gone.txt"),
        name: "c.txt".into(),
    });
    assert!(said.starts_with("Could not rename gone.txt: "), "{said}");

    let said = refused(Job::NewFolder {
        dir: at.to_owned(),
        name: "docs".into(),
    });
    assert_eq!(
        said,
        "Could not make the folder: docs is already there. Choose another name"
    );
    let said = refused(Job::NewFile {
        dir: at.to_owned(),
        name: "a.txt".into(),
    });
    assert_eq!(
        said,
        "Could not make the file: a.txt is already there. Choose another name"
    );
    let said = refused(Job::NewFile {
        dir: at.join("nowhere"),
        name: "x.txt".into(),
    });
    assert!(
        said.starts_with("Could not make the file x.txt: "),
        "{said}"
    );
    let said = refused(Job::NewFolder {
        dir: at.join("nowhere"),
        name: "x".into(),
    });
    assert!(said.starts_with("Could not make the folder x: "), "{said}");
    assert_eq!(fs::read_to_string(at.join("a.txt")).unwrap(), "alpha");
}

#[test]
fn many_names_that_cannot_be_given_are_refused_together() {
    let dir = work();
    let at = dir.path();
    // Two may not get the same name.
    let out = done(&Job::RenameMany(vec![
        (at.join("a.txt"), "c.txt".into()),
        (at.join("b.txt"), "c.txt".into()),
    ]));
    assert_eq!(out.done, 0);
    assert!(out.errors[0].starts_with("Could not rename: "), "{out:?}");
    assert!(at.join("a.txt").exists() && at.join("b.txt").exists());
    // One that is not there is named, and the other is renamed.
    let out = done(&Job::RenameMany(vec![
        (at.join("gone.txt"), "x.txt".into()),
        (at.join("b.txt"), "y.txt".into()),
    ]));
    assert_eq!(out.done, 1, "{out:?}");
    assert_eq!(out.errors.len(), 1, "{out:?}");
    assert!(out.errors[0].starts_with("Could not rename gone.txt: "));
    assert_eq!(fs::read_to_string(at.join("y.txt")).unwrap(), "beta");
    assert_eq!(
        out.undo,
        Some(Job::RenameMany(vec![(at.join("y.txt"), "b.txt".into())]))
    );
}

#[test]
fn what_cannot_be_put_back_stays_where_it_is() {
    let dir = work();
    let at = dir.path();
    fs::rename(at.join("a.txt"), at.join("moved.txt")).unwrap();
    fs::write(at.join("b2.txt"), "b2").unwrap();
    let job = Job::Restore(vec![
        (at.join("moved.txt"), at.join("a.txt")),
        // Something is where it would go.
        (at.join("b2.txt"), at.join("b.txt")),
    ]);
    let out = done(&job);
    assert_eq!(out.done, 1);
    assert_eq!(
        out.errors,
        ["Could not put b.txt back: b.txt is there again"]
    );
    assert_eq!(fs::read_to_string(at.join("a.txt")).unwrap(), "alpha");
    assert_eq!(fs::read_to_string(at.join("b.txt")).unwrap(), "beta");
    assert!(at.join("b2.txt").exists());
    // Only what went back is undone.
    assert_eq!(
        out.undo,
        Some(Job::Restore(vec![(at.join("a.txt"), at.join("moved.txt"))]))
    );
}

#[test]
fn a_copy_or_move_that_meets_a_file_where_a_folder_is_leaves_both() {
    let dir = work();
    let at = dir.path();
    let into = at.join("into");
    fs::create_dir(&into).unwrap();
    // A file called docs there, a folder called a.txt.
    fs::write(into.join("docs"), "a file").unwrap();
    fs::create_dir(into.join("a.txt")).unwrap();
    for moving in [false, true] {
        let from = vec![at.join("docs"), at.join("a.txt")];
        let how = Clash::Replace.into();
        let to = into.clone();
        let job = match moving {
            false => Job::Copy { from, to, how },
            true => Job::Move { from, to, how },
        };
        let out = done(&job);
        assert_eq!(out.done, 0, "{out:?}");
        let verb = if moving { "move" } else { "copy" };
        assert_eq!(
            out.errors,
            [
                format!(
                    "Could not {verb} docs: docs is a file there and a folder here, so it was \
                     left alone"
                ),
                format!(
                    "Could not {verb} a.txt: a.txt is a folder there and a file here, so it \
                     was left alone"
                ),
            ]
        );
        // The summary says the first, and how many more.
        let said = out.summary(&job);
        assert!(said.ends_with("left alone (and 1 more)"), "{said}");
    }
    assert!(at.join("docs/letter.txt").exists() && at.join("a.txt").is_file());
    assert_eq!(fs::read_to_string(into.join("docs")).unwrap(), "a file");
}

#[test]
fn what_is_not_there_is_named_and_the_rest_is_done() {
    let dir = work();
    let at = dir.path();
    let into = at.join("into");
    fs::create_dir(&into).unwrap();
    let job = Job::Copy {
        from: vec![at.join("gone.txt"), at.join("a.txt")],
        to: into.clone(),
        how: Clash::Skip.into(),
    };
    let out = done(&job);
    assert_eq!(out.done, 1);
    assert_eq!(out.errors.len(), 1);
    assert!(out.errors[0].starts_with("Could not copy gone.txt: "));
    assert!(into.join("a.txt").exists());
    // Skipped when it is there, and said so.
    let out = done(&Job::Copy {
        from: vec![at.join("a.txt")],
        to: into.clone(),
        how: Clash::Skip.into(),
    });
    assert_eq!((out.done, out.skipped), (0, 1));
    let said = out.summary(&Job::Copy {
        from: vec![at.join("a.txt")],
        to: into.clone(),
        how: Clash::Skip.into(),
    });
    assert!(said.contains("1 already there and left alone"), "{said}");

    let out = done(&Job::Delete(vec![at.join("gone.txt"), at.join("b.txt")]));
    assert_eq!(out.done, 1);
    assert!(
        out.errors[0].starts_with("Could not delete gone.txt"),
        "{out:?}"
    );
    assert!(!at.join("b.txt").exists());

    let said = refused(Job::Permissions {
        path: at.join("gone.txt"),
        mode: 0o600,
    });
    assert!(
        said.starts_with("Could not change who may use gone.txt: "),
        "{said}"
    );
}

#[test]
fn a_hard_link_to_a_folder_is_a_folder_of_hard_links() {
    let dir = work();
    let at = dir.path();
    let into = at.join("into");
    fs::create_dir(&into).unwrap();
    let out = done(&Job::Link {
        from: vec![at.join("docs"), at.join("a.txt"), at.join("gone.txt")],
        to: into.clone(),
        hard: true,
        how: ffss_core::ops::How::keeping_both(),
    });
    // A folder has no second name: it is made again, for the names of
    // the files in it.
    assert_eq!(out.done, 2, "{out:?}");
    assert_eq!(out.errors.len(), 1, "{out:?}");
    assert!(out.errors[0].contains("gone.txt"), "{out:?}");
    assert!(into.join("a.txt").is_file());
    assert!(into.join("docs").is_dir());
    assert!(!into.join("docs").is_symlink());
}

#[cfg(unix)]
#[test]
fn an_owner_that_is_not_on_the_computer_is_refused() {
    let dir = work();
    let at = dir.path();
    let owner = |user: Option<&str>, group: Option<&str>| Job::Owner {
        path: at.join("a.txt"),
        user: user.map(Into::into),
        group: group.map(Into::into),
    };
    let said = refused(owner(Some("no-such-user-of-ffss"), None));
    assert!(
        said.contains("there is no user named no-such-user-of-ffss"),
        "{said}"
    );
    let said = refused(owner(None, Some("no-such-group-of-ffss")));
    assert!(
        said.contains("there is no group named no-such-group-of-ffss"),
        "{said}"
    );
    let said = refused(Job::Owner {
        path: at.join("gone.txt"),
        user: None,
        group: None,
    });
    assert!(!said.is_empty());
}

#[test]
fn the_dates_of_a_file_are_changed_and_changed_back() {
    let dir = work();
    let path = dir.path().join("a.txt");
    let then = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let job = Job::Dates {
        path: path.clone(),
        modified: Some(then),
        accessed: None,
    };
    let out = done(&job);
    assert!(out.is_clean(), "{out:?}");
    assert_eq!(out.summary(&job), "Changed the dates of a.txt");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), then);
    let undo = out.undo.expect("a change of dates is undone");
    assert!(done(&undo).is_clean());
    assert_ne!(fs::metadata(&path).unwrap().modified().unwrap(), then);
    // Of a file that is not there.
    let said = refused(Job::Dates {
        path: dir.path().join("gone.txt"),
        modified: Some(then),
        accessed: None,
    });
    assert!(!said.is_empty());
}

#[test]
fn stars_are_given_to_files_and_taken_back() {
    use ffss_core::tags::{self, Grade};
    let dir = work();
    let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
    let job = Job::Rate(vec![
        (a.clone(), Grade::stars(4)),
        (b.clone(), Grade::stars(4)),
    ]);
    assert_eq!(job.title(), "4 stars: 2 items");
    let mixed = Job::Rate(vec![
        (a.clone(), Grade::Rejected),
        (b.clone(), Grade::stars(1)),
    ]);
    assert_eq!(mixed.title(), "Change the stars of 2 items");
    let out = done(&job);
    if !out.is_clean() {
        // A disk or a system that keeps no stars says so of each file.
        assert_eq!((out.done, out.errors.len()), (0, 2), "{out:?}");
        assert!(out.errors[0].starts_with("Could not change the stars of a.txt"));
        return;
    }
    assert_eq!(out.summary(&job), "Rated 2 items: 4 stars");
    assert_eq!(tags::of(&a).grade(), Grade::stars(4));
    // What undoes it names only the files that changed.
    let again = done(&job);
    assert_eq!((again.done, again.undo), (2, None));
    let out = done(&mixed);
    assert_eq!(out.summary(&mixed), "Changed the stars of 2 items");
    assert_eq!(tags::of(&a).grade(), Grade::Rejected);
    let undo = out.undo.expect("a change of stars is undone");
    assert!(done(&undo).is_clean());
    assert_eq!(tags::of(&a).grade(), Grade::stars(4));
    assert_eq!(tags::of(&b).grade(), Grade::stars(4));
    // A file that is not there is named, and the rest is done.
    let job = Job::Rate(vec![
        (dir.path().join("gone.txt"), Grade::stars(1)),
        (a.clone(), Grade::stars(1)),
    ]);
    let out = done(&job);
    assert_eq!((out.done, out.errors.len()), (1, 1));
    assert!(
        out.summary(&job)
            .starts_with("Rated 1 of 2 items: 1 star; Could not")
    );
    // A star more and a star less go by what each file has.
    let more = Job::RateBy {
        paths: vec![a.clone(), b.clone()],
        more: true,
    };
    assert_eq!(more.title(), "A star more: 2 items");
    let out = done(&more);
    assert_eq!(out.summary(&more), "Gave a star more to 2 items");
    assert_eq!(tags::of(&a).grade(), Grade::stars(2));
    assert_eq!(tags::of(&b).grade(), Grade::stars(5));
    let less = Job::RateBy {
        paths: vec![b.clone()],
        more: false,
    };
    assert_eq!(less.title(), "A star less: b.txt");
    let out = done(&less);
    assert_eq!(out.summary(&less), "Took a star from 1 item");
    assert_eq!(
        out.undo,
        Some(Job::Rate(vec![(b.clone(), Grade::stars(5))]))
    );
    // Asked to stop, nothing is done.
    let progress = Progress::default();
    progress
        .stop
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let out = ops::run(&Job::Rate(vec![(a, Grade::stars(2))]), &progress);
    assert!(out.stopped && out.done == 0);
}

#[test]
fn the_stars_of_a_photo_go_into_the_notes_file_beside_it() {
    use ffss_core::tags::{self, Grade};
    use ffss_core::xmp::Field;
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("IMG_1.CR2");
    fs::write(&photo, "raw").unwrap();
    let notes = dir.path().join("IMG_1.xmp");
    // Whatever the disk keeps on a file, the notes file keeps them.
    let job = Job::Rate(vec![(photo.clone(), Grade::stars(3))]);
    let out = done(&job);
    assert!(out.is_clean(), "{out:?}");
    assert!(
        fs::read_to_string(&notes)
            .unwrap()
            .contains("xmp:Rating=\"3\"")
    );
    assert_eq!(tags::of(&photo).grade(), Grade::stars(3));
    // What another program writes there counts from then on.
    let text = fs::read_to_string(&notes).unwrap();
    fs::write(&notes, text.replace("Rating=\"3\"", "Rating=\"-1\"")).unwrap();
    assert_eq!(tags::of(&photo).grade(), Grade::Rejected);
    assert!(tags::of(&photo).rejected());
    fs::write(&notes, text.replace("Rating=\"3\"", "Rating=\"5\"")).unwrap();
    assert_eq!(tags::of(&photo).grade(), Grade::stars(5));
    assert!(done(&out.undo.unwrap()).is_clean());
    assert_eq!(tags::of(&photo).grade(), Grade::stars(0));

    // The other notes, and what undoes them.
    let fields = vec![
        Field::Title("Dawn".to_owned()),
        Field::Keywords(vec!["sea".to_owned(), "sky".to_owned()]),
        Field::Rating(-1),
    ];
    let job = Job::Note(vec![(photo.clone(), fields)]);
    assert_eq!(job.title(), "Change the notes of IMG_1.CR2");
    let out = done(&job);
    assert_eq!(out.summary(&job), "Changed the notes of 1 item");
    let seen = tags::of(&photo).notes.unwrap().notes;
    assert_eq!(seen.title.as_deref(), Some("Dawn"));
    assert_eq!(seen.keywords, ["sea", "sky"]);
    assert_eq!(seen.rating, Some(-1));
    assert!(done(&out.undo.unwrap()).is_clean());
    let seen = tags::of(&photo).notes.unwrap().notes;
    assert_eq!(
        (seen.title, seen.keywords.len(), seen.rating),
        (None, 0, Some(0))
    );
    // A text keeps no title.
    let text = dir.path().join("a.txt");
    fs::write(&text, "text").unwrap();
    let job = Job::Note(vec![(text, vec![Field::Title("x".to_owned())])]);
    let out = done(&job);
    assert!(out.errors[0].starts_with("Could not change the notes of a.txt: only a photo"));

    // Two notes files that say different things are brought in line.
    let full = dir.path().join("IMG_1.CR2.xmp");
    let said = fs::read_to_string(&notes).unwrap();
    fs::write(&full, said.replace("Rating=\"0\"", "Rating=\"4\"")).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(&notes)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert!(tags::of(&photo).notes.unwrap().differ);
    assert_eq!(tags::of(&photo).grade(), Grade::stars(4));
    let job = Job::SyncNotes(vec![photo.clone()]);
    assert_eq!(job.title(), "Bring the notes files of IMG_1.CR2 in sync");
    let out = done(&job);
    assert_eq!(
        out.summary(&job),
        "Brought the notes files of 1 item in sync"
    );
    assert!(!tags::of(&photo).notes.unwrap().differ);
    assert!(fs::read_to_string(&notes).unwrap().contains("Rating=\"4\""));
}

#[test]
fn tags_are_given_to_files_and_folders_and_taken_back() {
    use ffss_core::tags::{self, Grade};
    let dir = work();
    let a = dir.path().join("a.txt");
    let folder = dir.path().join("trips");
    fs::create_dir(&folder).unwrap();
    let names = |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
    let job = Job::Tag(vec![
        (a.clone(), names(&["work", "draft"])),
        (folder.clone(), names(&["travel"])),
    ]);
    assert_eq!(job.title(), "Change the tags of 2 items");
    let out = done(&job);
    if !out.is_clean() {
        // A disk or a system that keeps no tags says so of each.
        assert_eq!((out.done, out.errors.len()), (0, 2), "{out:?}");
        assert!(out.errors[0].starts_with("Could not change the tags of a.txt"));
        return;
    }
    assert_eq!(out.summary(&job), "Changed the tags of 2 items");
    assert_eq!(tags::of(&a).given(), ["work", "draft"]);
    assert_eq!(tags::of(&folder).given(), ["travel"]);
    // Tags leave the stars and the rejection as they are.
    assert!(done(&Job::Rate(vec![(a.clone(), Grade::Rejected)])).is_clean());
    let add = Job::TagBy {
        paths: vec![a.clone(), folder.clone()],
        tags: vec!["Draft".to_owned()],
        add: true,
    };
    assert_eq!(add.title(), "Tag 2 items: Draft");
    let out = done(&add);
    assert_eq!(out.summary(&add), "Tagged 2 items: Draft");
    assert_eq!(tags::of(&a).given(), ["work", "draft"]);
    assert_eq!(tags::of(&folder).given(), ["travel", "Draft"]);
    assert_eq!(tags::of(&a).grade(), Grade::Rejected);
    // What undoes it names only what changed.
    assert_eq!(
        out.undo,
        Some(Job::Tag(vec![(folder.clone(), names(&["travel"]))]))
    );
    let off = Job::TagBy {
        paths: vec![a.clone()],
        tags: vec!["DRAFT".to_owned()],
        add: false,
    };
    assert_eq!(off.title(), "Take DRAFT off a.txt");
    let out = done(&off);
    assert_eq!(out.summary(&off), "Took tags off 1 item: DRAFT");
    assert_eq!(tags::of(&a).given(), ["work"]);
    assert!(done(&out.undo.unwrap()).is_clean());
    assert_eq!(tags::of(&a).given(), ["work", "draft"]);
    assert_eq!(tags::of(&a).grade(), Grade::Rejected);
}

#[test]
fn the_tags_of_a_photo_are_its_keywords_too() {
    use ffss_core::tags;
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("IMG_1.CR2");
    fs::write(&photo, "raw").unwrap();
    let notes = dir.path().join("IMG_1.xmp");
    // No tags make no notes file.
    assert!(done(&Job::Tag(vec![(photo.clone(), Vec::new())])).is_clean());
    assert!(!notes.exists());
    let job = Job::Tag(vec![(
        photo.clone(),
        vec!["sea".to_owned(), "sky".to_owned()],
    )]);
    let out = done(&job);
    // Whatever the disk keeps on a file, the notes file keeps them.
    assert!(out.is_clean(), "{out:?}");
    let seen = tags::of(&photo);
    assert_eq!(seen.notes.as_ref().unwrap().notes.keywords, ["sea", "sky"]);
    assert_eq!(seen.given(), ["sea", "sky"]);
    assert!(done(&out.undo.unwrap()).is_clean());
    assert_eq!(tags::of(&photo).given(), Vec::<String>::new());
}
