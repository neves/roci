# 55: Introduce dependency advisory checks

**What to build:** Show reviewers which locked Rust dependencies have relevant published advisories and how they enter the workspace.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Introduce a reproducible cargo-deny advisory check over the locked workspace. Record the tool and database revision and separate database retrieval from offline testing.
2. Report affected versions and dependency paths. Document narrow exceptions with an owner, rationale, review date and removal condition.

## Scope boundaries

Do not silently suppress findings or combine license decisions with advisory checks.

## Acceptance criteria and verification

- [x] Run against the current lockfile and a controlled advisory fixture. Verify an applicable finding is visible and an unrelated version is not flagged.
- [x] Exercise missing or unusable advisory data. Ensure the result cannot be reported as clean and no dependency versions are changed automatically.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Introduced pinned cargo-deny 0.22.3 advisory checking: `deny.toml`
policy, `scripts/dependency-check.sh` (hash-verified pinned binary,
database fetch as a separate online step, check runs `--offline
--locked` and prints the advisory database revision), and
`docs/dependencies.md` review process. Tested revision 16cd51f + this
change; advisory DB revision 6ec1da012ca7d3ca50dbd106194d42cbf6d84f3b.

Findings on the current lockfile (visible, not silently suppressed):
- RUSTSEC-2023-0071 rsa 0.9.10 (Marvin timing sidechannel), via
  roci/roci-oci-core/roci-session/roci-setup. No patched 0.9 release;
  fix is the 0.10 migration.
- RUSTSEC-2026-0543 chrono 0.4.46 unmaintained, no safe upgrade.
Both are narrow dated exceptions in deny.toml with owner, rationale,
review date 2026-12-16, re-review by 2027-03-16, and removal
conditions in docs/dependencies.md. No dependency versions changed.

Verification:
- `scripts/dependency-check.sh advisories` exit 0, "advisories ok"
  with only the two documented exceptions.
- Controlled fixture (disposable crate, empty ignore list): rsa 0.9
  flagged RUSTSEC-2023-0071, exit 1; unrelated serde-only graph
  "advisories ok", exit 0.
- Missing advisory database (isolated CARGO_HOME, offline): exit 1
  with fetch error, never reported clean; Cargo.lock unchanged.
- No Rust code changed, so coverage/manifest gates unaffected.

Limitations: exceptions are acceptances pending rsa 0.10 migration
and chrono replacement evaluation; pinned binary provided for
Linux x86_64 only, other platforms use the documented cargo install.
