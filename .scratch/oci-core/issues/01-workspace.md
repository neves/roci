# 01: Build the existing packages as a workspace

**What to build:** A clean checkout builds the same roci executable and can run tests for both existing packages together.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Build configuration

## Implementation order

1. Record the current package names, default binary, active dependency features, release profile and test overrides. Check the existing locked build before changing Cargo metadata.
2. Keep roci as the root package. Include roci-command-data as a member, use the edition 2021 resolver and keep the root as the default package for existing commands. Preserve the path dependency and root profiles.
3. Inspect the shared lockfile diff. Keep existing versions and features. Do not add an empty core package, relocate generated data or edit the generator.

## Acceptance criteria

- [ ] Cargo metadata lists exactly the two existing workspace members and one shared target directory. Both default and explicit workspace builds succeed locked.
- [ ] Run inventory, version and iam_smoke. Verify the release binary still finds generated commands and reports the baseline version. Compare workspace lint and coverage against baseline.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
