# 83: Enforce mandatory test execution in CI

**What to build:** Make a green required check mean its intended test actually executed, including the temporary SoftHSM signing case and exact platform smoke selections.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** CI

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Inventory required named checks by platform and distinguish intentional ignores from prerequisites. Pass strict mode explicitly through the sanitized CI environment. In strict mode, make an unavailable token provider fail with setup guidance and retain the optional local path.
2. Verify selected tests by their actual execution outcomes. Detect zero matches, ignored-only selections and early success without completing the required scenario. Preserve the original runner status and existing coverage instrumentation.

## Scope boundaries

Keep platform-specific requirements scoped to runners that support them. Do not require physical hardware, production keys or a fixed global test count.

## Acceptance criteria and verification

- [x] Run the Linux check with a temporary token. Record positive evidence of key use and signed loopback verification, then test missing-module behavior in isolation.
- [x] Select a nonexistent exact test and an ignored-only fixture. Confirm the wrapper rejects both even when Cargo returns success.
- [x] Verify local optional behavior remains clear and that valid Windows and macOS selections are unaffected. Show failures reach the top-level CI result.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/required_tests.py`, a wrapper that preserves the
runner's exit status and then verifies libtest outcome lines: every
`--expect` test must report `ok` (module-qualified suffixes
accepted), `--expect-marker` evidence text must appear, and at
least `--min-passed` tests must pass. Zero-match, ignored-only and
early-success selections fail with distinct diagnostics even when
Cargo returns success; a real runner failure keeps its original
status (101 preserved in tests). Required-check inventory by
platform is recorded in the wrapper docstring and
`docs/ci-performance.md`, distinguishing intentional ignores
(`startup_benchmark`, `replay_command`, never required) from
prerequisites (SoftHSM). Strict mode is explicit:
`ROCI_REQUIRE_TESTS=1` is passed through the sanitized
`scripts/offline.sh` environment; `scripts/ci.sh` sets it for the
iam_smoke selection, a new mandatory PKCS#11 run, and coverage, so
the token test cannot skip anywhere in Linux CI. In strict mode
`signs_with_a_temporary_software_token` fails with setup guidance
(install softhsm2 or set ROCI_TEST_SOFTHSM; see
scripts/fetch-softhsm.sh) instead of returning early, and on
success prints `ROCI_REQUIRED_EVIDENCE
pkcs11-signed-loopback-verified` after every loopback signature
verifies against the token key. `scripts/platform-smoke.sh` now
routes its exact selections and the session `store::tests` module
through the wrapper with named expectations, replacing grep checks.
No physical hardware, production keys or fixed global test count
required; platform requirements stay scoped to supporting runners.
Tested revision: 8f34820 plus this change.

Verification (offline loopback namespace, scripts/offline.sh,
disk TMPDIR):
- Positive Linux check with temporary token (ROCI_TEST_SOFTHSM
  pointing at the extracted SoftHSM, strict mode, wrapper):
  `signs_with_a_temporary_software_token ... ok`, evidence marker
  printed, "required tests verified", exit 0.
- Missing module in isolation (ROCI_TEST_SOFTHSM=/nonexistent):
  strict mode FAILED with the setup-guidance message; without
  strict mode the same run passes with "SoftHSM unavailable
  (optional locally; set ROCI_REQUIRE_TESTS=1 to require it)".
- Nonexistent exact test (`no_such_test_xyz`) and ignored-only
  fixture (`startup_benchmark`) through the wrapper: Cargo
  succeeded both times, wrapper exited 1 naming the unexecuted /
  ignored test.
- `python3 -m unittest discover -s scripts -p
  'test_required_tests.py'`: 7 tests OK (also wired into ci.sh).
- `cargo fmt --all --check` clean; offline
  `cargo clippy --locked --workspace --all-targets -- -D warnings`
  clean; `bash -n` on ci.sh/platform-smoke.sh clean;
  `python3 scripts/check_doc_references.py` OK. Failures reach the
  top-level CI result because ci.sh runs under `set -euo pipefail`
  and the wrapper's nonzero status propagates.

Limitations: macOS/Windows selections were not executed here (same
test names/filters as before, wrapper logic unit-tested; hosted
runs will confirm). Full coverage was not rerun for this change;
the only Rust change is in tests/pkcs11.rs (strict assert + marker)
and coverage itself now runs strict in CI.
