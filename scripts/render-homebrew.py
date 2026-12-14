"""Render the tap formula from a GitHub Release's checksum manifest."""

import re
import sys
from pathlib import Path


def main():
    repo, tag, checksum_file = sys.argv[1:]
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo, re.ASCII):
        raise SystemExit(f"Invalid GitHub repository: {repo}")
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise SystemExit(f"Invalid release tag: {tag}")

    checksums = {}
    for line in Path(checksum_file).read_text().splitlines():
        checksum, filename = line.split()
        if filename in checksums or not re.fullmatch(r"[a-f0-9]{64}", checksum):
            raise SystemExit(f"Invalid SHA256SUMS entry for {filename}")
        checksums[filename] = checksum

    homepage = f"https://github.com/{repo}"
    print(f'''class Roci < Formula
  desc "Standalone Rust CLI for Oracle Cloud Infrastructure"
  homepage "{homepage}"
  version "{tag[1:]}"
''')
    for system, platform in (("macos", "darwin"), ("linux", "linux")):
        print(f"  on_{system} do")
        for machine, arch in (("arm", "arm64"), ("intel", "x64")):
            asset = f"roci-{platform}-{arch}.tar.gz"
            if asset not in checksums:
                raise SystemExit(f"Missing checksum for {asset}")
            print(f'''    on_{machine} do
      url "{homepage}/releases/download/{tag}/{asset}"
      sha256 "{checksums[asset]}"
    end''')
        print("  end\n")

    print('''  def install
    bin.install "roci"
    pkgshare.install "data/NOTICE"
  end

  test do
    assert_equal version.to_s, shell_output("#{bin}/roci --version").strip
  end
end''')


if __name__ == "__main__":
    main()
