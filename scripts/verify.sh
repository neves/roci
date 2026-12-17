#!/usr/bin/env bash
# Direct alternative to `mise run verify` for contributors without
# mise. Network preparation stays separate (mise run fetch,
# scripts/dependency-check.sh fetch); this runs the unified plan in
# scripts/verify.py, which composes existing entry points and runs
# the full suite once via scripts/ci.sh in a loopback-only namespace.
set -euo pipefail
cd "$(dirname "$0")/.."
exec python3 scripts/verify.py "$@"
