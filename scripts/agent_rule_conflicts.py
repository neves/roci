#!/usr/bin/env python3
"""Report duplicated or conflicting rules in repository guidance.

Active guidance is the set ticket 82 defined, reused from
check_doc_references.active_docs: AGENTS.md, README.md, docs/*.md and
docs/agents/*.md. Only files inside the repository root are read --
never private/global agent instructions -- and nothing is rewritten.

Claims are indexed by source, heading and scope, then normalized:

- version declarations (OCI CLI / Python / SDK pins), compared with
  each other and, via check_doc_references diagnostics plus the SDK
  pin it does not cover, with reference-versions.json;
- commands (`mise run <task>`, `cargo <subcommand> ...`): an identical
  directive template naming different commands is a contradiction,
  unknown mise tasks come from the reference diagnostics;
- crate ownership (`crates/<dir>` owns X, X belongs/lives in
  `crates/<dir>`, architecture "X -> target" bullets), compared with
  each other and with the workspace members in Cargo.toml;
- free-form sentences: exact repeats are duplicates, near-identical
  wording is potentially overlapping guidance. Similarity is never
  treated as proof of contradiction.

Required findings (exit 1) are factual contradictions in the same
scope: disagreeing version pins, one subject owned by two crates,
ownership assigned to a crate that is not a workspace member, a
directive template naming two commands, and the reference
diagnostics from check_doc_references. Advisory findings (exit 0)
are exact duplicates, overlapping free-form guidance and scoped
exceptions that differ from the general rule. Matching facts stated
in different contexts are consistent, not duplicates, and produce no
finding.

Scope is read from the heading and the claim's own line/paragraph:
historical (under .scratch/, or marked historical/archived/
superseded), candidate (a proposed/candidate reference) and
platform-scoped (Linux-only, only on macOS, ...) claims are indexed
separately and never hard-fail against the general rule; reference
version-pin diagnostics on such lines are likewise suppressed, while
other reference diagnostics (broken links, unknown tasks) still
apply to active documents. Output is sorted throughout, so reordered
inputs produce a byte-identical report. See docs/verification.md
("Agent rule conflicts") for false positives and resolution policy.
"""
import argparse
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).parent))
import check_doc_references as references

HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
VERSIONS = (
    ("oci_cli", "OCI CLI", re.compile(r"\bOCI CLI (\d+\.\d+\.\d+)\b")),
    ("python", "Python", re.compile(r"\bPython (\d+\.\d+)\b")),
    ("sdk", "SDK", re.compile(r"\bSDK (\d+\.\d+\.\d+)\b")),
)
MISE = re.compile(r"\bmise run ([a-z][a-z0-9-]*)\b")
CARGO = re.compile(
    r"\bcargo (test|build|clippy|fmt|check|run|tree|fetch)\b"
    r"((?:\s+--?[a-z][a-z0-9-]*(?:[= ][^\s`'\"]+)?)*)"
)
OWNERSHIP = (
    re.compile(r"`crates/([a-z0-9-]+)`[^.]*?\bowns\s+([^.;]+)", re.I),
    re.compile(
        r"([^.;]+?)\s+(?:belongs (?:in|to)|lives in|is owned by)\s+"
        r"`crates/([a-z0-9-]+)`", re.I),
)
ARROW_TARGETS = {
    "oci core": "oci-core",
    "command data": "command-data",
    "cli engine": "cli-engine",
    "executable": "(root)",
}
HISTORICAL = re.compile(r"\b(historical|archived|superseded)\b", re.I)
CANDIDATE = re.compile(r"\b(candidate|proposed upgrade)\b", re.I)
PLATFORM = re.compile(
    r"\b(linux|macos|windows)(?:-only|\s+only)\b"
    r"|\bonly on (linux|macos|windows)\b", re.I)
EXCEPTION = re.compile(r"\bexception\s*:", re.I)
LINK = re.compile(r"\[([^\]]*)\]\([^)]*\)")


def scope_of(relative, heading, text):
    if relative.startswith(".scratch/") or HISTORICAL.search(
            f"{heading} {text}"):
        return "historical"
    if CANDIDATE.search(text):
        return "candidate"
    match = PLATFORM.search(f"{heading} {text}")
    if match:
        return f"platform:{(match.group(1) or match.group(2)).lower()}"
    if EXCEPTION.search(text):
        return "exception"
    return "general"


def normalize(text):
    text = LINK.sub(r"\1", text).replace("`", " ").replace("*", " ")
    text = re.sub(r"[^a-z0-9 ]+", " ", text.lower())
    return " ".join(text.split())


def subject_of(text):
    text = normalize(text)
    text = re.sub(r"^(the|a|an)\s+", "", text)
    return text


def paragraphs(lines):
    """Yield (start_line, heading, joined_text) for prose blocks.

    Fenced code is yielded line by line with a leading fence marker so
    commands are indexed but sentences are not. Headings update the
    current heading and are not yielded.
    """
    heading = ""
    block, start = [], None
    in_fence = False

    def flush():
        nonlocal block, start
        if block:
            yield start, heading, " ".join(block)
        block, start = [], None

    for number, line in enumerate(lines, start=1):
        if line.lstrip().startswith("```"):
            yield from flush()
            in_fence = not in_fence
            continue
        if in_fence:
            yield number, heading, f"\x00{line.strip()}"
            continue
        match = HEADING.match(line)
        if match:
            yield from flush()
            heading = match.group(2)
            continue
        if not line.strip() or line.lstrip().startswith("|"):
            yield from flush()
            continue
        if re.match(r"\s*(?:[-*]|\d+\.)\s", line):
            yield from flush()
            start, block = number, [line.strip()]
            continue
        if block and re.match(r"^\s*(?:[-*]|\d+\.)\s", block[0]) \
                and not line.startswith((" ", "\t")):
            yield from flush()
        if start is None:
            start = number
        block.append(line.strip())
    yield from flush()


def claim(kind, key, value, relative, line, heading, scope, text):
    return {
        "kind": kind, "key": key, "value": value, "source": relative,
        "line": line, "heading": heading, "scope": scope,
        "text": text.strip()[:200],
    }


def context_for(text, start):
    """The sentence/clause containing offset start (scope is local)."""
    left = max(text.rfind(". ", 0, start), text.rfind("; ", 0, start))
    right = len(text)
    for marker in (". ", "; "):
        found = text.find(marker, start)
        if found != -1:
            right = min(right, found)
    return text[left + 1:right]


def index_file(path, root):
    relative = path.relative_to(root).as_posix()
    lines = path.read_text(errors="replace").splitlines()
    claims, sentences = [], []
    for line, heading, text in paragraphs(lines):
        fenced = text.startswith("\x00")
        text = text.lstrip("\x00")
        scope = scope_of(relative, heading, text)
        for key, _label, pattern in VERSIONS:
            for match in pattern.finditer(text):
                claims.append(claim(
                    "version", key, match.group(1), relative, line,
                    heading,
                    scope_of(relative, heading,
                             context_for(text, match.start())), text))
        for match in MISE.finditer(text):
            task = match.group(1)
            claims.append(claim(
                "command", f"mise:{task}", f"mise run {task}",
                relative, line, heading,
                scope_of(relative, heading,
                         context_for(text, match.start())), text))
        for match in CARGO.finditer(text):
            sub, flags = match.group(1), match.group(2)
            value = "cargo " + sub + (" " + " ".join(flags.split())
                                      if flags.strip() else "")
            claims.append(claim(
                "command", f"cargo:{sub}", value, relative, line,
                heading,
                scope_of(relative, heading,
                         context_for(text, match.start())), text))
        if fenced:
            continue
        for pattern in OWNERSHIP:
            for match in pattern.finditer(text):
                first, second = match.groups()
                crate, subject = (first, second) if pattern is \
                    OWNERSHIP[0] else (second, first)
                subject = subject_of(re.sub(
                    r"^\s*(?:[-*]|\d+\.)\s*", "",
                    subject.split(",")[0]))
                # A subject is a noun phrase, not a whole clause chain.
                if 1 <= len(subject.split()) <= 8:
                    claims.append(claim(
                        "ownership", subject, crate, relative, line,
                        heading,
                        scope_of(relative, heading,
                                 context_for(text, match.start())),
                        text))
        arrow = re.match(r"\s*-\s+(.+?)\s+→\s+([^.]+)\.?\s*$", text)
        if arrow:
            target = normalize(arrow.group(2))
            for name, crate in ARROW_TARGETS.items():
                if target.startswith(name):
                    claims.append(claim(
                        "ownership", subject_of(arrow.group(1)), crate,
                        relative, line, heading, scope, text))
        for sentence in re.split(r"(?<=[.!?])\s+", text):
            sentence = re.sub(r"^\s*(?:[-*]|\d+\.)\s*", "", sentence)
            normalized = normalize(sentence)
            if len(normalized.split()) >= 8:
                sentences.append({
                    "normalized": normalized, "source": relative,
                    "line": line, "heading": heading,
                    "scope": scope_of(relative, heading, sentence),
                    "text": sentence.strip()[:200],
                })
    return claims, sentences


def where(item):
    heading = f" [{item['heading']}]" if item.get("heading") else ""
    return f"{item['source']}:{item['line']}{heading} ({item['scope']})"


def finding(severity, kind, message, sources):
    return {"severity": severity, "kind": kind, "message": message,
            "sources": sources}


def workspace_crates(root):
    manifest = root / "Cargo.toml"
    if not manifest.exists():
        return None
    match = re.search(r"members\s*=\s*\[([^\]]*)\]",
                      manifest.read_text(errors="replace"))
    if not match:
        return None
    crates = set()
    for member in re.findall(r'"([^"]+)"', match.group(1)):
        crates.add("(root)" if member == "." else Path(member).name)
    return crates


def structured_findings(claims, root):
    findings = []
    live = [c for c in claims if c["scope"] not in ("historical",
                                                    "candidate")]
    for kind in ("version", "ownership"):
        groups = defaultdict(list)
        for item in live:
            if item["kind"] == kind:
                groups[item["key"]].append(item)
        for key in sorted(groups):
            items = sorted(groups[key],
                           key=lambda c: (c["source"], c["line"],
                                          c["value"]))
            general = [c for c in items if c["scope"] == "general"]
            by_scope = defaultdict(list)
            for item in items:
                by_scope[item["scope"]].append(item)
            for scope in sorted(by_scope):
                values = {}
                for item in by_scope[scope]:
                    values.setdefault(item["value"], item)
                if len(values) > 1:
                    cited = [values[v] for v in sorted(values)]
                    findings.append(finding(
                        "required", f"{kind}-conflict",
                        f"{kind} {key!r} is declared as "
                        + " and ".join(sorted(values))
                        + f" in scope {scope}; both declarations "
                        "cannot hold -- keep one and update the other",
                        [where(c) for c in cited]))
            general_values = {c["value"] for c in general}
            for item in items:
                if item["scope"] != "general" and general_values and \
                        item["value"] not in general_values:
                    findings.append(finding(
                        "advisory", "scoped-exception",
                        f"{kind} {key!r} is {item['value']} under "
                        f"scope {item['scope']} but "
                        f"{sorted(general_values)[0]} in general; "
                        "treated as a scoped exception, not a "
                        "contradiction -- confirm the scope is "
                        "intended",
                        [where(general[0]), where(item)]))
    crates = workspace_crates(root)
    if crates is not None:
        seen = set()
        for item in sorted((c for c in live if c["kind"] == "ownership"),
                           key=lambda c: (c["source"], c["line"])):
            marker = (item["source"], item["line"], item["value"])
            if item["value"] not in crates and marker not in seen:
                seen.add(marker)
                findings.append(finding(
                    "required", "stale-ownership",
                    f"{item['key']!r} is assigned to "
                    f"crates/{item['value']}, which is not a "
                    "workspace member in Cargo.toml; the ownership "
                    "claim is stale",
                    [where(item), "Cargo.toml (workspace members)"]))
    pins = {}
    pin_file = root / "reference-versions.json"
    if pin_file.exists():
        pins = json.loads(pin_file.read_text())
    if pins.get("sdk"):
        for item in live:
            if item["kind"] == "version" and item["key"] == "sdk" \
                    and item["scope"] == "general" \
                    and item["value"] != pins["sdk"]:
                findings.append(finding(
                    "required", "version-pin",
                    f"SDK {item['value']} disagrees with "
                    f"reference-versions.json (SDK {pins['sdk']})",
                    [where(item), "reference-versions.json"]))
    return findings


def sentence_findings(sentences, claims):
    findings = []
    live = [s for s in sentences if s["scope"] == "general"]
    groups = defaultdict(list)
    for item in live:
        groups[item["normalized"]].append(item)
    for normalized in sorted(groups):
        items = sorted(groups[normalized],
                       key=lambda s: (s["source"], s["line"]))
        locations = {(s["source"], s["line"]) for s in items}
        if len(locations) > 1:
            findings.append(finding(
                "advisory", "exact-duplicate",
                f"rule repeated verbatim at {len(locations)} "
                f"locations: {items[0]['text']!r}; keep one "
                "statement and link to it",
                [where(s) for s in items[:2]]))
    # Identical directive template, different command: contradiction.
    templates = defaultdict(dict)
    command_at = defaultdict(set)
    for item in claims:
        if item["kind"] == "command" and item["scope"] == "general":
            command_at[(item["source"], item["line"])].add(item["value"])
    for item in live:
        commands = command_at.get((item["source"], item["line"]), set())
        for command in commands:
            template = item["normalized"].replace(
                normalize(command), "<command>")
            if "<command>" in template and \
                    len(template.split()) >= 5:
                templates[template].setdefault(command, item)
    conflicted = set()
    for template in sorted(templates):
        by_command = templates[template]
        if len(by_command) > 1:
            cited = [by_command[c] for c in sorted(by_command)]
            conflicted.update(id(s) for s in cited)
            findings.append(finding(
                "required", "command-conflict",
                "the same directive names different commands ("
                + ", ".join(sorted(by_command))
                + f"): {template!r}; required checks disagree",
                [where(s) for s in cited]))
    # Near-identical free-form guidance: advisory overlap only.
    unique = []
    seen = set()
    for item in sorted(live, key=lambda s: (s["source"], s["line"],
                                            s["normalized"])):
        if item["normalized"] not in seen and \
                len(item["normalized"].split()) >= 10:
            seen.add(item["normalized"])
            unique.append((item, set(item["normalized"].split())))
    for i, (left, left_tokens) in enumerate(unique):
        for right, right_tokens in unique[i + 1:]:
            if left["source"] == right["source"] and \
                    left["heading"] == right["heading"]:
                continue
            smaller, larger = sorted((len(left_tokens),
                                      len(right_tokens)))
            if smaller / larger < 0.85:
                continue
            overlap = len(left_tokens & right_tokens) / \
                len(left_tokens | right_tokens)
            if overlap >= 0.85:
                findings.append(finding(
                    "advisory", "overlapping-guidance",
                    f"near-identical guidance ({overlap:.0%} token "
                    "overlap) may drift apart; similarity alone is "
                    "not a contradiction -- review whether one "
                    "statement should link to the other",
                    [where(left), where(right)]))
    return findings


def reference_findings(root, files, claims):
    """Integrate ticket-82 diagnostics as required findings.

    Historical documents are excluded and version-pin diagnostics on
    historical/candidate/platform-scoped lines are suppressed: those
    scopes are handled separately above.
    """
    if not (root / "mise.toml").exists():
        return [], "skipped (no mise.toml)"
    active = [f for f in files
              if not f.relative_to(root).as_posix().startswith(
                  ".scratch/")]
    scoped_lines = {(c["source"], c["line"]) for c in claims
                    if c["kind"] == "version"
                    and c["scope"] != "general"}
    findings = []
    for diagnostic in references.check(root, active):
        match = re.match(r"(.+):(\d+): ([a-z-]+): (.*)", diagnostic)
        if not match:
            continue
        source, line, kind, message = match.groups()
        if kind == "version-pin" and (source, int(line)) in scoped_lines:
            continue
        findings.append(finding(
            "required", f"reference-{kind}", message,
            [f"{source}:{line}"]))
    return findings, f"{len(active)} active documents"


def report(root, files=None):
    root = root.resolve()
    if files is None:
        files = references.active_docs(root)
    resolved = []
    for path in files:
        path = Path(path).resolve()
        if not path.is_relative_to(root):
            raise ValueError(
                f"{path} is outside the repository root; only "
                "repository-controlled guidance is inspected")
        resolved.append(path)
    files = sorted(set(resolved),
                   key=lambda p: p.relative_to(root).as_posix())
    claims, sentences = [], []
    for path in files:
        file_claims, file_sentences = index_file(path, root)
        claims += file_claims
        sentences += file_sentences
    claims.sort(key=lambda c: (c["source"], c["line"], c["kind"],
                               c["key"], c["value"]))
    findings = structured_findings(claims, root)
    findings += sentence_findings(sentences, claims)
    integrated, reference_note = reference_findings(root, files, claims)
    findings += integrated
    # Deduplicate identical findings, then sort deterministically.
    unique = {json.dumps(f, sort_keys=True): f for f in findings}
    findings = sorted(
        unique.values(),
        key=lambda f: (0 if f["severity"] == "required" else 1,
                       f["kind"], f["sources"], f["message"]))
    summary = {
        "documents": len(files),
        "claims": dict(sorted(Counter(c["kind"] for c in claims)
                              .items())),
        "scopes": dict(sorted(Counter(c["scope"] for c in claims)
                              .items())),
        "reference_diagnostics": reference_note,
        "required": sum(1 for f in findings
                        if f["severity"] == "required"),
        "advisory": sum(1 for f in findings
                        if f["severity"] == "advisory"),
    }
    return {"summary": summary, "claims": claims, "findings": findings}


def render(result, show_index=False):
    summary = result["summary"]
    lines = [
        "agent rule conflicts: "
        f"{summary['documents']} documents, "
        f"claims {summary['claims']}, scopes {summary['scopes']}, "
        f"reference diagnostics over "
        f"{summary['reference_diagnostics']}",
    ]
    if show_index:
        for item in result["claims"]:
            lines.append(
                f"claim {item['kind']} {item['key']} = "
                f"{item['value']} at {where(item)}")
    for item in result["findings"]:
        lines.append(
            f"{item['severity']}: {item['kind']}: {item['message']}")
        for source in item["sources"]:
            lines.append(f"  at {source}")
    lines.append(
        f"{summary['required']} required, {summary['advisory']} "
        "advisory finding(s); advisory findings do not fail the check")
    return "\n".join(lines) + "\n"


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__.splitlines()[0])
    parser.add_argument("--root", default=str(ROOT),
                        help="repository root (default: this repo)")
    parser.add_argument("--json", action="store_true",
                        help="emit the full report as JSON")
    parser.add_argument("--index", action="store_true",
                        help="also list every indexed claim")
    parser.add_argument("files", nargs="*",
                        help="documents instead of the active set")
    args = parser.parse_args(argv)
    try:
        result = report(Path(args.root),
                        [Path(name) for name in args.files] or None)
    except (ValueError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if args.json:
        print(json.dumps(result, indent=2, sort_keys=True))
    else:
        print(render(result, args.index), end="")
    return 1 if result["summary"]["required"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
