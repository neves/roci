#!/usr/bin/env python3
"""Detect a newer stable upstream OCI CLI release, read-only.

Compares the accepted ``oci-cli`` pin in ``reference-versions.json``
(resolved through ``scripts/reference_versions.py``) with release
metadata from the authoritative package source, the PyPI JSON API.
Nothing is installed, no candidate code is executed, and no pin,
fixture or other file is modified; a newer release is only reported,
never accepted automatically.

Result statuses (``--json`` emits one stable, deterministic JSON
object with ``schema_version`` 1; the default output is a short human
explanation of the same result):

- ``unchanged``    no newer supported stable release exists
- ``newer``        a newer stable release supports the pinned Python
- ``prerelease``   the newest newer release is only a prerelease
- ``withdrawn``    the newest newer release is yanked/withdrawn (or
                   the accepted pin itself was withdrawn and nothing
                   newer exists)
- ``incompatible`` the newest newer release excludes the pinned
                   Python via ``requires_python``
- ``unknown``      metadata was malformed, timed out or unavailable;
                   uncertainty is never reported as "no update"

When several newer releases exist, a supported stable release wins
over prerelease/withdrawn/incompatible ones; otherwise the highest
newer version decides the status. Every newer release and its
classification is listed in ``newer_candidates``, and the selected
candidate carries its file identity (filename, SHA-256 digest,
``requires_python``, yanked flag, upload time).

Exit codes, for scheduling:

- 0   unchanged
- 10  newer
- 11  prerelease
- 12  withdrawn
- 13  incompatible
- 2   unknown (also argparse usage errors, which emit no JSON)
- 1   local configuration error (unreadable reference record)

``--metadata-file`` reads recorded PyPI JSON instead of the network,
for deterministic tests and rehearsals. Version ordering implements
the PEP 440 subset PyPI publishes (epoch, release segments,
pre/post/dev releases and local versions) without depending on the
third-party ``packaging`` module. The pinned Python is a major.minor
pin and is evaluated as that ``X.Y.0`` release against
``requires_python`` specifiers.
"""

import argparse
import json
import re
import socket
import sys
import urllib.error
import urllib.request
from functools import total_ordering
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    load_reference_versions,
)

PACKAGE = "oci-cli"
PYPI_URL = "https://pypi.org/pypi/oci-cli/json"
SCHEMA_VERSION = 1
DEFAULT_TIMEOUT = 10.0
MAX_TIMEOUT = 60.0
MAX_METADATA_BYTES = 16 * 1024 * 1024

EXIT_CODES = {
    "unchanged": 0,
    "newer": 10,
    "prerelease": 11,
    "withdrawn": 12,
    "incompatible": 13,
    "unknown": 2,
}


class MetadataError(ValueError):
    """Upstream metadata is malformed or unusable.

    ``kind`` distinguishes malformed data from timeouts and other
    unavailability so ``unknown`` results stay explainable.
    """

    def __init__(self, message, kind="malformed"):
        super().__init__(message)
        self.kind = kind


_VERSION_RE = re.compile(r"""
    ^\s*v?
    (?:(?P<epoch>[0-9]+)!)?
    (?P<release>[0-9]+(?:\.[0-9]+)*)
    (?P<pre>[-_.]?(?P<pre_label>alpha|beta|preview|pre|rc|a|b|c)
            [-_.]?(?P<pre_num>[0-9]+)?)?
    (?P<post>(?:-(?P<post_num1>[0-9]+))
             |(?:[-_.]?(?:post|rev|r)[-_.]?(?P<post_num2>[0-9]+)?))?
    (?P<dev>[-_.]?dev[-_.]?(?P<dev_num>[0-9]+)?)?
    (?:\+(?P<local>[a-z0-9]+(?:[-_.][a-z0-9]+)*))?
    \s*$
    """, re.IGNORECASE | re.VERBOSE)

_PRE_RANK = {"a": 0, "alpha": 0, "b": 1, "beta": 1,
             "c": 2, "rc": 2, "pre": 2, "preview": 2}


@total_ordering
class Version:
    """A PEP 440 version (the subset PyPI publishes), ordered."""

    def __init__(self, text):
        if not isinstance(text, str):
            raise MetadataError(f"version is not a string: {text!r}")
        match = _VERSION_RE.match(text)
        if match is None:
            raise MetadataError(f"unparseable version: {text!r}")
        self.text = text.strip()
        self.epoch = int(match.group("epoch") or 0)
        self.release = tuple(
            int(part) for part in match.group("release").split("."))
        label = match.group("pre_label")
        self.pre = None if label is None else (
            _PRE_RANK[label.lower()], int(match.group("pre_num") or 0))
        post = match.group("post_num1") or match.group("post_num2")
        if match.group("post") is not None:
            self.post = int(post or 0)
        else:
            self.post = None
        self.dev = None if match.group("dev") is None else int(
            match.group("dev_num") or 0)
        local = match.group("local")
        self.local = None if local is None else tuple(
            re.split(r"[-_.]", local.lower()))
        self._key = self._make_key()

    @property
    def is_prerelease(self):
        return self.pre is not None or self.dev is not None

    def _make_key(self):
        release = list(self.release)
        while release and release[-1] == 0:
            release.pop()
        if self.pre is None and self.post is None and \
                self.dev is not None:
            pre_key = (-1,)          # 1.0.dev1 sorts before 1.0a1
        elif self.pre is None:
            pre_key = (1,)           # final sorts after prereleases
        else:
            pre_key = (0, self.pre[0], self.pre[1])
        post_key = (-1,) if self.post is None else (0, self.post)
        dev_key = (1,) if self.dev is None else (0, self.dev)
        if self.local is None:
            local_key = ()
        else:
            # PEP 440: alphanumeric local segments sort before
            # numeric ones; a version without a local segment sorts
            # before the same version with one.
            local_key = tuple(
                (1, int(segment), "") if segment.isdigit()
                else (0, 0, segment)
                for segment in self.local)
        return (self.epoch, tuple(release), pre_key, post_key,
                dev_key, local_key)

    def __eq__(self, other):
        if not isinstance(other, Version):
            return NotImplemented
        return self._key == other._key

    def __lt__(self, other):
        if not isinstance(other, Version):
            return NotImplemented
        return self._key < other._key

    def __hash__(self):
        return hash(self._key)

    def __repr__(self):
        return f"Version({self.text!r})"


_SPECIFIER_RE = re.compile(
    r"^(===|==|!=|<=|>=|<|>|~=)\s*(\S+)$")


def _specifier_allows(specifier, python):
    """Whether one ``requires_python`` specifier allows ``python``."""
    match = _SPECIFIER_RE.match(specifier.strip())
    if match is None:
        raise MetadataError(
            f"unparseable requires_python specifier: {specifier!r}")
    operator, operand = match.groups()
    if operator == "===":
        return python.text.lower() == operand.lower()
    prefix = operand.endswith(".*")
    if prefix:
        if operator not in ("==", "!="):
            raise MetadataError(
                f"requires_python prefix match needs == or !=: "
                f"{specifier!r}")
        operand = operand[:-2]
    bound = Version(operand)
    if prefix:
        width = len(bound.release)
        padded = python.release + (0,) * max(
            0, width - len(python.release))
        matched = padded[:width] == bound.release and \
            python.epoch == bound.epoch
        return matched if operator == "==" else not matched
    if operator == "==":
        return python == bound
    if operator == "!=":
        return python != bound
    if operator == "<":
        # PEP 440: <V excludes prereleases of V itself; the pinned
        # Python is never a prerelease, so a plain comparison holds.
        return python < bound
    if operator == "<=":
        return python <= bound
    if operator == ">":
        return python > bound
    if operator == ">=":
        return python >= bound
    # ~=V is >=V plus == on all but the last release segment.
    if len(bound.release) < 2:
        raise MetadataError(
            f"requires_python ~= needs two release segments: "
            f"{specifier!r}")
    prefix_bound = ".".join(str(part) for part in bound.release[:-1])
    return python >= bound and _specifier_allows(
        f"=={prefix_bound}.*", python)


def python_allows(requires_python, python):
    """Whether a ``requires_python`` string allows ``python``.

    ``None`` or empty means unconstrained. Malformed specifiers raise
    :class:`MetadataError` rather than guessing.
    """
    if requires_python is None or not requires_python.strip():
        return True
    return all(
        _specifier_allows(part, python)
        for part in requires_python.split(",") if part.strip())


def fetch_pypi(url=PYPI_URL, timeout=DEFAULT_TIMEOUT):
    """Fetch metadata bytes from PyPI with a bounded timeout."""
    request = urllib.request.Request(
        url, headers={"User-Agent": "roci-upstream-check",
                      "Accept": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as reply:
            data = reply.read(MAX_METADATA_BYTES + 1)
    except urllib.error.HTTPError as error:
        raise MetadataError(
            f"{url} returned HTTP {error.code}", kind="unavailable"
        ) from error
    except (TimeoutError, socket.timeout) as error:
        raise MetadataError(
            f"fetching {url} timed out after {timeout:g}s",
            kind="timeout") from error
    except urllib.error.URLError as error:
        reason = error.reason
        if isinstance(reason, (TimeoutError, socket.timeout)) or \
                "timed out" in str(reason).lower():
            raise MetadataError(
                f"fetching {url} timed out after {timeout:g}s",
                kind="timeout") from error
        raise MetadataError(
            f"cannot fetch {url}: {reason}", kind="unavailable"
        ) from error
    except OSError as error:
        raise MetadataError(
            f"cannot fetch {url}: {error}", kind="unavailable"
        ) from error
    if len(data) > MAX_METADATA_BYTES:
        raise MetadataError(
            f"metadata from {url} exceeds {MAX_METADATA_BYTES} bytes")
    return data


def _normalize_name(name):
    return re.sub(r"[-_.]+", "-", name).lower()


def _parse_metadata(data):
    """Validate raw metadata; return {version_text: [file, ...]}."""
    if isinstance(data, (bytes, bytearray)):
        try:
            data = data.decode("utf-8")
        except UnicodeDecodeError as error:
            raise MetadataError(
                f"metadata is not UTF-8: {error}") from error
    if isinstance(data, str):
        try:
            data = json.loads(data)
        except json.JSONDecodeError as error:
            raise MetadataError(
                f"metadata is not valid JSON: {error}") from error
    if not isinstance(data, dict):
        raise MetadataError("metadata must be a JSON object")
    info = data.get("info")
    if not isinstance(info, dict):
        raise MetadataError("metadata has no 'info' object")
    name = info.get("name")
    if not isinstance(name, str) or _normalize_name(name) != PACKAGE:
        raise MetadataError(
            f"metadata is for {name!r}, expected {PACKAGE!r}")
    if info.get("version") is not None:
        Version(info["version"])  # validate; selection uses releases
    releases = data.get("releases")
    if not isinstance(releases, dict) or not releases:
        raise MetadataError("metadata has no 'releases' object")
    parsed = {}
    for text, files in releases.items():
        version = Version(text)
        if version in parsed:
            raise MetadataError(
                f"duplicate release version {text!r} in metadata")
        if not isinstance(files, list):
            raise MetadataError(
                f"release {text!r} files must be a list")
        parsed[version] = [_parse_file(text, entry) for entry in files]
    return parsed


def _parse_file(release, entry):
    if not isinstance(entry, dict):
        raise MetadataError(
            f"release {release!r} has a non-object file entry")
    filename = entry.get("filename")
    if not isinstance(filename, str) or not filename:
        raise MetadataError(
            f"release {release!r} has a file without a filename")
    yanked = entry.get("yanked", False)
    if not isinstance(yanked, bool):
        raise MetadataError(
            f"file {filename!r} yanked flag is not a boolean")
    requires_python = entry.get("requires_python")
    if requires_python is not None and \
            not isinstance(requires_python, str):
        raise MetadataError(
            f"file {filename!r} requires_python is not a string")
    digests = entry.get("digests") or {}
    if not isinstance(digests, dict):
        raise MetadataError(f"file {filename!r} digests is not an object")
    sha256 = digests.get("sha256")
    if sha256 is not None and not isinstance(sha256, str):
        raise MetadataError(f"file {filename!r} sha256 is not a string")
    uploaded = entry.get("upload_time_iso_8601")
    if uploaded is not None and not isinstance(uploaded, str):
        raise MetadataError(
            f"file {filename!r} upload time is not a string")
    reason = entry.get("yanked_reason")
    if reason is not None and not isinstance(reason, str):
        raise MetadataError(
            f"file {filename!r} yanked_reason is not a string")
    return {
        "filename": filename,
        "sha256": sha256,
        "requires_python": requires_python,
        "yanked": yanked,
        "yanked_reason": reason,
        "upload_time": uploaded,
    }


def _classify(version, files, python):
    """Classify one newer release against the pinned Python."""
    if not files:
        return "withdrawn"
    usable = [entry for entry in files if not entry["yanked"]]
    if not usable:
        return "withdrawn"
    if any(python_allows(entry["requires_python"], python)
           for entry in usable):
        return "prerelease" if version.is_prerelease else "newer"
    return "incompatible"


def _candidate(version, classification, files):
    return {
        "version": version.text,
        "classification": classification,
        "is_prerelease": version.is_prerelease,
        "requires_python": sorted({
            entry["requires_python"] for entry in files
            if entry["requires_python"]}),
        "files": sorted(files, key=lambda entry: entry["filename"]),
    }


def _result(status, versions, source, explanation, candidate=None,
            newer=(), accepted_withdrawn=False, error=None):
    return {
        "schema_version": SCHEMA_VERSION,
        "package": PACKAGE,
        "source": source,
        "status": status,
        "accepted": {
            "version": versions.oci_cli,
            "python": versions.python,
            "withdrawn": accepted_withdrawn,
        },
        "candidate": candidate,
        "newer_candidates": [
            {key: entry[key] for key in
             ("version", "classification", "is_prerelease",
              "requires_python")}
            | {"file_count": len(entry["files"]),
               "yanked_file_count": sum(
                   1 for file in entry["files"] if file["yanked"])}
            for entry in newer
        ],
        "explanation": explanation,
        "error": error,
    }


def detect(versions, fetcher=None, timeout=DEFAULT_TIMEOUT,
           source=PYPI_URL):
    """Return the detection result dict; never raises for bad metadata.

    ``fetcher(url, timeout)`` returns raw metadata (bytes, str or an
    already-parsed dict) and may raise :class:`MetadataError`,
    ``TimeoutError`` or ``OSError``; tests inject recorded fixtures
    through it. This function only reads.
    """
    fetch = fetcher or fetch_pypi
    try:
        releases = _parse_metadata(fetch(source, timeout))
        return _evaluate(versions, releases, source)
    except MetadataError as error:
        return _unknown(versions, source, error.kind, str(error))
    except (TimeoutError, socket.timeout) as error:
        return _unknown(versions, source, "timeout",
                        f"fetching {source} timed out: {error}")
    except OSError as error:
        return _unknown(versions, source, "unavailable",
                        f"cannot fetch {source}: {error}")


def _unknown(versions, source, kind, message):
    return _result(
        "unknown", versions, source,
        f"could not determine whether a newer {PACKAGE} release "
        f"exists ({kind}: {message}); this is not evidence that the "
        f"accepted {versions.oci_cli} is current",
        error={"kind": kind, "message": message})


def _evaluate(versions, releases, source):
    accepted = Version(versions.oci_cli)
    python = Version(versions.python)
    accepted_files = releases.get(accepted)
    accepted_withdrawn = accepted_files is not None and (
        not accepted_files
        or all(entry["yanked"] for entry in accepted_files))

    newer = []
    for version in sorted(releases, reverse=True):
        if version <= accepted:
            continue
        files = releases[version]
        newer.append(_candidate(
            version, _classify(version, files, python), files))

    supported = [entry for entry in newer
                  if entry["classification"] == "newer"]
    if supported:
        candidate = supported[0]  # newest supported stable
        others = [entry for entry in newer if entry is not candidate]
        note = ""
        if others:
            note = "; also newer: " + ", ".join(
                f"{entry['version']} ({entry['classification']})"
                for entry in others)
        return _result(
            "newer", versions, source,
            f"{PACKAGE} {candidate['version']} is a stable release "
            f"newer than the accepted {versions.oci_cli} and supports "
            f"Python {versions.python}{note}; the pin was not changed",
            candidate=candidate, newer=newer,
            accepted_withdrawn=accepted_withdrawn)

    if newer:
        candidate = newer[0]  # highest newer version decides
        status = candidate["classification"]
        reasons = {
            "prerelease": "is only a prerelease",
            "withdrawn": "was withdrawn (all files yanked or removed)",
            "incompatible": (
                f"does not support Python {versions.python} "
                f"(requires_python: "
                f"{', '.join(candidate['requires_python']) or '?'})"),
        }
        return _result(
            status, versions, source,
            f"no newer supported stable {PACKAGE} release; the "
            f"newest newer release {candidate['version']} "
            f"{reasons[status]}, so the accepted "
            f"{versions.oci_cli} stands",
            candidate=candidate, newer=newer,
            accepted_withdrawn=accepted_withdrawn)

    if accepted_files is None:
        return _unknown(
            versions, source, "malformed",
            f"accepted {PACKAGE} {versions.oci_cli} is absent from "
            f"the metadata and no newer release is listed")
    if accepted_withdrawn:
        return _result(
            "withdrawn", versions, source,
            f"the accepted {PACKAGE} {versions.oci_cli} itself was "
            f"withdrawn (all files yanked or removed) and no newer "
            f"release exists; the pin was not changed",
            accepted_withdrawn=True)
    latest_stable = max(
        (version for version in releases
         if not version.is_prerelease), default=None)
    ahead = ""
    if latest_stable is not None and latest_stable < accepted:
        ahead = (f"; the newest stable release listed is "
                 f"{latest_stable.text}")
    return _result(
        "unchanged", versions, source,
        f"no stable {PACKAGE} release newer than the accepted "
        f"{versions.oci_cli} is available{ahead}",
        accepted_withdrawn=False)


def main(argv=None, fetcher=None):
    parser = argparse.ArgumentParser(
        description="Detect a newer stable upstream OCI CLI release "
                    "without installing anything or changing pins",
        epilog="exit codes: 0 unchanged, 10 newer, 11 prerelease, "
               "12 withdrawn, 13 incompatible, 2 unknown, "
               "1 local configuration error")
    parser.add_argument(
        "--json", action="store_true",
        help="print the stable machine-readable JSON result")
    parser.add_argument(
        "--timeout", type=float, default=DEFAULT_TIMEOUT,
        help=f"metadata fetch timeout in seconds, at most "
             f"{MAX_TIMEOUT:g} (default: {DEFAULT_TIMEOUT:g})")
    parser.add_argument(
        "--metadata-file", type=Path, default=None,
        help="read recorded PyPI JSON from this file instead of "
             "fetching it (read-only)")
    parser.add_argument(
        "--reference-file", type=Path, default=None,
        help="reference record to read "
             "(default: reference-versions.json)")
    args = parser.parse_args(argv)
    if not 0 < args.timeout <= MAX_TIMEOUT:
        parser.error(
            f"--timeout must be in (0, {MAX_TIMEOUT:g}] seconds")

    try:
        versions = load_reference_versions(args.reference_file)
    except ReferenceVersionError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    if args.metadata_file is not None:
        path = args.metadata_file

        def recorded(url, timeout, path=path):
            try:
                return path.read_bytes()
            except OSError as error:
                raise MetadataError(
                    f"cannot read recorded metadata {path}: {error}",
                    kind="unavailable") from error

        result = detect(versions, fetcher=recorded,
                        timeout=args.timeout, source=str(path))
    else:
        result = detect(versions, fetcher=fetcher,
                        timeout=args.timeout)

    if args.json:
        print(json.dumps(result, indent=2, sort_keys=True))
    else:
        print(f"{result['status']}: {result['explanation']}")
    return EXIT_CODES[result["status"]]


if __name__ == "__main__":
    sys.exit(main())
