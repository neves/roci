#!/usr/bin/env bash
# Platform smoke checks (macOS/Windows CI, runnable anywhere):
# build every smoke test executable in one Cargo invocation so target
# compilation parallelizes, then run each executable directly with
# its exact filter. A missing exact match fails instead of passing
# as zero tests.
set -euo pipefail
cd "$(dirname "$0")/.."

build_json="$(mktemp)"
trap 'rm -f "$build_json"' EXIT

cargo test --locked --offline --profile fast --timings --no-run \
  --message-format=json \
  -p roci --test iam_smoke --test download --test config \
  -p roci-session --lib > "$build_json"

# Resolve test executable paths by target name from Cargo's JSON.
exe_for() {
  python3 - "$build_json" "$1" <<'PY'
import json, sys
path, want = sys.argv[1], sys.argv[2]
found = None
for line in open(path):
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    if msg.get("reason") != "compiler-artifact":
        continue
    target = msg.get("target", {})
    if target.get("name") == want and msg.get("executable"):
        found = msg["executable"]
if not found:
    sys.exit(f"no test executable built for target {want}")
print(found)
PY
}

run_exact() {
  local target="$1" filter="$2"
  local exe
  exe="$(exe_for "$target")"
  echo "== $target $filter"
  # The wrapper verifies the named test actually executed and
  # reported ok; a zero-match or ignored-only selection fails even
  # though the test binary itself exits successfully.
  python3 scripts/required_tests.py --expect "$filter" --min-passed 1 \
    -- "$exe" "$filter" --exact --nocapture || {
    echo "FAIL: $target $filter" >&2
    return 1
  }
}

run_exact iam_smoke startup_smoke
run_exact download download_replaces_existing_file_without_prompting
run_exact config platform_permission_warnings

# Session storage: the whole store::tests module, at least one test.
session_exe="$(exe_for roci_session)"
echo "== roci_session store::tests"
python3 scripts/required_tests.py \
  --expect refresh_preserves_other_profiles_and_protects_files \
  --expect failed_preflight_keeps_existing_credentials \
  --min-passed 2 \
  -- "$session_exe" store::tests --nocapture || {
  echo "FAIL: roci_session store::tests" >&2
  exit 1
}
