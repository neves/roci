# 64: Verify clean Linux installations

**What to build:** Show that an extracted Linux release runs independently of the checkout, developer tools and Oracle CLI.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Use the staged Linux archive on a compatible clean runner. Extract into a temporary directory with a new home and a restricted executable search path. Keep the test harness outside the installed product.
2. Run the installed executable by absolute path from an unrelated directory. Check version, nested help and a signed loopback request using disposable credentials.

## Scope boundaries

Do not publish or install into system locations.

## Acceptance criteria and verification

- [x] Verify archive contents, executable permissions and notice. Compare output and request evidence against expected results with no source directory mounted.
- [x] Remove an expected archive member in a fixture and verify the check fails instead of finding a developer-installed binary. Confirm temporary files are cleaned up.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/verify_clean_install.py`: extracts a staged archive into a
temporary directory whose path contains spaces, with a fresh home and
restricted PATH (no developer tools, no Oracle CLI), and runs the
installed executable by absolute path from an unrelated directory. It
validates archive members are exactly the binary plus `data/NOTICE`,
the notice is non-empty, the binary is executable and its ELF/Mach-O/PE
architecture matches the platform, then checks `--version`, nested
help (`iam availability-domain list --help` incl. embedded options), a
validation failure, and a signed loopback `iam region list` request
using a disposable generated key/profile (Authorization signature and
keyId asserted). Evidence is printed as JSON (archive SHA-256, mode,
version, host, request) and temporary files are removed and asserted
gone. Wired into the Release workflow build job for all `linux-*`
platforms after packaging, before upload; documented in
docs/distribution.md. Nothing published or installed system-wide.

Verification at b6df24d + this change (Linux x86_64 VM):
- `python3 -m unittest discover -s scripts -p 'test_verify_clean_install.py'`:
  9 tests OK (arch detection for ELF/Mach-O/PE, missing binary/NOTICE,
  unexpected member, nonexecutable binary, arch/format mismatch).
- Nonpublishing rehearsal: `bash scripts/package-release.sh v0.0.1
  linux-x64`, then offline namespace
  `python3 scripts/verify_clean_install.py dist/roci-linux-x64.tar.gz
  --platform linux-x64 --expected-version 0.0.1`: exit 0, version
  0.0.1, mode 0o770, signed GET /20160918/regions, cleanup confirmed.
- Intentional failure: archive missing the binary with a fake `roci`
  (printing 9.9.9) first on PATH: exit 1, no fallback to it.
- release.yml parses as YAML.

Limitations: linux-arm64 and musl archives are verified by the same
step on their native hosted runners on the next manual/tag Release
run; that hosted execution was not exercised here (no push). Local
evidence is linux-x64 only. No Rust changed, so coverage/manifest
gates were not rerun.
