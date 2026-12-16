# 08: Extract Object Storage operations

**What to build:** Run Object Storage metadata, restore and copy behavior from an independently testable Object Storage crate.

**Blocked by:** [07 — Introduce command group dispatch](07-dispatch.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Register the migrated operations with the CLI. Keep existing transfer commands reachable while extracting shared Object Storage routing.
- [x] Check HEAD metadata and restore states with fixed times. Replay copy with explicit and inferred namespaces, destination defaults and encryption headers.
- [x] Verify failures preserve lookup order and avoid unintended writes. Run crate tests in isolation and confirm the executable still handles a generated non-storage command.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Created unpublished group crate `crates/object-storage` (package `roci-object-storage`, edition 2021) depending on `roci-cli-engine` + `roci-oci-core` (plus chrono/serde_json/ureq at root versions; no command-data, no `roci`/sibling groups), added to workspace members and as a root dependency (lockfile edges only). Moved copy preparation (`src/object_storage/copy.rs` -> `crates/object-storage/src/copy.rs`: destination defaults, source-before-destination namespace lookup/binding, encryption headers, body serialization, with its unit tests) and `head_metadata`/`restore_status` (+ fixed-time unit tests) into the crate, rewiring `crate::` paths to engine modules. `src/client.rs` ExecutionHooks now delegate copy/head/restore directly to `roci_object_storage`; transfer hooks/code stay in root `src/object_storage.rs` for tickets 09/10 (no re-export adapter retained). `main` registers an Object Storage handler for the migrated canonical leaves `os object copy`, `os object head`, `os object restore`, `os object restore-status` (via `roci_object_storage::owns`), executing through the existing `client::execute` path; all other leaves keep Generated/Custom owners, one owner per invocation, duplicate registration still an error. `docs/architecture.md` adapter notes updated. Behavior-preserving: signed requests, namespace lookup order, destination defaults, encryption headers, diagnostics, exit status unchanged.

Verification (offline, loopback namespace via `unshare -Urn` + `scripts/offline.sh`, `TMPDIR=$PWD/target/tmp`, `ROCI_TEST_SOFTHSM` set, tests green before commit): `cargo fmt --check` ok; `cargo clippy --locked --workspace --all-targets -- -D warnings` ok; `cargo test --locked -p roci-object-storage` 7 passed (+0 doc); `cargo test --locked --bin roci --lib` 10 lib + 99 bin passed; `cargo test --locked --test transport` 6 passed; parity replays `ROCI_PARITY_COMMAND=<cmd> cargo test --locked --release --test parity replay_command -- --ignored --exact --nocapture` PASS (nonzero cases) for `os object copy` (1), `os object head` (1), `os object restore` (1), `os object restore-status` (1), and generated non-storage `iam region list` (25 cases).
