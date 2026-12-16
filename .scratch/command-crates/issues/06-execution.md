# 06: Extract request execution

**What to build:** Run a signed, paginated list command through the engine from resolved operation to rendered result.

**Blocked by:** [04 — Extract output and error handling](04-output.md), [05 — Extract operation resolution](05-operations.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Move the shared request path behind the engine interface and reuse existing OCI core signing and transport behavior. Keep service preflight and response decisions with callers.
- [x] Replay success, pagination with limits, retry, credential refresh and terminal failure. Check signed targets, headers, bodies, request order and final output.
- [x] Prove invalid input and signing failures stop before network activity. Run engine tests independently and compare a custom route using the same request path.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Moved shared request execution into roci-cli-engine: client execute
loop, client/attempt (signing, retry, credential refresh), waiter,
signer, transport, body serialization, download, request_id. Service
preflight/response decisions stay with callers via the narrow
`ExecutionHooks` trait (copy, database listing/patch, Compute instance
lookup, Rover node lookup, Functions cache, principal acquisition,
PKCS#11 open, session renew, Object Storage transfer); the executable
adapter in src/client.rs implements it and is retired hook-by-hook as
groups migrate (tickets 08-15). Identity type now defined in engine.
Verified offline before commit: fmt, workspace clippy --all-targets
-D warnings, engine 51 passed (attempt retry/refresh/terminal failure,
waiter), roci bin 105 + lib, transport 7, object_transfer 40,
instance 2, renew 6, and full release parity manifest_status PASS
(9397 pinned leaves).
