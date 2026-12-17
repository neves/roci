# CI performance

Measurements for the `Rust checks` workflow (`.github/workflows/check.yml`).
Raw sanitized inputs and the repeatable calculation live in
`.scratch/roci-improvements/ci-baseline-data.json` and
`scripts/ci_timing.py`:

```sh
python3 scripts/ci_timing.py collect <run-id>... -o data.json
python3 scripts/ci_timing.py analyze data.json --markdown
python3 -m unittest scripts.test_ci_timing  # from scripts/ directory
```

Only run/job/step identity and timestamps are stored. Cancelled runs,
failed runs, retries (attempt > 1, whose `created_at` predates the
attempt and inflates queue delay), and jobs with missing steps are
excluded from medians and listed separately.

## Baseline (ticket 26, 2026-12-16)

Ten runs collected; seven eligible (successful first attempts):
four pre-rust-cache (6264a8f…bf5748b) and three with
Swatinem/rust-cache (92f7cb1…af48644). Workflow structure (linux +
macos-15 + windows-2022 platform-smoke) was constant; code and cache
state were not, so era comparisons are indicative, not controlled.

| Era | n | Wall median (range) | Queue median | Runner-min median |
|---|---:|---|---|---|
| pre-cache | 4 | 528.5s (443–761) | 4s | 14.4 |
| rust-cache | 3 | 336s (321–372) | 4s | 10.5 |

Job duration medians: linux 516.5s → 332s, macos-15 139.5s → 120s,
windows-2022 216.5s → 186s. The linux job is the critical path in
every eligible run; its dominant step is "Verify and measure
coverage" (median 425s pre-cache, 274s with cache), followed by
"Prepare tools and locked dependencies" (84.5s → 24s; note this step
also shrank because `cargo install cargo-llvm-cov` hits the restored
cache — ticket 28). Cache restore itself costs a median 15s (linux),
8s (macos), 9s (windows); post-job save rounds to 0s in step
timestamps.

Queue delay to first job is negligible (median 4s), but individual
jobs can start late: in run 49664913867 (bf5748b) the macos-15 job
started 606s after run creation, extending wall time to 761s even
though the linux job took 624s. Wall time therefore cannot be
inferred from the critical job alone; the calculation reports queue,
wall, and summed runner minutes separately.

Excluded examples kept in the data: attempt 2 of 49679442578
(queue would read 537s), failed 49798434616, cancelled 49779588647.

## Dependency cache effectiveness (ticket 27, 2026-12-16)

Controlled pair: run 49679442578 at 980fcf7, attempt 1 cold
("No cache found" on all three jobs, confirmed in logs) vs attempt 2
warm (exact "Cache hit" on the keys attempt 1 saved). Same revision,
same workflow, queue excluded. No caches were evicted or modified;
this only reads existing history.

| Job | Cold | Warm | Net | Restore (warm) | Save (cold) | Archive |
|---|---:|---:|---:|---:|---:|---:|
| linux | 486s | 305s | -181s (-37%) | 4s | 11s | 383 MB |
| macos-15 | 146s | 102s | -44s (-30%) | 5s | 11s | 160 MB |
| windows-2022 | 250s | 153s | -97s (-39%) | 9s | 8s | 181 MB |

Where the linux saving lands: tool preparation 67s → 12s (the
`cargo install cargo-llvm-cov` is served from the restored cache)
and the verify/coverage step 400s → 284s (dependency compilation
reused; workspace crates still rebuild). Platform smoke savings are
almost entirely the first release test build (macos 94s → 47s,
windows 151s → 62s); later steps are unchanged within noise.
Restore+save overhead (≤15s combined) is an order of magnitude
below the saving on every platform.

Later exact hits confirm the pattern at a newer key
(run 49781292253, af48644): linux archive 513 MB restored in ~9s of
log time, macos 160 MB, windows 181 MB, all "Cache hit", no partial
restores observed. Keys embed job, OS, arch, and a lockfile-derived
hash (`v0-rust-<job>-<os>-<arch>-<hash>-<hash>`), so compiled
objects are never shared across platforms. Total cache footprint
observed via the caches API: ~1.45 GB across six entries (two
generations), well under the 10 GB repository limit; the older
generation was last accessed the same day, so no eviction pressure
is evident.

Caveat: one controlled pair plus era medians from ticket 26; runner
variance between attempts is included in these numbers, not removed.
The direction and rough magnitude agree across all three platforms
and with the era medians, so the cache is clearly net-positive and
no key change is warranted by this evidence.

## Coverage tooling installation (ticket 28, 2026-12-16)

The linux job now caches `~/.cargo/bin/cargo-llvm-cov` (4.7 MB)
under `cargo-llvm-cov-0.9.4-<os>-<arch>` and installs through
`scripts/install-cargo-llvm-cov.sh`, which reuses the binary only
if it reports exactly `cargo-llvm-cov 0.9.4` and otherwise falls
back to the previous locked source install. This decouples the
tool from rust-cache key churn (lockfile changes previously
recompiled it: prepare step 67s cold vs 12s warm in ticket 27).

Local measurements (this VM, rustc 1.100.1): cold locked source
install 2m05s wall; warm verified reuse 0.005s; a planted
wrong-version binary was rejected and replaced. Coverage results
unchanged: same pinned version, full offline coverage run
100.00% (19,156 regions / 1,663 functions / 16,221 lines, 0
missed). Hosted-runner timing of the new cache step itself is not
yet observed; expected cost is a ~5 MB restore, seconds at most.

## Formatting job (ticket 29, 2026-12-16)

`check.yml` gains a `format` job (checkout + rustfmt component +
`cargo fmt --all --check` only); triggers, concurrency group, and
read permissions unchanged, so a formatting failure fails the
workflow. The linux job and local `scripts/ci.sh` keep their
formatting check. Previously the first formatting result arrived
inside the linux verify step, after queue, cache restore, and tool
preparation (ticket 26 medians: ~4s + 15s + 24s before ci.sh even
starts); the format job needs only checkout and rustfmt. Locally
the check itself takes 1.7s clean and 0.8s to report a defect.
Hosted timing not yet observed (no push in this batch).

## Independent Clippy evaluation (ticket 30, 2026-12-16)

Decision: keep Clippy sequential inside the linux job; do not split.

Measurements (local VM, rustc 1.100.1, locked workspace, all
targets, `-D warnings`): warm clippy 8.8s; fresh-target clippy
(simulating an independent job's dependency checking) 69.4s.
Hosted time-to-lint today, from ticket 26 step medians: queue ~4s
+ checkout ~5s + cache restore ~15s + tool preparation ~24s +
fmt ~2s + clippy — roughly 60–80s, because Clippy is already the
second command in `scripts/ci.sh`. An independent job would still
pay queue, checkout, and either cache restore or fresh dependency
checking, saving at most the ~24s preparation step while adding a
whole runner job (checkout, restore/save, duplicate dependency
checking; ~2–3 runner-minutes) to every run. That trade is not
worth <30s of lint latency. A warning planted in a member test
target (`crates/database/tests`) fails the identical command with
exit 101 and the expected diagnostics, so scope is unchanged in
either layout; local CI entry point untouched.

## Parity duplication (ticket 31, 2026-12-16)

Inventory: `scripts/ci.sh` ran the full parity corpus twice — fast
profile (`--test parity --test iam_smoke`, optimized, compatibility
report) and again inside coverage (`cargo llvm-cov --workspace`,
instrumented debug, all tests). Identical cases and assertions; the
distinct artifacts were the optimized binary and the instrumented
one. The release build only compiles (ThinLTO) and runs nothing.

Change: the corpus now runs once, instrumented, in coverage, and
that replay writes the compatibility report (rendered afterwards,
status preserved). Optimized execution confidence is retained via
fast-profile `iam_smoke` (signed loopback requests, startup) plus
the release build. No noninstrumented binary substitutes for covered
execution.

Evidence (local VM, warm): before, fast parity+iam_smoke 97.5s,
9,575/9,575 cases, report totals 9,247 verified / 148 missing.
After, full `scripts/ci.sh` exit 0 in 10m07s, coverage 100.00%
(19,156 regions / 1,663 functions / 16,221 lines, 0 missed), and
the coverage-generated report entries are byte-identical to the
fast-generated ones. The removed phase is ~95s of replay locally;
hosted saving not yet observed. Intentional failures in a
disposable worktree: corrupted case stdout fails `manifest_status`
under llvm-cov (exit 101, named case), and an uncovered function
fails the zero-uncovered report gate (exit 1).

## Cargo timing artifacts (ticket 32, 2026-12-16)

Existing builds now emit timing reports: the linux release build in
`scripts/ci.sh` and the first platform-smoke test invocation use
`--timings` (no second build). Each job clears
`target/cargo-timings` before building, writes `metadata.txt`
(revision, attempt, runner, Cargo version, profile) afterwards, and
uploads `cargo-timings-<job>-<runner>-<sha>-<attempt>` with 14-day
retention, `if: always()`, `if-no-files-found: ignore`, so a failed
or fully cached build cannot be attributed a stale report and the
upload cannot mask the original status. Warm builds report only
units that actually recompiled. Local verification: fresh
`roci-compute` release build report lists roci-compute,
roci-cli-engine, and roci-oci-core units; a planted compile error
exits 101 and leaves only that attempt's report. Downloading a
hosted artifact awaits the next push.

## Platform smoke consolidation (ticket 33, 2026-12-16)

The macOS/Windows smoke job ran four sequential `cargo test`
invocations (iam_smoke startup, download replacement, session
store, config permissions; release, exact filters). Hosted run
49780396811: after the first step (64s macos / 101s windows,
mostly compilation), the remaining three took 42s / 53s compiling
their targets sequentially. `scripts/platform-smoke.sh` now builds
all four executables in one Cargo invocation (parallel target
compilation, `--timings` retained) and runs each directly with its
exact filter, asserting exactly one test ran (session store: at
least one; currently 2). Same tests, release profile, offline.
Local warm: consolidated 5.7s vs four invocations 6.3s — no warm
regression; the benefit is cold/cache-warm compilation overlap,
not yet observed on hosted runners. A renamed filter fails the
script (exit 1) instead of passing as zero tests.

## CI cancellation verification (ticket 34, 2026-12-16)

`check.yml` concurrency group is `${{ github.workflow }}-${{
github.ref }}` with `cancel-in-progress: true` (af48644): branch
pushes key on `refs/heads/<branch>`, pull requests on
`refs/pull/<n>/merge`, so only same-ref Rust checks cancel each
other. Tags do not trigger Rust checks (branch/PR triggers only);
`release.yml` triggers on `v*` tags with group `release-<ref>` and
no `cancel-in-progress`, so release runs queue rather than cancel
(existing evidence: run 49375296451, tag v0.0.1, success).

Disposable-branch experiment (branches deleted afterwards): two
rapid pushes to `ci-cancel-test-34` — run 49892603078 (b828ba9)
cancelled, run 49892680580 (8158876) completed success. A control
branch pushed during the newest run (run 49892767982) stayed
in_progress unaffected; it was then cancelled manually for cleanup.
Historical corroboration: the 2026-12-16 snapshot-deletion pushes
cancelled runs 49779222226…49779588647 on main, newest
49780396811 succeeded. Pull-request-ref cancellation was not
exercised live; it follows from the same ref-keyed group.

## Required test execution (ticket 83)

A green required check must mean its intended test executed.
`scripts/required_tests.py` wraps required selections, preserves the
runner status, and verifies libtest outcome lines: every named test
must report `ok`, evidence markers must appear, and a minimum pass
count must be met; zero-match and ignored-only selections fail even
when Cargo succeeds. Linux CI (`scripts/ci.sh`) runs strict mode
(`ROCI_REQUIRE_TESTS=1`, passed through `scripts/offline.sh`): the
SoftHSM signing test `signs_with_a_temporary_software_token` is
mandatory there (missing module fails with setup guidance), its
`ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified` marker
proves the token key signed loopback requests that verified, and
coverage runs strict too. macOS/Windows platform smoke verifies
`startup_smoke`, `download_replaces_existing_file_without_prompting`,
`platform_permission_warnings` and the session `store::tests` names.
Intentional ignores (`startup_benchmark`, `replay_command`) are
never required; local runs without strict mode keep the optional
SoftHSM path with a clear message.

## Test weakening (ticket 86)

Loss of regression protection must be visible in review even when
the remaining suite passes. Before accepting a change, compare
test discovery, definitions and CI selection with a trusted base:

```sh
mise run test-weakening origin/main
# or without mise:
python3 scripts/test_weakening.py --base-ref origin/main
```

`scripts/test_weakening.py` discovers Rust `#[test]` functions and
Python unittest methods syntactically, matches moved tests by
stable name (moves and exact-body renames are reported, never
automatic failures), and scans selection files for cargo/unittest
invocations plus the required-test evidence above. Confirmed
execution loss — a removed or newly ignored test, an unconditional
early return, an emptied body, a removed `--expect`/`--expect-marker`,
a lowered `--min-passed`, dropped strict mode, a raised coverage
threshold, or a selection narrowed to a strict subset — fails
until each finding is explicitly acknowledged after review with
`--acknowledge CODE:IDENTITY`. Heuristic strength warnings
(removed or fixture assertions, assertions replaced by a helper,
conditional ignores or guard returns, changed `#[cfg]`) are
advisory only, with old and new evidence and no assertion-count
threshold, because a syntactic diff cannot establish semantic
equivalence. Absent base history or failed discovery is
incomplete analysis (exit 2), never a pass. It is a review tool,
not a CI gate: CI has no trusted base, so `scripts/ci.sh` runs
only its unit tests. False positives are documented in the
script docstring before any rule beyond the deterministic set is
made mandatory; a normal run against `HEAD` on this tree takes
about 2.5 seconds.

## Comment quality (ticket 87)

New comments that conceal unfinished work or repeat the
implementation should be visible in review, without deleting
existing comments or blocking CI on subjective judgments. Before
accepting a change, lint only the comments that are new against a
trusted base:

```sh
mise run comment-quality origin/main
# or without mise:
python3 scripts/comment_quality.py --base-ref origin/main
python3 scripts/comment_quality.py --explain CQ001  # inspect a rule
python3 scripts/comment_quality.py --all             # audit every comment
```

`scripts/comment_quality.py` tokenizes Rust syntactically —
ordinary and nested block comments, doc comments, and string, byte,
C and raw-string literals (comment markers inside them never start
a comment), plus char literals versus lifetimes — and compares
normalized comment groups with the base, so pre-existing and
verbatim-moved comments are never flagged. The narrow advisory
rules are CQ001 untracked workaround/TODO (marker with no issue,
ticket or URL reference in the group), CQ002 stale change narrative
("previously", "used to", "in this commit"), and CQ003
commented-out code. Documentation comments, safety explanations
and generated files are exempt and stay intact; there is no
URL-only rule (no comment must carry a URL, and a bare-URL comment
is not flagged). Findings carry `path:line:column`, the rule, an
excerpt, a suggestion (a test, a clearer name, or a tracked issue)
and the `--explain` command. They never fail the run unless
`--fail-on-advisory` is passed explicitly; absent base history or
an unterminated comment/string is incomplete analysis (exit 2),
never a pass. CI has no trusted base, so `scripts/ci.sh` runs only
its unit tests.

Acceptable comments that produce no finding:

```rust
// OCI CLI 3.98.0 reference prints no trailing newline here; match
// the pinned upstream output.
// Retry-After is in seconds, not milliseconds:
// https://example.com/rfc9110#retry-after
// Resolve every write relative to the open root, including the
// final install, so swapping a component to a symlink cannot
// redirect the write outside the destination.
```

Measured on this tree at introduction: `--all` finds 493 comment
groups (245 documentation, 247 ordinary, 1 safety — the symlink
explanation above, retained in
`crates/object-storage/src/transfer/bulk/download.rs`) and 0
advisory warnings; against `HEAD~10`, 54 new groups also produce
0. A manual sample of 20 ordinary comments (every twelfth) were
all true negatives explaining an invariant or reference behavior,
so there were no false positives to classify; CQ002/CQ003 remain
heuristic phrasing/syntax matches and stay advisory. Only CQ001
(marker present, no reference present) is deterministic enough to
consider enforcing later, and only while the tree stays clean
under `--all`. A whole-tree audit takes about 0.5 seconds.
