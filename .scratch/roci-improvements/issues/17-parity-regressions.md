# 17: Detect compatibility regressions

**What to build:** Prevent loss of previously verified behavior even when gains elsewhere keep aggregate coverage unchanged.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** resolved

**Type:** CI

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Compare a candidate with an accepted baseline by canonical command, case identity and capability. Define allowed transitions explicitly, separating missing coverage, failing cases and error-only behavior.
2. Validate schema, inventory and reference compatibility before comparison. Emit a concise list of affected paths and document a reviewed baseline replacement procedure.

## Scope boundaries

Never rewrite the accepted baseline as part of a normal CI comparison.

## Acceptance criteria and verification

- [x] Remove a verified case, downgrade a response to request-only and offset a loss with a gain elsewhere. Each loss must remain visible and fail the check.
- [x] Show unchanged and improved results pass. Reject incomplete baselines and require explicit review for deliberate inventory changes.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `compare` subcommand to scripts/compatibility_report.py:
compare <baseline> <candidate> [--allow-inventory-change]. Capability
rank verified/engine > request-only/error-only > missing/untested >
failed; allowed transitions keep or raise rank. Regressions (exit 1,
concise affected-path list): removed case, newly failing case,
downgrade to request-only/error-only, missing coverage, failing, kind
change, removed entry. Gains elsewhere never offset a loss. Incompatible
inputs exit 2: unsupported schema, incomplete/failed baseline (only a
passed report can be accepted), incomplete candidate, reference
mismatch, and inventory changes without --allow-inventory-change.
Baseline is only read, never rewritten. Reviewed baseline replacement
procedure documented in docs/compatibility.md (download green-main
artifact, compare, review every change, then store).

Verification:
- python3 -m unittest discover -s scripts -p 'test_*.py': 15 passed,
  including removed verified case, downgrade offset by a gain,
  unchanged/improved pass, incomplete baseline and reference mismatch
  rejection, inventory change requiring explicit review.
- Against the real full-run report: self-compare passes (exit 0); a
  simulated candidate downgrading `iam region list` to request-only
  with an offsetting missing->verified gain fails with exit 1 naming
  both paths.
Limitation: no baseline is stored in-repo yet and CI does not run the
comparison until a baseline location is chosen; the tool and procedure
are ready for that wiring.
