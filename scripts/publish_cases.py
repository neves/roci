"""Stage a candidate cohort locally. Run the Rust parity gate before committing."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def lines(entries):
    return "".join(f"{name}\t{json.dumps(value, separators=(',', ':'))}\n"
                   for name, value in sorted(entries.items()))


def main():
    results = json.loads((ROOT / "target/generated.json").read_text())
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
    data = ROOT / "data"
    (data / "generated.tsv").write_text(lines(operations), newline="\n")
    (ROOT / "tests/generated.tsv").write_text(lines(cases), newline="\n")
    (data / "gaps.tsv").write_text(lines(gaps), newline="\n")


if __name__ == "__main__":
    main()
