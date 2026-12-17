# 94: Property-test multipart upload invariants

**What to build:** Verify multipart planning, resumption and completion across boundary sizes without allocating huge test files.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** resolved

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Generate payload lengths, explicit MiB sizes, part numbers and prior completed parts around zero, exact multiples, a short last part, the 10,000-part limit and arithmetic overflow. Use independent range arithmetic for the oracle.
2. Test planning with numeric lengths and use small synthetic payloads for loopback upload traces. Generate missing, failed and reordered part results. Validate commit order and completion eligibility using observed successful parts.

## Scope boundaries

Keep explicit threshold quirks compatible with the pinned CLI. Avoid real uploads, large allocations and assumptions about worker completion order.

## Acceptance criteria and verification

- [x] For each valid plan, show contiguous nonoverlapping ranges cover exactly the payload and remain within the part limit. Check invalid sizes and overflow return controlled outcomes.
- [x] Verify a missing or failed required part prevents a successful completion request. Compare resumed part reuse and ordered commit metadata with a recorded example.
- [x] Replay fixed boundary seeds and a minimized failure. Run existing upload and resume cases to compare signed targets, checksums and final status.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base `2150be4` (ticket 93) as a single commit; no push. Multipart planning and completion assembly are extracted into named, property-tested types and every consumer uses them; no new dependency (`Cargo.toml`/`Cargo.lock` untouched, proptest was already a dev-dependency of `roci-object-storage` from ticket 91).

**Planner/assembly contract.** `MultipartPlan`/`PartRange`/`MultipartAssembly<T>` in `crates/object-storage/src/transfer/multipart.rs`. `from_mib`/`from_values` keep the exact `--part-size` semantics: a positive MiB value, raised so the payload needs at most 10,000 parts, overflow a controlled `UsageError`; `with_part_size` (byte size) rejects zero and over-limit plans instead of truncating. Ranges `1..=count` are contiguous and cover exactly the payload (zero length plans zero parts, short last part included). `use_multipart_for` preserves the explicit-threshold quirk (explicit MiB compared with the byte count); `next_stdin_part` keeps the stdin 10,000-part stop. Assembly: prior parts are reused only through `resume` (in range, not duplicated, recorded size matches the planned range, with the pre-existing exact error messages), `pending` is the exact complement, new parts `record` in worker completion order, and `finish` releases parts in part-number order only when every planned part is present — a missing or failed required part names the first missing part and no commit list is released. `put_file` now takes a validated plan from its upload/bulk-upload callers, `resume_put` builds its plan from values, and `file_parts` uploads exactly the pending ranges; request targets, bodies, ordering and stdout are otherwise unchanged, with the manifest replay below as evidence.

**Property tests.** `crates/object-storage/tests/property_multipart.rs`, following the ticket-90/91/93 pattern: fixed seed 94 (ChaCha), 256 cases per property, at most 1,024 shrink iterations and 5 s shrink time, every env-movable `Config` field pinned, failure seeds only in `roci-property-multipart-plan.regressions` / `roci-property-multipart-assembly.regressions` under the OS temporary directory. Planning generates boundary payload lengths (zero, exact multiples, short last part, 10,000-part limit, `u64::MAX`), explicit/default MiB sizes including overflow, byte part sizes, threshold inputs and stdin counts, checked against independent `u128` range arithmetic with numeric lengths only — no huge allocation. Assembly generates prior completed parts (duplicate, out-of-range and wrong-size included) and missing/failed/reordered results, comparing resumed reuse, pending ranges and completion eligibility against an oracle built from observed successes. Boundary counters are asserted non-zero. Stable promoted examples cover the boundary table, the threshold quirk, the recorded resume example (part 1 `existing` reused, short part 2 pending, ordered commit `[(1, "existing"), (2, "added")]`, mirroring the loopback recorded case), missing-part completion refusal, reordered ordered commit, exact resume-validation messages, and the minimized defect shape below. README "Property tests" updated.

**Loopback representatives** (`tests/object_transfer.rs`, exact recorded request targets, recorder rejects any extra request): `multipart_failed_part_prevents_the_completion_request` — a 403 on part 2 ends both a fresh put and a resumed put reusing part 1, with no commit request following; `resume_put_reuses_out_of_order_parts_and_commits_in_order` — both parts already exist, listed in reverse across pages, nothing is re-uploaded and the commit body is ordered by part number. Existing upload/resume cases in the same suite continue to compare signed targets, part checksums (`opc-content-crc32c`, multipart MD5) and final status.

**Verification (exact evidence).** All cargo runs offline in a loopback-only namespace via `scripts/offline.sh` with `TMPDIR=$PWD/target/tmp` and `ROCI_TEST_SOFTHSM` set, unless noted.
- Determinism: two fresh-process runs with the regressions files removed printed identical summaries `property-multipart-plan seed=94 cases=256 total=256 zero=6 exact=5 short_last=129 at_limit=18 over_limit=100 overflow=96 invalid=38 raised=19 quirk=11 stdin_limit=110` and `property-multipart-assembly seed=94 cases=256 total=256 resumed=154 resumed_all=22 duplicate_prior=55 out_of_range_prior=179 wrong_size=70 reordered=119 failed_blocks=78 missing_blocks=78 complete=100 extra_rejected=171`.
- Intentional defect: removed the missing-part check from `finish`; the assembly property failed and shrank to `AssemblyScenario { length: 1, part_size: 1, prior: [], outcomes: [1, ...], extra_record: 1 }` (the sole part failed, yet `finish` returned `Ok([])`), persisting seed `cc 95572d4a2796e9dab965e1c59a3abe07c6b889e57902d0b1daa356725806d56f` in `target/tmp/roci-property-multipart-assembly.regressions`. A fresh process reproduced the failure from the persisted seed (exit 101). After reverting the defect, rerunning replayed the persisted seed first and passed (`total=257 missing_blocks=79`), the stable examples retain the minimized one-byte failed-part shape, and deleting the regressions files returned the corpus to exactly `total=256`. No production defect remains. (A first coverage run also exposed 3 missed regions at unreachable `?` propagations in the new wiring; callers now pass a validated plan and the pending-record invariant is an `expect`, after which coverage is zero-uncovered below.)
- `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets --offline -- -D warnings`: pass. Focused suites: `cargo test --locked --offline --profile fast --test object_transfer --test object_bulk_coverage` — 42 + 59 passed. Full manifest replay: `cargo test --locked --offline --profile fast --test parity manifest_status` — 9,575 of 9,575 cases passed, 9,247 verified leaves, 2 error-only (the pre-existing cloud-bridge pair), 0 untested.
- Full offline workspace coverage (`scripts/coverage.sh`, `ROCI_REQUIRE_TESTS=1`): exit 0, 44 test binaries ok including `tests/property_multipart.rs` (all 3 tests ok), TOTAL 21,612 regions / 1,858 functions / 18,214 lines, 0 missed, 100.00%.
- Release graph unchanged: `cargo tree --locked -p roci -e normal,build --prefix none --format '{p}' | sort -u` is 208 entries, sha256 `e3223d6e867ae136a061c7ad148cd27d2d4aa3e20ca1714b7f744dc21a5b7256` — identical to tickets 90/91/93. `python3 scripts/check_doc_references.py`: OK (12 documents). `python3 scripts/comment_quality.py --base-ref HEAD`: 0 advisory findings. `python3 scripts/check_workspace_boundaries.py`: OK.

**Limitations.** Generated assembly cases drive the planner/assembly directly, not a generated binary invocation per case; the loopback representatives pin actual request targets and the no-commit-after-failure shape, and the existing transfer/bulk suites plus manifest replay cover the remaining wiring, checksums and status. Planning uses numeric lengths, so no multi-GiB payload is allocated or uploaded; byte-level part bodies are covered at small synthetic sizes. A fixed-seed corpus is reproducible, not exhaustive; a proptest upgrade may regenerate different cases from seed 94. The regressions files are shared by concurrent runs of these tests on one machine and are disposable. Compatibility impact: none intended — same requests, errors, threshold quirk and ordering; the only new errors are for byte-size plans that CLI callers cannot construct (zero or over-limit part size), which previously had no controlled outcome.
