#!/usr/bin/env python3
"""Detect disabled or weakened tests against a base revision.

Compares test discovery and definitions in the proposed tree with a
trusted base (a checkout directory or a git ref) so loss of
regression protection is visible in review even when the remaining
suite still passes. Rust `#[test]` functions and Python
`test_*.py` unittest methods are discovered syntactically; CI
selection files (`scripts/*.sh`, `.github/workflows/*.yml`,
`mise.toml`) are scanned for test invocations and for the
required-test evidence of ticket 83 (`--expect`, `--expect-marker`,
`--min-passed`, `ROCI_REQUIRE_TESTS=1` in scripts/required_tests.py
selections). Tests are matched by stable identity: same path and
name first, then a unique same-name test in another file (a move,
reported for review, never an automatic failure), then an exact
same-body rename.

Findings separate measurable execution loss from heuristic warnings:

- Confirmed (deterministic loss; exit 1 until each is explicitly
  handled with `--acknowledge CODE:IDENTITY` after review): a
  previously running test removed, newly `#[ignore]`d / skipped, an
  unconditional early return before its assertions, a test body
  emptied, a required `--expect`/`--expect-marker` removed, a
  lowered `--min-passed`, strict mode dropped, a coverage
  fail-uncovered threshold raised, or a selection narrowed to a
  strict subset (longer libtest filter, `--exact`/`--skip`/
  `--ignored` added, package/target scoping added, or a unittest
  discover pattern that no longer covers a test file).
- Advisory (heuristic strength warnings; never fail by default):
  removed assertions (including fixture/golden assertions, called
  out separately), assertions replaced by a new helper call,
  conditional ignore/skip or guard return, changed `#[cfg]`, an
  ignored test removed, or a selection invocation removed/changed
  without a provable subset relation. There is no universal
  assertion-count threshold: removed assertion texts are listed as
  old evidence for the reviewer, because a syntactic diff cannot
  establish semantic equivalence (one helper may replace many
  assertions equivalently).
- Info: moves, exact-body renames, un-ignoring, added selections.

Absent base history, an unreadable base, zero discovered base
tests, or a discovery parse failure is incomplete analysis
(exit 2), never a pass. Advisory findings fail only with the
opt-in `--fail-on-advisory`. This is a review tool, not a CI gate:
CI has no trusted base, so `scripts/ci.sh` runs only this tool's
unit tests. Run it before accepting a change, e.g.
`python3 scripts/test_weakening.py --base-ref origin/main`.

Known false positives, documented before any rule is made
mandatory beyond the deterministic set above: a narrowed selection
may still be covered by the full coverage run or another
invocation; a removed assertion may be subsumed by a stronger one
or an equivalent helper; a guard return may be a legitimate
prerequisite check (the SoftHSM token test pattern); a renamed or
split test may look like a removal plus additions; macro-generated
tests, `#[cfg]` on enclosing modules, `harness = false` /
`[[test]]` changes in Cargo.toml, and selections embedded in
Python code are not discovered. Acknowledgement, not silence, is
the handling for a confirmed loss that review accepts.
"""
import argparse
import ast
import fnmatch
import json
import os
import re
import shlex
import subprocess
import sys
import time
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ASSERT_MACROS = (
    "assert", "assert_eq", "assert_ne",
    "debug_assert", "debug_assert_eq", "debug_assert_ne", "panic",
)
FIXTURE_WORDS = re.compile(
    r"(fixture|golden|manifest|snapshot|expected|corpus)|\bcase\b", re.I
)
KEYWORDS = {
    "if", "else", "match", "while", "for", "loop", "return", "sizeof",
    "assert", "assert_eq", "assert_ne", "debug_assert", "panic",
    "format", "vec", "println", "eprintln", "Some", "Ok", "Err", "None",
}


@dataclass
class TestDef:
    kind: str            # "rust" or "python"
    name: str            # leaf (rust) or Class.method (python)
    path: str
    line: int
    ignored: bool = False
    conditional_ignore: bool = False
    cfg: tuple = ()
    body: str = ""       # masked/normalized body text
    assertions: list = field(default_factory=list)
    calls: set = field(default_factory=set)
    early_return: str = "none"   # none | unconditional | conditional
    evidence: str = ""

    @property
    def identity(self):
        return f"{self.path}::{self.name}"


def finding(severity, code, identity, message, old="", new=""):
    return {
        "severity": severity, "code": code, "identity": identity,
        "id": f"{code}:{identity}", "message": message,
        "old": old, "new": new,
    }


# --- Rust discovery -------------------------------------------------------

def mask_rust(text):
    """Blank comments and string/char literals, preserving layout."""
    out = list(text)
    i, n = 0, len(text)

    def blank(start, end):
        end = min(end, n)
        out[start:end] = list(re.sub(r"[^\n]", " ", text[start:end]))

    while i < n:
        pair = text[i:i + 2]
        if pair == "//":
            end = text.find("\n", i)
            end = n if end < 0 else end
            blank(i, end)
            i = end
        elif pair == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if text[j:j + 2] == "/*":
                    depth += 1
                    j += 2
                elif text[j:j + 2] == "*/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif text[i] == '"' or (text[i] in "rb" and text[i + 1:i + 2] == '"'):
            start = i
            i += 2 if text[i] in "rb" else 1
            while i < n:
                if text[i] == "\\":
                    i += 2
                elif text[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
            blank(start, i)
        elif text[i] == "r" and re.match(r'r#+"', text[i:]):
            hashes = re.match(r"r(#+)\"", text[i:]).group(1)
            closer = '"' + hashes
            end = text.find(closer, i)
            end = n if end < 0 else end + len(closer)
            blank(i, end)
            i = end
        elif text[i] == "'" and re.match(r"'(\\.|[^'\\])'", text[i:]):
            end = i + len(re.match(r"'(\\.|[^'\\])'", text[i:]).group(0))
            blank(i, end)
            i = end
        else:
            i += 1
    return "".join(out)


def balanced(text, start, opener="{", closer="}"):
    """Index just past the matching closer, or -1 if unbalanced."""
    depth = 0
    for i in range(start, len(text)):
        if text[i] == opener:
            depth += 1
        elif text[i] == closer:
            depth -= 1
            if depth == 0:
                return i + 1
    return -1


def rust_assertions(body):
    assertions = []
    for match in re.finditer(
        r"\b(" + "|".join(ASSERT_MACROS) + r")!\s*\(", body
    ):
        end = balanced(body, match.end() - 1, "(", ")")
        if end > 0:
            assertions.append(
                " ".join(body[match.start():end].split())
            )
    return assertions


def rust_calls(body):
    calls = set()
    for match in re.finditer(r"(?:\.|::|\b)([A-Za-z_]\w*)\s*(?:!)?\s*\(", body):
        if match.group(1) not in KEYWORDS:
            calls.add(match.group(1))
    return calls


def rust_early_return(body):
    """Classify a return before the first assertion in a masked body."""
    first_assert = min(
        (m.start() for m in re.finditer(
            r"\b(?:" + "|".join(ASSERT_MACROS) + r")!\s*\(", body)),
        default=len(body),
    )
    depth = 0
    result = "none"
    for match in re.finditer(r"[{}]|\breturn\b", body):
        token = match.group(0)
        if token == "{":
            depth += 1
        elif token == "}":
            depth -= 1
        elif match.start() < first_assert:
            if depth == 0:
                return "unconditional"
            result = "conditional"
    return result


ATTR_FN = re.compile(
    r"((?:#\[[^\]]*(?:\][^\[]*)?\]\s*)+)"
    r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?"
    r"fn\s+([A-Za-z_]\w*)\s*(?:<[^>{]*>)?\s*\("
)


def discover_rust(path, text):
    """Return (tests, errors) for one Rust source file."""
    masked = mask_rust(text)
    tests, errors = [], []
    if masked.count("{") != masked.count("}"):
        if "#[test]" in text:
            errors.append(f"{path}: unbalanced braces; discovery failed")
        return tests, errors
    attr_count = len(re.findall(r"#\[\s*(?:\w+::)*test\s*\]", masked))
    for match in ATTR_FN.finditer(masked):
        attrs = re.findall(r"#\[([^\]]*)\]", match.group(1))
        names = []
        for attr in attrs:
            name_match = re.match(r"[\w:]+", attr.strip())
            names.append(name_match.group(0) if name_match else "")
        if not any(name == "test" or name.endswith("::test") for name in names):
            continue
        brace = masked.find("{", match.end())
        semi = masked.find(";", match.end())
        if brace < 0 or (0 <= semi < brace):
            errors.append(f"{path}: test {match.group(2)} has no body")
            continue
        end = balanced(masked, brace)
        if end < 0:
            errors.append(f"{path}: test {match.group(2)} body unbalanced")
            continue
        body = masked[brace + 1:end - 1]
        line = masked.count("\n", 0, match.start()) + 1
        tests.append(TestDef(
            kind="rust", name=match.group(2), path=path, line=line,
            ignored=any(name == "ignore" for name in names),
            conditional_ignore=any(
                name == "cfg_attr" and "ignore" in attr
                for name, attr in zip(names, attrs)
            ),
            cfg=tuple(sorted(
                attr for name, attr in zip(names, attrs) if name == "cfg"
            )),
            body=" ".join(body.split()),
            assertions=rust_assertions(body),
            calls=rust_calls(body),
            early_return=rust_early_return(body),
            evidence=" ".join(
                text[match.start():brace].split()
            )[:160],
        ))
    if len(tests) != attr_count:
        errors.append(
            f"{path}: {attr_count} #[test] attributes but "
            f"{len(tests)} test definitions discovered"
        )
    return tests, errors


# --- Python discovery -----------------------------------------------------

def discover_python(path, text):
    tests, errors = [], []
    try:
        tree = ast.parse(text)
    except SyntaxError as error:
        return tests, [f"{path}: Python parse failed ({error.msg})"]
    for node in ast.walk(tree):
        if not isinstance(node, ast.ClassDef):
            continue
        for item in node.body:
            if not isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)):
                continue
            if not item.name.startswith("test"):
                continue
            decorators = [
                ast.unparse(decorator) for decorator in item.decorator_list
            ]
            assertions, calls = [], set()
            for sub in ast.walk(item):
                if isinstance(sub, ast.Call):
                    func = sub.func
                    if isinstance(func, ast.Attribute):
                        calls.add(func.attr)
                        if func.attr.startswith("assert"):
                            assertions.append(ast.unparse(sub))
                    elif isinstance(func, ast.Name):
                        calls.add(func.id)
                elif isinstance(sub, ast.Assert):
                    assertions.append(ast.unparse(sub))
            early = "none"
            for statement in item.body:
                if isinstance(statement, ast.Return):
                    early = "unconditional"
                    break
                if isinstance(statement, ast.If) and any(
                    isinstance(sub, ast.Return) for sub in ast.walk(statement)
                ):
                    early = "conditional"
                if isinstance(statement, (ast.Assert, ast.Expr)):
                    break
            tests.append(TestDef(
                kind="python", name=f"{node.name}.{item.name}",
                path=path, line=item.lineno,
                ignored=any(
                    re.search(r"\bskip\s*(\(|$)", d) and "skipIf" not in d
                    and "skipUnless" not in d for d in decorators
                ),
                conditional_ignore=any(
                    "skipIf" in d or "skipUnless" in d for d in decorators
                ),
                body=" ".join(
                    (ast.get_source_segment(text, item) or "").split()
                ),
                assertions=[" ".join(a.split()) for a in assertions],
                calls=calls, early_return=early,
                evidence=f"def {item.name}({ast.unparse(item.args)})",
            ))
    return tests, errors


# --- Selection discovery --------------------------------------------------

def selection_lines(text):
    joined = text.replace("\\\n", " ")
    return [
        line for line in joined.splitlines()
        if line.strip() and not line.strip().startswith("#")
    ]


def parse_cargo(tokens, index):
    """Parse one cargo test/llvm-cov invocation starting at tokens[index]."""
    kind = tokens[index + 1]
    rest = []
    for token in tokens[index + 2:]:
        if token in (";", "&&", "||", "|", ")", ">", ">>"):
            break
        rest.append(token)
    pre, _, post = rest, [], []
    if "--" in rest:
        split = rest.index("--")
        pre, post = rest[:split], rest[split + 1:]
    packages, targets, positional = [], [], []
    i = 0
    while i < len(pre):
        token = pre[i]
        if token in ("-p", "--package") and i + 1 < len(pre):
            packages.append(pre[i + 1])
            i += 2
        elif token.startswith("--package="):
            packages.append(token.split("=", 1)[1])
            i += 1
        elif token in ("--test", "--bin", "--example", "--bench") \
                and i + 1 < len(pre):
            targets.append(f"{token[2:]}:{pre[i + 1]}")
            i += 2
        elif token in ("--lib", "--bins", "--tests", "--all-targets",
                       "--workspace", "--all"):
            targets.append(token[2:])
            i += 1
        elif token.startswith("-"):
            i += 2 if token in ("--profile", "--message-format",
                                "--target", "--features", "-j", "--jobs",
                                "--color", "--config") else 1
        else:
            positional.append(token)
            i += 1
    skips, libtest_positional = [], []
    i = 0
    while i < len(post):
        token = post[i]
        if token == "--skip" and i + 1 < len(post):
            skips.append(post[i + 1])
            i += 2
        elif token.startswith("-"):
            i += 1
        else:
            libtest_positional.append(token)
            i += 1
    return {
        "kind": f"cargo-{kind}",
        "packages": tuple(sorted(packages)),
        "targets": tuple(sorted(targets)),
        "filter": (positional + libtest_positional or [None])[0],
        "exact": "--exact" in post,
        "ignored": "--ignored" in post,
        "skips": tuple(sorted(skips)),
        "no_run": "--no-run" in pre,
    }


def invocation_signature(invocation):
    return tuple(sorted(invocation.items()))


def describe_invocation(invocation):
    parts = [invocation["kind"]]
    if invocation["packages"]:
        parts.append("packages=" + ",".join(invocation["packages"]))
    if invocation["targets"]:
        parts.append("targets=" + ",".join(invocation["targets"]))
    if invocation["filter"]:
        parts.append(f"filter={invocation['filter']}")
    for flag in ("exact", "ignored", "no_run"):
        if invocation[flag]:
            parts.append(flag)
    if invocation["skips"]:
        parts.append("skip=" + ",".join(invocation["skips"]))
    return " ".join(parts)


def discover_selection(path, text):
    selection = {
        "invocations": [], "expects": [], "markers": [],
        "min_passed": [], "strict": 0, "thresholds": {},
        "discover_patterns": [],
    }
    for line in selection_lines(text):
        try:
            tokens = shlex.split(line)
        except ValueError:
            tokens = line.split()
        selection["strict"] += line.count("ROCI_REQUIRE_TESTS=1")
        for match in re.finditer(r"--fail-uncovered-(\w+)\s+(\d+)", line):
            kind, value = match.group(1), int(match.group(2))
            selection["thresholds"][kind] = max(
                value, selection["thresholds"].get(kind, 0)
            )
        i = 0
        while i < len(tokens):
            token = tokens[i]
            if token in ("--expect", "--expect-marker", "--min-passed") \
                    and i + 1 < len(tokens):
                key = {"--expect": "expects", "--expect-marker": "markers",
                       "--min-passed": "min_passed"}[token]
                value = tokens[i + 1]
                selection[key].append(
                    int(value) if key == "min_passed" and value.isdigit()
                    else value
                )
                i += 2
            elif token == "cargo" and i + 1 < len(tokens) \
                    and tokens[i + 1] in ("test", "llvm-cov"):
                invocation = parse_cargo(tokens, i)
                invocation["path"] = path
                selection["invocations"].append(invocation)
                i += 2
            elif token == "discover":
                pattern = "test*.py"
                for j, part in enumerate(tokens):
                    if part == "-p" and j + 1 < len(tokens):
                        pattern = tokens[j + 1]
                selection["discover_patterns"].append(pattern)
                i += 1
            else:
                i += 1
    return selection


def is_selection_file(path):
    return (
        (path.startswith("scripts/") and path.endswith(".sh"))
        or (path.startswith(".github/workflows/")
            and path.endswith((".yml", ".yaml")))
        or path == "mise.toml"
    )


def relevant(path):
    return (
        path.endswith(".rs")
        or (Path(path).name.startswith("test_") and path.endswith(".py"))
        or is_selection_file(path)
    )


def discover(texts):
    """Return (tests, selection-by-path, discovery errors)."""
    tests, errors, selections = [], [], {}
    for path, text in sorted(texts.items()):
        if path.endswith(".rs"):
            found, found_errors = discover_rust(path, text)
            tests += found
            errors += found_errors
        elif path.endswith(".py"):
            found, found_errors = discover_python(path, text)
            tests += found
            errors += found_errors
        if is_selection_file(path):
            selections[path] = discover_selection(path, text)
    return tests, selections, errors


# --- Comparison -----------------------------------------------------------

def match_tests(base, proposed):
    """Return (pairs, removed, added); pairs carry a match kind."""
    pairs, used = [], set()
    remaining_base = list(base)
    for kind, key in (
        ("same", lambda t: (t.kind, t.path, t.name)),
        ("moved", lambda t: (t.kind, t.name)),
        ("renamed", lambda t: (t.kind, t.body)),
    ):
        base_counts = Counter(key(t) for t in remaining_base)
        proposed_counts = Counter(
            key(t) for t in proposed if id(t) not in used
        )
        index = {}
        for t in proposed:
            if id(t) not in used:
                index.setdefault(key(t), []).append(t)
        still = []
        for old in remaining_base:
            candidates = [
                t for t in index.get(key(old), []) if id(t) not in used
            ]
            unique = (
                base_counts[key(old)] == 1
                and proposed_counts[key(old)] == 1
            )
            if candidates and (kind == "same" or unique):
                new = candidates[0]
                used.add(id(new))
                pairs.append((old, new, kind))
            else:
                still.append(old)
        remaining_base = still
    added = [t for t in proposed if id(t) not in used]
    return pairs, remaining_base, added


def compare_pair(old, new, match_kind, findings):
    identity = new.identity
    if match_kind == "moved":
        findings.append(finding(
            "info", "test-moved", identity,
            "test moved; matched by stable name, not a removal",
            old.identity, new.identity,
        ))
    elif match_kind == "renamed":
        findings.append(finding(
            "info", "test-renamed", identity,
            "test renamed with an identical body; matched by body",
            old.identity, new.identity,
        ))
    if new.ignored and not old.ignored:
        findings.append(finding(
            "confirmed", "newly-ignored", identity,
            "previously running test is now ignored/skipped",
            old.evidence, new.evidence,
        ))
    elif old.ignored and not new.ignored:
        findings.append(finding(
            "info", "unignored", identity,
            "previously ignored test now runs", old.evidence, new.evidence,
        ))
    if new.conditional_ignore and not old.conditional_ignore:
        findings.append(finding(
            "advisory", "conditional-ignore", identity,
            "conditional ignore/skip added; execution now depends on "
            "the condition", old.evidence, new.evidence,
        ))
    if new.cfg != old.cfg and new.cfg:
        findings.append(finding(
            "advisory", "cfg-changed", identity,
            "test cfg attributes changed; platform selection may narrow",
            ", ".join(old.cfg) or "(none)", ", ".join(new.cfg),
        ))
    if not new.body.strip() and old.body.strip():
        findings.append(finding(
            "confirmed", "test-emptied", identity,
            "test body emptied; it can no longer fail",
            old.body[:160], "(empty)",
        ))
        return
    if new.early_return == "unconditional" \
            and old.early_return != "unconditional":
        findings.append(finding(
            "confirmed", "early-return", identity,
            "unconditional return before the assertions; the rest of "
            "the test is unreachable",
            f"assertions: {len(old.assertions)}",
            "return before first assertion",
        ))
    elif new.early_return == "conditional" \
            and old.early_return == "none":
        findings.append(finding(
            "advisory", "conditional-early-return", identity,
            "guard return added before the assertions; verify the "
            "prerequisite cannot silently skip the scenario",
            "no guard return", "conditional return before assertions",
        ))
    removed = list((Counter(old.assertions) - Counter(new.assertions))
                   .elements())
    if removed:
        new_helpers = sorted(new.calls - old.calls)
        fixture = [a for a in removed if FIXTURE_WORDS.search(a)]
        if new_helpers:
            findings.append(finding(
                "advisory", "assertions-replaced-by-helper", identity,
                "assertions removed and new call(s) added; verify the "
                "helper asserts equivalently (no count threshold "
                "applies)",
                "; ".join(removed)[:300],
                "new calls: " + ", ".join(new_helpers),
            ))
        elif fixture:
            findings.append(finding(
                "advisory", "fixture-assertion-removed", identity,
                "fixture/golden assertion removed without a new "
                "helper call; verify the recorded expectation is "
                "still compared",
                "; ".join(fixture)[:300],
                f"{len(new.assertions)} assertion(s) remain",
            ))
            rest = [a for a in removed if a not in fixture]
            if rest:
                findings.append(finding(
                    "advisory", "assertions-removed", identity,
                    "assertions removed; verify they are subsumed",
                    "; ".join(rest)[:300],
                    f"{len(new.assertions)} assertion(s) remain",
                ))
        else:
            findings.append(finding(
                "advisory", "assertions-removed", identity,
                "assertions removed; verify they are subsumed or "
                "replaced equivalently",
                "; ".join(removed)[:300],
                f"{len(new.assertions)} assertion(s) remain",
            ))


def is_narrowing(old, new):
    """Whether new invocation provably selects a strict subset."""
    if old["kind"] != new["kind"] or old["no_run"] != new["no_run"]:
        return False
    if old["packages"] and old["packages"] != new["packages"]:
        return False
    if old["targets"] and old["targets"] != new["targets"]:
        return False
    narrowed = False
    if not old["packages"] and new["packages"]:
        narrowed = True
    if not old["targets"] and new["targets"]:
        narrowed = True
    if old["filter"] is None and new["filter"] is not None:
        narrowed = True
    elif old["filter"] and new["filter"] \
            and old["filter"] != new["filter"] \
            and old["filter"] in new["filter"]:
        narrowed = True
    elif old["filter"] != new["filter"]:
        return False
    if new["exact"] and not old["exact"]:
        narrowed = True
    if new["ignored"] and not old["ignored"]:
        narrowed = True
    if set(new["skips"]) > set(old["skips"]):
        narrowed = True
    return narrowed


def compare_selection(base_sel, proposed_sel, base_tests, proposed_tests,
                      findings):
    def total(selections, key):
        values = []
        for selection in selections.values():
            values += selection[key]
        return Counter(values)

    for key, code, label in (
        ("expects", "required-expectation-removed", "--expect"),
        ("markers", "required-marker-removed", "--expect-marker"),
    ):
        removed = total(base_sel, key) - total(proposed_sel, key)
        for value in sorted(removed.elements()):
            findings.append(finding(
                "confirmed", code, str(value),
                f"required-test {label} removed; the named execution "
                "evidence (ticket 83) is no longer verified",
                f"{label} {value}", "(absent)",
            ))
    base_strict = sum(s["strict"] for s in base_sel.values())
    proposed_strict = sum(s["strict"] for s in proposed_sel.values())
    if proposed_strict < base_strict:
        findings.append(finding(
            "confirmed", "strict-mode-removed", "ROCI_REQUIRE_TESTS=1",
            "strict required-test mode dropped from a selection; "
            "prerequisite skips may pass silently again",
            f"{base_strict} strict selection(s)",
            f"{proposed_strict} strict selection(s)",
        ))
    for path in sorted(set(base_sel) | set(proposed_sel)):
        old = base_sel.get(path, {"min_passed": [], "thresholds": {},
                                  "expects": [], "markers": []})
        new = proposed_sel.get(path, {"min_passed": [], "thresholds": {},
                                      "expects": [], "markers": []})
        old_min = sorted(v for v in old["min_passed"] if isinstance(v, int))
        new_min = sorted(v for v in new["min_passed"] if isinstance(v, int))
        lowered = (
            len(new_min) == len(old_min)
            and any(n < o for n, o in zip(new_min, old_min))
        ) or (
            len(new_min) < len(old_min)
            and Counter(old["expects"]) <= Counter(new["expects"])
            and Counter(old["markers"]) <= Counter(new["markers"])
        )
        if lowered:
            findings.append(finding(
                "confirmed", "min-passed-lowered", path,
                "--min-passed lowered or removed; fewer executions "
                "now satisfy the required check",
                f"min-passed {old_min}", f"min-passed {new_min}",
            ))
        for kind, value in sorted(old["thresholds"].items()):
            if new["thresholds"].get(kind, None) is None \
                    or new["thresholds"][kind] > value:
                findings.append(finding(
                    "confirmed", "coverage-threshold-raised",
                    f"{path}:fail-uncovered-{kind}",
                    "coverage fail-uncovered threshold raised or "
                    "removed; uncovered code may pass",
                    f"--fail-uncovered-{kind} {value}",
                    f"--fail-uncovered-{kind} "
                    f"{new['thresholds'].get(kind, '(absent)')}",
                ))
    # unittest discover coverage of Python test files.
    def covered(selections, tests):
        files = {t.path for t in tests if t.kind == "python"}
        patterns = [
            pattern for s in selections.values()
            for pattern in s["discover_patterns"]
        ]
        return {
            path for path in files
            if any(fnmatch.fnmatch(Path(path).name, p) for p in patterns)
        }, patterns

    base_covered, _ = covered(base_sel, base_tests)
    proposed_covered, proposed_patterns = covered(
        proposed_sel, proposed_tests
    )
    proposed_files = {t.path for t in proposed_tests if t.kind == "python"}
    for path in sorted((base_covered & proposed_files) - proposed_covered):
        findings.append(finding(
            "confirmed", "selection-narrowed", path,
            "unittest discover patterns no longer cover this test "
            "file; its tests no longer run in that selection",
            f"covered: {path}",
            "patterns: " + (", ".join(proposed_patterns) or "(none)"),
        ))
    # Cargo invocation narrowing / removal.
    def invocations(selections):
        return [
            invocation for s in selections.values()
            for invocation in s["invocations"]
        ]

    base_inv = invocations(base_sel)
    proposed_inv = invocations(proposed_sel)
    proposed_counts = Counter(
        invocation_signature(i) for i in proposed_inv
    )
    unmatched_base, unmatched_proposed = [], list(proposed_inv)
    for invocation in base_inv:
        signature = invocation_signature(invocation)
        if proposed_counts[signature] > 0:
            proposed_counts[signature] -= 1
            for candidate in unmatched_proposed:
                if invocation_signature(candidate) == signature:
                    unmatched_proposed.remove(candidate)
                    break
        else:
            unmatched_base.append(invocation)
    for old in unmatched_base:
        partner = next(
            (new for new in unmatched_proposed if is_narrowing(old, new)),
            None,
        )
        if partner is not None:
            unmatched_proposed.remove(partner)
            findings.append(finding(
                "confirmed", "selection-narrowed",
                f"{old['path']}:{describe_invocation(old)}",
                "test selection narrowed to a strict subset; "
                "previously selected tests may no longer run there",
                describe_invocation(old), describe_invocation(partner),
            ))
        else:
            findings.append(finding(
                "advisory", "selection-removed",
                f"{old['path']}:{describe_invocation(old)}",
                "test selection invocation removed or changed "
                "without a provable subset relation; verify the "
                "tests still run somewhere required",
                describe_invocation(old), "(absent or changed)",
            ))
    for new in unmatched_proposed:
        findings.append(finding(
            "info", "selection-added",
            f"{new['path']}:{describe_invocation(new)}",
            "test selection invocation added or changed",
            "(absent)", describe_invocation(new),
        ))


def analyze(base_texts, proposed_texts):
    """Compare two snapshots; return the review report dict."""
    base_tests, base_sel, base_errors = discover(base_texts)
    proposed_tests, proposed_sel, proposed_errors = discover(proposed_texts)
    incomplete = [f"base: {e}" for e in base_errors] + \
        [f"proposed: {e}" for e in proposed_errors]
    if not base_tests:
        incomplete.append("base: no tests discovered")
    if not proposed_texts:
        incomplete.append("proposed: no relevant files discovered")
    pairs, removed, added = match_tests(base_tests, proposed_tests)
    findings = []
    for old, new, kind in pairs:
        compare_pair(old, new, kind, findings)
    for old in removed:
        if old.ignored:
            findings.append(finding(
                "advisory", "ignored-test-removed", old.identity,
                "ignored test removed; it was not executing, so no "
                "measured execution loss", old.evidence, "(absent)",
            ))
        else:
            findings.append(finding(
                "confirmed", "test-removed", old.identity,
                "previously running test removed with no moved or "
                "renamed match", old.evidence, "(absent)",
            ))
    compare_selection(
        base_sel, proposed_sel, base_tests, proposed_tests, findings
    )
    order = {"confirmed": 0, "advisory": 1, "info": 2}
    findings.sort(key=lambda f: (order[f["severity"]], f["code"],
                                 f["identity"]))
    return {
        "summary": {
            "base_tests": len(base_tests),
            "proposed_tests": len(proposed_tests),
            "base_ignored": sum(t.ignored for t in base_tests),
            "proposed_ignored": sum(t.ignored for t in proposed_tests),
            "added": len(added), "removed": len(removed),
            "moved": sum(1 for _, _, k in pairs if k == "moved"),
            "renamed": sum(1 for _, _, k in pairs if k == "renamed"),
        },
        "findings": findings,
        "incomplete": incomplete,
    }


# --- Snapshot reading -----------------------------------------------------

def read_directory(root):
    texts = {}
    for directory, subdirs, files in os.walk(root):
        subdirs[:] = [
            name for name in subdirs
            if name not in (".git", "target", ".scratch", "__pycache__")
        ]
        for name in sorted(files):
            path = Path(directory) / name
            relative = str(path.relative_to(root))
            if relevant(relative) and not path.is_symlink():
                texts[relative] = path.read_text(
                    encoding="utf-8", errors="replace"
                )
    return texts


def read_git_ref(root, ref):
    listed = subprocess.run(
        ["git", "-C", str(root), "ls-tree", "-r", "--name-only", ref],
        capture_output=True, text=True,
    )
    if listed.returncode != 0:
        return None
    paths = [p for p in listed.stdout.splitlines() if relevant(p)]
    if not paths:
        return {}
    batch = subprocess.run(
        ["git", "-C", str(root), "cat-file", "--batch"],
        input="".join(f"{ref}:{path}\n" for path in paths).encode(),
        capture_output=True,
    )
    if batch.returncode != 0:
        return None
    texts, offset = {}, 0
    output = batch.stdout
    for path in paths:
        newline = output.find(b"\n", offset)
        header = output[offset:newline].decode(errors="replace")
        parts = header.split()
        if len(parts) < 3 or parts[1] == "missing":
            return None
        size = int(parts[2])
        start = newline + 1
        texts[path] = output[start:start + size].decode(
            encoding="utf-8", errors="replace"
        )
        offset = start + size + 1  # trailing newline after contents
    return texts


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="trusted base checkout directory")
    parser.add_argument("--base-ref", help="trusted base git ref")
    parser.add_argument("--proposed", default=str(ROOT),
                        help="proposed checkout directory")
    parser.add_argument(
        "--acknowledge", action="append", default=[],
        help="reviewed confirmed finding id CODE:IDENTITY (repeatable)",
    )
    parser.add_argument("--fail-on-advisory", action="store_true",
                        help="opt-in: advisory findings also fail")
    parser.add_argument("--report", help="write JSON review report here")
    args = parser.parse_args(argv)
    started = time.monotonic()
    proposed_root = Path(args.proposed).resolve()
    if args.base:
        base_root = Path(args.base).resolve()
        base_texts = read_directory(base_root) if base_root.is_dir() else None
        base_label = str(base_root)
    elif args.base_ref:
        base_texts = read_git_ref(proposed_root, args.base_ref)
        base_label = args.base_ref
    else:
        base_texts, base_label = None, "(none)"
    if not base_texts:
        print(
            "error: no trusted base history (--base or --base-ref); "
            "analysis is incomplete, not passed",
            file=sys.stderr,
        )
        return 2
    if not proposed_root.is_dir():
        print(
            f"error: proposed checkout {proposed_root} missing; "
            "analysis is incomplete, not passed",
            file=sys.stderr,
        )
        return 2
    report = analyze(base_texts, read_directory(proposed_root))
    report["base"] = base_label
    report["elapsed_seconds"] = round(time.monotonic() - started, 3)
    acknowledged = set(args.acknowledge)
    for item in report["findings"]:
        item["acknowledged"] = item["id"] in acknowledged
    summary = report["summary"]
    print(
        f"test weakening vs {base_label}: {summary['base_tests']} -> "
        f"{summary['proposed_tests']} tests "
        f"({summary['base_ignored']} -> {summary['proposed_ignored']} "
        f"ignored), {summary['added']} added, {summary['removed']} "
        f"removed, {summary['moved']} moved, {summary['renamed']} "
        f"renamed; analysis {report['elapsed_seconds']}s"
    )
    for severity in ("confirmed", "advisory", "info"):
        items = [f for f in report["findings"]
                 if f["severity"] == severity]
        if not items:
            continue
        print(f"\n{severity} ({len(items)}):")
        for item in items:
            suffix = " [acknowledged]" if item["acknowledged"] else ""
            print(f"  [{item['code']}] {item['identity']}{suffix}")
            print(f"    {item['message']}")
            if item["old"]:
                print(f"    old: {item['old']}")
            if item["new"]:
                print(f"    new: {item['new']}")
    if report["incomplete"]:
        print("\nincomplete analysis:", file=sys.stderr)
        for reason in report["incomplete"]:
            print(f"  {reason}", file=sys.stderr)
    if args.report:
        Path(args.report).write_text(json.dumps(report, indent=2) + "\n")
    if report["incomplete"]:
        print(
            "error: incomplete analysis; this is not a pass",
            file=sys.stderr,
        )
        return 2
    unhandled = [
        f for f in report["findings"]
        if f["severity"] == "confirmed" and not f["acknowledged"]
    ]
    if unhandled:
        print(
            f"error: {len(unhandled)} confirmed execution loss(es) "
            "need explicit handling (--acknowledge CODE:IDENTITY "
            "after review)",
            file=sys.stderr,
        )
        return 1
    if args.fail_on_advisory and any(
        f["severity"] == "advisory" for f in report["findings"]
    ):
        print("error: advisory findings present (--fail-on-advisory)",
              file=sys.stderr)
        return 1
    print("test weakening: no unhandled confirmed execution loss")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
