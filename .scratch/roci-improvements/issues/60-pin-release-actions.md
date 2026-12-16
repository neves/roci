# 60: Pin release and installation actions

**What to build:** Make release preparation, provenance and installation workflows depend on reviewed action commits.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Inventory third-party actions in publishing and install checks, including nested reusable workflows. Distinguish local workflow paths and action references before updating them.
2. Resolve intended upstream releases to immutable commits, retain readable annotations and review permissions for each existing job without changing its purpose.

## Scope boundaries

Do not perform a real release or change distribution credentials.

## Acceptance criteria and verification

- [x] Lint both workflows and verify all external action references. Run a nonpublishing rehearsal and account for expected archives and staged manifests.
- [x] Confirm local workflow calls remain valid, publishing conditions are unchanged and the rehearsal cannot publish packages or tags. Record unexercised privileged steps.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Pinned external actions in release.yml and test-installs.yml to full
commits with version comments (resolved 2026-12-16, annotated tags
dereferenced): checkout/upload-artifact/download-artifact # v4,
cachix/install-nix-action@3dc140bfc76c49fbd4dd958429132e3746bcb086 # v31,
actions/attest@1e69f48acb82d1966a394da916b4c1698aa569d6 # v4,
softprops/action-gh-release@76df9a0d4636bcedaa4271df5a97749b18adabf5 # v3,
jdx/mise-action@409a78585f16b1cb5a75497118d8054c35839b01 # v5. Local
reusable workflow call (./.github/workflows/test-installs.yml) unchanged;
job permissions and publishing conditions unchanged in diff; no version
upgrades, no credentials changed.

Verification: gh api commit lookup for every new SHA; check-action-pins
passes both workflows; YAML parses. Nonpublishing rehearsal locally:
package-release.sh v0.0.1 linux-x64 produced roci-linux-x64.tar.gz
(roci + data/NOTICE), SHA256SUMS generated, Scoop/AUR/Homebrew manifests
rendered (other platform archives were local rehearsal placeholders,
deleted with dist/). Rehearsal cannot publish: publish job requires tag
push event, untouched. Unexercised privileged steps: attestation,
GitHub Release creation, tap/bucket/AUR pushes, hosted install tests.
Limitation: upstream-check.yml and upgrade-proposal.yml still use mutable
tags (outside this ticket's release/install scope).
