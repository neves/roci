# 04: Resolve service regions from one pinned catalog

**What to build:** Service endpoints resolve aliases, full region names and custom regions without a network lookup.

**Blocked by:** 02

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Locate endpoint::origin and the pinned region rows. Expose a read-only catalog lookup and canonical-name iteration in core. Reference the existing data at compile time without copying or regenerating it.
2. Move origin expansion to core. Lowercase ASCII first, reject empty or disallowed characters, resolve known aliases and names to canonical name and domain, and retain oraclecloud.com for syntactically valid unknowns.
3. Return a distinct absent result for strict catalog lookup. Apply fallback only during service expansion. Keep existing CLI routing callers working through the old name. Leave region-list JSON decoding and login untouched.

## Acceptance criteria

- [ ] Test AMS against eu-amsterdam-1, ahu against its noncommercial domain, an unknown valid region, empty input and punctuation. Check both template placeholders.
- [ ] Run endpoint unit tests and transport host selection. Verify every catalog alias and full name resolves to the same pair without DNS.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
