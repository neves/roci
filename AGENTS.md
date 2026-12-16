# Roci

Roci is a standalone Rust CLI compatible with Oracle OCI CLI 3.98.0 on Python 3.12. For compatibility changes, use the pinned reference and recorded cases. Preserve exit status, stdout, stderr, signed requests, and ordering of validation and side effects. Run parity with loopback fixtures and temporary credentials. See [compatibility and known differences](docs/compatibility.md).

## Find the code by command

- **Generated OCI commands**. Look up the exact command in `data/inventory.tsv` and `data/generated.tsv`. For changes to generated operation records, start with `scripts/generate.py` and `scripts/publish_cases.py`. The latter writes both the operation and its parity fixture.
- **Custom OCI commands**. Start with `data/custom-routes.txt`, `data/operations.json`, and dispatch in `src/main.rs`. Use `crates/compute/src/volume_attachment_list.rs` as an example of keeping command-specific behavior in its group crate. Reuse the shared request execution path in `crates/cli-engine/src/client.rs`.
- **Global flags and defaults**. Start with `crates/cli-engine/src/parser.rs`, `crates/cli-engine/src/parameters.rs`, and `crates/cli-engine/src/rc.rs`. Look for engine keys in `tests/cases/manifest.json`.
- **Object Storage transfers**. Start in `crates/object-storage/src/transfer/` (bulk/sync in `transfer/bulk*`) and run the relevant cases in `tests/object_transfer.rs` or `tests/object_bulk_coverage.rs`.
- **Profile and key setup**. Start with `crates/setup/src/lib.rs` and `crates/setup/src/`. Use `tests/setup.rs` or `tests/setup_bootstrap.rs` for verification.

To inspect one command's inventory and generated operation, select its exact first column.

```sh
awk -F '\t' -v cmd='iam availability-domain list' '$1 == cmd' data/inventory.tsv data/generated.tsv
```

## Verify a change

Replay the manifest or generated cases for an exact command path or manifest key. Use `scripts/offline.sh` inside a loopback-only Linux network namespace as shown below.

```sh
mise run parity-command 'compute volume-attachment list'
# or without mise:
unshare -Urn bash -ec 'ip link set lo up; scripts/offline.sh env ROCI_PARITY_COMMAND="$1" cargo test --locked --profile fast --test parity replay_command -- --ignored --exact --nocapture' _ 'compute volume-attachment list'
```

For command-data or shared execution changes, run the full `manifest_status` replay. The [README development section](README.md#development) lists the full parity and CI commands. See `tests/parity/manifest.rs` for case selection and coverage reporting, and `tests/support/parity.rs` for replay comparisons.

## Agent skills

- Track issues and specs in local Markdown under `.scratch/`. See [Issue tracker](docs/agents/issue-tracker.md).
- Use the default [triage labels](docs/agents/triage-labels.md).
- Use the single-context [domain layout](docs/agents/domain.md).
