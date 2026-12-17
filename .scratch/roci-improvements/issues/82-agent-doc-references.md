# 82: Validate agent documentation references

**What to build:** Catch obsolete navigation instructions when contributors move code, rename tasks or change the reference environment. Provide a local check that CI can reproduce.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Tooling

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Start with the active agent guide and linked development instructions. Resolve local Markdown links relative to their source, repository paths relative to the root and documented mise task names against the actual task definitions.
2. Parse supported references without executing examples. Distinguish literal paths, documented globs, generated outputs, external URLs and placeholder arguments. Emit file, line and actionable diagnostics. Compare explicit active version pins with their authoritative declaration when available.

## Scope boundaries

Keep historical tickets and archived benchmark notes out of the active guidance set. Content quality and contradictions belong to 98 and 99.

## Acceptance criteria and verification

- [x] Check the current post-migration Compute, parser and Setup references. Confirm invocation from a nested directory yields the same result.
- [x] Introduce a deleted module reference, broken local anchor and misspelled task in disposable documents. Require a distinct nonzero diagnostic for each.
- [x] Test a valid glob, external URL, fenced shell pipeline and placeholder. Confirm the checker makes no network calls and executes no examples.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/check_doc_references.py` for the active guidance set
(AGENTS.md, README.md, docs/*.md, docs/agents/*.md; historical
tickets and archived notes under .scratch/ are out of scope). It
resolves local Markdown links relative to their source file and
checks heading anchors, repository paths in inline code relative to
the root, documented `mise run <task>` names against mise.toml task
definitions, and explicit OCI CLI / Python pins against
reference-versions.json. It distinguishes literal paths from
documented globs (must match something), generated outputs
(`target/...`, staging), external URLs (never fetched) and
placeholder arguments (`<...>`, `$VAR`, `{...}`); fenced blocks are
scanned only for mise task names, so shell pipelines are not
misparsed and no example is executed. Diagnostics are
`file:line: kind: message` with distinct kinds (broken-link,
broken-anchor, missing-path, empty-glob, unknown-task, version-pin).
Wired into `scripts/ci.sh` and exposed as `mise run doc-references`.
The checker immediately caught a stale reference: `docs/agents/
domain.md` pointed at a nonexistent root `GLOSSARY.md`/`docs/adr/`;
it now points at the architecture vocabulary. Tested revision:
8f81faa plus this change.

Verification:
- `python3 scripts/check_doc_references.py`: "documentation
  references OK (12 documents)", exit 0, including the
  post-migration Compute (`crates/compute/src/
  volume_attachment_list.rs`), parser (`crates/cli-engine/src/
  parser.rs`) and Setup (`crates/setup/src/lib.rs`) references in
  AGENTS.md. Identical result invoked from `crates/compute/`.
- `python3 -m unittest discover -s scripts -p
  'test_check_doc_references.py'`: 9 tests OK in disposable roots —
  deleted module reference, broken local link, broken anchor and
  misspelled task each produce a distinct nonzero diagnostic;
  version-pin mismatches fail; a valid glob, external URL, fenced
  shell pipeline and placeholders pass; an empty glob fails;
  historical deleted-path mentions are not flagged; a fenced
  `touch` example is not executed (marker absent) and no network
  call is made (external URLs are skipped by construction).
- No Rust changed, so no coverage/parity rerun.

Limitations: only inline-code paths with known repository prefixes
(or known root files) are checked, so bare filenames mentioned in
prose can still go stale; anchors use GitHub-style heading slugs;
content quality/contradictions remain tickets 98/99.
