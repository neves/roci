#!/usr/bin/env bash
# Dependency governance checks (advisories, licenses, sources) via a
# pinned cargo-deny. Database retrieval is a separate online step;
# the checks themselves run offline against the locked graph, so a
# missing or unusable database fails instead of reading as clean.
#
# Usage: scripts/dependency-check.sh [advisories|licenses|sources|bans|all|ci]
#        scripts/dependency-check.sh fetch   # only fetch databases
set -euo pipefail
cd "$(dirname "$0")/.."

version="0.22.3"
tools_dir="target/tools/cargo-deny-$version"
bin="$tools_dir/cargo-deny"

install() {
  if [[ -x "$bin" ]] && [[ "$("$bin" --version 2>/dev/null)" == "cargo-deny $version" ]]; then
    return
  fi
  # Prefer an exact-version binary already on PATH (CI installs it).
  if command -v cargo-deny >/dev/null && [[ "$(cargo-deny --version 2>/dev/null)" == "cargo-deny $version" ]]; then
    bin="$(command -v cargo-deny)"
    return
  fi
  local os arch target sha
  os="$(uname -s)"; arch="$(uname -m)"
  case "$os/$arch" in
    Linux/x86_64)
      target="x86_64-unknown-linux-musl"
      sha="f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c" ;;
    *)
      echo "no pinned cargo-deny $version binary for $os/$arch;" >&2
      echo "install it with: cargo install cargo-deny --version $version --locked" >&2
      exit 1 ;;
  esac
  local tarball="cargo-deny-$version-$target.tar.gz"
  mkdir -p "$tools_dir"
  curl -fsSL -o "$tools_dir/$tarball" \
    "https://github.com/EmbarkStudios/cargo-deny/releases/download/$version/$tarball"
  echo "$sha  $tools_dir/$tarball" | sha256sum -c - >/dev/null
  tar --no-same-owner -xzf "$tools_dir/$tarball" -C "$tools_dir" \
    --strip-components=1 "cargo-deny-$version-$target/cargo-deny"
  rm -f "$tools_dir/$tarball"
  [[ "$("$bin" --version)" == "cargo-deny $version" ]] || {
    echo "installed cargo-deny does not report version $version" >&2; exit 1; }
}

install
echo "cargo-deny $version"

what="${1:-all}"
if [[ "$what" == "fetch" ]]; then
  "$bin" fetch db
  exit 0
fi

# Online preparation, kept apart from the offline check: fetch the
# advisory database and record its revision for the report.
"$bin" fetch db
db_dir="$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/advisory-dbs/advisory-db-* 2>/dev/null | head -1 || true)"
if [[ -n "$db_dir" ]] && git -C "$db_dir" rev-parse HEAD >/dev/null 2>&1; then
  echo "advisory database revision: $(git -C "$db_dir" rev-parse HEAD)"
fi

if [[ "$what" == "ci" ]]; then
  # Each category is labelled and reported independently; a failure in
  # one never hides or is hidden by the others, and the aggregate
  # status is preserved across summary generation.
  status=0
  for category in advisories licenses sources bans; do
    echo "::group::dependency check: $category"
    if "$bin" --offline --locked check "$category"; then
      result="ok"
    else
      result="FAILED"; status=1
    fi
    echo "::endgroup::"
    echo "dependency check $category: $result"
    if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
      echo "- dependency check \`$category\`: $result" >> "$GITHUB_STEP_SUMMARY"
    fi
  done
  exit "$status"
fi

"$bin" --offline --locked check "$what"
