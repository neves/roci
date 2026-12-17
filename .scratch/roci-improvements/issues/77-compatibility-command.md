# 77: Introduce command compatibility inspection

**What to build:** Let users query the recorded support level of one command offline and see which reference version the result describes.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** resolved

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Generate compact command classifications from a reviewed complete report and the pinned inventory. Keep report generation separate from compiling the CLI so builds do not depend on running the resulting binary.
2. Resolve exact canonical paths and supported aliases. Distinguish verified cases, partial coverage, error-only behavior, missing entries and unknown paths. Identify the snapshot version.

## Scope boundaries

Do not claim full option or live-service compatibility from recorded leaf status.

## Acceptance criteria and verification

- [x] Check examples from each category against the source report and verify an alias maps correctly. Report unsupported paths distinctly from commands outside the inventory.
- [x] Build offline without a current-run report, verify no runtime file dependency and measure executable size impact. Reject stale or mismatched snapshot input during generation.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `roci compatibility <command...>` as a local extension
registered in `src/main.rs` beside `doctor`/`completion`, never added
to the pinned OCI inventory. Classifications come from the committed
compact snapshot `data/compatibility-snapshot.txt` (9,948 bytes: header
with snapshot version, reference versions, tested revision and counts,
plus one code per leaf in `data/commands.txt` order), embedded with
`include_str!` and read through the new `index::position` in
`crates/cli-engine`. Generation is separate from compiling the CLI:
`scripts/compatibility_report.py snapshot <report>
--expected-revision <rev> -o data/compatibility-snapshot.txt` builds it
from a reviewed complete parity report plus the pinned inventory and
rejects incomplete/failed reports, a non-pinned reference, a missing
or unexpected tested revision (stale input), failed leaves, unsorted
inventory and any report/inventory mismatch before writing. The
snapshot was generated from the passed report of a full manifest
replay at b57dfd4281821118d512a4250671ec409e42ef25 (ticket 76):
9,247 verified, 0 partial, 2 error-only, 0 untested, 148 missing of
9,397 pinned leaves, reference Oracle OCI CLI 3.98.0 / SDK 2.194.0 /
Python 3.12. Output shows canonical command, entered spelling when an
rc alias was used, status (verified / partial = request-only /
error-only / untested / missing / unknown), detail, reference,
snapshot revision and counts, and the caveat that recorded leaf status
does not imply every option or live-service compatibility. Missing
(in inventory, no manifest entry) is distinct from unknown (outside
the pinned inventory); command groups and extra words after a leaf are
reported distinctly as unknown. Answered queries exit 0, usage errors
exit 2. Documented in README, docs/compatibility.md (regeneration
procedure + known differences) and CHANGELOG. This commit also carries
the ticket-76 coverage fix found by the shared coverage run: a
`/dev/full` write-failure integration test plus a writer-parameterized
entry point in `src/completion.rs`.

Verification (offline loopback namespace via scripts/offline.sh,
profile fast, SoftHSM set; base b57dfd4 plus this change):
- Snapshot reconciled against the source report for all 9,397 leaves
  programmatically (every code matches the report classification in
  inventory order). Examples checked against the report: `iam region
  list` verified, `cloud-bridge discovery asset-source create`
  error-only, `apm-traces scheduled-query delete` missing.
- `cargo test --test compatibility --test completion`: 4 + 5 passed —
  categories above with snapshot identity, deterministic reruns,
  temp-home snapshot unchanged, aliases (`iam region ls`, `iam rg ls`
  via rc file) resolve to `iam region list` with entered spelling,
  unknown/group/extra-word distinct from missing, usage exit 2, help.
  Partial and untested have no leaf in the current snapshot (0 each);
  they are covered by the generator fixture (`vpvemm` codes) and the
  `src/compatibility.rs` unit tests mapping every code.
- Generator intentional failures, each exit 1 with nothing written:
  stale `--expected-revision deadbeef`, incomplete report, reference
  mutated to oci-cli 9.99.0, truncated inventory. Python suite:
  `python3 -m unittest test_compatibility_report` 34 passed including
  3 new snapshot tests (codes/order, stale/mismatched rejection,
  failed-leaf rejection). `reference_versions.py check` clean.
- Offline build without a current report: with the report file moved
  away and `src/compatibility.rs`/`src/main.rs` touched to force
  recompilation, `cargo build --locked --profile fast` succeeded in
  the namespace; the binary then answered from an empty temp
  home/cwd, creating no files (no runtime file dependency).
- Executable size impact (fast profile): 19,506,688 bytes at b57dfd4
  -> 19,525,096 bytes, +18,408 bytes (snapshot data plus code).
- Dispatch touched, so full manifest replay:
  `cargo test --test parity manifest_status -- --exact` passed,
  9575/9575 cases, 9247 verified, 0 request-only, 2 error-only,
  7 engine features, 0 untested, 148 without a manifest entry.
- `cargo fmt --all --check` clean; clippy `--workspace --all-targets
  -D warnings` clean. Coverage (`scripts/coverage.sh`, once after
  ticket 77 covering both tickets): first run found 3 uncovered lines
  in ticket 76's write-error branch; after the fix above, rerun exit
  0 with TOTAL 20,152 lines / 1,749 functions / 17,084 regions, 0
  missed (100.00%), including `src/completion.rs` and
  `src/compatibility.rs` at 100%.
Limitations: the snapshot describes the tested revision b57dfd4, not
this commit; it must be regenerated from a reviewed report when parity
evidence changes, and it records leaf status only. Size impact was
measured on the fast profile, not the ThinLTO release profile.
