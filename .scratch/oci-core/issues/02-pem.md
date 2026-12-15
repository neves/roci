# 02: Introduce roci-oci-core with PEM certificate parsing

**What to build:** Instance federation strips certificate wrappers through core and reports the same malformed input errors.

**Blocked by:** 01

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Add an unpublished Rust 2021 library package roci-oci-core as a workspace member and direct dependency of roci. Start with only the standard library. Keep the dependency graph one-way and retain the shared lockfile.
2. Move federation::certificate unchanged. Re-export it from roci::federation so instance authentication and library consumers immediately use the same implementation. Leave identity in place.
3. Retain outer trimming, exact BEGIN and END lines, per-line payload trimming and return at the first terminator. Do not decode Base64 or require a nonempty payload here. Ensure normal CI test and coverage selection includes core from this step onward.

## Acceptance criteria

- [ ] Core tests cover multiline CRLF input, empty payload, trailing text, bad first line and missing terminator. Distinguish invalid certificate PEM from unterminated certificate.
- [ ] Run certificate and instance. Verify the old import compiles and the temporary instance exchange still sends the same certificate payload.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
