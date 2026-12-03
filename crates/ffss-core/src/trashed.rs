//! What is in the trash of the system: the list of it, and taking
//! things out of it, back to where they were or gone for good.
//!
//! Windows and the desktops of Linux let any program read their trash.
//! macOS does not: its trash is the Finder's, and all that can be asked
//! from outside is that the Finder empties it ([`READABLE`]). Android
//! has no trash that an app can use at all.
//!
//! The tests do not put anything into the trash, which would be the
//! trash of whoever runs them. `tests/trash_live.rs` does, when it is
//! asked to.

use std::ffi::OsString;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ops::Outcome;

/// Whether this system lets its trash be read.
pub const READABLE: bool = cfg!(any(
    windows,
    all(unix, not(any(target_os = "macos", target_os = "android")))
));

/// One thing in the trash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Item {
    /// What the system knows it by, among all that is in the trash.
    pub id: OsString,
    /// The name it had.
    pub name: OsString,
    /// The folder it was in.
    pub folder: PathBuf,
    /// When it was moved to the trash, in seconds since 1970, or 0 when
    /// the trash does not say.
    pub when: i64,
}

impl Item {
    /// Where it was, and goes back to.
    pub fn was(&self) -> PathBuf {
        self.folder.join(&self.name)
    }

    /// Its name, for showing.
    pub fn shown(&self) -> String {
        self.name.to_string_lossy().into_owned()
    }
}

/// `3 items`, or the name when it is one.
pub(crate) fn items(found: &[Item]) -> String {
    match found {
        [one] => one.shown(),
        many => format!("{} items", many.len()),
    }
}

#[cfg(any(
    windows,
    all(unix, not(any(target_os = "macos", target_os = "android")))
))]
mod read {
    use super::*;
    use std::collections::HashSet;

    fn raw(item: &Item) -> trash::TrashItem {
        trash::TrashItem {
            id: item.id.clone(),
            name: item.name.clone(),
            original_parent: item.folder.clone(),
            time_deleted: item.when,
        }
    }

    /// Everything in the trash, what was put there last first.
    pub fn list() -> Result<Vec<Item>, String> {
        let found =
            trash::os_limited::list().map_err(|e| format!("Could not read the trash: {e}"))?;
        let mut items: Vec<Item> = (found.into_iter())
            .map(|item| Item {
                // Below zero when the trash does not say.
                when: item.time_deleted.max(0),
                id: item.id,
                name: item.name,
                folder: item.original_parent,
            })
            .collect();
        items.sort_by(|a, b| (b.when.cmp(&a.when)).then_with(|| a.name.cmp(&b.name)));
        Ok(items)
    }

    /// Puts each of `found` back where it was. Nothing that is there
    /// now is replaced: what would replace something stays in the
    /// trash.
    pub(crate) fn put_back(found: &[Item], out: &mut Outcome) {
        let mut going = HashSet::new();
        for item in found {
            let was = item.was();
            if std::fs::symlink_metadata(&was).is_ok() {
                out.errors.push(format!(
                    "{} is there again, so it was left in the trash",
                    item.shown()
                ));
            } else if !going.insert(was.clone()) {
                out.errors.push(format!(
                    "{} is in the trash more than once: only the first of them was put back",
                    item.shown()
                ));
            } else {
                match trash::os_limited::restore_all([raw(item)]) {
                    Ok(()) => {
                        out.made.push(was);
                        out.done += 1;
                    }
                    Err(e) => out.errors.push(format!(
                        "Could not take {} out of the trash: {e}",
                        item.shown()
                    )),
                }
            }
        }
        // It goes back to the trash the way it came.
        if !out.made.is_empty() {
            out.undo = Some(crate::ops::Job::Trash(out.made.clone()));
        }
    }

    /// Deletes each of `found` from the trash, for good.
    pub(crate) fn purge(found: &[Item], out: &mut Outcome) {
        for item in found {
            match trash::os_limited::purge_all([raw(item)]) {
                Ok(()) => out.done += 1,
                Err(e) => out.errors.push(format!(
                    "Could not delete {} from the trash: {e}",
                    item.shown()
                )),
            }
        }
    }

    /// Deletes everything in the trash, for good.
    pub(crate) fn empty(out: &mut Outcome) {
        let all = match list() {
            Ok(all) => all,
            Err(e) => return out.errors.push(e),
        };
        let mut errors = Vec::new();
        for item in &all {
            if let Err(e) = trash::os_limited::purge_all([raw(item)]) {
                errors.push(format!(
                    "Could not delete {} from the trash: {e}",
                    item.shown()
                ));
            }
        }
        out.done = usize::from(errors.is_empty());
        out.errors.extend(errors);
    }
}

#[cfg(target_os = "macos")]
mod read {
    use super::*;

    const FINDER: &str = "The trash of macOS can only be read by the Finder";

    pub fn list() -> Result<Vec<Item>, String> {
        Err(format!("{FINDER}. Open it from the Dock"))
    }

    pub(crate) fn put_back(_found: &[Item], out: &mut Outcome) {
        out.errors.push(format!("{FINDER}. Put it back from there"));
    }

    pub(crate) fn purge(_found: &[Item], out: &mut Outcome) {
        out.errors.push(format!("{FINDER}. Delete it from there"));
    }

    /// The Finder is asked to empty its trash.
    pub(crate) fn empty(out: &mut Outcome) {
        let asked = std::process::Command::new("osascript")
            .args(["-e", "tell application \"Finder\" to empty trash"])
            .output();
        match asked {
            Ok(said) if said.status.success() => out.done = 1,
            Ok(said) => out.errors.push(format!(
                "The Finder did not empty the trash: {}",
                String::from_utf8_lossy(&said.stderr).trim()
            )),
            Err(e) => out
                .errors
                .push(format!("Could not ask the Finder to empty the trash: {e}")),
        }
    }
}

#[cfg(target_os = "android")]
mod read {
    use super::*;

    const NONE: &str = "Android has no trash";

    pub fn list() -> Result<Vec<Item>, String> {
        Err(NONE.into())
    }

    pub(crate) fn put_back(_found: &[Item], out: &mut Outcome) {
        out.errors.push(NONE.into());
    }

    pub(crate) fn purge(_found: &[Item], out: &mut Outcome) {
        out.errors.push(NONE.into());
    }

    pub(crate) fn empty(out: &mut Outcome) {
        out.errors.push(NONE.into());
    }
}

pub use read::list;
pub(crate) use read::{empty, purge, put_back};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_goes_back_to_the_folder_it_was_in() {
        let item = Item {
            id: "1".into(),
            name: "notes.txt".into(),
            folder: PathBuf::from("/home/anna"),
            when: 0,
        };
        assert_eq!(item.was(), PathBuf::from("/home/anna").join("notes.txt"));
        assert_eq!(items(std::slice::from_ref(&item)), "notes.txt");
        assert_eq!(items(&[item.clone(), item]), "2 items");
    }
}
