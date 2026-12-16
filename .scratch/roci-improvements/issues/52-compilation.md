# 52: Automate existing compilation benchmarks

**What to build:** Make the existing clean, warm and single-edit compilation measurements repeatable across development, fast and release profiles.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Extend the current JSON-producing benchmark rather than replacing it. Record compiler, machine, jobs, wrapper state, Cargo freshness and target directories for each profile.
2. Run controlled edits to a group and shared engine in disposable source copies. Preserve the developer’s sources and caches on interruption. Explain that final binary timing includes linking.

## Scope boundaries

Do not change release optimization or report Cargo freshness as a compiler-cache hit.

## Acceptance criteria and verification

- [ ] Compare a clean build, unchanged rebuild and independent group edits. Verify which targets actually rebuilt and report medians and spread by profile.
- [ ] Simulate failure during an edit and start with unrelated local changes. Check original file digests and existing build artifacts are untouched.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
