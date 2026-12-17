# 80: Verify Roci extension compatibility

**What to build:** Show that Roci extensions remain discoverable while preserving the pinned OCI command surface and established error behavior.

**Blocked by:** [74 — Introduce roci doctor](74-doctor.md), [75 — Add machine-readable doctor results](75-doctor-json.md), [76 — Introduce shell completion generation](76-completion.md), [77 — Introduce command compatibility inspection](77-compatibility-command.md), [78 — Add offline command search](78-offline-search.md), [79 — Improve self-update diagnostics](79-update-diagnostics.md)

**Status:** resolved

**Type:** Verification

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Inventory extension names, aliases and help entries. Compare them against upstream canonical paths and exercise collisions, global flags, invalid arguments and nested help.
2. Run each extension through the packaged executable with temporary configuration. Document supported syntax, status semantics, offline behavior and the distinction between Roci features and upstream commands.

## Scope boundaries

Record final evidence and remaining platform gaps. Avoid adding further extensions during qualification.

## Acceptance criteria and verification

- [x] Replay the complete manifest and compare case and leaf classifications with the accepted baseline. Require unchanged upstream routing, output and request behavior.
- [x] Run extension success and failure cases including structured diagnostics and check-only update. Verify no extension shadows an OCI route or changes the upstream inventory counts.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Qualified the five Roci extensions (update, doctor, completion, compatibility, search-commands) without adding any new extension. Added tests/extensions.rs and a "Roci extensions" inventory table in docs/compatibility.md documenting syntax, offline behavior, exit-status semantics, and the distinction from pinned upstream commands.

Inventory/collision evidence: no extension name is a first word of any pinned leaf or a pinned leaf itself in data/commands.txt; the pinned inventory is unchanged at 9,397 leaves; the accepted compatibility snapshot header still reports pinned-leaves 9,397 with verified+partial+error-only+untested+missing = 9,397 and 9,397 classification codes. The upstream `search` service exists, which is why search is named `search-commands`. No aliases exist: `roci docter` keeps upstream unknown-command behavior (exit 2, "No such command 'docter'").

Packaged-executable cases (empty temporary home, offline suite): every extension's `--help` (and `--help <extension>` where dispatched after global scanning) exits 0 with its usage on stdout and empty stderr; `--bogus-flag` exits 2 with usage on stderr and empty stdout. Success/failure: doctor --json on an empty home exits 1 with a structured JSON error document; completion bash exits 0 printing the script, zsh exits 2 with empty stdout; compatibility iam region list exits 0 reporting verified; search-commands exact exits 0, no-match exits 1 with empty stdout, empty query exits 2; update --check through the fake-gh fixture exits 0 reporting availability without replacing anything. The temporary home is byte-empty afterwards (no writes). Global flags: `--profile DEFAULT doctor`, `doctor --profile DEFAULT`, and `--region us-ashburn-1 doctor --json` all reach doctor (exit 1 on empty home). Upstream behavior unchanged: `search --help` exit 2 with Usage: oci search on stderr, `iam region list --help` exit 0, root `--help` is the pinned OCI help; `update` dispatches only as the first argument, so `--profile DEFAULT update --help` is the upstream unknown-command error (documented).

Verification (offline wrapper, SoftHSM set): `cargo fmt --all --check` passed; `cargo clippy --locked --workspace --all-targets -- -D warnings` passed; `cargo test --locked --profile fast --test extensions` passed (5 tests). Full `scripts/coverage.sh` passed (exit 0) including complete manifest replay (manifest_status ok, so upstream routing/output/request classifications match the accepted baseline): TOTAL 20,652 regions / 1,782 functions / 17,463 lines, 0 missed (100.00%).

Limitations / remaining gaps: extensions are discoverable via README, docs/compatibility.md, and their own --help, but intentionally do not appear in the pinned root help or shell-completion candidates, which reproduce the upstream surface unchanged (adding them would break parity); update check-only packaged-executable case is Unix-only like the existing update suite, and no live GitHub/OCI endpoint was contacted (fake gh fixture, empty home); platform coverage beyond this Linux host remains with CI platform smoke.
