//! Archives that are locked with a password.
//!
//! A password the user typed is kept here for as long as ffss runs, in
//! memory only, by the path that leads to its archive. Whatever reads an
//! archive takes a [`Lock`] with it: the password if one is known, and a
//! note of whether the archive asked for one, or refused the one it got.
//! Those notes are kept in the order they were made ([`asked_since`]) for
//! whoever can ask the user, and [`unlock`] tries what was typed before
//! it is kept.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Said of an archive that was read without the password it needs.
pub(super) const LOCKED: &str = "it is locked with a password";

/// Said of an archive that was read with a password that is not its own.
pub(super) const WRONG: &str = "the password is not the right one";

/// The passwords that were typed and found right, by the path that leads
/// to the archive.
static KNOWN: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// The archives that asked for a password and were not unlocked since,
/// each with the number of its asking, the last one at the end; and the
/// number of the next asking.
static ASKED: Mutex<(Vec<(u64, Locked)>, u64)> = Mutex::new((Vec::new(), 1));

/// How many archives that asked are remembered.
const REMEMBERED: usize = 64;

/// An archive that could not be read for want of its password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// The path that leads to the archive.
    pub archive: PathBuf,
    /// A password was known, and the archive refused it.
    pub wrong: bool,
}

/// What one reading of an archive knows about its password.
pub(super) struct Lock {
    password: Option<String>,
    /// The password is being tried, and nothing else is wanted of the
    /// archive.
    trying: bool,
    /// Set when the archive asked for a password: true when it refused
    /// the one it was given.
    refused: Cell<Option<bool>>,
}

impl Lock {
    /// With the password that is known for the archive at `at`.
    pub(super) fn of(at: &Path) -> Lock {
        let known = KNOWN.lock().ok().and_then(|known| {
            let found = known.iter().find(|k| k.0 == at);
            found.map(|k| k.1.clone())
        });
        Lock::with(known)
    }

    pub(super) fn with(password: Option<String>) -> Lock {
        Lock {
            password,
            trying: false,
            refused: Cell::new(None),
        }
    }

    /// Whether this reading is there to try the password.
    pub(super) fn trying(&self) -> bool {
        self.trying
    }

    pub(super) fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    /// Notes that the archive did not open to what this holds, and says
    /// so: it wants a password, or another one.
    pub(super) fn refuse(&self) -> String {
        let wrong = self.password.is_some();
        self.refused.set(Some(wrong));
        match wrong {
            true => WRONG.to_owned(),
            false => LOCKED.to_owned(),
        }
    }

    /// Whether the archive asked for a password during this reading.
    pub(super) fn refused(&self) -> bool {
        self.refused.get().is_some()
    }

    /// Passes on what this reading found to whoever asks the user. A
    /// password that was refused is not tried again.
    pub(super) fn settle(&self, at: &Path) {
        let Some(wrong) = self.refused.get() else {
            return;
        };
        if wrong {
            forget(at);
        }
        if let Ok(mut asked) = ASKED.lock() {
            let (all, next) = &mut *asked;
            all.retain(|a| a.1.archive != at);
            let archive = at.to_owned();
            all.push((*next, Locked { archive, wrong }));
            *next += 1;
            if all.len() > REMEMBERED {
                all.remove(0);
            }
        }
    }
}

/// Takes `at` out of the archives that asked for a password.
pub(super) fn answered(at: &Path) {
    if let Ok(mut asked) = ASKED.lock() {
        asked.0.retain(|a| a.1.archive != at);
    }
}

/// The archives that asked for a password after the asking with the
/// number `after`, in the order they asked, and the number to pass the
/// next time: 0 the first time. For whoever asks the user, who then
/// calls [`unlock`]. An archive that asks again is told again.
pub fn asked_since(after: u64) -> (Vec<Locked>, u64) {
    let Ok(asked) = ASKED.lock() else {
        return (Vec::new(), after);
    };
    let new = asked.0.iter().filter(|a| a.0 > after);
    (new.map(|a| a.1.clone()).collect(), asked.1 - 1)
}

/// Forgets the password of the archive at `at`.
pub fn forget(at: &Path) {
    if let Ok(mut known) = KNOWN.lock() {
        known.retain(|k| k.0 != at);
    }
}

/// Tries `password` on the archive that `at` leads to, by reading a file
/// of it, and keeps it when it is the right one. False when it is not.
/// This reads the archive: call it on a thread.
pub fn unlock(at: &Path, password: &str) -> Result<bool, String> {
    let gone = || format!("{} is not an archive ffss can read", at.display());
    let archive = super::open(at)?.ok_or_else(gone)?;
    let mut lock = Lock::with(Some(password.to_owned()));
    lock.trying = true;
    let read = super::read::try_password(&archive.file, archive.format, &lock);
    if lock.refused() {
        return Ok(false);
    }
    read.map_err(|e| format!("Could not read {}: {e}", archive.name()))?;
    if let Ok(mut known) = KNOWN.lock() {
        known.retain(|k| k.0 != at);
        known.push((at.to_owned(), password.to_owned()));
    }
    // Nothing asks for it any more.
    answered(at);
    Ok(true)
}
