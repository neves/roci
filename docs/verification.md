# Bounded verification with Kani (ticket 96 pilot)

Opt-in bounded verification of one pure calculation: multipart
part planning in `crates/object-storage/src/transfer/plan.rs`.
Kani is not a production dependency, not part of routine CI,
and nothing here runs unless invoked. This document records
what was proved, what timed out, and the measured cost, so the
adopt/narrow/defer decision rests on evidence rather than on a
whole-program proof claim — there is none.

## Target contract

`MultipartPlan::from_mib` / `with_part_size` (and
`next_stdin_part`) were extracted verbatim from
`transfer/multipart.rs` into the dependency-free
`transfer/plan.rs` (only `std`; errors are plain messages that
callers convert with `?`, preserving the exact text) so the
arithmetic can be verified without compiling the
object-storage crate or its I/O dependencies. The public API
is re-exported from `transfer::multipart` unchanged. One
behavior-preserving change was made for provability:
`from_mib` now rejects a zero or unrepresentable MiB request
before sizing instead of after, with the same error message.

| Input | Domain | Rejected when |
| --- | --- | --- |
| effective MiB request (`requested_mib` or `default_mib`) | `u64` | zero, or `> u64::MAX / MIB` (byte size unrepresentable) |
| payload `length` | `u64` | never by itself; the part size is raised |
| byte `part_size` (`with_part_size`) | `u64` | zero, or 10,000 parts cannot cover `length` |
| stdin `completed` | `u64` | `>= 10,000` |

Overflow is a controlled usage error, never a wrapped size:
the raised MiB size is at most
`ceil(u64::MAX / (10,000 * MIB))`, far below `u64::MAX / MIB`,
so its byte size always fits (the Kani harnesses also prove
the multiplication does not overflow). Successful plans guarantee a positive whole-MiB part
size at least the effective request (raised only to respect
the bound), a verbatim byte size for `with_part_size`, and
`count <= 10,000`.

## Harnesses and results

Harnesses live at the end of `plan.rs` under `#[cfg(kani)]`,
so routine builds, tests, clippy and coverage never compile
them. `verification/kani/multipart_plan.rs` includes the
production file verbatim (`#[path = ...]`) — no copy of the
calculation exists outside production — and
`scripts/kani-multipart.sh` runs the standalone
`kani-driver` on it with the bundled Kissat SAT solver.
Inputs are fully symbolic `u64` with no `kani::assume`
narrowing; `kani::cover!` proves each shape below is
reachable, and the script fails if any cover is unsatisfied
(Kani itself exits 0 in that case).

Measured 2026-12-17 on this host, Kani 0.68.0 (CBMC 6.11.0,
Kissat from the bundle, pinned nightly-2026-08-21,
rustc 1.100.0-nightly):

| Harness | Proved for all `u64` inputs | Covers | Time |
| --- | --- | --- | --- |
| `from_mib_rejection` | zero/unrepresentable request ⇒ controlled error | 2/2 (zero, overflow) | 1.4 s |
| `from_mib_success` | success ⇒ positive whole-MiB size ≥ request, `count <= 10,000`, length preserved | 4/4 (ok, raised, at-limit, zero-length) | 2.7 s |
| `with_part_size_contract` | zero size ⇒ error; success ⇒ verbatim size, `count <= 10,000` | 5/5 (ok, zero, over-limit, at-limit, zero-length) | 2.1 s |
| `next_stdin_part_contract` | success ⇔ `completed < 10,000`, issuing `completed + 1` | 2/2 (10,000th part, refusal) | 1.4 s |

All four harnesses together: **13.6 s, 376 checks, 0 failed,
13/13 cover properties satisfied.**

## What is not proved (inconclusive, not failed)

The following are true and property-tested
(`crates/object-storage/tests/property_multipart.rs`, ticket
94), but the SAT solver did not finish them at full `u64`
width, so they are **unverified by Kani**:

- exact-ceiling identity of `count`
  (`(count-1) * part_size < length <= count * part_size`);
- minimality of the raised MiB size;
- completeness (every valid MiB request succeeds; every
  over-limit byte size is rejected);
- `range()` offset/coverage invariants.

Each timed out after 110–240 s with Kissat (default CaDiCaL
was slower per check, ~13 s vs ~2 s on satisfiable checks).
The common factor is reasoning about the output of a 64-bit
symbolic divider/multiplier. SMT solvers were tried and
rejected as inconclusive: Bitwuzla 0.11.1 and 0.8.2 reported
counterexamples to mathematically true `div_ceil` /
`checked_mul` assertions whose concrete-playback values do
not reproduce in Rust (a CBMC SMT-backend translation
problem), Z3 4.13.4 timed out at 300 s, and cvc5 1.5.0 did
not finish in 110 s. No SMT result is relied on.

Harnesses are therefore split by assertion group: the
combined harness times out, the split ones above each finish
in seconds. That split, and keeping assertions to
postconditions that do not require divider-output reasoning,
is the main authoring constraint.

## Defect experiments

In a disposable copy of the entry point and `plan.rs`:

1. **Off-by-one bound** (`count > MAX_PARTS + 1`):
   `with_part_size_contract` failed in 3.5 s with the
   counterexample `length = 10_001`, `part_size = 1`
   (concrete playback). The original calculation rejects that
   exact input; it is pinned as the ordinary Rust test
   `kani_counterexample_is_rejected_by_the_original_plan` in
   `crates/object-storage/tests/property_multipart.rs`.
2. **Raise removed** (`let mib = requested;`): all assertions
   still held, but the raised-plan cover became unreachable
   (3/4 covers) — which is why the runner script treats an
   unsatisfied cover as failure.

## Setup and runtime cost

```sh
bash scripts/kani-multipart.sh --setup   # once
bash scripts/kani-multipart.sh           # ~14 s
bash scripts/kani-multipart.sh --harness from_mib_success
```

`--setup` downloads the pinned Kani 0.68.0 Linux/x86_64
bundle (140 MB, SHA-256 verified) into `target/tools/kani`
(gitignored, ~485 MB extracted) and installs the bundle's
pinned nightly toolchain with the `rustc-dev` component
(`kani-compiler` links its `librustc_driver`; the script sets
`LD_LIBRARY_PATH` and puts the bundle's `goto-cc`/`cbmc` on
`PATH`). First setup measured here: ~27 s download, ~6 s
extract, 2 m 7 s toolchain install. `KANI_HOME` can point at
an existing bundle instead. No `cargo-kani` and no whole-crate
compilation are involved; that route would pull every
object-storage dependency (TLS, crypto, …) into the verifier
and was not attempted.

## Recommendation: narrow adoption, opt-in only

Adopt Kani narrowly for pure, dependency-free arithmetic
modules shaped like `plan.rs`, run opt-in via the script —
not in routine CI, and not via whole-crate `cargo kani`.
The pilot proved the ticket's core postconditions (positive
representable size, part-count bound, controlled rejection)
for **all** `u64` inputs in ~14 s, which property tests only
sample, and it caught both controlled defects. The costs are
a 140 MB bundle plus a pinned nightly (~2.5 min first setup),
solver timeouts on divider-output identities, and an
unreliable SMT backend, so expansion should be one pure
module at a time, with each harness measured and its
unproved remainder documented as above. Revisit CI inclusion
only if a future Kani/CBMC release proves the
exact-ceiling/completeness group within a CI-acceptable
budget.
