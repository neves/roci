#!/usr/bin/env bash
# Fetch a pinned SoftHSM build for the PKCS#11 tests on machines where
# apt cannot install softhsm2. Downloads the Ubuntu packages from the
# Launchpad primary archive, verifies their SHA-256, and extracts them
# under target/tools/softhsm (gitignored). Linux/amd64 only; CI and
# other platforms should install softhsm2 from their package manager.
#
# Usage: bash scripts/fetch-softhsm.sh
# Then:  export ROCI_TEST_SOFTHSM="$PWD/target/tools/softhsm/usr/lib/softhsm/libsofthsm2.so"
set -euo pipefail
cd "$(dirname "$0")/.."

version=2.6.1-2.2ubuntu3
dest=target/tools/softhsm
module=$dest/usr/lib/softhsm/libsofthsm2.so

if [ -f "$module" ]; then
  echo "SoftHSM already extracted: $module"
else
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  cd "$work"
  for package in libsofthsm2 softhsm2 softhsm2-common; do
    curl -fsSL -o "$package.deb" \
      "https://launchpad.net/ubuntu/+archive/primary/+files/${package}_${version}_amd64.deb"
  done
  sha256sum -c <<'SUMS'
438467b5602f4b936b7009eaf3a934eedbef6e9565a494a276e87739d89f0650  libsofthsm2.deb
a15bf02be5d087c576d59ec16ea25b4a6302ed757d1c44d4295c79845be2d959  softhsm2.deb
ccea2d087866ba44e3ff186c16f2cb88203546198df7bbfe07afc0595244dffc  softhsm2-common.deb
SUMS
  cd - >/dev/null
  mkdir -p "$dest"
  for package in libsofthsm2 softhsm2 softhsm2-common; do
    dpkg-deb -x "$work/$package.deb" "$dest"
  done
  echo "SoftHSM $version extracted: $module"
fi
echo "export ROCI_TEST_SOFTHSM=\"$PWD/$module\""
