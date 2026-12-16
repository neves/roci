# 72: Evaluate alternative release optimization profiles

**What to build:** Give maintainers an evidence-based decision about the distribution profile and the cost of ThinLTO.

**Blocked by:** [45 — Benchmark executable startup](45-startup.md), [49 — Track release executable size](49-binary-size.md), [52 — Automate existing compilation benchmarks](52-compilation.md)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Release engineering · P2

## Implementation approach

1. Build the current release profile and controlled alternatives from one revision in separate target directories. Distinguish local LTO from explicitly disabled LTO and hold unrelated flags constant.
2. Reuse the startup, artifact size and compilation benchmarks. Include clean and edited builds, executable size, startup latency and a representative command workload. Record variability and environment.

## Scope boundaries

Any proposed production profile change needs its own reviewed implementation.

## Acceptance criteria and verification

- [ ] Verify equivalent CLI behavior on all candidates using the same inputs. Report repeated measurements with the baseline and confidence limitations.
- [ ] Record the recommendation, trade-offs and rollback procedure. Show that normal release artifacts and settings were not overwritten during the experiment.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
