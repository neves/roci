# 03: Derive the federation signing identity in core

**What to build:** Federation signs with the same tenancy and certificate fingerprint for either supported subject attribute.

**Blocked by:** 02

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Follow identity from the instance exchange. Move its standard Base64 decode, X.509 DER parse, subject traversal and fingerprint calculation together. Use existing dependency versions and features.
2. Take the first matching opc-tenant or opc-identity prefix in traversal order. Preserve handling of non-UTF-8 values. Hash the original DER bytes with the existing legacy SHA-1 fingerprint algorithm and retain uppercase colon-separated hex.
3. Keep the roci::federation import via re-export. Leave metadata retrieval, session exchange and error reporting in Roci. Check other uses before moving dependencies.

## Acceptance criteria

- [ ] With a temporary certificate compare the entire tenancy/fed-x509/fingerprint string for both prefixes. Check invalid encoding, invalid DER and missing tenancy separately.
- [ ] Run certificate and instance, including delegated requests and metadata failure. Confirm no fallback to profile credentials and no private instance key in the exchange.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
