# 83: Enforce mandatory test execution in CI

**What to build:** Make a green required check mean its intended test actually executed, including the temporary SoftHSM signing case and exact platform smoke selections.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Inventory required named checks by platform and distinguish intentional ignores from prerequisites. Pass strict mode explicitly through the sanitized CI environment. In strict mode, make an unavailable token provider fail with setup guidance and retain the optional local path.
2. Verify selected tests by their actual execution outcomes. Detect zero matches, ignored-only selections and early success without completing the required scenario. Preserve the original runner status and existing coverage instrumentation.

## Scope boundaries

Keep platform-specific requirements scoped to runners that support them. Do not require physical hardware, production keys or a fixed global test count.

## Acceptance criteria and verification

- [ ] Run the Linux check with a temporary token. Record positive evidence of key use and signed loopback verification, then test missing-module behavior in isolation.
- [ ] Select a nonexistent exact test and an ignored-only fixture. Confirm the wrapper rejects both even when Cargo returns success.
- [ ] Verify local optional behavior remains clear and that valid Windows and macOS selections are unaffected. Show failures reach the top-level CI result.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
