# 01: Group waiter parity tests

**What to build:** Give contributors one focused group for replaying resource, deletion, and work-request waiter behavior through the existing parity target.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] The parity target discovers the same test cases after accounting for the new module prefix.
- [x] One Cargo filter runs the waiter group, including missing IDs, timeout behavior, and deletes that must execute only once.
- [x] The focused group and full offline parity pass with the existing fixtures.

## Answer

Moved the eight resource, deletion, and work-request waiter tests into
`tests/parity/waiter.rs`, so `cargo test --locked --test parity waiter::`
runs the focused group (missing IDs, timeouts, and deletes issued once).
Test names and fixtures are unchanged apart from the `waiter::` prefix.
