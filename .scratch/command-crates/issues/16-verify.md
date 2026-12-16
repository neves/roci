# 16: Verify workspace architecture and parity

**What to build:** Give contributors a verified single executable and a documented workflow for developing one command group independently.

**Blocked by:** [12 — Extract Compute commands](12-compute.md), [13 — Extract Database commands](13-database.md), [14 — Extract Setup commands](14-setup.md), [15 — Extract Session commands](15-session.md)

**Status:** ready-for-agent

**Type:** Verification

## Acceptance criteria

- [ ] Inspect the Cargo dependency graph for unintended sibling dependencies, reverse dependencies and duplicate routes. Remove remaining migration adapters with no callers.
- [ ] Repeat the baseline across all extracted groups. Record which packages rebuild after each edit, clean and warm timings, release linking cost and remaining shared invalidations.
- [ ] Run locked workspace tests, full manifest replay, coverage gates and platform smoke checks. Confirm moved tests are discovered and the packaged executable works without extra service binaries.
- [ ] Document focused build and test commands, how to add a handler, and when to run full parity. Link results and remaining limitations from the feature map.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
