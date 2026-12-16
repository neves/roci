#!/bin/sh
# Smoke-test a musl release archive inside Alpine (ticket 67).
# Usage: alpine-smoke.sh ARCHIVE PLATFORM EXPECTED_VERSION
# Runs natively in the container for the runner architecture; the
# caller records whether that is native or emulated. Beyond version
# output this verifies embedded command data (nested help options),
# a validation failure exit status, a deterministic offline command,
# archive contents, and that no unexpected runtime libraries are
# needed. Exits nonzero on the first failed check.
set -eu

archive=$1
platform=$2
expected_version=$3

case "$platform" in
    linux-x64-musl) expected_arch=x86_64 ;;
    linux-arm64-musl) expected_arch=aarch64 ;;
    *) echo "not a musl platform: $platform" >&2; exit 1 ;;
esac

actual_arch=$(uname -m)
echo "runner architecture: $actual_arch (expected $expected_arch)"
echo "libc: $(ldd --version 2>&1 | head -n 1 || echo unknown)"
if [ "$actual_arch" != "$expected_arch" ]; then
    echo "mismatched target selection: $platform on $actual_arch" >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/installed product"
tar -xzf "$archive" -C "$work/installed product"
cd "$work/installed product"

test -x ./roci || { echo "roci is not executable" >&2; exit 1; }
test -s data/NOTICE || { echo "data/NOTICE missing or empty" >&2; exit 1; }

# No unexpected runtime dependencies: a static binary or musl libc only.
if ldd ./roci > "$work/ldd.txt" 2>&1; then
    cat "$work/ldd.txt"
    if grep '=>' "$work/ldd.txt" | grep -v 'libc.musl' | grep -q .; then
        echo "unexpected runtime dependencies" >&2
        exit 1
    fi
else
    cat "$work/ldd.txt"
    echo "static executable (no dynamic dependencies)"
fi

version=$(./roci --version | tr -d '\r')
echo "version: $version"
test "$version" = "$expected_version" || {
    echo "expected version $expected_version" >&2; exit 1; }

# Embedded command data: nested help lists service options offline.
./roci iam availability-domain list --help > "$work/help.txt"
for option in --compartment-id --all --from-json; do
    grep -q -- "$option" "$work/help.txt" || {
        echo "nested help missing $option" >&2; exit 1; }
done

# Validation failure: unknown option exits nonzero with a diagnostic,
# without any network access.
if ./roci iam region list --no-such-option > "$work/invalid.txt" 2>&1; then
    echo "validation failure unexpectedly exited 0" >&2
    exit 1
fi
test -s "$work/invalid.txt" || {
    echo "validation failure produced no diagnostic" >&2; exit 1; }

# Deterministic offline command: help output is stable across runs.
./roci iam region list --help > "$work/help-a.txt"
./roci iam region list --help > "$work/help-b.txt"
cmp "$work/help-a.txt" "$work/help-b.txt"

echo "alpine smoke passed for $platform on $actual_arch"
