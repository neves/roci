# OCI core extraction

Start with any unclaimed ticket whose blockers are resolved, in number order. Initially 01, 10, 13, 24 and 25 are available. Read the [shared specification](spec.md) before claiming work. Record completion and link the answer here when each ticket is resolved.

| Ticket | Blocked by | Answer |
| --- | --- | --- |
| [01 — Build the existing packages as a workspace](issues/01-workspace.md) | None | [Answer](issues/01-workspace.md#answer) |
| [02 — Introduce roci-oci-core with PEM certificate parsing](issues/02-pem.md) | 01 | [Answer](issues/02-pem.md#answer) |
| [03 — Derive the federation signing identity in core](issues/03-identity.md) | 02 | [Answer](issues/03-identity.md#answer) |
| [04 — Resolve service regions from one pinned catalog](issues/04-catalog.md) | 02 | [Answer](issues/04-catalog.md#answer) |
| [05 — Use the shared catalog during login and prompting](issues/05-login-regions.md) | 04 | [Answer](issues/05-login-regions.md#answer) |
| [06 — Select dual-stack service hosts in core](issues/06-dual-stack.md) | 04 | [Answer](issues/06-dual-stack.md#answer) |
| [07 — Apply realm-specific routing in core](issues/07-realm.md) | 06 | [Answer](issues/07-realm.md#answer) |
| [08 — Set request paths and queries in core](issues/08-targets.md) | 02 | [Answer](issues/08-targets.md#answer) |
| [09 — Validate service origins in core](issues/09-origins.md) | 08 | [Answer](issues/09-origins.md#answer) |
| [10 — Record the exact signing contract before extraction](issues/10-signing-tests.md) | None | [Answer](issues/10-signing-tests.md#answer) |
| [11 — Share the signing key interface and RSA implementation](issues/11-signing-key.md) | 02, 10 | [Answer](issues/11-signing-key.md#answer) |
| [12 — Construct signed requests in core](issues/12-signed-requests.md) | 11 | [Answer](issues/12-signed-requests.md#answer) |
| [13 — Isolate passphrase prompting from key parsing](issues/13-prompt.md) | None | [Answer](issues/13-prompt.md#answer) |
| [14 — Decode unencrypted RSA keys in core](issues/14-plain-rsa.md) | 02, 13 | [Answer](issues/14-plain-rsa.md#answer) |
| [15 — Decode encrypted PKCS#8 keys in core](issues/15-pkcs8.md) | 14 | [Answer](issues/15-pkcs8.md#answer) |
| [16 — Decode legacy encrypted RSA keys in core](issues/16-legacy.md) | 14 | [Answer](issues/16-legacy.md#answer) |
| [17 — Decode token payloads with stage-specific failures](issues/17-payload.md) | 02 | [Answer](issues/17-payload.md#answer) |
| [18 — Validate request token characters in core](issues/18-token-characters.md) | 17 | [Answer](issues/18-token-characters.md#answer) |
| [19 — Determine request token expiry at a controlled time](issues/19-expiry.md) | 18 | [Answer](issues/19-expiry.md#answer) |
| [20 — Share signing identities without changing renewal](issues/20-token-id.md) | 19 | [Answer](issues/20-token-id.md#answer) |
| [21 — Generate ephemeral session keys in core](issues/21-session-key.md) | 02 | [Answer](issues/21-session-key.md#answer) |
| [22 — Reuse structural token decoding for login](issues/22-login-payload.md) | 17 | [Answer](issues/22-login-payload.md#answer) |
| [23 — Validate login expiry and identity in core](issues/23-login-identity.md) | 22 | [Answer](issues/23-login-identity.md#answer) |
| [24 — Isolate certificate bundle selection in the CLI](issues/24-bundle.md) | None | [Answer](issues/24-bundle.md#answer) |
| [25 — Pin proxy validation order and redaction](issues/25-proxy-order.md) | None | [Answer](issues/25-proxy-order.md#answer) |
| [26 — Build TLS trust from selected certificates in core](issues/26-tls.md) | 02, 24 | [Answer](issues/26-tls.md#answer) |
| [27 — Apply HTTP client defaults in core](issues/27-http.md) | 26 | [Answer](issues/27-http.md#answer) |
| [28 — Construct proxied clients through core](issues/28-proxy.md) | 25, 27 | [Answer](issues/28-proxy.md#answer) |
| [29 — Remove temporary adapters and unused dependencies](issues/29-cleanup.md) | 03, 05, 07, 09, 12, 15, 16, 20, 21, 23, 28 | [Answer](issues/29-cleanup.md#answer) |
| [30 — Verify workspace CI and full offline compatibility](issues/30-verify.md) | 29 | [Answer](issues/30-verify.md#answer) |
