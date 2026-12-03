#!/usr/bin/env bash
# Builds ffss for Android into dist/android/ffss-<version>.apk: the app as
# a Rust library (crates/ffss-android) inside a small Java package (this
# folder). It is made for a tablet with a mouse, a keyboard or a pen: the
# interface is the desktop's.
#
#   android/build.sh           for a tablet (arm64)
#   android/build.sh --x86_64  also for the emulator on a PC
#   android/build.sh --dist    with the release's slow, small build (profile dist)
#   android/build.sh --sign FILE   signed with the key in FILE, for a release
#
# It needs:
# - rustup's Android targets:  rustup target add aarch64-linux-android
#   (and x86_64-linux-android for --x86_64);
# - the Android SDK with platform 35 and build-tools, named by ANDROID_HOME;
# - the Android NDK, r27 or newer, named by ANDROID_NDK_HOME (or the newest
#   one under $ANDROID_HOME/ndk);
# - a JDK 17 or newer and Gradle 8.13 or newer.
# With Nix, the flake's `android` shell has all of that:
#   nix develop .#android --command android/build.sh
#
# Without --sign the APK is signed with the debug key of the machine that
# built it, which is enough to install it by hand (adb install, or opening
# the file on the tablet). Android installs an APK over the app only when
# both are signed with the same key: otherwise take the app off the tablet
# first. So the APK of a release is signed with a key that is kept, which
# android/key.sh makes; its password is "ffss-android" unless
# FFSS_ANDROID_KEY_PASSWORD names another.
set -euo pipefail
cd "$(dirname "$0")/.."

profile=release
abis=(arm64-v8a)
keystore=""
while (( $# )); do
  case "$1" in
    --dist) profile=dist ;;
    --x86_64) abis+=(x86_64) ;;
    --sign) keystore=$(realpath -- "${2:?--sign needs the file android/key.sh made}"); shift ;;
    *) echo "usage: $0 [--dist] [--x86_64] [--sign FILE]" >&2; exit 2 ;;
  esac
  shift
done
if [[ -n "$keystore" && ! -f "$keystore" ]]; then
  echo "$keystore is not there: android/key.sh makes the key of a release." >&2
  exit 1
fi

: "${ANDROID_HOME:?name the Android SDK in ANDROID_HOME}"
if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  ANDROID_NDK_HOME=$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -n 1)
fi
if [[ -z "$ANDROID_NDK_HOME" || ! -d "$ANDROID_NDK_HOME" ]]; then
  echo "No Android NDK found: name it in ANDROID_NDK_HOME." >&2
  exit 1
fi
bin=$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -mindepth 2 -maxdepth 2 -type d -name bin | head -n 1)
if [[ -z "$bin" ]]; then
  echo "$ANDROID_NDK_HOME has no compiler in toolchains/llvm/prebuilt." >&2
  exit 1
fi

# The lowest Android the library runs on: the minSdk of app/build.gradle.
api=30
out=android/app/build/rust
rm -rf "$out"
for abi in "${abis[@]}"; do
  case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
  esac
  var=${target//-/_}
  # The C in the program (the cryptography under SFTP, the glue of the
  # activity) is compiled by the NDK's clang, which also links.
  export "CC_$var=$bin/$target$api-clang"
  export "CXX_$var=$bin/$target$api-clang++"
  export "AR_$var=$bin/llvm-ar"
  export "CARGO_TARGET_${var^^}_LINKER=$bin/$target$api-clang"
  # Newer tablets load a library only when it is laid out for memory pages
  # of 16 KB; one laid out so loads on the others too.
  export "CARGO_TARGET_${var^^}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
  cargo build --locked --profile "$profile" --target "$target" -p ffss-android
  mkdir -p "$out/jniLibs/$abi"
  cp "target/$target/$profile/libffss_android.so" "$out/jniLibs/$abi/"
done

# The icon is the desktop's, so that there is one piece of artwork.
mkdir -p "$out/res/mipmap"
cp crates/ffss-app/assets/icon/icon-256.png "$out/res/mipmap/ic_launcher.png"

# Gradle's Android plugin fetches an aapt2 of its own, a program that
# does not start on NixOS. The SDK's one does, there and anywhere.
aapt2=$(find "$ANDROID_HOME/build-tools" -mindepth 2 -maxdepth 2 -name aapt2 2>/dev/null | sort -V | tail -n 1)
kind=debug apk=app-debug.apk signing=()
if [[ -n "$keystore" ]]; then
  kind=release apk=app-release.apk
  signing=("-PffssKeystore=$keystore" "-PffssKeyPassword=${FFSS_ANDROID_KEY_PASSWORD:-ffss-android}")
fi
gradle --project-dir android --no-daemon ${aapt2:+"-Pandroid.aapt2FromMavenOverride=$aapt2"} \
  ${signing[@]+"${signing[@]}"} "assemble${kind^}"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/ffss-app/Cargo.toml | head -n 1)
mkdir -p dist/android
cp "android/app/build/outputs/apk/$kind/$apk" "dist/android/ffss-$version.apk"
ls -l "dist/android/ffss-$version.apk"
