# 38: Schedule upstream release detection

**What to build:** Run the version detector periodically and on demand so maintainers can see new candidates without repetitive notifications.

**Blocked by:** [37 — Detect available upstream versions](37-upstream-detection.md)

**Status:** resolved

**Type:** CI

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Create a read-only workflow with scheduled and manual triggers, bounded execution and a summary. Persist the last successfully reported candidate identity separately from accepted pins.
2. Use that identity to suppress duplicate notices, keep detector errors visible and allow a manual retry. Document how a maintainer can inspect the latest output.

## Scope boundaries

Do not open proposals or modify the active reference from the detector.

## Acceptance criteria and verification

- [x] Run with recorded unchanged, newer and repeated candidate metadata. Observe a single new-candidate indication across identical successful attempts.
- [x] Simulate failed discovery and missing history. Confirm failure never advances the last successful candidate and no repository write is required.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on top of `0a63ec7`:

- `.github/workflows/upstream-check.yml`: daily (`17 6 * * *` UTC) plus manual `workflow_dispatch` (with a `renotify` input), `permissions: contents: read`, `persist-credentials: false`, one-at-a-time concurrency without cancellation, 5-minute job timeout. It restores the last reported candidate state from the Actions cache (`actions/cache/restore`, unique per-attempt key with `restore-keys` prefix selecting the latest), runs the schedule script, saves the cache only on success (`actions/cache/save`, `if: success()`), and always uploads a 30-day `upstream-check-<run>-<attempt>` artifact with `result.json`/`summary.md`. No proposal mechanism and no reference modification; the state is separate from `reference-versions.json`.
- `scripts/upstream_schedule.py`: all decision logic, called by the workflow and rehearsable locally. It runs `scripts/upstream_check.py --json` as a subprocess (detector exit codes preserved in summary/outputs/artifact), computes a candidate identity (status, accepted pins, candidate version/classification, file names/digests/yanked flags), emits one `::notice::` for a new candidate identity, marks identical repeats suppressed in the summary, preserves the reported identity across `unchanged`, and on detector failure (`unknown`, config error, unusable result) emits `::error::`, exits 1 so the run is red, and never writes the state file. Missing history is a first report; corrupt state warns and re-announces once instead of failing forever. State writes are atomic and happen only after successful detection. Manual retry is dispatch/re-run; `renotify` re-announces on demand.
- `scripts/test_upstream_schedule.py` (wired into `scripts/ci.sh`; `check.yml` path filters now include the new workflow): rehearses the workflow invocation with recorded metadata, a state file standing in for the cache and a report dir for the artifact. README development section documents inspecting the latest run summary/artifact, duplicate suppression, cache-eviction re-notice, and retry.

Verification (nonpublishing rehearsal, before commit):

- `python3 -m unittest discover -s scripts -p 'test_upstream_schedule.py' -v`: 15 tests OK. Covers unchanged (no notice), newer repeated 3x (exactly one notice total), unchanged→newer→repeat (0/1/0 notices), a different candidate noticing again, prerelease/withdrawn/incompatible each noticing once, unchanged preserving the reported identity, failed discovery (malformed metadata) after a candidate (exit 1, `::error::`, state bytes identical, retry still suppressed), failed discovery with missing history (malformed and missing metadata file: exit 1, no state file created, recovery announces), config error (detector exit 1, state preserved), `renotify`, corrupt state, identity stability/sensitivity, and workflow shape (read-only, bounded, cache/artifact, no write/proposal mechanism). Every rehearsal asserts the reference record bytes are unchanged; no repository write is required.
- Manual sequence rehearsal (unchanged, newer, repeated, failed discovery, retry same candidate): exits 0/0/0/1/0, notices 0/1/0/0/0 (one total), state unchanged by the failure and by the identical repeat.
- `python3 -m unittest discover -s scripts -p 'test_upstream_check.py'`: 27 tests OK. `python3 scripts/reference_versions.py check`: pins consistent (Python 3.12, oci-cli 3.98.0, SDK 2.194.0).
- All four workflow files parse with PyYAML; upstream-check triggers/permissions/timeout/steps inspected from the parsed structure; the workflow run block passes `bash -n`; `bash -n scripts/ci.sh` and `py_compile` on both new scripts pass.

Limitations: the hosted runner was not exercised — no push and no real workflow trigger, so schedule firing, Actions cache restore/save and branch scoping, artifact upload, notice annotation rendering and summary display are verified only by structure and local rehearsal, not on GitHub. `actionlint` is not available locally, so it was not run. If the Actions cache is evicted (unused entries expire), the current candidate is announced once more; this is documented in the README. Compatibility impact: none — no Rust, command data, pins or fixtures changed.
