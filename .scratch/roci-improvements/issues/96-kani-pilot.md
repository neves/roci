# 96: Evaluate bounded Rust verification with Kani

**What to build:** Determine whether bounded verification can check a real arithmetic invariant beyond the examples covered by ordinary tests, at acceptable maintenance cost.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Research

**Workstream:** Agent engineering and code quality · P2

## Implementation approach

1. Choose one pure multipart sizing calculation and document its valid input domain, integer widths, overflow behavior and postconditions. Build an opt-in Kani harness invoking the actual production calculation with symbolic inputs.
2. Check that a successful size is positive and representable and respects the part-count bound. Treat documented rejected inputs separately. Record toolchain, assumptions, proof limits, elapsed time and reproducible setup.

## Scope boundaries

Keep verification tooling optional and isolated from production dependencies and routine CI. Report unsupported operations and timeouts as inconclusive results.

## Acceptance criteria and verification

- [x] Show valid and rejected inputs are reachable under the assumptions. Run the harness and distinguish proven conditions, counterexamples and unverified paths.
- [x] Introduce a controlled boundary defect in a disposable copy and reproduce the counterexample as an ordinary Rust test. Confirm the original calculation passes that example.
- [x] Document a recommendation to adopt, narrow or defer Kani based on measured coverage, setup burden and runtime. Do not claim a whole-program proof.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented at base revision `ecd3fb0`; full record in `docs/verification.md`.

**Implementation.** Extracted pure multipart planning/assembly verbatim from `transfer/multipart.rs` into dependency-free `crates/object-storage/src/transfer/plan.rs` (std only, API re-exported unchanged; one behavior-preserving change: `from_mib` rejects zero/unrepresentable MiB before sizing, same error text). Four opt-in `#[cfg(kani)]` harnesses at the end of `plan.rs` feed fully symbolic `u64` inputs (no `assume` narrowing) to the production calculation; `verification/kani/multipart_plan.rs` includes the production file verbatim so standalone `kani-driver` verifies it without compiling the crate or its I/O dependencies. `scripts/kani-multipart.sh --setup` downloads the pinned Kani 0.68.0 bundle (140 MB, SHA-256 verified) into gitignored `target/tools/kani` and installs its pinned nightly-2026-08-21 + `rustc-dev`; the runner uses bundled Kissat and fails on unsatisfied covers (Kani exits 0 for those). Kani is not a production/CI dependency; `cfg(kani)` code is invisible to routine build/clippy/coverage (check-cfg declared in the crate manifest).

**Proof results (Kani 0.68.0, CBMC 6.11.0, Kissat, nightly-2026-08-21).** `bash scripts/kani-multipart.sh`: 4/4 harnesses verified in 13.6 s, 376 checks, 0 failed, 13/13 covers satisfied. Proved for all `u64` inputs: zero/unrepresentable MiB request ⇒ controlled error; successful MiB plan ⇒ positive whole-MiB size ≥ request, `count <= 10,000`, length preserved (raised/at-limit/zero-length reachable); zero byte size ⇒ error, over-limit reachable as error, successful byte plan verbatim with `count <= 10,000`; stdin numbers issued iff `completed < 10,000`. Setup measured: ~27 s download, ~6 s extract, 2 m 7 s toolchain install, ~485 MB extracted.

**Defect experiments (disposable copy).** Off-by-one bound (`count > MAX_PARTS + 1`): `with_part_size_contract` refuted in 3.5 s, counterexample `length = 10_001`, `part_size = 1` via concrete playback; pinned as ordinary test `kani_counterexample_is_rejected_by_the_original_plan`, which the original passes. Raise removed (`let mib = requested;`): assertions held but raised-plan cover unreachable (3/4), caught by the runner's cover check.

**Unverified / limitations.** Exact-ceiling identity of `count`, raised-size minimality, valid-input completeness, over-limit rejection for all inputs, and `range()` invariants timed out with Kissat at 110–240 s (64-bit symbolic divider/multiplier reasoning) and remain property-tested only. SMT solvers were inconclusive and are not relied on: Bitwuzla 0.11.1/0.8.2 gave counterexamples to true `div_ceil`/`checked_mul` assertions that do not reproduce in Rust, Z3 timed out at 300 s, cvc5 did not finish in 110 s. No whole-program proof is claimed; assembly, I/O and callers are out of scope, and whole-crate `cargo kani` was not attempted.

**Recommendation: narrow adoption, opt-in only** for pure dependency-free arithmetic modules like `plan.rs`, one module at a time with measured harnesses and documented unproved remainder; defer routine CI and whole-crate verification.

**Verification (exact commands, all green before commit).**
- `bash scripts/kani-multipart.sh --setup` then `bash scripts/kani-multipart.sh` — exit 0, results above.
- `cargo fmt --all --check` — OK.
- `cargo clippy --locked --workspace --all-targets -- -D warnings` — clean.
- Offline `cargo test --locked -p roci-object-storage` via `unshare -Urn` + `scripts/offline.sh` with SoftHSM — 52+4+2+2 passed (includes new counterexample test).
- Offline `bash scripts/coverage.sh` via the same wrapper — exit 0, TOTAL 21,614 regions / 1,857 functions / 18,222 lines, 0 missed (100.00%); `plan.rs` and `multipart.rs` 100%, confirming `cfg(kani)` does not affect the coverage gate.
- `python3 scripts/check_doc_references.py` — OK (13 documents).
