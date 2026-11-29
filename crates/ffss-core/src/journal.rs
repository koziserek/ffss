//! The history of changes, kept in a file from one run of the program
//! to the next, when the user wants that.
//!
//! The file is `history.json` in the folder of the notes on the kept
//! files ([`kept::home`]). It holds the tree of steps and the names of
//! the runs whose kept files the steps need, so that those are not
//! taken away when a later run starts ([`kept::spare`]).
//!
//! [`save`] writes it, to a file beside it first and then over it, so
//! that it is never half written. [`load`] reads it, forgets the steps
//! that are too old, and goes on using the kept files. [`forget`] takes
//! it away: the kept files then go when the next run starts.
//!
//! Two programs that run at once write the same file, and the one that
//! changed files last wins: the history of the other is not kept.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::history::History;
use crate::kept;

#[derive(Serialize, Deserialize)]
struct Journal {
    /// The runs whose kept files the steps need.
    runs: Vec<String>,
    history: History,
}

fn file(home: &Path) -> PathBuf {
    home.join("history.json")
}

/// One writes at a time, and the number of what was done last: an
/// older history that comes late is not written over a newer one, nor
/// after the history was taken away.
static WRITTEN: Mutex<u64> = Mutex::new(0);

/// The number of the next thing to do with the file: taken when a
/// history is given to write or to take away, so that what is asked
/// for later counts, whichever thread is first.
pub fn turn() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// Writes `history` for the next run to read, as it was at `turn`
/// ([`turn`]). Meant for a thread of its own.
pub fn save(history: &History, turn: u64) {
    let Some(home) = kept::home() else {
        return;
    };
    let Ok(mut written) = WRITTEN.lock() else {
        return;
    };
    if turn < *written {
        return;
    }
    let journal = Journal {
        runs: kept::runs(),
        history: history.clone(),
    };
    let Ok(text) = serde_json::to_vec(&journal) else {
        return;
    };
    // The runs first: files that no history names yet are spared for
    // nothing, and that is the safe way round.
    kept::spare(&journal.runs);
    let part = home.join("history.json.part");
    if fs::write(&part, text).is_ok() && fs::rename(&part, file(&home)).is_ok() {
        *written = turn;
    }
}

/// Reads the history that the last run wrote, without the steps made
/// more than `days` days ago, and goes on using the files kept for
/// it. None when there is none, or when it is not one that this
/// program wrote. Meant for a thread of its own.
pub fn load(days: Option<u32>) -> Option<History> {
    let home = kept::home()?;
    let text = fs::read(file(&home)).ok()?;
    let mut journal: Journal = serde_json::from_slice(&text).ok()?;
    if !journal.history.is_sound() {
        return None;
    }
    kept::adopt(&journal.runs);
    if let Some(days) = days {
        let age = Duration::from_secs(u64::from(days) * 24 * 60 * 60);
        if let Some(before) = SystemTime::now().checked_sub(age) {
            kept::free(&journal.history.forget(before));
        }
    }
    Some(journal.history)
}

/// Takes the kept history away: the next run starts with none, and
/// takes away the files that were kept for it. A history given to
/// write before `turn` ([`turn`]) is not written after this. Meant for a thread of its own.
pub fn forget(turn: u64) {
    let Some(home) = kept::home() else {
        return;
    };
    if let Ok(mut written) = WRITTEN.lock()
        && turn >= *written
    {
        *written = turn;
        let _ = fs::remove_file(file(&home));
        kept::spare(&[]);
    }
}
