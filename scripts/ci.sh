#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/test-offline.sh
scripts/offline.sh bash -ec '
  cargo fmt --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo build --locked --release
  cargo test --locked --release --test parity --test iam_smoke -- --nocapture
  bash scripts/coverage.sh
'
