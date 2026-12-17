#!/usr/bin/env bash
# Opt-in bounded verification of the multipart plan contract
# (ticket 96, docs/verification.md). Not part of routine CI and
# not a production dependency: nothing here runs unless invoked.
#
# Usage:
#   bash scripts/kani-multipart.sh [--setup] [kani-driver args...]
#
# --setup downloads the pinned Kani release bundle (SHA-256
# verified) into target/tools/kani (gitignored) and installs the
# nightly toolchain the bundle was built against, with the
# rustc-dev component kani-compiler links against. Without
# --setup the script reuses $KANI_HOME, or target/tools/kani
# when a previous --setup put it there. Extra arguments pass
# through to kani-driver, e.g. --harness from_mib_success.
# Linux/x86_64 only, matching the pinned bundle.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

version=0.68.0
bundle="kani-${version}-x86_64-unknown-linux-gnu.tar.gz"
sha256=32e2b484d73ede0bbf64a2cf0879c4259422497d8aec4ee67d448de9ae7843d3
dest="target/tools/kani"
kani_home="${KANI_HOME:-$PWD/$dest/kani-$version}"

if [[ "${1:-}" == "--setup" ]]; then
  shift
  if [[ -x "$kani_home/bin/kani-driver" ]]; then
    echo "Kani $version already extracted: $kani_home"
  else
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    curl -fsSL -o "$work/$bundle" \
      "https://github.com/model-checking/kani/releases/download/kani-$version/$bundle"
    echo "$sha256  $work/$bundle" | sha256sum -c -
    mkdir -p "$dest"
    tar --no-same-owner -xzf "$work/$bundle" -C "$dest"
    echo "Kani $version extracted: $kani_home"
  fi
  toolchain=$(cat "$kani_home/rust-toolchain-version")
  rustup toolchain install "$toolchain" --profile minimal --component rustc-dev
fi

if [[ ! -x "$kani_home/bin/kani-driver" ]]; then
  echo "Kani not found at $kani_home; run: bash scripts/kani-multipart.sh --setup" >&2
  exit 1
fi
toolchain=$(cat "$kani_home/rust-toolchain-version")
toolchain_lib="${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$toolchain/lib"
if [[ ! -d "$toolchain_lib" ]]; then
  echo "Toolchain $toolchain not installed; run: bash scripts/kani-multipart.sh --setup" >&2
  exit 1
fi

# kani-compiler links librustc_driver from its pinned nightly,
# and kani-driver shells out to goto-cc/cbmc from the bundle.
export LD_LIBRARY_PATH="$toolchain_lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$kani_home/bin:$PATH"
# Kani exits 0 even when a cover property is unsatisfied, so
# check the summary too: an unreachable valid/raised/at-limit
# shape is a failed proof obligation, not a pass.
set +e
output=$(kani-driver verification/kani/multipart_plan.rs --solver kissat --target-dir target/kani "$@" 2>&1)
status=$?
set -e
printf '%s\n' "$output"
if [[ $status -ne 0 ]]; then
  exit $status
fi
if grep -E '\*\* [0-9]+ of [0-9]+ cover' <<<"$output" \
  | grep -qvE '\*\* ([0-9]+) of \1 cover'; then
  echo "Unsatisfied Kani cover property" >&2
  exit 1
fi
