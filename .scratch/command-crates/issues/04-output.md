# 04: Extract output and error handling

**What to build:** Render successful responses and failures through a shared engine API usable by both existing and extracted commands.

**Blocked by:** [02 — Document crate boundaries](02-boundaries.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Use the shared renderer for a real list response and a failing invocation, keeping process termination at the executable boundary.
- [x] Compare JSON, table, raw output, query handling and empty results against fixtures. Check whitespace, stdout, stderr and exit status separately.
- [x] Test a failing writer and a service error independently of the CLI. Retain original error precedence and prevent duplicate diagnostics.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Moved output rendering, service-error formatting, JMESPath query
diagnostics, and table rendering into roci-cli-engine; real CLI routes
through re-export shims (query/table shims removed, no roci callers).
Process termination stays in the executable (main maps StdoutError /
SilentError / Timeout to exit codes). REFERENCE_VERSION now defined in
engine. Verified offline before commit: fmt, workspace clippy
--all-targets -D warnings, engine 27 passed (JSON/table/raw/query/empty,
failing writer, service error independent of CLI), roci bin 128 + lib,
version 9, transport 6, release parity replay `iam region list` PASS
(incl. query cases).
