# 09: Extract uploads and multipart transfers

**What to build:** Upload an object or resume a multipart upload through the Object Storage crate using the existing CLI.

**Blocked by:** [08 — Extract Object Storage operations](08-object-operations.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Cover empty and nonempty uploads, part boundaries, resume state, checksums and customer key headers. Check signed byte ranges and request order.
- [ ] Exercise failed signing, retryable requests, interrupted transfers and mutation retry limits. Preserve file access, cleanup and error reporting.
- [ ] Run focused transfer tests and independent crate tests. Keep bulk operations working through shared transfer behavior until their migration.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
