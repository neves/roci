# 05: Isolate database patch preflight

**What to build:** Give database patch commands that accept a database ID one place for validating the input, resolving its DB Home, and preparing the signed patch request.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Missing or blank arguments produce the same diagnostics in the same order.
- [ ] Lookup failures return the existing error and stop before the patch request.
- [ ] The replay verifies the database lookup precedes the signed patch and that the resolved DB Home appears in the patch target.
