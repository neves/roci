# 03: Extract CLI command resolution

**What to build:** Give CLI dispatch one place to resolve aliases and track both the canonical command and the spelling the caller entered.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Aliases, including group aliases, still reach the intended command and retain the original command spelling in help and errors.
- [ ] Rc defaults and template behavior retain their order relative to help and leaf-argument parsing.
- [ ] Root, group, and leaf help and unknown-command diagnostics retain their output streams and exit statuses in offline replay.
