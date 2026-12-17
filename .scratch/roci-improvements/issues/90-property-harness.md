# 90: Introduce property-based testing infrastructure

**What to build:** Give Rust contributors a repeatable way to generate inputs, shrink failures and replay a single counterexample, demonstrated on a real engine property.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Introduce a development-only property testing dependency with bounded CI settings. Start with a pure engine behavior such as retry-budget boundaries using injected elapsed durations and an independently expressed expected decision.
2. Document how to reproduce the seed, replay a minimized example and promote a meaningful regression into a stable unit test. Keep generated failure state in disposable storage and ensure isolated CI can run after dependency preparation.

## Scope boundaries

Avoid a new production dependency or a generic framework shared by every crate. Keep the pilot independent of the proposed retry policy refactor.

## Acceptance criteria and verification

- [x] Run the pilot with a fixed seed and demonstrate the same cases and results on a second run. Cover the last permitted attempt and elapsed-time cutoff.
- [x] Introduce a temporary off-by-one defect, shrink the counterexample and reproduce it in a fresh process. Remove the defect and rerun the minimized case.
- [x] Verify normal release dependency selection is unchanged and the new tests run under offline workspace coverage. Record case limits and execution cost.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base `e086820` (ticket 89) as a single commit; no production code changed and the pilot is independent of the retry-policy types, exercising only the pure `can_retry(attempt, limit, elapsed)` boundary with injected elapsed durations.

**Dependency choice.** Neither proptest nor quickcheck was in `Cargo.lock`. Chose proptest 1.12.0 over quickcheck 1.1.0: quickcheck's graph is smaller, but proptest's composable strategies (boundary-biased generation for tickets 91–94), shrinking, and persisted failure-seed replay are the infrastructure this ticket exists to establish. Added as a dev-dependency of `roci-cli-engine` only, with `default-features = false, features = ["std", "handle-panics"]` — no fork/timeout subprocess runner, no bit-set collections. Lockfile adds 9 packages (proptest, rand 0.10.5, rand_core 0.10.1, rand_xorshift, chacha20, core_detect, cpufeatures 0.3.2, regex-syntax, unarray); existing versions unchanged (only dependency-list disambiguation). Licenses are MIT/Apache-2.0, already allowed in `deny.toml`, all from crates.io, so no policy change was needed; the new `rand_core` 0.6/0.10 duplicate pair is recorded in `docs/dependencies.md`. `scripts/dependency-check.sh all` (cargo-deny 0.22.3, advisory DB `34c4348eb368207fb6b5322181ae126a39881ce6`): advisories, bans, licenses, sources all ok (duplicate-version warnings only, as before plus `rand_core`).

**Pilot.** `crates/cli-engine/tests/property_retry.rs`: fixed seed 90 (ChaCha), 256 cases, at most 1,024 shrink iterations and 5 s shrink time, every env-movable `Config` field pinned in code so `PROPTEST_*` variables cannot widen a CI run. Strategies bias limit to 1/8 (the caller-produced limits), attempt to `limit-1`/`limit`/`limit+1`, and elapsed to 599,999/600,000/600,001 ms around the cutoff. The expected decision is expressed from remaining attempt/time budgets, not copied from the implementation. A stable boundary table test shows the promoted-regression shape. Failure seeds persist only to `roci-property-retry.regressions` under the OS temporary directory (disposable, stable across processes on one machine, never in the source tree; no `proptest-regressions` directory is committed). README "Property tests" documents the seed, single-counterexample replay, promotion to a stable unit test, and deleting the temporary file; dependencies are fetched online (`cargo fetch --locked`) before offline isolation.

**Verification (exact evidence).**
- Determinism: two fresh-process runs of the test binary with the regressions file removed printed the identical summary `property-retry seed=90 cases=256 total=256 last_retryable=25 final_attempt=49 before_cutoff=27 at_cutoff=18` (diff identical), covering the last permitted (retryable) attempt, the final attempt, and both sides of the elapsed cutoff; boundary counters are asserted non-zero. Execution cost: 35 ms wall per fresh-process run (0.03 s harness time); first debug compile including the new dev graph was 24.55 s.
- Intentional defect: changed `can_retry` to `attempt <= limit`; the property failed and shrank to `(attempt=1, limit=1, elapsed_ms=0)`, persisting seed `cc 783e07fb...ccbd # shrinks to (1, 1, 0)` in `/tmp/roci-property-retry.regressions`. A fresh process reproduced the same shrunk failure from the persisted seed (exit 101). After removing the defect (`git checkout` of `attempt.rs`, no production diff remains), rerunning replayed the persisted seed first and passed with `total=257 final_attempt=50`, and the stable table test containing the minimized `(1, 1, 0)` case passed. Deleting the regressions file returned the corpus to exactly `total=256`.
- Release graph unchanged: `cargo tree --locked -p roci -e normal,build --prefix none --format '{p}' | sort -u` before and after is byte-identical (208 entries, sha256 `e3223d6e867ae136a061c7ad148cd27d2d4aa3e20ca1714b7f744dc21a5b7256`); `cargo tree --workspace -i proptest@1.12.0 -e all` shows proptest only under `[dev-dependencies]` of `roci-cli-engine`.
- Offline: in a loopback-only namespace via `scripts/offline.sh` (with `ROCI_TEST_SOFTHSM` set), `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and the focused property test passed. Full offline workspace coverage (`scripts/coverage.sh`, `ROCI_REQUIRE_TESTS=1`): exit 0, 39 test binaries ok including `tests/property_retry.rs` (both tests ok), TOTAL 21,350 regions / 1,826 functions / 17,969 lines, 0 missed, 100.00%.
- `python3 scripts/check_doc_references.py`: OK (12 documents). `python3 scripts/comment_quality.py --base-ref HEAD`: 0 advisory findings.

**Limitations.** A fixed-seed corpus is reproducible, not exhaustive; a proptest upgrade may regenerate different cases from seed 90 and must be reviewed as a corpus change. The regressions file is shared by concurrent runs of this test on one machine (same temporary path), so parallel local runs could replay each other's failure seed; it is disposable and deleting it resets the corpus. The integration-test file itself is not part of the llvm-cov report (only `src/` files are), but both property tests ran under the offline coverage suite. No fork/timeout isolation: a panicking case shrinks via `handle-panics`, but a case that aborts the process would not shrink.
