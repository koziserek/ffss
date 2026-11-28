# Putting ffss on Flathub

ffss's own Flatpak repository (see `release-flatpak.sh`) needs none of
this. Flathub is a second way to get ffss, from the store most people
already have.

## Before the first submission

1. **A screenshot.** Flathub shows at least one and does not take an app
   without it. Take one of the main window (Browse workspace, a folder
   with a few files and a picture under the cursor), about 1600×1000, and
   save it as `packaging/flatpak/screenshots/main.png`. The next
   `./release-nix.sh --publish` puts it on
   https://koziserek.github.io/ffss/screenshots/main.png. Then add this to
   `crates/ffss-app/assets/linux/io.github.koziserek.ffss.metainfo.xml`,
   after `</description>`:

   ```xml
   <screenshots>
     <screenshot type="default">
       <image>https://koziserek.github.io/ffss/screenshots/main.png</image>
       <caption>The Browse workspace: places, a folder, and a preview</caption>
     </screenshot>
   </screenshots>
   ```

2. **The files.** On the released commit:

   ```sh
   ./release-flatpak.sh --flathub /tmp/ffss-flathub
   ```

   writes `io.github.koziserek.ffss.yml`, with the release tag as its
   source, and `cargo-sources.json`.

3. **The pull request.** Fork https://github.com/flathub/flathub, make a
   branch from `new-pr`, add those two files, and open a pull request
   against `new-pr`, as https://docs.flathub.org/docs/for-app-authors/submission
   says. Paste the reasons below into it.

Once Flathub accepts it, ffss gets a repository
`flathub/io.github.koziserek.ffss`, and each release is a pull request
there with the files of `--flathub`.

## Why ffss needs what it asks for

Flathub's reviewers ask about each permission beyond the usual ones.
These are the reasons, ready to paste.

- `--filesystem=host`, `--filesystem=host-os`, `--filesystem=host-etc`:
  ffss is a file manager. Its job is to list, open, copy, move, rename and
  delete the user's files anywhere: home, other disks under `/media`,
  `/mnt` and `/run/media`, and system folders the user wants to look at.
  A portal hands an app one file or folder at a time, which cannot back a
  file manager.
- `--filesystem=xdg-run/gvfs`: network shares that the desktop mounts for
  the user are listed and opened like any other folder.
- `--talk-name=org.freedesktop.Flatpak`: ffss has a Terminal pane, a
  shell in the folder being shown, and an "Open with" command that runs a
  program the user names on a file. Both are only of use with the user's
  own shell and programs, which are on the host, so ffss starts them with
  `flatpak-spawn --host`. Inside the sandbox there would be only the
  runtime's `sh` and none of the user's tools. Opening a file with its
  usual program goes through the OpenURI portal, not through this.
- `--device=dri`: the window is drawn with the GPU (egui on wgpu/OpenGL).
- `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`: the window.

ffss also puts the user's trash where the desktop looks for it: it is
started with `XDG_DATA_HOME` set to `~/.local/share`
(`packaging/flatpak/ffss-app.sh`), since in the sandbox that variable
points into `~/.var/app`, and a file moved to the trash there would never
show in the desktop's trash.
