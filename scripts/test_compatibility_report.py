#!/usr/bin/env python3
"""Tests for compatibility_report.py; run: python3 -m unittest discover -s scripts -p 'test_*.py'"""

import copy
import unittest

from compatibility_report import (
    ReportError,
    anchor,
    build_gap_inventory,
    ci_summary,
    compare_reports,
    main,
    parse_custom_queue,
    parse_custom_routes,
    parse_inventory,
    parse_known_differences,
    percent,
    render_gap_markdown,
    render_markdown,
    service_summary,
    validate_report,
)


def entry(key, kind, classification, cases=()):
    return {
        "key": key,
        "kind": kind,
        "classification": classification,
        "cases": [
            {"id": case_id, "outcome": "full", "failure": None} for case_id in cases
        ],
    }


def fixture(status="passed"):
    entries = [
        # Two cases for one command: counted once as a leaf.
        entry("alpha thing get", "leaf", "verified", ["a1", "a2"]),
        entry("alpha thing list", "leaf", "request-only", ["a3"]),
        entry("beta only get", "leaf", "verified", ["b1"]),
        # Service with no cases at all: still appears.
        entry("gamma absent get", "leaf", "missing"),
        entry("gamma absent list", "leaf", "missing"),
        entry("delta err get", "error-only", "error-only", ["d1"]),
        entry("--help", "engine", "engine", ["h1"]),
    ]
    return {
        "schema_version": 1,
        "status": status,
        "reference": {"oci_cli": "3.98.0", "sdk": "2.194.0", "python": "3.12"},
        "tested_revision": "abc123",
        "totals": {
            "pinned_leaves": 6,
            "verified": 2,
            "request_only": 1,
            "error_only": 1,
            "untested": 0,
            "missing": 2,
            "failed": 0,
            "engine_features": 1,
            "cases": 6,
            "cases_passed": 6,
            "cases_failed": 0,
        },
        "entries": entries,
    }


class ServiceSummaryTest(unittest.TestCase):
    def test_aggregates_once_per_leaf_and_keeps_empty_service(self):
        summary = service_summary(fixture())
        self.assertTrue(summary["complete"])
        rows = {row["service"]: row for row in summary["services"]}
        self.assertEqual(list(rows), ["alpha", "beta", "delta", "gamma"])
        self.assertEqual(rows["alpha"]["total"], 2)
        self.assertEqual(rows["alpha"]["verified"], 1)
        self.assertEqual(rows["alpha"]["partial"], 1)
        self.assertEqual(rows["alpha"]["verified_percent"], 50.0)
        self.assertEqual(rows["beta"]["verified_percent"], 100.0)
        self.assertEqual(rows["gamma"]["total"], 2)
        self.assertEqual(rows["gamma"]["missing"], 2)
        self.assertEqual(rows["gamma"]["verified_percent"], 0.0)
        self.assertEqual(rows["delta"]["partial"], 1)
        total = sum(row["total"] for row in summary["services"])
        self.assertEqual(total, fixture()["totals"]["pinned_leaves"])

    def test_partial_run_is_never_complete(self):
        for status in ("failed", "incomplete"):
            summary = service_summary(fixture(status=status))
            self.assertFalse(summary["complete"])
            self.assertEqual(summary["status"], status)

    def test_rejects_duplicate_and_unknown_identities(self):
        report = fixture()
        report["entries"].append(copy.deepcopy(report["entries"][0]))
        with self.assertRaises(ReportError):
            validate_report(report)
        report = fixture()
        report["entries"][0]["classification"] = "supported-ish"
        with self.assertRaises(ReportError):
            validate_report(report)
        report = fixture()
        report["schema_version"] = 99
        with self.assertRaises(ReportError):
            validate_report(report)

    def test_failed_engine_entry_is_valid(self):
        report = fixture(status="failed")
        report["entries"][-1]["classification"] = "failed"
        report["totals"]["engine_features"] = 0
        # Leaf failed total excludes the failed engine feature.
        validate_report(report)

    def test_rejects_unreconciled_totals(self):
        report = fixture()
        report["totals"]["verified"] = 3
        with self.assertRaises(ReportError):
            validate_report(report)
        report = fixture()
        report["totals"]["pinned_leaves"] = 7
        with self.assertRaises(ReportError):
            validate_report(report)

    def test_percent_rounding_half_up_one_decimal(self):
        self.assertEqual(percent(1, 8), 12.5)
        self.assertEqual(percent(2, 3), 66.7)
        self.assertEqual(percent(1, 16), 6.3)  # 6.25 -> 6.3 half-up
        self.assertEqual(percent(0, 0), 0.0)


class MarkdownTest(unittest.TestCase):
    def test_deterministic_bytes_links_and_totals(self):
        first = render_markdown(fixture())
        second = render_markdown(fixture())
        self.assertEqual(first.encode(), second.encode())
        self.assertIn("abc123", first)
        self.assertIn("3.98.0", first)
        self.assertIn("| Pinned leaves | 6 |", first)
        # Service with no gaps is listed without a gap link.
        self.assertIn("| beta | 1 |", first)
        self.assertNotIn("[beta]", first)
        # Every in-document link resolves to a heading anchor.
        import re

        headings = {
            anchor(line.lstrip("# ").strip())
            for line in first.splitlines()
            if line.startswith("#")
        }
        for target in re.findall(r"\]\(#([^)]+)\)", first):
            self.assertIn(target, headings)
        self.assertIn("gamma absent get", first)
        self.assertIn("known differences", first)

    def test_incomplete_and_unsupported_schema(self):
        text = render_markdown(fixture(status="incomplete"))
        self.assertIn("Status: incomplete", text)
        self.assertIn("not evidence of verified compatibility", text)
        report = fixture()
        report["schema_version"] = 2
        with self.assertRaises(ReportError):
            validate_report(report)

    def test_escapes_markdown_sensitive_names(self):
        report = fixture()
        report["entries"][3]["key"] = "gamma a|b [x] get"
        text = render_markdown(report)
        self.assertIn(r"gamma a\|b \[x\] get", text)


class CiSummaryTest(unittest.TestCase):
    def test_missing_malformed_and_passed(self):
        import json
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as directory:
            text = ci_summary(directory)
            self.assertIn("No compatibility report was produced", text)
            Path(directory, "parity-report.json").write_text("{bad")
            self.assertIn("unusable", ci_summary(directory))
            Path(directory, "parity-report.json").write_text(json.dumps(fixture()))
            text = ci_summary(directory)
            self.assertIn("passed", text)
            self.assertIn("2 verified", text)


class CompareTest(unittest.TestCase):
    def candidate(self, mutate):
        import copy

        report = copy.deepcopy(fixture())
        mutate(report)
        return report

    def test_removed_verified_case_fails(self):
        def mutate(report):
            report["entries"][0]["cases"] = report["entries"][0]["cases"][1:]
            report["totals"]["cases"] -= 1
            report["totals"]["cases_passed"] -= 1

        regressions, _ = compare_reports(fixture(), self.candidate(mutate))
        self.assertTrue(any("case a1 removed" in r for r in regressions))

    def test_downgrade_to_request_only_fails_despite_gain_elsewhere(self):
        def mutate(report):
            report["entries"][0]["classification"] = "request-only"
            report["entries"][3]["classification"] = "verified"
            report["entries"][3]["cases"] = [
                {"id": "g1", "outcome": "full", "failure": None}
            ]
            report["totals"].update(
                verified=2, request_only=2, missing=1, cases=7, cases_passed=7
            )

        regressions, improvements = compare_reports(fixture(), self.candidate(mutate))
        self.assertTrue(any("downgrade verified -> request-only" in r for r in regressions))
        self.assertTrue(improvements)

    def test_unchanged_and_improved_pass(self):
        regressions, _ = compare_reports(fixture(), fixture())
        self.assertEqual(regressions, [])

        def mutate(report):
            report["entries"][3]["classification"] = "verified"
            report["entries"][3]["cases"] = [
                {"id": "g1", "outcome": "full", "failure": None}
            ]
            report["totals"].update(verified=3, missing=1, cases=7, cases_passed=7)

        regressions, improvements = compare_reports(fixture(), self.candidate(mutate))
        self.assertEqual(regressions, [])
        self.assertTrue(improvements)

    def test_incomplete_baseline_and_reference_mismatch_rejected(self):
        with self.assertRaises(ReportError):
            compare_reports(fixture(status="incomplete"), fixture())
        with self.assertRaises(ReportError):
            compare_reports(fixture(status="failed"), fixture())

        def mutate(report):
            report["reference"] = {"oci_cli": "3.99.0", "sdk": "2.195.0", "python": "3.12"}

        with self.assertRaises(ReportError):
            compare_reports(fixture(), self.candidate(mutate))

    def test_inventory_change_requires_explicit_review(self):
        def mutate(report):
            report["entries"] = report["entries"][:-2] + report["entries"][-1:]
            report["totals"].update(pinned_leaves=5, missing=1)

        candidate = self.candidate(mutate)
        with self.assertRaises(ReportError):
            compare_reports(fixture(), candidate)
        regressions, _ = compare_reports(
            fixture(), candidate, allow_inventory_change=True
        )
        self.assertTrue(any("entry removed" in r for r in regressions))


def report_for(entries, status="passed"):
    leaves = [e for e in entries if e["kind"] != "engine"]
    count = lambda classification: sum(
        1 for e in leaves if e["classification"] == classification
    )
    cases = sum(len(e["cases"]) for e in entries)
    return {
        "schema_version": 1,
        "status": status,
        "reference": {"oci_cli": "3.98.0", "sdk": "2.194.0", "python": "3.12"},
        "tested_revision": "abc123",
        "totals": {
            "pinned_leaves": len(leaves),
            "verified": count("verified"),
            "request_only": count("request-only"),
            "error_only": count("error-only"),
            "untested": count("untested"),
            "missing": count("missing"),
            "failed": count("failed"),
            "engine_features": sum(
                1 for e in entries if e["classification"] == "engine"
            ),
            "cases": cases,
            "cases_passed": cases,
            "cases_failed": 0,
        },
        "entries": entries,
    }


INVENTORY = """command\tkind\tcallback\tspec\tclient\toperation\tverb\tresponse\treason
iam group list-users\tcustom\tcb.list_users\tidentity\tidentity\tlist_user_group_memberships\tGET\tlist[UserGroupMembership]\tcustom SDK call
setup instance-principal\tcustom\tcb.setup\t\t\t\t\t\tmultiple clients
compute instance list-vnics\tcustom\tcb.list_vnics\t\t\t\t\t\tmultiple clients
os bucket delete\tcustom\tcb.bucket_delete\tobject_storage\tobject_storage\tget_bucket\tGET\tBucket\tcustom SDK call
cloud-bridge discovery asset-source create\tcustom\tcb.create\tcloud_bridge\tdiscovery\tcreate_asset_source\tPOST\tAssetSource\tcustom SDK call
alpha thing list\tgenerated\tcb.list\talpha\talpha\tlist_things\tGET\tlist[Thing]\tdirect
beta only get\tgenerated\tcb.get\tbeta\tbeta\tget_thing\tGET\tThing\tdirect
raw-request\tcustom\tcb.raw\t\t\t\t\t\tcustom callback
"""

CUSTOM_QUEUE = """count\tbehavior\tcommand\tdelegates
13\tcallback:build_client\tiam group list-users\t[]
1\tmultiple:build_client,confirm,invoke,prompt\tsetup instance-principal\t[["identity_cli.create_policy","identity","identity","create_policy","POST","Policy"],["identity_cli.update_policy","identity","identity","update_policy","PUT","Policy"]]
13\tcallback:build_client\tcompute instance list-vnics\t[]
47\tcallback:\traw-request\t[]
"""

KNOWN_DIFFERENCES = """# Compatibility

## Known differences

| Area | Behavior in roci |
| --- | --- |
| Version and help | `roci --version` reports the roci release. |
| Unimplemented commands | Commands such as `compute instance list-vnics` appear in the inventory. Running them exits with status 3. |
| Object Storage | `os bucket delete --empty` exits with status 3. Ordinary deletion is covered. |
| Object Storage sync | With `--delete`, roci preserves local symlinks. |
| Cloud Bridge | The `discovery asset-source create` and `update` entries reproduce an upstream callback error. |
"""


def gap_fixture():
    report = report_for(
        [
            entry("iam group list-users", "leaf", "missing"),
            entry("setup instance-principal", "leaf", "missing"),
            entry("compute instance list-vnics", "leaf", "missing"),
            entry("os bucket delete", "leaf", "verified", ["os1"]),
            entry(
                "cloud-bridge discovery asset-source create",
                "error-only",
                "error-only",
                ["cb1"],
            ),
            entry("alpha thing list", "leaf", "request-only", ["a1"]),
            entry("beta only get", "leaf", "verified", ["b1"]),
            entry("--help", "engine", "engine", ["h1"]),
        ]
    )
    return build_gap_inventory(
        report,
        parse_inventory(INVENTORY),
        parse_custom_routes("alpha thing list\n"),
        parse_custom_queue(CUSTOM_QUEUE),
        parse_known_differences(KNOWN_DIFFERENCES),
    )


class GapInventoryTest(unittest.TestCase):
    def test_reconciles_missing_once_and_verified_only_for_option_gap(self):
        inventory = gap_fixture()
        records = inventory["records"]
        totals = inventory["reconciliation"]
        self.assertEqual(totals["missing_leaves"], 3)
        self.assertEqual(totals["missing_reconciled"], 3)
        self.assertEqual(totals["leaf_records"], 5)
        self.assertEqual(totals["option_records"], 1)
        self.assertEqual(totals["total_records"], 6)
        leaf_commands = [r["command"] for r in records if r["type"] == "leaf"]
        self.assertEqual(len(leaf_commands), len(set(leaf_commands)))
        # Verified beta and the engine feature never appear; the only
        # verified leaf is the separately evidenced --empty option gap.
        self.assertNotIn("beta only get", [r["command"] for r in records])
        self.assertNotIn("--help", [r["command"] for r in records])
        verified = [
            r for r in records if r["report_classification"] == "verified"
        ]
        self.assertEqual(
            [(r["command"], r["option"]) for r in verified],
            [("os bucket delete", "--empty")],
        )
        dispositions = {
            row["area"]: row["disposition"]
            for row in inventory["known_difference_review"]
        }
        self.assertEqual(dispositions["Object Storage"], "option-record")
        self.assertEqual(dispositions["Unimplemented commands"], "attached-to-gap")
        self.assertEqual(dispositions["Cloud Bridge"], "attached-to-gap")
        self.assertEqual(dispositions["Object Storage sync"], "no-gap-record")
        self.assertEqual(dispositions["Version and help"], "no-gap-record")

    def test_examples_classification_and_impact_order(self):
        records = {r["command"]: r for r in gap_fixture()["records"]}
        read_only = records["iam group list-users"]
        self.assertIn("read-only", read_only["classifications"])
        self.assertIn("shared-implementation", read_only["classifications"])
        self.assertEqual(read_only["cause"], "custom SDK call")
        self.assertFalse(read_only["needs_review"])
        interactive = records["setup instance-principal"]
        self.assertTrue(
            {"mutation", "prompt", "local-effect", "multi-client"}
            <= set(interactive["classifications"])
        )
        multi = records["compute instance list-vnics"]
        self.assertIn("multi-client", multi["classifications"])
        self.assertIn("read-only", multi["classifications"])
        self.assertEqual(
            multi["implementation_evidence"], "documented-unimplemented"
        )
        # Absent manifest entries are not assumed unimplemented.
        self.assertEqual(read_only["implementation_evidence"], "custom-queue")
        option = records["os bucket delete"]
        self.assertEqual(option["id"], "gap-os-bucket-delete-empty")
        self.assertIn("mutation", option["classifications"])
        ordered = [r["command"] for r in gap_fixture()["records"]]
        self.assertEqual(ordered[0], "setup instance-principal")
        impacts = [r["impact"] for r in gap_fixture()["records"]]
        self.assertEqual(impacts, sorted(impacts, reverse=True))

    def test_repeated_and_shuffled_generation_preserves_order_and_ids(self):
        first = gap_fixture()
        report = report_for(
            [
                entry("beta only get", "leaf", "verified", ["b1"]),
                entry("compute instance list-vnics", "leaf", "missing"),
                entry("os bucket delete", "leaf", "verified", ["os1"]),
                entry("alpha thing list", "leaf", "request-only", ["a1"]),
                entry(
                    "cloud-bridge discovery asset-source create",
                    "error-only",
                    "error-only",
                    ["cb1"],
                ),
                entry("setup instance-principal", "leaf", "missing"),
                entry("iam group list-users", "leaf", "missing"),
                entry("--help", "engine", "engine", ["h1"]),
            ]
        )
        shuffled_inventory = "\n".join(
            [INVENTORY.splitlines()[0]] + INVENTORY.splitlines()[1:][::-1]
        )
        second = build_gap_inventory(
            report,
            parse_inventory(shuffled_inventory),
            parse_custom_routes("alpha thing list\n"),
            parse_custom_queue(CUSTOM_QUEUE),
            parse_known_differences(KNOWN_DIFFERENCES),
        )
        self.assertEqual(first["records"], second["records"])
        self.assertEqual(gap_fixture()["records"], first["records"])

    def test_uncertain_and_option_on_gap_leaf_not_duplicated(self):
        report = report_for(
            [
                entry("raw-request", "leaf", "missing"),
                entry("iam group list-users", "leaf", "missing"),
            ]
        )
        known = parse_known_differences(
            "## Known differences\n\n| Area | Behavior |\n| --- | --- |\n"
            "| IAM | `iam group list-users --all` exits with status 3. |\n"
        )
        inventory = build_gap_inventory(
            report,
            parse_inventory(INVENTORY),
            set(),
            parse_custom_queue(CUSTOM_QUEUE),
            known,
        )
        self.assertEqual(len(inventory["records"]), 2)
        raw = next(r for r in inventory["records"] if r["command"] == "raw-request")
        self.assertTrue(raw["needs_review"])
        self.assertNotIn("read-only", raw["classifications"])
        self.assertNotIn("mutation", raw["classifications"])
        iam = next(
            r for r in inventory["records"] if r["command"] == "iam group list-users"
        )
        self.assertEqual(iam["type"], "leaf")
        self.assertEqual(
            iam["implementation_evidence"], "documented-unimplemented"
        )

    def test_intentional_failures(self):
        with self.assertRaises(ReportError):
            parse_inventory(INVENTORY + INVENTORY.splitlines()[1] + "\n")
        with self.assertRaises(ReportError):
            parse_custom_routes("alpha thing list\nalpha thing list\n")
        with self.assertRaises(ReportError):
            parse_custom_queue(
                "count\tbehavior\tcommand\tdelegates\n"
                "1\tcallback:\tx y get\t{bad json\n"
            )
        with self.assertRaises(ReportError):
            parse_custom_queue(CUSTOM_QUEUE + CUSTOM_QUEUE.splitlines()[1] + "\n")

    def test_markdown_and_cli(self):
        text = render_gap_markdown(gap_fixture())
        self.assertIn("gap-os-bucket-delete-empty", text)
        self.assertIn("missing reconciled 3 of 3", text)
        self.assertIn("not necessarily unimplemented", text)
        import json
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            report = report_for([entry("iam group list-users", "leaf", "missing")])
            (root / "report.json").write_text(json.dumps(report))
            (root / "inventory.tsv").write_text(INVENTORY)
            (root / "routes.txt").write_text("")
            (root / "custom.tsv").write_text(CUSTOM_QUEUE)
            (root / "compatibility.md").write_text(KNOWN_DIFFERENCES)
            output = root / "gaps.json"
            code = main(
                [
                    "gaps",
                    str(root / "report.json"),
                    "--inventory",
                    str(root / "inventory.tsv"),
                    "--custom-routes",
                    str(root / "routes.txt"),
                    "--custom-queue",
                    str(root / "custom.tsv"),
                    "--known-differences",
                    str(root / "compatibility.md"),
                    "-o",
                    str(output),
                ]
            )
            self.assertEqual(code, 0)
            generated = json.loads(output.read_text())
            self.assertEqual(generated["reconciliation"]["missing_reconciled"], 1)
            # Missing join input is a visible failure, not an empty backlog.
            code = main(
                [
                    "gaps",
                    str(root / "report.json"),
                    "--inventory",
                    str(root / "absent.tsv"),
                ]
            )
            self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main()
