# 14: Extract Setup commands

**What to build:** Run profile configuration, key setup, bootstrap and autocomplete through an independently testable Setup crate.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Exercise interactive and noninteractive configuration with temporary homes. Check prompt order, cancellation, overwrite behavior and permissions.
- [x] Verify key staging, locking, publication and rollback on failure. Use loopback fixtures for bootstrap and verify completion output without modifying a real shell profile.
- [x] Remove superseded Setup adapters. Run setup and bootstrap suites and confirm a Setup-only edit leaves Object Storage and the engine fresh.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

New unpublished `roci-setup` crate (crates/setup) owns profile
configuration, key setup (staging/locking/publication/rollback),
bootstrap and autocomplete, moved from src/setup.rs + src/setup/
(deleted). Depends only on roci-cli-engine, roci-oci-core and leaf
crates. Browser login is injected by the executable through
bootstrap::LoginProvider/PendingLogin (two-phase, preserving validation
order: login start, transport build, login completion); setup never
imports the Session group. Shared helpers moved down to the engine:
profile_list parsing, env_guard test serialization, input
confirm_prompt/prompt_region, config::valid_profile; session.rs/store
delegate to them, preserving public API. Unused engine shims
(index/service_error/request_id) and client re-exports removed.
Verified before commit, offline: fmt clean; clippy workspace clean;
roci-cli-engine 55, roci-setup 24, roci lib 10 + bin 28 passed;
setup 58, setup_bootstrap 10, renew 2 passed (temp homes, loopback
bootstrap, no real shell profile touched).
Freshness: comment edit in crates/setup rebuilt only roci-setup and
roci; engine and Object Storage stayed fresh (probe reverted).
