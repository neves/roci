#!/usr/bin/env python3
"""Repeatable CI timing baseline from sanitized GitHub Actions run data.

Collect:  ci_timing.py collect <run-id>... -o data.json   (uses gh api)
Analyze:  ci_timing.py analyze data.json [--markdown]

Only timing/identity fields are kept: run id, attempt, head SHA,
conclusion, timestamps, job/step names and timestamps, runner labels.
No logs, credentials, or environment values are stored.
"""
import argparse
import json
import statistics
import subprocess
import sys
from datetime import datetime, timezone


def parse_ts(value):
    if not value:
        return None
    return datetime.fromisoformat(value.replace("Z", "+00:00")).astimezone(timezone.utc)


def seconds(start, end):
    if start is None or end is None:
        return None
    return (end - start).total_seconds()


def sanitize(run, jobs):
    return {
        "run_id": run["id"],
        "attempt": run.get("run_attempt", 1),
        "head_sha": run["head_sha"],
        "conclusion": run.get("conclusion"),
        "created_at": run["created_at"],
        "jobs": [
            {
                "name": job["name"],
                "conclusion": job.get("conclusion"),
                "started_at": job.get("started_at"),
                "completed_at": job.get("completed_at"),
                "labels": job.get("labels", []),
                "steps": [
                    {
                        "name": step["name"],
                        "conclusion": step.get("conclusion"),
                        "started_at": step.get("started_at"),
                        "completed_at": step.get("completed_at"),
                    }
                    for step in job.get("steps", [])
                ],
            }
            for job in jobs
        ],
    }


def collect(run_ids):
    records = []
    for run_id in run_ids:
        run = json.loads(subprocess.check_output(
            ["gh", "api", f"repos/neves/roci/actions/runs/{run_id}"]))
        jobs = json.loads(subprocess.check_output(
            ["gh", "api", f"repos/neves/roci/actions/runs/{run_id}/jobs?per_page=100"]))
        records.append(sanitize(run, jobs["jobs"]))
    return records


def run_metrics(record):
    created = parse_ts(record["created_at"])
    jobs = []
    for job in record["jobs"]:
        start, end = parse_ts(job["started_at"]), parse_ts(job["completed_at"])
        jobs.append({
            "name": job["name"],
            "conclusion": job["conclusion"],
            "queue_delay_s": seconds(created, start),
            "duration_s": seconds(start, end),
            "has_rust_cache": any("rust-cache" in s["name"] for s in job["steps"]),
            "steps": {
                s["name"]: seconds(parse_ts(s["started_at"]), parse_ts(s["completed_at"]))
                for s in job["steps"]
            },
        })
    starts = [parse_ts(j["started_at"]) for j in record["jobs"] if j["started_at"]]
    ends = [parse_ts(j["completed_at"]) for j in record["jobs"] if j["completed_at"]]
    critical = max(jobs, key=lambda j: j["duration_s"] or 0) if jobs else None
    return {
        "run_id": record["run_id"],
        "attempt": record["attempt"],
        "head_sha": record["head_sha"][:7],
        "conclusion": record["conclusion"],
        "queue_delay_s": seconds(created, min(starts)) if starts else None,
        "wall_s": seconds(created, max(ends)) if ends else None,
        "execution_wall_s": seconds(min(starts), max(ends)) if starts and ends else None,
        "runner_minutes": round(sum(j["duration_s"] or 0 for j in jobs) / 60, 2),
        "critical_job": critical["name"] if critical else None,
        "cache_era": any(j["has_rust_cache"] for j in jobs),
        "jobs": jobs,
    }


def eligible(record):
    """Successful first attempts with complete job/step data only."""
    if record["conclusion"] != "success" or record["attempt"] != 1:
        return False
    return all(
        job["conclusion"] == "success" and job["steps"]
        and all(s["started_at"] and s["completed_at"] for s in job["steps"])
        for job in record["jobs"]
    )


def summarize(records):
    metrics = [run_metrics(r) for r in records]
    included = [m for r, m in zip(records, metrics) if eligible(r)]
    excluded = [
        {"run_id": m["run_id"], "attempt": m["attempt"], "conclusion": m["conclusion"]}
        for r, m in zip(records, metrics) if not eligible(r)
    ]
    groups = {}
    for era in (False, True):
        group = [m for m in included if m["cache_era"] == era]
        if not group:
            continue
        step_medians = {}
        for m in group:
            for job in m["jobs"]:
                for step, dur in job["steps"].items():
                    step_medians.setdefault(f"{job['name']} :: {step}", []).append(dur)
        groups["rust-cache" if era else "pre-cache"] = {
            "runs": len(group),
            "wall_s": spread([m["wall_s"] for m in group]),
            "queue_delay_s": spread([m["queue_delay_s"] for m in group]),
            "runner_minutes": spread([m["runner_minutes"] for m in group]),
            "job_duration_s": {
                name: spread([j["duration_s"] for m in group for j in m["jobs"]
                              if j["name"] == name])
                for name in sorted({j["name"] for m in group for j in m["jobs"]})
            },
            "step_median_s": {k: round(statistics.median(v), 1)
                              for k, v in sorted(step_medians.items())},
        }
    return {"runs": metrics, "excluded": excluded, "groups": groups}


def spread(values):
    values = sorted(v for v in values if v is not None)
    if not values:
        return None
    return {"n": len(values), "median": round(statistics.median(values), 1),
            "min": round(values[0], 1), "max": round(values[-1], 1)}


def markdown(summary):
    lines = ["| Run | SHA | Attempt | Conclusion | Queue s | Wall s | Runner min | Critical job |",
             "|---|---|---:|---|---:|---:|---:|---|"]
    for m in summary["runs"]:
        lines.append(
            f"| {m['run_id']} | {m['head_sha']} | {m['attempt']} | {m['conclusion']} "
            f"| {m['queue_delay_s']} | {m['wall_s']} | {m['runner_minutes']} | {m['critical_job']} |")
    for name, group in summary["groups"].items():
        lines += ["", f"### {name} (n={group['runs']})",
                  f"- wall s: {group['wall_s']}",
                  f"- queue delay s: {group['queue_delay_s']}",
                  f"- runner minutes: {group['runner_minutes']}"]
        for job, dur in group["job_duration_s"].items():
            lines.append(f"- job {job}: {dur}")
    lines += ["", f"Excluded from medians: {summary['excluded']}"]
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    collect_p = sub.add_parser("collect")
    collect_p.add_argument("run_ids", nargs="+", type=int)
    collect_p.add_argument("-o", "--output", required=True)
    analyze_p = sub.add_parser("analyze")
    analyze_p.add_argument("input")
    analyze_p.add_argument("--markdown", action="store_true")
    args = parser.parse_args(argv)
    if args.command == "collect":
        records = collect(args.run_ids)
        with open(args.output, "w") as handle:
            json.dump(records, handle, indent=1, sort_keys=True)
            handle.write("\n")
        print(f"wrote {len(records)} runs to {args.output}")
    else:
        with open(args.input) as handle:
            summary = summarize(json.load(handle))
        print(markdown(summary) if args.markdown else json.dumps(summary, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
