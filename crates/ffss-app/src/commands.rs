//! Every command of ffss that can be given keys: the command search (F3)
//! offers them, Edit > Keyboard shortcuts changes their keys, and a menu
//! entry shows them.
//!
//! Besides its usual keys ffss comes with the preset "Commander", the
//! function keys of the file managers with two panes ([`commander`]).

use egui::{Key, KeyboardShortcut, Modifiers};
use ffss_ui::desk::Reach;
use ffss_ui::drawers::Edge;
use ffss_ui::keymap::{Command, Keymap, MouseShortcut, Preset};
use ffss_ui::layout::PaneOp;
use ffss_ui::pane::Kind as _;
use ffss_ui::shell::{Ask, Bar};
use ffss_ui::ui_zoom::Step;
use ffss_ui::windows::MoveTo;

use crate::panes::PaneKind;
use crate::picture::{Turn, Zoom};
use crate::state::{Action, Rate, Select};
use ffss_core::tags::Grade;

/// What [`Cmd::Run`] is called: on macOS it starts applications too.
pub const RUN: &str = match cfg!(target_os = "macos") {
    true => "Run the app, or the program in a terminal",
    false => "Run in a terminal",
};

/// A command that can be given keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    OpenSearch,
    /// Open the search that goes to a workspace or to a pane of one.
    SearchPanes,
    /// Open the list of the kinds of pane, to add one of them.
    NewPane,
    /// In the Files pane last used: the folder this one is in.
    GoUp,
    /// The folder shown before this one, and back again.
    GoBack,
    GoForward,
    GoHome,
    /// Make the Files pane after the one last used, or the one before,
    /// in the same workspace or window, the one that is used.
    NextFilesPane,
    PreviousFilesPane,
    /// Read the folder again.
    Reload,
    /// List hidden files too, or leave them out.
    ToggleHidden,
    /// Show the tags and stars of files in the list, or not.
    ToggleTags,
    /// List the folders of this pane before its files, or among them.
    ToggleFoldersFirst,
    /// The same for every Files pane that never said for itself.
    FoldersFirstUsual,
    /// List files of one name as one row in this pane, or not.
    ToggleFold,
    /// Open the folded row under the cursor, or fold it again.
    Unfold,
    /// Say which endings lead a folded row.
    FoldLead,
    /// A row named `..` at the top of every Files pane, which goes up.
    ParentRow,
    /// New Files panes start with the columns of this one.
    ColumnsForNewPanes,
    ShowMessages,
    /// Note what is selected, to paste a copy of it.
    Copy,
    /// Note what is selected, to move it to where it is pasted.
    Cut,
    Paste,
    /// Make a link here to each file that was noted with Copy.
    PasteLink,
    /// Make a hard link here to each of them: a second name of it.
    PasteHardLink,
    /// Bring the Trash pane on screen: what is in the trash.
    ShowTrash,
    /// Delete everything in the trash for good, after asking.
    EmptyTrash,
    /// Bring the Space pane on screen: what takes the room in the folder.
    ShowSpace,
    /// Bring the Relations pane on screen, with the file under the cursor
    /// in its middle: what it is tied to by tags, links and days.
    ShowRelations,
    /// Put the cursor in the search box of the Relations pane, which is
    /// brought on screen first: a search through the names, the tags and
    /// what is written in the things of its sources.
    SearchRelations,
    /// Bring the Metadata pane on screen: the notes of a file, and what
    /// a photo or a piece of music says of itself.
    ShowMetadata,
    /// Make the disk the folder is on ready to be taken out.
    Eject,
    /// Move what is selected to the trash.
    Trash,
    /// Delete what is selected for good, after asking.
    Delete,
    /// Rename what the cursor is on, or many selected at once.
    Rename,
    NewFolder,
    /// A new, empty file.
    NewFile,
    /// Undo the last change to files that can be undone.
    Undo,
    /// Do again the change to files that was undone last.
    Redo,
    /// Go to the change made before the one the files are at, and to
    /// the one made after it, on whatever branch of the history.
    HistoryEarlier,
    HistoryLater,
    /// Bring the History pane on screen.
    ShowHistory,
    /// Whether the history is kept when ffss closes.
    KeepHistory,
    /// Show how much room the kept files take, and ask how much they
    /// may take.
    KeptFiles,
    /// Let go of all kept files now.
    FreeKept,
    /// Open what the cursor is on with a program the user names.
    OpenWith,
    /// Show the file under the cursor in a Preview pane.
    View,
    /// Open the file under the cursor in the text editor.
    Edit,
    /// Copy what is selected into the folder of the other Files pane, as
    /// in a file manager with two panes.
    CopyToOther,
    /// Move it there.
    MoveToOther,
    /// Ask which panes what is selected is copied to, as copies or as
    /// links, and what happens to the names that are there.
    CopyTo,
    /// The same for a move.
    MoveTo,
    /// Run what the cursor is on, a program, in a Terminal pane.
    Run,
    /// What is known about what the cursor is on, and who may use it.
    Properties,
    /// Show the file under the cursor as a folder: an archive, whatever
    /// its name says it is.
    OpenAsFolder,
    /// Pack what is selected into a new archive.
    Pack,
    /// Type the password of an archive that is locked with one.
    Unlock,
    Select(Select),
    /// Change the stars of what is selected, or reject it.
    Rate(Rate),
    /// Go to the next row after stars were given with a key, or stay.
    RateAdvance,
    /// List only what has these stars, or everything again.
    Only(Option<Select>),
    /// Name new notes files `IMG.xmp`, or `IMG.CR2.xmp`.
    NotesName,
    /// Make new notes files under both names, or under one.
    NotesBoth,
    /// Bring the notes files of what is selected in sync.
    SyncNotes,
    /// Give what is selected a tag, or take one off, after asking.
    Tag,
    /// Select the names that match a pattern, such as `*.jpg`, after
    /// asking for it.
    SelectPattern,
    /// Take the names that match a pattern out of the selection.
    DeselectPattern,
    /// Open the box of the filter: list only the names that match what
    /// is typed there.
    Filter,
    /// Make the filter of this Files pane match loosely, or exactly.
    FilterExact,
    /// Make the filter of new Files panes, and of those that never said,
    /// match exactly, or loosely.
    FilterExactUsual,
    /// Take away the whole quick filter of this Files pane: its text,
    /// stars and tag.
    ClearFilter,
    /// List only what has a tag (`Some(true)`), only what has none
    /// (`Some(false)`), or everything again, whatever its tags.
    OnlyTag(Option<bool>),
    /// Keep this folder among the bookmarks, or take it out.
    Bookmark,
    /// The list of the bookmarks, each with a number, to go to one; and
    /// of the other Files panes, to go to the folder one of them shows.
    Bookmarks,
    /// Whether typing in that list goes at once to the one bookmark it
    /// leaves, or waits for Enter.
    GoWhenAlone,
    /// The list of the folders shown lately.
    Recent,
    /// Type the path of a folder to show.
    GoTo,
    /// Name a server to show the files of.
    Connect,
    ShowTasks,
    /// Make every running task wait, or let them go on.
    PauseTasks,
    /// Whether a copy waits for the copies before it.
    QueueCopies,
    /// Whether copies are read again and held against their files.
    VerifyCopies,
    /// Search the names of all files for a text.
    SearchNames,
    /// Search the names of what is under the folder of the Files pane.
    SearchHere,
    /// Open a Terminal pane in the folder of the Files pane.
    TerminalHere,
    /// Take the keys from a Terminal pane and give them to the Files
    /// pane, where every shortcut works again.
    LeaveTerminal,
    /// Whether what the terminals show is kept for the next run.
    KeepTerminalText,
    /// Whether Terminal panes close when their command ends well.
    CloseDoneTerminals,
    NewWorkspace,
    /// A workspace without any pane.
    NewEmptyWorkspace,
    /// Close the workspace that shows, with all its panes.
    CloseWorkspace,
    /// Show the workspace after the one that shows, or the one before.
    NextWorkspace,
    PreviousWorkspace,
    /// Show the workspace with this number among the tabs, from 1 to 9.
    Workspace(u8),
    /// Show the tab after the one that shows in the panel of the pane
    /// last clicked, or the one before.
    NextTab,
    PreviousTab,
    ResetLayout,
    /// Leave one kind of bar out of the window, or show it again.
    ToggleBar(Bar),
    Shortcuts,
    /// Turn the vim keys of the Files pane on, or off again.
    VimKeys,
    SearchAll,
    /// What the keys of SearchNames do when a Search pane is open.
    SearchReach(Reach),
    /// Swap what a swipe with two fingers does with and without Ctrl.
    SwipeHistory,
    /// Zoom the whole interface in, out, or back to 100 %.
    Zoom(Step),
    /// Focus mode: the window full screen with only its panes, and back.
    FocusMode,
    /// The Themes window.
    Themes,
    /// The window with the programs and colours for kinds of file.
    FileTypes,
    /// Write the whole setup to a file, and take one from a file.
    ExportSetup,
    ImportSetup,
    /// The window with ffss's licence and those of its components.
    Licences,
    /// The window that writes an issue or an idea for ffss's page on
    /// GitHub, for the user to send.
    ReportIssue,
    AddPane(PaneKind),
    /// A change to the layout around the pane last clicked.
    Pane(PaneOp),
    /// Move the pane last clicked into a window of its own.
    MoveToNewWindow,
    /// Move the pane last clicked back into the main window.
    MoveToMainWindow,
    /// Show the drawer at an edge of the main window, or hide it.
    ToggleDrawer(Edge),
    /// Move the pane last clicked into a drawer, as a tab of it.
    MoveToDrawer(Edge),
    /// Lock the Parent, Preview or Places pane last clicked to the Files
    /// pane it goes by now, or let it follow the one last used again.
    ToggleLink,
    /// Open the list of the Files panes such a pane can go by.
    ChooseLink,
    /// Zoom the picture in the Preview pane last clicked, or in every
    /// one on screen.
    PictureZoom(Zoom),
    /// Show the next or the previous page of a PDF file in the Preview
    /// pane last clicked, or in every one on screen.
    PictureTurn(Turn),
    /// Anchor the Preview pane last clicked to the other one, so that
    /// both show their pictures at the same zoom and place, or let it
    /// go again.
    ToggleAnchor,
    /// Show a Markdown or XML file as its text in the Preview pane last
    /// clicked, or as the page or the tree it is again.
    ToggleAsText,
    /// Hold the folders of the two Files panes against each other, to
    /// make them the same.
    CompareFolders,
    /// Hold two files against each other, line by line.
    CompareFiles,
    /// The user's own command at this place in their list.
    User(u8),
    /// The window that lists the user's own commands.
    UserCommands,
    /// Keep the paths of what is selected, to select them again.
    KeepSelection,
    /// Jump to a folder gone to often and lately, by a few letters.
    Jump,
    /// List the files of every folder below the one shown, or not.
    FlatView,
    /// Make the checksums of the selected files.
    Checksums,
    /// Check the files that the list of checksums under the cursor
    /// names.
    CheckChecksums,
}

impl Command for Cmd {
    fn all() -> Vec<Cmd> {
        let mut v = vec![
            Cmd::OpenSearch,
            Cmd::GoBack,
            Cmd::GoForward,
            Cmd::GoUp,
            Cmd::GoHome,
            Cmd::NextFilesPane,
            Cmd::PreviousFilesPane,
            Cmd::GoTo,
            Cmd::Connect,
            Cmd::Recent,
            Cmd::Jump,
            Cmd::FlatView,
            Cmd::Bookmarks,
            Cmd::GoWhenAlone,
            Cmd::Bookmark,
            Cmd::Reload,
            Cmd::ToggleHidden,
            Cmd::ToggleTags,
            Cmd::ToggleFoldersFirst,
            Cmd::FoldersFirstUsual,
            Cmd::ToggleFold,
            Cmd::Unfold,
            Cmd::FoldLead,
            Cmd::ParentRow,
            Cmd::ColumnsForNewPanes,
            Cmd::Copy,
            Cmd::Cut,
            Cmd::Paste,
            Cmd::PasteLink,
            Cmd::PasteHardLink,
            Cmd::Undo,
            Cmd::Redo,
            Cmd::HistoryEarlier,
            Cmd::HistoryLater,
            Cmd::ShowHistory,
            Cmd::KeepHistory,
            Cmd::KeptFiles,
            Cmd::FreeKept,
            Cmd::Rename,
            Cmd::NewFolder,
            Cmd::NewFile,
            Cmd::OpenWith,
            Cmd::View,
            Cmd::Edit,
            Cmd::CopyToOther,
            Cmd::MoveToOther,
            Cmd::CopyTo,
            Cmd::MoveTo,
            Cmd::Run,
            Cmd::Properties,
            Cmd::Pack,
            Cmd::Unlock,
            Cmd::OpenAsFolder,
            Cmd::Trash,
            Cmd::Delete,
            Cmd::ShowTrash,
            Cmd::EmptyTrash,
            Cmd::ShowSpace,
            Cmd::ShowRelations,
            Cmd::SearchRelations,
            Cmd::ShowMetadata,
            Cmd::Eject,
            Cmd::CompareFolders,
            Cmd::CompareFiles,
            Cmd::Checksums,
            Cmd::CheckChecksums,
            Cmd::Select(Select::All),
            Cmd::Select(Select::None),
            Cmd::Select(Select::Invert),
            Cmd::Select(Select::SameEnding),
            Cmd::KeepSelection,
            Cmd::Select(Select::Kept),
            Cmd::Select(Select::Rejected),
            Cmd::Select(Select::Stars(1)),
            Cmd::Select(Select::Stars(2)),
            Cmd::Select(Select::Stars(3)),
            Cmd::Select(Select::Stars(4)),
            Cmd::Select(Select::Stars(5)),
            Cmd::Rate(Rate::To(Grade::stars(0))),
            Cmd::Rate(Rate::To(Grade::stars(1))),
            Cmd::Rate(Rate::To(Grade::stars(2))),
            Cmd::Rate(Rate::To(Grade::stars(3))),
            Cmd::Rate(Rate::To(Grade::stars(4))),
            Cmd::Rate(Rate::To(Grade::stars(5))),
            Cmd::Rate(Rate::To(Grade::Rejected)),
            Cmd::Rate(Rate::More),
            Cmd::Rate(Rate::Less),
            Cmd::RateAdvance,
            Cmd::Only(None),
            Cmd::Only(Some(Select::Rejected)),
            Cmd::Only(Some(Select::Stars(1))),
            Cmd::Only(Some(Select::Stars(2))),
            Cmd::Only(Some(Select::Stars(3))),
            Cmd::Only(Some(Select::Stars(4))),
            Cmd::Only(Some(Select::Stars(5))),
            Cmd::NotesName,
            Cmd::NotesBoth,
            Cmd::SyncNotes,
            Cmd::Tag,
            Cmd::SelectPattern,
            Cmd::DeselectPattern,
            Cmd::Filter,
            Cmd::FilterExact,
            Cmd::FilterExactUsual,
            Cmd::ClearFilter,
            Cmd::OnlyTag(Some(true)),
            Cmd::OnlyTag(Some(false)),
            Cmd::OnlyTag(None),
            Cmd::TerminalHere,
            Cmd::LeaveTerminal,
            Cmd::KeepTerminalText,
            Cmd::CloseDoneTerminals,
            Cmd::ShowTasks,
            Cmd::PauseTasks,
            Cmd::QueueCopies,
            Cmd::VerifyCopies,
            Cmd::SearchNames,
            Cmd::SearchHere,
            Cmd::ShowMessages,
            Cmd::NewWorkspace,
            Cmd::NewEmptyWorkspace,
            Cmd::CloseWorkspace,
            Cmd::NextWorkspace,
            Cmd::PreviousWorkspace,
            Cmd::Workspace(1),
            Cmd::Workspace(2),
            Cmd::Workspace(3),
            Cmd::Workspace(4),
            Cmd::Workspace(5),
            Cmd::Workspace(6),
            Cmd::Workspace(7),
            Cmd::Workspace(8),
            Cmd::Workspace(9),
            Cmd::NextTab,
            Cmd::PreviousTab,
            Cmd::SearchPanes,
            Cmd::NewPane,
            Cmd::ResetLayout,
            Cmd::ToggleDrawer(Edge::Left),
            Cmd::ToggleDrawer(Edge::Right),
            Cmd::ToggleDrawer(Edge::Bottom),
            Cmd::FocusMode,
            Cmd::ToggleBar(Bar::Status),
            Cmd::ToggleBar(Bar::Workspaces),
            Cmd::ToggleBar(Bar::Tabs),
            Cmd::ToggleBar(Bar::Tools),
            Cmd::ToggleBar(Bar::Keys),
            Cmd::Zoom(Step::In),
            Cmd::Zoom(Step::Out),
            Cmd::Zoom(Step::Reset),
            Cmd::Shortcuts,
            Cmd::VimKeys,
            Cmd::SearchAll,
            Cmd::SearchReach(Reach::Anywhere),
            Cmd::SearchReach(Reach::WorkspaceOrDrawer),
            Cmd::SearchReach(Reach::Workspace),
            Cmd::SearchReach(Reach::New),
            Cmd::SwipeHistory,
            Cmd::Themes,
            Cmd::FileTypes,
            Cmd::ExportSetup,
            Cmd::ImportSetup,
            Cmd::Licences,
            Cmd::ReportIssue,
        ];
        v.extend(PaneKind::all().iter().copied().map(Cmd::AddPane));
        v.extend(PaneOp::ALL.into_iter().map(Cmd::Pane));
        v.extend([Cmd::MoveToNewWindow, Cmd::MoveToMainWindow]);
        v.extend(Edge::ALL.into_iter().map(Cmd::MoveToDrawer));
        v.extend([Cmd::ToggleLink, Cmd::ChooseLink]);
        v.extend(Zoom::ALL.into_iter().map(Cmd::PictureZoom));
        v.extend(Turn::ALL.into_iter().map(Cmd::PictureTurn));
        v.push(Cmd::ToggleAnchor);
        v.push(Cmd::ToggleAsText);
        v.push(Cmd::UserCommands);
        v.extend((0..crate::usercmds::count()).map(|at| Cmd::User(at as u8)));
        v
    }

    fn id(self) -> String {
        match self {
            Cmd::OpenSearch => "open_search".into(),
            Cmd::SearchPanes => "search_panes".into(),
            Cmd::NewPane => "new_pane".into(),
            Cmd::GoUp => "go.up".into(),
            Cmd::GoBack => "go.back".into(),
            Cmd::GoForward => "go.forward".into(),
            Cmd::GoHome => "go.home".into(),
            Cmd::NextFilesPane => "go.next_files_pane".into(),
            Cmd::PreviousFilesPane => "go.previous_files_pane".into(),
            Cmd::Reload => "reload".into(),
            Cmd::ToggleHidden => "show_hidden".into(),
            Cmd::ToggleTags => "show_tags".into(),
            Cmd::ToggleFoldersFirst => "folders_first".into(),
            Cmd::FoldersFirstUsual => "folders_first.usual".into(),
            Cmd::ToggleFold => "fold".into(),
            Cmd::Unfold => "fold.open".into(),
            Cmd::FoldLead => "fold.lead".into(),
            Cmd::ParentRow => "parent_row".into(),
            Cmd::ColumnsForNewPanes => "columns_for_new_panes".into(),
            Cmd::ShowMessages => "show_messages".into(),
            Cmd::Copy => "copy".into(),
            Cmd::Cut => "cut".into(),
            Cmd::Paste => "paste".into(),
            Cmd::PasteLink => "paste.link".into(),
            Cmd::PasteHardLink => "paste.hard_link".into(),
            Cmd::ShowTrash => "show_trash".into(),
            Cmd::EmptyTrash => "empty_trash".into(),
            Cmd::ShowSpace => "show_space".into(),
            Cmd::ShowRelations => "show_relations".into(),
            Cmd::SearchRelations => "relations.search".into(),
            Cmd::ShowMetadata => "show_metadata".into(),
            Cmd::Eject => "eject".into(),
            Cmd::Trash => "trash".into(),
            Cmd::Delete => "delete".into(),
            Cmd::Rename => "rename".into(),
            Cmd::NewFolder => "new_folder".into(),
            Cmd::NewFile => "new_file".into(),
            Cmd::Undo => "undo".into(),
            Cmd::Redo => "redo".into(),
            Cmd::HistoryEarlier => "history.earlier".into(),
            Cmd::HistoryLater => "history.later".into(),
            Cmd::ShowHistory => "show_history".into(),
            Cmd::KeepHistory => "history.keep".into(),
            Cmd::KeptFiles => "kept_files".into(),
            Cmd::FreeKept => "kept_files.free".into(),
            Cmd::OpenWith => "open_with".into(),
            Cmd::View => "view".into(),
            Cmd::Edit => "edit".into(),
            Cmd::CopyToOther => "copy.to_other_pane".into(),
            Cmd::MoveToOther => "move.to_other_pane".into(),
            Cmd::CopyTo => "copy.to".into(),
            Cmd::MoveTo => "move.to".into(),
            Cmd::Run => "run".into(),
            Cmd::Properties => "properties".into(),
            Cmd::OpenAsFolder => "open_as_folder".into(),
            Cmd::Pack => "pack".into(),
            Cmd::Unlock => "unlock".into(),
            Cmd::Select(Select::All) => "select.all".into(),
            Cmd::Select(Select::None) => "select.none".into(),
            Cmd::Select(Select::Invert) => "select.invert".into(),
            Cmd::Select(Select::SameEnding) => "select.same_ending".into(),
            Cmd::Select(Select::Kept) => "select.kept".into(),
            Cmd::Select(Select::Rejected) => "select.rejected".into(),
            Cmd::Select(Select::Stars(stars)) => format!("select.stars_{stars}"),
            Cmd::Rate(Rate::To(Grade::Rejected)) => "stars.reject".into(),
            Cmd::Rate(Rate::To(grade)) => format!("stars.{}", grade.whole()),
            Cmd::Rate(Rate::More) => "stars.more".into(),
            Cmd::Rate(Rate::Less) => "stars.less".into(),
            Cmd::RateAdvance => "stars.advance".into(),
            Cmd::Only(Some(Select::Stars(stars))) => format!("only.stars_{stars}"),
            Cmd::Only(Some(_)) => "only.rejected".into(),
            Cmd::Only(None) => "only.all".into(),
            Cmd::NotesName => "notes.name".into(),
            Cmd::NotesBoth => "notes.both".into(),
            Cmd::SyncNotes => "notes.sync".into(),
            Cmd::Tag => "tags.give".into(),
            Cmd::KeepSelection => "select.keep".into(),
            Cmd::Jump => "go.jump".into(),
            Cmd::FlatView => "view.flat".into(),
            Cmd::SelectPattern => "select.pattern".into(),
            Cmd::DeselectPattern => "select.pattern.out".into(),
            Cmd::Filter => "filter".into(),
            Cmd::FilterExact => "filter.exact".into(),
            Cmd::FilterExactUsual => "filter.exact_usual".into(),
            Cmd::ClearFilter => "filter.clear".into(),
            Cmd::OnlyTag(Some(true)) => "only.tagged".into(),
            Cmd::OnlyTag(Some(false)) => "only.untagged".into(),
            Cmd::OnlyTag(None) => "only.any_tags".into(),
            Cmd::ShowTasks => "show_tasks".into(),
            Cmd::PauseTasks => "tasks.pause".into(),
            Cmd::QueueCopies => "tasks.queue".into(),
            Cmd::VerifyCopies => "tasks.verify".into(),
            Cmd::SearchNames => "search.names".into(),
            Cmd::SearchHere => "search.here".into(),
            Cmd::TerminalHere => "terminal_here".into(),
            Cmd::LeaveTerminal => "leave_terminal".into(),
            Cmd::KeepTerminalText => "terminal.keep_text".into(),
            Cmd::CloseDoneTerminals => "terminal.close_when_done".into(),
            Cmd::Bookmark => "bookmark".into(),
            Cmd::Bookmarks => "go.bookmark".into(),
            Cmd::GoWhenAlone => "go.bookmark.when_alone".into(),
            Cmd::Recent => "go.recent".into(),
            Cmd::GoTo => "go.to".into(),
            Cmd::Connect => "go.connect".into(),
            Cmd::NewWorkspace => "new_workspace".into(),
            Cmd::NewEmptyWorkspace => "new_empty_workspace".into(),
            Cmd::CloseWorkspace => "close_workspace".into(),
            Cmd::NextWorkspace => "workspace.next".into(),
            Cmd::PreviousWorkspace => "workspace.previous".into(),
            Cmd::Workspace(n) => format!("workspace.{n}"),
            Cmd::NextTab => "tab.next".into(),
            Cmd::PreviousTab => "tab.previous".into(),
            Cmd::ResetLayout => "reset_layout".into(),
            Cmd::ToggleBar(bar) => bar.id().into(),
            Cmd::Zoom(Step::In) => "zoom.in".into(),
            Cmd::Zoom(Step::Out) => "zoom.out".into(),
            Cmd::Zoom(Step::Reset) => "zoom.reset".into(),
            Cmd::FocusMode => "focus_mode".into(),
            Cmd::Shortcuts => "keyboard_shortcuts".into(),
            Cmd::VimKeys => "vim_keys".into(),
            Cmd::SearchAll => "search.all".into(),
            Cmd::SearchReach(reach) => format!("search.shortcut.{}", reach.id()),
            Cmd::SwipeHistory => "swipe_history".into(),
            Cmd::Themes => "themes".into(),
            Cmd::FileTypes => "file_types".into(),
            Cmd::ExportSetup => "setup.export".into(),
            Cmd::ImportSetup => "setup.import".into(),
            Cmd::Licences => "licences".into(),
            Cmd::ReportIssue => "report_issue".into(),
            Cmd::AddPane(k) => format!("add_pane.{k:?}").to_lowercase(),
            Cmd::Pane(op) => op.id().into(),
            Cmd::MoveToNewWindow => "pane.to_new_window".into(),
            Cmd::MoveToMainWindow => "pane.to_main_window".into(),
            Cmd::ToggleDrawer(edge) => format!("drawer.{}", edge.id()),
            Cmd::MoveToDrawer(edge) => format!("pane.to_drawer.{}", edge.id()),
            Cmd::ToggleLink => "pane.link.toggle".into(),
            Cmd::ChooseLink => "pane.link.choose".into(),
            Cmd::PictureZoom(Zoom::Fit) => "picture.fit".into(),
            Cmd::PictureZoom(Zoom::Actual) => "picture.actual".into(),
            Cmd::PictureZoom(Zoom::In) => "picture.zoom_in".into(),
            Cmd::PictureZoom(Zoom::Out) => "picture.zoom_out".into(),
            Cmd::PictureTurn(Turn::Next) => "picture.next_page".into(),
            Cmd::PictureTurn(Turn::Previous) => "picture.previous_page".into(),
            Cmd::ToggleAnchor => "pane.anchor.toggle".into(),
            Cmd::ToggleAsText => "preview.as_text.toggle".into(),
            Cmd::CompareFolders => "compare.folders".into(),
            Cmd::CompareFiles => "compare.files".into(),
            Cmd::User(at) => format!("user.{}", usize::from(at) + 1),
            Cmd::UserCommands => "user_commands".into(),
            Cmd::Checksums => "checksums.make".into(),
            Cmd::CheckChecksums => "checksums.check".into(),
        }
    }

    fn label(self) -> String {
        match self {
            Cmd::OpenSearch => "Search commands".into(),
            Cmd::SearchPanes => "Search for pane".into(),
            Cmd::NewPane => "New pane: select from list".into(),
            Cmd::GoUp => "Go up to the folder this one is in".into(),
            Cmd::GoBack => "Go back".into(),
            Cmd::GoForward => "Go forward".into(),
            Cmd::GoHome => "Go to the home folder".into(),
            Cmd::NextFilesPane => "Go to the next Files pane".into(),
            Cmd::PreviousFilesPane => "Go to the Files pane before".into(),
            Cmd::Reload => "Read the folder again".into(),
            Cmd::ToggleHidden => "Show hidden files".into(),
            Cmd::ToggleTags => "Show tags and stars".into(),
            Cmd::ToggleFoldersFirst => {
                "Folders first in this pane, or among the files as the order puts them".into()
            }
            Cmd::FoldersFirstUsual => {
                "Folders first in all panes that do not say for themselves, or among the files"
                    .into()
            }
            Cmd::ToggleFold => {
                "Fold files of the same name into one row in this pane, or list each".into()
            }
            Cmd::Unfold => "Fold: open the row under the cursor, or fold it again".into(),
            Cmd::FoldLead => "Fold: which endings lead a row…".into(),
            Cmd::ParentRow => {
                "Show \"..\" at the top of Files panes, to go up to the folder they are in, or not"
                    .into()
            }
            Cmd::ColumnsForNewPanes => "Use the columns of this pane for new Files panes".into(),
            Cmd::ShowMessages => "Show what the status line said".into(),
            Cmd::Copy => "Copy the selected files".into(),
            Cmd::Cut => "Cut the selected files, to move them".into(),
            Cmd::Paste => "Paste into this folder".into(),
            Cmd::PasteLink => "Paste a link to the copied files into this folder".into(),
            Cmd::PasteHardLink => {
                "Paste a hard link to the copied files: a second name of each".into()
            }
            Cmd::ShowTrash => "Show the trash: put things back, or delete them for good".into(),
            Cmd::EmptyTrash => "Empty the trash…".into(),
            Cmd::ShowSpace => "Show what takes the space in this folder".into(),
            Cmd::ShowRelations => {
                "Show what this file is tied to: tags, notes, events (Relations)".into()
            }
            Cmd::SearchRelations => {
                "Search the relations: notes, photos, highlights and events by their words".into()
            }
            Cmd::ShowMetadata => {
                "Show the metadata of the file: its notes, and what a photo or music says".into()
            }
            Cmd::Eject => "Eject the disk this folder is on".into(),
            Cmd::Trash => "Move the selected files to the trash".into(),
            Cmd::Delete => "Delete the selected files for good…".into(),
            Cmd::Rename => "Rename…".into(),
            Cmd::NewFolder => "New folder…".into(),
            Cmd::NewFile => "New empty file…".into(),
            Cmd::Undo => "Undo the last change to files".into(),
            Cmd::Redo => "Redo the change to files that was undone".into(),
            Cmd::HistoryEarlier => "Go to the change to files made before this one".into(),
            Cmd::HistoryLater => "Go to the change to files made after this one".into(),
            Cmd::ShowHistory => "Show the history: the changes to files, to go back to".into(),
            Cmd::KeepHistory => {
                "Keep the history when ffss closes, for the next time, on or off".into()
            }
            Cmd::KeptFiles => "Kept files: how much room they may take…".into(),
            Cmd::FreeKept => "Free the files kept for Undo".into(),
            Cmd::OpenWith => "Open with a program…".into(),
            Cmd::View => "View the file in a Preview pane".into(),
            Cmd::Edit => "Edit the file in the text editor".into(),
            Cmd::CopyToOther => {
                "Copy the selected files to the folder of the other Files pane".into()
            }
            Cmd::MoveToOther => {
                "Move the selected files to the folder of the other Files pane".into()
            }
            Cmd::CopyTo => {
                "Copy to…: choose the panes, copies or links, and what happens to names \
                 that are there"
                    .into()
            }
            Cmd::MoveTo => {
                "Move to…: choose the panes, and what happens to names that are there".into()
            }
            Cmd::Run => RUN.into(),
            Cmd::Properties => "Properties: size, dates and who may use it…".into(),
            Cmd::OpenAsFolder => "Open the file as a folder, if it is an archive".into(),
            Cmd::Pack => "Pack the selected files into an archive…".into(),
            Cmd::Unlock => "Unlock the archive with its password…".into(),
            Cmd::Select(Select::All) => "Select all".into(),
            Cmd::Select(Select::None) => "Select nothing".into(),
            Cmd::Select(Select::Invert) => "Invert the selection".into(),
            Cmd::Select(Select::SameEnding) => {
                "Select the files whose name ends as the one under the cursor".into()
            }
            Cmd::Select(Select::Kept) => "Select again what was kept".into(),
            Cmd::Select(Select::Rejected) => "Select what is rejected".into(),
            Cmd::Select(Select::Stars(1)) => "Select what has a star or more".into(),
            Cmd::Select(Select::Stars(5)) => "Select what has 5 stars".into(),
            Cmd::Select(Select::Stars(stars)) => {
                format!("Select what has {stars} stars or more")
            }
            Cmd::Rate(Rate::To(Grade::Rejected)) => "Stars: reject the selected files".into(),
            Cmd::Rate(Rate::To(grade)) => match grade.whole() {
                0 => "Stars: take them from the selected files".into(),
                1 => "Stars: give the selected files 1 star".into(),
                stars => format!("Stars: give the selected files {stars} stars"),
            },
            Cmd::Rate(Rate::More) => "Stars: one more for the selected files".into(),
            Cmd::Rate(Rate::Less) => "Stars: one less for the selected files".into(),
            Cmd::RateAdvance => {
                "Stars: go to the next file after giving them with a key, or stay".into()
            }
            Cmd::Only(Some(Select::Stars(1))) => "List only what has a star or more".into(),
            Cmd::Only(Some(Select::Stars(5))) => "List only what has 5 stars".into(),
            Cmd::Only(Some(Select::Stars(stars))) => {
                format!("List only what has {stars} stars or more")
            }
            Cmd::Only(Some(_)) => "List only what is rejected".into(),
            Cmd::Only(None) => "List everything again, whatever its stars".into(),
            Cmd::NotesName => {
                "Notes files: name new ones IMG.xmp, or with the whole name, IMG.CR2.xmp".into()
            }
            Cmd::NotesBoth => "Notes files: make new ones under both names, or under one".into(),
            Cmd::SyncNotes => "Notes files: bring those of the selected files in sync".into(),
            Cmd::Tag => "Tags: give the selected items a tag, or take one off…".into(),
            Cmd::KeepSelection => "Keep the selection, to select it again later".into(),
            Cmd::Jump => "Jump to a folder you go to often, by a few letters…".into(),
            Cmd::FlatView => "Flat view: the files of every folder below this one".into(),
            Cmd::SelectPattern => "Select by pattern, as in *.jpg…".into(),
            Cmd::DeselectPattern => "Deselect by pattern, as in *.jpg…".into(),
            Cmd::Filter => "Filter: list only the names that match a text or a pattern".into(),
            Cmd::FilterExact => {
                "Filter: match the text exactly in this pane, or loosely, its letters in order"
                    .into()
            }
            Cmd::FilterExactUsual => {
                "Filter: match exactly in all panes that do not say for themselves, or loosely"
                    .into()
            }
            Cmd::ClearFilter => "Filter: take it away, with its stars and tag".into(),
            Cmd::OnlyTag(Some(true)) => "List only what has a tag".into(),
            Cmd::OnlyTag(Some(false)) => "List only what has no tag".into(),
            Cmd::OnlyTag(None) => "List everything again, whatever its tags".into(),
            Cmd::ShowTasks => "Show the tasks: what is copied, moved or deleted".into(),
            Cmd::PauseTasks => "Tasks: pause all that run, or let them go on".into(),
            Cmd::QueueCopies => {
                "Copy one at a time: a copy waits for those before it, on or off".into()
            }
            Cmd::VerifyCopies => {
                "Verify copies: read each copy again and compare it, on or off".into()
            }
            Cmd::SearchNames => "Search the names of all your files…".into(),
            Cmd::SearchHere => "Search the names under this folder…".into(),
            Cmd::TerminalHere => "Open a terminal in this folder".into(),
            Cmd::LeaveTerminal => "Leave the terminal: the keys go back to the Files pane".into(),
            Cmd::KeepTerminalText => {
                "Keep what the terminals show when ffss closes, on or off".into()
            }
            Cmd::CloseDoneTerminals => {
                "Close a terminal when its command ends with no error, on or off".into()
            }
            Cmd::Bookmark => "Add this folder to the bookmarks, or take it out".into(),
            Cmd::Bookmarks => {
                "Go to a bookmark by its number or name, or to the folder of another pane…".into()
            }
            Cmd::GoWhenAlone => {
                "Bookmarks: go at once when typing leaves one, or wait for Enter".into()
            }
            Cmd::Recent => "Go to a recent folder…".into(),
            Cmd::GoTo => "Go to a folder by its path…".into(),
            Cmd::Connect => "Connect to a server (SFTP, WebDAV)…".into(),
            Cmd::NewWorkspace => "New workspace".into(),
            Cmd::NewEmptyWorkspace => "New empty workspace".into(),
            Cmd::CloseWorkspace => "Close workspace".into(),
            Cmd::NextWorkspace => "Go to the next workspace".into(),
            Cmd::PreviousWorkspace => "Go to the workspace before".into(),
            Cmd::Workspace(n) => format!("Go to workspace {n}"),
            Cmd::NextTab => "Go to the next tab of this panel".into(),
            Cmd::PreviousTab => "Go to the tab before in this panel".into(),
            Cmd::ResetLayout => "Reset layout of this workspace".into(),
            Cmd::ToggleBar(bar) => bar.label().into(),
            Cmd::Zoom(Step::In) => "Interface: zoom in".into(),
            Cmd::Zoom(Step::Out) => "Interface: zoom out".into(),
            Cmd::Zoom(Step::Reset) => "Interface: reset zoom".into(),
            Cmd::FocusMode => "Focus mode: full screen with only the panes, or back".into(),
            Cmd::Shortcuts => "Keyboard shortcuts…".into(),
            Cmd::VimKeys => "Vim keys: h, j, k, l and the like, on or off".into(),
            Cmd::SearchAll => {
                "Search names: start in all disks, or in your home folder only".into()
            }
            Cmd::SearchReach(reach) => {
                let said = crate::search::reach_label(reach).to_lowercase();
                format!("Search names shortcut: {said}")
            }
            Cmd::SwipeHistory => {
                "Swipe: two fingers go back and forward, or up and down the folders".into()
            }
            Cmd::Themes => "Themes…".into(),
            Cmd::FileTypes => "File types: programs and colours…".into(),
            Cmd::ExportSetup => "Setup: export the layout and all settings to a file…".into(),
            Cmd::ImportSetup => "Setup: import the layout and settings from a file…".into(),
            Cmd::Licences => "Licences…".into(),
            Cmd::ReportIssue => "Report issue or idea…".into(),
            Cmd::AddPane(k) => format!("Add pane: {}", k.label()),
            Cmd::Pane(op) => op.label().into(),
            Cmd::MoveToNewWindow => "Pane: move to a new window".into(),
            Cmd::MoveToMainWindow => "Pane: move to the main window".into(),
            Cmd::ToggleDrawer(edge) => format!("Drawer: show or hide the {}", edge.label()),
            Cmd::MoveToDrawer(edge) => format!("Pane: move to the {}", edge.label()),
            Cmd::ToggleLink => {
                "Pane: lock to the Files pane it shows now, or follow the one last used".into()
            }
            Cmd::ChooseLink => "Pane: choose the Files pane it follows or is locked to…".into(),
            Cmd::PictureZoom(Zoom::Fit) => "Picture: show it whole".into(),
            Cmd::PictureZoom(Zoom::Actual) => "Picture: show it at 100%".into(),
            Cmd::PictureZoom(Zoom::In) => "Picture: zoom in".into(),
            Cmd::PictureZoom(Zoom::Out) => "Picture: zoom out".into(),
            Cmd::PictureTurn(Turn::Next) => "Picture: next page of a PDF".into(),
            Cmd::PictureTurn(Turn::Previous) => "Picture: previous page of a PDF".into(),
            Cmd::ToggleAnchor => {
                "Preview: same zoom and place as the other Preview pane, or on its own".into()
            }
            Cmd::ToggleAsText => {
                "Preview: show a Markdown or XML file as its text, or as a page or a tree".into()
            }
            Cmd::CompareFolders => {
                "Compare the folders of the two Files panes, to make them the same".into()
            }
            Cmd::CompareFiles => {
                "Compare two files line by line: two selected, or under the two cursors".into()
            }
            Cmd::User(at) => crate::usercmds::name(usize::from(at)),
            Cmd::UserCommands => "Your commands: add, change or take away…".into(),
            Cmd::Checksums => "Checksums of the selected files: SHA-256, MD5 and others…".into(),
            Cmd::CheckChecksums => {
                "Check the files that the list of checksums under the cursor names…".into()
            }
        }
    }

    /// A mouse's own back and forward buttons, as in a browser. With the
    /// right button held they show and hide the drawer on their side, and
    /// the middle one the drawer at the bottom.
    fn mouse_defaults(self) -> Vec<MouseShortcut> {
        let plain = |b| vec![MouseShortcut::new(Modifiers::NONE, b)];
        let held = |b| vec![MouseShortcut::new(Modifiers::NONE, b).holding_right()];
        match self {
            Cmd::GoBack => plain(egui::PointerButton::Extra1),
            Cmd::GoForward => plain(egui::PointerButton::Extra2),
            Cmd::ToggleDrawer(Edge::Left) => held(egui::PointerButton::Extra1),
            Cmd::ToggleDrawer(Edge::Right) => held(egui::PointerButton::Extra2),
            Cmd::ToggleDrawer(Edge::Bottom) => held(egui::PointerButton::Middle),
            _ => Vec::new(),
        }
    }

    /// The tabs, under the left hand while the right one is on the mouse:
    /// A and D go to the one on that side, S between them hides them all.
    fn right_defaults(self) -> Vec<KeyboardShortcut> {
        let plain = |key| vec![KeyboardShortcut::new(Modifiers::NONE, key)];
        match self {
            Cmd::PreviousTab => plain(Key::A),
            Cmd::NextTab => plain(Key::D),
            Cmd::ToggleBar(Bar::Tabs) => plain(Key::S),
            _ => Vec::new(),
        }
    }

    fn defaults(self) -> Vec<KeyboardShortcut> {
        let cmd = Modifiers::COMMAND;
        let alt = Modifiers::ALT;
        let ks = KeyboardShortcut::new;
        match self {
            Cmd::OpenSearch => vec![
                ks(Modifiers::NONE, Key::F3),
                ks(cmd | Modifiers::SHIFT, Key::P),
            ],
            // As in a browser and in the file managers of every desktop.
            // In a text box the arrows move the cursor, and these give
            // way: see `keymap::text_box_uses`.
            Cmd::GoBack => vec![ks(alt, Key::ArrowLeft)],
            Cmd::GoForward => vec![ks(alt, Key::ArrowRight)],
            Cmd::GoUp => vec![ks(alt, Key::ArrowUp)],
            Cmd::GoHome => vec![ks(alt, Key::Home)],
            Cmd::GoTo => vec![ks(cmd, Key::L)],
            Cmd::SearchNames => vec![ks(cmd, Key::F)],
            Cmd::Recent => vec![ks(cmd, Key::E)],
            // As `z` and `j` jump in the shells that rank folders so.
            Cmd::Jump => vec![ks(cmd, Key::J)],
            Cmd::FlatView => vec![ks(Modifiers::NONE, Key::F9)],
            Cmd::Bookmark => vec![ks(cmd, Key::B), ks(cmd, Key::D)],
            Cmd::Bookmarks => vec![ks(cmd, Key::G), ks(Modifiers::NONE, Key::F1)],
            Cmd::Reload => vec![ks(cmd, Key::R)],
            Cmd::ToggleHidden => vec![ks(cmd, Key::H)],
            // A desktop window hands these three over as clipboard events,
            // not as keys: see `shortcuts` in `lib.rs`.
            Cmd::Copy => vec![ks(cmd, Key::C)],
            Cmd::Cut => vec![ks(cmd, Key::X)],
            // The second one works when the clipboard of the system
            // holds no text, and Ctrl+V does not arrive.
            Cmd::Paste => vec![ks(cmd, Key::V), ks(cmd | Modifiers::SHIFT, Key::V)],
            Cmd::Trash => vec![
                ks(Modifiers::NONE, Key::Delete),
                ks(Modifiers::NONE, Key::F8),
            ],
            Cmd::Delete => vec![ks(Modifiers::SHIFT, Key::Delete)],
            // F5 to F8 as in the file managers with two panes, but that
            // the first two ask where to.
            Cmd::CopyTo => vec![ks(Modifiers::NONE, Key::F5)],
            Cmd::MoveTo => vec![ks(Modifiers::NONE, Key::F6)],
            Cmd::Rename => vec![ks(Modifiers::NONE, Key::F2)],
            Cmd::NewFolder => vec![
                ks(cmd | Modifiers::SHIFT, Key::N),
                ks(Modifiers::NONE, Key::F7),
            ],
            Cmd::NewFile => vec![ks(cmd | alt, Key::N)],
            Cmd::Undo => vec![ks(cmd, Key::Z)],
            Cmd::Redo => vec![ks(cmd | Modifiers::SHIFT, Key::Z), ks(cmd, Key::Y)],
            Cmd::Properties => vec![ks(alt, Key::Enter)],
            Cmd::Run => vec![ks(cmd, Key::Enter)],
            // With Shift, so that it also works from a terminal.
            Cmd::TerminalHere => vec![ks(cmd | Modifiers::SHIFT, Key::T)],
            // With Shift, as it is pressed in a terminal. Up, out of it:
            // the other arrows show and hide the drawers.
            Cmd::LeaveTerminal => vec![ks(cmd | Modifiers::SHIFT, Key::ArrowUp)],
            Cmd::Select(Select::All) => vec![ks(cmd, Key::A)],
            // The numbers that the programs for photos give stars
            // with, and their X for a photo that is not wanted: here
            // with Ctrl and Alt, since a number alone is typed to jump
            // to a name.
            Cmd::Rate(Rate::To(Grade::Rejected)) => vec![ks(cmd | alt, Key::X)],
            Cmd::Rate(Rate::To(grade)) => (Key::from_name(&grade.whole().to_string()).into_iter())
                .map(|key| ks(cmd | alt, key))
                .collect(),
            // The + and - of the number pad, as in the file managers
            // with two panes. On the other keys + is Shift and =.
            Cmd::SelectPattern => vec![ks(Modifiers::NONE, Key::Plus)],
            Cmd::DeselectPattern => vec![ks(Modifiers::NONE, Key::Minus)],
            Cmd::Filter => vec![ks(cmd, Key::I)],
            Cmd::SearchPanes => vec![ks(cmd, Key::S)],
            Cmd::Shortcuts => vec![ks(cmd, Key::Comma)],
            Cmd::Pane(PaneOp::ToggleMaximize) => vec![ks(cmd, Key::M)],
            Cmd::Pane(PaneOp::SplitDown) => vec![ks(cmd, Key::ArrowDown)],
            Cmd::Pane(PaneOp::SplitRight) => vec![ks(cmd, Key::ArrowRight)],
            Cmd::Pane(PaneOp::Close) => vec![ks(cmd, Key::W)],
            Cmd::CloseWorkspace => vec![ks(cmd | Modifiers::SHIFT, Key::W)],
            Cmd::NewEmptyWorkspace => vec![ks(cmd, Key::T)],
            // As the tabs of a browser, a terminal or an editor.
            Cmd::NextTab => vec![ks(cmd, Key::PageDown)],
            Cmd::PreviousTab => vec![ks(cmd, Key::PageUp)],
            // The same keys with Alt go a level up, to the workspaces.
            Cmd::NextWorkspace => vec![ks(cmd | alt, Key::PageDown)],
            Cmd::PreviousWorkspace => vec![ks(cmd | alt, Key::PageUp)],
            // As a browser goes to a tab by its number.
            Cmd::Workspace(n) => (Key::from_name(&n.to_string()).into_iter())
                .map(|key| ks(cmd, key))
                .collect(),
            // As in a browser: + is Shift and = on many keyboards.
            Cmd::Zoom(Step::In) => vec![ks(cmd, Key::Plus), ks(cmd, Key::Equals)],
            Cmd::Zoom(Step::Out) => vec![ks(cmd, Key::Minus)],
            Cmd::Zoom(Step::Reset) => vec![ks(cmd, Key::Num0)],
            // The arrow that points at the drawer's edge. With Shift, so
            // that a terminal in a drawer is hidden by the keys that
            // showed it.
            Cmd::ToggleDrawer(Edge::Left) => vec![ks(cmd | Modifiers::SHIFT, Key::ArrowLeft)],
            Cmd::ToggleDrawer(Edge::Right) => vec![ks(cmd | Modifiers::SHIFT, Key::ArrowRight)],
            Cmd::ToggleDrawer(Edge::Bottom) => vec![ks(cmd | Modifiers::SHIFT, Key::ArrowDown)],
            // A key by itself that a terminal leaves to the app (see
            // `terminal::leaves`), so that it also works from one.
            Cmd::FocusMode => vec![ks(Modifiers::NONE, Key::F12)],
            // As editors look for a text in all files: Ctrl and F with
            // Shift, beside Ctrl and F for the names.
            Cmd::SearchRelations => vec![ks(cmd | Modifiers::SHIFT, Key::F)],
            // What Ctrl does to the whole interface, Alt does to a picture.
            Cmd::PictureZoom(Zoom::In) => vec![ks(alt, Key::Plus), ks(alt, Key::Equals)],
            Cmd::PictureZoom(Zoom::Out) => vec![ks(alt, Key::Minus)],
            Cmd::PictureZoom(Zoom::Fit) => vec![ks(alt, Key::Num0)],
            Cmd::PictureZoom(Zoom::Actual) => vec![ks(alt, Key::Num1)],
            // The keys that go a page down a list, with Alt.
            Cmd::PictureTurn(Turn::Next) => vec![ks(alt, Key::PageDown)],
            Cmd::PictureTurn(Turn::Previous) => vec![ks(alt, Key::PageUp)],
            _ => Vec::new(),
        }
    }

    fn grabbing_pane() -> Option<&'static str> {
        Some("terminal")
    }

    fn through(key: &KeyboardShortcut) -> bool {
        crate::terminal::leaves(key)
    }

    fn short(self) -> String {
        let short = match self {
            Cmd::OpenSearch => "Commands",
            Cmd::SearchPanes => "Panes",
            Cmd::NewPane => "New pane",
            Cmd::GoUp => "Up",
            Cmd::GoBack => "Back",
            Cmd::GoForward => "Forward",
            Cmd::GoHome => "Home",
            Cmd::GoTo => "Go to",
            Cmd::Reload => "Reload",
            Cmd::ToggleHidden => "Hidden",
            Cmd::Copy | Cmd::CopyToOther => "Copy",
            Cmd::CopyTo => "Copy to",
            Cmd::MoveTo => "Move to",
            Cmd::Cut => "Cut",
            Cmd::Paste => "Paste",
            Cmd::MoveToOther => "Move",
            Cmd::View => "View",
            Cmd::Edit => "Edit",
            Cmd::Rename => "Rename",
            Cmd::NewFolder => "New folder",
            Cmd::NewFile => "New file",
            Cmd::Trash => "Trash",
            Cmd::Delete => "Delete",
            Cmd::Undo => "Undo",
            Cmd::Redo => "Redo",
            Cmd::Properties => "Properties",
            Cmd::OpenWith => "Open with",
            Cmd::Pack => "Pack",
            Cmd::SearchNames => "Find",
            Cmd::Filter => "Filter",
            Cmd::SelectPattern => "Select",
            Cmd::DeselectPattern => "Deselect",
            Cmd::Select(Select::All) => "Select all",
            Cmd::Select(Select::None) => "Select none",
            Cmd::Select(Select::Invert) => "Invert",
            Cmd::TerminalHere => "Terminal",
            Cmd::Bookmarks => "Bookmarks",
            Cmd::Recent => "Recent",
            Cmd::Jump => "Jump",
            Cmd::FlatView => "Flat",
            Cmd::ShowTasks => "Tasks",
            Cmd::ShowHistory => "History",
            Cmd::Shortcuts => "Shortcuts",
            Cmd::FocusMode => "Focus",
            Cmd::Themes => "Themes",
            Cmd::CompareFolders => "Compare",
            Cmd::CompareFiles => "Diff",
            _ => return self.label(),
        };
        short.into()
    }

    fn presets() -> Vec<Preset> {
        vec![Preset::new(COMMANDER, commander())]
    }
}

/// The name of the preset with the keys of the file managers with two
/// panes.
pub const COMMANDER: &str = "Commander";

/// The usual keys, with the function keys as the file managers with two
/// panes have them, since the days of text screens: F3 to view, F4 to
/// edit, F5 to copy to the other pane, F6 to move there, F7 for a new
/// folder and F8 to delete. Each command keeps its other keys: the search
/// of the commands, which gives F3 to View, is on F9 and Ctrl+Shift+P.
pub fn commander() -> Keymap {
    let (none, shift, alt) = (Modifiers::NONE, Modifiers::SHIFT, Modifiers::ALT);
    let ks = KeyboardShortcut::new;
    let mut keys = Keymap::default();
    for (cmd, key) in [
        (Cmd::View, ks(none, Key::F3)),
        (Cmd::Edit, ks(none, Key::F4)),
        (Cmd::NewFile, ks(shift, Key::F4)),
        (Cmd::CopyToOther, ks(none, Key::F5)),
        (Cmd::Pack, ks(alt, Key::F5)),
        (Cmd::MoveToOther, ks(none, Key::F6)),
        (Cmd::Rename, ks(shift, Key::F6)),
        (Cmd::NewFolder, ks(none, Key::F7)),
        (Cmd::SearchNames, ks(alt, Key::F7)),
        // To the trash, as the Delete key: Shift for good, as with it.
        (Cmd::Trash, ks(none, Key::F8)),
        (Cmd::Delete, ks(shift, Key::F8)),
        (Cmd::OpenSearch, ks(none, Key::F9)),
    ] {
        keys.assign(cmd, None, key);
    }
    keys
}

impl Cmd {
    /// What the command does.
    pub fn action(self) -> Action {
        match self {
            Cmd::OpenSearch => Action::OpenSearch,
            Cmd::SearchPanes => Action::SearchPanes,
            Cmd::NewPane => Action::NewPane,
            Cmd::GoUp => Action::GoUp,
            Cmd::GoBack => Action::GoBack,
            Cmd::GoForward => Action::GoForward,
            Cmd::GoHome => Action::GoHome,
            Cmd::NextFilesPane => Action::StepFilesPane { forward: true },
            Cmd::PreviousFilesPane => Action::StepFilesPane { forward: false },
            Cmd::Reload => Action::Reload,
            Cmd::ToggleHidden => Action::ToggleHidden,
            Cmd::ToggleTags => Action::ToggleTags,
            Cmd::ToggleFoldersFirst => Action::ToggleFoldersFirst,
            Cmd::FoldersFirstUsual => Action::ToggleFoldersFirstUsual,
            Cmd::ToggleFold => Action::ToggleFold,
            Cmd::Unfold => Action::ToggleUnfold,
            Cmd::FoldLead => Action::AskFoldLead,
            Cmd::ParentRow => Action::ToggleParentRow,
            Cmd::ColumnsForNewPanes => Action::ColumnsForNewPanes,
            Cmd::ShowMessages => Action::ShowMessages,
            Cmd::Copy => Action::Copy,
            Cmd::Cut => Action::Cut,
            Cmd::Paste => Action::Paste,
            Cmd::PasteLink => Action::PasteLink { hard: false },
            Cmd::PasteHardLink => Action::PasteLink { hard: true },
            Cmd::ShowTrash => Action::ShowTrash,
            Cmd::EmptyTrash => Action::AskEmptyTrash,
            Cmd::ShowSpace => Action::ShowSpace,
            Cmd::ShowRelations => Action::ShowRelations(None),
            Cmd::SearchRelations => Action::SearchRelations,
            Cmd::ShowMetadata => Action::ShowMetadata,
            Cmd::Eject => Action::EjectHere,
            Cmd::Trash => Action::Trash,
            Cmd::Delete => Action::AskDelete,
            Cmd::Rename => Action::AskRename,
            Cmd::NewFolder => Action::AskNewFolder,
            Cmd::NewFile => Action::AskNewFile,
            Cmd::Undo => Action::Undo,
            Cmd::Redo => Action::Redo,
            Cmd::HistoryEarlier => Action::HistoryEarlier,
            Cmd::HistoryLater => Action::HistoryLater,
            Cmd::ShowHistory => Action::ShowHistory,
            Cmd::KeepHistory => Action::ToggleKeepHistory,
            Cmd::KeptFiles => Action::AskKept,
            Cmd::FreeKept => Action::FreeKept,
            Cmd::OpenWith => Action::AskOpenWith,
            Cmd::View => Action::View,
            Cmd::Edit => Action::Edit,
            Cmd::CopyToOther => Action::ToOtherPane { moving: false },
            Cmd::MoveToOther => Action::ToOtherPane { moving: true },
            Cmd::CopyTo => Action::AskCopyTo { moving: false },
            Cmd::MoveTo => Action::AskCopyTo { moving: true },
            Cmd::Run => Action::RunPicked,
            Cmd::Properties => Action::AskProperties,
            Cmd::OpenAsFolder => Action::OpenAsFolder,
            Cmd::Pack => Action::AskPack,
            Cmd::Unlock => Action::AskUnlock,
            Cmd::Select(change) => Action::Select(change),
            Cmd::Rate(rate) => Action::Rate(rate),
            Cmd::RateAdvance => Action::ToggleRateAdvance,
            Cmd::Only(by) => Action::Only(by),
            Cmd::NotesName => Action::ToggleNotesName,
            Cmd::NotesBoth => Action::ToggleNotesBoth,
            Cmd::SyncNotes => Action::SyncNotes,
            Cmd::Tag => Action::AskTag,
            Cmd::SelectPattern => Action::AskSelect { add: true },
            Cmd::DeselectPattern => Action::AskSelect { add: false },
            Cmd::Filter => Action::AskFilter,
            Cmd::FilterExact => Action::ToggleFilterExact,
            Cmd::FilterExactUsual => Action::ToggleFilterExactUsual,
            Cmd::ClearFilter => Action::ClearFilter,
            Cmd::OnlyTag(tag) => Action::OnlyTag(tag.map(|has| match has {
                true => crate::quick::TagIs::Any,
                false => crate::quick::TagIs::None,
            })),
            Cmd::ShowTasks => Action::ShowTasks,
            Cmd::PauseTasks => Action::PauseTasks,
            Cmd::QueueCopies => Action::ToggleQueue,
            Cmd::VerifyCopies => Action::ToggleVerify,
            Cmd::SearchNames => Action::ShowSearch,
            Cmd::SearchHere => Action::SearchHere,
            Cmd::TerminalHere => Action::TerminalHere,
            Cmd::LeaveTerminal => Action::LeaveTerminal,
            Cmd::KeepTerminalText => Action::ToggleKeepTerminalText,
            Cmd::CloseDoneTerminals => Action::ToggleCloseDoneTerminals,
            Cmd::Bookmark => Action::ToggleBookmark,
            Cmd::Bookmarks => Action::OpenBookmarks,
            Cmd::GoWhenAlone => Action::ToggleGoWhenAlone,
            Cmd::Recent => Action::OpenRecent,
            Cmd::GoTo => Action::AskGoTo,
            Cmd::Connect => Action::AskConnect,
            Cmd::NewWorkspace => Action::Shell(Ask::NewWorkspace),
            Cmd::NewEmptyWorkspace => Action::Shell(Ask::NewEmptyWorkspace),
            Cmd::CloseWorkspace => Action::Shell(Ask::CloseWorkspace(None)),
            Cmd::NextWorkspace => Action::Shell(Ask::StepWorkspace { forward: true }),
            Cmd::PreviousWorkspace => Action::Shell(Ask::StepWorkspace { forward: false }),
            Cmd::Workspace(n) => Action::Shell(Ask::Workspace(usize::from(n).saturating_sub(1))),
            Cmd::NextTab => Action::Shell(Ask::StepTab { forward: true }),
            Cmd::PreviousTab => Action::Shell(Ask::StepTab { forward: false }),
            Cmd::ResetLayout => Action::Shell(Ask::ResetLayout),
            Cmd::ToggleBar(bar) => Action::ToggleBar(bar),
            Cmd::Zoom(step) => Action::Zoom(step),
            Cmd::FocusMode => Action::ToggleFocus,
            Cmd::Shortcuts => Action::OpenShortcuts,
            Cmd::VimKeys => Action::ToggleVim,
            Cmd::SearchAll => Action::ToggleSearchAll,
            Cmd::SearchReach(reach) => Action::SetSearchReach(reach),
            Cmd::SwipeHistory => Action::ToggleSwipe,
            Cmd::Themes => Action::OpenThemes,
            Cmd::FileTypes => Action::OpenKinds,
            Cmd::ExportSetup => Action::AskExportSetup,
            Cmd::ImportSetup => Action::AskImportSetup,
            Cmd::Licences => Action::OpenLicences,
            Cmd::ReportIssue => Action::OpenReport,
            Cmd::AddPane(kind) => Action::Shell(Ask::AddPane { kind, into: None }),
            Cmd::Pane(op) => Action::Shell(Ask::Pane { op, tile: None }),
            Cmd::MoveToNewWindow => Action::Shell(Ask::MovePane {
                tile: None,
                to: MoveTo::NewWindow,
            }),
            Cmd::MoveToMainWindow => Action::Shell(Ask::MovePane {
                tile: None,
                to: MoveTo::Main,
            }),
            Cmd::ToggleDrawer(edge) => Action::Shell(Ask::ToggleDrawer(edge)),
            Cmd::MoveToDrawer(edge) => Action::Shell(Ask::MovePane {
                tile: None,
                to: MoveTo::Drawer(edge),
            }),
            Cmd::ToggleLink => Action::ToggleLink,
            Cmd::ChooseLink => Action::ChooseLink,
            Cmd::PictureZoom(zoom) => Action::PictureZoom(zoom),
            Cmd::PictureTurn(turn) => Action::PictureTurn(turn),
            Cmd::ToggleAnchor => Action::ToggleAnchor,
            Cmd::ToggleAsText => Action::ToggleAsText,
            Cmd::CompareFolders => Action::CompareFolders(None),
            Cmd::CompareFiles => Action::CompareFiles(None),
            Cmd::User(at) => Action::RunUser(usize::from(at)),
            Cmd::UserCommands => Action::OpenUserCommands,
            Cmd::Checksums => Action::MakeChecksums,
            Cmd::KeepSelection => Action::KeepSelection,
            Cmd::Jump => Action::OpenJump,
            Cmd::FlatView => Action::ToggleFlat,
            Cmd::CheckChecksums => Action::CheckChecksums,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ffss_ui::keymap::{Keymap, Shortcut};

    #[test]
    fn ids_are_unique() {
        let ids: Vec<String> = Cmd::all().into_iter().map(Cmd::id).collect();
        let set: std::collections::BTreeSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), set.len());
        assert_eq!(Cmd::AddPane(PaneKind::Files).id(), "add_pane.files");
    }

    #[test]
    fn no_two_commands_start_with_the_same_keys() {
        let k = Keymap::default();
        let all: Vec<_> = Cmd::all()
            .into_iter()
            .flat_map(|c| k.shortcuts(c))
            .collect();
        for key in &all {
            assert_eq!(all.iter().filter(|o| *o == key).count(), 1, "{key:?}");
        }
        let up = KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp);
        assert_eq!(k.owner::<Cmd>(&up), Some(Cmd::GoUp));
    }

    #[test]
    fn the_drawers_and_the_tabs_are_at_hand_with_the_right_button_held() {
        use egui::PointerButton::{Extra1, Extra2, Middle};
        let k = Keymap::default();
        for (button, edge) in [
            (Extra1, Edge::Left),
            (Extra2, Edge::Right),
            (Middle, Edge::Bottom),
        ] {
            let chord = MouseShortcut::new(Modifiers::NONE, button).holding_right();
            assert_eq!(k.mouse_owner(&chord), Some(Cmd::ToggleDrawer(edge)));
        }
        for (key, cmd) in [
            (Key::A, Cmd::PreviousTab),
            (Key::D, Cmd::NextTab),
            (Key::S, Cmd::ToggleBar(Bar::Tabs)),
        ] {
            let chord = Shortcut::RightKey(KeyboardShortcut::new(Modifiers::NONE, key));
            assert_eq!(k.mouse_owner(&chord), Some(cmd));
        }
    }

    #[test]
    fn the_commander_preset_has_the_function_keys_of_two_panes() {
        let k = commander();
        let f = |m, key| k.owner::<Cmd>(&KeyboardShortcut::new(m, key));
        let none = Modifiers::NONE;
        assert_eq!(f(none, Key::F2), Some(Cmd::Rename));
        assert_eq!(f(none, Key::F3), Some(Cmd::View));
        assert_eq!(f(none, Key::F4), Some(Cmd::Edit));
        assert_eq!(f(none, Key::F5), Some(Cmd::CopyToOther));
        assert_eq!(f(none, Key::F6), Some(Cmd::MoveToOther));
        assert_eq!(f(none, Key::F7), Some(Cmd::NewFolder));
        assert_eq!(f(none, Key::F8), Some(Cmd::Trash));
        assert_eq!(f(Modifiers::SHIFT, Key::F8), Some(Cmd::Delete));
        assert_eq!(f(none, Key::F9), Some(Cmd::OpenSearch));
        // What gave its key away keeps its others.
        assert_eq!(f(Modifiers::COMMAND, Key::R), Some(Cmd::Reload));
        assert_eq!(f(none, Key::Delete), Some(Cmd::Trash));
        let search = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
        assert!(k.bindings(Cmd::OpenSearch).contains(&search));
        // Still one command to a key.
        let all: Vec<_> = Cmd::all().into_iter().flat_map(|c| k.bindings(c)).collect();
        for key in &all {
            assert_eq!(all.iter().filter(|o| *o == key).count(), 1, "{key:?}");
        }
        assert_eq!(Cmd::presets()[0].name, COMMANDER);
        assert_eq!(Cmd::CopyToOther.short(), "Copy");
    }

    #[test]
    fn the_commander_preset_kept_by_an_older_version_is_still_the_same() {
        // What was written when F5, F6 and F9 were nobody else's: Copy
        // to… and the flat view are not in it.
        let mut old = commander();
        for cmd in [Cmd::CopyTo, Cmd::MoveTo, Cmd::FlatView] {
            assert!(old.is_changed(cmd), "{cmd:?}");
            old.reset(cmd);
        }
        assert_ne!(old, commander());
        let f5 = KeyboardShortcut::new(Modifiers::NONE, Key::F5);
        let f9 = KeyboardShortcut::new(Modifiers::NONE, Key::F9);
        assert_eq!(old.owner::<Cmd>(&f5), Some(Cmd::CopyToOther));
        assert_eq!(old.owner::<Cmd>(&f9), Some(Cmd::OpenSearch));
        let own = ffss_ui::keymap::Presets::default();
        let named = ffss_ui::keymap::current_preset::<Cmd>(&old, &own);
        assert_eq!(named.as_deref(), Some(COMMANDER));
    }

    #[test]
    fn the_bars_start_without_keys_and_the_workspaces_have_their_numbers() {
        let k = Keymap::default();
        for bar in Bar::ALL {
            assert!(k.bindings(Cmd::ToggleBar(bar)).is_empty(), "{bar:?}");
        }
        let nine = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num9);
        assert_eq!(k.owner::<Cmd>(&nine), Some(Cmd::Workspace(9)));
        assert_eq!(Cmd::Workspace(9).action(), Action::Shell(Ask::Workspace(8)));
        // The more keys are held, the earlier a shortcut is tried: Alt
        // with the keys of the tabs is the workspaces'.
        let keys = k.global::<Cmd>();
        let at = |cmd| keys.iter().position(|(c, _)| *c == cmd).unwrap();
        assert!(at(Cmd::NextWorkspace) < at(Cmd::NextTab));
    }
}
