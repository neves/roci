# 02: Introduce roci-oci-core with PEM certificate parsing

**What to build:** Instance federation strips certificate wrappers through core and reports the same malformed input errors.

**Blocked by:** 01

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Add an unpublished Rust 2021 library package roci-oci-core as a workspace member and direct dependency of roci. Start with only the standard library. Keep the dependency graph one-way and retain the shared lockfile.
2. Move federation::certificate unchanged. Re-export it from roci::federation so instance authentication and library consumers immediately use the same implementation. Leave identity in place.
3. Retain outer trimming, exact BEGIN and END lines, per-line payload trimming and return at the first terminator. Do not decode Base64 or require a nonempty payload here. Ensure normal CI test and coverage selection includes core from this step onward.

## Acceptance criteria

- [x] Core tests cover multiline CRLF input, empty payload, trailing text, bad first line and missing terminator. Distinguish invalid certificate PEM from unterminated certificate.
- [x] Run certificate and instance. Verify the old import compiles and the temporary instance exchange still sends the same certificate payload.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Added unpublished `roci-oci-core` (crates/oci-core, Rust 2021, std-only)
as workspace member and roci dependency. `federation::certificate` moved
unchanged to core and is re-exported from `roci::federation`; identity
stays in Roci for ticket 03. CI clippy and coverage now select
`--workspace` so core is included. Lockfile only gains the new package.
Verified offline: core unit tests (CRLF multiline, empty payload, first
terminator/trailing text, bad first line vs missing terminator),
certificate (2) and instance (7) integration tests pass.
