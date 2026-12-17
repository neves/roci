# 86: Detect disabled and weakened tests

**What to build:** Make loss of regression protection visible in review even when the remaining suite still passes.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Compare test discovery and changed test definitions against a base revision. Identify removed or newly ignored tests, narrower selection, dropped fixture assertions and changes that bypass a required comparison. Match moved tests by stable identity where possible.
2. Separate measurable execution loss from heuristic warnings about test strength. Provide a review report with old and new evidence. Require explicit handling of confirmed losses and keep ambiguous edits advisory. Reuse required-test evidence from 83 when available.

## Scope boundaries

Avoid a universal assertion-count threshold. A syntactic diff cannot establish semantic equivalence. Do not flag routine moves as intentional weakening.

## Acceptance criteria and verification

- [x] Use disposable examples with a new ignore marker, removed assertion, early return and narrowed test filter. Record the expected severity and diagnostic for each.
- [x] Move a test between crates and replace multiple assertions with one equivalent helper. Confirm these remain reviewable without an automatic failure based only on line counts.
- [x] Verify absent base history or failed discovery is surfaced as incomplete analysis. Compare normal execution time and document false positives before enabling mandatory rules.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/test_weakening.py`, a review-time test-weakening
detector comparing the proposed tree with a trusted base
(`--base` directory or `--base-ref` git ref, read via
`git ls-tree`/`cat-file --batch`; `--proposed`, `--report` JSON,
following the golden-integrity conventions). It discovers Rust
`#[test]` functions (comments/strings masked before parsing) and
Python unittest methods syntactically, and scans selection files
(`scripts/*.sh`, `.github/workflows/*.yml`, `mise.toml`) for
cargo/unittest invocations plus ticket 83's required-test
evidence. Tests match by stable identity: same path+name, then a
unique same-name test elsewhere (move), then an exact-body
rename; moves/renames are info findings, never automatic
failures, and moved tests still get full body comparison.

Severity separation: confirmed measurable execution loss exits 1
until each finding is explicitly handled with
`--acknowledge CODE:IDENTITY` — removed previously-running test,
newly `#[ignore]`d/skipped, unconditional early return before the
assertions, emptied body, removed `--expect`/`--expect-marker`,
lowered `--min-passed`, dropped `ROCI_REQUIRE_TESTS=1`, raised
coverage fail-uncovered threshold, or selection narrowed to a
strict subset (longer libtest filter, `--exact`/`--skip`/
`--ignored` added, package/target scoping added, unittest
discover pattern no longer covering a test file). Advisory
heuristic warnings never fail by default (`--fail-on-advisory`
is opt-in): removed assertions and dropped fixture/golden
assertions (called out separately, old assertion texts listed),
assertions replaced by a new helper call, conditional
ignore/skip or guard return, changed `#[cfg]`, ignored test
removed, selection invocation removed/changed without a provable
subset relation. No assertion-count threshold. The report groups
confirmed/advisory/info with old and new evidence per finding.
Absent base, unresolvable base ref, zero discovered base tests,
or a discovery parse failure (Python syntax error, unbalanced
Rust, `#[test]` count mismatch) is incomplete analysis, exit 2,
never a pass. Wired as `mise run test-weakening <base-ref>`,
documented in `docs/ci-performance.md`, and its unit tests run
in `scripts/ci.sh`; the detector itself is not a CI gate because
CI has no trusted base. False positives are documented in the
script docstring and the docs section before any rule beyond the
deterministic set is made mandatory (narrowed selection may be
covered by the coverage run, removed assertion subsumed or
helper-equivalent, guard return as legitimate prerequisite,
split/renamed test looking like removal).

Verification (tested revision fc85937 plus this change; no Rust
code changed, so no cargo/parity run):
- `python3 -m unittest discover -s scripts -p
  'test_test_weakening.py'`: 21 tests OK. Disposable examples
  with expected severity/diagnostic: new `#[ignore = "..."]`
  (confirmed newly-ignored), removed test (confirmed), removed
  assertion (advisory, old text in evidence), dropped fixture
  assertion (advisory fixture-assertion-removed), unconditional
  early return (confirmed; guard return advisory), narrowed
  filter `store::tests` -> `store::tests::keeps_working`
  (confirmed selection-narrowed with old/new), `--exact` added,
  `--expect`/`--expect-marker`/strict-mode/`--min-passed`
  bypasses (confirmed), unittest pattern no longer covering a
  file (confirmed), Python skip and early return (confirmed).
  Moved test between crates: info only, no confirmed finding;
  moved+ignored still confirmed; multiple assertions replaced by
  one helper call: advisory assertions-replaced-by-helper only.
  Absent base, unresolvable base ref and failed discovery:
  exit 2 incomplete. Confirmed loss exits 1 until acknowledged
  by exact id, then 0; advisory exits 0 by default, 1 with
  `--fail-on-advisory`.
- Normal execution time on this tree: `python3
  scripts/test_weakening.py --base-ref HEAD` 2.54s analysis
  (1051 -> 1072 tests, 21 added = this ticket's tests, 0
  findings, exit 0); a repeat run 2.97s wall. Against `HEAD~3`
  (three real commits): 1026 -> 1072, one info selection-added,
  no confirmed/advisory findings — no false positives observed
  on real history.
- `python3 -m unittest discover -s scripts -p 'test_*.py'`:
  397 tests OK (1 skipped, pre-existing).
  `python3 scripts/check_doc_references.py` OK; `bash -n
  scripts/ci.sh` OK.

Limitations: syntactic discovery only — macro-generated tests,
`#[cfg]` on enclosing modules, `harness = false`/`[[test]]`
Cargo.toml changes, and selections embedded in Python code are
not discovered; a syntactic diff cannot establish semantic
equivalence, so assertion strength stays advisory. Duplicate
test names that are neither same-path nor unique-name matches
are reported as removal+addition for review. Full CI/coverage
was not rerun: the change is Python tooling, docs, a mise task
and one ci.sh unit-test line, all covered above.
