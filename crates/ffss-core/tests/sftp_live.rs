//! SFTP against a real server. Left out of the usual run, since it needs
//! one: name a server and a folder on it that may be filled and emptied,
//! and run this test alone.
//!
//! ```sh
//! FFSS_SFTP=sftp://anna@nas.local/~/ffss-test \
//!   FFSS_SFTP_PASSWORD=… cargo test -p ffss-core --test sftp_live -- --ignored
//! ```
//!
//! `FFSS_SFTP_PASSPHRASE` is the passphrase of a key that is locked. A
//! server that was never seen is trusted, and written into
//! `~/.ssh/known_hosts`: set `HOME` to a folder of its own to keep that
//! out of yours.

use std::fs;
use std::path::{Path, PathBuf};

use ffss_core::ops::{self, Clash, Job, Outcome, Progress};
use ffss_core::remote::{self, Answers, Ask, Need};
use ffss_core::{Kind, list};

fn done(job: Job) -> Outcome {
    let out = ops::run(&job, &Progress::default());
    assert!(out.is_clean(), "{job:?}: {out:?}");
    out
}

fn entry(dir: &Path, name: &str) -> Option<ffss_core::Entry> {
    let listing = list::read(dir).unwrap();
    listing.entries.into_iter().find(|e| e.name == name)
}

#[test]
#[ignore = "needs a server: see the top of the file"]
fn files_go_to_a_real_server_and_back() {
    let far = std::env::var("FFSS_SFTP").expect("FFSS_SFTP names a folder on a server");
    let far = remote::typed(&far).expect("a path like sftp://anna@nas.local/~/ffss-test");
    let (server, _) = remote::at(&far).unwrap();

    // Signing in: each thing it asks for is answered once.
    let mut answers = Answers::default();
    let mut asked = Vec::new();
    loop {
        match remote::connect(&server, &answers) {
            Ok(()) => break,
            Err(Need::Failed(why)) => panic!("{why}"),
            Err(Need::Ask(ask)) => {
                assert!(!asked.contains(&ask), "asked twice: {ask:?}");
                asked.push(ask.clone());
                match ask {
                    Ask::Trust { fingerprint, kind } => {
                        println!("trusting {kind} {fingerprint}");
                        answers.trust = Some(fingerprint);
                    }
                    Ask::Password { user, wrong } => {
                        assert!(!wrong, "the password of {user} was not taken");
                        let password = std::env::var("FFSS_SFTP_PASSWORD");
                        answers.password = Some(password.expect("FFSS_SFTP_PASSWORD"));
                    }
                    Ask::Passphrase { key, wrong } => {
                        assert!(!wrong, "the passphrase of {} was not taken", key.display());
                        let passphrase = std::env::var("FFSS_SFTP_PASSPHRASE");
                        (answers.passphrases)
                            .push((key, passphrase.expect("FFSS_SFTP_PASSPHRASE")));
                    }
                }
            }
        }
    }
    println!("signed in after {asked:?}");

    // A folder of its own on the server, and one here.
    let here = tempfile::tempdir().unwrap();
    let here = here.path();
    let name = format!("ffss-live-{}", std::process::id());
    if entry(&far, &name).is_some() {
        done(Job::Delete(vec![far.join(&name)]));
    }
    done(Job::NewFolder {
        dir: far.clone(),
        name: name.clone(),
    });
    let far = far.join(&name);
    assert_eq!(list::read(&far).unwrap().entries.len(), 0);

    // A tree goes up: a large file, a small one, an empty folder.
    let big: Vec<u8> = (0..5_000_000u32).map(|n| (n % 251) as u8).collect();
    fs::create_dir_all(here.join("tree/empty")).unwrap();
    fs::write(here.join("tree/big.bin"), &big).unwrap();
    fs::write(here.join("tree/ä ö.txt"), "names with spaces and letters").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("big.bin", here.join("tree/link")).unwrap();
    let copy = |from: PathBuf, to: &Path, clash: Clash| Job::Copy {
        from: vec![from],
        to: to.to_owned(),
        how: clash.into(),
    };
    let progress = Progress::default();
    let started = std::time::Instant::now();
    let out = ops::run(&copy(here.join("tree"), &far, Clash::Skip), &progress);
    assert!(out.is_clean(), "{out:?}");
    println!("5 MB up in {:?}", started.elapsed());
    assert_eq!(progress.part(), 1.0);
    let up = far.join("tree");
    let big_there = entry(&up, "big.bin").unwrap();
    assert_eq!(
        (big_there.kind, big_there.size),
        (Kind::File, Some(big.len() as u64))
    );
    let was = fs::metadata(here.join("tree/big.bin"))
        .unwrap()
        .modified()
        .unwrap();
    let secs =
        |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert_eq!(big_there.modified.map(secs), Some(secs(was)));
    assert_eq!(entry(&up, "empty").unwrap().kind, Kind::Folder);
    #[cfg(unix)]
    {
        let link = entry(&up, "link").unwrap();
        assert_eq!((link.kind, link.link), (Kind::File, true));
        let info = ffss_core::info::of(&up.join("link")).unwrap();
        assert_eq!(info.target.as_deref(), Some(Path::new("big.bin")));
    }
    // No copy that is not whole is left.
    let names: Vec<String> = (list::read(&up).unwrap().entries.iter())
        .map(|e| e.name.clone())
        .collect();
    assert!(!names.iter().any(|n| n.contains("ffss-part")), "{names:?}");

    // And comes down the same.
    fs::create_dir(here.join("down")).unwrap();
    let started = std::time::Instant::now();
    done(copy(up.clone(), &here.join("down"), Clash::Skip));
    println!("5 MB down in {:?}", started.elapsed());
    assert_eq!(fs::read(here.join("down/tree/big.bin")).unwrap(), big);
    assert_eq!(
        fs::read_to_string(here.join("down/tree/ä ö.txt")).unwrap(),
        "names with spaces and letters"
    );
    assert!(here.join("down/tree/empty").is_dir());

    // A file takes the place of the one there, in one go.
    fs::write(here.join("big.bin"), "small now").unwrap();
    done(copy(here.join("big.bin"), &up, Clash::Replace));
    assert_eq!(entry(&up, "big.bin").unwrap().size, Some(9));
    let preview = ffss_core::preview::read(&up.join("big.bin")).unwrap();
    assert!(
        matches!(preview, ffss_core::preview::Preview::Text { text, .. } if &*text == "small now")
    );

    // Renamed, moved on the server, allowed to fewer, and moved home.
    done(Job::Rename {
        path: up.join("big.bin"),
        name: "small.txt".into(),
    });
    done(Job::Move {
        from: vec![up.join("small.txt")],
        to: up.join("empty"),
        how: Clash::Skip.into(),
    });
    assert!(entry(&up, "small.txt").is_none());
    done(Job::Permissions {
        path: up.join("empty").join("small.txt"),
        mode: 0o600,
    });
    let info = ffss_core::info::of(&up.join("empty").join("small.txt")).unwrap();
    assert_eq!((info.kind, info.size, info.mode), ("File", Some(9), 0o600));
    println!("owner {:?}, group {:?}", info.owner, info.group);
    done(Job::Move {
        from: vec![up.join("empty")],
        to: here.to_owned(),
        how: Clash::Skip.into(),
    });
    assert_eq!(
        fs::read_to_string(here.join("empty/small.txt")).unwrap(),
        "small now"
    );
    assert!(entry(&up, "empty").is_none());

    // What is not there says so.
    assert!(
        list::read(&up.join("gone"))
            .unwrap_err()
            .contains("not there any more")
    );

    // A line that drops is made again without a question.
    remote::disconnect(&server);
    let again = remote::connect(&server, &answers);
    assert_eq!(again, Ok(()), "signing in again");

    // All of it is taken away again.
    done(Job::Delete(vec![far.clone()]));
    assert!(entry(far.parent().unwrap(), &name).is_none());
}

/// Signs in to `server` as far as it goes, answering a question about its
/// key, and says what stopped it.
fn signing_in(server: &remote::Server, mut answers: Answers) -> Need {
    remote::disconnect(server);
    for _ in 0..4 {
        match remote::connect(server, &answers) {
            Ok(()) => panic!("{server:?} was signed in to with {answers:?}"),
            Err(Need::Ask(Ask::Trust { fingerprint, .. })) if answers.trust.is_none() => {
                answers.trust = Some(fingerprint);
            }
            Err(need) => return need,
        }
    }
    panic!("{server:?} kept asking");
}

#[test]
#[ignore = "needs a server: see the top of the file"]
fn a_real_server_says_why_it_was_not_signed_in_to() {
    let far = std::env::var("FFSS_SFTP").expect("FFSS_SFTP names a folder on a server");
    let far = remote::typed(&far).expect("a path like sftp://anna@nas.local/~/ffss-test");
    let (server, _) = remote::at(&far).unwrap();
    // Named with its port, the server is another one to sign in to than
    // the one of the test that runs beside this, which is not cut off.
    let port: u16 = (std::env::var("FFSS_SFTP_PORT").ok())
        .and_then(|p| p.parse().ok())
        .unwrap_or(2222);
    let server = remote::Server {
        port: Some(port),
        ..server
    };

    // A passphrase that is wrong is asked for again, and said to be.
    let need = signing_in(&server, Answers::default());
    let Need::Ask(Ask::Passphrase { key, wrong: false }) = need else {
        panic!("a locked key is asked about first, not {need:?}");
    };
    let answers = Answers {
        passphrases: vec![(key.clone(), "not it".into())],
        ..Answers::default()
    };
    let need = signing_in(&server, answers);
    assert_eq!(need, Need::Ask(Ask::Passphrase { key, wrong: true }));

    // Without the locked key, a password is asked for, and one the
    // server does not take is asked for again.
    let answers = Answers {
        no_locked_keys: true,
        ..Answers::default()
    };
    let need = signing_in(&server, answers.clone());
    assert!(
        matches!(need, Need::Ask(Ask::Password { wrong: false, .. })),
        "{need:?}"
    );
    let answers = Answers {
        password: Some("not it either".into()),
        ..answers
    };
    let need = signing_in(&server, answers);
    assert!(
        matches!(need, Need::Ask(Ask::Password { wrong: true, .. })),
        "{need:?}"
    );

    // Where nothing listens, it says it could not reach it.
    let nowhere = remote::Server {
        port: Some(1),
        ..server.clone()
    };
    let Need::Failed(why) = signing_in(&nowhere, Answers::default()) else {
        panic!("nothing listens on port 1");
    };
    assert!(why.starts_with("Could not reach"), "{why}");

    // A server that shows another key than the one written down for it
    // is not signed in to. Only where the home is the test's own, since
    // that is written in `~/.ssh/known_hosts`.
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let own = std::env::var_os("FFSS_SFTP_HOME").map(PathBuf::from);
    if home.is_none() || home != own {
        println!("the key that changed was not tried: HOME is not FFSS_SFTP_HOME");
        return;
    }
    let known = home.unwrap().join(".ssh/known_hosts");
    let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPZh+82L77stVIQ+Bff+wQPneYrTqCe/P3UeJzPG2ECl";
    let line = format!("[localhost]:{port} {other}\n");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&known);
    std::io::Write::write_all(file.as_mut().unwrap(), line.as_bytes()).unwrap();
    drop(file);
    let changed = remote::Server {
        host: "localhost".into(),
        port: Some(port),
        ..server.clone()
    };
    let need = signing_in(&changed, Answers::default());
    // The line is taken out again, and only it.
    let kept = fs::read_to_string(&known).unwrap().replace(&line, "");
    fs::write(&known, kept).unwrap();
    let Need::Failed(why) = need else {
        panic!("a key that changed is not asked about: {need:?}");
    };
    assert!(
        why.contains("shows another key than the one it had before"),
        "{why}"
    );
}
