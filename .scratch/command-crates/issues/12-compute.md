# 12: Extract Compute commands

**What to build:** Run custom Compute commands from a crate that can be tested without other command groups.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Move volume-attachment list registration and validation together. Preserve the generated operation it derives from and the instance lookup used to resolve a compartment.
- [x] Replay explicit compartment, instance lookup, missing input and failed lookup cases. Check request count and ordering, output and status.
- [x] Remove superseded Compute adapters. Run focused crate tests and verify a Compute-only edit leaves Object Storage and the engine fresh.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

New unpublished `roci-compute` crate (crates/compute) owns volume-attachment
list registration, validation, instance lookup and compartment carry-over,
moved unchanged from src/compute/ (deleted). It depends only on
roci-cli-engine, roci-oci-core and serde_json; the generated operation it
derives from is unchanged. Executable registers ComputeHandler via
roci_compute::owns, replacing the temporary CustomHandler; ExecutionHooks
instance-lookup delegates to the crate. Lockfile delta is edges only.
Verified before commit, offline loopback namespace: fmt --check clean;
clippy --workspace --all-targets -D warnings clean;
cargo test -p roci-compute 2 passed; roci lib 10 + bin 59 passed;
release parity replay `compute volume-attachment list` 5 cases PASS
(by-compartment, by-instance, all-pages, requires-scope, all-limit).
Freshness: comment edit in crates/compute rebuilt only roci-compute and
roci; engine and Object Storage stayed fresh (probe reverted).
