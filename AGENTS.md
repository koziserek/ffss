# Working on ffss

This page is for anyone who changes ffss's code, a person or an AI agent.
It says what a change has to pass, where things are, and which rules a
change has to keep.

ffss is a file manager for Linux, macOS and Windows. It also builds for
an Android tablet with a mouse, a keyboard or a pen, as the desktop's
interface (`crates/ffss-android`, `android/`). It is not built for a
browser, so nothing in it has to work without a file system or without
threads.

## Before you push

```sh
./check.sh    # formatting, clippy with -D warnings, tests
```

`./check-nix.sh` runs it inside the flake's shell, with no rustup needed.
The same gate runs on Linux, macOS and Windows for each pull request
(`.github/workflows/check.yml`); code behind `cfg(windows)` or
`cfg(target_os = "macos")` is only tested there.
`./check.sh` is the gate. The pull request check also builds the Android
package (the `android` job); code behind `cfg(target_os = "android")` is
only checked there, or with `cargo clippy --target aarch64-linux-android`
where the Android NDK's clang is at hand for the C in the program.
`./coverage.sh` says how much of the code the tests run, and fails under
the floor written in it; the pull request check runs it on Linux. A change
that adds tests raises the floor, and none lowers it.
The build is `--locked`: commit `Cargo.lock`
with a dependency change, and run `tools/third-party.py` after it, which
writes the list that Help > Licences shows (`crates/ffss-app/third-party.json`).
A font added to `crates/ffss-ui/assets/fonts` goes into that tool too, with
its licence file beside it.

## The crates

| Crate | What it is | Depends on |
| --- | --- | --- |
| `ffss-core` | Files without a window: listing and ordering a folder, places, previews, opening a file, archives as folders, folders on servers (SFTP, WebDAV) | no other crate here |
| `ffss-ui` | The interface without files: panes, workspaces, windows, commands and shortcuts, the search, themes, fonts, zoom | no other crate here |
| `ffss-term` | A terminal without a window: a shell in a folder, the screen its programs draw, and what a key is sent to them as | no other crate here |
| `ffss-app` | `ffss`: the file manager, made of the three | core, ui, term |
| `ffss-android` | `ffss-app` as the library an Android package starts; empty for every other system | app, core, ui |

Three rules are behind the split:

- **What is done to files lives in `ffss-core`.** The app asks for it
  and shows the result. Logic about files that you are about to write in
  `ffss-app` belongs in the core, where it is tested without a window.
- **`ffss-ui` knows nothing about files or about ffss.** It is given the
  kinds of pane, the commands and the app's name by the app (the traits
  `pane::Kind`, `pane::Pane`, `keymap::Command` and `shell::Host`, and
  `app::set`). A text in it says "the app", never a name.
  Other apps are built on it too, one of them as a page in a browser,
  so it builds for `wasm32-unknown-unknown` (the pull request check
  tries that): what a page lacks, as folders, threads and the system's
  clock, is asked for behind `cfg(not(target_arch = "wasm32"))`, and the
  time is taken from `web_time`.
- **Only `ffss-term/src/engine.rs` names the terminal library**
  (`alacritty_terminal`). The app sees the crate's own `Session`,
  `Screen` and `Said`, so another library can take its place without a
  change outside the crate.

Each module starts with a `//!` comment that says what it does and why.
Read it before changing the module, and keep it true.

`unsafe` is refused in `ffss-term` and `ffss-app` (`forbid`), and in
`ffss-core` and `ffss-ui` outside the functions marked
`#[allow(unsafe_code)]`, which are the calls into the system and into
the AV1 decoder. Before adding one, look for a safe call that does the
same. If there is none, mark the smallest function that holds it, and
say above each block why it is sound, in a comment that starts with
`SAFETY:`. The gate fails on a block without one.

In `ffss-core/src`: `list.rs` (a folder's entries and their order),
`pattern.rs` (a pattern such as `*.jpg` that names are held against, for
the filter of a list and for selecting), `only.rs` (what a copy with a
name filter takes: the files that match, and the folders that hold one),
`places.rs` (home, its folders, the disks, the shares of other machines
that are mounted, the parts of a path),
`preview.rs` (the start of a file as text, a picture, or bytes; in
`preview/`, `decode.rs` tells the kinds of picture apart and reads them,
`avif.rs` reads an AVIF file in a second ffss, as the decoder ends the
whole program over some damaged files, `raw.rs` finds the picture a camera put
in its raw file, `code.rs` says what each part of a text is in its
language, `markdown.rs` reads a Markdown file as a page and says where
its links lead, `xml.rs` reads an XML file as a tree, `pdf.rs` draws
a page of a PDF file as a picture),
`guard.rs` (runs a library that reads files others made so that its panic
over a damaged one is a file that cannot be read),
`open.rs` (the system's usual program, or one the user names),
`mime.rs` (the type of a file as the desktops of Linux name it, read
from their tables), `by_kind.rs` (a table of the user's that says
something by the kind of a file: the program that opens it, the colour
of its name), `desktop.rs` (a `.desktop` file, and the command it
says to run with files), `offers.rs` (what the desktop offers for
files: the programs that open their kind, and the actions of KDE
Plasma's service menus),
`host.rs` (running a program on the system from inside a Flatpak),
`run.rs` (a file that is a program, and what a Terminal pane starts
to run it, and starting an application of macOS),
`shells.rs` (what the shell of a Terminal pane is doing: the folder it
is in and the program in front, asked of `/proc` or, from a Flatpak, of
the system),
`info.rs` (what the Properties show), `size.rs` (sizes as text),
`hardlinks.rs` (how many names a file has, and where the others are),
`tags.rs` (the tags, the stars and the comment that other programs
noted on a file, read from its extended attributes, and giving it
stars and tags; a photo's tags are its keywords as well), `xmp.rs` and `sidecar.rs` (the notes file beside a photo, as
`IMG.xmp`: the stars, the label, the title, the description and the
keywords in it, changed where they stand with every other byte kept,
and two notes files of one photo kept in sync), `folded.rs` (the files
of one name as one row),
`ops.rs` (copy, move, trash, delete, rename one or many, new folder or
file, links, permissions, dates, owner, and putting things back, each a
`Job` that says how far it is, can be paused and stopped, and whose
`Outcome` says which job undoes it), `kept.rs` (the files a copy or a
move replaces, kept in a hidden folder of their disk so that the change
can be undone, and taken away when a later run starts), `history.rs` (the changes of one
run as a tree of steps: which job is next on the way to a step, for
Undo, Redo and going to another branch), `journal.rs` (that tree kept in
a file for the next run, when the user wants it), `trashed.rs` (what is in the trash,
and taking things out of it), `disks.rs` (the room of a disk, whether a
copy fits on the disks it goes to, and ejecting one), `admin.rs` (a job done as the administrator, by a second
ffss that the system starts after asking for the password), `copy.rs`
(the bytes of a copy: the fastest way each
system has to copy a file, the workers that copy the files of a folder,
when a copy is made to reach the disk, what a copy keeps beside the
bytes (extended attributes, holes, hard links), and reading a copy
again to check it), `noted.rs` (what a move that has to copy has
copied, so that only that is taken away where it came from), `hardlinks.rs` (how many names a file
has, and where the others are), `index.rs` (every name under a folder
in one table in memory: the search for a part of a name, the size of a
folder, the other names of a file; in `index/follow.rs` the thread that
keeps the table in step with the disk, in `index/change.rs` what it
changes a table with, in `index/inotify.rs` how Linux tells what
changed, in `index/used.rs` a folder as a tree of its largest parts,
which a picture of its room is drawn from, in `index/query.rs` what a search
can ask of a name: words, patterns, a regular expression, a part of the
path, limits on size, date and kind, any of them turned round or one
of several, in `index/look.rs` the look through the rows for it, the
order of what was found and where in a name what was typed is, in
`index/fold.rs` a name without the marks on its letters, and in
`index/close.rs` the names that are close to a word that is in none),
`meta.rs` (what a photo says of how it was taken and a piece of music
of what it is, read only; the only module that names `exif` and
`lofty`),
`relations.rs` (the Relations pane's graph: photos, notes, PDF
highlights, events, the photos of digiKam and Apple Photos libraries,
the calendars of calendar programs and of web addresses, and the
highlights of e-books read from the sources the user chose, tied by their tags, their links
and their days, kept in memory behind the `Store` trait so that a
database can take its place; in `relations/`, `notes.rs` reads a vault
of Markdown notes, `pdf.rs` the highlights and notes added to PDF
files, `ics.rs` calendar files, `library.rs` the databases of digiKam
and Apple Photos, `calendars.rs` the calendars Thunderbird, Evolution
and Apple Calendar keep in step with accounts (read from their own
files, so that no password is asked for) and calendars fetched from an
address, `books.rs` the highlights calibre, KOReader, Apple Books and
Kobo readers keep of e-books, `cache.rs` keeps on disk what each file said so that
only the files that changed are read again, `watch.rs` hears when the
files of the sources change, `matching.rs` says which names of
different sources are one tag, as the user matched them, and holds
two lists of names against each other with offers, by how the names
are written or by their things being on the same days, `search.rs`
looks for words among the things: what was typed as what is asked, the
text kept of each thing for it (a note's body, a description, a
caption, a highlight's words; never a whole PDF file), how much a
word counts by where it is found, and the share of a score that goes
along a tie to what was not found itself; the graph is
put together from what was read (`assemble`) apart from the reading
(`gather`), so that a change of the matching reads no file),
`sqlite.rs` (reads SQLite database files, and the log beside them,
written from the file format sqlite.org describes: read only, from a
copy in memory, never locking or writing the file another program
keeps; the libraries of photo programs are read with it),
`contents.rs` (looking for a text
inside the files a search found, read from the disk when it is asked
for), `compare.rs` (two folders held against each other, and the copies
that make them the same), `diff.rs` (two files held against each other
line by line; the only module that names `similar`), `frecency.rs` (the folders gone to, ranked by how
often and how lately), `flat.rs` (the files of many folders as one
listing, each named by its path from the folder that holds them: of a
folder and all below it, or what a search found), `checksum.rs` (checksums of files, made and
checked against a list), `rename.rs` (new names
for many files by a rule, or one to a line), `report.rs` (what a copy
into one or several folders did, as a text: how much went where, the
names that were there and what happened to each, what went wrong), `usercmd.rs` (the
user's own commands: a line for the shell with marks for the files, and
running it).

Also there, `archive.rs` and `archive/`: archives as folders. A path
may go on past an archive (`/home/anna/photos.zip/2026/a.jpg`), and
`list.rs`, `preview.rs` and `ops.rs` ask `archive` about a path that is
not on the disk. `read.rs` reads each kind, `iso.rs` and `xar.rs` the
two that no library reads well. `edit.rs` has what a change to an
archive is (`Edit`) and what is the same for every kind that can be
changed; `zip.rs`, `tar.rs` and `seven.rs` write each of those kinds.
`lock.rs` keeps the passwords of locked archives and notes which
archive asked for one, and `jobs.rs` carries out the jobs that an
archive is part of. The archives
the tests read are in `ffss-core/tests/archives`, made by the usual
program for each kind.

And `remote.rs` and `remote/`: folders on servers. A path may name a
server (`sftp://anna@nas.local/srv/a.jpg`, a path whose first part is
`sftp:`), and `list.rs`, `preview.rs`, `info.rs` and `ops.rs` ask
`remote` about it before they ask the disk. `remote.rs` has what a
server must be able to do (`Backend`), the connections that are held,
and what signing in can ask for (`Need`, `Ask`, `Answers`). `sftp.rs` and
`webdav.rs` are the kinds of server (`webdav/server.rs` is a WebDAV
server for its tests), `ssh_config.rs` reads `~/.ssh/config`,
`jobs.rs` carries out the jobs that a server is part of, and
`test_server.rs` serves a folder of this machine as `test://name/…` so
that tests need no server. `tests/sftp_live.rs` tries a real one, named
by `FFSS_SFTP`, and is not run otherwise.

In `ffss-ui/src`: `pane.rs` and `shell.rs` (what a pane is and how one is
drawn in the tree), `desk.rs` (the workspaces and windows), `layout.rs`
(changes to a tree), `windows.rs` (panes in windows of their own),
`drawers.rs` (panes that slide in from an edge of the main window),
`app.rs` (the app's name, version and icon, given by the app),
`keymap.rs` (the keys of the commands, and presets of them),
`shortcuts.rs`, `keybar.rs` (the bar of the function keys),
`palette.rs` (the search), `numbered.rs`
(a list to pick from by number, as the bookmarks are), `theme.rs`,
`themes.rs`, `fonts.rs`, `ui_zoom.rs`, `long_list.rs`, `widgets.rs`,
`messages.rs`, `crash.rs`, `diagnostics.rs`, `report.rs` (Help > Report
issue or idea…: an issue for GitHub, written with the user and sent by
them), `folders.rs`, `bars.rs` (the edges of the screen that Android
keeps for its own bars, and the strip under its top bar that the status
line goes in), `pen.rs` (a pen's hover and side buttons, and a mouse's
buttons and wheel, on Android, which the window library leaves out),
`touch.rs` (a finger on Android: a slide scrolls, a hold then a move
drags, a hold then a lift opens the menu),
`wl_dnd.rs`
(paths dragged to and from other programs on Wayland, which the window
library leaves out), `swipe.rs` (two fingers moved sideways on a
touchpad, with Ctrl held or not, as a way back and forward), `grip.rs` (the handle a row of a
list is moved by), `code_editor.rs` (a box that code is written in: the
app says what each part of the text is and what can follow at the
cursor, the editor colours it, lists the suggestions, underlines what is
wrong and finds and replaces), `table.rs` (a table of rows and columns
of text that draws only the cells in sight: cells picked and copied,
rows ordered by a heading, columns made wider, moved and hidden, with
what the user set up in a `TableState` the app keeps), `testpane.rs` (a
kind of pane for this crate's own tests).

In `ffss-app/src`: `lib.rs` (the window, its menus and bars),
`commands.rs` (every command), `clipboard.rs` (lists of files on the
system's clipboard), `state.rs` (what panes share, the folders
read in the background, and the tasks on files), `panes.rs` (the kinds
of pane), `search.rs` (the Search pane: the search that runs beside
the window, the table of what it found, and the searches the user
saved and used lately), `picture.rs` (how a picture lies in a Preview pane, zoomed and
moved, and how panes anchored to one another share that),
`rich.rs` (what a Preview pane draws of a text that is more than its
letters: code in colours, a Markdown page and the way gone by its
links, an XML tree),
`checksums.rs` (the Checksums window),
`usercmds.rs` (the window of the user's own commands, and their names
for the command search), `compare.rs` (the Compare pane: two folders made the same, two files
line by line),
`copyto.rs` (Copy to… and Move to…: the dialogue that asks which panes
what is selected goes to, as copies or links, and what happens to names
that are there, which names go, and whether each disk has the room;
the tasks of one such copy held together until the last is over, and
the window of its report),
`space.rs` (the Space pane: where the rings and the boxes of a folder's
parts lie, and drawing them),
`relations.rs` (the Relations pane: the sources it reads, what is tied
to one thing drawn as two rings around it, everything dated on a
timeline that can be sliced to some days, travelling between them, and
saying that two tags are the same one, which is kept once for the app,
and the search box: what is typed goes to the middle with what was
found round it and listed beside it),
`metadata.rs` (the Metadata pane: the tags and notes of the file or
folder under the cursor to type, what its Properties say, and what a photo or music says of itself, read beside
the window),
`restore.rs` (the state kept between runs read part by part, so that a
part that cannot be read does not take the others with it, a copy
kept of a file that could not be read in full, and the file of the last
start put back where the newest was not written whole),
`setup.rs` (the whole setup written to one file and taken from one: the
format of the file, reading it part by part, and the window for both),
`files.rs` (the Files pane), `quick.rs` (the quick filter of a Files
pane: its bar, a text matched loosely or exactly, the stars and a tag,
read for the whole folder only when the filter asks), `flat.rs` (a Files pane that lists the
files of many folders in place of its folder's: the flat view, and what
a search sent to it), `tags.rs` (the tags of the files a Files
pane shows, read beside the window for the rows that are drawn), `licences.rs` (the Licences window and the
list of components behind it), `kinds.rs` (the programs and the colours the user has for kinds of
file, and the File types window that changes them), `vim.rs` (what the vim keys of the Files
pane mean, for the user who turned them on), `dialogs.rs` (the questions
asked before files change, and the Properties), `terminal.rs` (the Terminal pane: the grid,
its keys and its mouse, and the shells that run).

In `ffss-term/src`: `lib.rs` (what a screen and a cell are), `engine.rs`
(the session, made of the terminal library), `keys.rs` (the bytes of a
key, of pasted text and of the mouse).

## The app

- **Panes.** The window is an `egui_tiles` tree of panes, and any pane
  can become any other kind from its header. A new view is a new
  `PaneKind` in `panes.rs`, not a window or a mode.
- **State.** `state.rs` holds what panes share. A pane draws and asks: it
  queues an `Action` instead of doing the work while it draws.
- **Never hold up the window.** Reading a folder or a file, and later
  copying, moving and deleting, happen in the background and arrive over
  a channel. A folder can be on a slow disk or a network. Show progress
  and a way to cancel for anything long.
  A folder's names are shown first and its sizes and dates as they are
  asked for (`list::read_in_steps`). The places and the watching of
  folders are on threads too: a drive or a network disk that does not
  answer must never stop a list from showing.
- **Commands.** Add a new one to `commands::Cmd`, so that it is in the
  command search (F3) and can be given a shortcut, as well as to its menu
  or button.
- **Theme and font.** A new colour is a new `Slot` in `theme.rs`, if any
  app could draw the thing. A colour of something only one app draws is
  a slot that app names (`theme::AppSlot`, `theme::set_app_slots`). Take
  colours from `theme::colors(ctx)` and egui's visuals, never a literal
  in a pane. Names, sizes and dates of files are drawn in
  `fonts::list_font`, which is a font of its own in the IBM Plex choice. Check a new layout in dark, in light and in Terminus 16.
  An app with a Terminal pane sets fonts with `fonts::apply_with_terminal`;
  `fonts::apply` leaves the terminal's symbol and emoji fonts out, for an
  app that has none.
- **A file is opened through `AppState::open`**, which asks the user's
  table of programs first (`kinds.rs`). A name in a list gets its
  colour from `Kinds::tints`, asked once for a list in a frame; it
  never asks the disk.
- **Long lists in menus** go through `long_list.rs`, which scrolls them
  and lets them be typed into.
- **Folders on screen are watched** (`notify`, in `state.rs`) and read
  again when they change, with a pause between two reads of a folder
  that keeps changing. So a pane never needs to ask for a reload after
  it changed something. A folder on another machine
  (`places::is_remote`) is also read again every few seconds, since
  nothing tells what is changed there from elsewhere.
- **Never ask the disk what the table of names knows, and never trust
  the table with a file.** `AppState::names` holds an `index::Index` of
  the home folder, read in the background and kept in step with the
  disk from then on (`index::Follow`).
  Show what it says (a search, a folder's size, a file's other names),
  and ask the disk about a path before acting on it: the table can be
  behind. A search is one pass over all names (`index::find`, which
  also orders what it found, and `Index::matching` for the rows as
  they lie); do not add a second structure that has to be kept in step
  with them. It runs on a thread of its own (`search.rs` of the app),
  never while a pane draws. What is in files is
  never kept: `contents.rs` reads the files when a search asks.
- **A table of names changes while it is looked at.** Its columns are
  behind a lock: take them once (`Index::table`) for one pass over the
  rows, and never hold them while the disk is read. A row keeps its
  number, new rows come at the end, and a row whose name went stays,
  marked `GONE`: whatever goes through the rows passes over those.
  Only `index/change.rs` changes a table, and only on what the disk
  said just before (`index/follow.rs`).
- **A flush costs more than a copy.** `copy.rs` makes a file reach the
  disk only where it is lost otherwise: before it replaces another, and
  before a move takes away where it came from. Keep that when adding a
  job that writes files.
- **One job changes an archive at a time.** A job that writes one takes
  `archive::Hold` first, or two that run together lose the changes of
  one of them.
- **The window does not wait for a disk.** What a click has to know from
  one is asked with `state::soon`, which gives up when the disk does not
  answer. What takes longer is a thread that sends an `Arrived`.
- **Order by a key, not by comparing names.** `list::name_key` gives the
  bytes a name is ordered by; work it out once for each entry.
- **Changes to files** are a `Job` in `ffss-core`'s `ops.rs`, started
  with `AppState::start`, so that each is a task that shows its progress
  and can be stopped. Nothing replaces a file without a question first,
  and a file is only ever replaced by a rename of a whole copy over it
  (`part_name` and `put_in_place` in `ops.rs`), never by writing into
  it. Where nothing should be there yet, rename with `ops::rename_new`,
  which fails when something came there meanwhile; `std::fs::rename`
  replaces it. The one exception is a file with other names (hard links) that the
  user asked to have written into (`How::into`, `copy::write_into`): it
  stays the same file, so that its other names get the new content. The
  whole copy is made beside it first and stays until the file reached
  the disk, and the job cannot be undone. A new job that can be undone sets `Outcome::undo`, and the job it
names there sets it too, to what does the change again: Redo runs that.
Each task that changed something becomes a step of `AppState::history`.
The History pane (`history.rs` of the app) draws `History::rows` and
goes to a step with `Action::HistoryGo`. When the user has the history
kept (`AppState::keep_history`), `journal.rs` of the core writes it
after each change and reads it when the app starts; the runs whose
kept files it needs are spared by `kept::sweep` and taken on with
`kept::adopt`.
A job that replaces or makes files takes a `kept::Keeper` along: it
keeps what is replaced (`keep`), is told what is made and moved, and
names the undo. `History::make_room` lets go of kept files over the
user's limits (`kept::Limits`), which the app asks for only while no
task runs. Nothing is kept until `kept::set_root` says where, which
only `main.rs` does: a test says its own folder. A job looks
  whether it was asked to stop with `Progress::stopped`, and often:
  that is also where a paused job waits.
- **Names are bytes.** A name on Linux need not be UTF-8. Make a path to
  an entry with `Entry::path_in`, which keeps the name as the disk has
  it; `Entry::name` is only for showing.
  The tests do not move anything to the trash, since that would land in
  the trash of whoever runs them: after a change to it, run
  `FFSS_TRASH=1 cargo test -p ffss-core --test trash_live`, with
  `XDG_DATA_HOME` set to a folder of your own to keep your trash out of
  it.
- **Nothing runs with more rights than the user.** What the system
  refuses is offered as a job for the administrator (`admin.rs`): the
  system asks for the password and starts a second ffss for that one
  job. A new job says in `admin::allowed` and `admin::again` whether
  and how it can be done that way. Never ask for a password in ffss.
- **A path can lead into an archive.** Ask `ffss_core::archive` whether
  something is there (`exists`, `is_folder`), not `Path::exists` or
  `is_dir`, wherever the path may be one the user went to. ZIP, 7z
  and TAR archives can be changed (`Format::writable`), the other kinds
  not; `Listing::archive` says so for a folder that is shown. A new
  kind that can be changed gets a file beside `zip.rs` that goes
  through the old archive, asks `edit::Plan` what stays, and writes
  the rest with `edit::bring_in`.
- **An archive can be locked with a password.** Whatever reads one
  takes a `lock::Lock` along, and says `Lock::refuse` when the archive
  wants a password or another one. The app asks the user
  (`archive::asked_since`, `archive::unlock`); a password is kept in memory
  only, and never written into an error or a log.
- **A path can name a server.** Ask `ffss_core::remote::is_inside`
  before handing a path to the system or to another program, and use
  `places::parent`, not `Path::parent`, to go up. Nothing is asked of a
  server on the thread of the window: `remote::connect` is called on a
  thread, and what it needs (`Need::Ask`) comes back as a dialog. A new
  kind of server is a `Scheme` and a `Backend`; the jobs and the app
  need no change. What is typed to sign in is kept in memory only.
- **No library that needs a system library.** Every kind of archive and
  of picture is read by Rust code, so that ffss builds the same on each
  system and with Nix. Check `cargo tree` for a `-sys` crate that builds
  C before adding one. `rav1d`, which decodes AVIF, is built without its
  `asm` feature for that reason: with it, it needs an assembler.
- **Pictures are decoded a few at a time, in the background**
  (`Slot` in `state.rs`), and a decoder is only started for a picture
  that a Preview pane still shows. A Preview pane reads the files
  before and after the cursor once its own is read
  (`AppState::read_ahead`), and the few shown last are kept
  (`KEPT_PREVIEWS`). A picture is decoded once: its preview and its
  pixels for a closer look come from the same decoding
  (`preview::read_keeping`). The pictures the tests read are in
  `ffss-core/tests/pictures`. The decoders are built optimized in a
  debug build too (the workspace's `Cargo.toml`): without that, one
  picture takes a minute.
- **Only `preview/code.rs` names the libraries that read code**
  (`syntect` and the grammars of `two-face`), only `preview/markdown.rs`
  the one that reads Markdown (`pulldown-cmark`), and only
  `preview/xml.rs` `roxmltree` for a preview (`xmp.rs` names it too,
  to find where a note stands in a notes file). What they give
  (`code::Code`, `markdown::Page`, `xml::Tree`) is made on the thread
  that reads the file, and the app only draws it. A part of code gets
  its colour from a `Slot` of the theme (`theme::CodeColors`), never
  from a colour scheme of a library. `syntect` is built with
  `fancy-regex`, which is Rust: its other choice builds a C library.
- **A long text is drawn by its rows.** The text and the tree of a
  Preview pane lay out only the lines on screen, and a page passes over
  the blocks that are not (`rich.rs`): a file of a megabyte must not
  make each frame slower.
- **Tags are asked for one file at a time.** Reading them is a question
  to the disk for each file (`ffss_core::tags`), so ask for the rows
  that are drawn (`tags::Read` in the app), never for a whole folder or
  for the table of names. The one exception is the quick filter
  (`quick.rs`), once the user asks it for stars or a tag: then the
  folder is read on a thread of its own, once for each reading of it.
- **Errors** go to the status bar through `AppState::error`.
- **Kept between runs** (layout, workspaces, shortcuts, theme): give a
  new saved field a default, or every user's saved state stops loading.
  eframe keeps it as RON, and serde reads a pane through a value of no
  type first (`tag = "kind"`, `flatten`), where a newtype such as a
  `TileId` written as `(7)` cannot be read: keep one in a pane as its
  bare number (`tile_number` in `panes.rs`), and test that a pane holding
  it reads back from `ron`.
  What the user chose also goes into the setup that Edit > Export setup
  writes (`setup.rs` of the app): add it to the section it fits, as a
  field that may be missing, so that a file from before still reads.
  What belongs to one machine or one run stays out of that file.
- **Code is edited in `code_editor::CodeEditor` and rows of text are
  shown in `table::Table`**, both of `ffss-ui`, not in a text box or a
  table made for one pane. Neither knows a language or where the rows
  come from: what reads a language stays in the app or in `ffss-core`
  and gives the editor its `Span`s.
- **UI tests** are in `crates/ffss-app/tests/ui.rs`, driven through
  AccessKit with `egui_kittest`; no display is needed. They find widgets
  by their label, so a label is part of the test. A new pane or dialog
  gets a test that drives it.

## Releases and packaging

The README says how to make a release. What a change may have to touch:

- `release-nix.sh` merges, checks, sets the version and builds the Linux,
  Windows, macOS and Android files, all from the flake's shells on Linux. It adds
  a `<release>` to `crates/ffss-app/assets/linux/*.metainfo.xml` when it
  sets the version; do not set versions by hand.
- `release-flatpak.sh` and `packaging/flatpak` make the Flatpak. A new
  permission in the manifest needs a reason in the README, since Flathub
  asks for one.
- `packaging/msix` makes the package for the Microsoft Store
  (`STORE.md` there). A new capability in its manifest needs a reason
  in `STORE.md`, since the Store asks for one. After a change to the
  icon, run `assets.sh` there too.
- The icon is drawn by `crates/ffss-app/assets/icon/draw.py`, and
  `make.sh` there makes the files that are built in. Commit what both
  wrote.
- macOS's `Info.plist` and Windows's `ffss.rc` are in
  `crates/ffss-app/assets`.
- `android/build.sh` makes the Android package, which `release-nix.sh
  --publish` adds to each release, and `android/key.sh` the key that
  signs it; `android/` also holds the Java activity, which passes
  on the pen, the edges of the screen and the three-finger tap for the
  keyboard on the screen.

## Words

One plain style runs through the interface, the errors, the comments,
the documentation and the commit messages. Follow it.

- Say what happens to the user's files, in short sentences and common
  words.
- An error names the thing (the file, the folder, the disk) and says
  what to do about it.
- Use the interface's own names: folder, file, place, pane, workspace,
  cursor.
- A commit subject is a sentence about the behaviour ("Show the folder
  under the cursor in the Preview pane"); the body says what changed for
  the user and why.

## Never

- **Nothing is deleted for good without the user saying so.** Deleting
  goes to the system's trash unless the user asked for more.
- **No code from another file manager or any other project.**
  Reimplement from documented behaviour.
- **No test is skipped or removed to get a pass.**
