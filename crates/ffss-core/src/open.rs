//! Opening a file with the program the system has for it.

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
