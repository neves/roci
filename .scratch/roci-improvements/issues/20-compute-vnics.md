# 20: Implement Compute list-vnics

**What to build:** Let users run compute instance list-vnics with the same request sequence and output as the pinned CLI.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Record the reference against temporary loopback data for multiple attachments, empty results and failed lookups. Determine how it resolves identifiers, orders results and handles supported pagination flags.
2. Register the custom path in Compute and reuse the shared engine for each observed request. Reproduce filtering, serialization and short-circuit rules from the traces.

## Scope boundaries

Avoid generalizing lookup behavior to unrelated Compute commands.

## Acceptance criteria and verification

- [x] Replay empty and populated responses, including multiple pages when supported. Compare signed targets, counts, order and rendered output.
- [x] Check missing parameters and an intermediate lookup failure. Assert the reference’s first error and that no later request occurs after a terminal failure.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `compute instance list-vnics` in the Compute crate (`crates/compute/src/list_vnics.rs`), executed through the shared CLI-engine request path via new `VnicsAdvance` execution hooks; the executable only forwards the hooks to `roci-compute`. Tested revision: based on `06ce165` plus this change (the commit carrying this Answer).

Reference evidence: installed the pinned reference user-locally (`python3.12 -m venv target/reference`, `pip install oci-cli==3.98.0 oci==2.194.0`) and captured 48 invocations against a temporary loopback fixture server with temporary credentials (the `scripts/fuzz.py` harness), independently of Roci. 45 captures are recorded as parity cases in `tests/cases/compute-instance-list-vnics.json` (manifest key `compute instance list-vnics`, registered in `data/local-commands.txt` following the volume-attachment-list convention; no `data/custom-routes.txt`/`data/operations.json` entry, as those cover generated delegates and operations-registry commands). The remaining captures verified that the shared pagination fixes below also match a generated list (`compute vnic-attachment list --all --limit 0`, `--limit -1`) and `compute volume-attachment list --all --limit 0`.

Behavior, as captured:
- Validation before authentication, in reference order: `--all` with a nonzero `--limit` fails with `UsageError: If you provide the --all option you cannot provide the --limit option`; then missing/empty `--compartment-id` and `--instance-id` fails with `UsageError: --compartment-id or --instance-id must be provided` (exit 1, no request). `-c` is accepted for `--compartment-id`.
- Without a compartment, `GET /20160918/instances/{instanceId}` resolves the compartment (a null compartment is omitted from the next query); with both IDs no instance read occurs. Then `GET /20160918/vnicAttachments` with `availabilityDomain`, `compartmentId`, `instanceId`, `limit`, `page` in that order (empty `instanceId=` is sent as provided) and `Accept: application/json, application/x-json-stream`.
- Pagination follows the pinned helpers: `--all` follows `opc-next-page` at `--page-size` (ignored when 0 or without `--all`/`--limit`), `--limit N` fetches up to N attachments across pages shrinking the page limit, truncates before filtering, and a final `opc-next-page` still renders the pagination warning and `opc-next-page` envelope field. `--all --limit 0` is accepted and sends `limit=0` on every page; `--limit 0` fetches once and renders no VNICs; a negative limit slices like the reference (`rows[:limit]`).
- Each `ATTACHED` attachment, in order, is read with `GET /20160918/vnics/{vnicId}` (Virtual Network); non-ATTACHED attachments are skipped without a request. A 404 prints `Either VNIC with ID … does not exist or you are not authorized to access it.` to stderr and continues; any other failure aborts with the reference `ServiceError` and no later request or output. A null/empty/whitespace `vnicId` fails in sequence with `ValueError: Parameter vnicId cannot be None, whitespace or empty string` (after earlier reads and any 404 message); a numeric ID is read as its decimal form.
- Rendered output is the collected VNIC list (JSON, `--query`, and `--output table` captured). An empty result prints nothing on stdout and `No VNICs found for this instance…` or `No VNICs found under this compartment…` on stderr depending on a non-empty `--instance-id`, before any pagination warning.
- Shared-engine fixes the captures required, each also verified against generated/custom lists: `--all --limit 0` page sizing, negative-limit slicing, and `ServiceError` `request_endpoint` without the query string (SDK behavior).

Verification (offline, loopback-only namespace, `scripts/offline.sh`, SoftHSM configured):
- `cargo test --locked -p roci-compute`: 7 passed. `cargo test --locked --profile fast -p roci-compute -p roci-cli-engine`: 7 + 55 passed; `--test version`: 9 passed.
- `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings`: clean.
- Parity replay `ROCI_PARITY_COMMAND='compute instance list-vnics' … --test parity replay_command`: all 45 cases PASS (signed targets, request counts/order, stdout, stderr, exit codes); `compute volume-attachment list` replay: 5 PASS.
- Full `manifest_status` replay: 9,486 of 9,486 cases passed; 9,247 verified leaves, 2 error-only, 6 engine features, 148 of 9,397 pinned leaves without a manifest entry.
- `scripts/coverage.sh`: zero missed lines, functions, and regions (an initially missed region — 404 skip followed by an invalid VNIC ID — got its own captured case and fix before the final run).
- `docs/compatibility.md` known-differences no longer lists this command as unimplemented (the snapshot counts there still describe `c74d97b`).

Limitations: the embedded help text still shows `--compartment-id` without `-c` (the shortcut is added by the pinned CLI's final command processor after the parameter/help capture; this affects other Compute commands too and was left as-is, while `-c` itself is accepted for this command). Real OCI service behavior was not tested; all evidence is loopback fixtures against the pinned reference. Not pushed.
