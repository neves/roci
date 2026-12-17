# roci

Standalone Rust CLI for Oracle Cloud Infrastructure. See the [compatibility guide](docs/compatibility.md) for the pinned Oracle CLI, measured parity and known differences, and the [architecture guide](docs/architecture.md) for crate boundaries. Release changes are in the [changelog](CHANGELOG.md).

## Install

Install a prebuilt binary from [GitHub Releases](https://github.com/neves/roci/releases) with mise or Homebrew.

```sh
mise use -g github:neves/roci
brew install neves/tap/roci
```

Release binaries cover Linux (glibc and musl) and macOS on x64 and ARM64, plus Windows x64. For Alpine or another musl system, download the matching `roci-linux-*-musl.tar.gz` from Releases.

On Windows, use Scoop:

```powershell
scoop bucket add neves https://github.com/neves/scoop-bucket
scoop install neves/roci
```

For Nix and AUR, see the [distribution guide](docs/distribution.md) for install commands and channel availability. For direct installs, use `roci update --check` or `roci update`. The updater requires the GitHub CLI and `tar`; failures print a `next step:` recovery hint and never replace the installed binary unless checksum, SBOM and attestation verification all pass.

## Build and run

Use stable Rust and Cargo. The CLI reads the `DEFAULT` profile in `~/.oci/config`. Use `--profile NAME` or `--config-file PATH` to select another profile or file.

```sh
cargo build --locked --release
./target/release/roci --help
./target/release/roci iam region list
```

Run `roci doctor` to diagnose local configuration and authentication setup without contacting OCI (exit 0 for ok/warning, 1 for error findings, 2 for usage errors); `roci doctor --json` emits the same findings as one JSON document for automation. Run `roci search-commands region list` to find pinned commands by path or description offline (at most 20 matches, deterministic ranking; exit 1 when nothing matches). Run `roci compatibility iam region list` to see a pinned command's recorded support level and the snapshot reference version, offline. Run `roci setup config` to create an OCI profile interactively. Use `roci setup keys` to generate a signing key pair, `roci setup bootstrap` to sign in through a browser and register a key, or `roci setup autocomplete` to install shell completion. Run `roci completion bash` (or `roci completion powershell`) to print the same completion definition to stdout without modifying any startup file; other shells exit 2 with an unsupported-shell error.

## Speed and size

| CLI | Installed size | `--version` | `iam region list` |
| --- | ---: | ---: | ---: |
| roci 0.0.1 | 18.1 MB | 1.20 ms | 3.54 ms |
| [boci](https://github.com/neves/boci) | 113.1 MB | 41.62 ms | 57.83 ms |
| [Oracle OCI CLI](https://github.com/oracle/oci-cli) 3.98.0 | 614.7 MB | 415.43 ms | 477.35 ms |

Linux x86-64, Intel Core i3-7100. Times are median process runtimes over 30 fresh launches with warm filesystem caches. All three tools sent a signed request to the same loopback server and received the same 45-region response. Sizes are the release binaries for roci and boci and the Python environment for oci, excluding the shared Python interpreter.

## Development

Mise is optional. Contributors who use it can review `mise.toml`, then run
`mise trust` and `mise install` to get the project Rust stable toolchain
(with rustfmt, Clippy and llvm-tools) and Python 3.12. Inspect the resolved
tools with `mise ls` and `mise exec -- cargo --version` /
`mise exec -- python --version`; resolution also works from nested
directories. Python is only for the pinned OCI CLI reference, whose packages
stay in a separate virtual environment (see Differential fuzzing below).
`reference-versions.json` at the repository root is the authoritative
record of the pinned Python, OCI CLI and SDK versions: preparation and
generation tools resolve it through `scripts/reference_versions.py`, and
`python3 scripts/reference_versions.py check` verifies the declarations
that cannot consume it (Rust constants, the mise Python pin and these
instructions). Historical snapshots such as the benchmark table above
and the changelog describe past measurements and releases, not the
active pins.
Without mise, any normal Rust stable installation works with the direct
Cargo commands in this section. The mise tasks are thin wrappers:

| Task | Direct equivalent |
| --- | --- |
| `mise run doctor` | `bash scripts/doctor.sh` |
| `mise run reference` | `python3 scripts/reference_install.py` |
| `mise run upstream-check` | `python3 scripts/upstream_check.py` |
| `mise run fetch` | `cargo fetch --locked --target "$(rustc -vV \| sed -n 's/^host: //p')"` |
| `mise run build` | `cargo build --locked --profile fast` |
| `mise run release` | `cargo build --locked --release` |
| `mise run fmt` / `fmt-check` | `cargo fmt --all` / `cargo fmt --all -- --check` |
| `mise run lint` | `cargo clippy --locked --workspace --all-targets -- -D warnings` |
| `mise run test` | offline namespace + `cargo test --locked --workspace` |
| `mise run group <suffix>` | offline namespace + `cargo test --locked -p roci-<suffix>` |
| `mise run parity` | offline namespace + fast `manifest_status` replay |
| `mise run parity-command '<command>'` | offline namespace + focused `replay_command` |
| `mise run ci` | `unshare -Urn bash -ec 'ip link set lo up; scripts/ci.sh'` |
| `mise run verify` | `bash scripts/verify.sh` |

Clean setup: install the toolchain (mise or rustup), run
`mise run doctor`, prepare dependencies online with `mise run fetch`,
then build and test offline. Namespace-isolated tasks are Linux-only;
build, format, lint and fetch are portable. Recorded parity replay
needs no Python reference.

`mise run verify` (directly: `bash scripts/verify.sh`) is the unified
verification command: it composes the required architecture,
dependency, fixture, documentation, test, parity and coverage checks
from one execution plan, prints each check's outcome (passed, failed,
missing-prerequisite, skipped or inapplicable) with a focused
reproduction command, and exits nonzero unless every required check
passed or is explicitly inapplicable. Prepare online first
(`mise run fetch` and `scripts/dependency-check.sh fetch`); verify
itself downloads nothing and runs the full suite once, through
`scripts/ci.sh` in a loopback-only namespace. Pass a trusted base for
golden-fixture recapture, e.g. `bash scripts/verify.sh --base-ref
origin/main`. See [verification](docs/verification.md) for the stage
list and the required/advisory split.

To reuse compiled dependencies across local worktrees, install `sccache` and set
`export RUSTC_WRAPPER=sccache` in your shell. Check hits with `sccache --show-stats`.
The offline test runner disables the wrapper to keep compilation inside the traced namespace.

```sh
mise run test   # Linux: every workspace member, offline in a loopback-only namespace
cargo test --locked --workspace   # direct equivalent without isolation
mise run group object-storage     # one group only (compute, database, setup, session, cli-engine, ...)
cargo test --locked -p roci-object-storage
cargo test --locked --release --test parity manifest_status -- --nocapture
cargo test --locked --release --test iam_smoke startup_benchmark -- --ignored --nocapture
```

For faster development and CI test cycles use the `fast` profile
(release optimizations, no ThinLTO, incremental):

```sh
cargo build --locked --profile fast   # or: mise run build
cargo test --profile fast
```

The executable lands at `target/fast/roci`, or
`$CARGO_TARGET_DIR/fast/roci` when that variable is set.

Distributed release binaries keep ThinLTO (`--release`) until
benchmarks establish whether it is worthwhile; see
`.scratch/command-crates/benchmark-baseline.md`. Build one with
`cargo build --locked --release` (or `mise run release`); the artifact
lands at `target/release/roci` (or `$CARGO_TARGET_DIR/release/roci`).
That is compilation only — packaging and publishing stay with the
release workflow.

The workspace includes the `roci` CLI, the `roci-cli-engine`,
`roci-oci-core` and `roci-command-data` support crates, and the
`roci-object-storage`, `roci-compute`, `roci-database`, `roci-setup`
and `roci-session` command groups; `--workspace` runs every package's
tests, while a plain `cargo test` only covers the default `roci`
package. See [architecture](docs/architecture.md) for crate boundaries.

To run the full suite, including coverage, install the [CI prerequisites](.github/workflows/check.yml) and run the checks in a loopback-only Linux network namespace.

```sh
unshare -Urn bash -ec 'ip link set lo up; scripts/ci.sh'
```

### Property tests

Property tests use [proptest](https://docs.rs/proptest) as a development-only
dependency of the crate under test — never a production dependency, and not a
shared framework every crate must adopt. The pilot is
`crates/cli-engine/tests/property_retry.rs`, covering the retry budget
(`can_retry`) with injected elapsed durations;
`crates/object-storage/tests/property_pagination.rs` applies the same
shape to the bulk listing cursor (`ListingCursor`, seed 91,
`roci-property-pagination.regressions`), generating bounded page
sequences — empty pages with continuations, terminal pages, repeated
tokens and multi-step cycles, page failures — against an independent
traversal model, with representative cases replayed through the
loopback recorder in `tests/object_bulk_coverage.rs`;
`crates/object-storage/tests/property_sync.rs` applies it to sync
deletion safety (`SyncDeletionPlan`, seed 93,
`roci-property-sync.regressions`), generating source and
destination trees with filters, prefixes, pagination, dry-run and
deletion selection and injected failures in both directions
against an independent eligible-deletion oracle, with late-page,
mixed-outcome, dry-run-plan and symlink cases replayed through
the same recorder;
`crates/object-storage/tests/property_multipart.rs` applies it to
multipart planning and assembly (`MultipartPlan` and
`MultipartAssembly`, seed 94, `roci-property-multipart-plan.regressions`
and `roci-property-multipart-assembly.regressions`), generating
boundary payload lengths, explicit MiB sizes, prior completed parts
and missing, failed and reordered part results against independent
range arithmetic, with failed-part and out-of-order resume traces
replayed through the recorder in `tests/object_transfer.rs`;
`crates/cli-engine/tests/property_parser.rs` applies it to shared CLI
parsing (seed 92, `roci-property-parser.regressions` and
`roci-property-parser-malformed.regressions`), generating equivalent
spellings, aliases, global-flag placements and rc defaults for one
generated and one custom route, plus malformed variants whose first
error must match the pinned `invalid-inputs` ordering, with a
binary-level example in `tests/parser.rs`. Copy its shape for new
properties: a fixed seed and explicit case/shrink limits in code (so
`PROPTEST_*` environment variables cannot widen a CI run), strategies biased
to the boundaries that matter, and an expected decision expressed
independently of the implementation. The pilot runs 256 generated cases with
at most 1,024 shrink iterations and 5 s of shrinking; the whole test binary
runs in tens of milliseconds. Prepare dependencies online first
(`cargo fetch --locked`), then it runs offline like every other test:

```sh
cargo test --locked -p roci-cli-engine --test property_retry -- --nocapture
```

The seed is pinned in the test (`SEED = 90`, ChaCha), so every run generates
the same cases in the same order and prints a `property-retry seed=90 ...`
summary whose boundary counts must match between runs. On failure proptest
shrinks the case and records its seed in a disposable file,
`roci-property-retry.regressions` under the OS temporary directory — never in
the source tree. Re-running the same test in a fresh process replays that
single counterexample first and shrinks it again to the same minimal input,
which the failure message prints as `(attempt, limit, elapsed_ms)`. To replay
only the minimized example, call the function under test with those exact
values in a one-off test. Once the defect is fixed, promote a meaningful
counterexample into a stable unit test next to the code (the pilot's
`retry_budget_boundary_examples_are_stable` table shows the shape), re-run the
property test to confirm the persisted seed now passes, and delete the
temporary regressions file so the corpus returns to exactly the fixed-seed
cases. Do not change the seed or raise the limits to make a failure disappear;
that is a reviewed change to the generated corpus.

Run the [Release workflow](.github/workflows/release.yml) manually to build and test the packages without publishing, or push a tag matching the Cargo version to publish them.

Use [Test release installs](https://github.com/neves/roci/actions/workflows/test-installs.yml) to rerun install checks for a published tag. For an older tag, disable the Homebrew or Scoop check if that channel points to a newer release.

The [Upstream OCI CLI check workflow](.github/workflows/upstream-check.yml) runs `scripts/upstream_check.py` daily and on manual dispatch to report a newer upstream OCI CLI release without installing anything, opening a proposal or modifying the accepted pins in `reference-versions.json`. To inspect the latest output, open the workflow's most recent run in the Actions tab: the run summary states the status, accepted pin and candidate, and the run's `upstream-check-*` artifact (kept for 30 days) contains the full detector result (`result.json`) and summary (`summary.md`). A candidate is announced with a notice annotation only the first time its identity is reported; identical repeats are marked suppressed in the summary, because the last successfully reported candidate identity is kept in the Actions cache, separate from the pins. If that cache is evicted, a candidate may be announced once more. A red run means detection itself failed (for example PyPI was unreachable); it never advances the reported candidate, so retry with **Run workflow** on the default branch, or re-run the failed run, once the cause is gone. Dispatching with the `renotify` input re-announces the current candidate on demand.

See the [upstream notice](data/NOTICE) for the embedded OCI command data.

### Differential fuzzing

The opt-in runner samples modeled GET commands from the generated parity corpus and always adds one modeled JSON-body operation, `network vcn create` (POST), unless commands are selected explicitly. For the body operation it varies which optional fields are present, their values and argv order, and the response shape (fields omitted, null, or present). It compares exit status, stdout, stderr, request targets and selected headers, and files written in separate temporary working directories; for the POST it also compares the exact body, `content-length`, `x-content-sha256` and `opc-client-retries`, and verifies each signature against the signing string rebuilt from the captured headers (date and host values differ between fixture runs, and the reference omits the `version` field roci sends, so those are verified rather than compared literally). Both CLIs run against a loopback fixture with temporary credentials, and the runner refuses a non-fixture destination. Use Python 3.12 with the pinned OCI CLI and SDK. On Linux, run both CLIs in a loopback-only network namespace.

Provision the reference environment first (online; a matching
environment is reused without network, a partial one is repaired, and
an incompatible one is rebuilt without destroying unrelated files --
see `scripts/reference_install.py --help`, including `--check` to
verify without installing):

```sh
mise run reference   # or without mise: python3 scripts/reference_install.py
cargo build --locked --release
unshare -Urn bash -ec 'ip link set lo up; target/reference/bin/python scripts/fuzz.py --seed 42 --command "compute instance list" --iterations 1 --promote'
unshare -Urn bash -ec 'ip link set lo up; target/reference/bin/python scripts/fuzz.py --seed 42 --command "network vcn create" --iterations 5 --record'
```

To compare a not-yet-accepted upstream release with the accepted
reference in the same checkout, provision it as an isolated candidate
(online; both versions are explicit exact pins, pip's resolver rejects
an incompatible CLI/SDK pair, and the accepted pins and
`target/reference` are never modified or promoted automatically):

```sh
python3 scripts/reference_install.py --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z>
python3 scripts/reference_install.py --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z> --check
```

The candidate lives under ignored
`target/reference-candidates/py<python>-oci-cli-<cli>-sdk-<sdk>`, keyed
by the pinned Python and both package versions (override with
`--venv`, for example into a disposable directory; a target overlapping
`target/reference` is refused). Beside it,
`<venv>.candidate.json` records the requested and accepted versions,
the explicitly resolved interpreter and `oci` entry point, the actual
installed Python, distributions and full dependency list, `--version`
and `--help` verification, and the setup outcome (`ready` or
`failed`). Run the `--check` form -- which installs nothing and
re-probes the environment against that metadata -- before any
comparison, and invoke each environment through its explicit
`bin/python` / `bin/oci` paths rather than shell activation, so the
accepted and candidate packages can never be mixed. Only candidate
preparation downloads packages; candidate test traffic stays isolated
(loopback fixtures and temporary credentials, as above).

Compare the leaf-command inventories of the accepted and candidate
references (added, removed and rerouted commands; renames are never
inferred from similar names, and option-level differences are not
covered) with:

```sh
python3 scripts/inventory_diff.py --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z>
```

The tool re-checks both environments (the accepted pins, and the
candidate's recorded ready metadata), runs the existing inventory
extraction (`scripts/inventory.py --discover`) under each explicit
`bin/python` into isolated outputs under
`target/inventory-diff/<accepted>-vs-<candidate>/`, and prints a
stable JSON diff (`schema_version` 1: version metadata, totals, and
sorted added/removed/rerouted records with route metadata compared
separately; `--format text` for a human rendering, `--output PATH`
to write it atomically). Discovery comes from each environment
itself, so a service that only exists in the candidate is found.
Exit 0 means a comparison was produced, empty or not; a failed
extraction exits 2 and emits no diff, so it cannot be read as mass
command removal. The accepted `data/inventory.tsv` and pins are
never touched, and the candidate is never accepted automatically.
Already-extracted inventories can be compared without running
either environment via `--accepted-inventory` /
`--candidate-inventory` (plus optional metadata sidecars).

Compare the option/parameter contract of the commands both
references share (aliases, requiredness, types, defaults, allowed
values and repeatability, with help-text-only edits reported
separately and values that cannot be compared reliably flagged
incomparable) with:

```sh
python3 scripts/option_diff.py --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z>
```

It gates both environments the same way, extracts comparable
parameter records under each explicit `bin/python` into isolated
outputs under `target/option-diff/<accepted>-vs-<candidate>/`
(including the root global options as `(root)`), and prints a
stable JSON diff (`schema_version` 1: version metadata, reconciled
totals, and each affected command exactly once with complete
per-field semantic differences, help-only changes and incomparable
values; `--format text`, `--output PATH` to write it atomically).
Parameter or flag reordering is not a semantic change, and an
absent default is distinguished from an explicit `false`, `0` or
`""`. Commands present on only one side are listed separately;
their addition or removal is the inventory diff's subject. Exit 0
means a comparison was produced, empty or not; a failed extraction
exits 2 as incomplete analysis and emits no diff, so it cannot be
read as mass option removal. Nothing under `data/` is written, no
fixture is regenerated, and the candidate is never accepted
automatically. Already-extracted parameter inventories can be
compared without running either environment via
`--accepted-parameters` / `--candidate-parameters`.

Stage candidate operation and fixture regeneration for the affected
commands from those two diffs, without overwriting the accepted
corpus, with:

```sh
python3 scripts/candidate_generation.py --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z>
```

It re-checks the candidate's recorded ready metadata, reconciles the
inventory and option diffs under `target/inventory-diff/` and
`target/option-diff/` (override with `--inventory-diff` /
`--option-diff`), re-extracts the candidate inventory (its digest
must match the inventory diff), and runs the existing generators
under the candidate's explicit `bin/python` into a disposable
staging directory (default
`target/candidate-generation/<accepted>-vs-<candidate>/staging`):
operation-plus-fixture capture and publication for added, rerouted
and option-changed generated commands, plus parameters, help and
template shared records for every affected service. Staged files
mirror the accepted layout as full merged replacements, so they
diff directly against the accepted tree; untouched records are
carried byte-for-byte. Manual routes (`data/custom-routes.txt`,
`data/operations.json`) are kept separate for manual review,
unsupported generation paths (custom callbacks outside the manual
routes, unsupported verbs, the custom queue, hand-written manifest
cases, Rust dispatch) are reported with gap records where the
corpus records them, and removals list every dependent shared
record in `staging/manifest.json` (schema version 1, explicit
accepted/candidate version and environment metadata, per-command
change records, staged file digests and operation-to-case
correspondence). Staging is all-or-nothing: a generator failure
discards the temporary directory, leaves the tracked tree and any
existing destination untouched and exits 2, and partial output
without a complete manifest is rejected by
`--verify-staging <dir>`. Repeat generation into a second directory
and check determinism with `--compare-staging <a> <b>` (normalized
digests). Nothing is published in place, no baseline is replaced
and no live service is contacted; accepting a candidate remains a
separate reviewed upgrade.

Explain how the candidate changes observable behavior, and which
Roci cases need attention, with a differential upgrade report over
the staged affected commands:

```sh
python3 scripts/upgrade_report.py --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z> --staging-dir target/candidate-generation/<accepted>-vs-<candidate>/staging
```

For each affected command it replays equivalent cases -- the
recorded argv and a validation variant with its first option
dropped, both against matching loopback fixture responses with
isolated temporary homes and credentials -- against the supported
reference, the candidate reference and Roci (`--roci-bin`, default
`target/release/roci`; run on Linux inside the loopback-only
namespace above). The report (schema version 1 JSON plus Markdown
under `target/upgrade-report/<accepted>-vs-<candidate>/`, seed and
version/input digests recorded for reproduction) classifies
status, output, validation-order, signed-request and file
differences per pair, keeps new and removed commands separate from
the semantic diff over common commands with two valid reference
outcomes, and distinguishes upgrade differences from pre-existing
Roci differences. A replay that cannot run is explicit missing
evidence (exit 1), never an empty diff; `--equivalent-reference
--staging-dir ...` replays the supported reference on both sides
as a control whose semantic diff must be empty, and
`--inject-change SIDE:KIND` / `--inject-replay-failure SIDE`
verify attribution and missing-evidence handling. Candidate
expectations stay staged for review; no golden is accepted and no
live service is contacted.

Turn a detected release into one reviewable proposal with the
nonpublishing preview (the default), which connects discovery,
candidate preparation, inventory and option comparison, staged
generation and differential analysis, or chains recorded stage
artifacts with the `--reuse-*` options after validating their exact
versions and digest chain:

```sh
python3 scripts/upgrade_proposal.py preview --candidate-oci-cli <X.Y.Z> --candidate-sdk <X.Y.Z>
python3 scripts/upgrade_proposal.py publish --proposal-dir target/upgrade-proposal/<identity> --dry-run
```

The proposal identity derives only from the accepted and candidate
versions, so retries reuse the same package under
`target/upgrade-proposal/<identity>/` (`proposal.json`,
`proposal.md`, `staged.patch` with the staged corpus change, and the
stage artifacts), the same branch and the same title instead of
duplicating the proposal. The package records exact versions, stage
outcomes, the result summary, unresolved gaps (unsupported and
manual commands, missing evidence, semantic differences, commands
needing attention), reproduction instructions including one reported
mismatch, how to discard the candidate, and an acceptance checklist:
the staged patch is not mergeable until a reviewer explicitly
accepts the changed goldens, updates the pins and duplicated
declarations, resolves the gaps and runs full CI. Readiness is
`ready-for-review` only when every stage completed and the
differential report is complete; a failed or incomplete comparison
packages a `blocked` proposal (exit 1) that the publish step
refuses. Preview executes candidate code only through the pipeline
stages with credential-bearing environment scrubbed and pushes
nothing. `publish` is the isolated authorized write step: it
consumes only the packaged proposal, runs no candidate code, is a
dry run by default, and with `--authorize-write` only reuses or
creates the identity branch and a draft pull request -- never an
auto-merge, release or golden acceptance. The manually dispatched
[Upgrade proposal workflow](.github/workflows/upgrade-proposal.yml)
mirrors that split: a read-only preview job uploads the package,
and a separate publish job holding the only write credentials runs
only when `authorize_publish` is explicitly set and the proposal is
ready for review.

Seed 42 exposed the missing streaming media type in the pagination request's `Accept` header, and its `network vcn create` exchange is recorded as a body regression. The recorded exchanges now run in the Rust parity suite. Omit `--command` to sample the GET corpus (seeded sampling is unchanged) plus the body operation, or repeat it to select several commands. The runner writes `target/fuzz/<seed>.json` and exits nonzero on differences or execution failures. With `--record`, the report also carries the normalized requests and results of every invocation, so a fixed seed can be run twice and the reports compared byte for byte. With `--promote`, it also stages replayable OCI goldens in `target/fuzz/<seed>-cases.json`; staging is never automatic promotion. Review those cases before appending them to `tests/fuzz-regressions.json`, then run `cargo test --locked --release --test parity fuzz_regressions -- --exact`. PR checks replay the recorded fixtures without Python or the OCI CLI. String response fields beyond the recorded reply are not synthesized, because they may be enums whose allowed values the modeled data does not carry.
