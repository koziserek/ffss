//! What is kept from one run for the next, read part by part.
//!
//! eframe keeps the app's state as one RON text, and serde reads it all
//! or nothing: one part this version cannot read, such as a pane that an
//! older version wrote in a form of its own, took every other part with
//! it, and the shortcuts, the themes and the settings were gone. The
//! next save then wrote the defaults over the file.
//!
//! So when the whole cannot be read, each part is tried alone ([`read`]),
//! the parts that read are taken and the others are named. Every part
//! of the state must then have a default. What could not be read stays
//! in a copy of the file beside it ([`keep_copy`]), which the next save
//! does not touch.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

/// What [`read`] could take from a text.
pub struct Read<T> {
    /// The state, or `None` when nothing of it could be read.
    pub value: Option<T>,
    /// The parts that could not be read, by their names in the text.
    pub left_out: Vec<String>,
}

/// Reads the RON text of a struct, all of it if it can, or else each of
/// its parts that can be read, the rest taking their defaults.
pub fn read<T: DeserializeOwned>(text: &str) -> Read<T> {
    if let Ok(value) = ron::from_str(text) {
        return Read {
            value: Some(value),
            left_out: Vec::new(),
        };
    }
    let Some(parts) = parts(text) else {
        return Read {
            value: None,
            left_out: Vec::new(),
        };
    };
    let (good, bad): (Vec<_>, Vec<_>) = (parts.into_iter())
        .partition(|(name, value)| ron::from_str::<T>(&format!("({name}:{value})")).is_ok());
    let kept: Vec<String> = good.iter().map(|(n, v)| format!("{n}:{v}")).collect();
    let value = ron::from_str(&format!("({})", kept.join(","))).ok();
    Read {
        left_out: bad.into_iter().map(|(name, _)| name.to_owned()).collect(),
        value,
    }
}

/// The parts of a struct written as RON, `(name: value, …)`, each as its
/// name and the text of its value. `None` for a text that is not one.
fn parts(text: &str) -> Option<Vec<(&str, &str)>> {
    let text = text.trim();
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    for (i, c) in inner.char_indices() {
        if let Some(q) = quote {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if c == q => quote = None,
                _ => {}
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                parts.push(part(&inner[start..i])?);
                start = i + 1;
            }
            _ => {}
        }
    }
    if quote.is_some() || depth != 0 {
        return None;
    }
    // A comma may end the last part.
    if !inner[start..].trim().is_empty() {
        parts.push(part(&inner[start..])?);
    }
    Some(parts)
}

/// `name: value` as its name and its value.
fn part(text: &str) -> Option<(&str, &str)> {
    let (name, value) = text.split_once(':')?;
    let name = name.trim();
    let named = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    named.then_some((name, value.trim()))
}

/// Copies the file of the kept state beside it, under a name that says
/// when, so that what could not be read is not lost when the state is
/// next saved. The copy's path, or `None` when there is no file or it
/// could not be copied.
pub fn keep_copy(file: &Path) -> Option<PathBuf> {
    let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let mut name = file.file_name()?.to_os_string();
    name.push(format!(".unread-{stamp}"));
    let copy = file.with_file_name(name);
    std::fs::copy(file, &copy).ok()?;
    Some(copy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(default)]
    struct State {
        keys: Vec<String>,
        dark: bool,
        name: String,
        size: Option<u8>,
    }

    #[test]
    fn a_text_that_reads_whole_is_taken_whole() {
        let read: Read<State> = read(r#"(keys:["F5"],dark:true,name:"a",size:Some(3))"#);
        assert!(read.left_out.is_empty());
        let state = read.value.unwrap();
        assert_eq!(state.keys, ["F5"]);
        assert_eq!(state.size, Some(3));
    }

    #[test]
    fn a_part_that_cannot_be_read_does_not_take_the_others_with_it() {
        // `size` is too large, as a part that a newer or older version
        // wrote in a form this one does not know.
        let text =
            r#"(keys:["F5","Ctrl+(", "a,b)"],dark:true,size:Some(300),name:"x, \"y\" (z)",)"#;
        let read: Read<State> = read(text);
        assert_eq!(read.left_out, ["size"]);
        let state = read.value.unwrap();
        assert_eq!(state.keys, ["F5", "Ctrl+(", "a,b)"]);
        assert!(state.dark);
        assert_eq!(state.name, r#"x, "y" (z)"#);
        assert_eq!(state.size, None);
    }

    #[test]
    fn a_text_that_is_no_struct_gives_nothing() {
        for text in ["", "nonsense", "(keys:[\"F5\"", "(keys:[\"F5\"]))"] {
            let read: Read<State> = read(text);
            assert!(read.value.is_none(), "{text}");
        }
    }

    #[test]
    fn a_copy_of_the_file_is_kept_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.ron");
        std::fs::write(&file, "(keys:[])").unwrap();
        let copy = keep_copy(&file).unwrap();
        assert_eq!(copy.parent(), Some(dir.path()));
        let name = copy.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("app.ron.unread-"), "{name}");
        assert_eq!(std::fs::read_to_string(copy).unwrap(), "(keys:[])");
        assert!(keep_copy(&dir.path().join("none.ron")).is_none());
    }
}
