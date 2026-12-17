#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/test-offline.sh

# Reference pins: duplicated declarations must match
# reference-versions.json, and the loader must reject bad records,
# incompatible interpreters and conflicting installed pins.
python3 scripts/reference_versions.py check
python3 scripts/check_workspace_boundaries.py
python3 -m unittest discover -s scripts -p 'test_check_workspace_boundaries.py'
python3 scripts/check_doc_references.py
python3 -m unittest discover -s scripts -p 'test_check_doc_references.py'
python3 -m unittest discover -s scripts -p 'test_required_tests.py'
python3 -m unittest discover -s scripts -p 'test_test_weakening.py'
python3 -m unittest discover -s scripts -p 'test_comment_quality.py'
python3 -m unittest discover -s scripts -p 'test_golden_integrity.py'
python3 scripts/check_generated_pairs.py
python3 -m unittest discover -s scripts -p 'test_check_generated_pairs.py'
python3 -m unittest discover -s scripts -p 'test_reference_versions.py'
python3 -m unittest discover -s scripts -p 'test_reference_install.py'
python3 -m unittest discover -s scripts -p 'test_upstream_check.py'
python3 -m unittest discover -s scripts -p 'test_upstream_schedule.py'
python3 -m unittest discover -s scripts -p 'test_inventory_diff.py'
python3 -m unittest discover -s scripts -p 'test_option_diff.py'
python3 -m unittest discover -s scripts -p 'test_candidate_generation.py'
python3 -m unittest discover -s scripts -p 'test_upgrade_report.py'
python3 -m unittest discover -s scripts -p 'test_upgrade_proposal.py'
python3 -m unittest discover -s scripts -p 'test_benchmark_builds.py'
python3 -m unittest discover -s scripts -p 'test_performance_history.py'
python3 -m unittest discover -s scripts -p 'test_release_notes.py'
python3 -m unittest discover -s scripts -p 'test_reproducibility.py'
python3 -m unittest discover -s scripts -p 'test_package_archive.py'
python3 scripts/agent_evals.py validate
python3 -m unittest discover -s scripts -p 'test_agent_evals.py'
python3 scripts/agent_rule_conflicts.py
python3 -m unittest discover -s scripts -p 'test_agent_rule_conflicts.py'
python3 -m unittest discover -s scripts -p 'test_verify.py'

# Compatibility evidence from the single Linux replay below. The report
# directory is cleared first so an older file can never be reused.
compat_dir="${ROCI_COMPATIBILITY_DIR:-$PWD/target/compatibility}"
mkdir -p "$compat_dir"
rm -f "$compat_dir/parity-report.json" \
  "$compat_dir/compatibility.md" "$compat_dir/summary.json"

scripts/offline.sh bash -ec '
  cargo fmt --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo build --locked --release --timings
'

# Optimized execution check with the fast profile (no ThinLTO relink):
# signed loopback requests through the optimized binary. The full
# parity corpus runs once, instrumented, in the coverage phase below;
# it previously ran twice (fast, then coverage) with identical cases
# and assertions. The release build above still verifies the
# distributed ThinLTO binary compiles.
scripts/offline.sh env ROCI_REQUIRE_TESTS=1 \
  python3 scripts/required_tests.py \
    --expect startup_smoke \
    --expect named_profile_handles_http_errors_and_refused_connections \
    -- cargo test --locked --profile fast --test iam_smoke -- --nocapture

# Mandatory SoftHSM signing scenario: strict mode fails with setup
# guidance when no module is available, and the wrapper verifies
# the named test executed and printed its signed-loopback evidence.
# Coverage below runs strict too, so the token test cannot skip
# there either.
scripts/offline.sh env ROCI_REQUIRE_TESTS=1 \
  python3 scripts/required_tests.py \
    --expect signs_with_a_temporary_software_token \
    --expect-marker "ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified" \
    -- cargo test --locked --profile fast --test pkcs11 \
       signs_with_a_temporary_software_token -- --exact --nocapture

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
  echo "warning: parity replay produced no compatibility report" >&2
fi

exit "$status"
