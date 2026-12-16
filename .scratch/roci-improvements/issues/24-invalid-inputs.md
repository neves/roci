# 24: Expand unsupported-input parity testing

**What to build:** Catch validation drift for unknown options, malformed values and conflicting flags across generated and custom commands.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Select a small table of representative paths and capture missing values, invalid enumerations, mutually exclusive flags and unknown command combinations from the pinned CLI.
2. Include cases with two simultaneous faults and record which validation wins. Snapshot temporary files and the fixture request log alongside status and output.

## Scope boundaries

Keep the corpus targeted. File unrelated behavioral fixes separately.

## Acceptance criteria and verification

- [x] Replay every row through the normal parity harness. Confirm exact diagnostics and absence of unexpected requests, prompts and writes.
- [x] Demonstrate a changed diagnostic and an unexpected request each fail independently. Promote reproducible failures without editing reference output to match Rust.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added a targeted invalid-input parity corpus and fixed the validation drift it exposed. Tested revision: based on `8b3678e` plus this change (the commit carrying this Answer).

Reference evidence: captured the pinned reference (oci-cli 3.98.0 / oci 2.194.0, Python 3.12, installed user-locally at `target/reference`) independently of Roci, in a loopback-only namespace with temporary credentials, a loopback fixture endpoint supplied via `OCI_CLI_ENDPOINT` (so recorded argv stays exact, including missing-value rows), empty stdin, and snapshots of the temporary home/working directory and the fixture request log for every invocation. 40 captures are recorded in `tests/cases/invalid-inputs.json`, registered as the `invalid-inputs` engine suite in `tests/cases/manifest.json` (and required by `manifest_status`), and replayed through the normal parity harness. The table covers generated and custom/local paths: missing required options, missing option values (including a following global flag), invalid leaf and global enumerations, `--all`/`--limit` and `--dry-run`-without-`--empty` conflicts, unknown options, unknown service/resource/leaf/group-option, extra positionals (singular and plural), a flag given a value, and two simultaneous faults (unknown+missing, global-enum+unknown in both orders, mutual+missing, invalid-int+missing, extra+unknown, extra+invalid-int, global-enum+help, auth/timeout/propagation/retry-conflict+unknown, and two global enums). Every row records the exact exit status, stdout and stderr, an empty expected request log, and replay additionally asserts the temporary home and working directory (seeded with a sentinel file) are unchanged, so unexpected requests, prompts and writes fail the case.

Validation drift found and fixed (each clearly in scope for this ticket; reference output was never edited to match Roci):
- Unknown commands blamed the first word (`No such command 'iam'`). Now the first unknown word under the longest known group is blamed, with the group usage line, a close-match suggestion when one exists, stdout plus the interactive-mode tip for group diagnostics, and stderr without the tip at the root. Root suggestions reproduce the reference's dynamic loading: only built-ins, the eagerly loaded `iam`, and the first service named in argv are candidates (`bogus-service` gets no suggestion, `ian` suggests `iam`, `comput compute` suggests `compute`).
- Invalid global option values (`--output`, `--auth`, `--enable-propagation`, timeouts/`--max-retries`, and the `--no-retry`/`--max-retries` conflict) were validated after leaf parsing, so leaf faults won. They are now validated before command dispatch (after the eager `--version`), in reference declaration order (auth before output before propagation before integers), and `--enable-propagation` errors go to stderr like the reference instead of stdout with the tip. This also makes invalid globals fail for `profile`/`setup` and before `--help`/template generation, as captured.
- Unexpected positional arguments failed immediately, beating later unknown options and value conversions and reporting only the first. They are now deferred until after option parsing and conversion, reported together with the plural form, still before missing-required errors, and `--help` wins over them as captured.

Intentional-failure proof: permanent tests `invalid_input_changed_diagnostic_fails` (corrupted expected stderr fails with `stderr mismatch`) and `invalid_input_unexpected_request_fails` (a valid request-making argv against the empty expected log fails with `unexpected request log`) pass, and a temporary mutation of one recorded stderr in `tests/cases/invalid-inputs.json` made `ROCI_PARITY_COMMAND="invalid-inputs" ... replay_command` fail with `gen-missing-required: stderr mismatch` before being reverted.

Verification (offline, loopback-only namespace, `scripts/offline.sh`, SoftHSM configured, `PATH="$HOME/.cargo/bin:$PATH"`):
- `cargo test --locked --profile fast --test parity invalid_input -- --nocapture` — 3 passed, replaying all 40 recorded cases.
- `ROCI_PARITY_COMMAND="invalid-inputs" cargo test --locked --profile fast --test parity replay_command -- --ignored --exact --nocapture` — passed, 40 PASS lines.
- `cargo test --locked --profile fast -p roci-cli-engine` — 58 passed.
- `cargo test --locked --profile fast --test request_id` — 2 passed, and the `setup_bootstrap_reports_an_invalid_global_timeout` setup test passes with its expectation updated to the captured exit-2 stderr form.
- Full `manifest_status` replay — 9575 of 9575 cases passed, 0 remaining; 9247 verified leaves, 0 request-only, 2 error-only, 7 engine features, 0 untested; 9397 pinned leaves, 148 without a manifest entry.
- `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` — clean.
- `scripts/coverage.sh` — exit 0; TOTAL 19156 regions / 0 missed, 1663 functions / 0 missed, 16221 lines / 0 missed (100.00%).

Recorded but not fixed (unrelated behavior, filed here for a follow-up rather than changed in this ticket): `iam user list` defaults `--compartment-id` to the config tenancy in the reference (`--all --limit 0` sends `GET /20160918/users?compartmentId=<tenancy>&limit=0`; Roci reports the missing option), and `os bucket list --all --limit 5` / `os object list --all --limit 5` send a namespace lookup (`GET /n`) before the missing-option error in the reference (Roci errors without a request; the `os object list` missing-option stream also differs in that combination).

Limitations: the corpus is deliberately targeted, not exhaustive; root suggestion candidates approximate the reference's dynamic service loading from the entered command words, so a service named only inside an option value would not be suggested. Real OCI service behavior was not tested; all evidence is loopback fixtures against the pinned reference. Not pushed.
