# Roci improvements

[Scope, verification and completion rules](spec.md)

The tickets below follow the approved dependency order. Ticket files carry the current status. Claim an open ticket only after its blockers are resolved. Priorities indicate suggested order and do not add dependencies. Replace the dash in the Answer column with a link to the completed ticket’s Answer section.

**Initially unblocked (53)** — [01](issues/01-mise-toolchain.md), [13](issues/13-parity-json.md), [20](issues/20-compute-vnics.md), [21](issues/21-rover-image-validation.md), [23](issues/23-bucket-empty.md), [24](issues/24-invalid-inputs.md), [25](issues/25-body-fuzzing.md), [26](issues/26-ci-baseline.md), [32](issues/32-cargo-timings.md), [34](issues/34-ci-cancellation.md), [35](issues/35-reference-pins.md), [45](issues/45-startup.md), [46](issues/46-command-resolution.md), [47](issues/47-signed-request.md), [48](issues/48-peak-memory.md), [49](issues/49-binary-size.md), [50](issues/50-upload-throughput.md), [51](issues/51-download-throughput.md), [52](issues/52-compilation.md), [55](issues/55-advisories.md), [56](issues/56-licenses.md), [57](issues/57-dependency-sources.md), [59](issues/59-pin-check-actions.md), [60](issues/60-pin-release-actions.md), [61](issues/61-sbom.md), [63](issues/63-secret-diagnostics.md), [64](issues/64-linux-install.md), [65](issues/65-macos-install.md), [66](issues/66-windows-install.md), [67](issues/67-arm-musl.md), [68](issues/68-portable-parity.md), [69](issues/69-release-notes.md), [70](issues/70-reproducibility.md), [73](issues/73-update-recovery.md), [74](issues/74-doctor.md), [76](issues/76-completion.md), [78](issues/78-offline-search.md), [79](issues/79-update-diagnostics.md), [81](issues/81-workspace-boundaries.md), [82](issues/82-agent-doc-references.md), [83](issues/83-required-tests.md), [84](issues/84-golden-integrity.md), [85](issues/85-generated-pairs.md), [86](issues/86-test-weakening.md), [87](issues/87-comment-quality.md), [88](issues/88-command-ownership.md), [89](issues/89-retry-policy.md), [90](issues/90-property-harness.md), [95](issues/95-update-transitions.md), [96](issues/96-kani-pilot.md), [97](issues/97-sync-tla.md), [98](issues/98-agent-evaluations.md), [99](issues/99-agent-rule-conflicts.md).

## Developer experience (P0)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [01 — Introduce mise toolchain configuration](issues/01-mise-toolchain.md) | Tooling | None | — [Answer](issues/01-mise-toolchain.md#answer) |
| [02 — Add fast development builds](issues/02-fast-build.md) | Tooling | 01 | — [Answer](issues/02-fast-build.md#answer) |
| [03 — Add release builds](issues/03-release-build.md) | Tooling | 01 | — [Answer](issues/03-release-build.md#answer) |
| [04 — Add workspace testing](issues/04-workspace-tests.md) | Tooling | 01 | — [Answer](issues/04-workspace-tests.md#answer) |
| [05 — Add focused command-group testing](issues/05-group-tests.md) | Tooling | 01 | — [Answer](issues/05-group-tests.md#answer) |
| [06 — Add formatting and lint tasks](issues/06-lint.md) | Tooling | 01 | — [Answer](issues/06-lint.md#answer) |
| [07 — Add offline dependency preparation](issues/07-fetch.md) | Tooling | 01 | — [Answer](issues/07-fetch.md#answer) |
| [08 — Add full offline parity task](issues/08-offline-parity.md) | Tooling | 01 | — [Answer](issues/08-offline-parity.md#answer) |
| [09 — Add focused offline parity task](issues/09-focused-parity.md) | Tooling | 08 | — [Answer](issues/09-focused-parity.md#answer) |
| [10 — Add full local CI task](issues/10-local-ci.md) | Tooling | 01 | — [Answer](issues/10-local-ci.md#answer) |
| [11 — Add developer environment diagnostics](issues/11-developer-doctor.md) | Tooling | 01 | — [Answer](issues/11-developer-doctor.md#answer) |
| [12 — Refresh developer and agent documentation](issues/12-contributor-docs.md) | Documentation | 02, 03, 04, 05, 06, 07, 08, 09, 10, 11 | — [Answer](issues/12-contributor-docs.md#answer) |

## Compatibility reporting and gap reduction (P0)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [13 — Export machine-readable parity results](issues/13-parity-json.md) | Reporting | None | — [Answer](issues/13-parity-json.md#answer) |
| [14 — Generate service-level compatibility summaries](issues/14-service-summary.md) | Reporting | 13 | — [Answer](issues/14-service-summary.md#answer) |
| [15 — Generate a compatibility Markdown report](issues/15-compatibility-markdown.md) | Reporting | 14 | — [Answer](issues/15-compatibility-markdown.md#answer) |
| [16 — Publish compatibility reports in CI](issues/16-ci-compatibility.md) | CI | 15 | — [Answer](issues/16-ci-compatibility.md#answer) |
| [17 — Detect compatibility regressions](issues/17-parity-regressions.md) | CI | 13 | — [Answer](issues/17-parity-regressions.md#answer) |
| [18 — Generate the unsupported-command backlog](issues/18-gap-inventory.md) | Reporting | 13 | — [Answer](issues/18-gap-inventory.md#answer) |
| [19 — Generate individual compatibility tickets](issues/19-gap-tickets.md) | Tooling | 18 | — [Answer](issues/19-gap-tickets.md#answer) |
| [20 — Implement Compute list-vnics](issues/20-compute-vnics.md) | Compatibility | None | — [Answer](issues/20-compute-vnics.md#answer) |
| [21 — Implement Rover IMAGE workload validation](issues/21-rover-image-validation.md) | Compatibility | None | — [Answer](issues/21-rover-image-validation.md#answer) |
| [22 — Implement Rover IMAGE workload execution](issues/22-rover-image-execution.md) | Compatibility | 21 | — [Answer](issues/22-rover-image-execution.md#answer) |
| [23 — Implement Object Storage bucket-empty behavior](issues/23-bucket-empty.md) | Compatibility | None | — [Answer](issues/23-bucket-empty.md#answer) |
| [24 — Expand unsupported-input parity testing](issues/24-invalid-inputs.md) | Compatibility | None | — [Answer](issues/24-invalid-inputs.md#answer) |
| [25 — Expand differential fuzzing beyond GET](issues/25-body-fuzzing.md) | Testing | None | — [Answer](issues/25-body-fuzzing.md#answer) |

## CI performance and reliability (P1)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [26 — Establish CI timing baselines](issues/26-ci-baseline.md) | Benchmark | None | — [Answer](issues/26-ci-baseline.md#answer) |
| [27 — Measure dependency-cache effectiveness](issues/27-cache-effectiveness.md) | Benchmark | 26 | — [Answer](issues/27-cache-effectiveness.md#answer) |
| [28 — Optimize coverage tooling installation](issues/28-coverage-install.md) | CI | 26 | — [Answer](issues/28-coverage-install.md#answer) |
| [29 — Separate formatting checks](issues/29-format-job.md) | CI | 26 | — [Answer](issues/29-format-job.md#answer) |
| [30 — Evaluate independent Clippy execution](issues/30-clippy-job.md) | Benchmark | 26 | — [Answer](issues/30-clippy-job.md#answer) |
| [31 — Eliminate redundant parity execution](issues/31-parity-duplication.md) | CI | 26 | — [Answer](issues/31-parity-duplication.md#answer) |
| [32 — Publish Cargo build timing artifacts](issues/32-cargo-timings.md) | CI | None | — [Answer](issues/32-cargo-timings.md#answer) |
| [33 — Optimize platform smoke checks](issues/33-platform-smoke.md) | CI | 26 | — [Answer](issues/33-platform-smoke.md#answer) |
| [34 — Verify automatic CI cancellation](issues/34-ci-cancellation.md) | Verification | None | — [Answer](issues/34-ci-cancellation.md#answer) |
| [101 — Benchmark coverage test workers](issues/101-coverage-workers.md) | Benchmark | None | — [Answer](issues/101-coverage-workers.md#answer) |
| [102 — Reserve ThinLTO for release CI](issues/102-release-only-thinlto.md) | CI | None | — [Answer](issues/102-release-only-thinlto.md#answer) |
| [103 — Run coverage and parity alongside Linux checks](issues/103-split-coverage-parity.md) | CI | None | — [Answer](issues/103-split-coverage-parity.md#answer) |

## Automated Oracle OCI CLI upgrades (P1)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [35 — Centralize reference version pins](issues/35-reference-pins.md) | Tooling | None | — [Answer](issues/35-reference-pins.md#answer) |
| [36 — Automate pinned reference installation](issues/36-reference-install.md) | Tooling | 01, 35 | — [Answer](issues/36-reference-install.md#answer) |
| [37 — Detect available upstream versions](issues/37-upstream-detection.md) | Tooling | 35 | — [Answer](issues/37-upstream-detection.md#answer) |
| [38 — Schedule upstream release detection](issues/38-upstream-schedule.md) | CI | 37 | — [Answer](issues/38-upstream-schedule.md#answer) |
| [39 — Build isolated candidate reference environments](issues/39-candidate-environment.md) | Tooling | 36 | — [Answer](issues/39-candidate-environment.md#answer) |
| [40 — Compare command inventories](issues/40-inventory-diff.md) | Reporting | 39 | — [Answer](issues/40-inventory-diff.md#answer) |
| [41 — Compare option and parameter behavior](issues/41-option-diff.md) | Reporting | 39 | — [Answer](issues/41-option-diff.md#answer) |
| [42 — Stage candidate operation and fixture regeneration](issues/42-candidate-generation.md) | Tooling | 40, 41 | — [Answer](issues/42-candidate-generation.md#answer) |
| [43 — Produce differential upgrade reports](issues/43-upgrade-report.md) | Reporting | 42 | — [Answer](issues/43-upgrade-report.md#answer) |
| [44 — Automate reviewable upgrade proposals](issues/44-upgrade-proposal.md) | CI | 38, 43 | — [Answer](issues/44-upgrade-proposal.md#answer) |

## Performance regression testing (P1)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [45 — Benchmark executable startup](issues/45-startup.md) | Benchmark | None | — [Answer](issues/45-startup.md#answer) |
| [46 — Benchmark command resolution](issues/46-command-resolution.md) | Benchmark | None | — [Answer](issues/46-command-resolution.md#answer) |
| [47 — Benchmark signed request execution](issues/47-signed-request.md) | Benchmark | None | — [Answer](issues/47-signed-request.md#answer) |
| [48 — Measure peak memory consumption](issues/48-peak-memory.md) | Benchmark | None | — [Answer](issues/48-peak-memory.md#answer) |
| [49 — Track release executable size](issues/49-binary-size.md) | Benchmark | None | — [Answer](issues/49-binary-size.md#answer) |
| [50 — Benchmark Object Storage uploads](issues/50-upload-throughput.md) | Benchmark | None | — [Answer](issues/50-upload-throughput.md#answer) |
| [51 — Benchmark Object Storage downloads](issues/51-download-throughput.md) | Benchmark | None | — [Answer](issues/51-download-throughput.md#answer) |
| [52 — Automate existing compilation benchmarks](issues/52-compilation.md) | Benchmark | None | — [Answer](issues/52-compilation.md#answer) |
| [53 — Store historical performance results](issues/53-performance-history.md) | Reporting | 45 | — [Answer](issues/53-performance-history.md#answer) |
| [54 — Detect significant performance regressions](issues/54-performance-regressions.md) | Reporting | 53 | — [Answer](issues/54-performance-regressions.md#answer) |

## Security and supply chain (P1)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [55 — Introduce dependency advisory checks](issues/55-advisories.md) | Security | None | — [Answer](issues/55-advisories.md#answer) |
| [56 — Introduce dependency license checks](issues/56-licenses.md) | Security | None | — [Answer](issues/56-licenses.md#answer) |
| [57 — Enforce dependency source policies](issues/57-dependency-sources.md) | Security | None | — [Answer](issues/57-dependency-sources.md#answer) |
| [58 — Integrate dependency governance into CI](issues/58-dependency-ci.md) | CI | 55, 56, 57 | — [Answer](issues/58-dependency-ci.md#answer) |
| [59 — Pin CI actions to immutable revisions](issues/59-pin-check-actions.md) | Security | None | — [Answer](issues/59-pin-check-actions.md#answer) |
| [60 — Pin release and installation actions](issues/60-pin-release-actions.md) | Security | None | — [Answer](issues/60-pin-release-actions.md#answer) |
| [61 — Generate release software bills of materials](issues/61-sbom.md) | Security | None | — [Answer](issues/61-sbom.md#answer) |
| [62 — Publish and verify release provenance](issues/62-release-provenance.md) | Security | 61 | — [Answer](issues/62-release-provenance.md#answer) |
| [63 — Prevent sensitive information in diagnostics](issues/63-secret-diagnostics.md) | Security | None | — [Answer](issues/63-secret-diagnostics.md#answer) |

## Release engineering (P2)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [64 — Verify clean Linux installations](issues/64-linux-install.md) | Verification | None | — [Answer](issues/64-linux-install.md#answer) |
| [65 — Verify clean macOS installations](issues/65-macos-install.md) | Verification | None | — [Answer](issues/65-macos-install.md#answer) |
| [66 — Verify clean Windows installations](issues/66-windows-install.md) | Verification | None | — [Answer](issues/66-windows-install.md#answer) |
| [67 — Verify ARM64 and musl compatibility](issues/67-arm-musl.md) | Verification | None | — [Answer](issues/67-arm-musl.md#answer) |
| [68 — Establish portable parity subsets](issues/68-portable-parity.md) | Testing | None | — [Answer](issues/68-portable-parity.md#answer) |
| [69 — Generate release changelog drafts](issues/69-release-notes.md) | Tooling | None | — [Answer](issues/69-release-notes.md#answer) |
| [70 — Measure build reproducibility](issues/70-reproducibility.md) | Benchmark | None | — [Answer](issues/70-reproducibility.md#answer) |
| [71 — Make release archives reproducible](issues/71-reproducible-archives.md) | Release engineering | 70 | — [Answer](issues/71-reproducible-archives.md#answer) |
| [72 — Evaluate alternative release optimization profiles](issues/72-release-profiles.md) | Benchmark | 45, 49, 52 | — [Answer](issues/72-release-profiles.md#answer) |
| [73 — Verify interrupted updates and rollback](issues/73-update-recovery.md) | Verification | None | — [Answer](issues/73-update-recovery.md#answer) |

## User-facing improvements (P2)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
| [74 — Introduce roci doctor](issues/74-doctor.md) | Feature | None | — [Answer](issues/74-doctor.md#answer) |
| [75 — Add machine-readable doctor results](issues/75-doctor-json.md) | Feature | 74 | — [Answer](issues/75-doctor-json.md#answer) |
| [76 — Introduce shell completion generation](issues/76-completion.md) | Feature | None | — [Answer](issues/76-completion.md#answer) |
| [77 — Introduce command compatibility inspection](issues/77-compatibility-command.md) | Feature | 13 | — [Answer](issues/77-compatibility-command.md#answer) |
| [78 — Add offline command search](issues/78-offline-search.md) | Feature | None | — [Answer](issues/78-offline-search.md#answer) |
| [79 — Improve self-update diagnostics](issues/79-update-diagnostics.md) | Feature | None | — [Answer](issues/79-update-diagnostics.md#answer) |
| [80 — Verify Roci extension compatibility](issues/80-extension-compatibility.md) | Verification | 74, 75, 76, 77, 78, 79 | — [Answer](issues/80-extension-compatibility.md#answer) |

## Agent engineering and code quality

| Ticket | Type | Priority | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- | --- |
| [81 — Enforce workspace dependency boundaries](issues/81-workspace-boundaries.md) | Architecture | P0 | None | — [Answer](issues/81-workspace-boundaries.md#answer) |
| [82 — Validate agent documentation references](issues/82-agent-doc-references.md) | Tooling | P0 | None | — [Answer](issues/82-agent-doc-references.md#answer) |
| [83 — Enforce mandatory test execution in CI](issues/83-required-tests.md) | CI | P0 | None | — [Answer](issues/83-required-tests.md#answer) |
| [84 — Protect golden fixture integrity](issues/84-golden-integrity.md) | Compatibility | P0 | None | — [Answer](issues/84-golden-integrity.md#answer) |
| [85 — Validate generated operation and fixture consistency](issues/85-generated-pairs.md) | Compatibility | P0 | None | — [Answer](issues/85-generated-pairs.md#answer) |
| [86 — Detect disabled and weakened tests](issues/86-test-weakening.md) | Testing | P0 | None | — [Answer](issues/86-test-weakening.md#answer) |
| [87 — Introduce Rust comment quality linting](issues/87-comment-quality.md) | Tooling | P2 | None | — [Answer](issues/87-comment-quality.md#answer) |
| [88 — Validate command ownership and module boundaries](issues/88-command-ownership.md) | Architecture | P1 | None | — [Answer](issues/88-command-ownership.md#answer) |
| [89 — Model retry policies with explicit Rust types](issues/89-retry-policy.md) | Refactoring | P1 | None | — [Answer](issues/89-retry-policy.md#answer) |
| [90 — Introduce property-based testing infrastructure](issues/90-property-harness.md) | Testing | P1 | None | — [Answer](issues/90-property-harness.md#answer) |
| [91 — Property-test pagination invariants](issues/91-pagination-properties.md) | Testing | P1 | 90 | — [Answer](issues/91-pagination-properties.md#answer) |
| [92 — Property-test CLI parsing invariants](issues/92-parser-properties.md) | Testing | P1 | 90 | — [Answer](issues/92-parser-properties.md#answer) |
| [93 — Property-test Object Storage sync safety](issues/93-sync-properties.md) | Testing | P0 | 90 | — [Answer](issues/93-sync-properties.md#answer) |
| [94 — Property-test multipart upload invariants](issues/94-multipart-properties.md) | Testing | P1 | 90 | — [Answer](issues/94-multipart-properties.md#answer) |
| [95 — Verify self-update recovery state transitions](issues/95-update-transitions.md) | Verification | P1 | None | — [Answer](issues/95-update-transitions.md#answer) |
| [96 — Evaluate bounded Rust verification with Kani](issues/96-kani-pilot.md) | Research | P2 | None | — [Answer](issues/96-kani-pilot.md#answer) |
| [97 — Model Object Storage synchronization with TLA+](issues/97-sync-tla.md) | Research | P2 | None | — [Answer](issues/97-sync-tla.md#answer) |
| [98 — Introduce agent instruction evaluation scenarios](issues/98-agent-evaluations.md) | Testing | P1 | None | — [Answer](issues/98-agent-evaluations.md#answer) |
| [99 — Detect duplicated and conflicting agent rules](issues/99-agent-rule-conflicts.md) | Tooling | P2 | None | — [Answer](issues/99-agent-rule-conflicts.md#answer) |
| [100 — Introduce a unified agent verification command](issues/100-agent-verification.md) | Tooling | P0 | 10, 58, 81, 82, 83, 84, 85 | — [Answer](issues/100-agent-verification.md#answer) |
