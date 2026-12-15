#!/usr/bin/env bash
set -euo pipefail

native=${1:?usage: test-npm-install.sh PLATFORM VERSION}
version=${2:?usage: test-npm-install.sh PLATFORM VERSION}
prefix=$(mktemp -d)
trap 'rm -rf "$prefix"' EXIT
npm install --prefix "$prefix" --offline --ignore-scripts --no-audit --no-fund \
    "$PWD/dist/tarballs/neves-roci-$native-$version.tgz" \
    "$PWD/dist/tarballs/roci-cli-$version.tgz"
actual=$("$prefix/node_modules/.bin/roci" --version | tr -d '\r')
test "$actual" = "$version"
