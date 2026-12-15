# 08: Set request paths and queries in core

**What to build:** Changing the request target preserves the bytes used by the HTTP client and signer.

**Blocked by:** 02

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Find set_target and all initial and follow-up URL mutations. Add baseline cases using the existing URL type and compare serialized URLs and the target passed for signing.
2. Move the mutation into core using the locked url dependency. Split only on the first question mark, set the path before the query, and clear any old query when absent. Preserve the distinction between absent and empty.
3. Route existing users through the moved function. Leave URL validation, parameter serialization, pagination order and signature construction unchanged. Avoid extra decoding or re-encoding.

## Acceptance criteria

- [x] Test escaped slashes, spaces, repeated keys, literal plus, a second question mark, trailing question mark and replacing a URL with a stale query. Assert the current URL library behavior.
- [x] Run endpoint unit tests, object_transfer and signed loopback parity for compute volume-attachment list. Compare the captured target including query order.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

`set_target` moved to `roci_oci_core::url` (core gained url = "2", same
as root), splitting only on the first question mark, setting path before
query, clearing stale queries and preserving absent-vs-empty. Existing
users route through `crate::endpoint::set_target` re-export; URL
validation, parameter serialization, pagination and signing unchanged.
Verified offline before commit: fmt clean; clippy both packages
`--all-targets -D warnings` clean; `cargo test -p roci-oci-core` 11
passed (escaped slashes, spaces, repeated keys, literal plus, second
question mark, trailing question mark, stale-query replacement);
`--bin roci --lib` 9+143 passed; `--test object_transfer` 40 passed;
signed loopback parity replay for `compute volume-attachment list`
(5 cases PASS) via replay_command. Full release parity deferred to
ticket 30.
