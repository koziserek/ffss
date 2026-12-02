//! Running a program of the system when ffss itself runs in a Flatpak.
//!
//! A Flatpak sees the user's files (ffss's is given the whole disk) but
//! not the user's programs: its `/usr` is the runtime's. A program that
//! the user names, and the shell of a Terminal pane, are therefore asked
//! of the system through `flatpak-spawn --host`, which the Flatpak of ffss
//! is allowed to call. Outside a Flatpak a program runs as it is.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// Whether ffss runs inside a Flatpak. Flatpak puts this file at the root
/// of every sandbox, and nothing else has it.
pub fn in_flatpak() -> bool {
    static IN: OnceLock<bool> = OnceLock::new();
    *IN.get_or_init(|| Path::new("/.flatpak-info").exists())
}

/// A command that runs `program` on the system, also from a Flatpak.
pub fn command(program: &str) -> Command {
    if in_flatpak() {
        let mut c = Command::new("flatpak-spawn");
        c.args(["--host", "--watch-bus", "--"]).arg(program);
        c
    } else {
        Command::new(program)
    }
}

/// A command that has the system's shell run `line`, in the folder
/// `dir` if one is given, also from a Flatpak.
pub fn sh(line: &OsStr, dir: Option<&Path>) -> Command {
    if !in_flatpak() {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(line);
        if let Some(dir) = dir {
            c.current_dir(dir);
        }
        return c;
    }
    let mut c = Command::new("flatpak-spawn");
    c.args(["--host", "--watch-bus"]);
    if let Some(dir) = dir.and_then(system_path) {
        let mut arg = OsString::from("--directory=");
        arg.push(dir);
        c.arg(arg);
    }
    c.args(["--", "/bin/sh", "-c"]).arg(line);
    c
}

/// What the system's shell prints for `line`, asked from a Flatpak: the
/// settings of the system are not those of the sandbox. `None` when the
/// system could not be asked.
pub fn asked(line: &str) -> Option<String> {
    let out = sh(OsStr::new(line), None)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    (out.status.success()).then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The path the sandbox has for the folder that the system calls `dir`:
/// the reverse of what a command is given. The system's /usr and /etc
/// are under /run/host in a Flatpak; everything else is where it is.
pub fn sandbox_path(dir: &Path) -> std::path::PathBuf {
    let moved = ["/usr", "/etc", "/bin", "/lib", "/sbin"];
    match in_flatpak() && moved.iter().any(|m| dir.starts_with(m)) {
        true => Path::new("/run/host").join(dir.strip_prefix("/").unwrap_or(dir)),
        false => dir.to_path_buf(),
    }
}

/// What a Terminal pane runs in place of the shell inside the sandbox,
/// which has none of the user's programs: the user's own shell on the
/// system, in the folder `dir`. `None` outside a Flatpak, where the pane
/// starts the user's shell itself.
///
/// The pane gives what it runs its terminal as the controlling one, and
/// a terminal can be that of one session only. The shell on the system
/// is started in a session of its own and asks for the same terminal,
/// which it is refused while `flatpak-spawn` in the sandbox holds it:
/// the shell then has no job control, and fish and zsh end at once
/// ("No TTY for interactive shell"). So ffss itself is run first, with
/// [`LET_GO`], to let go of the terminal and become `flatpak-spawn`.
///
/// The shell writes the number the system gave it to `number`, when
/// one is given, so that it can be asked what it is doing
/// ([`crate::shells`]).
pub fn shell(dir: &Path, number: Option<&Path>) -> Option<(String, Vec<String>)> {
    if !in_flatpak() {
        return None;
    }
    let me = std::env::current_exe().ok()?;
    Some(host_shell(me.to_str()?, dir, number))
}

/// The word that has ffss let go of its controlling terminal and run
/// the program after it in its place: see [`shell`] and [`serve`].
pub const LET_GO: &str = "--let-go-of-the-terminal";

/// What [`shell`] runs in a Flatpak, where `me` is the program of ffss.
fn host_shell(me: &str, dir: &Path, number: Option<&Path>) -> (String, Vec<String>) {
    // $SHELL is read by the system's sh, so it is the user's shell there.
    // `exec` keeps the number of the sh for the shell.
    let mut words = ["/bin/sh", "-c", "exec \"${SHELL:-/bin/sh}\""]
        .map(str::to_owned)
        .to_vec();
    if let Some(number) = number.and_then(Path::to_str) {
        words[2] = format!("echo $$ > \"$1\"; {}", words[2]);
        words.extend(["sh".to_owned(), number.to_owned()]);
    }
    on_terminal_as(me, &words, dir)
}

/// What a Terminal pane runs in a Flatpak to have the system run
/// `words` (a program and what it is given) in the folder `dir`, with
/// the pane's terminal as its own, as [`shell`] has the user's shell
/// run. The paths in `words` are the system's. `None` when ffss's own
/// program cannot be named.
pub fn on_terminal(words: &[String], dir: &Path) -> Option<(String, Vec<String>)> {
    let me = std::env::current_exe().ok()?;
    Some(on_terminal_as(me.to_str()?, words, dir))
}

/// What [`on_terminal`] runs, where `me` is the program of ffss.
fn on_terminal_as(me: &str, words: &[String], dir: &Path) -> (String, Vec<String>) {
    let mut args = vec![
        LET_GO.to_owned(),
        "flatpak-spawn".to_owned(),
        "--host".to_owned(),
        "--watch-bus".to_owned(),
        // flatpak-spawn passes on none of the sandbox's settings by itself.
        "--env=TERM=xterm-256color".to_owned(),
        "--env=COLORTERM=truecolor".to_owned(),
    ];
    if let Some(dir) = system_path(dir).and_then(|dir| dir.to_str().map(str::to_owned)) {
        args.push(format!("--directory={dir}"));
    }
    args.push("--".to_owned());
    args.extend(words.iter().cloned());
    (me.to_owned(), args)
}

/// If ffss was started with [`LET_GO`] (`args` are the words after its
/// name), lets go of its controlling terminal and becomes the program
/// named after it, and returns the code to end with only when that
/// program could not be started. None when it was started as the file
/// manager it is.
pub fn serve(args: &[OsString]) -> Option<i32> {
    if args.first()?.to_str()? != LET_GO {
        return None;
    }
    let Some(program) = args.get(1) else {
        return Some(2);
    };
    let_go_of_the_terminal();
    let mut command = Command::new(program);
    command.args(&args[2..]);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!(
            "{} could not be started: {error}",
            program.to_string_lossy()
        );
        Some(127)
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => Some(status.code().unwrap_or(1)),
        Err(_) => Some(127),
    }
}

/// Gives up the controlling terminal of the session that this process
/// leads, so that a session started on the system can take it. The
/// terminal stays this process's input and output.
#[cfg(unix)]
#[allow(unsafe_code)]
fn let_go_of_the_terminal() {
    // SAFETY: `signal` is given a signal and SIG_IGN, then the handler it
    // returned, which was in place before: no handler of ours runs.
    // TIOCNOTTY takes no argument and acts on descriptor 0 only, which
    // fails harmlessly (ENOTTY) when that is not this process's
    // controlling terminal. The terminal sends SIGHUP to the leader that
    // lets go of it, which is ignored for that moment: a signal that is
    // ignored when it is sent is dropped, not kept for later.
    unsafe {
        let before = libc::signal(libc::SIGHUP, libc::SIG_IGN);
        libc::ioctl(0, libc::TIOCNOTTY as _);
        libc::signal(libc::SIGHUP, before);
    }
}

#[cfg(not(unix))]
fn let_go_of_the_terminal() {}

/// The path the system has for the folder that the sandbox calls `dir`.
/// The system's own /usr and /etc are under /run/host in the sandbox;
/// the sandbox's /usr, /etc and /app are not on the system at all, and
/// give `None`, which starts the shell in the home folder.
pub(crate) fn system_path(dir: &Path) -> Option<std::path::PathBuf> {
    if let Ok(rest) = dir.strip_prefix("/run/host") {
        return Some(Path::new("/").join(rest));
    }
    let own = ["/usr", "/etc", "/app", "/bin", "/lib", "/sbin"];
    (!own.iter().any(|o| dir.starts_with(o))).then(|| dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_a_flatpak_programs_run_as_they_are() {
        if in_flatpak() {
            return;
        }
        assert_eq!(command("gimp").get_program(), "gimp");
        assert_eq!(shell(Path::new("/tmp"), None), None);
    }

    #[test]
    fn in_a_flatpak_the_shell_is_the_systems_and_ffss_lets_go_of_the_terminal_first() {
        let (program, args) = host_shell("/app/libexec/ffss-app", Path::new("/home/anna"), None);
        assert_eq!(program, "/app/libexec/ffss-app");
        assert_eq!(
            args[..4],
            [LET_GO, "flatpak-spawn", "--host", "--watch-bus"]
        );
        assert!(args.contains(&"--directory=/home/anna".to_owned()));
        assert_eq!(args.last().unwrap(), "exec \"${SHELL:-/bin/sh}\"");
        // A folder of the sandbox's own is not on the system.
        let (_, args) = host_shell("ffss", Path::new("/app/share"), None);
        assert!(!args.iter().any(|a| a.starts_with("--directory")));
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_on_the_system_writes_its_number_where_it_is_asked_to() {
        let file = std::env::temp_dir().join(format!("ffss-number-{}", std::process::id()));
        let (_, args) = host_shell("ffss", Path::new("/tmp"), Some(&file));
        let words = &args[args.iter().position(|a| a == "--").unwrap() + 1..];
        assert_eq!(words[..2], ["/bin/sh", "-c"]);
        assert_eq!(words[4], file.to_str().unwrap());
        // What the system's sh does with them, with a shell that only
        // says its number.
        let out = std::process::Command::new(&words[0])
            .args(&words[1..])
            .env("SHELL", "/bin/sh")
            .stdin(std::process::Stdio::piped())
            .output()
            .unwrap();
        assert!(out.status.success());
        let number = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert!(number.trim().parse::<u32>().is_ok(), "{number:?}");
    }

    #[test]
    fn in_a_flatpak_a_program_runs_on_the_system_in_its_folder() {
        let words = ["/home/anna/go.sh".to_owned()];
        let (program, args) = on_terminal_as("ffss", &words, Path::new("/home/anna"));
        assert_eq!(program, "ffss");
        assert_eq!(args[..2], [LET_GO, "flatpak-spawn"]);
        assert!(args.contains(&"--directory=/home/anna".to_owned()));
        assert_eq!(args[args.len() - 2..], ["--", "/home/anna/go.sh"]);
    }

    #[test]
    fn only_the_word_to_let_go_makes_ffss_another_program() {
        let words = |w: &[&str]| w.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(serve(&words(&[])), None);
        assert_eq!(serve(&words(&["/home/anna"])), None);
        assert_eq!(serve(&words(&[LET_GO])), Some(2));
    }

    #[test]
    fn folders_the_sandbox_has_under_another_name() {
        let path = |p: &str| system_path(Path::new(p));
        assert_eq!(path("/home/anna/photos"), Some("/home/anna/photos".into()));
        assert_eq!(path("/run/host/usr/share"), Some("/usr/share".into()));
        assert_eq!(path("/run/host/etc"), Some("/etc".into()));
        assert_eq!(path("/usr/share"), None);
        assert_eq!(path("/app/bin"), None);
        // Only a whole part of the path counts.
        assert_eq!(path("/usrdata"), Some("/usrdata".into()));
    }
}
