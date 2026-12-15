# 03: Derive the federation signing identity in core

**What to build:** Federation signs with the same tenancy and certificate fingerprint for either supported subject attribute.

**Blocked by:** 02

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Follow identity from the instance exchange. Move its standard Base64 decode, X.509 DER parse, subject traversal and fingerprint calculation together. Use existing dependency versions and features.
2. Take the first matching opc-tenant or opc-identity prefix in traversal order. Preserve handling of non-UTF-8 values. Hash the original DER bytes with the existing legacy SHA-1 fingerprint algorithm and retain uppercase colon-separated hex.
3. Keep the roci::federation import via re-export. Leave metadata retrieval, session exchange and error reporting in Roci. Check other uses before moving dependencies.

## Acceptance criteria

- [x] With a temporary certificate compare the entire tenancy/fed-x509/fingerprint string for both prefixes. Check invalid encoding, invalid DER and missing tenancy separately.
- [x] Run certificate and instance, including delegated requests and metadata failure. Confirm no fallback to profile credentials and no private instance key in the exchange.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

`identity` moved unchanged to `roci_oci_core::federation` (Base64 decode,
X.509 DER parse, first opc-tenant/opc-identity subject prefix in traversal
order, SHA-1 legacy fingerprint as uppercase colon hex). Core gained
base64 0.22, ring 0.17, x509-cert 0.2.5 (same versions as root; root keeps
them for signer/pkcs11/other callers). `roci::federation` is now a pure
re-export of `certificate` and `identity`; metadata/session exchange stay
in Roci. Verified offline before commit: `cargo fmt --check` clean;
clippy `-p roci-oci-core -p roci --all-targets -D warnings` clean;
`cargo test -p roci-oci-core` 5 passed (incl. distinct encoding vs DER
errors); `--test certificate` 2 passed (both prefixes, missing tenancy);
`--test instance` 7 passed; `--bin roci --lib` 7+146 passed. Full release
parity deferred to ticket 30.
