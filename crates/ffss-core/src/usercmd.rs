//! The user's own commands: a line for the system's shell, with marks
//! that stand for the files it is about, as the file managers with two
//! panes have them in their menu of the user's commands.
//!
//! | Mark | Stands for |
//! | --- | --- |
//! | `%f` | The path of what the cursor is on |
//! | `%n` | Its name |
//! | `%s` | The paths of what is selected, or of what the cursor is on |
//! | `%d` | The folder that is shown |
//! | `%o` | The folder of the other Files pane |
//! | `%%` | `%` itself |
//!
//! Each path is put in quotes for the shell, so that a name with spaces
//! or quotes in it is one word. A command runs in the folder that is
//! shown: in the background, or in a Terminal pane where what it writes
//! can be read. From a Flatpak it runs on the system.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A command of the user's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserCommand {
    /// What it is called in the menus and the command search.
    pub name: String,
    /// The line for the shell, with the marks above in it.
    pub line: String,
    /// It runs in a Terminal pane, where what it writes is shown. Else
    /// it runs in the background, and only a failure is said.
    #[serde(default)]
    pub terminal: bool,
}

/// What the marks of a line stand for.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// The folder that is shown.
    pub dir: PathBuf,
    /// What the cursor is on.
    pub cursor: Option<PathBuf>,
    /// What is selected; empty when nothing is.
    pub selected: Vec<PathBuf>,
    /// The folder of the other Files pane.
    pub other: Option<PathBuf>,
}

/// A path as one word for the shell of this system.
pub fn quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        // cmd takes a word in double quotes; a name cannot have one.
        return format!("\"{text}\"");
    }
    // In single quotes nothing is special but the quote itself, which
    // ends them, is written as \' and opens them again.
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The line with each mark replaced by what it stands for. A mark whose
/// thing is not there says so, and nothing is run.
pub fn expand(line: &str, context: &Context) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('f') => out.push_str(&quote(cursor(context)?)),
            Some('n') => {
                let name = cursor(context)?.file_name().unwrap_or_default();
                // A name that starts with - would be read as an option.
                match name.as_encoded_bytes().starts_with(b"-") {
                    true => out.push_str(&quote(&Path::new(".").join(name))),
                    false => out.push_str(&quote(Path::new(name))),
                }
            }
            Some('s') => {
                let words: Vec<String> = match context.selected.as_slice() {
                    [] => vec![quote(cursor(context)?)],
                    many => many.iter().map(|p| quote(p)).collect(),
                };
                out.push_str(&words.join(" "));
            }
            Some('d') => out.push_str(&quote(&context.dir)),
            Some('o') => match &context.other {
                Some(other) => out.push_str(&quote(other)),
                None => {
                    return Err(
                        "%o is the folder of the other Files pane, and there is none".into(),
                    );
                }
            },
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    Ok(out)
}

fn cursor(context: &Context) -> Result<&Path, String> {
    (context.cursor.as_deref())
        .ok_or_else(|| "The cursor is on nothing, which %f, %n and %s ask for".into())
}

/// Why the line cannot run in the folder `dir`: one in an archive or on
/// a server is not a folder of the system.
pub fn refused(dir: &Path) -> Option<String> {
    if crate::remote::is_inside(dir) || crate::archive::is_inside(dir) {
        return Some(format!(
            "{} is not a folder on this machine's disk: your commands run only there",
            dir.display()
        ));
    }
    None
}

/// The program and the words after it that run `line` in a Terminal
/// pane in the folder `dir`. From a Flatpak, what has the system run it.
pub fn in_terminal(line: &str, dir: &Path) -> Result<(String, Vec<String>), String> {
    let words: Vec<String> = match cfg!(windows) {
        true => ["cmd", "/C", line].map(str::to_owned).to_vec(),
        false => ["/bin/sh", "-c", line].map(str::to_owned).to_vec(),
    };
    if crate::host::in_flatpak() {
        return crate::host::on_terminal(&words, dir).ok_or_else(|| {
            format!(
                "{} is inside ffss's own sandbox, which the system cannot run in",
                dir.display()
            )
        });
    }
    let mut words = words.into_iter();
    let program = words.next().unwrap_or_default();
    Ok((program, words.collect()))
}

/// Runs `line` in the background in the folder `dir`, and waits for it
/// on a thread: `done` is told how it ended, `Err` with why when it did
/// not end well.
pub fn start(line: &str, dir: &Path, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    use std::process::Stdio;
    let mut command = match cfg!(windows) {
        true => {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", line]).current_dir(dir);
            c
        }
        false => crate::host::sh(std::ffi::OsStr::new(line), Some(dir)),
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let line = line.to_owned();
    match command.spawn() {
        Err(e) => done(Err(format!("Could not run {line}: {e}"))),
        Ok(child) => {
            std::thread::spawn(move || {
                let went = match child.wait_with_output() {
                    Ok(out) if out.status.success() => Ok(()),
                    Ok(out) => {
                        let said = String::from_utf8_lossy(&out.stderr);
                        let said = said.trim().lines().last().unwrap_or_default().to_owned();
                        Err(match out.status.code() {
                            Some(code) if said.is_empty() => {
                                format!("{line} ended with code {code}")
                            }
                            Some(code) => format!("{line} ended with code {code}: {said}"),
                            None => format!("{line} was stopped"),
                        })
                    }
                    Err(e) => Err(format!("Could not run {line}: {e}")),
                };
                done(went);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            dir: PathBuf::from("/home/anna/photos"),
            cursor: Some(PathBuf::from("/home/anna/photos/rome 1.jpg")),
            selected: vec![],
            other: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn marks_become_quoted_paths() {
        let mut c = context();
        assert_eq!(
            expand("convert %f %d/small-%%.png", &c).unwrap(),
            "convert '/home/anna/photos/rome 1.jpg' '/home/anna/photos'/small-%.png"
        );
        assert_eq!(expand("echo %n", &c).unwrap(), "echo 'rome 1.jpg'");
        assert_eq!(
            expand("ls %s", &c).unwrap(),
            "ls '/home/anna/photos/rome 1.jpg'"
        );
        c.cursor = Some("/home/anna/photos/-rf".into());
        assert_eq!(expand("rm %n", &c).unwrap(), "rm './-rf'");
        c.selected = vec!["/a/it's".into(), "/b".into()];
        assert_eq!(expand("ls %s", &c).unwrap(), r"ls '/a/it'\''s' '/b'");
        assert!(expand("cp %s %o", &c).is_err());
        c.other = Some("/x".into());
        assert_eq!(
            expand("cp %s %o", &c).unwrap(),
            r"cp '/a/it'\''s' '/b' '/x'"
        );
        assert_eq!(expand("100%", &c).unwrap(), "100%");
        assert_eq!(expand("%q", &c).unwrap(), "%q");
        c.cursor = None;
        assert!(expand("echo %f", &c).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn marks_become_paths_in_double_quotes_for_cmd() {
        let mut c = context();
        assert_eq!(
            expand("echo %n %f", &c).unwrap(),
            r#"echo "rome 1.jpg" "/home/anna/photos/rome 1.jpg""#
        );
        c.cursor = None;
        assert!(expand("echo %f", &c).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn runs_in_the_folder_and_says_how_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let sent = tx.clone();
        start("echo hi > made.txt", dir.path(), move |went| {
            sent.send(went).unwrap()
        });
        assert_eq!(rx.recv().unwrap(), Ok(()));
        assert!(dir.path().join("made.txt").exists());
        start("echo no >&2; exit 3", dir.path(), move |went| {
            tx.send(went).unwrap()
        });
        let went = rx.recv().unwrap().unwrap_err();
        assert!(went.contains("code 3: no"), "{went}");
    }

    #[test]
    fn refuses_a_server() {
        assert!(refused(Path::new("sftp://nas/srv")).is_some());
        assert_eq!(refused(&std::env::temp_dir()), None);
    }
}
