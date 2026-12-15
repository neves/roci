# 04: Resolve service regions from one pinned catalog

**What to build:** Service endpoints resolve aliases, full region names and custom regions without a network lookup.

**Blocked by:** 02

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Locate endpoint::origin and the pinned region rows. Expose a read-only catalog lookup and canonical-name iteration in core. Reference the existing data at compile time without copying or regenerating it.
2. Move origin expansion to core. Lowercase ASCII first, reject empty or disallowed characters, resolve known aliases and names to canonical name and domain, and retain oraclecloud.com for syntactically valid unknowns.
3. Return a distinct absent result for strict catalog lookup. Apply fallback only during service expansion. Keep existing CLI routing callers working through the old name. Leave region-list JSON decoding and login untouched.

## Acceptance criteria

- [x] Test AMS against eu-amsterdam-1, ahu against its noncommercial domain, an unknown valid region, empty input and punctuation. Check both template placeholders.
- [x] Run endpoint unit tests and transport host selection. Verify every catalog alias and full name resolves to the same pair without DNS.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

New `roci_oci_core::regions` owns the pinned catalog: `lookup` (strict,
absent result for unknown regions, no fallback), `canonical_names`
iteration, and `origin` template expansion (ASCII lowercase, empty /
disallowed-character rejection, alias+name resolution, `oraclecloud.com`
fallback only during expansion). Catalog rows are the existing
`data/regions.txt`, referenced via `include_str!` from core, not copied.
`crate::endpoint::origin` remains as a thin adapter so CLI routing callers
are unchanged; region-list JSON decoding and login untouched. Verified
offline before commit: `cargo fmt --check` clean; clippy both packages
`--all-targets -D warnings` clean; `cargo test -p roci-oci-core` 8 passed
(AMS/eu-amsterdam-1, ahu noncommercial domain, unknown valid region,
empty, punctuation, both placeholders, all 85 alias/name pairs);
`--bin roci --lib` 7+144 passed; `--test transport` 5 passed. Full
release parity deferred to ticket 30.
