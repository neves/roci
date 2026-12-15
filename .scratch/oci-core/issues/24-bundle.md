# 24: Isolate certificate bundle selection in the CLI

**What to build:** Every transport caller selects the same CA bundle under competing flags and environment settings.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Characterize transport::builder with synthetic inputs. Extract a small CLI selection helper with an injectable environment lookup so unit tests do not race on process state. Keep production lookups lazy.
2. Choose a nonempty explicit value, then the first nonempty OCI_CLI_CERT_BUNDLE, REQUESTS_CA_BUNDLE or CURL_CA_BUNDLE. Preserve ignored environment lookup failures and the difference between empty and whitespace.
3. Keep path expansion and file checks after selection and before TLS parsing. A missing chosen file must not fall through to another bundle. Leave proxy and OKE-specific trust behavior alone.

## Acceptance criteria

- [x] Test every priority level, empty values, unset values, whitespace, inaccessible entries and a missing preferred file with a valid lower priority file. Assert no lower lookup after a match.
- [x] Run transport, particularly ca_bundle_priority_and_untrusted_server and cert_bundle_validation_precedes_requests. Preserve the expanded path in stderr and zero requests on validation failure.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Extracted `select_bundle` in CLI `src/transport.rs` with an injectable
environment lookup; `builder` delegates with the real `std::env::var`
lookup (failures ignored) and `builder_with` keeps path expansion, the
missing-file diagnostic and TLS parsing after selection. Priority is
unchanged: nonempty explicit, then first nonempty OCI_CLI_CERT_BUNDLE,
REQUESTS_CA_BUNDLE, CURL_CA_BUNDLE; whitespace is a value, lookup stops
at the first match, and a missing preferred file does not fall through.
Proxy and OKE trust behavior untouched. New unit tests cover every
priority level, empty/unset/inaccessible entries, whitespace, lazy
lookup counts, and missing-preferred-file with a valid lower bundle.
Verified offline in the loopback namespace before committing:
`cargo fmt --check`, `cargo clippy --locked --workspace --all-targets
-- -D warnings`, core tests (45), `--bin roci --lib` (10+150), and
`--test transport` (5, including ca_bundle_priority_and_untrusted_server
and cert_bundle_validation_precedes_requests; one timing flake in
backup_copy_polls_the_destination_region passed on rerun). Full parity
deferred to ticket 30.
