//! Running a program of the system when ffss itself runs in a Flatpak.
//!
//! A Flatpak sees the user's files (ffss's is given the whole disk) but
//! not the user's programs: its `/usr` is the runtime's. A program that
//! the user names, and the shell of a Terminal pane, are therefore asked
//! of the system through `flatpak-spawn --host`, which the Flatpak of ffss
//! is allowed to call. Outside a Flatpak a program runs as it is.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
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

/// How a Flatpak shows the system's own `/`. Its `/` is a folder of the
/// sandbox, as small as a few files: what `--filesystem=host` gives,
/// the user's folders (`/home`, `/opt`, `/media` and the like), is
/// mounted in it, each by itself, and its `/usr`, `/etc` and `/app` are
/// the runtime's and the app's. The system's own are elsewhere:
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// Not in a Flatpak: every path is where it is.
    AsItIs,
    /// Flatpak 1.17 and later: the system's whole `/`, with all that is
    /// mounted under it, is at `/run/host/root` (`host-root`, which
    /// `host` brings).
    Whole,
    /// Before that: only the system's `/usr` and `/etc` (`host-os` and
    /// `host-etc`), at `/run/host/usr` and `/run/host/etc`. The rest of
    /// what is the sandbox's own, `/var` for one, the sandbox does not
    /// show at all.
    Parts,
}

/// Where the system's `/` is.
const HOST_ROOT: &str = "/run/host/root";

/// The folders of `/` that a Flatpak has of its own even with
/// `--filesystem=host`, Flatpak's `dont_mount_in_root` and its own file:
/// the system's are not at the same place. `/run` is left out of it, as
/// what of it is the user's (`/run/media`, `/run/user`) is shown where
/// it is.
const SANDBOX_OWN: [&str; 17] = [
    ".flatpak-info",
    "app",
    "bin",
    "boot",
    "dev",
    "efi",
    "etc",
    "lib",
    "lib32",
    "lib64",
    "proc",
    "root",
    "sbin",
    "sys",
    "tmp",
    "usr",
    "var",
];

/// Of those, the ones a Flatpak that does not show the whole `/` shows
/// under `/run/host`.
const UNDER_RUN_HOST: [&str; 7] = ["usr", "etc", "bin", "sbin", "lib", "lib32", "lib64"];

fn shown() -> Shown {
    static SHOWN: OnceLock<Shown> = OnceLock::new();
    *SHOWN.get_or_init(|| match () {
        _ if !in_flatpak() => Shown::AsItIs,
        _ if Path::new(HOST_ROOT).is_dir() => Shown::Whole,
        _ => Shown::Parts,
    })
}

/// The first folder of an absolute path, `usr` of `/usr/share`.
fn top(path: &Path) -> Option<&OsStr> {
    match path.strip_prefix("/").ok()?.components().next()? {
        std::path::Component::Normal(name) => Some(name),
        _ => None,
    }
}

/// Whether `path` is a folder that the sandbox has of its own at that
/// place, not the system's: `/usr` in a Flatpak. Never outside one.
pub fn sandbox_own(path: &Path) -> bool {
    shown() != Shown::AsItIs && own(path)
}

fn own(path: &Path) -> bool {
    top(path).is_some_and(|top| SANDBOX_OWN.iter().any(|own| top == *own))
}

/// Where the system's `path` is read: the same path but in a Flatpak,
/// where the system's `/` is under `/run/host/root`, or `/usr` under
/// `/run/host/usr`. `None` for what a Flatpak does not show: the
/// system's `/var` where only its `/usr` and `/etc` are shown. In such a
/// Flatpak `/` itself is read where it is, the sandbox's: the user's
/// folders are there, and its `usr` and `etc` are read from here too.
pub fn read_at(path: &Path) -> Option<PathBuf> {
    read_at_in(path, shown())
}

fn read_at_in(path: &Path, shown: Shown) -> Option<PathBuf> {
    let rest = path.strip_prefix("/").unwrap_or(path);
    match shown {
        Shown::AsItIs => Some(path.to_owned()),
        Shown::Whole if path == Path::new("/") || own(path) => {
            Some(Path::new(HOST_ROOT).join(rest))
        }
        _ if !own(path) => Some(path.to_owned()),
        Shown::Parts if top(path).is_some_and(|t| UNDER_RUN_HOST.iter().any(|u| t == *u)) => {
            Some(Path::new("/run/host").join(rest))
        }
        _ => None,
    }
}

/// The path to show for the system's `path`, one that opens it in this
/// program: the same path, but in a Flatpak where the sandbox has
/// another folder at that place, where the system's is ([`read_at`]).
pub fn shown_at(path: &Path) -> PathBuf {
    shown_at_in(path, shown())
}

fn shown_at_in(path: &Path, shown: Shown) -> PathBuf {
    match shown != Shown::AsItIs && own(path) {
        true => read_at_in(path, shown).unwrap_or_else(|| path.to_owned()),
        false => path.to_owned(),
    }
}

/// The system's path for what is shown at `path`: the reverse of
/// [`shown_at`], `/usr/share` for `/run/host/usr/share` or for
/// `/run/host/root/usr/share` in a Flatpak. Any other path is the
/// system's as it is.
pub fn system_of(path: &Path) -> std::borrow::Cow<'_, Path> {
    system_of_in(path, shown())
}

fn system_of_in(path: &Path, shown: Shown) -> std::borrow::Cow<'_, Path> {
    if shown == Shown::AsItIs {
        return path.into();
    }
    if let Ok(rest) = path.strip_prefix(HOST_ROOT) {
        return Path::new("/").join(rest).into();
    }
    match path.strip_prefix("/run/host") {
        Ok(rest)
            if top(&Path::new("/").join(rest))
                .is_some_and(|t| UNDER_RUN_HOST.iter().any(|u| t == *u)) =>
        {
            Path::new("/").join(rest).into()
        }
        _ => path.into(),
    }
}

/// A folder to ask about the disk the system's `path` is on: its number
/// and its room. In a Flatpak that shows the system in parts, the
/// sandbox's `/` is on no disk; the system's `/etc` is on that of `/`.
pub fn disk_at(path: &Path) -> PathBuf {
    match shown() == Shown::Parts && path == Path::new("/") {
        true => PathBuf::from("/run/host/etc"),
        false => read_at(path).unwrap_or_else(|| path.to_owned()),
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
/// terminal stays this process's input and output. Android has no
/// Flatpak, so nothing there starts ffss to do this.
#[cfg(all(unix, not(target_os = "android")))]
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

#[cfg(any(not(unix), target_os = "android"))]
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
    fn a_flatpak_reads_the_systems_root_under_run_host() {
        let read = |p: &str, shown| read_at_in(Path::new(p), shown);
        let at = |p: &str| Some(PathBuf::from(p));
        assert_eq!(read("/usr/share", Shown::AsItIs), at("/usr/share"));
        // Flatpak 1.17 and later show the whole of it.
        assert_eq!(read("/", Shown::Whole), at("/run/host/root"));
        assert_eq!(read("/var/lib", Shown::Whole), at("/run/host/root/var/lib"));
        assert_eq!(read("/usr", Shown::Whole), at("/run/host/root/usr"));
        assert_eq!(read("/home/anna", Shown::Whole), at("/home/anna"));
        // Before, only /usr and /etc, and / is the sandbox's.
        assert_eq!(read("/", Shown::Parts), at("/"));
        assert_eq!(read("/usr/share", Shown::Parts), at("/run/host/usr/share"));
        assert_eq!(read("/etc", Shown::Parts), at("/run/host/etc"));
        assert_eq!(read("/var/lib", Shown::Parts), None);
        assert_eq!(read("/app", Shown::Parts), None);
        assert_eq!(read("/.flatpak-info", Shown::Parts), None);
        assert_eq!(read("/home/anna", Shown::Parts), at("/home/anna"));
        assert_eq!(
            read("/run/media/anna/stick", Shown::Parts),
            at("/run/media/anna/stick")
        );
        // Only a whole part of the path counts.
        assert_eq!(read("/usrdata", Shown::Parts), at("/usrdata"));
    }

    #[test]
    fn what_a_flatpak_shows_of_the_system_is_named_as_the_system_names_it() {
        let shown = |p: &str, s| shown_at_in(Path::new(p), s);
        let system = |p: &str, s| system_of_in(Path::new(p), s).into_owned();
        assert_eq!(shown("/", Shown::Whole), PathBuf::from("/"));
        assert_eq!(
            shown("/var/log", Shown::Whole),
            PathBuf::from("/run/host/root/var/log")
        );
        assert_eq!(
            shown("/home/anna", Shown::Whole),
            PathBuf::from("/home/anna")
        );
        assert_eq!(
            shown("/usr/bin", Shown::Parts),
            PathBuf::from("/run/host/usr/bin")
        );
        assert_eq!(shown("/usr/bin", Shown::AsItIs), PathBuf::from("/usr/bin"));
        for s in [Shown::Whole, Shown::Parts] {
            assert_eq!(
                system("/run/host/root/var/log", s),
                PathBuf::from("/var/log")
            );
            assert_eq!(system("/run/host/root", s), PathBuf::from("/"));
            assert_eq!(system("/run/host/usr/bin", s), PathBuf::from("/usr/bin"));
            assert_eq!(
                system("/run/host/fonts", s),
                PathBuf::from("/run/host/fonts")
            );
            assert_eq!(system("/home/anna", s), PathBuf::from("/home/anna"));
            for path in ["/var/log", "/usr/share", "/etc", "/home/anna"] {
                if let Some(read) = read_at_in(Path::new(path), s) {
                    assert_eq!(system(read.to_str().unwrap(), s), PathBuf::from(path));
                }
            }
        }
        assert_eq!(
            system("/run/host/root/var", Shown::AsItIs),
            PathBuf::from("/run/host/root/var")
        );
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
