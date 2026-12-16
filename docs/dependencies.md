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
