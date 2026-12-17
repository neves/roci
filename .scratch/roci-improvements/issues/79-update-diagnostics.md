# 79: Improve self-update diagnostics

**What to build:** Explain how direct-install and package-managed users can recover from common updater failures without weakening integrity checks.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Review existing updater diagnostics and group them by missing tools, package ownership, unsupported platform, invalid metadata, checksum or attestation failure and installation error.
2. Add concise next steps appropriate to the installation method. Preserve exit codes, verification order and check-only behavior. Avoid exposing environment secrets or suggesting a verification bypass.

## Scope boundaries

Do not add automatic package-manager invocation or change the update trust model.

## Acceptance criteria and verification

- [x] Extend existing fake-tool fixtures to check actionable stderr and exit status for each failure family. Confirm successful direct updates and managed check-only calls still work.
- [x] Verify a failed verification never reaches extraction or replacement and the installed binary remains unchanged. Check synthetic credentials stay absent from diagnostics.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Grouped updater failures into families and added a concise `roci update: next step: ...` line after the existing diagnostic (exit codes, verification order, and check-only behavior unchanged; no package manager is invoked and no hint suggests bypassing verification):
- package ownership: update through that manager; `--check` only reports availability and never replaces a package-managed binary;
- missing tools: install GitHub CLI and `gh auth login` (or use the package manager); extraction failures point at installing `tar`;
- unsupported platform: no published asset for the platform, use a supported platform or build from source, `--check` still reports availability;
- invalid metadata / query failure: check network and `gh auth status`, retry, latest may not be a stable release yet;
- checksum/SHA256SUMS/SBOM/attestation: verification failed, installed binary not changed, retry and report rather than installing manually;
- download: network/`gh auth status`, retry;
- lock: another update may be running, wait, ensure the install directory is writable;
- other installation errors: writable directory, no concurrent update, previous binary remains.

Also stopped echoing GitHub CLI stderr into diagnostics (`query latest release failed (<status>)` instead of the raw stderr, which could carry environment credentials), and malformed release JSON is now reported as `invalid release metadata: ...`. README, CHANGELOG, and docs/compatibility.md document the hints and the no-echo rule.

Verification (offline wrapper, SoftHSM set): `cargo fmt --all --check` passed; `cargo clippy --locked --workspace --all-targets -- -D warnings` passed; focused tests passed (`--bin roci update` 15 including a new per-family hint unit test, `--test update` 6). The fake-gh fixture suite now asserts a `next step:` line and exit status for every failure mode in its table (missing gh, lock contention, bad tag/version, draft, malformed JSON, download, missing/malformed/duplicate sums, bad digest, attestation, swapped SBOM, extraction, wrong/unavailable/non-UTF-8 candidate version, missing archive, sync/replace/stage failures), asserts no hint on success, asserts the installed binary is byte-identical after every failure and no update stage directory is left behind (failed verification never reaches extraction/replacement), and confirms successful direct update and managed check-only still work for npm/Homebrew/Scoop/mise. A new fixture mode echoes a synthetic secret (`UPDATE_SECRET=synthetic-secret-value`) on gh stderr; the test asserts it is absent from diagnostics. Full `scripts/coverage.sh` passed (exit 0): manifest_status ok, TOTAL 20,652 regions / 1,782 functions / 17,463 lines, 0 missed; src/update.rs 696/579, 0 missed.

Limitations: unsupported-platform hint is verified by unit test (release_asset error + classifier), not end-to-end, because the test host is a supported platform; update integration tests are Unix-only (existing suite), so Windows replacement diagnostics were not exercised here; hints are English-only like the existing diagnostics.
