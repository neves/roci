# 08: Centralize waiter polling decisions

**What to build:** Give work-request, resource-state, and deletion waiters one place to choose what to poll, when to stop, and how to report the result while using the shared request client.

**Blocked by:** [01: Group waiter parity tests](01-group-waiter-parity-tests.md).

**Status:** ready-for-agent

- [ ] The waiter group verifies poll order, missing identifiers, initial-result handling, work-request errors, and timeout exit status.
- [ ] A delete is issued once. Polling preserves the existing interpretation of a missing resource and propagates other errors.
- [ ] The focused waiter group and full offline parity pass.
