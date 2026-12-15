# 04: Separate global option parsing from request execution

**What to build:** Give contributors one place to trace how global flags and rc defaults become the options used by a service request.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] Explicit flags, rc defaults, and profile selection retain their precedence.
- [x] Authentication selection and PKCS#11 settings are resolved at the same stage of invocation.
- [x] Invalid global options and retry flag conflicts retain their output and exit status. The global-option, authentication, and full offline parity checks pass.

## Answer

Global options moved from `client.rs` to `src/global_options.rs`: `Options`,
flag parsing, `truthy`, and rc/environment defaults, plus `resolve`, which
runs the whole route from flags and rc defaults to request options in the
reference order (parse, propagation validation, defaults, authentication
selection with PKCS#11 settings, retry-flag conflicts) with unchanged
diagnostics and exit codes. `client::execute` only consumes resolved
options. Verified with unit tests (combined flags, explicit-over-rc
precedence), the auth parity group, rc tests, and pkcs11 tests.
