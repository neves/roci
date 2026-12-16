# 25: Expand differential fuzzing beyond GET

**What to build:** Exercise the seeded differential runner on one modeled JSON-body operation and turn a discrepancy into a permanent replay case.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Choose one bounded operation from the pinned inventory. Extend fixture selection and local request capture to its method, body, headers and signature inputs. Preserve GET seed behavior.
2. Vary optional fields, omitted values and response shapes deterministically. Bind both CLIs to loopback with temporary credentials and reject any non-fixture destination.

## Scope boundaries

Limit this first extension to one method family. No real service calls or automated promotion of unreviewed outputs.

## Acceptance criteria and verification

- [ ] Run a fixed seed twice and compare normalized requests and results. Confirm existing GET regression seeds still replay unchanged.
- [ ] Introduce a controlled serialization mismatch, reproduce it from the recorded seed, stage a reference-derived case and replay it without Python.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
