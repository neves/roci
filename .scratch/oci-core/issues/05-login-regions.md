# 05: Use the shared catalog during login and prompting

**What to build:** Login still rejects unknown regions before binding a port and interactive users see the same region menu.

**Blocked by:** 04

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Find Login::start and prompt_region. Capture the existing prompt text using a recording callback and exercise index selection before switching catalog readers.
2. Use strict lookup for login after ASCII lowercasing. Preserve the original error with the normalized spelling, the canonical region and realm domain in the URL, and validation before listener creation or key generation.
3. Use canonical names for the menu, sorted with one-based indices and five per row. Retain original input spelling, external-region callback and unknown-region confirmation. Keep explicit reauthentication and prompting in Roci. Remove the duplicate catalog include when unused.

## Acceptance criteria

- [x] Test alias and mixed-case login, unknown login with an occupied port, valid index, empty retry, external match, declined unknown and EOF. Menu bytes match baseline.
- [x] Run session unit tests, setup_bootstrap and renew. Confirm no new browser or listener on rejected input.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Login (`Login::start`) now uses strict `roci_oci_core::regions::lookup`
after ASCII lowercasing, preserving the normalized-spelling error,
canonical name + realm domain in the URL, and validation before listener
creation or key generation. `prompt_region` builds its sorted,
one-based, five-per-row menu from `canonical_names()`, retaining original
input spelling, external-region callback, unknown-region confirmation and
EOF abort. Bootstrap's valid-regions list also uses `canonical_names()`;
both duplicate `regions.txt` includes in Roci are removed (only core
references the data file). Verified offline before commit: fmt clean;
clippy both packages `--all-targets -D warnings` clean;
`cargo test -p roci-oci-core` 8 passed; `--bin roci --lib` 9+144 passed
(new tests: mixed-case alias login, unknown login on occupied port
rejected as invalid region, menu bytes, empty retry, external match,
declined unknown); `--test setup_bootstrap` 9 and `--test renew` 2
passed. Full release parity deferred to ticket 30.
