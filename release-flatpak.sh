#!/usr/bin/env bash
# Makes ffss's Flatpak on your own machine, from this checkout, with
# packaging/flatpak/io.github.koziserek.ffss.yml. ./release-nix.sh
# --publish runs it for each release; run it alone to try the Flatpak.
#
# Each release goes into a Flatpak repository of ffss's own, on the
# gh-pages branch of this repository, which GitHub Pages serves at
# https://koziserek.github.io/ffss. Whoever installs ffss from there gets
# each later version with `flatpak update`, or from their software
# centre, without Flathub:
#
#   flatpak install --user https://koziserek.github.io/ffss/ffss.flatpakref
#
# The repository is signed with a key of ffss's own, which this makes the
# first time, in ~/.local/share/ffss-release/gnupg (or in
# FFSS_FLATPAK_GPG_HOME; FFSS_FLATPAK_GPG_KEY picks one of its keys).
# Keep a copy of that folder: an installed ffss takes updates only when
# they are signed with the same key.
#
#   ./release-flatpak.sh                build it, and dist/flatpak/ffss-<version>-linux-x86_64.flatpak
#   ./release-flatpak.sh --install      also install it for you, to try it:
#                                       flatpak run io.github.koziserek.ffss
#   ./release-flatpak.sh --release DIR  (what ./release-nix.sh --publish runs)
#                                       add this version to the repository in
#                                       dist/pages, from gh-pages, and put the
#                                       .flatpak file into DIR
#   ./release-flatpak.sh --push-pages   (after that) put dist/pages on gh-pages
#                                       and have GitHub Pages serve it
#   ./release-flatpak.sh --flathub DIR  write what Flathub takes into DIR:
#                                       the manifest with the release tag as
#                                       its source, and cargo-sources.json
#
# It builds with no network: the crates of Cargo.lock are listed for
# flatpak-builder first (packaging/flatpak/cargo-sources.json). The SDK and
# its Rust come from Flathub the first time (about 1.5 GB, kept for the
# next run). The .flatpak file installs on any machine with Flathub, which
# the runtime comes from, and then also takes updates from the repository.
#
# It needs Flatpak itself, installed with the system (on NixOS:
# services.flatpak.enable = true); the rest comes from the flake's
# `flatpak` shell. --push-pages needs `gh auth login`.
#
# For Flathub, see packaging/flatpak/FLATHUB.md.
set -euo pipefail
cd "$(dirname "$0")"

main() {
  local install=0 release="" push=0 flathub=""
  while (( $# )); do
    case "$1" in
      --install) install=1 ;;
      --release) release="${2:?--release needs the folder for the .flatpak file}"; shift ;;
      --push-pages) push=1 ;;
      --flathub) flathub="${2:?--flathub needs the folder to write into}"; shift ;;
      -h | --help) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; exit ;;
      *) echo "unknown option $1; see $0 --help" >&2; exit 2 ;;
    esac
    shift
  done

  local id=io.github.koziserek.ffss here=packaging/flatpak
  local manifest=$here/$id.yml build=$here/build version
  local site=https://koziserek.github.io/ffss pages=dist/pages
  local flathub_repo=https://dl.flathub.org/repo/flathub.flatpakrepo
  version=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/ffss-app/Cargo.toml | head -n 1)
  say() { printf '\n== %s\n' "$*"; }

  if (( push )); then
    push_pages
    return
  fi

  say "Checks of the menu entry and the metainfo"
  appstreamcli validate --no-net crates/ffss-app/assets/linux/$id.metainfo.xml
  grep -q "<release version=\"$version\"" crates/ffss-app/assets/linux/$id.metainfo.xml ||
    { echo "The metainfo has no <release> for $version; ./release-nix.sh adds one when it sets the version." >&2; exit 1; }
  desktop-file-validate crates/ffss-app/assets/linux/ffss.desktop

  # ---- The crates
  say "The crates of Cargo.lock"
  flatpak-cargo-generator Cargo.lock -o "$here/cargo-sources.json"

  if [[ -n "$flathub" ]]; then
    write_flathub
    return
  fi

  command -v flatpak >/dev/null ||
    { echo "Flatpak is not installed. Install it with your system (on NixOS: services.flatpak.enable = true)." >&2; exit 1; }

  # ---- The repository: the one on gh-pages for a release, else one here
  local repo=$build/repo sign=()
  if [[ -n "$release" ]]; then
    say "The Flatpak repository on gh-pages"
    rm -rf "$pages"
    mkdir -p "$pages"
    if git fetch --quiet origin gh-pages 2>/dev/null; then
      git archive FETCH_HEAD | tar -x -C "$pages"
      # git keeps no empty folder, and OSTree stops without these.
      mkdir -p "$pages"/repo/refs/{heads,remotes,mirrors} "$pages"/repo/{tmp,state,extensions}
      echo "Adding $version to the versions already there."
    else
      echo "There is no gh-pages branch yet; this starts it."
    fi
    repo=$pages/repo
    signing_key
    sign=(--gpg-sign="$key" --gpg-homedir="$gnupg")
  fi

  # ---- The build
  say "Building ffss $version"
  flatpak remote-add --user --if-not-exists flathub "$flathub_repo"
  # Without rofiles-fuse: it needs a fusermount that may mount, which the
  # flake's shell puts first on the PATH without the setuid bit NixOS
  # gives its own. The build only loses a check that nothing in it
  # changes the files it shares with the cache.
  local args=(--user --install-deps-from=flathub --force-clean --disable-rofiles-fuse
    --state-dir="$build/state" --repo="$repo" --default-branch=stable "${sign[@]}")
  (( install )) && args+=(--install)
  flatpak-builder "${args[@]}" "$build/app" "$manifest"

  # ---- The file to install
  local out=${release:-dist/flatpak} name="ffss-$version-linux-x86_64.flatpak"
  [[ -n "$release" ]] || { rm -rf "$out"; mkdir -p "$out"; }
  if [[ -n "$release" ]]; then
    # Older versions go, but for the one before, so that an update to this
    # one downloads only what changed.
    flatpak build-update-repo "${sign[@]}" --title=ffss --default-branch=stable \
      --generate-static-deltas --prune --prune-depth=1 "$repo"
    # A file installed this way takes later versions from the repository.
    flatpak build-bundle "${sign[@]}" --runtime-repo="$flathub_repo" \
      --repo-url="$site/repo" --gpg-keys="$pages/ffss.gpg" \
      "$repo" "$out/$name" "$id" stable
    write_pages
  else
    flatpak build-bundle --runtime-repo="$flathub_repo" "$repo" "$out/$name" "$id" stable
  fi
  say "Done"
  ls -l "$out/$name"
  (( install )) && echo "Installed for you; start it with: flatpak run $id"
  [[ -z "$release" ]] || echo "The repository is in $pages; ./release-flatpak.sh --push-pages publishes it."
}

# Sets key and gnupg: the key that signs the repository, made the first
# time. Its public half goes on the site, for the .flatpakref.
signing_key() {
  gnupg=${FFSS_FLATPAK_GPG_HOME:-$HOME/.local/share/ffss-release/gnupg}
  mkdir -p "$gnupg"
  chmod 700 "$gnupg"
  key=${FFSS_FLATPAK_GPG_KEY:-}
  if [[ -z "$key" ]]; then
    key=$(gpg --homedir "$gnupg" --batch --with-colons --list-secret-keys 2>/dev/null |
      awk -F: '/^fpr:/ { print $10; exit }')
  fi
  if [[ -z "$key" ]]; then
    say "Making the key that signs ffss's Flatpak repository"
    gpg --homedir "$gnupg" --batch --passphrase '' \
      --quick-gen-key "ffss Flatpak repository" ed25519 sign never
    key=$(gpg --homedir "$gnupg" --batch --with-colons --list-secret-keys |
      awk -F: '/^fpr:/ { print $10; exit }')
    cat <<EOT

A new key signs the repository: $key, in $gnupg.
Keep a copy of that folder somewhere safe. Whoever installed ffss takes an
update only when it is signed with this same key.
EOT
  fi
  gpg --homedir "$gnupg" --batch --export "$key" > "$pages/ffss.gpg"
}

# The files around the repository: how to add it, and a page that says so.
write_pages() {
  local gpgkey
  gpgkey=$(base64 -w 0 "$pages/ffss.gpg")
  touch "$pages/.nojekyll"
  cat > "$pages/ffss.flatpakref" <<EOT
[Flatpak Ref]
Title=ffss
Name=$id
Branch=stable
Url=$site/repo
SuggestRemoteName=ffss
Homepage=https://github.com/koziserek/ffss
IsRuntime=false
RuntimeRepo=$flathub_repo
GPGKey=$gpgkey
EOT
  cat > "$pages/ffss.flatpakrepo" <<EOT
[Flatpak Repo]
Title=ffss
Url=$site/repo
Homepage=https://github.com/koziserek/ffss
Comment=ffss, a file manager made of panes
DefaultBranch=stable
GPGKey=$gpgkey
EOT
  mkdir -p "$pages/screenshots"
  cp $here/screenshots/*.png "$pages/screenshots/" 2>/dev/null || true
  cat > "$pages/index.html" <<EOT
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ffss as a Flatpak</title>
<style>
  body { font: 16px/1.5 system-ui, sans-serif; max-width: 40rem; margin: 3rem auto; padding: 0 1rem; }
  pre { padding: .75rem 1rem; border: 1px solid #8884; border-radius: 6px; overflow-x: auto; }
  img { max-width: 100%; }
  @media (prefers-color-scheme: dark) { body { background: #16181c; color: #e6e6e6; } a { color: #8ab4f8; } }
</style>
<h1>ffss as a Flatpak</h1>
<p>This is the Flatpak repository of <a href="https://github.com/koziserek/ffss">ffss</a>, a file manager made of panes. It holds version $version. To install it, for Linux on x86_64:</p>
<pre>flatpak install --user $site/ffss.flatpakref</pre>
<p>Later versions then come with <code>flatpak update</code>, or from your software centre with its other updates. The runtime comes from Flathub.</p>
<p>The Flatpak sees all of your files, and runs the shell of a Terminal pane and the programs you open files with on your system, as ffss installed any other way does.</p>
</html>
EOT
}

# Puts dist/pages on gh-pages as one commit, with no history: the old
# versions are in the repository's own history, not in git's.
push_pages() {
  [[ -d "$pages/repo" ]] ||
    { echo "There is nothing in $pages to publish; run ./release-flatpak.sh --release DIR first." >&2; exit 1; }
  say "Publishing $pages on gh-pages"
  local index tree commit
  index=$(mktemp)
  rm -f "$index"
  GIT_INDEX_FILE=$index git --work-tree="$pages" add -A -f .
  tree=$(GIT_INDEX_FILE=$index git write-tree)
  rm -f "$index"
  commit=$(git -c user.name=release -c user.email=release@localhost \
    commit-tree "$tree" -m "The Flatpak repository of ffss $version")
  git push --quiet --force origin "$commit:refs/heads/gh-pages"
  # GitHub Pages serves the branch from the first release on.
  # A private repository has Pages only with a paid plan; the release
  # goes on without them, and the branch waits for Pages to be turned on.
  if ! gh api "repos/koziserek/ffss/pages" >/dev/null 2>&1 &&
    ! gh api -X POST "repos/koziserek/ffss/pages" -f 'source[branch]=gh-pages' -f 'source[path]=/' >/dev/null; then
    cat >&2 <<EOT
The Flatpak repository is on the gh-pages branch, but GitHub Pages could
not be turned on to serve it (a private repository needs a paid plan for
Pages). Turn Pages on for gh-pages under Settings > Pages, or make the
repository public. Until then the .flatpak file of the release is the
only way to install the Flatpak.
EOT
    return
  fi
  echo "Published. ffss installs with: flatpak install --user $site/ffss.flatpakref"
}

# What Flathub takes: the manifest with the release tag as its source.
write_flathub() {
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
}

if [[ -z "${FFSS_FLATPAK_SHELL:-}" ]]; then
  FFSS_FLATPAK_SHELL=1 exec nix --extra-experimental-features 'nix-command flakes' \
    develop .#flatpak --command "$0" "$@"
fi
main "$@"
exit
