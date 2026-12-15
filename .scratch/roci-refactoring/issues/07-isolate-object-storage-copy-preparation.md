# 07: Isolate Object Storage copy preparation

**What to build:** Give Object Storage copy one place to resolve namespaces and destination defaults and prepare the copy request with the appropriate encryption headers.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] Replay covers implicit namespace lookups and explicit namespace values, preserving lookup order and destination defaults.
- [x] The signed copy request carries the expected source and destination encryption headers.
- [x] Invalid metadata, encryption input, or destination namespace errors stop before the copy request. Existing copy and work-request parity cases pass.

## Answer

`src/object_storage/copy.rs` owns copy preparation: early validation of
explicit namespaces without a region, destination object-name defaulting,
namespace lookup order (source before destination) and binding, destination
region defaulting, encryption-key loading, body serialization, and applying
source/destination encryption headers to the signed request. Invalid
metadata, encryption input, or destination-namespace errors fail before the
copy request. Verified with unit tests and the `object_copy`,
`object_storage`, and `waiter::` parity tests.
