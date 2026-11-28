//! What the panes share: the folders that were read, what is picked, the
//! keys, and what was asked for.
//!
//! A pane draws and asks: it queues an [`Action`] instead of doing the
//! work while it draws. Reading a folder or a file happens on another
//! thread and arrives over a channel, so the window is never held up.
//! So does what is done to files: each copy, move or delete is a
//! [`Task`] on a thread of its own, and the Tasks pane shows how far it is.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui_tiles::TileId;
use ffss_core::ops::{self, Clash, Job, Outcome, Progress};
use ffss_core::places::Place;
use ffss_core::preview::Preview;
use ffss_core::{Listing, list, places, preview};
use ffss_ui::diagnostics::{self, Diagnostics};
use ffss_ui::keymap::Keymap;
use ffss_ui::messages::Messages;
use ffss_ui::shell::{Ask, Shell};
use ffss_ui::ui_zoom::Step;

use crate::dialogs::Dialog;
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
    /// Note what is selected, to paste a copy of it somewhere.
    Copy,
    /// Note what is selected, to move it to where it is pasted.
    Cut,
    /// Copy or move what was noted into the folder of the Files pane.
    Paste,
    /// Move what is selected to the trash of the system.
    Trash,
    /// Ask whether what is selected is to be deleted for good.
    AskDelete,
    /// Ask for a new name for what the cursor is on.
    AskRename,
    /// Ask for the name of a new folder in the folder of the Files pane.
    AskNewFolder,
    /// Change what is selected in the Files pane.
    Select(Select),
    /// Carry out a job on files, in the background.
    Start(Job),
    /// Copy or move `from` into the folder `to`, after asking what to do
    /// about the names that are there already.
    Transfer {
        from: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
    },
    /// Bring the Tasks pane on screen.
    ShowTasks,
    /// Ask a running task to stop.
    StopTask(u64),
    /// Take the finished tasks off the list.
    ClearTasks,
}

/// A change to what is selected in a Files pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Select {
    All,
    None,
    /// What was selected is not any more, and the rest is.
    Invert,
}

/// The files noted with Copy or Cut, for Paste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub paths: Vec<PathBuf>,
    /// Whether Paste moves them. Then they are noted for one Paste only.
    pub cut: bool,
}

/// A job on files and how far it is.
pub struct Task {
    pub id: u64,
    pub job: Job,
    pub progress: Arc<Progress>,
    /// How it ended, once it has.
    pub outcome: Option<Outcome>,
}

/// How many finished tasks the list keeps.
const TASKS_KEPT: usize = 50;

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
    /// A task ended.
    Done(u64, Outcome),
    /// The names that are already in `to`, found before a copy or move.
    Checked {
        from: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
        clashes: Vec<String>,
    },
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
    /// What commands on files act on: the entries selected in that pane,
    /// or the one its cursor is on when none is.
    pub targets: Vec<PathBuf>,
    /// What Copy or Cut noted.
    pub clip: Option<Clip>,
    /// Text for the clipboard of the system, put there after the frame.
    pub to_clipboard: Option<String>,
    /// The jobs on files, the newest last.
    pub tasks: Vec<Task>,
    next_task: u64,
    /// A question that is open, about a name or about deleting.
    pub dialog: Option<Dialog>,
    /// Something a task made: the cursor of the Files pane that shows its
    /// folder goes there.
    pub arrived: Option<PathBuf>,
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
            targets: Vec::new(),
            clip: None,
            to_clipboard: None,
            tasks: Vec::new(),
            next_task: 1,
            dialog: None,
            arrived: None,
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
                Arrived::Done(id, outcome) => self.finished(id, outcome),
                Arrived::Checked {
                    from,
                    to,
                    moving,
                    clashes,
                } => match clashes.is_empty() {
                    true => self.start(transfer_job(from, to, moving, Clash::Skip)),
                    false => {
                        self.dialog = Some(Dialog::Clash {
                            from,
                            to,
                            moving,
                            names: clashes,
                        })
                    }
                },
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

    /// Starts `job` on a thread of its own, and lists it as a task.
    pub fn start(&mut self, job: Job) {
        let id = self.next_task;
        self.next_task += 1;
        let progress = Arc::new(Progress::default());
        self.tasks.push(Task {
            id,
            job: job.clone(),
            progress: progress.clone(),
            outcome: None,
        });
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let outcome = ops::run(&job, &progress);
            let _ = tx.send(Arrived::Done(id, outcome));
            wake.call();
        });
    }

    /// Copies or moves `from` into `to`. The names that are there already
    /// are looked for first, in the background, and asked about.
    pub fn transfer(&mut self, from: Vec<PathBuf>, to: PathBuf, moving: bool) {
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let clashes = ops::clashes(&from, &to);
            let _ = tx.send(Arrived::Checked {
                from,
                to,
                moving,
                clashes,
            });
            wake.call();
        });
    }

    /// Takes in how a task ended: says it, and shows the folders as they
    /// are now.
    fn finished(&mut self, id: u64, outcome: Outcome) {
        let Some(at) = self.tasks.iter().position(|t| t.id == id) else {
            return;
        };
        let said = outcome.summary(&self.tasks[at].job);
        self.say(said, !outcome.errors.is_empty());
        self.arrived = outcome.made.first().cloned();
        // A rename or a new folder that went well is over with its line
        // in the status bar; the rest stays listed until cleared.
        let quick = matches!(
            self.tasks[at].job,
            Job::Rename { .. } | Job::NewFolder { .. }
        );
        if quick && outcome.is_clean() {
            self.tasks.remove(at);
        } else {
            self.tasks[at].outcome = Some(outcome);
        }
        let over = self.tasks.iter().filter(|t| t.outcome.is_some()).count();
        if over > TASKS_KEPT {
            let mut drop = over - TASKS_KEPT;
            self.tasks.retain(|t| {
                let go = t.outcome.is_some() && drop > 0;
                drop -= usize::from(go);
                !go
            });
        }
        self.reload();
    }

    /// Asks the task `id` to stop.
    pub fn stop_task(&mut self, id: u64) {
        if let Some(task) = self.tasks.iter().find(|t| t.id == id) {
            task.progress.stop.store(true, Relaxed);
        }
    }

    /// Takes the finished tasks off the list.
    pub fn clear_tasks(&mut self) {
        self.tasks.retain(|t| t.outcome.is_none());
    }

    /// The tasks that are not over yet.
    pub fn running(&self) -> usize {
        self.tasks.iter().filter(|t| t.outcome.is_none()).count()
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
            waiting: self.running(),
            reading: self.folders.reading.len(),
            kept: vec![("folders", self.folders.read.len())],
        }
    }
}

/// The job that copies or moves `from` into `to`.
pub fn transfer_job(from: Vec<PathBuf>, to: PathBuf, moving: bool, clash: Clash) -> Job {
    match moving {
        true => Job::Move { from, to, clash },
        false => Job::Copy { from, to, clash },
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
    fn a_job_on_files_runs_as_a_task_and_says_how_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::write(at.join("a.txt"), "hello").unwrap();
        std::fs::create_dir(at.join("to")).unwrap();
        let mut state = AppState::default();
        state.start(Job::Copy {
            from: vec![at.join("a.txt")],
            to: at.join("to"),
            clash: Clash::Skip,
        });
        assert_eq!(state.running(), 1);
        settle(&mut state, |s| s.running() == 0);
        assert_eq!(state.status, Some(("Copied 1 item to to".into(), false)));
        assert_eq!(state.arrived, Some(at.join("to/a.txt")));
        // It stays listed until the list is cleared.
        assert_eq!(state.tasks.len(), 1);
        state.clear_tasks();
        assert!(state.tasks.is_empty());
        // A rename that went well leaves only its line.
        state.start(Job::Rename {
            path: at.join("a.txt"),
            name: "b.txt".into(),
        });
        settle(&mut state, |s| s.running() == 0);
        assert!(state.tasks.is_empty());
        assert!(at.join("b.txt").exists());
        // One that failed stays, with why.
        state.start(Job::Rename {
            path: at.join("gone"),
            name: "c.txt".into(),
        });
        settle(&mut state, |s| s.running() == 0);
        assert_eq!(state.tasks.len(), 1);
        assert!(matches!(state.status, Some((_, true))));
    }

    #[test]
    fn a_name_that_is_there_is_asked_about_before_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::write(at.join("a.txt"), "new").unwrap();
        std::fs::create_dir(at.join("to")).unwrap();
        std::fs::write(at.join("to/a.txt"), "old").unwrap();
        let mut state = AppState::default();
        state.transfer(vec![at.join("a.txt")], at.join("to"), false);
        settle(&mut state, |s| s.dialog.is_some());
        let Some(Dialog::Clash { names, .. }) = &state.dialog else {
            panic!("a question about the name");
        };
        assert_eq!(names, &["a.txt"]);
        // Nothing was copied yet.
        assert!(state.tasks.is_empty());
        assert_eq!(std::fs::read_to_string(at.join("to/a.txt")).unwrap(), "old");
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
