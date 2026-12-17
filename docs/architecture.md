# Architecture and crate boundaries

Roci ships as one standalone executable. Internally it is a Cargo
workspace so a contributor can build and test one command group without
recompiling unrelated groups. This document records the dependency
rules for that split; the migration plan and its tickets live under
`.scratch/command-crates/`.

## Vocabulary

- **Executable** — the `roci` binary crate (root package). It owns
  `main`, process exit codes, and composition: which command groups are
  linked in. It contains no command behavior of its own once a group
  has migrated.
- **CLI engine** — shared invocation machinery used by every command:
  argument scanning and parsing, rc-file handling, command resolution
  and aliases, global options, operation resolution, request execution
  (signing, retries, waiters, pagination), and output/error rendering.
  This is `crates/cli-engine` (package `roci-cli-engine`): parser,
  command resolution, parameters, rc, global options, operation
  resolution, client execution, waiter, output, and dispatch.
- **Command group** — a crate owning the custom behavior of one service
  area (Object Storage first, then Compute, Database, Setup, Session).
  A group validates its own inputs, prepares requests, performs its
  side effects (file reads/writes, prompts), and renders its results
  through engine services.
- **Command data** — `roci-command-data` (`crates/command-data`): the
  generated operation records, command paths, help, parameters, and
  templates, embedded at build time. Generated operations stay together
  here; they are never split per service.
- **OCI core** — `roci-oci-core` (`crates/oci-core`): reusable OCI
  behavior with no CLI policy — federation identity, region catalog and
  routing, URL targets/origins, signing, RSA key decoding, token
  handling, session keys, login validation, HTTP/TLS/proxy construction.
- **Adapter** — a temporary forwarding layer that lets a migrated route
  and an existing handler coexist during migration. An adapter is
  retired when its final caller moves (see below).

## Dependency graph

Dependencies point one way only; the graph is acyclic:

```
roci (executable)
  -> command groups (object-storage, compute, database, setup, session)
       -> CLI engine
            -> roci-command-data
            -> roci-oci-core
       -> roci-oci-core        (direct use allowed)
  -> CLI engine                 (composition and generated commands)
```

Rules:

1. The engine never imports a command group. Group behavior reaches
   the engine only through a handler trait (or registration table)
   defined by the engine and implemented by the group; the executable
   registers each group's handlers at startup. This inversion is what
   keeps the engine buildable and testable without any service crate.
2. Command groups never import each other. Shared needs move down into
   the engine or OCI core, never sideways.
3. `roci-command-data` and `roci-oci-core` import nothing from the
   workspace. Generated data stays in command data even when only one
   group consumes a record.
4. Only the executable depends on every group. Adding a group means
   adding one dependency and one registration call there.

Check the direction with the boundary checker (also run by
`scripts/ci.sh`), which reads the locked Cargo metadata graph,
resolves renamed dependencies, checks direct normal/build edges
only, exempts dev dependencies, and fails on unclassified new
workspace members:

```sh
mise run boundaries
# or without mise:
python3 scripts/check_workspace_boundaries.py
cargo tree --locked --workspace --edges normal --depth 1
```

No workspace crate may appear as a dependency of the engine, command
data, or OCI core, and no group may list another group.

## How a command runs today

### Generated: `iam availability-domain list`

1. `parser::scan` (`crates/cli-engine/src/parser.rs`) splits global flags from the
   command words; `rc::RcFile::load` reads the rc file.
2. `command::resolve` (`crates/cli-engine/src/command.rs`) applies rc aliases and finds
   the canonical leaf `iam availability-domain list`.
3. `parameters::parse` (`crates/cli-engine/src/parameters.rs`) validates leaf arguments
   against the generated parameter table from command data
   (`--compartment-id` is required here).
4. `operation::registry` + `operation::generated`
   (`crates/cli-engine/src/operation.rs`) decode the generated record from
   `roci-command-data`: `GET /20160918/availabilityDomains`,
   `compartmentId` query, paginated array response.
5. `global_options::resolve` (`crates/cli-engine/src/global_options.rs`) merges flags,
   rc defaults, and environment, and selects authentication.
6. `client::execute` (`crates/cli-engine/src/client.rs`) loads credentials, resolves the
   identity endpoint through OCI core routing, signs via OCI core
   signing, sends through `client::attempt::Sender` (retries, waiter
   and pagination handling in `crates/cli-engine/src/waiter.rs` / the client loop), and
   renders the envelope through `output::write_envelope`
   (`crates/cli-engine/src/output.rs`). `main` maps the result to an exit code.

Ownership: validation is parameters + global options; the request is
the generated record executed by the client; the only side effect is
stdout/stderr and the exit status. No service-specific code runs, so
generated commands need no command group — the engine executes them
directly from command data.

### Custom: `os object put`

1. Steps 1–3 as above; the leaf is `os object put`, a custom route
   (`data/custom-routes.txt`, callback in `data/operations.json`).
2. `roci_object_storage::transfer::transfer_operation` maps the leaf to the
   `os ns get` operation record so namespace resolution and credential
   loading reuse the shared path; `main` applies Object Storage
   specific validation before execution.
3. `client::execute` builds the signer/agent, then branches on
   `TransferKind::from_command` (`crates/object-storage`) and hands a
   `TransferClient` to `roci_object_storage::transfer::transfer`.
4. `transfer` resolves the namespace (a signed `GET /n` when not
   supplied), then `transfer::upload::put`
   (`crates/object-storage/src/transfer/`, multipart in
   `transfer/multipart.rs` with pure part planning in
   `transfer/plan.rs`, bulk/sync in `transfer/bulk*`) reads the
   file or stdin,
   chooses single-part vs multipart, uploads parts with checksums and
   retries, and renders the result through `output` formatting.

Ownership: argument validation is shared, but file reading, multipart
decisions, part scheduling, and resume state are Object Storage side
effects — exactly what lives in the Object Storage group crate. The
group receives engine services (signed sender, output format, global
options) through the handler interface instead of reaching into
engine client internals.

## Coexistence rules

- **One owner per invocation.** Dispatch resolves a canonical command
  path to exactly one handler: a migrated group's registration wins
  for its paths, and the legacy route for the same path is removed in
  the same change. A path must never be reachable through both the
  group dispatch table and the legacy `main`/`client` branching;
  registration is the single source of truth, and a duplicate
  registration is a startup error, not a silent override.
- **Generated commands do not move.** They stay engine-executed from
  command data; only custom behavior lives in groups.
- **Ownership is validated, not assumed.** Each migrated group
  declares its canonical paths (`COMMANDS` in the group crate) and an
  `owns` predicate; the executable's `owner_of` selection registers
  the resolved leaf in the engine dispatch registry with the owning
  group's label, or the `generated` label for the intentional
  generated-command fallback. Registering a second owner for a path
  is an error naming both owners. Tests build the registry the same
  way startup does and cross-check the actual registered routes and
  owners against the declared group commands
  (`Registry::validate_ownership`): a missing registration names the
  expected group, a wrong-group registration names both owners, and
  no pinned leaf may be claimed by two groups. Error-only callbacks
  and legacy executable paths (profile/setup branches handled before
  dispatch) stay outside the registry, and aliases resolve to the
  canonical path before registration, so an alias selects the same
  single owner as the canonical spelling. This validates command
  ownership only; the Cargo dependency graph is checked separately
  by the boundary checker above, and generated commands need no
  per-command module.
- **Adapters are temporary.** Where a group still needs a legacy
  helper (or the engine still calls a not-yet-migrated handler), a
  narrow adapter forwards across the boundary. Each adapter names the
  ticket that removes it and is deleted when its final caller moves —
  not kept as a permanent compatibility layer. Public imports that
  predate the migration (`roci::federation`, `roci::session`) are the
  exception: they are compatibility surface, not adapters.
- **Behavior is pinned.** Every migration step preserves exit status,
  stdout, stderr, signed requests, validation order, and side effects,
  verified against the recorded OCI CLI 3.98.0 cases (see
  [compatibility](compatibility.md)).

## Placing new behavior

- Reusable OCI protocol behavior with no CLI policy → OCI core.
- Generated operation data → command data (via the generator, never
  hand-edited records).
- Invocation machinery every command shares → CLI engine.
- One service's validation, preparation, or side effects → that
  service's command group.
- Composition and exit codes only → executable.

## Engine adapters and their removal

The CLI engine (`crates/cli-engine`, package `roci-cli-engine`) owns
resolution, parsing, output, operation resolution, request execution,
and dispatch. The executable keeps narrow adapters for not-yet-migrated behavior,
each retired when its final caller moves:

- One-line re-export shims in `src/` for engine modules still used by
  unmigrated root leaf modules (`auth`, `body`, `config`, `endpoint`,
  `input`, `operation`, `output`, `parameters`, `signer`, `transport`);
  the `command`, `global_options`, `parser`, `rc`, `template`, and
  `waiter` shims were deleted in ticket 16 once `main` imported the
  engine directly. Remaining shims go when their root callers migrate
  or import the engine.
- `crates/object-storage` (package `roci-object-storage`) owns Object
  Storage copy preparation, HEAD metadata, restore/restore-status
  behavior (ticket 08), uploads/multipart with the transfer client
  and namespace resolution (ticket 09), and bulk upload/download,
  bulk deletion/version deletion and sync (ticket 10), registered in
  `main` for `os object copy`, `os object head`, `os object put`,
  `os object restore`, `os object restore-status`,
  `os object resume-put`, `os object bulk-delete`,
  `os object bulk-delete-versions`, `os object bulk-upload`,
  `os object bulk-download`, and `os object sync`. The executable's
  Object Storage adapter (`src/object_storage.rs` and
  `src/object_storage/`) is deleted; transfer dispatch is unified in
  the crate.
- `src/client.rs` implements the engine's `ExecutionHooks` for service
  preflight/response decisions (Object Storage copy/head/restore and
  transfer via `roci-object-storage`, Database
  listing/patch, Compute instance lookup, Rover node lookup, Functions
  cache, principal acquisition, PKCS#11, session renew); each hook
  moves to its group as that group migrates, and the file is deleted
  with the last hook.
- The generated/custom handlers registered in `main` dispatch through
  the engine registry; a group's registration replaces the legacy
  handler for its paths in the same change that migrates the group,
  and duplicate registration remains a startup error.

## Build profiles

`[profile.fast]` (inherits `release`, `lto = false`,
`incremental = true`) is the development and CI-testing profile:
`cargo build --profile fast` / `cargo test --profile fast` skip the
ThinLTO relink that dominates release edit cycles (~87s measured for
an Object Storage edit vs ~3.8s with `fast`; see
`.scratch/command-crates/benchmark-baseline.md`). Distributed
binaries keep ThinLTO under `--release` until benchmarks establish
whether it is worthwhile.

## Developing one command group

Build and test a group without the executable or sibling groups
(use `--profile fast` for optimized cycles without ThinLTO relink):

```sh
cargo test -p roci-object-storage
cargo test -p roci-compute
cargo test -p roci-database
cargo test -p roci-setup
cargo test -p roci-session
cargo test -p roci-cli-engine
cargo build --profile fast && cargo test --profile fast
```

To add a handler: implement the engine `Handler` trait in the group
crate (validation, preparation, and side effects stay in the group;
signing, execution, and rendering go through engine services),
register it for its canonical path in the executable's composition in
`main` (duplicate registration is a startup error — one owner per
invocation), and remove any legacy route for the same path in the
same change. Generated commands need no handler; the engine executes
them from command data.

Run focused group tests for group-only changes (`mise run group <suffix>`).
Run the full parity replay (`mise run parity`) whenever shared
execution, command data, dispatch, or output changes, one command with
`mise run parity-command '<command>'`, and the full CI (`mise run ci`)
before merging. `mise run doctor` diagnoses missing local prerequisites;
`mise run fetch` prepares dependencies for offline work. Every task has
a direct Cargo/script equivalent in the README Development section.
