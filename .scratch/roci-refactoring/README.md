# Roci refactoring order

All ten structural refactorings are resolved. They were worked through in
this order, with the numbers being the ticket IDs:

1. [01 — Group waiter parity tests](issues/01-group-waiter-parity-tests.md). Establish a focused test group for the polling refactor.
2. [08 — Centralize waiter polling decisions](issues/08-centralize-waiter-polling-decisions.md). Use the focused group from 01 to verify the move.
3. [03 — Extract CLI command resolution](issues/03-extract-cli-command-resolution.md). Give alias resolution and command spelling one place in the invocation flow.
4. [04 — Separate global option parsing from request execution](issues/04-separate-global-option-parsing.md). Make the route from flags and rc defaults to request options easy to follow.
5. [06 — Isolate database listing](issues/06-isolate-database-listing.md). Give the DB Home lookup, pagination, filtering, and result limits one command-owned workflow.
6. [02 — Isolate Rover secret prompts](issues/02-isolate-rover-secret-prompts.md). Give `rover node set-secrets` one command-owned prompt implementation.
7. [05 — Isolate database patch preflight](issues/05-isolate-database-patch-preflight.md). Give database patch commands one place for DB Home resolution.
8. [07 — Isolate Object Storage copy preparation](issues/07-isolate-object-storage-copy-preparation.md). Give copy one place for namespaces, destination defaults, and encryption headers.
9. [09 — Isolate setup key persistence](issues/09-isolate-setup-key-persistence.md). Give key setup one place for staging, locking, publication, and rollback.
10. [10 — Extract the service request attempt loop](issues/10-extract-service-request-attempt-loop.md). Give shared service requests one implementation for signing, retries, backoff, and credential refresh.

Each ticket records its answer and verification in its issue file. Command
behavior now lives with its owner (`src/database/`, `src/rover/`,
`src/object_storage/copy.rs`, `src/setup/key_persistence.rs`), invocation
flow in `src/command.rs` and `src/global_options.rs`, waiter decisions in
`src/waiter.rs`, and the attempt loop in `src/client/attempt.rs`, so a
command's owner, behavior change, and parity cases can be found without
tracing the entire shared client.
