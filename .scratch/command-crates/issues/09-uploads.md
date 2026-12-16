# 09: Extract uploads and multipart transfers

**What to build:** Upload an object or resume a multipart upload through the Object Storage crate using the existing CLI.

**Blocked by:** [08 — Extract Object Storage operations](08-object-operations.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Cover empty and nonempty uploads, part boundaries, resume state, checksums and customer key headers. Check signed byte ranges and request order.
- [x] Exercise failed signing, retryable requests, interrupted transfers and mutation retry limits. Preserve file access, cleanup and error reporting.
- [x] Run focused transfer tests and independent crate tests. Keep bulk operations working through shared transfer behavior until their migration.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Ownership: `roci-object-storage` now owns uploads. `crates/object-storage/src/transfer.rs` holds `TransferClient` (signed send, refresh-on-401, retry policy), namespace resolution (`resolve_bucket`), `UploadKind` Put/ResumePut dispatch, `is_transfer`/`transfer_operation`, and shared `Body`/`Headers`/`get`/`flag`/`render`/`object_target`/`with_query`/`parallel_map`; `transfer/upload.rs` (former root `transfer.rs`: put, single-part, checksums, customer-key options) and `transfer/multipart.rs` moved verbatim apart from path/visibility rewiring to engine modules (output, signer, download::CustomerKey, namespace, endpoint, operation::encode, service_error, request_id, input::json/confirm, client::{can_retry,backoff,Identity}). `os object put` and `os object resume-put` added to crate `COMMANDS`/`owns`, so `ObjectStorageHandler` in `main` registers them; `src/client.rs` transfer hook builds the crate client and dispatches uploads to the crate.

Adapters retained for bulk (ticket 10): root `src/object_storage.rs` is now only a bulk adapter (`BulkKind` + `transfer_bulk`) over `src/object_storage/bulk.rs` + `bulk/{download,upload}.rs`, calling the crate's `resolve_bucket`, `TransferClient`, and shared upload/multipart helpers (`UploadOptions`, `put_single`, `multipart::{part_size,put_file}`, display/file helpers). Ticket 10 moves bulk into `transfer/` and deletes the adapter. The yes/no prompt moved from `main.rs` to engine `input::confirm` (identical behavior; main, firewall, put, and bulk callers updated). The now-unused `src/namespace.rs` re-export shim was deleted. No root dependencies became unused; crate gained base64/httpdate/md-5/ring/serde/url/uuid at root versions plus rsa/tempfile/tiny_http dev-deps (lockfile edges only).

Verification (offline, loopback namespace, SoftHSM set, all before commit): `cargo fmt --all -- --check` clean; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked -p roci-object-storage` 30 passed; `cargo test --locked --bin roci --lib` 76 + 10 passed; `--test object_transfer` 40 passed; `--test object_bulk_coverage` 54 passed (bulk still working through the adapter); `--test transport` 6 passed. Parity: no recorded cases exist for `os object put`/`os object resume-put` (custom routes absent from `tests/cases/manifest.json` and `tests/generated.tsv`; `replay_command` reports "no recorded parity cases" for both), so upload behavior is pinned by `object_transfer` and the moved unit tests; the nearest recorded suite, `ROCI_PARITY_COMMAND="os ns get"` (release, ignored `replay_command` exact), replayed 38 cases PASS.
