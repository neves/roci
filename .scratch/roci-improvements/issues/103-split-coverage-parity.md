# 103: Run coverage and parity alongside Linux checks

**Status:** resolved

**Type:** CI

**Blocked by:** None

## Answer

The Linux build and smoke checks use `scripts/ci.sh --build-only`. The coverage and parity job runs `scripts/ci-coverage.sh` in a separate loopback-only runner and publishes compatibility evidence from the full replay. The `linux-required` job requires both jobs to succeed. Local verification runs both phases through `scripts/ci.sh`.
