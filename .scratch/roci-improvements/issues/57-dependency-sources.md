# 57: Enforce dependency source policies

**What to build:** Flag unexpected registries, unreviewed Git sources and duplicate dependency versions requiring investigation.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Inspect locked Cargo metadata and distinguish workspace paths, registry packages and Git revisions. Configure cargo-deny source rules from the reviewed project inventory.
2. Present duplicate versions with the dependency chains that require them. Default harmless duplicates to reviewable diagnostics and document the criteria for exceptions.

## Scope boundaries

Avoid unrelated dependency upgrades or broad source exemptions.

## Acceptance criteria and verification

- [x] Exercise approved registry and workspace packages plus synthetic unapproved registry and Git records without fetching those sources.
- [x] Check a legitimate duplicate pair remains visible without blocking the build. Verify an unapproved source produces a clear failure and leaves the lockfile intact.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Configured source policy in deny.toml (crates.io + workspace paths
only, unknown registry/Git denied) and duplicate-version warnings
(bans multiple-versions = warn), documented in docs/dependencies.md
with current duplicate pairs and acceptance criteria. Tested
revision eb3b020 + this change. Inventory: 185 registry packages,
all crates.io, no Git dependencies.

Verification:
- `scripts/dependency-check.sh sources` exit 0; `check bans` exit 0
  with duplicate warnings for getrandom, io-lifetimes, syn,
  windows-sys (visible, non-blocking); `all` exit 0.
- Synthetic fixture via edited cargo metadata (no fetching):
  git+https://example.invalid and registry+https://example.invalid
  sources both error[source-not-allowed], exit 8; unmodified
  metadata exit 0; fixture lockfile byte-identical afterwards.
- Duplicate chains recorded (e.g. getrandom 0.2 via rsa/pkcs8,
  0.4 via tempfile; syn 3 via displaydoc/ICU).
- No dependency upgrades, no Rust changes.

Limitations: duplicates are warnings by design, so review relies on
reading CI output; webpki-roots duplicate is target-filtered out of
the default bans graph and tracked in docs instead.
