# roci

See the [development plan](PLAN.md) for the next step.

Standalone Rust CLI for Oracle Cloud Infrastructure. The binary includes
help and option metadata for 9,397 commands. The offline tests cover an
example for all 8,209 generated commands and 1,036 custom commands. The
remaining 150 custom commands are tracked separately. Optional parameters, nested
response types and error paths can still differ from the reference CLI.
Two additional Cloud Bridge asset source commands have error-only coverage.
The pinned CLI rejects `environment_type` in their callbacks before transport.
Their captured diagnostics omit Click warnings about duplicate options.

Examples include `os ns get`, `os bucket list --all`, `os object get` and
`iam region list`. The latter reads an OCI profile and an RSA
PEM key (PKCS#1 or PKCS#8), signs a GET to `/20160918/regions` with RSA-SHA256,
and prints the region keys and names as JSON. An empty list produces no output.

Use `roci iam region list [--profile NAME] [--config-file PATH] [--endpoint URL]`.
The defaults are `DEFAULT` and `~/.oci/config`. The corresponding environment
variables are `OCI_CLI_PROFILE` and `OCI_CLI_CONFIG_FILE`. Named profiles inherit default values.
To skip profile loading for API keys, supply `OCI_CLI_USER`, `OCI_CLI_TENANCY`,
`OCI_CLI_FINGERPRINT`, a region, and either `OCI_CLI_KEY_FILE` or
`OCI_CLI_KEY_CONTENT`. Partial environment settings override profile fields.
Use standard user, tenancy, fingerprint, region and key_file entries.
Endpoint selection uses 85 region names and aliases from the pinned SDK. An explicit origin
must use HTTPS except for loopback HTTP. Redirects are disabled.

Use `--debug` or `-d` to see the platform, service origin, request attempts
and successful HTTP status codes on stderr. The diagnostic format is specific
to roci. It omits request paths, queries, headers, bodies and credential values.
When propagation is enabled, `OCI_PYSDK_PROPAGATION_REQUEST_ID_FILE` overrides
the standalone default of `~/.oci/sdk_propagation.txt`.

Use `roci -i` or `roci --cli-auto-prompt` to enter one command. A prefix such
as `roci os -i` accepts the remaining words at the prompt. Set the profile
before entering the prompt. Input supports shell quoting without executing
shell commands. Completion and cloud resource suggestions are unavailable.

`--latest-version` checks the upstream OCI CLI version on PyPI.
`--release-info` reads Oracle’s changelog from GitHub. Both compare against
the pinned OCI CLI version, independently of the roci package version.

Offline tests exercise API keys, security tokens, instance principals,
delegation, OKE workload identity, and resource principals 1.1, 2.1,
2.1.1, 2.1.2, 2.2 and 3.0. Authentication, general options and error
formatting still have gaps. No live account was used.

For PKCS#11, provide the trusted module path in `OCI_CLI_PKCS11_MODULE_PATH`
and select a token with `OCI_CLI_PKCS11_TOKEN_LABEL` or
`OCI_CLI_PKCS11_TOKEN_SERIAL`. Use `OCI_CLI_PKCS11_KEY_ID` to select an RSA
key and matching certificate. The default ID is 1. Only the CARD AUTH slot
accepts `OCI_CLI_PKCS11_PIN`. Other slots prompt for a PIN. The local test
uses SoftHSM. Physical token behavior and vendor-specific modules are unverified.

## Development

Install stable Rust with Cargo. Build and test from the repository root.

```sh
cargo build --locked --release
./target/release/roci --version
cargo test --locked
cargo test --release --locked --test parity -- --nocapture
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

The standalone binary needs a vendor module only for PKCS#11 authentication.
The Rust integration checks create a temporary HOME and RSA key, sign
requests to a loopback HTTP server, and verify the signatures, headers,
output and exit status. No OCI account, real configuration or other checkout
is needed.

```sh
cargo test --locked --test iam_smoke
```

## Local benchmark

Run the release startup benchmark with

```sh
cargo test --locked --release --test iam_smoke startup_benchmark -- --ignored --nocapture
```

Historical Linux x86-64 results used Rust 1.100.1 and an earlier timing harness.
Re-run the Rust harness on the same hardware before comparing timings.
The release executable was 10,765,000 bytes at R35c3g.

| Command | First (ms) | Median (ms) | p95 (ms) |
| --- | ---: | ---: | ---: |
| iam region list, first request received | 11.434 | 4.445 | 6.815 |
| iam region list, process exit | 18.340 | 6.254 | 9.208 |
| --version, process exit | 1.506 | 1.467 | 2.576 |

At R21c the release measured 7,144,728 bytes, with medians of 2.839 ms
to receive the first signed request and 0.917 ms for a version check.

Before embedding the command index, help and option metadata, the R14
build measured 2,449,096 bytes. Its median time to the first signed request
was 1.577 ms and its median version check took 0.835 ms.

Timing starts just before spawn. The request timestamp is taken when the local
server receives the GET. Exit timing includes output capture through
exit. The first observation is separate from the next 100 samples. The OS page
cache remains enabled. The region workload returns 45 synthetic regions over
loopback HTTP and excludes external network latency and TLS handshakes.

## Rust coverage

Use stable Rust, the matching LLVM tools and SoftHSM 2. On Ubuntu
install `softhsm2`. Set `ROCI_TEST_SOFTHSM` to the absolute path of the
SoftHSM shared library for a nonstandard installation. Without SoftHSM
the token integration test is skipped and the coverage gate fails. The OKE
test runs an isolated TLS endpoint on loopback port 12250.

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
./scripts/coverage.sh
```

Each run clears previous coverage data and runs the Rust tests, including
the integration tests that exercise the instrumented CLI against local
servers. The check requires zero uncovered Rust lines, functions and LLVM
regions in `src/`. It does not measure branch coverage or completeness of
OCI command support.

## Parity status

```sh
cargo test --locked --release --test parity manifest_status -- --nocapture
```

The [manifest](tests/cases/manifest.json) lists the current engine features
and hand-written leaf cases. The [generated cases](tests/generated.tsv) pair
each additional command with a signed request replay and reference output.
Omit the case file to mark an item untested. The runner
reads every registered file and runs every case on each invocation. It rejects
duplicate IDs, missing or orphaned files, empty suites and mismatches.
Only entries with a passing full case and no failures count as verified.
The report reconciles the registered operations with all 9,397 pinned paths.
Set `ROCI_LIST_GAPS=1` to list each remaining path and its operation or cause.

## Offline Linux checks

After installing the [CI prerequisites](.github/workflows/check.yml), run the
same checks on Linux with user namespaces enabled, iproute2 and strace.

```sh
unshare -Urn bash -ec 'ip link set lo up; scripts/ci.sh'
```

Tests run with only loopback networking, a temporary HOME and a clean
environment. The runner checks file access traces for the original OCI
configuration path and fails if any process tried to open it.

Encrypted PKCS#8 and legacy AES-256-CBC PKCS#1 keys use `OCI_CLI_PASSPHRASE`, then the profile's
`pass_phrase`, then a hidden terminal prompt. The CLI uses RustCrypto for
decryption and ring for signing. Instance and workload identities use
temporary RSA keys. The test servers bind only to loopback.

## Command inventory

The build embeds an index of 9,397 known paths. A known command without
an implementation exits 3. Run the parity status report for verified work.
The extractor loads each service in a separate process because the reference
CLI modifies its command tree as services load. Importing them all at once
registers three extra OCC operations and changes two work-request paths.

To regenerate command paths, help, parameters, routes and the realm table, create an isolated development
environment with Python 3.12 and the pinned reference CLI.

```sh
uv venv --python 3.12 target/reference
uv pip install --python target/reference/bin/python oci-cli==3.98.0 oci==2.194.0
target/reference/bin/python scripts/extract.py
target/reference/bin/python scripts/inventory.py
target/reference/bin/python scripts/extract-regions.py
target/reference/bin/python scripts/operations.py
target/reference/bin/python scripts/generate.py
target/reference/bin/python scripts/publish_cases.py
target/reference/bin/python scripts/custom.py
```

Run the generator in an isolated environment. It creates temporary credentials,
intercepts HTTP in memory, blocks socket connections and writes candidates
under `target/`. The publication script only updates local files. Review the
diff and run parity and coverage before committing generated changes.

The extracted data comes from Oracle's OCI CLI and Python SDK. See
[the upstream notice](data/NOTICE).

The [callback inventory](data/inventory.tsv) records the final callback,
service, SDK operation and response type for the pinned command paths.
A generated callback can still require custom handling. A direct mapping
identifies the primary SDK method and does not establish runtime support.
The initial audit found 7,983 direct mappings, 225 callbacks with multiple
clients, one client registered lazily, and 1,188 custom callbacks.

The [custom command queue](data/custom.tsv) groups outstanding callbacks
by the operations they perform. Each row gives the size of its group, its
behavior, the command path and any generated delegates. Rerun the custom
extractor after changing the registry. A test checks the group counts and
ensures every unregistered command appears exactly once.

[Custom routes](data/custom-routes.txt) use direct SDK mappings or delegate to generated commands. The
extractor reads the wrapper's argument names, maps them to the underlying
operation and any follow-up requests, and invokes the public command to
capture a case. It filters Click's process-dependent duplicate-parameter
warnings, which contain local Python installation paths.
