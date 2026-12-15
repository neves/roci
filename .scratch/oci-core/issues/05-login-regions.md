# 05: Use the shared catalog during login and prompting

**What to build:** Login still rejects unknown regions before binding a port and interactive users see the same region menu.

**Blocked by:** 04

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Find Login::start and prompt_region. Capture the existing prompt text using a recording callback and exercise index selection before switching catalog readers.
2. Use strict lookup for login after ASCII lowercasing. Preserve the original error with the normalized spelling, the canonical region and realm domain in the URL, and validation before listener creation or key generation.
3. Use canonical names for the menu, sorted with one-based indices and five per row. Retain original input spelling, external-region callback and unknown-region confirmation. Keep explicit reauthentication and prompting in Roci. Remove the duplicate catalog include when unused.

## Acceptance criteria

- [ ] Test alias and mixed-case login, unknown login with an occupied port, valid index, empty retry, external match, declined unknown and EOF. Menu bytes match baseline.
- [ ] Run session unit tests, setup_bootstrap and renew. Confirm no new browser or listener on rejected input.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
