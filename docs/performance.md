# Performance measurements

`scripts/performance.py` measures an existing executable with fresh
processes and prints one JSON document per benchmark: raw samples, median,
p95, spread, and the context needed to reproduce the result (binary size
and digest, profile, revision, host, cache state). Every sample's exit
status and output are validated before its timing is accepted, so a
failing or wrong-output run aborts instead of looking fast.

Build once, then measure. Compilation, help rendering and network work are
excluded from the startup metric.

```sh
cargo build --locked --release
python3 scripts/performance.py startup \
  --binary target/release/roci --profile release \
  --revision "$(git rev-parse --short HEAD)" --samples 50 --warmups 5
```

## Startup baseline

Fresh-process `--version` latency, isolated home, warm OS page cache
(executable just built; no cold-cache claim), 5 warm-ups, 50 samples,
10 s per-sample timeout. Host: Linux x86_64 VM, 4 visible CPUs (~1.5
shared), rustc 1.100.1, release profile (ThinLTO), revision `5f68292`,
executable 19,645,624 bytes.

| Run | Median | Min | p95 | Max | Spread |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 7.12 ms | 5.78 ms | 8.27 ms | 8.66 ms | 2.88 ms |
| 2 | 5.77 ms | 5.52 ms | 6.78 ms | 6.89 ms | 1.37 ms |

Run-to-run median variation on this shared-CPU host is ~1.3 ms (~20%), so
treat single-run medians as approximate and compare repeated runs on the
same machine before calling a change a regression.
