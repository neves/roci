# 07: Apply realm-specific routing in core

**What to build:** Object Storage and model deployment select the same realm-specific endpoints, including after namespace discovery.

**Blocked by:** 06

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move Routing and its service decision into core. Preserve the two flags, defaults and existing caller-facing shape. Resolve the base first and run special realm rules before ordinary dual-stack selection.
2. For matching commercial Object Storage hosts preserve optional namespace, allowed ASCII characters, dot placement and dual-stack label. Preserve the distinct model deployment substitution and behavior for other domains.
3. Keep for_namespace and for_poll orchestration with their callers. Preserve fallback to the current URL on namespace routing failure and explicit endpoint reuse. Make the helper from 06 private if only used by core.

## Acceptance criteria

- [ ] Test missing, empty, valid and invalid namespaces, both flags together, model deployment, noncommercial domains and unrelated clients. Distinguish direct errors from discovery fallback.
- [ ] Run endpoint, transport and object_transfer tests. Confirm discovery changes only the intended host and polling preserves explicit overrides.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
