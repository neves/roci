# 21: Implement Rover IMAGE workload validation

**What to build:** Give Rover IMAGE users reference-compatible validation failures before attempting unnecessary export or workload changes.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Record the pinned IMAGE callback with missing, blank, conflicting and malformed inputs. Compare with BUCKET handling to find the exact point at which validation diverges.
2. Implement only the observed IMAGE checks at that point. Preserve existing valid-input behavior until 22 and retain the current BUCKET path.

## Scope boundaries

Leave successful IMAGE export and node updates to 22.

## Acceptance criteria and verification

- [x] Replay each invalid invocation and compare exit status, both output streams, prompt order and any permitted lookups.
- [x] Combine two invalid inputs to prove error precedence. Check that rejected inputs do not start export or node mutation and rerun the BUCKET fixtures.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented Rover IMAGE workload validation for `rover node add-workload` in `src/rover/add_workload.rs`, at the exact divergence point the pinned callback uses: the node is read first (`GET /20201210/roverNodes/{nodeId}`), then the callback branches on `--type`. Tested revision: based on `3b95580` plus this change (the commit carrying this Answer).

Reference evidence: captured the pinned reference (oci-cli 3.98.0 / oci 2.194.0, Python 3.12, installed user-locally at `target/reference`) against a temporary loopback fixture server with temporary credentials, independently of Roci, for missing, empty, blank (spaces and tab), conflicting, malformed, duplicate and mixed-case inputs, with and without `--force`, plus BUCKET comparisons and node-lookup failure. 20 captures are recorded as parity cases in `tests/rover-add-workload.json`, replayed by `rover_node_add_workload_image_validation_matches_recorded_cases` in `tests/parity.rs` (the leaf already has a generated manifest case, so these follow the supplementary-case convention of `tests/object-listing.json` rather than a duplicate manifest key).

Behavior, as captured:
- `--type IMAGE` (case-insensitive, last duplicate wins) with a missing or empty `--image-id` fails after the node read with exit 1, empty stdout and `UsageError: Parameter image-id cannot be whitespace or empty string` on stderr. No prompt is shown without `--force`, and no export or node mutation starts: the only request is the node read, even when the node has existing workloads or no compartment.
- A whitespace-only `--image-id` passes that check in the reference and is then rejected with `UsageError: Image not authorized or not found` (stderr, exit 1, node read only); Roci reproduces that rejection locally at the same point.
- Conflicting options are not rejected by the reference: `--bucket-name` is ignored for IMAGE (missing/empty image ID still fails with the image error, proving precedence when both are invalid), and `--image-id` is ignored for BUCKET. A node-read failure (404) precedes IMAGE validation and surfaces as the reference `ServiceError`.
- Malformed but non-blank image IDs (for example `x`, `not-an-ocid`, a leading-space value) are not rejected locally by the reference; they proceed into image resolution/export, whose client does not use the loopback endpoint, so those captures timed out in the offline namespace after the node read. That execution path is ticket 22, so a non-blank image ID preserves the existing Roci behavior until then.
- BUCKET handling is retained, including the generated success fixture and workload merging. The one correction at the shared branch point: missing/empty `--bucket-name` now reports on stderr like the reference instead of stdout; the existing parity test expectation was updated to the captured stream.

Verification (offline, loopback-only namespace, `scripts/offline.sh`, SoftHSM configured):
- `cargo test --locked --profile fast --bin roci rover::add_workload`: 5 passed.
- `cargo test --locked --profile fast --test parity rover_node_add_workload`: 2 passed, replaying all 20 recorded cases (exit status, both streams, prompt absence/order via stdin, signed node read, and no later request) plus the existing BUCKET read-then-update test.
- `ROCI_PARITY_COMMAND='rover node add-workload' cargo test --locked --profile fast --test parity replay_command -- --ignored --exact`: generated BUCKET case PASS.
- Full `manifest_status` replay: 9,486 of 9,486 cases passed; 9,247 verified leaves, 2 error-only, 6 engine features, 148 of 9,397 pinned leaves without a manifest entry.
- `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings`: clean. An intentional-failure check confirmed the replay comparison detects a corrupted expected stderr.
- `scripts/coverage.sh`: zero missed lines, functions, and regions.

Limitations: successful IMAGE export and node updates remain ticket 22, so a valid IMAGE invocation still keeps the pre-existing behavior (bucket-name error without a bucket, BUCKET body with one) rather than the reference export flow. The cluster leaves (`rover standalone-cluster add-workload`, `rover station-cluster add-workload`) were captured for comparison — the reference validates the same way after reading the cluster — but they remain unimplemented in Roci (exit 3) and were left untouched, since ticket 22 covers node execution only. Pre-existing BUCKET divergences outside this ticket were retained and not recorded as cases: a whitespace-only bucket name is accepted by the reference but rejected by Roci, a node without a compartment is accepted by the reference with a null compartment, an empty/blank `--node-id` is rejected by the reference before any request, and the reference prompts twice before a non-`--force` BUCKET update where Roci does not prompt. Real OCI service behavior was not tested; all evidence is loopback fixtures against the pinned reference. Not pushed.
