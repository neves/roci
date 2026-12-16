"""Differential fuzzing against the pinned OCI CLI.

The sampled corpus is modeled GETs, plus one modeled JSON-body POST
(``network vcn create``) that is always included unless commands are
selected explicitly. Both CLIs run against a loopback fixture with
temporary credentials; the runner refuses any other destination.
"""
import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
from importlib.metadata import PackageNotFoundError, version
import json
import os
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
PINS = {"oci-cli": "3.98.0", "oci": "2.194.0"}
REQUEST_HEADERS = (
    "accept", "content-type", "if-match", "if-none-match",
    "opc-compartment-id", "range",
)
# Extra capture for the JSON-body operation: the exact body bytes, the
# headers that feed the signature, and a normalized signature record.
BODY_HEADERS = ("content-length", "x-content-sha256", "opc-client-retries")
BODY_COMMAND = "network vcn create"
BODY_METHOD = "POST"
# Optional modeled body fields varied by the runner, as CLI flag and
# value kind. Required fields come from the recorded fixture argv.
# Complex modeled objects (byoipv6CidrDetails, securityAttributes) stay
# omitted in this first extension.
BODY_OPTIONALS = (
    ("--display-name", "str"),
    ("--dns-label", "str"),
    ("--cidr-block", "str"),
    ("--cidr-blocks", "cidr-blocks"),
    ("--is-ipv6-enabled", "bool"),
    ("--is-zpr-only", "bool"),
    ("--is-oracle-gua-allocation-enabled", "bool"),
    ("--freeform-tags", "freeform-tags"),
    ("--defined-tags", "defined-tags"),
)
BODY_JSON_VALUES = {
    "cidr-blocks": (
        [], ["10.0.0.0/16"], ["10.0.0.0/16", "café-東京"], [""],
    ),
    "freeform-tags": (
        {}, {"z": "last", "a": "café-東京"}, {"empty": ""},
        {'quote "key': "tab\tvalue"},
    ),
    "defined-tags": (
        {}, {"ns": {"n": 1, "b": True, "x": None}},
        {"ns": {"f": 1.25, "s": "café-東京", "list": [1, "two"]}},
    ),
}
REPLAY_FIELDS = {"path", "reply", "method", "status", "next", "pages", "headers"}
EXAMPLE_ARGUMENT = re.compile(r"example[0-9]+")
STRINGS = ("", "two words", 'quote " and tab\t', "café-東京", "test-01")
SCALARS = {
    "datetime": ("2024-02-29T12:34:56.000001Z", "2024-06-01T23:59:59+05:30"),
    "int": (0, 1, 2147483647),
    "float": (0.0, 0.00001, 1.25, 1e20),
    "bool": (True, False),
}


def records(path):
    with path.open(encoding="utf-8") as source:
        for line in source:
            name, record = line.split("\t", 1)
            yield name, json.loads(record)


def samples():
    cases = dict(records(ROOT / "tests/generated.tsv"))
    for name, model in records(ROOT / "data/generated.tsv"):
        case = cases.get(name)
        if not case or model["method"] != "GET" or not model["model"]:
            continue
        request = case["request"]
        steps = [request, *request.get("pages", [])]
        if (set(case) != {"id", "argv", "request", "stdout", "stderr", "exitCode"}
                or any(set(step) - REPLAY_FIELDS or step.get("method", "GET") != "GET"
                       or step.get("status", 200) != 200 for step in steps)
                or any(arg in case["argv"] for arg in
                       ("--output", "--query", "--file", "--from-json", "--endpoint"))
                or any(not isinstance(step["reply"], (dict, list)) for step in steps)):
            continue
        yield name, case, model.get("items", model["model"])


def body_sample():
    """The one modeled JSON-body operation, from the recorded fixture."""
    case = dict(records(ROOT / "tests/generated.tsv"))[BODY_COMMAND]
    model = dict(records(ROOT / "data/generated.tsv"))[BODY_COMMAND]
    request = case["request"]
    body_fields = {field[1] for field in model["body"]}
    optionals = {flag[2:].replace("-", "_") for flag, _ in BODY_OPTIONALS}
    if (model["method"] != BODY_METHOD or not model["model"]
            or request.get("method") != BODY_METHOD or not request.get("body")
            or not isinstance(request["reply"], dict)
            or set(case) != {"id", "argv", "request", "stdout", "stderr", "exitCode"}
            or any(arg in case["argv"] for arg in
                   ("--output", "--query", "--file", "--from-json", "--endpoint"))
            or not optionals <= body_fields):
        raise ValueError(f"{BODY_COMMAND} lacks a supported modeled body fixture")
    return BODY_COMMAND, case, model["model"]


def vary_reply(reply, fields, rng):
    if isinstance(reply, list):
        return [vary_reply(item, fields, rng) for item in reply]
    if isinstance(reply, dict):
        if isinstance(reply.get("items"), list):
            return {**reply, "items": vary_reply(reply["items"], fields, rng)}
        result = dict(reply)
        for wire, _, kind in fields:
            if kind == "str" and isinstance(result.get(wire), str):
                result[wire] = rng.choice(STRINGS)
            elif kind in SCALARS and rng.randrange(3) == 0:
                result[wire] = rng.choice(SCALARS[kind])
        return result
    return reply


def vary_body_reply(fields, base, rng):
    # Response shapes: each modeled field is omitted, null, or present
    # with a varied value, deterministically from the seed. String
    # fields beyond the recorded reply are not synthesized: they may
    # be enums whose allowed values the modeled data does not carry
    # (the same constraint the GET variation works under).
    reply = {}
    for wire, _, kind in fields:
        roll = rng.randrange(4)
        if roll == 0 or (kind == "str" and wire not in base):
            continue
        if roll == 1:
            reply[wire] = None
        elif kind == "str":
            reply[wire] = rng.choice(STRINGS)
        elif kind in SCALARS:
            reply[wire] = rng.choice(SCALARS[kind])
        elif kind == "list[str]":
            reply[wire] = rng.choice(
                ([], ["10.0.0.0/16"], ["café-東京", "two words"]))
        elif kind == "dict(str, str)":
            reply[wire] = rng.choice(BODY_JSON_VALUES["freeform-tags"])
        elif kind == "dict(str, dict(str, object))":
            reply[wire] = rng.choice(BODY_JSON_VALUES["defined-tags"])
    return reply


def body_invocation(rng, case, fields):
    argv = [
        f"sample-{rng.randrange(1 << 32):08x}" if EXAMPLE_ARGUMENT.fullmatch(arg) else arg
        for arg in case["argv"]
    ]
    optional = []
    for flag, kind in BODY_OPTIONALS:
        if rng.randrange(3) == 0:
            continue  # omitted optional field
        if kind == "str":
            value = rng.choice(STRINGS)
        elif kind == "bool":
            value = rng.choice(("true", "false"))
        else:
            value = json.dumps(rng.choice(BODY_JSON_VALUES[kind]),
                                 ensure_ascii=False)
        optional.append([flag, value])
    # Body serialization order must not depend on argv order.
    rng.shuffle(optional)
    argv += [arg for pair in optional for arg in pair]
    argv += rng.choice([[], ["--query", "data"],
                        ["--query", "length(data)", "--raw-output"]])
    return argv, [{"reply": vary_body_reply(fields, case["request"]["reply"], rng)}]


def invocation(seed, name, index, case, fields):
    # Derive per-command seeds so filtering the cohort does not change the input.
    rng = random.Random(hashlib.sha256(f"{seed}:{name}:{index}".encode()).digest())
    if name == BODY_COMMAND:
        return body_invocation(rng, case, fields)
    argv = [
        f"sample-{rng.randrange(1 << 32):08x}" if EXAMPLE_ARGUMENT.fullmatch(arg) else arg
        for arg in case["argv"]
    ]
    argv += rng.choice([[], ["--query", "data"], ["--query", "length(data)", "--raw-output"]])
    request = case["request"]
    steps = [
        {**{key: step[key] for key in ("next", "status") if key in step},
         "reply": vary_reply(step["reply"], fields, rng)}
        for step in [request, *request.get("pages", [])]
    ]
    return argv, steps


def fixture(home, private_key):
    oci = home / ".oci"
    oci.mkdir(mode=0o700)
    config = oci / "config"
    fingerprint = ":".join(["00"] * 16)
    config.write_text(
        "[DEFAULT]\nregion=us-ashburn-1\nuser=ocid1.user.oc1..example\n"
        f"tenancy=ocid1.tenancy.oc1..example\nfingerprint={fingerprint}\n"
        f"key_file={oci / 'key.pem'}\n",
        encoding="utf-8",
    )
    (oci / "key.pem").write_bytes(private_key + b"OCI_API_KEY\n")
    for path in [config, oci / "key.pem"]:
        path.chmod(0o600)


def normalize_signature(headers, method, path, public_key):
    """Comparable signature inputs, with the signature itself verified.

    Date and host values differ between the two fixture runs (clock and
    ephemeral port), and the reference omits the ``version`` field roci
    sends, so those are not compared literally. Instead the signature
    is verified against the exact signing string rebuilt from the
    captured headers, which proves date, request target, host and the
    content headers were signed as sent.
    """
    fields = {}
    authorization = headers.get("authorization", "")
    if authorization.startswith("Signature "):
        for pair in authorization[len("Signature "):].split(","):
            name, separator, value = pair.strip().partition("=")
            if separator and len(value) >= 2 and value[0] == value[-1] == '"':
                fields[name] = value[1:-1]
    record = {name: fields.get(name)
              for name in ("algorithm", "headers", "keyId")}
    record["valid"] = False
    signed = (fields.get("headers") or "").split()
    if not signed or "signature" not in fields:
        return record
    lines = []
    for name in signed:
        if name == "(request-target)":
            lines.append(f"(request-target): {method.lower()} {path}")
        elif name in headers:
            lines.append(f"{name}: {headers[name]}")
        else:
            return record
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives.asymmetric import padding

    try:
        public_key.verify(
            base64.b64decode(fields["signature"], validate=True),
            "\n".join(lines).encode(),
            padding.PKCS1v15(), hashes.SHA256(),
        )
        record["valid"] = True
    except (InvalidSignature, ValueError):
        pass
    return record


def run(binary, argv, steps, private_key, timeout):
    if "--endpoint" in argv:
        raise ValueError("refusing a non-fixture destination from argv")
    from cryptography.hazmat.primitives import serialization

    public_key = serialization.load_pem_private_key(
        private_key, password=None).public_key()
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            index = len(requests)
            length = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(length) if length else b""
            headers = {name: self.headers[name]
                       for name in REQUEST_HEADERS if name in self.headers}
            request = {"method": self.command, "path": self.path,
                       "headers": headers}
            if self.command != "GET":
                headers.update({name: self.headers[name]
                                for name in BODY_HEADERS if name in self.headers})
                try:
                    request["body"] = body.decode("utf-8")
                except UnicodeDecodeError:
                    request["bodyHex"] = body.hex()
                captured = {name.lower(): value
                            for name, value in self.headers.items()}
                request["signature"] = normalize_signature(
                    captured, self.command, self.path, public_key)
            requests.append(request)
            if index >= len(steps):
                self.send_error(400, "unexpected extra request")
                return
            step = steps[index]
            body = json.dumps(step["reply"], ensure_ascii=False).encode()
            self.send_response(step.get("status", 200))
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("opc-request-id", "test-request")
            if "next" in step:
                self.send_header("opc-next-page", step["next"])
            self.end_headers()
            self.wfile.write(body)

        do_HEAD = do_POST = do_PUT = do_PATCH = do_DELETE = do_GET

        def log_message(self, *_args):
            pass

    with tempfile.TemporaryDirectory(prefix="roci-fuzz-") as directory:
        home = Path(directory)
        fixture(home, private_key)
        work = home / "work"
        work.mkdir()
        with HTTPServer(("127.0.0.1", 0), Handler) as server:
            if server.server_address[0] != "127.0.0.1":
                raise ValueError("refusing a non-loopback fixture destination")
            endpoint = f"http://127.0.0.1:{server.server_port}"
            thread = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01})
            thread.start()
            try:
                completed = subprocess.run(
                    [*binary, *argv, "--endpoint", endpoint],
                    cwd=work, env={
                        "HOME": str(home), "USERPROFILE": str(home), "PATH": os.defpath,
                        "PYTHONUTF8": "1", "NO_PROXY": "127.0.0.1",
                    },
                    stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout,
                )
            finally:
                server.shutdown()
                thread.join()
        stdout, stderr = (
            stream.decode("utf-8").replace(str(home), "{home}").replace(endpoint, "{endpoint}")
            for stream in (completed.stdout, completed.stderr)
        )
        return {
            "exitCode": completed.returncode,
            "stdout": stdout,
            "stderr": stderr,
            "requests": requests,
            "files": {str(path.relative_to(work)): path.read_bytes().hex()
                      for path in sorted(work.rglob("*")) if path.is_file()},
        }


def parity_case(case_id, argv, steps, expected):
    if expected["files"] or any(
        marker in expected["stdout"] or marker in expected["stderr"]
        for marker in ("{home}", "{endpoint}")
    ):
        return None
    exchange = []
    for step, request in zip(steps, expected["requests"], strict=True):
        replay = {**{key: step[key] for key in ("reply", "next", "status") if key in step},
                  "path": request["path"]}
        if request["method"] != "GET":
            # The Rust replay recomputes content-length, the content
            # digest and the signature from method and body, so only
            # those two are staged.
            if "body" not in request:
                return None
            replay["method"] = request["method"]
            replay["body"] = request["body"]
        headers = {name: value for name, value in request["headers"].items()
                   if name in REQUEST_HEADERS
                   and (name not in ("accept", "content-type")
                        or value != "application/json")}
        if headers:
            replay["headers"] = headers
        exchange.append(replay)
    if len(exchange) > 1:
        exchange[0]["pages"] = exchange[1:]
    return {
        "id": case_id, "argv": argv, "request": exchange[0],
        **{key: expected[key] for key in ("stdout", "stderr", "exitCode")},
    }


def positive_int(value):
    count = int(value)
    if count < 1:
        raise argparse.ArgumentTypeError("expected a positive integer")
    return count


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--command", action="append", help="space-separated command, repeatable")
    parser.add_argument("--limit", type=positive_int, default=12, help="maximum sampled commands")
    parser.add_argument("--iterations", type=positive_int, default=2, help="invocations per command")
    parser.add_argument("--timeout", type=positive_int, default=60, help="seconds per invocation")
    parser.add_argument("--roci-bin", type=Path, default=ROOT / "target/release/roci")
    parser.add_argument("--promote", action="store_true", help="stage Rust parity cases for review")
    parser.add_argument("--record", action="store_true",
                        help="include normalized requests and results in the report")
    args = parser.parse_args()
    try:
        pinned = all(version(package) == pin for package, pin in PINS.items())
    except PackageNotFoundError:
        pinned = False
    if not pinned:
        parser.error("use a Python environment with oci-cli==3.98.0 and oci==2.194.0")
    binary = args.roci_bin.resolve()
    if not binary.is_file():
        parser.error(f"roci binary missing: {binary}")
    # The GET pool and its seeded sampling are unchanged; the body
    # operation is selectable explicitly and appended to sampled runs.
    targets = list(samples())
    if args.command:
        selected = set(args.command)
        targets = [target for target in targets if target[0] in selected]
        if BODY_COMMAND in selected:
            targets.append(body_sample())
        if missing := selected - {target[0] for target in targets}:
            parser.error(f"commands lack supported replay fixtures: {', '.join(sorted(missing))}")
    else:
        targets = random.Random(args.seed).sample(targets, min(args.limit, len(targets)))
        targets.append(body_sample())

    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric import rsa

    private_key = rsa.generate_private_key(public_exponent=65537, key_size=2048).private_bytes(
        serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption(),
    )
    reference = [sys.executable, "-c", "from oci_cli.cli import cli; cli(prog_name='oci')"]
    print(f"Seed {args.seed}: {len(targets) * args.iterations} invocations against OCI CLI {PINS['oci-cli']}",
          flush=True)
    failures = []
    promoted = []
    recorded = []
    for name, case, fields in targets:
        for index in range(args.iterations):
            case_id = f"fuzz-{args.seed}-{name.replace(' ', '-')}-{index}"
            argv, steps = invocation(args.seed, name, index, case, fields)
            observed = {}
            for label, command in [("oci", reference), ("roci", [str(binary)])]:
                try:
                    observed[label] = run(command, argv, steps, private_key, args.timeout)
                except (subprocess.TimeoutExpired, UnicodeDecodeError) as error:
                    observed[label] = {"error": type(error).__name__}
            expected, actual = observed["oci"], observed["roci"]
            differs = sorted(key for key in expected.keys() | actual.keys()
                             if expected.get(key) != actual.get(key))
            promotable = any(field != "files" for field in differs)
            if "error" in expected or "error" in actual:
                differs = ["execution"]
                promotable = False
            elif (expected["exitCode"] != 0 or len(expected["requests"]) != len(steps)
                  or any(request["method"] != (BODY_METHOD if name == BODY_COMMAND else "GET")
                         for request in expected["requests"])):
                differs.append("reference fixture")
                promotable = False
            if args.record:
                recorded.append({"id": case_id, "argv": argv, "steps": steps,
                                 **observed})
            if not differs:
                continue
            print(f"{case_id}: {', '.join(differs)}", flush=True)
            failures.append({"id": case_id, "argv": argv, "steps": steps,
                             "differs": differs, **observed})
            if args.promote and promotable:
                if candidate := parity_case(case_id, argv, steps, expected):
                    promoted.append(candidate)

    folder = ROOT / "target/fuzz"
    report = folder / f"{args.seed}.json"
    write_json(report, {
        "seed": args.seed, "reference": PINS, "iterations": args.iterations,
        "commands": [name for name, _, _ in targets], "mismatches": failures,
        **({"invocations": recorded} if args.record else {}),
    })
    if args.promote:
        write_json(folder / f"{args.seed}-cases.json", promoted)
    print(f"{len(failures)} discrepancies or execution failures. Report: {report}")
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
