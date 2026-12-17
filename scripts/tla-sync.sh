#!/usr/bin/env bash
# Opt-in TLA+ model check of Object Storage sync deletion safety
# (ticket 97, docs/verification.md). Not part of routine CI and not
# a production dependency: nothing here runs unless invoked, and a
# model check does not certify the Rust implementation.
#
# Usage:
#   bash scripts/tla-sync.sh [--setup]          # all configurations
#   bash scripts/tla-sync.sh --trace            # successful sync trace
#   bash scripts/tla-sync.sh --counterexample   # defect experiment
#
# --setup downloads the pinned Temurin JRE and tla2tools.jar
# (SHA-256 verified) into target/tools/tla (gitignored). Without
# --setup the script reuses $TLA_TOOLS_HOME, or target/tools/tla
# when a previous --setup put it there. --trace checks the
# failure-free configuration against the negated NoDeletionYet
# invariant so TLC prints a reachable successful deletion trace;
# --counterexample removes the failed-transfers precondition from
# a temporary copy of the model and expects TLC to refute
# NoDeletionAfterFailure. Both exit 0 only when TLC produces the
# expected trace. Linux/x86_64 only, matching the pinned JRE.
set -euo pipefail
cd "$(dirname "$0")/.."

jre_version=21.0.13.1+2
jre_bundle="OpenJDK21U-jre_x64_linux_hotspot_21.0.13.1_2.tar.gz"
jre_sha256=18f44fab9065217f3ba61d0eef8a7b5f3c3713aa7293001b0d4ac10ede3850f0
tla_version=1.8.0
tla_sha256=b6cd3c359d6b9f5ee8af6699fb8e0e87606cbbff644954fbe79fd8f4b68da6f7
dest="target/tools/tla"
tools_home="${TLA_TOOLS_HOME:-$PWD/$dest}"
jar="$tools_home/tla2tools.jar"

java_bin() {
  local candidate
  for candidate in "$tools_home"/*/bin/java; do
    if [[ -x "$candidate" ]]; then
      echo "$candidate"
      return
    fi
  done
}

if [[ "${1:-}" == "--setup" ]]; then
  shift
  mkdir -p "$dest"
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  if [[ -n "$(java_bin)" ]]; then
    echo "Temurin JRE $jre_version already extracted: $tools_home"
  else
    curl -fsSL -o "$work/$jre_bundle" \
      "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-${jre_version/+/%2B}/$jre_bundle"
    echo "$jre_sha256  $work/$jre_bundle" | sha256sum -c -
    tar --no-same-owner -xzf "$work/$jre_bundle" -C "$dest"
    echo "Temurin JRE $jre_version extracted: $tools_home"
  fi
  if [[ -f "$jar" ]] && echo "$tla_sha256  $jar" | sha256sum -c - >/dev/null; then
    echo "tla2tools $tla_version already present: $jar"
  else
    curl -fsSL -o "$work/tla2tools.jar" \
      "https://github.com/tlaplus/tlaplus/releases/download/v$tla_version/tla2tools.jar"
    echo "$tla_sha256  $work/tla2tools.jar" | sha256sum -c -
    cp "$work/tla2tools.jar" "$jar"
    echo "tla2tools $tla_version installed: $jar"
  fi
fi

java=$(java_bin)
if [[ -z "$java" || ! -f "$jar" ]]; then
  echo "TLA+ tools not found under $tools_home; run: bash scripts/tla-sync.sh --setup" >&2
  exit 1
fi
"$java" -version 2>&1 | head -1

# Run TLC on a scratch copy of the model so its state and trace
# files stay out of the repository. $1 = config name, $2 = model
# directory, $3 = config file; prints TLC output and returns its
# exit status.
run_tlc() {
  local name=$1 model_dir=$2 config=$3
  mkdir -p "target/tla/$name/model"
  cp "$model_dir/Sync.tla" "target/tla/$name/model/Sync.tla"
  set +e
  output=$("$java" -XX:+UseParallelGC -jar "$jar" -metadir "$PWD/target/tla/$name" \
    -config "$config" "target/tla/$name/model/Sync.tla" 2>&1)
  status=$?
  set -e
  printf '%s\n' "$output"
  return $status
}

case "${1:-}" in
  "")
    for config in Sync SyncDry SyncNoDelete SyncLarge SyncSuccess; do
      echo "=== $config ==="
      run_tlc "$config" verification/tla "verification/tla/$config.cfg"
    done
    ;;
  --trace)
    # Negate the witness invariant in a temporary config: TLC must
    # refute it with a trace ending in a successful deletion.
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cp verification/tla/SyncSuccess.cfg "$work/SyncSuccess.cfg"
    echo "INVARIANT NoDeletionYet" >>"$work/SyncSuccess.cfg"
    if run_tlc trace verification/tla "$work/SyncSuccess.cfg"; then
      echo "No successful deletion trace found (model would be vacuous)" >&2
      exit 1
    fi
    grep -q "Invariant NoDeletionYet is violated" <<<"$output"
    echo "Successful deletion trace found as expected"
    ;;
  --counterexample)
    # Defect experiment: drop the failed-transfers precondition from
    # GateHolds in a temporary copy. TLC must refute
    # NoDeletionAfterFailure with a late-failure trace.
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    grep -vF 'removed by the --counterexample' verification/tla/Sync.tla >"$work/Sync.tla"
    if cmp -s verification/tla/Sync.tla "$work/Sync.tla"; then
      echo "Precondition line not found; model changed?" >&2
      exit 1
    fi
    if run_tlc counterexample "$work" verification/tla/Sync.cfg; then
      echo "Broken model passed; counterexample experiment failed" >&2
      exit 1
    fi
    grep -q "Invariant NoDeletionAfterFailure is violated" <<<"$output"
    echo "Counterexample found as expected"
    ;;
  *)
    echo "Usage: bash scripts/tla-sync.sh [--setup|--trace|--counterexample]" >&2
    exit 2
    ;;
esac
