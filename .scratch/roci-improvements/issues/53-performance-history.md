# 53: Store historical performance results

**What to build:** Let maintainers retrieve comparable startup samples over time and extend the same storage format to additional benchmark families.

**Blocked by:** [45 — Benchmark executable startup](45-startup.md)

**Status:** resolved

**Type:** Reporting

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Define a versioned record with metric, unit, workload, revision, timestamp, environment, profile, sample count and raw values. Import the startup benchmark first.
2. Store immutable run artifacts with an index and documented retention. Use stable run identities for retry handling and require compatible platform, workload and units for comparisons.

## Scope boundaries

Do not set regression thresholds or make future benchmark tickets blockers.

## Acceptance criteria and verification

- [x] Ingest two revisions, retrieve their samples and recompute statistics from raw data. Reimport one run and check the index remains unambiguous.
- [x] Reject malformed records and incompatible units. Keep valid but incomparable environments accessible without combining their histories.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `scripts/performance_history.py`: versioned (schema 1) historical storage for benchmark results, documented in `docs/performance.md` ("History"), with tests wired into `scripts/ci.sh`. No regression thresholds are defined (ticket 54) and no Rust code changed.

Implementation:
- Record format: metric, unit, direction (`lower-is-better`/`higher-is-better`), workload, revision, ISO 8601 timestamp (timezone required, normalized to UTC), environment, profile, sample count (recomputed from and checked against the raw values), raw `values`, and a `context` object preserving source provenance (binary digest/profile, host, cache state, per-case fields). Statistics are always recomputed from raw values on retrieval (`show`, `series`: count/min/mean/median/nearest-rank p95/max/spread/population stdev), never trusted from the source document.
- Import (`import [--history DIR] [--timestamp] [--revision] [--environment-label] [--run-id] FILE...`, default history `target/performance-history/`): startup first, plus every other available family — command-resolution, signed-request, peak-memory, upload/download latency and throughput, binary-size, and compilation (benchmark-builds.py JSON lines; `--revision` required since it carries none, partial runs without a summary rejected). Absent binary-size platforms and empty-payload throughput are skipped with a stated reason, never stored as zero. Future families extend the format by registering a metric or emitting schema-1 records directly; unregistered metrics are accepted with declared unit/direction, but a registered metric with an incompatible unit/direction is rejected, as are malformed records (empty/non-finite/negative/non-numeric samples, sample-count mismatch, timezone-less timestamp, missing environment system/machine, unknown fields).
- Storage: one immutable artifact per run at `runs/<run-id>.json` (written via hard-link so it can never overwrite, then chmod 0444) plus a derived `index.json` (run id, metric/unit/direction, workload, revision, timestamp, profile, environment key, sample count, artifact path + SHA-256). Run identity is content-addressed (digest of metric/unit/direction/workload/revision/profile/environment/raw values, excluding timestamp and source path), so retrying/reimporting the same benchmark output is an idempotent `already-present` no-op keeping the first timestamp; an explicit `--run-id` colliding with different content is an error. The index is rebuilt from artifacts on every import and via `reindex`, so a crash between artifact and index writes or a lost/corrupt index heals unambiguously; `verify` checks index/artifact consistency and hashes, `list`/`show`/`series` retrieve.
- Comparability: records combine into one series only when metric, unit, direction, workload, profile and platform (environment system + machine, plus optional `--environment-label` for same-platform runner pools) all match. Incomparable environments/profiles stay stored, individually retrievable, and appear as separate series.
- Retention (documented): the tool never modifies or deletes artifacts; keep the whole history (CI artifact/committed directory/tarball); prune only by deleting whole artifacts and running `reindex`.

Verification (tested revision `24a4ffe` plus these changes):
- `python3 -m unittest discover -s scripts -p 'test_performance_history.py'` — 16 tests OK. Covers: two revisions ingested/retrieved with statistics recomputed from raw values (source summary deliberately wrong), idempotent reimport keeping first timestamp and a read-only artifact, explicit run-id conflict rejected without overwrite, incomparable environment/profile/label never combined (4 separate series, all runs retrievable), index loss/corruption detected by `verify` and healed by `reindex`, incompatible unit/direction and 14 malformed-record shapes rejected, unregistered metric accepted, download empty-throughput and binary-size absent-platform skipped not zeroed, compilation JSON-lines import (revision required, partial run rejected), and a full CLI import/list/show/series/verify round trip including a malformed import that exits 1 and imports nothing.
- Real rehearsal: `performance.py startup --binary target/release/roci --profile release --revision 24a4ffe --samples 20 --warmups 3` imported into a scratch history as `run-dec7d40c33b5ac3490d55f95` (stored, 20 samples, Linux/x86_64); immediate reimport reported `already-present` with the same run id; `series` recomputed median 2.104 ms / p95 2.838 ms / spread 1.405 ms from the raw values (this host is less loaded than during the recorded baseline, so no comparison is claimed); `verify` ok (1 run, 1 indexed, no problems). Intentional failure: a startup record in seconds was rejected with exit 1 ("registered as ms; refusing incompatible s").
- `python3 -m py_compile scripts/performance_history.py scripts/test_performance_history.py` and `bash -n scripts/ci.sh` OK.

Limitations: platform comparability is environment system + machine (plus optional label); two different CPUs of the same architecture are only distinguished if the importer passes `--environment-label`. Content-addressed identity intentionally deduplicates a distinct run whose raw values are bit-identical (possible for integer metrics such as binary size) unless `--run-id` is given. Concurrent imports are serialized with `flock` where available (not Windows). History location/retention policy beyond the documented default is the maintainers' choice; nothing is uploaded or committed automatically. Full local CI/parity were not run: this ticket changes only Python benchmark tooling, its tests and documentation, with no Rust, command-data or dispatch changes.
