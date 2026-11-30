#!/usr/bin/env bash
# How much of the code the tests run, measured on this system: a table
# with a line for each file, and a failure when the share of lines falls
# under the floor below. The floor only goes up: a change that adds tests
# raises it to just under what it reaches.
#
#   ./coverage.sh           the table, and the check against the floor
#   ./coverage.sh --html    also pages that show each line, in target/llvm-cov/html
#
# Needs cargo-llvm-cov (`cargo install cargo-llvm-cov --locked`) and the
# component it reads the counts with (`rustup component add llvm-tools-preview`).
#
# Code for another system than this one is not counted at all, and the
# tests inside a file count as lines of it. The pull request check
# (.github/workflows/check.yml) runs this on Linux, with the SSH server
# of tools/sftp-server.sh for the test of SFTP.
set -euo pipefail
cd "$(dirname "$0")"

# The share of lines, in percent, that the tests have to run: a point or
# so under what they reach, since a test that waits on a thread does not
# run quite the same lines each time.
FLOOR=89

# Counts left by an earlier run would be added to this one.
cargo llvm-cov clean --workspace
cargo llvm-cov --workspace --locked --no-report
# SFTP against a real server, where one is named (tools/sftp-server.sh
# starts one). The test signs in from a home of its own; cargo keeps its
# own folders.
if [ -n "${FFSS_SFTP:-}" ]; then
  cargo_home=${CARGO_HOME:-$HOME/.cargo}
  rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
  HOME=${FFSS_SFTP_HOME:-$HOME} CARGO_HOME=$cargo_home RUSTUP_HOME=$rustup_home \
    cargo llvm-cov --no-report -p ffss-core --test sftp_live --locked -- --ignored
fi
if [ "${1:-}" = "--html" ]; then
  cargo llvm-cov report --html
fi
cargo llvm-cov report --summary-only --fail-under-lines "$FLOOR"
echo "Coverage is at or over the floor of $FLOOR% of lines."
