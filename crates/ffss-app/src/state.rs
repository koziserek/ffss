//! What the panes share: the folders that were read, what is picked, the
//! keys, and what was asked for.
//!
//! A pane draws and asks: it queues an [`Action`] instead of doing the
//! work while it draws. Reading a folder or a file happens on another
//! thread and arrives over a channel, so the window is never held up.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui_tiles::TileId;
use ffss_core::places::Place;
use ffss_core::preview::Preview;
use ffss_core::{Listing, list, places, preview};
use ffss_ui::diagnostics::{self, Diagnostics};
use ffss_ui::keymap::Keymap;
use ffss_ui::messages::Messages;
use ffss_ui::shell::{Ask, Shell};
use ffss_ui::ui_zoom::Step;

use crate::panes::PaneKind;

/// Something a pane, a menu, a shortcut or the command search asks for.
/// It is carried out after the frame is drawn (`FfssApp::run`).
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A change to the panes, workspaces or windows.
    Shell(Ask<PaneKind>),
    OpenSearch,
    SearchPanes,
    NewPane,
    OpenShortcuts,
    OpenThemes,
    Zoom(Step),
    /// Bring the Messages pane on screen.
    ShowMessages,
    /// Show the folder `to` in the Files pane of `tile`, or in the Files
    /// pane last used.
    Go {
        tile: Option<TileId>,
        to: PathBuf,
    },
    /// Show the folder `to` in a new Files pane.
    GoInNewPane(PathBuf),
    GoUp,
    GoBack,
    GoForward,
    GoHome,
    /// Read the folders on screen again.
    Reload,
    ToggleHidden,
    /// Open a file with the program the system has for it.
    Open(PathBuf),
}

/// A folder as far as it was read.
#[derive(Debug, Clone)]
pub enum Folder {
    /// Being read for the first time.
    Reading,
    Ready(Arc<Listing>),
    /// Why it could not be read.
    Failed(String),
}

/// What arrives from the threads that read.
enum Arrived {
    Folder(PathBuf, Result<Listing, String>),
    Preview(PathBuf, Result<Preview, String>),
}

/// The folders the panes show, read in the background and kept for as
/// long as a pane shows them.
pub struct Folders {
    read: HashMap<PathBuf, Folder>,
    /// The folders a thread is reading now, also one that is read again
    /// while what was read before still shows.
    reading: HashSet<PathBuf>,
    /// The folders a pane asked for since the frame began.
    shown: HashSet<PathBuf>,
    tx: Sender<Arrived>,
}

impl Folders {
    /// The folder `dir`, as far as it was read. One that was not asked
    /// for before starts to be read.
    pub fn get(&mut self, dir: &Path, wake: &Wake) -> Folder {
        self.shown.insert(dir.to_owned());
        if let Some(folder) = self.read.get(dir) {
            return folder.clone();
        }
        self.read.insert(dir.to_owned(), Folder::Reading);
        self.start(dir, wake);
        Folder::Reading
    }

    /// Whether `dir` is being read now.
    pub fn is_reading(&self, dir: &Path) -> bool {
        self.reading.contains(dir)
    }

    /// Reads every folder a pane shows again. What was read before
    /// stays on screen until the new arrives.
    pub fn reload(&mut self, wake: &Wake) {
        let dirs: Vec<PathBuf> = self.read.keys().cloned().collect();
        for dir in dirs {
            self.start(&dir, wake);
        }
    }

    fn start(&mut self, dir: &Path, wake: &Wake) {
        if !self.reading.insert(dir.to_owned()) {
            return;
        }
        let (tx, wake, dir) = (self.tx.clone(), wake.clone(), dir.to_owned());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let listing = list::read(&dir);
            diagnostics::count_read();
            // The window may be gone by now: then nobody waits for it.
            let _ = tx.send(Arrived::Folder(dir, listing));
            wake.call();
        });
    }

    /// Forgets the folders no pane asked for since the last call, so that
    /// a folder shown again later is read as it is then.
    fn end_frame(&mut self) {
        let shown = std::mem::take(&mut self.shown);
        self.read.retain(|dir, _| shown.contains(dir));
    }
}

/// What a Preview pane shows of the entry that is picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Reading,
    Ready(Preview),
    Failed(String),
}

/// Asks for a new frame, from a thread that has something to show.
#[derive(Clone, Default)]
pub struct Wake(Option<Arc<dyn Fn() + Send + Sync>>);

impl Wake {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Wake(Some(Arc::new(wake)))
    }

    fn call(&self) {
        if let Some(wake) = &self.0 {
            wake();
        }
    }
}

/// How long the list of places is good for before the disks are looked
/// for again: one may have been put in.
const PLACES_FOR: Duration = Duration::from_secs(5);

/// A list of places, shared with the pane that shows it.
type Places = Arc<Vec<Place>>;

pub struct AppState {
    pub shell: Shell<PaneKind>,
    pub keymap: Keymap,
    pub pending: Vec<Action>,
    /// What the status line says, and whether it is an error.
    pub status: Option<(String, bool)>,
    /// Everything the status line said this session.
    pub messages: Messages,
    pub diagnostics: Diagnostics,
    pub folders: Folders,
    /// The Files pane last used: the one the Places pane and the commands
    /// under Go act on.
    pub active_files: Option<TileId>,
    /// The frame that pane was last drawn in.
    pub active_seen: u64,
    /// The folder that pane shows, and whether it lists hidden files: the
    /// Parent pane shows the folder this one is in, the same way.
    pub active_dir: Option<PathBuf>,
    pub active_hidden: bool,
    /// The entry the cursor of that pane is on: what the Preview pane
    /// shows.
    pub picked: Option<(PathBuf, ffss_core::Entry)>,
    /// The start of the file that is picked, once it was read.
    preview: Option<(PathBuf, Shown)>,
    /// The places of this machine, and when they were looked for.
    places: Option<(Instant, Places, Places)>,
    /// Whether a search or a dialog has the keys, so that a pane leaves
    /// them alone.
    pub modal: bool,
    pub wake: Wake,
    rx: Receiver<Arrived>,
}

impl Default for AppState {
    fn default() -> Self {
        let (tx, rx) = channel();
        AppState {
            shell: Shell::default(),
            keymap: Keymap::default(),
            pending: Vec::new(),
            status: None,
            messages: Messages::default(),
            diagnostics: Diagnostics::default(),
            folders: Folders {
                read: HashMap::new(),
                reading: HashSet::new(),
                shown: HashSet::new(),
                tx,
            },
            active_files: None,
            active_seen: 0,
            active_dir: None,
            active_hidden: false,
            picked: None,
            preview: None,
            places: None,
            modal: false,
            wake: Wake::default(),
            rx,
        }
    }
}

impl AppState {
    pub fn request(&mut self, action: Action) {
        self.pending.push(action);
    }

    pub fn info(&mut self, msg: impl Into<String>) {
        self.say(msg.into(), false);
    }

    pub fn error(&mut self, msg: impl Into<String>) {
        self.say(msg.into(), true);
    }

    /// Says something in the status line, and keeps it for the Messages
    /// pane.
    pub fn say(&mut self, msg: String, error: bool) {
        self.messages.add(&msg, error);
        self.status = Some((msg, error));
    }

    /// Takes in what the threads that read have ready. Call once a frame,
    /// before the panes are drawn.
    pub fn poll(&mut self) {
        self.folders.end_frame();
        while let Ok(arrived) = self.rx.try_recv() {
            match arrived {
                Arrived::Folder(dir, listing) => {
                    self.folders.reading.remove(&dir);
                    // A folder no pane shows any more is not kept.
                    if let Some(folder) = self.folders.read.get_mut(&dir) {
                        *folder = match listing {
                            Ok(listing) => Folder::Ready(Arc::new(listing)),
                            Err(e) => Folder::Failed(e),
                        };
                    }
                }
                Arrived::Preview(path, read) => {
                    // Another file may be picked by now.
                    if let Some((of, shown)) = &mut self.preview
                        && *of == path
                    {
                        *shown = match read {
                            Ok(preview) => Shown::Ready(preview),
                            Err(e) => Shown::Failed(e),
                        };
                    }
                }
            }
        }
    }

    /// The folder `dir`, as far as it was read.
    pub fn folder(&mut self, dir: &Path) -> Folder {
        self.folders.get(dir, &self.wake)
    }

    /// The start of the file at `path`, as far as it was read. Only the
    /// file asked for last is kept.
    pub fn preview_of(&mut self, path: &Path) -> Shown {
        if let Some((of, shown)) = &self.preview
            && of == path
        {
            return shown.clone();
        }
        self.preview = Some((path.to_owned(), Shown::Reading));
        let (tx, wake, path) = (self.folders.tx.clone(), self.wake.clone(), path.to_owned());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let read = preview::read(&path);
            diagnostics::count_read();
            let _ = tx.send(Arrived::Preview(path, read));
            wake.call();
        });
        Shown::Reading
    }

    /// Reads the folders on screen, the places and the preview again.
    pub fn reload(&mut self) {
        self.folders.reload(&self.wake);
        self.places = None;
        self.preview = None;
    }

    /// The user's own folders and the disks of this machine. Looked for
    /// again every few seconds, since a disk may have been put in.
    pub fn places(&mut self) -> (Arc<Vec<Place>>, Arc<Vec<Place>>) {
        match &self.places {
            Some((at, own, devices)) if at.elapsed() < PLACES_FOR => (own.clone(), devices.clone()),
            _ => {
                let own = Arc::new(places::own());
                let devices = Arc::new(places::devices());
                self.places = Some((Instant::now(), own.clone(), devices.clone()));
                (own, devices)
            }
        }
    }

    /// What the app holds, for the diagnostics.
    pub fn held(&self) -> diagnostics::Held {
        diagnostics::Held {
            waiting: 0,
            reading: self.folders.reading.len(),
            kept: vec![("folders", self.folders.read.len())],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits for what the threads have to arrive.
    fn settle(state: &mut AppState, done: impl Fn(&mut AppState) -> bool) {
        for _ in 0..500 {
            state.poll();
            if done(state) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing arrived");
    }

    #[test]
    fn a_folder_is_read_in_the_background_and_kept_while_it_is_shown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let mut state = AppState::default();
        assert!(matches!(state.folder(dir.path()), Folder::Reading));
        settle(&mut state, |s| {
            matches!(s.folder(dir.path()), Folder::Ready(_))
        });
        let Folder::Ready(listing) = state.folder(dir.path()) else {
            panic!("read");
        };
        assert_eq!(listing.entries.len(), 1);
        // A file that comes later shows after a reload, and what was
        // read before shows until then.
        std::fs::write(dir.path().join("b.txt"), "").unwrap();
        state.reload();
        assert!(state.folders.is_reading(dir.path()));
        assert!(matches!(state.folder(dir.path()), Folder::Ready(_)));
        settle(&mut state, |s| match s.folder(dir.path()) {
            Folder::Ready(listing) => listing.entries.len() == 2,
            _ => false,
        });
        // No pane asks for it during a frame: it is forgotten.
        state.poll();
        state.poll();
        assert!(state.folders.read.is_empty());
    }

    #[test]
    fn a_folder_that_cannot_be_read_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let mut state = AppState::default();
        state.folder(&gone);
        settle(&mut state, |s| matches!(s.folder(&gone), Folder::Failed(_)));
    }

    #[test]
    fn the_start_of_the_picked_file_is_read_for_the_preview() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "hello").unwrap();
        let mut state = AppState::default();
        assert_eq!(state.preview_of(&path), Shown::Reading);
        settle(&mut state, |s| s.preview_of(&path) != Shown::Reading);
        let text = Preview::Text {
            text: "hello".into(),
            more: false,
        };
        assert_eq!(state.preview_of(&path), Shown::Ready(text));
    }

    #[test]
    fn what_the_status_line_says_is_kept() {
        let mut state = AppState::default();
        state.info("Layout reset");
        state.error("No pane to act on");
        assert_eq!(state.status, Some(("No pane to act on".into(), true)));
        assert_eq!(state.messages.len(), 2);
    }
}
