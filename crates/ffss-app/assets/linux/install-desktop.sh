#!/usr/bin/env bash
# Gives ffss a menu entry and an icon for your user, with ffss-app staying
# in this folder. A Wayland desktop has no other way to learn the icon: a
# program cannot hand one to its windows there, so the desktop looks for a
# menu entry called ffss.desktop, the app id of ffss's windows, and takes
# the icon that entry names.
#
#   ./install-desktop.sh            add or refresh the entry and the icon
#   ./install-desktop.sh --remove   take both away again
#
# Run it again after moving this folder: the entry holds the full path of
# ffss-app. Nothing outside your home directory is touched.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$data/applications/ffss.desktop
icon=$data/icons/hicolor/256x256/apps/ffss.png

# Desktops that keep a cache of the menu entries read them again.
refresh() {
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data/applications" >/dev/null 2>&1 || true
  fi
  # A changed folder date is what makes an icon theme be read again.
  [[ ! -d "$data/icons/hicolor" ]] || touch "$data/icons/hicolor"
}

case "${1:-}" in
  --remove)
    rm -f "$entry" "$icon"
    refresh
    echo "Removed $entry and $icon."
    exit
    ;;
  "") ;;
  -h | --help) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; exit ;;
  *) echo "usage: $0 [--remove]" >&2; exit 2 ;;
esac

for file in ffss-app ffss.desktop ffss.png; do
  [[ -f "$here/$file" ]] ||
    { echo "$file is not in $here; run this from the unpacked ffss folder." >&2; exit 1; }
done

# The path as an Exec argument: in double quotes with \ " ` $ escaped, then
# every \ doubled as in any value of a .desktop file, and % doubled because
# a single one starts a field code such as %f.
exec_path=$(printf '%s' "$here/ffss-app" |
  sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')

mkdir -p "$(dirname "$entry")" "$(dirname "$icon")"
# Only the Exec line differs from the entry in the archive, which expects
# ffss-app on the PATH. awk prints the path as it is; sed would read its
# \ and & as its own.
EXEC_PATH=$exec_path awk '
  /^Exec=/ { print "Exec=\"" ENVIRON["EXEC_PATH"] "\" %U"; next }
  { print }
' "$here/ffss.desktop" > "$entry"
install -m644 "$here/ffss.png" "$icon"
refresh

echo "Installed $entry"
echo "      and $icon"
echo "Close ffss and start it again to see the icon. If it still does not"
echo "show, log out and in once: some desktops read new entries only then."
