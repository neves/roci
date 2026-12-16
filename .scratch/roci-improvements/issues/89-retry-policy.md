# 89: Model retry policies with explicit Rust types

**What to build:** Make ordinary request retry eligibility explicit so new handlers cannot accidentally opt a mutation into transient retries by setting a loose flag.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Refactoring

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Characterize existing GET, object metadata and mutation decisions with a small request matrix. Introduce a policy type with named constructors derived from the existing operation semantics. Keep the policy distinct from the user retry limit and authentication refresh.
2. Migrate each shared sender call site, then remove the obsolete boolean. Preserve request signing per attempt, retry headers, backoff limits, accepted not-found outcomes and the separate one-time principal refresh path.

## Scope boundaries

Preserve the pinned behavior, including any exceptional operation. Do not introduce broader idempotency assumptions or change service-specific transfer retries.

## Acceptance criteria and verification

- [ ] Compare signed request counts for a transient read, metadata request, non-retryable mutation and a no-retry invocation. Confirm ambiguous mutation failures do not acquire new retries.
- [ ] Replay a 401 refresh followed by a transient failure and a second 401. Verify refresh does not consume the ordinary budget and cannot loop.
- [ ] Test attempts and elapsed-time boundaries using controlled timing. Run engine tests and full manifest_status and compare status, streams and request ordering.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
