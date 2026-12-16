# 16: Publish compatibility reports in CI

**What to build:** Let reviewers inspect compatibility totals and download detailed evidence from successful and failed CI runs.

**Blocked by:** [15 — Generate a compatibility Markdown report](15-compatibility-markdown.md)

**Status:** resolved

**Type:** CI

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Arrange for the existing Linux replay to write the report inside the isolated environment to a designated output directory. Render a short job summary and upload JSON and Markdown after replay.
2. Use revision and attempt identifiers to avoid collisions. Keep reporting failures visible, preserve the original replay status and avoid uploading temporary homes or request secrets.

## Scope boundaries

Do not add a second full replay simply to generate artifacts.

## Acceptance criteria and verification

- [x] Exercise success and an intentional fixture mismatch in a disposable run. Check artifact contents and compare summary counts with the replay log.
- [x] Simulate early failure before a report exists. Show a missing-report diagnostic without reusing an older file or masking the original failure.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Wired compatibility publication into the existing Linux CI replay; no
second replay. scripts/ci.sh clears ROCI_COMPATIBILITY_DIR (default
target/compatibility) so older files are never reused, passes
ROCI_PARITY_REPORT/ROCI_TESTED_REVISION into the isolated replay,
renders compatibility.md and summary.json afterwards even when the
replay fails, and preserves the original replay status (render failures
only set the status when the replay passed; coverage runs only on
success as before). .github/workflows/check.yml sets the report
directory and github.sha, adds an always() job-summary step
(compatibility_report.py ci-summary) and an always() upload-artifact
step named compatibility-<sha>-<run_attempt> with if-no-files-found:
warn. Only the designated report directory is uploaded: no temporary
homes or request secrets (report contains no credentials by design).

Verification (disposable local runs; GitHub Actions itself not run):
- Full scripts/ci.sh in loopback namespace with SoftHSM: exit 0,
  9441/9441 cases, coverage 100.00% regions/functions/lines;
  parity-report.json, compatibility.md and summary.json produced;
  ci-summary counts match the replay log (9246 verified, 149 missing).
- Intentional mismatch (ROCI_TEST_BIN wrapper breaking --version):
  replay exit 101 preserved, report status failed (9411/9441 cases),
  Markdown renders with failed banner, ci-summary reports failed.
  This exposed and fixed two bugs: failed engine entries were rejected
  by the validator, and leaf failed totals included engine entries.
- Early failure: ci-summary on an empty directory prints "No
  compatibility report was produced" without masking the job failure;
  ci.sh clears stale report files before replay.
- python3 -m unittest discover -s scripts: 10 passed; workflow YAML
  parses; cargo fmt --check clean.
Limitation: artifact upload and job summary verified by local
simulation of the exact commands, not on GitHub-hosted runners.
