# 67: Verify ARM64 and musl compatibility

**What to build:** Extend existing architecture smoke tests beyond version output to verify embedded command data and representative offline behavior.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Map shipped ARM64 and musl artifacts to appropriate runtime environments. Extend the existing Alpine checks and use native ARM64 evidence where available.
2. Run nested help, a validation failure and a deterministic offline command from the extracted package. Record architecture, libc and runner identity.

## Scope boundaries

Do not expand the supported release target list.

## Acceptance criteria and verification

- [x] Verify help text includes expected service options, validation has the expected exit status and no unexpected runtime dependencies are needed.
- [x] Test mismatched target selection in a controlled fixture. Distinguish emulation from native results and report missing environments explicitly.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Extended ARM64/musl verification beyond version output. New
`scripts/alpine-smoke.sh`, run by the Release workflow inside
alpine:3.22 for both musl platforms on their native runners
(ubuntu-22.04 x86_64, ubuntu-22.04-arm aarch64; no emulation):
records runner architecture and libc, rejects mismatched target
selection, extracts into a path with spaces, checks executable
permission and NOTICE, rejects runtime dependencies beyond musl libc
(static accepted), and runs version, nested help with embedded
service options (--compartment-id/--all/--from-json), a validation
failure with nonzero exit and diagnostic, and a deterministic
offline help command compared across runs. ARM64 gnu archives are
covered by the clean-install step (ticket 64) on the native ARM
runner, including ELF architecture verification and the signed
loopback request. Supported target list unchanged.

Verification at b27625f + this change (Linux x86_64 VM, no Docker,
no musl toolchain, no ARM host):
- Mismatched selection: linux-arm64-musl on x86_64 exits 1 naming
  both architectures.
- Fixture archive (shell-script binary + NOTICE) passes the full
  smoke logic locally: arch, static-dependency path, version, help
  options, validation failure, deterministic output.
- The glibc linux-x64 archive presented as musl is rejected for
  unexpected runtime dependencies (libgcc/libm/glibc), exit 1.
- release.yml parses as YAML; clean-install unit tests still 11 OK.

Limitations: no real musl or ARM64 binary was executed here — this
VM has neither Docker, a musl toolchain, nor an ARM host. Native
ARM64 and Alpine/musl execution happens on the next manual/tag
Release run; until then those environments are structured and
fixture-tested but hosted-unverified, and no emulation result is
claimed as native. No Rust changed; coverage/manifest not rerun.
