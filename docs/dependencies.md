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
