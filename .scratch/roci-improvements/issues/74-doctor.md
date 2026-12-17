# 74: Introduce roci doctor

**What to build:** Give end users a local command that explains common configuration and authentication setup problems without contacting OCI.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Trace the existing profile diagnosis flow. Reuse its checks for effective profile, configuration discovery, referenced files and authentication inputs, preserving the original command’s output.
2. Register the extension separately from pinned OCI routes. Provide concise findings, remediation and documented status semantics without displaying credentials or attempting authentication.

## Scope boundaries

Keep development dependencies in 11 and structured output in 75.

## Acceptance criteria and verification

- [x] Run against temporary valid, missing, malformed and inherited profiles. Check explicit profile overrides, inaccessible referenced files and deterministic output.
- [x] Assert no external requests or configuration writes, scan both streams for synthetic secrets and replay existing profile diagnostics unchanged.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `roci doctor` as a local extension registered in `src/main.rs` separately from the pinned OCI routes (like `roci update`; not added to `data/inventory.tsv`/`commands.txt`, so parity inventory counts are unchanged). `src/profile_diagnose.rs` was refactored to expose `diagnose() -> Diagnosis` (effective profile, config discovery incl. fallback, referenced files, auth inputs, stable finding codes) with `profile diagnose` rendering rebuilt from it unchanged; doctor (`src/doctor.rs`) renders concise context + findings with per-code remediation, adds a referenced-file readability check (`credential_file_unreadable`, open-only, reads no credential material), turns config load failures into `config_not_found`/`config_unreadable` error findings, redacts every interpolated value, and displays no credential values. Exit status documented in `--help`, README and `docs/compatibility.md`: 0 ok/warning, 1 error findings, 2 usage. No network/auth/write paths exist in the command.

Verification (offline loopback namespace, `scripts/offline.sh`, SoftHSM env set; baseline before: `roci doctor` exited 2 "No such command 'doctor'"):
- `cargo test --locked --profile fast --test doctor --bin roci`: 44 bin + 4 doctor tests passed. `tests/doctor.rs` covers temp valid profile with explicit `--profile` override, inherited DEFAULT fields, missing config, malformed config, missing profile, missing and chmod-000 referenced key files, warning status exiting 0, help/usage exit codes, byte-identical deterministic reruns, config file unchanged after runs, and synthetic-secret scans of both stdout and stderr (secrets in user/tenancy/fingerprint/pass_phrase/key contents never appear).
- Exact replay `ROCI_PARITY_COMMAND="profile diagnose" cargo test --test parity replay_command -- --ignored --exact`: 3/3 cases passed (healthy, region-env-override, missing-profile), proving original output unchanged.
- Full manifest replay `cargo test --test parity manifest_status -- --exact`: 9575/9575 cases passed, 9247 verified leaves, 9397 pinned leaves (dispatch touched).
- `cargo clippy --locked --profile fast --all-targets -- -D warnings`: clean. `cargo fmt --all` applied. `--test inventory`: passed.
- Manual smoke: valid temp profile printed `roci doctor: ok` exit 0; missing config printed `config_not_found` with remediation exit 1.

Limitations: structured/JSON output is ticket 75. A config file that exists but is unreadable is reported through the shared loader's "Config file not found" message (code `config_not_found`), matching existing `profile diagnose` behavior. Coverage gate runs once after ticket 75 per plan; not run for this ticket alone.
