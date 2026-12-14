# roci

Standalone Rust CLI for Oracle Cloud Infrastructure. See the [development plan](PLAN.md) for compatibility status.

## Build and run

Use stable Rust and Cargo. The CLI reads the `DEFAULT` profile in `~/.oci/config`. Use `--profile NAME` or `--config-file PATH` to select another profile or file.

```sh
cargo build --locked --release
./target/release/roci --help
./target/release/roci iam region list
```

## Development

```sh
cargo test --locked --release --test parity manifest_status -- --nocapture
cargo test --locked --release --test iam_smoke startup_benchmark -- --ignored --nocapture
```

To run the full suite, including coverage, install the [CI prerequisites](.github/workflows/check.yml) and run the checks in a loopback-only Linux network namespace.

```sh
unshare -Urn bash -ec 'ip link set lo up; scripts/ci.sh'
```

See the [upstream notice](data/NOTICE) for the embedded OCI command data.
