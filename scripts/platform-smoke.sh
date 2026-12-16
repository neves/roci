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

cargo test --locked --offline --release --timings --no-run \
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
  local exe output
  exe="$(exe_for "$target")"
  echo "== $target $filter"
  output="$("$exe" "$filter" --exact --nocapture 2>&1)" || {
    echo "$output"
    echo "FAIL: $target $filter" >&2
    return 1
  }
  echo "$output"
  grep -q "test result: ok. 1 passed" <<<"$output" || {
    echo "FAIL: $target $filter did not run exactly one test" >&2
    return 1
  }
}

run_exact iam_smoke startup_smoke
run_exact download download_replaces_existing_file_without_prompting
run_exact config platform_permission_warnings

# Session storage: the whole store::tests module, at least one test.
session_exe="$(exe_for roci_session)"
echo "== roci_session store::tests"
output="$("$session_exe" store::tests --nocapture 2>&1)" || {
  echo "$output"
  echo "FAIL: roci_session store::tests" >&2
  exit 1
}
echo "$output"
grep -Eq "test result: ok\. [1-9][0-9]* passed" <<<"$output" || {
  echo "FAIL: roci_session store::tests ran zero tests" >&2
  exit 1
}
