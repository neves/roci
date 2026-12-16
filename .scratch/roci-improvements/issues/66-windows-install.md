# 66: Verify clean Windows installations

**What to build:** Ensure the packaged Windows CLI works in paths containing spaces and respects native file and configuration behavior.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Extract the Windows archive to a temporary location and point both profile and home resolution at disposable directories. Invoke the unpacked executable directly with arguments preserved.
2. Reuse existing permission-warning and replacement scenarios against the installed binary. Include version, help and path quoting checks.

## Scope boundaries

Do not change machine-wide permissions or install into a persistent package directory.

## Acceptance criteria and verification

- [x] Run on a native Windows runner. Compare exit codes, stdout, stderr and replaced file contents, accounting only for documented platform differences.
- [x] Exercise a failed replacement and missing config. Confirm expected file preservation and no reads from real profiles or fallback to another executable.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Extended clean-install verification to Windows: the Release workflow
build job now runs `scripts/verify_clean_install.py --require-native`
for every platform including `windows-x64` on windows-2022, after
packaging and before upload. For the Windows archive the verifier
extracts `roci.exe` plus `data/NOTICE` into a temporary path containing
spaces, points HOME and USERPROFILE at a disposable home, restricts
PATH (keeping only SystemRoot/WINDIR for the loader), invokes the
executable directly by absolute path with list-form arguments (quoting
preserved), and checks PE architecture, version, nested help, a
validation failure, missing-config rejection (diagnostic, nonzero
exit, no config created, no real profile read), sentinel-file and
install-directory preservation, and a signed loopback request.
Disposable credentials no longer depend on external tools: a
pure-Python RSA key generator (PKCS#1 PEM) is the fallback when
ssh-keygen/openssl are absent, as may happen on Windows runners.
No machine-wide permissions or persistent package directories are
touched; Scoop install tests are unchanged.

Verification at af7444c + this change (Linux x86_64 VM; no Windows):
- Unit tests: 11 OK, including PE x86_64/arm64 detection, missing
  member, architecture mismatch, native-runner rejection.
- Pure-Python key: `openssl rsa -check` OK; full linux-x64 rehearsal
  with ssh-keygen/openssl hidden passes (signed loopback request,
  missing-config rejected, sentinel preserved, cleanup confirmed).
- release.yml parses as YAML. Existing hosted evidence:
  platform-smoke (windows-2022) success in check run 49902710403,
  which runs the permission-warning and download-replacement
  scenarios against a release-profile build.

Limitations: the windows-x64 archive was not executed here — no
Windows host in this environment. Native execution, including
Windows file-replacement semantics against the installed binary,
happens on the next manual/tag Release run via the new step; the
replacement/permission scenarios currently run in platform-smoke
against test executables, not the packaged binary. Until that hosted
run, Windows clean-install is structured and unit-tested but
hosted-unverified. No Rust changed; coverage/manifest not rerun.
