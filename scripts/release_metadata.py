"""Read and validate the metadata shared by release package generators."""
import re


class Release:
    def __init__(self, repo, tag, checksum_file):
        if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo, re.ASCII):
            raise ValueError(f"Invalid GitHub repository: {repo}")
        if not re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", tag, re.ASCII):
            raise ValueError(f"Invalid release tag: {tag}")

        self.homepage = f"https://github.com/{repo}"
        self.tag = tag
        self.version = tag[1:]
        self.checksums = {}
        for line in checksum_file.read_text().splitlines():
            checksum, filename = line.split()
            if filename in self.checksums or not re.fullmatch(r"[a-f0-9]{64}", checksum):
                raise ValueError(f"Invalid SHA256SUMS entry for {filename}")
            self.checksums[filename] = checksum

    def url(self, archive):
        return f"{self.homepage}/releases/download/{self.tag}/{archive}"

    def checksum(self, archive):
        if archive not in self.checksums:
            raise ValueError(f"Missing checksum for {archive}")
        return self.checksums[archive]
