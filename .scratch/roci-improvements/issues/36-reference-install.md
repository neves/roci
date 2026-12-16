# 36: Automate pinned reference installation

**What to build:** Give contributors a mise task that creates and verifies a private Python reference environment for differential testing.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md), [35 — Centralize reference version pins](35-reference-pins.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Resolve the configured Python interpreter and create a dedicated virtual environment in ignored build space. Install both authoritative distribution pins using that interpreter’s package manager.
2. Check the installed versions before declaring success. Reuse a matching environment and handle an incompatible existing environment without destroying unrelated developer files.

## Scope boundaries

Keep online installation separate from offline comparison. Recorded replay must remain usable without Python.

## Acceptance criteria and verification

- [x] Provision from empty storage and repeat the task. Compare interpreter and distribution versions, run reference help and confirm the global Python environment did not change.
- [x] Simulate an interrupted installation or wrong SDK. Ensure the task cannot accept the partial environment and a retry can recover.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on top of eaac318 (ticket 35). New `mise run reference` task (mise.toml) runs `scripts/reference_install.py`, which resolves the pins from `reference-versions.json` through `scripts/reference_versions.py` and provisions the private venv at `target/reference` (ignored build space; `--venv`/`--python` override, `--check` verifies offline without installing). The configured interpreter must match the pinned Python before anything is created; packages install only via the venv interpreter's pip (`<venv>/bin/python -I -m pip install oci-cli==3.98.0 oci==2.194.0`, exact requirements from the record). Success requires probing the venv interpreter and confirming Python, prefix, both distribution versions, and the `oci` console-script shebang. Matching envs are reused with no network; right-Python partial/wrong-distribution or broken-script envs are repaired in place (force-reinstall when versions already match but scripts are broken); incompatible envs are rebuilt in a staging sibling and swapped in only after verification, with shebangs relocated to the final path; a non-venv target or a venv containing unrelated files is refused untouched. README task table and differential-fuzzing preparation now use `mise run reference` / `python3 scripts/reference_install.py`; the pin-consistency check requires that documentation and treats the installer as a record consumer. Online installation stays separate from offline comparison; recorded replay still needs no Python. No Rust touched.

Verification (all before commit):
- `python3 -m unittest discover -s scripts -p 'test_*.py'`: 75 tests OK (1 skipped, pre-existing), including 16 new `test_reference_install.py` fake-runner tests: fresh create with exact pins via staging pip, reuse without install, wrong-SDK repair, partial env rejected by `--check` then repaired, interrupted fresh install leaves no target and retry recovers, wrong version after install rejected, incompatible-Python rebuild, unrelated files and non-venv target refused untouched, wrong base Python fails before creating, missing pip bootstrapped via ensurepip, broken entry point force-reinstalled, shebang relocated after swap.
- `python3 scripts/reference_versions.py check`: pins consistent (Python 3.12, oci-cli 3.98.0, oci 2.194.0).
- Real provision from empty storage in disposable `target/reference-t36` (PyPI via proxy; wheels largely pip-cached): created in 1m31s, `reference environment ready: ... (Python 3.12.3, oci-cli 3.98.0, oci (SDK) 2.194.0) (created)`; repeat in 0.23s `(reused)`; `bin/python --version` 3.12.3, `bin/oci --version` 3.98.0, `bin/oci --help` prints usage; global `python3 -m pip list --format=freeze | sha256sum` identical before/after (6f52de2e...), global oci/oci-cli absent throughout. This cycle caught and fixed two real bugs before commit: staging-path shebangs after swap, and symlink resolution falsely flagging the venv interpreter.
- Partial simulation: uninstalled `oci` from the disposable env; `--check` exited 1 (`oci is not installed (expected 2.194.0)`), rerun repaired it (1m10s, `(repaired)`), next run `(reused)`, `oci --version` 3.98.0. Non-venv disposable target with a file was refused (exit 1) with the file intact.
- Existing `target/reference` preserved: default-path run reported `(reused)`, `oci --version` 3.98.0. Disposable envs removed; tree clean apart from this ticket.
- Mise: `MISE_TRUSTED_CONFIG_PATHS=$PWD/mise.toml mise tasks ls` lists `reference`; `mise run --dry-run reference` shows it would install python@3.12.16 (and rust@stable) then run `python3 scripts/reference_install.py`.

Limitations: `mise run reference` was not executed end-to-end because the mise toolchains are not installed on this host; the direct equivalent was executed for real, and mise discovery/dry-run verified. Windows layout is handled in code (Scripts/oci.exe) but untested here, and binary launchers cannot be shebang-relocated (entry-point existence is still verified). No cargo/parity run: no Rust or command data changed.
