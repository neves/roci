# 68: Establish portable parity subsets

**What to build:** Make the same representative compatibility cases run on Linux, macOS and Windows with explicit reasons for exclusions.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Workstream:** Release engineering · P2

## Implementation approach

1. Classify fixtures by OS assumptions such as permissions, path separators, process handling and unavailable system tools. Select a stable set of portable IDs covering success and failure.
2. Reuse fixture comparison and temporary credentials. Enforce local-only endpoints and isolation equivalent to the existing supported platform harness, documenting any environment limitations.

## Scope boundaries

Do not normalize away real behavior differences or treat a portable subset as full parity.

## Acceptance criteria and verification

- [x] Compare selected and executed IDs on all three platforms. Record a reason and scope for every exclusion and fail on unexpected omissions or empty selection.
- [x] Inject a platform-independent output mismatch and confirm it fails everywhere exercised. Keep the complete Linux manifest and coverage gates intact.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Established the portable parity subset: `tests/portable-parity.json`
(schema v1) selects 7 representative cases covering success and
failure — version, nested help, validation failure, missing config,
signed region list success/empty/service-error against a loopback
fixture with disposable credentials — and records 7 exclusions, each
with reason and scope (full manifest POSIX assumptions, Unix
permission modes, PKCS#11/SoftHSM, session store/browser login,
setup prompts/shell profiles, transfer filesystem semantics, signal
handling). `scripts/portable_parity.py` validates the manifest
(unique IDs, success+failure present, exclusion reason/scope
required), runs selected cases against the packaged archive binary
on its native platform with isolated home and restricted PATH,
compares selected vs executed IDs, and fails on empty selection,
unknown IDs, or unexpected omissions. Wired into the Release
workflow build matrix, so the same IDs run on Linux, macOS, and
Windows native runners. The complete Linux manifest replay and
coverage gates are unchanged; the subset is explicitly not full
parity and platform differences are excluded, not normalized.

Verification at eb0059b + this change (Linux x86_64 VM):
- `python3 -m unittest discover -s scripts -p
  'test_portable_parity.py'`: 6 tests OK, including manifest
  validation, empty selection, unknown ID, exclusion without
  reason, and an injected platform-independent output mismatch
  (fake binary printing 9.9.9) failing the version case.
- Offline namespace run against the staged linux-x64 archive:
  selected == executed == all 7 IDs, failures {}, exit 0.
- Unknown `--only` ID exits 1. release.yml parses as YAML.

Limitations: macOS/Windows execution of the subset happens on the
next manual/tag Release run; only Linux was exercised here, so
cross-platform ID equality is structured and locally verified, not
yet hosted-observed. No Rust changed; full manifest/coverage gates
were not rerun and remain intact in CI.
