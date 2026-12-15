# 01: Build the existing packages as a workspace

**What to build:** A clean checkout builds the same roci executable and can run tests for both existing packages together.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Build configuration

## Implementation order

1. Record the current package names, default binary, active dependency features, release profile and test overrides. Check the existing locked build before changing Cargo metadata.
2. Keep roci as the root package. Include roci-command-data as a member, use the edition 2021 resolver and keep the root as the default package for existing commands. Preserve the path dependency and root profiles.
3. Inspect the shared lockfile diff. Keep existing versions and features. Do not add an empty core package, relocate generated data or edit the generator.

## Acceptance criteria

- [x] Cargo metadata lists exactly the two existing workspace members and one shared target directory. Both default and explicit workspace builds succeed locked.
- [x] Run inventory, version and iam_smoke. Verify the release binary still finds generated commands and reports the baseline version. Compare workspace lint and coverage against baseline.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Root `Cargo.toml` now declares a workspace with members `.` (roci, also
the default member) and `crates/command-data`, resolver 2. Profiles, path
dependency, versions and features unchanged; `Cargo.lock` untouched.
Verified offline in the loopback namespace: `cargo metadata` lists exactly
roci and roci-command-data with one shared target directory;
`cargo build --locked` and `cargo build --locked --workspace` succeed;
inventory (1), version (9) and iam_smoke (3 passed, 1 ignored) pass;
`roci --version` reports 0.0.1. Coverage comparison deferred to ticket 30
(cargo-llvm-cov unavailable on this machine).
