#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/test-offline.sh

# Compatibility evidence from the single Linux replay below. The report
# directory is cleared first so an older file can never be reused.
compat_dir="${ROCI_COMPATIBILITY_DIR:-$PWD/target/compatibility}"
mkdir -p "$compat_dir"
rm -f "$compat_dir/parity-report.json" \
  "$compat_dir/compatibility.md" "$compat_dir/summary.json"

scripts/offline.sh bash -ec '
  cargo fmt --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo build --locked --release
'

# Test with the fast profile (no ThinLTO relink); the release build
# above still verifies the distributed ThinLTO binary compiles. The
# replay writes its JSON report inside the isolated environment; a
# replay failure must not prevent rendering, and rendering must not
# mask the replay status.
status=0
scripts/offline.sh env \
  ROCI_PARITY_REPORT="$compat_dir/parity-report.json" \
  ROCI_TESTED_REVISION="${ROCI_TESTED_REVISION:-}" \
  cargo test --locked --profile fast --test parity --test iam_smoke -- --nocapture \
  || status=$?

if [[ -f "$compat_dir/parity-report.json" ]]; then
  render_status=0
  python3 scripts/compatibility_report.py markdown \
    "$compat_dir/parity-report.json" -o "$compat_dir/compatibility.md" \
    || render_status=$?
  python3 scripts/compatibility_report.py summary \
    "$compat_dir/parity-report.json" -o "$compat_dir/summary.json" \
    || render_status=$?
  if [[ $status -eq 0 ]]; then
    status=$render_status
  fi
else
  echo "warning: parity replay produced no compatibility report" >&2
fi

if [[ $status -ne 0 ]]; then
  exit "$status"
fi

scripts/offline.sh bash -ec 'bash scripts/coverage.sh'
