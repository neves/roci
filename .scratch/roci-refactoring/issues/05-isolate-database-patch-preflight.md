# 05: Isolate database patch preflight

**What to build:** Give database patch commands that accept a database ID one place for validating the input, resolving its DB Home, and preparing the signed patch request.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] Missing or blank arguments produce the same diagnostics in the same order.
- [x] Lookup failures return the existing error and stop before the patch request.
- [x] The replay verifies the database lookup precedes the signed patch and that the resolved DB Home appears in the patch target.

## Answer

`src/database/patch.rs` owns patch preflight: blank database-ID validation
at the existing invocation stage, selecting the `db database get` lookup,
and resolving the DB Home from the lookup response into the patch
parameters (replacing the database ID) with missing-home and blank
home/patch identifier diagnostics in reference order. The client sends the
lookup first and the signed patch only after preflight succeeds, so the
resolved home appears in the patch target. Verified with unit tests and
the three `database_patch` parity tests.
