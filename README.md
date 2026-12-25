# ffss

A file manager for Linux, macOS and Windows that takes the shape you
give it. Written in Rust with egui.

Most file managers decide for you what a file manager looks like: two
panes, or three columns, or a tree beside a list. ffss decides nothing
of the kind. Its window is made of panes, and you say how many there
are, what each one shows and where it lies. The same goes for the keys,
the mouse, the colours, the font and the programs that open your files.
What you see the first time it starts is one way to begin. None of it
is how it has to stay.

Three things it does that a file manager seldom does:

- **A search that knows every name already**, in the way of `locate`,
  `plocate` and Everything. ffss reads the names of all your files
  beside the window and keeps them in memory, so a search lists what
  it finds as you type: by a part of a name, a pattern, a regular
  expression, size, date and kind, with the best fit first and names
  that are nearly right after it. What was found goes into a Files
  pane to be copied, renamed or deleted as one. See
  [The names of all your files](#the-names-of-all-your-files).
- **Looking through photos and choosing among them**, after Geeqie. A
  photo and its raw file are one row, a key gives it stars or rejects
  it, and the cursor can go on to the next. The stars are kept in the
  XMP file beside the photo, where Lightroom, darktable and digiKam
  read them. Two Preview panes show two photos at the same zoom and
  place, and the Metadata pane says how a photo was taken and takes a
  title and tags. See [Pictures](#pictures),
  [Files of the same name as one row](#files-of-the-same-name-as-one-row),
  [Tags and stars](#tags-and-stars) and
  [The Metadata pane](#the-metadata-pane).
- **A picture of what takes the space**, after Filelight. A folder is
  drawn as rings, each folder and file as wide as its share, with
  boxes in boxes and a list with bars as the other two ways. The sizes
  come from the names that are in memory, so there is nothing to wait
  for. See [What takes the space](#what-takes-the-space).

## Make it yours

- **Any layout.** A pane can become any other kind from its header, be
  split to the right or down, stacked as a tab, dragged somewhere else,
  maximized, or taken out into a window of its own for a second
  monitor. Open as many of a kind as you need: four Files panes, a
  Preview for each, two terminals.
- **Any number of workspaces.** Each has a name and a layout of its
  own. The three that ffss starts with are examples: keep them, change
  them, or close them and build your own from an empty window. See
  [Workspaces](#workspaces).
- **Three drawers** at the edges of the window, for the panes you want
  now and then and in every workspace. See [Drawers](#drawers).
- **Every key is yours.** Each command can have any keys, and as many
  as you like. A whole set of keys is kept under a name, to take
  again whenever you want it. See [Your own keys](#your-own-keys).
- **The mouse too.** The middle button and the side buttons run
  commands, alone or with Ctrl, Shift or Alt. Hold the right button and
  press a key or another button, and that is one more shortcut. See
  [The mouse](#the-mouse).
- **Keys of other file managers.** A Commander preset with a bar for F1
  to F10, and the letters of ranger, lf and yazi, for hands that learnt
  them elsewhere. Both are off until you ask for them.
- **A terminal that shares the keys your way.** For each command you say
  whether its keys still work while a terminal has them, or go to the
  program in it. See [The terminal](#the-terminal).
- **Twenty themes and your own.** Each of a theme's 52 colours can be
  changed, down to the colours of the terminal and of code, and a theme
  travels as text to whoever you want to give it to. Four fonts, one of
  them with sharp pixels, and a zoom for the whole interface. See
  [Themes, fonts and zoom](#themes-fonts-and-zoom).
- **Your programs and your colours for each kind of file.** `*.jpg`
  opens in the program you name, and names that end in `.rs` are
  orange in every list, if that is what you want. See Edit > File
  types… under [Working with files](#working-with-files).
- **As bare as you like.** The status bar, the workspace bar, the tab
  bars and the toolbars each go away with a tick, and focus mode leaves
  only the panes. Kinds of pane you never use can be taken off the
  menus, and columns of a list hidden.
- **All of it in one file.** Everything above is written to
  `ffss-setup.json` and read again on another machine, whole or part by
  part. See [The setup in a file](#the-setup-in-a-file).

## Workspaces

A workspace is a layout with a name: some panes, and where each of them
lies. So that the window is not empty the first time, ffss starts with
three:

- **Browse**: Places, Files, and a Preview with Tasks and Messages as
  tabs beside it.
- **Columns**: the parent folder, the folder, and what is under the
  cursor, side by side.
- **Two panes**: Places and two Files panes.

These are three examples, not the three ways to use ffss. You can work
in one of them, change it until nothing of it is left, or close all
three and never see them again. A single Files pane that fills the
window is a workspace. So is one with four Files panes in a square, a
Preview locked to each, the Space pane in a tab, two terminals below
and the tasks in a drawer. ffss sets no number of panes for a workspace
and no number of workspaces.

- The ➕ after the last workspace makes a new one as a copy of the one
  that shows. A right-click on it makes an empty one, to build from
  nothing: right-click in it to add the first pane.
- A double click on a workspace's name renames it, and its right-click
  menu closes it.
- The ☰ of a pane splits it, makes it a tab, maximizes it, merges it
  with the panel beside it, and moves it to another window or a drawer.
  Drag the ☰ to put the pane somewhere else, and drag the line between
  two panes to give one more room.
- A right-click on a tab gives it a name of your own, so that three
  Files panes can be "Photos", "Backup" and "Inbox".
- Ctrl+1 to Ctrl+9 go to a workspace, and Ctrl+S finds one, or any
  pane in any of them, by name.

Each workspace is kept as you left it, with every pane and the folder
it showed, for the next time ffss starts.

## Drawers

The main window also has three drawers, at its left, right and bottom
edge, that slide in when asked for and out again, and push the
workspace aside while they show. A drawer is laid out as a workspace is:
its panes split, stack as tabs, maximize and merge from the same ☰ menu,
and when it slides in again, commands act on the pane used there last. Ctrl+Shift with the arrow that
points at an edge shows or hides its drawer; View > Show or hide has the same ticks.
A pane goes into a drawer from its ☰ menu ("Move to left drawer"), and
an empty drawer offers the kinds of pane to start with. A drawer is there
whichever workspace shows, and in focus mode. A Terminal in the bottom
drawer takes the keys as it slides in, so the keys that show it are
followed by a command. Drag a drawer's inner edge to size it, and all the
way to its edge of the window to close it.

## The panes

| Pane | What it shows |
| --- | --- |
| Files | A folder: name, size and when it was changed. Click a heading to order by it; folders are ordered by how large they are with all that is in them. Drag the edge of a heading to make its column wider or narrower, drag a heading to put its column at another place, and right-click the headings to hide a column or show it again. Folders are listed before the files; View > Files panes > Folders first in this pane puts them among the files for one pane, and Folders first in all panes for every pane that was not told for itself. View > Files panes > Show ".." at the top starts every Files pane with a `..` row that goes up to the folder it is in; the headings' right-click menu has the same tick. A folder in your home folder shows how large it is with all that is in it. A file with hard links lists its other names in its right-click menu. |
| Parent | The folder above the one the Files pane is in. |
| Preview | The file under the cursor: code in the colours of its language, a Markdown file as a page, an XML file as a tree, other text as it is, a picture, a page of a PDF file, or its first bytes. The folder or archive under the cursor as a list. |
| Places | The bookmarks, the home folder, its usual folders, the disks with the room each has left, and under Network the shares mounted from other machines (SMB, NFS, WebDAV, SFTP, rclone and the like; GNOME's and KDE's connections to servers; network drives on Windows), each saying where it is from. The right-click menu of a disk that can be taken out ejects it. |
| Tasks | What is being copied, moved or deleted, how far each is, and how each ended. A running one can be paused, resumed and stopped, and copies can be made to run one at a time. |
| Messages | What the app said, newest last. |
| Terminal | Your shell, in the folder the Files pane shows. Programs that fill the screen, such as an editor, run in it. |
| Search | The files and folders whose name contains what you type, in every folder under your home folder: also by pattern (`*.jpg`), size, date and kind, and by a text inside the files. |
| Trash | What is in the trash of the system, what went there last first, to put back where it was or to delete for good. |
| Space | A picture of what takes the room in the folder the Files pane shows: as rings, as boxes in boxes, or as a list with bars. |
| Compare | The folders of two Files panes held against each other, to make them the same; or two files, line by line. |
| Metadata | What is noted about the file or folder under the cursor, to change: its stars and tags, and of a photo its title, description and label. Its size, dates and who may use it, as the Properties show them. And what the file says of itself: a photo of how it was taken, a piece of music of what it is. |

With several Files panes open, the Parent, Preview, Places, Space and
Metadata panes go by the one that was used last. The 🔗 button in the header of each locks
it to one Files pane instead, so that each of two Files panes can have a
Preview of its own; the button then shows 🔒 and the name of that pane.
The lock is kept with the layout. When the Files pane is closed, the pane
follows the one last used again. The command search (F3) has both ways
too: "Pane: lock to the Files pane it shows now, or follow the one last
used" and "Pane: choose the Files pane it follows or is locked to…".

## Pictures

The Preview pane shows pictures of these kinds: PNG, JPEG, GIF, WebP,
BMP, TIFF, ICO, TGA, DDS, QOI, PNM, farbfeld, Radiance HDR and OpenEXR;
JPEG XL, AVIF and HEIC (the photos of an iPhone); and, of a camera's raw
file (CR2, CR3, NEF, ARW, DNG, RAF, RW2, ORF, PEF and the like), the
picture that the camera put into it, which is not always as large as
what the sensor saw. A photo taken with the camera on its side is turned
upright. Each of them is read in the background. All of this is Rust
code built into ffss: no library of the system is used. HEIC is coded
with HEVC, which has patents on it in some countries; a build with
`cargo build -p ffss-app --no-default-features` leaves its decoder out.

A picture starts whole. Then:

| Do this | To |
| --- | --- |
| Turn the wheel | Zoom in or out at the pointer |
| Pinch on a touchpad, or hold Ctrl and turn the wheel | The same |
| Move two fingers on a touchpad | Move the picture |
| Drag with the mouse | Move the picture |
| Double click | Show it at 100 %, or whole again |
| **Fit**, **100%**, **−**, **+** over the picture | Show it whole, at 100 %, smaller, larger |
| Alt+0, Alt+1, Alt+−, Alt++ | The same four, in the Preview pane last clicked or in all of them |

At 100 % each pixel of the picture is one of the screen. A picture that
is zoomed into is read again with all its pixels (up to 32 million of
them; a larger one is made that small), and looks soft for the moment
that takes.

To compare two pictures, open two Preview panes, lock each to a Files
pane of its own with 🔗, and anchor one to the other with the ⚓ button
in its header. Both then show their pictures at the same zoom and with
the same point in the middle, counted as a share of the picture's width
and height: pictures of different sizes line up, and whatever zooms or
moves one does the same to the other. Anchored panes keep their zoom
from one picture to the next; a pane on its own starts each picture
whole. The anchor is kept with the layout. The command search (F3) has
it as "Preview: same zoom and place as the other Preview pane, or on
its own".

## PDF files

The Preview pane shows a PDF file as a picture of its first page, with
the page's number, how many there are and how large the page is on
paper. Everything above works on it as on a picture, and two PDF files
are compared the same way. A page that is zoomed into is drawn again
at that size, so that its letters stay sharp: at 100 % it is drawn at
288 pixels to an inch.

| Do this | To |
| --- | --- |
| **⏶**, **⏷** over the page | Show the previous or the next page |
| Alt+PgUp, Alt+PgDn | The same, in the Preview pane last clicked or in all of them |

The zoom and the place stay as the pages turn. A file that is shown
again starts at its first page. The pages are drawn by
[hayro](https://github.com/LaurenzV/hayro), in Rust and built into ffss
like the pictures' decoders. A PDF file that is locked with a password
says so; one that cannot be drawn is shown as its first bytes.

## Code, pages and trees

The Preview pane shows a text as more than its letters where it is
written in a language:

- **Code** has the colours of its language and numbered lines. The
  language is told by the name of the file (`.rs`, `Makefile`) or by its
  first line (`#!/bin/sh`), and is named in the line above the text.
  Some two hundred languages are known: the grammars of Sublime Text,
  in the collection of the program `bat`.
- **A Markdown file** (`.md`, `.markdown`) is the page it describes:
  headings, lists with ticked boxes, tables, quotes, pictures, and
  blocks of code in the colours of their language. A link to another
  file is followed in the pane, with ⏴ and ⏵ in its header to go back
  and forward, until the cursor moves on; "Show in Files" goes to the
  file a link led to. A link to a heading scrolls to it, and one to the
  web opens in the browser. A picture is shown when it is a file beside
  the page: nothing is fetched from the web for a look at a file.
- **An XML file** (`.xml`, `.svg`, `.plist` and the like, or one that
  starts with `<?xml`) is a tree: an element on each row with its
  attributes, what is in it one step further in. A click on an element
  folds it, and "Fold all" leaves only the outermost open. A file with
  a mistake in it is shown as text.

"As text" in the header of the pane shows a page or a tree as the text
it is written as; the command search (F3) has it as "Preview: show a
Markdown or XML file as its text, or as a page or a tree". The colours
are those of the theme: View > Theme > Edit themes… has them under
"Code". The first 64 kB of a file are read for a preview, and 1 MB of a
Markdown or XML file.

## Keys

These are the keys ffss starts with. Not one of them is fixed: see
[Your own keys](#your-own-keys) below.

| Key | What it does |
| --- | --- |
| Arrows, Page Up, Page Down, Home, End | Move the cursor |
| Enter | Go into the folder or the archive, or open the file with its usual program |
| Ctrl+Enter | Run the program under the cursor in a terminal; on a Mac (⌘ Enter) also start the app under it |
| Backspace, Alt+Up | Go to the parent folder |
| Alt+Left, Alt+Right | Back and forward |
| The mouse's back and forward buttons | Back and forward, in the Files pane under the pointer |
| Alt+Home | Go to the home folder |
| Letters | Jump to the first name that starts with them |
| Ctrl+L | Go to a folder by typing its path |
| Ctrl+E | Go to a folder shown lately |
| Ctrl+J | Jump to a folder you go to often, by a few letters of its path |
| Ctrl+B, Ctrl+D | Add this folder to the bookmarks, or take it out |
| F9 | Flat view: list the files of every folder below as well |
| Ctrl+G, F1 | Go to a bookmark by its number or name, or to the folder of another Files pane |
| Space | Select what is under the cursor, and go to the next |
| Shift+arrows, Shift+click | Select a range |
| Ctrl+click | Select one more, or one less |
| Ctrl+A, Esc | Select all, select nothing |
| `+`, `-` | Select the names that match a pattern such as `*.jpg`, or take them out of the selection |
| Ctrl+C, Ctrl+X | Note the selected files, to copy or to move them |
| Ctrl+V | Copy or move them into this folder |
| F5, F6 | Copy to… and Move to…: ask which panes the selected files go to |
| F2 | Rename; with many selected, rename them all at once |
| Ctrl+Shift+N, F7 | New folder |
| Ctrl+Alt+N | New empty file |
| Ctrl+Z | Undo the last change to files; again for the one before it |
| Ctrl+Shift+Z, Ctrl+Y | Redo what was undone |
| Alt+Enter | Properties: size, dates, owner, and who may read, write and run it |
| Ctrl+Alt+0 to Ctrl+Alt+5, Ctrl+Alt+X | Give no stars to five stars, or reject (see Tags and stars) |
| Delete, F8 | Move to the trash |
| Shift+Delete | Delete for good, after asking |
| Ctrl+R | Read the folder again |
| Ctrl+H | Show or hide hidden files |
| Ctrl+I | Quick filter: list only the names that match a text, the files with some stars or a tag |
| F3 | Search the commands and places |
| Ctrl+F | Search the names of all your files; once more, in all disks or in your home folder |
| Ctrl+S | Go to a workspace or a pane |
| Ctrl+1 to Ctrl+9 | Go to the workspace with that number |
| Ctrl+Alt+PageDown, Ctrl+Alt+PageUp | The next workspace, and the one before |
| Ctrl+PageDown, Ctrl+PageUp | The next tab of the panel, and the one before |
| Ctrl+Shift+← → ↓ | Show or hide the left, right or bottom drawer |
| F12 | Focus mode: the window full screen with only the panes. The same key, or Esc, brings the bars back |
| Ctrl+Shift+F | Search the relations: the search box of the Relations pane, for the words in notes, captions, highlights and events |
| Ctrl+, | Change the shortcuts |

### Your own keys

Every command is in the search (F3), also the ones that start without
a key, and every one can be given keys in Edit > Keyboard shortcuts
(Ctrl+,):

- Click a shortcut there and press the new keys. ➕ gives a command one
  more shortcut and ✖ takes one away, so a command can have several, or
  none.
- Keys that another command had are taken from it, and the window says
  from which.
- Reset puts one command back to the keys ffss came with, and Reset all
  does so for every command.
- The box at the top narrows the list to the commands whose name has
  what you type.

### The mouse

The same window takes a mouse button where it takes keys. Click a
shortcut, then press the button:

| Pressed | Is written |
| --- | --- |
| The middle button, or one of the two at the side | Middle click, Mouse 4, Mouse 5 |
| One of those with Ctrl, Shift or Alt held | Ctrl+Mouse 4 |
| A key while the right button is held | Hold right+T |
| One of those buttons while the right button is held | Hold right+Middle click |

So a hand that stays on the mouse can open a terminal, make a folder,
go to the next workspace or show a drawer without reaching for the
keyboard. The right button alone still opens its menu: no menu opens
only when a key or button was pressed while it was held. ffss starts
with these, and they can be changed as any other:

| Pressed | What it does |
| --- | --- |
| Mouse 4, Mouse 5 | Back and forward |
| Hold right+Mouse 4 | Show or hide the left drawer |
| Hold right+Mouse 5 | Show or hide the right drawer |
| Hold right+Middle click | Show or hide the bottom drawer |
| Hold right+A, Hold right+D | The tab before in the panel, and the next one |
| Hold right+S | Show or hide the tab bars |

Mouse 4 is the button that goes back in a browser, and Mouse 5 the one
that goes forward.

The ticks under View > Show or hide leave out one kind of bar at a time: the status
bar, the workspace bar, the tab bars of the panels and the toolbars of
the panes. Each can be given a shortcut; only the tab bars start with
one. What is left out stays out the next time ffss starts. Without the
status bar, what it says shows over the panes for a moment.

### The function keys and presets

View > Show or hide > Function key bar puts a row along the bottom of the window that
says what F1 to F10 do, as the file managers with two panes have it.
While Shift, Ctrl or Alt is held, it says what the keys do with that
key. A click on a key does what pressing it does. It shows the keys as
they are, with your own changes, and starts hidden.

Edit > Keyboard shortcuts keeps all the keys under a name, as a
preset, and puts a preset's keys in place of them. "Save as preset"
keeps the keys you have now under the name typed beside it, and the
list at the top takes a preset again. Keep as many as you like: one
for work and one for the laptop, or one for each person at the
machine. A preset holds the mouse buttons as well as the keys.

ffss comes with two presets, to start from or to leave alone: "Usual
keys", which are the ones in the tables above, and "Commander":

| Key | With Commander |
| --- | --- |
| F2, Shift+F6 | Rename |
| F3 | View: show the file in a Preview pane |
| F4 | Edit: open the file in the text editor |
| Shift+F4 | New empty file |
| F5 | Copy the selected files to the folder of the other Files pane |
| Alt+F5 | Pack the selected files into an archive |
| F6 | Move them there |
| F7 | New folder |
| Alt+F7 | Search the names of all your files |
| F8 | Move to the trash |
| Shift+F8 | Delete for good, after asking |
| F9 | Search the commands and places |

Every other key stays as it is: Ctrl+R reads the folder again, and
Ctrl+Shift+P searches the commands. Commander is a set of keys like any
other: take it, change the keys you do not like in it, and save the
result under a name of your own. The other Files pane is the next
one in the same workspace, the one "Go to the next Files pane" goes to.
The text editor is the program your desktop opens plain text with,
TextEdit on macOS, and Notepad on Windows.

When a preset is taken and your keys are no preset yet, they are kept
first as the preset "Before" and its name, so nothing you set up is
lost. The presets go into the setup that Edit > Export setup writes.

In a pattern `*` stands for any run of characters and `?` for one, and
the case of letters does not count: `*.jpg` is every name that ends in
`.jpg`. A text without them is looked for anywhere in a name. Put `;`
between several patterns to match any of them, as in `*.jpg;*.png`. The
quick filter of a list takes the same patterns (see Quick filter).

Three more are in Edit > More ways to select, with Select by pattern.
Select the same ending adds every file whose name ends as the one under
the cursor does (`.jpg` and `.JPG` alike), or every folder when the
cursor is on one. Keep the selection notes the paths of what is
selected, and Select what was kept selects those of them that are in
the folder shown, later or in another pane: also after ffss was closed.
None of the three has keys to start with; give them some in
Edit > Keyboard shortcuts.

Two fingers moved sideways on a touchpad turn the page in a Files pane.
To the right they go up to the folder this one is in, as far as the
root. To the left they go down again: into the folder under the cursor,
which after going up is the folder you came from. With Ctrl held (⌘ on
a Mac) they go back and forward through the folders shown before
instead. Edit > Swipe goes back and forward swaps the two, so that Ctrl
is for up and down.

The list follows the fingers and the folder gone to slides in beside it
as a page of its own, with its name and path at the top and a shadow
where the two meet. A label over the pane says where the swipe leads
("Up to anna", "Back to photos"), and an arrow rides on the edge. Both
take the colour of a selected row once the swipe is far enough: lift the
fingers then and ffss goes there. A short swipe slides back.
A swipe that starts upright stays a scroll, Shift with the wheel still
scrolls sideways, and Ctrl with the wheel still zooms.

## The terminal

File > Open a terminal here (Ctrl+Shift+T) opens a Terminal pane beside
the Files pane, with your shell in the folder that pane shows. Any pane
can also become a terminal from its header.

While a terminal has the keys, they go to the shell: F5 and Ctrl+L mean
something to the programs in it. Click another pane, or press
Ctrl+Shift+↑, to give the keys back to the Files pane. These still work
in a terminal:

| Key | What it does |
| --- | --- |
| Ctrl+Shift+C | Copy what is selected. Ctrl+C does too while something is selected, and stops the program otherwise |
| Ctrl+Shift+V, Ctrl+V | Paste |
| Shift+Page Up, Shift+Page Down, the wheel | Scroll back through what was written |
| Ctrl+Shift+P | Search the commands |
| Ctrl+Shift+↑ | Leave the terminal: the keys go back to the Files pane, and every shortcut works again |
| Any other shortcut with Ctrl+Shift | Its command |

That is how it starts, and you draw the line elsewhere if you like.
Edit > Keyboard shortcuts has an **In terminal** box for each command:
tick it to have the command's keys work while a terminal has them (Ctrl+R
to read the folder again, say), or untick it to leave a Ctrl+Shift
chord to the program in the terminal. Someone who lives in an editor
there gives it nearly every key, and someone who only runs a command
now and then keeps the keys of the file manager.

Drag to select, click twice for a word and three times for a line. A
program that asks for the mouse gets it: hold Shift to select there.
When the shell ends, the pane keeps what it wrote, and Enter starts a
new one.

Ticked **Close when done** in its header, a Terminal pane closes by
itself when its program, or its shell after `exit`, ends with no error.
One that ends with an error code, or is stopped by a signal such as
Ctrl+C, stays open with what it wrote. File > Close terminals when done
ticks it for every terminal that was not ticked or unticked by itself.

When ffss closes and opens again, each terminal comes back in the folder
its shell was in (on Linux, also in the Flatpak), with the last lines it
showed above the new shell, dim. A program that was running, such as
`cargo watch`, is not run again by itself: the pane's header names it,
with **Run again**. The lines are kept in a file only you can read, in
ffss's own folder; File > Keep terminal text across restarts turns that
off.

## Your own commands

Edit > Your commands… keeps commands of your own: a name, and a line for
the system's shell with marks in it that stand for the files.

| Mark | Stands for |
| --- | --- |
| `%f` | The path of what the cursor is on |
| `%n` | Its name, with `./` before one that starts with `-` |
| `%s` | The paths of what is selected, or of what the cursor is on |
| `%d` | The folder that is shown |
| `%o` | The folder of the other Files pane |
| `%%` | `%` itself |

Each path is put in quotes, so a name with spaces is one word:
`convert %f -resize 50% %d/small-%n` makes a smaller copy of a picture,
and `rsync -a %s %o` copies what is selected to the other pane's folder.

A command runs in the folder that is shown. Ticked **In a terminal**, it
runs in a new Terminal pane, where what it writes can be read and what it
asks answered; else it runs in the background, and the status line says
so only when it fails. From a Flatpak it runs on the system.

Each command is in the command search (F3) and under **Your commands** in
the menu of a row, and can be given keys and mouse buttons in Edit >
Keyboard shortcuts, as any other: put one on the function key bar. A
command's keys go with its place in the list, which ⏶ changes. The
commands go into the setup that Edit > Export setup writes.

## Vim keys

Edit > Vim keys turns letters into keys, as in ranger, lf and yazi. They
are off until you ask for them. While they are on, a letter no longer
jumps to the name that starts with it: `/` finds a name instead. The
keys of the table above work as before, but for Ctrl+B and Ctrl+D,
which move the cursor here; the star in a Files pane still adds a bookmark.

| Key | What it does |
| --- | --- |
| `j`, `k` | Down and up. A number first says how far: `5j` |
| `h`, `l` | The Files pane before and the next one, in the workspace |
| `gg`, `G` | The first and the last entry. `7G` is the seventh |
| Ctrl+D, Ctrl+U | Half a page down and up |
| Ctrl+F, Ctrl+B | A page down and up |
| `H`, `L` | Back and forward |
| `gh` | Go to the home folder |
| `v` | Select from here to where the cursor goes. Esc ends it |
| Space | Select what is under the cursor, and go to the next |
| `y` | Note the selected files, to copy them |
| `d`, `x` | Note them, to move them |
| `p` | Copy or move them into this folder |
| `D` | Move to the trash |
| `r` | Rename |
| `u` `U` | Undo the last change to files, and do it again |
| `g-` `g+` | The change made before this one and the one after it, on any branch |
| `/` | Find a name. Enter stays on it, Esc goes back |
| `n`, `N` | The next name that was found, and the one before |
| `f` | Open the quick filter, to list only the names that match a text |
| `.`, `zh` | Show or hide hidden files |
| `:` | Search the commands and places |
| Esc | Drop a number or a `g` that waits, then select nothing |

ranger, lf and yazi do not agree on every key. Where they differ, the
key does what is safe for a hand used to another of them: `d` only
notes the files to move them, and no letter deletes for good. `yy`,
`dd` and `pp` of ranger work as well.

## Themes, fonts and zoom

View > Theme lists twenty themes that ffss comes with, and yours above
them:

- **Dark** and **Light**, ffss's own.
- Sixteen colour schemes you may know from your editor or terminal:
  Nord, Dracula, Catppuccin Mocha and Latte, Solarized Dark and Light,
  macOS Dark and Light, Gruvbox Dark and Light, Tokyo Night, One Dark,
  Monokai, GitHub Dark and Light, and Everforest.
- **Commander Blue**, the colours of a two-pane file manager on a text
  screen of the DOS years, and **Commander Modern**, a theme of today
  that remembers them.

If none of them is yours, make one. View > Theme > Edit themes… has
every colour of a theme as a button, 52 of them: panes and windows,
buttons, the selection and the signals, the sixteen colours of the
terminal, and the colours of code. A small picture of the app beside
them shows them together, and a change shows at once in the whole
window.

- A theme that comes with ffss stays as it is: the first change to one
  makes a copy among your own, and changes that.
- **Duplicate** copies a theme to start from, and **Load colours from**
  gives a theme of yours the colours of another.
- **Copy** puts a theme on the clipboard as text, and **Paste…** makes
  a theme of such a text: that is how a theme goes to another person,
  into a chat or into an issue.
- The colours that Edit > File types… gives to names can be named after
  a theme's own, and then change with the theme.

View > Font has four: the default, Iosevka, IBM Plex (Sans for the
interface and Mono for the lists), and Terminus at 12, 16 or 32 pixels,
which is drawn without smoothing, every pixel on or off, as on a text
screen. With Commander Blue and the function key bar that is a file
manager of 1990; with Catppuccin and IBM Plex the same program is one
of this year.

View > Zoom makes everything larger or smaller, and so does Ctrl with
the wheel (⌘ on a Mac). With Terminus the zoom stays at 100 %, since
its pixels are sharp only at their own sizes.

## Working with files

Copy, Cut, the trash and Delete act on what is selected, or on what is
under the cursor when nothing is. What was copied or cut in one pane can
be pasted in any other, also in another workspace or window.

- A copy or a move runs in the background and is listed in the Tasks
  pane. The status line shows how far it is.
- When a name is already where the files go, ffss asks once, before
  anything is copied: skip those, keep both (`notes (2).txt`), or
  replace. Replacing a folder fills the folder that is there and keeps
  what else is in it.
- **Replace older** replaces a file only when the one that arrives was
  changed later, by more than two seconds (some disks keep the time no
  finer). A file there that is as new or newer stays, and so does the
  one that would have replaced it, also in a move. In a folder that is
  put into a folder, that is decided for each file. Where an archive is
  part of the copy it works for files, not for a folder into a folder.
- **Choose for each…** lists the names that are there, with how large
  and how old both files are, and takes an answer for each: skip,
  replace, replace if newer, or keep both.
- **A file there that has other names** (hard links) is said in the
  question. Replaced, it is a new file under that one name, and the
  other names keep the old file. Tick **Write into files that have
  other names** to have the file there stay the file it is and get the
  new content, so that each of its names has it. The copy is still made
  whole beside it first, but the old content is not kept, so that
  cannot be undone. A link that is there is replaced as the link it is:
  what it leads to is left alone.
- **A task can be paused** and resumed in the Tasks pane, and
  *Edit > Pause or resume the tasks* does it for all that run. A paused
  copy waits after the piece it is copying, so nothing is left half
  written.
- **One at a time** (in the Tasks pane, or *Edit > Copy one at a time*)
  makes a copy or a move wait until the ones before it are done, which
  is faster on a disk that turns or over a slow connection. What waits
  is listed, and can be started at once or taken off the list.
- **Copy to…** and **Move to…** (Edit menu; give them keys under
  *Keyboard shortcuts*) ask first. Tick the Files panes whose folders
  the selected files go to: the pane used before this one is ticked,
  the other panes of the workspace are listed, and those of other
  workspaces, of the drawers and of other windows are in a fold, as
  are the bookmarks. One more folder can be typed. Then say what is
  made there: copies, hard links or links, or that the files are moved.
  A move into several folders copies into each but the last and moves
  into that one once every copy is there; if a copy fails, the files
  stay. Say what happens to names that are already there: ask (the
  question above, once for each folder, before anything is copied),
  skip, overwrite, overwrite older, or keep both. **One by one** does
  the folders one after the other, and waits for the copies that run.
  **Only names like** takes a name filter, such as `*.jpg;*.png`: only
  the files whose names match go, also those in folders, and a folder is
  made there only when it holds one. Moved, what does not match stays
  where it is. The filter is typed each time; it does not reach into an
  archive.
  Before anything is copied, the room of each disk copied to is held
  against what goes there, into all its folders together. Where it is
  less, you are asked whether that folder is copied to all the same.
  Links, and a move on one disk, need no room.
  The plain copy to the other pane (F5 in the Commander keys) stays as
  it is. The dialogue opens as it was left, but for the panes and the
  name filter.
- **A report** of such a copy says how much went into each folder and
  how long it took, which names were already there and what happened
  to each, the name filter and what it left out, and what went wrong. It is shown at the end, or written to
  a text file in the folder copied from or in each folder copied to,
  or only when a name was there or something went wrong.
- **Verify copies** (in the Tasks pane or the Edit menu) makes each
  copy reach the disk, reads it again from there and compares it with
  the file, byte for byte, before it gets its name. A copy that differs
  is taken away and said. This takes about as long again as the copy.
  It is done on disks and on servers. What is unpacked from an archive
  is not read again: the archive's own checksums are checked as it is
  unpacked.
- A copy keeps the age and the permissions of a file, and on Linux and
  macOS also what else is noted on it (extended attributes, among them
  the access control list; not the SELinux label, which the folder it
  arrives in gives), the holes of a sparse file, and hard links: two
  names of one file that are copied in one task are two names of one
  file again. On Windows the system's copy takes a file's other streams
  along; holes and hard links are not kept there yet. A disk that
  cannot keep one of these gets the bytes without it.
- Delete moves to the trash of the system. Only Shift+Delete deletes for
  good, and it asks first.
- A copy into the folder the file is already in makes a second one.
- A file that is replaced stays as it was until its copy is whole: the
  copy is written beside it under a hidden name and then takes its
  place. A copy that fails or is stopped leaves it alone.
- A copy takes the fastest way the disk has. On btrfs, XFS and APFS a
  copy on the same disk shares the blocks of the file and is there at
  once, whatever its size. The files of a folder are copied several at
  a time.
- A copy is not made to reach the disk file by file, which would take
  longer than the copying. It is where a file could be lost otherwise:
  a file that replaces another is on the disk before it takes its
  place, and what is moved to another disk is on that disk before it is
  taken away where it was. A copy to a USB stick is on the stick when
  its task says it is done.
- A move to another disk, to a server or into an archive takes away only
  what was copied. What arrives in the folder or is changed in it
  meanwhile stays there, and the task says so.
- Copied and cut files go to the clipboard of the system as files, so
  another file manager can paste them. Files copied in another program
  are pasted in ffss as a copy. Where the clipboard holds files and no
  text, Ctrl+V is seen only when V is let go of before Ctrl; Ctrl+Shift+V
  always works.
- Ctrl+Z undoes the last rename, move, new folder or file, link, change
  of permissions, dates or owner, or move to the trash (on Linux and Windows; the trash of
  macOS cannot be asked from outside the Finder). Deleting for good
  cannot be undone.
- A copy or a move that replaced files can be undone too: each file
  that is replaced is kept first, in a hidden folder on the same disk,
  which costs no time and no copying. Undo puts it back and keeps the
  copy in its place, so Redo is as quick. The kept files are in
  `ffss/kept` in the folder of your data (`~/.local/share` on Linux),
  and for another disk in `.ffss-kept-<user>` at the top of it, beside
  its trash. They are taken away the next time ffss starts, unless the
  history is kept (see below). On a disk of
  another machine, and on a disk where that folder cannot be made,
  nothing is kept: what is replaced there is gone, and the change shows
  in the history as one that cannot be undone. So does a folder moved
  into a folder of the same name, for now.
- The kept files of a disk take at most 5 GB, and at most a tenth of
  the room that is free on it. When they take more, the oldest are let
  go of, those of undone changes first, and the changes they were kept
  for cannot be undone any more. Edit > Kept files… shows how much is
  kept on each disk, changes the two limits or takes one away, and
  frees the kept files at once.
- Undo goes back as far as the changes of this run of ffss go, one at a
  time, and Ctrl+Shift+Z does them again. A change made after an undo
  does not throw away what was undone: that stays on a branch of its
  own, as in the undo tree of vim. Edit > Earlier change and Later
  change go through all changes in the order they were made, across the
  branches, so every one of them can be gone back to. Undo passes over
  a change that cannot be undone and takes back the one before it. The
  history starts empty each time ffss starts.
- Unless you have it kept: Edit > Keep history across restarts (also a
  checkbox in the History pane and in Edit > Kept files…) writes the
  history down after each change, and leaves the kept files where they
  are, so that the next time ffss starts everything can still be
  undone and done again. A change is forgotten after 30 days, or after
  as many as you say in Kept files…; leave the days empty to forget
  none. ffss does not look whether the files were changed by something
  else in between: an undo that no longer fits fails and says so, and
  replaces nothing. With two ffss open at once, the history of the one
  that changed files last is the one that is kept.
- The History pane (View > History, or the kind of any pane) draws all
  of that as a tree, the newest change first: each branch has a line of
  its own that runs down to the change it started from. The dot of the
  change the files are at is filled, and a change that is undone has a
  hollow one and says so, as does one that cannot be undone. Click a
  change and the bar says how many changes are undone and done again
  on the way to it; "Go there", or a double click, takes the files
  there. The bar also says how much room the kept files take.
- With many files selected, F2 renames them at once, by a rule or by
  hand. **By a rule**: a text in each name is replaced (in the name
  without its ending, unless **Ending too** is ticked), or the whole
  name but its ending when Find is empty. **Regex** makes Find a
  regular expression, whose groups are `$1`, `$2` and on in the new
  text, and **Any case** makes large and small letters the same to it.
  **Letters** makes the new names all small, ALL LARGE or Each Word
  Large. In the new text `{n}` is a number that counts the files, from
  where and by how much you say, with as many digits as you say;
  `{name}` is the old name without its ending, `{ext}` the ending,
  `{parent}` the folder, and `{date}` and `{time}` when the file was
  changed. **One name to a line** lists the names as text to change by
  hand, as in an editor. Every new name is listed before anything is
  renamed, names may change places, and Ctrl+Z gives the old ones back.
- Open with (File menu, or the menu of a row) opens a file with a
  program you name; the last ones are offered again. Tick "Always
  open … with it" there to open every file of that kind so from then
  on.
- **Edit > File types…** has two tables, each a row for some kinds of
  file. **Programs** says which program opens them in place of the
  system's usual one. **Colours** says which colour their names have in
  the lists of files. A row names files by a pattern (`*.jpg`), by the
  end of their names (`jpg`) or by their type (`image/*`, `text/plain`,
  `inode/directory` for folders), with `;` between several. The first
  row that names a file counts, and a row is moved by its grip. A
  program is a command, as in Open with; on Linux, Choose… lists the
  programs of the desktop. A colour is one of the theme's own by name,
  which changes with the theme, or one you pick; a colour too near the
  background of a theme is shown lighter or darker there, so that names
  are read in every theme. Try a name at the bottom to see what a
  table says about it. Types are known best on a Linux desktop; on
  macOS and Windows they come from the end of a name, for the common
  kinds of file.
- On Linux the menu of a row also has what the desktop offers for the
  file, or for all the files that are selected. **Open with** lists the
  programs that open that kind of file, the one the desktop opens it
  with first, and under them Another program…, which asks for a name. **Actions** lists what other programs added for it as a
  service menu of KDE Plasma (a `.desktop` file in
  `~/.local/share/kio/servicemenus` or `/usr/share/kio/servicemenus`),
  as Dolphin does. Not listed: a program that runs in a terminal, and
  the actions that Dolphin gets from plugins instead of such files, as
  Ark's Compress and Extract are.
- On a Mac an app (`Safari.app`) is a folder, and Enter goes into it.
  ⌘ Enter starts it, and so does **Run the app** in the menu of its
  row. An app in an archive has to be copied to the disk first.
- On Linux a name need not be UTF-8. Such a name is shown with `�`
  where it cannot be read, and is copied, moved and renamed as the disk
  has it.

## Links, dates and owner

- **A link.** Copy a file or a folder, go to another folder, and choose
  Edit > Paste as a link (or the same in the menu of a row). The link
  leads to what was copied, and leads nowhere when that is moved or
  deleted. On Windows a user can make links only with Developer Mode
  on.
- **A hard link.** Edit > Paste as a hard link gives the file a second
  name. Both names are the same file: it is there for as long as one of
  them is. Both names have to be on the same disk. A folder cannot have
  one: a hard link to a folder is a new folder like it, with a hard
  link to each file in it, so the files take their room once. See
  "Files with more than one name".
- A pasted link takes the name of what it leads to, or `notes (2).txt`
  where that name is taken. Nothing is replaced. Ctrl+Z takes the link
  away. Edit > Copy to… makes links too, into several folders at once,
  and there a link can take the place of a file that has its name.
- **Dates.** The Properties (Alt+Enter) show when a file was changed
  and when it was read, and each can be typed over, as
  `2026-11-29 08:15:00`, without the seconds, or as the day alone.
  Ctrl+Z puts the old dates back.
- **Owner.** On Linux and macOS the Properties also take the user and
  the group a file belongs to, each by name or by number. Giving a file
  to another user is for the administrator: see below.

## Quick filter

Ctrl+I, or the 🔍 in the header of a Files pane, opens a bar over the
list that narrows it down by three things at once:

- **A text.** It matches loosely as it starts: a name is kept when it
  has the letters typed in their order, with anything between them,
  and a letter with a mark counts as the plain one. `bch24` keeps
  `beach 2024.jpg`, and `zolw` keeps `Żółw.png`. The button beside the
  box says Fuzzy; a click makes it Exact, where the text is looked for
  as a part of a name. A text with `*` or `?` is a pattern either way
  (see Keys). View > Quick filter > Match exactly in all panes makes
  Exact what every pane that never said starts with.
- **Stars.** ★ or more up to ★★★★★, or only what is rejected.
- **A tag.** With a tag, without a tag, or one tag: the list offers
  the tags the files of the folder have, each with how many files have
  it. A tag is one that Dolphin, Finder or another program noted on
  the file, or the label or a keyword in the notes file beside a photo.
  The notes file has the tags written in it, so it is listed beside its
  photo.

Folders have neither stars nor tags, so they are not listed while the
filter asks for those. Stars and tags are read for every file of the
folder once you ask for them, beside the window: a large folder may
take a moment, and the line under the bar says so meanwhile.

Clear filter, or the 🔍 again, takes the filter away and closes the bar; Esc
in an empty box closes it too. Going to another folder takes the text
away, while the stars and the tag go on being asked for. Every part is
a command (F3, "Filter" and "List only") that can be given keys.

## Files of the same name as one row

A camera writes a photo as `IMG_1234.JPG` and its raw file as
`IMG_1234.CR2`, and a program for photos adds its notes as
`IMG_1234.xmp`. View > Files panes > Fold files of the same name in
this pane lists such files as one row:

- **The row** is one of the files, the leading one, with its size, its
  date and its preview. `+2` after the name says that two more files
  are folded with it, and the pointer over the name tells which.
- **What is done to the row is done to all its files**: copy, move,
  trash, delete (the question names each file first), drag, pack,
  checksums, your own commands, and stars. Rename asks for one name and
  gives it to all of them, each with its own ending.
- **Which files are one row**: those whose names are the same up to
  the last dot. A file named after another file with one more ending
  belongs to it, so `IMG_1234.CR2.xmp` is folded with the rest. It
  works for any files, not only photos: `report.tex` and `report.pdf`
  are one row too. Folders are never folded, and neither is a file
  without an ending.
- **The leading file** is the first of a list of endings that one of
  the files has: `jpg, jpeg, heic, heif, jxl, avif, png, tif, tiff,
  dng` to start with, so the picture leads and not the raw file. Where
  no file has an ending of the list, the largest leads. View > Files
  panes > Endings that lead a folded row changes the list, for the
  pane or for every pane that never said: put `cr2` first and the raw
  file leads.
- **To get at one file** of a row, open the row: View > Files panes >
  Open or fold the row under the cursor, also in the right-click menu.
  Its files are then listed each by itself, until the same command
  folds them again or you go to another folder.
- **A filter** keeps a row when it keeps any of its files: a photo
  with ★★★ keeps its raw file beside it.

Folding is off until you turn it on, and each pane says for itself.
All three are commands (F3, "Fold…") that can be given keys. Only a
Files pane folds: the Search, the Compare and the Trash pane list
every file.

## Tags and stars

The list of a Files pane has a column for the tags and stars that
other programs gave a file: Dolphin and the other programs of Linux
desktops, Finder on a Mac, whose tags keep their colour as a dot, and
on every system the programs for photos, which keep the stars of a
photo in a notes file beside it (see Notes files beside photos). The pointer over the column tells them in full, with
the comment of the file, and so do the Properties (Alt+Enter). View >
Show tags and stars takes the column away from a pane and brings it
back. A pane too narrow to keep room for the names leaves it out by
itself.

ffss reads them from the disk for the rows that are shown, and shows
them. A search does not look at them. A file in an archive or on a
server has none here. Windows keeps none on a file itself, so there
only the notes files beside photos say something.

### Giving tags

Any file or folder takes tags of your own, as Dolphin and Finder give
them:

- **Edit > Stars and tags > Tags…**, or Tags… in the right-click
  menu (the command "Tags: give the selected items a tag, or take one
  off…", with no key until you give it one), lists the
  tags of what is selected, with how many of them have each, and takes
  one off with **Take off**. A tag typed in the box is given to all of
  them; commas part two. It stays open for the next.
- **The Tags box of the Metadata pane** holds the tags of the file
  under the cursor, with commas between them, written when you leave
  the box.

A tag is written as the system writes it: on Linux in
`user.xdg.tags`, on a Mac in Finder's list, where a tag that stays
keeps its colour. A file that carries the other system's tags gets
those changed too. **The keywords of a photo are its tags**: a photo,
or a file with a notes file beside it, gets them in the notes file as
well, so Lightroom and darktable find them there and Dolphin and
Finder on the file. Undo takes a change of tags back. Rejected is no
tag to give: it goes with the stars.

Where they can be kept: on Linux on ext4, Btrfs, XFS, ZFS and NTFS; on
a Mac on APFS and HFS+, and on exFAT and FAT too, where macOS keeps
them in a hidden `._` file beside each file. A disk of Linux that keeps
none, as exFAT and FAT, a server, an archive, and Windows give no tags
to a file that is no photo; a photo keeps them in its notes file all
the same.

### Giving stars

Stars are given to what is selected, or to what the cursor is on:

| Keys | Do |
| --- | --- |
| Ctrl+Alt+1 to Ctrl+Alt+5 | Give that many stars |
| Ctrl+Alt+0 | Take the stars away |
| Ctrl+Alt+X | Reject it: looked at and not wanted |

Edit > Stars and tags and the right-click menu of a file have the same, and
Edit > Stars and tags has One star more and One star less. All of them are
commands (F3, "Stars: …"), so Edit > Keyboard shortcuts gives them the
keys you like. A file that is rejected loses its stars, and one that
gets stars is rejected no more. Undo takes a change of stars back.

The header of the Preview pane shows the stars of the file it shows,
after its name: ✖ and five stars. A click on a star gives that many, a
click on the last star it has takes them away, and ✖ rejects the file
or takes that back.

Edit > More ways to select has Select what is rejected and Select ★★★
or more for each number of stars: to move the rejected photos to the
trash in one go, or to copy the best ones somewhere.

The stars are written the way the system writes them, so Dolphin and
Finder show them too: on Linux as the number `user.baloo.rating`, on a
Mac as `kMDItemStarRating`. No system has a number for a rejected file,
so that is the tag `Rejected` (red on a Mac), which ffss gives and
takes away; your other tags and the comment are left as they are. A
disk that keeps no such notes, as the card of a camera (exFAT) and
most USB sticks, and Windows, keep the stars of a photo all the same,
in its notes file; another file takes no stars there, and ffss says
so.

### Notes files beside photos

A photo, a raw file of a camera or a film that is given stars gets a
notes file beside it: `IMG_4121.xmp` beside `IMG_4121.CR2`. That is the
XMP file that Lightroom, Bridge, Capture One, darktable and digiKam
read and write, so the stars you give here are there when you open the
folder in one of them, and theirs are shown here. Rejected is the
rating -1 in it, as they write it. ffss never writes into a photo
itself.

- **The notes file counts.** Where a file has one, its stars are the
  ones shown, on every system and every disk; what the system keeps on
  the file says the same again for the programs that read no notes
  files. A file of any kind that has a notes file beside it keeps its
  stars there; a file that is no photo gets none made, and keeps its
  stars only where the system keeps them.
- **Two names are in use**, and both are read: `IMG_4121.xmp`, which
  Lightroom looks for, and `IMG_4121.CR2.xmp`, which darktable writes.
  A new notes file gets the first name. "Notes files: name new ones
  IMG.xmp, or with the whole name" (F3, or Edit > Stars and tags > Notes files
  beside photos) changes that, and "Notes files: make new ones under
  both names" makes both.
- **Two notes files of one photo are kept in sync.** What you change
  is written to each one that is there. When another program changed
  one of them, the one changed last counts, and the row shows `≠`
  before its stars: nothing is written just because you looked. "Notes
  files: bring those of the selected files in sync" makes them say the
  same; that is not undone by Undo.
- **Only the notes are changed.** Of a notes file ffss changes the
  stars and the keywords (its tags), and from the Metadata pane the
  label, the title and the description, each where it stands. All that another
  program keeps there, as the steps of an edit, stays byte for byte.
- A JPEG and a raw file of one name share `IMG_4121.xmp`, so they have
  the same stars. A pane that folds files of the same name lists the
  notes file in the row of its photo, and moves, copies and deletes it
  with it; without folding it is a file like any other, and Select ★★★
  or more selects it with its photo.
- darktable reads a notes file when it imports a photo, and afterwards
  only with its setting "look for updated XMP files on startup".
  Lightroom reads `IMG.xmp` beside a raw file, not beside a JPEG.

### Going through a shoot

- "Stars: go to the next file after giving them with a key" (Edit >
  Stars and tags) moves the cursor on after each grade, so a folder is gone
  through with one key for each photo. A selection stays where it is.
- Edit > Stars and tags > List only shows only what is rejected, or what has ★★★
  or more, for each number of stars, in the pane you are in. It is the
  stars of the quick filter (see Quick filter), whose bar shows it and
  whose Clear filter lists everything again. A file that loses its stars
  leaves the list. It is not saved with the pane.

## The Metadata pane

File > Metadata opens a pane for the file or folder the cursor of the
Files pane is on. It goes by the Files pane last used, or by the one it is locked
to, as the Preview pane does, so it can stand beside the list and the
picture while you go through a folder.

- **Stars**: ✖ and five stars, to click as in the Preview pane.
- **Tags**, with commas between them, for any file on a disk that
  keeps them (see Giving tags). Of a photo they are its keywords too.
- **Title, Description and Label** are boxes to type into. A label is
  a colour as the programs for photos name it (Red, Yellow, Green,
  Blue, Purple), or a word of your own. They are kept in the notes
  file beside a photo (see Notes files beside photos), which is made
  when the photo has none; so only a photo, a raw file or a film, or a
  file that has a notes file already, has these boxes.

What you typed in a box is written when you leave it or press Enter,
as a task that Undo takes back.

- **Kept in** names the notes files of the file. When two of them say
  different things, the pane says which one is shown, and **Bring in
  sync** makes them say the same.
- **The photo says** when it was taken, the camera and the lens, the
  focal length, the aperture, the exposure, the ISO, the flash, how
  many pixels it has, where it was taken, by whom, and the program
  that wrote it: its Exif, from JPEG, TIFF, HEIC, AVIF, PNG and WebP
  pictures and from the raw files of most cameras.
- **The music says** its title, artist, album, track, date, genre,
  composer and comment, how long it plays, and its bitrate, sample
  rate and channels: from MP3, FLAC, Ogg, Opus, M4A, WAV, AIFF, APE,
  WavPack and Musepack files.
- **In its row** lists the other files of a row that is folded, with their sizes (see
  Files of the same name as one row): stars and notes given in the
  pane are given to them too.
- **The file** or **The folder** says what the Properties say: its
  kind, size or how many items it holds, when it was changed, made and
  read, who may use it and who it belongs to, and where a link leads.
  They are only shown here, since the pane follows the cursor:
  **Properties…** opens the Properties to change them.

A folder has its stars, its tags and what is known about it; a title,
a description and a label are for files.

What a file says of itself is only read. ffss changes nothing in a
photo or in a piece of music: the tags of music cannot be changed
here yet. A file on a server has no metadata here.

## What takes the space

The Space pane (File > Space used in this folder) draws the folder that
the Files pane shows, each folder and file as large as its share of the
room. It knows the sizes from the names that are read in the background,
so there is nothing to wait for, and the picture changes as files do.

- **Rings** has the folder in the middle and what is in it round it,
  ring after ring: an arc is as wide as its share. **Boxes** draws each
  part as a box, and a folder's box holds the boxes of what is in it.
  **Bars** lists what is in the folder, the largest first.
- Point at a part to read its name, its size and its share.
- Click a folder to look inside it, here in the pane. Up, or a click on
  the middle of the rings, goes back out, and may go above the folder of
  the Files pane.
- Click a file to see it in the Files pane. Show in Files sends the
  Files pane to the folder that was gone into here, and the right-click
  menu of a part does the same for it, opens it in a new pane, or copies
  its path.
- A Space pane that is locked to one Files pane (its 🔗 button) and that
  pane always show the same folder: a click on a folder in the picture,
  or Up, takes the Files pane there too.
- Folders and files that are each too small to draw are drawn together,
  in grey, as so many small things.
- Outside your home folder the sizes are known once Read all disks was
  clicked. What is in an archive or on another machine is not drawn.

## Comparing folders and files

File > Compare with the other Files pane holds the folder of the Files
pane in use against the folder of the other one (the one F5 copies to with the Commander keys),
and lists in the Compare pane each name that differs:

- only on one side, newer on one side (changed more than two seconds
  later), or as old on both sides but of another size;
- with **Content** ticked, files of the same age and size are read and
  compared byte for byte too;
- with **Subfolders** ticked, what is in the folders inside is compared
  all the way down. A folder that is on one side only is one row, and is
  copied whole;
- **Hidden** compares the names that start with a dot, and **Same too**
  lists the files that are the same as well.

Each row has an arrow that says which way it is copied: what is missing
or older on one side gets the other side's, and what differs otherwise
waits. A click on the arrow turns it the other way, or to nothing. **Make
them the same** starts the copies as tasks: a file that is there is
replaced, and kept for Undo as with any copy. **Compare again** reads
both folders once more. Folders in an archive or on a server are not
compared.

File > Compare two files shows two files line by line: two that are
selected, or the one under the cursor and the one under the cursor of
the other Files pane. A double click on a row of a folder comparison
does the same for the two files of that name. Lines only in the left one
are marked `-`, lines only in the right one `+`, and the lines that are
the same are kept only around a change. Two files that are not both text
are compared byte by byte, and the first place they differ is said.
Files up to 8 MB are compared.

## Checksums

File > Checksums… makes the checksums of the selected files: SHA-256 to
start with, or SHA-512, SHA-1, MD5 or CRC32, picked in the window, which
reads the files again for it. **Copy** puts the list on the clipboard as
`sha256sum` writes it, and **Save as** writes it beside the files: as
`name.sha256` for one file, as `SHA256SUMS` for many. A file that is
there already is not replaced.

File > Check checksums…, or the menu of a row, takes a list of
checksums under the cursor (`SHA256SUMS`, `MD5SUMS`, `*.sha256`,
`*.md5`, an `.sfv` file, or a list in the form BSD writes) and reads
each file it names, beside it, and says which have the checksum the list
says and which do not. The kind of checksum is told by the name of the
list, or else by the length of its checksums. Files are read beside the
window, and a reading can be stopped.

## The trash

The Trash pane (File > Trash) lists what is in the trash of the system,
whichever program moved it there, with the folder each thing was in and
when it went.

- Click a thing to select it, and another to select that too. Put back
  moves what is selected to where it was. What would replace something
  that is there again stays in the trash, and the status line says so.
- Delete for good… takes what is selected out of the trash, and Empty
  the trash… everything in it. Both ask first, and neither can be taken
  back.
- On macOS the trash can only be read by the Finder. There the pane
  lists nothing, and Empty the trash… asks the Finder to empty it.

## Disks

- The Places pane says how much room each disk has left, and the status
  line says it for the disk of the folder that shows.
- The right-click menu of a disk in Places has Eject for a disk that can
  be taken out and for what is mounted from another machine; File >
  Eject the disk of this folder does the same from inside it. The disk
  is safe to pull out when the status line says so. A disk that a
  program still uses is not let go, and ffss says what the system said.
  A Terminal pane whose shell is in a folder of the disk uses it.
- On Linux this asks `udisksctl` (or `umount`, `fusermount`, `gio` for
  what they mounted), on macOS `diskutil`, on Windows the Eject of
  Explorer.

## As the administrator

A folder of the system (`/etc`, `C:\Program Files`) or of another user
cannot be changed by you. When the system refuses a copy, a move, a
rename, a new folder, deleting for good, or a change to the
permissions, dates or owner for that reason, ffss asks whether to do it
as the administrator of the computer. The Tasks pane keeps the offer
with the task that failed.

- The password is asked for by the system and typed to the system:
  polkit on Linux (`pkexec` has to be installed), the system's own
  question on macOS, and the question of Windows.
- ffss then starts itself a second time as the administrator, for this
  one job, and that ffss ends when the job is done. The ffss you use
  never has more rights than you.
- What was already done is not done twice: of a move or a delete, only
  what is still there is tried again.
- On Linux the task shows how far it is and can be stopped. On macOS and
  Windows it says how it ended.
- The trash is each user's own, so nothing is moved to the trash as the
  administrator: delete for good there instead.
- ffss from a Flatpak cannot ask for the administrator, since the
  Flatpak keeps it apart from the system.

## Archives

An archive is a folder. Enter goes into one, the path at the top goes on
through it, and Backspace comes back out. What is in it is listed,
previewed, copied out and dragged as on the disk. An archive inside an
archive opens the same way, as deep as they go.

| Kind | What ffss does with it |
| --- | --- |
| ZIP, and what is one inside: `.jar`, `.apk`, `.cbz`, `.whl`, … | Reads, makes and changes |
| 7z | Reads, makes and changes |
| TAR, alone or packed with gzip, bzip2, xz, zstd, lz4, lzip | Reads, makes and changes |
| RAR, and TAR packed with the old `.lzma` | Reads |
| ISO disc images, CAB, LZH, XAR and `.pkg`, cpio, `ar` with `.deb` and `.a` | Reads |
| One packed file, such as `notes.txt.gz` | Reads, as a folder of one file |

- **In a ZIP, 7z or TAR archive** files are pasted and dropped in,
  renamed, moved, deleted, and folders made, as in a folder. A change
  writes the archive anew beside the old one and then takes its place,
  so one that fails or is stopped leaves the archive as it was. That
  also holds for an archive inside other archives: the change is put
  back into each one around it.
- **Edit > Pack into an archive…** makes a new one of what is selected.
  The ending of its name says which kind: `.zip`, `.7z`, `.tar`,
  `.tar.gz`, `.tar.xz`, `.tar.zst` or `.tar.bz2`, to be chosen there.
  A password typed there locks a new ZIP archive (with AES) or a new 7z
  archive, whose names are locked too. The other kinds have no lock.
- **A change to a ZIP archive is quick**: what stays is copied as it is
  packed. A 7z archive and a packed TAR archive are unpacked and packed
  again whole, so a change to a large one takes as long as packing it
  did. A `.tar.zst` that ffss writes is packed fast and less tightly
  than the `zstd` program packs.
- **An archive locked with a password** asks for it when a file of it is
  read: ZIP (the old lock and AES), 7z and RAR, also where the names are
  locked too. The password is kept until ffss is closed, and written
  nowhere. Closed without an answer, the question comes back with
  Edit > Unlock the archive…. What comes into a locked ZIP or 7z
  archive is locked with the same password; in a ZIP archive that is
  AES, which Windows' own unpacker does not open.
- **An archive has no trash.** Delete asks there, and then deletes for
  good.
- **A file opened from an archive** is unpacked for its program. When
  the program saves it, ffss asks whether the changed file goes back
  into the archive.
- **The other kinds are read only**, which the line above the list
  says. Copy the files out to change them.
- A document that is a ZIP archive inside, such as `.docx`, opens in its
  program as before. Right-click > Open as a folder looks into it.
- The Preview pane lists what is in the archive under the cursor.

All of it is read by libraries written in Rust: nothing has to be
installed for any kind. What is not there yet:

- Links inside an archive are listed and left where they are.
- 7z archives packed with zstd, which only a variant of 7-Zip writes.

## The flat view

View > Flat view (F9) lists the files of the folder shown and of
every folder below it, in one list of the Files pane, each by its path
from there: `2026/rome/a.jpg`. Folders are not listed, their files are.
Order the list by size to find the largest files of a tree, select them
by a pattern, and copy, move, rename or delete them where they are as
in any folder. Hidden folders are passed over unless hidden files show,
and a link to a folder is not followed. Up to 100,000 files are listed.
The list is read again after Ctrl+R and after each task; F9 again, the
chip **Flat view ✖**, or going to another folder lists the folder alone.

## Jumping to a folder

ffss notes how often each folder is shown and when it was last.
Go > Jump to a folder (Ctrl+J) lists them, the one gone to most often and
most lately first: a folder shown many times today comes before one
shown more often a month ago. Type a few letters of its path, `prj ffss`
say, and Enter goes there. What is no longer gone to falls down the list
and is forgotten in time. The list stays on this machine, and is not
part of an exported setup.

## Bookmarks

Folders you go to often can be kept as bookmarks, listed at the top of
Places. The star in the header of a Files pane adds the folder it shows
and is lit while that folder is a bookmark; a click on a lit star takes
it out again. So does Ctrl+B. The right-click menu of a folder in the
list, and of any entry in Places, has the same.

Ctrl+G lists the bookmarks, each with a number, and goes to one in the
Files pane last used:

- A number goes there at once, without Enter: Ctrl+G and then 2 is the
  second bookmark. With ten or more, 1 waits for Enter or for the second
  digit of 10.
- Letters narrow the list to the bookmarks whose path has them in that
  order: `hve` leaves `/hive` and `/home/verso`. The arrows choose among
  them and Enter goes there, as does a click.
- When typing leaves one bookmark, Enter is still waited for. Tick "Go
  at once when typing leaves one" at the foot of the list to go there
  without it.
- Line 0, "Go to the same folder as in pane:", unfolds into the other
  Files panes on screen, numbered in the same way: Ctrl+G, 0 and then 3
  shows the folder of the third one. Backspace goes back to the
  bookmarks.

## Dragging

Rows can be dragged with the mouse: onto a folder, into another Files
pane, onto a place or a bookmark, or onto a part of the path. That moves
them; with Ctrl held it copies them. The selection goes along when the
row that is dragged is part of it. A label at the pointer says what a
drop would do.

Files dragged from another program and dropped on ffss are copied: onto
a folder, a place or a part of the path into that one, anywhere else in
a Files pane into its folder.

On Wayland, rows can also be dragged out of ffss: the compositor
carries them from the start of the drag, so they reach a program that
lies over ffss's window, or one shown when the window fills the screen,
as well as one beside it. A file manager gets the files, an editor or a
terminal their paths as text. The program that receives them decides
between a copy and a move. Dropped back on ffss, they are moved, or
copied with Ctrl held, as in any drag inside it.

The window library ffss is built on (winit) does neither of the two on
Wayland, so ffss speaks that part of Wayland itself, in
`ffss-ui/src/wl_dnd.rs`. What is not there yet:

- On X11, macOS and Windows files can be dropped on ffss but not dragged
  out of it.
- On Wayland only the main window takes part. A window that a pane was
  moved out into neither takes drops from other programs nor starts a
  drag to them.
- Ctrl is not looked at once the compositor carries the files.

## Files with more than one name

A file can have hard links: the same file, under a name in another
folder too. Such a file has its own icon, 📑 in place of 📄, and its
right-click menu has **Other names**, which lists the others. A click on
one shows it in its folder, with the cursor on it. A name in the trash
says so.

The list is there at once: on Windows the system keeps it, and on Linux
and macOS ffss knows the names of the files under your home folder (see
below) and with them which names are the same file.

Only for a name that is outside your home folder does ffss look through
the disk while the menu is open: in the file's folder and everything
under it first, then the folder above, and so on up to the top of the
disk the file is on. It stops when it has found them all, or when the
menu closes.

## The names of all your files

ffss reads the names of everything under your home folder beside the
window when it starts, and keeps them in memory with the size and the
date of each. What is on another disk that is mounted under your home
folder, such as a network share, is left out. Three things come from
that, each without reading the disk for the answer:

- **Search** (Ctrl+F, or View > Search names): type a part of a
  name, and every file and folder whose name contains it is listed as
  you type, whatever the case and whatever marks its letters have:
  `rome` finds `Rôme.png`, and `zalia` finds `žalia.txt`. Of several
  words, each has to be in the name, or in the name of a folder above
  it as long as another one is in the name: `tax 2026` finds `2026.csv`
  in the folder `tax`. What was typed is marked in each name, and a
  click shows the file in its folder.

  The best fit is first: a name that is the word, then names that start
  with it, then names with a word that starts with it, then names that
  have it somewhere inside. Among names that fit as well, what was
  changed last is first. A click on a heading orders by that column
  instead, a second click the other way, and a third is the best fit
  again. The order is over everything that was found, not only over
  what is listed: with ten thousand found and the first 2000 listed,
  the largest listed are the largest there are. **List more** lists as
  many again.

  **Show all in a Files pane** lists what was found in a Files pane,
  each file by its path from the folder that holds them all
  (`letters/to-anna.txt`). There everything a Files pane does works on
  them at once: copy or move them to the other pane, rename many,
  delete, make checksums, run your own commands. Ctrl and a click
  select some of what was found, and Shift and a click a range, to show
  only those. The chip **Found files ✖** above the list, or going to
  another folder, lists the folder alone again.

  When fewer than ten names are found, names that are close to a word
  are listed after them, in a fainter colour: one with a letter wrong,
  missing, too many or swapped (`reprot` finds `report.pdf`; a word of
  nine letters or more may have two such slips, one of fewer than five
  none), and one whose words begin with the letters typed (`lta` finds
  `Letter to Anna.txt`). A word in quotes is never taken that loosely.

  The text can ask for more than a part of a name:

  | Typed | Finds |
  | --- | --- |
  | `rome anna` | Names with both words in them, whatever the case |
  | `"to anna"` | Names with this text, spaces and all, as it is written |
  | `rome -draft`, `not:*.tmp`, `-type:folder` | What does not have it: a dash or `not:` turns round whatever follows |
  | `anna\|ben`, `*.jpg\|*.png`, `size:>1gb \| type:video` | What holds for either |
  | `path:photos/2026` | What has this text in its path, the folders and the name |
  | `*.jpg`, `rome*`, `a?.txt` | Names that fit the pattern as a whole: `*` is any run of characters, `?` is one |
  | `regex:^img_\d+` | Names in which the regular expression is found. The **Regex** box makes the whole text one |
  | `size:>10mb`, `size:<1kb`, `size:1mb..2gb`, `size:empty` | Files of that size |
  | `date:today`, `date:yesterday`, `date:7d`, `date:2026-11`, `date:<2026`, `date:2025..2026-03` | What was last changed then: `7d` is the last seven days |
  | `ext:jpg;png` | Files whose name ends so |
  | `type:picture` | Files of a kind: `picture`, `video`, `audio`, `document`, `archive`, `code`, or `folder` and `file` |

  All that is typed has to hold: `*.pdf size:>1mb date:2026` is this
  year's large PDF files. The three lists in the pane set a kind, a size
  and a date without typing.

  **Search names under this folder** (in the View menu and the command
  search, and in the menu of a folder that was found) keeps a search to
  what is under one folder. The pane then names the folder, and a click
  on that name looks everywhere again.

  The **Searches** menu of the pane has **Save this search**, the
  searches you saved and the ones you went somewhere from lately, each
  asked again with a click. It also has the names of folders that a
  search passes over, such as `node_modules, .git`: what is in a folder
  of such a name is left out wherever the folder is, the pane says how
  many were left out, and **List those too** lists them for that one
  search. The saved searches and those names are part of an exported
  setup.

  **Inside files** opens a box for a text, and lists the files that
  have it in them, with the first line that has it. It is off until you
  tick it, since it is much slower than a search of names. Nothing is kept of what is in your files:
  they are read from the disk when you ask, and only the files that the
  name, the size, the date and the kind ask for. So ask for those as
  well, since reading every file of a home folder takes a while. The
  pane says how far it is, and **Stop reading** ends it. Files that are
  not text are left out: programs, pictures, films, archives, and PDF
  and office documents too, whose text is packed. The first 2000 files
  found are listed.

  A search looks through your home folder. Tick **All disks** in the
  pane, or press Ctrl+F once more while the search has the keys, and it
  looks through every disk of this machine. Edit > Search names in all
  disks says which of the two a search starts with, and is kept.

  Edit > Search names shortcut says where Ctrl+F (and Search names
  under this folder) takes you when a Search pane is already open:
  to that pane wherever it is (the usual), to one in the workspace
  that shows or in a drawer (a hidden drawer slides in), only to one
  that shows now, or always to a new Search pane. When none is within
  reach, a new one opens in the workspace that shows.
- **How large a folder is** with all that is in it, in the size column
  of the Files pane. A file with several names is counted once.
- **The other names** of a file with hard links.

The other disks are read the first time a search asks for all disks,
or when ffss starts if that is your usual choice, and then again with
the home folder. A large disk takes a while the first time: the search
lists what was read so far and says that more is coming. What is
mounted from another machine is not read, since that can take hours; on
macOS and Windows ffss cannot tell such a disk from one of its own, and
reads it.

The names follow the disk from then on. A file that any program makes,
renames, writes to or deletes is in the search a moment later, and in
the sizes of the folders above it, wherever it is: its folder does not
have to be on screen. Ctrl+R reads all the names again.

On Linux the system lets a user watch only so many folders at once
(`fs.inotify.max_user_watches`, a share of the memory unless it was
set), for all their programs together. ffss takes half of that at most,
for the folders nearest your home folder first, and says so once when
that is not all of them. It looks at the others every half minute, so
a file that came or went there is found a little later, and one that
only grew at the next reading of all names. To have every folder
watched, raise the limit, for example with
`sudo sysctl fs.inotify.max_user_watches=1048576`.

The names are kept in a file between runs, so that the search works as
soon as the window is there, before the disk was read again. The file is
in the folder your system has for caches (`~/.cache/ffss` on Linux,
`~/Library/Caches/ffss` on macOS, `%LOCALAPPDATA%\ffss` on Windows). It
holds the names of your files and nothing of what is in them.

## Folders stay up to date

A folder on screen is watched: when any program adds, changes or removes
something in it, the list follows by itself. Where the system cannot
watch a folder, as on some network disks, Ctrl+R reads it again.

## Folders on other machines

On Linux, what is mounted from another machine is listed in Places
wherever it is mounted: shares of Windows and NFS, and what `sshfs`,
`rclone mount` and the like mount. So are the servers that GNOME's Files
is connected to (SFTP, WebDAV, SMB, FTP, Google Drive), under names such
as `nas.local (SFTP)`: connect there, or with `gio mount sftp://nas.local`.
On macOS and Windows such shares are volumes and drives, and listed as
those.

The system does not tell what another machine changes in such a folder,
so one on screen is read again every 15 seconds on Linux. Ctrl+R reads it at
once.

## Servers (SFTP, WebDAV)

A folder on a server that speaks SSH is gone to without mounting it.
Connect to a server… in the Go menu and in the command list, or a path
typed at the top, takes `sftp://anna@nas.local` or, with a port and a
folder, `sftp://anna@nas.local:2222/srv/films`. Without a folder it is
the home folder there, which is written `~`: `sftp://nas.local/~/films`.
ffss can be started with such a path as well.

- **Signing in** goes as with `ssh`. A name that `~/.ssh/config` knows
  stands for its machine, user, port and keys. The keys of the agent are
  tried first, then the key files, then a password. A machine seen for
  the first time shows the fingerprint of its key and asks; one that is
  trusted is written to `~/.ssh/known_hosts`. A machine whose key is no
  longer the one written there is refused.
- **A password or the passphrase of a key** is kept while ffss runs, to
  sign in again when the connection is lost, and nowhere else.
- **Files** are listed, previewed, copied and moved there and back,
  between two servers, renamed, deleted, made, and their permissions
  set. A file is written under another name and then takes its place,
  so a copy that fails leaves what was there. Enter on a file fetches it
  and opens it; when its program saves it, ffss asks whether to put it
  back.
- **A server has no trash.** Delete asks there, and then deletes for
  good.
- A folder there on screen is read again every 15 seconds.

Not there yet: an archive on a server opens as a file, not as a folder;
a picture there is not previewed as a picture; nothing is copied straight
between an archive and a server; a server that asks more than a password
when signing in, or whose key is signed by a certificate, cannot be
signed in to.

### WebDAV

Nextcloud, ownCloud, many NAS boxes and web servers set up for it share
files over WebDAV, which is HTTP with a few more requests. Such a folder
is written `davs://` for HTTPS and `dav://` for plain HTTP, with the
folder the server gives: `davs://anna@cloud.example.com/remote.php/dav/files/anna`
for Nextcloud. An address that starts with `https://` is taken as well.

- **Signing in.** With a name before the server, the password is asked
  for and sent with each request (HTTP Basic). Over `dav://` it goes
  unencrypted: use `davs://` wherever the server has it. Without a name,
  nothing is sent, and a server that wants one says so. The certificate
  of an HTTPS server is checked as the system checks it, so one you
  added to the system is taken (on Android, against the usual list).
- **Files** are listed, previewed, copied and moved there and back,
  renamed, deleted and made, as on an SFTP server. A file that is
  written is kept on this machine until it is whole and then sent at
  once, since not every server takes a file whose length it is not told.
- WebDAV has no links and no permissions of Unix, and most servers keep
  the time a file arrived, not the time it was changed: a copy there is
  as new as the copy.

## The setup in a file

A setup that took an evening to get right should not live in one
machine. Edit > Export setup… writes everything you arranged and chose
to one file, `ffss-setup.json`: to keep it, to take it to another
machine, or to give it to someone who wants ffss as you have it.


- the workspaces, the windows beside the main one and the drawers, with
  every pane and what it shows;
- which bars show, and which kinds of pane are offered;
- the bookmarks;
- the keys and mouse buttons you gave to commands, and your presets of
  them;
- the theme in use, your own themes, the font and the zoom;
- the settings: vim keys, where a search starts, the folders a search
  passes over and the searches you saved, what a swipe does, whether
  copies wait for one another and are checked, how much room the kept
  files may take, and your own commands;
- the rows of Edit > File types: the program that opens a kind of file,
  and the colour of its name. A program is named as this machine has
  it, so leave the part unticked on a machine that has other programs.

Left out is what belongs to one machine or one run: the folders shown
lately, the programs files were opened with, the history of changes and
the files kept for Undo. Passwords are never written anywhere.

Edit > Import setup… reads such a file and lists what each part of it
holds. Tick the parts to take: each takes the place of what is here
now, except that your own themes stay beside the ones of the file. With
the cursor on a `.json` file, that file is read at once. "Put back what
was before" undoes what the file changed, until ffss is closed.

A file from an older ffss lacks parts and settings, which then stay as
they are. A file from a later ffss may have parts this version does not
know: they are named and left in the file, and the rest is offered. A
file that is there already is replaced only after a question. Both
commands are in the command search (F3) too.

## What is not there yet

Files can be dragged out into other programs only on Wayland (see
Dragging).

## Problems and ideas

Open an [issue](https://github.com/koziserek/ffss/issues) and say which
version and system you use, what you did and what happened. Leave out the
names of files and folders you would not show, and passwords: an issue is
public.

The app writes one with you under Help > Report issue or idea…: it adds
the version and the system, and the note of the last crash when there is
one, can take a picture of its window for you to mark up, and opens the
new issue in your browser, where you send it. The picture goes onto the
clipboard, to be pasted there. ffss sends nothing itself.

## Install

Each release on GitHub has:

- `ffss-<version>-linux-x86_64.tar.xz`: the program, for any
  distribution with glibc 2.31 or newer. Its `install-desktop.sh` adds
  the menu entry and the icon.
- `ffss-<version>-linux-x86_64.flatpak`: `flatpak install` it on a
  machine that has Flathub, then `flatpak run io.github.koziserek.ffss`.
  Later versions then come from ffss's Flatpak repository.
- `ffss-<version>-windows-x86_64.zip`: `ffss-app.exe`, which needs no
  installing.
- `ffss-<version>-macos-arm64.tar.xz`: `ffss.app`, for Apple silicon
  (see Making a release for what macOS asks the first time).
- `ffss-<version>-android-arm64.apk`: for an Android tablet (see On an
  Android tablet). Each release is signed with the same key, so it
  installs over the one before.

The package for the Microsoft Store is made by the MSIX workflow for each
tag; `packaging/msix/STORE.md` says how it gets into the Store.

The Flatpak also comes from a signed repository of ffss's own (not
Flathub), and then updates with your other Flatpaks, with `flatpak
update` or in your software centre:

```sh
flatpak install --user https://koziserek.github.io/ffss/ffss.flatpakref
flatpak run io.github.koziserek.ffss
```

Or add the repository first, under a name of your own, and install
from it:

```sh
flatpak remote-add --user --if-not-exists ffss https://koziserek.github.io/ffss/ffss.flatpakrepo
flatpak install --user ffss io.github.koziserek.ffss
```

On NixOS, use the flake instead (see Build and run).

### Folders that other programs open

On Linux, one ffss runs for you. Starting it again while it runs, from
the menu or as `ffss-app some/folder`, shows that folder in a new Files
pane of the window that is there and brings it forward. Started with no
folder, it only brings the window forward. `ffss-app --new-instance`
opens a window of its own all the same.

ffss's menu entry says it opens folders, so the desktop offers it for
them. To have the folders that other programs open with the desktop
(`xdg-open ~/Music`) shown in ffss, make it the program for folders:

```sh
xdg-mime default ffss.desktop inode/directory                     # tar.xz
xdg-mime default io.github.koziserek.ffss.desktop inode/directory  # Flatpak
```

or choose it under Default Applications in your desktop's settings,
where it lists a file manager. `xdg-mime query default inode/directory`
says which one it is now.

## Build and run

```sh
cargo run -p ffss-app                # starts in the home folder
cargo run -p ffss-app -- some/folder # starts there
./check.sh                           # formatting, clippy, tests
```

On Linux the window needs the usual libraries for X11 or Wayland and
OpenGL or Vulkan.

On NixOS, or anywhere with Nix, the flake brings Rust and those
libraries:

```sh
nix run                              # builds ffss and starts it
nix build                            # the program is result/bin/ffss-app
nix profile install .                # installs it, with its menu entry
nix develop                          # a shell where cargo run and ./check.sh work
./check-nix.sh                       # ./check.sh inside that shell
```

Add `--extra-experimental-features 'nix-command flakes'` to `nix` where
flakes are not turned on.

### On an Android tablet

ffss also runs on an Android tablet (Android 11 or newer), as the same
interface as on a desktop: it is made for a tablet with a mouse, a
keyboard or a pen, not for a phone. A finger scrolls, taps and
holds (below), but nothing else is made for fingers.

```sh
android/build.sh                     # dist/android/ffss-<version>.apk
nix develop .#android --command android/build.sh   # the same, with Nix
```

The script says what it needs (the Android SDK and NDK, Gradle). Each
release has the APK, and each pull request's check also builds one and
keeps it with the run.
Install it with `adb install` or by opening the file on the tablet; ffss
asks for access to all files on its first start, and home is the
tablet's storage. What is different there:

- The status line sits in the strip under Android's own bar, where
  nothing can be clicked, and stays one size whatever the zoom.
- A pen's hover works, its first side button is the right button, its
  second the middle one, and its third opens the search over commands.
- A finger slid over a list, a page or a picture scrolls it, and a
  flick goes on for a while. A tap clicks and two taps open. To drag a
  file, a pane's edge or a column, hold the finger still for half a
  second and then move it; held and lifted without moving, it opens the
  menu of what is under it, as the right button does. A pen and a mouse
  still drag at once.
- The keyboard on the screen shows and hides with a tap of three
  fingers; ffss never brings it up by itself.
- Android has no trash: Delete asks, then deletes for good. Files that
  are copied stay inside ffss, and panes have no windows of their own.

## Making a release

`./release-nix.sh` makes a release on your own machine with Nix. It
brings main up to date, tests and merges the open pull requests one by
one, sets the next version, and builds `dist/release`:

```sh
./release-nix.sh --dry-run           # only says what it would merge and release
./release-nix.sh                     # merges, sets the version, builds the Linux archive
./release-nix.sh --publish           # also Windows, macOS, the Flatpak and Android, the tag and the release
./release-nix.sh --help              # everything it does, and the other options
```

The Linux archive runs on other distributions too (glibc 2.31 or
newer); its `install-desktop.sh` adds the menu entry and the icon. It
needs `gh auth login` done once.

With `--publish`, the Flatpak goes into ffss's own Flatpak repository,
on the `gh-pages` branch, which GitHub Pages serves at
https://koziserek.github.io/ffss. The repository is signed with a key
that the first release makes in `~/.local/share/ffss-release/gnupg`: keep
a copy of that folder, since an installed ffss takes updates only when
they are signed with that same key. The first release also turns GitHub
Pages on for the branch. `--publish` needs Flatpak installed with the
system (on NixOS: `services.flatpak.enable = true`).

```sh
./release-flatpak.sh --install       # builds the Flatpak and installs it for you, to try it
./release-flatpak.sh --flathub DIR   # what Flathub takes for this release
```

`--publish` also signs the Android package with a key of your own, so
that a tablet installs each release over the one before. Make it once
with `android/key.sh` (it goes to `~/.config/ffss/android.keystore`) and
keep a copy: a package signed with another key installs only after ffss
is taken off the tablet, with its settings.

[packaging/flatpak/FLATHUB.md](packaging/flatpak/FLATHUB.md) says how to
put ffss on Flathub as well, and why it asks for what it asks.

**macOS.** `ffss-<version>-macos-arm64.tar.xz` holds `ffss.app`, for
Apple silicon only; there is no build for Intel Macs. It is built on
Linux, no Mac needed: zig links it against Apple's SDK, which the flake
fetches, and rcodesign signs it ad hoc. It is not signed with a Developer
ID nor notarized, so a Mac that downloads it asks once to allow it, under
System Settings > Privacy & Security (Control-click > Open before macOS
15). macOS asks
once before ffss may list Desktop, Documents, Downloads, and disks that
are connected or on the network; Full Disk Access (System Settings >
Privacy & Security) is needed for folders such as `~/Library/Mail`. An app
signed ad hoc is asked again after each update, since macOS knows it by
its signature.

**Flatpak.** The id is `io.github.koziserek.ffss`, as on macOS. Its
sandbox gives ffss:

- every file and disk (`--filesystem=host`). The system's own `/usr` and
  `/etc` are under `/run/host`: `/usr` in ffss is the Flatpak runtime's.
- the user's trash: ffss is started with `XDG_DATA_HOME` set to
  `~/.local/share`, so the trash is the one the desktop shows, and the
  settings are those of ffss installed any other way.
- the system's programs, through `flatpak-spawn --host`
  (`--talk-name=org.freedesktop.Flatpak`). The Terminal pane runs your
  shell on the system, and Open with runs the program you name there.
  So do the programs and actions of the desktop that the menu of a row
  lists.
  This is a way out of the sandbox, which Flathub accepts only with a
  reason given.
- opening a file with its usual program, which goes through the
  desktop's portal and may ask which program to use.

[AGENTS.md](AGENTS.md) says how the code is laid out and which rules a
change has to keep.

## Licence

Copyright (c) 2026 Jakub Sadowski. ffss is licensed under either of
[Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT),
at your option.
