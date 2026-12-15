"""Render an AUR PKGBUILD and its matching .SRCINFO."""
import argparse
from pathlib import Path

from release_metadata import Release


def render(release, output):
    package = {
        "pkgname": "roci-bin",
        "pkgver": release.version,
        "pkgrel": "1",
        "pkgdesc": "Standalone Rust CLI for Oracle Cloud Infrastructure",
        "url": release.homepage,
        "license": "unknown",
        "provides": "roci",
        "conflicts": "roci",
    }
    pkgbuild = [f"{field}='{value}'" for field, value in package.items()
                if field not in ("license", "provides", "conflicts")]
    for field in ("license", "provides", "conflicts"):
        pkgbuild.append(f"{field}=('{package[field]}')")
    pkgbuild += ["arch=('x86_64' 'aarch64')", "options=('!strip' '!debug')"]

    srcinfo = [f"pkgbase = {package['pkgname']}"]
    for field in ("pkgdesc", "pkgver", "pkgrel", "url"):
        srcinfo.append(f"\t{field} = {package[field]}")
    srcinfo += ["\tarch = x86_64", "\tarch = aarch64"]
    for field in ("license", "provides", "conflicts"):
        srcinfo.append(f"\t{field} = {package[field]}")

    srcinfo += ["\toptions = !strip", "\toptions = !debug"]

    for arch, cpu in (("x86_64", "x64"), ("aarch64", "arm64")):
        archive = f"roci-linux-{cpu}.tar.gz"
        source = f"roci-linux-{cpu}-{release.version}.tar.gz::{release.url(archive)}"
        digest = release.checksum(archive)
        pkgbuild += [f"source_{arch}=('{source}')", f"sha256sums_{arch}=('{digest}')"]
        srcinfo += [f"\tsource_{arch} = {source}", f"\tsha256sums_{arch} = {digest}"]
    pkgbuild += [
        "",
        "package() {",
        '  install -Dm755 "$srcdir/roci" "$pkgdir/usr/bin/roci"',
        '  install -Dm644 "$srcdir/data/NOTICE" "$pkgdir/usr/share/licenses/roci-bin/NOTICE"',
        "}",
    ]
    srcinfo += ["", f"pkgname = {package['pkgname']}"]
    output.mkdir(parents=True, exist_ok=True)
    (output / "PKGBUILD").write_text("\n".join(pkgbuild) + "\n")
    (output / ".SRCINFO").write_text("\n".join(srcinfo) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo")
    parser.add_argument("tag")
    parser.add_argument("checksums", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    render(Release(args.repo, args.tag, args.checksums), args.output)


if __name__ == "__main__":
    main()
