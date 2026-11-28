#!/usr/bin/env bash
# Makes ffss's Flatpak on your own machine, from this checkout, with
# packaging/flatpak/io.github.koziserek.ffss.yml. Run it after
# ./release-nix.sh, on the commit that is released.
#
#   1. Lists every crate of Cargo.lock for flatpak-builder, which builds
#      with no network (packaging/flatpak/cargo-sources.json).
#   2. Builds ffss in the Flatpak SDK, fetching the SDK and its Rust from
#      Flathub the first time (about 1.5 GB, kept for the next run).
#   3. Makes dist/flatpak/ffss-<version>-x86_64.flatpak, a file that
#      installs with `flatpak install ffss-<version>-x86_64.flatpak` on a
#      machine that has Flathub, which the runtime comes from.
#
#   ./release-flatpak.sh                build, and the .flatpak file
#   ./release-flatpak.sh --install      and install it for you, to try it:
#                                       flatpak run io.github.koziserek.ffss
#   ./release-flatpak.sh --upload       and add the file to the release of
#                                       this version on GitHub
#   ./release-flatpak.sh --flathub DIR  write what Flathub takes into DIR
#                                       instead of building: the manifest
#                                       with the release tag as its source,
#                                       and cargo-sources.json
#
# It needs Flatpak itself, installed with the system (on NixOS:
# services.flatpak.enable = true); the rest comes from the flake's
# `flatpak` shell. --upload needs `gh auth login` and the release on
# GitHub, which `./release-nix.sh --publish` makes; the line for the file
# is added to its SHA256SUMS.
#
# To put ffss on Flathub, the first time: run this with --flathub on the
# released commit, fork https://github.com/flathub/flathub, and open a
# pull request against its new-pr branch with those two files, following
# https://docs.flathub.org/docs/for-app-authors/submission. After that,
# Flathub makes a repository flathub/io.github.koziserek.ffss for ffss,
# and each release is a pull request there with the files of --flathub.
set -euo pipefail
cd "$(dirname "$0")"

main() {
  local install=0 upload=0 flathub=""
  while (( $# )); do
    case "$1" in
      --install) install=1 ;;
      --upload) upload=1 ;;
      --flathub) flathub="${2:?--flathub needs the folder to write into}"; shift ;;
      -h | --help) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; exit ;;
      *) echo "unknown option $1; see $0 --help" >&2; exit 2 ;;
    esac
    shift
  done

  local id=io.github.koziserek.ffss here=packaging/flatpak
  local manifest=$here/$id.yml build=$here/build version
  version=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/ffss-app/Cargo.toml | head -n 1)
  say() { printf '\n== %s\n' "$*"; }

  say "Checks of the menu entry and the metainfo"
  appstreamcli validate --no-net crates/ffss-app/assets/linux/$id.metainfo.xml
  grep -q "<release version=\"$version\"" crates/ffss-app/assets/linux/$id.metainfo.xml ||
    { echo "The metainfo has no <release> for $version; ./release-nix.sh adds one when it sets the version." >&2; exit 1; }
  desktop-file-validate crates/ffss-app/assets/linux/ffss.desktop

  # ---- 1. The crates
  say "The crates of Cargo.lock"
  flatpak-cargo-generator Cargo.lock -o "$here/cargo-sources.json"

  if [[ -n "$flathub" ]]; then
    local tag="v$version" commit
    commit=$(git rev-parse -q --verify "refs/tags/$tag^{commit}") ||
      { echo "There is no tag $tag here. Release $version with ./release-nix.sh --publish first, or git fetch --tags." >&2; exit 1; }
    mkdir -p "$flathub"
    cp "$here/cargo-sources.json" "$flathub/"
    # The source of this checkout, from its comment up to the comment on
    # the crates, becomes the tag on GitHub.
    awk -v tag="$tag" -v commit="$commit" '
      /^      # This checkout\./ { skip = 1; next }
      skip && /^      # Every crate/ { skip = 0
        print "      - type: git"
        print "        url: https://github.com/koziserek/ffss.git"
        print "        tag: " tag
        print "        commit: " commit
      }
      !skip { print }
    ' "$manifest" > "$flathub/$id.yml"
    grep -q "commit: $commit" "$flathub/$id.yml" ||
      { echo "Could not put the tag into the manifest; has its source changed?" >&2; exit 1; }
    say "Written for Flathub ($tag)"
    ls -l "$flathub"
    return
  fi

  command -v flatpak >/dev/null ||
    { echo "Flatpak is not installed. Install it with your system (on NixOS: services.flatpak.enable = true)." >&2; exit 1; }

  # ---- 2. The build
  say "Building ffss $version"
  flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
  local args=(--user --install-deps-from=flathub --force-clean
    --state-dir="$build/state" --repo="$build/repo")
  (( install )) && args+=(--install)
  flatpak-builder "${args[@]}" "$build/app" "$manifest"

  # ---- 3. The file to install
  local out=dist/flatpak name
  name="ffss-$version-$(uname -m).flatpak"
  rm -rf "$out"
  mkdir -p "$out"
  flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    "$build/repo" "$out/$name" "$id"
  say "Done"
  ls -l "$out"
  (( install )) && echo "Installed for you; start it with: flatpak run $id"

  if (( upload )); then
    say "Adding it to the release v$version on GitHub"
    gh release view "v$version" >/dev/null ||
      { echo "There is no release v$version on GitHub yet. Make it with ./release-nix.sh --publish first." >&2; exit 1; }
    local sums
    sums=$(mktemp -d)
    gh release download "v$version" --pattern SHA256SUMS --dir "$sums" 2>/dev/null || touch "$sums/SHA256SUMS"
    grep -v "  $name\$" "$sums/SHA256SUMS" > "$sums/new" || true
    (cd "$out" && sha256sum "$name") >> "$sums/new"
    mv "$sums/new" "$sums/SHA256SUMS"
    gh release upload "v$version" "$out/$name" "$sums/SHA256SUMS" --clobber
    rm -rf "$sums"
  fi
}

if [[ -z "${FFSS_FLATPAK_SHELL:-}" ]]; then
  FFSS_FLATPAK_SHELL=1 exec nix --extra-experimental-features 'nix-command flakes' \
    develop .#flatpak --command "$0" "$@"
fi
main "$@"
exit
