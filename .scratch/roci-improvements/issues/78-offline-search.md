# 78: Add offline command search

**What to build:** Help users find OCI commands by path or description without Internet access or an installed Python CLI.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Use embedded command paths and help data. Define deterministic ranking for exact paths, matching terms and description matches, with a stable canonical-path tie break.
2. Bound displayed results, specify empty-query and no-match behavior and avoid initializing a search index on unrelated invocations.

## Scope boundaries

Keep fuzzy ranking and external search services outside this first version.

## Acceptance criteria and verification

- [x] Check exact, partial, mixed-case, ambiguous, no-match and empty searches. Run repeated queries to verify stable ordering and confirm every listed path exists.
- [x] Test without credentials or network access and compare ordinary startup and binary size against the original build. Ensure no persistent index is required.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented `roci search-commands <query...>` as a local extension (src/command_search.rs), deliberately not `roci search`, which remains the pinned upstream search service (integration test verifies `roci search --help` still resolves upstream). The engine gained `index::paths()` (embedded path offsets, no index built) and `help::descriptions()` (decodes embedded help archives once, only when search runs; ordinary dispatch unchanged).

Behavior: query/path/description normalization is case-insensitive with whitespace, `-`, and `_` as word separators; every term must match; no fuzzy matching. Deterministic ranking: exact path, path prefix, path-word/prefix terms, path-substring terms, description terms, then terms split across path and description; ties by canonical path. At most 20 results shown with total count and a narrowing footer when truncated. Descriptions are cleaned (markdown link targets dropped, trailing Command Reference removed, malformed markdown shown as-is, truncated at 100 chars). Exit 0 on matches and help (both `search-commands --help` and `--help search-commands`), 1 on no match or write failure, 2 on empty/blank/option-like usage errors. Offline: no credentials, network, file reads/writes, or persistent index (integration test with empty temp home asserts the home tree is unchanged).

Verification (offline wrapper, SoftHSM set): `cargo fmt --all --check` passed; `cargo clippy --locked --workspace --all-targets -- -D warnings` passed; focused tests passed (`--bin roci command_search` 3, `--test search_commands` 3, `roci-cli-engine --lib` 63) covering exact, partial, mixed-case, hyphen/underscore equivalence, substring, description-only, split-term, ambiguous bounded/stable/repeat-identical results with every listed path checked against data/commands.txt, no-match, empty/blank, help, and upstream non-shadowing. Full `scripts/coverage.sh` passed (exit 0): manifest_status ok (complete manifest replay, dispatch touched), TOTAL 20,599 regions / 1,779 functions / 17,410 lines, 0 missed (100.00%); src/command_search.rs 373/267, 0 missed. Note: per-instantiation coverage initially reported phantom uncovered regions because category-3/5 ranking and the blank-query branch were exercised in only one of the unit-test/binary instantiations; tests now exercise them in both.

Startup/size (local fast profile, empty temp home, 20 runs): binary 19,525,096 -> 19,560,624 bytes (+35,528, ~0.18%); ordinary `roci --version` median 2.16 ms (min 1.90, max 2.95); `search-commands iam region list` median 157.17 ms (min 149.59, max 184.89) because it decodes embedded help archives per invocation.

Limitations: search latency (~157 ms) is paid per search invocation by design (no persistent index); no fuzzy matching; descriptions come from pinned help text, so some leaves show placeholder text such as [OPTIONS]; measurements are from this VM's fast profile, not release builds or other platforms.
