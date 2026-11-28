# ffss

A file manager for Linux, macOS and Windows, written in Rust with egui.

The window is made of panes. Any pane can become any other kind from its
header, be split, moved into a tab, or taken out into a window of its
own. Workspaces keep a layout each, and the app comes with three:

- **Browse**: Places, Files, and a Preview with Messages under it.
- **Columns**: the parent folder, the folder, and what is under the
  cursor, side by side.
- **Two panes**: Places and two Files panes.

## The panes

| Pane | What it shows |
| --- | --- |
| Files | A folder: name, size and when it was changed. Click a heading to order by it. |
| Parent | The folder above the one the Files pane is in. |
| Preview | The file under the cursor as text, or the folder under it as a list. |
| Places | The home folder, its usual folders, and the disks. |
| Messages | What the app said, newest last. |

## Keys

| Key | What it does |
| --- | --- |
| Arrows, Page Up, Page Down, Home, End | Move the cursor |
| Enter | Go into the folder, or open the file with its usual program |
| Backspace, Alt+Up | Go to the parent folder |
| Alt+Left, Alt+Right | Back and forward |
| Alt+Home | Go to the home folder |
| F5 | Read the folder again |
| Ctrl+H | Show or hide hidden files |
| F3 | Search the commands and places |
| Ctrl+S | Go to a workspace or a pane |
| Ctrl+, | Change the shortcuts |

Every command is in the search (F3) and can be given another shortcut.

## What is not there yet

ffss shows files and opens them. It does not copy, move, rename or
delete yet, and it reads a folder again only when asked to (F5).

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
