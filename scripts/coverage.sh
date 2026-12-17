#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

unset ROCI_TEST_BIN
cargo llvm-cov clean --workspace
RUST_TEST_THREADS=2 cargo llvm-cov --locked --workspace --no-report
cargo llvm-cov report --workspace --show-missing-lines --fail-uncovered-lines 0 --fail-uncovered-functions 0 --fail-uncovered-regions 0
