#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

tag=${1:?usage: package-release.sh TAG PLATFORM}
platform=${2:?usage: package-release.sh TAG PLATFORM}
if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a release tag like v0.0.1, got $tag" >&2
    exit 1
fi
host=$(rustc -vV | sed -n 's/^host: //p')
case "$host/$platform" in
    x86_64-unknown-linux-gnu/linux-x64|aarch64-unknown-linux-gnu/linux-arm64|\
    x86_64-apple-darwin/darwin-x64|aarch64-apple-darwin/darwin-arm64) binary=roci ;;
    x86_64-pc-windows-msvc/windows-x64) binary=roci.exe ;;
    *) echo "Cannot package $platform on Rust host $host" >&2; exit 1 ;;
esac

cargo build --locked --release
version=$(target/release/"$binary" --version | tr -d '\r')
if [[ "$tag" != "v$version" ]]; then
    echo "Release tag $tag must match executable version v$version" >&2
    exit 1
fi

mkdir -p dist
tar -czf "dist/roci-$platform.tar.gz" -C target/release "$binary" -C "$PWD" data/NOTICE
