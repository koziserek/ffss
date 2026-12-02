//! What the shell of a Terminal pane is doing: the folder it is in now,
//! and the program it runs in front, if one runs. The app keeps both
//! when it closes, so that the pane starts its next shell in that folder
//! and offers to run the program again.
//!
//! Linux says both under `/proc`: the folder of a process, and the group
//! of processes that has its terminal, whose first process is the
//! program in front. Other systems are not asked, and the pane keeps the
//! folder its shell started in.
//!
//! In a Flatpak the shell runs on the system, whose processes the
//! sandbox cannot see. The shell writes its number to a file as it
//! starts ([`crate::host::shell`]), in a folder the system and the
//! sandbox share, and the system's `sh` is asked about it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A shell to ask about.
#[derive(Debug)]
pub enum Shell {
    /// A process this program can see, by its number.
    Here(u32),
    /// A shell on the system, seen from a Flatpak: the file it wrote its
    /// number to. The file is removed with this.
    OnSystem(PathBuf),
}

impl Drop for Shell {
    fn drop(&mut self) {
        if let Shell::OnSystem(file) = self {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// What a shell is doing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doing {
    /// The folder it is in, as this program names it.
    pub dir: Option<PathBuf>,
    /// The program in front and what it was given, when it is not the
    /// shell itself.
    pub program: Option<Vec<String>>,
}

/// What `shell` is doing, or `None` when it cannot be asked: it ended,
/// or the system says nothing about its processes. Asking a shell on
/// the system starts a program there: do it away from the window.
pub fn ask(shell: &Shell) -> Option<Doing> {
    match shell {
        Shell::Here(pid) => here(*pid),
        Shell::OnSystem(file) => on_system(file),
    }
}

#[cfg(target_os = "linux")]
fn here(pid: u32) -> Option<Doing> {
    let proc = Path::new("/proc").join(pid.to_string());
    let stat = std::fs::read_to_string(proc.join("stat")).ok()?;
    let dir = std::fs::read_link(proc.join("cwd")).ok();
    let program = (front(&stat))
        .and_then(|group| std::fs::read(format!("/proc/{group}/cmdline")).ok())
        .and_then(|line| words(&line));
    Some(Doing { dir, program })
}

#[cfg(not(target_os = "linux"))]
fn here(_pid: u32) -> Option<Doing> {
    None
}

/// The group of processes in front on the terminal of a process, from
/// what `/proc/<pid>/stat` says of it, when that is not the process's
/// own group. Its name is in brackets and may hold spaces and brackets
/// itself, so the fields are counted from the last one.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn front(stat: &str) -> Option<u32> {
    let rest = stat.get(stat.rfind(')')? + 2..)?;
    let fields: Vec<&str> = rest.split(' ').collect();
    // After the name: state, parent, group, session, terminal, the group
    // in front on the terminal.
    let group: i64 = fields.get(2)?.parse().ok()?;
    let in_front: i64 = fields.get(5)?.parse().ok()?;
    (in_front > 0 && in_front != group).then_some(in_front as u32)
}

/// The words of a program's `cmdline`, which ends each with a zero byte.
fn words(line: &[u8]) -> Option<Vec<String>> {
    let words: Vec<String> = (line.strip_suffix(&[0]).unwrap_or(line))
        .split(|b| *b == 0)
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    (!words.iter().all(String::is_empty)).then_some(words)
}

fn on_system(file: &Path) -> Option<Doing> {
    let out = crate::host::sh(system_script(file)?.as_ref(), None)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let doing = read_answer(&out.stdout)?;
    Some(Doing {
        dir: doing.dir.map(|dir| crate::host::sandbox_path(&dir)),
        ..doing
    })
}

/// What the system's `sh` is given to say what the shell whose number
/// is in `file` is doing: the folder, a zero byte, and the `cmdline` of
/// the program in front if there is one. As [`here`] reads it.
fn system_script(file: &Path) -> Option<String> {
    // The file is one of ours, but a quote would end the word early.
    let file = file.to_str().filter(|f| !f.contains('\''))?;
    Some(format!(
        "set -f; p=$(cat '{file}') && cd /proc/\"$p\" && readlink cwd && printf '\\0' && \
         s=$(cat stat) && set -- ${{s##*') '}} && [ \"$6\" -gt 0 ] && [ \"$6\" != \"$3\" ] && \
         cat /proc/\"$6\"/cmdline; exit 0"
    ))
}

/// What [`system_script`] printed.
fn read_answer(out: &[u8]) -> Option<Doing> {
    let zero = out.iter().position(|b| *b == 0)?;
    let dir = String::from_utf8_lossy(&out[..zero]);
    let dir = dir.strip_suffix('\n').unwrap_or(&dir);
    Some(Doing {
        dir: (!dir.is_empty()).then(|| PathBuf::from(dir)),
        program: words(&out[zero + 1..]),
    })
}

/// A new file for a shell on the system to write its number to, in the
/// folder that the sandbox of a Flatpak shares with the system. `None`
/// outside a Flatpak, where the shell is asked by its number.
pub fn number_file() -> Option<PathBuf> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    if !crate::host::in_flatpak() {
        return None;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let id = std::env::var_os("FLATPAK_ID")?;
    let dir = Path::new(&runtime).join("app").join(id);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    Some(dir.join(format!("shell-{}-{n}", std::process::id())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_group_in_front_is_counted_from_after_the_name() {
        let shell = "4242 (ba) sh) S 1 4242 4242 34817 5000 4194560 0";
        assert_eq!(front(shell), Some(5000));
        // The shell itself is in front.
        assert_eq!(front("4242 (bash) S 1 4242 4242 34817 4242 0"), None);
        // No terminal.
        assert_eq!(front("4242 (bash) S 1 4242 4242 0 -1 0"), None);
        assert_eq!(front("nonsense"), None);
    }

    #[test]
    fn the_words_of_a_program_are_split_at_zero_bytes() {
        assert_eq!(
            words(b"cargo\0watch\0-x\0test run\0"),
            Some(vec![
                "cargo".into(),
                "watch".into(),
                "-x".into(),
                "test run".into()
            ])
        );
        assert_eq!(words(b""), None);
    }

    #[test]
    fn the_answer_of_the_system_is_a_folder_and_a_program() {
        let doing = read_answer(b"/home/anna/src\n\0vim\0notes.md\0").unwrap();
        assert_eq!(doing.dir, Some("/home/anna/src".into()));
        assert_eq!(doing.program, Some(vec!["vim".into(), "notes.md".into()]));
        let idle = read_answer(b"/home/anna\n\0").unwrap();
        assert_eq!((idle.dir, idle.program), (Some("/home/anna".into()), None));
        assert_eq!(read_answer(b""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_here_and_one_asked_through_sh_are_in_their_folders() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .current_dir(&dir)
            .spawn()
            .unwrap();
        let doing = ask(&Shell::Here(child.id())).unwrap();
        assert_eq!(doing.dir.as_ref(), Some(&dir));
        // What the system's sh is asked in a Flatpak, asked of this one.
        let file = dir.join(format!("ffss-shell-test-{}", std::process::id()));
        std::fs::write(&file, child.id().to_string()).unwrap();
        let script = system_script(&file).unwrap();
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&file);
        let _ = child.kill();
        let _ = child.wait();
        let answer = read_answer(&out.stdout).unwrap();
        assert_eq!(answer.dir, doing.dir);
        assert_eq!(answer.program, doing.program);
        assert_eq!(ask(&Shell::Here(u32::MAX)), None);
    }
}
