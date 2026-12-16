# 39: Build isolated candidate reference environments

**What to build:** Let maintainers compare an explicitly selected candidate CLI and SDK with the accepted reference in the same checkout.

**Blocked by:** [36 — Automate pinned reference installation](36-reference-install.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Parameterize the reference installer with validated candidate versions and use separate storage keyed by interpreter and package versions. Keep accepted defaults immutable.
2. Resolve each interpreter and CLI explicitly. Record actual installed versions, dependencies and setup outcome in candidate metadata before allowing comparisons.

## Scope boundaries

Only environment preparation may use external package downloads. Keep candidate test traffic isolated.

## Acceptance criteria and verification

- [x] Create two isolated environments and alternate version and help invocations. Confirm each uses its own packages regardless of shell activation.
- [x] Request an incompatible pair and simulate a failed installation. Verify the supported environment, pins and tracked files remain unchanged.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base `b684387`. `scripts/reference_install.py` now provisions an isolated candidate with `--candidate-oci-cli X.Y.Z --candidate-sdk X.Y.Z` (both required, exact pins only, accepted pair rejected; Python still from `reference-versions.json`, which candidate mode never writes). Default storage is keyed by interpreter and packages under ignored `target/reference-candidates/py<python>-oci-cli-<cli>-sdk-<sdk>`; `--venv` may relocate it, but a target overlapping accepted `target/reference` is refused. A non-matching candidate is always rebuilt in staging and swapped in only after verification (never repaired in place), and pip's resolver enforces CLI/SDK pair compatibility from package metadata. Setup outcome is recorded atomically in `<venv>.candidate.json` beside the venv: requested/accepted versions, explicitly resolved interpreter and `oci` entry point, actual Python, distributions and full dependency list, `--version`/`--help` verification (the only candidate execution preparation performs), and `ready`/`failed` outcome with error. Comparisons gate on `require_candidate_ready()` / the candidate `--check` form, which re-probes the explicit interpreter/CLI and refuses missing, failed or drifted metadata; `--check` writes nothing. README documents the flow; `scripts/ci.sh` now also runs `test_reference_install.py`. No candidate is ever auto-accepted as a pin.

Verification (exact):
- PyPI metadata (not guessed): `oci-cli 3.99.0` requires `oci==2.195.0`, `requires_python >=3.6`.
- `python3 scripts/reference_install.py --candidate-oci-cli 3.99.0 --candidate-sdk 2.195.0` created `target/reference-candidates/py3.12-oci-cli-3.99.0-sdk-2.195.0` (Python 3.12.3, oci-cli 3.99.0, SDK 2.195.0); metadata `ready`, 36 recorded dependencies, version output `3.99.0`, help 25782 bytes sha256 `c7ff02f2…29e9`. Rerun reported `(reused)`; candidate `--check` and accepted `--check` both passed.
- Alternated explicit `bin/oci --version`/`--help` for accepted vs candidate under each other's shell activation (`source …/bin/activate` both ways): versions alternated 3.98.0/3.99.0 correctly regardless of `VIRTUAL_ENV`; explicit interpreters reported their own prefix with 3.98.0/2.194.0 vs 3.99.0/2.195.0. Top-level `--help` text is byte-identical between the two releases (same sha256), so help isolation is shown by exit status/recorded hash, not differing text.
- Incompatible pair `--candidate-oci-cli 3.99.0 --candidate-sdk 2.194.0`: exit 1, pip `ResolutionImpossible`, no venv left, metadata recorded `failed` with `actual: null`, candidate `--check` exit 1.
- Simulated failed install (disposable `/tmp` venv, `PIP_INDEX_URL=http://127.0.0.1:9/simple`, retries 0): exit 1, only `candidate.candidate.json` (`failed`) remained; disposable dir and the incompatible-pair metadata were cleaned up afterwards. The ready 3.99.0 candidate remains in ignored `target/` with its metadata for ticket 40.
- Unchanged across incompatible + failed attempts: `reference-versions.json` sha256 `32c68a34…a05a`, accepted `pip list --format=json` sha256 `f26d7c4a…84b3`, accepted `oci --version` 3.98.0, `git status --porcelain` and `git diff` hashes identical before/after (only this ticket's intended tracked edits).
- `python3 -m unittest discover -s scripts -p 'test_*.py'`: 128 tests OK (1 skipped), including 11 new candidate tests (validation, keyed storage, ready metadata + gate, reuse/check-writes-nothing, missing/failed/drifted metadata, incompatible pair, failed rebuild preserving previous candidate, accepted-overlap refusal, paired-flag and missing-env CLI exits) with a fake runner; `python3 scripts/reference_versions.py check` passed.

Limitations: real installs exercised on POSIX only (Windows `Scripts/oci.exe` layout is handled in code but not run here); full Rust CI was not run for this Python-tooling-only change; no candidate command beyond `--version`/`--help` was executed, and no comparison traffic was sent anywhere.
