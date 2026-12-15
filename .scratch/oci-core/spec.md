# Extract reusable OCI behavior from Roci

Keep the standalone roci CLI compatible with Oracle OCI CLI 3.98.0 on Python 3.12. Introduce one unpublished Rust library named roci-oci-core alongside roci-command-data. Preserve existing roci library imports and the default executable. The [ticket map](map.md) is the approved scope and dependency order.

## Ownership

- Core owns certificate parsing, federation identities, the region catalog, routing and URL primitives, signing, RSA key decoding, token decisions, session key generation and reusable HTTP construction.
- Roci owns CLI options, environment and profile precedence, file warnings, prompts, messages, process status, browser callbacks, persistence, credential acquisition, request orchestration, retry policy and rendering. Keep PKCS#11 device access in Roci behind the signing interface.
- Command data stays separate. Core must never import Roci or generated command tables. Keep the public interface narrow. Retain existing Rust types and versions where practical and avoid new frameworks or unrelated dependency upgrades.

## Working one ticket

1. Check the map and read each direct blocker’s answer. Claim the first eligible open ticket by marking it claimed. A ready-for-agent label alone does not override unresolved blockers. Independent work can touch the same module or Cargo metadata. Reconcile sibling changes before testing.
2. Locate the named symbols and all callers, including tests. Record the relevant baseline using existing fixtures before editing. Use the pinned reference and recorded cases to settle ambiguity. Keep the same failure precedence, optional values, prompt counts and suppressed side effects.
3. Work only on the assigned behavior. Move existing tests with the behavior where appropriate and retain CLI-level checks. Keep the tree buildable after each ticket. Avoid duplicate implementations, changing goldens, updating command data or silently changing public imports.
4. Append discussion under Comments. On success add an Answer section with changed behavior ownership, retained adapters, actual verification commands, results and any follow-up. Mark resolved and link the answer in the map. If a required check cannot run, leave the ticket open and record the exact blocker.

## Verification

- Use temporary credentials, a disposable home and loopback fixtures only. Follow the repository agent instructions for a Linux network namespace with only loopback enabled and the repository offline wrapper. Keep Cargo offline inside the wrapper. Never use the real OCI profile or endpoints.
- Start with the focused tests named in the ticket. Distinguish unit-test filters from integration-test targets. List tests first if uncertain and verify a nonzero relevant count. Run tests for both the changed package and its Roci callers. Include core explicitly once introduced.
- Run workspace formatting checks, workspace Clippy over all targets with warnings denied and the locked release build. After a manifest edit inspect the lockfile delta before the locked checks. Preserve the existing strict coverage gate and exercise moved failure paths.
- Replay the exact command or engine key through replay_command when specified. Run the full locked release parity manifest_status replay after every extraction or shared execution change. For test-only and build-only work run the targeted checks and confirm the baseline remains green. Use the repository development instructions for exact invocations.
- Compare exit status, stdout, stderr, signed method, target, headers, body and request sequence against recorded cases. Check that local failures suppress the same network calls, prompts and file writes. Keep fixture secrets out of reports. Never mark a missing prerequisite, filtered-out suite or skipped hardware test as a pass.
