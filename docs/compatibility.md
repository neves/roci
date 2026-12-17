# Oracle OCI CLI compatibility

roci targets **Oracle OCI CLI 3.98.0 on Python 3.12**. It uses the same OCI config and command vocabulary, with a standalone Rust executable. For example, change `oci iam region list` to `roci iam region list` while keeping your profile and options.

The authoritative pin record is [`reference-versions.json`](../reference-versions.json) (Python, OCI CLI and SDK). Preparation and generation tools resolve it through `scripts/reference_versions.py` and fail before writing accepted data when the interpreter or installed distributions do not match; `python3 scripts/reference_versions.py check` verifies the unavoidable duplicated declarations (Rust version constants and client-version strings, the parity report reference block, the mise Python pin, and the target statements in this guide, `AGENTS.md` and the README). Production Rust does not depend on Python or the record at runtime. Historical snapshots — the changelog, plan, ticket specs, benchmark table and the snapshot counts below — describe past states and are not active configuration.

## Offline parity

The snapshot below describes the repository at `c74d97b`. The [Rust manifest test](../tests/parity.rs) replays captured Oracle CLI cases with local fixtures and temporary credentials. It compares exit codes, stdout, stderr, expected output files and, when a case sends a request, the normalized request and its signature. Each verified command matched its recorded cases. Other inputs, real OCI service behavior and platform-specific behavior require separate verification.

| Manifest result | Count |
| --- | ---: |
| Leaf commands in the pinned Oracle inventory | 9,397 |
| Leaves matching recorded behavior, including responses where applicable | 9,246 |
| Leaves with request-only coverage | 0 |
| Leaves matching only a recorded error | 2 |
| Leaves without a manifest entry | 149 |
| Shared CLI features verified | 6 |
| Cases in the manifest | 9,441 |

Check the [command inventory](../data/inventory.tsv) and the [explicit case manifest](../tests/cases/manifest.json) for a particular command. The [generated cases](../tests/generated.tsv) cover most of the surface. Run the same test on your checkout with the following command.

```sh
ROCI_LIST_GAPS=1 cargo test --locked --release --test parity manifest_status -- --nocapture
```

Set `ROCI_PARITY_REPORT` to a path to also save the replay as JSON (schema version 1: reference versions, `ROCI_TESTED_REVISION` when provided, per-leaf classifications, case IDs and failure categories, without credentials or signed headers). The file starts as an explicit `incomplete` report and is replaced by the final `passed` or `failed` report, so a stale success cannot be mistaken for the current run.

```sh
ROCI_PARITY_REPORT=parity-report.json cargo test --locked --profile fast --test parity manifest_status -- --exact --nocapture
```

`scripts/compatibility_report.py` summarizes a saved report by service (`summary`), renders it as Markdown (`markdown`), detects lost verified behavior against an accepted baseline (`compare baseline.json candidate.json`, exit 1 on regression, 2 on incompatible input), and builds the prioritized unsupported-command backlog (`gaps parity-report.json`, `--format markdown` for a table). The backlog joins every missing, untested, partial or failed leaf exactly once to its inventory cause in `data/inventory.tsv`, custom route (`data/custom-routes.txt`) and custom queue (`data/custom.tsv`) evidence, and the known differences below; verified leaves appear only as distinct records for documented unsupported options. Records carry stable IDs, impact-ordered classifications (read-only, mutation, prompt, local effect, shared-implementation and multi-client opportunities, with uncertain classifications marked for review) and a reconciliation block. A missing manifest entry means unverified, not necessarily unimplemented: implementation is only claimed where a known difference documents it. The join inputs default to the repository paths above and can be overridden with `--inventory`, `--custom-routes`, `--custom-queue` and `--known-differences`. A loss — a removed case, a downgrade to request-only or error-only, missing coverage, or a newly failing case — fails even when gains elsewhere keep totals unchanged. The baseline must be a passed report for the same reference; inventory changes require explicit review via `--allow-inventory-change`. To replace the baseline: download the compatibility artifact from a green main run, run `compare` against the current baseline, review every reported change, and only then store the new report as the baseline. A normal comparison never rewrites the baseline.

Reviewed gap records become follow-up tickets with `gap-tickets gaps.json [--selection selection.json] [--tracker .scratch/compatibility-gaps] [--existing-tracker .scratch/roci-improvements] [--format text|json] [--apply]`. Preview is the default and writes nothing; `--apply` requires a selection file and only adds new numbered tickets, a tracker `spec.md`/`map.md`, and map rows in the separate follow-up tracker, outside the approved 80 tickets and never on an external tracker. Nothing is created per unverified leaf: the selection file (`{"selection_schema_version": 1, "tickets": [{"gap_ids": ["gap-..."], "reviewed": true}], "acknowledged_changes": []}`) is the reviewed record, one behavior per ticket unless an entry combines gap IDs with a `reason`; entries may also carry `title`, `blocked_by_gap_ids`, `classification_reviewed` (required when a record is `needs_review`) and `overlap_reason`. The preview lists additions, matches and conflicts. Stable command/option identities match existing work — including tickets 20–23 (Compute `list-vnics`, Rover IMAGE validation/execution on the `add-workload` leaves, `os bucket delete --empty`) — so covered gaps create no duplicate, while partial overlaps and resolved-but-still-gapped tickets are conflicts unless an `overlap_reason` is recorded. Regeneration never rewrites, renumbers, deletes or closes a generated ticket, preserving claims, comments and answers; a changed classification or a removed gap is a conflict for review (exit 1, nothing written) until the maintainer records it in `acknowledged_changes` with a reason, which keeps the ticket as-is. Malformed backlog/selection input exits 2. Generated tickets carry the gap evidence, reference-capture steps, failure cases, blockers and verification criteria in the usual ticket format. Keep the selection file under review alongside the tracker; no real backlog is generated into the repository until records are reviewed.

`scripts/upgrade_report.py` produces the differential report for a staged candidate (see the README): equivalent recorded and validation cases for each affected command replay against the supported reference, the candidate reference and Roci with matching loopback fixtures and isolated temporary credentials, classifying status, output, validation-order, signed-request and file differences per pair. New and removed commands are reported separately from the semantic diff over common commands with two valid reference outcomes, failed replays remain explicit missing evidence, and candidate expectations stay staged for review without accepting any golden.

`scripts/upgrade_proposal.py` connects discovery, candidate preparation, inventory and option comparison, staged generation and that differential report into one reviewable proposal identified by the accepted and candidate versions, so retries reuse the same package, branch and title. The default preview is nonpublishing and packages the staged patch, result summary, unresolved gaps, exact versions, reproduction and discard instructions under `target/upgrade-proposal/<identity>/`; a failed or incomplete comparison blocks readiness. The isolated `publish` step consumes only the package, is a dry run unless explicitly authorized, and then only reuses or creates a draft pull request. Nothing auto-merges, publishes a release or accepts changed goldens: acceptance remains an explicit reviewer decision with its own checklist.

`roci compatibility <command...>` answers from that snapshot without a report file at runtime. Regenerate the snapshot only from a reviewed complete report: run the manifest replay with `ROCI_PARITY_REPORT` and `ROCI_TESTED_REVISION` set at the revision under review, then `python3 scripts/compatibility_report.py snapshot parity-report.json --expected-revision <revision> -o data/compatibility-snapshot.txt`. Generation rejects incomplete or failed reports, a non-pinned reference, a missing or unexpected tested revision, failed leaves and any inventory mismatch, and is separate from compiling the CLI, which embeds the committed snapshot and never runs the binary or needs a current report.

Separate integration tests exercise the [Object Storage transfer commands](../tests/object_transfer.rs), [profile and key setup](../tests/setup.rs), and [browser bootstrap](../tests/setup_bootstrap.rs). The [seeded parity fixtures](../tests/fuzz-regressions.json) replay additional responses and request headers captured from the pinned Oracle CLI, including one modeled JSON-body POST (`network vcn create`) whose method, body and signature inputs are verified on replay. The table reports the manifest suite.

## Roci extensions

These commands are roci features, not pinned Oracle OCI CLI routes. They have no aliases, none shadows a pinned service or leaf (the pinned inventory stays at 9,397 leaves), and each prints its own usage with `--help` (exit 0, stdout); usage errors exit 2 with usage on stderr and nothing on stdout. They are documented here and in the README rather than in the pinned root help or shell-completion candidates, which reproduce the upstream surface unchanged.

| Extension | Syntax | Offline behavior | Exit status |
| --- | --- | --- | --- |
| `roci update` | `roci update [--check]` (first argument only; after a global flag it is an upstream unknown command) | Contacts GitHub through the GitHub CLI; `--check` never replaces the binary, and package-managed installs can only check | 0 up to date/available/updated, 1 failure with a `next step:` hint, 2 usage |
| `roci doctor` | `roci doctor [--json] [--profile NAME] [--config-file PATH] [--region REGION] [--auth TYPE]` (global `--profile`/`--region` also accepted) | Local only: no credential values shown, no authentication, no network, no writes | 0 ok/warning, 1 error findings, 2 usage |
| `roci completion` | `roci completion <bash\|powershell>` | Prints the completion definition to stdout; writes nothing | 0 printed, 1 write failure, 2 unsupported shell/usage |
| `roci compatibility` | `roci compatibility <command...>` | Embedded snapshot only; reads/writes no files | 0 reported (including unknown commands), 2 usage |
| `roci search-commands` | `roci search-commands <query...>` | Embedded paths/help only; no credentials, network, files, or persistent index. Named to avoid shadowing the pinned upstream `search` service | 0 matches, 1 no match/write failure, 2 usage including empty query |

## Known differences

| Area | Behavior in roci |
| --- | --- |
| Version and help | `roci --version` reports the roci release. OCI-compatible help uses the upstream `oci` command name. |
| Unimplemented commands | Commands such as `rover device data-sync task list` appear in the pinned inventory. Running them exits with status 3 and a diagnostic. roci does not invoke the Oracle CLI as a fallback. |
| Self-update | `roci update` and `roci update --check` are roci extensions for managing direct installs. Package-managed installs can check but never self-replace. Failures exit 1 (usage errors 2) and print a `next step:` recovery hint for the failure family (missing `gh`/`tar`, package ownership, unsupported platform, invalid release metadata, checksum/SBOM/attestation verification, download, extraction, lock or installation errors); hints never suggest bypassing verification or invoke a package manager, and GitHub CLI stderr is not echoed, so environment secrets cannot leak into diagnostics. |
| Doctor | `roci doctor` is a roci extension that diagnoses local configuration and authentication setup by reusing the `profile diagnose` checks. It is not a pinned OCI route: it displays no credential values, attempts no authentication, makes no network requests and writes no configuration. Exit status is 0 for `ok` or `warning`, 1 for error findings (including an unreadable config file) and 2 for usage errors. `roci doctor --json` (or `--output json`) renders the same report as one JSON document on stdout — `status`, `profile`, `config-file`, `region`, `effective-region`, `auth-type`, `effective-auth-type`, and `findings` in check order, each with stable `severity`/`code`, redacted `message`, `action` and optional `field`/`path`; human output remains the default. |
| Compatibility inspection | `roci compatibility <command...>` is a roci extension that shows one pinned leaf command's recorded support level (verified, partial, error-only, untested, missing, or unknown outside the pinned inventory) from the embedded snapshot in `data/compatibility-snapshot.txt`, with the reference version and tested revision. Exact canonical paths and rc aliases resolve. It is offline, reads and writes no files, and recorded leaf status does not imply every option or live-service behavior is compatible. |
| Command search | `roci search-commands <query...>` is a roci extension that searches embedded pinned command paths and help descriptions offline (no credentials, network, files or persistent index; the catalog is built only for this command). Matching is case-insensitive, every term must match, ranking is exact path, path prefix, path terms, then description terms with canonical-path ties, at most 20 shown. Exit 0 with matches, 1 with none, 2 for usage errors including an empty query. The name avoids shadowing the pinned upstream `search` service. |
| Shell completion | `roci completion <shell>` is a roci extension that prints the completion definition for a supported shell (`bash` or `powershell`, the shells `setup autocomplete` installs) to stdout without modifying startup files or any other file. An unsupported shell or other usage error exits 2 with nothing on stdout. |
| Object Storage sync | With `--delete`, roci preserves local symlinks and skips deletion when transfers fail. |
| Cloud Bridge | The two `discovery asset-source create` and `update` entries reproduce an upstream callback error. They have no verified success case. |

See the [changelog](../CHANGELOG.md) for release changes and the [development plan](../PLAN.md) for open parity work.

## Golden fixture integrity

Changing a recorded expectation must not conceal a regression.
Before accepting corpus changes, compare them with a trusted base:

```sh
mise run golden-integrity origin/main
# or without mise:
python3 scripts/golden_integrity.py --base-ref origin/main
```

The checker separates additions, removals, expectation edits, input
edits and formatting-only changes by stable case identity, captures
changed supported cases independently from the pinned reference on
a loopback fixture, and rejects expectations the reference
disagrees with. Removals, uncapturable cases and intentional
divergences each need an explicit reviewed allowance; missing
comparison history or a missing reference is incomplete
verification, and an unchanged corpus needs no Python execution.
