# Roci refactoring order

Work through the five structural refactorings in this order. The numbers in
the links are the existing ticket IDs.

1. [01 — Group waiter parity tests](issues/01-group-waiter-parity-tests.md). Establish a focused test group for the polling refactor.
2. [08 — Centralize waiter polling decisions](issues/08-centralize-waiter-polling-decisions.md). Use the focused group from 01 to verify the move.
3. [03 — Extract CLI command resolution](issues/03-extract-cli-command-resolution.md). Give alias resolution and command spelling one place in the invocation flow.
4. [04 — Separate global option parsing from request execution](issues/04-separate-global-option-parsing.md). Make the route from flags and rc defaults to request options easy to follow.
5. [06 — Isolate database listing](issues/06-isolate-database-listing.md). Give the DB Home lookup, pagination, filtering, and result limits one command-owned workflow.

Revisit tickets 02, 05, 07, 09, and 10 when related work exposes a concrete need.
After the five steps above, check whether an agent can find a command's owner,
change its behavior, and run the relevant parity cases without tracing the
entire shared client.
