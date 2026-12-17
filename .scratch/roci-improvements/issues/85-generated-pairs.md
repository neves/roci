# 85: Validate generated operation and fixture consistency

**What to build:** Detect drift between the checked-in generated operation records and their replay cases before accepting a change to command data.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Compatibility

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Validate both record streams independently before building lookup tables. Enforce unique ordered canonical paths, parseable payloads and exact pairing within the generated set. Reconcile identities with the pinned inventory while allowing custom routes that reuse generated operations.
2. Reuse the generator’s method, success and path rules, including multi-step cases where the effective request is a later page. Report both sides of mismatches. Run the check against committed data independently of generation.

## Scope boundaries

This check establishes structural consistency. Reference correctness belongs to 84. Do not regenerate data or require all inventory entries to be generated.

## Acceptance criteria and verification

- [x] Check the full corpus and a small fixture containing default GET, explicit methods, a multi-step lookup and a legitimate custom override.
- [x] Inject missing and extra cases, duplicate keys, unsorted paths, malformed records and method drift. Verify each fails with the offending identity or line.
- [x] Run isolated manifest_status after integrating the check. Show an unrelated custom route is not incorrectly counted as a missing generated pair.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/check_generated_pairs.py` (`mise run
generated-pairs`, wired into `scripts/ci.sh`), validating the
checked-in generated streams independently of generation (nothing
regenerated). Both streams are validated independently before
lookup tables are built: unique strictly-ordered canonical command
paths, tab-separated JSON objects, operation fields (method,
absolute path, service/domain/name/response, list fields) and case
fields (argv starts with the command path, success exit rule,
absolute request path with reply). Exact pairing within the
generated set is enforced with both sides reported (missing case /
extra case). The generator's rules from `scripts/publish_cases.py`
are reused: effective request method equals the operation method,
including multi-step `lookup_rover_node` cases where the effective
request is the last page. Identities reconcile with
`data/inventory.tsv`: generated operations/cases must be pinned
leaves; a generated inventory leaf without a generated pair must
be explained by a hand-written manifest case or a `data/gaps.tsv`
record; custom routes may reuse generated operations and an
unrelated custom route is never counted as a missing generated
pair; not every inventory entry must be generated. Structural
consistency only — reference correctness remains ticket 84's
checker. Tested revision: de27733 plus this change.

Verification:
- Full corpus: `python3 scripts/check_generated_pairs.py` —
  9,231 operations, 9,231 cases, 9,397 inventory leaves, 1,031
  custom routes reusing generated operations, 0 custom routes
  without a generated pair, 9 hand-written generated leaves
  (dns record zone patch, iam region list, network drg
  create/get, os bucket create/get/list, os ns get/update-metadata),
  consistency OK in ~1s.
- `python3 -m unittest discover -s scripts -p
  'test_check_generated_pairs.py'`: 8 tests OK on a small fixture
  (default GET, explicit POST, multi-step lookup, legitimate
  custom override, unrelated custom route) with injected missing
  and extra cases, duplicate keys, unsorted paths, malformed
  records (line named) and method drift each failing with the
  offending identity; unexplained generated leaf fails, gaps
  record explains it.
- Isolated `manifest_status` after integrating the check (offline
  loopback namespace, scripts/offline.sh, SoftHSM configured,
  fast profile): 1 passed in 88.78s.
- `python3 scripts/check_doc_references.py` OK. No Rust or data
  changed, so no coverage rerun.

Limitations: structural checks only (payload semantics and
reference correctness are out of scope); hand-written-leaf
explanation trusts manifest registration, not case quality.
