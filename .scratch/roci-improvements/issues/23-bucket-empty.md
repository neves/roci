# 23: Implement Object Storage bucket-empty behavior

**What to build:** Support os bucket delete --empty with reference-compatible confirmation, object removal and final bucket deletion.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Capture the pinned callback against disposable loopback fixtures for empty, populated and paginated buckets. Determine how it treats versions, prompts, force options and partial failures before choosing helpers.
2. Implement the option inside Object Storage using existing listing and bulk operations where their order and error semantics match. Keep ordinary deletion on its established path.

## Scope boundaries

Never test on a real bucket. Do not introduce new sync or bulk-delete policies.

## Acceptance criteria and verification

- [x] Replay cancellation, empty results and multiple pages. Compare prompts, signed requests and the exact point when bucket deletion is attempted.
- [x] Inject a listing failure and partial object deletion failure. Compare every subsequent call with the reference and rerun ordinary bucket deletion and transfer tests.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `os bucket delete --empty` in the Object Storage crate (`crates/object-storage/src/transfer/bucket.rs`), based on `cfd9079` plus this change. Ordinary bucket deletion stays on its established path; `--empty` routes through the transfer execution path only when the flag is true.

Reference evidence: captured the pinned OCI CLI 3.98.0 (`target/reference`) independently against loopback fixtures with temporary credentials, never a real bucket/account. Captures covered cancellation/EOF/invalid-then-no prompts and prompt ordering relative to namespace lookup and credential loading, empty/populated buckets, replication policies, pre-authenticated requests, objects, object versions (only exact `"Disabled"` versioning selects object listing; other/missing values match captured behavior), multipart uploads, multi-page listings for every component in dry-run and actual modes (including empty-string cursors and relisting after deletions), `--force`, `--dry-run` (including dry-run without `--empty`), `--if-match` only on the final bucket DELETE, `--parallel-operations-count` (ignored without `--empty`; 0/negative errors after get-bucket; non-integer parse error), namespace resolution and empty-namespace rejection, blank bucket name, `--from-json`, JSON/table/query output, progress labels (dedup and terminal-width shortening), transient 503 retries, listing failures aborting with prior deletions preserved, and partial deletion failures continuing other components, rendering the combined report, exiting 1, and suppressing final bucket deletion. The exact bucket-deletion point is after all four components succeed.

Implementation notes: component order is replication policies, pre-authenticated requests, objects/versions, multipart uploads, then the combined report, then final bucket DELETE. Shared fixes: empty namespace values are rejected by namespace validation, empty table arrays render empty, transfer routing can depend on `--empty`, and bucket-empty delete pools retry transient mutations like the reference. `docs/compatibility.md` no longer lists bucket-empty as exit 3.

Verification (all offline via `unshare -Urn bash -ec 'ip link set lo up; scripts/offline.sh env PATH="$PATH" TMPDIR="$PWD/target/tmp" ROCI_TEST_SOFTHSM="$HOME/workspace/tools/softhsm/usr/lib/softhsm/libsofthsm2.so" ...'` with `PATH="$HOME/.cargo/bin:$PATH"`):
- `ROCI_PARITY_COMMAND="os bucket delete" cargo test --locked --profile fast --test parity replay_command -- --ignored --exact --nocapture` — passed; `tests/cases/os-bucket-delete.json` now has 55 cases (6 ordinary/dry-run plus 49 bucket-empty).
- `cargo test --locked --profile fast --test bucket_empty --test version --test object_transfer --test object_bulk_coverage` — bucket_empty 10 passed, object_bulk_coverage 54 passed, object_transfer 40 passed, version 9 passed.
- `cargo test --locked --profile fast -p roci-object-storage -p roci-cli-engine` — object-storage 50 passed, cli-engine 57 passed.
- `cargo test --locked --profile fast --test parity manifest_status -- --exact --nocapture` — 9535 of 9535 cases passed, 0 remaining; 9247 verified leaves, 0 request-only, 2 error-only, 6 engine features, 0 untested; 9397 pinned leaves, 148 without a manifest entry.
- `cargo fmt --all --check` — passed.
- `cargo clippy --locked --workspace --all-targets -- -D warnings` — passed.
- `scripts/coverage.sh` — exit 0; TOTAL 18962 regions / 0 missed, 1653 functions / 0 missed, 16061 lines / 0 missed (100.00%).

Limitations: partial-failure `error-message` text differs — the reference embeds a Python traceback with local paths/timestamp, while roci records the existing bulk-delete style `ServiceError:` JSON string; failure keys, deleted lists, progress, exit status, subsequent calls, and bucket-deletion suppression match captures. Parallel workers above 1000 are clamped to 1000 (reference at 2000 timed out in the capture harness), and with workers > 1 roci preserves input order for the deleted list/progress while reference completion order can vary. Repeated dry/inner pagination cursors error instead of potentially looping. Debug output formatting was not recorded as parity. A malformed namespace-lookup reply stops with a lookup error; its exact stream/exit may differ from the reference. Real OCI service behavior was not tested; all evidence is loopback fixtures against the pinned reference.
