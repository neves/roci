# 40: Compare command inventories

**What to build:** Identify added, removed and rerouted commands between the accepted and candidate references.

**Blocked by:** [39 — Build isolated candidate reference environments](39-candidate-environment.md)

**Status:** resolved

**Type:** Reporting

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Run the existing inventory extraction under each explicit interpreter against isolated output locations. Preserve canonical paths, aliases, routing classification and version metadata.
2. Join on exact canonical command paths and compare route metadata separately. Reject duplicate paths and avoid inferring renames from similar names.

## Scope boundaries

Leave option-level differences to 41 and keep the accepted inventory untouched.

## Acceptance criteria and verification

- [x] Compare synthetic inventories containing additions, removals, a route change and reordered inputs. Verify stable machine-readable output and totals.
- [x] Compare an environment to itself for an empty diff. Check a failed extraction cannot be interpreted as mass command removal.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base `bf0ad05`. `scripts/inventory.py` now also extracts an isolated inventory for comparison: `--discover` discovers services from the running environment itself (root Click group plus dynamic-loader `service_mapping`, so a candidate-only service is found and nothing is asserted against the accepted `data/commands.txt`; a mapping entry registering no root command, e.g. `occ`, contributes no leaves as in `scripts/extract.py`), `--output` writes atomically to an isolated path, `--expect-oci-cli/--expect-sdk` (paired, validated via `candidate_versions`) gates on an explicit candidate pair instead of the accepted pins and refuses to write `data/inventory.tsv`, and `--metadata-output` records interpreter/Python/CLI/SDK versions and command count beside the TSV. Duplicate or empty extraction results are rejected before writing; no-argument behavior is unchanged (accepted pins, `commands.txt` leaf-set assertion, `data/inventory.tsv`). New `scripts/inventory_diff.py` compares accepted vs candidate: environment mode gates the accepted side on the exact pins (`install(check_only=True)`) and the candidate on `require_candidate_ready`, runs the existing extraction under each explicit `bin/python` (clean env, isolated `HOME`, never shell activation) into `target/inventory-diff/<accepted>-vs-<candidate>/`, and joins on exact canonical paths with route metadata (`kind/callback/spec/client/operation/verb/response/reason`) compared separately — added/removed records carry full route metadata, rerouted records carry per-field accepted/candidate changes, and renames are never inferred (a rename is one removal plus one addition). Output is stable JSON (`schema_version` 1: both sides' version metadata, reconciled totals, sorted records, input-order independent; `--format text`, atomic `--output`); file mode (`--accepted-inventory/--candidate-inventory` plus optional metadata sidecars, count-validated) compares already-extracted inventories, and pointing the accepted side at a candidate (`--accepted-venv/--accepted-oci-cli/--accepted-sdk`) compares an environment to itself. Exit 0 means a comparison was produced (empty or not); a failed extraction (stale outputs removed first; nonzero exit, missing/empty/duplicate/malformed inventory, or metadata not matching the gated side) exits 2 and emits no diff, so it cannot be read as mass removal. `inventory_diff.py` joined the `reference_versions` consumer check; `scripts/ci.sh` runs the new tests; README documents the flow. The candidate is never auto-accepted and option-level differences remain ticket 41.

Real accepted-vs-candidate comparison (accepted oci-cli 3.98.0/SDK 2.194.0 vs candidate 3.99.0/2.195.0, both Python 3.12.3): **added 28, removed 19, rerouted 0, unchanged 9,378** (9,397 → 9,406 leaves). Added: 16 `capacity-management demand-signal …` (e.g. `demand-signal notification-config list`, `demand-signal occm-capacity-move-request request-capacity-move`, plus custom-callback `notification-config create/delete/get/update` and `test-notification send`), 11 `jms …` (`jms label assign/create/delete/export/get/import/list/unassign/update`, `jms task-schedule create-/update-task-schedule-export-data-task-details`), and `fleet-software-update release-version list`. Removed: all 19 are `capacity-management` internal leaves (e.g. `internal-demand-signal internal-occm-demand-signal get/list/update`, `occ-capacity-request patch-internal`, `occ-overview-collection list-internal-namespace-occ-overviews`) — reported as removals plus separate additions, with no rename inferred between the internal and demand-signal surfaces. No surviving command changed route metadata. Full diff and both isolated inventories/metadata are in ignored `target/inventory-diff/oci-cli-3.98.0-sdk-2.194.0-vs-oci-cli-3.99.0-sdk-2.195.0/` (`diff.json`, `accepted.tsv`, `candidate.tsv`; candidate inventory sha256 `896b027b…0d14dd`).

Verification (exact, all before commit):
- `unshare -Urn bash -ec 'ip link set lo up; python3 scripts/inventory_diff.py --candidate-oci-cli 3.99.0 --candidate-sdk 2.195.0 --output target/inventory-diff/oci-cli-3.98.0-sdk-2.194.0-vs-oci-cli-3.99.0-sdk-2.195.0/diff.json'` (loopback-only, ~1m45s): exit 0, totals above. The extracted accepted inventory is byte-identical to recorded `data/inventory.tsv` (`cmp` clean, sha256 `36afaacc…a45818`), proving discovery extraction reproduces the accepted inventory.
- Self-diff of the real candidate inventory against itself (file mode with metadata sidecars, `--format text`): added 0, removed 0, rerouted 0, unchanged 9,406. File mode over the two extracted inventories reproduces the environment-mode diff exactly (minus inventory paths).
- Failure guards, real interpreters: candidate `inventory.py --expect-… --output data/inventory.tsv` refused (exit 1, accepted file untouched); candidate extraction without `--expect-…` failed the accepted-pin gate (exit 1, no output file); `inventory_diff.py` with a nonexistent `--candidate-venv` exited 2 and wrote no diff. Synthetic failed/empty/metadata-mismatched extractions are covered in unit tests (stale output dropped, pre-existing `--output` left byte-identical).
- Accepted regeneration regression: `target/reference/bin/python scripts/inventory.py` (no arguments) rewrote `data/inventory.tsv` with identical sha256 and no git change under `data/`; `data/commands.txt` and `reference-versions.json` hashes also unchanged throughout.
- `python3 -m unittest discover -s scripts -p 'test_inventory_diff.py'`: 18 tests OK (synthetic additions/removals/route change/reordered inputs with stable JSON and totals, no-rename-inference, self-diff, duplicate/empty/malformed rejection, failed-extraction cases, explicit-interpreter command shape, file mode and CLI guards). Full suite `python3 -m unittest discover -s scripts -p 'test_*.py'`: 146 tests OK (1 skipped). `python3 scripts/reference_versions.py check`: consistent.

Limitations: extraction inherits `inventory.py`'s static callback/SDK routing audit (no leaf command is executed, so behavior/option changes are invisible here — ticket 41); upstream command aliases are user rc-file aliases resolved at invocation (`oci_cli.aliasing`), not built-in Click-tree entries, so the inventory records canonical paths only, as before; real extraction was exercised on POSIX only (fork pool, as the existing extraction already required); full Rust CI was not run for this Python-tooling-only change (no Rust files touched, so the coverage gate is unaffected). The candidate remains unaccepted in ignored `target/` for ticket 41.
