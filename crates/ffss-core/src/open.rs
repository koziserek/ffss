//! Opening a file with the program the system has for it, or with one
//! the user names.
//!
//! The user names a program as a command (on macOS as the name of an
//! application), or, on a Linux desktop, as the file that describes it
//! there (`org.gimp.GIMP.desktop`): [`with`] takes either.

use std::path::Path;
use std::process::{Command, Stdio};

/// Asks the system to open `path` with its usual program: what a double
/// click on the file does in the system's own file manager. Returns once
/// the system was asked, not when the program closes.
pub fn with_system(path: &Path) -> Result<(), String> {
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(path);
        c
    } else if cfg!(windows) {
        // Explorer opens a file as a double click in it would, and does
        // not read its argument as a command line the way `start` does.
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            // The launcher ends soon, and has to be waited for, or it
            // stays a dead process of ffss's until ffss ends.
            std::thread::spawn(move || child.wait());
        })
        .map_err(|e| format!("Could not open {}: {e}", path.display()))
}

/// Opens `path` with the program `program` names. On Linux and Windows it
/// is a command, which may be followed by words it is to be given before
/// the path: `gimp`, `code --new-window`. On macOS it is the name of an
/// application, as `open -a` takes it: `TextEdit`.
pub fn with_program(program: &str, path: &Path) -> Result<(), String> {
    let mut words = program.split_whitespace();
    let Some(first) = words.next() else {
        return Err("Name a program to open it with".into());
    };
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg("-a").arg(program.trim());
        c
    } else {
        // From a Flatpak the program is the system's, not the sandbox's.
        let mut c = crate::host::command(first);
        c.args(words);
        c
    };
    command
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || child.wait());
        })
        .map_err(|e| {
            format!(
                "Could not open {} with {}: {e}",
                path.display(),
                program.trim()
            )
        })
}

/// Opens `path` to change its text, whatever kind of file it is: in the
/// system's text editor on macOS, in Notepad on Windows, and on a Linux
/// desktop in the program it opens plain text with. Where the desktop
/// names none, the file is opened as with [`with_system`].
pub fn to_edit(path: &Path, catalog: &crate::offers::Catalog) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") {
        // `open -t` is the system's own way to the text editor.
        let mut c = Command::new("open");
        c.arg("-t");
        c
    } else if cfg!(windows) {
        Command::new("notepad")
    } else {
        return match catalog.text_editors().first() {
            Some(run) => run.start(&[path.to_owned()]),
            None => with_system(path),
        };
    };
    let mut command = program;
    command
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || child.wait());
        })
        .map_err(|e| format!("Could not open {} to edit it: {e}", path.display()))
}

/// Whether `program` names the file of a desktop that describes a
/// program (`gimp.desktop`), not a command.
pub fn is_desktop_file(program: &str) -> bool {
    let program = program.trim();
    program.ends_with(".desktop") && !program.contains(char::is_whitespace)
}

/// Opens `path` with what `program` names: a program of the desktop
/// that `catalog` knows by the name of its file, or else a command as
/// [`with_program`] takes it.
pub fn with(program: &str, path: &Path, catalog: &crate::offers::Catalog) -> Result<(), String> {
    if !is_desktop_file(program) {
        return with_program(program, path);
    }
    match catalog.program(program.trim()) {
        Some(run) => run.start(&[path.to_owned()]),
        None => Err(format!(
            "Could not open {}: the program {} is not installed. Choose another in Edit > File types",
            path.display(),
            program.trim()
        )),
    }
}
