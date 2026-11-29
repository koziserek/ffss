//! The archives in `tests/archives` were made by the usual program for
//! each kind (see the README there), so that what is read here is what
//! those programs write, not what ffss writes itself.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::list::{self, Sort};
use crate::ops::{self, Clash, Job, Outcome, Progress};
use crate::preview::{self, Preview};

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/archives")
        .join(name)
}

/// The names in the folder `dir`, in order.
fn names(dir: &Path) -> Vec<String> {
    let listing = list::read(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    (list::sorted(&listing.entries, Sort::default(), true, "").iter())
        .map(|e| e.name.clone())
        .collect()
}

fn text(path: &Path) -> String {
    match preview::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())) {
        Preview::Text { text, .. } => text,
        other => panic!("{}: {other:?}", path.display()),
    }
}

fn done(job: Job) -> Outcome {
    ops::run(&job, &Progress::default())
}

fn clean(job: Job) -> Outcome {
    let out = done(job);
    assert!(out.is_clean(), "{out:?}");
    out
}

/// What `docs/long.txt` of the samples holds.
fn long_text() -> String {
    (1..=2000)
        .map(|i| format!("line {i} of a long text\n"))
        .collect()
}

#[test]
fn every_kind_of_archive_reads_as_a_folder() {
    let whole = [
        "sample.zip",
        "sample.7z",
        "sample.rar",
        "sample.tar",
        "sample.tar.gz",
        "sample.tar.bz2",
        "sample.tar.xz",
        "sample.tar.zst",
        "sample.tar.lz4",
        "sample.tar.lz",
        "sample.tar.lzma",
        "sample.xar",
        "sample.cpio",
        "rockridge.iso",
        "joliet.iso",
    ];
    let out = tempfile::tempdir().unwrap();
    for name in whole {
        let at = sample(name);
        assert_eq!(names(&at), ["docs", "empty", "hello.txt"], "{name}");
        assert_eq!(
            names(&at.join("docs")),
            ["tax", "letter.txt", "long.txt"],
            "{name}"
        );
        assert_eq!(names(&at.join("docs/tax")), ["2026.csv"], "{name}");
        assert!(names(&at.join("empty")).is_empty(), "{name}");
        assert_eq!(text(&at.join("docs/letter.txt")), "Dear Anna\n", "{name}");
        assert_eq!(text(&at.join("docs/tax/2026.csv")), "1,2,3\n", "{name}");

        // Sizes and dates are as the archive has them. The samples were
        // packed on the 4th of March 2026.
        let listing = list::read(&at.join("docs")).unwrap();
        let long = (listing.entries.iter())
            .find(|e| e.name == "long.txt")
            .unwrap();
        assert_eq!(long.size, Some(long_text().len() as u64), "{name}");
        let day = UNIX_EPOCH + Duration::from_secs(1_772_600_000);
        let off = match long.modified.expect(name).duration_since(day) {
            Ok(later) => later,
            Err(earlier) => earlier.duration(),
        };
        assert!(off < Duration::from_secs(2 * 24 * 3600), "{name}: {off:?}");
        let within = listing.archive.expect(name);
        assert_eq!(within.file, at, "{name}");
        assert_eq!(within.read_only.is_none(), name == "sample.zip", "{name}");

        // A folder is copied out with all that is in it.
        let to = out.path().join(name);
        fs::create_dir(&to).unwrap();
        let copied = clean(Job::Copy {
            from: vec![at.join("docs"), at.join("hello.txt"), at.join("empty")],
            to: to.clone(),
            how: Clash::Skip.into(),
        });
        assert_eq!(copied.done, 3, "{name}");
        assert_eq!(
            fs::read_to_string(to.join("docs/long.txt")).unwrap(),
            long_text(),
            "{name}"
        );
        assert_eq!(
            fs::read_to_string(to.join("docs/tax/2026.csv")).unwrap(),
            "1,2,3\n"
        );
        assert_eq!(
            fs::read_to_string(to.join("hello.txt")).unwrap(),
            "Hello from the archive\n"
        );
        assert!(to.join("empty").is_dir(), "{name}");
    }
}

#[test]
fn kinds_without_folders_or_long_names_read_too() {
    // A cabinet lists files only; its folders show from their paths.
    let cab = sample("sample.cab");
    assert_eq!(names(&cab), ["docs", "hello.txt"]);
    assert_eq!(names(&cab.join("docs")), ["tax", "letter.txt", "long.txt"]);
    assert_eq!(text(&cab.join("docs/long.txt")), long_text());
    // The archive of `ar` is flat.
    let ar = sample("sample.a");
    assert_eq!(names(&ar), ["hello.txt", "letter.txt", "long.txt"]);
    assert_eq!(text(&ar.join("long.txt")), long_text());
    // A disc without the additions has short names in upper case.
    let plain = sample("plain.iso");
    assert_eq!(names(&plain), ["DOCS", "EMPTY", "HELLO.TXT"]);
    assert_eq!(text(&plain.join("DOCS/LETTER.TXT")), "Dear Anna\n");
    assert_eq!(text(&plain.join("DOCS/LONG.TXT")), long_text());
    let lzh = sample("stored.lzh");
    assert_eq!(names(&lzh), ["docs", "hello.txt"]);
    assert_eq!(text(&lzh.join("docs/letter.txt")), "Dear Anna\n");
    // One packed file is a folder with that file in it.
    let gz = sample("hello.txt.gz");
    assert_eq!(names(&gz), ["hello.txt"]);
    assert_eq!(text(&gz.join("hello.txt")), "Hello from the archive\n");
}

#[test]
fn an_archive_in_an_archive_opens_the_same_way() {
    // A Debian package: an `ar` archive that holds a packed tape archive.
    let deb = sample("sample.deb");
    assert_eq!(names(&deb), ["data.tar.gz", "debian-binary"]);
    let data = deb.join("data.tar.gz");
    assert_eq!(names(&data), ["docs", "hello.txt"]);
    assert_eq!(text(&data.join("docs/letter.txt")), "Dear Anna\n");
    let out = tempfile::tempdir().unwrap();
    clean(Job::Copy {
        from: vec![data.join("docs/long.txt")],
        to: out.path().to_owned(),
        how: Clash::Skip.into(),
    });
    assert_eq!(
        fs::read_to_string(out.path().join("long.txt")).unwrap(),
        long_text()
    );
    // It cannot be changed, and says which archive is in the way.
    let said = done(Job::Delete(vec![data.join("hello.txt")]));
    assert!(
        said.errors[0].contains("data.tar.gz can only be read"),
        "{said:?}"
    );
}

#[test]
fn what_a_file_is_shows_in_its_name_or_in_how_it_starts() {
    assert_eq!(Format::of_name("Photos.ZIP"), Some(Format::Zip));
    assert_eq!(
        Format::of_name("src.tar.gz"),
        Some(Format::Tar(Some(Pack::Gz)))
    );
    assert_eq!(
        Format::of_name("notes.txt.gz"),
        Some(Format::Packed(Pack::Gz))
    );
    assert_eq!(Format::of_name("disc.iso"), Some(Format::Iso));
    // A document is not gone into with Enter, though it is a ZIP inside.
    assert_eq!(Format::of_name("report.docx"), None);
    assert_eq!(Format::of_name("notes.txt"), None);
    // Asked for by its path, it opens all the same.
    let dir = tempfile::tempdir().unwrap();
    let docx = dir.path().join("report.docx");
    fs::copy(sample("sample.zip"), &docx).unwrap();
    assert_eq!(names(&docx), ["docs", "empty", "hello.txt"]);
    // So does an archive under a name that says nothing, of any kind.
    for (name, format) in [
        ("sample.7z", Format::SevenZ),
        ("sample.rar", Format::Rar),
        ("sample.tar", Format::Tar(None)),
        ("sample.tar.xz", Format::Tar(Some(Pack::Xz))),
        ("sample.xar", Format::Xar),
        ("rockridge.iso", Format::Iso),
        ("sample.cab", Format::Cab),
        ("stored.lzh", Format::Lzh),
        ("sample.a", Format::Ar),
        ("sample.cpio", Format::Cpio),
    ] {
        let unnamed = dir.path().join("unnamed");
        fs::copy(sample(name), &unnamed).unwrap();
        assert_eq!(Format::of_file(&unnamed), Some(format), "{name}");
    }
    // A file that is no archive is a file.
    let plain = dir.path().join("notes.txt");
    fs::write(&plain, "hello").unwrap();
    let said = list::read(&plain).unwrap_err();
    assert!(said.contains("is a file, not a folder"), "{said}");
    let said = list::read(&sample("sample.zip").join("nowhere")).unwrap_err();
    assert!(said.contains("is not there any more"), "{said}");
}

/// A folder with files to pack, and an empty folder `out`.
fn work() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    fs::write(at.join("a.txt"), "alpha").unwrap();
    fs::write(at.join("b.txt"), "beta").unwrap();
    fs::create_dir_all(at.join("docs/tax")).unwrap();
    fs::write(at.join("docs/letter.txt"), "Dear Anna").unwrap();
    fs::write(at.join("docs/tax/2026.csv"), "1,2,3").unwrap();
    fs::create_dir(at.join("out")).unwrap();
    dir
}

/// Packs `a.txt` and `docs` of [`work`] into `new.zip`.
fn packed(at: &Path) -> PathBuf {
    let zip = at.join("new.zip");
    let job = Job::Pack {
        from: vec![at.join("a.txt"), at.join("docs")],
        to: zip.clone(),
    };
    assert_eq!(job.title(), "Pack 2 items into new.zip");
    let out = clean(job.clone());
    assert_eq!(out.summary(&job), "Packed 2 items into new.zip");
    assert_eq!(out.made, std::slice::from_ref(&zip));
    zip
}

#[test]
fn files_are_packed_into_a_new_zip_archive() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    assert_eq!(names(&zip), ["docs", "a.txt"]);
    assert_eq!(names(&zip.join("docs")), ["tax", "letter.txt"]);
    assert_eq!(text(&zip.join("docs/tax/2026.csv")), "1,2,3");
    // The disk still has what was packed.
    assert!(at.join("a.txt").exists());
    // A name that is taken is not packed over.
    let again = done(Job::Pack {
        from: vec![at.join("b.txt")],
        to: zip.clone(),
    });
    assert!(again.errors[0].contains("already there"), "{again:?}");
    assert_eq!(names(&zip), ["docs", "a.txt"]);
}

#[test]
fn a_zip_archive_is_changed_like_a_folder() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);

    // A new folder, and a file copied into it.
    let made = clean(Job::NewFolder {
        dir: zip.clone(),
        name: "new".into(),
    });
    assert_eq!(made.made, [zip.join("new")]);
    let copied = clean(Job::Copy {
        from: vec![at.join("b.txt")],
        to: zip.join("new"),
        how: Clash::Skip.into(),
    });
    assert_eq!(copied.made, [zip.join("new/b.txt")]);
    assert_eq!(names(&zip), ["docs", "new", "a.txt"]);
    assert_eq!(text(&zip.join("new/b.txt")), "beta");

    // A rename, of a file and of a folder with what is in it.
    clean(Job::Rename {
        path: zip.join("a.txt"),
        name: "first.txt".into(),
    });
    clean(Job::Rename {
        path: zip.join("docs"),
        name: "papers".into(),
    });
    assert_eq!(names(&zip), ["new", "papers", "first.txt"]);
    assert_eq!(text(&zip.join("papers/tax/2026.csv")), "1,2,3");
    let taken = done(Job::Rename {
        path: zip.join("first.txt"),
        name: "new".into(),
    });
    assert!(
        taken.errors[0].contains("new is already there"),
        "{taken:?}"
    );

    // A move inside the archive, and one out of it.
    clean(Job::Move {
        from: vec![zip.join("first.txt")],
        to: zip.join("papers"),
        how: Clash::Skip.into(),
    });
    assert_eq!(names(&zip), ["new", "papers"]);
    assert_eq!(text(&zip.join("papers/first.txt")), "alpha");
    clean(Job::Move {
        from: vec![zip.join("papers/tax")],
        to: at.join("out"),
        how: Clash::Skip.into(),
    });
    assert_eq!(
        fs::read_to_string(at.join("out/tax/2026.csv")).unwrap(),
        "1,2,3"
    );
    assert_eq!(names(&zip.join("papers")), ["first.txt", "letter.txt"]);

    // A move into it takes the file away from the disk.
    clean(Job::Move {
        from: vec![at.join("b.txt")],
        to: zip.clone(),
        how: Clash::Skip.into(),
    });
    assert!(!at.join("b.txt").exists());
    assert_eq!(text(&zip.join("b.txt")), "beta");

    // Deleting, a file and a folder with what is in it.
    let gone = clean(Job::Delete(vec![zip.join("b.txt"), zip.join("papers")]));
    assert_eq!(gone.done, 2);
    assert_eq!(names(&zip), ["new"]);
    // There is no trash in an archive, and nothing is deleted instead.
    let said = done(Job::Trash(vec![zip.join("new")]));
    assert!(said.errors[0].contains("there is no trash"), "{said:?}");
    assert_eq!(names(&zip), ["new"]);

    // What is left is an archive any program reads: no file beside it
    // is left over from the changes.
    let beside: Vec<_> = (fs::read_dir(at).unwrap())
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("ffss"))
        .collect();
    assert!(beside.is_empty(), "{beside:?}");
    let read = ::zip::ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
    let mut inside: Vec<_> = read.file_names().map(|n| n.unwrap().into_owned()).collect();
    inside.sort();
    assert_eq!(inside, ["new/", "new/b.txt"]);
}

#[test]
fn only_a_newer_file_takes_the_place_of_the_one_in_the_archive() {
    let dir = work();
    let at = dir.path();
    let aged = |path: &Path, secs: u64| {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    // Packed as it was in 2001.
    aged(&at.join("a.txt"), 1_000_000_000);
    let zip = packed(at);
    let newer = |from: PathBuf, to: &Path| Job::Copy {
        from: vec![from],
        to: to.to_owned(),
        how: Clash::Newer.into(),
    };
    // One from 1990 does not take its place, and one from 2017 does.
    fs::write(at.join("a.txt"), "older").unwrap();
    aged(&at.join("a.txt"), 650_000_000);
    let out = clean(newer(at.join("a.txt"), &zip));
    assert_eq!((out.done, out.skipped), (0, 1));
    assert_eq!(text(&zip.join("a.txt")), "alpha");
    fs::write(at.join("a.txt"), "newer").unwrap();
    aged(&at.join("a.txt"), 1_500_000_000);
    let out = clean(newer(at.join("a.txt"), &zip));
    assert_eq!((out.done, out.skipped), (1, 0));
    assert_eq!(text(&zip.join("a.txt")), "newer");
    // Out of the archive it is the same: the file on the disk stays
    // while it is not older.
    let out = clean(newer(zip.join("a.txt"), at));
    assert_eq!((out.done, out.skipped), (0, 1));
    fs::write(at.join("a.txt"), "old again").unwrap();
    aged(&at.join("a.txt"), 650_000_000);
    clean(newer(zip.join("a.txt"), at));
    assert_eq!(fs::read_to_string(at.join("a.txt")).unwrap(), "newer");
    // A folder into a folder is left alone, and said.
    let out = done(newer(at.join("docs"), &zip));
    assert_eq!(out.done, 0);
    assert!(out.errors[0].contains("cannot be picked out"), "{out:?}");
    assert_eq!(text(&zip.join("docs/letter.txt")), "Dear Anna");
}

#[test]
fn a_name_that_is_in_the_archive_is_skipped_replaced_or_kept_beside() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    fs::write(at.join("a.txt"), "another alpha").unwrap();
    fs::write(at.join("docs/letter.txt"), "Dear Bob").unwrap();
    fs::write(at.join("docs/new.txt"), "new").unwrap();
    fs::remove_file(at.join("docs/tax/2026.csv")).unwrap();
    let from = vec![at.join("a.txt"), at.join("docs")];
    assert_eq!(ops::clashes(&from, &zip), ["a.txt", "docs"]);
    assert!(ops::clashes(&from, &zip.join("docs")).is_empty());

    let copy = |clash: Clash| Job::Copy {
        from: from.clone(),
        to: zip.clone(),
        how: clash.into(),
    };
    let skipped = clean(copy(Clash::Skip));
    assert_eq!((skipped.done, skipped.skipped), (0, 2));
    assert_eq!(text(&zip.join("a.txt")), "alpha");

    let both = clean(copy(Clash::KeepBoth));
    assert_eq!(both.made, [zip.join("a (2).txt"), zip.join("docs (2)")]);
    assert_eq!(text(&zip.join("a.txt")), "alpha");
    assert_eq!(text(&zip.join("a (2).txt")), "another alpha");
    assert_eq!(text(&zip.join("docs (2)/new.txt")), "new");

    // A file takes the place of the file; a folder is put into the
    // folder, and what was only in the archive stays.
    clean(copy(Clash::Replace));
    assert_eq!(text(&zip.join("a.txt")), "another alpha");
    assert_eq!(text(&zip.join("docs/letter.txt")), "Dear Bob");
    assert_eq!(text(&zip.join("docs/new.txt")), "new");
    assert_eq!(text(&zip.join("docs/tax/2026.csv")), "1,2,3");
    // Copying out asks the same.
    let back = vec![zip.join("a.txt")];
    assert_eq!(ops::clashes(&back, at), ["a.txt"]);
    fs::write(at.join("a.txt"), "on the disk").unwrap();
    let out = clean(Job::Copy {
        from: back.clone(),
        to: at.to_owned(),
        how: Clash::KeepBoth.into(),
    });
    assert_eq!(out.made, [at.join("a (2).txt")]);
    assert_eq!(fs::read_to_string(at.join("a.txt")).unwrap(), "on the disk");
    clean(Job::Copy {
        from: back,
        to: at.to_owned(),
        how: Clash::Replace.into(),
    });
    assert_eq!(
        fs::read_to_string(at.join("a.txt")).unwrap(),
        "another alpha"
    );
}

#[test]
fn a_zip_archive_in_a_zip_archive_is_changed_and_put_back() {
    let dir = work();
    let at = dir.path();
    let inner = packed(at);
    // The archive goes into another one, and that into a third.
    for outer in ["outer.zip", "outermost.zip"] {
        clean(Job::Pack {
            from: vec![at.join("new.zip"), at.join("b.txt")],
            to: at.join(outer),
        });
        fs::rename(at.join(outer), at.join("new.zip")).unwrap();
    }
    fs::remove_file(at.join("b.txt")).unwrap();
    let outermost = inner;
    let deep = outermost.join("new.zip/new.zip");
    assert_eq!(names(&outermost), ["b.txt", "new.zip"]);
    assert_eq!(names(&deep), ["docs", "a.txt"]);
    assert_eq!(text(&deep.join("docs/letter.txt")), "Dear Anna");

    // A change deep inside is in the file on the disk afterwards.
    clean(Job::Rename {
        path: deep.join("a.txt"),
        name: "renamed.txt".into(),
    });
    fs::write(at.join("c.txt"), "gamma").unwrap();
    clean(Job::Copy {
        from: vec![at.join("c.txt")],
        to: deep.join("docs"),
        how: Clash::Skip.into(),
    });
    clean(Job::Delete(vec![deep.join("docs/tax")]));
    assert_eq!(names(&deep), ["docs", "renamed.txt"]);
    assert_eq!(names(&deep.join("docs")), ["c.txt", "letter.txt"]);
    // Read as another program would: unpacked level by level.
    let mut bytes = fs::read(&outermost).unwrap();
    for _ in 0..2 {
        let mut zip = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut inner = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name("new.zip").unwrap(), &mut inner).unwrap();
        bytes = inner;
    }
    let mut zip = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut found: Vec<_> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    found.sort();
    assert_eq!(
        found,
        ["docs/", "docs/c.txt", "docs/letter.txt", "renamed.txt"]
    );
    let mut renamed = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("renamed.txt").unwrap(), &mut renamed).unwrap();
    assert_eq!(renamed, "alpha");

    // From one archive into another, without the disk in between.
    clean(Job::Copy {
        from: vec![sample("sample.7z").join("docs/long.txt")],
        to: deep.clone(),
        how: Clash::Skip.into(),
    });
    assert_eq!(text(&deep.join("long.txt")), long_text());
}

#[test]
fn an_archive_that_can_only_be_read_is_left_as_it_is() {
    let dir = work();
    let at = dir.path();
    for name in ["sample.rar", "sample.7z", "sample.tar.gz", "rockridge.iso"] {
        let archive = at.join(name);
        fs::copy(sample(name), &archive).unwrap();
        let before = fs::read(&archive).unwrap();
        let jobs = [
            Job::Delete(vec![archive.join("hello.txt")]),
            Job::Rename {
                path: archive.join("hello.txt"),
                name: "x.txt".into(),
            },
            Job::NewFolder {
                dir: archive.clone(),
                name: "x".into(),
            },
            Job::Copy {
                from: vec![at.join("a.txt")],
                to: archive.join("docs"),
                how: Clash::Skip.into(),
            },
            Job::Move {
                from: vec![archive.join("hello.txt")],
                to: at.join("out"),
                how: Clash::Skip.into(),
            },
        ];
        for job in jobs {
            let out = done(job.clone());
            assert_eq!(out.done, 0, "{name}: {job:?}");
            let said = &out.errors[0];
            assert!(
                said.contains(&format!("{name} can only be read")),
                "{name}: {said}"
            );
        }
        assert_eq!(fs::read(&archive).unwrap(), before, "{name}");
        assert!(!at.join("out/hello.txt").exists());
        assert!(at.join("a.txt").exists());
    }
}

#[test]
fn a_change_that_is_stopped_leaves_the_archive_as_it_was() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    let before = fs::read(&zip).unwrap();
    let progress = Progress::default();
    progress.stop.store(true, Relaxed);
    let out = ops::run(
        &Job::Copy {
            from: vec![at.join("b.txt")],
            to: zip.clone(),
            how: Clash::Skip.into(),
        },
        &progress,
    );
    assert!(out.stopped, "{out:?}");
    assert_eq!(fs::read(&zip).unwrap(), before);
    let out = ops::run(
        &Job::Copy {
            from: vec![zip.join("docs")],
            to: at.join("out"),
            how: Clash::Skip.into(),
        },
        &progress,
    );
    assert!(out.stopped, "{out:?}");
    assert!(!at.join("out/docs/letter.txt").exists());
}

#[test]
fn a_path_that_leads_out_of_an_archive_is_not_followed() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("in");
    fs::create_dir(&at).unwrap();
    let zip = at.join("trap.zip");
    let mut writer = ::zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    let plain = ::zip::write::SimpleFileOptions::default();
    for name in ["../evil.txt", "/abs.txt", "ok/../../evil2.txt", "good.txt"] {
        writer.start_file(name, plain).unwrap();
        writer.write_all(b"data").unwrap();
    }
    writer.finish().unwrap();
    // `/abs.txt` is a file at the top of the archive, not of the disk.
    assert_eq!(names(&zip), ["abs.txt", "good.txt"]);
    let out = at.join("out");
    fs::create_dir(&out).unwrap();
    clean(Job::Copy {
        from: vec![zip.join("abs.txt"), zip.join("good.txt")],
        to: out.clone(),
        how: Clash::Skip.into(),
    });
    assert!(out.join("abs.txt").exists());
    assert!(!dir.path().join("evil.txt").exists());
    assert!(!dir.path().join("evil2.txt").exists());
    // A change keeps what it cannot name where it was.
    clean(Job::Delete(vec![zip.join("good.txt")]));
    let read = ::zip::ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
    assert_eq!(read.len(), 3);
}

#[test]
fn a_file_is_unpacked_to_be_opened_by_another_program() {
    let at = sample("sample.7z").join("docs/letter.txt");
    let unpacked = fetch(&at).unwrap();
    assert_eq!(unpacked.file_name().unwrap(), "letter.txt");
    assert_eq!(fs::read_to_string(&unpacked).unwrap(), "Dear Anna\n");
    assert!(is_inside(&at));
    assert!(exists(&at));
    assert!(!exists(&sample("sample.7z").join("docs/nowhere.txt")));
    assert!(!is_inside(&sample("sample.7z")));
    let said = fetch(&sample("sample.7z").join("nowhere.txt")).unwrap_err();
    assert!(said.contains("is not there any more"), "{said}");
}
