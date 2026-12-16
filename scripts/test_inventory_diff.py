"""Tests for inventory_diff.py; run:
python3 -m unittest discover -s scripts -p 'test_inventory_diff.py'

Synthetic inventories only: no environment is provisioned, no leaf
command runs and no network is used. Extraction is exercised through
a fake runner standing in for each side's explicit interpreter.
"""

import io
import json
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import inventory_diff
from inventory_diff import (
    InventoryDiffError,
    compare_files,
    compare_inventories,
    extract_inventory,
    main,
    parse_inventory,
    render_text,
)
from reference_versions import ReferenceVersions

HEADER = "\t".join(inventory_diff.FIELDS)

ACCEPTED_ROWS = [
    "compute instance list\tgenerated\tservices.compute.generated."
    "compute_cli.list_instances\tcompute\tcompute\tlist_instances\t"
    "GET\tInstanceCollection\tdirect",
    "iam user get\tgenerated\tservices.iam.generated.iam_cli."
    "get_user\tiam\tiam\tget_user\tGET\tUser\tdirect",
    "iam user list\tgenerated\tservices.iam.generated.iam_cli."
    "list_users\tiam\tiam\tlist_users\tGET\tUserCollection\tdirect",
    "network vcn create\tgenerated\tservices.core.generated."
    "core_cli.create_vcn\tcore\tvirtual_network\tcreate_vcn\tPOST\t"
    "Vcn\tdirect",
    "os bucket list\tcustom\tservices.object_storage.custom."
    "bucket.list_buckets\tobject_storage\tobject_storage\t"
    "list_buckets\tGET\tBucketCollection\tcustom SDK call",
]

# Reordered relative to ACCEPTED_ROWS, with:
# - `iam user get` removed and the similarly named
#   `iam user list-all` added (no rename may be inferred),
# - a whole new service `newservice widget create` added,
# - `compute instance list` rerouted to a custom callback/client.
CANDIDATE_ROWS = [
    "os bucket list\tcustom\tservices.object_storage.custom."
    "bucket.list_buckets\tobject_storage\tobject_storage\t"
    "list_buckets\tGET\tBucketCollection\tcustom SDK call",
    "newservice widget create\tgenerated\tservices.newservice."
    "generated.newservice_cli.create_widget\tnewservice\t"
    "newservice\tcreate_widget\tPOST\tWidget\tdirect",
    "iam user list-all\tgenerated\tservices.iam.generated.iam_cli."
    "list_all_users\tiam\tiam\tlist_all_users\tGET\t"
    "UserCollection\tdirect",
    "compute instance list\tcustom\tservices.compute.custom."
    "instance.list_instances\tcompute\tcompute_client\t"
    "list_instances_v2\tPOST\tInstanceCollection\tcustom SDK call",
    "network vcn create\tgenerated\tservices.core.generated."
    "core_cli.create_vcn\tcore\tvirtual_network\tcreate_vcn\tPOST\t"
    "Vcn\tdirect",
    "iam user list\tgenerated\tservices.iam.generated.iam_cli."
    "list_users\tiam\tiam\tlist_users\tGET\tUserCollection\tdirect",
]

ACCEPTED_META = {"python": "3.12.3", "oci_cli": "1.0.0", "sdk": "2.0.0"}
CANDIDATE_META = {"python": "3.12.3", "oci_cli": "1.1.0",
                  "sdk": "2.1.0"}
ACCEPTED_VERSIONS = ReferenceVersions(
    python="3.12", oci_cli="1.0.0", sdk="2.0.0")
CANDIDATE_VERSIONS = ReferenceVersions(
    python="3.12", oci_cli="1.1.0", sdk="2.1.0")


def inventory_text(rows):
    return HEADER + "\n" + "\n".join(rows) + "\n"


class CompareTest(unittest.TestCase):
    def setUp(self):
        self.accepted = parse_inventory(inventory_text(ACCEPTED_ROWS))
        self.candidate = parse_inventory(
            inventory_text(CANDIDATE_ROWS))
        self.diff = compare_inventories(
            self.accepted, self.candidate,
            ACCEPTED_META, CANDIDATE_META)

    def test_additions_removals_reroute_and_totals(self):
        self.assertEqual(self.diff["schema_version"], 1)
        self.assertEqual(self.diff["kind"], "inventory-diff")
        self.assertEqual(self.diff["accepted"], ACCEPTED_META)
        self.assertEqual(self.diff["candidate"], CANDIDATE_META)
        self.assertEqual(self.diff["totals"], {
            "accepted": 5, "candidate": 6, "added": 2,
            "removed": 1, "rerouted": 1, "unchanged": 3})
        self.assertEqual(
            [row["command"] for row in self.diff["added"]],
            ["iam user list-all", "newservice widget create"])
        self.assertEqual(
            [row["command"] for row in self.diff["removed"]],
            ["iam user get"])
        # Full route metadata travels with added/removed records.
        self.assertEqual(self.diff["added"][1]["operation"],
                         "create_widget")
        self.assertEqual(self.diff["removed"][0]["verb"], "GET")
        rerouted = self.diff["rerouted"][0]
        self.assertEqual(rerouted["command"], "compute instance list")
        self.assertEqual(
            sorted(rerouted["changes"]),
            ["callback", "client", "kind", "operation", "reason",
             "verb"])
        self.assertEqual(rerouted["changes"]["verb"],
                         {"accepted": "GET", "candidate": "POST"})
        self.assertEqual(rerouted["accepted"]["spec"], "compute")
        self.assertEqual(rerouted["candidate"]["client"],
                         "compute_client")
        # Unchanged route fields are not reported as changes.
        self.assertNotIn("spec", rerouted["changes"])
        self.assertNotIn("response", rerouted["changes"])

    def test_no_rename_inference(self):
        # The similar added/removed pair stays an addition plus a
        # removal; nothing in the output pairs them as a rename.
        added = {row["command"] for row in self.diff["added"]}
        removed = {row["command"] for row in self.diff["removed"]}
        self.assertIn("iam user list-all", added)
        self.assertIn("iam user get", removed)
        self.assertNotIn("renamed", json.dumps(self.diff))

    def test_reordered_inputs_are_stable(self):
        shuffled = parse_inventory(inventory_text(
            list(reversed(CANDIDATE_ROWS))))
        again = compare_inventories(
            parse_inventory(inventory_text(
                list(reversed(ACCEPTED_ROWS)))),
            shuffled, ACCEPTED_META, CANDIDATE_META)
        self.assertEqual(
            json.dumps(self.diff, indent=2, sort_keys=True),
            json.dumps(again, indent=2, sort_keys=True))

    def test_self_diff_is_empty(self):
        diff = compare_inventories(
            self.accepted, dict(self.accepted),
            ACCEPTED_META, ACCEPTED_META)
        self.assertEqual(diff["totals"], {
            "accepted": 5, "candidate": 5, "added": 0,
            "removed": 0, "rerouted": 0, "unchanged": 5})
        self.assertEqual(diff["added"], [])
        self.assertEqual(diff["removed"], [])
        self.assertEqual(diff["rerouted"], [])

    def test_text_rendering(self):
        text = render_text(self.diff)
        self.assertIn("added 2, removed 1, rerouted 1, unchanged 3",
                      text)
        self.assertIn("+ newservice widget create", text)
        self.assertIn("- iam user get", text)
        self.assertIn("~ compute instance list", text)


class ParseTest(unittest.TestCase):
    def test_duplicate_paths_rejected(self):
        rows = ACCEPTED_ROWS + [ACCEPTED_ROWS[0]]
        with self.assertRaisesRegex(InventoryDiffError,
                                    "duplicate command path"):
            parse_inventory(inventory_text(rows))

    def test_empty_inventory_rejected(self):
        with self.assertRaisesRegex(InventoryDiffError,
                                    "no commands"):
            parse_inventory(HEADER + "\n")
        with self.assertRaisesRegex(InventoryDiffError, "header"):
            parse_inventory("")

    def test_malformed_rows_rejected(self):
        with self.assertRaisesRegex(InventoryDiffError, "header"):
            parse_inventory("command\tkind\nx y\tgenerated\n")
        with self.assertRaisesRegex(InventoryDiffError, "fields"):
            parse_inventory(HEADER + "\niam user list\tgenerated\n")
        with self.assertRaisesRegex(InventoryDiffError, "blank"):
            parse_inventory(
                inventory_text(ACCEPTED_ROWS) + "\n"
                + ACCEPTED_ROWS[0] + "\n")


class ExtractionTest(unittest.TestCase):
    """Failed extraction must never look like mass removal."""

    def extract(self, runner, versions=CANDIDATE_VERSIONS,
                stale=False):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        work = Path(tmp.name) / "work"
        if stale:
            work.mkdir(parents=True)
            (work / "candidate.tsv").write_text(
                inventory_text(ACCEPTED_ROWS), encoding="utf-8")
            (work / "candidate.json").write_text(
                "{}", encoding="utf-8")
        return extract_inventory(
            "candidate", Path(tmp.name) / "venv", versions,
            ACCEPTED_VERSIONS, work, runner), work

    def test_failed_extraction_raises_and_drops_stale_output(self):
        def runner(command, env):
            return 1, "", "boom: service failed to load"
        with self.assertRaisesRegex(
                InventoryDiffError,
                "extraction failed.*must not be read as command "
                "removal"):
            self.extract(runner, stale=True)
        # The stale inventory from an earlier run is gone, so it
        # cannot be picked up as this run's candidate side.

    def test_success_without_output_raises(self):
        with self.assertRaisesRegex(InventoryDiffError,
                                    "left no inventory"):
            self.extract(lambda command, env: (0, "", ""))

    def test_empty_extraction_raises(self):
        def runner(command, env):
            output = Path(command[command.index("--output") + 1])
            metadata = Path(
                command[command.index("--metadata-output") + 1])
            output.write_text(HEADER + "\n", encoding="utf-8")
            metadata.write_text(json.dumps({
                "schema_version": 1, "kind": "command-inventory",
                "python": "3.12.3", "oci_cli": "1.1.0",
                "sdk": "2.1.0", "commands": 0}), encoding="utf-8")
            return 0, "", ""
        with self.assertRaisesRegex(InventoryDiffError, "no commands"):
            self.extract(runner)

    def test_metadata_version_mismatch_raises(self):
        def runner(command, env):
            output = Path(command[command.index("--output") + 1])
            metadata = Path(
                command[command.index("--metadata-output") + 1])
            output.write_text(inventory_text(CANDIDATE_ROWS),
                              encoding="utf-8")
            metadata.write_text(json.dumps({
                "schema_version": 1, "kind": "command-inventory",
                "python": "3.12.3", "oci_cli": "9.9.9",
                "sdk": "2.1.0", "commands": len(CANDIDATE_ROWS)}),
                encoding="utf-8")
            return 0, "", ""
        with self.assertRaisesRegex(InventoryDiffError,
                                    "not the gated"):
            self.extract(runner)

    def test_successful_extraction_uses_explicit_interpreter(self):
        seen = {}

        def runner(command, env):
            seen["command"] = command
            seen["env"] = env
            output = Path(command[command.index("--output") + 1])
            metadata = Path(
                command[command.index("--metadata-output") + 1])
            output.write_text(inventory_text(CANDIDATE_ROWS),
                              encoding="utf-8")
            metadata.write_text(json.dumps({
                "schema_version": 1, "kind": "command-inventory",
                **CANDIDATE_META, "commands": len(CANDIDATE_ROWS)}),
                encoding="utf-8")
            return 0, "", ""

        (rows, metadata), work = self.extract(runner)
        self.assertEqual(len(rows), len(CANDIDATE_ROWS))
        self.assertEqual(metadata["oci_cli"], "1.1.0")
        self.assertIn("inventory_sha256", metadata)
        command = seen["command"]
        self.assertTrue(command[0].endswith("venv/bin/python"))
        self.assertIn("--discover", command)
        self.assertEqual(
            command[command.index("--expect-oci-cli") + 1], "1.1.0")
        self.assertEqual(
            command[command.index("--expect-sdk") + 1], "2.1.0")
        self.assertNotIn("PYTHONPATH", seen["env"])
        self.assertNotIn("VIRTUAL_ENV", seen["env"])
        self.assertTrue(seen["env"]["HOME"].startswith(str(work)))


class FileModeTest(unittest.TestCase):
    def write_side(self, directory, name, rows, meta):
        inventory = Path(directory) / f"{name}.tsv"
        inventory.write_text(inventory_text(rows), encoding="utf-8")
        metadata = Path(directory) / f"{name}.json"
        metadata.write_text(json.dumps({
            "schema_version": 1, "kind": "command-inventory",
            **meta, "commands": len(rows)}), encoding="utf-8")
        return inventory, metadata

    def test_compare_files_with_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted, accepted_meta = self.write_side(
                tmp, "accepted", ACCEPTED_ROWS, ACCEPTED_META)
            candidate, candidate_meta = self.write_side(
                tmp, "candidate", CANDIDATE_ROWS, CANDIDATE_META)
            diff = compare_files(accepted, candidate,
                                 accepted_meta, candidate_meta)
            self.assertEqual(diff["totals"]["added"], 2)
            self.assertEqual(diff["candidate"], CANDIDATE_META)

    def test_metadata_count_mismatch_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted, accepted_meta = self.write_side(
                tmp, "accepted", ACCEPTED_ROWS, ACCEPTED_META)
            candidate, candidate_meta = self.write_side(
                tmp, "candidate", CANDIDATE_ROWS, CANDIDATE_META)
            record = json.loads(candidate_meta.read_text())
            record["commands"] = 999
            candidate_meta.write_text(json.dumps(record))
            with self.assertRaisesRegex(InventoryDiffError,
                                        "refusing to pair"):
                compare_files(accepted, candidate,
                              accepted_meta, candidate_meta)

    def test_main_file_mode_and_failed_side_writes_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted, accepted_meta = self.write_side(
                tmp, "accepted", ACCEPTED_ROWS, ACCEPTED_META)
            candidate, candidate_meta = self.write_side(
                tmp, "candidate", CANDIDATE_ROWS, CANDIDATE_META)
            out = io.StringIO()
            with redirect_stdout(out):
                code = main([
                    "--accepted-inventory", str(accepted),
                    "--candidate-inventory", str(candidate),
                    "--accepted-metadata", str(accepted_meta),
                    "--candidate-metadata", str(candidate_meta)])
            self.assertEqual(code, 0)
            self.assertEqual(json.loads(out.getvalue())
                             ["totals"]["rerouted"], 1)

            # A failed/empty candidate extraction: exit 2, and a
            # pre-existing output file is left exactly as it was.
            candidate.write_text(HEADER + "\n", encoding="utf-8")
            output = Path(tmp) / "diff.json"
            output.write_text("sentinel\n", encoding="utf-8")
            with redirect_stderr(io.StringIO()):
                code = main([
                    "--accepted-inventory", str(accepted),
                    "--candidate-inventory", str(candidate),
                    "--output", str(output)])
            self.assertEqual(code, 2)
            self.assertEqual(output.read_text(), "sentinel\n")

    def test_main_requires_explicit_candidate(self):
        with redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as caught:
                main([])
        self.assertEqual(caught.exception.code, 2)

    def test_main_refuses_to_overwrite_accepted_inventory(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted, _ = self.write_side(
                tmp, "accepted", ACCEPTED_ROWS, ACCEPTED_META)
            candidate, _ = self.write_side(
                tmp, "candidate", CANDIDATE_ROWS, CANDIDATE_META)
            with redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as caught:
                    main([
                        "--accepted-inventory", str(accepted),
                        "--candidate-inventory", str(candidate),
                        "--output",
                        str(inventory_diff.ACCEPTED_INVENTORY)])
        self.assertEqual(caught.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
