# Command crate migration

[Scope and verification](spec.md)

Start with 01 and 02. A ready-for-agent ticket can be claimed once its blockers are resolved. Work in number order among eligible tickets. Record results under Answer in each ticket and link the answer here on completion.

Ticket 11 gates the four independent command groups. Ticket 16 joins all four.

## Baseline and design

| Ticket | Blocked by |
| --- | --- |
| [01 — Benchmark compilation performance](issues/01-baseline.md) | None | — [Answer](issues/01-baseline.md#answer)
| [02 — Document crate boundaries](issues/02-boundaries.md) | None | — [Answer](issues/02-boundaries.md#answer)

## Shared CLI engine

| Ticket | Blocked by |
| --- | --- |
| [03 — Extract command resolution and argument parsing](issues/03-resolution.md) | 02 | — [Answer](issues/03-resolution.md#answer)
| [04 — Extract output and error handling](issues/04-output.md) | 02 | — [Answer](issues/04-output.md#answer)
| [05 — Extract operation resolution](issues/05-operations.md) | 03 | — [Answer](issues/05-operations.md#answer)
| [06 — Extract request execution](issues/06-execution.md) | 04, 05 | — [Answer](issues/06-execution.md#answer)
| [07 — Introduce command group dispatch](issues/07-dispatch.md) | 06 | — [Answer](issues/07-dispatch.md#answer)

## Object Storage pilot

| Ticket | Blocked by |
| --- | --- |
| [08 — Extract Object Storage operations](issues/08-object-operations.md) | 07 | — [Answer](issues/08-object-operations.md#answer)
| [09 — Extract uploads and multipart transfers](issues/09-uploads.md) | 08 | — [Answer](issues/09-uploads.md#answer)
| [10 — Extract bulk operations and sync](issues/10-bulk.md) | 09 | — [Answer](issues/10-bulk.md#answer)
| [11 — Measure compilation isolation](issues/11-isolation.md) | 01, 10 | — [Answer](issues/11-isolation.md#answer)

## Expansion and verification

| Ticket | Blocked by |
| --- | --- |
| [12 — Extract Compute commands](issues/12-compute.md) | 11 | — [Answer](issues/12-compute.md#answer)
| [13 — Extract Database commands](issues/13-database.md) | 11 | — [Answer](issues/13-database.md#answer)
| [14 — Extract Setup commands](issues/14-setup.md) | 11 | — [Answer](issues/14-setup.md#answer)
| [15 — Extract Session commands](issues/15-session.md) | 11 | — [Answer](issues/15-session.md#answer)
| [16 — Verify workspace architecture and parity](issues/16-verify.md) | 12, 13, 14, 15 | — [Answer](issues/16-verify.md#answer)

## Results and limitations

- [Benchmark baseline and final numbers](benchmark-baseline.md):
  isolation is structural (group edit rebuilds only that group plus
  the executable), but release edit-to-executable time did not
  improve (~78–95s ThinLTO relink per edit) and clean builds
  regressed ~4% dev / ~6% release vs the pre-extraction baseline.
  Expansion proceeded for independent group build/test.
- `[profile.fast]` (no ThinLTO, incremental) cuts group edit cycles
  to ~1s and is the development/CI-testing profile; distributed
  release binaries keep ThinLTO until benchmarks justify a change.
- Remaining adapters and their removal conditions are documented in
  [docs/architecture.md](../../docs/architecture.md).
