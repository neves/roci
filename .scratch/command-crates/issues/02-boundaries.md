# 02: Document crate boundaries

**What to build:** Give contributors a clear rule for placing new behavior and keeping unrelated command groups independently buildable.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Design

## Acceptance criteria

- [x] Trace a generated availability-domain list and a custom Object Storage upload from argument parsing to output. Identify which components own validation, requests and side effects.
- [x] Document an acyclic dependency graph for the executable, CLI engine, command groups, command data and OCI core. Explain how the engine can call group behavior without importing a service crate.
- [x] Describe how existing handlers coexist with migrated routes, how to prevent double dispatch and when to remove temporary adapters. Keep the existing generated data together.
- [x] Record the decision and vocabulary in the project’s architecture documentation. Include a way to check dependency direction with Cargo.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Decision and vocabulary recorded in
[docs/architecture.md](../../../docs/architecture.md), linked from the
README intro. It traces `iam availability-domain list` (parser::scan ->
command::resolve -> parameters::parse -> operation::generated from
roci-command-data -> global_options::resolve -> client::execute with
OCI core routing/signing, waiter/pagination, output::write_envelope)
and `os object put` (custom route, transfer_operation maps to `os ns
get`, client::execute branches on TransferKind::from_command,
object_storage::transfer resolves namespace, transfer::put/multipart
owns file reading and part scheduling), naming validation, request,
and side-effect owners for each.

Dependency graph: executable -> command groups -> CLI engine ->
{roci-command-data, roci-oci-core}; groups may also use OCI core
directly; only the executable depends on every group. The engine
never imports a group: group behavior reaches it through an
engine-defined handler trait/registration implemented by the group and
registered by the executable. Groups never import each other; command
data and OCI core import nothing from the workspace; generated
operations stay together in command data and remain engine-executed.
Coexistence: one owner per canonical path (group registration wins,
legacy route removed in the same change, duplicate registration is a
startup error), adapters are temporary and deleted when their final
caller moves. Direction check documented:
`cargo tree --locked --workspace --edges normal --depth 1` plus
`cargo metadata --locked --no-deps`.

Verification: all relative links in docs/architecture.md, README.md,
and benchmark-baseline.md resolve; `cargo tree` shows roci ->
{roci-command-data, roci-oci-core} with no workspace deps below them;
offline `cargo fmt --check` clean; inventory (1) and version (9)
tests pass. No behavior change (documentation only).
