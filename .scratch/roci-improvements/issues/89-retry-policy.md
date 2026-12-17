# 89: Model retry policies with explicit Rust types

**What to build:** Make ordinary request retry eligibility explicit so new handlers cannot accidentally opt a mutation into transient retries by setting a loose flag.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Refactoring

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Characterize existing GET, object metadata and mutation decisions with a small request matrix. Introduce a policy type with named constructors derived from the existing operation semantics. Keep the policy distinct from the user retry limit and authentication refresh.
2. Migrate each shared sender call site, then remove the obsolete boolean. Preserve request signing per attempt, retry headers, backoff limits, accepted not-found outcomes and the separate one-time principal refresh path.

## Scope boundaries

Preserve the pinned behavior, including any exceptional operation. Do not introduce broader idempotency assumptions or change service-specific transfer retries.

## Acceptance criteria and verification

- [x] Compare signed request counts for a transient read, metadata request, non-retryable mutation and a no-retry invocation. Confirm ambiguous mutation failures do not acquire new retries.
- [x] Replay a 401 refresh followed by a transient failure and a second 401. Verify refresh does not consume the ordinary budget and cannot loop.
- [x] Test attempts and elapsed-time boundaries using controlled timing. Run engine tests and full manifest_status and compare status, streams and request ordering.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on top of 539bf8c. The shared sender's loose `retryable: bool` is replaced by `RetryPolicy` in `crates/cli-engine/src/client/attempt.rs`: a type with private eligibility and named constructors `read()`, `object_metadata()`, and `mutation()`, plus `for_operation(method, object_metadata)` deriving the policy from the operation being executed. GET operations are reads (including the object-download HEAD probe, which derives from the GET operation, not the wire method); only a HEAD operation with the object-metadata response kind (`os object head`, `os object restore-status`) claims the exceptional metadata retry; every other operation is a mutation, including generally idempotent DELETE/PUT and a metadata flag on a non-HEAD method, so no broader idempotency assumption is introduced and a handler cannot opt a mutation into transient retries with a flag. The policy is distinct from the invocation retry limit (`--no-retry`/`--max-retries`, still held by `Sender`) and from the one-time principal 401 refresh, which still applies whatever the policy or limit. The sole shared sender call site in `crates/cli-engine/src/client.rs` was migrated (a namespace lookup derives as a GET read even when it serves a metadata operation); the boolean is removed. Signing per attempt, `opc-client-retries` header behavior, backoff/attempt/elapsed limits, accepted not-found, and the one-time refresh are unchanged, as are service-specific transfer retries (`can_retry`/`backoff` keep their signatures for Object Storage and Setup). `Sender` gained an internal elapsed-time function (production: `Instant::elapsed`) so elapsed boundaries are testable with controlled timing, mirroring the existing sleep injection.

Characterization (signed request counts against a loopback fixture, spare 200s proving no unwanted resend): transient GET read 500→200 = 2 signed requests, fresh request IDs, `opc-client-retries: true` on both; object-metadata HEAD 500→200 = 2; POST 500, PUT 503, DELETE 429, PATCH 500, and non-metadata HEAD 500 mutations = 1 each with the failure returned; ambiguous mutation failures gain no retries (409 `IncorrectState` = 1, dropped connection = 1 with the server joined to prove no second request, while the same drop retries for a read = 2); no-retry read = 1 with no retries header. Refresh sequences: 401→500→200 at limit 2 succeeds with one refresh (refresh does not consume the budget); 401→500→401 at limit 2 fails after exactly 3 signed requests and one refresh, signing old-key then new-key, new-key (cannot loop); a mutation still refreshes once on 401 and then returns its transient failure after 2 requests; a no-retry invocation still refreshes once. Boundaries: `can_retry` on both sides of attempt limits (1/1, 7/8, 8/8) and the 600s elapsed limit (599,999ms vs 600s), backoff values including the 30s cap, sender exhaustion at limit 2 (2 signed, spare 200 unreached), user limit 1 (1 signed), and controlled elapsed 599,999ms (retries, 2 signed) vs 600s (stops, 1 signed).

Verification (offline, loopback-only namespace via `scripts/offline.sh`, `PATH="$HOME/.cargo/bin:$PATH"`, `TMPDIR="$PWD/target/tmp"`, `ROCI_TEST_SOFTHSM="$HOME/workspace/tools/softhsm/usr/lib/softhsm/libsofthsm2.so"`): baseline attempt tests passed before the change (4); after, `cargo test --locked --profile fast -p roci-cli-engine client::attempt` passed (11 tests), full engine package `cargo test --locked --profile fast -p roci-cli-engine` passed (71 tests), `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` passed, `python3 scripts/comment_quality.py --base-ref HEAD` reported 0 advisory findings. Intentional failure: temporarily letting `Eligibility::Mutation` allow transient retries made `signed_request_counts_follow_the_retry_policy_matrix` fail at POST (retried and succeeded), then reverted. Full manifest replay `cargo test --locked --profile fast --test parity manifest_status -- --exact --nocapture` passed: 9,575 of 9,575 cases, 9,247 verified leaves, 0 request-only, 2 error-only, 7 engine features, 0 untested — exit status, stdout, stderr, and signed-request ordering compared by the harness. Coverage gate `bash scripts/coverage.sh` (whole workspace, `ROCI_REQUIRE_TESTS=1`, including a second instrumented manifest replay) passed at 100.00% with 0 uncovered.

Limitations: retry eligibility is still derived at the one shared call site from operation method plus metadata response kind; a future operation needing a genuinely new eligibility class must add a named constructor rather than reuse `read()`/`object_metadata()`. The elapsed-boundary sender test uses controlled elapsed values rather than waiting 600s. No pinned reference re-recording was needed: behavior is preserved and the recorded manifest corpus passes unchanged.
