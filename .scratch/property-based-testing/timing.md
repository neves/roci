# Property testing — workspace runtime

On 2026-12-20, the full offline workspace suite took **214.649 s** with a warm build cache at `a398bdc` (714 passed, 2 ignored, zero failures). The initial run took 286.595 s including compilation and is excluded from the baseline.

The five existing property test binaries took **5.78 s** in total (parser 5.57 s, retry 0.02 s, multipart 0.15 s, pagination 0.02 s, sync 0.02 s). This subtotal adds the rounded durations reported by the Rust test harness. It excludes process startup and is already part of the workspace time.

## Measurement method

- On the same machine (Linux, four available CPUs, Rust 1.100.1, default test profile, no explicit SoftHSM override), warm the build cache before measuring. The baseline used a full run. For tickets, run the focused suite twice and prebuild all workspace tests with `cargo test --locked --workspace --no-run` under the same offline wrapper.
- In Bash, run `TIMEFORMAT='%3R'` followed by `time mise run test`. Record elapsed seconds for one successful run, including the offline loopback wrapper, Cargo startup, workspace tests and doc tests. Keep the same test selection and avoid concurrent builds. Record any environment changes.
- Record the new suite’s own harness time separately, using a focused run if it shares a binary. When a ticket lands, fill its row in completion order with the date, measured revision or base plus ticket, and total. Subtract the preceding completed total for the incremental change and the baseline for the cumulative change. Keep signed differences, including decreases. Small differences can come from system load. Repeat noisy measurements and note the range.
- Revisions identify the parent commit plus the ticket changes under test. Pending rows have no measured increment.

| Ticket | Date | Revision | Total (s) | Change (s) | Since baseline (s) | New suite (s) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Baseline | 2026-12-20 | `a398bdc` | 214.649 | — | 0.000 | — |
| [01 · credential redaction](issues/01-credential-redaction.md) | 2026-12-20 | `af9ee4d` + 01 | 216.027 | +1.378 | +1.378 | 0.06 |
| [02 · JSON request serialization](issues/02-json-serialization.md) | 2026-12-20 | `4e3d839` + 02 | 218.021 | +1.994 | +3.372 | 0.07 |
| [03 · datetime normalization](issues/03-datetime.md) | 2026-12-20 | `c9ae8f4` + 03 | 219.897 | +1.876 | +5.248 | 0.03 |
| [04 · CLI configuration precedence](issues/04-configuration-precedence.md) | 2026-12-20 | `26736bf` + 04 | 215.913 | -3.984 | +1.264 | 2.67 |
| [05 · Object Storage download integrity](issues/05-download-integrity.md) | 2026-12-20 | `db4b874` + 05 | 215.399 | -0.514 | +0.750 | 0.55 |
| [06 · parameter validation and conversion](issues/06-parameter-validation.md) | 2026-12-20 | `7e0c434` + 06 | 214.649 | -0.750 | +0.000 | 2.00 |
| [07 · endpoint and region resolution](issues/07-endpoint-resolution.md) | 2026-12-20 | `674eb32` + 07 | 213.692 | -0.957 | -0.957 | 0.06 |
| [08 · Unicode table rendering](issues/08-unicode-tables.md) | Pending | — | — | — | — | — |
