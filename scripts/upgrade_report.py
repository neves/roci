#!/usr/bin/env python3
"""Differential upgrade report: supported vs candidate vs Roci.

Replays equivalent cases for every affected command in a verified
candidate staging directory (``scripts/candidate_generation.py``)
against three executables -- the supported reference, the candidate
reference and Roci -- with matching loopback fixture responses,
isolated temporary homes and temporary credentials, then classifies
the observable differences. Candidate expectations stay staged for
review: nothing is accepted, promoted or written into the accepted
corpus, and no live service is contacted (the only endpoint ever
passed is ``http://127.0.0.1:<ephemeral>``; an argv carrying its own
``--endpoint`` is refused as missing evidence).

Cases per affected command, with reproducible IDs
``upgrade-<seed>-<command>-<variant>``:

- ``recorded``: the recorded argv (staged case when present, else the
  accepted case) against the recorded fixture reply. This is the
  successful case where the reference supports one.
- ``validation``: the same argv with its first option dropped (or a
  probe flag when it has none), against the same fixture. This is the
  failing case; it exposes validation-order and message changes.

Added commands are reported under ``new_commands`` and removed
commands under ``removed_commands``; neither enters the semantic
diff, which covers only common commands with two valid reference
outcomes. A replay that cannot run (spawn failure, timeout, no
recorded case, unsupported fixture shape) is explicit
``missing_evidence`` -- never an empty diff and never a difference.

Difference classes, per pair (``supported_vs_candidate``,
``roci_vs_supported``, ``roci_vs_candidate``): ``status`` (exit
code), ``output`` (stdout/stderr bytes), ``validation-order`` (the
outcome phase -- validation failure before any request, request
reached, or local success -- differs, or both sides fail validation
with different messages), ``signed-request`` (method, path, body,
semantic headers, or the normalized signature record: algorithm,
signed header list, version-field presence and cryptographic
validity, with keyId and signature redacted) and ``file`` (files
created or changed in the isolated working directory, by digest).

Normalization is limited to volatile or identity values and is
recorded in the report: temporary home/endpoint paths, temporary
credential identifiers, authorization signatures, service-error
timestamps, and the ``date``/``host``/``opc-request-id``/
``user-agent``/``opc-client-info``/``accept-encoding``/
``connection`` headers. The seed derives case IDs, the temporary
credential identifiers and the validation probe; it never derives
the ephemeral RSA key, which is generated per run for the loopback
fixture only and never recorded.

``--equivalent-reference`` replays the supported reference on both
reference sides as a control: the semantic diff must be empty.
``--inject-change SIDE:KIND`` (``output``/``request``/
``validation``/``file``) and ``--inject-replay-failure SIDE[:COMMAND]``
exist only to verify attribution and missing-evidence handling; both
are recorded in the report. Exit 0 means a complete report, 1 a
report with missing evidence, 2 no report could be produced.
"""

import argparse
import base64
import hashlib
import json
import math
import os
import re
import secrets
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread

sys.path.insert(0, str(Path(__file__).resolve().parent))
from candidate_generation import (  # noqa: E402
    CandidateGenerationError,
    verify_staging,
)
from reference_install import (  # noqa: E402
    DEFAULT_VENV,
    ReferenceInstallError,
    candidate_venv_path,
    candidate_versions,
    install,
    require_candidate_ready,
    venv_cli,
)
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    ReferenceVersions,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 1
SIDES = ("supported", "candidate", "roci")
PAIRS = (("supported", "candidate"), ("roci", "supported"),
         ("roci", "candidate"))
CLASSES = ("status", "output", "validation-order", "signed-request",
           "file")
INJECT_KINDS = ("output", "request", "validation", "file")
# Headers that carry clock, fixture address, per-request identity or
# client version identity rather than command behavior.
VOLATILE_HEADERS = {
    "authorization", "date", "host", "user-agent",
    "opc-client-info", "accept-encoding", "connection",
    "content-length",  # implied by the compared body; see below
}
# Per-request random identifiers: presence is compared, value is not.
PRESENT_HEADERS = {"opc-request-id", "opc-retry-token"}
NORMALIZATION = [
    "temporary home, working directory and loopback endpoint paths "
    "in stdout/stderr are replaced with {home}/{work}/{endpoint}",
    "temporary credential identifiers and authorization signatures "
    "are redacted; the signature record keeps algorithm, signed "
    "headers, version-field presence and validity only",
    "service-error timestamps are replaced with {timestamp}",
    "request headers date, host, user-agent, opc-client-info, "
    "accept-encoding and connection are not compared (clock, "
    "fixture address and client version identity); opc-request-id "
    "and opc-retry-token are compared by presence only (random "
    "per-request values); content-length is implied by the body",
    "file contents are compared by sha256 and size, never embedded",
]
_CASE_FIELDS = {"id", "argv", "request", "stdout", "stderr",
                "exitCode", "stdin", "files", "outputs", "env",
                "stdoutBytes", "requestOnly", "requests"}
_STEP_FIELDS = {"path", "reply", "method", "body", "bodyBytes",
                "status", "next", "pages", "headers",
                "responseHeaders", "etag", "work", "binary", "raw",
                "namespaces", "omitRegion", "request_id",
                "expectedRequests", "token", "preflight",
                "unsignedBody", "rc", "prior", "delayMs", "pkcs8"}


class UpgradeReportError(RuntimeError):
    """No report can be produced; distinct from missing evidence."""


class ReplayFailure(RuntimeError):
    """One replay produced no evidence; recorded, never diffed."""


def _sha256(data):
    if isinstance(data, str):
        data = data.encode()
    return hashlib.sha256(data).hexdigest()


def _record_sha256(value):
    return _sha256(json.dumps(value, sort_keys=True,
                              separators=(",", ":")))


def _file_sha256(path):
    return _sha256(Path(path).read_bytes())


# ------------------------------------------------------------------
# Ephemeral fixture credentials (loopback only, never recorded).
# ------------------------------------------------------------------

_SMALL_PRIMES = (2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43,
                 47)


def _prime(bits, rng):
    while True:
        candidate = rng.getrandbits(bits) | (1 << (bits - 1)) \
            | (1 << (bits - 2)) | 1
        if any(candidate % prime == 0 for prime in _SMALL_PRIMES):
            continue
        odd, rounds = candidate - 1, 0
        while odd % 2 == 0:
            odd //= 2
            rounds += 1
        for base in _SMALL_PRIMES:
            value = pow(base, odd, candidate)
            if value in (1, candidate - 1):
                continue
            for _ in range(rounds - 1):
                value = value * value % candidate
                if value == candidate - 1:
                    break
            else:
                break
        else:
            return candidate


def _der_length(length):
    if length < 128:
        return bytes([length])
    encoded = length.to_bytes((length.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(encoded)]) + encoded


def _der_integer(value):
    encoded = value.to_bytes(max(1, (value.bit_length() + 7) // 8),
                             "big")
    if encoded[0] & 0x80:
        encoded = b"\x00" + encoded
    return b"\x02" + _der_length(len(encoded)) + encoded


def generate_key(bits=2048):
    """Ephemeral RSA key for fixture signing; returns (pem, n, e, d).

    Pure standard library so the report tool runs under the system
    Python like the other upgrade tools. The key only signs requests
    to the tool's own loopback fixture with temporary credentials;
    it is generated per run from system randomness (never from the
    report seed) and is never written to the report.
    """
    rng = secrets.SystemRandom()
    exponent = 65537
    while True:
        first = _prime(bits // 2, rng)
        second = _prime(bits // 2, rng)
        if first == second:
            continue
        if first < second:
            first, second = second, first
        phi = (first - 1) * (second - 1)
        if math.gcd(exponent, phi) != 1:
            continue
        modulus = first * second
        if modulus.bit_length() != bits:
            continue
        private = pow(exponent, -1, phi)
        body = b"".join(_der_integer(value) for value in (
            0, modulus, exponent, private, first, second,
            private % (first - 1), private % (second - 1),
            pow(second, -1, first)))
        der = b"\x30" + _der_length(len(body)) + body
        pem = b"-----BEGIN RSA PRIVATE KEY-----\n" + b"\n".join(
            base64.encodebytes(der).splitlines()) \
            + b"\n-----END RSA PRIVATE KEY-----\n"
        return pem, modulus, exponent, private


def _read_der_integer(data, offset):
    if data[offset] != 0x02:
        raise ValueError("expected DER integer")
    length = data[offset + 1]
    offset += 2
    if length & 0x80:
        count = length & 0x7F
        length = int.from_bytes(data[offset:offset + count], "big")
        offset += count
    return int.from_bytes(data[offset:offset + length], "big"), \
        offset + length


def parse_key(pem):
    """(modulus, exponent) from a PKCS#1 RSA private key PEM."""
    encoded = b"".join(line.strip() for line in pem.splitlines()
                       if line and not line.startswith(b"-----"))
    der = base64.b64decode(encoded)
    if der[0] != 0x30:
        raise ValueError("expected DER sequence")
    offset = 1
    length = der[offset]
    offset += 1
    if length & 0x80:
        offset += length & 0x7F
    _version, offset = _read_der_integer(der, offset)
    modulus, offset = _read_der_integer(der, offset)
    exponent, _offset = _read_der_integer(der, offset)
    return modulus, exponent


_SHA256_DIGEST_INFO = bytes.fromhex(
    "3031300d060960864801650304020105000420")


def signature_record(headers, method, path, modulus, exponent):
    """Normalized signature record; keyId/signature never recorded."""
    fields = {}
    authorization = headers.get("authorization", "")
    if authorization.startswith("Signature "):
        for pair in authorization[len("Signature "):].split(","):
            name, separator, value = pair.strip().partition("=")
            if separator and len(value) >= 2 \
                    and value[0] == value[-1] == '"':
                fields[name] = value[1:-1]
    record = {
        "algorithm": fields.get("algorithm"),
        "signed_headers": (fields.get("headers") or "").split(),
        "version_present": "version" in fields,
        "key_id_present": "keyId" in fields,
        "valid": False,
    }
    if not record["signed_headers"] or "signature" not in fields:
        return record
    lines = []
    for name in record["signed_headers"]:
        if name == "(request-target)":
            lines.append(f"(request-target): {method.lower()} {path}")
        elif name in headers:
            lines.append(f"{name}: {headers[name]}")
        else:
            return record
    try:
        signature = int.from_bytes(
            base64.b64decode(fields["signature"], validate=True),
            "big")
    except ValueError:
        return record
    size = (modulus.bit_length() + 7) // 8
    if signature >= modulus:
        return record
    encoded = pow(signature, exponent, modulus).to_bytes(size, "big")
    digest = hashlib.sha256("\n".join(lines).encode()).digest()
    tail = _SHA256_DIGEST_INFO + digest
    record["valid"] = encoded.startswith(b"\x00\x01") \
        and encoded.endswith(b"\x00" + tail) \
        and set(encoded[2:-len(tail) - 1]) == {0xFF}
    return record


def credential_identifiers(seed):
    """Seed-derived temporary identifiers (never the key itself)."""
    token = _sha256(f"roci-upgrade-report:{seed}")[:16]
    fingerprint = ":".join(
        _sha256(f"roci-upgrade-report:{seed}:fingerprint")[i:i + 2]
        for i in range(0, 32, 2))
    return {
        "tenancy": f"ocid1.tenancy.oc1..upgrade{token}",
        "user": f"ocid1.user.oc1..upgrade{token}",
        "fingerprint": fingerprint,
    }


# ------------------------------------------------------------------
# Case derivation from the staging manifest and recorded cases.
# ------------------------------------------------------------------

def read_cases(path, label):
    """``command<TAB>json`` case corpus -> {command: case}."""
    records = {}
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise UpgradeReportError(
            f"cannot read {label} {path}: {error}") from error
    for number, line in enumerate(text.splitlines(), start=1):
        if not line:
            continue
        command, separator, value = line.partition("\t")
        if not separator or not command or command in records:
            raise UpgradeReportError(
                f"{label} {path}:{number}: malformed or duplicate "
                f"record")
        try:
            records[command] = json.loads(value)
        except json.JSONDecodeError as error:
            raise UpgradeReportError(
                f"{label} {path}:{number}: record is not JSON: "
                f"{error}") from error
    return records


def _fixture_steps(case):
    """Matching fixture responses for a recorded case, or a reason."""
    request = case.get("request")
    if request is None:
        return [], None
    if not isinstance(request, dict) \
            or set(request) - _STEP_FIELDS:
        return None, "recorded request has unsupported fixture fields"
    steps = []
    for step in [request, *(request.get("pages") or [])]:
        if not isinstance(step, dict) or set(step) - _STEP_FIELDS \
                or "reply" not in step:
            return None, "recorded fixture step is unsupported"
        steps.append({key: step[key] for key in
                      ("reply", "status", "next", "responseHeaders",
                       "etag", "work", "binary", "raw")
                      if key in step})
    return steps, None


def _validation_argv(command, argv, seed):
    words = command.split()
    rest = list(argv[len(words):])
    for index, token in enumerate(rest):
        if token.startswith("--"):
            drop = 1
            if "=" not in token and index + 1 < len(rest) \
                    and not rest[index + 1].startswith("--"):
                drop = 2
            return words + rest[:index] + rest[index + drop:], \
                f"dropped {token.split('=', 1)[0]}"
    probe = "--roci-upgrade-probe-" + _sha256(
        f"{seed}:{command}")[:8]
    return words + rest + [probe], f"added probe {probe}"


def derive_cases(manifest, accepted_cases, staged_cases, seed,
                 commands=None):
    """Equivalent cases for affected commands; see module docs.

    Returns (cases, missing) where missing records commands with no
    recorded case on the side that should provide one. Each case
    carries the sides to replay: common commands all three, added
    commands candidate+Roci, removed commands supported+Roci.
    """
    affected = manifest.get("affected")
    if not isinstance(affected, list) or not affected:
        raise UpgradeReportError(
            "staging manifest lists no affected commands")
    known = [record.get("command") for record in affected]
    if commands:
        unknown = sorted(set(commands) - set(known))
        if unknown:
            raise UpgradeReportError(
                "commands are not affected in this staging: "
                + ", ".join(unknown))
    cases, missing = [], []
    for record in affected:
        command = record["command"]
        if commands and command not in commands:
            continue
        categories = record.get("categories") or []
        if "added" in categories:
            section, sides = "new", ["candidate", "roci"]
        elif "removed" in categories:
            section, sides = "removed", ["supported", "roci"]
        else:
            section, sides = "common", list(SIDES)
        accepted_case = accepted_cases.get(command)
        staged_case = staged_cases.get(command)
        source = staged_case if section != "removed" else accepted_case
        source_label = "staged" if section != "removed" else "accepted"
        if source is None and section == "common":
            source, source_label = accepted_case, "accepted"
        slug = "-".join(command.split())
        base = {
            "command": command,
            "categories": categories,
            "section": section,
            "sides": sides,
            "generation": record.get("generation"),
            "option_changes": record.get("option_changes"),
        }
        if source is None:
            missing.append({
                "case_id": f"upgrade-{seed}-{slug}-recorded",
                "command": command,
                "side": "candidate" if section == "new"
                        else "supported",
                "reason": f"no {source_label} recorded case; "
                          f"generation status "
                          f"{(record.get('generation') or {}).get('status')}",
            })
            argv, steps = command.split(), []
            variant_argv, note = argv, "command words only"
            cases.append({**base,
                          "case_id":
                              f"upgrade-{seed}-{slug}-validation",
                          "variant": "validation",
                          "argv": variant_argv,
                          "argv_note": note,
                          "steps": steps,
                          "recorded": None})
            continue
        if set(source) - _CASE_FIELDS or "argv" not in source:
            missing.append({
                "case_id": f"upgrade-{seed}-{slug}-recorded",
                "command": command, "side": sides[0],
                "reason": "recorded case has unsupported fields: "
                          + ", ".join(sorted(set(source)
                                             - _CASE_FIELDS)),
            })
            continue
        steps, reason = _fixture_steps(source)
        if steps is None:
            missing.append({
                "case_id": f"upgrade-{seed}-{slug}-recorded",
                "command": command, "side": sides[0],
                "reason": reason,
            })
            continue
        recorded = {
            "source": source_label,
            "accepted": _recorded_expectation(accepted_case),
            "staged": _recorded_expectation(staged_case),
            "argv_changed": bool(
                accepted_case and staged_case
                and accepted_case.get("argv")
                != staged_case.get("argv")),
        }
        cases.append({**base,
                      "case_id": f"upgrade-{seed}-{slug}-recorded",
                      "variant": "recorded",
                      "argv": list(source["argv"]),
                      "argv_note": f"{source_label} recorded argv",
                      "steps": steps,
                      "stdin": source.get("stdin"),
                      "files": source.get("files") or {},
                      "outputs": source.get("outputs") or {},
                      "env": source.get("env") or {},
                      "recorded": recorded})
        argv, note = _validation_argv(command, source["argv"], seed)
        cases.append({**base,
                      "case_id": f"upgrade-{seed}-{slug}-validation",
                      "variant": "validation",
                      "argv": argv,
                      "argv_note": note,
                      "steps": steps,
                      "stdin": source.get("stdin"),
                      "files": source.get("files") or {},
                      "outputs": source.get("outputs") or {},
                      "env": source.get("env") or {},
                      "recorded": None})
    return cases, missing


def _recorded_expectation(case):
    if not case:
        return None
    request = case.get("request") or {}
    return {
        "exit_code": case.get("exitCode"),
        "stdout_sha256": _sha256(case.get("stdout") or ""),
        "stderr_sha256": _sha256(case.get("stderr") or ""),
        "request": {
            "method": request.get("method", "GET")
            if request else None,
            "path": request.get("path"),
            "body_sha256": _sha256(request.get("body") or "")
            if request else None,
        } if request else None,
    }


# ------------------------------------------------------------------
# Outcome comparison and classification.
# ------------------------------------------------------------------

def phase(outcome):
    if outcome["requests"]:
        return "request"
    return "validation" if outcome["exit_code"] != 0 else "local"


def _request_view(request):
    return {key: request.get(key) for key in
            ("method", "path", "body", "body_sha256", "headers",
             "signature")}


def compare_outcomes(first, second):
    """Classified differences between two valid outcomes."""
    classes, details = [], {}
    if first["exit_code"] != second["exit_code"]:
        classes.append("status")
        details["status"] = {"first": first["exit_code"],
                             "second": second["exit_code"]}
    output = {}
    for stream in ("stdout", "stderr"):
        if first[f"{stream}_sha256"] != second[f"{stream}_sha256"]:
            output[stream] = {
                "first_sha256": first[f"{stream}_sha256"],
                "second_sha256": second[f"{stream}_sha256"],
            }
    if output:
        classes.append("output")
        details["output"] = output
    first_phase, second_phase = phase(first), phase(second)
    if first_phase != second_phase or (
            first_phase == second_phase == "validation" and output):
        classes.append("validation-order")
        details["validation-order"] = {
            "first_phase": first_phase, "second_phase": second_phase}
    first_requests = [_request_view(r) for r in first["requests"]]
    second_requests = [_request_view(r) for r in second["requests"]]
    if first_requests != second_requests:
        classes.append("signed-request")
        differing = next(
            (index for index, pair in enumerate(
                zip(first_requests, second_requests))
             if pair[0] != pair[1]),
            min(len(first_requests), len(second_requests)))
        fields = []
        if differing < len(first_requests) \
                and differing < len(second_requests):
            fields = sorted(
                key for key in first_requests[differing]
                if first_requests[differing][key]
                != second_requests[differing][key])
        details["signed-request"] = {
            "first_requests": len(first_requests),
            "second_requests": len(second_requests),
            "differing_index": differing,
            "differing_fields": fields,
        }
    if first["files"] != second["files"]:
        classes.append("file")
        details["file"] = {
            "first_only": sorted(set(first["files"])
                                 - set(second["files"])),
            "second_only": sorted(set(second["files"])
                                  - set(first["files"])),
            "changed": sorted(
                path for path in set(first["files"])
                & set(second["files"])
                if first["files"][path] != second["files"][path]),
        }
    return {"status": "different" if classes else "equal",
            "classes": classes, "details": details}


def inject_change(outcome, kind):
    """Controlled change for attribution verification; marked."""
    outcome = json.loads(json.dumps(outcome))
    outcome["injected"] = kind
    if kind == "output":
        outcome["stdout"] += "roci-upgrade-injected-output\n"
        outcome["stdout_sha256"] = _sha256(outcome["stdout"])
    elif kind == "request":
        if outcome["requests"]:
            outcome["requests"][0]["path"] += \
                "?roci-upgrade-injected=1" \
                if "?" not in outcome["requests"][0]["path"] \
                else "&roci-upgrade-injected=1"
        else:
            outcome["requests"] = [{
                "method": "GET",
                "path": "/roci-upgrade-injected",
                "body": None, "body_sha256": _sha256(""),
                "headers": {}, "signature": None}]
    elif kind == "validation":
        outcome["exit_code"] = 2
        outcome["stderr"] = "roci-upgrade-injected-validation\n"
        outcome["stderr_sha256"] = _sha256(outcome["stderr"])
        outcome["requests"] = []
    elif kind == "file":
        outcome["files"]["roci-upgrade-injected.txt"] = {
            "sha256": _sha256("injected\n"), "bytes": 9}
    outcome["phase"] = phase(outcome)
    return outcome


# ------------------------------------------------------------------
# Loopback replay with isolated homes and temporary credentials.
# ------------------------------------------------------------------

def _scrub(text, replacements):
    for value, marker in replacements:
        if value:
            text = text.replace(value, marker)
    text = re.sub(r'signature="[^"]*"', 'signature="{redacted}"',
                  text)
    text = re.sub(r'keyId="[^"]*"', 'keyId="{redacted}"', text)
    text = re.sub(
        r'"timestamp":\s*"[^"]*"', '"timestamp": "{timestamp}"', text)
    return text


def _snapshot(work):
    files = {}
    for path in sorted(work.rglob("*")):
        if path.is_file():
            data = path.read_bytes()
            files[str(path.relative_to(work))] = {
                "sha256": _sha256(data), "bytes": len(data)}
    return files


def replay(binary, case, *, private_key, identifiers, timeout=60):
    """Replay one case against one executable; return the outcome.

    Raises ``ReplayFailure`` when no evidence can be produced. The
    fixture binds 127.0.0.1 on an ephemeral port and is the only
    endpoint passed; homes and working directories are temporary
    and removed afterwards.
    """
    argv = list(case["argv"])
    for flag in ("--endpoint", "--config-file", "--key-file"):
        if flag in argv or any(token.startswith(flag + "=")
                               for token in argv):
            raise ReplayFailure(
                f"argv carries its own {flag}; refusing anything "
                f"but the isolated fixture home and endpoint")
    for token in argv:
        if token.startswith("file://") \
                and token not in (case.get("files") or {}):
            raise ReplayFailure(
                "argv reads an unbound file:// input; refusing "
                "to read outside the isolated working directory")
    modulus, exponent = parse_key(private_key)
    steps = case.get("steps") or []
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def _handle(self):
            index = len(requests)
            length = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(length) if length else b""
            captured = {name.lower(): value
                        for name, value in self.headers.items()}
            try:
                body_text = body.decode("utf-8")
            except UnicodeDecodeError:
                body_text = None
            requests.append({
                "method": self.command,
                "path": self.path,
                "body": body_text,
                "body_sha256": _sha256(body),
                "headers": {
                    name: "{present}" if name in PRESENT_HEADERS
                    else value
                    for name, value in sorted(captured.items())
                    if name not in VOLATILE_HEADERS},
                "signature": signature_record(
                    captured, self.command, self.path,
                    modulus, exponent),
            })
            if index >= len(steps):
                payload = json.dumps({
                    "code": "NotAuthorizedOrNotFound",
                    "message": "unexpected extra fixture request",
                }).encode()
                status, extra = 400, {}
            else:
                step = steps[index]
                if step.get("binary") is not None:
                    payload = bytes(step["binary"])
                elif step.get("raw"):
                    payload = str(step["reply"]).encode()
                else:
                    payload = json.dumps(
                        step["reply"], ensure_ascii=False).encode()
                status = step.get("status") or 200
                extra = dict(step.get("responseHeaders") or {})
                if step.get("next"):
                    extra["opc-next-page"] = step["next"]
                if step.get("etag"):
                    extra["etag"] = step["etag"]
                if step.get("work"):
                    extra["opc-work-request-id"] = step["work"]
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("opc-request-id", "test-request")
            for name, value in extra.items():
                self.send_header(name, str(value))
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(payload)

        do_GET = do_HEAD = do_POST = do_PUT = do_PATCH = \
            do_DELETE = _handle

        def log_message(self, *_args):
            pass

    with tempfile.TemporaryDirectory(
            prefix="roci-upgrade-") as directory:
        home = Path(directory) / "home"
        work = Path(directory) / "work"
        oci = home / ".oci"
        oci.mkdir(parents=True, mode=0o700)
        work.mkdir()
        key_file = oci / "key.pem"
        # The OCI_API_KEY label suppresses the SDK key warning, as in
        # scripts/fuzz.py fixtures; Roci accepts the label too.
        key_file.write_bytes(private_key + b"OCI_API_KEY\n")
        config = oci / "config"
        config.write_text(
            "[DEFAULT]\nregion=us-ashburn-1\n"
            f"user={identifiers['user']}\n"
            f"tenancy={identifiers['tenancy']}\n"
            f"fingerprint={identifiers['fingerprint']}\n"
            f"key_file={key_file}\n", encoding="utf-8")
        for path in (config, key_file):
            path.chmod(0o600)
        bound = []
        for token in argv:
            if token in (case.get("files") or {}):
                target = work / Path(token).name
                target.write_text(case["files"][token],
                                  encoding="utf-8")
                bound.append(str(target))
            elif token in (case.get("outputs") or {}):
                bound.append(str(work / "output"))
            else:
                bound.append(token)
        before = _snapshot(work)
        env = {
            "HOME": str(home), "USERPROFILE": str(home),
            "PATH": os.defpath, "PYTHONUTF8": "1",
            "PYTHONNOUSERSITE": "1", "NO_PROXY": "127.0.0.1",
            "no_proxy": "127.0.0.1",
        }
        for name, value in (case.get("env") or {}).items():
            if name not in env and not name.startswith(
                    ("OCI_CLI_", "OCI_")) and name not in (
                    "HTTP_PROXY", "HTTPS_PROXY", "http_proxy",
                    "https_proxy", "ALL_PROXY", "all_proxy"):
                env[name] = str(value)
        try:
            server = HTTPServer(("127.0.0.1", 0), Handler)
        except OSError as error:
            raise ReplayFailure(
                f"loopback fixture could not bind: {error}") from error
        if server.server_address[0] != "127.0.0.1":
            server.server_close()
            raise ReplayFailure(
                "refusing a non-loopback fixture destination")
        endpoint = f"http://127.0.0.1:{server.server_port}"
        thread = Thread(target=server.serve_forever,
                        kwargs={"poll_interval": 0.01}, daemon=True)
        thread.start()
        try:
            completed = subprocess.run(
                [str(binary), *bound, "--endpoint", endpoint],
                cwd=work, env=env,
                input=(case.get("stdin") or "").encode()
                if case.get("stdin") is not None else None,
                stdin=None if case.get("stdin") is not None
                else subprocess.DEVNULL,
                capture_output=True, timeout=timeout)
        except subprocess.TimeoutExpired as error:
            raise ReplayFailure(
                f"replay timed out after {timeout}s") from error
        except OSError as error:
            raise ReplayFailure(
                f"executable could not run: {error}") from error
        finally:
            server.shutdown()
            server.server_close()
            thread.join(timeout=5)
        after = _snapshot(work)
        changed = {path: value for path, value in after.items()
                   if before.get(path) != value}
        replacements = [
            (str(home), "{home}"), (str(work), "{work}"),
            (endpoint, "{endpoint}"),
            (identifiers["tenancy"], "{tenancy}"),
            (identifiers["user"], "{user}"),
            (identifiers["fingerprint"], "{fingerprint}"),
        ]
        stdout = _scrub(completed.stdout.decode(
            "utf-8", "replace"), replacements)
        stderr = _scrub(completed.stderr.decode(
            "utf-8", "replace"), replacements)
        outcome = {
            "exit_code": completed.returncode,
            "stdout": stdout,
            "stderr": stderr,
            "stdout_sha256": _sha256(stdout),
            "stderr_sha256": _sha256(stderr),
            "requests": requests,
            "files": changed,
        }
        outcome["phase"] = phase(outcome)
        return outcome


# ------------------------------------------------------------------
# Report assembly.
# ------------------------------------------------------------------

def _matches_recorded(outcome, expectation):
    if expectation is None or outcome is None:
        return None
    checks = {
        "exit_code": outcome["exit_code"]
        == expectation["exit_code"],
        "stdout": outcome["stdout_sha256"]
        == expectation["stdout_sha256"],
        "stderr": outcome["stderr_sha256"]
        == expectation["stderr_sha256"],
    }
    recorded_request = expectation.get("request")
    if recorded_request:
        first = outcome["requests"][0] if outcome["requests"] \
            else None
        checks["request"] = bool(first) and \
            first["method"] == recorded_request["method"] and \
            first["path"] == recorded_request["path"] and \
            first["body_sha256"] == recorded_request["body_sha256"]
    return checks


def build_report(*, manifest, accepted_cases, staged_cases, seed,
                 runner, supported, candidate, roci, inputs,
                 commands=None, injections=(), replay_failures=(),
                 jobs=1):
    """Replay derived cases through ``runner(side, case)``.

    ``runner`` returns an outcome dict or raises ``ReplayFailure``.
    Injections are ``(side, kind)`` controlled changes;
    ``replay_failures`` are ``(side, command-or-None)`` forced
    missing evidence. Both are recorded in the report.
    """
    cases, missing = derive_cases(
        manifest, accepted_cases, staged_cases, seed, commands)
    identifiers = credential_identifiers(seed)
    tasks = [(case, side) for case in cases for side in case["sides"]]

    def run_one(task):
        case, side = task
        for fail_side, fail_command in replay_failures:
            if fail_side == side and fail_command in (
                    None, case["command"]):
                return case["case_id"], side, None, \
                    "injected replay failure"
        try:
            outcome = runner(side, case)
        except ReplayFailure as error:
            return case["case_id"], side, None, str(error)
        for inject_side, kind in injections:
            if inject_side == side:
                outcome = inject_change(outcome, kind)
        return case["case_id"], side, outcome, None

    if jobs and jobs > 1:
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            results = list(pool.map(run_one, tasks))
    else:
        results = [run_one(task) for task in tasks]
    outcomes = {}
    for case_id, side, outcome, reason in results:
        outcomes[(case_id, side)] = outcome
        if reason is not None:
            case = next(c for c in cases if c["case_id"] == case_id)
            missing.append({"case_id": case_id,
                            "command": case["command"],
                            "side": side, "reason": reason})
    missing.sort(key=lambda item: (item["case_id"], item["side"]))

    records, semantic_diff, attention = [], [], {}
    by_class = {name: 0 for name in CLASSES}
    by_pair = {f"{a}_vs_{b}": {"equal": 0, "different": 0,
                                "missing-evidence": 0}
               for a, b in PAIRS}
    for case in cases:
        side_outcomes = {side: outcomes.get((case["case_id"], side))
                         for side in case["sides"]}
        pairs = {}
        for first, second in PAIRS:
            name = f"{first}_vs_{second}"
            if first not in side_outcomes \
                    or second not in side_outcomes:
                continue
            if side_outcomes[first] is None \
                    or side_outcomes[second] is None:
                pairs[name] = {"status": "missing-evidence",
                               "classes": [], "details": {}}
            else:
                pairs[name] = compare_outcomes(
                    side_outcomes[first], side_outcomes[second])
                # Details name the pair sides, not first/second.
                for detail in pairs[name]["details"].values():
                    for key in list(detail):
                        if key.startswith("first"):
                            detail[first + key[5:]] = detail.pop(key)
                        elif key.startswith("second"):
                            detail[second + key[6:]] = detail.pop(key)
            by_pair[name][pairs[name]["status"]] += 1
            if case["section"] == "common" \
                    and name == "supported_vs_candidate" \
                    and pairs[name]["status"] == "different":
                for name_class in pairs[name]["classes"]:
                    by_class[name_class] += 1
                semantic_diff.append({
                    "case_id": case["case_id"],
                    "command": case["command"],
                    "variant": case["variant"],
                    "pair": name,
                    "classes": pairs[name]["classes"],
                    "details": pairs[name]["details"],
                })
        recorded_matches = None
        if case.get("recorded"):
            recorded_matches = {
                side: _matches_recorded(
                    side_outcomes.get(side),
                    case["recorded"]["accepted"]
                    if side in ("supported", "roci")
                    else case["recorded"]["staged"])
                for side in case["sides"]}
            if "roci" in side_outcomes:
                recorded_matches["roci_vs_staged"] = \
                    _matches_recorded(side_outcomes["roci"],
                                      case["recorded"]["staged"])
        records.append({
            "case_id": case["case_id"],
            "command": case["command"],
            "categories": case["categories"],
            "section": case["section"],
            "variant": case["variant"],
            "argv": case["argv"],
            "argv_note": case["argv_note"],
            "fixture": {
                "steps": len(case["steps"]),
                "steps_sha256": _record_sha256(case["steps"]),
            },
            "generation": case["generation"],
            "option_changes": case["option_changes"],
            "outcomes": side_outcomes,
            "pairs": pairs,
            "recorded_expectations": case.get("recorded"),
            "recorded_matches": recorded_matches,
        })
        reasons = attention.setdefault(case["command"], [])
        candidate_pair = pairs.get("roci_vs_candidate")
        if case["section"] == "new" and candidate_pair \
                and candidate_pair["status"] == "different":
            reasons.append(
                f"{case['variant']}: roci differs from candidate "
                f"({', '.join(candidate_pair['classes'])})")
        if case["section"] == "common" and candidate_pair \
                and candidate_pair["status"] == "different":
            supported_pair = pairs.get("roci_vs_supported") or {}
            supported_classes = set(
                supported_pair.get("classes") or [])
            candidate_classes = set(candidate_pair["classes"])
            upgrade_classes = sorted(
                candidate_classes - supported_classes)
            preexisting = sorted(
                candidate_classes & supported_classes)
            if upgrade_classes:
                reasons.append(
                    f"{case['variant']}: upgrade: roci differs "
                    f"from candidate in ways it does not differ "
                    f"from supported "
                    f"({', '.join(upgrade_classes)})")
            if preexisting:
                reasons.append(
                    f"{case['variant']}: pre-existing: roci "
                    f"differs from both references "
                    f"({', '.join(preexisting)})")
        if case["section"] == "removed":
            supported_pair = pairs.get("roci_vs_supported")
            if supported_pair \
                    and supported_pair["status"] == "equal":
                reasons.append(
                    f"{case['variant']}: roci still matches the "
                    f"supported behavior of a removed command")
            elif supported_pair \
                    and supported_pair["status"] == "different":
                reasons.append(
                    f"{case['variant']}: roci differs from "
                    f"supported on a removed command "
                    f"({', '.join(supported_pair['classes'])})")
    for item in missing:
        attention.setdefault(item["command"], []).append(
            f"missing evidence: {item['side']} "
            f"({item['case_id']}): {item['reason']}")
    attention = [{"command": command,
                  "reasons": sorted(set(reasons))}
                 for command, reasons in sorted(attention.items())
                 if reasons]
    sections = {name: sorted({case["command"] for case in cases
                              if case["section"] == name})
                for name in ("common", "new", "removed")}
    return {
        "schema_version": SCHEMA_VERSION,
        "kind": "differential-upgrade-report",
        "complete": not missing,
        "seed": seed,
        "supported": supported,
        "candidate": candidate,
        "roci": roci,
        "inputs": inputs,
        "injections": [{"side": side, "kind": kind}
                       for side, kind in injections],
        "injected_replay_failures": [
            {"side": side, "command": command}
            for side, command in replay_failures],
        "normalization": NORMALIZATION,
        "credential_identifiers": {
            key: "{redacted}" for key in identifiers},
        "totals": {
            "affected_commands": len({case["command"]
                                      for case in cases}),
            "common_commands": len(sections["common"]),
            "new_commands": len(sections["new"]),
            "removed_commands": len(sections["removed"]),
            "cases": len(records),
            "semantic_differences": len(semantic_diff),
            "semantic_by_class": by_class,
            "pairs": by_pair,
            "missing_evidence": len(missing),
            "commands_needing_attention": len(attention),
        },
        "semantic_diff": semantic_diff,
        "new_commands": sections["new"],
        "removed_commands": sections["removed"],
        "missing_evidence": missing,
        "attention": attention,
        "cases": records,
    }


def render_text(report):
    totals = report["totals"]
    supported, candidate = report["supported"], report["candidate"]
    lines = [
        "differential upgrade report: "
        f"supported oci-cli {supported['oci_cli']} / sdk "
        f"{supported['sdk']} vs candidate oci-cli "
        f"{candidate['oci_cli']} / sdk {candidate['sdk']} "
        f"(Python {candidate['python']}, seed {report['seed']}, "
        f"complete: {report['complete']})",
        f"affected {totals['affected_commands']} commands "
        f"({totals['common_commands']} common, "
        f"{totals['new_commands']} new, "
        f"{totals['removed_commands']} removed), "
        f"{totals['cases']} cases; semantic differences "
        f"{totals['semantic_differences']} "
        "(" + (", ".join(
            f"{name} {count}" for name, count
            in totals["semantic_by_class"].items() if count)
            or "none") + "); "
        f"missing evidence {totals['missing_evidence']}; "
        f"commands needing attention "
        f"{totals['commands_needing_attention']}",
    ]
    for entry in report["semantic_diff"]:
        lines.append(
            f"semantic: {entry['case_id']} "
            f"({', '.join(entry['classes'])})")
    for command in report["new_commands"]:
        lines.append(f"new: {command}")
    for command in report["removed_commands"]:
        lines.append(f"removed: {command}")
    for item in report["missing_evidence"]:
        lines.append(
            f"missing evidence: {item['case_id']} {item['side']}: "
            f"{item['reason']}")
    for item in report["attention"]:
        lines.append(f"attention: {item['command']}: "
                     + "; ".join(item["reasons"]))
    return "\n".join(lines) + "\n"


def render_markdown(report):
    totals = report["totals"]
    supported, candidate = report["supported"], report["candidate"]
    lines = [
        "# Differential upgrade report",
        "",
        f"Supported oci-cli {supported['oci_cli']} / SDK "
        f"{supported['sdk']} vs candidate oci-cli "
        f"{candidate['oci_cli']} / SDK {candidate['sdk']} "
        f"(Python {candidate['python']}, seed {report['seed']}). "
        f"Complete evidence: **{report['complete']}**. Candidate "
        f"expectations are staged for review only; nothing was "
        f"accepted or promoted.",
        "",
        f"Affected {totals['affected_commands']} commands "
        f"({totals['common_commands']} common, "
        f"{totals['new_commands']} new, "
        f"{totals['removed_commands']} removed), "
        f"{totals['cases']} replayed cases, "
        f"{totals['semantic_differences']} semantic differences, "
        f"{totals['missing_evidence']} missing-evidence records, "
        f"{totals['commands_needing_attention']} commands needing "
        f"attention.",
        "",
        "## Semantic differences (common commands, two valid "
        "reference outcomes)",
        "",
    ]
    if report["semantic_diff"]:
        lines += ["| Case | Classes |", "| --- | --- |"]
        lines += [f"| `{entry['case_id']}` | "
                  f"{', '.join(entry['classes'])} |"
                  for entry in report["semantic_diff"]]
    else:
        lines.append("None: the references are semantically "
                     "equivalent on the replayed cases.")
    lines += ["", "## New commands", ""]
    lines += [f"- `{command}`" for command
              in report["new_commands"]] or ["None."]
    lines += ["", "## Removed commands", ""]
    lines += [f"- `{command}`" for command
              in report["removed_commands"]] or ["None."]
    lines += ["", "## Missing evidence", ""]
    if report["missing_evidence"]:
        lines += [f"- `{item['case_id']}` ({item['side']}): "
                  f"{item['reason']}"
                  for item in report["missing_evidence"]]
    else:
        lines.append("None.")
    lines += ["", "## Roci attention", ""]
    if report["attention"]:
        for item in report["attention"]:
            lines.append(f"- `{item['command']}`")
            lines += [f"  - {reason}" for reason in item["reasons"]]
    else:
        lines.append("None.")
    lines += ["", "## Reproduction", "",
              f"- Seed: {report['seed']}",
              f"- Supported: {json.dumps(supported, sort_keys=True)}",
              f"- Candidate: {json.dumps(candidate, sort_keys=True)}",
              f"- Roci: {json.dumps(report['roci'], sort_keys=True)}",
              f"- Inputs: {json.dumps(report['inputs'], sort_keys=True)}",
              f"- Injections: {json.dumps(report['injections'])}",
              "", "Normalization:", ""]
    lines += [f"- {note}" for note in report["normalization"]]
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------
# CLI.
# ------------------------------------------------------------------

def _versions_dict(versions, venv=None):
    record = {"python": versions.python,
              "oci_cli": versions.oci_cli, "sdk": versions.sdk}
    if venv is not None:
        record["venv"] = str(Path(venv).resolve())
        record["cli"] = str(venv_cli(Path(venv)))
    return record


def _gate(venv, versions, accepted):
    try:
        if versions == accepted:
            install(venv, sys.executable, versions, check_only=True)
        else:
            require_candidate_ready(venv, versions)
    except ReferenceInstallError as error:
        raise UpgradeReportError(
            f"reference environment {venv} is not ready: {error}"
        ) from error


def _refuse_corpus_output(path, root=ROOT):
    path = Path(path)
    if not path.is_absolute():
        path = Path(root) / path
    resolved = path.resolve()
    root = Path(root).resolve()
    if root in resolved.parents \
            and (root / "target").resolve() not in resolved.parents:
        raise UpgradeReportError(
            f"report output {resolved} is inside the repository "
            f"outside target/; reports belong in disposable space, "
            f"never in the accepted corpus")
    return resolved


def _write_atomically(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    staging = path.parent / f".{path.name}.tmp-{os.getpid()}"
    try:
        staging.write_text(text, encoding="utf-8", newline="\n")
        os.replace(staging, path)
    except BaseException:
        staging.unlink(missing_ok=True)
        raise


def _parse_injection(value):
    side, separator, kind = value.partition(":")
    if not separator or side not in SIDES or kind not in INJECT_KINDS:
        raise argparse.ArgumentTypeError(
            f"expected SIDE:KIND with SIDE in {SIDES} and KIND in "
            f"{INJECT_KINDS}, got {value!r}")
    return side, kind


def _parse_replay_failure(value):
    side, separator, command = value.partition(":")
    if side not in SIDES:
        raise argparse.ArgumentTypeError(
            f"expected SIDE[:COMMAND] with SIDE in {SIDES}, "
            f"got {value!r}")
    return side, command if separator and command else None


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Replay affected commands against the "
                    "supported and candidate references and Roci "
                    "with matching loopback fixtures and classify "
                    "the differential upgrade behavior (candidate "
                    "expectations stay staged for review)")
    parser.add_argument("--candidate-oci-cli", metavar="X.Y.Z",
                        default=None)
    parser.add_argument("--candidate-sdk", metavar="X.Y.Z",
                        default=None)
    parser.add_argument(
        "--equivalent-reference", action="store_true",
        help="control run: replay the supported reference on both "
             "reference sides; the semantic diff must be empty")
    parser.add_argument("--supported-venv", type=Path,
                        default=DEFAULT_VENV)
    parser.add_argument("--candidate-venv", type=Path, default=None)
    parser.add_argument("--staging-dir", type=Path, default=None,
                        help="verified candidate staging directory "
                             "(default: target/candidate-generation/"
                             "<accepted>-vs-<candidate>/staging)")
    parser.add_argument("--roci-bin", type=Path,
                        default=ROOT / "target" / "release" / "roci")
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--command", action="append", default=None,
                        help="restrict to an affected command "
                             "(repeatable)")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--timeout", type=int, default=60,
                        help="seconds per replay")
    parser.add_argument("--output", type=Path, default=None,
                        help="report JSON destination (default: "
                             "target/upgrade-report/<accepted>-vs-"
                             "<candidate>/report.json)")
    parser.add_argument("--markdown-output", type=Path, default=None,
                        help="Markdown destination (default: "
                             "report.md beside --output)")
    parser.add_argument("--format", choices=("text", "json"),
                        default="text")
    parser.add_argument("--inject-change", action="append",
                        type=_parse_injection, default=[],
                        metavar="SIDE:KIND",
                        help="verification hook: controlled change "
                             "attributed to one side")
    parser.add_argument("--inject-replay-failure", action="append",
                        type=_parse_replay_failure, default=[],
                        metavar="SIDE[:COMMAND]",
                        help="verification hook: force missing "
                             "evidence for one side")
    args = parser.parse_args(argv)
    try:
        if args.jobs < 1 or args.timeout < 1:
            parser.error("--jobs and --timeout must be positive")
        accepted = load_reference_versions()
        if args.equivalent_reference:
            if args.candidate_oci_cli or args.candidate_sdk:
                parser.error("--equivalent-reference takes no "
                             "candidate versions")
            candidate = accepted
            if args.candidate_venv is not None and \
                    args.candidate_venv != args.supported_venv:
                parser.error("--equivalent-reference replays the "
                             "supported environment on both sides; "
                             "--candidate-venv must not differ")
            candidate_venv = args.supported_venv
        else:
            if (args.candidate_oci_cli is None) \
                    != (args.candidate_sdk is None):
                parser.error("--candidate-oci-cli and "
                             "--candidate-sdk must be given together")
            if args.candidate_oci_cli is None:
                parser.error("a candidate pair or "
                             "--equivalent-reference is required")
            if (args.candidate_oci_cli, args.candidate_sdk) == \
                    (accepted.oci_cli, accepted.sdk):
                candidate = accepted
            else:
                candidate = candidate_versions(
                    accepted, args.candidate_oci_cli,
                    args.candidate_sdk)
            candidate_venv = args.candidate_venv or (
                args.supported_venv if candidate == accepted
                else candidate_venv_path(candidate))
        staging_dir = args.staging_dir
        if staging_dir is None:
            if args.equivalent_reference:
                parser.error("--equivalent-reference requires "
                             "--staging-dir (the staged affected "
                             "set to replay as a control)")
            staging_dir = ROOT / "target" / "candidate-generation" / (
                f"oci-cli-{accepted.oci_cli}-sdk-{accepted.sdk}-vs-"
                f"oci-cli-{candidate.oci_cli}-sdk-{candidate.sdk}") \
                / "staging"
        if not staging_dir.is_absolute():
            staging_dir = ROOT / staging_dir
        manifest = verify_staging(staging_dir)
        recorded_accepted = manifest.get("accepted") or {}
        if (recorded_accepted.get("oci_cli"),
                recorded_accepted.get("sdk")) != \
                (accepted.oci_cli, accepted.sdk):
            raise UpgradeReportError(
                "staging was produced against a different accepted "
                "reference; refusing to report")
        recorded_candidate = manifest.get("candidate") or {}
        if not args.equivalent_reference and (
                recorded_candidate.get("oci_cli"),
                recorded_candidate.get("sdk")) != \
                (candidate.oci_cli, candidate.sdk):
            raise UpgradeReportError(
                "staging candidate "
                f"{recorded_candidate.get('oci_cli')}/"
                f"{recorded_candidate.get('sdk')} does not match "
                f"the requested candidate {candidate.oci_cli}/"
                f"{candidate.sdk}; refusing to report")
        pair = (f"oci-cli-{accepted.oci_cli}-sdk-{accepted.sdk}-vs-"
                f"oci-cli-{candidate.oci_cli}-sdk-{candidate.sdk}")
        output = _refuse_corpus_output(
            args.output or ROOT / "target" / "upgrade-report"
            / pair / "report.json")
        markdown = _refuse_corpus_output(
            args.markdown_output or output.with_name("report.md"))
        _gate(args.supported_venv, accepted, accepted)
        if not args.equivalent_reference:
            _gate(candidate_venv, candidate, accepted)
        roci_bin = args.roci_bin
        if not roci_bin.is_absolute():
            roci_bin = ROOT / roci_bin
        if not roci_bin.is_file():
            raise UpgradeReportError(
                f"roci binary missing: {roci_bin}; build it first")
        with tempfile.TemporaryDirectory(
                prefix="roci-upgrade-version-") as home:
            version = subprocess.run(
                [str(roci_bin), "--version"], capture_output=True,
                text=True, timeout=args.timeout,
                env={"HOME": home, "USERPROFILE": home,
                     "PATH": os.defpath})
        if version.returncode != 0:
            raise UpgradeReportError(
                f"roci --version failed (exit "
                f"{version.returncode})")
        accepted_cases = read_cases(
            ROOT / "tests" / "generated.tsv", "accepted cases")
        staged_cases = read_cases(
            staging_dir / "tests" / "generated.tsv", "staged cases")
        private_key, _n, _e, _d = generate_key()
        identifiers = credential_identifiers(args.seed)
        binaries = {
            "supported": venv_cli(args.supported_venv),
            "candidate": venv_cli(candidate_venv),
            "roci": roci_bin,
        }

        def runner(side, case):
            return replay(binaries[side], case,
                          private_key=private_key,
                          identifiers=identifiers,
                          timeout=args.timeout)

        candidate_record = _versions_dict(candidate, candidate_venv)
        candidate_record["equivalent_to_supported"] = \
            bool(args.equivalent_reference)
        if args.equivalent_reference:
            candidate_record["staged_candidate"] = {
                key: recorded_candidate.get(key)
                for key in ("python", "oci_cli", "sdk")}
        report = build_report(
            manifest=manifest,
            accepted_cases=accepted_cases,
            staged_cases=staged_cases,
            seed=args.seed,
            runner=runner,
            supported=_versions_dict(accepted, args.supported_venv),
            candidate=candidate_record,
            roci={"bin": str(roci_bin.resolve()),
                  "version": (version.stdout
                              or version.stderr).strip(),
                  "revision": os.environ.get(
                      "ROCI_TESTED_REVISION") or None},
            inputs={
                "staging_dir": str(staging_dir.resolve()),
                "staging_manifest_sha256": _file_sha256(
                    staging_dir / "manifest.json"),
                "staging_inputs": manifest.get("inputs"),
                "accepted_cases_sha256": _file_sha256(
                    ROOT / "tests" / "generated.tsv"),
                "staged_cases_sha256": _file_sha256(
                    staging_dir / "tests" / "generated.tsv"),
            },
            commands=args.command,
            injections=args.inject_change,
            replay_failures=args.inject_replay_failure,
            jobs=args.jobs)
        _write_atomically(
            output, json.dumps(report, indent=2, sort_keys=True)
            + "\n")
        _write_atomically(markdown, render_markdown(report))
    except (UpgradeReportError, CandidateGenerationError,
            ReferenceInstallError, ReferenceVersionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if args.format == "json":
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        sys.stdout.write(render_text(report))
        print(f"report: {output}\nmarkdown: {markdown}")
    return 0 if report["complete"] else 1


if __name__ == "__main__":
    sys.exit(main())
