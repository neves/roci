# 75: Add machine-readable doctor results

**What to build:** Let automation consume stable diagnostic findings without parsing human messages.

**Blocked by:** [74 — Introduce roci doctor](74-doctor.md)

**Status:** resolved

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Render the same diagnosis result through a documented JSON mode. Include stable finding codes, severity, safe context, message and suggested action. Define ordering and status semantics.
2. Keep human output as the default and reserve stdout for valid structured output in JSON mode. Ensure formatting errors cannot be mistaken for healthy results.

## Scope boundaries

Do not duplicate checks or alter the upstream-compatible profile command.

## Acceptance criteria and verification

- [x] Parse JSON for healthy, warning and failing fixtures. Compare finding identities and exit statuses with equivalent human runs and validate deterministic ordering.
- [x] Use values requiring JSON escaping and synthetic secrets. Verify escaping, redaction and absence of progress text or duplicate diagnostics on stdout.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added machine-readable doctor results: `roci doctor --json` (also `--output json`, consistent with the global output convention; `--output table` is a usage error, exit 2, empty stdout). JSON renders the exact same `Report` as the human default (unchanged) as one document on stdout only: `status`, `profile`, `config-file`, `region`, `effective-region`, `auth-type`, `effective-auth-type`, and `findings` in deterministic check order, each with stable `severity`/`code`, redacted `message`, `action`, and optional `field`/`path`. All interpolated values pass through credential redaction before JSON escaping. A write/flush failure goes to stderr and exits 1 (never healthy); serialization of the plain-value document happens before any stdout write. Schema and exit semantics documented in `roci doctor --help`, README and `docs/compatibility.md`. No checks duplicated; `profile diagnose` untouched in this ticket.

Verification (offline loopback namespace, `scripts/offline.sh`, SoftHSM env set):
- `cargo test --locked --profile fast --test doctor --bin roci`: 45 bin + 8 doctor tests passed. New tests parse JSON for healthy, warning and failing fixtures; compare status, finding identities (severity+code) and exit codes against equivalent human runs; assert byte-identical deterministic reruns, empty stderr and no progress text (stdout parses as exactly one document); `--output json` byte-identical to `--json`.
- Escaping/redaction fixture: profile name `La"b\c` and a referenced path containing quotes, backslashes and an embedded `pass_phrase=<synthetic secret>` marker round-trip through JSON parsing with the secret redacted; synthetic secrets scanned absent from both streams.
- Intentional failure: broken-pipe test (healthy profile, 100k-char name, stdout closed) exits 1 with `could not write doctor result` on stderr; unit test covers the failing-writer path.
- Full manifest replay `cargo test --test parity manifest_status -- --exact`: 9575/9575 cases passed, 9247 verified leaves, 9397 pinned leaves.
- Coverage `bash scripts/coverage.sh` (whole workspace incl. parity corpus): exit 0, TOTAL 19860 lines / 1722 functions / 16815 regions, 0 uncovered (100.00%); `src/doctor.rs` and `src/profile_diagnose.rs` both 100%. First coverage run exposed 9 uncovered lines in the JSON write-failure paths; fixed via the broken-pipe/failing-writer tests and rerun green before committing.
- `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo fmt --all --check` clean.

Limitations: none for this ticket's criteria. JSON key naming follows the existing `profile diagnose` document conventions (kebab-case context keys).
