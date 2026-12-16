# 22: Implement Rover IMAGE workload execution

**What to build:** Complete the valid IMAGE workflow so a user can register an image workload with the same behavior as the pinned CLI.

**Blocked by:** [21 — Implement Rover IMAGE workload validation](21-rover-image-validation.md)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Capture image resolution, export, any polling and the final node update against loopback services. Record intermediate identifiers, defaults and how existing workloads are merged.
2. Reuse the existing node update operation. Carry only reference-observed values between steps and stop at each observed terminal failure without introducing extra mutation retries.

## Scope boundaries

Use simulated export endpoints only. Do not change other Rover operations.

## Acceptance criteria and verification

- [x] Compare an empty node and a node with multiple existing workloads. Verify signed request sequence, body fields, workload ordering and output.
- [x] Inject lookup, export and update failures separately. Verify subsequent side effects and errors match the reference, then replay both IMAGE and BUCKET cases.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented Rover IMAGE workload execution for `rover node add-workload`. The callback is now a state machine (`src/rover/add_workload.rs`) driven by the shared engine (`crates/cli-engine/src/client.rs`): read the node, resolve the image, prompt, export it, prompt again, then update the node. Tested revision: based on `79f872b` plus this change (the commit carrying this Answer).

Reference evidence: captured the pinned reference (oci-cli 3.98.0 / oci 2.194.0, Python 3.12, `target/reference`) independently of Roci, in a loopback-only namespace with temporary credentials. The pinned callback clears `--endpoint` for its Compute clients, so image resolution and export always target `https://iaas.<region>.oraclecloud.com` (or `https://iaas.r1.oracleiaas.com` for `r1.*` regions); the capture mapped those hosts to loopback in `/etc/hosts` and terminated TLS locally with a temporary CA passed via `--cert-bundle`, while the Rover calls used a loopback `--endpoint`. 32 new captures are recorded in `tests/rover-add-workload.json` (52 cases total), replayed by `rover_node_add_workload_image_validation_matches_recorded_cases`.

Behavior, as captured:
- Sequence: `GET /20201210/roverNodes/{nodeId}`, `GET /20160918/images/{imageId}`, `POST /20160918/images/{imageId}/actions/export`, `PUT /20201210/roverNodes/{nodeId}`. No polling. The export body is `{"destinationType": "objectStorageUri", "destinationUri": "<imageExportPar><displayName without spaces>_<imageId>.oci"}` and the response `opc-work-request-id` header becomes the new workload's `workRequestId`.
- The new IMAGE workload (`workloadType`, `id`, space-stripped `name`, integer `size` from `sizeInMBs`, image `compartmentId`, `workRequestId`) precedes existing workloads, which keep their order and known string fields; unknown and null fields drop out. Empty, absent and multiple existing workloads were compared.
- Every image-lookup failure (404, redirect, null reply, unconvertible size or datetime) becomes `UsageError: Image not authorized or not found` with no export or update. Export and update failures surface as the reference `ServiceError` (`export_image`/`compute`, `update_rover_node`/`rover_node`) and stop the flow; a missing `opc-work-request-id` header is `KeyError: 'opc-work-request-id'` after export, before update.
- Without `--force` there are two prompts: the yellow workload confirmation (sorted, indented JSON) before export and the generated update warning after export, so declining the second still exports. Declining the first prints `Aborting workload selection for Rover Cluster`; both declines and EOF end with `Abort: ` on stderr and exit 1. Invalid answers reprompt after `Error: invalid input`.
- A workload ID already attached is rejected after image resolution and before prompting or export. Missing `imageExportPar` or image `displayName`, a null node reply, and non-string existing workload fields reproduce the reference `TypeError`/`AttributeError` messages, the last after export at update serialization. A non-UTF-8 node reply reproduces the Python `UnicodeDecodeError` message.
- The shared callback path also gives BUCKET the duplicate check and both prompts it previously lacked; BUCKET success, duplicate and prompt cases replay alongside IMAGE. Node replies now render `node-workloads` entries with the SDK model's kebab-case fields and nulls, which the update output requires.

Verification (offline, loopback-only namespace, `scripts/offline.sh`, SoftHSM configured):
- `cargo test --locked --profile fast --bin roci rover::add_workload`: 14 passed.
- `cargo test --locked --profile fast --test parity rover_node_add_workload`: 2 passed, replaying all 52 recorded cases (exit status, both streams, prompts via stdin, signed request sequence and bodies, and no request after each injected failure) plus the existing BUCKET read-then-update test.
- `ROCI_PARITY_COMMAND='rover node add-workload' cargo test --locked --profile fast --test parity replay_command -- --ignored --exact`: generated BUCKET case PASS.
- Full `manifest_status` replay: 9,486 of 9,486 cases passed; 9,247 verified leaves, 2 error-only, 6 engine features, 148 of 9,397 pinned leaves without a manifest entry.
- `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings`: clean.
- `scripts/coverage.sh`: zero missed lines, functions, and regions.

Limitations: with an explicit `--endpoint`, Roci also sends the Compute image calls to that endpoint (the existing work-request polling convention), where the reference ignores it and uses the regional iaas host; without an explicit endpoint Roci switches to the Compute domain for the resolved region, including the fixed `r1` host, and restores the Rover origin for the update. A config-file `endpoint` is ignored by both. The cluster leaves (`rover standalone-cluster add-workload`, `rover station-cluster add-workload`) remain unimplemented (exit 3) and untouched. Pre-existing BUCKET divergences retained: a whitespace-only bucket name is accepted by the reference but rejected by Roci, a node without a compartment is accepted by the reference with a null compartment, and an empty/blank `--node-id` is rejected by the reference before any request. Retry behavior follows the shared sender (GET retries, export/update do not), where the SDK also retries some 5xx mutations. Real OCI service behavior was not tested; all evidence is loopback fixtures against the pinned reference. Not pushed.
