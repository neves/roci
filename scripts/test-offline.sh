#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
fake=$(mktemp -d)
trap 'rm -rf "$fake"' EXIT
mkdir "$fake/.oci"
touch "$fake/.oci/config"
HOME=$fake OCI_CLI_PROFILE=test BOCI_FALLBACK=oci scripts/offline.sh bash -c '
  test "$HOME" != "$1" && test -z "${OCI_CLI_PROFILE+x}" && test -z "${BOCI_FALLBACK+x}"
' _ "$fake"
if HOME=$fake scripts/offline.sh test -f "$fake/.oci/config" 2>"$fake/error"; then
  echo "Expected original config access to be rejected" >&2
  exit 1
fi
grep -q 'Attempted access' "$fake/error"
