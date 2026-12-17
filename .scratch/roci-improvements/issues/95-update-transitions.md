# 95: Verify self-update recovery state transitions

**What to build:** Give maintainers an executable description of which installed versions are valid after each update step, including interrupted retries.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Derive a transition table from direct-install staging, digest and provenance verification, candidate version checks, replacement and cleanup. Track the installed artifact separately from staged files and record legal terminal states.
2. Enumerate bounded sequences of failures and restarts against a small independent model. Compare representative traces with temporary fake-tool integration fixtures and reuse interruption cases from ticket 73 when available.

## Scope boundaries

Ticket 73 covers concrete installation failures. Focus here on sequences, invalid transitions and recovery across invocations. Do not add a public rollback mechanism or assume atomicity beyond the platform contract.

## Acceptance criteria and verification

- [x] Prove by enumerating the stated finite cases that no transition selects an unverified candidate and a verification failure preserves the previously installed executable.
- [x] Exercise failure followed by retry, interrupted cleanup and a managed installation. Compare the real fixture binary digest, version and tool invocation order to model predictions.
- [x] Temporarily allow an invalid replacement in the model or fixture and demonstrate a failing trace. Record explored bounds and behavior outside the model.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built an executable transition model in tests/update.rs (no production
code change; base 98818a0) plus a transition table in
docs/distribution.md. The model tracks installed artifact
(Old | NewVerified) separately from staged files (none | stale),
derived from src/update.rs order: managed refusal -> query -> lock ->
installed version -> reclaim stale -> stage -> download -> checksum ->
SBOM -> attestation (archive, SBOM, SHA256SUMS) -> extract ->
candidate version -> sync -> rename -> directory sync -> cleanup.
Legal terminal states are the four combinations; only Success and
KillAfterReplace change the installed binary, both after all
verification; early paths (managed/--check/up-to-date/query/lock/
installed-version/kill-before-stage) leave a stale stage for the next
install attempt, clean failures/success remove stages, kills in
staging/cleanup leave a stale stage. No public rollback/downgrade
transition and no atomicity beyond the platform rename contract.

Verification (offline loopback namespace, SoftHSM, profile fast,
TMPDIR=target/tmp):
- Enumeration: all sequences up to length 4 over an 18-event alphabet
  (104,976 length-4 sequences, 111,150 transitions) checked against
  invariants: no unverified candidate selected, checksum/SBOM/
  attestation/candidate-version failures preserve the installed
  executable, no downgrade; all 4 legal states reachable and each
  transition family exercised.
- Representative fake-tool traces (tests/fixtures/update-gh.sh now
  logs invocations when UPDATE_LOG is set; tar wrapped likewise)
  compared to model predictions for digest, version and invocation
  order: failure-then-retry across download/checksum/SBOM/
  attestation/candidate-version failures then success (full trace
  view -> download -> attest archive/SBOM/SHA256SUMS -> tar),
  interrupted cleanup (stale stage survives --check, reclaimed by a
  failing attempt and by a successful retry), and managed mise
  install (refusal with empty trace, --check queries only, digest/
  version/stale stage untouched). Ticket 73's real SIGKILL test
  remains in the suite and passed.
- Invalid replacement demonstrated two ways: a permanent mutant test
  proves the invariant checker rejects a checksum-failure replacement
  (and a downgrade); temporarily ignoring checksum+SBOM results in
  src/update.rs made failure_then_retry_trace_matches_model fail at
  bad-digest with trace proceeding to attestation/tar instead of
  stopping after download (exit 101), then reverted (src/ unchanged).
- cargo test --locked --profile fast --test update: 11 passed.
  cargo fmt --all -- --check: clean. cargo clippy --locked
  --workspace --all-targets --profile fast -- -D warnings: clean.
- Full scripts/coverage.sh: exit 0, TOTAL 100.00% regions/functions/
  lines (21,612/1,858/18,214, 0 missed), src/update.rs 100%.
- Full manifest replay not run: no shared execution, command data or
  production code changed (tests, fixture logging, docs only).

Bounds and limitations: model bound is length-4 sequences over the
stated alphabet on Unix rename replacement. Outside the model:
Windows two-rename window (roci.exe briefly absent,
roci.previous.exe manual recovery; not exercised on Windows),
power-loss durability beyond best-effort directory sync,
same-directory writer swapping files between verification and
rename, trust in gh/tar, and non-directory cleanup remnants.
KillAfterReplace is model-only (no fixture hook after the rename);
real kill coverage is ticket 73's download-boundary SIGKILL test.
