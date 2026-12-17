# 76: Introduce shell completion generation

**What to build:** Allow users to print a supported shell’s completion definition to stdout without modifying shell startup files.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Reuse the existing setup autocomplete command tree and rendering logic. Separate the generation step from installation and register a Roci-specific output command.
2. Document supported shell selectors and unsupported-shell errors. Ensure deterministic output and keep status or warning text out of the generated script.

## Scope boundaries

Do not install completions or expand shell support in this ticket.

## Acceptance criteria and verification

- [x] Generate each supported shell’s output twice, compare with existing completion behavior and check shell syntax where an interpreter is available.
- [x] Snapshot a temporary home before and after valid and invalid requests. Confirm no writes, no network use and unchanged behavior for the existing installer.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `roci completion <shell>` as a local extension registered in
`src/main.rs` beside `doctor`, never through the pinned OCI inventory.
`crates/setup/src/autocomplete.rs` now owns the two existing scripts as
shared constants with `script(shell)` / `SUPPORTED_SHELLS` (bash,
powershell — exactly the shells `setup autocomplete` already installed;
no shell support added); the unix and Windows installers write those
same constants, so installer output is unchanged. `src/completion.rs`
prints only the script bytes to stdout, writes no file, and makes no
network request. Unsupported shell, missing selector and extra words
exit 2 with usage on stderr and empty stdout; `--help` documents the
supported shells and the unsupported-shell error. Documented in
README, docs/compatibility.md (known differences) and CHANGELOG.

Verification (offline loopback namespace via scripts/offline.sh,
profile fast, SoftHSM set; base 6af50a2 plus this change):
- `cargo test --test completion`: 4 passed — bash and powershell each
  generated twice byte-identical with empty stderr and no status text;
  recursive temp-home snapshot (paths, bytes, links) unchanged after
  valid, unsupported (zsh/fish/BASH), missing and extra-word requests;
  usage errors exit 2 with empty stdout; help exits 0.
- Generated bash passes `bash -n` (bash 5.2.21, checked in the test and
  manually; sha256 b5d3a464... for bash, 5c2ee948... for powershell,
  identical across two runs each).
- Existing installer compared directly: `setup autocomplete` in a
  temp home installed `.oci/bin/oci_autocomplete.sh` byte-identical to
  `roci completion bash` output, with its usual Success output;
  `cargo test --test setup --test doctor` passed (setup suite 58 tests
  in the tail run) and the new `roci-setup` autocomplete unit test
  passed.
- Dispatch touched, so full manifest replay:
  `cargo test --test parity manifest_status -- --exact` passed,
  9575/9575 cases, 9247 verified leaves, 0 request-only, 2 error-only,
  7 engine features, 0 untested, 148 without a manifest entry of 9397
  pinned leaves.
- `cargo fmt --all --check` clean; clippy `--workspace --all-targets
  -D warnings` clean.
Limitations: no PowerShell interpreter (pwsh/powershell) is available
on this host, so the PowerShell script could not be syntax-checked
here; it is byte-identical to the script the Windows installer already
wrote, moved unchanged into the shared constant. Coverage is run once
after ticket 77 per the batch plan, not yet for this ticket alone.
