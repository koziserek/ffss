#!/bin/sh
# Starts ffss in its Flatpak. Inside a Flatpak, XDG_DATA_HOME is a folder
# of the app's own under ~/.var/app, and a file put in the trash there
# would never reach the trash that the desktop shows. ffss is given the
# whole disk, so it uses the user's real one, and keeps its settings
# beside those of ffss installed any other way.
export XDG_DATA_HOME="${HOST_XDG_DATA_HOME:-$HOME/.local/share}"
exec /app/libexec/ffss-app "$@"
