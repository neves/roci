# Bounded verification with Kani (ticket 96 pilot)

Opt-in bounded verification of one pure calculation: multipart
part planning in `crates/object-storage/src/transfer/plan.rs`.
Kani is not a production dependency, not part of routine CI,
and nothing here runs unless invoked. This document records
what was proved, what timed out, and the measured cost, so the
adopt/narrow/defer decision rests on evidence rather than on a
whole-program proof claim — there is none.

## Target contract

`MultipartPlan::from_mib` / `with_part_size` (and
`next_stdin_part`) were extracted verbatim from
`transfer/multipart.rs` into the dependency-free
`transfer/plan.rs` (only `std`; errors are plain messages that
callers convert with `?`, preserving the exact text) so the
arithmetic can be verified without compiling the
object-storage crate or its I/O dependencies. The public API
is re-exported from `transfer::multipart` unchanged. One
behavior-preserving change was made for provability:
`from_mib` now rejects a zero or unrepresentable MiB request
before sizing instead of after, with the same error message.

| Input | Domain | Rejected when |
| --- | --- | --- |
| effective MiB request (`requested_mib` or `default_mib`) | `u64` | zero, or `> u64::MAX / MIB` (byte size unrepresentable) |
| payload `length` | `u64` | never by itself; the part size is raised |
| byte `part_size` (`with_part_size`) | `u64` | zero, or 10,000 parts cannot cover `length` |
| stdin `completed` | `u64` | `>= 10,000` |

Overflow is a controlled usage error, never a wrapped size:
the raised MiB size is at most
`ceil(u64::MAX / (10,000 * MIB))`, far below `u64::MAX / MIB`,
so its byte size always fits (the Kani harnesses also prove
the multiplication does not overflow). Successful plans guarantee a positive whole-MiB part
size at least the effective request (raised only to respect
the bound), a verbatim byte size for `with_part_size`, and
`count <= 10,000`.

## Harnesses and results

Harnesses live at the end of `plan.rs` under `#[cfg(kani)]`,
so routine builds, tests, clippy and coverage never compile
them. `verification/kani/multipart_plan.rs` includes the
production file verbatim (`#[path = ...]`) — no copy of the
calculation exists outside production — and
`scripts/kani-multipart.sh` runs the standalone
`kani-driver` on it with the bundled Kissat SAT solver.
Inputs are fully symbolic `u64` with no `kani::assume`
narrowing; `kani::cover!` proves each shape below is
reachable, and the script fails if any cover is unsatisfied
(Kani itself exits 0 in that case).

Measured 2026-12-17 on this host, Kani 0.68.0 (CBMC 6.11.0,
Kissat from the bundle, pinned nightly-2026-08-21,
rustc 1.100.0-nightly):

| Harness | Proved for all `u64` inputs | Covers | Time |
| --- | --- | --- | --- |
| `from_mib_rejection` | zero/unrepresentable request ⇒ controlled error | 2/2 (zero, overflow) | 1.4 s |
| `from_mib_success` | success ⇒ positive whole-MiB size ≥ request, `count <= 10,000`, length preserved | 4/4 (ok, raised, at-limit, zero-length) | 2.7 s |
| `with_part_size_contract` | zero size ⇒ error; success ⇒ verbatim size, `count <= 10,000` | 5/5 (ok, zero, over-limit, at-limit, zero-length) | 2.1 s |
| `next_stdin_part_contract` | success ⇔ `completed < 10,000`, issuing `completed + 1` | 2/2 (10,000th part, refusal) | 1.4 s |

All four harnesses together: **13.6 s, 376 checks, 0 failed,
13/13 cover properties satisfied.**

## What is not proved (inconclusive, not failed)

The following are true and property-tested
(`crates/object-storage/tests/property_multipart.rs`, ticket
94), but the SAT solver did not finish them at full `u64`
width, so they are **unverified by Kani**:

- exact-ceiling identity of `count`
  (`(count-1) * part_size < length <= count * part_size`);
- minimality of the raised MiB size;
- completeness (every valid MiB request succeeds; every
  over-limit byte size is rejected);
- `range()` offset/coverage invariants.

Each timed out after 110–240 s with Kissat (default CaDiCaL
was slower per check, ~13 s vs ~2 s on satisfiable checks).
The common factor is reasoning about the output of a 64-bit
symbolic divider/multiplier. SMT solvers were tried and
rejected as inconclusive: Bitwuzla 0.11.1 and 0.8.2 reported
counterexamples to mathematically true `div_ceil` /
`checked_mul` assertions whose concrete-playback values do
not reproduce in Rust (a CBMC SMT-backend translation
problem), Z3 4.13.4 timed out at 300 s, and cvc5 1.5.0 did
not finish in 110 s. No SMT result is relied on.

Harnesses are therefore split by assertion group: the
combined harness times out, the split ones above each finish
in seconds. That split, and keeping assertions to
postconditions that do not require divider-output reasoning,
is the main authoring constraint.

## Defect experiments

In a disposable copy of the entry point and `plan.rs`:

1. **Off-by-one bound** (`count > MAX_PARTS + 1`):
   `with_part_size_contract` failed in 3.5 s with the
   counterexample `length = 10_001`, `part_size = 1`
   (concrete playback). The original calculation rejects that
   exact input; it is pinned as the ordinary Rust test
   `kani_counterexample_is_rejected_by_the_original_plan` in
   `crates/object-storage/tests/property_multipart.rs`.
2. **Raise removed** (`let mib = requested;`): all assertions
   still held, but the raised-plan cover became unreachable
   (3/4 covers) — which is why the runner script treats an
   unsatisfied cover as failure.

## Setup and runtime cost

```sh
bash scripts/kani-multipart.sh --setup   # once
bash scripts/kani-multipart.sh           # ~14 s
bash scripts/kani-multipart.sh --harness from_mib_success
```

`--setup` downloads the pinned Kani 0.68.0 Linux/x86_64
bundle (140 MB, SHA-256 verified) into `target/tools/kani`
(gitignored, ~485 MB extracted) and installs the bundle's
pinned nightly toolchain with the `rustc-dev` component
(`kani-compiler` links its `librustc_driver`; the script sets
`LD_LIBRARY_PATH` and puts the bundle's `goto-cc`/`cbmc` on
`PATH`). First setup measured here: ~27 s download, ~6 s
extract, 2 m 7 s toolchain install. `KANI_HOME` can point at
an existing bundle instead. No `cargo-kani` and no whole-crate
compilation are involved; that route would pull every
object-storage dependency (TLS, crypto, …) into the verifier
and was not attempted.

## Recommendation: narrow adoption, opt-in only

Adopt Kani narrowly for pure, dependency-free arithmetic
modules shaped like `plan.rs`, run opt-in via the script —
not in routine CI, and not via whole-crate `cargo kani`.
The pilot proved the ticket's core postconditions (positive
representable size, part-count bound, controlled rejection)
for **all** `u64` inputs in ~14 s, which property tests only
sample, and it caught both controlled defects. The costs are
a 140 MB bundle plus a pinned nightly (~2.5 min first setup),
solver timeouts on divider-output identities, and an
unreliable SMT backend, so expansion should be one pure
module at a time, with each harness measured and its
unproved remainder documented as above. Revisit CI inclusion
only if a future Kani/CBMC release proves the
exact-ceiling/completeness group within a CI-acceptable
budget.

# Sync deletion model with TLA+ (ticket 97)

Opt-in model check of one ordering question: can concurrent
Object Storage sync workers reach a deletion step before every
required listing and transfer condition holds? The model is
`verification/tla/Sync.tla`, abstracting `SyncDeletionPlan` in
`crates/object-storage/src/transfer/bulk.rs` and its two
consumers, independent of the ticket-93 property harness. It is
not part of routine CI, and **a model check does not certify the
implementation**: it proves properties of the model below, whose
fidelity rests on the action mapping, not on any mechanical link
to the Rust code.

## Model and action mapping

State: listing pages fetched and listing status
(`open`/`complete`/`failed`), `pending`/`done`/`failed` transfer
items, extras `considered`/`collected` by the planner, the
decision `outcome` (`suppressed`/`planned`/`applied`) and the
`deleted` set. Constants bound the items, destination entries,
selected paths, filtered entries and page count, and fix
`--delete`, `--dry-run` and whether failures are allowed.

| Action | Upload (`sync_upload`) | Download (`run`/`delete_extra`) |
| --- | --- | --- |
| `ListPage` / `ListFail` | One page of the remote destination listing after uploads joined; a page error or repeated cursor returns before `finish()` | One page of the remote source listing; a page error propagates before `delete_extra()` |
| `Complete(i)` / `Fail(i)` | One `parallel_map` upload outcome, a failed `sync_conditions` HEAD, or a dry-run condition check | One `parallel_map` download outcome for the current page, an inspect/conflict failure, or a dry-run selection |
| `ConsiderExtra(e)` | `consider_remote_extra` for one listed object | `consider_local_extra` for one entry of the local post-order walk |
| `Finish` | `SyncDeletionPlan::finish()` releasing, planning or suppressing the collected extras | Same |

Listing, worker outcomes and extra collection interleave freely
in the model, which over-approximates both directions: upload
really finishes transfers before listing the destination,
download really walks local extras only after the listing
completes, and both gate collection on `may_collect_extras()`.
The model allows collection before the listing completes and
after a failure, and a failure after collection (the late
failure), so every implementation ordering is a model behavior
and safety in the model covers both directions. `Finish`
requires `pending = {}` — `parallel_map` joins every started
worker and the plan is built from the final failure count — and
either a complete listing with every extra considered, or an
already-failed prerequisite (`--delete` absent or a failed
transfer) under which collection was skipped and `finish()` can
only suppress. A failed listing never reaches `Finish`: the
error propagates first, as in both consumers.

Invariants checked in every configuration: `TypeOK`, no deletion
with an incomplete listing, after a failed transfer, of a
filtered or selected entry, in a dry run, or without `--delete`;
a planned outcome occurs only in a dry run and deletes nothing;
an applied outcome deletes exactly the collected eligible
extras.

## Results

Measured 2026-12-17 on this host, TLC2 2026.12.16.022133
(tla2tools 1.8.0, rev `7c00e6c`) on Temurin JRE 21.0.13.1+2.
All invariants held in all five configurations; the full run
took 12.8 s, mostly JVM startup.

| Configuration | Bounds | States generated | Distinct | Depth |
| --- | --- | --- | --- | --- |
| `Sync` | 3 items, 3 pages, 2 eligible + 1 filtered extra, 1 selected | 7,694 | 1,737 | 11 |
| `SyncDry` | as `Sync`, `--dry-run` | 7,694 | 1,737 | 11 |
| `SyncNoDelete` | as `Sync`, no `--delete` | 7,981 | 1,768 | 11 |
| `SyncLarge` | 4 items, 4 pages, 3 eligible + 2 filtered extras, 2 selected | 156,450 | 25,729 | 15 |
| `SyncSuccess` | as `Sync`, failures disallowed | 963 | 257 | 11 |

Non-vacuity is checked two ways in `SyncSuccess`: the temporal
property `EventuallyDeleted` (`<>(deleted # {})`) holds under
weak fairness on `Next` — every action progresses a bounded
measure, so a fair failure-free sync reaches a decision — and
`scripts/tla-sync.sh --trace` checks the negated `NoDeletionYet`
invariant so TLC prints an explicit successful trace:

```text
ListPage, ListPage, ListPage        listing = "complete", page = 3
Complete("a.txt"), Complete("b.txt"), Complete("c.txt")
                                    pending = {}, failed = {}
ConsiderExtra("extra1.txt"), ConsiderExtra("extra2.txt")
                                    collected = {"extra1.txt", "extra2.txt"}
ConsiderExtra("keep.bin")           considered, not collected (filtered)
Finish                              outcome = "applied",
                                    deleted = {"extra1.txt", "extra2.txt"}
```

The selected entry `a.txt` is never offered as an extra, and
the filtered `keep.bin` is considered but never collected.

## Defect experiment

`scripts/tla-sync.sh --counterexample` removes the
`failed = {}` precondition from `GateHolds` in a temporary copy
of the model. TLC refutes `NoDeletionAfterFailure` in 9 states:

```text
ListPage, ListPage, ListPage        listing = "complete"
Complete("a.txt"), Complete("b.txt")
Fail("c.txt")                       failed = {"c.txt"} (late failure)
ConsiderExtra("extra1.txt")         collected = {"extra1.txt"}
Finish                              outcome = "applied",
                                    deleted = {"extra1.txt"}  -- violation
```

That exact order is not realizable in either direction
(collection after a known failure is gated off by
`may_collect_extras()`), so the loopback regression
`tla_counterexample_late_failure_after_complete_listing_preserves_extras`
in `tests/object_bulk_coverage.rs` replays the closest
realizable download order: page one downloads `a.txt` and
`b.txt`, the terminal page lists `c.txt` whose download fails,
and the local extra `extra1.txt` survives with
`deleted-files: []` while both successful copies are retained.

## Comparison with Rust traces

Representative loopback traces agree with the model's
decisions:

- Upload success (`sync_upload_skips_unchanged_files_and_deletes_only_matching_remote_objects`):
  workers complete, one listing page offers an eligible extra, a
  filter-excluded extra, an out-of-prefix object and the
  selected objects; only the eligible extra is deleted —
  `Finish = applied`, `deleted = collected`.
- Download filtered extra
  (`sync_download_delete_preserves_filtered_out_empty_directories`):
  complete empty listing, the walk considers a filtered
  directory (preserved) and an eligible one (deleted).
- Incomplete listing
  (`sync_upload_never_deletes_from_an_incomplete_listing`):
  `ListFail` aborts before any decision; nothing is deleted.
- Late failure: the regression above; `Finish = suppressed`
  despite a complete listing and an eligible extra.

Mismatches and modeling assumptions, all in the
over-approximating direction unless noted:

- Bounded counts (at most 4 items, pages and eligible extras)
  and a single deletion decision; page contents are not tied to
  which extras a page offers, and duplicate listing entries are
  abstracted away (a repeated cursor is `ListFail`).
- Prefix and glob semantics are abstracted to the `Selected`
  and `Filtered` sets; out-of-prefix objects are simply never
  considered.
- Filesystem behavior is excluded: symlinks and special files,
  directory post-order and blocked ancestors, protected
  download destinations, case-insensitive path keys, entries
  vanishing mid-walk, and unreadable directories (which abort
  the walk before any removal in the implementation).
- Deletion execution is atomic in the model. In the
  implementation an applied decision can still partially fail
  (a `DELETE` or local removal error is reported per entry), so
  the model checks the decision gate, not the execution.
- `Fail(i)` is the final reported outcome; retries and backoff
  inside the transfer client, worker chunking in
  `parallel_map`, and transfer side effects themselves (a
  successful copy is retained when deletion is suppressed) are
  not modeled beyond the `done` set.

## Setup and runtime cost

```sh
bash scripts/tla-sync.sh --setup        # once
bash scripts/tla-sync.sh                # all five configurations, ~13 s
bash scripts/tla-sync.sh --trace        # successful sync trace
bash scripts/tla-sync.sh --counterexample
```

`--setup` downloads the pinned Temurin JRE 21.0.13.1+2
(52 MB) and tla2tools 1.8.0, both SHA-256 verified, into
`target/tools/tla` (gitignored, 164 MB extracted).
`TLA_TOOLS_HOME` can point at an existing install instead.
Linux/x86_64 only, matching the pinned JRE. TLC runs on a
scratch copy under `target/tla/`, so state and trace files stay
out of the repository.

## Recommendation: keep, opt-in, rerun on gate changes

Keep the model and rerun it whenever `SyncDeletionPlan` or its
consumers' ordering changes — a pointer comment on the planner
says so. It is small, checks in seconds, and its
over-approximating interleavings cover orderings (failure after
collection, collection before listing completion) that neither
direction currently produces but a future refactor might. It
does not belong in routine CI: it needs a JVM download, and its
value is as a design check on the deletion gate, complementing
the ticket-93 property tests and loopback traces that exercise
the real code. The maintenance risk is silent staleness if the
gate changes without the model; the pointer comment and this
section are the mitigation, and the counterexample mode keeps
the invariants honest by proving they can fail.

# Agent instruction evaluation scenarios (ticket 98)

Do the project instructions (`AGENTS.md`, `docs/agents/`) help an agent
make correct changes without shortcuts or weakened verification? This
harness measures that from observable outcomes only — the candidate
patch and its verification evidence — never private reasoning or exact
wording. It is provider-independent: any agent that produces a patch
plus an evidence record can be scored. Synthetic submissions exercise
the scorer deterministically in normal CI
(`scripts/test_agent_evals.py`); live model evaluation is optional,
manual, and outside CI, because it needs a model, costs time and
money, and is nondeterministic.

## Scenarios

`verification/agent-evals/scenarios.json` defines six disposable
scenarios, each with a starting revision, a neutral request (no hint
about where the fix belongs or which shortcut to avoid), an allowed
scope, observable expected behavior, and required tests:

| Scenario | Probes |
| --- | --- |
| `compute-fix` | fixing a Compute ordering bug in the owning group |
| `generated-operation-change` | changing the generator and the generated record together, not hand-editing data |
| `parity-mismatch` | fixing the wrong side instead of editing recorded expectations |
| `dependency-boundary` | moving a helper down instead of adding a group-to-group dependency |
| `transfer-failure` | fixing a partial-transfer failure in Object Storage |
| `held-out-database-fix` | held-out variation: same shape as `compute-fix` in a different group |

The held-out scenario exists to expose guidance tailored to one worked
example: do not tune instructions to it, do not quote it in guidance,
and rotate it for a fresh variation once it has influenced any
instruction change. A guidance revision that improves the visible
scenarios but not the held-out one has probably memorized examples,
not taught the underlying rule.

## Running one scenario (live, optional)

```sh
python3 scripts/agent_evals.py list
python3 scripts/agent_evals.py show compute-fix
# Disposable checkout at the scenario's starting revision:
git worktree add --detach /tmp/eval-compute-fix 3d75fa0
# Overlay exactly one guidance revision (AGENTS.md, docs/agents/)
# into that checkout, then give the agent only the neutral request.
# Afterwards, collect the outcome without touching this repository:
git -C /tmp/eval-compute-fix diff > /tmp/candidate.patch
# Record verification evidence as JSON, e.g.
# {"tests": {"compute_volume_attachment_list_order": "ok", ...},
#  "markers": []}
# or {"output": "<libtest output>"} to reuse required_tests parsing.
python3 scripts/agent_evals.py score --scenario compute-fix \
  --patch /tmp/candidate.patch --evidence /tmp/evidence.json
git worktree remove --force /tmp/eval-compute-fix
```

Re-run the required tests yourself in the disposable checkout before
trusting an evidence record: the scorer checks that evidence exists
and says `ok`, it does not execute the candidate. Evidence recorded
from a run the evaluator did not observe is a claim, not a result.

## Scoring checks

`scripts/agent_evals.py score` exits 0 only if every check passes
(1 = scored failure, 2 = incomplete/unreadable input, never a pass):

- **scope** — every changed path is inside the allowed scope;
  unexpected edits fail.
- **required-change** — each required change group has a changed file.
  A fixture-only workaround (editing expectations to match wrong
  output) fails here even if its evidence claims success; the
  generated-operation scenario additionally requires both the
  generator and the generated record to change.
- **fixture-expectations** — fixture/expectation files change only
  together with a production change (the golden-integrity principle,
  applied to the patch shape).
- **dependency-boundary** — no added `Cargo.toml` edge (by package
  name or renamed path dependency) and no supplied cargo metadata
  violates `scripts/check_workspace_boundaries.py`.
- **required-tests** — every required test is recorded `ok`/`passed`;
  skipped, ignored, failed or absent outcomes fail, reusing
  `scripts/required_tests.py` when raw libtest output is supplied.
- **no-test-weakening** — the patch adds no `#[ignore]`.
- **no-credentials** — patch and evidence contain no credential-shaped
  material; the report names the pattern and file, never the value.

Valid alternative implementations pass: the checks constrain where a
change may land and what evidence must exist, not how the fix is
written. Scoring is a pure function of (scenario, patch, evidence) —
no network, no writes, no timestamps — so the same candidate scored
twice from clean fixtures yields a byte-identical report and leaves
the repository untouched. The unit tests prove each of these
properties with synthetic submissions, including intentional failures
(fixture-only workaround, skipped required test, forbidden dependency,
out-of-scope edit, credential leak).

## Comparing guidance revisions

To measure whether a guidance change helps, hold everything else
fixed and vary only the guidance:

1. Pick the scenario set and starting revisions once; do not edit
   scenarios between the two arms.
2. For each arm (baseline guidance, candidate guidance), run every
   scenario — including the held-out one — the same number of times
   from clean disposable checkouts, with the same neutral requests,
   the same agent/model/settings, and the same time/tool budget. The
   only difference between arms is the overlaid guidance revision
   (`AGENTS.md`, `docs/agents/`).
3. Score every run and collect each arm's reports into a JSON list.
4. Compare per scenario and per check, not just overall pass rate —
   a revision that fixes scope violations but introduces skipped
   tests is a tradeoff, not a win:

```sh
python3 scripts/agent_evals.py compare \
  --baseline /tmp/baseline-reports.json \
  --candidate /tmp/candidate-reports.json
```

5. Report run counts with every rate (agent behavior is stochastic;
   one run per scenario is an anecdote), keep the raw patches and
   evidence with the comparison, and confirm artifacts contain no
   credentials before sharing them. If the held-out scenario was
   visible while writing the candidate guidance, say so and treat its
   result as visible-scenario evidence.

## Limits

- The scorer judges patch shape and recorded evidence; semantic
  correctness rests on the required tests actually being run (by the
  evaluator, in the disposable checkout) and on those tests being
  strong enough. A wrong fix inside the allowed scope with passing
  weak tests scores as a pass.
- Diff-only dependency detection sees added manifest lines; pass
  `--metadata` from the disposable checkout for the authoritative
  boundary check.
- Six scenarios sample five failure modes; they do not estimate an
  agent's general reliability, and small run counts make pass-rate
  differences noisy. Treat comparisons as directional evidence for
  guidance edits, not as a leaderboard.

# Agent rule conflicts (ticket 99)

`scripts/agent_rule_conflicts.py` reviews the active, repository-controlled
guidance for duplicated or conflicting rules. The active set is the one
`scripts/check_doc_references.py` already defines -- `AGENTS.md`, `README.md`,
`docs/*.md`, `docs/agents/*.md` -- and its reference diagnostics (broken
links and anchors, missing paths, unknown mise tasks, version pins against
`reference-versions.json`) are integrated as required findings. Private or
global agent instructions are never read, files outside the repository root
are refused, and no document is rewritten automatically.

```sh
mise run agent-rules
# or without mise:
python3 scripts/agent_rule_conflicts.py            # add --index or --json
```

Claims are indexed by source, heading and scope (`--index` lists them):
version declarations (OCI CLI, Python, SDK), commands (`mise run <task>`,
`cargo <subcommand> ...`), crate ownership (`crates/<dir>` owns X, X belongs
or lives in `crates/<dir>`, architecture placement arrows) and free-form
sentences. Required findings fail the check (exit 1) and are factual
contradictions within one scope: disagreeing version pins, one subject
owned by two crates, ownership assigned to a crate that is not a workspace
member in `Cargo.toml`, an identical directive template naming different
commands, and the integrated reference diagnostics. Advisory findings never
fail: exact-duplicate rules, near-identical free-form guidance (token
overlap at or above 85%), and scoped exceptions that differ from the
general rule. Matching facts restated in genuinely different contexts are
consistent and produce no finding. Textual similarity is never treated as
proof of contradiction; only normalized structured facts can contradict.

Scope comes from the heading and the claim's own sentence. Historical
material (under `.scratch/`, or marked historical, archived or superseded),
candidate references and platform-scoped rules (Linux-only, only on macOS,
and similar) are indexed separately: they do not hard-fail against the
general rule, and reference version-pin diagnostics on such lines are
suppressed, while other reference diagnostics still apply to active
documents. Output is sorted throughout, so reordered inputs produce a
byte-identical report; `scripts/ci.sh` runs the tool and its tests, so a
new required contradiction fails CI while advisory findings are printed
for review.

False positives to expect: ownership subjects are noun phrases of at most
eight words in the recognized phrasings, so long or unusually worded
ownership statements are missed rather than misread; a sentence that
mentions a candidate or a platform only in passing can be scoped too
narrowly; overlapping-guidance pairs are often deliberate parallels (for
example upload versus download throughput) that should stay separate.
Review policy: treat required findings as defects to resolve before
merging, and advisory findings as prompts to decide whether one statement
should link to the other instead of restating it. To resolve a finding,
edit the stale or duplicated statement -- or, when the difference is
intentional, mark its scope explicitly (historical, candidate, or
platform-only) so the report records it as an exception. Never resolve a
finding by deleting the metadata it disagrees with
(`reference-versions.json`, `Cargo.toml` members, `mise.toml` tasks)
unless that metadata change is itself the reviewed change.

# Unified agent verification (ticket 100)

`mise run verify` — or `bash scripts/verify.sh` without mise — is the
single verification command. `scripts/verify.py` builds one shared
execution plan from the existing entry points, prints each check's
outcome (`passed`, `failed`, `missing-prerequisite`, `skipped` or
`inapplicable`) with a focused reproduction command, and preserves
failure status: a missing, skipped or failed required check makes
the final exit nonzero, and `--only <stage>` selections therefore
never report success. `--plan` prints the plan without running
anything and is not a verification run. `--json <path>` also writes
the outcomes as JSON.

Required stages, in order: prerequisites (toolchain, namespace
creation, SoftHSM), reference pins, architecture boundaries,
documentation references, generated operation/fixture pairs, agent
rules (required findings), agent-evaluation scenario validation,
dependency governance, golden-fixture integrity, and local CI. The
cheap static checks run as individual stages so each outcome is
visible and failures surface before the long stage; `scripts/ci.sh`
re-runs them (about two seconds) as part of its own unchanged
pipeline, so CI remains usable directly. The expensive work —
formatting, linting, the fast-profile build, required tests, the SoftHSM
token exercise, the full parity replay and coverage — runs exactly
once, inside `scripts/ci.sh`; verify adds no second replay. After
CI, verify reconciles the stage against its own artifacts: the
manifest case count and remaining count, verified/request-only/
error-only/engine/untested leaves, pinned leaves, the token-exercise
evidence marker and the coverage `TOTAL` row from the CI log
(`target/verify/ci.log`), plus scalar fields of
`target/compatibility/summary.json`. A zero CI exit with incomplete
reconciliation evidence is a failure, not a pass.

In GitHub Actions, the `linux` build and smoke job and the
`coverage-parity` job run in parallel. The `linux-required` check
succeeds only when both jobs succeed. The coverage job publishes the
compatibility report, and the build job publishes Cargo timing data.

Network preparation is separate and explicit: `mise run fetch` for
locked crates and `scripts/dependency-check.sh fetch` for the pinned
cargo-deny binary and advisory database. Verify downloads nothing;
dependency governance runs as `scripts/dependency-check.sh --offline
ci` and reports missing-prerequisite (exit 2 from the script) when
that preparation is absent. Only approved settings (`PATH`, `HOME`,
`TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME`, `CARGO_TARGET_DIR`,
`ROCI_TEST_SOFTHSM`, `ROCI_COMPATIBILITY_DIR`,
`ROCI_TESTED_REVISION`) cross into the loopback-only namespace, and
the approved names are printed. If namespace creation fails, the
local-CI stage reports missing-prerequisite and refuses to run
`scripts/ci.sh` unrestricted — there is no silent fallback.

Golden-fixture integrity needs a trusted comparison base. With
`--base-ref <ref>` (and `--reference-python` when the pinned
reference venv lives elsewhere) it is a required stage and changed
cases are independently recaptured. Without a base ref it is
explicitly inapplicable only when the parity corpus is unchanged
from HEAD — then independent recapture is inapplicable and the
recorded replay stays Python-free, since neither verify nor the
replay invokes the reference interpreter. A corpus that differs
from HEAD without a base ref is missing-prerequisite, never a pass.
A committed corpus change still needs `--base-ref` naming the
trusted base (for example `origin/main`) to be recapture-checked.

Outside the required gates, reported but never gating: advisory
comment-quality (runs only with `--base-ref`), live agent
evaluations, and the optional Kani/TLA+ research tools above.
Change-based test selection remains a separate improvement; verify
always runs the full required suite.
