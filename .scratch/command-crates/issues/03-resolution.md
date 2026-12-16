# 03: Extract command resolution and argument parsing

**What to build:** Run CLI argument resolution through the shared engine so a contributor can test an invocation independently of the executable.

**Blocked by:** [02 — Document crate boundaries](02-boundaries.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Drive an existing generated list command through the extracted parser and the real CLI. Keep aliases, canonical paths, profile defaults, global flags and explicit overrides consistent.
- [x] Exercise missing and conflicting parameters, unknown options and help. Verify the first reported error and absence of premature requests or file writes.
- [x] Keep service exceptions such as transfer namespace handling available through a narrow input from the caller. Prove engine tests run without building the CLI.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Created unpublished `roci-cli-engine` (crates/cli-engine) depending only on
roci-command-data and roci-oci-core. Moved parser, command resolution,
parameters, rc, global_options, help, index, datetime, input, auth,
config, endpoint, template, and PKCS#11 selection settings into the
engine; the real CLI routes through it via one-line re-export shims in
src/ (adapters retired as callers migrate in tickets 08-15; datetime/help
shims already removed). Transfer namespace exception is a narrow
`transfer_namespace: bool` caller input to parameters::parse. Release
info type lives in engine parser; presentation stays in executable.
Lockfile delta is the new package and its edges only.
Verified offline before commit: fmt --check, workspace clippy
--all-targets -D warnings, engine tests 21 passed (incl. generated list
resolution/parsing and missing/unknown/help/conflict errors without
building the CLI), roci lib 10 + bin 133, rc 9, version 9, inventory 1,
release parity replay `iam availability-domain list` PASS.
