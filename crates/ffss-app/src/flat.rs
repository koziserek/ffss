//! A Files pane that lists the files of many folders at once: of its
//! folder and every folder below it (the flat view), or what a search
//! found and sent to it. The list is read on a thread
//! (`ffss_core::flat`), and its entries are named by their path from the
//! pane's folder, so that everything a Files pane does to the files it
//! lists does the same here. It is not a kind of pane of its own for
//! that reason: it is the Files pane, with another list.
//!
//! What is listed is read again after a reload and after each task that
//! ends, since the system does not tell what changes deep below a
//! folder. Going to another folder leaves it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use crate::state::{Folder, Wake};
use ffss_core::flat;

/// What a flat list is made of.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// The files of the pane's folder and of every folder below it.
    Tree,
    /// These files and folders.
    Found(Arc<Vec<PathBuf>>),
}

/// What the thread that reads the list shares with the pane.
struct Shared {
    folder: Mutex<(Folder, Option<String>)>,
    /// Set when the pane lets go of the list: the thread reads no more.
    stop: Arc<AtomicBool>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// The list a Files pane shows in place of its folder.
#[derive(Clone)]
pub struct FlatView {
    pub source: Source,
    /// The folder the pane showed when it was made: another one leaves
    /// it.
    pub dir: PathBuf,
    /// Whether hidden files were read, for the flat view.
    hidden: bool,
    /// What `AppState::flat_round` was when it was read.
    round: u64,
    shared: Arc<Shared>,
}

impl PartialEq for FlatView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }
}

impl std::fmt::Debug for FlatView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlatView")
            .field("source", &self.source)
            .field("dir", &self.dir)
            .finish()
    }
}

impl FlatView {
    /// Starts to read the list. `shown` stays on screen until it is.
    pub fn start(
        source: Source,
        dir: PathBuf,
        hidden: bool,
        round: u64,
        shown: Option<Folder>,
        wake: &Wake,
    ) -> FlatView {
        let shared = Arc::new(Shared {
            folder: Mutex::new((shown.unwrap_or(Folder::Reading), None)),
            stop: Arc::new(AtomicBool::new(false)),
        });
        let (on, wake) = (Arc::downgrade(&shared), wake.clone());
        let stop = shared.stop.clone();
        let (from, top) = (source.clone(), dir.clone());
        ffss_ui::diagnostics::count_background();
        std::thread::spawn(move || {
            let read = match &from {
                Source::Tree => flat::tree(&top, hidden, &stop),
                Source::Found(paths) => Ok(flat::of_paths(paths)),
            };
            if stop.load(Relaxed) {
                return;
            }
            let said = match &read {
                Ok(read) => said(read),
                Err(_) => None,
            };
            let folder = match read {
                Ok(read) => Folder::Ready(Arc::new(read.listing)),
                Err(why) => Folder::Failed(why),
            };
            if let Some(shared) = on.upgrade() {
                *shared.folder.lock().unwrap_or_else(|e| e.into_inner()) = (folder, said);
                wake.call();
            }
        });
        FlatView {
            source,
            dir,
            hidden,
            round,
            shared,
        }
    }

    /// The list as far as it was read.
    pub fn folder(&self) -> Folder {
        (self
            .shared
            .folder
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0)
            .clone()
    }

    /// What is said above the list: what it is, and what is left out.
    pub fn note(&self) -> Option<String> {
        (self
            .shared
            .folder
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1)
            .clone()
    }

    /// The same list read again, when what it was read from changed:
    /// the round of reading, or which hidden files are asked for.
    pub fn renewed(&self, hidden: bool, round: u64, wake: &Wake) -> Option<FlatView> {
        let hidden_changed = self.source == Source::Tree && hidden != self.hidden;
        (round != self.round || hidden_changed).then(|| {
            FlatView::start(
                self.source.clone(),
                self.dir.clone(),
                hidden,
                round,
                Some(self.folder()),
                wake,
            )
        })
    }

    /// The words of the chip that leaves it.
    pub fn label(&self) -> &'static str {
        match self.source {
            Source::Tree => "Flat view ✖",
            Source::Found(_) => "Found files ✖",
        }
    }
}

/// What is left out of a list, in words.
fn said(read: &flat::Flat) -> Option<String> {
    let mut said = Vec::new();
    if read.cut {
        said.push(format!(
            "Only the first {} files are listed.",
            ffss_core::size::thousands(flat::MOST as u64)
        ));
    }
    match read.unreadable.len() {
        0 => {}
        1 => said.push(read.unreadable[0].clone()),
        n => said.push(format!(
            "{n} folders could not be read, the first: {}",
            read.unreadable[0]
        )),
    }
    if matches!(read.listing.unreadable, n if n > 0) && read.unreadable.is_empty() {
        said.push(format!(
            "{} of them are not there any more.",
            read.listing.unreadable
        ));
    }
    (!said.is_empty()).then(|| said.join(" "))
}
