//! What the panes share: the folders that were read, what is picked, the
//! keys, and what was asked for.
//!
//! The Files pane last used says what it shows (`active_dir`, `picked`),
//! and every Files pane on screen says the same of itself ([`Sources`]):
//! a Parent, Preview or Places pane goes by the one or by one of the
//! others, as its [`Link`] says ([`AppState::shown_to`]).
//!
//! A pane draws and asks: it queues an [`Action`] instead of doing the
//! work while it draws. Reading a folder or a file happens on another
//! thread and arrives over a channel, so the window is never held up.
//! A folder on screen is watched, and read again when something in it
//! changes, whichever program changed it.
//! One on another machine is also read again every few seconds: nothing
//! tells what is changed there from elsewhere.
//! So does what is done to files: each copy, move or delete is a
//! [`Task`] on a thread of its own, and the Tasks pane shows how far it is.
//! A copy into several folders that the Copy to dialogue asked for is a
//! task for each folder, held together as a batch until the last is over
//! and then reported (`copyto`). A question about names that are there
//! waits for the one that is open, so that each folder gets its own.
//! The other names of a file with hard links are looked for on a thread
//! too, while the menu that lists them is open ([`OtherNames`]).
//! So are the trash and the room of a disk: neither is asked of the
//! system while a pane draws.
//!
//! A task that the system refused this user is offered once more as the
//! administrator (`ffss_core::admin`): the system then asks for the
//! password, and the job is done by a second ffss started for it.
//!
//! A picture takes long to decode, so only a few are decoded at a time
//! ([`Slot`]), and one that no Preview pane shows any more by the time
//! its turn comes is not decoded at all.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use egui_tiles::TileId;
use ffss_core::by_kind::Table;
use ffss_core::disks::{Disk, Space};
use ffss_core::history::{History, Next, Way};
use ffss_core::index::Index;
use ffss_core::journal;
use ffss_core::kept::{self, Limits, Usage};
use ffss_core::offers::{self, Catalog, Offers};
use ffss_core::ops::{self, Clash, How, Job, Outcome, Progress};
use ffss_core::places::Place;
use ffss_core::preview::Preview;
use ffss_core::remote::{self, Answers, Ask as RemoteAsk, Need, Server};
use ffss_core::tags::Grade;
use ffss_core::{Listing, hardlinks, list, places, preview};
use ffss_ui::desk::Reach;
use ffss_ui::diagnostics::{self, Diagnostics};
use ffss_ui::keymap::{Keymap, Presets};
use ffss_ui::messages::Messages;
use ffss_ui::shell::{Ask, Shell};
use ffss_ui::ui_zoom::Step;

use crate::dialogs::Dialog;
use crate::panes::{Link, NewColumns, PaneKind};
use crate::picture::{Turn, Views, Zoom};

/// Something a pane, a menu, a shortcut or the command search asks for.
/// It is carried out after the frame is drawn (`FfssApp::run`).
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Start a program or an action of the desktop with `files`: see
    /// [`AppState::offers`].
    StartWith {
        run: ffss_core::offers::Run,
        files: Vec<PathBuf>,
    },
    /// A change to the panes, workspaces or windows.
    Shell(Ask<PaneKind>),
    OpenSearch,
    SearchPanes,
    NewPane,
    OpenShortcuts,
    OpenThemes,
    /// Open the window that writes the setup to a file, or takes one
    /// from a file.
    AskExportSetup,
    AskImportSetup,
    /// Open the window with the licences.
    OpenLicences,
    /// Open the window that writes an issue or an idea.
    OpenReport,
    Zoom(Step),
    /// Leave one kind of bar out of the window, or show it again.
    ToggleBar(ffss_ui::shell::Bar),
    /// Focus mode on, or off again: the window full screen with only
    /// its panes.
    ToggleFocus,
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
    /// Use the Files pane after the one last used, or before it, in the
    /// same workspace or window: round the end, and its tab is shown.
    StepFilesPane {
        forward: bool,
    },
    /// Read the folders on screen again.
    Reload,
    ToggleHidden,
    /// Show the tags and stars of files in the Files pane, or not.
    ToggleTags,
    /// List the folders of the pane that is used before its files, or
    /// among them.
    ToggleFoldersFirst,
    /// What a Files pane does that never said: folders first, or among
    /// the files.
    ToggleFoldersFirstUsual,
    /// List files of one name as one row in the Files pane, or each
    /// by itself again.
    ToggleFold,
    /// Open the folded row the cursor is on, or fold it again.
    ToggleUnfold,
    /// Ask which endings lead a folded row.
    AskFoldLead,
    /// These endings lead a folded row: in the Files pane, or with
    /// `usual` in every pane that never said.
    SetFoldLead {
        lead: Vec<String>,
        usual: bool,
    },
    /// Show a row named `..` at the top of the Files panes, or not.
    ToggleParentRow,
    /// New Files panes are to start with the columns of the Files pane.
    ColumnsForNewPanes,
    /// Open a file with the program the system has for it. One in an
    /// archive is unpacked for that first.
    Open(PathBuf),
    /// What Enter does on a file: run it in a Terminal pane when it is a
    /// program (`ffss_core::run::on_enter`), else open it as [`Action::Open`].
    Enter(PathBuf),
    /// Run the file, a program, in a new Terminal pane in its folder, or
    /// start the application of macOS that the folder is.
    Run(PathBuf),
    /// Run what the cursor is on, as [`Action::Run`].
    RunPicked,
    /// Show what the cursor is on as a folder: an archive, whatever its
    /// name says it is.
    OpenAsFolder,
    /// Ask for the name of a new archive to pack what is selected
    /// into.
    AskPack,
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
    /// Ask for the name of a new, empty file there.
    AskNewFile,
    /// Undo the last change to files that can be undone.
    Undo,
    /// Do again the change to files that was undone last.
    Redo,
    /// Go to the change made before the one the files are at, and to
    /// the one made after it, on whatever branch of the history.
    HistoryEarlier,
    HistoryLater,
    /// Go to one change of the history, whichever branch it is on.
    HistoryGo(usize),
    /// Bring the History pane on screen.
    ShowHistory,
    /// Show how much room the kept files take, and ask how much they
    /// may take.
    AskKept,
    /// The kept files of a disk may take this much room from now on.
    SetKept {
        limits: Limits,
        /// Whether the history is kept when ffss closes, and for how
        /// many days a change stays in it then.
        keep: bool,
        days: Option<u32>,
    },
    /// Keep the history when ffss closes, or do not.
    ToggleKeepHistory,
    /// Let go of all kept files now.
    FreeKept,
    /// Ask which program to open what the cursor is on with.
    AskOpenWith,
    /// Open the file the cursor is on in the text editor.
    Edit,
    /// Show the file the cursor is on in a Preview pane, bringing one on
    /// screen where there is none.
    View,
    /// Copy what is selected into the folder of the other Files pane, or
    /// move it there.
    ToOtherPane {
        moving: bool,
    },
    /// Open `path` with the program `program` names, and keep the name
    /// among those offered next time. With `always`, files of its kind
    /// are opened with it from now on.
    OpenWith {
        path: PathBuf,
        program: String,
        always: bool,
    },
    /// Show the window with the programs and colours for kinds of file.
    OpenKinds,
    /// Show what is known about what the cursor is on, and who may use it.
    AskProperties,
    /// Show the Properties of this path: asked of the Metadata pane.
    PropertiesOf(PathBuf),
    /// Change what is selected in the Files pane.
    Select(Select),
    /// Change the stars of what is selected in the Files pane.
    Rate(Rate),
    /// Give these files this grade: asked of a pane that shows them.
    RateFiles(Vec<PathBuf>, Grade),
    /// Give these files these notes: asked of the Metadata pane.
    NoteFiles(Vec<PathBuf>, Vec<ffss_core::xmp::Field>),
    /// Give these files these tags and no others: asked of the
    /// Metadata pane.
    TagFiles(Vec<PathBuf>, Vec<String>),
    /// Ask for a tag to give what is selected, or to take off it.
    AskTag,
    /// Bring the Metadata pane on screen.
    ShowMetadata,
    /// Whether the cursor goes to the next row after stars were given
    /// with a key.
    ToggleRateAdvance,
    /// Whether a new notes file is named `IMG.xmp` or `IMG.CR2.xmp`.
    ToggleNotesName,
    /// Whether a new notes file is made under both names.
    ToggleNotesBoth,
    /// Bring the notes files of what is selected in sync.
    SyncNotes,
    /// List only what has these stars in the Files pane, or all again.
    Only(Option<Select>),
    /// Ask for a pattern, such as `*.jpg`: the names that match it are
    /// selected with `add`, and taken out of the selection without.
    AskSelect {
        add: bool,
    },
    /// Select the names of the Files pane that match `pattern`, or take
    /// them out of the selection.
    SelectMatching {
        pattern: String,
        add: bool,
    },
    /// Open the box of the Files pane's filter, to type into.
    AskFilter,
    /// Make the filter of the Files pane match exactly, or loosely.
    ToggleFilterExact,
    /// Make the filter of the Files panes that never said match exactly,
    /// or loosely.
    ToggleFilterExactUsual,
    /// Take away the Files pane's quick filter: its text, stars and tag.
    ClearFilter,
    /// List only what has this tag in the Files pane, or all again.
    OnlyTag(Option<crate::quick::TagIs>),
    /// Carry out a job on files, in the background.
    Start(Job),
    /// Carry out each of these jobs.
    StartAll(Vec<Job>),
    /// Carry out a job as the administrator of the machine: the system
    /// asks for the password first.
    AsAdmin(Job),
    /// Make a link in the folder of the Files pane to each file that
    /// was noted with Copy: one that leads to it, or a hard link, which
    /// is a second name of it.
    PasteLink {
        hard: bool,
    },
    /// Open the dialogue that asks where what is selected is copied to,
    /// and how, or with `moving` where it is moved to: see `copyto`.
    AskCopyTo {
        moving: bool,
    },
    /// Copy as the dialogue was set to.
    CopyTo(crate::copyto::Order),
    /// Carry out a job that is one folder of such a copy.
    StartPlanned(Job, crate::copyto::Plan),
    /// Go on with a copy whose names that are there were looked for,
    /// once its disk was found short of room and the user said to.
    Checked(Box<Checked>),
    /// Bring the Trash pane on screen.
    ShowTrash,
    /// Bring the Space pane on screen: what takes the room in a folder.
    ShowSpace,
    /// Bring the Relations pane on screen, with this file in its middle,
    /// or the file under the cursor where none is named.
    ShowRelations(Option<PathBuf>),
    /// Bring a Relations pane on screen with the cursor in its search
    /// box.
    SearchRelations,
    /// Ask whether these things of the trash are to be deleted for good.
    AskPurge(Vec<ffss_core::trashed::Item>),
    /// Ask whether everything in the trash is to be deleted for good.
    AskEmptyTrash,
    /// Stop every task and close ffss once they are over.
    Leave,
    /// Close ffss now, whatever still runs.
    LeaveNow,
    /// Make the disk that the folder of the Files pane is on ready to
    /// be taken out.
    EjectHere,
    /// Copy or move `from` into the folder `to`, after asking what to do
    /// about the names that are there already.
    Transfer {
        from: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
    },
    /// Keep the folder of the Files pane among the bookmarks, or take it
    /// out when it is one.
    ToggleBookmark,
    /// The same for this folder.
    ToggleBookmarkAt(PathBuf),
    /// Open the list of the bookmarks and of the other Files panes, to
    /// go to one by its number or its name.
    OpenBookmarks,
    /// Let typing in that list go at once to the one bookmark it leaves,
    /// or make it wait for Enter again.
    ToggleGoWhenAlone,
    /// Open the list of the folders shown lately.
    OpenRecent,
    /// Ask for the path of a folder to show.
    AskGoTo,
    /// Ask for a server to show the files of.
    AskConnect,
    /// Sign in to a server with what the user said.
    SignIn(Server, Answers),
    /// Pack files into a new archive, locked with this password unless
    /// it is empty.
    Pack(Job, crate::dialogs::Secret),
    /// Ask for the password of the locked archive that is shown.
    AskUnlock,
    /// Try this password on the archive at this path.
    Unlock(PathBuf, crate::dialogs::Secret),
    /// Show the folder at this path, or the folder a file is in with the
    /// cursor on the file.
    GoToPath(PathBuf),
    /// As `GoToPath`, and the Files pane is brought on screen when it
    /// is a tab behind another: asked from a pane that may cover it.
    ShowInFiles(PathBuf),
    /// Bring the Tasks pane on screen.
    ShowTasks,
    /// Bring the Search pane on screen, with the keys in its text box.
    ShowSearch,
    /// Bring the Search pane on screen, kept to what is under the folder
    /// of the Files pane last used.
    SearchHere,
    /// Whether a search looks through all disks or the home folder,
    /// unless its pane says otherwise: the other of the two.
    ToggleSearchAll,
    /// How far the keys of the search for names look for a Search pane
    /// before they open a new one.
    SetSearchReach(Reach),
    /// Ask a running task to stop, or take one that waits off the list.
    StopTask(u64),
    /// Make a running task wait, or let one that waits go on.
    PauseTask(u64),
    /// Make every running task wait; or, when all of them wait already,
    /// let them go on.
    PauseTasks,
    /// Start a task now that waits for the copies before it.
    StartTask(u64),
    /// Whether a copy waits for the copies before it: on, or off again.
    ToggleQueue,
    /// Whether copies are read again and held against their files: on,
    /// or off again.
    ToggleVerify,
    /// Whether what the terminals show is kept for the next run: on, or
    /// off again.
    ToggleKeepTerminalText,
    /// Whether a Terminal pane closes when its command ends well, unless
    /// the pane says otherwise for itself: on, or off again.
    ToggleCloseDoneTerminals,
    /// Take the finished tasks off the list.
    ClearTasks,
    /// Turn the vim keys of the Files pane on, or off again.
    ToggleVim,
    /// Swap what two fingers moved sideways do in a Files pane with and
    /// without Ctrl held.
    ToggleSwipe,
    /// Open a Terminal pane whose shell starts in the folder of the
    /// Files pane.
    TerminalHere,
    /// The Terminal pane that has the keys lets them go, and the Files
    /// pane last used is the one they act on.
    LeaveTerminal,
    /// Make the pane of `tile` go by the Files pane of `to` from now on,
    /// or by the Files pane last used.
    Link {
        tile: TileId,
        to: Option<TileId>,
    },
    /// Lock the Parent, Preview or Places pane last clicked to the Files
    /// pane it goes by now, or let it follow the one last used again.
    ToggleLink,
    /// Open the list of the Files panes such a pane can go by.
    ChooseLink,
    /// Anchor the Preview pane of `tile` to the one of `to`, so that
    /// both show their pictures at the same zoom and place, or let it
    /// show its picture on its own again.
    Anchor {
        tile: TileId,
        to: Option<TileId>,
    },
    /// Anchor the Preview pane last clicked to the other one, or let it
    /// go again.
    ToggleAnchor,
    /// Zoom the picture in the Preview pane last clicked, or in every
    /// one on screen.
    PictureZoom(Zoom),
    /// Show the next or the previous page of a PDF file in the Preview
    /// pane last clicked, or in every one on screen.
    PictureTurn(Turn),
    /// Show a Markdown or XML file as its text in the Preview pane last
    /// clicked, or in every one on screen, or as a page or a tree again.
    ToggleAsText,
    /// Hold the folder of the Files pane against the folder of the
    /// other Files pane, in the Compare pane of `tile` or in one brought
    /// on screen.
    CompareFolders(Option<TileId>),
    /// Hold two selected files against each other, line by line: or the
    /// file under the cursor against the one under the cursor of the
    /// other Files pane.
    CompareFiles(Option<TileId>),
    /// Hold these two folders against each other again.
    CompareAgain(PathBuf, PathBuf),
    /// Run the user's own command at this place in their list.
    RunUser(usize),
    /// Open the window that lists the user's own commands.
    OpenUserCommands,
    /// Keep the paths of what is selected, to select them again later.
    KeepSelection,
    /// Open the list of the folders gone to, the most often and lately
    /// first, to jump to one by a few letters of its path.
    OpenJump,
    /// Make the checksums of what is selected.
    MakeChecksums,
    /// Check the files that the list of checksums under the cursor
    /// names.
    CheckChecksums,
    /// List the files of the folder of the Files pane and of every
    /// folder below it, or its folder alone again.
    ToggleFlat,
    /// List these files and folders in a Files pane, in the folder that
    /// holds them all.
    ShowFound(Vec<PathBuf>),
}

/// The files that are being dragged with the mouse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dragged {
    pub paths: Vec<PathBuf>,
}

impl Dragged {
    /// Whether dropping these into the folder `to` would do anything:
    /// not when they are in it already, and not a folder into itself.
    pub fn fits(&self, to: &Path) -> bool {
        let there = self.paths.iter().all(|p| p.parent() == Some(to));
        let inside = self.paths.iter().any(|p| to.starts_with(p));
        !there && !inside
    }
}

/// The files in the air in this frame, wherever they were picked up:
/// in ffss, or in another program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Air {
    pub dragged: Dragged,
    /// They were let go in this frame.
    pub released: bool,
    /// A drop moves them; otherwise it copies.
    pub moving: bool,
}

/// Files that another program holds over the window. On Wayland the
/// same goes for files of ffss that were dragged out and came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    pub paths: Vec<PathBuf>,
    /// They are the files ffss itself is dragging, handed to the
    /// compositor: then the rule inside ffss holds, a move or a copy with
    /// Ctrl held, whatever the compositor settled on.
    pub own: bool,
    /// A drop moves them; otherwise it copies.
    pub moving: bool,
    /// They were dropped in this frame.
    pub dropped: bool,
}

/// Makes what `r` drew a place to drop dragged files: the folder `to`.
/// While files hover over it, it is framed and named in `hint`. Returns
/// what a drop there asks for.
pub fn drop_on(
    r: &egui::Response,
    to: &Path,
    air: Option<&Air>,
    hint: &mut Option<PathBuf>,
) -> Option<Action> {
    let air = air.filter(|a| a.dragged.fits(to) && r.contains_pointer())?;
    *hint = Some(to.to_owned());
    if !air.released {
        let stroke = r.ctx.global_style().visuals.selection.stroke;
        // Only the part that shows: a row is wider than its pane.
        let shown = r.interact_rect;
        (r.ctx.layer_painter(r.layer_id)).rect_stroke(shown, 2.0, stroke, egui::StrokeKind::Inside);
        return None;
    }
    Some(Action::Transfer {
        from: air.dragged.paths.clone(),
        to: to.to_owned(),
        moving: air.moving,
    })
}

/// A change to what is selected in a Files pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Select {
    All,
    None,
    /// What was selected is not any more, and the rest is.
    Invert,
    /// Also every file whose name ends as the one under the cursor
    /// does: `.jpg`. On a folder, also every folder.
    SameEnding,
    /// What was kept with [`Action::KeepSelection`] and is in this
    /// folder, as the selection.
    Kept,
    /// What is rejected, as the selection.
    Rejected,
    /// What has this many stars or more, as the selection.
    Stars(u8),
}

/// A change to the stars of files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rate {
    /// This grade: a number of stars, or rejected.
    To(Grade),
    /// A star more than each has, up to five, and a star less. A
    /// rejected file counts as one without stars.
    More,
    Less,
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
    /// Whether it is done as the administrator of the machine.
    pub admin: bool,
    /// What of it the system refused this user, to be tried as the
    /// administrator.
    pub again: Option<Job>,
    /// Whether it has not started yet: it waits for the copies before
    /// it to end.
    pub waiting: bool,
    /// The copy to several folders that it is one folder of, if it is:
    /// see `copyto::Batch`.
    pub batch: Option<u64>,
    /// When it started.
    pub launched: Option<Instant>,
}

impl Task {
    /// Whether it copies or moves: the tasks that wait for one another
    /// when they are done one at a time.
    fn copies(&self) -> bool {
        matches!(self.job, Job::Copy { .. } | Job::Move { .. })
    }

    /// Whether it was started and has not ended.
    pub fn runs(&self) -> bool {
        self.outcome.is_none() && !self.waiting
    }

    /// Whether it was made to wait while it runs.
    pub fn paused(&self) -> bool {
        self.runs() && self.progress.pause.load(Relaxed)
    }
}

/// How many recent folders are kept.
pub const RECENT_KEPT: usize = 30;

/// How many finished tasks the list keeps.
const TASKS_KEPT: usize = 50;

/// How many days a change stays in a history that is kept, until the
/// user says otherwise.
pub const DAYS_KEPT: Option<u32> = Some(30);

/// How many programs Open with offers that files were opened with.
const PROGRAMS_KEPT: usize = 10;

/// How many patterns Select by pattern offers that were used before.
const PATTERNS_KEPT: usize = 8;

/// A folder as far as it was read.
#[derive(Debug, Clone)]
pub enum Folder {
    /// Being read for the first time.
    Reading,
    Ready(Arc<Listing>),
    /// Why it could not be read.
    Failed(String),
}

/// A file of an archive that was unpacked to be opened by another
/// program, and is watched for what that program does to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    /// Where the unpacked file is.
    pub temp: PathBuf,
    /// Where it is in the archive.
    pub from: PathBuf,
    /// When the unpacked file was changed last, as far as was seen.
    seen: Option<std::time::SystemTime>,
    /// Whether it was changed since it was unpacked or put back.
    changed: bool,
}

impl Unpacked {
    fn new(temp: PathBuf, from: PathBuf) -> Unpacked {
        let seen = Unpacked::last_changed(&temp);
        Unpacked {
            temp,
            from,
            seen,
            changed: false,
        }
    }

    fn last_changed(temp: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(temp).and_then(|m| m.modified()).ok()
    }

    /// Whether it is there with changes that are nowhere else.
    fn unsaved(&self) -> bool {
        let now = Unpacked::last_changed(&self.temp);
        now.is_some() && (self.changed || now != self.seen)
    }
}

/// How long the window waits for a disk to answer a question that came
/// of a click.
const PATIENCE: Duration = Duration::from_millis(400);

/// What `ask` finds out from the disk, when it does so at once. None when
/// the disk takes long, as one of another machine that does not answer:
/// the window goes on without it.
pub fn soon<T: Send + 'static>(ask: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(ask()));
    rx.recv_timeout(PATIENCE).ok()
}

/// What arrives from the threads that read.
enum Arrived {
    /// A folder as far as it was read: its names, and the details of
    /// some of its entries.
    Step(PathBuf, Listing),
    Folder(PathBuf, Result<Listing, String>),
    /// The start of a file for a preview, and of a picture, the picture
    /// with all its pixels from the same decoding, where it has more.
    Preview(PathBuf, Result<Preview, String>, Option<preview::Picture>),
    /// A picture with all its pixels, cut into parts that fit a texture:
    /// of the file at the path, and of its page.
    Closer((PathBuf, usize), Result<Parts, String>),
    /// The table of the names under a folder: one that was kept from the
    /// run before, or, when `fresh`, as the disk was read just now.
    Names {
        root: PathBuf,
        table: Result<Arc<Index>, String>,
        fresh: bool,
        /// What was told of changes since before the disk was read, for
        /// a table that is fresh: it is followed from there.
        begun: Option<ffss_core::index::Begun>,
    },
    /// What the thread that keeps the table of this root in step with
    /// the disk has to say.
    NamesSaid(PathBuf, ffss_core::index::Said),
    /// Something changed in or at this path, says the system.
    Changed(PathBuf),
    /// The entry of this name changed in this folder, came or went.
    ChangedIn(PathBuf, std::ffi::OsString),
    /// The roots of the disks of this machine, for the names on them.
    Disks(Vec<PathBuf>),
    /// This folder, just read, is on another machine: see
    /// [`Folders::look_later`].
    Remote(PathBuf),
    /// It is time to read this folder on another machine again.
    Due(PathBuf),
    /// A folder of this server was asked for, and the server has to be
    /// told something before it can be signed in to.
    SignIn(Server, RemoteAsk),
    /// How signing in to a server went, with what the user had said.
    SignedIn(Server, Answers, Result<(), Need>),
    /// Whether the password that was typed for this archive is its own.
    Unlocked(PathBuf, Result<bool, String>),
    /// A task ended, and what of it is left for the administrator.
    Done(u64, Outcome, Option<Job>),
    /// What is in the trash, or why it cannot be read.
    Trashed(Result<Vec<ffss_core::trashed::Item>, String>),
    /// The room of the disk this folder is on.
    Room(PathBuf, Option<Space>),
    /// A file was handed to its program: one that was unpacked out of
    /// an archive for it, or why it could not be opened.
    Opened(Result<Option<Unpacked>, String>),
    /// Enter was pressed on a file that is a program: it is to be run.
    Run(PathBuf),
    /// A folder is watched from now on, and when it says it was changed
    /// last.
    Watched(PathBuf, Option<std::time::SystemTime>),
    /// Why a folder could not be watched.
    Unwatched(String),
    /// What a thread has to say on the status line, and whether it is
    /// an error.
    Said(String, bool),
    /// The user's own folders and the disks, as they were looked for.
    Places(Vec<Place>, places::Mounted),
    /// What is known about each disk among the places.
    Rooms(HashMap<PathBuf, Disk>),
    /// What is known about a path, for its Properties.
    Info(PathBuf, Result<ffss_core::info::Info, String>),
    /// How much room the kept files take on each disk. With limits,
    /// what takes more than they allow is let go of.
    Kept(Vec<Usage>, Option<Limits>),
    /// The history that the last run kept, if it kept one.
    History(Option<History>),
    /// The names that are already in `to`, found before a copy or move,
    /// each with what is known of the two that have it.
    Checked(Checked),
    /// A folder that a copy into several was to go into is not there.
    NoFolder(u64, PathBuf),
    /// The disk of a folder that a copy into several goes into has less
    /// room than the copy needs. The rest is as `Checked`.
    NoRoom(ffss_core::disks::Short, Box<Checked>),
}

/// A copy or a move whose names that are already there were looked for:
/// what is asked next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub from: Vec<PathBuf>,
    pub to: PathBuf,
    pub moving: bool,
    /// The names that are there.
    pub clashes: Vec<String>,
    pub sides: Vec<Sides>,
    /// What goes with it when it is one folder of a copy that the Copy
    /// to dialogue asked for.
    pub plan: Option<crate::copyto::Plan>,
}

/// The tables of the names of the user's files (`ffss_core::index`):
/// what the search for a part of a name looks through, and what says
/// how large a folder is and which other names a file has, without
/// reading the disk for the answer. Each is read in the background and
/// kept in step with the disk from then on (`index::Follow`): a file
/// that any program makes, renames or deletes is in the table a moment
/// later. A table is read again when the user asks, when what follows
/// it says it fell behind, and after ffss changed files where the system
/// does not tell of every change.
#[derive(Default)]
pub struct Names {
    /// Whether tables are read at all: not in a test of something else.
    on: bool,
    /// Whether a table is kept in a file between runs.
    kept: bool,
    tables: Vec<Arc<Index>>,
    /// The roots whose disk is being read now, and how far each is.
    reading: HashMap<PathBuf, Arc<ffss_core::index::Building>>,
    /// The roots to read once more when their reading ends: something
    /// changed since it began.
    again: HashSet<PathBuf>,
    /// When each root was last read to its end.
    last: HashMap<PathBuf, Instant>,
    /// What keeps the table of each root in step with the disk.
    follows: HashMap<PathBuf, ffss_core::index::Follow>,
    /// When each root was last read again because its table had fallen
    /// behind.
    caught_up: HashMap<PathBuf, Instant>,
    /// Whether it was said that not every folder is watched.
    said_partly: bool,
    /// Counts up each time a table arrives: what was worked out from
    /// the tables before is worked out again.
    stamp: u64,
    /// The root that is always read: the home folder.
    home: Option<PathBuf>,
    /// Whether a search looks through all disks unless its pane says
    /// otherwise. The user's choice, kept between runs.
    pub all: bool,
    /// Whether the other disks were asked for, and so are read.
    wide: bool,
    /// Whether the disks there are are being listed now.
    listing: bool,
    /// The disks as they were listed last, and when they were asked
    /// for: a disk that is put in later is read once it is listed, and
    /// one that was taken out is let go of.
    listed: Option<Vec<PathBuf>>,
    listed_at: Option<Instant>,
    /// The roots read as the disks of this machine, where a test names
    /// them: its own folders, not the disks of whoever runs it.
    pub disks: Option<Vec<PathBuf>>,
}

/// The shortest time between two readings of the names under a root.
/// Several tasks one after the other are followed by one reading.
const NAMES_PAUSE: Duration = Duration::from_secs(10);

/// The shortest time between two readings of a root because its table
/// fell behind. Where the system keeps losing track, the disk is not
/// read over and over for it.
const CATCH_UP_PAUSE: Duration = Duration::from_secs(300);

impl Names {
    /// The tables there are, one for each root.
    pub fn tables(&self) -> &[Arc<Index>] {
        &self.tables
    }

    /// The table that `path` is in: of the nearest root above it.
    pub fn of(&self, path: &Path) -> Option<&Arc<Index>> {
        (self.tables.iter())
            .filter(|table| table.covers(path))
            .max_by_key(|table| table.root().as_os_str().len())
    }

    /// The tables a search looks through: of the home folder, or with
    /// `all` of every disk. A table whose names another one has too is
    /// left out, so that no name is found twice.
    pub fn searched(&self, all: bool) -> Vec<&Arc<Index>> {
        let home = |table: &&Arc<Index>| match &self.home {
            Some(home) => table.root() == home,
            None => true,
        };
        match all {
            false => self.tables.iter().filter(home).collect(),
            true => (self.tables.iter())
                .filter(|table| !self.tables.iter().any(|other| other.holds(table)))
                .collect(),
        }
    }

    /// Whether the disks beside the home folder are still to be read
    /// for the first time.
    pub fn disks_coming(&self) -> bool {
        self.listing
            || (self.reading.keys()).any(|root| !self.tables.iter().any(|t| t.root() == root))
    }

    /// How many names were read so far of the disks being read now, or
    /// none when no disk is being read.
    pub fn reading(&self) -> Option<u64> {
        let read = |b: &Arc<ffss_core::index::Building>| b.entries.load(Relaxed);
        (!self.reading.is_empty()).then(|| self.reading.values().map(read).sum())
    }

    /// Changes each time a table does.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }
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
    /// The folders that changed and were not read since, and what of
    /// them: one that changes while it is being read is read once more.
    changed: HashMap<PathBuf, Change>,
    /// When each folder was last read, so that one that keeps changing
    /// is not read without a pause.
    last_read: HashMap<PathBuf, Instant>,
    /// The folders on screen that are in an archive, and the file on
    /// the disk each is in: when that file changes, they are read again.
    within: HashMap<PathBuf, PathBuf>,
    /// How many are interested in each path that is watched.
    watched: HashMap<PathBuf, usize>,
    /// When each folder that is not watched yet was asked for.
    asked: HashMap<PathBuf, std::time::SystemTime>,
    /// Tells when something changes in a folder on screen. `None` until
    /// the first folder is shown, and where the system has no such thing.
    ///
    /// Asking the system to watch a folder, or to stop, is done on a
    /// thread of its own, in the order asked: on a network disk it can
    /// take a while. This sends it there.
    watcher: Option<Sender<Watch>>,
    /// The folders the system said it watches.
    watching: HashSet<PathBuf>,
    /// Why folders are not watched, to be said once.
    unwatched: Option<String>,
    /// The folders on another machine that a thread waits to say it is
    /// time to read again.
    due: HashSet<PathBuf>,
    /// How long a folder on another machine shows before it is read
    /// again.
    remote_pause: Duration,
    tx: Sender<Arrived>,
}

/// What changed in a folder since it was read.
enum Change {
    /// The entries of these names: only they are asked again.
    Names(HashSet<std::ffi::OsString>),
    /// Anything: the folder is read again.
    Whole,
}

/// More names than this that changed in a folder at once, and the folder
/// is read again as a whole.
const PATCHED_AT_MOST: usize = 256;

/// What the thread that watches folders is asked to do.
enum Watch {
    Start(PathBuf),
    Stop(PathBuf),
}

/// Starts the thread that asks `watcher` to watch folders and to stop,
/// and gives what to send it. Why a folder could not be watched comes
/// back over `tx`.
fn watching(mut watcher: notify::RecommendedWatcher, tx: Sender<Arrived>) -> Sender<Watch> {
    use notify::Watcher as _;
    let (asks, asked) = channel();
    std::thread::spawn(move || {
        for ask in asked {
            match ask {
                Watch::Start(dir) => {
                    // A folder that is not there fails to be read, and
                    // says so.
                    match watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
                        Ok(()) => {
                            // Asked now that it is watched: a change
                            // from here on is told.
                            let changed = std::fs::metadata(&dir).and_then(|meta| meta.modified());
                            let _ = tx.send(Arrived::Watched(dir, changed.ok()));
                        }
                        Err(e) if dir.is_dir() => {
                            let _ = tx.send(Arrived::Unwatched(e.to_string()));
                        }
                        Err(_) => {}
                    }
                }
                Watch::Stop(dir) => {
                    let _ = watcher.unwatch(&dir);
                }
            }
        }
    });
    asks
}

/// How much earlier than a folder was asked for it may say it changed,
/// and still be read once more when it is watched: some disks keep the
/// time to two seconds.
const WATCH_MARGIN: Duration = Duration::from_secs(2);

/// The shortest time between two reads of a folder that keeps changing.
const READ_PAUSE: Duration = Duration::from_millis(400);

/// How long a folder on another machine shows before it is read again.
/// The system only tells what this machine changes there, so what others
/// change is looked for: often enough to be seen soon, and seldom enough
/// not to load a slow line.
const REMOTE_PAUSE: Duration = Duration::from_secs(15);

impl Folders {
    /// The folder `dir`, as far as it was read. One that was not asked
    /// for before starts to be read.
    pub fn get(&mut self, dir: &Path, wake: &Wake) -> Folder {
        self.shown.insert(dir.to_owned());
        if let Some(folder) = self.read.get(dir) {
            return folder.clone();
        }
        self.read.insert(dir.to_owned(), Folder::Reading);
        (self.asked).insert(dir.to_owned(), std::time::SystemTime::now());
        self.watch(dir, wake);
        self.start(dir, wake);
        Folder::Reading
    }

    /// Asks the system to tell when something changes in `dir`.
    fn watch(&mut self, dir: &Path, wake: &Wake) {
        if self.watcher.is_none() && self.unwatched.is_none() {
            let (tx, wake) = (self.tx.clone(), wake.clone());
            let made = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                // Reading a file changes nothing that is listed.
                if event.kind.is_access() {
                    return;
                }
                // The system lost track of what changed: read it all.
                let lost = event.need_rescan();
                for path in event.paths {
                    // The folder it is in lists it; and it may be a
                    // folder on screen itself.
                    match (path.parent(), path.file_name()) {
                        (Some(dir), Some(name)) if !lost => {
                            let _ = tx.send(Arrived::ChangedIn(dir.to_owned(), name.to_owned()));
                        }
                        (Some(dir), _) => {
                            let _ = tx.send(Arrived::Changed(dir.to_owned()));
                        }
                        _ => {}
                    }
                    let _ = tx.send(Arrived::Changed(path));
                }
                wake.call();
            });
            match made {
                Ok(watcher) => self.watcher = Some(watching(watcher, self.tx.clone())),
                Err(e) => self.unwatched = Some(e.to_string()),
            }
        }
        // Watched once, however many ask for it.
        let interested = self.watched.entry(dir.to_owned()).or_default();
        *interested += 1;
        if *interested > 1 {
            return;
        }
        if let Some(watcher) = &self.watcher {
            let _ = watcher.send(Watch::Start(dir.to_owned()));
        }
    }

    /// Stops watching `dir` when nobody else is interested in it.
    fn unwatch(&mut self, dir: &Path) {
        let Some(interested) = self.watched.get_mut(dir) else {
            return;
        };
        *interested -= 1;
        if *interested == 0 {
            self.watched.remove(dir);
            self.asked.remove(dir);
            self.watching.remove(dir);
            if let Some(watcher) = &self.watcher {
                let _ = watcher.send(Watch::Stop(dir.to_owned()));
            }
        }
    }

    /// Whether the system said it watches `dir`.
    #[cfg(test)]
    fn is_watched(&self, dir: &Path) -> bool {
        self.watching.contains(dir)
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
            // Asked for, so without the pause of a folder that keeps
            // changing.
            self.last_read.remove(&dir);
            self.changed.insert(dir.clone(), Change::Whole);
            // What is being read may be from before it was asked for:
            // then it is read once more when that ends.
            if !self.is_reading(&dir) {
                self.start(&dir, wake);
            }
        }
    }

    /// Notes that `dir` changed: the entry `name`, or anything when no
    /// name is given. It is read again, now or when its reading ends.
    fn note(&mut self, dir: &Path, name: Option<std::ffi::OsString>, wake: &Wake) {
        if !self.read.contains_key(dir) {
            return;
        }
        let change =
            (self.changed.entry(dir.to_owned())).or_insert_with(|| Change::Names(HashSet::new()));
        match (&mut *change, name) {
            (Change::Names(names), Some(name)) if names.len() < PATCHED_AT_MOST => {
                names.insert(name);
            }
            _ => *change = Change::Whole,
        }
        // What is being read may be from before the change.
        if !self.is_reading(dir) {
            self.start(dir, wake);
        }
    }

    fn start(&mut self, dir: &Path, wake: &Wake) {
        if !self.reading.insert(dir.to_owned()) {
            return;
        }
        // When only some names changed in a folder that was read to its
        // end, only they are asked again.
        let patch = match (self.changed.remove(dir), self.read.get(dir)) {
            (Some(Change::Names(names)), Some(Folder::Ready(shown)))
                if shown.complete && shown.archive.is_none() =>
            {
                Some((shown.clone(), names))
            }
            _ => None,
        };
        let (tx, wake, dir) = (self.tx.clone(), wake.clone(), dir.to_owned());
        // A folder that was read a moment ago waits a little: one that
        // is being copied into changes many times a second.
        let wait = (self.last_read.get(&dir))
            .map(|at| READ_PAUSE.saturating_sub(at.elapsed()))
            .unwrap_or_default();
        diagnostics::count_background();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            // A folder on a server that is not signed in to is not
            // read: what signing in needs is asked for first.
            if let Some((server, _)) = remote::at(&dir)
                && let Err(need) = remote::connect(&server, &Answers::default())
            {
                let why = match need {
                    Need::Ask(ask) => {
                        let why = remote::not_signed_in(&server);
                        let _ = tx.send(Arrived::SignIn(server, ask));
                        why
                    }
                    Need::Failed(why) => why,
                };
                let _ = tx.send(Arrived::Folder(dir, Err(why)));
                return wake.call();
            }
            // The names show as soon as they are there, and the details
            // as they come in.
            let listing = match patch {
                Some((shown, names)) => Ok(list::patch(
                    &shown,
                    names.iter().map(|name| name.as_os_str()),
                )),
                None => list::read_in_steps(&dir, |step| {
                    let _ = tx.send(Arrived::Step(dir.clone(), step.clone()));
                    wake.call();
                }),
            };
            diagnostics::count_read();
            // The window may be gone by now: then nobody waits for it.
            // Nothing tells what changes in a folder on a server either.
            let far = listing.is_ok() && remote::is_inside(&dir);
            let _ = tx.send(Arrived::Folder(dir.clone(), listing));
            if far || places::is_remote(&dir) {
                let _ = tx.send(Arrived::Remote(dir));
            }
            wake.call();
        });
    }

    /// Has the folder `dir`, which is on another machine, looked at
    /// again `after` this long, for as long as it is on screen: nothing
    /// tells when another machine changes something in it. One thread
    /// waits for a folder, however often this is asked.
    fn look_later(&mut self, dir: &Path, after: Duration, wake: &Wake) {
        if !self.read.contains_key(dir) || !self.due.insert(dir.to_owned()) {
            return;
        }
        let (tx, wake, dir) = (self.tx.clone(), wake.clone(), dir.to_owned());
        std::thread::spawn(move || {
            std::thread::sleep(after);
            let _ = tx.send(Arrived::Due(dir));
            wake.call();
        });
    }

    /// Takes in that the wait for `dir` is over: reads it again, unless
    /// it was read since, and then waits for the rest of the time.
    fn due(&mut self, dir: &Path, wake: &Wake) {
        self.due.remove(dir);
        // One that is being read asks again when it is read.
        if !self.read.contains_key(dir) || self.is_reading(dir) {
            return;
        }
        let since = self.last_read.get(dir).map(Instant::elapsed);
        match since.and_then(|since| self.remote_pause.checked_sub(since)) {
            Some(rest) if !rest.is_zero() => self.look_later(dir, rest, wake),
            _ => self.start(dir, wake),
        }
    }

    /// Forgets the folders no pane asked for since the last call, so that
    /// a folder shown again later is read as it is then.
    fn end_frame(&mut self) {
        let shown = std::mem::take(&mut self.shown);
        let gone: Vec<PathBuf> = (self.read.keys())
            .filter(|dir| !shown.contains(*dir))
            .cloned()
            .collect();
        for dir in gone {
            self.read.remove(&dir);
            self.last_read.remove(&dir);
            self.changed.remove(&dir);
            // A read that still waits for its pause is not waited for
            // when the folder is asked for again: it is read at once.
            self.reading.remove(&dir);
            self.unwatch(&dir);
            // The folder its archive is in was watched for it.
            let archive = self.within.remove(&dir);
            if let Some(beside) = archive.as_deref().and_then(Path::parent) {
                self.unwatch(beside);
            }
        }
    }
}

/// What a Files pane on screen shows: what a pane that is locked to it
/// goes by.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// What its tab calls it.
    pub title: String,
    /// The folder it lists, and whether with the hidden files.
    pub dir: PathBuf,
    pub hidden: bool,
    /// The entry its cursor is on.
    pub picked: Option<(PathBuf, ffss_core::Entry)>,
    /// The files next to it, which a preview reads ahead.
    pub around: Vec<PathBuf>,
    /// Where it was drawn last, and in which window: a menu that names
    /// it frames it there.
    pub drawn: Option<(egui::ViewportId, egui::Rect)>,
}

/// What each Files pane on screen shows, by its tile. A pane says it
/// when it is drawn; the app adds the ones behind a tab, names them all,
/// and takes out the ones that were closed (`FfssApp::follow_panes`).
#[derive(Debug, Default)]
pub struct Sources {
    by_tile: HashMap<TileId, Source>,
    /// The tiles as their panes lie on screen: the workspace that shows,
    /// then the other windows.
    pub order: Vec<TileId>,
    /// The workspace whose Files panes these are: the tiles of another
    /// one may be the same numbers.
    pub workspace: Option<egui::Id>,
}

impl Sources {
    pub fn get(&self, tile: TileId) -> Option<&Source> {
        self.by_tile.get(&tile)
    }

    /// The tiles that are known, in no order.
    pub fn tiles(&self) -> Vec<TileId> {
        self.by_tile.keys().copied().collect()
    }

    /// Notes what the Files pane of `tile` shows now. It keeps the name
    /// it has; a new one is called by its folder until it is named.
    pub fn show(
        &mut self,
        tile: TileId,
        dir: &Path,
        hidden: bool,
        picked: Option<(PathBuf, ffss_core::Entry)>,
        around: Vec<PathBuf>,
        drawn: (egui::ViewportId, egui::Rect),
    ) {
        match self.by_tile.get_mut(&tile) {
            Some(source) => {
                if source.dir != dir {
                    source.dir = dir.to_owned();
                }
                source.hidden = hidden;
                source.picked = picked;
                source.around = around;
                source.drawn = Some(drawn);
            }
            None => {
                let source = Source {
                    title: crate::panes::folder_name(dir),
                    dir: dir.to_owned(),
                    hidden,
                    picked,
                    around,
                    drawn: Some(drawn),
                };
                self.by_tile.insert(tile, source);
            }
        }
    }

    /// Notes a Files pane that may not have been drawn: one behind a
    /// tab. What its cursor was on stays while its folder is the same.
    pub fn note(&mut self, tile: TileId, title: String, dir: &Path, hidden: bool) {
        match self.by_tile.get_mut(&tile) {
            Some(source) => {
                if source.dir != dir {
                    source.dir = dir.to_owned();
                    source.picked = None;
                }
                source.hidden = hidden;
                source.title = title;
            }
            None => {
                let source = Source {
                    title,
                    dir: dir.to_owned(),
                    hidden,
                    picked: None,
                    around: Vec::new(),
                    drawn: None,
                };
                self.by_tile.insert(tile, source);
            }
        }
    }

    /// The pane of `from` has the tile `to` now.
    pub fn moved(&mut self, from: TileId, to: TileId) {
        if let Some(mut source) = self.by_tile.remove(&from) {
            // It is drawn somewhere else from now on.
            source.drawn = None;
            self.by_tile.insert(to, source);
        }
    }

    pub fn forget(&mut self, tile: TileId) {
        self.by_tile.remove(&tile);
    }

    /// The Files panes on screen as a menu lists them: by what their
    /// tabs say. One in another window says which, and of two with one
    /// name the later ones are numbered.
    pub fn labels(&self) -> Vec<(TileId, String)> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut labels = Vec::with_capacity(self.order.len());
        for tile in &self.order {
            let Some(source) = self.by_tile.get(tile) else {
                continue;
            };
            let label = match ffss_ui::windows::window_of(*tile) {
                ffss_ui::windows::MAIN => source.title.clone(),
                window => format!("{} · {}", source.title, ffss_ui::windows::label(window)),
            };
            let n = seen.entry(label.clone()).or_default();
            *n += 1;
            labels.push((
                *tile,
                match *n {
                    1 => label,
                    n => format!("{label} ({n})"),
                },
            ));
        }
        labels
    }
}

/// What the Files pane that a pane goes by shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Shows {
    /// The Files pane it is, when the pane is locked to it. None for the
    /// Files pane last used, whichever that is.
    pub tile: Option<TileId>,
    pub dir: Option<PathBuf>,
    pub hidden: bool,
    pub picked: Option<(PathBuf, ffss_core::Entry)>,
    /// The files next to it, to be read ahead.
    pub around: Vec<PathBuf>,
}

/// What a Preview pane shows of the entry that is picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Reading,
    Ready(Preview),
    Failed(String),
}

/// A picture with all its pixels, or as many as are kept
/// ([`CLOSER_PIXELS`]): its size, and its parts, each with where in the
/// picture it is, from 0 to 1 across and down. The graphics card takes
/// pictures only up to a size, so a larger one is in several parts.
type Parts = ((u32, u32), Vec<(egui::Rect, egui::ColorImage)>);

/// A picture with all its pixels, as the graphics card holds it.
#[derive(Clone)]
pub struct Sharp {
    /// How many pixels across and down the parts have together.
    pub size: (u32, u32),
    pub parts: Arc<Vec<(egui::Rect, egui::TextureHandle)>>,
}

/// A closer look at a picture, as far as it was read.
enum Closer {
    /// Being read, while this says that it is still wanted.
    Reading(Arc<AtomicBool>),
    /// Read, and not yet handed to the graphics card.
    Arrived(Parts),
    Ready(Sharp),
    /// It could not be read, which the status line said.
    Failed,
}

/// The most pixels of a picture that are kept for a closer look: a
/// picture with more is made smaller. Each pixel takes four bytes here
/// and four on the graphics card.
pub const CLOSER_PIXELS: u64 = 32_000_000;

/// How many previews are kept after no pane shows them, the ones shown
/// last: going back to one shows it at once.
const KEPT_PREVIEWS: usize = 8;

/// How many pictures are decoded at a time. Each takes a processor for
/// a while, and some decoders take several.
const DECODERS: usize = 2;

/// One of the few turns to decode a picture. Taking one waits until one
/// is free, and it is free again when this is dropped.
struct Slot;

static SLOTS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

impl Slot {
    fn take() -> Slot {
        let (taken, freed) = &SLOTS;
        let mut taken = taken.lock().unwrap_or_else(|e| e.into_inner());
        while *taken >= DECODERS {
            taken = freed.wait(taken).unwrap_or_else(|e| e.into_inner());
        }
        *taken += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let (taken, freed) = &SLOTS;
        *taken.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        freed.notify_one();
    }
}

/// A picture cut into parts no wider and no higher than `side`.
fn parts(picture: &preview::Picture, side: usize) -> Parts {
    let (wide, high) = (picture.width as usize, picture.height as usize);
    let side = side.max(1);
    let mut parts = Vec::new();
    for top in (0..high).step_by(side) {
        let rows = side.min(high - top);
        for left in (0..wide).step_by(side) {
            let columns = side.min(wide - left);
            let mut rgba = Vec::with_capacity(rows * columns * 4);
            for row in top..top + rows {
                let start = (row * wide + left) * 4;
                rgba.extend_from_slice(&picture.rgba[start..start + columns * 4]);
            }
            let image = egui::ColorImage::from_rgba_unmultiplied([columns, rows], &rgba);
            let at =
                |x: usize, y: usize| egui::pos2(x as f32 / wide as f32, y as f32 / high as f32);
            let part = egui::Rect::from_min_max(at(left, top), at(left + columns, top + rows));
            parts.push((part, image));
        }
    }
    ((picture.width, picture.height), parts)
}

/// Asks for a new frame, from a thread that has something to show.
#[derive(Clone, Default)]
pub struct Wake(Option<Arc<dyn Fn() + Send + Sync>>);

impl Wake {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Wake(Some(Arc::new(wake)))
    }

    pub(crate) fn call(&self) {
        if let Some(wake) = &self.0 {
            wake();
        }
    }
}

/// How long the list of places is good for before the disks are looked
/// for again: one may have been put in.
const PLACES_FOR: Duration = Duration::from_secs(5);

/// A list of places, shared with the pane that shows it.
pub type Places = Arc<Vec<Place>>;

/// What is in the trash, or why it cannot be read, shared with the
/// panes that show it.
pub type Trashed = Result<Arc<Vec<ffss_core::trashed::Item>>, String>;

pub struct AppState {
    pub shell: Shell<PaneKind>,
    pub keymap: Keymap,
    /// The sets of keys the user kept under a name, to take again.
    pub presets: Presets,
    /// Whether letters are vim keys in a Files pane: see `vim`. Off
    /// until the user asks for them.
    pub vim: bool,
    /// Whether a copy or a move waits for the ones before it to end,
    /// so that one runs at a time. Off until the user asks for it.
    pub queue: bool,
    /// Whether each copy is read again from the disk and held against
    /// the file it was made from. Off until the user asks for it: it
    /// takes about as long again as the copy.
    pub verify: bool,
    /// Whether what the terminals show is kept when ffss closes, and
    /// shown again in the next run.
    pub keep_terminal_text: bool,
    /// Whether a Terminal pane closes when its program or its shell ends
    /// with no error, unless the pane says otherwise for itself. Off until
    /// the user asks for it.
    pub close_done_terminals: bool,
    /// Whether typing in the list of bookmarks goes at once to the one
    /// it leaves. Off until the user asks for it: Enter is waited for.
    pub go_when_alone: bool,
    /// Whether a Files pane lists folders before the files, unless the
    /// pane says otherwise for itself.
    pub folders_first: bool,
    /// The endings that lead a folded row of a Files pane, the first
    /// one first, unless the pane says otherwise for itself.
    pub fold_lead: Vec<String>,
    /// Whether the cursor of a Files pane goes to the next row after
    /// stars were given with a key to the file it is on.
    pub rate_advance: bool,
    /// How new notes files are made (`ffss_core::sidecar`).
    pub notes_way: ffss_core::sidecar::Way,
    /// The other files of the folded row the cursor of the Files pane
    /// is on: what a rename of that row renames with it.
    pub picked_with: Vec<PathBuf>,
    /// How long each of them is, where the list says.
    pub picked_with_sizes: Vec<Option<u64>>,
    /// How many rows of the Files pane `targets` are the files of.
    pub target_rows: usize,
    /// Whether a Files pane starts its list with a row named `..`, the
    /// folder this one is in, as the file managers with two panes do.
    /// Off until the user asks for it.
    pub parent_row: bool,
    /// Whether the filter of a Files pane that never said matches what
    /// is typed exactly, as a part of a name or a pattern. Off, as it
    /// starts: loosely, the letters in order (`Pattern::fuzzy`).
    pub filter_exact: bool,
    /// What two fingers moved sideways do in a Files pane. Off, they go
    /// up and down the folders, and with Ctrl held (⌘ on a Mac) back and
    /// forward. On, it is the other way round.
    pub swipe_history: bool,
    /// How far the keys of the search for names look for a Search pane
    /// before they open a new one.
    pub search_reach: Reach,
    /// The columns a Files pane starts with, as the user chose them.
    pub new_columns: NewColumns,
    pub pending: Vec<Action>,
    /// What the status line says, and whether it is an error.
    pub status: Option<(String, bool)>,
    /// Everything the status line said this session.
    pub messages: Messages,
    /// How many times the status line was given something to say: in
    /// focus mode, where it is hidden, each shows over the panes.
    pub said: u64,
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
    /// Whether the filter of that pane says it matches exactly, or
    /// loosely; none where it does not say.
    pub active_filter_exact: Option<bool>,
    /// Set while that folder is in an archive: what the archive is in,
    /// and whether it can be changed.
    pub active_archive: Option<ffss_core::archive::Within>,
    /// The files of archives that were opened by other programs.
    pub unpacked: Vec<Unpacked>,
    /// Set once the user said to close: ffss closes when the tasks that
    /// were asked to stop are over.
    pub leaving: bool,
    /// Set when nothing holds the window open any more.
    pub may_close: bool,
    /// The entry the cursor of that pane is on: what the Preview pane
    /// shows.
    pub picked: Option<(PathBuf, ffss_core::Entry)>,
    /// The files next to that entry, which the Preview pane reads ahead.
    pub around: Vec<PathBuf>,
    /// What every Files pane on screen shows, for the panes that are
    /// locked to one of them.
    pub sources: Sources,
    /// The starts of the files the Preview panes show, as far as they
    /// were read, and the ones asked for since the frame began.
    previews: HashMap<PathBuf, Shown>,
    previewed: HashSet<PathBuf>,
    /// The files next to the ones shown that were asked to be read ahead
    /// since the frame began, so that moving the cursor to one of them
    /// shows it at once.
    ahead: HashSet<PathBuf>,
    /// The files shown lately, the last one first: [`KEPT_PREVIEWS`] of
    /// them are kept after no pane shows them, so that going back to one
    /// does not read it again.
    lately: VecDeque<PathBuf>,
    /// The pictures of the files shown and read ahead with all their
    /// pixels, from the decoding of the preview: a closer look at one
    /// needs no second decoding.
    sharp: HashMap<PathBuf, preview::Picture>,
    /// For each of them that is being read: whether it is still wanted.
    previewing: HashMap<PathBuf, Arc<AtomicBool>>,
    /// The page shown of each of them that has pages, counted from 0,
    /// where it is not the first; and those turned since the frame began.
    pages: HashMap<PathBuf, usize>,
    turned: HashSet<PathBuf>,
    /// The pictures that were zoomed into, with all their pixels, by
    /// their file and their page, and the ones asked for since the frame
    /// began.
    closer: HashMap<(PathBuf, usize), Closer>,
    closer_asked: HashSet<(PathBuf, usize)>,
    /// How the Preview panes show their pictures.
    pub views: Views,
    /// The places of this machine: the user's own, the disks and the
    /// shares of other machines, and when they were looked for.
    places: Option<(Instant, Places, Places, Places)>,
    /// Whether the places are being looked for, in the background: asking
    /// whether a drive or a network disk is there can take seconds.
    places_looking: bool,
    /// What is known about each disk among the places: its room, and
    /// whether it can be ejected.
    disks: Arc<HashMap<PathBuf, Disk>>,
    /// Whether the disks are being asked now. One that does not answer
    /// holds up only this: the places are listed without it.
    disks_asking: bool,
    /// What is in the trash, as it was read last, and when; and whether
    /// it is being read now.
    trashed: Option<(Instant, Trashed)>,
    trash_reading: bool,
    /// The room of the disk a folder is on, as it was asked last, and
    /// when; and whether it is being asked now.
    room: Option<(PathBuf, Instant, Option<Space>)>,
    room_asking: bool,
    /// The servers that are being signed in to with what the user said.
    signing_in: HashSet<Server>,
    /// The archives that were read without the password they need, the
    /// one that asked last at the end.
    locked: Vec<PathBuf>,
    /// The number of the last asking for a password that was looked at
    /// (`archive::asked_since`).
    asked_seen: u64,
    /// Those of them whose question the user closed without an answer.
    left_locked: HashSet<PathBuf>,
    /// Those a typed password is being tried on.
    unlocking: HashSet<PathBuf>,
    /// What commands on files act on: the entries selected in that pane,
    /// or the one its cursor is on when none is.
    pub targets: Vec<PathBuf>,
    /// The folders the user keeps at hand, in the order they were added.
    pub bookmarks: Vec<PathBuf>,
    /// The folders the Files panes showed lately, the last one first.
    pub recent: Vec<PathBuf>,
    /// What Copy or Cut noted.
    pub clip: Option<Clip>,
    /// Text for the clipboard of the system, put there after the frame.
    pub to_clipboard: Option<String>,
    /// The jobs on files, the newest last.
    pub tasks: Vec<Task>,
    /// The changes made to files in this run, as a tree: what Undo and
    /// Redo go through. It starts empty with the app.
    pub history: History,
    /// The task that undoes a step of the history or does it again
    /// now, with the step and the way.
    moving: Option<(u64, usize, Way)>,
    /// The step that Undo, Redo or a walk through the history is on the
    /// way to, when that takes more than one task.
    bound_for: Option<usize>,
    /// The change that is picked in the History pane.
    pub history_picked: Option<usize>,
    /// How much room the files kept for Undo may take on a disk.
    pub kept_limits: Limits,
    /// Whether the history is kept when ffss closes, for the next time.
    pub keep_history: bool,
    /// How many days a change stays in a history that is kept. None is
    /// for as long as the history is.
    pub history_days: Option<u32>,
    /// How much they took on each disk when that was asked last.
    pub kept: Vec<Usage>,
    /// The programs files were opened with lately, the last one first.
    pub programs: Vec<String>,
    /// The programs and the colours the user has for kinds of file:
    /// see `kinds`.
    pub kinds: crate::kinds::Kinds,
    /// The patterns names were selected by lately, the last one first.
    pub patterns: Vec<String>,
    /// The clipboard of the system, for lists of files. It is kept for
    /// as long as ffss runs: on X11 what was copied goes when it goes.
    /// None where there is none, as in the tests.
    pub clipboard: Option<crate::clipboard::Clipboard>,
    /// Whether the window handed over a paste since Ctrl+V was last let go.
    pub pasted: bool,
    next_task: u64,
    /// The folder dragged files hover over in this frame, for the label
    /// that follows the pointer.
    pub drop_hint: Option<PathBuf>,
    /// The folder of the Files pane the pointer is over in this frame:
    /// where files dropped from another program go.
    pub drop_dir: Option<PathBuf>,
    /// The Files pane under the mouse when the last frame was drawn.
    pub pointer_files: Option<TileId>,
    /// The files in the air in this frame: see [`AppState::lift`].
    pub air: Option<Air>,
    /// Files another program holds over the window.
    pub outside: Option<Outside>,
    /// A question that is open, about a name or about deleting.
    pub dialog: Option<Dialog>,
    /// The questions that wait for the one that is open to be answered.
    asks: VecDeque<Dialog>,
    /// What the Copy to dialogue was set to when it was last used. None
    /// until then: it starts from how copies are set to be done.
    pub copy_choices: Option<crate::copyto::Choices>,
    /// The copies into several folders whose tasks are not all over.
    pub batches: Vec<crate::copyto::Batch>,
    /// Which disk a folder is on and how much room it has: what a copy
    /// that the Copy to dialogue asked for is held against. A test
    /// gives a disk of its own.
    pub disk_room: fn(&Path) -> Option<(String, Space)>,
    next_batch: u64,
    /// The reports of such copies that are shown, each in a window.
    pub reports: Vec<crate::copyto::Shown>,
    /// Something a task made: the cursor of the Files pane that shows its
    /// folder goes there.
    pub arrived: Option<PathBuf>,
    /// Whether a search or a dialog has the keys, so that a pane leaves
    /// them alone.
    pub modal: bool,
    /// The search for the other names of a file, while a menu that lists
    /// them is open.
    pub other_names: Option<OtherNames>,
    /// What the desktop offers for the files a menu is about, while the
    /// menu is open.
    pub offered: Option<Offered>,
    /// What the desktop has to offer at all: see [`Desktop`].
    pub desktop: Desktop,
    /// Whether the menu of a file has Actions: not once the desktop was
    /// read and has none for any file.
    pub actions_row: bool,
    /// The tables of names: see [`Names`].
    pub names: Names,
    /// The tags and stars of the files that are shown: see `tags`.
    pub tags: crate::tags::Read,
    /// What photos and music say of themselves: see `metadata`.
    pub facts: crate::metadata::Read,
    /// The sources of the Relations panes, read beside the window.
    pub relations: crate::relations::Reading,
    /// Set to put the keys into the text box of the Search pane.
    pub search_asked: bool,
    /// The user's own commands: see `ffss_core::usercmd`.
    pub user_commands: Vec<ffss_core::usercmd::UserCommand>,
    /// The paths of a selection that was kept, to select again.
    pub kept_selection: Vec<PathBuf>,
    /// How often and how lately each folder was shown, for the jump to
    /// a folder.
    pub visits: ffss_core::frecency::Visits,
    /// Goes up at each reload and each task that ends: a Files pane that
    /// lists many folders at once reads them again then (`flat.rs`).
    pub flat_round: u64,
    /// The searches the user saved and used lately, and the folders a
    /// search passes over: see `search.rs`.
    pub searches: crate::search::Searches,
    /// The shells of the Terminal panes.
    pub terminals: crate::terminal::Terminals,
    pub wake: Wake,
    rx: Receiver<Arrived>,
}

/// What the desktop offers for the files a menu is about: the programs
/// that open them and the actions for them (`ffss_core::offers`). They
/// are looked up on a thread, since the files are asked of the disk.
pub struct Offered {
    pub files: Vec<PathBuf>,
    /// Filled once they are found.
    pub found: Arc<std::sync::OnceLock<Offers>>,
    /// The frame a menu last asked for them in.
    seen: u64,
}

/// The programs and actions of the desktop, as they were last read.
#[derive(Clone, Default)]
pub struct Desktop {
    /// Where they are read from: the folders of the system, unless a
    /// test set others before the first menu was opened.
    pub sources: Arc<std::sync::OnceLock<offers::Sources>>,
    /// All of them, and when they were read. A menu that is opened a
    /// while later reads them again, so that what was installed since
    /// is there.
    catalog: Arc<Mutex<Option<Read>>>,
    /// Set once they were read and no action for any file was among
    /// them: a menu then has no Actions.
    no_actions: Arc<AtomicBool>,
}

/// All the desktop offers, and when it was read.
struct Read {
    at: Instant,
    catalog: Arc<Catalog>,
}

/// How long what the desktop offers is taken to be as it was read.
const CATALOG_KEPT: Duration = Duration::from_secs(20);

impl Desktop {
    /// Whether there is a desktop to ask at all: on Linux, and wherever
    /// a test named the folders of one.
    pub fn is_there(&self) -> bool {
        match self.sources.get() {
            Some(sources) => !sources.data.is_empty(),
            None => cfg!(all(unix, not(target_os = "macos"))),
        }
    }

    /// Whether the desktop may have an action for some file: it has, as
    /// far as is known before it was read.
    fn has_actions(&self) -> bool {
        !self.no_actions.load(Relaxed)
    }

    /// What it knows of the types of files, read anew. This reads the
    /// disk.
    pub fn types(&self) -> ffss_core::mime::Types {
        let sources = self.sources.get_or_init(offers::Sources::of_system);
        let dirs: Vec<PathBuf> = sources.data.iter().map(|d| d.join("mime")).collect();
        ffss_core::mime::Types::read(&dirs)
    }

    /// What it offers for `files`. This reads the disk.
    fn offers(&self, files: &[PathBuf]) -> Offers {
        self.catalog().offers(files)
    }

    /// All it has, as it was read a moment ago or is read now. This
    /// reads the disk.
    pub fn catalog(&self) -> Arc<Catalog> {
        {
            // Held while they are read: a second menu waits for the
            // first one's reading and does not read them again.
            let mut kept = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
            match kept.as_ref() {
                Some(read) if read.at.elapsed() < CATALOG_KEPT => read.catalog.clone(),
                _ => {
                    let sources = self.sources.get_or_init(offers::Sources::of_system);
                    let catalog = Arc::new(Catalog::read(sources));
                    self.no_actions.store(!catalog.has_actions(), Relaxed);
                    let at = Instant::now();
                    *kept = Some(Read {
                        at,
                        catalog: catalog.clone(),
                    });
                    catalog
                }
            }
        }
    }
}

/// Opens `file` with the program that the table `openers` has for its
/// kind, or with the system's usual one where no row is for it. The
/// desktop is only read where a row needs it: one that names a type,
/// or a program by its file. This asks the disk.
fn open_as_asked(file: &Path, openers: &Table, desktop: &Desktop) -> Result<(), String> {
    if openers.is_empty() {
        return ffss_core::open::with_system(file);
    }
    let by_file = (openers.values()).any(ffss_core::open::is_desktop_file);
    let catalog = match openers.asks_type() || by_file {
        true => desktop.catalog(),
        false => Arc::new(Catalog::default()),
    };
    match openers.of_file(file, catalog.types()) {
        Some(found) => ffss_core::open::with(found.value, file, &catalog),
        None => ffss_core::open::with_system(file),
    }
}

/// A search for the other names of a file: see `hardlinks`.
pub struct OtherNames {
    pub path: PathBuf,
    pub search: Arc<hardlinks::Search>,
    /// The frame a menu last asked for it in. A search nobody asks for
    /// any more is stopped, as it can go on looking for minutes.
    seen: u64,
}

impl Default for AppState {
    fn default() -> Self {
        let (tx, rx) = channel();
        AppState {
            shell: Shell::default(),
            keymap: Keymap::default(),
            presets: Presets::default(),
            vim: false,
            queue: false,
            verify: false,
            keep_terminal_text: true,
            close_done_terminals: false,
            go_when_alone: false,
            folders_first: true,
            fold_lead: ffss_core::folded::usual_lead(),
            rate_advance: false,
            notes_way: Default::default(),
            picked_with: Vec::new(),
            picked_with_sizes: Vec::new(),
            target_rows: 0,
            parent_row: false,
            filter_exact: false,
            swipe_history: false,
            search_reach: Reach::default(),
            new_columns: NewColumns::default(),
            pending: Vec::new(),
            status: None,
            messages: Messages::default(),
            said: 0,
            diagnostics: Diagnostics::default(),
            folders: Folders {
                read: HashMap::new(),
                reading: HashSet::new(),
                shown: HashSet::new(),
                changed: HashMap::new(),
                last_read: HashMap::new(),
                within: HashMap::new(),
                watched: HashMap::new(),
                asked: HashMap::new(),
                watcher: None,
                watching: HashSet::new(),
                unwatched: None,
                due: HashSet::new(),
                remote_pause: REMOTE_PAUSE,
                tx,
            },
            active_files: None,
            active_seen: 0,
            active_dir: None,
            active_hidden: false,
            active_filter_exact: None,
            active_archive: None,
            unpacked: Vec::new(),
            leaving: false,
            may_close: false,
            picked: None,
            around: Vec::new(),
            sources: Sources::default(),
            previews: HashMap::new(),
            previewed: HashSet::new(),
            ahead: HashSet::new(),
            lately: VecDeque::new(),
            sharp: HashMap::new(),
            previewing: HashMap::new(),
            pages: HashMap::new(),
            turned: HashSet::new(),
            closer: HashMap::new(),
            closer_asked: HashSet::new(),
            views: Views::default(),
            places: None,
            places_looking: false,
            disks: Arc::default(),
            disks_asking: false,
            trashed: None,
            trash_reading: false,
            room: None,
            room_asking: false,
            signing_in: HashSet::new(),
            locked: Vec::new(),
            asked_seen: 0,
            left_locked: HashSet::new(),
            unlocking: HashSet::new(),
            targets: Vec::new(),
            bookmarks: Vec::new(),
            recent: Vec::new(),
            clip: None,
            to_clipboard: None,
            tasks: Vec::new(),
            history: History::new(),
            moving: None,
            bound_for: None,
            history_picked: None,
            kept_limits: Limits::default(),
            keep_history: false,
            history_days: DAYS_KEPT,
            kept: Vec::new(),
            programs: Vec::new(),
            kinds: Default::default(),
            patterns: Vec::new(),
            clipboard: None,
            pasted: false,
            next_task: 1,
            drop_hint: None,
            drop_dir: None,
            pointer_files: None,
            air: None,
            outside: None,
            dialog: None,
            asks: VecDeque::new(),
            copy_choices: None,
            batches: Vec::new(),
            disk_room: ffss_core::disks::room_of,
            next_batch: 1,
            reports: Vec::new(),
            arrived: None,
            modal: false,
            other_names: None,
            offered: None,
            desktop: Desktop::default(),
            actions_row: true,
            names: Names::default(),
            tags: Default::default(),
            facts: Default::default(),
            relations: Default::default(),
            search_asked: false,
            user_commands: Vec::new(),
            kept_selection: Vec::new(),
            visits: Default::default(),
            flat_round: 0,
            searches: Default::default(),
            terminals: Default::default(),
            wake: Wake::default(),
            rx,
        }
    }
}

impl AppState {
    /// Runs `line` in the background in the folder `dir`, and says on
    /// the status line when it did not end well.
    pub fn run_line(&mut self, line: String, dir: &Path) {
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        self.info(format!("Running {line}"));
        ffss_core::usercmd::start(&line, dir, move |went| {
            if let Err(why) = went {
                let _ = tx.send(Arrived::Said(why, true));
                wake.call();
            }
        });
    }

    /// Starts the application of macOS in the folder `path`, and says on
    /// the status line when the system could not. On a thread, as the
    /// system may look through a new application first.
    pub fn start_app(&mut self, path: PathBuf) {
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        self.info(format!("Starting {}", crate::panes::folder_name(&path)));
        std::thread::spawn(move || {
            if let Err(why) = ffss_core::run::start_app(&path) {
                let _ = tx.send(Arrived::Said(why, true));
                wake.call();
            }
        });
    }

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
        self.said += 1;
    }

    /// Works out what is in the air in this frame of this window. Call
    /// before its panes are drawn.
    pub fn lift(&mut self, ctx: &egui::Context) {
        self.air = match &self.outside {
            Some(outside) => Some(Air {
                dragged: Dragged {
                    paths: outside.paths.clone(),
                },
                released: outside.dropped,
                moving: match outside.own {
                    true => !ctx.input(|i| i.modifiers.command),
                    false => outside.moving,
                },
            }),
            None => egui::DragAndDrop::payload::<Dragged>(ctx).map(|dragged| Air {
                dragged: (*dragged).clone(),
                released: ctx.input(|i| i.pointer.any_released()),
                // A move, or a copy with Ctrl held.
                moving: !ctx.input(|i| i.modifiers.command),
            }),
        };
    }

    /// Takes in what the threads that read have ready. Call once a frame,
    /// before the panes are drawn.
    pub fn poll(&mut self) {
        self.folders.end_frame();
        // The next question that waited for the one before it.
        if self.dialog.is_none() {
            self.dialog = self.asks.pop_front();
        }
        self.ask_passwords();
        // The start of a file no Preview pane asked for is kept a while,
        // the few shown last, and those read ahead; the page of a
        // document is not, as it comes back at its first page.
        let previewed = std::mem::take(&mut self.previewed);
        let ahead = std::mem::take(&mut self.ahead);
        for path in &previewed {
            match self.lately.iter().position(|p| p == path) {
                Some(0) => {}
                Some(at) => {
                    let path = self.lately.remove(at).expect("it is there");
                    self.lately.push_front(path);
                }
                None => self.lately.push_front(path.clone()),
            }
        }
        self.lately.truncate(KEPT_PREVIEWS);
        let lately = &self.lately;
        self.previews.retain(|path, shown| {
            let paged = matches!(shown, Shown::Ready(Preview::Image(p)) if p.page.is_some());
            previewed.contains(path) || ahead.contains(path) || (!paged && lately.contains(path))
        });
        // All the pixels of a picture are many: they are kept for the
        // ones shown and read ahead only.
        (self.sharp).retain(|path, _| previewed.contains(path) || ahead.contains(path));
        // A file that comes back starts at its first page again.
        self.pages.retain(|path, _| previewed.contains(path));
        self.turned.clear();
        // One that is still waiting for its turn need not be read.
        self.previewing.retain(|path, wanted| {
            let still = matches!(self.previews.get(path), Some(Shown::Reading));
            if !self.previews.contains_key(path) {
                wanted.store(false, Relaxed);
            }
            still
        });
        // Nor are the pixels of a picture that is not zoomed into now.
        let asked = std::mem::take(&mut self.closer_asked);
        self.closer.retain(|path, closer| {
            let keep = asked.contains(path);
            if let (false, Closer::Reading(wanted)) = (keep, closer) {
                wanted.store(false, Relaxed);
            }
            keep
        });
        self.views.start_frame();
        self.drop_hint = None;
        self.drop_dir = None;
        self.pointer_files = None;
        if let Some(why) = self.folders.unwatched.take() {
            // Said once: the reason stays, as an empty one, so that
            // watching is not tried again.
            if !why.is_empty() {
                self.info(format!(
                    "Folders are not watched for changes here ({why}). Ctrl+R reads them again"
                ));
            }
            self.folders.unwatched = Some(String::new());
        }
        while let Ok(arrived) = self.rx.try_recv() {
            match arrived {
                Arrived::Changed(path) => {
                    // The folders that are in an archive at this path
                    // changed with it.
                    let mut changed: Vec<PathBuf> = (self.folders.within.iter())
                        .filter(|(_, file)| **file == path)
                        .map(|(dir, _)| dir.clone())
                        .collect();
                    changed.push(path.clone());
                    for dir in changed {
                        self.folders.note(&dir, None, &self.wake);
                    }
                    self.note_unpacked(&path);
                    // A file that is previewed may read differently now.
                    self.forget_preview(&path);
                }
                Arrived::Names {
                    root,
                    table,
                    fresh,
                    begun,
                } => {
                    if fresh {
                        self.names.reading.remove(&root);
                        self.names.last.insert(root.clone(), Instant::now());
                    }
                    // Read of a disk that was taken out while it was.
                    if self.taken_out(&root) {
                        continue;
                    }
                    match table {
                        Ok(table) => {
                            self.names.tables.retain(|old| old.root() != root);
                            self.names.tables.push(table.clone());
                            self.names.stamp += 1;
                            if let Some(begun) = begun {
                                self.follow_names(root.clone(), table, begun);
                            }
                        }
                        // The table from before stays.
                        Err(e) if fresh => self.info(format!(
                            "Could not read the names under {} for the search: {e}",
                            root.display()
                        )),
                        Err(_) => {}
                    }
                    if fresh && self.names.again.remove(&root) {
                        self.read_names(&root);
                    }
                }
                Arrived::NamesSaid(root, said) => self.names_said(root, said),
                Arrived::Disks(roots) => self.disks_listed(roots),
                Arrived::ChangedIn(dir, name) => {
                    self.folders.note(&dir, Some(name), &self.wake);
                }
                // A step of a folder being read is shown while nothing
                // better is: the folder read before stays until the new
                // one is complete.
                Arrived::Step(dir, listing) => {
                    if let Some(folder) = self.folders.read.get_mut(&dir) {
                        let better = match folder {
                            Folder::Ready(shown) => !shown.complete,
                            Folder::Reading | Folder::Failed(_) => true,
                        };
                        if better {
                            *folder = Folder::Ready(Arc::new(listing));
                        }
                    }
                }
                Arrived::Folder(dir, listing) => {
                    self.folders.reading.remove(&dir);
                    self.folders.last_read.insert(dir.clone(), Instant::now());
                    // The file an archive is in is replaced by a new one
                    // when the archive changes, so the folder it is in
                    // is what is watched.
                    if let Ok(listing) = &listing
                        && let Some(within) = &listing.archive
                        && self.folders.read.contains_key(&dir)
                        && !self.folders.within.contains_key(&dir)
                    {
                        (self.folders.within).insert(dir.clone(), within.file.clone());
                        if let Some(beside) = within.file.parent() {
                            self.folders.watch(beside, &self.wake);
                        }
                    }
                    // A folder no pane shows any more is not kept.
                    if let Some(folder) = self.folders.read.get_mut(&dir) {
                        *folder = match listing {
                            Ok(listing) => Folder::Ready(Arc::new(listing)),
                            Err(e) => Folder::Failed(e),
                        };
                    }
                    // What changed while it was read is asked now, of
                    // the folder as it was just read.
                    if self.folders.changed.contains_key(&dir)
                        && self.folders.read.contains_key(&dir)
                    {
                        self.folders.start(&dir, &self.wake);
                    }
                }
                Arrived::Remote(dir) => {
                    let pause = self.folders.remote_pause;
                    self.folders.look_later(&dir, pause, &self.wake);
                }
                Arrived::Due(dir) => self.folders.due(&dir, &self.wake),
                // Asked once: while a question is open, or the answer
                // to one is on its way, the folder says it waits.
                Arrived::SignIn(server, ask) => {
                    if self.dialog.is_none() && !self.signing_in.contains(&server) {
                        self.dialog = Some(Dialog::sign_in(server, ask, Answers::default()));
                    }
                }
                Arrived::SignedIn(server, answers, went) => {
                    self.signing_in.remove(&server);
                    match went {
                        Ok(()) => {
                            self.info(format!("Signed in to {}", server.host));
                            self.folders.reload(&self.wake);
                        }
                        // The next thing it needs, or the same again.
                        Err(Need::Ask(ask)) if self.dialog.is_none() => {
                            self.dialog = Some(Dialog::sign_in(server, ask, answers));
                        }
                        Err(Need::Ask(_)) => {}
                        Err(Need::Failed(why)) => self.error(why),
                    }
                }
                Arrived::Unlocked(archive, went) => {
                    self.unlocking.remove(&archive);
                    let name = (archive.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    match went {
                        Ok(true) => {
                            self.locked.retain(|l| *l != archive);
                            self.left_locked.remove(&archive);
                            self.info(format!("{name} is unlocked"));
                            // What could not be read is read now.
                            self.folders.reload(&self.wake);
                            self.previews.clear();
                            self.closer.clear();
                        }
                        Ok(false) if self.dialog.is_none() => {
                            self.dialog = Some(Dialog::unlock(archive, true));
                        }
                        Ok(false) => self.error(format!("That is not the password of {name}")),
                        Err(why) => self.error(why),
                    }
                }
                Arrived::Done(id, outcome, again) => self.finished(id, outcome, again),
                Arrived::Trashed(read) => {
                    self.trash_reading = false;
                    self.trashed = Some((Instant::now(), read.map(Arc::new)));
                }
                Arrived::Room(dir, space) => {
                    self.room_asking = false;
                    self.room = Some((dir, Instant::now(), space));
                }
                // Unless it was given up since.
                Arrived::Watched(dir, changed) => {
                    if self.folders.watched.contains_key(&dir) {
                        self.folders.watching.insert(dir.clone());
                    }
                    // A folder is read and watched at the same time, and
                    // is not watched yet while the first of its reading
                    // is done. What came to it or went from it in
                    // between was not told: it says that it changed
                    // since it was asked for, and is read once more.
                    let asked = self.folders.asked.remove(&dir);
                    if let (Some(asked), Some(changed)) = (asked, changed)
                        && changed + WATCH_MARGIN >= asked
                    {
                        self.folders.note(&dir, None, &self.wake);
                    }
                }
                Arrived::Said(text, false) => self.info(text),
                Arrived::Said(text, true) => self.error(text),
                Arrived::Unwatched(why) => {
                    if self.folders.unwatched.is_none() {
                        self.folders.unwatched = Some(why);
                    }
                }
                Arrived::Places(own, mounted) => {
                    self.places_looking = false;
                    let devices = Arc::new(mounted.disks);
                    let network = Arc::new(mounted.network);
                    let asked = (devices.iter().chain(network.iter()).cloned()).collect();
                    let at = Instant::now();
                    self.places = Some((at, Arc::new(own), devices, network));
                    self.ask_disks(Arc::new(asked));
                    self.look_for_disks();
                }
                Arrived::Rooms(disks) => {
                    self.disks_asking = false;
                    self.disks = Arc::new(disks);
                }
                Arrived::Kept(usage, limits) => {
                    self.kept = usage;
                    if let Some(limits) = limits {
                        self.make_room(&limits);
                    }
                }
                Arrived::History(history) => self.take_history(history),
                Arrived::Info(path, info) => match &mut self.dialog {
                    Some(Dialog::Properties {
                        path: of,
                        info: shown,
                        mode,
                        edits,
                    }) if *of == path => {
                        if let Ok(info) = &info {
                            *mode = info.mode;
                            *edits = crate::dialogs::Edits::of(info);
                        }
                        *shown = Some(info);
                    }
                    _ => {}
                },
                Arrived::Opened(Ok(None)) => {}
                Arrived::Opened(Err(e)) => self.error(e),
                Arrived::Opened(Ok(Some(unpacked))) => self.watch_unpacked(unpacked),
                Arrived::Run(path) => self.request(Action::Run(path)),
                Arrived::NoFolder(batch, to) => {
                    self.error(format!(
                        "There is no folder {}: nothing went there",
                        to.display()
                    ));
                    self.leave_planned(batch, &to);
                }
                Arrived::Checked(checked) => self.checked(checked),
                // The disk is short of room: the user says whether to
                // copy there all the same.
                Arrived::NoRoom(short, checked) => self.ask(Dialog::NoRoom(short, checked)),
                Arrived::Preview(path, read, sharp) => {
                    // Another page may be wanted by now.
                    let page = match &read {
                        Ok(Preview::Image(picture)) => picture.page.map(|page| page.at),
                        _ => None,
                    };
                    if page.is_some_and(|at| at != self.page(&path)) {
                        continue;
                    }
                    // Another file may be picked by now.
                    if let Some(shown) = self.previews.get_mut(&path) {
                        *shown = match read {
                            Ok(preview) => Shown::Ready(preview),
                            Err(e) => Shown::Failed(e),
                        };
                        if let Some(sharp) = sharp {
                            self.sharp.insert(path, sharp);
                        }
                    }
                }
                Arrived::Closer(path, read) => {
                    let failed = match (self.closer.get_mut(&path), read) {
                        (Some(closer), Ok(parts)) => {
                            *closer = Closer::Arrived(parts);
                            None
                        }
                        (Some(closer), Err(e)) => {
                            *closer = Closer::Failed;
                            Some(e)
                        }
                        (None, _) => None,
                    };
                    if let Some(e) = failed {
                        self.error(e);
                    }
                }
            }
        }
    }

    /// Asks for the password of each archive that was read without it
    /// since this was last called: once, and again only when the user
    /// asks ([`AppState::ask_unlock`]) after closing the question. Only
    /// an archive that shows is asked about: one a pane is in, or one
    /// in a folder that a pane shows.
    fn ask_passwords(&mut self) {
        let (asked, seen) = ffss_core::archive::asked_since(self.asked_seen);
        self.asked_seen = seen;
        for ask in asked {
            let shows = (self.folders.read.keys())
                .any(|dir| dir.starts_with(&ask.archive) || ask.archive.parent() == Some(dir));
            if !shows {
                continue;
            }
            self.locked.retain(|l| *l != ask.archive);
            self.locked.push(ask.archive.clone());
            let left = self.left_locked.contains(&ask.archive) && !ask.wrong;
            if self.dialog.is_none() && !left && !self.unlocking.contains(&ask.archive) {
                self.dialog = Some(Dialog::unlock(ask.archive, ask.wrong));
            }
        }
    }

    /// Asks for the password of a locked archive: the one that the
    /// folder or the file that shows is in, else the one that asked
    /// last.
    pub fn ask_unlock(&mut self) {
        let here = [self.picked.as_ref().map(|p| &p.0), self.active_dir.as_ref()];
        let shown = (self.locked.iter())
            .filter(|l| here.iter().flatten().any(|path| path.starts_with(l)))
            .max_by_key(|l| l.as_os_str().len());
        match shown.or(self.locked.last()).cloned() {
            Some(archive) => self.dialog = Some(Dialog::unlock(archive, false)),
            None => self.info("No archive that is shown asked for a password"),
        }
    }

    /// Notes that the question for the password of `archive` was closed
    /// without an answer: it is not asked again by itself.
    pub fn leave_locked(&mut self, archive: PathBuf) {
        self.left_locked.insert(archive);
    }

    /// Tries `password` on the archive at `archive`, in the background.
    /// What shows of it is read again once it is unlocked.
    pub fn unlock(&mut self, archive: PathBuf, password: String) {
        self.unlocking.insert(archive.clone());
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let went = ffss_core::archive::unlock(&archive, &password);
            let _ = tx.send(Arrived::Unlocked(archive, went));
            wake.call();
        });
    }

    /// The folder `dir` as it was read, if it was: nothing is read for
    /// the asking.
    pub fn folder_read(&self, dir: &Path) -> Option<&Arc<Listing>> {
        match self.folders.read.get(dir) {
            Some(Folder::Ready(listing)) => Some(listing),
            _ => None,
        }
    }

    /// The folder `dir`, as far as it was read.
    pub fn folder(&mut self, dir: &Path) -> Folder {
        self.folders.get(dir, &self.wake)
    }

    /// What the Files pane shows that a pane with this link goes by: the
    /// one it is locked to while that is on screen, else the one last
    /// used.
    pub fn shown_to(&self, link: Link) -> Shows {
        let locked = link
            .lock
            .and_then(|tile| Some((tile, self.sources.get(tile)?)));
        match locked {
            Some((tile, source)) => Shows {
                tile: Some(tile),
                dir: Some(source.dir.clone()),
                hidden: source.hidden,
                picked: source.picked.clone(),
                around: source.around.clone(),
            },
            None => Shows {
                tile: None,
                dir: self.active_dir.clone(),
                hidden: self.active_hidden,
                picked: self.picked.clone(),
                around: self.around.clone(),
            },
        }
    }

    /// The start of the file at `path`, as far as it was read. It is
    /// kept for as long as a Preview pane asks for it in every frame (two
    /// of them may show two files), and a while after, among the
    /// [`KEPT_PREVIEWS`] shown last.
    pub fn preview_of(&mut self, path: &Path) -> Shown {
        self.previewed.insert(path.to_owned());
        if let Some(shown) = self.previews.get(path) {
            return shown.clone();
        }
        self.previews.insert(path.to_owned(), Shown::Reading);
        self.read_preview(path);
        Shown::Reading
    }

    /// The page of the file at `path` that its preview shows, or is
    /// about to: counted from 0.
    pub fn page(&self, path: &Path) -> usize {
        self.pages.get(path).copied().unwrap_or(0)
    }

    /// Reads the files at `paths` for a preview before a pane shows them:
    /// the ones next to the file shown, which the cursor may move to.
    /// Ask in every frame, once what the pane shows is read: they are
    /// read in its turn, and let go of when they are not asked for.
    pub fn read_ahead(&mut self, paths: &[PathBuf]) {
        for path in paths {
            self.ahead.insert(path.clone());
            if !self.previews.contains_key(path) {
                self.previews.insert(path.clone(), Shown::Reading);
                self.read_preview(path);
            }
        }
    }

    /// Shows page `to` of the file at `path`, counted from 0, which has
    /// `of` pages. The page shown until now stays until the new one is
    /// read. Two panes that show the same file turn it once in a frame.
    pub fn turn_page(&mut self, path: &Path, to: usize, of: usize) {
        let to = to.min(of.saturating_sub(1));
        if to == self.page(path) || !self.turned.insert(path.to_owned()) {
            return;
        }
        self.pages.insert(path.to_owned(), to);
        if let Some(wanted) = self.previewing.remove(path) {
            wanted.store(false, Relaxed);
        }
        self.read_preview(path);
    }

    /// Reads the start of the file at `path` for a preview, on a thread,
    /// at the page it is at.
    fn read_preview(&mut self, path: &Path) {
        let wanted = Arc::new(AtomicBool::new(true));
        self.previewing.insert(path.to_owned(), wanted.clone());
        let page = self.page(path);
        let (tx, wake, path) = (self.folders.tx.clone(), self.wake.clone(), path.to_owned());
        diagnostics::count_background();
        std::thread::spawn(move || {
            // A picture waits for its turn to be decoded, and is left
            // alone when no pane shows it any more by then.
            let mut slot = None;
            let read = preview::read_keeping(&path, page, CLOSER_PIXELS, &mut || {
                slot = Some(Slot::take());
                wanted.load(Relaxed)
            });
            drop(slot);
            diagnostics::count_read();
            if let Some(read) = read.transpose() {
                let (read, sharp) = match read {
                    Ok((preview, sharp)) => (Ok(preview), sharp),
                    Err(e) => (Err(e), None),
                };
                let _ = tx.send(Arrived::Preview(path, read, sharp));
                wake.call();
            }
        });
    }

    /// Lets go of what was read of the file at `path` for a preview: it
    /// is read again when a pane asks for it.
    fn forget_preview(&mut self, path: &Path) {
        self.previews.remove(path);
        self.sharp.remove(path);
        if let Some(wanted) = self.previewing.remove(path) {
            wanted.store(false, Relaxed);
        }
        self.closer.retain(|(of, _), closer| {
            if let (true, Closer::Reading(wanted)) = (of == path, closer) {
                wanted.store(false, Relaxed);
            }
            of != path
        });
    }

    /// The picture at `path` with all its pixels, for a pane that is
    /// zoomed into it, once it was read: until then the pane shows the
    /// small one. It is kept for as long as a pane asks for it in every
    /// frame. `page` is the page of a document that it is, counted from
    /// 0, and `side` the longest side the graphics card takes.
    pub fn closer_look(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        page: usize,
        side: usize,
    ) -> Option<Sharp> {
        let key = (path.to_owned(), page);
        self.closer_asked.insert(key.clone());
        match self.closer.get_mut(&key) {
            Some(Closer::Ready(sharp)) => return Some(sharp.clone()),
            Some(Closer::Reading(_) | Closer::Failed) => return None,
            Some(closer @ Closer::Arrived(_)) => {
                let Closer::Arrived((size, parts)) = std::mem::replace(closer, Closer::Failed)
                else {
                    unreachable!("it arrived")
                };
                // Each pixel is shown as it is when it is larger than
                // one of the screen, not blurred into the next; and where
                // several of them share one of the screen, all of them
                // count, not one picked from among them.
                let options = egui::TextureOptions {
                    magnification: egui::TextureFilter::Nearest,
                    mipmap_mode: Some(egui::TextureFilter::Linear),
                    ..egui::TextureOptions::LINEAR
                };
                let parts = parts.into_iter().map(|(part, image)| {
                    (part, ctx.load_texture("preview, closer", image, options))
                });
                let sharp = Sharp {
                    size,
                    parts: Arc::new(parts.collect()),
                };
                *closer = Closer::Ready(sharp.clone());
                return Some(sharp);
            }
            None => {}
        }
        let wanted = Arc::new(AtomicBool::new(true));
        (self.closer).insert(key.clone(), Closer::Reading(wanted.clone()));
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        // The pixels the preview was decoded with, where they are kept:
        // then they only have to be cut into parts.
        let sharp = self.sharp.get(path).filter(|_| page == 0).cloned();
        diagnostics::count_background();
        std::thread::spawn(move || {
            // Only a decoding waits for its turn.
            let slot = sharp.is_none().then(Slot::take);
            if !wanted.load(Relaxed) {
                return;
            }
            let read = match sharp {
                Some(sharp) => Ok(sharp),
                None => preview::picture(&key.0, page, CLOSER_PIXELS),
            };
            drop(slot);
            diagnostics::count_read();
            let read = read.map(|picture| parts(&picture, side));
            let _ = tx.send(Arrived::Closer(key, read));
            wake.call();
        });
        None
    }

    /// Whether the picture at `path` is kept with all its pixels, or is
    /// being read so.
    pub fn looks_closer(&self, path: &Path, page: usize) -> bool {
        matches!(
            self.closer.get(&(path.to_owned(), page)),
            Some(Closer::Reading(_) | Closer::Arrived(_) | Closer::Ready(_))
        )
    }

    /// Opens the file at `path`: with the program the user's table has
    /// for its kind (`kinds`), or else with the one the system has for
    /// it. A file in an archive is unpacked first, in the background,
    /// and watched: see [`AppState::note_unpacked`].
    pub fn open(&mut self, path: PathBuf) {
        self.open_or_run(path, false);
    }

    /// Opens the file at `path` to change its text, in the text editor
    /// whatever kind of file it is (`open::to_edit`).
    pub fn edit(&mut self, path: PathBuf) {
        self.open_how(path, false, true);
    }

    /// Opens `path` as [`AppState::open`] does, or, when `run` is asked
    /// and it is a program on the disk, has it run in a Terminal pane.
    /// The file is read for that on a thread, as it may be on a slow disk.
    pub fn open_or_run(&mut self, path: PathBuf, run: bool) {
        self.open_how(path, run, false);
    }

    fn open_how(&mut self, path: PathBuf, run: bool, edit: bool) {
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        let (openers, desktop) = (self.kinds.opener_table(), self.desktop.clone());
        // One that was changed and not put back is opened as it is now.
        let changed = (self.unpacked.iter())
            .find(|u| u.from == path && u.unsaved())
            .map(|u| u.temp.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let local = !remote::is_inside(&path) && !ffss_core::archive::is_inside(&path);
            if run && local && ffss_core::run::on_enter(&path) {
                let _ = tx.send(Arrived::Run(path));
                wake.call();
                return;
            }
            let open = |file: &Path| match edit {
                true => ffss_core::open::to_edit(file, &desktop.catalog()),
                false => open_as_asked(file, &openers, &desktop),
            };
            // A file on a server or in an archive is fetched first.
            let fetched = match remote::is_inside(&path) {
                _ if changed.is_some() => changed.map(Ok),
                true => Some(remote::fetch(&path)),
                false => {
                    (ffss_core::archive::is_inside(&path)).then(|| ffss_core::archive::fetch(&path))
                }
            };
            let opened = match fetched {
                None => open(&path).map(|()| None),
                Some(fetched) => fetched.and_then(|temp| {
                    open(&temp)?;
                    Ok(Some(Unpacked::new(temp, path)))
                }),
            };
            let _ = tx.send(Arrived::Opened(opened));
            wake.call();
        });
    }

    /// Watches a file that was unpacked out of an archive for what the
    /// program it was opened with does to it.
    fn watch_unpacked(&mut self, unpacked: Unpacked) {
        // The program may write the file anew under its name, so its
        // folder is what is watched.
        if let Some(dir) = unpacked.temp.parent() {
            self.folders.watch(dir, &self.wake);
        }
        // Opened once more as it is: what is known of it stays.
        if self.unpacked.iter().any(|u| u.temp == unpacked.temp) {
            return;
        }
        self.unpacked
            .retain(|u| u.from != unpacked.from || u.unsaved());
        self.unpacked.push(unpacked);
    }

    /// Something changed at `path`. If that is a file of an archive that
    /// another program has open, and the program saved it, asks whether
    /// the changed file is to be put into the archive.
    fn note_unpacked(&mut self, path: &Path) {
        let Some(at) = (self.unpacked.iter()).position(|u| u.temp == path) else {
            return;
        };
        let now = Unpacked::last_changed(path);
        // Gone for a moment while it is written anew, or only read.
        if now.is_none() || now == self.unpacked[at].seen {
            return;
        }
        self.unpacked[at].seen = now;
        self.unpacked[at].changed = true;
        let unpacked = self.unpacked[at].clone();
        // An archive that can only be read cannot take it back.
        let from = unpacked.from.clone();
        if let Some(why) = soon(move || ffss_core::archive::read_only(&from)).flatten() {
            return self.error(format!(
                "{} was changed, but {why}. The changed file is at {}",
                crate::panes::folder_name(&unpacked.from),
                unpacked.temp.display()
            ));
        }
        // Once, and after what is being asked now.
        let same = |dialog: &Dialog| matches!(dialog, Dialog::PutBack { temp, .. } if *temp == unpacked.temp);
        if self.dialog.iter().chain(&self.asks).any(same) {
            return;
        }
        let ask = Dialog::PutBack {
            temp: unpacked.temp,
            to: unpacked.from,
        };
        match self.dialog {
            Some(_) => self.asks.push_back(ask),
            None => self.dialog = Some(ask),
        }
    }

    /// The files of archives and servers that were changed on this
    /// computer and not put back, by where they came from: they are
    /// taken away when ffss closes.
    pub fn unsaved(&self) -> Vec<PathBuf> {
        (self.unpacked.iter().filter(|u| u.unsaved()))
            .map(|u| u.from.clone())
            .collect()
    }

    /// Whether the window may close now. Where that would cut off a task
    /// or lose a change, the user is asked first.
    pub fn close_asked(&mut self) -> bool {
        if self.may_close || (self.running() == 0 && self.unsaved().is_empty()) {
            return true;
        }
        if self.dialog != Some(Dialog::Leave) {
            // What was being asked is asked again after this.
            if let Some(before) = self.dialog.replace(Dialog::Leave) {
                self.asks.push_front(before);
            }
        }
        false
    }

    /// Asks every task to stop, for ffss to close once they are over: a
    /// file that is half copied is then taken away.
    pub fn leave(&mut self) {
        self.leaving = true;
        self.bound_for = None;
        let ids: Vec<u64> = (self.tasks.iter())
            .filter(|t| t.outcome.is_none())
            .map(|t| t.id)
            .collect();
        // Those that wait go first, so that none starts for one that ends.
        let (waiting, running): (Vec<u64>, Vec<u64>) =
            (ids.into_iter()).partition(|id| self.tasks.iter().any(|t| t.id == *id && t.waiting));
        for id in waiting.into_iter().chain(running) {
            self.stop_task(id);
        }
        // Stays in sight until the last is over.
        self.dialog = (self.running() > 0).then_some(Dialog::Leave);
    }

    /// Whether ffss is to close now, as the user said it should once the
    /// tasks are over.
    pub fn leaves_now(&mut self) -> bool {
        self.may_close |= self.leaving && self.running() == 0;
        self.may_close
    }

    /// Writes the history for the next run before ffss ends, when the
    /// user has it kept.
    pub fn save_history_now(&self) {
        if self.keep_history {
            journal::save(&self.history, journal::turn());
        }
    }

    /// Notes the folder the Files pane shows among the recent ones. Call
    /// once a frame, after the panes are drawn.
    pub fn note_recent(&mut self) {
        let Some(dir) = &self.active_dir else { return };
        if self.recent.first() == Some(dir) {
            return;
        }
        let dir = dir.clone();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.visits.visit(&dir, now);
        self.recent.retain(|d| *d != dir);
        self.recent.insert(0, dir);
        self.recent.truncate(RECENT_KEPT);
    }

    /// Keeps `dir` among the bookmarks, or takes it out when it is one.
    pub fn toggle_bookmark(&mut self, dir: &Path) {
        let name = crate::panes::folder_name(dir);
        match self.bookmarks.iter().position(|b| b == dir) {
            Some(at) => {
                self.bookmarks.remove(at);
                self.info(format!("{name} is not among the bookmarks any more"));
            }
            None => {
                self.bookmarks.push(dir.to_owned());
                self.info(format!(
                    "{name} is a bookmark now, listed at the top of Places"
                ));
            }
        }
    }

    /// Undoes the last change to files that can be undone. Again, it
    /// undoes the one before that, and so on to the first of this run.
    pub fn undo(&mut self) {
        let above = (self.history.to_undo()).and_then(|step| self.history.steps()[step].parent);
        match above {
            Some(above) => self.go_to_step(above),
            None => self.info("Nothing to undo"),
        }
    }

    /// Does again the change that was undone last. After a new change
    /// there is nothing to do again: what was undone before it stays in
    /// the history, on a branch of its own.
    pub fn redo(&mut self) {
        match self.history.to_redo() {
            Some(step) => self.go_to_step(step),
            None => self.info("Nothing to redo"),
        }
    }

    /// Goes to the change made just before the one the files are at,
    /// whichever branch of the history it is on.
    pub fn history_earlier(&mut self) {
        match self.history.earlier() {
            Some(step) => self.go_to_step(step),
            None => self.info("This is the start: no change to files was made before"),
        }
    }

    /// Goes to the change made just after the one the files are at.
    pub fn history_later(&mut self) {
        match self.history.later() {
            Some(step) => self.go_to_step(step),
            None => self.info("No change to files was made after this one"),
        }
    }

    /// Asks in the background how much room the kept files take. With
    /// `limits`, what takes more than they allow is let go of once that
    /// is known.
    pub fn measure_kept(&mut self, limits: Option<Limits>) {
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let _ = tx.send(Arrived::Kept(kept::usage(), limits));
            wake.call();
        });
    }

    /// Lets go of kept files until those of each disk fit `limits`,
    /// the oldest first. The changes they were kept for stay in the
    /// history, as changes that cannot be undone any more.
    fn make_room(&mut self, limits: &Limits) {
        // A task keeps files that the history does not know of yet.
        if self.running() > 0 {
            return;
        }
        let (free, gave_up) = self.history.make_room(&self.kept, limits);
        if free.is_empty() {
            return;
        }
        for usage in &mut self.kept {
            for slot in &free {
                usage.bytes -= usage.slots.remove(slot).unwrap_or(0);
            }
        }
        diagnostics::count_background();
        std::thread::spawn(move || kept::free(&free));
        self.save_history();
        self.info(match gave_up {
            0 => "Freed kept files that no change needed any more".to_owned(),
            1 => "Freed the files kept for 1 change: it cannot be undone any more".to_owned(),
            n => format!("Freed the files kept for {n} changes: they cannot be undone any more"),
        });
    }

    /// Writes the history for the next run, in the background, when
    /// the user has it kept.
    fn save_history(&mut self) {
        if !self.keep_history {
            return;
        }
        let (history, turn) = (self.history.clone(), journal::turn());
        diagnostics::count_background();
        std::thread::spawn(move || journal::save(&history, turn));
    }

    /// Reads the history that the last run kept, in the background.
    pub fn load_history(&mut self) {
        let (tx, wake, days) = (
            self.folders.tx.clone(),
            self.wake.clone(),
            self.history_days,
        );
        diagnostics::count_background();
        std::thread::spawn(move || {
            let _ = tx.send(Arrived::History(journal::load(days)));
            wake.call();
        });
    }

    /// Takes on the history of the last run, unless files were changed
    /// before it was read: then that of this run counts.
    fn take_history(&mut self, history: Option<History>) {
        let Some(history) = history else {
            return;
        };
        let changes = history.steps().len() - 1;
        if changes == 0 || self.history.steps().len() > 1 || self.moving.is_some() {
            return;
        }
        self.history = history;
        self.history_picked = None;
        self.info(match changes {
            1 => "The history of last time is here: 1 change to go back to".to_owned(),
            n => format!("The history of last time is here: {n} changes to go back to"),
        });
        self.save_history();
        self.measure_kept(Some(self.kept_limits));
    }

    /// Keeps the history when ffss closes from now on, or stops
    /// keeping it: then the next run starts with none.
    pub fn set_keep_history(&mut self, keep: bool, days: Option<u32>) {
        let changed = keep != self.keep_history;
        self.history_days = days;
        if !changed {
            return;
        }
        self.keep_history = keep;
        if keep {
            self.save_history();
        } else {
            let turn = journal::turn();
            diagnostics::count_background();
            std::thread::spawn(move || journal::forget(turn));
        }
        self.info(match keep {
            true => "The history is kept when ffss closes, and is here the next time",
            false => "The history starts empty the next time ffss starts",
        });
    }

    /// Sets how much room the kept files of a disk may take, and lets
    /// go of what is over it now.
    pub fn set_kept_limits(&mut self, limits: Limits) {
        self.kept_limits = limits;
        self.measure_kept(Some(limits));
    }

    /// Lets go of all kept files now.
    pub fn free_kept(&mut self) {
        if self.running() > 0 {
            return self.info("Wait until the tasks are over: they may still need the kept files");
        }
        if !kept::any() {
            return self.info("No files are kept");
        }
        let nothing = Limits {
            gigabytes: Some(0),
            percent: None,
        };
        self.measure_kept(Some(nothing));
    }

    /// Undoes and does again what lies between the step the files are
    /// at and the step `to`, one task after the other.
    /// Goes to the change `to` of the history, as picked in the History
    /// pane.
    pub fn history_go(&mut self, to: usize) {
        if to < self.history.steps().len() {
            self.go_to_step(to);
        }
    }

    fn go_to_step(&mut self, to: usize) {
        if self.moving.is_some() {
            return self.info("Wait until the change that is being undone or done again is over");
        }
        self.bound_for = Some(to);
        if !self.step_on() {
            let at = self.history.at();
            self.info(match at {
                0 => "At the start, before any change to files".to_owned(),
                _ => format!("After: {}", self.history.steps()[at].title),
            });
        }
    }

    /// Starts the next task on the way through the history, if one is
    /// left, and says whether it did.
    fn step_on(&mut self) -> bool {
        let Some(to) = self.bound_for else {
            return false;
        };
        match self.history.toward(to) {
            Next::Run(next) => {
                self.moving = Some((self.next_task, next.step, next.way));
                self.start(next.job);
                true
            }
            Next::There => {
                self.bound_for = None;
                false
            }
            Next::Stuck(step) => {
                self.bound_for = None;
                self.error(format!(
                    "\"{}\" was undone and cannot be done again",
                    self.history.steps()[step].title
                ));
                true
            }
        }
    }

    /// Signs in to `server` with what the user said, in the background.
    /// The folders of it that show are read once it is signed in to.
    pub fn sign_in(&mut self, server: Server, answers: Answers) {
        self.signing_in.insert(server.clone());
        self.info(format!("Signing in to {}…", server.host));
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let went = remote::connect(&server, &answers);
            let _ = tx.send(Arrived::SignedIn(server, answers, went));
            wake.call();
        });
    }

    /// Reads what is known about `path` in the background, for the
    /// Properties that are open.
    pub fn properties(&mut self, path: PathBuf) {
        self.dialog = Some(Dialog::Properties {
            path: path.clone(),
            info: None,
            mode: 0,
            edits: Default::default(),
        });
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let info = ffss_core::info::of(&path);
            let _ = tx.send(Arrived::Info(path, info));
            wake.call();
        });
    }

    /// Changes the stars of `paths` as `rate` says, as a task that can
    /// be undone.
    pub fn rate(&mut self, paths: Vec<PathBuf>, rate: Rate) {
        let Some(first) = paths.first() else {
            return self.info("Nothing is selected to give stars to");
        };
        if let Err(why) = crate::tags::can_rate(first) {
            return self.info(why);
        }
        self.start(match rate {
            Rate::To(grade) => Job::Rate(paths.into_iter().map(|path| (path, grade)).collect()),
            Rate::More => Job::RateBy { paths, more: true },
            Rate::Less => Job::RateBy { paths, more: false },
        });
    }

    /// Keeps `pattern` among those Select by pattern offers next time,
    /// as the first of them.
    pub fn note_pattern(&mut self, pattern: &str) {
        let pattern = pattern.trim();
        self.patterns.retain(|p| p != pattern);
        self.patterns.insert(0, pattern.to_owned());
        self.patterns.truncate(PATTERNS_KEPT);
    }

    /// Opens `path` with `program`, which is then offered first.
    pub fn open_with(&mut self, path: &Path, program: String, always: bool) {
        // A program of this machine cannot reach a file on a server.
        if remote::is_inside(path) {
            return self.error("Copy it to this computer first to open it with another program.");
        }
        if let Err(e) = ffss_core::open::with_program(&program, path) {
            return self.error(e);
        }
        let program = program.trim().to_owned();
        if always {
            self.kinds.always_open(path, &program);
        }
        self.programs.retain(|p| *p != program);
        self.programs.insert(0, program);
        self.programs.truncate(PROGRAMS_KEPT);
    }

    /// Lists `job` as a task, and starts it on a thread of its own. A
    /// copy or a move waits for the ones before it to end, when copies
    /// are done one at a time (`queue`).
    pub fn start(&mut self, job: Job) {
        self.start_as(job, false);
    }

    /// As [`AppState::start`], done as the administrator of the
    /// machine: the system asks for the password first.
    pub fn start_as_admin(&mut self, job: Job) {
        self.start_as(job, true);
    }

    /// As [`AppState::start`], but the task is paused from the start
    /// and does nothing until it is resumed. A test needs this: a copy
    /// paused just after it started may be over before the pause, on a
    /// machine that was busy with something else in between.
    #[doc(hidden)]
    pub fn start_paused(&mut self, job: Job) {
        let progress = Progress::default();
        progress.pause.store(true, Relaxed);
        self.list_task(job, false, progress, None, None);
    }

    fn start_as(&mut self, job: Job, admin: bool) {
        self.list_task(job, admin, Progress::default(), None, None);
    }

    /// Lists `job` as a task and starts it. `queue` says whether it
    /// waits for the copies before it, where the one who asks says so
    /// and not the setting; `batch` names the copy to several folders
    /// that it is one folder of.
    fn list_task(
        &mut self,
        job: Job,
        admin: bool,
        progress: Progress,
        queue: Option<bool>,
        batch: Option<u64>,
    ) -> u64 {
        let id = self.next_task;
        self.next_task += 1;
        let mut task = Task {
            id,
            job,
            progress: Arc::new(progress),
            outcome: None,
            admin,
            again: None,
            waiting: false,
            batch,
            launched: None,
        };
        task.waiting = queue.unwrap_or(self.queue) && task.copies() && self.copying();
        let waits = task.waiting;
        self.tasks.push(task);
        if !waits {
            self.launch(id);
        }
        id
    }

    /// Whether a copy or a move runs.
    fn copying(&self) -> bool {
        self.tasks.iter().any(|t| t.copies() && t.runs())
    }

    /// Starts the task `id`, which is listed, on a thread of its own.
    fn launch(&mut self, id: u64) {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        task.waiting = false;
        task.launched = Some(Instant::now());
        let (job, progress, admin) = (task.job.clone(), task.progress.clone(), task.admin);
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let outcome = ended(|| match admin {
                true => ffss_core::admin::run(&job, &progress),
                false => ops::run(&job, &progress),
            });
            // What the system refused this user can be tried as the
            // administrator; what it refused the administrator cannot.
            let again = match admin {
                true => None,
                false => ffss_core::admin::again(&job, &outcome),
            };
            let _ = tx.send(Arrived::Done(id, outcome, again));
            wake.call();
        });
    }

    /// Asks each of `devices` for its room and whether it can be
    /// ejected, in the background, unless the last asking is still on
    /// its way: a disk on a network that does not answer takes long.
    fn ask_disks(&mut self, devices: Places) {
        if std::mem::replace(&mut self.disks_asking, true) {
            return;
        }
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let disks = (devices.iter())
                .map(|place| (place.path.clone(), ffss_core::disks::of(&place.path)))
                .collect();
            let _ = tx.send(Arrived::Rooms(disks));
            wake.call();
        });
    }

    /// What is known about the disk of the place at `path`: its room,
    /// and whether it can be ejected. Asked after the places are found.
    pub fn disk(&self, path: &Path) -> Disk {
        self.disks.get(path).copied().unwrap_or_default()
    }

    /// What is in the trash, as far as it was read: None while it is
    /// read for the first time. It is read again every few seconds
    /// while it is asked for, since other programs use the trash too.
    pub fn trash(&mut self) -> Option<Trashed> {
        let stale = (self.trashed.as_ref()).is_none_or(|(at, _)| at.elapsed() >= PLACES_FOR);
        if stale && !self.trash_reading {
            self.trash_reading = true;
            let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
            diagnostics::count_background();
            std::thread::spawn(move || {
                let _ = tx.send(Arrived::Trashed(ffss_core::trashed::list()));
                wake.call();
            });
        }
        self.trashed.as_ref().map(|(_, read)| read.clone())
    }

    /// The room of the disk that the folder of the Files pane is on, as
    /// it was asked last. It is asked again every few seconds, and when
    /// another folder shows. None while it is not known, and for a
    /// folder on a server.
    pub fn room(&mut self) -> Option<Space> {
        // Of an archive, the disk the archive is on.
        let dir = match &self.active_archive {
            Some(within) => within.file.clone(),
            None => self.active_dir.clone()?,
        };
        if remote::is_inside(&dir) {
            return None;
        }
        let known = self.room.as_ref().filter(|(of, ..)| *of == dir);
        let stale = known.is_none_or(|(_, at, _)| at.elapsed() >= PLACES_FOR);
        let space = known.and_then(|(_, _, space)| *space);
        if stale && !self.room_asking {
            self.room_asking = true;
            let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
            diagnostics::count_background();
            std::thread::spawn(move || {
                let space = ffss_core::disks::space(&dir);
                let _ = tx.send(Arrived::Room(dir, space));
                wake.call();
            });
        }
        space
    }

    /// Starts the copy that waited longest, when no other runs.
    fn start_next(&mut self) {
        if self.copying() {
            return;
        }
        if let Some(next) = self.tasks.iter().find(|t| t.waiting).map(|t| t.id) {
            self.launch(next);
        }
    }

    /// Starts the task `id` now, though it waits for the copies before
    /// it.
    pub fn start_task(&mut self, id: u64) {
        if self.tasks.iter().any(|t| t.id == id && t.waiting) {
            self.launch(id);
        }
    }

    /// Makes the task `id` wait where it is, or lets it go on.
    pub fn pause_task(&mut self, id: u64) {
        if let Some(task) = self.tasks.iter().find(|t| t.id == id && t.runs()) {
            task.progress.pause.fetch_xor(true, Relaxed);
        }
    }

    /// Makes every running task wait where it is; or, when all of them
    /// wait already, lets them go on.
    pub fn pause_tasks(&mut self) {
        let running = || self.tasks.iter().filter(|t| t.runs());
        if running().next().is_none() {
            return self.info("No task is running");
        }
        let pause = running().any(|t| !t.paused());
        let n = running().count();
        for task in running() {
            task.progress.pause.store(pause, Relaxed);
        }
        self.info(match (pause, n) {
            (true, 1) => "The task waits. Pause again to let it go on".to_owned(),
            (true, n) => format!("{n} tasks wait. Pause again to let them go on"),
            (false, 1) => "The task goes on".to_owned(),
            (false, n) => format!("{n} tasks go on"),
        });
    }

    /// Whether a copy waits for the copies before it: on, or off again.
    /// Turned off, what waits is started.
    pub fn toggle_queue(&mut self) {
        self.queue = !self.queue;
        if !self.queue {
            let waiting: Vec<u64> = (self.tasks.iter().filter(|t| t.waiting))
                .map(|t| t.id)
                .collect();
            waiting.into_iter().for_each(|id| self.launch(id));
        }
        self.info(match self.queue {
            true => "Copies and moves are done one at a time: each waits for those before it",
            false => "Copies and moves start at once, beside those that run",
        });
    }

    /// Whether copies are read again and held against their files: on,
    /// or off again.
    pub fn toggle_keep_terminal_text(&mut self) {
        self.keep_terminal_text = !self.keep_terminal_text;
        self.info(match self.keep_terminal_text {
            true => "What the terminals show is kept when ffss closes, and shown again",
            false => "What the terminals show is not kept when ffss closes",
        });
    }

    /// Whether Terminal panes close when their command ends well: on, or
    /// off again. A pane ticked or unticked by itself keeps its own.
    pub fn toggle_close_done_terminals(&mut self) {
        self.close_done_terminals = !self.close_done_terminals;
        self.info(match self.close_done_terminals {
            true => "A terminal closes when its command ends with no error",
            false => "A terminal stays open when its command ends",
        });
    }

    pub fn toggle_verify(&mut self) {
        self.verify = !self.verify;
        self.info(match self.verify {
            true => {
                "Copies are read again from the disk and compared with their files. \
                 That takes about as long again as the copy"
            }
            false => "Copies are not read again",
        });
    }

    /// How a copy or a move is done that does `clash` to the names that
    /// are there, as the user has set copies to be done.
    pub fn how(&self, clash: Clash) -> How {
        How {
            verify: self.verify,
            ..clash.into()
        }
    }

    /// The search for the other names of the file at `path`, started in
    /// the background when it is not running yet. A menu asks for it in
    /// every frame it is open, in frame `frame`.
    /// Keeps a table of the names under `root` from now on, read in the
    /// background, and in a file between runs: the next start has the
    /// names before the disk was read.
    pub fn keep_names(&mut self, root: &Path) {
        self.names.kept = true;
        self.read_names_of(root);
    }

    /// As [`AppState::keep_names`], without the file.
    pub fn read_names_of(&mut self, root: &Path) {
        self.names.on = true;
        self.names.home.get_or_insert_with(|| root.to_owned());
        self.read_names(root);
        if self.names.all {
            self.read_names_of_all_disks();
        }
    }

    /// Reads the names of every disk of this machine, for a search that
    /// looks through all of them. Once asked for, they are read again
    /// with the home folder when files change. What is on another
    /// machine is left out: reading all of it can take hours.
    pub fn read_names_of_all_disks(&mut self) {
        if !self.names.on || self.names.wide {
            return;
        }
        self.names.wide = true;
        self.list_disks();
    }

    /// Lists the disks of this machine again, once all of them are read,
    /// unless they were listed a moment ago: a disk that was put in
    /// since is read, and the table of one that was taken out is let go
    /// of. Asked each time the places are looked for, and when the
    /// sizes of a folder are not known.
    pub fn look_for_disks(&mut self) {
        let lately = (self.names.listed_at).is_some_and(|at| at.elapsed() < PLACES_FOR);
        if !lately {
            self.list_disks();
        }
    }

    /// Lists the disks of this machine, in the background.
    fn list_disks(&mut self) {
        if !self.names.on || !self.names.wide || self.names.listing {
            return;
        }
        self.names.listing = true;
        self.names.listed_at = Some(Instant::now());
        // A disk that does not answer must not stop the window.
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        let named = self.names.disks.clone();
        diagnostics::count_background();
        std::thread::spawn(move || {
            let disks = named.unwrap_or_else(places::local_disks);
            let _ = tx.send(Arrived::Disks(disks));
            wake.call();
        });
    }

    /// Takes in the disks as they were just listed: reads those that are
    /// new, and lets go of the tables of those that are not there any
    /// more.
    fn disks_listed(&mut self, roots: Vec<PathBuf>) {
        self.names.listing = false;
        let gone: Vec<PathBuf> = (self.names.listed.iter().flatten())
            .filter(|root| !roots.contains(root) && self.names.home.as_ref() != Some(*root))
            .cloned()
            .collect();
        for root in &gone {
            self.forget_names(root);
        }
        for root in &roots {
            let known = self.names.tables.iter().any(|t| t.root() == root);
            if !known && !self.names.reading.contains_key(root) {
                self.read_names(root);
            }
        }
        self.names.listed = Some(roots);
    }

    /// Lets go of the table of `root`, a disk that is not there any more,
    /// and of what follows it.
    fn forget_names(&mut self, root: &Path) {
        let before = self.names.tables.len();
        self.names.tables.retain(|table| table.root() != root);
        if self.names.tables.len() != before {
            self.names.stamp += 1;
        }
        if let Some(building) = self.names.reading.remove(root) {
            building.stop.store(true, Relaxed);
        }
        self.names.again.remove(root);
        self.names.follows.remove(root);
        self.names.caught_up.remove(root);
    }

    /// Whether `root` is a disk that was listed once and is not any
    /// more: what was read of it is not kept.
    fn taken_out(&self, root: &Path) -> bool {
        self.names.home.as_deref() != Some(root)
            && (self.names.listed.as_ref()).is_some_and(|listed| !listed.iter().any(|r| r == root))
    }

    /// Reads the names under every root again: the user asked.
    pub fn read_names_again(&mut self) {
        // A disk may have been put in or taken out since they were
        // listed.
        self.list_disks();
        let roots: HashSet<PathBuf> = (self.names.tables.iter())
            .map(|table| table.root().to_owned())
            .chain(self.names.reading.keys().cloned())
            .collect();
        for root in roots {
            self.read_names(&root);
        }
    }

    /// Reads the names again under the roots whose table does not see
    /// every change by itself: files changed.
    fn read_names_not_followed(&mut self) {
        let sure = |root: &Path| (self.names.follows.get(root)).is_some_and(|follow| follow.sure());
        let roots: HashSet<PathBuf> = (self.names.tables.iter())
            .map(|table| table.root().to_owned())
            .chain(self.names.reading.keys().cloned())
            .filter(|root| !sure(root))
            .collect();
        for root in roots {
            self.read_names(&root);
        }
    }

    /// Keeps `table`, which was just read, in step with the disk from
    /// now on, in the place of what followed the table before it.
    fn follow_names(&mut self, root: PathBuf, table: Arc<Index>, begun: ffss_core::index::Begun) {
        let old = self.names.follows.remove(&root);
        let (tx, wake, of) = (self.folders.tx.clone(), self.wake.clone(), root.clone());
        diagnostics::count_background();
        let follow = begun.follow(table, old, move |said| {
            let _ = tx.send(Arrived::NamesSaid(of.clone(), said));
            wake.call();
        });
        self.names.follows.insert(root, follow);
    }

    /// Takes in what the thread that follows the table of `root` said.
    fn names_said(&mut self, root: PathBuf, said: ffss_core::index::Said) {
        use ffss_core::index::Said;
        match said {
            // What was worked out from the tables is worked out again.
            Said::Changed => self.names.stamp += 1,
            Said::Stale => {
                let lately = (self.names.caught_up.get(&root))
                    .is_some_and(|at| at.elapsed() < CATCH_UP_PAUSE);
                if !lately {
                    self.names.caught_up.insert(root.clone(), Instant::now());
                    self.read_names(&root);
                }
            }
            Said::Partly => {
                if !std::mem::replace(&mut self.names.said_partly, true) {
                    self.info(format!(
                        "Not every folder under {} is watched for changes: the system lets only so \
                         many be watched. A new file in the others is found some seconds later. \
                         A higher fs.inotify.max_user_watches lets all be watched",
                        root.display()
                    ));
                }
            }
        }
    }

    fn read_names(&mut self, root: &Path) {
        if !self.names.on {
            return;
        }
        // What is being read may be from before the change.
        if self.names.reading.contains_key(root) {
            self.names.again.insert(root.to_owned());
            return;
        }
        let building = Arc::new(ffss_core::index::Building::default());
        (self.names.reading).insert(root.to_owned(), building.clone());
        let first = !self.names.tables.iter().any(|table| table.root() == root);
        let file = match self.names.kept {
            true => ffss_core::index::kept_at(root),
            false => None,
        };
        let wait = (self.names.last.get(root))
            .map(|at| NAMES_PAUSE.saturating_sub(at.elapsed()))
            .unwrap_or_default();
        let (tx, wake, root) = (self.folders.tx.clone(), self.wake.clone(), root.to_owned());
        diagnostics::count_background();
        std::thread::spawn(move || {
            // The table of the run before is there at once.
            if first
                && let Some(file) = &file
                && let Ok(table) = Index::load(file)
                && table.root() == root
            {
                let _ = tx.send(Arrived::Names {
                    root: root.clone(),
                    table: Ok(Arc::new(table)),
                    fresh: false,
                    begun: None,
                });
                wake.call();
            }
            std::thread::sleep(wait);
            // Asked before the disk is read: what changes while it is
            // read is not missed.
            let begun = ffss_core::index::Follow::begin(&root);
            let table = Index::build(&root, &building)
                .map(Arc::new)
                .map_err(|e| e.to_string());
            let _ = tx.send(Arrived::Names {
                root,
                table: table.clone(),
                fresh: true,
                begun: Some(begun),
            });
            wake.call();
            if let (Ok(table), Some(file)) = (table, file) {
                if let Some(dir) = file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = table.save(&file);
            }
        });
    }

    pub fn other_names(&mut self, path: &Path, frame: u64) -> Arc<hardlinks::Search> {
        if let Some(names) = &mut self.other_names
            && names.path == path
        {
            names.seen = frame;
            return names.search.clone();
        }
        self.forget_other_names();
        let search = Arc::new(hardlinks::Search::default());
        self.other_names = Some(OtherNames {
            path: path.to_owned(),
            search: search.clone(),
            seen: frame,
        });
        // The names the table has are there at once: each is asked
        // whether it still is one, and the disk is looked through only
        // for those the table does not have.
        let known = (self.names.of(path))
            .and_then(|table| table.other_names(path))
            .map(|(names, _)| names)
            .unwrap_or_default();
        let (path, found, wake) = (path.to_owned(), search.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            hardlinks::find_knowing(&path, &found, &known);
            wake.call();
        });
        search
    }

    /// Has what the desktop offers for `files` looked up, for the menu
    /// that is open on them in the frame `frame`. It is in
    /// [`AppState::offered`] once it is found.
    pub fn offers(&mut self, files: Vec<PathBuf>, frame: u64) {
        if let Some(offered) = &mut self.offered
            && offered.files == files
        {
            offered.seen = frame;
            return;
        }
        let found = Arc::new(std::sync::OnceLock::new());
        let (desktop, wake) = (self.desktop.clone(), self.wake.clone());
        let (into, of) = (found.clone(), files.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let _ = into.set(desktop.offers(&of));
            wake.call();
        });
        let seen = frame;
        self.offered = Some(Offered { files, found, seen });
    }

    /// Forgets what the desktop offers when no menu asked for it in the
    /// frame before `frame`: the next menu asks anew.
    pub fn end_offers(&mut self, frame: u64) {
        if self.offered.as_ref().is_some_and(|o| o.seen + 1 < frame) {
            self.offered = None;
        }
        // Only between two menus: a row that went from an open menu
        // would move the rows under it, and close a menu inside it.
        if self.offered.is_none() {
            self.actions_row = self.desktop.has_actions();
        }
    }

    /// Starts a program or an action of the desktop with `files`.
    pub fn start_with(&mut self, run: &ffss_core::offers::Run, files: &[PathBuf]) {
        if let Err(e) = run.start(files) {
            self.error(e);
        }
    }

    /// Stops the search for other names when no menu asked for it in the
    /// frame before `frame`.
    pub fn end_other_names(&mut self, frame: u64) {
        if self
            .other_names
            .as_ref()
            .is_some_and(|n| n.seen + 1 < frame)
        {
            self.forget_other_names();
        }
    }

    fn forget_other_names(&mut self) {
        if let Some(names) = self.other_names.take() {
            names.search.stop.store(true, Relaxed);
        }
    }

    /// Copies or moves `from` into `to`. The names that are there already
    /// are looked for first, in the background, and asked about.
    pub fn transfer(&mut self, from: Vec<PathBuf>, to: PathBuf, moving: bool) {
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        diagnostics::count_background();
        std::thread::spawn(move || {
            let clashes = ops::clashes(&from, &to);
            let sides = sides_of(&from, &to, &clashes);
            let _ = tx.send(Arrived::Checked(Checked {
                from,
                to,
                moving,
                clashes,
                sides,
                plan: None,
            }));
            wake.call();
        });
    }

    /// Opens the question `dialog`, or keeps it until the one that is
    /// open is answered: a copy into several folders may have one for
    /// each.
    fn ask(&mut self, dialog: Dialog) {
        match self.dialog {
            None => self.dialog = Some(dialog),
            Some(_) => self.asks.push_back(dialog),
        }
    }

    /// Copies what the Copy to dialogue was set to copy: each folder is
    /// a task of its own, started once the names that are there were
    /// looked for and, where the order says so, asked about. The tasks
    /// are held together as a batch, which is reported when all of them
    /// are over.
    pub fn copy_to(&mut self, order: crate::copyto::Order) {
        use crate::copyto::{Batch, Plan};
        self.copy_choices = Some(order.choices.clone());
        let id = self.next_batch;
        self.next_batch += 1;
        let plan = Plan {
            batch: id,
            deed: order.choices.deed,
            conflict: order.choices.conflict,
            one_by_one: order.choices.one_by_one,
            verify: order.choices.verify,
            move_to: match order.choices.deed {
                ffss_core::report::Deed::Move => order.to.last().cloned(),
                _ => None,
            },
            only: order.only.trim().to_owned(),
        };
        self.batches.push(Batch::new(id, &order));
        let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
        let disk_room = self.disk_room;
        diagnostics::count_background();
        // First what it needs of each disk, which goes through all of
        // it, then each folder on a thread of its own: a server may be
        // slow to answer.
        std::thread::spawn(move || {
            let from = order.from;
            // The names the filter takes: only those are asked about.
            let picked = ffss_core::only::picked(&from, &plan.only);
            let short = room_for(&from, &order.to, &plan, disk_room);
            for (to, short) in order.to.into_iter().zip(short) {
                let (tx, wake) = (tx.clone(), wake.clone());
                let (from, picked, plan) = (from.clone(), picked.clone(), plan.clone());
                std::thread::spawn(move || {
                    // A path that was typed may lead nowhere.
                    let there = match remote::is_folder(&to) {
                        Some(there) => there,
                        None => to.is_dir() || ffss_core::archive::is_folder(&to),
                    };
                    if !there {
                        let _ = tx.send(Arrived::NoFolder(plan.batch, to));
                        return wake.call();
                    }
                    let clashes = ops::clashes(&picked, &to);
                    let sides = sides_of(&picked, &to, &clashes);
                    let checked = Checked {
                        from,
                        moving: plan.moves(&to),
                        to,
                        clashes,
                        sides,
                        plan: Some(plan),
                    };
                    let _ = tx.send(match short {
                        Some(short) => Arrived::NoRoom(short, Box::new(checked)),
                        None => Arrived::Checked(checked),
                    });
                    wake.call();
                });
            }
        });
    }

    /// Starts a copy or a move whose names that are there were looked
    /// for, or asks about those names first.
    pub fn checked(&mut self, checked: Checked) {
        let Checked {
            from,
            to,
            moving,
            clashes,
            sides,
            plan,
        } = checked;
        // What the dialogue said happens to them, where it did not say
        // to ask.
        let set = plan.as_ref().and_then(|plan| plan.conflict.clash());
        if let Some(plan) = &plan {
            self.note_met(plan.batch, &to, &clashes, &sides);
        }
        match (plan, clashes.is_empty(), set) {
            (Some(plan), true, _) | (Some(plan), _, Some(_)) => {
                let how = How {
                    verify: plan.verify,
                    ..set.unwrap_or_default().into()
                };
                let job = plan.job(from, to, how);
                self.start_planned(job, &plan);
            }
            (None, true, _) => {
                let how = self.how(Clash::Skip);
                self.start(transfer_job(from, to, moving, how));
            }
            (plan, ..) => self.ask(Dialog::Clash {
                from,
                to,
                moving,
                each: clashes.iter().map(|_| Clash::Skip).collect(),
                names: clashes,
                sides,
                choosing: false,
                into: false,
                plan,
            }),
        }
    }

    /// Notes the names that are already in the folder `to` of a batch,
    /// for its report. What happens to each is noted when its task
    /// starts.
    fn note_met(&mut self, batch: u64, to: &Path, names: &[String], sides: &[Sides]) {
        let leg = (self.batches.iter_mut())
            .find(|b| b.id == batch)
            .and_then(|b| b.asked(to));
        if let Some(leg) = leg {
            leg.met = crate::copyto::met(names, sides, &How::default());
        }
    }

    /// Starts `job`, which is one folder of the batch that `plan` names.
    pub fn start_planned(&mut self, job: Job, plan: &crate::copyto::Plan) {
        use crate::copyto::Stage;
        let (to, how) = match &job {
            Job::Copy { to, how, .. } | Job::Move { to, how, .. } | Job::Link { to, how, .. } => {
                (to.clone(), how.clone())
            }
            _ => return self.start(job),
        };
        let leg = (self.batches.iter_mut())
            .find(|b| b.id == plan.batch)
            .and_then(|b| b.asked(&to));
        let Some(leg) = leg else {
            return self.start(job);
        };
        for met in &mut leg.met {
            met.chose = how.of(&met.name);
        }
        // The files are moved once the copies into the other folders
        // are there.
        if matches!(job, Job::Move { .. }) {
            leg.stage = Stage::Held(job);
            return self.report_batches();
        }
        let queue = Some(plan.one_by_one);
        let id = self.list_task(job, false, Progress::default(), queue, Some(plan.batch));
        if let Some(leg) = (self.batches.iter_mut())
            .find(|b| b.id == plan.batch)
            .and_then(|b| b.asked(&to))
        {
            leg.stage = Stage::Task(id);
        }
    }

    /// Starts the move of each batch whose copies are all there, and
    /// says of one whose copies are not that its files stay.
    fn release_moves(&mut self) {
        let mut go = Vec::new();
        for batch in &mut self.batches {
            if let Some(released) = batch.release() {
                go.push((batch.id, batch.choices.one_by_one, released));
            }
        }
        for (batch, one_by_one, released) in go {
            match released {
                Ok(job) => {
                    let to = match &job {
                        Job::Move { to, .. } => to.clone(),
                        _ => continue,
                    };
                    let queue = Some(one_by_one);
                    let id = self.list_task(job, false, Progress::default(), queue, Some(batch));
                    if let Some(leg) = (self.batches.iter_mut())
                        .find(|b| b.id == batch)
                        .and_then(|b| b.asked(&to))
                    {
                        leg.stage = crate::copyto::Stage::Task(id);
                    }
                }
                Err(job) => self.error(format!(
                    "Not done: {}. A copy before it did not do all it was asked, so the \
                     files stay where they are",
                    job.title()
                )),
            }
        }
    }

    /// Notes that the folder `to` of a batch is not copied to: the
    /// question about the names that are there was closed.
    pub fn leave_planned(&mut self, batch: u64, to: &Path) {
        let leg = (self.batches.iter_mut())
            .find(|b| b.id == batch)
            .and_then(|b| b.asked(to));
        if let Some(leg) = leg {
            leg.stage = crate::copyto::Stage::Over(None, 0, Duration::ZERO);
        }
        self.report_batches();
    }

    /// Notes how the task `id` of a batch ended. Without an outcome it
    /// was taken off the list before it started.
    fn leg_over(&mut self, id: u64, outcome: Option<Outcome>) {
        let Some(task) = self.tasks.iter().find(|t| t.id == id) else {
            return;
        };
        let bytes = task.progress.bytes.load(Relaxed);
        let took = task.launched.map_or(Duration::ZERO, |at| at.elapsed());
        let leg = (self.batches.iter_mut())
            .filter(|b| Some(b.id) == task.batch)
            .find_map(|b| b.of_task(id));
        if let Some(leg) = leg {
            leg.stage = crate::copyto::Stage::Over(outcome, bytes, took);
        }
    }

    /// Reports each batch that is over: its report is shown in a window
    /// and written to files, as the dialogue was set to. The files are
    /// written beside the window.
    fn report_batches(&mut self) {
        self.release_moves();
        let (over, on): (Vec<_>, Vec<_>) = std::mem::take(&mut self.batches)
            .into_iter()
            .partition(|batch| batch.is_over());
        self.batches = on;
        for batch in over.into_iter().filter(|batch| batch.did_something()) {
            let report = batch.report();
            let choices = &batch.choices;
            if choices.report_only_notable && report.is_plain() {
                continue;
            }
            if choices.show_report {
                self.reports.push(crate::copyto::Shown {
                    id: batch.id,
                    title: format!("{} report", report.deed.verb()),
                    text: report.text(),
                });
            }
            let mut dirs = Vec::new();
            if choices.report_at_origin
                && let Some(origin) = batch.from.first().and_then(|path| places::parent(path))
            {
                dirs.push(origin);
            }
            if choices.report_at_targets {
                dirs.extend(batch.legs.iter().map(|leg| leg.to.clone()));
            }
            if dirs.is_empty() {
                continue;
            }
            let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
            diagnostics::count_background();
            std::thread::spawn(move || {
                for dir in dirs {
                    let said = match report.write(&dir) {
                        Ok(path) => (format!("The report is in {}", path.display()), false),
                        Err(e) => (e, true),
                    };
                    let _ = tx.send(Arrived::Said(said.0, said.1));
                }
                wake.call();
            });
        }
    }

    /// Takes in how a task ended: says it, and shows the folders as they
    /// are now.
    fn finished(&mut self, id: u64, outcome: Outcome, again: Option<Job>) {
        let Some(at) = self.tasks.iter().position(|t| t.id == id) else {
            return;
        };
        // The names are not what they were, nor is the trash, nor the
        // room of the disks. A table of names that is kept in step with
        // the disk knows already.
        self.read_names_not_followed();
        self.flat_round += 1;
        if let Some((at, _)) = &mut self.trashed {
            *at = Instant::now().checked_sub(PLACES_FOR).unwrap_or(*at);
        }
        if let Some((_, at, _)) = &mut self.room {
            *at = Instant::now().checked_sub(PLACES_FOR).unwrap_or(*at);
        }
        // What this user may not do is asked about once, while no other
        // question is open; the Tasks pane offers it for as long as the
        // task is listed.
        if let Some(job) = &again
            && self.dialog.is_none()
        {
            self.dialog = Some(Dialog::AsAdmin {
                job: job.clone(),
                why: outcome.errors.first().cloned().unwrap_or_default(),
            });
        }
        self.tasks[at].again = again;
        if self.tasks[at].batch.is_some() {
            self.leg_over(id, Some(outcome.clone()));
        }
        let mut said = outcome.summary(&self.tasks[at].job);
        // The history takes in what was done. A task that undid a step
        // of it or did one again moves the step; any other task that
        // changed something is a new step, on a branch of its own when
        // steps were undone before it.
        let job = &self.tasks[at].job;
        let changed = outcome.done > 0 || !outcome.made.is_empty();
        // A folder that was copied in part is not among what was done,
        // but the files it replaced can be had back.
        let undoes = changed || outcome.undo.is_some();
        if outcome.is_clean()
            && let Job::Copy { from, .. } = job
        {
            for unpacked in &mut self.unpacked {
                unpacked.changed &= !from.contains(&unpacked.temp);
            }
        }
        match self.moving.take_if(|(task, ..)| *task == id) {
            Some((_, step, way)) => {
                (self.history).finished(step, way, changed, outcome.undo.clone());
                if changed && outcome.is_clean() {
                    let title = &self.history.steps()[step].title;
                    said = match way {
                        Way::Undo => format!("Undone: {title}"),
                        Way::Redo => format!("Done again: {title}"),
                    };
                } else {
                    // The rest of the way is left: it was planned for
                    // files that are not as they were expected.
                    self.bound_for = None;
                }
            }
            None if undoes && !matches!(job, Job::Eject(_)) => {
                self.history.record(job.title(), outcome.undo.clone());
                self.bound_for = None;
            }
            None => {}
        }
        self.save_history();
        self.say(said, !outcome.errors.is_empty());
        self.arrived = outcome.made.first().cloned();
        // A rename or a new folder that went well is over with its line
        // in the status bar; the rest stays listed until cleared.
        let quick = matches!(
            self.tasks[at].job,
            Job::Rename { .. }
                | Job::NewFolder { .. }
                | Job::NewFile { .. }
                | Job::Permissions { .. }
                | Job::Dates { .. }
                | Job::Owner { .. }
                | Job::Rate(_)
                | Job::RateBy { .. }
                | Job::Note(_)
                | Job::SyncNotes(_)
                | Job::Tag(_)
                | Job::TagBy { .. }
                | Job::Eject(_)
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
        self.report_batches();
        // The next copy that waited for this one.
        self.start_next();
        // And the next step on a way through the history.
        if self.moving.is_none() {
            self.step_on();
        }
        // Once all is quiet, the kept files are held against the room
        // they may take.
        if self.running() == 0 && kept::any() {
            self.measure_kept(Some(self.kept_limits));
        }
        self.reload();
    }

    /// Asks the task `id` to stop. One that has not started is taken
    /// off the list: nothing of it was done.
    pub fn stop_task(&mut self, id: u64) {
        match self.tasks.iter().position(|t| t.id == id) {
            Some(at) if self.tasks[at].waiting => {
                self.leg_over(id, None);
                let task = self.tasks.remove(at);
                self.info(format!("Not started: {}", task.job.title()));
                self.report_batches();
            }
            Some(at) => self.tasks[at].progress.stop.store(true, Relaxed),
            None => {}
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
        self.tags.again();
        self.flat_round += 1;
        self.read_names_again();
        // Looked for again, and the old list shown until then.
        if let Some((at, ..)) = &mut self.places {
            *at = Instant::now().checked_sub(PLACES_FOR).unwrap_or(*at);
        }
        self.previews.clear();
        self.closer.clear();
    }

    /// The user's own folders, the disks of this machine and the shares
    /// of other machines that are mounted. Looked for again every few
    /// seconds, since a disk may have been put in or a share mounted.
    pub fn places(&mut self) -> (Places, Places, Places) {
        let stale = (self.places.as_ref()).is_none_or(|(at, ..)| at.elapsed() >= PLACES_FOR);
        if stale && !self.places_looking {
            self.places_looking = true;
            let (tx, wake) = (self.folders.tx.clone(), self.wake.clone());
            diagnostics::count_background();
            std::thread::spawn(move || {
                let _ = tx.send(Arrived::Places(places::own(), places::mounted()));
                wake.call();
            });
        }
        // What was found last stays until the new list is there; nothing
        // at first.
        match &self.places {
            Some((_, own, devices, network)) => (own.clone(), devices.clone(), network.clone()),
            None => Default::default(),
        }
    }

    /// What the app holds, for the diagnostics.
    pub fn held(&self) -> diagnostics::Held {
        diagnostics::Held {
            waiting: self.running(),
            reading: self.folders.reading.len(),
            kept: vec![
                ("folders", self.folders.read.len()),
                ("shells", self.terminals.len()),
                ("previews", self.previews.len()),
                ("pictures zoomed into", self.closer.len()),
            ],
        }
    }
}

/// How `job` ended, also when it panicked: that is a mistake in ffss, and
/// a task that never ended would hold up those that wait for it.
fn ended(job: impl FnOnce() -> Outcome) -> Outcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).unwrap_or_else(|_| Outcome {
        errors: vec![
            "ffss made a mistake while it did this and stopped halfway. Look at what was \
             done before you do it again. Help > Report issue or idea… can send what \
             happened"
                .to_owned(),
        ],
        ..Outcome::default()
    })
}

/// The job that copies or moves `from` into `to`.
pub fn transfer_job(from: Vec<PathBuf>, to: PathBuf, moving: bool, how: How) -> Job {
    match moving {
        true => Job::Move { from, to, how },
        false => Job::Copy { from, to, how },
    }
}

/// How large something is and when it was changed, as far as is known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Side {
    /// The bytes of a file. None for a folder.
    pub size: Option<u64>,
    pub modified: Option<std::time::SystemTime>,
    /// How many names a file on a disk of this machine has (hard
    /// links): 1 for most, and 0 when that is not known.
    pub names: u32,
    /// Whether it is a folder.
    pub folder: bool,
}

/// The two that have one name: the one that would arrive, and the one
/// that is there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sides {
    pub here: Side,
    pub there: Side,
}

/// How many names that are already there are looked at more closely, to
/// say how large and how old both are: each is a question to the disk
/// or to a server.
const SIDES_ASKED: usize = 500;

/// What is known of the two that have each of `names`: the one of
/// `from`, and the one in `to`.
/// Whether the disk of each folder of a copy that the Copy to dialogue
/// asked for has the room for what goes there. Links need none, and
/// neither does a move on one disk.
fn room_for(
    from: &[PathBuf],
    to: &[PathBuf],
    plan: &crate::copyto::Plan,
    disk_room: fn(&Path) -> Option<(String, Space)>,
) -> Vec<Option<ffss_core::disks::Short>> {
    use ffss_core::disks;
    if plan.deed.links() {
        return vec![None; to.len()];
    }
    let bytes = ffss_core::only::bytes(from, &plan.only);
    let disk = |dir: &Path| disk_room(dir).map(|(disk, _)| disk);
    let origin = (from.first())
        .and_then(|path| ffss_core::places::parent(path))
        .and_then(|dir| disk(&dir));
    let asks: Vec<(PathBuf, u64)> = (to.iter())
        .map(|dir| {
            let on_one = origin.is_some() && disk(dir) == origin;
            let needs = if plan.moves(dir) && on_one { 0 } else { bytes };
            (dir.clone(), needs)
        })
        .collect();
    disks::short(&asks, disk_room)
}

fn sides_of(from: &[PathBuf], to: &Path, names: &[String]) -> Vec<Sides> {
    let side = |path: &Path| match ffss_core::info::of(path) {
        Ok(info) => Side {
            size: info.size,
            modified: info.modified,
            names: std::fs::symlink_metadata(path)
                .map_or(0, |meta| ffss_core::hardlinks::count(path, &meta)),
            folder: info.kind == "Folder",
        },
        Err(_) => Side::default(),
    };
    (names.iter().enumerate())
        .map(|(n, name)| {
            let source = (from.iter()).find(|path| {
                (path.file_name()).is_some_and(|of| of.to_string_lossy() == name.as_str())
            });
            match source {
                Some(source) if n < SIDES_ASKED => Sides {
                    here: side(source),
                    there: side(&to.join(name)),
                },
                _ => Sides::default(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits for what the threads have to arrive.
    /// The text of a preview that is a whole plain text, as it was read.
    fn plain(shown: Shown) -> Option<String> {
        match shown {
            Shown::Ready(Preview::Text {
                text,
                more: false,
                look,
                ..
            }) if look == Default::default() => Some(text.to_string()),
            _ => None,
        }
    }

    fn settle(state: &mut AppState, mut done: impl FnMut(&mut AppState) -> bool) {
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
    fn a_folder_asked_for_again_while_it_is_read_is_read_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::default();
        // Nothing tells of a change: only the asking does.
        state.folders.unwatched = Some(String::new());
        settle(&mut state, |s| {
            matches!(s.folder(dir.path()), Folder::Ready(_)) && !s.folders.is_reading(dir.path())
        });
        // As while a read is on its way, which listed the folder before
        // the file came.
        let before = list::read_in_steps(dir.path(), |_| {});
        state.folders.reading.insert(dir.path().to_owned());
        std::fs::write(dir.path().join("a.txt"), "").unwrap();
        state.reload();
        let _ = (state.folders.tx).send(Arrived::Folder(dir.path().to_owned(), before));
        settle(&mut state, |s| match s.folder(dir.path()) {
            Folder::Ready(listing) => listing.entries.len() == 1,
            _ => false,
        });
    }

    #[test]
    fn a_folder_forgotten_while_a_read_waits_is_read_at_once_when_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::default();
        state.folders.unwatched = Some(String::new());
        settle(&mut state, |s| {
            matches!(s.folder(dir.path()), Folder::Ready(_)) && !s.folders.is_reading(dir.path())
        });
        // It changes right after it was read: the next read waits.
        let wake = state.wake.clone();
        state.folders.note(dir.path(), None, &wake);
        assert!(state.folders.is_reading(dir.path()));
        // No pane asks for it during a frame, and then one does again.
        state.poll();
        state.poll();
        assert!(state.folders.read.is_empty());
        assert!(!state.folders.is_reading(dir.path()));
        assert!(matches!(state.folder(dir.path()), Folder::Reading));
        assert!(state.folders.is_reading(dir.path()));
        settle(&mut state, |s| {
            matches!(s.folder(dir.path()), Folder::Ready(_))
        });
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
        assert_eq!(plain(state.preview_of(&path)).as_deref(), Some("hello"));
    }

    #[test]
    fn two_previews_keep_the_starts_of_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "two").unwrap();
        let mut state = AppState::default();
        let both = |s: &mut AppState| (s.preview_of(&a), s.preview_of(&b));
        both(&mut state);
        settle(&mut state, |s| {
            let (a, b) = both(s);
            a != Shown::Reading && b != Shown::Reading
        });
        // Neither is read again for the other.
        state.poll();
        let (one, two) = both(&mut state);
        assert_eq!(
            (plain(one).as_deref(), plain(two).as_deref()),
            (Some("one"), Some("two"))
        );
        // It is the same reading each time it is asked for.
        let id = |shown| match shown {
            Shown::Ready(Preview::Text { id, .. }) => id,
            other => panic!("{other:?}"),
        };
        let (one, two) = both(&mut state);
        let (one, two) = (id(one), id(two));
        state.poll();
        let (again, other) = both(&mut state);
        assert_eq!((id(again), id(other)), (one, two));
        assert_ne!(one, two);
        // One that no pane asks for any more is kept a while, among the
        // few shown last, and then let go of.
        state.poll();
        state.preview_of(&a);
        state.poll();
        assert_eq!(state.previews.len(), 2);
        for n in 1..KEPT_PREVIEWS {
            let other = dir.path().join(format!("{n}.txt"));
            std::fs::write(&other, "more").unwrap();
            state.preview_of(&other);
            state.poll();
        }
        assert!(!state.previews.contains_key(&b));
        assert!(state.previews.contains_key(&a));
        state.preview_of(&dir.path().join("last.txt"));
        state.poll();
        assert!(!state.previews.contains_key(&a));
        assert_eq!(state.previews.len(), KEPT_PREVIEWS);
    }

    #[test]
    fn the_files_next_to_the_one_shown_are_read_ahead() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "two").unwrap();
        let mut state = AppState::default();
        let frame = |s: &mut AppState| {
            s.preview_of(&a);
            s.read_ahead(std::slice::from_ref(&b));
        };
        settle(&mut state, |s| {
            frame(s);
            matches!(s.previews.get(&b), Some(Shown::Ready(_)))
        });
        // Moved to, it is there at once.
        assert_eq!(plain(state.preview_of(&b)).as_deref(), Some("two"));
        // One read ahead and never shown is let go of with the others.
        let mut state = AppState::default();
        settle(&mut state, |s| {
            frame(s);
            matches!(s.previews.get(&b), Some(Shown::Ready(_)))
        });
        state.poll();
        state.preview_of(&a);
        state.poll();
        assert!(!state.previews.contains_key(&b));
    }

    #[test]
    fn a_closer_look_takes_the_pixels_the_preview_was_decoded_with() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.ppm");
        let mut wide = b"P6 2048 512 255\n".to_vec();
        wide.extend([200u8, 10, 10].repeat(2048 * 512));
        std::fs::write(&path, wide).unwrap();
        let mut state = AppState::default();
        settle(&mut state, |s| {
            matches!(s.preview_of(&path), Shown::Ready(Preview::Image(_)))
        });
        assert!(state.sharp.contains_key(&path));
        // The file is gone: its pixels can only come from the preview.
        std::fs::remove_file(&path).unwrap();
        let ctx = egui::Context::default();
        let mut sharp = None;
        settle(&mut state, |s| {
            s.preview_of(&path);
            sharp = s.closer_look(&ctx, &path, 0, 4096);
            sharp.is_some()
        });
        assert_eq!(sharp.unwrap().size, (2048, 512));
        // They are let go of with the preview.
        state.poll();
        state.poll();
        assert!(state.sharp.is_empty());
    }

    #[test]
    fn a_pane_goes_by_the_files_pane_it_is_locked_to_while_that_is_on_screen() {
        let mut state = AppState {
            active_dir: Some("/home/anna".into()),
            ..Default::default()
        };
        let follows = state.shown_to(Link::default());
        assert_eq!(follows.tile, None);
        assert_eq!(follows.dir.as_deref(), Some(Path::new("/home/anna")));
        let (docs, tax) = (TileId::from_u64(3), TileId::from_u64(4));
        let at = (egui::ViewportId::ROOT, egui::Rect::ZERO);
        state
            .sources
            .show(docs, Path::new("/home/anna/docs"), true, None, vec![], at);
        state
            .sources
            .note(tax, "Tax".into(), Path::new("/home/tax"), false);
        // Another window's, in the same folder as the first.
        let far = TileId::from_u64((1 << 32) + 1);
        state
            .sources
            .show(far, Path::new("/home/anna/docs"), false, None, vec![], at);
        state.sources.order = vec![docs, tax, far, TileId::from_u64(9)];
        let locked = state.shown_to(Link { lock: Some(docs) });
        assert_eq!(locked.tile, Some(docs));
        assert_eq!(locked.dir.as_deref(), Some(Path::new("/home/anna/docs")));
        assert!(locked.hidden);
        // They are listed by what their tabs say.
        let labels: Vec<String> = (state.sources.labels().into_iter())
            .map(|(_, label)| label)
            .collect();
        assert_eq!(labels, ["docs", "Tax", "docs · window 1"]);
        // A pane that is named keeps its name when it is drawn, and one
        // that went to another window what it shows.
        state
            .sources
            .note(docs, "Papers".into(), Path::new("/home/anna/docs"), true);
        state
            .sources
            .show(docs, Path::new("/home/anna/docs"), true, None, vec![], at);
        state.sources.moved(docs, far);
        assert_eq!(state.sources.get(far).unwrap().title, "Papers");
        // Locked to a pane that is not on screen, it follows.
        assert_eq!(state.shown_to(Link { lock: Some(docs) }), follows);
    }

    #[test]
    fn a_folder_on_screen_is_read_again_when_another_program_changes_it() {
        let dir = tempfile::tempdir().unwrap();
        // As the system writes it: the changes are told by that path.
        let at = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(at.join("a.txt"), "hello").unwrap();
        let mut state = AppState::default();
        settle(&mut state, |s| matches!(s.folder(&at), Folder::Ready(_)));
        let count = |s: &mut AppState| match s.folder(&at) {
            Folder::Ready(listing) => listing.entries.len(),
            _ => 0,
        };
        assert_eq!(count(&mut state), 1);
        // Nobody asks for it to be read again.
        std::fs::write(at.join("b.txt"), "").unwrap();
        settle(&mut state, |s| count(s) == 2);
        std::fs::remove_file(at.join("a.txt")).unwrap();
        std::fs::remove_file(at.join("b.txt")).unwrap();
        settle(&mut state, |s| count(s) == 0);
    }

    #[test]
    fn a_folder_on_another_machine_is_read_again_after_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("share");
        std::fs::create_dir(&at).unwrap();
        let mut state = AppState::default();
        state.folders.remote_pause = Duration::from_millis(50);
        // Nothing tells of a change, as on another machine.
        state.folders.unwatched = Some(String::new());
        settle(&mut state, |s| matches!(s.folder(&at), Folder::Ready(_)));
        let count = |s: &mut AppState| match s.folder(&at) {
            Folder::Ready(listing) => listing.entries.len(),
            _ => 0,
        };
        // As the thread that read it says of a folder that is.
        let _ = state.folders.tx.send(Arrived::Remote(at.clone()));
        std::fs::write(at.join("a.txt"), "").unwrap();
        settle(&mut state, |s| count(s) == 1);
        // Read by its own wish in between, it is still looked at later,
        // and by one thread only.
        let _ = state.folders.tx.send(Arrived::Remote(at.clone()));
        let _ = state.folders.tx.send(Arrived::Remote(at.clone()));
        state.folder(&at);
        state.poll();
        assert_eq!(state.folders.due.len(), 1);
        std::fs::write(at.join("b.txt"), "").unwrap();
        settle(&mut state, |s| count(s) == 2);
        // Off the screen, it is not read any more.
        state.poll();
        state.poll();
        std::thread::sleep(Duration::from_millis(120));
        state.poll();
        assert!(state.folders.read.is_empty());
        assert!(!state.folders.is_reading(&at));
    }

    #[test]
    fn recent_folders_are_kept_the_last_one_first_and_once() {
        let mut state = AppState::default();
        for dir in ["/a", "/b", "/a", "/a", "/c"] {
            state.active_dir = Some(dir.into());
            state.note_recent();
        }
        let recent: Vec<&str> = state.recent.iter().filter_map(|p| p.to_str()).collect();
        assert_eq!(recent, ["/c", "/a", "/b"]);
        state.toggle_bookmark(Path::new("/a"));
        state.toggle_bookmark(Path::new("/b"));
        state.toggle_bookmark(Path::new("/a"));
        assert_eq!(state.bookmarks, [PathBuf::from("/b")]);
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
            how: Clash::Skip.into(),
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
    fn what_the_system_refused_is_offered_to_be_done_as_the_administrator() {
        let job = Job::Delete(vec![PathBuf::from("/etc/hosts")]);
        let refused = || Outcome {
            errors: vec!["Could not delete hosts: Permission denied (os error 13)".into()],
            ..Outcome::default()
        };
        let mut state = AppState::default();
        let task = |id| Task {
            id,
            job: job.clone(),
            progress: Arc::default(),
            outcome: None,
            admin: false,
            again: None,
            waiting: false,
            batch: None,
            launched: None,
        };
        state.tasks.push(task(1));
        state.finished(1, refused(), Some(job.clone()));
        // Asked about at once, and offered for as long as it is listed.
        let asked = Dialog::AsAdmin {
            job: job.clone(),
            why: "Could not delete hosts: Permission denied (os error 13)".into(),
        };
        assert_eq!(state.dialog, Some(asked));
        assert_eq!(state.tasks[0].again, Some(job.clone()));
        // Another question that is open stays: the task still offers it.
        state.dialog = Some(Dialog::EmptyTrash);
        state.tasks.push(task(2));
        state.finished(2, refused(), Some(job.clone()));
        assert_eq!(state.dialog, Some(Dialog::EmptyTrash));
        assert_eq!(state.tasks[1].again, Some(job.clone()));
        // What needs no administrator is not asked about.
        state.dialog = None;
        state.tasks.push(task(3));
        state.finished(3, refused(), None);
        assert_eq!(state.dialog, None);
    }

    #[test]
    fn the_room_of_the_disk_of_the_folder_that_shows_is_asked_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::default();
        assert_eq!(state.room(), None);
        state.active_dir = Some(dir.path().to_owned());
        // Not known at first, and there a little later.
        assert_eq!(state.room(), None);
        settle(&mut state, |s| s.room().is_some());
        let room = state.room().unwrap();
        assert!(room.free <= room.total);
        // A folder on a server has no disk here.
        state.active_dir = Some(PathBuf::from("sftp://anna@nas.local/srv"));
        assert_eq!(state.room(), None);
    }

    #[test]
    fn copies_run_one_at_a_time_when_asked_to() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(at.join(name), name).unwrap();
        }
        std::fs::create_dir(at.join("to")).unwrap();
        let copy = |name: &str| Job::Copy {
            from: vec![at.join(name)],
            to: at.join("to"),
            how: Clash::Skip.into(),
        };
        let mut state = AppState::default();
        state.toggle_queue();
        state.start(copy("a.txt"));
        state.start(copy("b.txt"));
        state.start(copy("c.txt"));
        // What only renames does not wait for a copy.
        state.start(Job::NewFolder {
            dir: at.to_owned(),
            name: "new".into(),
        });
        let waiting = |s: &AppState| s.tasks.iter().filter(|t| t.waiting).count();
        assert_eq!((state.running(), waiting(&state)), (4, 2));
        // One that waits is taken off the list, and was never started.
        let last = state.tasks[2].id;
        state.stop_task(last);
        assert_eq!(waiting(&state), 1);
        // A task that runs is made to wait where it is, and goes on.
        let first = state.tasks[0].id;
        state.pause_task(first);
        assert!(state.tasks[0].paused());
        // All of them wait when one does not yet, and then all go on.
        state.pause_tasks();
        assert!(state.tasks.iter().filter(|t| t.runs()).all(Task::paused));
        state.pause_tasks();
        assert!(!state.tasks[0].paused());
        settle(&mut state, |s| s.running() == 0);
        assert!(at.join("to/a.txt").exists() && at.join("to/b.txt").exists());
        assert!(!at.join("to/c.txt").exists() && at.join("new").is_dir());
        // Turned off, a copy starts beside the one that runs.
        state.toggle_queue();
        state.start(copy("c.txt"));
        state.start(copy("a.txt"));
        assert_eq!(waiting(&state), 0);
        settle(&mut state, |s| s.running() == 0);
        // And a copy is read again when that is asked for.
        assert!(!state.how(Clash::Skip).verify);
        state.toggle_verify();
        assert!(state.how(Clash::Replace).verify);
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
        // Both files of that name are described, for a choice between
        // them.
        let Some(Dialog::Clash { sides, each, .. }) = &state.dialog else {
            unreachable!();
        };
        assert_eq!(
            (sides[0].here.size, sides[0].there.size),
            (Some(3), Some(3))
        );
        assert!(sides[0].there.modified.is_some());
        assert_eq!(each, &[Clash::Skip]);
        // Nothing was copied yet.
        assert!(state.tasks.is_empty());
        assert_eq!(std::fs::read_to_string(at.join("to/a.txt")).unwrap(), "old");
    }

    #[test]
    fn a_file_of_an_archive_that_its_program_changed_is_asked_about_and_put_back() {
        let dir = tempfile::tempdir().unwrap();
        // As the system writes it: the changes are told by that path.
        let at = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(at.join("notes.txt"), "buy milk").unwrap();
        let zip = at.join("box.zip");
        let packed = ops::run(
            &Job::Pack {
                from: vec![at.join("notes.txt")],
                to: zip.clone(),
            },
            &Progress::default(),
        );
        assert!(packed.is_clean(), "{packed:?}");
        let from = zip.join("notes.txt");
        // What opening it does, without starting a program.
        let temp = std::fs::canonicalize(ffss_core::archive::fetch(&from).unwrap()).unwrap();
        let mut state = AppState::default();
        state.watch_unpacked(Unpacked::new(temp.clone(), from.clone()));
        assert!(state.unsaved().is_empty());
        // Watched on a thread of its own: from when it says so.
        let beside = temp.parent().unwrap().to_owned();
        settle(&mut state, |s| s.folders.is_watched(&beside));
        assert!(state.dialog.is_none());
        // The program saves the file, while something else is asked.
        state.dialog = Some(Dialog::EmptyTrash);
        std::fs::write(&temp, "buy milk and bread").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        let file = std::fs::File::options().write(true).open(&temp).unwrap();
        file.set_modified(later).unwrap();
        drop(file);
        settle(&mut state, |s| !s.asks.is_empty());
        assert_eq!(state.unsaved(), std::slice::from_ref(&from));
        assert!(!state.close_asked());
        assert_eq!(state.dialog.take(), Some(Dialog::Leave));
        state.poll();
        assert_eq!(state.dialog.take(), Some(Dialog::EmptyTrash));
        state.poll();
        let Some(Dialog::PutBack { temp: asked, to }) = state.dialog.take() else {
            panic!("a question about the changed file");
        };
        assert_eq!((&asked, &to), (&temp, &from));
        // Nothing is put in before the answer.
        let read = |path: &Path| match preview::read(path).unwrap() {
            Preview::Text { text, .. } => text.to_string(),
            other => panic!("{other:?}"),
        };
        assert_eq!(read(&from), "buy milk");
        state.start(Job::Copy {
            from: vec![asked],
            to: zip.clone(),
            how: Clash::Replace.into(),
        });
        settle(&mut state, |s| s.running() == 0);
        assert_eq!(read(&from), "buy milk and bread");
        assert!(state.unsaved().is_empty() && state.close_asked());
        let _ = std::fs::remove_dir_all(temp.parent().unwrap());
    }

    #[test]
    fn a_task_that_panics_is_over_and_says_so() {
        let out = ended(|| panic!("a mistake"));
        assert!(!out.is_clean() && out.errors[0].contains("mistake"));
        let fine = ended(|| Outcome {
            done: 1,
            ..Outcome::default()
        });
        assert_eq!(fine.done, 1);
    }

    #[test]
    fn a_folder_copied_in_part_can_be_undone() {
        let mut state = AppState::default();
        let dir = tempfile::tempdir().unwrap();
        state.start(Job::Copy {
            from: vec![dir.path().join("gone")],
            to: dir.path().to_owned(),
            how: Clash::Replace.into(),
        });
        let id = state.tasks[0].id;
        let undo = Job::Restore(vec![(dir.path().join("a"), dir.path().join("b"))]);
        state.finished(
            id,
            Outcome {
                errors: vec!["the disk is full".into()],
                undo: Some(undo.clone()),
                ..Outcome::default()
            },
            None,
        );
        assert_eq!(state.history.steps().len(), 2);
    }

    #[test]
    fn closing_waits_for_the_tasks_it_stops() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::create_dir(at.join("to")).unwrap();
        std::fs::write(at.join("big"), vec![1u8; 32 << 20]).unwrap();
        let mut state = AppState::default();
        assert!(state.close_asked());
        state.start(Job::Copy {
            from: vec![at.join("big")],
            to: at.join("to"),
            how: How {
                verify: true,
                ..Clash::Skip.into()
            },
        });
        assert!(!state.close_asked() && !state.leaves_now());
        assert_eq!(state.dialog, Some(Dialog::Leave));
        state.leave();
        settle(&mut state, |s| s.leaves_now());
        assert!(state.close_asked());
        // Whole or not there: nothing is left half copied.
        let left: Vec<_> = (std::fs::read_dir(at.join("to")).unwrap().flatten())
            .map(|e| e.file_name())
            .collect();
        assert!(left.is_empty() || left == ["big"], "{left:?}");
    }

    #[test]
    fn a_disk_that_does_not_answer_does_not_hold_up_the_window() {
        assert_eq!(soon(|| 7), Some(7));
        let asked = Instant::now();
        assert_eq!(soon(|| std::thread::sleep(Duration::from_secs(20))), None);
        assert!(asked.elapsed() < Duration::from_secs(10));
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
