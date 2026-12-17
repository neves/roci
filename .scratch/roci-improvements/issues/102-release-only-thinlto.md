# 102: Reserve ThinLTO for release CI

**Status:** resolved

**Type:** CI

**Blocked by:** None

Use the fast profile for optimized builds and smoke tests in the regular Rust checks workflow. Record the actual profile in the Cargo timing artifacts. Keep the release workflow's packaging build on the release profile with ThinLTO.

## Answer

The optimized Linux build and platform smoke tests now use `--profile fast`. Their timing artifacts record that profile, and the platform jobs have a cache key for fast-profile dependencies. Release packaging still invokes `cargo build --locked --release` with `lto = "thin"`.

The full local Linux CI pipeline and the platform smoke script passed in loopback-only namespaces. The replay passed all 9,575 cases and produced parity JSON identical to the serial baseline. Coverage reported zero missed regions, functions, and lines. Both builds generated fast-profile timing reports. Workflow lint and the test-selection audit also passed. For the local Linux rerun, a command-scoped Git override disabled mnemonic diff prefixes because the user's Git setting changed the expected patch headers in the upgrade proposal tests.
