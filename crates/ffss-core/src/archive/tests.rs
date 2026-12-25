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
        Preview::Text { text, .. } => text.to_string(),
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
        let changes = Format::of_name(name).is_some_and(Format::writable);
        assert_eq!(within.read_only.is_none(), changes, "{name}");
        let kept = ["zip", "7z", "tar", "gz", "bz2", "xz", "zst", "lz4", "lz"];
        let ending = name.rsplit('.').next().unwrap();
        assert_eq!(changes, kept.contains(&ending), "{name}");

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
        (said.errors[0]).contains("data.tar.gz is inside sample.deb, which can only be read"),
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
    packed_as(at, "new.zip")
}

/// Packs `a.txt` and `docs` of [`work`] into an archive of this name.
fn packed_as(at: &Path, name: &str) -> PathBuf {
    let archive = at.join(name);
    let job = Job::Pack {
        from: vec![at.join("a.txt"), at.join("docs")],
        to: archive.clone(),
    };
    assert_eq!(job.title(), format!("Pack 2 items into {name}"));
    let out = clean(job.clone());
    assert_eq!(out.summary(&job), format!("Packed 2 items into {name}"));
    assert_eq!(out.made, std::slice::from_ref(&archive));
    archive
}

/// The kinds of archive that are made and changed, by a name of each.
const MADE: [&str; 11] = [
    "new.zip",
    "new.7z",
    "new.tar",
    "new.tar.gz",
    "new.tgz",
    "new.tar.xz",
    "new.tar.zst",
    "new.tar.bz2",
    "new.tar.lz4",
    "new.tar.lz",
    "new.cb7",
];

/// What the system's `tar` lists in the archive `file`, in order, where
/// there is one that reads it. The test is of what other programs make
/// of an archive ffss wrote.
#[cfg(unix)]
fn tar_lists(file: &Path) -> Option<Vec<String>> {
    let out = std::process::Command::new("tar")
        .arg("-tf")
        .arg(file)
        .output()
        .ok()?;
    out.status.success().then(|| {
        let mut names: Vec<String> = (String::from_utf8_lossy(&out.stdout).lines())
            .map(str::to_owned)
            .collect();
        names.sort();
        names
    })
}

#[test]
fn files_are_packed_into_every_kind_that_is_made() {
    let dir = work();
    let at = dir.path();
    for ending in MAKES {
        assert!(
            MADE.contains(&format!("new{ending}").as_str()),
            "{ending} is not tried"
        );
    }
    for name in MADE {
        let archive = packed_as(at, name);
        assert_eq!(names(&archive), ["docs", "a.txt"], "{name}");
        assert_eq!(names(&archive.join("docs")), ["tax", "letter.txt"]);
        assert_eq!(text(&archive.join("docs/tax/2026.csv")), "1,2,3", "{name}");
        // It is the kind its name says, not a ZIP archive by that name.
        let by_start = fs::read(&archive).unwrap();
        assert_eq!(
            Format::of_start(&by_start).map(|f| matches!(f, Format::Zip)),
            Some(name.ends_with(".zip")),
            "{name}"
        );
        // A file keeps the time it was changed at.
        let listing = list::read(&archive).unwrap();
        let a = listing.entries.iter().find(|e| e.name == "a.txt").unwrap();
        let on_disk = fs::metadata(at.join("a.txt")).unwrap().modified().unwrap();
        let off = match a.modified.expect(name).duration_since(on_disk) {
            Ok(later) => later,
            Err(earlier) => earlier.duration(),
        };
        assert!(off < Duration::from_secs(3), "{name}: {off:?}");
        #[cfg(unix)]
        if name.contains(".tar")
            && let Some(listed) = tar_lists(&archive)
        {
            let all = [
                "a.txt",
                "docs/",
                "docs/letter.txt",
                "docs/tax/",
                "docs/tax/2026.csv",
            ];
            assert_eq!(listed, all, "{name}");
        }
    }
    // A name that says no kind ffss makes is not packed into.
    let said = done(Job::Pack {
        from: vec![at.join("a.txt")],
        to: at.join("new.rar"),
    });
    assert!(
        said.errors[0].contains("cannot make that kind of archive"),
        "{said:?}"
    );
    assert!(!at.join("new.rar").exists());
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
fn an_archive_is_changed_like_a_folder() {
    for name in MADE {
        let dir = work();
        changed_like_a_folder(dir.path(), name);
    }
}

fn changed_like_a_folder(at: &Path, name: &str) {
    let zip = packed_as(at, name);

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
    #[cfg(unix)]
    if name.contains(".tar")
        && let Some(listed) = tar_lists(&zip)
    {
        assert_eq!(listed, ["new/", "new/b.txt"], "{name}");
    }
    if !name.ends_with(".zip") {
        return;
    }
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
    for name in [
        "sample.rar",
        "sample.tar.lzma",
        "sample.cab",
        "rockridge.iso",
    ] {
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

#[test]
fn an_archive_another_program_made_is_changed_and_keeps_the_rest() {
    let dir = work();
    let at = dir.path();
    for name in ["sample.tar", "sample.tar.gz", "sample.tar.zst", "sample.7z"] {
        let archive = at.join(name);
        fs::copy(sample(name), &archive).unwrap();
        clean(Job::Rename {
            path: archive.join("docs"),
            name: "papers".into(),
        });
        clean(Job::Delete(vec![archive.join("hello.txt")]));
        clean(Job::Copy {
            from: vec![at.join("a.txt")],
            to: archive.join("papers/tax"),
            how: Clash::Skip.into(),
        });
        assert_eq!(names(&archive), ["empty", "papers"], "{name}");
        assert_eq!(names(&archive.join("papers/tax")), ["2026.csv", "a.txt"]);
        assert_eq!(text(&archive.join("papers/tax/a.txt")), "alpha", "{name}");
        // What stayed is what it was, and as old as it was.
        let out = at.join("out").join(name);
        fs::create_dir(&out).unwrap();
        clean(Job::Copy {
            from: vec![archive.join("papers")],
            to: out.clone(),
            how: Clash::Skip.into(),
        });
        let long = out.join("papers/long.txt");
        assert_eq!(fs::read_to_string(&long).unwrap(), long_text(), "{name}");
        let day = UNIX_EPOCH + Duration::from_secs(1_772_600_000);
        let modified = fs::metadata(&long).unwrap().modified().unwrap();
        let off = match modified.duration_since(day) {
            Ok(later) => later,
            Err(earlier) => earlier.duration(),
        };
        assert!(off < Duration::from_secs(2 * 24 * 3600), "{name}: {off:?}");
    }
}

#[test]
fn a_link_in_a_tape_archive_stays_a_link_when_the_archive_changes() {
    let dir = work();
    let at = dir.path();
    let archive = at.join("links.tar");
    let mut new = ::tar::Builder::new(fs::File::create(&archive).unwrap());
    new.append_path_with_name(at.join("a.txt"), "data/a.txt")
        .unwrap();
    let mut link = ::tar::Header::new_gnu();
    link.set_entry_type(::tar::EntryType::Symlink);
    link.set_size(0);
    new.append_link(&mut link.clone(), "data/soft", "a.txt")
        .unwrap();
    link.set_entry_type(::tar::EntryType::Link);
    new.append_link(&mut link, "data/hard", "data/a.txt")
        .unwrap();
    new.into_inner().unwrap();

    clean(Job::Rename {
        path: archive.join("data"),
        name: "kept".into(),
    });
    clean(Job::Copy {
        from: vec![at.join("b.txt")],
        to: archive.clone(),
        how: Clash::Skip.into(),
    });
    let mut read = ::tar::Archive::new(fs::File::open(&archive).unwrap());
    let found: Vec<_> = (read.entries().unwrap())
        .map(|entry| {
            let entry = entry.unwrap();
            let path = entry.path().unwrap().to_string_lossy().into_owned();
            let to = entry.link_name().unwrap();
            let to = to.map(|to| to.to_string_lossy().into_owned());
            (path, entry.header().entry_type(), to)
        })
        .collect();
    let (soft, hard) = (::tar::EntryType::Symlink, ::tar::EntryType::Link);
    assert_eq!(
        found,
        [
            ("kept/a.txt".to_owned(), ::tar::EntryType::Regular, None),
            ("kept/soft".to_owned(), soft, Some("a.txt".to_owned())),
            // The other name of a file follows the file to its new path.
            ("kept/hard".to_owned(), hard, Some("kept/a.txt".to_owned())),
            ("b.txt".to_owned(), ::tar::EntryType::Regular, None),
        ]
    );
}

#[test]
fn an_archive_in_an_archive_of_another_kind_is_changed_and_put_back() {
    let dir = work();
    let at = dir.path();
    // A packed tape archive in a 7z archive in a ZIP archive.
    let inner = packed_as(at, "inner.tar.gz");
    clean(Job::Pack {
        from: vec![inner],
        to: at.join("middle.7z"),
    });
    clean(Job::Pack {
        from: vec![at.join("middle.7z")],
        to: at.join("outer.zip"),
    });
    fs::remove_file(at.join("middle.7z")).unwrap();
    fs::remove_file(at.join("inner.tar.gz")).unwrap();
    let deep = at.join("outer.zip/middle.7z/inner.tar.gz");
    assert_eq!(names(&deep), ["docs", "a.txt"]);
    clean(Job::Copy {
        from: vec![at.join("b.txt")],
        to: deep.join("docs"),
        how: Clash::Skip.into(),
    });
    clean(Job::Delete(vec![deep.join("a.txt")]));
    assert_eq!(names(&deep), ["docs"]);
    assert_eq!(text(&deep.join("docs/b.txt")), "beta");
    // The file on the disk holds it, read as if for the first time.
    fs::rename(at.join("outer.zip"), at.join("again.zip")).unwrap();
    let deep = at.join("again.zip/middle.7z/inner.tar.gz");
    assert_eq!(names(&deep.join("docs")), ["tax", "b.txt", "letter.txt"]);
}

#[test]
fn a_change_that_is_stopped_leaves_any_kind_of_archive_as_it_was() {
    let dir = work();
    let at = dir.path();
    for name in ["new.7z", "new.tar", "new.tar.zst", "new.tar.xz"] {
        let archive = packed_as(at, name);
        let before = fs::read(&archive).unwrap();
        let progress = Progress::default();
        progress.stop.store(true, Relaxed);
        let out = ops::run(
            &Job::Copy {
                from: vec![at.join("b.txt")],
                to: archive.clone(),
                how: Clash::Skip.into(),
            },
            &progress,
        );
        assert!(out.stopped, "{name}: {out:?}");
        assert_eq!(fs::read(&archive).unwrap(), before, "{name}");
        // One that fails does too: a folder cannot take the place of a
        // file.
        fs::create_dir(at.join("in")).unwrap();
        fs::create_dir(at.join("in/a.txt")).unwrap();
        let out = done(Job::Copy {
            from: vec![at.join("in/a.txt")],
            to: archive.clone(),
            how: Clash::Replace.into(),
        });
        assert_eq!(out.done, 0, "{name}: {out:?}");
        assert_eq!(fs::read(&archive).unwrap(), before, "{name}");
        fs::remove_dir_all(at.join("in")).unwrap();
        let left: Vec<_> = (fs::read_dir(at).unwrap())
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("ffss"))
            .collect();
        assert!(left.is_empty(), "{name}: {left:?}");
    }
}

/// The password of the locked archives the tests make and read.
const PASSWORD: &str = "open sesame";

/// Whether `archive` asked for its password since this was last asked,
/// and whether it said the one it had was wrong.
fn asked_for(archive: &Path) -> Option<bool> {
    let (all, _) = asked_since(0);
    let mine = all.iter().find(|ask| ask.archive == archive)?;
    lock::answered(archive);
    Some(mine.wrong)
}

/// A ZIP archive locked with AES, a 7z archive with locked files, one
/// with its names locked too, and the same two of RAR: each holds
/// `hello.txt` and `docs/letter.txt`.
fn locked_archives(at: &Path) -> Vec<PathBuf> {
    use std::io::Write as _;
    let files = [
        ("hello.txt", "Hello from the archive\n"),
        ("docs/letter.txt", "Dear Anna\n"),
    ];
    let zip = at.join("aes.zip");
    let mut new = ::zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    let options = ::zip::write::SimpleFileOptions::default()
        .with_aes_encryption(::zip::AesMode::Aes256, PASSWORD);
    for (name, text) in files {
        new.start_file(name, options).unwrap();
        new.write_all(text.as_bytes()).unwrap();
    }
    new.finish().unwrap();
    let mut all = vec![zip];

    for (name, names_too) in [("files.7z", false), ("names.7z", true)] {
        use sevenz_rust2::encoder_options::AesEncoderOptions;
        let archive = at.join(name);
        let mut new = sevenz_rust2::ArchiveWriter::create(&archive).unwrap();
        new.set_content_methods(vec![
            AesEncoderOptions::new(PASSWORD.into()).into(),
            sevenz_rust2::EncoderMethod::LZMA2.into(),
        ]);
        new.set_encrypt_header(names_too);
        for (name, text) in files {
            let entry = sevenz_rust2::ArchiveEntry::new_file(name);
            new.push_archive_entry(entry, Some(text.as_bytes()))
                .unwrap();
        }
        new.finish().unwrap();
        all.push(archive);
    }

    for (name, names_too) in [("files.rar", false), ("names.rar", true)] {
        let archive = at.join(name);
        let options = rar_rs::WriterOptions::new()
            .password(PASSWORD)
            .encrypt_headers(names_too);
        let mut new = rar_rs::ArchiveWriter::create_with(&archive, options).unwrap();
        for (name, text) in files {
            new.add_bytes(name, text.as_bytes(), Default::default())
                .unwrap();
        }
        new.finish().unwrap();
        all.push(archive);
    }
    all
}

#[test]
fn a_locked_archive_opens_once_its_password_is_typed() {
    let dir = work();
    let at = dir.path();
    let mut all = locked_archives(at);
    // The one Info-ZIP locked, the old way of ZIP.
    fs::copy(sample("locked.zip"), at.join("locked.zip")).unwrap();
    all.push(at.join("locked.zip"));
    for archive in all {
        let name = archive.file_name().unwrap().to_string_lossy().into_owned();
        let hello = archive.join("hello.txt");
        // Where the names are locked too, nothing shows; elsewhere the
        // names do, and the files do not open.
        let said = match name.starts_with("names.") {
            true => list::read(&archive).unwrap_err(),
            false => {
                assert_eq!(names(&archive), ["docs", "hello.txt"], "{name}");
                preview::read(&hello).unwrap_err()
            }
        };
        assert!(
            said.contains("it is locked with a password"),
            "{name}: {said}"
        );
        assert_eq!(asked_for(&archive), Some(false), "{name}");
        // Asked once for each time it was read.
        assert_eq!(asked_for(&archive), None, "{name}");
        let copy = Job::Copy {
            from: vec![archive.join("docs")],
            to: at.join("out"),
            how: Clash::Replace.into(),
        };
        if !name.starts_with("names.") {
            let out = done(copy.clone());
            assert_eq!(out.errors.len(), 1, "{name}: {out:?}");
            assert!(out.errors[0].contains("locked with a password"), "{out:?}");
            assert!(!at.join("out/docs/letter.txt").exists(), "{name}");
            assert_eq!(asked_for(&archive), Some(false), "{name}");
        }

        // A password that is not the right one is not kept.
        assert_eq!(unlock(&archive, "open says me"), Ok(false), "{name}");
        assert_eq!(unlock(&archive, ""), Ok(false), "{name}");
        assert!(preview::read(&hello).is_err(), "{name}");
        asked_for(&archive);

        assert_eq!(unlock(&archive, PASSWORD), Ok(true), "{name}");
        assert_eq!(names(&archive), ["docs", "hello.txt"], "{name}");
        assert_eq!(text(&hello), "Hello from the archive\n", "{name}");
        clean(copy);
        assert_eq!(
            fs::read_to_string(at.join("out/docs/letter.txt")).unwrap(),
            "Dear Anna\n",
            "{name}"
        );
        assert_eq!(asked_for(&archive), None, "{name}");
        fs::remove_dir_all(at.join("out/docs")).unwrap();

        // Forgotten, it is locked again.
        forget(&archive);
        assert!(preview::read(&hello).is_err(), "{name}");
        asked_for(&archive);
    }
}

#[test]
fn what_comes_into_a_locked_archive_is_locked_with_its_password() {
    let dir = work();
    let at = dir.path();
    for archive in locked_archives(at) {
        let name = archive.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".rar") {
            continue;
        }
        let before = fs::read(&archive).unwrap();
        let copy = Job::Copy {
            from: vec![at.join("a.txt")],
            to: archive.join("docs"),
            how: Clash::Skip.into(),
        };
        // Without the password nothing comes in.
        if !name.starts_with("names.") {
            let out = done(copy.clone());
            assert!(
                out.errors[0].contains("it is locked with a password"),
                "{name}: {out:?}"
            );
            assert_eq!(asked_for(&archive), Some(false), "{name}");
            assert_eq!(fs::read(&archive).unwrap(), before, "{name}");
        }
        assert_eq!(unlock(&archive, PASSWORD), Ok(true), "{name}");
        clean(copy);
        clean(Job::Rename {
            path: archive.join("hello.txt"),
            name: "hi.txt".into(),
        });
        assert_eq!(names(&archive), ["docs", "hi.txt"], "{name}");
        assert_eq!(text(&archive.join("docs/a.txt")), "alpha", "{name}");
        assert_eq!(text(&archive.join("hi.txt")), "Hello from the archive\n");

        // Read without the password, the new file is as locked as the
        // old ones.
        forget(&archive);
        if name.ends_with(".zip") {
            let mut zip = ::zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
            for i in 0..zip.len() {
                let entry = zip.by_index_raw(i).unwrap();
                assert!(
                    entry.encrypted() || entry.is_dir(),
                    "{}",
                    entry.name().unwrap()
                );
            }
        }
        if name.ends_with(".7z") {
            let read = sevenz_rust2::ArchiveReader::open(&archive, Default::default());
            // The names are locked if they were.
            assert_eq!(read.is_err(), name.starts_with("names."), "{name}");
            if let Ok(mut read) = read {
                assert!(read.read_file("docs/a.txt").is_err(), "{name}");
            }
        }
        let said = preview::read(&archive.join("docs/a.txt")).unwrap_err();
        assert!(
            said.contains("it is locked with a password"),
            "{name}: {said}"
        );
        asked_for(&archive);
    }
}

#[test]
fn a_new_archive_that_is_given_a_password_is_locked_from_the_first_file() {
    let dir = work();
    let at = dir.path();
    for name in ["safe.zip", "safe.7z"] {
        let archive = at.join(name);
        lock_new(&archive, PASSWORD);
        clean(Job::Pack {
            from: vec![at.join("a.txt"), at.join("docs")],
            to: archive.clone(),
        });
        // Who made it reads it without being asked.
        assert_eq!(names(&archive), ["docs", "a.txt"], "{name}");
        assert_eq!(text(&archive.join("docs/letter.txt")), "Dear Anna");
        assert_eq!(asked_for(&archive), None, "{name}");
        // What comes in later is locked too, without asking again that
        // it be.
        clean(Job::Copy {
            from: vec![at.join("b.txt")],
            to: archive.clone(),
            how: Clash::Skip.into(),
        });

        // Read as another program reads it: nothing opens without the
        // password, and all of it with.
        forget(&archive);
        if name.ends_with(".zip") {
            let mut zip = ::zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
            for i in 0..zip.len() {
                let (locked, folder, entry) = {
                    let entry = zip.by_index_raw(i).unwrap();
                    let name = entry.name().unwrap().into_owned();
                    (entry.encrypted(), entry.is_dir(), name)
                };
                assert!(locked || folder, "{entry}");
                assert!(folder || zip.by_index(i).is_err(), "{entry}");
            }
            let mut a = String::new();
            let mut entry = zip.by_name_decrypt("a.txt", PASSWORD.as_bytes()).unwrap();
            std::io::Read::read_to_string(&mut entry, &mut a).unwrap();
            assert_eq!(a, "alpha");
        } else {
            // The names of a 7z archive are locked as well.
            assert!(sevenz_rust2::ArchiveReader::open(&archive, Default::default()).is_err());
            let mut read = sevenz_rust2::ArchiveReader::open(&archive, PASSWORD.into()).unwrap();
            assert_eq!(read.read_file("b.txt").unwrap(), b"beta");
        }
        let said = preview::read(&archive.join("a.txt")).unwrap_err();
        assert!(said.contains("locked with a password"), "{name}: {said}");
        asked_for(&archive);
        assert_eq!(unlock(&archive, PASSWORD), Ok(true), "{name}");
        assert_eq!(text(&archive.join("b.txt")), "beta", "{name}");
        forget(&archive);
    }

    // A kind that has no lock is not made, and says which kinds have.
    let archive = at.join("safe.tar.gz");
    lock_new(&archive, PASSWORD);
    let job = Job::Pack {
        from: vec![at.join("a.txt")],
        to: archive.clone(),
    };
    let said = done(job.clone());
    assert!(
        said.errors[0].contains("only a ZIP or a 7z archive can be locked"),
        "{said:?}"
    );
    assert!(!archive.exists());
    // The password does not stay behind for an archive of that name.
    clean(job);
    assert_eq!(text(&archive.join("a.txt")), "alpha");

    // Without a password an archive is as open as before.
    let open = packed_as(at, "open.zip");
    let mut zip = ::zip::ZipArchive::new(fs::File::open(&open).unwrap()).unwrap();
    assert!(zip.by_name("a.txt").is_ok());
}

#[test]
fn a_path_in_an_archive_that_is_not_there_is_not_said_to_be_renamed() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    let out = done(Job::Rename {
        path: zip.join("nowhere/x.txt"),
        name: "y.txt".into(),
    });
    assert_eq!(out.done, 0, "{out:?}");
    assert_eq!(
        out.errors,
        ["Could not rename x.txt: it is not there any more"]
    );
    assert!(out.made.is_empty());
    assert_eq!(names(&zip), ["docs", "a.txt"]);
    // One that is there is still renamed.
    clean(Job::Rename {
        path: zip.join("a.txt"),
        name: "c.txt".into(),
    });
    assert_eq!(names(&zip), ["docs", "c.txt"]);
}

/// The one thing a job could not do, said.
fn refused(job: Job) -> String {
    let out = done(job.clone());
    assert_eq!(out.done, 0, "{job:?}: {out:?}");
    match out.errors.as_slice() {
        [one] => one.clone(),
        many => panic!("{job:?}: {many:?}"),
    }
}

#[test]
fn what_is_only_done_on_the_disk_is_refused_in_an_archive() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    let said = refused(Job::Trash(vec![zip.join("a.txt")]));
    assert_eq!(
        said,
        "a.txt is in an archive, where there is no trash. Delete it instead"
    );
    let said = refused(Job::NewFile {
        dir: zip.join("docs"),
        name: "new.txt".into(),
    });
    assert!(
        said.contains("a new file can only be made on the disk"),
        "{said}"
    );
    let said = refused(Job::RenameMany(vec![
        (zip.join("a.txt"), "x.txt".into()),
        (zip.join("docs"), "y".into()),
    ]));
    assert!(said.starts_with("Many files can only be renamed at once on the disk"));
    let said = refused(Job::Link {
        from: vec![at.join("b.txt")],
        to: zip.join("docs"),
        hard: false,
        how: crate::ops::How::keeping_both(),
    });
    assert!(
        said.starts_with("A link can only be made on the disk"),
        "{said}"
    );
    // The archive is as it was.
    assert_eq!(names(&zip), ["docs", "a.txt"]);
}

#[test]
fn what_cannot_come_out_of_an_archive_is_said_and_the_rest_is_left() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    let out = at.join("out");
    let copy = |from: &str, clash: Clash| Job::Copy {
        from: vec![zip.join(from)],
        to: out.clone(),
        how: clash.into(),
    };
    // A file there where a folder comes, and a folder where a file does.
    fs::write(out.join("docs"), "a file").unwrap();
    fs::create_dir(out.join("a.txt")).unwrap();
    let said = refused(copy("docs", Clash::Replace));
    assert!(said.ends_with("it is a file there and a folder here, so it was left alone"));
    let said = refused(copy("a.txt", Clash::Replace));
    assert!(said.ends_with("it is a folder there and a file here, so it was left alone"));
    assert_eq!(fs::read_to_string(out.join("docs")).unwrap(), "a file");
    assert!(out.join("a.txt").is_dir());

    // Newer files cannot be picked out of a folder that is there.
    fs::remove_file(out.join("docs")).unwrap();
    fs::create_dir(out.join("docs")).unwrap();
    let said = refused(copy("docs", Clash::Newer));
    assert!(said.contains("the newer files cannot be picked out of a folder"));
    // A file on the disk newer than the one in the archive stays.
    fs::remove_dir(out.join("a.txt")).unwrap();
    fs::write(out.join("a.txt"), "newer").unwrap();
    let ahead = std::time::SystemTime::now() + Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(out.join("a.txt"))
        .unwrap()
        .set_modified(ahead)
        .unwrap();
    let got = clean(copy("a.txt", Clash::Newer));
    assert_eq!((got.done, got.skipped), (0, 1));
    let got = clean(copy("a.txt", Clash::Skip));
    assert_eq!((got.done, got.skipped), (0, 1));
    assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "newer");

    // What is not in the archive any more is named; what is, comes.
    let job = Job::Copy {
        from: vec![zip.join("gone.txt"), zip.join("docs/letter.txt")],
        to: out.clone(),
        how: Clash::Skip.into(),
    };
    let got = done(job);
    assert_eq!(got.done, 1);
    assert_eq!(
        got.errors,
        ["Could not copy gone.txt: it is not there any more"]
    );
    assert_eq!(
        fs::read_to_string(out.join("letter.txt")).unwrap(),
        "Dear Anna"
    );
}

#[test]
fn what_cannot_go_into_an_archive_is_said_and_the_rest_goes() {
    let dir = work();
    let at = dir.path();
    let zip = packed(at);
    let copy = |from: Vec<PathBuf>, to: PathBuf| Job::Copy {
        from,
        to,
        how: Clash::Skip.into(),
    };
    // Into a folder of the archive that is not there.
    let said = refused(copy(vec![at.join("b.txt")], zip.join("nowhere")));
    assert!(
        said.contains("is not there any more. Choose another folder."),
        "{said}"
    );
    // A folder into itself, and the archive into itself.
    let said = refused(copy(vec![zip.join("docs")], zip.join("docs/tax")));
    assert_eq!(said, "Could not copy docs: a folder cannot go into itself");
    let said = refused(copy(vec![zip.clone()], zip.join("docs")));
    assert_eq!(
        said,
        "Could not copy new.zip: an archive cannot go into itself"
    );
    // What is not on the disk, or not in the archive, is named, and the
    // rest goes.
    let job = copy(
        vec![at.join("gone.txt"), zip.join("gone.txt"), at.join("b.txt")],
        zip.join("docs"),
    );
    let got = done(job);
    assert_eq!(got.done, 1, "{got:?}");
    assert_eq!(got.errors.len(), 2, "{got:?}");
    assert!(got.errors[0].starts_with("Could not copy gone.txt"));
    assert_eq!(
        got.errors[1],
        "Could not copy gone.txt: it is not there any more"
    );
    assert_eq!(text(&zip.join("docs/b.txt")), "beta");

    // Moved where it is already, it is left there.
    let got = clean(Job::Move {
        from: vec![zip.join("docs/b.txt")],
        to: zip.join("docs"),
        how: Clash::Skip.into(),
    });
    assert_eq!((got.done, got.skipped), (0, 1));
    assert_eq!(text(&zip.join("docs/b.txt")), "beta");

    // Moved from one archive into another, it leaves the first.
    let other = packed_as(at, "other.zip");
    let got = clean(Job::Move {
        from: vec![zip.join("docs/b.txt")],
        to: other.clone(),
        how: Clash::Skip.into(),
    });
    assert_eq!(got.made, [other.join("b.txt")]);
    assert_eq!(text(&other.join("b.txt")), "beta");
    assert_eq!(names(&zip.join("docs")), ["tax", "letter.txt"]);
}

#[test]
fn an_archive_says_the_permissions_its_files_were_packed_with() {
    let kept = [
        "sample.zip",
        "sample.7z",
        "sample.rar",
        "sample.tar",
        "sample.tar.gz",
        "sample.xar",
        "rockridge.iso",
        "sample.cpio",
    ];
    for name in kept {
        let archive = open(&sample(name)).unwrap().expect(name);
        let index = archive.index().unwrap();
        let mode = |path: &str| index.get(path).and_then(|i| i.mode);
        assert_eq!(mode("hello.txt"), Some(0o644), "{name}");
        assert_eq!(mode("docs"), Some(0o755), "{name}");
    }
    let archive = open(&sample("sample.a")).unwrap().unwrap();
    assert_eq!(
        archive.index().unwrap().get("hello.txt").unwrap().mode,
        Some(0o644)
    );
    // These kinds do not keep them.
    for name in ["sample.cab", "plain.iso", "stored.lzh", "hello.txt.gz"] {
        let archive = open(&sample(name)).unwrap().expect(name);
        let index = archive.index().unwrap();
        assert!(index.items.iter().all(|i| i.mode.is_none()), "{name}");
    }
}

/// The permissions a new file is given when `mode` is asked for: the
/// user's umask takes its part.
#[cfg(unix)]
fn as_made(at: &Path, mode: u32) -> u32 {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    let probe = at.join(format!("probe-{mode:o}"));
    let file = (fs::OpenOptions::new().write(true).create_new(true))
        .mode(mode)
        .open(&probe)
        .unwrap();
    let made = file.metadata().unwrap().permissions().mode() & 0o7777;
    fs::remove_file(probe).unwrap();
    made
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
#[cfg(unix)]
fn files_keep_their_permissions_when_they_come_out_of_an_archive() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = work();
    let at = dir.path();
    let set = |path: &str, mode: u32| {
        fs::set_permissions(at.join(path), fs::Permissions::from_mode(mode)).unwrap();
    };
    set("a.txt", 0o755);
    set("docs/letter.txt", 0o600);
    set("docs/tax/2026.csv", 0o444);
    for name in MADE {
        let archive = packed_as(at, name);
        let out = at.join("out").join(name);
        fs::create_dir(&out).unwrap();
        clean(Job::Copy {
            from: vec![archive.join("a.txt"), archive.join("docs")],
            to: out.clone(),
            how: Clash::Skip.into(),
        });
        assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "alpha");
        assert_eq!(mode_of(&out.join("a.txt")), as_made(at, 0o755), "{name}");
        let letter = out.join("docs/letter.txt");
        assert_eq!(mode_of(&letter), as_made(at, 0o600), "{name}");
        let csv = out.join("docs/tax/2026.csv");
        assert_eq!(mode_of(&csv), as_made(at, 0o444), "{name}");
        fs::remove_file(archive).unwrap();
    }
}

#[test]
#[cfg(unix)]
fn setuid_and_setgid_do_not_come_out_of_an_archive() {
    let dir = work();
    let at = dir.path();
    // A tape archive from elsewhere, as `tar` writes one.
    let file = at.join("odd.tar");
    let mut tar = ::tar::Builder::new(fs::File::create(&file).unwrap());
    for (path, mode) in [
        ("setuid", 0o4755),
        ("setgid", 0o2750),
        ("sticky", 0o1644),
        ("none", 0),
    ] {
        let mut header = ::tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(mode);
        header.set_entry_type(::tar::EntryType::Regular);
        header.set_cksum();
        tar.append_data(&mut header, path, &b"hi"[..]).unwrap();
    }
    tar.into_inner().unwrap();
    let out = at.join("out");
    clean(Job::Copy {
        from: ["setuid", "setgid", "sticky", "none"]
            .map(|n| file.join(n))
            .to_vec(),
        to: out.clone(),
        how: Clash::Skip.into(),
    });
    assert_eq!(mode_of(&out.join("setuid")), as_made(at, 0o755));
    assert_eq!(mode_of(&out.join("setgid")), as_made(at, 0o750));
    assert_eq!(mode_of(&out.join("sticky")), as_made(at, 0o644));
    // An archive that says no permissions at all leaves the usual ones.
    assert_eq!(mode_of(&out.join("none")), as_made(at, 0o666));
}

#[test]
fn a_file_that_would_fill_the_disk_is_not_unpacked_to_look_into() {
    use super::read::Sink as _;
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("inner.zip");
    let mut sink = ToFile::new("inner.zip", &to);
    sink.room = 10;
    assert!(sink.begin("inner.zip").unwrap());
    sink.write(b"12345678").unwrap();
    let e = sink.write(b"12345678").unwrap_err();
    assert!(e.to_string().contains("temporary files"), "{e}");
    drop(sink);
    assert!(!to.exists(), "what is not whole is taken away");
}

#[cfg(unix)]
#[test]
fn the_folder_for_temporary_files_is_new_and_for_this_user_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = temp_dir().unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(dir.parent().unwrap()), 0o700);
}

#[cfg(unix)]
#[test]
fn a_folder_is_not_moved_into_an_archive_that_is_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    fs::create_dir(at.join("docs")).unwrap();
    fs::write(at.join("docs/a.txt"), "alpha").unwrap();
    clean(Job::Pack {
        from: vec![at.join("docs/a.txt")],
        to: at.join("docs/all.zip"),
    });
    std::os::unix::fs::symlink(at.join("docs"), at.join("link")).unwrap();
    for path in ["docs", "docs/all.zip"] {
        let out = done(Job::Move {
            from: vec![at.join(path)],
            to: at.join("link/all.zip"),
            how: Clash::Replace.into(),
        });
        assert!(out.errors[0].contains("cannot go into itself"), "{out:?}");
        assert!(at.join("docs/a.txt").exists() && at.join("docs/all.zip").exists());
    }
}

#[test]
fn files_moved_into_one_archive_at_once_all_arrive() {
    for name in ["new.zip", "new.tar.gz", "new.7z"] {
        let dir = work();
        let at = dir.path();
        let archive = packed_as(at, name);
        let files: Vec<_> = (0..6).map(|n| at.join(format!("{n}.txt"))).collect();
        std::thread::scope(|scope| {
            for file in &files {
                fs::write(file, file.to_string_lossy().repeat(5000)).unwrap();
                let archive = &archive;
                scope.spawn(move || {
                    clean(Job::Move {
                        from: vec![file.clone()],
                        to: archive.clone(),
                        how: Clash::Skip.into(),
                    })
                });
            }
        });
        for file in &files {
            assert!(!file.exists());
            assert!(exists(&archive.join(file.file_name().unwrap())), "{file:?}");
        }
        assert!(exists(&archive.join("docs/tax/2026.csv")));
    }
}

#[test]
fn a_job_that_waits_for_an_archive_can_be_stopped() {
    let dir = work();
    let archive = packed(dir.path());
    let job = Job::NewFolder {
        dir: archive.clone(),
        name: "new".into(),
    };
    let progress = Progress::default();
    let held = Hold::of([archive.as_path()].into_iter(), &progress).unwrap();
    progress.stop.store(true, Relaxed);
    assert!(ops::run(&job, &progress).stopped);
    drop(held);
    clean(job);
    assert!(exists(&archive.join("new")));
}

#[cfg(unix)]
#[test]
fn a_link_to_an_archive_stays_and_a_link_without_an_end_is_said() {
    let dir = work();
    let at = dir.path();
    let archive = packed(at);
    let link = at.join("out/link.zip");
    std::os::unix::fs::symlink(&archive, &link).unwrap();
    clean(Job::Copy {
        from: vec![at.join("b.txt")],
        to: link.clone(),
        how: Clash::Skip.into(),
    });
    assert!(link.is_symlink());
    assert!(exists(&archive.join("b.txt")));

    std::os::unix::fs::symlink(at.join("docs"), at.join("docs/tax/round")).unwrap();
    let said = refused(Job::Pack {
        from: vec![at.join("docs")],
        to: at.join("round.zip"),
    });
    assert!(said.contains("has no end"), "{said}");
    assert!(!at.join("round.zip").exists());
}
