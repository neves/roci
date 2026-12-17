#!/usr/bin/env python3
"""Run a test command and verify the required tests actually ran.

A green Cargo exit status alone does not prove a named check
executed: a mistyped exact filter matches zero tests, and an
ignored-only selection also succeeds. This wrapper preserves the
runner's exit status, then verifies from libtest's own outcome
lines that every `--expect` test reported `ok` (not ignored, not
absent), that `--expect-marker` evidence text was printed, and
that at least `--min-passed` tests passed. Verification failure
exits 1 with a distinct diagnostic even when Cargo succeeded.

Required named checks by platform (intentional ignores are listed
separately and are never required):

- Linux CI (`scripts/ci.sh`, strict mode ROCI_REQUIRE_TESTS=1):
  `signs_with_a_temporary_software_token` (tests/pkcs11.rs, needs a
  SoftHSM module; strict mode fails with setup guidance instead of
  skipping) plus the marker proving the token key signed a loopback
  request that verified; the iam_smoke suite; the full workspace
  suite under coverage, where strict mode keeps the token test
  mandatory there too.
- macOS/Windows platform smoke (`scripts/platform-smoke.sh`):
  `startup_smoke`, `download_replaces_existing_file_without_prompting`,
  `platform_permission_warnings`, and the `store::tests` session
  storage module (at least one test, names verified).
- Intentional ignores, never required: `startup_benchmark`
  (explicit release-startup measurement) and `replay_command`
  (needs ROCI_PARITY_COMMAND). Prerequisites such as SoftHSM are
  not ignores: in strict mode their absence is a failure.

Local runs without ROCI_REQUIRE_TESTS keep the optional behavior:
the token test reports "SoftHSM unavailable" and passes.
"""
import argparse
import re
import subprocess
import sys

OUTCOME = re.compile(r"^test (\S+) \.\.\. (ok|ignored|FAILED)\b", re.M)
RESULT = re.compile(r"^test result: ok\. (\d+) passed", re.M)


def verify(output, expect, markers, min_passed):
    """Return a list of verification failures for captured output."""
    outcomes = dict(OUTCOME.findall(output))
    errors = []
    for name in expect:
        outcome = outcomes.get(name)
        if outcome is None:
            # libtest prints module-qualified names; accept a unique
            # suffix match so callers can name the leaf test.
            matches = [key for key in outcomes if key.endswith("::" + name)]
            outcome = outcomes[matches[0]] if len(matches) == 1 else None
        if outcome is None:
            errors.append(
                f"required test {name} did not execute "
                "(zero matches or early success)"
            )
        elif outcome != "ok":
            errors.append(
                f"required test {name} reported {outcome}, not ok"
            )
    for marker in markers:
        if marker not in output:
            errors.append(f"required evidence marker not printed: {marker}")
    passed = sum(int(count) for count in RESULT.findall(output))
    if passed < min_passed:
        errors.append(
            f"only {passed} test(s) passed, fewer than the required "
            f"{min_passed}"
        )
    return errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--expect", action="append", default=[],
                        help="test name that must report ok (repeatable)")
    parser.add_argument("--expect-marker", action="append", default=[],
                        help="evidence text that must appear (repeatable)")
    parser.add_argument("--min-passed", type=int, default=1)
    parser.add_argument("command", nargs=argparse.REMAINDER,
                        help="-- followed by the test command")
    args = parser.parse_args(argv)
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("a test command is required after --")
    completed = subprocess.run(
        command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True
    )
    sys.stdout.write(completed.stdout)
    if completed.returncode != 0:
        # Preserve the original runner status; verification never
        # masks or replaces a real failure.
        return completed.returncode
    errors = verify(
        completed.stdout, args.expect, args.expect_marker, args.min_passed
    )
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        print(
            "required-test verification failed although the runner "
            "succeeded",
            file=sys.stderr,
        )
        return 1
    print(
        "required tests verified: "
        + (", ".join(args.expect) if args.expect else f">={args.min_passed} passed")
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
