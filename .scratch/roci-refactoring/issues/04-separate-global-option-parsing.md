# 04: Separate global option parsing from request execution

**What to build:** Give contributors one place to trace how global flags and rc defaults become the options used by a service request.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Explicit flags, rc defaults, and profile selection retain their precedence.
- [ ] Authentication selection and PKCS#11 settings are resolved at the same stage of invocation.
- [ ] Invalid global options and retry flag conflicts retain their output and exit status. The global-option, authentication, and full offline parity checks pass.
