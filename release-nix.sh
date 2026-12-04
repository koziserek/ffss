#!/usr/bin/env bash
# Makes a release on your own machine, on NixOS or anywhere with Nix, with no
# GitHub Actions involved:
#
#   1. Housekeeping: stops if there are uncommitted changes, fetches from
#      GitHub (dropping branches deleted there), switches to main and brings
#      it up to date, deletes local branches already merged into main, and
#      runs the checks (./check-nix.sh) on main.
#   2. Pull requests: takes each open pull request into main that is not a
#      draft, oldest first. It merges the pull request with the current main
#      locally, runs the checks on the result and, when they pass, merges
#      it on GitHub. The next one is then tested on top of it. It stops at
#      the first one that no longer merges or fails its checks, and no
#      release is made; fix it, or leave it out with --skip. The reason is
#      also written as a comment on that pull request (the conflicting
#      files, or the end of the checks' output), so that whoever works on
#      it hears of it without you passing it on.
#   3. Version: the next minor version after the newest tag (v0.5.0 gives
#      0.6.0), written to the crates and pushed to main as one commit.
#      Before the first tag it is the version the crates have.
#   4. Release files, in dist/release. Without --publish only the first:
#        ffss-<version>-linux-x86_64.tar.xz
#        SHA256SUMS
#      With --publish also:
#        ffss-<version>-windows-x86_64.zip
#        ffss-<version>-macos-arm64.tar.xz
#        ffss-<version>-linux-x86_64.flatpak
#        ffss-<version>-android-arm64.apk
#      The Linux program is linked against glibc 2.31 and the usual
#      loader, so it runs on other distributions, also older ones. (On
#      NixOS itself use the flake instead: nix run .) Its archive holds
#      the menu entry, the icon and install-desktop.sh, which installs
#      both for the user. The Windows program is cross-compiled with MinGW
#      from the flake's `windows` shell and uses only DLLs that come with
#      Windows. The macOS one is for Apple silicon only, cross-compiled
#      from the flake's `macos` shell: zig links it against Apple's SDK,
#      which nixpkgs fetches, and rcodesign signs ffss.app ad hoc. A Mac
#      that downloads it asks once to allow it, under System Settings >
#      Privacy & Security, since no Developer ID signed it. The Android
#      package is built by android/build.sh in the flake's `android`
#      shell, for tablets with an ARM processor. It is signed with your
#      key in ~/.config/ffss/android.keystore (android/key.sh makes it;
#      FFSS_ANDROID_KEYSTORE names another file), so that a tablet
#      installs each release over the one before. With
#      FFSS_ANDROID_KEYSTORE= (empty) it is signed with the debug key of
#      this machine instead.
#
# Without --publish nothing is tagged or released: the run leaves main
# merged, checked and at the new version, and the Linux archive to try.
# Run it again with --publish for the rest; it finds nothing left to merge
# and the version already set. If the newest commit is tagged but that tag
# has no release on GitHub yet, the next run with --publish builds the
# files of that version again and publishes them.
#
# --publish tags the commit v<version>, pushes the tag and makes a release
# on GitHub with everything in dist/release. Its notes are the titles of
# the pull requests since the last release.
#
#   ./release-nix.sh                  steps 1 to 3 and the Linux archive
#   ./release-nix.sh --dry-run        only say what would be merged and released
#   ./release-nix.sh --skip 41,43     leave these pull requests open
#   ./release-nix.sh --no-merge       release main as it is
#   ./release-nix.sh --no-comment     do not comment on a pull request that stops it
#   ./release-nix.sh --version 1.0.0  instead of the next minor version
#   ./release-nix.sh --publish        all release files, the tag and the release
#
# Only one run at a time works in a checkout: a second one stops at once
# while the first is still going.
#
# It needs `gh auth login` done once. Everything else comes from the flake:
# its `release` shell for this script, its `windows`, `macos` and
# `android` shells for those builds, and the shell of ./check-nix.sh for the checks.
#
# With --publish, ./release-flatpak.sh also adds the version to ffss's
# own Flatpak repository on the gh-pages branch, which GitHub Pages
# serves: whoever installed ffss from there gets it with `flatpak update`.
# That needs Flatpak installed with the system (on NixOS:
# services.flatpak.enable = true).
set -euo pipefail
cd "$(dirname "$0")"

# The whole script is one function, read completely before it runs: it
# switches branches, which may change this very file underneath it.
main() {
  local dry=0 merge=1 comment=1 publish=0 version="" skip=","
  while (( $# )); do
    case "$1" in
      --dry-run) dry=1 ;;
      --no-merge) merge=0 ;;
      --no-comment) comment=0 ;;
      --publish) publish=1 ;;
      --version) version="${2:?--version needs a number such as 1.0.0}"; shift ;;
      --skip) skip=",${2:?--skip needs pull request numbers such as 41,43},"; shift ;;
      -h | --help) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; exit ;;
      *) echo "unknown option $1; see $0 --help" >&2; exit 2 ;;
    esac
    shift
  done
  if [[ -n "$version" && ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
    echo "--version takes a number such as 1.0.0 or 1.0.0-rc1, not '$version'" >&2
    exit 2
  fi

  local nix=(nix --extra-experimental-features 'nix-command flakes')
  # The key that signs the Android package; empty for the debug key.
  local android_key=${FFSS_ANDROID_KEYSTORE-${XDG_CONFIG_HOME:-$HOME/.config}/ffss/android.keystore}
  local merged=()
  say() { printf '\n== %s\n' "$*"; }
  # Ends the run without a release, back on main.
  stop() {
    printf '\nStopped: %s\n' "$*" >&2
    git merge --abort 2>/dev/null || true
    git checkout -q main 2>/dev/null || true
    if (( ${#merged[@]} )); then
      echo "Merged before that: ${merged[*]}. No release was made." >&2
    else
      echo "Nothing was merged and no release was made." >&2
    fi
    exit 1
  }

  # Says on pull request $1 (at commit $2) why it was not merged: $3 names
  # the reason, $4 is the text. Once for each commit, main and reason, so
  # running this again unchanged does not repeat it. A comment that cannot
  # be posted never hides the reason the run stopped for.
  report() {
    (( comment )) || return 0
    local mark seen
    mark="<!-- release-nix: $3 $2 on $(git rev-parse origin/main) -->"
    seen=$(gh pr view "$1" --json comments --jq '.comments[].body' 2>/dev/null || true)
    if [[ "$seen" == *"$mark"* ]]; then
      echo "#$1 already has a comment about this."
    elif gh pr comment "$1" --body "$4"$'\n\n'"$mark" >/dev/null; then
      echo "Commented on #$1."
    else
      echo "Could not comment on #$1; pass the reason on yourself." >&2
    fi
  }

  # One run at a time in this checkout: a second one empties dist/release
  # (step 4) under the first, which then fails on files that are gone, or
  # worse, publishes a half-built set. A directory, not flock: the build
  # tools (Gradle's daemon) would inherit a locked file descriptor and hold
  # the lock after the run. A lock left by a run that was killed is taken
  # over, since its process is gone.
  local lock owner
  lock=$(git rev-parse --git-path release-nix.lock)
  if (( ! dry )); then
    if ! mkdir "$lock" 2>/dev/null; then
      owner=$(cat "$lock/pid" 2>/dev/null || true)
      if [[ -n "$owner" ]] && kill -0 "$owner" 2>/dev/null; then
        echo "Another ./release-nix.sh (process $owner) is running in this checkout. Let it finish, or stop it, then run this again." >&2
        exit 1
      fi
      echo "Taking over the lock of an earlier run that is no longer running${owner:+ (process $owner)}."
      rm -rf "$lock"
      mkdir "$lock"
    fi
    echo $$ > "$lock/pid"
    # The path is put into the trap now: it runs after main has returned,
    # when its local variables are gone.
    # shellcheck disable=SC2064
    trap "rm -rf $(printf %q "$lock")" EXIT
  fi

  # ---- 1. Housekeeping
  say "Housekeeping"
  [[ -z "$(git status --porcelain)" ]] ||
    { echo "There are uncommitted changes here; commit or stash them first:" >&2
      git status --short >&2; exit 1; }
  gh auth status >/dev/null 2>&1 ||
    { echo "gh is not logged in to GitHub. Run: gh auth login" >&2; exit 1; }
  (( ! publish )) || command -v flatpak >/dev/null ||
    { echo "Flatpak is not installed, which --publish needs for the Flatpak. Install it with your system (on NixOS: services.flatpak.enable = true)." >&2; exit 1; }
  if (( publish )) && [[ -n "$android_key" && ! -f "$android_key" ]]; then
    echo "--publish also signs the Android package, but its key $android_key is not there." >&2
    echo "Make it with android/key.sh, name another file with FFSS_ANDROID_KEYSTORE, or sign with this machine's debug key with FFSS_ANDROID_KEYSTORE= (empty)." >&2
    exit 1
  fi
  git fetch --quiet --prune --tags origin
  local last
  last=$(git tag -l 'v[0-9]*.[0-9]*.[0-9]*' | grep -v -- - | sort -V | tail -n 1 || true)

  if (( dry )); then
    echo "(dry run: nothing is changed)"
  else
    git checkout -q main
    git merge --quiet --ff-only origin/main ||
      { echo "Your main has commits that are not on GitHub. Push them, or reset main to origin/main." >&2; exit 1; }
    local branch
    while read -r branch; do
      [[ -z "$branch" || "$branch" == main ]] && continue
      git branch --quiet -d "$branch" && echo "Deleted local branch $branch (already merged)."
    done < <(git branch --format='%(refname:short)' --merged main)
    say "Checks on main"
    ./check-nix.sh || stop "main itself fails its checks (./check-nix.sh)."
  fi

  # ---- 2. Pull requests, oldest first
  local prs=() line number head title list="" base files log text
  if (( merge )); then
    # Not read straight from gh in the loop below: a call that fails there
    # would look like no open pull requests at all.
    list=$(gh pr list --state open --base main --limit 200 \
      --json number,title,isDraft,createdAt,headRefOid \
      --jq 'map(select(.isDraft | not)) | sort_by(.createdAt) | .[] | "\(.number)\t\(.headRefOid)\t\(.title)"') ||
      { echo "Could not read the open pull requests from GitHub; see above. Run this again, or release main as it is with --no-merge." >&2
        exit 1; }
    while IFS= read -r line; do
      [[ -n "$line" ]] && prs+=("$line")
    done <<< "$list"
  fi
  say "Pull requests"
  (( ${#prs[@]} )) || echo "None to merge."
  for line in ${prs[@]+"${prs[@]}"}; do
    IFS=$'\t' read -r number head title <<< "$line"
    if [[ "$skip" == *",$number,"* ]]; then
      echo "#$number $title: skipped, as asked."
      continue
    fi
    if (( dry )); then
      echo "#$number $title: would be tested and merged."
      continue
    fi
    say "#$number $title"
    git fetch --quiet origin main
    # The commit GitHub listed as the head, fetched by its hash: GitHub
    # does not always make refs/pull/N/head for a pull request (#88 had
    # only refs/pull/N/merge), and the hash is what gets merged anyway.
    git fetch --quiet origin "$head" ||
      stop "Could not fetch #$number (at ${head:0:7}) from GitHub. Run this again, or leave it out with --skip $number."
    # What main will be once this is merged; that is what gets tested.
    git checkout -q --detach origin/main
    base=$(git rev-parse --short origin/main)
    if ! git -c user.name=release -c user.email=release@localhost \
      merge --quiet --no-ff --no-edit "$head"; then
      files=$(git diff --name-only --diff-filter=U | sed 's/.*/- `&`/')
      report "$number" "$head" conflicts "\`./release-nix.sh\` could not merge this pull request (at ${head:0:7}): it no longer merges into main (at $base). It was left open and no release was made.

Files with conflicts:
${files:-(git named none; see the output of the merge)}

Merge main into this branch and resolve them."
      stop "#$number no longer merges into main (conflicts). Update its branch, or leave it out with --skip $number."
    fi
    # The output is kept as well as shown, for the comment. Cargo is told
    # to keep its colours, which it drops when not writing to a terminal.
    log=$(mktemp)
    if ! CARGO_TERM_COLOR=always ./check-nix.sh 2>&1 | tee "$log"; then
      text=$(tail -n 60 "$log" | sed -e 's/\x1b\[[0-9;]*[A-Za-z]//g' -e "s|$HOME|~|g" -e 's/```/` ` `/g')
      rm -f "$log"
      report "$number" "$head" checks "\`./release-nix.sh\` did not merge this pull request (at ${head:0:7}): merged into main (at $base), it fails the checks (\`./check-nix.sh\`). It was left open and no release was made.

The end of the checks' output:

\`\`\`
$text
\`\`\`"
      stop "#$number fails its checks (./check-nix.sh) when merged into main. Fix it, or leave it out with --skip $number."
    fi
    rm -f "$log"
    # Only if the pull request is still the commit that was tested.
    if ! text=$(gh pr merge "$number" --merge --match-head-commit "$head" 2>&1); then
      echo "$text" >&2
      report "$number" "$head" refused "\`./release-nix.sh\` tested this pull request (at ${head:0:7}) merged into main (at $base) and the checks passed, but GitHub did not merge it. It was left open and no release was made.

\`\`\`
$text
\`\`\`"
      stop "GitHub did not merge #$number."
    fi
    merged+=("#$number")
    local tries=0
    until git fetch --quiet origin main && git merge-base --is-ancestor "$head" origin/main; do
      (( ++tries < 10 )) || stop "#$number was merged, but main on GitHub does not show it yet. Run this again."
      sleep 3
    done
    git checkout -q main
    git merge --quiet --ff-only origin/main
  done

  # ---- 3. Version
  local current="" next
  current=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/ffss-app/Cargo.toml | head -n 1)
  if [[ -n "$version" ]]; then
    next=$version
  elif [[ -n "$last" ]]; then
    local major minor
    IFS=. read -r major minor _ <<< "${last#v}"
    next="$major.$((minor + 1)).0"
  else
    next=$current
  fi
  # A tag on the newest commit that has no release on GitHub yet (pushed by
  # hand, or a run that broke off after tagging) is finished, not passed over.
  local tip=HEAD resume=0
  if (( dry )); then
    tip=origin/main
    current=$(git show "$tip:crates/ffss-app/Cargo.toml" | sed -n 's/^version = "\(.*\)"$/\1/p' | head -n 1)
    [[ -n "$version" || -n "$last" ]] || next=$current
  fi
  if [[ -z "$version" && -n "$last" && "$current" == "${last#v}" &&
    "$(git rev-list --count "$last..$tip")" == 0 ]] && ! gh release view "$last" >/dev/null 2>&1; then
    next=$current
    resume=1
  fi
  say "Version $next"
  if (( resume )); then
    echo "$last is tagged but has no release on GitHub yet; finishing that one."
  elif [[ -n "$(git ls-remote --tags origin "v$next")" ]]; then
    stop "v$next is already a tag on GitHub. Give another number with --version."
  fi
  if (( dry )); then
    echo "Would release $next (crates are at $current, newest tag is ${last:-none})."
    if (( publish )); then
      echo "Would build the archives for Linux, Windows and macOS, the Flatpak and the Android package, tag v$next, make the release on GitHub and update the Flatpak repository."
    else
      echo "Would build only the Linux archive; --publish builds the ones for Windows, macOS and Android and publishes them all."
    fi
    exit
  fi
  if (( ! resume )) && [[ -n "$last" && -z "$version" && "$(git rev-list --count "$last..HEAD")" == 0 ]]; then
    stop "nothing has changed since $last, which is already released."
  fi
  if [[ "$current" == "$next" ]]; then
    echo "The crates are already at $next."
  else
    local cur_re=${current//./\\.}
    sed -i -E \
      -e "s/^version = \"$cur_re\"\$/version = \"$next\"/" \
      -e "s/^(ffss-[a-z]+ = \{ version = )\"[^\"]*\"/\1\"$next\"/" \
      Cargo.toml crates/*/Cargo.toml
    awk -v next_version="$next" '
      own { sub(/"[^"]*"/, "\"" next_version "\""); own = 0 }
      /^name = "ffss-/ { own = 1 }
      { print }
    ' Cargo.lock > Cargo.lock.new && mv Cargo.lock.new Cargo.lock
    # Not --offline: this reads every crate in Cargo.lock, also the ones
    # for other systems, which no build here has downloaded yet.
    if ! cargo metadata --locked --format-version 1 >/dev/null; then
      git checkout -q -- Cargo.lock Cargo.toml crates/*/Cargo.toml
      stop "the crates do not resolve after the change to $next; see above. The change was undone."
    fi
    # Software centres and Flathub list the versions from the metainfo.
    sed -i "s|^  <releases>\$|&\n    <release version=\"$next\" date=\"$(date -u +%F)\"/>|" \
      crates/ffss-app/assets/linux/io.github.koziserek.ffss.metainfo.xml
    git commit --quiet -am "Set crate versions to $next"
    git push --quiet origin main
    echo "Crates set to $next and pushed to main."
  fi

  # ---- 4. Release files
  local out=dist/release name
  rm -rf "$out"
  mkdir -p "$out"

  say "Linux x86_64"
  # zig links against the glibc version after the dot, whatever this
  # machine has, and against the usual loader instead of one in /nix/store.
  cargo zigbuild --profile dist --locked --target x86_64-unknown-linux-gnu.2.31 -p ffss-app
  name="ffss-$next-linux-x86_64"
  mkdir "$out/$name"
  cp target/x86_64-unknown-linux-gnu/dist/ffss-app README.md LICENSE LICENSE-MIT LICENSE-APACHE "$out/$name/"
  # The menu entry and its icon, and the script that installs them for
  # the user: a Wayland desktop shows the icon only once they are.
  cp crates/ffss-app/assets/linux/ffss.desktop crates/ffss-app/assets/linux/install-desktop.sh "$out/$name/"
  cp crates/ffss-app/assets/icon/icon-256.png "$out/$name/ffss.png"
  tar -C "$out" -cf - "$name" | xz -9e > "$out/$name.tar.xz"
  rm -r "${out:?}/$name"

  # The Windows and macOS builds fetch a second compiler (and Apple's SDK)
  # the first time, so they wait for --publish: a run without it is for
  # trying the release here.
  if (( publish )); then
    say "Windows x86_64"
    "${nix[@]}" develop .#windows --command \
      cargo build --profile dist --locked --target x86_64-pc-windows-gnu -p ffss-app
    name="ffss-$next-windows-x86_64"
    mkdir "$out/$name"
    cp target/x86_64-pc-windows-gnu/dist/ffss-app.exe README.md LICENSE LICENSE-MIT LICENSE-APACHE "$out/$name/"
    (cd "$out" && zip -9 -q -r "$name.zip" "$name")
    rm -r "${out:?}/$name"

    say "macOS arm64"
    "${nix[@]}" develop .#macos --command \
      cargo zigbuild --profile dist --locked --target aarch64-apple-darwin -p ffss-app
    name="ffss-$next-macos-arm64"
    local app="$out/$name/ffss.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp target/aarch64-apple-darwin/dist/ffss-app "$app/Contents/MacOS/"
    sed "s/@VERSION@/$next/g" crates/ffss-app/assets/macos/Info.plist > "$app/Contents/Info.plist"
    cp crates/ffss-app/assets/icon/icon.icns "$app/Contents/Resources/ffss.icns"
    printf 'APPL????' > "$app/Contents/PkgInfo"
    # Signed ad hoc: Apple silicon runs no program without a signature, and
    # the one zig gave the program does not cover Info.plist and the icon.
    "${nix[@]}" develop .#macos --command rcodesign sign "$app"
    cp README.md LICENSE LICENSE-MIT LICENSE-APACHE "$out/$name/"
    tar -C "$out" -cf - "$name" | xz -9e > "$out/$name.tar.xz"
    rm -r "${out:?}/$name"

    say "Flatpak x86_64"
    ./release-flatpak.sh --release "$out"

    say "Android arm64"
    local sign=()
    [[ -z "$android_key" ]] || sign=(--sign "$android_key")
    "${nix[@]}" develop .#android --command \
      android/build.sh --dist ${sign[@]+"${sign[@]}"}
    cp "dist/android/ffss-$next.apk" "$out/ffss-$next-android-arm64.apk"
  fi

  (cd "$out" && local f=(*) && sha256sum -- "${f[@]}" > SHA256SUMS)

  say "Done: $next"
  if (( ${#merged[@]} )); then echo "Merged: ${merged[*]}"; fi
  ls -l "$out"
  local prerelease=""
  [[ "$next" == *-* ]] && prerelease=" --prerelease"
  if (( publish )); then
    if (( ! resume )); then
      git rev-parse -q --verify "refs/tags/v$next" >/dev/null || git tag -a "v$next" -m "v$next"
      git push --quiet origin "v$next"
    fi
    say "Release on GitHub"
    if gh release view "v$next" >/dev/null 2>&1; then
      # A run that broke off after this point: the files are built anew.
      gh release upload "v$next" "$out"/* --clobber
    else
      # shellcheck disable=SC2086
      gh release create "v$next" "$out"/* --title "v$next" --generate-notes $prerelease
    fi
    # After the release, so that what the page links to is there.
    ./release-flatpak.sh --push-pages
  else
    cat <<EOT

Only the Linux archive was built, and nothing is published. main is at
$next. For Windows, macOS, Android, the tag and the release:
  ./release-nix.sh --publish
EOT
  fi
}

if [[ -z "${FFSS_RELEASE_SHELL:-}" ]]; then
  FFSS_RELEASE_SHELL=1 exec nix --extra-experimental-features 'nix-command flakes' \
    develop .#release --command "$0" "$@"
fi
main "$@"
exit
