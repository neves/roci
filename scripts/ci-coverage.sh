#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Compatibility evidence from the single Linux replay below. The report
# directory is cleared first so an older file can never be reused.
compat_dir="${ROCI_COMPATIBILITY_DIR:-$PWD/target/compatibility}"
mkdir -p "$compat_dir"
rm -f "$compat_dir/parity-report.json" \
  "$compat_dir/compatibility.md" "$compat_dir/summary.json"

# Coverage runs the whole workspace test suite, including the full
# parity corpus, on instrumented code. That replay writes the JSON
# compatibility report; a coverage failure must not prevent
# rendering, and rendering must not mask the coverage status.
status=0
scripts/offline.sh env ROCI_REQUIRE_TESTS=1 \
  ROCI_PARITY_REPORT="$compat_dir/parity-report.json" \
  ROCI_TESTED_REVISION="${ROCI_TESTED_REVISION:-}" \
  bash scripts/coverage.sh \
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
  echo "Parity replay produced no compatibility report" >&2
  if [[ $status -eq 0 ]]; then
    status=1
  fi
fi

exit "$status"
