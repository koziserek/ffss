#!/usr/bin/env bash
# Makes the key that signs the Android package of a release, once.
#
# Android installs a new version over an old one only when both are signed
# with the same key. So this key is made once and kept: with another key,
# everyone has to take ffss off the tablet (which removes its settings)
# and install it again. Keep a copy of the file somewhere safe.
#
#   android/key.sh [FILE]
#
# FILE is ~/.config/ffss/android.keystore unless given, or named by
# FFSS_ANDROID_KEYSTORE. An existing file is left alone. Its password is
# "ffss-android" unless FFSS_ANDROID_KEY_PASSWORD names another: it is not
# meant to stop a build with a question, so the file itself is what has
# to be kept private.
#
# keytool, which comes with Java, need not be installed: where it is not,
# this runs itself in the flake's `android` shell.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

case "${1:-}" in
  -h | --help) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; exit ;;
  -*) echo "unknown option $1; see $0 --help" >&2; exit 2 ;;
esac
file=${1:-${FFSS_ANDROID_KEYSTORE:-${XDG_CONFIG_HOME:-$HOME/.config}/ffss/android.keystore}}
if [[ -f "$file" ]]; then
  echo "The Android key $file exists already."
  exit
fi
if ! command -v keytool >/dev/null; then
  if [[ -z "${FFSS_KEY_SHELL:-}" ]] && command -v nix >/dev/null; then
    echo "keytool is not installed; taking it from the flake's android shell."
    FFSS_KEY_SHELL=1 exec nix --extra-experimental-features 'nix-command flakes' \
      develop "$(dirname "$here")#android" --command "$0" "$file"
  fi
  echo "keytool is not installed: it comes with Java (a JDK)." >&2
  exit 1
fi

mkdir -p "$(dirname "$file")"
password=${FFSS_ANDROID_KEY_PASSWORD:-ffss-android}
# Valid for a hundred years: Android refuses an update once the key of
# the installed app has run out.
(umask 077 && keytool -genkeypair -keystore "$file" -storetype PKCS12 \
  -storepass "$password" -keypass "$password" -alias ffss \
  -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=ffss")
cat <<EOF
Made the key that signs the Android package: $file
Keep a copy of it where you keep such things. Every ffss installed on a
tablet takes updates signed by this key alone.
EOF
