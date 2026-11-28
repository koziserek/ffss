//! Running a program of the system when ffss itself runs in a Flatpak.
//!
//! A Flatpak sees the user's files (ffss's is given the whole disk) but
//! not the user's programs: its `/usr` is the runtime's. A program that
//! the user names, and the shell of a Terminal pane, are therefore asked
//! of the system through `flatpak-spawn --host`, which the Flatpak of ffss
//! is allowed to call. Outside a Flatpak a program runs as it is.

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

/// What a Terminal pane runs in place of the shell inside the sandbox,
/// which has none of the user's programs: the user's own shell on the
/// system, in the folder `dir`. `None` outside a Flatpak, where the pane
/// starts the user's shell itself.
pub fn shell(dir: &Path) -> Option<(String, Vec<String>)> {
    if !in_flatpak() {
        return None;
    }
    let mut args = vec![
        "--host".to_owned(),
        "--watch-bus".to_owned(),
        // flatpak-spawn passes on none of the sandbox's settings by itself.
        "--env=TERM=xterm-256color".to_owned(),
        "--env=COLORTERM=truecolor".to_owned(),
    ];
    if let Some(dir) = system_path(dir).and_then(|dir| dir.to_str().map(str::to_owned)) {
        args.push(format!("--directory={dir}"));
    }
    // $SHELL is read by the system's sh, so it is the user's shell there.
    args.extend(["--", "/bin/sh", "-c", "exec \"${SHELL:-/bin/sh}\""].map(str::to_owned));
    Some(("flatpak-spawn".to_owned(), args))
}

/// The path the system has for the folder that the sandbox calls `dir`.
/// The system's own /usr and /etc are under /run/host in the sandbox;
/// the sandbox's /usr, /etc and /app are not on the system at all, and
/// give `None`, which starts the shell in the home folder.
fn system_path(dir: &Path) -> Option<std::path::PathBuf> {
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
        assert_eq!(shell(Path::new("/tmp")), None);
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
