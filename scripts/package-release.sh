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
target=()
build_dir=target/release
case "$host/$platform" in
    x86_64-unknown-linux-gnu/linux-x64|aarch64-unknown-linux-gnu/linux-arm64|\
    x86_64-apple-darwin/darwin-x64|aarch64-apple-darwin/darwin-arm64) binary=roci ;;
    x86_64-unknown-linux-gnu/linux-x64-musl|aarch64-unknown-linux-gnu/linux-arm64-musl)
        binary=roci
        triple=${host%-gnu}-musl
        target=(--target "$triple")
        build_dir=target/$triple/release
        # Compile native dependencies against musl. Rust supplies the static linker inputs.
        compiler="CC_${triple//-/_}"
        export "$compiler=${!compiler:-musl-gcc}"
        ;;
    x86_64-pc-windows-msvc/windows-x64) binary=roci.exe ;;
    *) echo "Cannot package $platform on Rust host $host" >&2; exit 1 ;;
esac

cargo build --locked --release "${target[@]}"
version=$("$build_dir/$binary" --version | tr -d '\r')
if [[ "$tag" != "v$version" ]]; then
    echo "Release tag $tag must match executable version v$version" >&2
    exit 1
fi

mkdir -p dist
# Deterministic packaging (ticket 71): normalized order, ownership,
# modes and timestamps; see scripts/package_archive.py.
python3 scripts/package_archive.py \
    --output "dist/roci-$platform.tar.gz" \
    --binary "$build_dir/$binary" \
    --member "$binary" \
    --notice data/NOTICE \
    --tag "$tag"

case "$platform" in
    linux-x64) triple=x86_64-unknown-linux-gnu ;;
    linux-arm64) triple=aarch64-unknown-linux-gnu ;;
    linux-x64-musl) triple=x86_64-unknown-linux-musl ;;
    linux-arm64-musl) triple=aarch64-unknown-linux-musl ;;
    darwin-x64) triple=x86_64-apple-darwin ;;
    darwin-arm64) triple=aarch64-apple-darwin ;;
    windows-x64) triple=x86_64-pc-windows-msvc ;;
esac
python3 scripts/generate-sbom.py --target "$triple" \
    --artifact "dist/roci-$platform.tar.gz" \
    --output "dist/roci-$platform.sbom.json"
