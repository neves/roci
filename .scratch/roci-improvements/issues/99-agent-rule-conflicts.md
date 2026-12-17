# 99: Detect duplicated and conflicting agent rules

**What to build:** Give maintainers a review report when active instructions disagree about reference versions, required checks or where a command belongs.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Tooling

**Workstream:** Agent engineering and code quality · P2

## Implementation approach

1. Index active repository guidance by source, heading and scope. Normalize structured facts such as commands, version declarations and crate ownership. Distinguish exact duplicates, factual contradictions and potentially overlapping free-form guidance.
2. Compare explicit claims to available project metadata and report both locations with the evidence. Treat scoped exceptions and historical documents separately. Keep fuzzy findings advisory and integrate reference diagnostics from 82 when available.

## Scope boundaries

Inspect repository-controlled guidance only. Do not read private global instructions, rewrite documents automatically or treat textual similarity as proof of contradiction.

## Acceptance criteria and verification

- [x] Check fixtures with conflicting version pins, stale ownership and a repeated verification rule. Verify diagnostics cite both sources and give a clear reason.
- [x] Confirm a Linux-only exception, a historical benchmark and matching facts in two genuinely different contexts are handled without hard failures.
- [x] Repeat the report with reordered inputs and compare output. Document false positives, review policy and how a maintainer can resolve a finding.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

## Answer

Implemented at HEAD b13bdae (one commit, not pushed): `scripts/agent_rule_conflicts.py` + `scripts/test_agent_rule_conflicts.py`, `mise run agent-rules`, CI wiring in `scripts/ci.sh`, policy documentation in `docs/verification.md` ("Agent rule conflicts (ticket 99)").

Active set reuses ticket 82's `check_doc_references.active_docs` (AGENTS.md, README.md, docs/*.md, docs/agents/*.md); .scratch specs/tickets are historical, not active. Only repository-controlled files are read (paths outside the root are refused), nothing is auto-rewritten, and ticket-82 reference diagnostics are integrated as required findings. Claims are indexed by source/heading/scope (`--index`, `--json`): version pins (OCI CLI/Python/SDK vs each other and reference-versions.json), commands (mise tasks, cargo subcommands; identical directive template naming different commands contradicts), crate ownership (owns/belongs/lives-in phrasings and architecture placement arrows vs each other and Cargo.toml workspace members), and free-form sentences (exact duplicate = advisory, >=85% token overlap = advisory; similarity is never a contradiction). Required findings (exit 1) are same-scope factual contradictions plus integrated reference diagnostics; advisory findings (duplicates, overlaps, scoped exceptions) exit 0. Historical (.scratch/ or marked historical/archived/superseded), candidate and platform-scoped (Linux-only etc.) claims are indexed separately and never hard-fail against the general rule, with reference version-pin diagnostics suppressed on such lines. Matching facts in different contexts produce no finding. Output is fully sorted; reordered inputs are byte-identical.

Real-repo report: 13 documents, 67 claims (53 command, 6 ownership, 8 version), 0 required, 1 advisory -- near-identical upload/download throughput sentences in docs/performance.md:155 vs :199 (90% token overlap), a deliberate parallel left as advisory, not edited. No real contradiction found.

Verification (offline, loopback namespace via scripts/offline.sh with ROCI_TEST_SOFTHSM set): `python3 -m unittest discover -s scripts -p test_agent_rule_conflicts.py` 9 tests OK (conflicting pins citing both sources + integrated reference diagnostic, stale/contradictory ownership, repeated verification rule as advisory duplicate, Linux-only exception + historical benchmark with no hard failure, matching facts in different contexts, command-template conflict + unknown task, candidate pin, reordered-input identity, outside-root refusal and CLI exit 1/0 intentional-failure cases); `test_check_doc_references.py` 9 tests OK; `check_doc_references.py` OK (13 documents); tool on real repo exit 0 with the advisory above; explicit reordered file lists diff-identical (REORDER-IDENTICAL). No Rust changes; full CI/coverage not run for this Python/docs-only change. Mise binary unavailable locally, so the task is verified by name against mise.toml via the reference checker, not executed through mise.

Limitations: ownership subjects are noun phrases up to eight words in recognized phrasings (longer/unusual statements are missed, not misread); scope markers are lexical, so a passing candidate/platform mention can scope a claim too narrowly; overlap pairs can be deliberate parallels. False positives, review policy and resolution path are documented in docs/verification.md.
