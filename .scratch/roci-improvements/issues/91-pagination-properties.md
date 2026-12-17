# 91: Property-test pagination invariants

**What to build:** Protect paginated Object Storage listings against incomplete traversal, repeated cursors and processing beyond the last valid page.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** resolved

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Generate bounded sequences of opaque page tokens, names and errors. Include empty pages with a continuation, a terminal page, repeated tokens and cycles longer than one step. Keep the expected traversal in an independent small model.
2. Exercise the listing cursor logic and connect representative generated cases to the loopback request recorder. Bound the test harness independently of the implementation so a cursor regression fails promptly.

## Scope boundaries

Start with the Object Storage cursor contract. Do not impose it on unrelated OCI services or change reference-defined ordering and limits.

## Acceptance criteria and verification

- [x] Check acyclic sequences visit each permitted page once and retain item order. Verify terminal responses produce no trailing request.
- [x] Check repeated cursors and page failures terminate with the expected error. Confirm a failed listing is never treated as complete by a destructive consumer.
- [x] Replay a minimized cycle and a successful multi-page case with recorded request targets. Keep the regression seed and run the relevant bulk tests.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base `2502449` as a single commit; no behavior change intended — the existing repeated-cursor guard is extracted into a named, property-tested type and the three bulk consumers use it unchanged.

**Cursor contract.** `ListingCursor` in `crates/object-storage/src/transfer/bulk.rs` replaces the private `next_cursor` helper plus the per-consumer `cursor`/`seen` pairs in bulk delete, bulk/sync download, and sync-upload deletion listing. `advance(next)` returns `Ok(true)` only for a continuation token never returned before, `Ok(false)` for a terminal page (no token or an empty one, which `Listing::page` also filters), and `Err("Object Storage returned a repeated listing cursor")` for any repeated token, including cycles longer than one step. Delete's retry-the-same-page-after-deletions path is preserved (it still continues without advancing). Scope stays with the Object Storage bulk cursor; bucket-empty and multipart token handling and reference ordering/limits are untouched.

**Property test.** `crates/object-storage/tests/property_pagination.rs`, following the ticket-90 pattern: proptest added as a dev-dependency of `roci-object-storage` only (same version/features as `roci-cli-engine`; `Cargo.lock` gains only the `proptest` edge on that crate, no new packages), fixed seed 91 (ChaCha), 256 cases, at most 1,024 shrink iterations and 5 s shrink time, every env-movable `Config` field pinned, failure seeds only in `roci-property-pagination.regressions` under the OS temporary directory. Generated sequences of 1–8 pages over a 3-token pool (plus empty token) mix empty pages with continuations, terminal pages, repeats/multi-step cycles, and page failures; the last page is normalized so an acyclic traversal cannot run off the sequence. The harness drives the production cursor with an independent fetch bound (one fetch per generated page), so a cycling regression ends as `BoundExceeded` promptly instead of looping. The expected traversal is an independent model: requests (cursor per fetch, so terminal pages prove no trailing request), items in order, and ending (complete / repeated cursor / page failure); only a complete ending yields a deletable set. Boundary counters are asserted non-zero. Stable promoted examples cover terminal-first-page, empty-page continuation with order retention, empty token, self-repeat, the minimized `tok-1 -> tok-2 -> tok-1` cycle, and a second-page failure. README "Property tests" and the `rand_core` duplicate note in `docs/dependencies.md` updated.

**Loopback representative cases** (`tests/object_bulk_coverage.rs`, exact recorded request targets, recorder rejects any extra request): `bulk_delete_dry_run_traverses_empty_pages_to_the_terminal_page` replays `[a] next=tok-b`, `[] next=tok-c`, `[b,c]` terminal and asserts `deleted-objects == ["a","b","c"]` with no trailing request; `sync_upload_never_deletes_from_a_cyclic_or_failed_listing` replays the `tok-a -> tok-b -> tok-a` cycle and a second-page 403 against the destructive `sync --src-dir . --delete` consumer — both fail (`repeated listing cursor` / `listing refused`) with no DELETE issued, complementing the existing self-repeat `sync_upload_never_deletes_from_an_incomplete_listing`.

**Verification (exact evidence).**
- Determinism: two fresh-process runs of the test binary with the regressions file removed printed the identical summary `property-pagination seed=91 cases=256 total=256 complete=164 multi_page=16 empty_continuation=37 repeated=26 long_cycle=10 failed=66` (diff identical); 37 ms wall for the second run, 0.03–0.04 s harness time.
- Intentional defect: removed the repeated-token error from `advance` (insert-and-ignore); the property failed promptly via the harness bound and shrank to `[Page { items: [], outcome: Continue(3) }, Page { items: [], outcome: Continue(3) }]`, persisting seed `cc 2e2c1879...227073` in `/tmp/roci-property-pagination.regressions`. A fresh process reproduced the failure from the persisted seed (exit 101). After reverting the defect, rerunning replayed the persisted seed first and passed (`total=257 repeated=27`), and deleting the regressions file returned the corpus to exactly `total=256`.
- Release graph unchanged: `cargo tree --locked -p roci -e normal,build --prefix none --format '{p}' | sort -u` is 208 entries, sha256 `e3223d6e867ae136a061c7ad148cd27d2d4aa3e20ca1714b7f744dc21a5b7256` — identical to ticket 90's recorded hash; `cargo tree --workspace -i proptest@1.12.0 -e all` shows proptest only under `[dev-dependencies]` of `roci-cli-engine` and `roci-object-storage`. `scripts/dependency-check.sh all`: advisories, bans, licenses, sources all ok (no new packages, so no `deny.toml` change).
- Offline (loopback-only namespace, `scripts/offline.sh`, `ROCI_TEST_SOFTHSM` set, `TMPDIR=$PWD/target/tmp`): `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets --offline -- -D warnings`, the property test, and the three loopback cases above passed. Full bulk suites: `cargo test --locked --offline --profile fast --test object_bulk_coverage --test object_transfer` — 56 + 40 passed. Full manifest replay: `cargo test --locked --offline --profile fast --test parity manifest_status` — 9,575 of 9,575 cases passed, 9,247 verified leaves, 2 error-only (the pre-existing cloud-bridge pair), 0 untested.
- Full offline workspace coverage (`scripts/coverage.sh`, `ROCI_REQUIRE_TESTS=1`): exit 0, 40 test binaries ok including `tests/property_pagination.rs` (both tests ok), TOTAL 21,348 regions / 1,829 functions / 17,970 lines, 0 missed, 100.00%.
- `python3 scripts/check_doc_references.py`: OK (12 documents). `python3 scripts/comment_quality.py --base-ref HEAD`: 0 advisory findings. `python3 scripts/check_workspace_boundaries.py`: OK.

**Limitations.** The property model covers the bulk listing cursor contract, not bucket-empty or multipart pagination, which keep their own repeated-token guards and existing tests. Generated pages are served in sequence order (like recorder steps), so the property proves traversal/termination/order against the model rather than server-side token semantics; the loopback cases pin the actual request targets for representative shapes. A fixed-seed corpus is reproducible, not exhaustive; a proptest upgrade may regenerate different cases from seed 91. The regressions file is shared by concurrent runs of this test on one machine and is disposable. Compatibility impact: none intended — same requests, errors, and ordering; full manifest replay above is the evidence.
