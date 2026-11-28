#!/usr/bin/env bash
# The gate for a change: formatting, clippy with warnings as errors, and
# every test. Run it before you push.
set -euo pipefail
cd "$(dirname "$0")"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
echo "All checks passed."
