"""Tests for candidate_generation.py; run:
python3 -m unittest discover -s scripts -p 'test_candidate_generation.py'

Synthetic diffs and corpus only: no environment is provisioned, no
leaf command runs and no network is used. Candidate generation is
exercised through a fake runner standing in for the candidate
environment's explicit interpreter (inventory extraction plus the
generation worker), including a forced generator failure.
"""

import hashlib
import io
import json
import tempfile
import unittest
import zlib
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import candidate_generation
import publish_cases
from candidate_generation import (
    CandidateGenerationError,
    classify,
    combine_diffs,
    compare_staging,
    main,
    stage_candidate,
    verify_staging,
)
from reference_versions import ReferenceVersions

ACCEPTED = ReferenceVersions(python="3.12", oci_cli="1.0.0",
                             sdk="2.0.0")
CANDIDATE = ReferenceVersions(python="3.12", oci_cli="1.1.0",
                              sdk="2.1.0")
HEADER = "command\tkind\tcallback\tspec\tclient\toperation\tverb" \
         "\tresponse\treason\n"


def row(command, kind="generated", verb="GET", operation="op"):
    return {"command": command, "kind": kind,
            "callback": f"mod.{operation}", "spec": "svc",
            "client": "svc", "operation": operation, "verb": verb,
            "response": "Thing", "reason": "direct"
            if kind == "generated" else "custom callback"}


def inventory_text(rows):
    fields = ("command", "kind", "callback", "spec", "client",
              "operation", "verb", "response", "reason")
    return HEADER + "".join(
        "\t".join(record[field] for field in fields) + "\n"
        for record in sorted(rows, key=lambda r: r["command"]))


def pair(command, method="GET", marker="accepted"):
    operation = {"method": method, "name": "op", "marker": marker}
    case = {"argv": command.split() + ["--marker", marker],
            "request": {"method": method, "path": "/things"},
            "stdout": "", "stderr": "", "exitCode": 0,
            "id": "generated-" + "-".join(command.split())}
    return operation, case


def tsv(records):
    return "".join(
        f"{command}\t{json.dumps(value, separators=(',', ':'))}\n"
        for command, value in sorted(records.items()))


def write_shared(root, kind, service, records):
    path = root / "data" / kind / f"{service}.zlib"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(zlib.compress(json.dumps(
        records, separators=(",", ":"), sort_keys=True).encode(), 9))


class Fixture:
    """Mini accepted corpus plus matching inventory/option diffs."""

    ACCEPTED_ROWS = [
        row("svc alpha get", operation="get_alpha"),
        row("svc delta list", operation="list_delta"),
        row("svc gamma get", operation="get_gamma"),
        row("svc manual get", kind="custom", verb="",
            operation="manual_get"),
        row("svc ops get", operation="get_ops"),
    ]
    CANDIDATE_ROWS = [
        row("svc alpha get", operation="get_alpha"),
        row("svc beta create", verb="POST", operation="create_beta"),
        row("svc custom create", kind="custom", verb="",
            operation="custom_create"),
        row("svc delta list", operation="list_delta"),
        row("svc gap get", operation="get_gap"),
        row("svc manual get", kind="custom", verb="",
            operation="manual_get"),
        row("svc ops get", operation="get_ops"),
    ]

    def __init__(self, base):
        self.root = Path(base) / "repo"
        (self.root / "data").mkdir(parents=True)
        (self.root / "tests" / "cases").mkdir(parents=True)
        (self.root / "target").mkdir()
        self.candidate_inventory = Path(base) / "candidate.tsv"
        self.candidate_inventory.write_text(
            inventory_text(self.CANDIDATE_ROWS))
        accepted_inventory = inventory_text(self.ACCEPTED_ROWS)
        (self.root / "data" / "inventory.tsv").write_text(
            accepted_inventory)
        operations, cases = {}, {}
        for command in ("svc alpha get", "svc delta list",
                        "svc gamma get", "svc manual get",
                        "svc ops get"):
            operations[command], cases[command] = pair(command)
        (self.root / "data" / "generated.tsv").write_text(
            tsv(operations))
        (self.root / "tests" / "generated.tsv").write_text(tsv(cases))
        (self.root / "data" / "gaps.tsv").write_text("")
        (self.root / "data" / "custom-routes.txt").write_text(
            "svc manual get\n")
        (self.root / "data" / "operations.json").write_text(
            json.dumps({"svc ops get": {"method": "GET"},
                        "svc hand-added get": {"method": "GET"}})
            + "\n")
        (self.root / "data" / "custom.tsv").write_text(
            "count\tbehavior\tcommand\tdelegates\n"
            "1\tcallback\tsvc gamma get\t[]\n")
        (self.root / "data" / "error-only.tsv").write_text("")
        (self.root / "tests" / "cases" / "manifest.json").write_text(
            json.dumps([{"key": "svc gamma get", "kind": "leaf",
                         "cases": "gamma.json"}]))
        accepted_leaves = [record["command"]
                           for record in self.ACCEPTED_ROWS]
        for kind in ("parameters", "help", "templates"):
            write_shared(self.root, kind, "svc",
                         {command: {"accepted": True}
                          for command in accepted_leaves})
        added = [record for record in self.CANDIDATE_ROWS
                 if record["command"] in (
                     "svc beta create", "svc custom create",
                     "svc gap get")]
        removed = [record for record in self.ACCEPTED_ROWS
                   if record["command"] == "svc gamma get"]
        self.inventory_diff = {
            "schema_version": 1, "kind": "inventory-diff",
            "accepted": {"python": "3.12.3", "oci_cli": "1.0.0",
                         "sdk": "2.0.0",
                         "inventory_sha256": hashlib.sha256(
                             accepted_inventory.encode()).hexdigest()},
            "candidate": {"python": "3.12.3", "oci_cli": "1.1.0",
                          "sdk": "2.1.0",
                          "inventory": str(self.candidate_inventory),
                          "inventory_sha256": hashlib.sha256(
                              self.candidate_inventory
                              .read_bytes()).hexdigest()},
            "totals": {"accepted": 5, "candidate": 7, "added": 3,
                       "removed": 1, "rerouted": 0, "unchanged": 4},
            "added": added, "removed": removed, "rerouted": [],
        }
        changed = [{
            "command": command,
            "semantic_changes": [{"parameter": "extra",
                                  "change": "added"}],
            "help_changes": [], "incomparable": [],
        } for command in ("svc alpha get", "svc manual get",
                          "svc ops get")]
        self.option_diff = {
            "schema_version": 1, "kind": "option-diff",
            "complete": True,
            "accepted": {"python": "3.12.3", "oci_cli": "1.0.0",
                         "sdk": "2.0.0"},
            "candidate": {"python": "3.12.3", "oci_cli": "1.1.0",
                          "sdk": "2.1.0"},
            "totals": {"semantic_changed_commands": 3,
                       "help_only_changed_commands": 0},
            "added_commands": [{"command": record["command"],
                                "parameters": []} for record in added],
            "removed_commands": [{"command": "svc gamma get",
                                  "parameters": []}],
            "commands": changed,
        }
        self.inventory_diff_path = Path(base) / "inventory-diff.json"
        self.option_diff_path = Path(base) / "option-diff.json"
        self.inventory_diff_path.write_text(
            json.dumps(self.inventory_diff))
        self.option_diff_path.write_text(json.dumps(self.option_diff))
        self.venv = Path(base) / "candidate-venv"
        self.fail_worker = False
        self.commands = []

    def accepted_digests(self):
        return {str(path.relative_to(self.root)):
                hashlib.sha256(path.read_bytes()).hexdigest()
                for path in sorted(self.root.rglob("*"))
                if path.is_file() and "target" not in path.parts}

    def runner(self, command, env):
        self.commands.append(command)
        if any(part.endswith("inventory.py") for part in command):
            output = Path(command[command.index("--output") + 1])
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_bytes(self.candidate_inventory.read_bytes())
            metadata = Path(
                command[command.index("--metadata-output") + 1])
            metadata.write_text(json.dumps({
                "schema_version": 1, "kind": "command-inventory",
                "python": "3.12.3", "oci_cli": "1.1.0",
                "sdk": "2.1.0", "commands": 7,
                "interpreter": command[0]}))
            return 0, "", ""
        request = json.loads(Path(command[-1]).read_text())
        staging = Path(request["staging_dir"])
        if self.fail_worker:
            (staging / "candidate-generated.json").write_text(
                '{"partial": true}\n')
            return 1, "", "generator exploded"
        results = {}
        for selected in request["selected"]:
            command_name = selected["command"]
            if command_name == "svc gap get":
                results[command_name] = "callback"
            else:
                method = "POST" if command_name.endswith("create") \
                    else "GET"
                results[command_name] = list(pair(
                    command_name, method=method, marker="candidate"))
        (staging / "candidate-generated.json").write_text(
            json.dumps(results, sort_keys=True))
        leaves = [record["command"] for record in self.CANDIDATE_ROWS]
        for kind in ("parameters", "help", "templates"):
            write_shared(staging, kind, "svc",
                         {command: {"candidate": True}
                          for command in leaves})
        (staging / "analysis.json").write_text(json.dumps({
            command: {"targets": [], "actions": ["invoke"]}
            for command in request["analyze"]}))
        if request["operations"]:
            path = staging / "data" / "operations.json"
            path.write_text(json.dumps(
                {"svc ops get": {"method": "GET",
                                 "marker": "candidate"}}) + "\n")
        return 0, "", ""

    def stage(self, staging_dir):
        return stage_candidate(
            accepted=ACCEPTED, candidate=CANDIDATE,
            candidate_venv=self.venv,
            inventory_diff=self.inventory_diff,
            option_diff=self.option_diff,
            inventory_diff_path=self.inventory_diff_path,
            option_diff_path=self.option_diff_path,
            staging_dir=staging_dir, root=self.root,
            runner=self.runner,
            gate=lambda venv, versions: {
                "actual": {"python": "3.12.3",
                           "distributions": {"oci-cli": "1.1.0",
                                             "oci": "2.1.0"}}})


class CombineTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.fixture = Fixture(self.tmp.name)

    def combine(self, inventory=None, option=None):
        return combine_diffs(
            inventory or self.fixture.inventory_diff,
            option or self.fixture.option_diff, ACCEPTED, CANDIDATE)

    def test_combines_added_removed_and_option_changed(self):
        affected = self.combine()
        self.assertEqual(
            affected["svc beta create"]["categories"], ["added"])
        self.assertEqual(
            affected["svc gamma get"]["categories"], ["removed"])
        self.assertEqual(
            affected["svc alpha get"]["categories"],
            ["option-changed"])
        self.assertEqual(
            affected["svc alpha get"]["option_changes"]["semantic"],
            [{"parameter": "extra", "change": "added"}])

    def test_disagreeing_diffs_rejected(self):
        option = json.loads(json.dumps(self.fixture.option_diff))
        option["added_commands"] = option["added_commands"][:1]
        with self.assertRaises(CandidateGenerationError):
            self.combine(option=option)

    def test_incomplete_option_diff_rejected(self):
        option = json.loads(json.dumps(self.fixture.option_diff))
        option["complete"] = False
        with self.assertRaises(CandidateGenerationError):
            self.combine(option=option)

    def test_wrong_pair_rejected(self):
        inventory = json.loads(json.dumps(
            self.fixture.inventory_diff))
        inventory["candidate"]["oci_cli"] = "9.9.9"
        with self.assertRaises(CandidateGenerationError):
            self.combine(inventory=inventory)


class StageTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.fixture = Fixture(self.tmp.name)
        self.staging = self.fixture.root / "target" / "staging"

    def test_stages_added_changed_removed_manual_unsupported(self):
        before = self.fixture.accepted_digests()
        manifest = self.fixture.stage(self.staging)
        self.assertEqual(self.fixture.accepted_digests(), before)
        totals = manifest["totals"]
        self.assertEqual(
            (totals["affected"], totals["added"],
             totals["removed"], totals["option_changed"],
             totals["attempted"], totals["published"],
             totals["gaps"], totals["manual"],
             totals["unsupported"]),
            (7, 3, 1, 3, 3, 2, 1, 2, 1))
        self.assertEqual(manifest["manual_routes"],
                         ["svc manual get", "svc ops get"])
        self.assertEqual(
            [entry["command"] for entry in manifest["unsupported"]],
            ["svc custom create"])
        operations = (self.staging / "data/generated.tsv") \
            .read_text()
        cases = (self.staging / "tests/generated.tsv").read_text()
        gaps = (self.staging / "data/gaps.tsv").read_text()
        # Added + changed published as pairs; untouched carried.
        self.assertIn("svc beta create\t", operations)
        self.assertIn("svc beta create\t", cases)
        self.assertIn('"marker":"candidate"', operations)
        self.assertIn("svc delta list\t", operations)
        # Manual records kept byte-for-byte, not regenerated.
        accepted_operations = (
            self.fixture.root / "data/generated.tsv").read_text()
        for command in ("svc manual get", "svc ops get"):
            line = next(line for line in
                        accepted_operations.splitlines()
                        if line.startswith(command + "\t"))
            self.assertIn(line, operations)
        # Unsupported and generator-gap commands carry gaps only.
        self.assertNotIn("svc custom create\t", operations)
        self.assertIn("svc custom create\t", gaps)
        self.assertIn("svc gap get\t", gaps)
        # Removed route absent from every staged record.
        for text in (operations, cases, gaps,
                     (self.staging / "data/inventory.tsv")
                     .read_text(),
                     (self.staging / "data/commands.txt")
                     .read_text()):
            self.assertNotIn("svc gamma get", text)
        for kind in ("parameters", "help", "templates"):
            records = json.loads(zlib.decompress(
                (self.staging / "data" / kind / "svc.zlib")
                .read_bytes()))
            self.assertNotIn("svc gamma get", records)
            self.assertIn("svc beta create", records)
        removal = manifest["removals"][0]
        self.assertEqual(removal["command"], "svc gamma get")
        shared = {entry["record"]: entry
                  for entry in removal["shared_records"]}
        for record in ("inventory", "command-list",
                       "generated-operation", "generated-case",
                       "parameters", "help", "templates"):
            self.assertEqual(shared[record]["action"], "remove",
                             record)
            self.assertTrue(shared[record]["accepted_present"])
            self.assertFalse(shared[record]["candidate_present"])
        self.assertEqual(shared["custom-queue"]["action"], "review")
        self.assertEqual(shared["manifest-case"]["action"],
                         "manual-review")
        staged_operations = json.loads(
            (self.staging / "data/operations.json").read_text())
        self.assertEqual(
            staged_operations["svc ops get"]["marker"], "candidate")
        self.assertIn("svc hand-added get", staged_operations)
        self.assertTrue(
            manifest["correspondence"]
            ["operation_case_keys_equal"])
        self.assertEqual(verify_staging(self.staging)["totals"],
                         totals)
        # Explicit candidate environment/version metadata.
        self.assertEqual(manifest["candidate"]["oci_cli"], "1.1.0")
        self.assertEqual(manifest["candidate"]["venv"],
                         str(self.fixture.venv.resolve()))
        self.assertTrue(all(
            command[0].endswith("bin/python")
            for command in self.fixture.commands))

    def test_repeat_staging_matches_by_normalized_digests(self):
        self.fixture.stage(self.staging)
        second = self.fixture.root / "target" / "staging-2"
        self.fixture.stage(second)
        comparison = compare_staging(self.staging, second)
        self.assertTrue(comparison["equal"], comparison)

    def test_generator_failure_discards_staging(self):
        before = self.fixture.accepted_digests()
        self.fixture.fail_worker = True
        with self.assertRaises(CandidateGenerationError):
            self.fixture.stage(self.staging)
        self.assertFalse(self.staging.exists())
        leftovers = [path.name for path in
                     self.staging.parent.iterdir()
                     if "tmp" in path.name]
        self.assertEqual(leftovers, [])
        self.assertEqual(self.fixture.accepted_digests(), before)

    def test_partial_and_tampered_staging_rejected(self):
        partial = self.fixture.root / "target" / "partial"
        partial.mkdir(parents=True)
        (partial / "candidate-generated.json").write_text("{}\n")
        with self.assertRaises(CandidateGenerationError):
            verify_staging(partial)
        self.fixture.stage(self.staging)
        with (self.staging / "data/gaps.tsv").open("a") as handle:
            handle.write("svc extra get\t\"gap\"\n")
        with self.assertRaises(CandidateGenerationError):
            verify_staging(self.staging)

    def test_staging_inside_corpus_and_existing_output_refused(self):
        with self.assertRaises(CandidateGenerationError):
            self.fixture.stage(self.fixture.root / "data" / "staging")
        self.staging.mkdir(parents=True)
        (self.staging / "stale").write_text("stale\n")
        with self.assertRaises(CandidateGenerationError):
            self.fixture.stage(self.staging)


class PublishCasesTest(unittest.TestCase):
    def test_publish_to_explicit_destinations(self):
        with tempfile.TemporaryDirectory() as base:
            root = Path(base)
            results = {"svc alpha get": list(pair("svc alpha get")),
                       "svc gap get": "callback"}
            operations, cases, gaps = publish_cases.publish(
                results, root / "ops.tsv", root / "cases.tsv",
                root / "gaps.tsv")
            self.assertEqual(set(operations), {"svc alpha get"})
            self.assertEqual(set(cases), {"svc alpha get"})
            self.assertEqual(gaps, {"svc gap get": "callback"})
            self.assertIn("svc alpha get\t",
                          (root / "ops.tsv").read_text())

    def test_publish_rejects_mismatched_pair(self):
        operation, case = pair("svc alpha get")
        case["exitCode"] = 1
        with self.assertRaises(AssertionError):
            publish_cases.split_results(
                {"svc alpha get": [operation, case]})


class MainTest(unittest.TestCase):
    def test_main_requires_explicit_candidate(self):
        with redirect_stdout(io.StringIO()), \
                redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit):
                main([])

    def test_verify_mode_rejects_partial(self):
        with tempfile.TemporaryDirectory() as base:
            with redirect_stdout(io.StringIO()), \
                    redirect_stderr(io.StringIO()):
                code = main(["--verify-staging", base])
            self.assertEqual(code, 2)


if __name__ == "__main__":
    unittest.main()
