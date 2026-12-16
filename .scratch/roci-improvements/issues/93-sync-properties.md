# 93: Property-test Object Storage sync safety

**What to build:** Show that Object Storage sync preserves local and remote data whenever deletion is disabled, the source listing is incomplete or a required transfer fails.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Generate small source and destination trees with include and exclude filters, prefixes, pagination, dry-run selection, deletion mode and injected failures. Use a separate expected set of eligible deletions and exercise both transfer directions.
2. Observe actual delete requests and filesystem changes through a loopback recorder and disposable directories. Include a late page error, failed worker and mixed successful and failed transfers. Compare planned dry-run output separately from actual mutations.

## Scope boundaries

Keep platform-specific symlink scenarios conditional and explicit. Preserve documented Roci safety differences. Assert suppression of extra deletions without assuming earlier successful copies are rolled back.

## Acceptance criteria and verification

- [ ] For every generated failed prerequisite, verify no extra destination item is removed. For dry runs, verify no remote mutation or local write occurs.
- [ ] Show successful runs with deletion enabled remove exactly the eligible extras. Verify filtered paths, selected source entries and applicable symlinks survive.
- [ ] Reproduce at least one minimized failure with a synthetic faulty predicate. Run existing transfer and bulk coverage tests and retain a deterministic regression example.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
