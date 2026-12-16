"""Tests for option_diff.py; run:
python3 -m unittest discover -s scripts -p 'test_option_diff.py'

Synthetic parameter inventories only: no environment is
provisioned, no leaf command runs and no network is used.
Extraction is exercised through a fake runner standing in for each
side's explicit interpreter, and normalization through fake Click
parameter objects.
"""

import copy
import io
import json
import tempfile
import types
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import option_diff
from option_diff import (
    OptionDiffError,
    compare_files,
    compare_parameters,
    extract_side,
    main,
    normalize_default,
    normalize_type,
    normalize_value,
    parameter_record,
    parse_parameter_inventory,
    render_text,
)
from reference_versions import ReferenceVersions

ACCEPTED_META = {"python": "3.12.3", "oci_cli": "1.0.0",
                 "sdk": "2.0.0"}
CANDIDATE_META = {"python": "3.12.3", "oci_cli": "1.1.0",
                  "sdk": "2.1.0"}
ACCEPTED_VERSIONS = ReferenceVersions(
    python="3.12", oci_cli="1.0.0", sdk="2.0.0")
CANDIDATE_VERSIONS = ReferenceVersions(
    python="3.12", oci_cli="1.1.0", sdk="2.1.0")
ABSENT = {"state": "absent"}


def record(name, **overrides):
    base = {
        "name": name,
        "kind": "option",
        "flags": ["--" + name.replace("_", "-")],
        "secondary_flags": [],
        "required": False,
        "type": {"class": "StringParamType", "name": "text",
                 "choices": None, "case_sensitive": None,
                 "constraints": {}},
        "default": dict(ABSENT),
        "multiple": False,
        "nargs": 1,
        "count": False,
        "is_flag": False,
        "flag_value": dict(ABSENT),
        "envvar": None,
        "hidden": False,
        "deprecated": False,
        "prompt": None,
        "confirmation_prompt": False,
        "hide_input": False,
        "help": f"Help for {name}.",
    }
    base.update(overrides)
    return base


def inventory(commands, meta):
    return {
        "schema_version": 1,
        "kind": "parameter-inventory",
        **meta,
        "commands": len(commands),
        "parameters": sum(len(records)
                          for records in commands.values()),
        "parameter_records": commands,
    }


def semantic(diff, command):
    entries = [entry for entry in diff["commands"]
               if entry["command"] == command]
    assert len(entries) == 1, entries
    return entries[0]


class CompareTest(unittest.TestCase):
    def test_all_semantic_change_kinds_on_one_command_once(self):
        accepted = {"iam user list": [
            record("compartment_id", required=True),
            record("limit", type={
                "class": "IntParamType", "name": "integer",
                "choices": None, "case_sensitive": None,
                "constraints": {}}),
            record("lifecycle_state", type={
                "class": "CliCaseInsensitiveChoice", "name": "choice",
                "choices": ["ACTIVE", "DELETED"],
                "case_sensitive": True, "constraints": {}}),
            record("page", default={"state": "explicit", "value": 0}),
            record("removed_option"),
            record("sort_by"),
            record("wait_for_state", multiple=False),
        ]}
        candidate = {"iam user list": [
            # Added alias on an existing option.
            record("compartment_id", required=False,
                   flags=["--compartment-id", "--compartment"]),
            # Changed type.
            record("limit", type={
                "class": "StringParamType", "name": "text",
                "choices": None, "case_sensitive": None,
                "constraints": {}}),
            # Enum value added and removed.
            record("lifecycle_state", type={
                "class": "CliCaseInsensitiveChoice", "name": "choice",
                "choices": ["ACTIVE", "INACTIVE"],
                "case_sensitive": True, "constraints": {}}),
            # Changed default: explicit 0 -> explicit "".
            record("page",
                   default={"state": "explicit", "value": ""}),
            record("sort_by",
                   default={"state": "explicit", "value": False}),
            # Repeatability change.
            record("wait_for_state", multiple=True),
            # Added option; removed_option is gone.
            record("new_option"),
        ]}
        diff = compare_parameters(accepted, candidate,
                                  ACCEPTED_META, CANDIDATE_META)
        self.assertTrue(diff["complete"])
        self.assertEqual(diff["totals"], {
            "accepted_commands": 1, "candidate_commands": 1,
            "common_commands": 1, "added_commands": 0,
            "removed_commands": 0, "semantic_changed_commands": 1,
            "help_only_changed_commands": 0,
            "incomparable_commands": 0, "unchanged_commands": 0,
            "added_parameters": 1, "removed_parameters": 1,
            "changed_parameters": 6, "help_changed_parameters": 0,
            "incomparable_parameters": 0})
        # The one affected command is reported exactly once, with
        # every parameter's complete field differences.
        self.assertEqual(len(diff["commands"]), 1)
        changes = {change["parameter"]: change
                   for change in semantic(diff, "iam user list")
                   ["semantic_changes"]}
        self.assertEqual(sorted(changes), [
            "compartment_id", "lifecycle_state", "limit",
            "new_option", "page", "removed_option", "sort_by",
            "wait_for_state"])
        alias = changes["compartment_id"]["fields"]
        self.assertEqual(alias["flags"]["added"], ["--compartment"])
        self.assertEqual(alias["flags"]["removed"], [])
        self.assertEqual(alias["required"],
                         {"accepted": True, "candidate": False})
        self.assertEqual(
            changes["limit"]["fields"]["type"]["accepted"]["name"],
            "integer")
        enum = changes["lifecycle_state"]["fields"]["type"]
        self.assertEqual(enum["choices_added"], ["INACTIVE"])
        self.assertEqual(enum["choices_removed"], ["DELETED"])
        self.assertEqual(changes["page"]["fields"]["default"], {
            "accepted": {"state": "explicit", "value": 0},
            "candidate": {"state": "explicit", "value": ""}})
        # Absent default -> explicit false is a semantic change.
        self.assertEqual(changes["sort_by"]["fields"]["default"], {
            "accepted": ABSENT,
            "candidate": {"state": "explicit", "value": False}})
        self.assertEqual(
            changes["wait_for_state"]["fields"]["multiple"],
            {"accepted": False, "candidate": True})
        self.assertEqual(changes["new_option"]["change"], "added")
        self.assertIn("candidate", changes["new_option"])
        self.assertEqual(changes["removed_option"]["change"],
                         "removed")
        self.assertIn("accepted", changes["removed_option"])

    def test_reorder_and_help_only_are_not_semantic(self):
        accepted = {"os bucket list": [
            record("fields", flags=["--fields", "-f"], type={
                "class": "Choice", "name": "choice",
                "choices": ["tags", "approximateCount"],
                "case_sensitive": True, "constraints": {}}),
            record("compartment_id"),
        ], "iam user get": [record("user_id", required=True)]}
        candidate = {"iam user get": [
            record("user_id", required=True)], "os bucket list": [
            # Parameters, flags and choices reordered; help edited.
            record("compartment_id", help="Rewritten help."),
            record("fields", flags=["-f", "--fields"], type={
                "class": "Choice", "name": "choice",
                "choices": ["approximateCount", "tags"],
                "case_sensitive": True, "constraints": {}}),
        ]}
        diff = compare_parameters(accepted, candidate,
                                  ACCEPTED_META, CANDIDATE_META)
        self.assertEqual(diff["totals"]["semantic_changed_commands"],
                         0)
        self.assertEqual(diff["totals"]["help_only_changed_commands"],
                         1)
        self.assertEqual(diff["totals"]["unchanged_commands"], 1)
        entry = semantic(diff, "os bucket list")
        self.assertEqual(entry["semantic_changes"], [])
        self.assertEqual(
            [change["parameter"] for change in entry["help_changes"]],
            ["compartment_id"])
        self.assertIn("help-only", render_text(diff))

    def test_absent_vs_explicit_false_zero_empty(self):
        for value in (False, 0, "", None):
            accepted = {"a b": [record("opt")]}
            candidate = {"a b": [record(
                "opt", default={"state": "explicit",
                                "value": value})]}
            diff = compare_parameters(accepted, candidate)
            self.assertEqual(
                diff["totals"]["semantic_changed_commands"], 1,
                value)
        # Absent on both sides is unchanged, as is explicit false.
        for default in (dict(ABSENT),
                        {"state": "explicit", "value": False}):
            side = {"a b": [record("opt", default=copy.deepcopy(
                default))]}
            diff = compare_parameters(side, copy.deepcopy(side))
            self.assertEqual(diff["totals"]["unchanged_commands"], 1)
            self.assertEqual(diff["commands"], [])

    def test_incomparable_values_flagged_not_semantic(self):
        incomparable = {"state": "incomparable",
                        "reason": "callable value",
                        "value_type": "function"}
        accepted = {"a b": [record("opt", default=incomparable),
                            record("other")]}
        candidate = {"a b": [
            record("opt",
                   default={"state": "explicit", "value": "x"}),
            record("other", required=True)]}
        diff = compare_parameters(accepted, candidate)
        entry = semantic(diff, "a b")
        # The incomparable field is flagged and excluded; the real
        # requiredness change on the sibling is still reported, and
        # the command still appears exactly once.
        self.assertEqual(len(diff["commands"]), 1)
        self.assertEqual(
            [(item["parameter"], item["field"])
             for item in entry["incomparable"]],
            [("opt", "default")])
        self.assertEqual(
            [change["parameter"]
             for change in entry["semantic_changes"]], ["other"])
        self.assertEqual(diff["totals"]["incomparable_commands"], 1)
        self.assertEqual(diff["totals"]["incomparable_parameters"], 1)
        self.assertIn("incomparable", render_text(diff))

    def test_duplicate_names_pair_canonically(self):
        # Two same-name options (upstream's duplicated --from-json):
        # identical pairs are unchanged in any order, and dropping
        # one is a single removed parameter with its occurrence.
        accepted = {"a b": [record("from_json"),
                            record("from_json", required=True)]}
        reordered = {"a b": [record("from_json", required=True),
                             record("from_json")]}
        diff = compare_parameters(accepted, reordered)
        self.assertEqual(diff["totals"]["unchanged_commands"], 1)
        dropped = {"a b": [record("from_json")]}
        diff = compare_parameters(accepted, dropped)
        changes = semantic(diff, "a b")["semantic_changes"]
        self.assertEqual(diff["totals"]["removed_parameters"], 1)
        self.assertEqual(changes[0]["change"], "removed")
        self.assertIn("occurrence", changes[0])

    def test_added_removed_commands_listed_separately(self):
        accepted = {"a b": [record("x")], "old cmd": [record("y")]}
        candidate = {"a b": [record("x")],
                     "new cmd": [record("z"), record("w")]}
        diff = compare_parameters(accepted, candidate)
        self.assertEqual(diff["added_commands"], [{
            "command": "new cmd", "parameters": ["w", "z"]}])
        self.assertEqual(diff["removed_commands"], [{
            "command": "old cmd", "parameters": ["y"]}])
        self.assertEqual(diff["totals"]["unchanged_commands"], 1)
        self.assertEqual(diff["commands"], [])

    def test_self_diff_is_empty_and_stable(self):
        side = {"a b": [record("x"), record("y", required=True)],
                "(root)": [record("profile")]}
        diff = compare_parameters(side, copy.deepcopy(side),
                                  ACCEPTED_META, ACCEPTED_META)
        self.assertEqual(diff["totals"]["unchanged_commands"], 2)
        self.assertEqual(diff["commands"], [])
        again = compare_parameters(
            dict(reversed(list(side.items()))),
            copy.deepcopy(side), ACCEPTED_META, ACCEPTED_META)
        self.assertEqual(json.dumps(diff, sort_keys=True),
                         json.dumps(again, sort_keys=True))


class ParseTest(unittest.TestCase):
    def test_valid_inventory(self):
        commands, metadata = parse_parameter_inventory(
            inventory({"a b": [record("x")]}, ACCEPTED_META))
        self.assertEqual(list(commands), ["a b"])
        self.assertEqual(metadata["parameters"], 1)
        self.assertEqual(metadata["oci_cli"], "1.0.0")

    def test_empty_and_malformed_rejected(self):
        with self.assertRaisesRegex(OptionDiffError, "no commands"):
            parse_parameter_inventory(inventory({}, ACCEPTED_META))
        with self.assertRaisesRegex(OptionDiffError, "schema"):
            parse_parameter_inventory({"kind": "other"})
        bad = inventory({"a b": [record("x")]}, ACCEPTED_META)
        del bad["parameter_records"]["a b"][0]["required"]
        with self.assertRaisesRegex(OptionDiffError, "malformed"):
            parse_parameter_inventory(bad)

    def test_duplicate_names_allowed_count_mismatch_rejected(self):
        # Duplicate names are real upstream (two --from-json
        # options on one command).
        commands, _ = parse_parameter_inventory(inventory(
            {"a b": [record("x"), record("x")]}, ACCEPTED_META))
        self.assertEqual(len(commands["a b"]), 2)
        bad = inventory({"a b": [record("x")]}, ACCEPTED_META)
        bad["parameters"] = 99
        with self.assertRaisesRegex(OptionDiffError, "refusing"):
            parse_parameter_inventory(bad)


class NormalizeTest(unittest.TestCase):
    def fake_param(self, **overrides):
        param = types.SimpleNamespace(
            name="opt", opts=["--opt"], secondary_opts=[],
            required=False, callback=None, multiple=False, nargs=1,
            count=False, is_flag=False, flag_value=None, envvar=None,
            hidden=False, deprecated=False, prompt=None,
            confirmation_prompt=False, hide_input=False, help="Help.",
            default=None, _default_explicit=False,
            type=types.SimpleNamespace(name="text"))
        for key, value in overrides.items():
            setattr(param, key, value)
        return param

    def test_default_absent_vs_explicit(self):
        # A flag's implicit False is absent, not explicit false.
        self.assertEqual(normalize_default(self.fake_param(
            default=False, is_flag=True)), ABSENT)
        self.assertEqual(normalize_default(self.fake_param(
            default=False, _default_explicit=True)),
            {"state": "explicit", "value": False})
        for value in (0, "", None):
            self.assertEqual(normalize_default(self.fake_param(
                default=value, _default_explicit=True)),
                {"state": "explicit", "value": value})

    def test_incomparable_and_sentinel_values(self):
        self.assertEqual(
            normalize_value(lambda: 1)["state"], "incomparable")
        self.assertEqual(
            normalize_value(object())["state"], "incomparable")
        self.assertEqual(
            normalize_value(float("nan"))["state"], "incomparable")
        self.assertEqual(normalize_value([1, "a", False]),
                         [1, "a", False])
        self.assertEqual(normalize_value({"b": 1, "a": [0, ""]}),
                         {"a": [0, ""], "b": 1})

        class Sentinel:
            def __repr__(self):
                return "<DEFAULT>"
        self.assertEqual(normalize_value(Sentinel()),
                         {"sentinel": "<DEFAULT>"})

    def test_type_normalization(self):
        class IntRange:
            name = "integer range"
            min, max = 1, 1000
            min_open = max_open = clamp = False
        normalized = normalize_type(IntRange())
        self.assertEqual(normalized["class"], "IntRange")
        self.assertEqual(normalized["constraints"]["max"], 1000)

        class Choice:
            name = "choice"
            choices = ("B", "A")
            case_sensitive = False
        normalized = normalize_type(Choice())
        self.assertEqual(normalized["choices"], ["B", "A"])
        self.assertEqual(normalized["case_sensitive"], False)

    def test_parameter_record_required_sources(self):
        click = types.SimpleNamespace(Argument=type("Argument", (), {}))

        def make_callback(required):
            def callback(ctx, param, value):
                return required, value
            return callback
        from_closure = parameter_record(self.fake_param(
            callback=make_callback(True)), click)
        self.assertTrue(from_closure["required"])
        from_help = parameter_record(self.fake_param(
            help="The thing. [required]"), click)
        self.assertTrue(from_help["required"])
        plain = parameter_record(self.fake_param(), click)
        self.assertFalse(plain["required"])
        self.assertEqual(plain["kind"], "option")
        self.assertEqual(set(plain), set(option_diff.RECORD_FIELDS))


class ExtractionTest(unittest.TestCase):
    """Failed extraction is incomplete analysis, never a diff."""

    def extract(self, runner, versions=CANDIDATE_VERSIONS,
                stale=False):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        work = Path(tmp.name) / "work"
        if stale:
            work.mkdir(parents=True)
            (work / "candidate-parameters.json").write_text(
                "{}", encoding="utf-8")
        result = extract_side(
            "candidate", Path(tmp.name) / "venv", versions,
            ACCEPTED_VERSIONS, work, runner)
        return result, work

    def test_failed_extraction_raises_and_drops_stale_output(self):
        def runner(command, env):
            return 1, "", "boom: service failed to load"
        with self.assertRaisesRegex(
                OptionDiffError,
                "analysis incomplete.*must not be read as option "
                "removal"):
            self.extract(runner, stale=True)

    def test_success_without_output_raises(self):
        with self.assertRaisesRegex(OptionDiffError,
                                    "analysis incomplete"):
            self.extract(lambda command, env: (0, "", ""))

    def test_empty_extraction_raises(self):
        def runner(command, env):
            output = Path(command[command.index("--output") + 1])
            output.write_text(json.dumps(inventory(
                {}, CANDIDATE_META)), encoding="utf-8")
            return 0, "", ""
        with self.assertRaisesRegex(OptionDiffError, "no commands"):
            self.extract(runner)

    def test_metadata_version_mismatch_raises(self):
        def runner(command, env):
            output = Path(command[command.index("--output") + 1])
            output.write_text(json.dumps(inventory(
                {"a b": [record("x")]},
                {"python": "3.12.3", "oci_cli": "9.9.9",
                 "sdk": "2.1.0"})), encoding="utf-8")
            return 0, "", ""
        with self.assertRaisesRegex(OptionDiffError,
                                    "not the gated"):
            self.extract(runner)

    def test_successful_extraction_uses_explicit_interpreter(self):
        seen = {}

        def runner(command, env):
            seen["command"] = command
            seen["env"] = env
            output = Path(command[command.index("--output") + 1])
            output.write_text(json.dumps(inventory(
                {"a b": [record("x")]}, CANDIDATE_META)),
                encoding="utf-8")
            return 0, "", ""

        (commands, metadata), work = self.extract(runner)
        self.assertEqual(list(commands), ["a b"])
        self.assertEqual(metadata["oci_cli"], "1.1.0")
        self.assertIn("parameters_sha256", metadata)
        command = seen["command"]
        self.assertTrue(command[0].endswith("venv/bin/python"))
        self.assertIn("--extract", command)
        self.assertEqual(
            command[command.index("--expect-oci-cli") + 1], "1.1.0")
        self.assertEqual(
            command[command.index("--expect-sdk") + 1], "2.1.0")
        self.assertNotIn("PYTHONPATH", seen["env"])
        self.assertNotIn("VIRTUAL_ENV", seen["env"])
        self.assertTrue(seen["env"]["HOME"].startswith(str(work)))


class FileModeTest(unittest.TestCase):
    def write_side(self, directory, name, commands, meta):
        path = Path(directory) / f"{name}.json"
        path.write_text(json.dumps(inventory(commands, meta)),
                        encoding="utf-8")
        return path

    def test_compare_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted = self.write_side(
                tmp, "accepted", {"a b": [record("x")]},
                ACCEPTED_META)
            candidate = self.write_side(
                tmp, "candidate",
                {"a b": [record("x", required=True)]},
                CANDIDATE_META)
            diff = compare_files(accepted, candidate)
            self.assertEqual(
                diff["totals"]["semantic_changed_commands"], 1)
            self.assertEqual(diff["candidate"]["oci_cli"], "1.1.0")

    def test_main_file_mode_and_failed_side_writes_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted = self.write_side(
                tmp, "accepted", {"a b": [record("x")]},
                ACCEPTED_META)
            candidate = self.write_side(
                tmp, "candidate", {"a b": [record("x")]},
                CANDIDATE_META)
            out = io.StringIO()
            with redirect_stdout(out):
                code = main([
                    "--accepted-parameters", str(accepted),
                    "--candidate-parameters", str(candidate)])
            self.assertEqual(code, 0)
            self.assertEqual(json.loads(out.getvalue())
                             ["totals"]["unchanged_commands"], 1)

            # A failed/empty candidate extraction: exit 2, and a
            # pre-existing output file is left exactly as it was.
            candidate.write_text(json.dumps(inventory(
                {}, CANDIDATE_META)), encoding="utf-8")
            output = Path(tmp) / "diff.json"
            output.write_text("sentinel\n", encoding="utf-8")
            with redirect_stderr(io.StringIO()):
                code = main([
                    "--accepted-parameters", str(accepted),
                    "--candidate-parameters", str(candidate),
                    "--output", str(output)])
            self.assertEqual(code, 2)
            self.assertEqual(output.read_text(), "sentinel\n")

    def test_duplicate_json_keys_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted = self.write_side(
                tmp, "accepted", {"a b": [record("x")]},
                ACCEPTED_META)
            candidate = Path(tmp) / "candidate.json"
            candidate.write_text(
                '{"schema_version": 1, "schema_version": 1}',
                encoding="utf-8")
            with self.assertRaisesRegex(OptionDiffError,
                                        "duplicate key"):
                compare_files(accepted, candidate)

    def test_main_requires_explicit_candidate(self):
        with redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as caught:
                main([])
        self.assertEqual(caught.exception.code, 2)

    def test_main_refuses_data_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            accepted = self.write_side(
                tmp, "accepted", {"a b": [record("x")]},
                ACCEPTED_META)
            candidate = self.write_side(
                tmp, "candidate", {"a b": [record("x")]},
                CANDIDATE_META)
            with redirect_stderr(io.StringIO()):
                code = main([
                    "--accepted-parameters", str(accepted),
                    "--candidate-parameters", str(candidate),
                    "--output",
                    str(option_diff.ROOT / "data" / "diff.json")])
            self.assertEqual(code, 2)


if __name__ == "__main__":
    unittest.main()
