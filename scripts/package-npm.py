"""Stage native npm packages and their launcher from verified release archives."""
import argparse
import hashlib
import json
import shutil
import tarfile
from pathlib import Path

from release_metadata import Release


def write_package(directory, release, name, **fields):
    metadata = {
        "name": name,
        "version": release.version,
        "description": "Standalone Rust CLI for Oracle Cloud Infrastructure",
        "repository": {"type": "git", "url": f"git+{release.homepage}.git"},
        "publishConfig": {"access": "public"},
        **fields,
    }
    (directory / "package.json").write_text(json.dumps(metadata, indent=2) + "\n")


def stage_binary(archive, release, directory, binary):
    with archive.open("rb") as stream:
        checksum = hashlib.file_digest(stream, "sha256").hexdigest()
    if checksum != release.checksum(archive.name):
        raise ValueError(f"Checksum mismatch for {archive}")
    with tarfile.open(archive) as tar:
        for member_name, destination in ((binary, binary), ("data/NOTICE", "NOTICE")):
            members = [member for member in tar if member.name == member_name]
            if len(members) != 1 or not members[0].isfile():
                raise ValueError(f"Expected one regular {member_name} in {archive}")
            with tar.extractfile(members[0]) as src, (directory / destination).open("wb") as dst:
                shutil.copyfileobj(src, dst)
    (directory / binary).chmod(0o755)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo")
    parser.add_argument("tag")
    parser.add_argument("dist", type=Path)
    args = parser.parse_args()
    release = Release(args.repo, args.tag, args.dist / "SHA256SUMS")
    output = args.dist / "npm"
    output.mkdir()

    dependencies = {}
    for system, os in (("linux", "linux"), ("darwin", "darwin"), ("windows", "win32")):
        for cpu in (("x64",) if os == "win32" else ("x64", "arm64")):
            for libc in (("glibc", "musl") if os == "linux" else (None,)):
                platform = f"{system}-{cpu}" + ("-musl" if libc == "musl" else "")
                package = f"@neves/roci-{platform}"
                binary = "roci.exe" if os == "win32" else "roci"
                dependencies[package] = release.version
                directory = output / f"roci-{platform}"
                directory.mkdir()
                stage_binary(args.dist / f"roci-{platform}.tar.gz", release, directory, binary)
                write_package(
                    directory, release, package,
                    main=binary, os=[os], cpu=[cpu],
                    **({"libc": [libc]} if libc else {}),
                )

    launcher = output / "roci-cli"
    launcher.mkdir()
    shutil.copy2(Path(__file__).resolve().parents[1] / "npm/roci.cjs", launcher)
    write_package(
        launcher, release, "roci-cli", bin={"roci": "roci.cjs"},
        optionalDependencies=dependencies, engines={"node": ">=18"},
    )


if __name__ == "__main__":
    main()
