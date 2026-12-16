# 01: Introduce mise toolchain configuration

**What to build:** Give contributors a project-local Rust stable and Python 3.12 environment. This removes dependence on whatever tool versions happen to be active globally.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Declare both tools in the root mise configuration. Follow the existing Rust toolchain and reference requirements, documenting how contributors review, trust and install the project configuration.
2. Resolve Cargo, rustc and Python from inside the checkout and record how to inspect their versions. Keep Python reference packages in a separate environment.

## Scope boundaries

Leave build tasks to 02–03 and reference package installation to 36.

## Acceptance criteria and verification

- [x] Install with isolated mise state. Verify the Rust channel and Python minor version from the project and a nested directory.
- [x] With mise deactivated and a normal Rust installation, build the locked CLI and run its version command. Confirm no global tool defaults changed.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added root `mise.toml` declaring Rust `stable` (components rustfmt,
clippy, llvm-tools-preview, matching CI) and Python `3.12`, with review/
trust/install guidance in the file and README Development. Mise and
Python remain optional and are not runtime dependencies; reference
packages stay in their own venv (ticket 36 scope untouched).

Tested at 5b8da51 + this change, mise 2026.12.9 installed user-locally,
isolated MISE_DATA/CONFIG/CACHE/STATE dirs under target/:
- `mise trust && mise install`: python 3.12.16 installed; rust stable
  resolved to rustc/cargo 1.100.1 with all components present.
- `mise exec -- cargo/rustc/python --version` from repo root and from
  crates/compute: cargo 1.100.1, rustc 1.100.1, Python 3.12.16.
- Without mise: `cargo build --locked --profile fast` succeeded and
  `./target/fast/roci --version` printed 0.0.1. rustup default toolchain
  unchanged (stable-x86_64-unknown-linux-gnu).
Limitation: mise's rust backend delegates to the existing rustup home
(symlink), so Rust was not fully isolated from the host rustup install;
Python was isolated. No build tasks added (tickets 02-03).
