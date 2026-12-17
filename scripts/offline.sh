#!/usr/bin/env bash
# Run inside a dedicated Linux network namespace with only loopback enabled.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $(ip -o link show | awk -F ': ' '{print $2}') != lo ]]; then
  echo "Refusing tests outside a loopback-only network namespace" >&2
  exit 1
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/home"
status=0
# Keep compilation inside the traced namespace even with a user-wide sccache wrapper.
strace -f -qq -s 4096 -e trace=%file -o "$work/files" \
  env -i PATH="$PATH" HOME="$work/home" USERPROFILE="$work/home" \
  RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
  RUSTC_WRAPPER="" ROCI_TEST_SOFTHSM="${ROCI_TEST_SOFTHSM:-}" ROCI_REQUIRE_TESTS="${ROCI_REQUIRE_TESTS:-}" CARGO_NET_OFFLINE=true \
  ${CARGO_TARGET_DIR:+CARGO_TARGET_DIR="$CARGO_TARGET_DIR"} "$@" || status=$?
if grep -Fq "$HOME/.oci" "$work/files"; then
  echo "Attempted access to the original OCI configuration" >&2
  exit 1
fi
exit "$status"
