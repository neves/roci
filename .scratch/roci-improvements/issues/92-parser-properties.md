# 92: Property-test CLI parsing invariants

**What to build:** Detect changes in how the shared parser resolves equivalent invocations and rejects invalid combinations across generated and custom commands.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** resolved

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Build constrained argument generators using real command metadata. Select a small set of accepted equivalent option spellings, aliases and global flag placements from pinned cases. Include values with spaces and explicit empty strings.
2. Compare canonical path, effective values and remaining arguments for equivalent inputs. Generate malformed variants separately and compare first errors with independent examples from reference fixtures. Bound generated argument length and count.

## Scope boundaries

Only assume equivalence established by the reference. Preserve ordering of repeated values and distinguish omission from an explicit empty argument. Avoid starting Python for every generated input.

## Acceptance criteria and verification

- [x] Verify canonical and alias forms plus supported flag placements agree for one generated route and one custom route. Include rc defaults overridden by explicit input.
- [x] Check missing values, an unknown option and two simultaneous validation errors. Assert deterministic diagnostics and no premature request or file write.
- [x] Reproduce a minimized failure using the seed and promote an externally visible example into isolated parity replay. Run full manifest_status for shared parser changes.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented on base `bf568f5` as a single commit; no production code changed. The properties drive the pure prefix of `main` — global-option scan (`parser::scan`), global validation (`global_options::Options::parse`), rc-alias command resolution (`command::resolve`) and leaf parsing (`parameters::parse`) — so no Python reference is started per generated input and nothing in the harness can issue a request or write a file.

**Property test.** `crates/cli-engine/tests/property_parser.rs`, following the ticket-90 pattern: proptest was already a dev-dependency of `roci-cli-engine` (no dependency or lockfile change), fixed seed 92 (ChaCha), 256 cases per property, at most 1,024 shrink iterations and 5 s shrink time, every env-movable `Config` field pinned, failure seeds only in `roci-property-parser.regressions` / `roci-property-parser-malformed.regressions` under the OS temporary directory (separate files so one property cannot replay the other's seed). Generated argv is bounded (≤24 words). Equivalence is limited to reference-established spellings and placements: long/short/rc-alias option names (`-ns`, `--namespace`, `-bn`, `--name`, `-c`, `--cid`, `--bname`), `--flag=value` (pinned by leaf `--all=foo` and global `--profile=x`), `--output table` before the service, after the leaf, or after the leaf options, rc command aliases, and rc defaults. One generated route (`os bucket get`, multiple `--fields`) and one custom route (`compute instance list-vnics`) are rendered canonically and as an equivalent variant; canonical path, extracted globals, effective values and leftover arguments must agree, only the entered `display` spelling may differ. Values include spaces, `=` and explicit empty strings; omission vs explicit empty is distinguished for both the rc-defaulted primary option and an optional option, repeated `--fields` order is preserved, and a repeated single-value option keeps the last value. Malformed variants (9 shapes × both routes × error order where meaningful) cover missing values (including a following global flag being extracted first, as in `gen-missing-value-next-flag`), unknown options, and two simultaneous errors — unknown+missing-required, extra positional+unknown, invalid value+extra, invalid value+unknown, invalid global+unknown leaf, flag-with-value — with the first error modeled from the pinned `invalid-inputs` ordering. Each malformed case is run twice and must produce byte-identical diagnostics, and a scratch directory snapshot proves no file write. Stable promoted examples cover extra+unknown, unknown-with-valid-input, rc default vs explicit empty, and alias + repeated-fields order. README "Property tests" updated.

**Promoted externally visible example.** `tests/parser.rs` asserts at binary level, with a disposable empty home, that `iam region list extra --bogus-option` (the pinned `two-extra-and-unknown-option` shape) and `compute instance list-vnics --instance-id` exit 2 with the exact pinned stdout, empty stderr, and nothing written under the home. No new golden fixture was added: the pinned Python reference is not installed in this environment, so a new case could not be independently captured as `scripts/golden_integrity.py` requires; instead the existing pinned example was replayed in isolation (below).

**Verification (exact evidence).**
- Determinism: two fresh-process runs of the test binary with the regressions files removed printed identical summaries (diff identical): `property-parser seed=92 cases=256 total=256 generated=123 custom=133 aliased=114 rc_default=69 explicit_empty=117 repeated_fields=60` and `property-parser-malformed seed=92 cases=256 counts=[26, 31, 27, 26, 22, 37, 30, 26, 31]`; boundary counters are asserted non-zero. Cost: 7.6 s wall per fresh-process run in the debug profile, dominated by per-parse embedded-metadata decompression in `parameters::for_leaf` (1,024 parses across both properties) — recorded as a limitation below.
- Intentional defect: deferred unknown-option errors in `parameters::parse` like unexpected positionals; the malformed property failed and shrank to `(2, false, false)` — `os bucket get --namespace-name ns-1 --bucket-name bucket-1 --bogus-option` reporting "Got unexpected extra argument" — persisting seed `cc 92063156...26425f` in `/tmp/roci-property-parser-malformed.regressions`. A fresh process reproduced the failure from the persisted seed (exit 101). After reverting the defect (`git checkout` of `parameters.rs`, no production diff remains), rerunning replayed the persisted seed first and passed (kind-2 count 28, total 257), the minimized shape is a stable table case, and deleting the regressions files returned the corpus to exactly 256.
- Release graph unchanged: `cargo tree --locked --offline -p roci -e normal,build --prefix none --format '{p}' | sort -u` is 208 entries, sha256 `e3223d6e867ae136a061c7ad148cd27d2d4aa3e20ca1714b7f744dc21a5b7256` — identical to tickets 90/91.
- Offline (loopback-only namespace, `scripts/offline.sh`, `ROCI_TEST_SOFTHSM` set, `TMPDIR=$PWD/target/tmp`): `cargo fmt --all -- --check`, `cargo clippy --locked --offline --workspace --all-targets -- -D warnings`, the property test (3 tests), and `cargo test --locked --offline --profile fast --test parser --test rc` (1 + 9 tests) passed. Isolated parity replay of the promoted example's fixture set: `ROCI_PARITY_COMMAND="invalid-inputs" cargo test --locked --offline --profile fast --test parity replay_command -- --ignored --exact --nocapture` — 40 PASS including `two-extra-and-unknown-option`, all with no recorded request. Full manifest replay (shared parser): `cargo test --locked --offline --profile fast --test parity manifest_status -- --exact --nocapture` — 9,575 of 9,575 cases passed, 9,247 verified leaves, 0 request-only, 2 error-only (the pre-existing cloud-bridge pair), 7 engine features, 0 untested.
- Full offline workspace coverage (`scripts/coverage.sh`, `ROCI_REQUIRE_TESTS=1`): exit 0 in 9m10s, 42 test binaries ok including `tests/property_parser.rs` and `tests/parser.rs`, TOTAL 21,348 regions / 1,829 functions / 17,970 lines, 0 missed, 100.00% — identical totals to ticket 91, as no production code changed.
- `python3 scripts/check_doc_references.py`: OK (12 documents). `python3 scripts/comment_quality.py --base-ref HEAD`: 0 advisory findings. `python3 scripts/check_workspace_boundaries.py`: OK.

**Limitations.** Equivalence is asserted only for the established spellings/placements above on two routes; interleaving globals between command words, abbreviated long options, and other routes' parameter shapes are not generated. The harness stops at leaf parsing: callback validation after parsing (e.g. list-vnics missing both IDs, `--all`/`--limit` mutual exclusion), template rendering, and request construction remain covered by the pinned parity fixtures, not generated here. No-request evidence for malformed input is the pinned fixture replay (requests empty) plus the binary-level empty-home test; the property harness itself has no transport to observe. The debug-profile property binary takes ~7.6 s because each generated parse decompresses embedded option metadata; a fixed-seed corpus is reproducible, not exhaustive, and a proptest upgrade may regenerate different cases from seed 92. Compatibility impact: none — tests and documentation only, full manifest replay above is the evidence.
