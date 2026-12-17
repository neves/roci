#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:-full}
if [[ $# -gt 1 || ( "$mode" != full && "$mode" != --build-only ) ]]; then
  echo "Usage: scripts/ci.sh [--build-only]" >&2
  exit 2
fi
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

scripts/offline.sh bash -ec '
  cargo fmt --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo build --locked --profile fast --timings
'

# Exercise the optimized binary with signed loopback requests.
# The full parity corpus runs in the instrumented coverage phase below.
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

if [[ "$mode" == full ]]; then
  exec bash scripts/ci-coverage.sh
fi
