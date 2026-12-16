# Performance measurements

`scripts/performance.py` measures an existing executable with fresh
processes and prints one JSON document per benchmark: raw samples, median,
p95, spread, and the context needed to reproduce the result (binary size
and digest, profile, revision, host, cache state). Every sample's exit
status and output are validated before its timing is accepted, so a
failing or wrong-output run aborts instead of looking fast.

Build once, then measure. Compilation, help rendering and network work are
excluded from the startup metric.

```sh
cargo build --locked --release
python3 scripts/performance.py startup \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 50 --warmups 5
```

## Startup baseline

Fresh-process `--version` latency, isolated home, warm OS page cache
(executable just built; no cold-cache claim), 5 warm-ups, 50 samples,
10 s per-sample timeout. Host: Linux x86_64 VM, 4 visible CPUs (~1.5
shared), rustc 1.100.1, release profile (ThinLTO), revision `5f68292`,
executable 19,645,624 bytes.

| Run | Median | Min | p95 | Max | Spread |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 7.12 ms | 5.78 ms | 8.27 ms | 8.66 ms | 2.88 ms |
| 2 | 5.77 ms | 5.52 ms | 6.78 ms | 6.89 ms | 1.37 ms |

Run-to-run median variation on this shared-CPU host is ~1.3 ms (~20%), so
treat single-run medians as approximate and compare repeated runs on the
same machine before calling a change a regression.

## Command resolution plus help rendering

`performance.py help` renders help at four levels of the command tree in
fresh processes with an isolated home. The metric is resolution plus
rendering, not isolated parser CPU time. Each sample must return the
intended page (usage heading plus representative flags, expected stream
and exit status — service help renders to stderr with exit 2, matching
the reference), byte counts must be stable, and the isolated home must
stay empty, so no configuration side effects or requests occur.

```sh
python3 scripts/performance.py help \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 30 --warmups 3
```

Baseline at revision `74b0e8f`, same host/profile as startup above,
30 samples per case, two runs:

| Case | Bytes | Median run 1 | Median run 2 | Spread range |
| --- | ---: | ---: | ---: | ---: |
| root `--help` | 25,782 | 7.22 ms | 6.31 ms | 1.18–3.29 ms |
| service `iam --help` | 2,892 | 12.36 ms | 11.81 ms | 8.45–9.94 ms |
| generated `iam availability-domain list --help` | 2,569 | 10.55 ms | 10.41 ms | 2.31–4.34 ms |
| custom `compute volume-attachment list --help` | 3,775 | 12.54 ms | 11.90 ms | 4.02–6.35 ms |

## Signed request, pagination and rendering

`performance.py signed` extends the IAM loopback benchmark
(`tests/iam_smoke.rs`) with deterministic scenarios served by a local
fixture server; keys and server are prepared outside timed sections and
each sample is a fresh process. Every request's target sequence is
checked exactly and its rsa-sha256 signature is cryptographically
verified with OpenSSL against the temporary key; rendered rows must match
the fixture before a timing is accepted. This measures user-visible
latency under controlled local conditions only — no Internet latency, no
inference about real OCI service performance.

```sh
python3 scripts/performance.py signed \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 20 --warmups 3
# Rehearsal: each injected fault must fail the run
python3 scripts/performance.py signed --binary target/release/roci \
  --samples 2 --warmups 0 --inject-fault missing-page
```

Baseline at revision `436ade8`, same host/profile, 20 samples per case,
two runs:

| Case | Requests | Response bytes | Median run 1 | Median run 2 |
| --- | ---: | ---: | ---: | ---: |
| one-page `iam region list` (JSON, 45 rows) | 1 | 1,735 | 18.59 ms | 18.20 ms |
| paginated `iam user list --all` (JSON, 3×20 rows) | 3 | 2,920 | 53.79 ms | 54.88 ms |
| one-page `iam region list` (table, 45 rows) | 1 | 1,735 | 11.75 ms | 11.96 ms |

## Peak memory

`performance.py memory` reports peak resident set size for startup, a
representative list and a larger response. Collection is platform
specific: a tiny native helper (`scripts/peak-rss.c`, compiled on demand
with cc/gcc/clang) forks the CLI and reads its `ru_maxrss` via `wait4`,
so each child is measured independently of the fixture server and of
previous processes. This matters because `ru_maxrss` is a high-water
mark inherited across fork — measuring from the Python parent reported
the parent's peak (~17–22 MiB) instead of the child's. Raw units are
recorded (KiB on Linux, bytes on macOS) with the conversion to bytes;
unsupported platforms or a missing compiler fail explicitly, and failed
processes or missing measurements are never stored as zero. No memory
budget is enforced.

```sh
python3 scripts/performance.py memory \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 10
python3 scripts/performance.py memory --binary target/release/roci \
  --samples 10 --reverse   # cumulative-accounting check
```

Baseline at revision `768d4ac`, Linux x86_64, 10 samples per case,
median peak RSS; forward and reverse order agree:

| Case | Forward | Reverse |
| --- | ---: | ---: |
| startup `--version` | 3.64 MiB | 3.65 MiB |
| `iam region list` (45 rows) | 7.36 MiB | 7.39 MiB |
| `iam region list` (5,000 rows) | 10.00 MiB | 10.04 MiB |

## Object Storage upload throughput

`performance.py upload` uploads deterministic payload files (generated
outside timing) to a loopback fixture server — never a real bucket —
and validates every sample before accepting it: create/part/commit
ordering, each part's offset-implied byte count and SHA-256 digest, the
commit's part list in order, and the reconstructed object's digest.
An explicit `--part-size 1` selects 1 MiB parts so the exact-boundary
and final-short-part layouts run without a 128 MiB fixture; part size,
concurrency (4), retry configuration (`--no-retry` for the baseline),
observed retries, payload and verified useful bytes per second (payload
counted once, however many deliveries) are recorded per case with raw
samples, medians and spread. The timed interval is the whole CLI
invocation, so startup, signing and create/commit requests are
included; this is loopback throughput, not real OCI service
performance, and no production transfer defaults are tuned here.

```sh
python3 scripts/performance.py upload \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 10 --warmups 2
# Rehearsals: a failed part must fail the run with no sample counted;
# a duplicate delivery (first delivery of part 2 fails, the retry
# redelivers it) must count the part's bytes once, retries = 1.
python3 scripts/performance.py upload --binary target/release/roci \
  --inject-fault failed-part
python3 scripts/performance.py upload --binary target/release/roci \
  --inject-fault duplicate-part
```

Baseline at revision `6e7c309`, same host/profile as startup above,
10 samples per case, two runs, median verified useful throughput:

| Case | Requests | Median run 1 | Median run 2 |
| --- | ---: | ---: | ---: |
| small single-part (64 KiB) | 1 | 4.9 MiB/s (12.66 ms) | 5.1 MiB/s (12.35 ms) |
| exact boundary multipart (8 MiB, 8×1 MiB) | 10 | 121.5 MiB/s (65.86 ms) | 131.1 MiB/s (61.10 ms) |
| final short part multipart (8 MiB + 512 KiB, 9 parts) | 11 | 111.4 MiB/s (76.29 ms) | 116.2 MiB/s (73.25 ms) |

The small-object rate is dominated by process startup, not transfer.
Multipart spread was 12.6–39.7 ms on this shared-CPU host. The
duplicate-part rehearsal observed 1 retry, 10 deliveries for 9 parts
and counted the 8,912,896-byte payload once (7.54 MiB/s including the
retry backoff); the failed-part rehearsal exited 1 with no commit
request and no sample reported. Temporary payload files and the
isolated home are removed after every run (`temporary_files_removed`
is verified, not assumed).

## Object Storage download throughput

`performance.py download` serves deterministic payloads from the same
loopback fixture and downloads them with `os object get` (a HEAD probe
plus the GET, 2 requests per sample) to a fresh temporary file per
sample, or to streamed stdout (`--file -`) which the harness drains
promptly in chunks while computing its SHA-256 — no terminal rendering
is measured. Payload generation, destination creation and the
post-run byte/digest/CLI-result checks sit outside the timed interval;
the timed interval is the whole CLI invocation. Payload size,
destination mode, elapsed samples (raw, median, spread), request
count, completion status and verified useful bytes per second are
recorded per case; empty payloads report no rate rather than a
manufactured zero. Cleanup of every sample destination is verified.

```sh
python3 scripts/performance.py download \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 10 --warmups 2
# Rehearsals: both must fail the run, verify file state, report no sample
python3 scripts/performance.py download --binary target/release/roci \
  --inject-fault short-response
python3 scripts/performance.py download --binary target/release/roci \
  --inject-fault failed-destination
```

Baseline at revision `da62bc6`, same host/profile as startup above,
10 samples per case, two runs, median verified useful throughput:

| Case | Median run 1 | Median run 2 |
| --- | ---: | ---: |
| empty to file (0 bytes) | 19.70 ms | 19.75 ms |
| small to file (64 KiB) | 3.2 MiB/s (19.63 ms) | 3.2 MiB/s (19.46 ms) |
| large to file (8 MiB) | 67.6 MiB/s (118.36 ms) | 67.5 MiB/s (118.55 ms) |
| empty to streamed stdout (0 bytes) | 19.94 ms | 19.20 ms |
| large to streamed stdout (8 MiB) | 47.5 MiB/s (168.57 ms) | 47.5 MiB/s (168.35 ms) |

Empty/small latency is the two signed requests plus startup, not
transfer. The streamed rate includes the harness draining and hashing
stdout in Python; the file rate includes the CLI's atomic
temp-file-then-persist save. Large-case spread was 1.5–1.8 ms (file)
and ~51–52 ms (streamed) on this shared-CPU host.

Documented failure behavior, verified by the rehearsals (both exit 1
and report no sample): a short response (full `Content-Length`
declared, 1,000 bytes withheld) leaves a fresh destination absent with
no temp leftovers and a pre-existing destination's content intact,
while streamed mode emits the partial bytes before the CLI fails; a
failed destination (missing parent directory, or the destination is a
directory) exits nonzero, creates nothing, and leaves the directory
intact and empty. Invalid samples are always excluded, never reported
as throughput.

## Release executable size

`performance.py binary-size` reads staged release archives
(`roci-<platform>.tar.gz`, as produced by `scripts/package-release.sh`)
without rebuilding or altering them, and reports shipped executable
bytes separately from compressed archive bytes for every target in the
release matrix, with digests, target triple, version, revision,
stripping policy (`strip = true`) and release profile. Missing or
ambiguous executables and incomplete archives are rejected; absent
platform artifacts are reported as `absent`, never as zero. Windows
archives must contain `roci.exe`; Linux x64/arm64 and musl variants are
distinct rows.

```sh
gh release download v0.0.1 --dir target/release-archives
python3 scripts/performance.py binary-size \
  --archive-dir target/release-archives --version 0.0.1 --revision v0.0.1
```

Measured from the published `v0.0.1` release (archive digests verified
against its `SHA256SUMS`):

| Platform | Target | Executable bytes | Archive bytes |
| --- | --- | ---: | ---: |
| linux-x64 | x86_64-unknown-linux-gnu | 18,108,664 | 9,144,246 |
| linux-arm64 | aarch64-unknown-linux-gnu | 17,479,160 | 9,018,669 |
| linux-x64-musl | x86_64-unknown-linux-musl | absent | absent |
| linux-arm64-musl | aarch64-unknown-linux-musl | absent | absent |
| darwin-x64 | x86_64-apple-darwin | 17,640,176 | 9,034,217 |
| darwin-arm64 | aarch64-apple-darwin | 17,228,080 | 8,951,257 |
| windows-x64 | x86_64-pc-windows-msvc | 17,447,936 | 8,933,200 |

The musl targets are in the current release matrix but were not part of
the `v0.0.1` release, hence `absent`. For comparison, a locally built
release executable at revision `d191b0f` is 19,645,624 bytes.

## Compilation

`scripts/benchmark-builds.py` (the JSON benchmark from the command-crate
tickets, extended) measures clean, unchanged-warm and single-comment-edit
builds across the dev, fast and release profiles. Builds run in a
disposable source copy with per-profile target directories under
`target/benchmark-compilation/`; the developer's sources, `target/`
artifacts and caches are never edited, unrelated local changes are copied
as-is and recorded, and original digests, git status and existing
artifacts are verified unchanged afterwards, including on failure or
interruption. The first JSON record carries the context needed to
reproduce the run: compiler, machine, jobs, inherited/effective
`RUSTC_WRAPPER` state (the wrapper is disabled by default so sccache
cannot mask recompilation; `--keep-wrapper` measures with it), profile
definitions and target directories. Each build record lists rebuilt vs
fresh artifacts from Cargo's JSON messages, verified exactly: a group
edit rebuilds only that group plus `roci(lib)`/`roci(bin)`, a
shared-engine edit rebuilds the engine, every group and
`roci(lib)`/`roci(bin)`, and a warm build rebuilds nothing. Cargo
freshness is not a compiler-cache hit: `fresh == true` only means the
artifact was up to date in that target directory. The timed interval is
the whole `cargo build` invocation, so the final `roci(bin)` artifact
includes linking (and ThinLTO in release); Cargo does not split link
time out separately. Release optimization is unchanged.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p target/tmp
TMPDIR="$PWD/target/tmp" python3 scripts/benchmark-builds.py \
  --reps 2 --profiles dev,fast,release \
  --edits object-storage,compute,shared
# Rehearsals: both must fail, report no summary, leave originals untouched
python3 scripts/benchmark-builds.py --reps 1 --profiles dev --skip-clean \
  --inject-fault edit-failure
python3 scripts/benchmark-builds.py --reps 1 --profiles dev --skip-clean \
  --inject-fault interrupt-after-edit
```

Baseline at revision `1cd444d` plus the benchmark script changes, same
host as above (Linux x86_64 VM, AMD EPYC 9D25, 4 visible CPUs ~1.5
shared, 7.8 GiB RAM, rustc/cargo 1.100.1, Cargo default jobs, wrapper
disabled with inherited `RUSTC_WRAPPER=sccache` recorded and sccache not
installed), 2 repetitions per scenario, run with an unrelated local
change present. Medians in seconds, spread (max-min) in parentheses.
Clean rebuilds 186 targets in dev and 191 in fast/release, with zero
fresh artifacts; warm rebuilds none (first warm repetition
1.16–1.37 s from first-touch filesystem effects, second 0.20–0.23 s).

| Scenario | dev | fast | release | Rebuilt |
| --- | ---: | ---: | ---: | --- |
| clean | 91.960 (3.442) | 196.178 (2.285) | 193.177 (1.669) | all targets |
| warm unchanged | 0.677 (0.962) | 0.784 (1.146) | 0.803 (1.138) | none |
| edit object-storage | 2.804 (1.207) | 1.244 (0.037) | 87.188 (3.508) | group + `roci(lib)`/`roci(bin)` |
| edit compute | 2.307 (0.182) | 1.062 (0.357) | 83.055 (5.357) | group + `roci(lib)`/`roci(bin)` |
| edit shared engine | 3.983 (2.208) | 2.727 (1.412) | 96.933 (1.341) | engine + all groups + `roci(lib)`/`roci(bin)` |

Comment-only edits measure crate recompilation plus the final link, not
codegen changes from real edits. With 2 repetitions on a shared-CPU
host, small dev/fast differences are noise; the release edit cost is the
ThinLTO relink of `roci(bin)` regardless of edit location, while `fast`
keeps the edit cycle near a second. The disposable work directory
(~1.9 GiB after this run) is kept for inspection and `--skip-clean`
reuse; delete `target/benchmark-compilation/` to reclaim disk, or pass
`--remove-work-after`.

## History

`scripts/performance_history.py` stores benchmark output so comparable
samples can be retrieved over time. Each imported measurement becomes one
immutable, versioned record (schema 1) with metric, unit, direction
(`lower-is-better` latency/size/memory, `higher-is-better` throughput),
workload, revision, timestamp, environment, profile, sample count and the
raw values; summary statistics are always recomputed from the raw values
on retrieval, never trusted from the source document. The startup
benchmark was the first family imported; the same format covers
command-resolution, signed-request, peak-memory, upload/download latency
and throughput, binary size (absent platforms are skipped, never stored
as zero; an empty payload's missing throughput rate likewise), and
compilation (the JSON-lines output of `benchmark-builds.py`, which needs
`--revision` because it carries none). Future families can either add a
metric to the registry in the script or emit schema-1 records directly:
unregistered metrics are accepted with their declared unit and direction,
while a registered metric arriving with an incompatible unit or
direction (milliseconds vs seconds, say) is rejected, as are malformed
records (empty/non-finite/negative samples, a sample count that disagrees
with the raw values, a timezone-less timestamp, unknown fields).

```sh
python3 scripts/performance.py startup \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 50 --warmups 5 \
  > target/startup.json
python3 scripts/performance_history.py import target/startup.json
python3 scripts/performance_history.py list --metric startup.latency
python3 scripts/performance_history.py series --metric startup.latency
python3 scripts/performance_history.py show <run-id>
python3 scripts/performance_history.py verify
```

The history directory defaults to `target/performance-history/`
(`--history` overrides) and holds one write-once artifact per run under
`runs/<run-id>.json` (read-only files) plus a derived `index.json`.
Run identity is content-addressed — a digest of metric, unit, direction,
workload, revision, profile, environment and raw values, excluding the
timestamp and source path — so retrying an import of the same benchmark
output is an idempotent no-op that keeps the first timestamp, while an
explicit `--run-id` (single-record imports, e.g. to keep a distinct run
whose integer values happen to repeat) that collides with different
content is an error, never an overwrite. The index is rebuilt from the
artifacts on every import and on demand with `reindex`, so a crash
between artifact and index writes, or a lost/corrupt index, heals
without ambiguity; `verify` checks index/artifact consistency and
hashes.

Records are only combined into one series when they are compatible: same
metric, unit, direction, workload and profile, and the same platform
(environment system + machine). Use `--environment-label` at import time
to distinguish runner pools of the same platform; the label is part of
comparability. Incomparable records remain stored and individually
retrievable (`list`, `show`) and appear as separate series, never merged.

Retention: the tool never modifies or deletes artifacts. Records are
small JSON documents, so keep the whole history — as a CI artifact, a
committed directory, or an archived tarball. To prune, delete whole
artifact files and run `reindex`; never edit an artifact in place.
Detection builds on this history; see "Regression warnings" below.

## Regression warnings

`performance_history.py regressions` compares a candidate revision
against a baseline revision over the stored history, starting with
startup and covering every other registered metric already present
(command-resolution, signed-request, peak-memory, upload/download
latency and throughput, binary size, compilation) — new families join
by being imported, without waiting on unrelated benchmarks:

```sh
python3 scripts/performance_history.py regressions \
  --baseline-revision <base> --candidate-revision <candidate>
python3 scripts/performance_history.py regressions \
  --baseline-revision <base> --candidate-revision <candidate> \
  --metric startup.latency --format text
```

Each candidate series is matched only with baseline runs of the
identical compatibility key (metric, unit, direction, workload, profile,
platform/environment label); runs of one revision are pooled with their
run ids reported. A candidate series with no compatible baseline — a
new environment, say — is `insufficient-evidence`, never compared across
environments. The effect is the direction-aware worsening of the median
(positive is worse for both latency and higher-is-better throughput).
Spread is the median absolute deviation (MAD; robust sigma =
1.4826 × MAD), chosen so a single outlier cannot inflate the spread or
move the median into a fake regression. A `regression` warning requires
all of:

- at least `--min-samples` raw samples per side (default 10);
- median worsening beyond **both** tolerances: relative
  `--relative-tolerance` (default 10%) and absolute
  `--absolute-tolerance` in the metric's unit (default per metric:
  1 ms for latencies, 1 MiB peak memory, 64 KiB binary/archive size,
  1 s compilation, 0 for throughput, whose scale depends on payload);
- worsening beyond 3 combined median standard errors
  (1.2533 × robust sigma / √n per side);
- a sustained shift: at least 75% of candidate samples on the worse
  side of the baseline median.

Anything else is classified `stable` (within tolerances), `improved`
(symmetric evidence in the better direction), `inconclusive` (beyond
tolerances but not sustained/significant against the measured spread —
the noisy case), or `insufficient-evidence` (too few samples, no
compatible baseline, or a zero baseline median). Every entry reports
baseline/candidate medians, MAD, sample and run counts, run ids, the
effect, tolerances, uncertainty and the reason for its classification,
in JSON (default) or `--format text`.

Warnings are **non-blocking during calibration**: whenever a report is
produced the command exits 0, even with warnings, so ordinary CI can run
it after importing benchmark output and publish the report as an
artifact without failing the build. Only malformed history or invalid
arguments (e.g. a negative tolerance) exit nonzero. Calibration: review
the published warnings against known changes for a few weeks, tune the
per-metric absolute defaults and the 10% relative tolerance to the
observed run-to-run variation on the actual runner pool (this host's
startup medians varied ~20% between runs in the baseline above, so
same-machine repeated runs matter more than the exact threshold), and
only then consider a blocking gate as a separate, reviewed change.

## Release profile evaluation (ticket 72)

One revision (`1a44b37`), separate target directories, unrelated flags
held constant via `CARGO_PROFILE_RELEASE_LTO` overrides (strip and
panic=abort unchanged), rustc 1.100.1, Linux x86_64 shared-CPU VM.
Candidates: current ThinLTO, LTO disabled, and fat LTO. Clean builds
are single runs (cache state warms across the sequence, so treat
small differences as noise); startup is two interleaved rounds of
30 samples; signed is 20 samples per case; the edit probe is a
comment appended to `crates/compute/src/lib.rs`, reverted afterwards.

| Metric | ThinLTO (current) | No LTO | Fat LTO |
| --- | ---: | ---: | ---: |
| Clean build | 3m16s | 3m05s | 2m57s |
| Edit rebuild (one group crate) | 83.2s | 14.2s | 67.8s |
| Executable size | 19,663,232 B | 19,473,256 B | 18,842,680 B |
| Startup median, rounds 1/2 | 1.58/1.49 ms | 1.65/1.43 ms | 1.43/1.35 ms |
| Signed one-page median | 5.95 ms | 5.65 ms | 5.38 ms |
| Signed paginated median | 10.77 ms | 11.05 ms | 10.50 ms |
| Signed table median | 5.47 ms | 5.62 ms | 5.26 ms |

Startup spread was 1.2–2.2 ms and signed spread up to 14.5 ms on this
host, so the runtime differences are within noise; no candidate is a
verified runtime improvement. Behavior was equivalent: `--version`,
root `--help` and nested help byte-identical across candidates, and
the `compute volume-attachment list` parity replay (5 cases) passed
against each candidate binary via `ROCI_TEST_BIN`. Normal release
artifacts and `Cargo.toml` settings were not overwritten (separate
`target/prof-*` directories, since removed).

Recommendation: retain ThinLTO for distribution. Fat LTO is the
interesting candidate — 4.2% smaller, no measured runtime or
clean-build penalty, faster edit rebuild than ThinLTO — but this is
one target on one noisy host; link memory and time on the full
release matrix (musl, macOS, Windows) are unmeasured, and the
runtime gain is not established. Adopting it needs its own reviewed
change with matrix evidence. No-LTO's 14s edit rebuild is already
available to developers through `profile.fast` without changing the
distributed binary. Rollback for any future profile change is the
single `lto` line in `[profile.release]`, followed by a release
rebuild and the usual parity/coverage gates.
