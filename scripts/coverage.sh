#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

cargo llvm-cov clean --workspace
cargo llvm-cov --locked --no-report
export ROCI_TEST_BIN=target/llvm-cov-target/debug/roci
export LLVM_PROFILE_FILE="$PWD/target/llvm-cov-target/roci-%p-%m.profraw"
bun bench.ts --check
cargo llvm-cov report --show-missing-lines --fail-uncovered-lines 0 --fail-uncovered-functions 0 --fail-uncovered-regions 0
