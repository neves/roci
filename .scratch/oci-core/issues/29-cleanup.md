# 29: Remove temporary adapters and unused dependencies

**What to build:** The CLI and existing library users reach one implementation per extracted behavior through a one-way dependency graph.

**Blocked by:** 03, 05, 07, 09, 12, 15, 16, 20, 21, 23, 28

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Inventory remaining forwarding functions, re-exports, duplicated helpers and direct dependency uses across production, tests and build scripts. Classify each as public compatibility, CLI policy, error translation or redundant forwarding.
2. Remove only redundant private forwarding and unreferenced copies. Keep roci::federation and roci::session imports working. Retain CLI-owned prompts, configuration, renewal, persistence and side effects. Preserve distinct request and login expiry rules.
3. Inspect Cargo dependency trees and feature sets. Core must build without roci or roci-command-data. Remove unused direct dependencies only after checking test-only uses. Keep the pinned versions and shared lockfile. Avoid unrelated module renaming.

## Acceptance criteria

- [x] Build core independently and run its tests in isolation. Compile the full workspace and all targets. Existing external-style certificate and session tests compile without import rewrites. Compare dependency and public-import inventories before and after.
- [x] Run workspace formatting, lint and tests plus full manifest parity. Review the diff for fixture changes, duplicate implementations and moved CLI policy. Record any adapter retained and why.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Inventory: forwarding/re-exports classified as public compatibility
(`roci::federation::{certificate,identity}`, `roci::session::session_key`),
internal convenience (`endpoint::{Routing,set_target}`,
`signer::{sign_request,Request,SigningKey}`), error translation
(`endpoint::{origin,endpoint}` converting core String/OriginError into the
CLI boxed error, `auth::claims` mapping DecodeError diagnostics), CLI
policy (bundle selection, prompts, renewal, persistence), and one redundant
private forwarder. Removed that forwarder: `transport::tls` is now a
re-export of `roci_oci_core::http::tls_config`. Direct dependencies audited
across production, tests and build scripts: root `pkcs8` is test-only
(iam_smoke) and moved to dev-dependencies with the same version/features;
all other root and core direct dependencies have production or test uses
(md-5 is the `md5` crate used by transfers and legacy keys). Lockfile
unchanged. Core dependency tree contains no roci/roci-command-data.
Verified offline in the loopback namespace before committing:
`cargo fmt --check`, `cargo clippy --locked --workspace --all-targets --
-D warnings`, `cargo test --locked -p roci-oci-core` (52 passed), and full
`cargo test --locked --workspace` (576 passed, 0 failed, 2 ignored,
including debug parity 136 with manifest_status replay). No fixture or
golden changes.
