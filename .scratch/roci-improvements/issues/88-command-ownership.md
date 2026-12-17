# 88: Validate command ownership and module boundaries

**What to build:** Help contributors detect missing or conflicting owners for custom command paths before the CLI reaches production.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Architecture

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Trace executable registration, canonical alias resolution and the existing duplicate-handler guard. Expose a test-only view of actual registered routes and owners, reusing registration data rather than duplicating the inventory.
2. Cross-check migrated custom paths against their owning group and distinguish intentional generated fallback, aliases, error-only paths and legacy executable behavior. Show both owners on conflicts and the expected group for missing registrations.

## Scope boundaries

Limit enforcement to established ownership rules. Keep 81 responsible for the Cargo dependency graph and avoid requiring one module per generated command.

## Acceptance criteria and verification

- [x] Verify a Compute volume-attachment route, Object Storage transfer, generated IAM route and a supported alias select the intended behavior exactly once.
- [x] Use a test registry with duplicate, missing and wrong-group registrations. Require precise diagnostics without performing a network request.
- [x] Confirm an intentional generated fallback remains valid, startup behavior is unchanged and the full manifest replay still passes.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on top of e567792. The engine dispatch registry now records an owner label per registration (`Registry::register(path, owner, handler)`); a duplicate registration errors naming both owners and keeps the first. `Registry::registered()` exposes the actual registered routes and owners (sorted) reusing the registration data, and `Registry::validate_ownership(expected)` reports every problem precisely: missing registrations name the expected group, wrong-group registrations name expected and registered owners, conflicting duplicate expectations name both owners, and unexpected registrations name their owner; an intentional generated fallback is valid when expected with the `generated` label. The executable's selection was extracted into `owner_of`/`handler_for` in `src/main.rs`, used unchanged by startup registration (still one handler for the resolved leaf, same group order, generated fallback last) and by the ownership tests, so the tested registry is built the way startup builds it. Compute and Database now declare `COMMANDS` like Object Storage already did (Compute's `owns` is defined by its list; Database keeps its predicate and the test cross-checks it against every pinned leaf). That cross-check caught a real declaration gap: the Database predicate also claims `db patch-history get by-database` and `db patch-history list by-database` (both custom routes handled by the same preflight), so its declared list has five paths, matching actual runtime ownership; no behavior changed. Executable tests prove: no pinned leaf (9,397) is claimed by two groups; every migrated path is a pinned leaf claimed by exactly its declared group, is not error-only or legacy, and registers under that group; every Object Storage transfer leaf is declared; error-only (`cloud-bridge discovery asset-source create`) and legacy profile/setup paths stay outside dispatch and unclaimed; and `compute volume-attachment list` (roci-compute), `os object put` (roci-object-storage, transfer operation alias `os ns get`), generated `iam availability-domain list`, and an rc alias (`ls=iam.availability-domain.list`, entered spelling preserved) each select the intended owner and dispatch exactly once, with a duplicate re-registration under another group rejected naming both owners. `docs/architecture.md` documents the ownership validation, its distinction from the Cargo dependency graph (ticket 81's boundary checker), and that generated commands need no per-command module.

Verification (all offline in a loopback-only namespace via `scripts/offline.sh`, `PATH="$HOME/.cargo/bin:$PATH"`, `TMPDIR="$PWD/target/tmp"`, SoftHSM set): focused `cargo test --locked --profile fast -p roci-cli-engine dispatch:: -p roci-compute -p roci-database` and `--bin roci tests::` passed (51 bin tests including the 3 new ownership tests); unfiltered `roci-compute`/`roci-database`/`roci-object-storage`/`roci-cli-engine` package tests passed (64/7/5/50); `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets --profile fast -- -D warnings`, `python3 scripts/comment_quality.py --base-ref HEAD` (0 advisory findings), `python3 scripts/check_workspace_boundaries.py`, and `python3 scripts/check_doc_references.py` passed. Intentional-failure cases are asserted in the new tests (duplicate, missing, wrong-group, unexpected, conflicting expectations) with exact diagnostic strings and no handler execution or network request. Full manifest replay: `cargo test --locked --profile fast --test parity manifest_status -- --exact --nocapture` passed — 9,575 of 9,575 cases, 9,247 verified leaves, 2 error-only, 7 engine features, 0 untested. Coverage gate `bash scripts/coverage.sh` (whole workspace, `ROCI_REQUIRE_TESTS=1`) passed at 100.00% with 0 uncovered lines/functions/regions (20,939 lines, 1,805 functions, 17,719 regions), including a second instrumented manifest replay. Startup smoke: `target/fast/roci --version` prints `0.0.1`.

Limitations: validation is test-time; startup still registers only the resolved leaf (unchanged behavior and cost), so a future group claiming a path without declaring it in `COMMANDS` is caught by the full-leaf claim scan and declared-list cross-check in tests, not at runtime. The generated fallback is validated on a representative generated IAM route plus the default branch of `owner_of`, not by registering all 9,397 leaves. The legacy profile/setup path list is mirrored in the executable test (those branches return before dispatch and have no registration table to reuse). Enforcement is limited to established ownership rules; the Cargo dependency graph remains ticket 81's checker.
