# 13: Export machine-readable parity results

**What to build:** Let maintainers save the result of a manifest replay as JSON without parsing console text. A failed or incomplete run must remain distinguishable from a successful one.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Add an opt-in output destination to the existing reporter. Serialize its authoritative outcomes with a schema version, reference version, tested revision, case IDs, canonical paths, engine keys and failure classifications.
2. Join the pinned inventory to distinguish absent entries from present but untested leaves. Emit a complete or explicitly incomplete report before returning failures and keep normal console behavior unchanged.

## Scope boundaries

Leave service aggregation and CI publication to 14–16.

## Acceptance criteria and verification

- [x] Compare totals against a full isolated run. Check multiple cases for one leaf, request-only, error-only, failed, missing and engine-only examples with small fixtures.
- [x] Test malformed input and an unwritable destination. Ensure stale success cannot be mistaken for the current run and no credentials or full signed headers enter the artifact.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented opt-in JSON parity report in tests/parity/manifest.rs. Setting
ROCI_PARITY_REPORT=<path> writes schema_version 1 JSON with reference
versions (OCI CLI 3.98.0, SDK 2.194.0, Python 3.12), tested_revision from
ROCI_TESTED_REVISION (null when unset), status passed/failed/incomplete,
totals, and sorted entries (key, kind leaf/engine/error-only,
classification verified/request-only/error-only/untested/failed/missing/
engine, cases with id/outcome/fixed failure category). Inventory
(data/commands.txt) is joined so absent leaves are "missing", distinct
from present-but-untested. An "incomplete" placeholder is written before
replay (replacing any stale/malformed file) and replaced by the final
report before the closing assertions, so failures still emit a report.
Failure categories are fixed strings; raw diagnostics, credentials and
signed headers never enter the artifact. Console behavior unchanged when
the variable is unset. Documented in docs/compatibility.md.

Verification (offline namespace, profile fast, SoftHSM):
- cargo test --test parity manifest:: : 5 passed, including new fixtures
  covering multi-case leaf, request-only, error-only, failed, untested,
  missing and engine-only classifications and totals; failure
  classification sanitization; stale/malformed overwrite and unwritable
  destination error.
- Full manifest_status with ROCI_PARITY_REPORT set: 9441/9441 cases
  passed; report totals reconcile with console (9246 verified, 0
  request-only, 2 error-only, 6 engine, 149 missing, 9397 pinned).
- Intentional failure: unwritable destination fails fast with
  "cannot write parity report ... No such file or directory".
- cargo fmt --check and clippy --workspace --all-targets -D warnings clean.
Tested revision 9c8541f plus this change. Limitation: tested_revision is
only as accurate as the caller's ROCI_TESTED_REVISION; CI wiring is
ticket 16.
