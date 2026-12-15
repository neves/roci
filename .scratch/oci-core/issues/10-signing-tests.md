# 10: Record the exact signing contract before extraction

**What to build:** A change to any signed byte or authorization header fails a deterministic test before the signing implementation moves.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Characterization tests

## Implementation order

1. Add a test-only SigningKey that records the supplied message, counts calls and returns a fixed signature or a chosen error. Use fixed synthetic dates, targets and tokens. Leave production code alone.
2. Write independent literal expectations for method case, line separators, host with port, delegation token and ordered content headers. Use known digest vectors for an empty and a nonempty byte body.
3. Exercise hostless federation, ordinary service requests and delegated requests. Compare the entire authorization string and optional digest. Do not derive expected values with the implementation under test.

## Acceptance criteria

- [x] Absent and present-empty bodies differ. Quoted, CR and LF identifiers fail before signing. Signer failures propagate once. Verify no trailing newline in the message.
- [x] Run signer unit tests and instance. Confirm the new cases pass against the untouched implementation and detect a deliberately changed expected header order, then restore the expectation.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Test-only: added `signer::recording_tests` with a RecordingKey that records
the signed message, counts calls, and returns a fixed signature or chosen
error. Literal expectations cover ordinary service (host with port),
delegated (opc-obo-token + ordered content headers), and hostless
federation requests; absent vs present-empty bodies (empty-body SHA-256
vector 47DEQpj8...), quoted/CR/LF key identifiers failing before signing
(0 calls), signer failure propagating once, lowercase method, LF
separators, and no trailing newline. Production code untouched.
Mutation check: deliberately swapping the expected header order made
ordinary_service_request_contract fail; expectation restored.
Verified before commit (offline, loopback namespace): cargo fmt --check,
clippy --workspace --all-targets -D warnings, core tests 13 passed,
roci lib 9 + bin 147 passed (signer:: filter: 10 passed), instance 7
passed. Full release parity deferred to ticket 30.
