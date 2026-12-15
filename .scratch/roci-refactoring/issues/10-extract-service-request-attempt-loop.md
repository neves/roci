# 10: Extract the service request attempt loop

**What to build:** Give shared service requests one implementation for signing, retries, backoff, and credential refresh. Workflows supply the request and handle its response.

**Blocked by:** [05: Isolate database patch preflight](05-isolate-database-patch-preflight.md), [06: Isolate database listing](06-isolate-database-listing.md), [07: Isolate Object Storage copy preparation](07-isolate-object-storage-copy-preparation.md), and [08: Centralize waiter polling decisions](08-centralize-waiter-polling-decisions.md).

**Status:** resolved

- [x] A retried request keeps the same method, target, payload bytes, and signing inputs apart from values the current client regenerates per attempt.
- [x] Retry eligibility, attempt and time limits, backoff, and credential refresh limits match the current client.
- [x] Offline retry, authentication, transport, and full parity checks pass.

## Answer

`src/client/attempt.rs` owns the shared attempt loop: per-attempt signing
(date, signature, and request ID regenerated; method, target, payload
bytes, and headers identical), retry eligibility and attempt/time limits,
backoff with jitter, one credential refresh on 401 that does not consume
an attempt, 304-as-error for object metadata, and deletion 404 acceptance.
Workflows supply an `attempt::Request` and handle `Outcome::Response`,
`AcceptedNotFound`, or `Failed` with their own diagnostics (namespace,
stdout, deletion, waiter). Verified with loopback unit tests (retry
resends the same request, refresh once, non-retryable/exhausted failures)
plus auth, waiter, object-copy parity and transport tests.
