# 03: Extract CLI command resolution

**What to build:** Give CLI dispatch one place to resolve aliases and track both the canonical command and the spelling the caller entered.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] Aliases, including group aliases, still reach the intended command and retain the original command spelling in help and errors.
- [x] Rc defaults and template behavior retain their order relative to help and leaf-argument parsing.
- [x] Root, group, and leaf help and unknown-command diagnostics retain their output streams and exit statuses in offline replay.

## Answer

New `src/command.rs` resolves leading command words through rc aliases in
one place, returning the canonical path, entered spelling, and leaf plus the
untouched remaining arguments. Template defaults, help text (entered
spelling in the usage line, group help as a stderr/exit-2 diagnostic), and
the unknown-command word are resolved there too; `main` keeps the existing
order of rc defaults, template rendering, help, and leaf parsing. Verified
with new unit tests (group/leaf aliases, real commands winning over
aliases, root/group/unknown) and the rc integration tests.
