# 65: Verify clean macOS installations

**What to build:** Confirm native macOS packages run from a temporary installation on each supported architecture.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Map each macOS archive to its native runner. Extract with normal user permissions, verify the binary architecture and isolate home, configuration and working directory.
2. Invoke the unpacked binary from a directory containing spaces. Exercise version, help and the existing portable configuration or loopback smoke behavior.

## Scope boundaries

Keep package manager installation tests intact and avoid changing system privacy or installation settings.

## Acceptance criteria and verification

- [x] Record runner architecture, archive digest, executable mode and observed status for each target. Confirm no fallback to an existing installation.
- [x] Simulate a missing executable or nonexecutable file. Verify the check rejects it and reports unavailable native runners as unverified.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Extended the clean-install verification to macOS: the Release workflow
build job now runs `scripts/verify_clean_install.py --require-native`
for `darwin-x64` (macos-15-intel) and `darwin-arm64` (macos-15) as well
as Linux, after packaging and before upload. The verifier extracts
with normal user permissions into a path containing spaces, isolates
home/configuration/working directory, restricts PATH, invokes the
unpacked binary by absolute path (no fallback to an existing
installation), checks Mach-O architecture against the archive target,
and records runner host, archive SHA-256, executable mode, version,
nested help, validation failure, and the signed loopback request as
JSON evidence. `--require-native` makes a non-native host fail as
explicitly "unverified" instead of passing. Package-manager install
tests (Homebrew/mise in test-installs.yml) are unchanged; no system
privacy or installation settings are touched.

Verification at 2b909ac + this change (Linux x86_64 VM; no macOS host):
- `python3 -m unittest discover -s scripts -p
  'test_verify_clean_install.py'`: 11 tests OK, including Mach-O
  x86_64/arm64 detection, missing binary, nonexecutable binary,
  architecture mismatch, and native-runner acceptance/rejection.
- Intentional failure: `--platform darwin-arm64 --require-native` on
  this Linux host exits 1 with "unverified: no native darwin-arm64
  runner".
- Linux rehearsal with `--require-native` still passes offline
  (version 0.0.1, signed loopback GET, cleanup confirmed).
- release.yml parses as YAML. Existing hosted evidence that the
  macOS runners work: check run 49902710403, platform-smoke
  (macos-15-intel) success.

Limitations: the darwin archives themselves were not executed here —
no macOS host is available in this environment. Native macOS
execution happens on the next manual/tag Release run via the new
step; until then darwin clean-install is structured and unit-tested
but hosted-unverified. No Rust changed; coverage/manifest not rerun.
