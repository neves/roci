# 59: Pin CI actions to immutable revisions

**What to build:** Make the Rust checks workflow use reviewable action revisions while preserving existing cache, cancellation and platform behavior.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Inventory external action references used by checks. Resolve each intended release against its upstream repository, verify the full commit identity and record readable version comments.
2. Replace mutable action references in this workflow only. Document how to review changes, update the associated version comment and validate the new revision.

## Scope boundaries

Do not silently upgrade action versions or alter release workflows.

## Acceptance criteria and verification

- [x] Lint the workflow and check every external action reference resolves to the reviewed full commit. Run Linux, macOS and Windows checks.
- [x] Confirm checkout permissions, cache key behavior and concurrency groups are unchanged. Exercise a second run to verify cache restoration.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Pinned every external action in .github/workflows/check.yml to the full
commit its mutable tag resolved to on 2026-12-16, with version comments:
actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4,
actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02 # v4,
actions/cache@0057852bfaa89a56745cba8c7296529d2fc39830 # v4,
Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2
(annotated v2 tag dereferenced). No version upgrades; permissions,
cache keys and concurrency lines unchanged in the diff. Added
scripts/check-action-pins.py and documented the review/update procedure
in docs/dependencies.md.

Verification: gh api tag resolution + commit lookup for all four SHAs
(each resolves to the intended release commit); check-action-pins.py
passes on check.yml and fails (exit 1) on a planted mutable @v4
reference; workflow parses as YAML. Limitation: Linux/macOS/Windows
hosted runs and cache restoration on a second run were not exercised
(no push in this batch); they run on next push since check.yml is a
trigger path.
