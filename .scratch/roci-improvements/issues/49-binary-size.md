# 49: Track release executable size

**What to build:** Report shipped executable size separately from compressed archive size for every supported release target.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Read each staged archive in isolated storage. Identify the expected platform executable, record its byte count and digest and measure the original archive separately.
2. Associate measurements with target triple, version, revision, stripping policy and release profile. Preserve per-target rows when aggregating matrix results.

## Scope boundaries

Do not rebuild or alter distributed artifacts during measurement.

## Acceptance criteria and verification

- [ ] Compare reported bytes against the extracted executable on a representative target and validate Windows naming and Linux architecture distinctions.
- [ ] Reject missing or ambiguous executables and incomplete archives. Report absent platform artifacts explicitly without manufacturing a zero value.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
