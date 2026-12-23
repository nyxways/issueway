#!/bin/sh
# The gates: format, lints (all errors), tests.
set -e
cd "$(dirname "$0")/.."
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo test --workspace
echo "all checks passed"
