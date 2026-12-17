#!/usr/bin/env python3
"""Tests for compatibility_report.py; run: python3 -m unittest discover -s scripts -p 'test_*.py'"""

import copy
import unittest

from compatibility_report import (
    ReportError,
    anchor,
    apply_gap_tickets,
    build_gap_inventory,
    build_snapshot,
    ci_summary,
    compare_reports,
    load_gap_backlog,
    load_selection,
    main,
    plan_gap_tickets,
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


def selection(*entries, acknowledged=()):
    return {
        "tickets": list(entries),
        "acknowledged_changes": list(acknowledged),
    }


def reviewed(*gap_ids, **extra):
    return {"gap_ids": list(gap_ids), "reviewed": True, **extra}


EXISTING_TICKETS = {
    "20-compute-vnics.md": (
        "# 20: Implement Compute list-vnics\n\n"
        "**What to build:** Let users run compute instance list-vnics.\n\n"
        "**Status:** ready-for-agent\n"
    ),
    "21-rover-image-validation.md": (
        "# 21: Implement Rover IMAGE workload validation\n\n"
        "**What to build:** IMAGE validation.\n\n"
        "**Status:** ready-for-agent\n"
    ),
    "22-rover-image-execution.md": (
        "# 22: Implement Rover IMAGE workload execution\n\n"
        "**What to build:** IMAGE execution.\n\n"
        "**Blocked by:** 21\n\n**Status:** ready-for-agent\n"
    ),
    "23-bucket-empty.md": (
        "# 23: Implement Object Storage bucket-empty behavior\n\n"
        "**What to build:** Support os bucket delete --empty.\n\n"
        "**Status:** ready-for-agent\n"
    ),
}


class GapTicketsTest(unittest.TestCase):
    def setUp(self):
        import tempfile
        from pathlib import Path

        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.existing = self.root / "roci-improvements"
        (self.existing / "issues").mkdir(parents=True)
        for filename, text in EXISTING_TICKETS.items():
            (self.existing / "issues" / filename).write_text(text)
        self.tracker = self.root / "compatibility-gaps"
        self.backlog = gap_fixture()

    def tearDown(self):
        self.tmp.cleanup()

    def plan(self, sel, backlog=None):
        return plan_gap_tickets(
            backlog or self.backlog, sel, str(self.tracker), str(self.existing)
        )

    def tree(self):
        return {
            str(path.relative_to(self.tracker)): path.read_bytes()
            for path in sorted(self.tracker.rglob("*"))
            if path.is_file()
        }

    def test_preview_without_selection_selects_nothing_and_writes_nothing(self):
        plan = self.plan(selection())
        self.assertEqual(plan["additions"], [])
        self.assertEqual(plan["conflicts"], [])
        self.assertEqual(len(plan["unselected_gap_ids"]), 6)
        self.assertFalse(self.tracker.exists())

    def test_apply_twice_preserves_comments_claims_answers_numbering(self):
        sel = selection(
            reviewed("gap-iam-group-list-users"),
            reviewed(
                "gap-setup-instance-principal",
                blocked_by_gap_ids=["gap-iam-group-list-users"],
            ),
        )
        plan = self.plan(sel)
        self.assertEqual(plan["conflicts"], [])
        self.assertEqual(
            [a["filename"] for a in plan["additions"]],
            ["01-iam-group-list-users.md", "02-setup-instance-principal.md"],
        )
        self.assertFalse(self.tracker.exists())  # preview wrote nothing
        created = apply_gap_tickets(plan, str(self.tracker))
        self.assertTrue(created)
        ticket = (self.tracker / "issues/01-iam-group-list-users.md").read_text()
        for fragment in (
            "# 01: Implement iam group list-users",
            "<!-- gap-ticket:",
            "**Status:** ready-for-agent",
            "## Gap evidence",
            "Reference capture",
            "Failure case:",
            "outside the approved 80",
            "## Comments",
        ):
            self.assertIn(fragment, ticket)
        second = (self.tracker / "issues/02-setup-instance-principal.md").read_text()
        self.assertIn("[01 — Implement iam group list-users]"
                      "(01-iam-group-list-users.md)", second)
        self.assertIn("Prompt cancellation", second)
        self.assertIn("issues/01-iam-group-list-users.md",
                      (self.tracker / "map.md").read_text())
        self.assertTrue((self.tracker / "spec.md").exists())
        # Claim, comment and answer, then regenerate: nothing changes.
        path = self.tracker / "issues/01-iam-group-list-users.md"
        path.write_text(
            path.read_text()
            .replace("ready-for-agent", "claimed")
            + "\nMaintainer comment.\n\n## Answer\n\nDone.\n"
        )
        map_path = self.tracker / "map.md"
        map_path.write_text(
            map_path.read_text().replace("| — | — |", "| — | [Answer](#) |", 1)
        )
        before = self.tree()
        plan2 = self.plan(sel)
        self.assertEqual(plan2["additions"], [])
        self.assertEqual(plan2["conflicts"], [])
        self.assertEqual([m["kind"] for m in plan2["matches"]],
                         ["generated", "generated"])
        self.assertEqual(apply_gap_tickets(plan2, str(self.tracker)), [])
        self.assertEqual(self.tree(), before)

    def test_existing_20_to_23_match_without_duplicates(self):
        backlog = copy.deepcopy(self.backlog)
        backlog["records"].append(
            {
                "id": "gap-rover-standalone-cluster-add-workload",
                "type": "leaf",
                "command": "rover standalone-cluster add-workload",
                "option": None,
                "report_classification": "missing",
                "classifications": ["mutation"],
                "needs_review": False,
                "cause": "custom callback",
                "implementation_evidence": "none-found",
                "impact": 90,
            }
        )
        plan = self.plan(
            selection(
                reviewed("gap-compute-instance-list-vnics"),
                reviewed("gap-os-bucket-delete-empty"),
                reviewed("gap-rover-standalone-cluster-add-workload"),
            ),
            backlog,
        )
        self.assertEqual(plan["additions"], [])
        self.assertEqual(plan["conflicts"], [])
        matched = {
            tuple(m["gap_ids"]): [t["number"] for t in m["tickets"]]
            for m in plan["matches"]
        }
        self.assertEqual(matched[("gap-compute-instance-list-vnics",)], [20])
        self.assertEqual(matched[("gap-os-bucket-delete-empty",)], [23])
        self.assertEqual(
            matched[("gap-rover-standalone-cluster-add-workload",)], [21, 22]
        )

    def test_combining_requires_reviewed_reason(self):
        combined = ("gap-iam-group-list-users", "gap-alpha-thing-list")
        plan = self.plan(selection(reviewed(*combined)))
        self.assertEqual(plan["additions"], [])
        self.assertTrue(any("combines" in c for c in plan["conflicts"]))
        with self.assertRaises(ReportError):
            apply_gap_tickets(plan, str(self.tracker))
        self.assertFalse(self.tracker.exists())
        plan = self.plan(
            selection(reviewed(*combined, reason="same delegated lookup"))
        )
        self.assertEqual(len(plan["additions"]), 1)
        apply_gap_tickets(plan, str(self.tracker))
        text = next((self.tracker / "issues").glob("*.md")).read_text()
        self.assertIn("Reviewed combining reason: same delegated lookup", text)

    def test_unreviewed_unknown_duplicate_and_needs_review_conflict(self):
        plan = self.plan(
            selection(
                {"gap_ids": ["gap-iam-group-list-users"], "reviewed": False},
                reviewed("gap-nope"),
                reviewed("gap-alpha-thing-list"),
                reviewed("gap-alpha-thing-list"),
            )
        )
        self.assertTrue(any("not marked reviewed" in c for c in plan["conflicts"]))
        self.assertTrue(any("unknown gap" in c for c in plan["conflicts"]))
        self.assertTrue(any("already selected" in c for c in plan["conflicts"]))
        backlog = copy.deepcopy(self.backlog)
        for record in backlog["records"]:
            if record["id"] == "gap-iam-group-list-users":
                record["needs_review"] = True
        plan = self.plan(selection(reviewed("gap-iam-group-list-users")), backlog)
        self.assertTrue(any("classification_reviewed" in c
                            for c in plan["conflicts"]))
        plan = self.plan(
            selection(reviewed("gap-iam-group-list-users",
                               classification_reviewed=True)),
            backlog,
        )
        self.assertEqual(plan["conflicts"], [])
        self.assertEqual(len(plan["additions"]), 1)

    def test_classification_change_and_removed_gap_surface_for_review(self):
        sel = selection(
            reviewed("gap-iam-group-list-users"),
            reviewed("gap-alpha-thing-list"),
        )
        apply_gap_tickets(self.plan(sel), str(self.tracker))
        before = self.tree()
        changed = copy.deepcopy(self.backlog)
        changed["records"] = [
            r for r in changed["records"] if r["id"] != "gap-alpha-thing-list"
        ]
        for record in changed["records"]:
            if record["id"] == "gap-iam-group-list-users":
                record["classifications"] = ["mutation"]
                record["report_classification"] = "failed"
        # Selection revised to the remaining gap, as a maintainer would.
        plan = self.plan(selection(reviewed("gap-iam-group-list-users")), changed)
        self.assertTrue(any("classification changed" in c
                            for c in plan["conflicts"]))
        self.assertTrue(any("gap removed" in c for c in plan["conflicts"]))
        with self.assertRaises(ReportError):
            apply_gap_tickets(plan, str(self.tracker))
        # Nothing deleted, closed or edited.
        self.assertEqual(self.tree(), before)
        # Reviewed acknowledgement lets work proceed, ticket still kept.
        plan = self.plan(
            selection(
                reviewed("gap-iam-group-list-users"),
                reviewed("gap-setup-instance-principal"),
                acknowledged=[
                    {"gap_id": "gap-iam-group-list-users",
                     "reason": "reclassified after capture"},
                    {"gap_id": "gap-alpha-thing-list",
                     "reason": "verified in the latest report"},
                ],
            ),
            changed,
        )
        self.assertEqual(plan["conflicts"], [])
        self.assertEqual(len(plan["acknowledged"]), 2)
        apply_gap_tickets(plan, str(self.tracker))
        self.assertTrue(
            (self.tracker / "issues/02-alpha-thing-list.md").exists()
        )
        self.assertTrue(
            (self.tracker / "issues/03-setup-instance-principal.md").exists()
        )

    def test_partial_overlap_and_resolved_existing_need_reason(self):
        # Leaf selection vs the --empty option ticket is a partial overlap:
        # use a backlog whose bucket leaf itself is a gap.
        backlog = copy.deepcopy(self.backlog)
        for record in backlog["records"]:
            if record["id"] == "gap-os-bucket-delete-empty":
                record["id"] = "gap-os-bucket-delete"
                record["option"] = None
        plan = self.plan(selection(reviewed("gap-os-bucket-delete")), backlog)
        self.assertTrue(any("partial overlap" in c for c in plan["conflicts"]))
        plan = self.plan(
            selection(reviewed("gap-os-bucket-delete",
                               overlap_reason="ordinary deletion still missing")),
            backlog,
        )
        self.assertEqual(plan["conflicts"], [])
        self.assertEqual(len(plan["additions"]), 1)
        # Resolved existing ticket but gap remains: surface, don't duplicate.
        path = self.existing / "issues/20-compute-vnics.md"
        path.write_text(path.read_text().replace("ready-for-agent", "resolved"))
        plan = self.plan(selection(reviewed("gap-compute-instance-list-vnics")))
        self.assertTrue(any("resolved but the gap remains" in c
                            for c in plan["conflicts"]))

    def test_numbering_never_reuses_map_or_manual_tickets(self):
        (self.tracker / "issues").mkdir(parents=True)
        (self.tracker / "issues/07-manual.md").write_text(
            "# 07: Manual\n\n**Status:** ready-for-agent\n"
        )
        (self.tracker / "map.md").write_text(
            "# Compatibility gaps\n\n| [09 — Gone](issues/09-gone.md) |\n"
        )
        plan = self.plan(selection(reviewed("gap-iam-group-list-users")))
        self.assertEqual(plan["additions"][0]["number"], 10)
        apply_gap_tickets(plan, str(self.tracker))
        self.assertIn("09-gone", (self.tracker / "map.md").read_text())
        self.assertIn("10-iam-group-list-users",
                      (self.tracker / "map.md").read_text())

    def test_blocker_validation_and_cycle(self):
        plan = self.plan(
            selection(reviewed("gap-iam-group-list-users",
                               blocked_by_gap_ids=["gap-alpha-thing-list"]))
        )
        self.assertTrue(any("blocker" in c for c in plan["conflicts"]))
        plan = self.plan(
            selection(
                reviewed("gap-iam-group-list-users",
                         blocked_by_gap_ids=["gap-alpha-thing-list"]),
                reviewed("gap-alpha-thing-list",
                         blocked_by_gap_ids=["gap-iam-group-list-users"]),
            )
        )
        self.assertTrue(any("cycle" in c for c in plan["conflicts"]))

    def test_intentional_failures_and_cli(self):
        import io
        import json
        from contextlib import redirect_stderr, redirect_stdout

        with self.assertRaises(ReportError):
            plan_gap_tickets(self.backlog, selection(),
                             str(self.existing), str(self.existing))
        with self.assertRaises(ReportError):
            plan_gap_tickets(self.backlog, selection(),
                             str(self.tracker), str(self.root / "absent"))
        backlog_path = self.root / "gaps.json"
        backlog_path.write_text(json.dumps(self.backlog))
        selection_path = self.root / "selection.json"
        selection_path.write_text(json.dumps({
            "selection_schema_version": 1,
            "tickets": [reviewed("gap-iam-group-list-users")],
        }))
        argv = ["gap-tickets", str(backlog_path),
                "--selection", str(selection_path),
                "--tracker", str(self.tracker),
                "--existing-tracker", str(self.existing)]
        out = io.StringIO()
        with redirect_stdout(out):
            self.assertEqual(main(argv + ["--format", "json"]), 0)
        preview = json.loads(out.getvalue())
        self.assertEqual(len(preview["additions"]), 1)
        self.assertFalse(preview["applied"])
        self.assertFalse(self.tracker.exists())
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(argv + ["--apply"]), 0)
            self.assertEqual(main(argv + ["--apply"]), 0)
        self.assertEqual(len(list((self.tracker / "issues").glob("*.md"))), 1)
        # --apply without a selection is refused; malformed inputs exit 2.
        with redirect_stderr(io.StringIO()):
            self.assertEqual(
                main(["gap-tickets", str(backlog_path), "--apply",
                      "--tracker", str(self.tracker),
                      "--existing-tracker", str(self.existing)]),
                2,
            )
        backlog_path.write_text("{bad")
        with redirect_stderr(io.StringIO()):
            self.assertEqual(main(argv), 2)
        backlog_path.write_text(json.dumps({"gap_schema_version": 99,
                                            "records": []}))
        with self.assertRaises(ReportError):
            load_gap_backlog(str(backlog_path))
        selection_path.write_text(json.dumps({"selection_schema_version": 2}))
        with self.assertRaises(ReportError):
            load_selection(str(selection_path))
        # Conflicts exit 1 and write nothing.
        backlog_path.write_text(json.dumps(self.backlog))
        selection_path.write_text(json.dumps({
            "selection_schema_version": 1,
            "tickets": [{"gap_ids": ["gap-iam-group-list-users"],
                         "reviewed": False}],
        }))
        before = self.tree()
        with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            self.assertEqual(main(argv + ["--apply"]), 1)
        self.assertEqual(self.tree(), before)


if __name__ == "__main__":
    unittest.main()


class SnapshotTest(unittest.TestCase):
    inventory = [
        "alpha thing get",
        "alpha thing list",
        "beta only get",
        "delta err get",
        "gamma absent get",
        "gamma absent list",
    ]

    def test_compact_codes_in_inventory_order(self):
        text = build_snapshot(fixture(), self.inventory, "abc123")
        header, codes = text.split("classifications:\n")
        self.assertIn("tested-revision: abc123", header)
        self.assertIn("pinned-leaves: 6", header)
        self.assertIn("verified: 2", header)
        self.assertIn("partial: 1", header)
        self.assertIn("error-only: 1", header)
        self.assertIn("missing: 2", header)
        # verified, partial (request-only), verified, error-only,
        # missing, missing -- engine entries never enter the snapshot.
        self.assertEqual(codes.replace("\n", ""), "vpvemm")
        self.assertEqual(text, build_snapshot(fixture(), self.inventory))

    def test_rejects_stale_or_mismatched_input(self):
        with self.assertRaisesRegex(ReportError, "complete passed"):
            build_snapshot(fixture("incomplete"), self.inventory)
        with self.assertRaisesRegex(ReportError, "stale"):
            build_snapshot(fixture(), self.inventory, "other-revision")
        unidentified = fixture()
        unidentified["tested_revision"] = None
        with self.assertRaisesRegex(ReportError, "tested_revision"):
            build_snapshot(unidentified, self.inventory)
        mismatched = fixture()
        mismatched["reference"] = {
            "oci_cli": "0.0.0", "sdk": "2.194.0", "python": "3.12"}
        with self.assertRaisesRegex(ReportError, "pinned reference"):
            build_snapshot(mismatched, self.inventory)
        with self.assertRaisesRegex(ReportError, "do not match"):
            build_snapshot(fixture(), self.inventory[:-1])
        with self.assertRaisesRegex(ReportError, "sorted"):
            build_snapshot(fixture(), list(reversed(self.inventory)))

    def test_rejects_failed_leaves(self):
        report = fixture()
        for item in report["entries"]:
            if item["key"] == "beta only get":
                item["classification"] = "failed"
        report["totals"]["verified"] = 1
        report["totals"]["failed"] = 1
        with self.assertRaisesRegex(ReportError, "failed leaves"):
            build_snapshot(report, self.inventory)
