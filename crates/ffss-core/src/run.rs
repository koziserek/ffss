//! Running a file that is a program, a script or a binary, in a Terminal
//! pane, where what it writes can be read and what it asks can be
//! answered.
//!
//! On Linux and macOS a file is a program when it is marked as one
//! (its x bits, [`Entry::program`](crate::Entry::program)); a shell
//! script that is not marked is still run, by `/bin/sh`. On Windows the
//! extension says it. Enter runs a marked file only when its first bytes
//! say it is one ([`starts_a_program`]): on a disk that marks every file,
//! as one formatted for Windows does when Linux reads it, a picture must
//! still open as a picture.
//!
//! An application of macOS is a folder whose name ends in `.app`. It has
//! windows of its own, so it is started by the system ([`start_app`])
//! and not in a Terminal pane.
//!
//! From a Flatpak the program runs on the system, as the shell of a
//! Terminal pane does: see [`host`](crate::host).

use std::path::Path;

/// Whether a file that is not marked as a program is run all the same,
/// by `/bin/sh`: a shell script, by its name.
pub fn is_shell_script(name: &str) -> bool {
    cfg!(unix) && name.to_ascii_lowercase().ends_with(".sh")
}

/// The extensions that make a file a program on Windows.
const WINDOWS: [&str; 4] = ["exe", "com", "bat", "cmd"];

/// Whether the name says the file is a program on Windows.
pub fn is_windows_program(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower
        .rsplit_once('.')
        .is_some_and(|(_, ext)| WINDOWS.contains(&ext))
}

/// Whether a folder of this name is an application that this system can
/// start: on macOS, one that ends in `.app`. Elsewhere it is a folder
/// like any other.
pub fn is_app(name: &str) -> bool {
    cfg!(target_os = "macos") && has_app_name(name)
}

/// Whether the name is one that macOS gives an application.
fn has_app_name(name: &str) -> bool {
    (name.rsplit_once('.'))
        .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("app"))
}

/// Starts the application in the folder `path`, as a double click in the
/// Finder does: one that already runs comes to the front. Returns when
/// the system has started it, or said why it cannot, which may take as
/// long as the system needs to check an application that is new to it.
pub fn start_app(path: &Path) -> Result<(), String> {
    // `open` may show a folder that is only named as one in the Finder,
    // and say that all went well. An app made for the iPad has its parts
    // in `Wrapper`.
    if !path.join("Contents/Info.plist").exists() && !path.join("Wrapper").exists() {
        return Err(format!(
            "Could not run {}: there is no whole app in it. Open it as a folder to see what it holds",
            path.display()
        ));
    }
    let said = std::process::Command::new("open")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Could not run {}: {e}", path.display()))?;
    if said.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&said.stderr);
    let why = why.split_whitespace().collect::<Vec<_>>().join(" ");
    Err(match why.is_empty() {
        true => format!("Could not run {}", path.display()),
        false => format!("Could not run {}: {why}", path.display()),
    })
}

/// Whether a file whose details are `meta` is marked as a program its
/// owner, its group or anyone may run. On Windows its name says so.
pub fn is_marked(name: &str, meta: &std::fs::Metadata) -> bool {
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = name;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        is_windows_program(name)
    }
}

/// Whether `head`, the first bytes of a file, are those of a program:
/// a script that names what runs it (`#!`), or a binary of Linux (ELF)
/// or of macOS (Mach-O).
pub fn starts_a_program(head: &[u8]) -> bool {
    const MAGIC: [&[u8]; 7] = [
        b"#!",
        b"\x7fELF",
        b"\xfe\xed\xfa\xce",
        b"\xfe\xed\xfa\xcf",
        b"\xce\xfa\xed\xfe",
        b"\xcf\xfa\xed\xfe",
        // Several Mach-O binaries in one, as macOS has for two kinds of
        // processor.
        b"\xca\xfe\xba\xbe",
    ];
    MAGIC.iter().any(|m| head.starts_with(m))
}

/// Whether Enter is to run the file at `path` rather than open it: it is
/// marked as a program and starts as one. Reads the start of the file.
/// Never on Windows, where the system's own way of opening a program
/// already runs it.
pub fn on_enter(path: &Path) -> bool {
    if !cfg!(unix) {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    if !is_marked(&name, &meta) {
        return false;
    }
    let mut head = [0u8; 4];
    let read = std::fs::File::open(path).and_then(|mut f| {
        use std::io::Read;
        f.read(&mut head)
    });
    read.is_ok_and(|n| starts_a_program(&head[..n]))
}

/// What a Terminal pane starts to run the file at `path`, given as the
/// program and the words after it: the file itself, or `/bin/sh` with a
/// shell script that is not marked as a program. From a Flatpak, what
/// has the system run it.
pub fn in_terminal(path: &Path) -> Result<(String, Vec<String>), String> {
    let Some(file) = path.to_str() else {
        return Err(format!(
            "{} cannot be run: its name is not text that a program can be given",
            path.display()
        ));
    };
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Could not run {}: {e}", path.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let marked = is_marked(&name, &meta);
    if !crate::host::in_flatpak() {
        let mut words = command(file, &name, marked).into_iter();
        let program = words.next().unwrap_or_default();
        return Ok((program, words.collect()));
    }
    let sandboxed = || {
        format!(
            "{} is inside ffss's own sandbox, which the system cannot run",
            path.display()
        )
    };
    // The system may know the file under another path.
    let on_system = crate::host::system_path(path).ok_or_else(sandboxed)?;
    let file = on_system.to_str().ok_or_else(sandboxed)?;
    let dir = path.parent().unwrap_or(Path::new("/"));
    crate::host::on_terminal(&command(file, &name, marked), dir).ok_or_else(sandboxed)
}

/// The words that run `file`, whose name is `name`: the file itself when
/// it is `marked` as a program, else what runs its kind.
fn command(file: &str, name: &str, marked: bool) -> Vec<String> {
    let lower = name.to_ascii_lowercase();
    if cfg!(windows) && (lower.ends_with(".bat") || lower.ends_with(".cmd")) {
        return ["cmd", "/c", file].map(str::to_owned).to_vec();
    }
    match !marked && is_shell_script(name) {
        true => vec!["/bin/sh".to_owned(), file.to_owned()],
        false => vec![file.to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_and_binaries_are_told_by_their_first_bytes() {
        assert!(starts_a_program(b"#!/bin/sh\necho hi"));
        assert!(starts_a_program(b"\x7fELF\x02\x01"));
        assert!(starts_a_program(b"\xcf\xfa\xed\xfe"));
        // A picture on a disk that marks every file.
        assert!(!starts_a_program(b"\xff\xd8\xff\xe0"));
        assert!(!starts_a_program(b"echo hi"));
        assert!(!starts_a_program(b""));
    }

    #[test]
    fn the_extension_makes_a_program_on_windows() {
        assert!(is_windows_program("setup.EXE"));
        assert!(is_windows_program("build.bat"));
        assert!(!is_windows_program("notes.txt"));
        assert!(!is_windows_program("exe"));
    }

    #[test]
    fn an_application_is_told_by_its_name() {
        assert!(has_app_name("Safari.app"));
        assert!(has_app_name("Old Game.APP"));
        assert!(!has_app_name(".app"));
        assert!(!has_app_name("app"));
        assert!(!has_app_name("Safari.app.zip"));
        assert_eq!(is_app("Safari.app"), cfg!(target_os = "macos"));
    }

    #[test]
    fn a_folder_that_is_only_named_as_an_application_is_not_started() {
        let dir = tempfile::tempdir().unwrap();
        let said = start_app(dir.path()).unwrap_err();
        assert!(said.contains("no whole app"), "{said}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_application_is_started() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Ffss Test.app");
        let inside = app.join("Contents/MacOS");
        std::fs::create_dir_all(&inside).unwrap();
        // It has no window and no icon in the Dock, and ends at once.
        std::fs::write(
            app.join("Contents/Info.plist"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
             <key>CFBundleExecutable</key><string>go</string>\
             <key>CFBundleIdentifier</key><string>io.github.koziserek.ffss.test</string>\
             <key>CFBundlePackageType</key><string>APPL</string>\
             <key>LSUIElement</key><true/></dict></plist>\n",
        )
        .unwrap();
        let ran = dir.path().join("ran");
        let go = inside.join("go");
        std::fs::write(&go, format!("#!/bin/sh\n: > '{}'\n", ran.display())).unwrap();
        std::fs::set_permissions(&go, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(start_app(&app), Ok(()));
        let start = std::time::Instant::now();
        while !ran.exists() {
            assert!(start.elapsed().as_secs() < 60, "it was not started");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_script_that_is_not_marked_is_run_by_sh() {
        assert_eq!(
            command("/home/anna/x.sh", "x.sh", true),
            ["/home/anna/x.sh"]
        );
        assert_eq!(
            command("/home/anna/x.sh", "x.sh", false),
            ["/bin/sh", "/home/anna/x.sh"]
        );
        assert_eq!(
            command("/home/anna/tool", "tool", true),
            ["/home/anna/tool"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn enter_runs_a_marked_file_only_when_it_starts_as_a_program() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8], mode: u32| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        assert!(on_enter(&write("go.sh", b"#!/bin/sh\necho hi\n", 0o755)));
        assert!(!on_enter(&write(
            "plain.sh",
            b"#!/bin/sh\necho hi\n",
            0o644
        )));
        assert!(!on_enter(&write("photo.jpg", b"\xff\xd8\xff\xe0", 0o777)));
        assert!(!on_enter(&dir.path().join("gone")));
        assert!(!on_enter(dir.path()));
    }

    #[cfg(unix)]
    #[test]
    fn outside_a_flatpak_the_file_is_run_as_it_is() {
        if crate::host::in_flatpak() {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plain.sh");
        std::fs::write(&path, "echo hi\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let file = path.to_str().unwrap().to_owned();
        assert_eq!(
            in_terminal(&path),
            Ok(("/bin/sh".to_owned(), vec![file.clone()]))
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(in_terminal(&path), Ok((file, vec![])));
        assert!(in_terminal(&dir.path().join("gone")).is_err());
    }
}
