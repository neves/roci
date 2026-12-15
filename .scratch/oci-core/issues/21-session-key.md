# 21: Generate ephemeral session keys in core

**What to build:** Setup, browser login and principal exchanges continue to receive fresh RSA keys of the requested size.

**Blocked by:** 02

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move session_key with the same rsa and rand versions. Preserve fallible StdRng seeding from OsRng before RSA generation, requested bit size and the existing error string for both failure stages.
2. Re-export through roci::session. Keep the instance adapter where it converts errors. Trace setup, login, instance, resource, OKE and Object Storage callers. Do not change production sizes, persistence or public-key serialization.
3. Keep key generation at the same point in each workflow. Avoid caching, deterministic production seeds, logging private material or introducing a terminal dependency.

## Acceptance criteria

- [ ] Check a supported size by modulus length and invalid tiny size by exact error. Keep existing unsupported bootstrap size tests working. Verify two independently generated public keys differ.
- [ ] Run setup, setup_bootstrap, instance, oke and renew. Verify only the public portion is sent during the temporary exchange.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
