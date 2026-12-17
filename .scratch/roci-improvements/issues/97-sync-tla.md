# 97: Model Object Storage synchronization with TLA+

**What to build:** Check whether concurrent sync workers can reach a deletion step before all required listing and transfer conditions hold.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Research

**Workstream:** Agent engineering and code quality · P2

## Implementation approach

1. Model listing pages, pending and completed workers, failures, dry-run mode, selected paths and deletion eligibility in a small TLA+ specification. Map each action to an observed implementation event in both sync directions.
2. Define invariants for incomplete listings, failed transfers, filtered entries and dry runs. Explore finite configurations with different completion orders, including a late failure. Include a reachable successful deletion so the invariant cannot pass vacuously.

## Scope boundaries

Keep the model independent of the Rust property harness. Document abstractions such as bounded item counts and excluded filesystem behavior. A model check alone cannot certify the implementation.

## Acceptance criteria and verification

- [x] Run the model checker for the documented bounds and record state counts, tool version and invariant outcomes. Include an explicit successful sync trace.
- [x] Remove one deletion precondition in a temporary model and show a counterexample. Translate its event order into an existing or new loopback regression scenario.
- [x] Compare model decisions with representative Rust traces and record mismatches or modeling assumptions. Recommend whether the model merits continued maintenance.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented at base revision `de4db68`; full record in `docs/verification.md` (ticket 97 section).

**Implementation.** `verification/tla/Sync.tla` models `SyncDeletionPlan` and both sync consumers: listing pages/status, pending/done/failed workers, considered/collected extras, selected paths, filtered entries, `--delete`, `--dry-run`, and the `Finish` decision (`suppressed`/`planned`/`applied`). Each action is mapped to implementation events in both directions in the model header and `docs/verification.md`. Listing, worker outcomes and collection interleave freely, over-approximating both directions (including a late failure after listing completion and collection); `Finish` requires no pending workers (the `parallel_map` join) and either a complete listing with every extra considered or an already-failed prerequisite, and a failed listing never reaches `Finish`. Five finite configurations (`Sync`, `SyncDry`, `SyncNoDelete`, `SyncLarge`, `SyncSuccess`) check invariants: no deletion with incomplete listing, after a failed transfer, of filtered/selected entries, in dry-run, or without `--delete`; planned only in dry-run; applied deletes exactly the collected eligible extras. `scripts/tla-sync.sh --setup` downloads pinned Temurin JRE 21.0.13.1+2 (52 MB) and tla2tools 1.8.0, SHA-256 verified, into gitignored `target/tools/tla` (164 MB extracted); TLC runs on a scratch copy under `target/tla/`. A pointer comment on `SyncDeletionPlan` tells future editors to update the model when the gate or ordering changes. No production behavior changed.

**Model-check results (TLC2 2026.12.16.022133, tla2tools 1.8.0 rev `7c00e6c`, Temurin JRE 21.0.13.1+2).** `bash scripts/tla-sync.sh`: all invariants held in all five configurations in 12.8 s. Distinct states: `Sync` 1,737 (7,694 generated, depth 11), `SyncDry` 1,737, `SyncNoDelete` 1,768 (7,981 generated), `SyncLarge` 25,729 (156,450 generated, depth 15; 4 items/4 pages/3 eligible+2 filtered extras/2 selected), `SyncSuccess` 257 (963 generated). Non-vacuity: temporal property `EventuallyDeleted` holds under weak fairness in the failure-free configuration, and `--trace` prints an explicit successful trace (3× `ListPage`, 3× `Complete`, `ConsiderExtra` extra1/extra2 collected, filtered keep.bin considered-not-collected, `Finish` applied deleting exactly {extra1.txt, extra2.txt}).

**Defect experiment.** `--counterexample` removes the `failed = {}` precondition from `GateHolds` in a temporary model copy; TLC refutes `NoDeletionAfterFailure` in 9 states (listing complete, a/b complete, c fails late, extra1 collected, `Finish` applied deleting extra1). That exact order is not realizable (collection is gated by `may_collect_extras()`), so the new loopback regression `tla_counterexample_late_failure_after_complete_listing_preserves_extras` in `tests/object_bulk_coverage.rs` replays the closest realizable download order: page 1 downloads a/b, terminal page's c fails, local extra1.txt survives, `deleted-files: []`, successful copies retained. It passes.

**Trace comparison / limitations.** Representative loopback traces agree with model decisions (upload success deleting only the eligible extra; download filtered directory preserved; incomplete listing aborting before any decision; late-failure suppression). Assumptions recorded in `docs/verification.md`: bounded counts (≤4 items/pages/eligible extras), single decision, page contents not tied to offered extras, prefix/glob abstracted to Selected/Filtered sets, filesystem behavior excluded (symlinks, post-order/blocked ancestors, protected destinations, case-insensitive keys, vanishing/unreadable entries), deletion execution atomic in the model while the implementation can partially fail an applied decision per entry, `Fail` is the final reported outcome (retries/chunking/side effects not modeled). A model check does not certify the implementation; fidelity rests on the documented action mapping.

**Recommendation: keep, opt-in.** Rerun when `SyncDeletionPlan` or consumer ordering changes; not routine CI (JVM download, design-check value complementing ticket-93 property tests and loopback traces). Main risk is silent staleness, mitigated by the pointer comment and the counterexample mode proving invariants can fail.

**Verification (exact commands, all green before commit).**
- `bash scripts/tla-sync.sh --setup` — JRE + jar SHA-256 OK, then all configurations passed; `bash scripts/tla-sync.sh` — exit 0, counts above; `--trace` and `--counterexample` — exit 0 with expected traces.
- Offline (`unshare -Urn`, `scripts/offline.sh`, SoftHSM env): `cargo fmt --check` OK; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --profile fast -p roci-object-storage` 52+4+2+2 passed; `--test object_bulk_coverage --test object_transfer` 60+42 passed (includes new regression).
- Offline `bash scripts/coverage.sh` with `ROCI_REQUIRE_TESTS=1` — exit 0, TOTAL 21,614 regions / 1,857 functions / 18,222 lines, 0 missed (100.00%).
- `python3 scripts/check_doc_references.py` — OK (13 documents).
