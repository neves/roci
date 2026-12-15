# 08: Centralize waiter polling decisions

**What to build:** Give work-request, resource-state, and deletion waiters one place to choose what to poll, when to stop, and how to report the result while using the shared request client.

**Blocked by:** [01: Group waiter parity tests](01-group-waiter-parity-tests.md).

**Status:** resolved

- [x] The waiter group verifies poll order, missing identifiers, initial-result handling, work-request errors, and timeout exit status.
- [x] A delete is issued once. Polling preserves the existing interpretation of a missing resource and propagates other errors.
- [x] The focused waiter group and full offline parity pass.

## Answer

`src/waiter.rs` now owns the polling decisions: `Kind` (work request,
resource, deletion) is decided once from the original operation, `plan`
chooses the poll operation and identifier from the initial result (missing
work/resource IDs stop before any repeat request), `Waiter::observe` decides
reached/again/timed-out including the pause, and deletion not-found success
plus poll-error reporting live on the waiter. `client::execute` only applies
the plan (endpoint routing, parameter binding) and renders outcomes.
Verified with the focused `waiter::` parity group and new unit tests.
