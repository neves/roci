# 24: Isolate certificate bundle selection in the CLI

**What to build:** Every transport caller selects the same CA bundle under competing flags and environment settings.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Characterize transport::builder with synthetic inputs. Extract a small CLI selection helper with an injectable environment lookup so unit tests do not race on process state. Keep production lookups lazy.
2. Choose a nonempty explicit value, then the first nonempty OCI_CLI_CERT_BUNDLE, REQUESTS_CA_BUNDLE or CURL_CA_BUNDLE. Preserve ignored environment lookup failures and the difference between empty and whitespace.
3. Keep path expansion and file checks after selection and before TLS parsing. A missing chosen file must not fall through to another bundle. Leave proxy and OKE-specific trust behavior alone.

## Acceptance criteria

- [ ] Test every priority level, empty values, unset values, whitespace, inaccessible entries and a missing preferred file with a valid lower priority file. Assert no lower lookup after a match.
- [ ] Run transport, particularly ca_bundle_priority_and_untrusted_server and cert_bundle_validation_precedes_requests. Preserve the expanded path in stderr and zero requests on validation failure.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
