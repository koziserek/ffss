#!/usr/bin/env bash
# The gate for a change: formatting, clippy with warnings as errors, and
# every test. Run it before you push.
set -euo pipefail
cd "$(dirname "$0")"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# The list of components in Help > Licences has to follow Cargo.lock and
# the fonts.
if command -v python3 >/dev/null; then
  tools/third-party.py --check
else
  echo "Not checked: that third-party.json is up to date (python3 is missing)."
fi
echo "All checks passed."
