#!/usr/bin/env bash
# Makes ffss.app and a disk image of it, on a Mac. A Mac is needed: the
# program links against Apple's frameworks, and only Apple's tools sign
# and notarize. Run it after ./release-nix.sh, on the commit that is
# released, and it adds the disk image to that release on GitHub.
#
#   1. Builds ffss-app for Apple silicon and for Intel Macs, and joins the
#      two into one program that runs on both.
#   2. Makes dist/macos/ffss.app around it: the program, its icon, and
#      Info.plist with the version of the crates.
#   3. Signs the app. With FFSS_SIGN_IDENTITY it is signed with that
#      Developer ID, with the hardened runtime that notarizing asks for.
#      Without it, it is signed ad hoc: it runs on this Mac, but a Mac
#      that downloads it says it cannot check who made it (see below).
#   4. Makes dist/macos/ffss-<version>-macos-universal.dmg: the app and a
#      link to Applications, to drag it onto. Signed too, with the identity.
#   5. With FFSS_NOTARY_PROFILE as well, sends the disk image to Apple to be
#      notarized, waits for the answer and staples it to the image, so that
#      it opens without a warning also with no network.
#
#   ./release-macos.sh             build, bundle, sign, the disk image
#   ./release-macos.sh --upload    and add it to the release of this version
#   ./release-macos.sh --arch arm64  only for Apple silicon (or x86_64)
#
#   FFSS_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)"
#                       what `security find-identity -v -p codesigning`
#                       lists; it has to be in your keychain
#   FFSS_NOTARY_PROFILE=ffss
#                       made once with
#                       xcrun notarytool store-credentials ffss \
#                         --apple-id you@example.com --team-id TEAMID
#                       (it asks for an app-specific password)
#
# It needs Xcode's command line tools (xcode-select --install) and rustup,
# which this adds the two targets to. --upload needs `gh auth login` and
# the release on GitHub, which `./release-nix.sh --publish` makes; the
# line for the disk image is added to its SHA256SUMS.
#
# An app signed ad hoc can still be opened on another Mac: Control-click
# it and choose Open, or on macOS 15 and later, open it once and allow it
# under System Settings > Privacy & Security. Notarizing takes that step
# away and needs a paid Apple Developer account.
set -euo pipefail
cd "$(dirname "$0")"

upload=0 archs=(arm64 x86_64)
while (( $# )); do
  case "$1" in
    --upload) upload=1 ;;
    --arch)
      case "${2:-}" in
        arm64 | x86_64) archs=("$2") ;;
        *) echo "--arch takes arm64 or x86_64" >&2; exit 2 ;;
      esac
      shift ;;
    -h | --help) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; exit ;;
    *) echo "unknown option $1; see $0 --help" >&2; exit 2 ;;
  esac
  shift
done

[[ "$(uname -s)" == Darwin ]] ||
  { echo "This builds for macOS and has to run on a Mac." >&2; exit 1; }
for tool in cargo rustup lipo codesign hdiutil; do
  command -v "$tool" >/dev/null ||
    { echo "$tool is missing. Install rustup (https://rustup.rs) and Xcode's command line tools (xcode-select --install)." >&2; exit 1; }
done

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/ffss-app/Cargo.toml | head -n 1)
identity=${FFSS_SIGN_IDENTITY:-}
profile=${FFSS_NOTARY_PROFILE:-}
if [[ -n "$profile" && -z "$identity" ]]; then
  echo "FFSS_NOTARY_PROFILE needs FFSS_SIGN_IDENTITY: Apple notarizes only what a Developer ID signed." >&2
  exit 1
fi
say() { printf '\n== %s\n' "$*"; }

# ---- 1. The program, for each kind of Mac, then one of both
# The oldest macOS it is built for; Info.plist says the same.
export MACOSX_DEPLOYMENT_TARGET=11.0
programs=()
for arch in "${archs[@]}"; do
  target=${arch/arm64/aarch64}-apple-darwin
  say "ffss $version for $target"
  rustup target add "$target" >/dev/null
  cargo build --profile dist --locked --target "$target" -p ffss-app
  programs+=("target/$target/dist/ffss-app")
done

out=dist/macos
app=$out/ffss.app
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/ffss-app" "${programs[@]}"

# ---- 2. The bundle
say "ffss.app"
sed "s/@VERSION@/$version/g" crates/ffss-app/assets/macos/Info.plist > "$app/Contents/Info.plist"
cp crates/ffss-app/assets/icon/icon.icns "$app/Contents/Resources/ffss.icns"
printf 'APPL????' > "$app/Contents/PkgInfo"
plutil -lint "$app/Contents/Info.plist" >/dev/null

# ---- 3. Signing the app
if [[ -n "$identity" ]]; then
  say "Signing with $identity"
  codesign --force --timestamp --options runtime --sign "$identity" "$app"
else
  say "Signing ad hoc (no FFSS_SIGN_IDENTITY)"
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

# ---- 4. The disk image
if (( ${#archs[@]} == 2 )); then kind=universal; else kind=${archs[0]}; fi
dmg=$out/ffss-$version-macos-$kind.dmg
say "$(basename "$dmg")"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "ffss $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"
[[ -z "$identity" ]] || codesign --force --timestamp --sign "$identity" "$dmg"

# ---- 5. Notarizing
if [[ -n "$profile" ]]; then
  say "Notarizing (this takes a few minutes)"
  xcrun notarytool submit "$dmg" --keychain-profile "$profile" --wait
  xcrun stapler staple "$dmg"
  spctl --assess --type open --context context:primary-signature -v "$dmg"
fi

say "Done"
ls -l "$out"

if (( upload )); then
  say "Adding it to the release v$version on GitHub"
  gh release view "v$version" >/dev/null ||
    { echo "There is no release v$version on GitHub yet. Make it with ./release-nix.sh --publish first." >&2; exit 1; }
  sums=$stage/sums
  mkdir "$sums"
  gh release download "v$version" --pattern SHA256SUMS --dir "$sums" 2>/dev/null || touch "$sums/SHA256SUMS"
  name=$(basename "$dmg")
  grep -v "  $name\$" "$sums/SHA256SUMS" > "$sums/new" || true
  (cd "$out" && shasum -a 256 "$name") >> "$sums/new"
  mv "$sums/new" "$sums/SHA256SUMS"
  gh release upload "v$version" "$dmg" "$sums/SHA256SUMS" --clobber
fi
