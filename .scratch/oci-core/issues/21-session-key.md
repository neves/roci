# 21: Generate ephemeral session keys in core

**What to build:** Setup, browser login and principal exchanges continue to receive fresh RSA keys of the requested size.

**Blocked by:** 02

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move session_key with the same rsa and rand versions. Preserve fallible StdRng seeding from OsRng before RSA generation, requested bit size and the existing error string for both failure stages.
2. Re-export through roci::session. Keep the instance adapter where it converts errors. Trace setup, login, instance, resource, OKE and Object Storage callers. Do not change production sizes, persistence or public-key serialization.
3. Keep key generation at the same point in each workflow. Avoid caching, deterministic production seeds, logging private material or introducing a terminal dependency.

## Acceptance criteria

- [x] Check a supported size by modulus length and invalid tiny size by exact error. Keep existing unsupported bootstrap size tests working. Verify two independently generated public keys differ.
- [x] Run setup, setup_bootstrap, instance, oke and renew. Verify only the public portion is sent during the temporary exchange.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

`session_key` moved unchanged to `roci_oci_core::session` (fallible
StdRng seeding from OsRng before RSA generation, requested bit size,
`session key generation failed` for both failure stages) and is
re-exported through `roci::session`, so setup, login, instance, resource,
OKE and Object Storage callers are untouched; the instance error adapter
stays in Roci. Core rsa 0.9 / rand 0.8 promoted from dev-dependencies to
dependencies (same versions); root keeps both for its remaining uses.
No caching, sizes, persistence or serialization changes.
Verified before commit, offline in loopback namespace: fmt --check,
clippy --workspace --all-targets -D warnings, core tests 44 passed
(2048-bit modulus length, two keys differ, tiny size exact error), roci
lib 9 + bin 146, setup (58)/setup_bootstrap (9)/instance/oke/renew
integration suites pass. Full release parity deferred to ticket 30.
