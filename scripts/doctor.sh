#!/usr/bin/env bash
# Read-only developer environment diagnostics. Installs nothing and
# never inspects OCI credentials. Exit 0 when every required capability
# is present, 1 when a required tool is missing or unusable. Optional
# recommendations (sccache) never affect the exit status.
set -u
cd "$(dirname "$0")/.."
missing=0

ok()   { printf '  ok      %s\n' "$1"; }
bad()  { printf '  MISSING %s\n' "$1"; missing=1; }
warn() { printf '  note    %s\n' "$1"; }

need() { # name, remediation
  if command -v "$1" >/dev/null 2>&1; then
    ok "$1 ($(command -v "$1"))"
  else
    bad "$1 — $2"
  fi
}

echo "Build"
need cargo "install Rust stable (mise install, or rustup)"
need rustc "install Rust stable (mise install, or rustup)"
if command -v rustc >/dev/null 2>&1; then
  ok "rustc version: $(rustc --version 2>/dev/null || echo unknown)"
fi
for component in fmt clippy; do
  if cargo "$component" --version >/dev/null 2>&1; then
    ok "cargo component: cargo $component"
  else
    bad "cargo component: cargo $component — rustup component add $([ "$component" = fmt ] && echo rustfmt || echo clippy)"
  fi
done
if command -v sccache >/dev/null 2>&1; then
  ok "sccache (optional, present)"
else
  warn "sccache not installed (optional; speeds rebuilds across worktrees)"
fi

echo "Reference (pinned OCI CLI, only for capturing new expectations)"
if command -v python3 >/dev/null 2>&1; then
  py=$(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null || echo unknown)
  ref_py=$(python3 scripts/reference_versions.py python 2>/dev/null || echo "")
  if [ -z "$ref_py" ]; then
    bad "reference-versions.json — cannot resolve the pinned Python (python3 scripts/reference_versions.py check)"
  elif [ "$py" = "$ref_py" ]; then
    ok "python3 $py (pinned reference Python)"
  else
    bad "python3 is $py, reference needs $ref_py (reference-versions.json) — mise install, or install Python $ref_py"
  fi
else
  bad "python3 — mise install, or install the Python pinned in reference-versions.json"
fi

echo "Isolated tests (Linux loopback namespace)"
need unshare "install util-linux; required for mise run test/parity/ci"
need ip "install iproute2; required to bring up loopback in the namespace"
need strace "install strace; required by scripts/offline.sh"
if command -v unshare >/dev/null 2>&1 && command -v ip >/dev/null 2>&1; then
  if unshare -Urn bash -ec 'ip link set lo up' >/dev/null 2>&1; then
    ok "user+network namespace creation works"
  else
    bad "namespace creation denied — check unprivileged user namespaces (kernel.unprivileged_userns_clone / apparmor)"
  fi
fi
softhsm=""
for candidate in "${ROCI_TEST_SOFTHSM:-}" \
  /usr/lib/softhsm/libsofthsm2.so \
  /usr/lib/pkcs11/libsofthsm2.so \
  /usr/local/lib/softhsm/libsofthsm2.so \
  target/tools/softhsm/usr/lib/softhsm/libsofthsm2.so; do
  [ -n "$candidate" ] && [ -f "$candidate" ] && { softhsm="$candidate"; break; }
done
if [ -n "${ROCI_TEST_SOFTHSM:-}" ] && [ ! -f "$ROCI_TEST_SOFTHSM" ]; then
  bad "ROCI_TEST_SOFTHSM=$ROCI_TEST_SOFTHSM does not exist — fix the override or unset it"
elif [ -n "$softhsm" ]; then
  ok "SoftHSM library: $softhsm"
else
  bad "SoftHSM library — install softhsm2, run scripts/fetch-softhsm.sh, or set ROCI_TEST_SOFTHSM"
fi

echo "Coverage"
if cargo llvm-cov --version >/dev/null 2>&1; then
  ok "cargo-llvm-cov ($(cargo llvm-cov --version 2>/dev/null | head -1))"
else
  bad "cargo-llvm-cov — cargo install cargo-llvm-cov (CI pins 0.9.4)"
fi
if command -v rustup >/dev/null 2>&1; then
  if rustup component list --installed 2>/dev/null | grep -q llvm-tools; then
    ok "llvm-tools component"
  else
    bad "llvm-tools component — rustup component add llvm-tools-preview"
  fi
fi

if [ "$missing" -eq 0 ]; then
  echo "All required capabilities present: build, reference, isolated tests, coverage."
else
  echo "Some required capabilities are missing (see MISSING lines above)."
fi
exit "$missing"
