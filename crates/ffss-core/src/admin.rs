//! Doing a job as the administrator of the machine, for a folder this
//! user may not change: `/etc`, `C:\Program Files`, another user's home.
//!
//! The job is not done by this program with more rights. The system is
//! asked to start the program a second time as the administrator, to do
//! this one job and end: through `pkexec` on Linux (polkit asks for the
//! password), through the system's own question on macOS, and through
//! the question of Windows (UAC). The password is typed to the system,
//! never to this program.
//!
//! The job goes to that second program as one of the words it is
//! started with, so that it is fixed when the system asks: nothing can
//! change it between the question and the doing. The second program
//! ([`serve`]) writes how far it is, and how it ended, as lines:
//!
//! ```text
//! p 1024 4096 1 3 6e6f7465732e747874     bytes, of bytes, things, of things, the name
//! o {"made":[],"done":3,…}               the outcome, as JSON
//! ```
//!
//! On Linux it is asked to stop with the line `stop`, to wait where it
//! is with `wait`, and to go on with `go`. On macOS and on Windows the
//! system gives no way to talk to it while it runs: there it says how it
//! ended, and can be neither stopped nor paused.

use std::ffi::OsString;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use crate::ops::{self, Clash, Job, Outcome, Progress};

/// The word the program is started with to do one job and end.
pub const FLAG: &str = "--as-administrator";

/// How long a job may be, written out, to fit among the words a program
/// is started with. Windows has room for 32 767 letters in all.
const ROOM: usize = if cfg!(windows) { 24_000 } else { 100_000 };

/// How the second program is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// As the administrator: the system asks first.
    Asked,
    /// As the user it is: for the tests, which have no one to ask.
    Plain,
}

/// The paths a job reads or writes.
fn paths(job: &Job) -> Vec<&Path> {
    fn all(paths: &[PathBuf]) -> Vec<&Path> {
        paths.iter().map(PathBuf::as_path).collect()
    }
    match job {
        Job::Copy { from, to, .. }
        | Job::Move { from, to, .. }
        | Job::Pack { from, to }
        | Job::Link { from, to, .. } => {
            let mut paths = all(from);
            paths.push(to);
            paths
        }
        Job::Trash(paths)
        | Job::Delete(paths)
        | Job::Untrash(paths)
        | Job::RateBy { paths, .. }
        | Job::TagBy { paths, .. }
        | Job::SyncNotes(paths) => all(paths),
        Job::Rename { path, .. }
        | Job::Permissions { path, .. }
        | Job::Dates { path, .. }
        | Job::Owner { path, .. }
        | Job::Eject(path) => vec![path],
        Job::NewFolder { dir, .. } | Job::NewFile { dir, .. } => vec![dir],
        Job::RenameMany(names) => names.iter().map(|(path, _)| path.as_path()).collect(),
        Job::Rate(grades) => grades.iter().map(|(path, _)| path.as_path()).collect(),
        Job::Note(notes) => notes.iter().map(|(path, _)| path.as_path()).collect(),
        Job::Tag(tags) => tags.iter().map(|(path, _)| path.as_path()).collect(),
        Job::Restore(paths) => (paths.iter())
            .flat_map(|(now, back)| [now.as_path(), back.as_path()])
            .collect(),
        Job::PutBack(_) | Job::Purge(_) | Job::EmptyTrash => Vec::new(),
    }
}

/// Why `job` is not one for the administrator, if it is not.
pub fn allowed(job: &Job) -> Result<(), String> {
    match job {
        // The administrator has a trash of their own, where the user
        // would not find it again.
        Job::Trash(_) | Job::Untrash(_) | Job::PutBack(_) | Job::Purge(_) | Job::EmptyTrash => {
            return Err(
                "The trash is each user's own, so nothing goes to it or out of it as the \
                 administrator. Delete for good instead"
                    .into(),
            );
        }
        Job::Eject(_) => return Err("A disk is ejected by the user who put it in".into()),
        _ => {}
    }
    if paths(job).iter().any(|path| crate::remote::is_inside(path)) {
        return Err(
            "A server is signed in to as a user of the server, and the administrator of this \
             computer is none"
                .into(),
        );
    }
    if crate::host::in_flatpak() {
        return Err(
            "ffss from a Flatpak cannot ask for the administrator: the Flatpak keeps it apart \
             from the system. Use ffss from another package for this, or a terminal"
                .into(),
        );
    }
    Ok(())
}

/// The job to do as the administrator after `job` ended as `outcome`
/// says: what of it was left undone because this user may not do it.
/// None when the administrator would not help, or when it cannot be
/// told what was left.
pub fn again(job: &Job, outcome: &Outcome) -> Option<Job> {
    if !outcome.denied() || allowed(job).is_err() {
        return None;
    }
    let there = |paths: &[PathBuf]| -> Option<Vec<PathBuf>> {
        let left: Vec<PathBuf> = (paths.iter())
            .filter(|path| std::fs::symlink_metadata(path).is_ok())
            .cloned()
            .collect();
        (!left.is_empty()).then_some(left)
    };
    match job {
        // What went is where it was no more.
        Job::Move { from, to, how } => Some(Job::Move {
            from: there(from)?,
            to: to.clone(),
            how: how.clone(),
        }),
        Job::Delete(paths) => Some(Job::Delete(there(paths)?)),
        // Done once more, these would make a second copy of what was
        // made already.
        Job::Copy { how, .. } if outcome.done > 0 && keeps_both(how) => None,
        Job::Link { .. } if outcome.done > 0 => None,
        job => Some(job.clone()),
    }
}

/// Whether a copy done this way gives another name to what is there
/// already, for any of the names.
fn keeps_both(how: &ops::How) -> bool {
    how.clash == Clash::KeepBoth || how.each.iter().any(|(_, clash)| *clash == Clash::KeepBoth)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

/// `job` as one word that is safe in any command line.
fn written(job: &Job) -> Result<String, String> {
    let json = serde_json::to_vec(job).map_err(|_| {
        "A name here is not written as text (UTF-8), and such a name cannot be handed to \
         the administrator. Rename it first"
            .to_owned()
    })?;
    let word = hex(&json);
    match word.len() > ROOM {
        true => Err(
            "These are too many to hand to the administrator at once. Select fewer, or the \
             folder they are in"
                .into(),
        ),
        false => Ok(word),
    }
}

fn read(word: &str) -> Option<Job> {
    serde_json::from_slice(&unhex(word)?).ok()
}

/// One line of how far the job is.
fn progress_line(progress: &Progress) -> String {
    format!(
        "p {} {} {} {} {}\n",
        progress.bytes.load(Relaxed),
        progress.bytes_total.load(Relaxed),
        progress.items.load(Relaxed),
        progress.items_total.load(Relaxed),
        hex(progress.now().as_bytes())
    )
}

/// Takes in one line the second program wrote.
fn take_line(line: &str, progress: &Progress, outcome: &mut Option<Outcome>) {
    if let Some(json) = line.strip_prefix("o ") {
        if let Ok(read) = serde_json::from_str(json) {
            *outcome = Some(read);
        }
    } else if let Some(far) = line.strip_prefix("p ") {
        let mut words = far.split(' ');
        let mut number = || words.next().and_then(|word| word.parse::<u64>().ok());
        let (Some(bytes), Some(of), Some(items), Some(of_items)) =
            (number(), number(), number(), number())
        else {
            return;
        };
        progress.bytes.store(bytes, Relaxed);
        progress.bytes_total.store(of, Relaxed);
        progress.items.store(items, Relaxed);
        progress.items_total.store(of_items, Relaxed);
        if let Some(now) = words.next().and_then(unhex) {
            progress.set_now_text(&String::from_utf8_lossy(&now));
        }
    }
}

/// If the program was started to do one job as the administrator
/// (`args` are the words after its name), does it and returns the code
/// to end with. None when it was started as the file manager it is.
pub fn serve(args: &[OsString]) -> Option<i32> {
    if args.first()?.to_str()? != FLAG {
        return None;
    }
    // Where the lines go: a file that is named, or what the program
    // that started this one reads.
    let mut sink: Box<dyn std::io::Write + Send> = match args.get(2) {
        Some(file) => match std::fs::File::create(file) {
            Ok(file) => Box::new(file),
            Err(_) => return Some(2),
        },
        None => Box::new(std::io::stdout()),
    };
    let job = args.get(1).and_then(|word| word.to_str()).and_then(read);
    let outcome = match job {
        None => Outcome {
            errors: vec!["The job did not arrive whole, so nothing was changed".into()],
            ..Outcome::default()
        },
        Some(job) => match allowed(&job) {
            Err(why) => Outcome {
                errors: vec![why],
                ..Outcome::default()
            },
            Ok(()) => carry_out(&job, &mut sink),
        },
    };
    let json = serde_json::to_string(&outcome).unwrap_or_else(|_| "{}".to_owned());
    let wrote = writeln!(sink, "o {json}").and_then(|()| sink.flush());
    Some(i32::from(wrote.is_err()))
}

/// Does `job`, and writes how far it is to `sink` a few times a second.
fn carry_out(job: &Job, sink: &mut (dyn std::io::Write + Send)) -> Outcome {
    let progress = Arc::new(Progress::default());
    // The program that started this one may ask it to stop.
    let asked = progress.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(line) => match line.trim() {
                    "stop" => asked.stop.store(true, Relaxed),
                    "wait" => asked.pause.store(true, Relaxed),
                    "go" => asked.pause.store(false, Relaxed),
                    _ => {}
                },
                Err(_) => break,
            }
        }
    });
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let outcome = ops::run(job, &progress);
            over.store(true, Relaxed);
            outcome
        });
        let mut say = || {
            let _ = sink
                .write_all(progress_line(&progress).as_bytes())
                .and_then(|()| sink.flush());
        };
        while !over.load(Relaxed) {
            say();
            std::thread::sleep(Duration::from_millis(200));
        }
        // And where it ended.
        say();
        worker.join().unwrap_or_else(|_| Outcome {
            errors: vec!["The job broke off as the administrator".into()],
            ..Outcome::default()
        })
    })
}

/// A word between the single quotes of a shell.
#[cfg(target_os = "macos")]
fn sh_quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The command that starts `exe` to do the job `word`, and the file its
/// lines go to where they cannot be read as it runs.
fn command(how: How, exe: &Path, word: &str) -> (Command, Option<PathBuf>) {
    let plain = || {
        let mut plain = Command::new(exe);
        plain.arg(FLAG).arg(word);
        plain
    };
    if how == How::Plain {
        return (plain(), None);
    }
    #[cfg(target_os = "macos")]
    {
        // The system asks for the password and runs the line as root.
        let line = format!("{} {FLAG} {word}", sh_quoted(&exe.to_string_lossy()));
        let line = line.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("do shell script \"{line}\" with administrator privileges");
        let mut ask = Command::new("osascript");
        ask.arg("-e").arg(script);
        (ask, None)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // A program started with more rights cannot be listened to, so
        // it writes into a file.
        let file = std::env::temp_dir().join(format!(
            "ffss-as-administrator-{}-{}.txt",
            std::process::id(),
            NEXT.fetch_add(1, Relaxed)
        ));
        let quoted = |text: &str| text.replace('\'', "''");
        let script = format!(
            "$p = Start-Process -FilePath '{}' -ArgumentList '{FLAG} {word} \"{}\"' \
             -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            quoted(&exe.to_string_lossy()),
            quoted(&file.to_string_lossy()),
        );
        let mut ask = Command::new("powershell");
        ask.args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW);
        (ask, Some(file))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let mut ask = Command::new("pkexec");
        ask.arg(exe).arg(FLAG).arg(word);
        (ask, None)
    }
}

/// Why nothing came back from the second program: it was not started,
/// since the question was closed or the password was not right, or the
/// system could not ask. What the system said about it is passed on.
fn why_not(said: &str) -> String {
    let line = said.lines().map(str::trim).find(|line| !line.is_empty());
    match line {
        Some(line) => format!(
            "It was not done as the administrator, and nothing was changed. The system \
             said: {line}"
        ),
        None => "It was not done as the administrator: the question was closed, or the \
                 password was not right. Nothing was changed"
            .to_owned(),
    }
}

/// Does `job` as the administrator of this machine, after the system
/// asked. Meant for a thread of its own, as [`ops::run`] is.
pub fn run(job: &Job, progress: &Progress) -> Outcome {
    match std::env::current_exe() {
        Ok(exe) => run_with(How::Asked, &exe, job, progress),
        Err(e) => failed(format!(
            "ffss could not find its own program to start as the administrator: {e}"
        )),
    }
}

fn failed(why: String) -> Outcome {
    Outcome {
        errors: vec![why],
        ..Outcome::default()
    }
}

/// As [`run`], with the program to start and the way to start it named.
pub fn run_with(how: How, exe: &Path, job: &Job, progress: &Progress) -> Outcome {
    if how == How::Asked
        && let Err(why) = allowed(job)
    {
        return failed(why);
    }
    let word = match written(job) {
        Ok(word) => word,
        Err(why) => return failed(why),
    };
    progress.set_now_text("Waiting for the administrator's password");
    let (mut command, file) = command(how, exe, &word);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && how == How::Asked => {
            return failed(match cfg!(all(unix, not(target_os = "macos"))) {
                true => "pkexec, which asks for the administrator's password, is not on this \
                         machine. Install polkit to do this from ffss"
                    .to_owned(),
                false => format!("The system's question could not be started: {e}"),
            });
        }
        Err(e) => return failed(format!("Could not start as the administrator: {e}")),
    };
    // What it writes is read as it comes, and what it complains of kept.
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let complaints = child.stderr.take().map(|err| {
        std::thread::spawn(move || {
            let mut said = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::BufReader::new(err), &mut said);
            said
        })
    });
    let mut stdin = child.stdin.take();
    let mut outcome = None;
    let mut told = false;
    let mut waits = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => take_line(&line, progress, &mut outcome),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Not `stopped()`, which waits while the job is paused.
                let Some(to) = &mut stdin else { continue };
                let pause = progress.pause.load(Relaxed);
                if pause != waits {
                    waits = pause;
                    let word: &[u8] = if pause { b"wait\n" } else { b"go\n" };
                    let _ = to.write_all(word).and_then(|()| to.flush());
                }
                if progress.stop.load(Relaxed) && !std::mem::replace(&mut told, true) {
                    let _ = to.write_all(b"stop\n").and_then(|()| to.flush());
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(stdin);
    let _ = child.wait();
    let said = complaints
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    if let Some(file) = file {
        if let Ok(lines) = std::fs::read_to_string(&file) {
            for line in lines.lines() {
                take_line(line, progress, &mut outcome);
            }
        }
        let _ = std::fs::remove_file(&file);
    }
    outcome.unwrap_or_else(|| failed(why_not(&said)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(code: u32) -> Outcome {
        failed(format!(
            "Could not delete hosts: Permission denied (os error {code})"
        ))
    }

    /// The number the system gives when it refuses a user.
    const DENIED: u32 = if cfg!(windows) { 5 } else { 13 };

    #[test]
    fn a_job_goes_to_the_second_program_as_one_word_and_comes_back_whole() {
        let job = Job::Copy {
            from: vec![
                PathBuf::from("/home/anna/a b.txt"),
                PathBuf::from("/tmp/'x'"),
            ],
            to: PathBuf::from("/etc"),
            how: ops::How {
                each: vec![("a b.txt".into(), Clash::Newer)],
                verify: true,
                ..Clash::Replace.into()
            },
        };
        let word = written(&job).unwrap();
        assert!(word.bytes().all(|b| b.is_ascii_hexdigit()), "{word}");
        assert_eq!(read(&word), Some(job));
        assert_eq!(read("zz"), None);
        assert_eq!(read(&hex(b"{}")), None);
        // More than fits among the words of a command is not sent.
        let many = Job::Delete(
            (0..20_000)
                .map(|i| PathBuf::from(format!("/x/{i}")))
                .collect(),
        );
        assert!(written(&many).unwrap_err().contains("too many"));
    }

    #[test]
    fn the_lines_of_the_second_program_say_how_far_it_is_and_how_it_ended() {
        let far = Progress::default();
        far.bytes.store(10, Relaxed);
        far.bytes_total.store(40, Relaxed);
        far.items.store(1, Relaxed);
        far.items_total.store(3, Relaxed);
        far.set_now_text("notes.txt");
        let (here, mut outcome) = (Progress::default(), None);
        take_line(progress_line(&far).trim_end(), &here, &mut outcome);
        assert_eq!(here.part(), 0.25);
        assert_eq!(here.items_total.load(Relaxed), 3);
        assert_eq!(here.now(), "notes.txt");
        assert_eq!(outcome, None);
        let ended = Outcome {
            done: 3,
            made: vec![PathBuf::from("/etc/notes.txt")],
            ..Outcome::default()
        };
        let line = format!("o {}", serde_json::to_string(&ended).unwrap());
        take_line(&line, &here, &mut outcome);
        assert_eq!(outcome, Some(ended));
        // What is no line of it is passed over.
        take_line("p 1 two", &here, &mut None);
        take_line("hello", &here, &mut None);
        assert_eq!(here.part(), 0.25);
    }

    #[test]
    fn only_what_the_user_may_not_do_is_done_again_as_the_administrator() {
        if crate::host::in_flatpak() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (here, gone) = (dir.path().join("here"), dir.path().join("gone"));
        std::fs::write(&here, "").unwrap();
        let delete = Job::Delete(vec![here.clone(), gone]);
        // What is there no more was deleted: the rest is tried again.
        assert_eq!(
            again(&delete, &refused(DENIED)),
            Some(Job::Delete(vec![here.clone()]))
        );
        // A failure of another kind is not for the administrator.
        assert_eq!(again(&delete, &refused(2)), None);
        assert_eq!(again(&delete, &Outcome::default()), None);
        // Nor is the trash, which is the user's own.
        assert_eq!(
            again(&Job::Trash(vec![here.clone()]), &refused(DENIED)),
            None
        );
        // A copy that keeps both would copy twice what went already.
        let copy = |clash: Clash| Job::Copy {
            from: vec![here.clone()],
            to: dir.path().join("to"),
            how: ops::How::from(clash),
        };
        let some = Outcome {
            done: 1,
            ..refused(DENIED)
        };
        assert_eq!(again(&copy(Clash::KeepBoth), &some), None);
        assert_eq!(again(&copy(Clash::Skip), &some), Some(copy(Clash::Skip)));
        assert_eq!(
            again(&copy(Clash::KeepBoth), &refused(DENIED)),
            Some(copy(Clash::KeepBoth))
        );
    }

    #[test]
    fn started_as_the_file_manager_it_does_no_job() {
        assert_eq!(serve(&[]), None);
        assert_eq!(serve(&[OsString::from("/home/anna")]), None);
    }

    #[test]
    fn a_closed_question_says_that_nothing_was_changed() {
        assert!(why_not("").contains("Nothing was changed"));
        assert_eq!(
            why_not("\n Request dismissed\nmore\n"),
            "It was not done as the administrator, and nothing was changed. The system said: \
             Request dismissed"
        );
    }
}
