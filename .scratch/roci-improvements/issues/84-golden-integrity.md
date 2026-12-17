# 84: Protect golden fixture integrity

**What to build:** Prevent a changed expectation from concealing a Roci regression by requiring evidence from the pinned Oracle CLI for affected golden cases.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Compare the proposed corpus with a trusted base by stable case identity. Include hand-written, generated and promoted cases. Separate additions, removals, expectation edits and formatting-only changes. Treat missing comparison history as incomplete verification.
2. For supported changed cases, independently capture the pinned reference with loopback fixtures, disposable homes and synthetic credentials. Compare status, streams, files and normalized signed requests using existing rules. Report uncapturable cases and intentional divergences for explicit review without rewriting expectations.

## Scope boundaries

Preserve Python-free normal replay. Run reference capture only for relevant changes in a prepared environment. Keep candidate upgrade outputs separate and allow no automatic acceptance of deletions.

## Acceptance criteria and verification

- [x] Change an expected value to match a deliberately wrong Rust result. Demonstrate ordinary replay can pass while the independent reference check rejects it.
- [x] Verify an authentic reference change with capture evidence passes and a serialization-only edit does not require unrelated captures. Test an unreviewed deletion and a missing reference.
- [x] Check failures preserve original fixtures, retain case-level diagnostics and omit all temporary credentials from evidence. Demonstrate an unchanged corpus needs no Python execution.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/golden_integrity.py` (`mise run golden-integrity
<base-ref>`, documented in `docs/compatibility.md`). It compares
the proposed corpus (hand-written `tests/cases/*.json`, generated
`tests/generated.tsv`, promoted `tests/fuzz-regressions.json` and
`tests/rover-add-workload.json`) with a trusted base checkout
(`--base`) or git ref (`--base-ref`) by stable case identity
(file#case-id, file#command), separating additions, removals,
expectation edits (stdout/stderr/exitCode and request
path/method/headers/body), input edits and formatting-only changes
(parsed-equal, byte-different). Changed/added supported cases are
independently captured from the pinned Oracle CLI (accepted pins
verified against reference-versions.json; candidate outputs stay
separate) reusing `scripts/fuzz.py`'s loopback fixture with
disposable homes and synthetic credentials, comparing status,
streams, files and normalized signed requests (method, path, body,
recorded headers). Capture runs in the reference interpreter via
self-invocation; expectations are never rewritten. Removals,
uncapturable cases and intentional divergences fail unless each is
explicitly reviewed via `--allow-removal` /
`--allow-uncapturable` / `--allow-divergence`; missing comparison
history or a missing/mismatched reference is incomplete
verification (exit 2), never a pass. An unchanged or
formatting-only corpus executes no Python reference, preserving
Python-free normal replay. `--report` writes sanitized JSON
evidence (categories, per-case result, differing field names; no
credentials, streams or fixture secrets). Unit tests wired into
`scripts/ci.sh`. Tested revision: 620b1a3 plus this change.

Verification:
- `python3 -m unittest discover -s scripts -p
  'test_golden_integrity.py'`: 10 tests OK (categories,
  formatting-only, generated-TSV identity, wrong expectation
  rejected, authentic change verified, unreviewed vs reviewed
  deletion, uncapturable review, missing capture/base incomplete,
  unchanged corpus needs no reference).
- Real pinned-reference rehearsal in a disposable copy:
  `iam-region-list-one` expectation edited to a deliberately wrong
  stdout — checker classified 1 expectation edit, captured the
  reference on loopback, and rejected it (exit 1, differs=[stdout],
  sanitized report written, original fixture untouched). The same
  case changed authentically (reply + stdout to eu-frankfurt-1)
  passed capture verification (exit 0).
- Missing reference (`--reference-python /nonexistent/python`)
  with a changed case: exit 2 incomplete. Unchanged corpus against
  `--base-ref HEAD`: all categories 0, no reference execution,
  exit 0. `python3 scripts/check_doc_references.py` OK.

Limitations: capture supports single-fixture cases (argv + recorded
reply/pages); stdin/files/env/multi-request/raw/binary cases are
reported uncapturable for explicit review rather than captured.
CI does not yet run the comparison automatically because the
trusted base for a change is a review decision; the mise task is
the entry point.
