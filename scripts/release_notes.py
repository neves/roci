#!/usr/bin/env python3
"""Generate a reviewable release-notes draft from an explicit revision range.

The draft is derived only from commit subjects in ``<from>..<to>``; it
never publishes anything, creates tags, or edits an existing changelog
section.  Each item keeps its short commit hash so a maintainer can
trace it back to the included change.  Ambiguous entries land in a
"Needs review" section instead of being guessed into a category, and
performance entries are phrased as work done, never as verified
improvement claims.

Manual edits survive regeneration: text between the manual-notes
markers in an existing draft is carried over verbatim.  Writing to a
file that already contains a changelog section for the same range
without those markers is refused, so a curated section is never
overwritten automatically.
"""

import argparse
import pathlib
import re
import subprocess
import sys

GENERATED_START = "<!-- roci:release-notes:generated:start -->"
GENERATED_END = "<!-- roci:release-notes:generated:end -->"
MANUAL_START = "<!-- roci:release-notes:manual:start -->"
MANUAL_END = "<!-- roci:release-notes:manual:end -->"

# Ordered: the first matching group wins.  Patterns are matched against
# the lower-cased subject; anything unmatched needs human review.
GROUPS = [
    ("Compatibility fixes", (
        "parity", "compatib", "reference", "oci cli", "known difference",
        "invalid-input", "invalid input", "fuzz",
    )),
    ("Performance", (
        "performance", "benchmark", "faster", "speed", "cache", "timing",
        "startup", "throughput", "memory", "binary size", "profile.fast",
        "compilation",
    )),
    ("Packaging and distribution", (
        "release", "package", "packaging", "install", "archive", "sbom",
        "provenance", "attestation", "homebrew", "scoop", "aur", "nix",
        "musl", "distribution", "checksum", "signing", "updater",
        "self-update",
    )),
    ("Known limitations", (
        "limitation", "known issue", "unsupported", "not supported",
        "workaround",
    )),
    ("User-visible changes", (
        "add ", "added", "implement", "introduce", "support", "enable",
        "new ", "fix", "correct", "improve", "expand", "generate",
        "doctor", "completion", "search", "update command",
    )),
]


class NotesError(Exception):
    pass


def git(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True, text=True)
    if result.returncode != 0:
        raise NotesError(
            f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def resolve_revision(repo, revision, label):
    try:
        return git(repo, "rev-parse", "--verify", f"{revision}^{{commit}}").strip()
    except NotesError:
        raise NotesError(f"{label} revision not found: {revision}")


def previous_tag(repo, candidate):
    """Latest tag reachable from candidate's parent, or None."""
    result = subprocess.run(
        ["git", "-C", str(repo), "describe", "--tags", "--abbrev=0",
         f"{candidate}^"],
        capture_output=True, text=True)
    if result.returncode != 0:
        return None
    return result.stdout.strip() or None


def collect_commits(repo, start, end):
    """Non-merge commits in start..end, oldest first, deduplicated.

    Merge commits are dropped (their branch commits are already in the
    range) and duplicate subjects -- cherry-picks, reverts reapplied,
    merge references repeated in squash messages -- collapse to the
    first occurrence, with the duplicate count recorded.
    """
    raw = git(repo, "log", "--reverse", "--no-merges",
              "--format=%H%x00%s%x00%b%x1e", f"{start}..{end}")
    commits = []
    seen = {}
    for record in raw.split("\x1e"):
        record = record.strip("\n")
        if not record.strip():
            continue
        sha, subject, body = record.split("\x00", 2)
        subject = subject.strip()
        key = subject.lower()
        if key in seen:
            seen[key]["duplicates"] += 1
            continue
        entry = {"sha": sha.strip(), "subject": subject,
                 "body": body.strip(), "duplicates": 0}
        seen[key] = entry
        commits.append(entry)
    return commits


def classify(subject):
    lowered = subject.lower()
    for group, keywords in GROUPS:
        if any(keyword in lowered for keyword in keywords):
            return group
    return "Needs review"


def render(start_label, end_label, start_sha, end_sha, commits,
           manual=""):
    lines = [
        f"## Release notes draft ({start_label}..{end_label})",
        "",
        f"Range: `{start_sha[:12]}`..`{end_sha[:12]}` "
        f"({len(commits)} change(s) after deduplication). "
        "Draft only: review, edit, and move into CHANGELOG.md manually.",
        "",
        GENERATED_START,
    ]
    if not commits:
        lines += ["", "No changes in this range.", ""]
    grouped = {group: [] for group, _ in GROUPS}
    grouped["Needs review"] = []
    for commit in commits:
        grouped[classify(commit["subject"])].append(commit)
    for group in [name for name, _ in GROUPS] + ["Needs review"]:
        entries = grouped[group]
        if not entries:
            continue
        lines += ["", f"### {group}", ""]
        for commit in entries:
            suffix = ""
            if commit["duplicates"]:
                suffix = f" (+{commit['duplicates']} duplicate reference(s) removed)"
            lines.append(
                f"- {commit['subject']} (`{commit['sha'][:9]}`){suffix}")
    lines += ["", GENERATED_END, "", "### Manual notes", "",
              MANUAL_START]
    if manual.strip():
        lines.append(manual.strip("\n"))
    lines += [MANUAL_END, ""]
    return "\n".join(lines)


def extract_manual(text):
    match = re.search(
        re.escape(MANUAL_START) + r"\n(.*?)(?:\n)?" + re.escape(MANUAL_END),
        text, re.DOTALL)
    return match.group(1) if match else None


def write_draft(path, draft, start_label, end_label):
    path = pathlib.Path(path)
    if path.exists():
        existing = path.read_text()
        manual = extract_manual(existing)
        if manual is None:
            raise NotesError(
                f"{path} already exists without release-notes markers; "
                "refusing to overwrite a possibly curated section. "
                "Choose another --output or add the markers.")
        draft = draft.replace(
            f"{MANUAL_START}\n{MANUAL_END}",
            f"{MANUAL_START}\n{manual}\n{MANUAL_END}" if manual.strip()
            else f"{MANUAL_START}\n{MANUAL_END}")
    path.write_text(draft)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default=".")
    parser.add_argument("--from", dest="start",
                        help="previous release revision/tag "
                             "(default: latest tag before --to)")
    parser.add_argument("--to", dest="end", default="HEAD",
                        help="candidate revision (default HEAD)")
    parser.add_argument("--output",
                        help="write the draft here instead of stdout; "
                             "manual notes in an existing draft are kept")
    args = parser.parse_args(argv)
    try:
        end_sha = resolve_revision(args.repo, args.end, "candidate")
        start_label = args.start
        if start_label is None:
            start_label = previous_tag(args.repo, end_sha)
            if start_label is None:
                raise NotesError(
                    "no previous release tag reachable before "
                    f"{args.end}; pass --from explicitly")
        start_sha = resolve_revision(args.repo, start_label, "previous")
        commits = collect_commits(args.repo, start_sha, end_sha)
        draft = render(start_label, args.end, start_sha, end_sha, commits)
        if args.output:
            write_draft(args.output, draft, start_label, args.end)
        else:
            sys.stdout.write(draft)
    except NotesError as error:
        print(f"release-notes: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
