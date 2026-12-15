# OCI core extraction

Start with any unclaimed ticket whose blockers are resolved, in number order. Initially 01, 10, 13, 24 and 25 are available. Read the [shared specification](spec.md) before claiming work. Record completion and link the answer here when each ticket is resolved.

| Ticket | Blocked by | Answer |
| --- | --- | --- |
| [01 — Build the existing packages as a workspace](issues/01-workspace.md) | None | — |
| [02 — Introduce roci-oci-core with PEM certificate parsing](issues/02-pem.md) | 01 | — |
| [03 — Derive the federation signing identity in core](issues/03-identity.md) | 02 | — |
| [04 — Resolve service regions from one pinned catalog](issues/04-catalog.md) | 02 | — |
| [05 — Use the shared catalog during login and prompting](issues/05-login-regions.md) | 04 | — |
| [06 — Select dual-stack service hosts in core](issues/06-dual-stack.md) | 04 | — |
| [07 — Apply realm-specific routing in core](issues/07-realm.md) | 06 | — |
| [08 — Set request paths and queries in core](issues/08-targets.md) | 02 | — |
| [09 — Validate service origins in core](issues/09-origins.md) | 08 | — |
| [10 — Record the exact signing contract before extraction](issues/10-signing-tests.md) | None | — |
| [11 — Share the signing key interface and RSA implementation](issues/11-signing-key.md) | 02, 10 | — |
| [12 — Construct signed requests in core](issues/12-signed-requests.md) | 11 | — |
| [13 — Isolate passphrase prompting from key parsing](issues/13-prompt.md) | None | — |
| [14 — Decode unencrypted RSA keys in core](issues/14-plain-rsa.md) | 02, 13 | — |
| [15 — Decode encrypted PKCS#8 keys in core](issues/15-pkcs8.md) | 14 | — |
| [16 — Decode legacy encrypted RSA keys in core](issues/16-legacy.md) | 14 | — |
| [17 — Decode token payloads with stage-specific failures](issues/17-payload.md) | 02 | — |
| [18 — Validate request token characters in core](issues/18-token-characters.md) | 17 | — |
| [19 — Determine request token expiry at a controlled time](issues/19-expiry.md) | 18 | — |
| [20 — Share signing identities without changing renewal](issues/20-token-id.md) | 19 | — |
| [21 — Generate ephemeral session keys in core](issues/21-session-key.md) | 02 | — |
| [22 — Reuse structural token decoding for login](issues/22-login-payload.md) | 17 | — |
| [23 — Validate login expiry and identity in core](issues/23-login-identity.md) | 22 | — |
| [24 — Isolate certificate bundle selection in the CLI](issues/24-bundle.md) | None | — |
| [25 — Pin proxy validation order and redaction](issues/25-proxy-order.md) | None | — |
| [26 — Build TLS trust from selected certificates in core](issues/26-tls.md) | 02, 24 | — |
| [27 — Apply HTTP client defaults in core](issues/27-http.md) | 26 | — |
| [28 — Construct proxied clients through core](issues/28-proxy.md) | 25, 27 | — |
| [29 — Remove temporary adapters and unused dependencies](issues/29-cleanup.md) | 03, 05, 07, 09, 12, 15, 16, 20, 21, 23, 28 | — |
| [30 — Verify workspace CI and full offline compatibility](issues/30-verify.md) | 29 | — |
