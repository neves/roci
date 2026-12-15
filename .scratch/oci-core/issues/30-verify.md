# 30: Verify workspace CI and full offline compatibility

**What to build:** A fresh checkout exercises core and Roci together and detects compatibility regressions in the normal CI workflow.

**Blocked by:** 29

**Status:** claimed

**Type:** Integration verification

## Implementation order

1. Inspect the actual CI entry point, offline guard, formatting, lint, release build, test and coverage package selection. Confirm the core tests are discovered by name. Use explicit workspace or package selection wherever defaults miss intended members.
2. Ensure core is included in coverage instrumentation and reporting. Keep zero uncovered lines, functions and regions. Preserve existing generated-data treatment, release profiles, locked builds and offline isolation. Fix missing tests instead of excluding moved code.
3. Run the repository CI entry point in its loopback-only namespace with all prerequisites. Also run the locked release workspace suite and explicit manifest_status replay. Check for skipped suites, missing SoftHSM and unavailable coverage tools.

## Acceptance criteria

- [ ] Record actual commands, test counts, coverage totals and parity summary. Verify all command cases match the pinned baseline, including status, stdout, stderr, signed exchanges and side-effect order. No updated goldens or real credentials.
- [ ] Confirm default release build still produces roci. Document the workspace test invocation in development guidance if changed. Record blocked checks explicitly and keep the ticket open until the required checks pass.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

Verification run 2026-12-15 (loopback namespace, offline wrapper,
TMPDIR on disk; equivalent to scripts/ci.sh steps, which strips TMPDIR):
- `scripts/test-offline.sh` passed.
- `cargo fmt --check` passed; `cargo clippy --locked --workspace
  --all-targets -- -D warnings` passed.
- `cargo build --locked --release` passed; default binary reports 0.0.1.
- `cargo test --locked --release --test parity --test iam_smoke`:
  parity 136 passed / 1 ignored (full manifest_status replay),
  iam_smoke 3 passed / 1 ignored.
- Coverage prerequisites installed (llvm-tools-preview,
  cargo-llvm-cov 0.9.4). `scripts/coverage.sh` now reports with
  `--workspace` so roci-oci-core is included in reporting, not only
  instrumentation. Uncovered panic/unreachable lines introduced by the
  extraction were fixed with real assertions.
- Coverage result: 576 tests passed, 0 failed, 2 ignored; TOTAL
  16329 regions / 131 missed, 1437 functions / 24 missed,
  13689 lines / 102 missed. Every uncovered line is PKCS#11:
  `src/pkcs11.rs` and the PKCS#11 signer branch in `src/client.rs`.
- BLOCKER: SoftHSM is not available on this machine (no
  libsofthsm2.so; apt-get update hangs through the proxy), so the
  PKCS#11 test returns early and the zero-uncovered gate cannot pass
  locally. CI installs softhsm2 before running scripts/ci.sh.
  Ticket stays claimed until coverage is rerun with SoftHSM present.
