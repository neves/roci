"""Stage a candidate cohort locally. Run the Rust parity gate before committing.

The default ``main`` publishes the accepted cohort in place from
``target/generated.json``. ``split_results`` / ``publish`` are the same
validation and publication steps with explicit destinations, so
``scripts/candidate_generation.py`` can publish a not-yet-accepted
candidate cohort into a disposable staging directory instead of
overwriting the accepted corpus.
"""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def lines(entries):
    return "".join(f"{name}\t{json.dumps(value, separators=(',', ':'))}\n"
                   for name, value in sorted(entries.items()))


def split_results(results):
    """Validate generator results into (operations, cases, gaps).

    A string result is a recorded gap. Anything else must be an
    operation/case pair whose method, exit status and request path
    agree and which carries no local path, key material or tenancy
    identifier; a pair that fails is an error, never a partial
    publication.
    """
    operations, cases, gaps = {}, {}, {}
    for name, result in results.items():
        if isinstance(result, str):
            gaps[name] = result
            continue
        operation, case = result
        request = case["request"]
        method = request.get("method", "GET")
        if operation.get("lookup_rover_node") and request.get("pages"):
            method = request["pages"][-1].get("method", "GET")
        assert operation["method"] == method and case["exitCode"] == 0
        assert case["request"]["path"].startswith("/")
        assert not any(s in str(case) for s in ("/tmp/", "/home/", "PRIVATE KEY", "ocid1.tenancy"))
        operations[name], cases[name] = operation, case
    return operations, cases, gaps


def publish(results, operations_path, cases_path, gaps_path):
    """Write operation, case and gap TSVs to explicit destinations."""
    operations, cases, gaps = split_results(results)
    for path, entries in ((operations_path, operations),
                          (cases_path, cases), (gaps_path, gaps)):
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(lines(entries), newline="\n")
    return operations, cases, gaps


def main():
    results = json.loads((ROOT / "target/generated.json").read_text())
    publish(results, ROOT / "data/generated.tsv",
            ROOT / "tests/generated.tsv", ROOT / "data/gaps.tsv")


if __name__ == "__main__":
    main()
