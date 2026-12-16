"""Tests for upgrade_report.py; run:
python3 -m unittest discover -s scripts -p 'test_upgrade_report.py'

Synthetic staging records and fake replay runners only, plus one
loopback replay of a fake executable: no reference environment is
provisioned, no real account is contacted and no network beyond
127.0.0.1 is used.
"""

import hashlib
import io
import json
import os
import stat
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import upgrade_report
from upgrade_report import (
    ReplayFailure,
    build_report,
    compare_outcomes,
    credential_identifiers,
    derive_cases,
    generate_key,
    inject_change,
    main,
    parse_key,
    render_markdown,
    render_text,
    replay,
    signature_record,
)

SEED = 43


def outcome(exit_code=0, stdout="ok\n", stderr="", requests=None,
            files=None):
    if requests is None:
        requests = [{
            "method": "GET", "path": "/things?compartmentId=example",
            "body": None,
            "body_sha256": hashlib.sha256(b"").hexdigest(),
            "headers": {"accept": "application/json"},
            "signature": {"algorithm": "rsa-sha256",
                          "signed_headers": ["date",
                                             "(request-target)",
                                             "host"],
                          "version_present": True,
                          "key_id_present": True, "valid": True},
        }]
    result = {
        "exit_code": exit_code, "stdout": stdout, "stderr": stderr,
        "stdout_sha256": hashlib.sha256(stdout.encode()).hexdigest(),
        "stderr_sha256": hashlib.sha256(stderr.encode()).hexdigest(),
        "requests": requests, "files": files or {},
    }
    result["phase"] = upgrade_report.phase(result)
    return result


def recorded_case(command, stdout="ok\n"):
    return {
        "argv": command.split() + ["--compartment-id", "example"],
        "request": {"path": "/things?compartmentId=example",
                    "reply": {"id": "example"}},
        "stdout": stdout, "stderr": "", "exitCode": 0,
        "id": "generated-" + "-".join(command.split()),
    }


def manifest():
    def record(command, categories, status):
        return {"command": command, "categories": categories,
                "generation": {"path": "generated"
                               if status == "published" else status,
                               "status": status, "reason": None},
                "option_changes": None}
    return {"affected": [
        record("svc alpha get", ["option-changed"], "published"),
        record("svc beta create", ["added"], "published"),
        record("svc custom create", ["added"], "unsupported"),
        record("svc gamma get", ["removed"], "removed"),
    ]}


def corpora():
    accepted = {command: recorded_case(command) for command in
                ("svc alpha get", "svc gamma get")}
    staged = {command: recorded_case(command) for command in
              ("svc alpha get", "svc beta create")}
    staged["svc alpha get"] = recorded_case(
        "svc alpha get", stdout="candidate\n")
    return accepted, staged


def report(runner=None, **kwargs):
    accepted, staged = corpora()
    return build_report(
        manifest=manifest(), accepted_cases=accepted,
        staged_cases=staged, seed=SEED,
        runner=runner or (lambda side, case: outcome()),
        supported={"python": "3.12", "oci_cli": "1.0.0",
                   "sdk": "2.0.0"},
        candidate={"python": "3.12", "oci_cli": "1.1.0",
                   "sdk": "2.1.0"},
        roci={"bin": "/tmp/roci", "version": "0.0.1",
              "revision": None},
        inputs={"staging_manifest_sha256": "abc"},
        **kwargs)


def case_record(result, case_id):
    return next(case for case in result["cases"]
                if case["case_id"] == case_id)


class DeriveTest(unittest.TestCase):
    def test_sections_sides_and_reproducible_ids(self):
        accepted, staged = corpora()
        cases, missing = derive_cases(
            manifest(), accepted, staged, SEED)
        by_id = {case["case_id"]: case for case in cases}
        self.assertIn("upgrade-43-svc-alpha-get-recorded", by_id)
        self.assertIn("upgrade-43-svc-alpha-get-validation", by_id)
        self.assertEqual(
            by_id["upgrade-43-svc-alpha-get-recorded"]["sides"],
            ["supported", "candidate", "roci"])
        self.assertEqual(
            by_id["upgrade-43-svc-beta-create-recorded"]["section"],
            "new")
        self.assertEqual(
            by_id["upgrade-43-svc-beta-create-recorded"]["sides"],
            ["candidate", "roci"])
        self.assertEqual(
            by_id["upgrade-43-svc-gamma-get-recorded"]["section"],
            "removed")
        self.assertEqual(
            by_id["upgrade-43-svc-gamma-get-recorded"]["sides"],
            ["supported", "roci"])
        # Validation drops the first option; matching fixture steps.
        validation = by_id["upgrade-43-svc-alpha-get-validation"]
        self.assertEqual(validation["argv"], ["svc", "alpha", "get"])
        self.assertEqual(validation["steps"],
                         by_id["upgrade-43-svc-alpha-get-recorded"]
                         ["steps"])
        # Unsupported added command: explicit missing recorded case,
        # validation probe still derived from the command words.
        self.assertEqual(len(missing), 1)
        self.assertEqual(missing[0]["side"], "candidate")
        self.assertIn("unsupported", missing[0]["reason"])
        self.assertIn("upgrade-43-svc-custom-create-validation",
                      by_id)
        # Same seed and inputs derive identical cases.
        again, again_missing = derive_cases(
            manifest(), accepted, staged, SEED)
        self.assertEqual(cases, again)
        self.assertEqual(missing, again_missing)

    def test_unknown_command_rejected(self):
        accepted, staged = corpora()
        with self.assertRaises(upgrade_report.UpgradeReportError):
            derive_cases(manifest(), accepted, staged, SEED,
                         commands=["svc nope get"])


class CompareTest(unittest.TestCase):
    def test_each_class(self):
        base = outcome()
        self.assertEqual(compare_outcomes(base, outcome())["status"],
                         "equal")
        self.assertEqual(
            compare_outcomes(base, outcome(exit_code=1))["classes"],
            ["status"])
        self.assertEqual(
            compare_outcomes(base, outcome(stdout="other\n"))
            ["classes"], ["output"])
        changed = outcome()
        changed["requests"] = [dict(changed["requests"][0],
                                    path="/other")]
        self.assertEqual(compare_outcomes(base, changed)["classes"],
                         ["signed-request"])
        self.assertEqual(
            compare_outcomes(base, outcome(files={
                "out.txt": {"sha256": "x", "bytes": 1}}))["classes"],
            ["file"])
        validation = outcome(exit_code=1, stdout="",
                             stderr="missing option\n", requests=[])
        classes = compare_outcomes(base, validation)["classes"]
        self.assertIn("validation-order", classes)
        other_validation = outcome(
            exit_code=1, stdout="", stderr="unknown option\n",
            requests=[])
        self.assertEqual(
            compare_outcomes(validation, other_validation)
            ["classes"], ["output", "validation-order"])


class ReportTest(unittest.TestCase):
    def test_equivalent_references_empty_semantic_diff(self):
        result = report()
        self.assertEqual(result["semantic_diff"], [])
        self.assertEqual(result["totals"]["semantic_differences"], 0)
        # New/removed are separate; only the unsupported added
        # command lacks evidence.
        self.assertEqual(result["new_commands"],
                         ["svc beta create", "svc custom create"])
        self.assertEqual(result["removed_commands"],
                         ["svc gamma get"])
        self.assertFalse(result["complete"])
        self.assertEqual(result["totals"]["missing_evidence"], 1)
        self.assertEqual(result["seed"], SEED)
        self.assertEqual(result["candidate"]["oci_cli"], "1.1.0")

    def test_injected_changes_attributed_to_right_pair(self):
        for kind, expected in (
                ("output", ["output"]),
                ("request", ["signed-request"]),
                ("validation",
                 ["status", "output", "validation-order",
                  "signed-request"]),
                ("file", ["file"])):
            result = report(injections=[("candidate", kind)])
            for case in result["cases"]:
                if case["section"] != "common":
                    continue
                pairs = case["pairs"]
                self.assertEqual(
                    pairs["supported_vs_candidate"]["classes"],
                    expected, (kind, case["case_id"]))
                self.assertEqual(
                    pairs["roci_vs_candidate"]["classes"], expected,
                    (kind, case["case_id"]))
                self.assertEqual(
                    pairs["roci_vs_supported"]["status"], "equal",
                    (kind, case["case_id"]))
            self.assertTrue(all(
                entry["classes"] == expected
                for entry in result["semantic_diff"]))
            self.assertEqual(result["injections"],
                             [{"side": "candidate", "kind": kind}])

    def test_failed_replay_is_missing_evidence_not_a_diff(self):
        def runner(side, case):
            if side == "candidate" \
                    and case["command"] == "svc alpha get" \
                    and case["variant"] == "recorded":
                raise ReplayFailure("replay timed out after 60s")
            return outcome()
        result = report(runner=runner)
        case = case_record(result, "upgrade-43-svc-alpha-get-recorded")
        self.assertEqual(
            case["pairs"]["supported_vs_candidate"]["status"],
            "missing-evidence")
        self.assertEqual(case["pairs"]["roci_vs_candidate"]
                         ["status"], "missing-evidence")
        # The remaining pair is still compared.
        self.assertEqual(case["pairs"]["roci_vs_supported"]
                         ["status"], "equal")
        self.assertEqual(result["semantic_diff"], [])
        reasons = [item["reason"]
                   for item in result["missing_evidence"]]
        self.assertTrue(any("timed out" in reason
                            for reason in reasons))
        self.assertFalse(result["complete"])

    def test_injected_replay_failure(self):
        result = report(replay_failures=[("supported",
                                          "svc alpha get")])
        case = case_record(result,
                           "upgrade-43-svc-alpha-get-validation")
        self.assertEqual(
            case["pairs"]["supported_vs_candidate"]["status"],
            "missing-evidence")
        self.assertEqual(result["injected_replay_failures"],
                         [{"side": "supported",
                           "command": "svc alpha get"}])

    def test_attention_distinguishes_upgrade_from_preexisting(self):
        def runner(side, case):
            if side == "candidate" \
                    and case["variant"] == "recorded":
                return outcome(stdout="candidate\n")
            if side == "roci":
                changed = outcome()
                changed["requests"] = [dict(
                    changed["requests"][0],
                    headers={"accept": "application/json",
                             "opc-retry-token": "{present}"})]
                return changed
            return outcome()
        result = report(runner=runner,
                        commands=["svc alpha get"])
        reasons = result["attention"][0]["reasons"]
        self.assertTrue(any("upgrade:" in reason
                            and "output" in reason
                            for reason in reasons), reasons)
        self.assertTrue(any("pre-existing:" in reason
                            and "signed-request" in reason
                            for reason in reasons), reasons)
        self.assertEqual(
            [entry["classes"] for entry in result["semantic_diff"]],
            [["output"]])

    def test_recorded_expectation_matches(self):
        result = report(commands=["svc alpha get"])
        case = case_record(result, "upgrade-43-svc-alpha-get-recorded")
        self.assertTrue(all(case["recorded_matches"]["supported"]
                            .values()))
        # Candidate outcome equals the accepted stdout, not staged.
        self.assertFalse(case["recorded_matches"]["candidate"]
                         ["stdout"])
        self.assertTrue(case["recorded_matches"]["roci"]["stdout"])
        self.assertFalse(
            case["recorded_matches"]["roci_vs_staged"]["stdout"])

    def test_rendering_and_no_credentials(self):
        identifiers = credential_identifiers(SEED)
        result = report()
        text = render_text(result) + render_markdown(result) \
            + json.dumps(result)
        for value in identifiers.values():
            self.assertNotIn(value, text)
        self.assertIn("svc beta create", render_markdown(result))
        self.assertIn("missing evidence", render_text(result))


class KeyTest(unittest.TestCase):
    def test_generate_parse_sign_verify(self):
        pem, modulus, exponent, private = generate_key(512)
        self.assertEqual(parse_key(pem), (modulus, exponent))
        message = b"date: today\n(request-target): get /things\n" \
                  b"host: 127.0.0.1:1"
        digest = hashlib.sha256(message).digest()
        tail = upgrade_report._SHA256_DIGEST_INFO + digest
        size = (modulus.bit_length() + 7) // 8
        encoded = b"\x00\x01" + b"\xff" * (size - len(tail) - 3) \
            + b"\x00" + tail
        signature = pow(int.from_bytes(encoded, "big"), private,
                        modulus).to_bytes(size, "big")
        import base64
        headers = {
            "date": "today", "host": "127.0.0.1:1",
            "authorization": 'Signature version="1",'
            'keyId="tenancy/user/fingerprint",'
            'algorithm="rsa-sha256",'
            'headers="date (request-target) host",'
            f'signature="{base64.b64encode(signature).decode()}"',
        }
        record = signature_record(headers, "GET", "/things",
                                  modulus, exponent)
        self.assertTrue(record["valid"])
        self.assertTrue(record["key_id_present"])
        self.assertNotIn("tenancy", json.dumps(record))
        headers["host"] = "127.0.0.1:2"
        self.assertFalse(signature_record(
            headers, "GET", "/things", modulus, exponent)["valid"])


class ReplayTest(unittest.TestCase):
    def test_loopback_replay_isolated_home_and_scrubbing(self):
        identifiers = credential_identifiers(SEED)
        pem, _n, _e, _d = generate_key(512)
        with tempfile.TemporaryDirectory() as base:
            fake = Path(base) / "fake-cli"
            fake.write_text(
                "#!/usr/bin/env python3\n"
                "import os, sys, urllib.request\n"
                "endpoint = sys.argv[sys.argv.index('--endpoint')"
                " + 1]\n"
                "assert endpoint.startswith('http://127.0.0.1:')\n"
                "config = open(os.path.join(os.environ['HOME'],"
                " '.oci', 'config')).read()\n"
                "request = urllib.request.Request(\n"
                "    endpoint + '/things?compartmentId=example',\n"
                "    headers={'Authorization': 'Signature '\n"
                "             'algorithm=\"rsa-sha256\",'\n"
                "             'headers=\"date (request-target) host\",'\n"
                "             'keyId=\"x/y/z\",signature=\"AAAA\"',\n"
                "             'opc-retry-token': 'random-token'})\n"
                "print(urllib.request.urlopen(request).read()"
                ".decode())\n"
                "print(os.environ['HOME'])\n"
                "print([line for line in config.splitlines()\n"
                "       if line.startswith('tenancy=')][0])\n"
                "open('output.txt', 'w').write('done\\n')\n",
                encoding="utf-8")
            fake.chmod(fake.stat().st_mode | stat.S_IEXEC)
            case = {"argv": ["svc", "alpha", "get",
                             "--compartment-id", "example"],
                    "steps": [{"reply": {"id": "example"}}]}
            result = replay(fake, case, private_key=pem,
                            identifiers=identifiers, timeout=30)
        self.assertEqual(result["exit_code"], 0)
        self.assertIn('"id": "example"', result["stdout"])
        self.assertIn("{home}", result["stdout"])
        self.assertIn("tenancy={tenancy}", result["stdout"])
        for value in identifiers.values():
            self.assertNotIn(value, json.dumps(result))
        self.assertEqual(result["requests"][0]["method"], "GET")
        self.assertEqual(
            result["requests"][0]["headers"]["opc-retry-token"],
            "{present}")
        self.assertFalse(
            result["requests"][0]["signature"]["valid"])
        self.assertIn("output.txt", result["files"])

    def test_endpoint_in_argv_and_missing_binary_are_missing(self):
        pem, _n, _e, _d = generate_key(512)
        identifiers = credential_identifiers(SEED)
        with self.assertRaises(ReplayFailure):
            replay("/bin/true",
                   {"argv": ["svc", "get", "--endpoint",
                             "https://example.invalid"],
                    "steps": []},
                   private_key=pem, identifiers=identifiers)
        with self.assertRaises(ReplayFailure):
            replay("/nonexistent/cli",
                   {"argv": ["svc", "get"], "steps": []},
                   private_key=pem, identifiers=identifiers)


class MainTest(unittest.TestCase):
    def test_main_requires_candidate_or_equivalent(self):
        with redirect_stdout(io.StringIO()), \
                redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit):
                main([])

    def test_inject_change_marks_outcome(self):
        changed = inject_change(outcome(), "output")
        self.assertEqual(changed["injected"], "output")
        self.assertIn("injected", changed["stdout"])


if __name__ == "__main__":
    unittest.main()
