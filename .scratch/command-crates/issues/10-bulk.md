# 10: Extract bulk operations and sync

**What to build:** Run bulk upload, download, deletion, version deletion and sync from the same Object Storage crate.

**Blocked by:** [09 — Extract uploads and multipart transfers](09-uploads.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Exercise selection filters, dry runs, overwrite decisions and deletion prompts in temporary directories. Verify dry runs leave local files and remote objects unchanged.
- [x] Check pagination, concurrency, ordering of reported results, partial failures and exit status with loopback fixtures. Cover both sync directions supported by the CLI.
- [x] Run transfer and bulk coverage suites. Remove obsolete Object Storage implementations and adapters once all their callers have migrated.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Ownership: `roci-object-storage` now owns all eleven Object Storage leaves. Bulk upload/download, bulk-delete, bulk-delete-versions and sync moved from `src/object_storage/bulk.rs` + `bulk/{download,upload}.rs` to `crates/object-storage/src/transfer/bulk.rs` + `transfer/bulk/{download,upload}.rs` (git renames; only import/visibility/doc lines changed), registered in the crate `COMMANDS`/`owns` so `ObjectStorageHandler` owns `os object bulk-delete`, `os object bulk-delete-versions`, `os object bulk-upload`, `os object bulk-download` and `os object sync` alongside the ticket 08-09 leaves. Transfer dispatch is unified in the crate: `TransferKind` covers put, resume-put and all five bulk/sync leaves, `is_transfer`/`transfer_operation` derive from it, and `transfer` resolves the namespace once then dispatches every kind, preserving namespace lookup order, selection filters, dry-run, overwrite/deletion prompts, pagination, concurrency, result ordering, partial failures, exit status and both sync directions.

Adapters removed: root `src/object_storage.rs` (BulkKind, transfer_bulk, test_client helper) and `src/object_storage/` deleted entirely; the bulk unit test now uses the crate's own transfer test client. `src/client.rs` transfer/is_transfer hooks delegate solely to the crate (no UploadKind/BulkKind split); `main` already took is_transfer/transfer_operation from the crate and no longer declares the adapter module. The now-unused root `src/download.rs` engine shim was also removed (its only caller was bulk download). `glob`, `cap-std` and `cap-fs-ext` moved to the crate at the root versions and were removed from the root package (no remaining root/test usage); `tempfile` stays at root and was already a crate dev-dependency. Cargo.lock changed only in dependency edges. `docs/architecture.md` and `AGENTS.md` adapter notes updated.

Verification (offline loopback namespace via `scripts/offline.sh`, SoftHSM set, all green before commit): `cargo fmt --all -- --check`; `cargo clippy --locked --workspace --all-targets -- -D warnings`; `cargo test --locked -p roci-object-storage` (45 passed, including the moved bulk/download/upload unit tests); `cargo test --locked --bin roci --lib` (61 bin + 10 lib passed); `cargo test --locked --test object_transfer` (40 passed); `cargo test --locked --test object_bulk_coverage` (54 passed — selection filters, dry runs leaving local/remote state unchanged, overwrite decisions, deletion prompts, pagination, concurrency, ordering, partial failures, exit status, both sync directions); `cargo test --locked --test transport` (6 passed). No recorded parity cases exist for the bulk/sync leaves in `tests/cases/manifest.json`, so the nearest recorded Object Storage command was replayed instead: `ROCI_PARITY_COMMAND="os ns get" cargo test --locked --release --test parity replay_command -- --ignored --exact --nocapture` (1 passed, 16 cases PASS). `cargo tree --locked -p roci-object-storage --edges normal --depth 1` shows only `roci-cli-engine` and `roci-oci-core` as workspace dependencies (plus externals); `cargo tree --locked -p roci-cli-engine` shows no dependency on object-storage.
