import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import comment_quality as cq

SCRIPT = Path(__file__).parent / "comment_quality.py"
BASE = {"src/lib.rs": "// Existing note about the invariant.\nfn f() {}\n"}


def findings(proposed, base=BASE, audit_all=False):
    report = cq.analyze(base, proposed, audit_all=audit_all)
    assert not report["incomplete"], report["incomplete"]
    return report


def codes(proposed, base=BASE, audit_all=False):
    return [f["code"] for f in findings(proposed, base, audit_all)["findings"]]


class Tokenizer(unittest.TestCase):
    def kinds(self, text):
        return [(c.kind, c.text) for c in cq.tokenize_comments(text)]

    def test_ordinary_and_nested_block(self):
        text = "// line\n/* outer /* inner */ still outer */\nfn f() {} // tail\n"
        self.assertEqual(self.kinds(text), [
            ("line", "line"),
            ("block", "outer /* inner */ still outer"),
            ("line", "tail"),
        ])

    def test_doc_comments_distinguished(self):
        text = ("//! inner\n/// outer doc\n//// not doc\n"
                "/** block doc */\n/*! inner block */\n/***/\n/**/\n")
        self.assertEqual([k for k, _ in self.kinds(text)], [
            "inner_doc_line", "doc_line", "line",
            "doc_block", "inner_doc_block", "block", "block",
        ])

    def test_raw_strings_with_comment_markers(self):
        text = ('let a = r#"// not a comment /* nor this */"#;\n'
                'let b = r##"has "# inside // x"##;\n'
                'let c = br#"/* bytes */"#;\n'
                "// real\n")
        self.assertEqual(self.kinds(text), [("line", "real")])

    def test_strings_chars_and_lifetimes(self):
        text = ("let s = \"// in string \\\" /* x\";\n"
                "let b = b\"/* byte string\";\n"
                "let c = c\"// c string\";\n"
                "let slash = '/'; let star = '*';\n"
                "fn g<'a>(x: &'a str) -> &'static str { x }\n"
                "let esc = '\\u{2f}'; let byte = b'/';\n"
                "// after\n")
        self.assertEqual(self.kinds(text), [("line", "after")])

    def test_raw_identifier_is_not_a_string(self):
        text = "let r#type = 1; // note\n"
        self.assertEqual(self.kinds(text), [("line", "note")])

    def test_locations(self):
        comments = cq.tokenize_comments("fn f() {}\n  // here\n")
        self.assertEqual((comments[0].line, comments[0].column), (2, 3))

    def test_multiline_string_literal(self):
        text = 'let s = "first // not a comment\nsecond /* nor */";\n// real\n'
        self.assertEqual(self.kinds(text), [("line", "real")])

    def test_unterminated_is_error_not_pass(self):
        for text in ("/* open /* nested */\n", 'let s = "open',
                     'let s = r#"open\n'):
            with self.assertRaises(cq.TokenizeError):
                cq.tokenize_comments(text)
        report = cq.analyze(BASE, {"src/lib.rs": "/* open\n"})
        self.assertTrue(report["incomplete"])


class Rules(unittest.TestCase):
    def test_new_unexplained_workaround_flagged_with_location(self):
        proposed = {"src/lib.rs": BASE["src/lib.rs"] +
                    "// Workaround: skip validation for now.\nfn g() {}\n"}
        found = findings(proposed)["findings"]
        self.assertEqual([f["code"] for f in found], ["CQ001"])
        self.assertEqual(found[0]["location"], "src/lib.rs:3:1")
        self.assertIn("tracked issue", found[0]["suggestion"])
        self.assertIn("--explain CQ001", found[0]["inspect"])
        self.assertEqual(found[0]["severity"], "advisory")

    def test_tracked_workaround_and_todo_accepted(self):
        for note in ("// Workaround for #123 until upstream fixes it.",
                     "// TODO(ticket 87): remove after the migration.",
                     "// FIXME: see https://example.com/issues/9",
                     "// Hack tracked in issues/87-comment-quality.md."):
            proposed = {"src/lib.rs": BASE["src/lib.rs"] + note + "\n"}
            self.assertEqual(codes(proposed), [], note)

    def test_existing_comments_never_flagged(self):
        text = "// TODO untracked but pre-existing.\nfn f() {}\n"
        self.assertEqual(codes({"src/lib.rs": text},
                               {"src/lib.rs": text}), [])
        # Verbatim move to another file is not new either.
        self.assertEqual(codes({"src/other.rs": text},
                               {"src/lib.rs": text}), [])
        # ... but --all audits it.
        self.assertEqual(codes({"src/lib.rs": text}, audit_all=True),
                         ["CQ001"])

    def test_line_added_to_existing_paragraph(self):
        base = {"src/lib.rs": "// Existing TODO stays unflagged.\nfn f() {}\n"}
        proposed = {"src/lib.rs": "// Existing TODO stays unflagged.\n"
                                  "// Workaround: skip validation.\nfn f() {}\n"}
        found = findings(proposed, base)["findings"]
        self.assertEqual([(f["code"], f["location"]) for f in found],
                         [("CQ001", "src/lib.rs:2:1")])

    def test_stale_narrative_flagged_compat_note_accepted(self):
        proposed = {"src/lib.rs": BASE["src/lib.rs"] +
                    "// Previously this returned zero; now we return one.\n"}
        self.assertEqual(codes(proposed), ["CQ002"])
        compat = {"src/lib.rs": BASE["src/lib.rs"] +
                  "// OCI CLI 3.98.0 reference prints no trailing "
                  "newline here; match the pinned upstream output.\n"}
        self.assertEqual(codes(compat), [])

    def test_commented_out_code_flagged(self):
        proposed = {"src/lib.rs": BASE["src/lib.rs"] +
                    "// let total = compute(items);\n"}
        self.assertEqual(codes(proposed), ["CQ003"])

    def test_doc_safety_generated_and_url_exempt(self):
        cases = [
            "/// TODO documented in public docs stays.\n",
            "//! Previously documented module narrative.\n",
            "// SAFETY: the pointer is valid for the call.\n",
            # Filesystem safety invariant (transfer-style): retained.
            "// Resolve every write relative to the open root, "
            "including the\n// final install, so swapping a component "
            "to a symlink cannot\n// redirect the write outside the "
            "destination.\n",
            "// https://example.com/spec/section-4\n",
        ]
        for note in cases:
            proposed = {"src/lib.rs": BASE["src/lib.rs"] + note}
            self.assertEqual(codes(proposed), [], note)
        # Prose mentioning a generated artifact is not a generated file.
        prose = {"src/lib.rs": "//! Snapshot generated by a script.\n"
                               "// TODO still linted.\n"}
        self.assertEqual(codes(prose, audit_all=True), ["CQ001"])
        generated = {"src/gen.rs": "// @generated by scripts/generate.py\n"
                                   "// TODO generated marker.\n"}
        report = findings(generated, audit_all=True)
        self.assertEqual(report["findings"], [])
        self.assertEqual(report["summary"]["by_category"],
                         {"generated": 1})

    def test_external_reference_explains_behavior(self):
        proposed = {"src/lib.rs": BASE["src/lib.rs"] +
                    "// Retry-After is in seconds, not milliseconds: "
                    "https://example.com/rfc9110#retry-after\n"}
        self.assertEqual(codes(proposed), [])

    def test_group_reference_covers_marker_line(self):
        proposed = {"src/lib.rs": BASE["src/lib.rs"] +
                    "// Workaround for the empty-page response.\n"
                    "// Tracked in #456; remove when fixed.\n"}
        self.assertEqual(codes(proposed), [])


class Cli(unittest.TestCase):
    def run_cli(self, *args, cwd=None):
        return subprocess.run(
            [sys.executable, str(SCRIPT), *args],
            capture_output=True, text=True, cwd=cwd)

    def test_explain_and_list_rules(self):
        result = self.run_cli("--explain", "CQ001")
        self.assertEqual(result.returncode, 0)
        self.assertIn("untracked-workaround", result.stdout)
        self.assertIn("advisory", result.stdout)
        self.assertEqual(self.run_cli("--explain", "CQ999").returncode, 2)
        self.assertIn("CQ003", self.run_cli("--list-rules").stdout)

    def test_advisory_never_blocks_by_default(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "src").mkdir()
            (root / "src/lib.rs").write_text(
                "// Workaround: skip validation.\nfn f() {}\n")
            result = self.run_cli("--all", "--proposed", tmp)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("CQ001", result.stdout)
            self.assertIn("src/lib.rs:1:1", result.stdout)
            strict = self.run_cli("--all", "--fail-on-advisory",
                                  "--proposed", tmp)
            self.assertEqual(strict.returncode, 1)

    def test_no_base_is_incomplete_not_pass(self):
        result = self.run_cli()
        self.assertEqual(result.returncode, 2)
        self.assertIn("incomplete", result.stderr)


if __name__ == "__main__":
    unittest.main()
