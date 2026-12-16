# 10: Extract bulk operations and sync

**What to build:** Run bulk upload, download, deletion, version deletion and sync from the same Object Storage crate.

**Blocked by:** [09 — Extract uploads and multipart transfers](09-uploads.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Exercise selection filters, dry runs, overwrite decisions and deletion prompts in temporary directories. Verify dry runs leave local files and remote objects unchanged.
- [ ] Check pagination, concurrency, ordering of reported results, partial failures and exit status with loopback fixtures. Cover both sync directions supported by the CLI.
- [ ] Run transfer and bulk coverage suites. Remove obsolete Object Storage implementations and adapters once all their callers have migrated.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
