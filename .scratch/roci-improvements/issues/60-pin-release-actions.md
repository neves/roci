# 60: Pin release and installation actions

**What to build:** Make release preparation, provenance and installation workflows depend on reviewed action commits.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Inventory third-party actions in publishing and install checks, including nested reusable workflows. Distinguish local workflow paths and action references before updating them.
2. Resolve intended upstream releases to immutable commits, retain readable annotations and review permissions for each existing job without changing its purpose.

## Scope boundaries

Do not perform a real release or change distribution credentials.

## Acceptance criteria and verification

- [ ] Lint both workflows and verify all external action references. Run a nonpublishing rehearsal and account for expected archives and staged manifests.
- [ ] Confirm local workflow calls remain valid, publishing conditions are unchanged and the rehearsal cannot publish packages or tags. Record unexercised privileged steps.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
