# 25: Expand differential fuzzing beyond GET

**What to build:** Exercise the seeded differential runner on one modeled JSON-body operation and turn a discrepancy into a permanent replay case.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Choose one bounded operation from the pinned inventory. Extend fixture selection and local request capture to its method, body, headers and signature inputs. Preserve GET seed behavior.
2. Vary optional fields, omitted values and response shapes deterministically. Bind both CLIs to loopback with temporary credentials and reject any non-fixture destination.

## Scope boundaries

Limit this first extension to one method family. No real service calls or automated promotion of unreviewed outputs.

## Acceptance criteria and verification

- [x] Run a fixed seed twice and compare normalized requests and results. Confirm existing GET regression seeds still replay unchanged.
- [x] Introduce a controlled serialization mismatch, reproduce it from the recorded seed, stage a reference-derived case and replay it without Python.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented in the working tree on top of `4c7c4b8` (ticket 24), one commit, not pushed.

**What was built**

- `scripts/fuzz.py` now exercises one modeled JSON-body operation, `network vcn create` (POST, the only method family added), alongside the existing modeled GET corpus. Fixture selection (`body_sample()`) validates the recorded generated case and modeled operation (POST, modeled reply, JSON body, supported optional fields, no `--endpoint`/`--file`/`--from-json`/`--output`/`--query` in the fixture argv). The body operation is selectable with `--command "network vcn create"` and is appended to sampled runs; the GET pool (3,551 commands) and its seeded sampling are unchanged, so existing GET seeds generate identical invocations.
- Deterministic variation: each of nine optional modeled fields (`--display-name`, `--dns-label`, `--cidr-block`, `--cidr-blocks`, `--is-ipv6-enabled`, `--is-zpr-only`, `--is-oracle-gua-allocation-enabled`, `--freeform-tags`, `--defined-tags`) is included or omitted from the seed, with string/bool/JSON values including empty, unicode, quote/tab and nested tag shapes; optional argv order is shuffled so body serialization order is checked independently. Response shapes vary per modeled field: omitted, explicit null, or present (strings, bool, datetime, `list[str]`, tag dicts), plus the existing `--query` variations.
- Local request capture for non-GET now records method, path, exact body, `accept`/`content-type`/`content-length`/`x-content-sha256`/`opc-client-retries`, and a normalized signature record (`algorithm`, signed `headers`, `keyId`, `valid`). The signature is verified cryptographically against the signing string rebuilt from captured headers, proving date, request target, host and content headers were signed as sent; date/host values differ between fixture runs (clock/ephemeral port) and the reference omits the `version` field roci sends, so those are verified rather than compared literally. GET capture shape is unchanged.
- Both CLIs bind only to the loopback fixture with temporary credentials in temporary homes; the runner refuses `--endpoint` in argv and any non-loopback fixture address. No real account or service was contacted; all differential runs were inside `unshare -Urn` with only `lo` up, against the pinned reference at `target/reference` (oci-cli 3.98.0, oci 2.194.0, Python 3.12).
- `--record` adds normalized requests/results for every invocation to `target/fuzz/<seed>.json`. `--promote` still only stages candidate cases in `target/fuzz/<seed>-cases.json` for review; nothing is promoted automatically. Staged body cases carry `method` and `body` (the Rust replay recomputes content-length, digest and signature), and one reviewed case, `fuzz-42-network-vcn-create-0`, was appended manually to `tests/fuzz-regressions.json`.
- `scripts/test_fuzz.py` (new), README differential-fuzzing section, and `docs/compatibility.md` updated.

**Verification (exact checks and observed results)**

- Fixed seed twice: `unshare -Urn bash -ec 'ip link set lo up; target/reference/bin/python scripts/fuzz.py --seed 42 --command "network vcn create" --iterations 5 --record --roci-bin target/fast/roci'` run twice; both exited 0 with 0 discrepancies and the two reports were byte-identical (`diff` clean). All five invocations had `oci == roci` normalized requests/results and `signature.valid == true` on both sides.
- Additional body seeds 7, 25 and 20261216, 4 iterations each, same loopback form: 0 discrepancies each.
- Existing GET regression seeds replay unchanged: seed 42 `compute instance list` and seed 20261215 (`dbtools-runtime database-api-gateway-config-global get`, `compute capacity-reservation list`, `identity-domains rule get`), 1 iteration each with `--record`: 0 discrepancies, and argv/stdout/stderr/exit/paths matched `tests/fuzz-regressions.json` exactly. A sampled run (`--seed 42 --limit 3 --iterations 1`) selected the same first three GETs as before plus `network vcn create`: 0 discrepancies.
- Controlled serialization mismatch: temporarily patched `crates/cli-engine/src/body.rs` to serialize `display_name` instead of `displayName` for `create_vcn`, built `target/fast/roci`, copied it to `/tmp/roci-mutant`, reverted the patch (final tree has no Rust change) and rebuilt. Running the recorded seed (`--seed 42 --command "network vcn create" --iterations 1 --record --promote --roci-bin /tmp/roci-mutant`) twice reproduced the identical discrepancy both times: exit 1, `fuzz-42-network-vcn-create-0: requests`, reference body containing `"displayName": ""` vs mutant `"display_name": ""`, stdout equal, signatures valid on both sides. The staged reference-derived case was reviewed and appended to `tests/fuzz-regressions.json`.
- Replay without Python: `unshare -Urn bash -ec 'ip link set lo up; scripts/offline.sh env PATH="$PATH" TMPDIR="$PWD/target/tmp" ROCI_TEST_SOFTHSM="$HOME/workspace/tools/softhsm/usr/lib/softhsm/libsofthsm2.so" cargo test --locked --profile fast --test parity fuzz_regressions -- --exact'` passed (1 passed, 143 filtered out), covering all 5 regression cases including the new POST. The same replay with `ROCI_TEST_BIN=/tmp/roci-mutant` failed as expected on `fuzz-42-network-vcn-create-0: unexpected request body: ... "display_name": "" ...`, proving the permanent case guards the serialization.
- Unit tests: `target/reference/bin/python -m unittest discover -s scripts -p 'test_fuzz.py'` — 9 tests OK (GET pool/sampling/invocation goldens, body determinism and optional inclusion/omission, staging shape for POST and GET, destination refusal, signature normalization/verification incl. tampered digest). System `python3` run: 9 tests OK with the signature test skipped (no `cryptography` outside the reference environment). `git diff --check` clean.
- Not run, and not claimed as passed: full `manifest_status` replay and `scripts/coverage.sh`. The final tree changes no Rust or shared execution code (the mutant patch was reverted before commit), so per the ticket contract those gates were not required; the focused parity replay above was run instead.

**Limitations**

- One operation, one method family (POST) only; complex modeled objects (`byoipv6CidrDetails`, `securityAttributes`, `ipv6PrivateCidrBlocks`) stay omitted.
- String response fields beyond the recorded reply are not synthesized, because they may be enums whose allowed values the modeled data does not carry (same constraint as GET variation). During development, synthesizing `lifecycleState` exposed a genuine discrepancy — reference prints `UNKNOWN_ENUM_VALUE`, roci passes the raw value through — which is recorded here but not fixed or staged in this ticket, since enum allowed-values are not in the modeled data and fixing that is a generated-data change outside this scope.
- Signature comparison is normalized as described above; raw `Authorization` values, dates and host ports are not compared literally.
