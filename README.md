# ffss

A file manager for Linux, macOS and Windows, written in Rust with egui.

The window is made of panes. Any pane can become any other kind from its
header, be split, moved into a tab, or taken out into a window of its
own. Workspaces keep a layout each, and the app comes with three:

- **Browse**: Places, Files, and a Preview with Tasks and Messages as
  tabs beside it.
- **Columns**: the parent folder, the folder, and what is under the
  cursor, side by side.
- **Two panes**: Places and two Files panes.

## The panes

| Pane | What it shows |
| --- | --- |
| Files | A folder: name, size and when it was changed. Click a heading to order by it. |
| Parent | The folder above the one the Files pane is in. |
| Preview | The file under the cursor as text, or the folder under it as a list. |
| Places | The bookmarks, the home folder, its usual folders, and the disks. |
| Tasks | What is being copied, moved or deleted, how far each is, and how each ended. A running one can be stopped. |
| Messages | What the app said, newest last. |

## Keys

| Key | What it does |
| --- | --- |
| Arrows, Page Up, Page Down, Home, End | Move the cursor |
| Enter | Go into the folder, or open the file with its usual program |
| Backspace, Alt+Up | Go to the parent folder |
| Alt+Left, Alt+Right | Back and forward |
| Alt+Home | Go to the home folder |
| Letters | Jump to the first name that starts with them |
| Ctrl+L | Go to a folder by typing its path |
| Ctrl+E | Go to a folder shown lately |
| Ctrl+D | Add this folder to the bookmarks, or take it out |
| Space | Select what is under the cursor, and go to the next |
| Shift+arrows, Shift+click | Select a range |
| Ctrl+click | Select one more, or one less |
| Ctrl+A, Esc | Select all, select nothing |
| Ctrl+C, Ctrl+X | Note the selected files, to copy or to move them |
| Ctrl+V | Copy or move them into this folder |
| F2 | Rename |
| Ctrl+Shift+N | New folder |
| Delete | Move to the trash |
| Shift+Delete | Delete for good, after asking |
| F5 | Read the folder again |
| Ctrl+H | Show or hide hidden files |
| F3 | Search the commands and places |
| Ctrl+S | Go to a workspace or a pane |
| Ctrl+, | Change the shortcuts |

Every command is in the search (F3) and can be given another shortcut.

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
- Delete moves to the trash of the system. Only Shift+Delete deletes for
  good, and it asks first.
- A copy into the folder the file is already in makes a second one.

## Bookmarks

Folders you go to often can be kept as bookmarks, listed at the top of
Places. The star in the header of a Files pane adds the folder it shows
and is lit while that folder is a bookmark; a click on a lit star takes
it out again. So does Ctrl+D. The right-click menu of a folder in the
list, and of any entry in Places, has the same.

## Dragging

Rows can be dragged with the mouse: onto a folder, into another Files
pane, onto a place or a bookmark, or onto a part of the path. That moves
them; with Ctrl held it copies them. The selection goes along when the
row that is dragged is part of it. A label at the pointer says what a
drop would do.

Files dragged from another program and dropped on a Files pane are
copied into its folder. This works on X11, macOS and Windows. On Wayland
the window library ffss is built on (winit) does not pass drops on yet;
starting ffss with `WAYLAND_DISPLAY` unset runs it through XWayland,
where they arrive.

Dragging files out of ffss into another program is not there yet: the
same library cannot start such a drag on any system.

## Folders stay up to date

A folder on screen is watched: when any program adds, changes or removes
something in it, the list follows by itself. Where the system cannot
watch a folder, as on some network disks, F5 reads it again.

## What is not there yet

Files cannot be dragged out into other programs, and many files cannot
be renamed at once.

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

[AGENTS.md](AGENTS.md) says how the code is laid out and which rules a
change has to keep.

## Licence

Copyright (c) 2026 Jakub Sadowski. All rights reserved. The terms are
not decided yet; see [LICENSE](LICENSE).
