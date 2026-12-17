# 73: Verify interrupted updates and rollback

**What to build:** Ensure a direct installation stays usable when an update is interrupted, including failures close to replacement.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Extend existing temporary-install tests beyond checksum, attestation and extraction failures. Map staging, verification, replacement and cleanup boundaries and inject controlled failures at each applicable boundary.
2. Record executable identity before and after interruption. Preserve the previous verified executable until replacement is safe and exercise the supported recovery or retry path.

## Scope boundaries

Never replace the developer’s actual executable or introduce a public downgrade command.

## Acceptance criteria and verification

- [x] Test failed replacement, interruption before publication and recovery on a subsequent invocation. Run the surviving binary and compare version and digest to an expected verified artifact.
- [x] Confirm temporary files are cleaned or safely recovered and managed installs remain protected. Document platform-specific atomic replacement limitations.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Verified and hardened direct-install update recovery. Boundaries:
lock -> stage (.roci-update-* beside executable) -> download ->
checksum/SBOM/attestation -> extract -> candidate version -> sync
candidate -> rename replace -> sync directory (Unix, best effort).
Changes: staging directories now carry a .roci-update- prefix and
stale stages from a killed update are reclaimed under the lock at the
next run; directory synced after rename on Unix. Existing coverage
retained for checksum/attestation/extraction/version/replace
failures and managed-install refusal. Platform limits documented in
docs/distribution.md (Unix atomic rename; Windows previous-exe window
and manual rename-back recovery; no public downgrade command; real
executable never touched, all tests in temp installs).

Verification (offline namespace, SoftHSM, profile fast):
- New integration test killed_update_keeps_previous_binary_and_next_
  run_recovers: SIGKILL during download leaves installed binary
  byte-identical (digest compared) and runnable at old version, one
  stale stage remains; failed retry cleans stages, binary unchanged;
  successful retry installs verified binary, version/digest match,
  no stages left. tests/update.rs 5 passed.
- Unit: stale_update_stages_are_reclaimed + existing update tests,
  9 passed; fmt --check and clippy --workspace --all-targets clean.
- Full scripts/coverage.sh: exit 0, TOTAL 100.00% regions/functions/
  lines (19,512/1,693/16,479, 0 missed), src/update.rs 100%.
  One earlier coverage run failed an unrelated timing-sensitive
  transport test (backup_copy deadline); it passes standalone (6/6)
  and the rerun coverage was fully green.

Limitations: Windows replacement window not exercised on Windows
(documented from code); kill tested at download boundary, other
boundaries covered by injected-failure fixture modes.
