# 08: Set request paths and queries in core

**What to build:** Changing the request target preserves the bytes used by the HTTP client and signer.

**Blocked by:** 02

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Find set_target and all initial and follow-up URL mutations. Add baseline cases using the existing URL type and compare serialized URLs and the target passed for signing.
2. Move the mutation into core using the locked url dependency. Split only on the first question mark, set the path before the query, and clear any old query when absent. Preserve the distinction between absent and empty.
3. Route existing users through the moved function. Leave URL validation, parameter serialization, pagination order and signature construction unchanged. Avoid extra decoding or re-encoding.

## Acceptance criteria

- [ ] Test escaped slashes, spaces, repeated keys, literal plus, a second question mark, trailing question mark and replacing a URL with a stale query. Assert the current URL library behavior.
- [ ] Run endpoint unit tests, object_transfer and signed loopback parity for compute volume-attachment list. Compare the captured target including query order.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
