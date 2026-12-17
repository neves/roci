import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import check_generated_pairs as pairs


def operation(method="GET", **extra):
    return {
        "method": method, "body": [], "headers": [], "model": [],
        "path_params": [], "service": "iam", "domain": "identity.{region}",
        "name": "list_regions", "path": "/20160918/regions",
        "response": "Array", "query": [], **extra,
    }


def case(name, method=None, pages=None, **extra):
    request = {"path": "/20160918/regions", "reply": []}
    if method:
        request["method"] = method
    if pages:
        request["pages"] = pages
    return {
        "id": "generated-" + name.replace(" ", "-"),
        "argv": name.split(), "request": request,
        "stdout": "", "stderr": "", "exitCode": 0, **extra,
    }


def tsv(records):
    return "".join(
        f"{name}\t{json.dumps(record)}\n" for name, record in records
    )


OPS = tsv([
    ("iam region list", operation()),
    ("network vcn create", operation("POST")),
    ("rover node add-workload", operation("PUT", lookup_rover_node=True)),
])
CASES = tsv([
    ("iam region list", case("iam region list")),  # default GET
    ("network vcn create", case("network vcn create", method="POST")),
    # Multi-step: effective request is the later page.
    ("rover node add-workload", case(
        "rover node add-workload", method="GET",
        pages=[{"path": "/20201210/roverNodes/x", "reply": {}, "method": "PUT"}],
    )),
])
INVENTORY = {
    "iam region list": "generated",
    "network vcn create": "generated",
    "rover node add-workload": "custom",
    "os object put": "custom",  # unrelated custom route, no pair needed
    "iam region get": "generated",  # hand-written leaf
}


def run(ops=OPS, cases=CASES, inventory=INVENTORY, custom=None, hand=None, gaps=None):
    return pairs.check(
        ops, cases, inventory,
        custom if custom is not None else {"rover node add-workload", "os object put"},
        hand if hand is not None else {"iam region get"},
        gaps or set(),
    )


class GeneratedPairTests(unittest.TestCase):
    def test_small_fixture_passes(self):
        errors, summary = run()
        self.assertEqual(errors, [])
        self.assertEqual(summary["operations"], 3)
        self.assertEqual(summary["custom_routes_without_generated"], 1)

    def test_missing_and_extra_cases_report_both_sides(self):
        errors, _ = run(cases=tsv([("iam region list", case("iam region list"))]))
        self.assertTrue(any("missing case" in e and "network vcn create" in e
                            for e in errors))
        extra = CASES + tsv([("zz extra leaf", case("zz extra leaf"))])
        errors, _ = run(cases=extra)
        self.assertTrue(any("extra case" in e and "zz extra leaf" in e
                            for e in errors))

    def test_duplicate_and_unsorted_fail_with_identity(self):
        duplicate = OPS + tsv([("iam region list", operation())])
        errors, _ = run(ops=duplicate)
        self.assertTrue(any("duplicate" in e or "unsorted" in e for e in errors))
        lines = OPS.splitlines(keepends=True)
        errors, _ = run(ops="".join(reversed(lines)))
        self.assertTrue(any("unsorted" in e for e in errors))

    def test_malformed_record_fails_with_line(self):
        errors, _ = run(ops=OPS + "broken leaf\t{not json\n")
        self.assertTrue(any("malformed JSON" in e and ":4:" in e for e in errors))
        errors, _ = run(cases=CASES + "no-tab-here\n")
        self.assertTrue(any("malformed record" in e for e in errors))

    def test_method_drift_fails(self):
        drifted = tsv([
            ("iam region list", case("iam region list", method="DELETE")),
            ("network vcn create", case("network vcn create", method="POST")),
            ("rover node add-workload", case(
                "rover node add-workload", method="GET",
                pages=[{"path": "/x", "reply": {}, "method": "PUT"}],
            )),
        ])
        errors, _ = run(cases=drifted)
        self.assertEqual(len(errors), 1)
        self.assertIn("method drift", errors[0])
        self.assertIn("iam region list", errors[0])

    def test_success_rule_and_argv_prefix(self):
        bad = tsv([
            ("iam region list", case("iam region list", exitCode=1)),
            ("network vcn create", case("network vcn create", method="POST")),
            ("rover node add-workload", case(
                "rover node add-workload", method="GET",
                pages=[{"path": "/x", "reply": {}, "method": "PUT"}],
            )),
        ])
        errors, _ = run(cases=bad)
        self.assertTrue(any("success rule" in e for e in errors))

    def test_unexplained_generated_leaf_and_custom_override(self):
        errors, _ = run(hand=set())
        self.assertEqual(len(errors), 1)
        self.assertIn("unexplained generated leaf", errors[0])
        self.assertIn("iam region get", errors[0])
        # A gaps record also explains it; custom override reusing a
        # generated operation is legitimate (already in fixture).
        errors, _ = run(hand=set(), gaps={"iam region get"})
        self.assertEqual(errors, [])

    def test_unknown_identity_fails(self):
        inventory = {k: v for k, v in INVENTORY.items() if k != "network vcn create"}
        errors, _ = run(inventory=inventory)
        self.assertTrue(any("unknown identity" in e for e in errors))


if __name__ == "__main__":
    unittest.main()
