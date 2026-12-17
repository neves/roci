# Dependency governance

Locked Rust dependencies are checked with a pinned
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny) (version in
`scripts/dependency-check.sh`) against the policy in `deny.toml`.
Database retrieval is a separate online step; the checks run offline
against `Cargo.lock`, so a missing or unusable advisory database
fails the check instead of reading as clean. Nothing here updates
dependency versions automatically.

```sh
scripts/dependency-check.sh fetch       # fetch advisory database only
scripts/dependency-check.sh advisories  # RUSTSEC advisories
scripts/dependency-check.sh licenses    # license policy
scripts/dependency-check.sh sources     # registry/Git source policy
scripts/dependency-check.sh all         # everything
```

## Advisory exceptions

An exception in `deny.toml` is a reviewed, temporary acceptance of a
known finding — never a silent suppression. Each one records an
owner, rationale, review date, and the condition that removes it.
Expired exceptions are re-reviewed or the finding blocks again.

| Advisory | Package | Owner | Reviewed | Re-review by | Removal condition |
| --- | --- | --- | --- | --- | --- |
| RUSTSEC-2023-0071 (Marvin timing sidechannel) | rsa 0.9.10 | maintainers | 2026-12-16 | 2027-03-16 | Upgrade to a patched rsa release (0.10 series) and delete the exception |
| RUSTSEC-2026-0543 (unmaintained) | chrono 0.4.46 | maintainers | 2026-12-16 | 2027-03-16 | Migrate to a maintained date/time crate, or chrono maintenance resumes |

Rationale: `rsa` 0.9 has no patched release; the constant-time fix
ships in the 0.10 series, whose API migration touches signing and key
handling across `roci-oci-core`, `roci-session`, and `roci-setup`.
Roci signs requests locally and does not expose private-key
decryption as a network service, so the attacker-timed oracle the
Marvin attack needs is not part of the shipped surface. `chrono` is
used for date/time parsing and formatting only, with no safe upgrade
available; migrating to `jiff` or `time` is an evaluation, not a
version bump. Both findings stay visible in this table until removed.

## License policy

`scripts/dependency-check.sh licenses` checks every locked package
(shipped and development graph alike) against the reviewed allow-list
in `deny.toml`: MIT, Apache-2.0 (including the LLVM exception),
BSD-2-Clause, BSD-3-Clause, ISC, 0BSD, Unlicense, Zlib, Unicode-3.0
(ICU4X, shipped via `idna_adapter`), and CDLA-Permissive-2.0
(Mozilla root-store data via `webpki-roots`). At review time
(2026-12-16) the inventory was 177 packages: MIT 134, Apache-2.0 132,
Unicode-3.0 19, Apache-2.0 WITH LLVM-exception 13, ISC 5, and one or
two each of the rest, plus the 9 unpublished workspace crates.
Reproduce it with `cargo deny list` using the pinned tool.

A new or changed expression fails the check until a maintainer
reviews it and either adds it to the allow-list with rationale here
or records a narrow per-crate exception. Missing or unknown metadata
is denied, not passed. Presence in the current lockfile is not legal
approval.

One exception exists: `r-efi` (LGPL-2.1-or-later) enters the graph
only for UEFI targets, which Roci does not ship; it is absent from
the Linux, macOS, and Windows release graphs. Re-review if a UEFI
target is ever shipped. Unresolved: no third-party license bundle is
generated for release archives yet (see the SBOM workstream); the
embedded OCI command data notice in `data/NOTICE` is preserved
unchanged.

## Source policy and duplicates

`scripts/dependency-check.sh sources` allows only crates.io and
workspace paths; any other registry or Git source fails until a
maintainer reviews and adds it to `deny.toml` with rationale. At
review time all 185 registry packages in `Cargo.lock` came from
crates.io and there were no Git dependencies.

Duplicate versions warn (`check bans`) without blocking, because
they are normally forced by transitive requirements. Current pairs
(2026-12-16), each with the chain that requires the older copy:
`getrandom` 0.2 (rand_core ← pkcs8 ← rsa) and 0.4 (tempfile);
`io-lifetimes` 2/3 (cap-std generations); `rand_core` 0.6 (rand 0.8,
shipped) and 0.10 (rand 0.10 ← proptest, development-only in
`roci-cli-engine` and `roci-object-storage`); `syn` 2 and 3
(displaydoc/ICU proc-macros); `windows-sys` 0.52/0.61 (target-only
transitives); `webpki-roots` 0.26/1.0. A duplicate is acceptable
while both copies are maintained, permissively licensed, and free of
advisories; it becomes blocking when any copy fails those tests or a
reviewer judges the size/compile cost material. Re-check the list
whenever the warning output changes.

CI runs these as the dedicated `dependencies` job in
`.github/workflows/check.yml` (read-only permissions, triggered by
manifest, lockfile, `deny.toml`, and script changes). Each category
is labelled and summarized independently; one failure neither hides
nor is hidden by another, and exception approvals stay outside CI.

## GitHub Action pins

External actions in `.github/workflows/check.yml`, `release.yml`, and
`test-installs.yml` are pinned to full
40-character commit SHAs with a trailing version comment (for example
`actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4`).
Pinning records the exact reviewed code; the comment records which
release it came from. Updating a pin is a reviewed change: resolve the
new release tag against its upstream repository
(`gh api repos/<owner>/<repo>/git/ref/tags/<tag>`, dereferencing
annotated tags to the commit), confirm the commit is the intended
release, replace SHA and comment together, and run
`scripts/check-action-pins.py .github/workflows/*.yml`. Never move
a pin to a newer major version silently in an unrelated change.

## Release SBOM

Each release archive ships with a CycloneDX 1.5 SBOM
(`roci-<platform>.sbom.json`) generated by `scripts/generate-sbom.py`
during packaging. Components are the packages reachable from `roci`
through runtime and build dependencies for the target triple
(`cargo metadata --locked --filter-platform`), with purl identity,
version, license expression, crates.io checksum, source, enabled
features, and a `roci:dependency-kind` property (runtime/build/bundled;
build-only components carry CycloneDX scope `excluded`).
Development-only crates are excluded. Bundled non-crate content
(`data/NOTICE`) is a file component. The archive SHA-256 is bound in
`metadata.component.hashes` with target and artifact name properties,
so an SBOM cannot silently describe a different archive. Fields Cargo
does not provide are omitted rather than invented.

## Release provenance verification

The release workflow attests every archive, its SBOM, and
`SHA256SUMS` (which lists both) with GitHub artifact attestations.
`roci update` downloads the archive, SBOM, and `SHA256SUMS`, verifies
the checksum, verifies the SBOM describes that exact archive and
version, and verifies the attestation of all three subjects against
repository `neves/roci`, signer workflow
`neves/roci/.github/workflows/release.yml`, the release tag ref, and
GitHub-hosted runners — all before replacing the executable. Any
failure leaves the installed binary untouched; there is no bypass when
`gh` or the attestation service is unavailable.

Consumers can verify manually:

```sh
gh release download vX.Y.Z --repo neves/roci \
  --pattern 'roci-<platform>.tar.gz' \
  --pattern 'roci-<platform>.sbom.json' --pattern SHA256SUMS
sha256sum -c SHA256SUMS
for f in roci-<platform>.tar.gz roci-<platform>.sbom.json SHA256SUMS; do
  gh attestation verify "$f" --repo neves/roci \
    --signer-workflow neves/roci/.github/workflows/release.yml \
    --source-ref refs/tags/vX.Y.Z --deny-self-hosted-runners
done
```
