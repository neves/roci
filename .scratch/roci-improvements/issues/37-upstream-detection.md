# 37: Detect available upstream versions

**What to build:** Tell maintainers whether a stable upstream release newer than the accepted reference is available without altering the project.

**Blocked by:** [35 — Centralize reference version pins](35-reference-pins.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Read release metadata from the authoritative package source with bounded timeouts. Parse versions with package-version ordering and record available Python constraints and candidate identity.
2. Distinguish unchanged, newer, prerelease, withdrawn, incompatible and unknown results. Provide a stable machine-readable result for scheduling and a short human explanation.

## Scope boundaries

Do not install an upstream release or execute candidate code.

## Acceptance criteria and verification

- [x] Use recorded metadata with out-of-order versions, a newer prerelease, a withdrawn stable release and a supported stable release. Check deterministic selection.
- [x] Test malformed data, timeouts and unavailable metadata. Report uncertainty distinctly from no update and verify no pins or fixtures were modified.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `scripts/upstream_check.py` (`mise run upstream-check`, or `python3 scripts/upstream_check.py`): a read-only detector comparing the accepted oci-cli pin from `reference-versions.json` (via `scripts/reference_versions.py`, now also consistency-checked as a consumer) with PyPI JSON metadata fetched with a bounded timeout (default 10s, capped at 60s, 16 MiB response cap). Nothing is installed, no candidate code runs, and no pin or fixture is modified or auto-accepted. PEP 440 ordering (epoch, release, pre/post/dev, local) is implemented locally without the third-party `packaging` module; `requires_python` specifiers are evaluated against the pinned Python. Statuses: `unchanged`, `newer`, `prerelease`, `withdrawn` (yanked/removed, including a withdrawn accepted pin), `incompatible`, and `unknown` (malformed/timeout/unavailable, explicitly distinct from no-update). A supported stable release wins over other newer classifications; otherwise the highest newer version decides; all newer releases are listed with classifications. `--json` emits a deterministic schema_version 1 object including candidate identity (version, requires_python, per-file filename/SHA-256/yanked/upload time); default output is a short human explanation. `--metadata-file` replays recorded PyPI JSON. Exit codes: 0 unchanged, 10 newer, 11 prerelease, 12 withdrawn, 13 incompatible, 2 unknown, 1 local configuration error. Wired into `scripts/ci.sh`, `mise.toml`, and the README task table.

Verification (base revision d017f37, before commit):
- `python3 -m unittest discover -s scripts -p 'test_upstream_check.py'`: 27 tests OK. Recorded metadata with out-of-order versions, a newer prerelease (3.100.0rc1), a withdrawn stable (3.99.1) and supported stables selects 3.99.0 deterministically (byte-identical JSON on repeat); separate unchanged/prerelease/withdrawn/incompatible cases, partly-yanked and empty releases, PEP 440 ordering, and requires_python specifiers are covered. Malformed JSON/structure/version/specifier, timeout and unavailable fetchers all yield `unknown` with distinct error kinds; the recorded-file CLI test hashes the directory before/after and proves no files change.
- `python3 -m unittest discover -s scripts -p 'test_reference_versions.py'`: 16 tests OK; `python3 scripts/reference_versions.py check`: pins consistent.
- Real PyPI fetch (2026-12-16): `python3 scripts/upstream_check.py` reported `newer: oci-cli 3.99.0 ... supports Python 3.12; the pin was not changed`, exit 10; `--json` exit 10 with candidate files `oci_cli-3.99.0-py3-none-any.whl` (sha256 2900950e…) and `oci_cli-3.99.0.tar.gz` (sha256 1a8d8f55…), requires_python `>=3.6`. `git status` and the `reference-versions.json` hash were identical before and after both runs.
- Intentional failure: `--metadata-file` with malformed JSON reported `unknown` (malformed) with exit 2.

Limitations: only the oci-cli distribution is checked (the SDK pin is not), the pinned Python major.minor is evaluated as X.Y.0 against requires_python, and version parsing covers the PEP 440 subset PyPI publishes rather than every legacy spelling. `mise` is not installed in this environment, so the new mise task was not executed (its direct equivalent was); full CI/parity was not run because this is tooling-only with no Rust or fixture changes.
