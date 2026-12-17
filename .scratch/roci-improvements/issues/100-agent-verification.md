# 100: Introduce a unified agent verification command

**What to build:** Give contributors one mise run verify command that reports the actual outcome of required architecture, dependency, fixture, documentation, test, parity and coverage checks.

**Blocked by:** [10 — Add full local CI task](10-local-ci.md), [58 — Integrate dependency governance into CI](58-dependency-ci.md), [81 — Enforce workspace dependency boundaries](81-workspace-boundaries.md), [82 — Validate agent documentation references](82-agent-doc-references.md), [83 — Enforce mandatory test execution in CI](83-required-tests.md), [84 — Protect golden fixture integrity](84-golden-integrity.md), [85 — Validate generated operation and fixture consistency](85-generated-pairs.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Compose existing entry points and the new checks using a shared execution plan. Reuse the local CI task for formatting, linting, builds, replay and coverage. Keep network preparation separate, pass only approved settings into isolation and avoid running the same full suite twice.
2. Print each check’s outcome and a focused way to reproduce a failure. Distinguish passed, failed, missing prerequisites, skipped and explicitly inapplicable checks. Preserve failure status and provide a direct alternative for contributors without mise.

## Scope boundaries

Keep optional research tools, advisory comment checks and live agent evaluations outside required gates. Defer change-based test selection to a separate improvement. A missing required check must never count as success.

## Acceptance criteria and verification

- [x] Run on a prepared checkout and reconcile every required result with direct execution, including the actual manifest count, token exercise and coverage totals. Verify the normal replay stays Python-free when independent recapture is inapplicable.
- [x] Inject a forbidden dependency, a mismatched golden and a missing required test separately. Require an actionable stage failure and nonzero final status in each run.
- [x] Simulate unavailable prerequisites and failed namespace creation. Confirm checks cannot silently fall back to unrestricted execution. Verify no redundant full replay is added and CI remains usable directly.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `mise run verify` as a thin mise task over the direct
alternative `bash scripts/verify.sh`, which runs the shared execution
plan in `scripts/verify.py`. Required stages: prerequisites,
reference-pins, architecture-boundaries, documentation-references,
generated-pairs, agent-rules (required findings), agent-evals
validate, dependency-governance, golden-integrity and local-ci.
Advisory/outside required gates, reported but never gating:
comment-quality (only with `--base-ref`), live agent evaluations and
the Kani/TLA+ research tools. Each stage prints passed / failed /
missing-prerequisite / skipped / inapplicable plus a focused
reproduction command; a missing, skipped or failed required stage
makes the final exit nonzero (`--only` selections therefore never
report success, and `--plan` is explicitly not a verification run).

Composition without duplication: the cheap static checks (~2 s) run
as individual stages for per-check outcomes and early failure, and
`scripts/ci.sh` re-runs them inside its own unchanged pipeline; the
expensive work (fmt, clippy, release build, required tests, SoftHSM
token exercise, full parity replay, coverage) runs exactly once via
`scripts/ci.sh` in a loopback-only namespace, with only approved
settings passed in (PATH, HOME, TMPDIR, CARGO_HOME, RUSTUP_HOME,
CARGO_TARGET_DIR, ROCI_TEST_SOFTHSM, ROCI_COMPATIBILITY_DIR,
ROCI_TESTED_REVISION; names printed). Network preparation stays
separate (`mise run fetch`, `scripts/dependency-check.sh fetch`);
verify downloads nothing — dependency governance gained an
`--offline` mode that checks against the prepared pinned cargo-deny
0.22.3 and advisory database and exits 2 (missing-prerequisite)
instead of downloading. Golden integrity is required with
`--base-ref` (recapture via the pinned reference), explicitly
inapplicable only when the corpus is unchanged from HEAD (recapture
inapplicable, recorded replay Python-free: neither verify nor the
replay invokes the reference interpreter), and missing-prerequisite
when the corpus differs from HEAD without a base. After CI, verify
reconciles local-ci against its artifacts: manifest totals from
`target/compatibility/summary.json` (the coverage replay's stdout is
libtest-captured), the token-exercise marker and the coverage TOTAL
row from `target/verify/ci.log`; a zero CI exit with incomplete
evidence is a failure. `scripts/test_verify.py` (10 tests: plan,
aggregation, evidence parsing, approved-env, namespace no-fallback)
is wired into `scripts/ci.sh`. Docs: README development section and
a ticket-100 section in `docs/verification.md`.

One enabling fix: this host runs as root, where `roci doctor`'s
unreadable-credential check (File::open) cannot fail on a mode-000
key file, so the pre-existing doctor test and its coverage failed
before this ticket's changes. `src/doctor.rs` now also treats a
mode with no read bits as unreadable (both signals always
evaluated); semantics for non-root users are unchanged.

Verification (base 161292e, prepared checkout):
- Full run: `bash scripts/verify.sh --json target/verify/summary.json`
  with cargo on PATH, TMPDIR=target/tmp and ROCI_TEST_SOFTHSM set:
  exit 0 in 10m12s. All required stages passed except
  golden-integrity inapplicable (corpus unchanged from HEAD).
  Reconciliation: manifest 9575/9575 cases passed, 0 failed;
  summary totals pinned_leaves 9397, verified 9247, request_only 0,
  error_only 2, engine_features 7, untested 0, missing 148;
  token_exercise true (pkcs11-signed-loopback-verified marker);
  coverage TOTAL 21620 regions / 1859 functions / 18226 lines, 0
  missed, 100.00%. Dependency governance offline: advisories,
  licenses, sources, bans all ok (advisory db revision recorded).
- Injections, each in a disposable worktree at HEAD with the new
  scripts copied in, using `--only` for the affected stage (the one
  full run above is the non-stub evidence; `--only` runs also exit
  nonzero because unselected required stages are skipped):
  1. Forbidden dependency (roci-compute -> roci-database path dep,
     lock updated): architecture-boundaries failed with the boundary
     rule and permitted deps; final exit 1.
  2. Mismatched golden (stdout edited in
     tests/cases/iam-region-list.json#generated-get-iam-region-list):
     `verify --only golden-integrity --base-ref HEAD
     --reference-python <prepared venv>` failed — pinned reference
     capture disagrees on stdout; final exit 1. Same worktree
     without `--base-ref`: missing-prerequisite, exit 1.
  3. Missing required test (startup_smoke renamed away):
     `verify --only local-ci` (shared CARGO_TARGET_DIR) failed in
     ci.sh — "required test startup_smoke did not execute";
     local-ci failed, final exit 1.
- Prerequisite/namespace simulation: fake `unshare` exiting 1 plus
  bogus ROCI_TEST_SOFTHSM, and separately fake unshare with valid
  SoftHSM: prerequisites and local-ci both missing-prerequisite,
  "refusing to run scripts/ci.sh outside a loopback-only
  namespace", exit 1 — no unrestricted fallback. Unprepared
  dependency governance (empty HOME, no target/tools): exit 2 from
  dependency-check.sh mapped to missing-prerequisite, exit 1.
- No redundant replay: verify contains one local-ci stage invoking
  ci.sh once; ci.sh behavior is unchanged apart from the added
  test_verify.py unit-test line, and remains directly usable
  (`unshare -Urn bash -ec 'ip link set lo up; scripts/ci.sh'` is the
  printed reproduction command).

Limitations: mise is not installed on this host, so `mise run
verify` itself was not executed; the task is a one-line wrapper over
the tested `scripts/verify.sh`, and doc-reference validation covers
the task name. A committed corpus change still needs an explicit
`--base-ref` to be recapture-checked. Change-based test selection
remains deferred, per scope.
