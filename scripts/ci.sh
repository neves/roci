#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/test-offline.sh
scripts/offline.sh bash -ec '
  cargo fmt --check
  cargo clippy --locked --all-targets -- -D warnings
  cargo build --locked --release
  cargo test --locked --release --test parity -- --nocapture
  bun check
  bun test sandbox.test.ts
  bun bench.ts --check
  scripts/coverage.sh
'
