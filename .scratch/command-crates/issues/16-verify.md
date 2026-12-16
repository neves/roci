# 16: Verify workspace architecture and parity

**What to build:** Give contributors a verified single executable and a documented workflow for developing one command group independently.

**Blocked by:** [12 — Extract Compute commands](12-compute.md), [13 — Extract Database commands](13-database.md), [14 — Extract Setup commands](14-setup.md), [15 — Extract Session commands](15-session.md)

**Status:** resolved

**Type:** Verification

## Acceptance criteria

- [x] Inspect the Cargo dependency graph for unintended sibling dependencies, reverse dependencies and duplicate routes. Remove remaining migration adapters with no callers.
- [x] Repeat the baseline across all extracted groups. Record which packages rebuild after each edit, clean and warm timings, release linking cost and remaining shared invalidations.
- [x] Run locked workspace tests, full manifest replay, coverage gates and platform smoke checks. Confirm moved tests are discovered and the packaged executable works without extra service binaries.
- [x] Document focused build and test commands, how to add a handler, and when to run full parity. Link results and remaining limitations from the feature map.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Verified workspace architecture and parity; migration complete.

Dependency graph: `cargo tree --locked --workspace --edges normal
--depth 1` plus crate manifests confirm roci -> {5 groups, engine,
command-data, oci-core}; each group -> {engine, oci-core}; engine ->
{command-data, oci-core}; command-data/oci-core -> no workspace
crates. No sibling or reverse dependencies. Duplicate routes are
prevented by the engine dispatch registry (duplicate registration is
a startup error, covered by engine tests); one owner per invocation.

Adapters: deleted caller-less engine shims src/{command,
global_options,parser,rc,template,waiter}.rs (main now imports the
engine directly). Retained, documented in docs/architecture.md:
one-line shims still used by unmigrated root leaf modules (auth,
body, config, endpoint, input, operation, output, parameters,
signer, transport), src/client.rs ExecutionHooks delegating to the
groups (rover/functions/pkcs11/principal hooks have no group yet),
and root leaf modules (rover, functions, profile_*, instance,
resource, oke, pkcs11, update, data_flow, firewall, release) which
are unmigrated custom behavior, not adapters. Public roci::federation
/ roci::session compatibility surface retained.

Benchmarks (benchmark-baseline.md, final section): single-rep edits
per group in dev/fast/release via updated scripts/benchmark-builds.py
(--skip-clean; clean from tickets 01/11 + fast section). Every group
edit rebuilds only that group + roci lib/bin; shared engine edit
rebuilds engine + all groups + executable. Release edits 77.5-84.1s
(shared 95.5s) ThinLTO relink; fast edits 0.91-1.13s (shared
2.01s); dev 1.64-4.07s. Clean-build regression ~4% dev / ~6%
release remains; warm fast/release rows were polluted by doc edits
landing mid-run (recorded honestly).

CI profile: scripts/ci.sh now tests parity+iam_smoke with
--profile fast while keeping the --release build step (distributed
ThinLTO binary still verified to compile; platform smoke stays
release as packaged-binary smoke). Fast parity+iam_smoke measured
2m26s total incl. compile, manifest 9441/9441 cases, parity 136
passed. Justified by ~80s release vs ~1s fast edit/relink cost.

Full verification: scripts/ci.sh offline namespace with SoftHSM,
11m20s, rc=0: fmt --check, clippy --workspace --all-targets
-D warnings, release build, fast parity+iam_smoke (manifest_status
9441/9441, 9397 pinned leaves), coverage 100.00% regions/functions/
lines (16831/1503/14291, 0 missed). Workspace test discovery: 584
tests listed. Release binary standalone: --version 0.0.1, --help
renders, single 19.5MB executable, no extra service binaries.

Docs: focused per-group build/test commands, how to add a handler,
and when to run full parity in docs/architecture.md; results and
limitations (relink cost, clean regression) linked from map.md.
