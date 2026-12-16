# 35: Centralize reference version pins

**What to build:** Give maintainers one authoritative source for the supported Python, OCI CLI and SDK versions used by generation and reference testing.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Inventory version consumers and define a small machine-readable record for Python 3.12, OCI CLI 3.98.0 and SDK 2.194.0. Validate required fields and exact distribution pins.
2. Make preparation and generation tools consume that record. Add a consistency check for unavoidable duplicated declarations and distinguish historical snapshots from active configuration.

## Scope boundaries

Keep production Rust independent of Python. Do not upgrade the supported reference here.

## Acceptance criteria and verification

- [x] Resolve all three versions through each active consumer and reproduce a representative existing fixture without changing its behavior.
- [x] Test missing fields, incompatible interpreter and conflicting pins. Require a clear error before any accepted data is written.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base revision `ac62481` (no reference upgrade, no production Rust change).

**Authoritative record and loader.** `reference-versions.json` at the repository root is the single machine-readable record (`schema_version: 1`, Python `3.12`, OCI CLI `3.98.0`, SDK `2.194.0`). `scripts/reference_versions.py` loads and validates it (required/unknown fields, schema version, exact `major.minor` Python pin and exact `major.minor.patch` distribution pins; ranges, `==`/`v` prefixes and pre-releases are rejected), verifies the running interpreter and the installed `oci-cli`/`oci` distributions, and raises a clear error naming expected vs found versions plus the exact `pip install` pins. CLI: `show` (default), `python`, `oci-cli`, `sdk`, `pip-requirements`, `check [--root DIR]`.

**Consumers.** `scripts/{custom,extract-regions,extract,generate,inventory,operations,fuzz}.py` no longer hardcode pins: they call `require_reference_or_exit()` (operations checks the SDK distribution it uses; fuzz resolves `REFERENCE`/`PINS` from the record and reports mismatches via `parser.error`) before writing accepted data — `extract-regions.py` now verifies before importing the SDK. `scripts/compatibility_report.py` takes its fallback reference from the record, `scripts/doctor.sh` resolves the pinned Python from the record, and the README preparation step installs `$(python3 scripts/reference_versions.py pip-requirements)`. Generation tools that previously checked only distributions now also enforce the pinned Python interpreter, and mismatch messages changed to the loader's wording; pinned behavior is otherwise unchanged.

**Consistency check.** `python3 scripts/reference_versions.py check` verifies the unavoidable duplicated declarations against the record: mise Python pin, README `python3.12 -m venv` step (and that README installs via the record, with no hardcoded `oci==`/`oci-cli==`), target statements in `AGENTS.md` and `docs/compatibility.md`, Rust `REFERENCE_VERSION` in `crates/cli-engine/src/lib.rs` and `src/main.rs`, `Oracle-PythonCLI/…`/`Oracle-PythonSDK/…` strings in `service_error.rs`, and the parity report reference block plus its assertion in `tests/parity/manifest.rs`. It also requires every active consumer above to resolve through the loader with no hardcoded pin literals, and fails if a checked declaration disappears. Wired into `scripts/ci.sh` together with the new unit tests. Historical snapshots are explicitly not active configuration and are neither checked nor rewritten: `CHANGELOG.md`, `PLAN.md`, `.scratch/` specs/tickets, the README benchmark table, compatibility snapshot counts, and recorded parity fixtures/goldens (documented in the loader docstring, README and `docs/compatibility.md`).

**Verification (all before commit).**
- `python3 -m unittest discover -s scripts -p 'test_reference_versions.py' -v` — 16 tests OK: record values/pins/pip requirements; missing file, invalid JSON, each missing field, unknown field, bad schema, inexact pins; incompatible interpreters (3.11/3.13/2.7) vs compatible; conflicting and missing installed pins; verify-before-write pattern leaves no accepted file; each consumer resolves the record with no hardcoded pins; fuzz pins and compatibility-report defaults come from the record; consistency check passes on the repo and detects mutated mise/Rust/manifest/README/fuzz declarations and a deleted declaration; CLI resolve/check commands including a mutated-tree check exiting 1.
- `python3 -m unittest discover -s scripts -p 'test_*.py'` — 59 tests OK (1 skipped: fuzz signature test needs reference cryptography) on system Python 3.12.3; same command with `target/reference/bin/python` — 59 tests OK, no skips.
- `python3 scripts/reference_versions.py check` — `reference pins consistent: Python 3.12, oci-cli 3.98.0, oci (SDK) 2.194.0`, exit 0. `bash -n scripts/doctor.sh scripts/ci.sh` OK; doctor's reference section reports `ok python3 3.12 (pinned reference Python)` (full doctor exit not claimed: cargo was not on that shell's PATH).
- Intentional failures before writing: `python3 scripts/extract-regions.py` with system Python (no OCI distributions) exits 1 with the clear pin error and `data/regions.txt` sha256 unchanged (`1e66348e…e0` before and after); `python3 scripts/fuzz.py --seed 42 --command 'compute instance list' --iterations 1` exits 2 via `parser.error` with the same clear message.
- Representative fixture reproduction: `target/reference/bin/python scripts/extract-regions.py` (reference venv: Python 3.12.3, oci-cli 3.98.0, oci 2.194.0) exits 0 and regenerates `data/regions.txt` byte-identical (same sha256, no git diff). All generation modules (`operations`, `extract`, `inventory`, `custom`, `generate`, `fuzz`, `compatibility_report`) import cleanly in the reference venv and `require_reference()` resolves `3.12 / 3.98.0 / 2.194.0`.
- Parity replay offline: `export PATH="$HOME/.cargo/bin:$PATH"; unshare -Urn bash -ec 'ip link set lo up; scripts/offline.sh env PATH="$PATH" TMPDIR="$PWD/target/tmp" ROCI_TEST_SOFTHSM="$HOME/workspace/tools/softhsm/usr/lib/softhsm/libsofthsm2.so" ROCI_PARITY_COMMAND="iam region list" cargo test --locked --profile fast --test parity replay_command -- --ignored --exact --nocapture'` — 1 passed, all `iam-region-list-*` cases PASS.

**Limitations.** No Rust code changed, so full CI/coverage (zero-uncovered gate) was not rerun; the parity evidence is one exact command replay, not the full manifest. The full generation suite was not rerun end-to-end (it would rewrite accepted data); evidence is module imports in the reference venv plus byte-identical `data/regions.txt` regeneration. The consistency check covers the enumerated active declarations; prose mentions and historical snapshots outside that list are intentionally unchecked.
