# 07: Isolate Object Storage copy preparation

**What to build:** Give Object Storage copy one place to resolve namespaces and destination defaults and prepare the copy request with the appropriate encryption headers.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Replay covers implicit namespace lookups and explicit namespace values, preserving lookup order and destination defaults.
- [ ] The signed copy request carries the expected source and destination encryption headers.
- [ ] Invalid metadata, encryption input, or destination namespace errors stop before the copy request. Existing copy and work-request parity cases pass.
