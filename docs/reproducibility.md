# Build reproducibility

## Baseline measurement (ticket 70)

Two clean release builds of revision `d562401` (the commit carrying
the ticket 69 changelog generator; sources identical to `46e1419` for
Rust code) in separate absolute paths (`target/repro-a`,
`target/repro-b`, detached git worktrees) with fresh target
directories, no compiler or archive settings changed:

- Toolchain: rustc/cargo 1.100.1 (LLVM 23.1.5), host
  `x86_64-unknown-linux-gnu`, cc 13.3.0 (Ubuntu 13.3.0-6ubuntu2).
- Command: `cargo build --locked --offline --release`
  (ThinLTO, strip, panic=abort from `Cargo.toml`).
- `Cargo.lock` SHA-256:
  `3dcd36a1095134b8c2710833b785d126ec55f388e0122d3bceb3f2472b2be7eb`.
- Build times: 3m13s and 3m17s on the shared-CPU VM.

### Executable: identical

Both builds produced a byte-identical 19,663,232-byte executable:

```
7aecb6f797c774cedc1262ef65dd8fb546f05f039590623aafabcca92fc8ea1c
```

So for this target/toolchain the compiler+linker output does not
embed the build path or build time. This is one target on one host;
other targets (musl, macOS, Windows) and other toolchains were not
measured here.

### Archive: timestamp-only difference

Packaging each build with the then-current release command
(`tar -czf ... roci data/NOTICE`) produced different archives
(`737ff323…` vs `e30479c7…`). `scripts/reproducibility.py` classifies
the difference as `timestamp-only`: member contents, order, modes and
owners match; member mtimes are the file modification times and the
gzip header carries the packaging time. Member owner (`root:nogroup`
here) and modes (`0o770`/`0o660` under this umask) are inherited from
the packaging environment, so they would differ across runners even
with identical inputs.

## Deterministic packaging (ticket 71)

`scripts/package-release.sh` now packages through
`scripts/package_archive.py`, which normalizes entry order
(executable, then `data/NOTICE`), ownership (uid/gid 0, empty names),
permissions (`0o755`/`0o644`), member timestamps and the gzip header.
The stable timestamp is `SOURCE_DATE_EPOCH` when set, otherwise the
release tag's commit time. Identical staged inputs packaged in
different directories at different times produce byte-identical
archives; changing one input changes the digest. Archive naming,
executable mode, the notice and platform member names are unchanged,
and Python 3 is already required on release runners.

This is packaging determinism only: inherited binary nondeterminism
on unmeasured targets would still flow into the archive digest.
Compression uses Python's zlib at level 9; a different zlib version
could in principle emit a different stream for the same input.

## Repeat the measurement

```sh
git worktree add --detach target/repro-a HEAD
git worktree add --detach target/repro-b HEAD
(cd target/repro-a && cargo build --locked --offline --release)
(cd target/repro-b && cargo build --locked --offline --release)
python3 scripts/reproducibility.py \
  target/repro-a/target/release/roci \
  target/repro-b/target/release/roci
git worktree remove --force target/repro-a
git worktree remove --force target/repro-b
```

`scripts/reproducibility.py` exits 0 only for byte-identical inputs
and otherwise classifies archive differences as member content,
metadata, timestamp-only, or gzip-container; its unit tests cover a
deliberately altered member and a timestamp-only change separately.
The experiment writes only under `target/` and leaves tracked sources
and normal release output untouched.
