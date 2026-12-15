# 07: Apply realm-specific routing in core

**What to build:** Object Storage and model deployment select the same realm-specific endpoints, including after namespace discovery.

**Blocked by:** 06

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move Routing and its service decision into core. Preserve the two flags, defaults and existing caller-facing shape. Resolve the base first and run special realm rules before ordinary dual-stack selection.
2. For matching commercial Object Storage hosts preserve optional namespace, allowed ASCII characters, dot placement and dual-stack label. Preserve the distinct model deployment substitution and behavior for other domains.
3. Keep for_namespace and for_poll orchestration with their callers. Preserve fallback to the current URL on namespace routing failure and explicit endpoint reuse. Make the helper from 06 private if only used by core.

## Acceptance criteria

- [x] Test missing, empty, valid and invalid namespaces, both flags together, model deployment, noncommercial domains and unrelated clients. Distinguish direct errors from discovery fallback.
- [x] Run endpoint, transport and object_transfer tests. Confirm discovery changes only the intended host and polling preserves explicit overrides.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

`Routing` and its `service` decision moved to
`roci_oci_core::routing` (flags, defaults and caller shape preserved;
base resolved first, realm rules before dual-stack selection;
dual_stack_origin now private to core). Commercial Object Storage realm
hosts keep namespace validation/dot placement/dual-stack label; model
deployment substitution and noncommercial behavior unchanged.
`crate::endpoint::Routing` re-exports the core type; `for_namespace` /
`for_poll` orchestration, discovery fallback and explicit-endpoint reuse
stay with Roci callers. Verified offline before commit: fmt clean;
clippy both packages `--all-targets -D warnings` clean;
`cargo test -p roci-oci-core` 10 passed (missing/empty/valid/invalid
namespaces, both flags, model deployment, noncommercial domain,
unrelated client, disabled dual stack); `--bin roci --lib` 9+143 passed
(polling/namespace orchestration retained); `--test object_transfer` 40
and `--test transport` 5 passed. Full release parity deferred to
ticket 30.
