# Roci improvements

[Ticket map](map.md) · [Tracker conventions](../../docs/agents/issue-tracker.md) · [Architecture](../../docs/architecture.md) · [Compatibility](../../docs/compatibility.md)

## Scope

The roadmap covers 100 independently reviewable changes across nine workstreams. It preserves one standalone Rust executable and the pinned Oracle OCI CLI 3.98.0 reference on Python 3.12 with SDK 2.194.0. A candidate reference stays separate until a reviewed upgrade is accepted. Mise is optional for contributors. Neither mise nor the Python reference is a runtime dependency of the distributed CLI.

| Workstream | Tickets | Expected outcome |
| --- | --- | --- |
| P0 · Developer experience | 01–12 | Repeatable builds and isolated tests with direct Cargo alternatives. |
| P0 · Compatibility reporting and gap reduction | 13–25 | Auditable command support and focused fixes for recorded gaps. |
| P1 · CI performance and reliability | 26–34 | Measured CI improvements that retain existing checks. |
| P1 · Automated Oracle OCI CLI upgrades | 35–44 | Staged, reviewable upstream version comparisons. |
| P1 · Performance regression testing | 45–54 | Reproducible samples and evidence-based regression warnings. |
| P1 · Security and supply chain | 55–63 | Reviewed dependency policies and verifiable release metadata. |
| P2 · Release engineering | 64–73 | Evidence for packaged binaries, reproducibility and recovery. |
| P2 · User-facing improvements | 74–80 | Optional local extensions that preserve upstream behavior. |
| P0–P2 · Agent engineering and code quality | 81–100 | Executable architecture and fixture checks, property tests, bounded verification experiments and a unified verification command. |

## Working agreement

- Work from the [map](map.md) in number order among eligible tickets. A ready-for-agent status describes the specification. The Blocked by field determines eligibility. Use the [tracker conventions](../../docs/agents/issue-tracker.md) to claim work and record ownership. Keep discussion under Comments.
- Each ticket owns its stated outcome and verification. Reuse existing crates, fixtures, scripts and distribution mechanisms. Keep shared execution in the engine, service behavior with the owning group and the executable responsible for composition. Preserve the documented dependency graph.
- Start by reproducing the issue or capturing a baseline. For experiments, a well-supported decision to retain the current behavior can satisfy the ticket. Include the evidence and explain the decision.
- Ticket 19 produces a separate reviewed backlog. Do not renumber these tickets or automatically create one ticket per unverified leaf. Avoid duplicating the concrete compatibility work in 20–23.
- Ticket 54 starts with the history in 53. Integrate available metrics without waiting on unrelated families. Ticket 80 covers CLI extensions and does not gate other workstreams.
- Tickets 81–100 distinguish required checks from advisory findings and opt-in experiments. Use a known-good case and a deliberately broken case to verify new checks. Ticket 90 establishes a reproducible testing pattern for 91–94. Record the limits of any model or proof in 96–97. Ticket 100 composes required checks without making experimental tools mandatory.

## Verification

Use the [development instructions](../../README.md#development) and [compatibility guide](../../docs/compatibility.md). Choose verification appropriate to the change and record the exact commands used.

### Runtime and parity

1. Use the pinned reference and recorded cases. Capture new expectations independently of Roci. Include at least one successful and one failing case where the reference supports both.
2. Use temporary homes and credentials, local fixture endpoints and the existing offline wrapper inside a loopback-only Linux network namespace. Fetch dependencies before isolation. Never send fixture operations to a real account. On other platforms document equivalent safeguards and limitations.
3. Run focused package tests and an exact command or manifest-key replay. Check exit status, stdout, stderr, signed requests, files, validation order and side effects. Include cancellation and intermediate failures where relevant.
4. Run the full manifest_status replay for changes to shared execution, command data, dispatch or output. Check actual case IDs and classifications. A missing entry, a skipped test and an error-only case are distinct from a verified success.
5. Preserve workspace formatting, linting and the full CI gates, including zero missed Rust lines, functions and regions. Ensure SoftHSM is available for token tests. Report any skipped or unavailable checks explicitly.

### Tooling, workflows and measurements

- Exercise a positive case and an intentional failure in a disposable environment. Check exit propagation, artifact validity, isolation and unchanged user state. For documentation, verify links, examples and actual task discovery.
- Compare timings on matching revisions or equivalent workloads with explicit toolchain, host, profile, cache state and sample count. Keep raw observations and report spread. Distinguish queue delay, wall time, runner consumption and compilation. Record uncertain results honestly.
- Use nonpublishing rehearsals for packaging and upgrade tests. Use authorized disposable refs for remote experiments. Keep logs, fixtures and reports free of credentials. Do not automatically accept new goldens, policy exceptions or upstream versions.

## Completion evidence

Append an Answer section to the ticket with the implementation or experiment, tested revision, commands, outcomes, fixture or artifact references, before-and-after measurements where applicable, compatibility impact and remaining limitations. Record blocked verification and leave incomplete criteria open. When all criteria are met, mark the ticket resolved and link its Answer from the map.
