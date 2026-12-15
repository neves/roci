# 01: Group waiter parity tests

**What to build:** Give contributors one focused group for replaying resource, deletion, and work-request waiter behavior through the existing parity target.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] The parity target discovers the same test cases after accounting for the new module prefix.
- [ ] One Cargo filter runs the waiter group, including missing IDs, timeout behavior, and deletes that must execute only once.
- [ ] The focused group and full offline parity pass with the existing fixtures.
