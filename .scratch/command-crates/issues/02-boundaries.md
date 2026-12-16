# 02: Document crate boundaries

**What to build:** Give contributors a clear rule for placing new behavior and keeping unrelated command groups independently buildable.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Design

## Acceptance criteria

- [ ] Trace a generated availability-domain list and a custom Object Storage upload from argument parsing to output. Identify which components own validation, requests and side effects.
- [ ] Document an acyclic dependency graph for the executable, CLI engine, command groups, command data and OCI core. Explain how the engine can call group behavior without importing a service crate.
- [ ] Describe how existing handlers coexist with migrated routes, how to prevent double dispatch and when to remove temporary adapters. Keep the existing generated data together.
- [ ] Record the decision and vocabulary in the project’s architecture documentation. Include a way to check dependency direction with Cargo.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
