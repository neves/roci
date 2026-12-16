# 15: Extract Session commands

**What to build:** Run session login and credential persistence through a dedicated crate while preserving the CLI and existing library callers.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Exercise session authentication and subsequent use of the stored profile with loopback fixtures, disposable keys and a temporary home.
- [x] Check token expiry, refresh failures, cancellation, file permissions and failed writes. Preserve existing state on failure where required by the reference.
- [x] Keep existing library entry points usable and ensure platform smoke checks still execute the moved tests. Remove obsolete routing and verify a Session-only edit leaves Object Storage and the engine fresh.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

New unpublished `roci-session` crate (crates/session) owns browser login,
credential persistence (store) and reauthentication (renew), moved from
src/session.rs, src/session/ and src/renew.rs (deleted). Depends only on
roci-cli-engine, roci-oci-core and leaf crates. Existing library entry
points preserved: src/lib.rs re-exports the crate as `roci::session`, so
`roci::session::session_key`, `login::Login` etc. keep working for the
executable, instance acquisition and tests. Platform smoke updated in
check.yml to `cargo test -p roci-session --lib store::tests` so moved
store tests still execute. Setup bootstrap's login provider adapter in
main now completes through roci_session::renew; client renew hook
delegates to the crate. An unreachable LoginFailure::Other arm introduced
in ticket 14 was removed after coverage flagged it.
Verified before commit, offline: fmt clean; clippy workspace clean;
roci-session 11, roci-setup 24, roci bin 27 passed; renew 2,
setup_bootstrap 10, instance 7 passed. Full coverage after ticket 15:
100.00% regions/functions/lines, 0 missed (16,831/1,503/14,291),
SoftHSM present.
Freshness: comment edit in crates/session rebuilt only roci-session and
roci; engine and Object Storage stayed fresh (probe reverted).
