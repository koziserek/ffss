#!/usr/bin/env bash
# Runs ./check.sh on NixOS (or anywhere with Nix), without rustup: the
# flake's shell brings Rust, rustfmt and clippy.
set -euo pipefail
cd "$(dirname "$0")"
exec nix --extra-experimental-features 'nix-command flakes' \
  develop --command ./check.sh "$@"
