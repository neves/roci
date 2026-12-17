#!/usr/bin/env python3
"""Protect golden fixture integrity against a trusted base.

Compares the proposed parity corpus with a trusted base (a checkout
directory or a git ref) by stable case identity, separating
additions, removals, expectation edits, input edits and
formatting-only changes. Changed or added supported cases are
independently captured from the pinned Oracle OCI CLI against a
loopback fixture with disposable homes and synthetic credentials
(reusing scripts/fuzz.py's runner), and the capture must match the
proposed expectation: status, streams, files and normalized signed
requests. A changed expectation that merely matches a wrong Roci
result is rejected because the reference disagrees.

Removals, uncapturable cases and intentional divergences are never
accepted automatically: each needs an explicit reviewed allowance
(`--allow-removal`, `--allow-uncapturable`, `--allow-divergence`)
naming the case identity. Missing comparison history or a missing
pinned reference is incomplete verification (exit 2), not a pass.
An unchanged or formatting-only corpus needs no Python reference
execution. Normal replay stays Python-free; capture runs only for
relevant changes in a prepared environment, and candidate upgrade
outputs stay separate (only the accepted pin is captured).
Expectations are never rewritten by this tool.
"""
import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).parent))

CORPUS_GLOBS = ("tests/cases/*.json",)
CORPUS_FILES = (
    "tests/generated.tsv",
    "tests/fuzz-regressions.json",
    "tests/rover-add-workload.json",
)
EXPECTATION_KEYS = {"stdout", "stderr", "exitCode", "stdoutBytes"}
REQUEST_EXPECTATION_KEYS = {"path", "method", "headers", "body", "expectedRequests"}
SUPPORTED_REQUEST_KEYS = {
    "path", "reply", "pages", "method", "status", "next", "headers", "body",
}
UNSUPPORTED_ARGV = {"--endpoint", "--file", "--from-json", "--cli-rc-file"}


def parse_corpus_file(relative, text):
    """Return {identity: case} for one corpus file's text."""
    cases = {}
    if relative.endswith(".tsv"):
        for line in text.splitlines():
            if not line.strip():
                continue
            name, record = line.split("\t", 1)
            cases[f"{relative}#{name}"] = json.loads(record)
    else:
        data = json.loads(text)
        if isinstance(data, list):
            for case in data:
                if isinstance(case, dict) and "id" in case:
                    cases[f"{relative}#{case['id']}"] = case
    return cases


def corpus_from_texts(texts):
    """texts: {relative path: text}. Returns (cases, file texts)."""
    cases = {}
    for relative, text in sorted(texts.items()):
        cases.update(parse_corpus_file(relative, text))
    return cases, texts


def corpus_paths(root):
    paths = []
    for pattern in CORPUS_GLOBS:
        paths += [
            str(path.relative_to(root))
            for path in sorted(root.glob(pattern))
            if path.name != "manifest.json"
        ]
    paths += [name for name in CORPUS_FILES if (root / name).exists()]
    return paths


def read_directory(root):
    return {
        relative: (root / relative).read_text(encoding="utf-8")
        for relative in corpus_paths(root)
    }


def read_git_ref(root, ref):
    listed = subprocess.run(
        ["git", "-C", str(root), "ls-tree", "-r", "--name-only", ref],
        capture_output=True, text=True,
    )
    if listed.returncode != 0:
        return None
    available = set(listed.stdout.splitlines())
    texts = {}
    for relative in corpus_paths(root):
        if relative not in available:
            continue
        shown = subprocess.run(
            ["git", "-C", str(root), "show", f"{ref}:{relative}"],
            capture_output=True, text=True,
        )
        if shown.returncode == 0:
            texts[relative] = shown.stdout
    return texts


def changed_keys(before, after):
    keys = set(before) | set(after)
    return {key for key in keys if before.get(key) != after.get(key)}


def classify(base_texts, proposed_texts):
    """Categorize corpus differences by stable case identity."""
    base_cases, _ = corpus_from_texts(base_texts)
    proposed_cases, _ = corpus_from_texts(proposed_texts)
    result = {
        "added": [], "removed": [], "expectation": [],
        "input": [], "formatting": [],
    }
    for identity in sorted(proposed_cases.keys() - base_cases.keys()):
        result["added"].append(identity)
    for identity in sorted(base_cases.keys() - proposed_cases.keys()):
        result["removed"].append(identity)
    for identity in sorted(base_cases.keys() & proposed_cases.keys()):
        before, after = base_cases[identity], proposed_cases[identity]
        if before == after:
            continue
        keys = changed_keys(before, after)
        request_keys = changed_keys(
            before.get("request") or {}, after.get("request") or {}
        )
        if keys & EXPECTATION_KEYS or request_keys & REQUEST_EXPECTATION_KEYS:
            result["expectation"].append(identity)
        else:
            result["input"].append(identity)
    for relative in sorted(set(base_texts) & set(proposed_texts)):
        if base_texts[relative] == proposed_texts[relative]:
            continue
        if parse_corpus_file(relative, base_texts[relative]) == parse_corpus_file(
            relative, proposed_texts[relative]
        ):
            result["formatting"].append(relative)
    result["cases"] = proposed_cases
    return result


def supported(case):
    """Whether the pinned reference can capture this case as-is."""
    if not isinstance(case.get("argv"), list):
        return False, "no argv"
    if set(case) & {"stdin", "files", "env", "requests", "stdoutBytes"}:
        return False, "needs stdin/files/env/multi-request fixture"
    request = case.get("request")
    if not isinstance(request, dict) or "reply" not in request:
        return False, "no single recorded reply"
    steps = [request, *request.get("pages", [])]
    for step in steps:
        if set(step) - SUPPORTED_REQUEST_KEYS or "reply" not in step:
            return False, f"unsupported request fields {sorted(set(step) - SUPPORTED_REQUEST_KEYS)}"
    if set(case["argv"]) & UNSUPPORTED_ARGV:
        return False, "argv uses a non-fixture destination or local file"
    return True, ""


def capture_case(case, reference_python, timeout=60):
    """Capture one case from the pinned reference on loopback.

    Runs in the reference interpreter (which carries cryptography
    and the pinned CLI) via a hidden self-invocation, so the
    checker itself stays usable from any Python 3.
    """
    try:
        import cryptography  # noqa: F401
    except ImportError:
        with tempfile.TemporaryDirectory() as directory:
            case_file = Path(directory) / "case.json"
            case_file.write_text(json.dumps(case))
            completed = subprocess.run(
                [str(reference_python), str(Path(__file__).resolve()),
                 "--capture-case", str(case_file)],
                capture_output=True, text=True, timeout=timeout + 30,
            )
        if completed.returncode != 0:
            raise RuntimeError(
                f"reference capture failed: {completed.stderr.strip()}"
            )
        return json.loads(completed.stdout)
    import fuzz  # local runner: loopback fixture, synthetic credentials

    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric import rsa

    private_key = rsa.generate_private_key(
        public_exponent=65537, key_size=2048
    ).private_bytes(
        serialization.Encoding.PEM,
        serialization.PrivateFormat.PKCS8,
        serialization.NoEncryption(),
    )
    request = case["request"]
    steps = [
        {key: step[key] for key in ("reply", "next", "status") if key in step}
        for step in [request, *request.get("pages", [])]
    ]
    reference = [
        str(reference_python), "-c",
        "from oci_cli.cli import cli; cli(prog_name='oci')",
    ]
    return fuzz.run(reference, case["argv"], steps, private_key, timeout)


def capture_differences(case, captured):
    """Field names where the reference capture disagrees with the case."""
    differs = []
    for key in ("exitCode", "stdout", "stderr"):
        if captured.get(key) != case.get(key):
            differs.append(key)
    request = case["request"]
    expected_steps = [request, *request.get("pages", [])]
    requests = captured.get("requests", [])
    if len(requests) != len(expected_steps):
        differs.append("request-count")
    for step, actual in zip(expected_steps, requests):
        if actual["method"] != step.get("method", "GET"):
            differs.append("request-method")
        if actual["path"] != step.get("path"):
            differs.append("request-path")
        if "body" in step and actual.get("body") != step["body"]:
            differs.append("request-body")
        for name, value in (step.get("headers") or {}).items():
            if actual["headers"].get(name.lower()) != value:
                differs.append(f"request-header:{name}")
    if captured.get("files"):
        differs.append("files")
    return sorted(set(differs))


def reference_ready(reference_python):
    """Verify the capture interpreter carries the accepted pins."""
    from reference_versions import load_reference_versions

    versions = load_reference_versions()
    if not Path(reference_python).exists():
        return False, f"pinned reference interpreter missing: {reference_python}"
    probe = subprocess.run(
        [
            str(reference_python), "-c",
            "import importlib.metadata as m, sys;"
            "print(sys.version_info[0], sys.version_info[1]);"
            "print(m.version('oci-cli')); print(m.version('oci'))",
        ],
        capture_output=True, text=True,
    )
    if probe.returncode != 0:
        return False, "pinned reference interpreter not usable"
    lines = probe.stdout.splitlines()
    expected = [
        versions.python.replace(".", " "),
        versions.oci_cli,
        versions.sdk,
    ]
    if lines != expected:
        return False, (
            f"reference pins {lines} do not match accepted {expected}; "
            "candidate outputs stay separate"
        )
    return True, ""


def evaluate(diff, allowances, capture):
    """Return (errors, evidence) given a capture callable or None."""
    errors = []
    evidence = []
    for identity in diff["removed"]:
        if identity in allowances["removal"]:
            evidence.append({"case": identity, "result": "removal-reviewed"})
        else:
            errors.append(
                f"{identity}: unreviewed deletion; deletions are never "
                "accepted automatically (use --allow-removal after review)"
            )
    needs_capture = diff["added"] + diff["expectation"] + diff["input"]
    for identity in needs_capture:
        case = diff["cases"][identity]
        ok, reason = supported(case)
        if not ok:
            if identity in allowances["uncapturable"]:
                evidence.append({"case": identity, "result": "uncapturable-reviewed",
                                 "reason": reason})
            else:
                errors.append(
                    f"{identity}: uncapturable ({reason}); report for "
                    "explicit review with --allow-uncapturable"
                )
            continue
        if capture is None:
            errors.append(
                f"{identity}: changed case needs pinned-reference "
                "capture but no reference is prepared"
            )
            continue
        captured = capture(case)
        differs = capture_differences(case, captured)
        if differs and identity in allowances["divergence"]:
            evidence.append({"case": identity, "result": "divergence-reviewed",
                             "differs": differs})
        elif differs:
            errors.append(
                f"{identity}: pinned reference capture disagrees with "
                f"the proposed expectation on {', '.join(differs)}; "
                "the expectation may be concealing a regression"
            )
            evidence.append({"case": identity, "result": "capture-rejected",
                             "differs": differs})
        else:
            evidence.append({"case": identity, "result": "capture-verified"})
    return errors, evidence


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="trusted base checkout directory")
    parser.add_argument("--base-ref", help="trusted base git ref")
    parser.add_argument("--proposed", default=str(ROOT),
                        help="proposed checkout directory")
    parser.add_argument("--reference-python",
                        default=str(ROOT / "target/reference/bin/python"),
                        help="pinned reference interpreter")
    parser.add_argument("--allow-removal", action="append", default=[])
    parser.add_argument("--allow-uncapturable", action="append", default=[])
    parser.add_argument("--allow-divergence", action="append", default=[])
    parser.add_argument("--report", help="write sanitized JSON evidence here")
    parser.add_argument("--capture-case", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.capture_case:
        case = json.loads(Path(args.capture_case).read_text())
        captured = capture_case(case, Path(sys.executable))
        print(json.dumps(captured))
        return 0

    proposed_root = Path(args.proposed).resolve()
    if args.base:
        base_root = Path(args.base).resolve()
        base_texts = read_directory(base_root) if base_root.exists() else None
    elif args.base_ref:
        base_texts = read_git_ref(proposed_root, args.base_ref)
    else:
        base_texts = None
    if not base_texts:
        print(
            "error: no trusted comparison history (--base or --base-ref); "
            "verification is incomplete, not passed",
            file=sys.stderr,
        )
        return 2

    diff = classify(base_texts, read_directory(proposed_root))
    for category in ("added", "removed", "expectation", "input", "formatting"):
        print(f"{category}: {len(diff[category])}")
        for identity in diff[category]:
            print(f"  {identity}")

    needs_capture = diff["added"] + diff["expectation"] + diff["input"]
    capture = None
    if needs_capture:
        ready, reason = reference_ready(Path(args.reference_python))
        if not ready:
            print(f"error: {reason}; verification is incomplete",
                  file=sys.stderr)
            return 2
        capture = lambda case: capture_case(case, Path(args.reference_python))
    else:
        print("unchanged/formatting-only corpus: no reference execution needed")

    allowances = {
        "removal": set(args.allow_removal),
        "uncapturable": set(args.allow_uncapturable),
        "divergence": set(args.allow_divergence),
    }
    errors, evidence = evaluate(diff, allowances, capture)
    if args.report:
        Path(args.report).write_text(
            json.dumps(
                {
                    "categories": {
                        key: diff[key]
                        for key in ("added", "removed", "expectation",
                                    "input", "formatting")
                    },
                    "evidence": evidence,
                    "errors": errors,
                },
                indent=2,
            )
            + "\n"
        )
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1
    print("golden fixture integrity OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
