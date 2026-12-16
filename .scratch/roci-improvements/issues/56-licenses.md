# 56: Introduce dependency license checks

**What to build:** Give maintainers an inventory of dependency licensing and a review path for newly introduced terms.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Collect declared licenses for locked packages, distinguish shipped dependencies from development tooling and compare with existing distribution notices and reviewed policy.
2. Configure cargo-deny for reviewed expressions. Report unknown metadata and alternatives for human review, preserving supporting evidence and narrowly scoped exceptions.

## Scope boundaries

Do not infer legal approval from a package’s presence in the current lockfile.

## Acceptance criteria and verification

- [x] Test an accepted package, a dual-license expression, missing metadata and an unreviewed expression. Confirm actionable package and version details.
- [x] Compare the inventory with a representative release dependency graph. Record unresolved decisions explicitly and preserve existing notices.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Configured cargo-deny license policy in deny.toml (reviewed permissive
allow-list, missing/unknown metadata denied, unpublished workspace
crates ignored as private, one narrow r-efi exception) and documented
inventory, review path, and unresolved items in docs/dependencies.md.
Tested revision aafabdf + this change.

Inventory (pinned cargo-deny list, 177 packages): MIT 134,
Apache-2.0 132, Unicode-3.0 19, Apache-2.0 WITH LLVM-exception 13,
ISC 5, BSD-3-Clause 2, CDLA-Permissive-2.0 2, Zlib 2, 0BSD/BSD-2/
Unlicense/LGPL-2.1-or-later 1 each, 9 unlicensed workspace crates.
Shipped (normal edges) vs full graph distinguished via cargo tree;
r-efi verified absent from shipped target graphs (UEFI-only).
Existing data/NOTICE preserved; no release license bundle exists yet,
recorded as unresolved in docs.

Verification:
- `scripts/dependency-check.sh licenses` exit 0, "licenses ok".
- Disposable fixture with the real deny.toml: accepted MIT +
  dual MIT OR Apache-2.0 exit 0; adding missing-metadata crate
  (error[unlicensed]) and GPL-3.0-only crate (error[rejected])
  exit 4 with package/version details.
- No Rust code changed; coverage/manifest unaffected.

Limitations: allow-list is maintainer review, not legal advice;
Unicode-3.0/CDLA accepted as permissive data terms with rationale;
release archives do not yet bundle third-party license texts.
