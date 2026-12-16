#!/usr/bin/env bash
# Install the pinned cargo-llvm-cov, reusing a cached binary when it
# verifies. The workflow caches ~/.cargo/bin/cargo-llvm-cov under a
# key containing OS, architecture, and this version; anything that
# does not report exactly the pinned version is replaced by the
# locked source installation (the trusted recovery path).
set -euo pipefail

version="0.9.4"
bin="${CARGO_HOME:-$HOME/.cargo}/bin/cargo-llvm-cov"

if [[ -x "$bin" ]] && [[ "$("$bin" llvm-cov --version 2>/dev/null)" == "cargo-llvm-cov $version" ]]; then
  echo "cargo-llvm-cov $version already installed (cached binary verified)"
  exit 0
fi

if [[ -e "$bin" ]]; then
  echo "cached cargo-llvm-cov does not report version $version; reinstalling" >&2
  rm -f "$bin"
fi

cargo install cargo-llvm-cov --version "$version" --locked

installed="$("$bin" llvm-cov --version)"
if [[ "$installed" != "cargo-llvm-cov $version" ]]; then
  echo "installed cargo-llvm-cov reports '$installed', expected 'cargo-llvm-cov $version'" >&2
  exit 1
fi
echo "installed $installed"
