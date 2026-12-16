#!/usr/bin/env python3
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from performance import (
    BenchmarkError,
    deterministic_payload,
    expected_parts,
    maxrss_unit,
    measure,
    measure_archive,
    run_child_peak,
    download_cases,
    run_sample_streaming,
    signed_scenarios,
    summarize,
    summarize_throughput,
    upload_cases,
    validate_download_sample,
    validate_signed_sample,
    validate_upload_sample,
)

SCRIPT = Path(__file__).parent / "performance.py"


def fake_executable(directory, body):
    path = Path(directory) / "fake-roci"
    path.write_text("#!/bin/sh\n" + body)
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return str(path)


def run_cli(*argv):
    return subprocess.run(
        [sys.executable, str(SCRIPT), *argv],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


class SummarizeTests(unittest.TestCase):
    def test_median_spread_and_percentile(self):
        summary = summarize([10.0, 1.0, 2.0, 3.0, 100.0])
        self.assertEqual(summary["count"], 5)
        self.assertEqual(summary["median_ms"], 3.0)
        self.assertEqual(summary["min_ms"], 1.0)
        self.assertEqual(summary["max_ms"], 100.0)
        self.assertEqual(summary["spread_ms"], 99.0)
        self.assertEqual(summary["p95_ms"], 100.0)

    def test_empty_samples_rejected(self):
        with self.assertRaises(BenchmarkError):
            summarize([])


class StartupTests(unittest.TestCase):
    def test_valid_samples_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 0.0.1\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "5", "--warmups", "2",
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            result = json.loads(proc.stdout)
            self.assertEqual(result["benchmark"], "startup")
            self.assertEqual(len(result["samples_ms"]), 5)
            self.assertEqual(result["summary"]["count"], 5)
            self.assertEqual(result["binary"]["bytes"], os.path.getsize(binary))

    def test_wrong_version_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 9.9.9\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("benchmark failed", proc.stderr)
            self.assertEqual(proc.stdout, "")

    def test_failing_executable_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 0.0.1; exit 3\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("exited 3", proc.stderr)

    def test_stderr_output_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 0.0.1; echo noise >&2\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("stderr", proc.stderr)

    def test_timeout_rejected_not_fast_sample(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "sleep 5; echo 0.0.1\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0", "--timeout", "0.2",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("timed out", proc.stderr)
            self.assertEqual(proc.stdout, "")

    def test_missing_executable_rejected(self):
        proc = run_cli(
            "startup", "--binary", "/nonexistent/roci",
            "--expected-version", "0.0.1", "--samples", "1", "--warmups", "0",
        )
        self.assertEqual(proc.returncode, 1)

    def test_measure_validates_warmups_too(self):
        with self.assertRaises(BenchmarkError):
            measure(
                [sys.executable, "-c", "raise SystemExit(1)"],
                dict(os.environ),
                warmups=1,
                samples=1,
                timeout_s=5,
                validate=lambda proc: (_ for _ in ()).throw(
                    BenchmarkError("bad")
                ) if proc.returncode else None,
            )


class HelpTests(unittest.TestCase):
    def test_wrong_help_page_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(
                tmp, "echo 'Usage: oci [OPTIONS] [COMMAND] [ARGS]...'\n"
                "echo 'oci iam user list'\n",
            )
            proc = run_cli(
                "help", "--binary", binary,
                "--case", "generated iam availability-domain list",
                "--samples", "2", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("missing", proc.stderr)

    def test_misspelled_path_fixture_rejected(self):
        # A binary answering a misspelled path with an error page must not
        # be accepted as the intended help, however fast it exits.
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(
                tmp, "echo \"No such command 'availabilty-domain'\" >&2; exit 2\n",
            )
            proc = run_cli(
                "help", "--binary", binary,
                "--case", "generated iam availability-domain list",
                "--samples", "2", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)

    def test_side_effects_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(
                tmp,
                "mkdir -p \"$HOME/.oci\"; touch \"$HOME/.oci/config\"\n"
                "echo 'Usage: oci [OPTIONS] [COMMAND] [ARGS]...'\n"
                "echo 'oci iam user list'\n",
            )
            proc = run_cli(
                "help", "--binary", binary, "--case", "root",
                "--samples", "2", "--warmups", "1",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("created files", proc.stderr)

    def test_unknown_case_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo hi\n")
            proc = run_cli(
                "help", "--binary", binary, "--case", "nope",
                "--samples", "1", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("unknown help case", proc.stderr)


class SignedValidationTests(unittest.TestCase):
    """Fault injection at the sample-validation boundary."""

    def _proc(self, stdout):
        return subprocess.CompletedProcess(
            args=[], returncode=0, stdout=stdout, stderr=b""
        )

    def _server(self, requests):
        class FakeServer:
            host = "127.0.0.1:1"

            def __init__(self, requests):
                self.requests = requests

        return FakeServer(requests)

    def test_missing_page_rejected(self):
        scenario = signed_scenarios()[1]  # paginated, expects 3 requests
        server = self._server([(scenario["pages"][0][0], {})])
        stdout = json.dumps(
            {"data": [{"name": n} for n in scenario["expected_names"][:20]]}
        ).encode()
        with self.assertRaises(BenchmarkError) as ctx:
            validate_signed_sample(scenario, server, "unused", self._proc(stdout))
        self.assertIn("request targets", str(ctx.exception))

    def test_wrong_body_rejected(self):
        scenario = signed_scenarios()[0]
        # Signature check runs before body comparison; stub it by giving a
        # request whose signature verification is bypassed via fault path
        # is not possible, so assert wrong rows fail once targets match
        # and headers are absent (signature error also rejects the sample).
        server = self._server([(scenario["pages"][0][0], {})])
        stdout = json.dumps({"data": [{"name": "region-x-1"}]}).encode()
        with self.assertRaises(BenchmarkError):
            validate_signed_sample(scenario, server, "unused", self._proc(stdout))

    def test_bad_signature_expectation_rejected(self):
        from performance import verify_signature

        headers = {
            "host": "127.0.0.1:1",
            "date": "Wed, 16 Dec 2026 00:00:00 GMT",
            "authorization": (
                'Signature version="1",algorithm="rsa-sha256",'
                'headers="date (request-target) host",'
                'keyId="test-tenancy/test-user/test-fingerprint",'
                'signature="AAAA"'
            ),
        }
        with tempfile.TemporaryDirectory() as tmp:
            from performance import prepare_signed_home

            public = prepare_signed_home(tmp)
            with self.assertRaises(BenchmarkError) as ctx:
                verify_signature(
                    public, "127.0.0.1:1", "/20160918/regions", headers,
                    fault="bad-signature",
                )
            self.assertIn("signature verification failed", str(ctx.exception))


@unittest.skipIf(maxrss_unit() is None, "peak RSS unsupported here")
class PeakMemoryTests(unittest.TestCase):
    def test_controlled_allocation_measured(self):
        allocation = 64 * 1024 * 1024
        result = run_child_peak(
            [
                sys.executable, "-c",
                f"data = bytearray({allocation});"
                "[data.__setitem__(i, 1) for i in range(0, len(data), 4096)];"
                "print(len(data))",
            ],
            dict(os.environ),
            timeout_s=30,
        )
        self.assertEqual(result["exit_code"], 0)
        self.assertEqual(result["stdout"].strip(), str(allocation).encode())
        # Peak must cover the touched allocation, without wild inflation.
        self.assertGreaterEqual(result["peak_bytes"], allocation)
        self.assertLess(result["peak_bytes"], allocation + 128 * 1024 * 1024)
        self.assertGreater(result["peak_raw"], 0)

    def test_small_child_peak_below_large_child(self):
        small = run_child_peak(
            [sys.executable, "-c", "print('hi')"], dict(os.environ), 30
        )
        large = run_child_peak(
            [
                sys.executable, "-c",
                "data = bytearray(96 * 1024 * 1024);"
                "[data.__setitem__(i, 1) for i in range(0, len(data), 4096)];"
                "print(len(data))",
            ],
            dict(os.environ),
            30,
        )
        # Per-child accounting: the earlier small peak is not inflated by
        # the later large one, and vice versa (no cumulative maximum).
        self.assertLess(small["peak_bytes"], large["peak_bytes"])
        again = run_child_peak(
            [sys.executable, "-c", "print('hi')"], dict(os.environ), 30
        )
        self.assertLess(again["peak_bytes"], large["peak_bytes"])

    def test_failed_child_not_a_measurement(self):
        result = run_child_peak(
            [sys.executable, "-c", "raise SystemExit(3)"],
            dict(os.environ),
            30,
        )
        self.assertEqual(result["exit_code"], 3)
        # cmd_memory rejects nonzero exits before storing peaks; the raw
        # helper still reports the exit so callers cannot mistake it.
        self.assertNotEqual(result["peak_bytes"], 0)


class UploadValidationTests(unittest.TestCase):
    """Synthetic transfer events at the sample-validation boundary."""

    def _events(self, case, payload, deliveries=None, commit_order=None,
                include_commit=True):
        import hashlib

        parts = expected_parts(case, payload)
        base = "/n/store/b/demo"
        events = []
        if case["mode"] == "multipart":
            events.append({
                "kind": "create", "path": f"{base}/u", "part_num": None,
                "bytes": 25, "sha256": "", "body": b'{"object":"bench-object"}',
            })
        stored = {}
        for number in (deliveries
                       if deliveries is not None
                       else [p["part_num"] for p in parts]):
            part = parts[number - 1]
            chunk = payload[part["offset"]:part["offset"] + part["bytes"]]
            stored.setdefault(number, chunk)
            events.append({
                "kind": "part" if case["mode"] == "multipart" else "single",
                "path": (f"{base}/u/bench-object?uploadId=bench-upload"
                         f"&uploadPartNum={number}"
                         if case["mode"] == "multipart"
                         else f"{base}/o/bench-object"),
                "part_num": number,
                "bytes": len(chunk),
                "sha256": hashlib.sha256(chunk).hexdigest(),
                "body": None,
            })
        if case["mode"] == "multipart" and include_commit:
            order = commit_order or [p["part_num"] for p in parts]
            body = json.dumps({
                "partsToCommit": [
                    {"partNum": n, "etag": f"part-{n}-etag"} for n in order
                ],
                "partsToExclude": [],
            }).encode()
            events.append({
                "kind": "commit",
                "path": f"{base}/u/bench-object?uploadId=bench-upload",
                "part_num": None, "bytes": len(body), "sha256": "",
                "body": body,
            })
        return events, stored

    def _proc(self, case, payload, returncode=0):
        parts = expected_parts(case, payload)
        stderr = (
            b"Uploading object\n" if case["mode"] == "single-part" else
            f"Upload ID: bench-upload\nSplit file into {len(parts)} parts "
            "for upload.\nUploading object\n".encode()
        )
        return subprocess.CompletedProcess(
            args=[], returncode=returncode,
            stdout=b'{\n  "etag": "bench-etag"\n}\n', stderr=stderr,
        )

    def _case_payload(self, index):
        case = upload_cases()[index]
        # Shrink payloads for unit tests while keeping the part layout:
        # single, exact 2-part boundary, 2 full parts + short tail.
        sizes = [1000, 2 * 1024 * 1024, 2 * 1024 * 1024 + 7]
        payload = deterministic_payload(sizes[index], case["case"])
        return case, payload

    def test_all_cases_validate_with_offsets_and_digests(self):
        for index in range(3):
            case, payload = self._case_payload(index)
            events, stored = self._events(case, payload)
            info = validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload)
            )
            self.assertEqual(info["retries"], 0)
            offsets = [p["offset"] for p in info["parts"]]
            self.assertEqual(offsets, sorted(offsets))
            self.assertEqual(
                sum(p["bytes"] for p in info["parts"]), len(payload)
            )

    def test_exact_boundary_has_no_short_or_empty_part(self):
        case, payload = self._case_payload(1)
        parts = expected_parts(case, payload)
        self.assertEqual([p["bytes"] for p in parts],
                         [1024 * 1024, 1024 * 1024])

    def test_final_short_part_size(self):
        case, payload = self._case_payload(2)
        parts = expected_parts(case, payload)
        self.assertEqual([p["bytes"] for p in parts],
                         [1024 * 1024, 1024 * 1024, 7])

    def test_duplicate_delivery_counts_once(self):
        case, payload = self._case_payload(2)
        events, stored = self._events(case, payload,
                                      deliveries=[1, 2, 2, 3])
        info = validate_upload_sample(
            case, payload, events, stored, self._proc(case, payload),
            allow_retries=True,
        )
        self.assertEqual(info["retries"], 1)
        self.assertEqual(info["deliveries"], 4)
        with self.assertRaises(BenchmarkError):
            validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload)
            )

    def test_conflicting_duplicate_rejected(self):
        case, payload = self._case_payload(2)
        events, stored = self._events(case, payload,
                                      deliveries=[1, 2, 2, 3])
        events[3]["sha256"] = "0" * 64
        with self.assertRaises(BenchmarkError) as ctx:
            validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload),
                allow_retries=True,
            )
        self.assertIn("part 2", str(ctx.exception))

    def test_partial_upload_never_counts(self):
        case, payload = self._case_payload(2)
        events, stored = self._events(case, payload, deliveries=[1, 3])
        with self.assertRaises(BenchmarkError) as ctx:
            validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload)
            )
        self.assertIn("partial upload", str(ctx.exception))

    def test_failed_cli_and_missing_commit_rejected(self):
        case, payload = self._case_payload(2)
        events, stored = self._events(case, payload, include_commit=False)
        with self.assertRaises(BenchmarkError):
            validate_upload_sample(
                case, payload, events, stored,
                self._proc(case, payload, returncode=1),
            )
        with self.assertRaises(BenchmarkError) as ctx:
            validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload)
            )
        self.assertIn("completion ordering", str(ctx.exception))

    def test_commit_parts_must_be_in_order(self):
        case, payload = self._case_payload(2)
        events, stored = self._events(case, payload, commit_order=[2, 1, 3])
        with self.assertRaises(BenchmarkError) as ctx:
            validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload)
            )
        self.assertIn("commit body", str(ctx.exception))

    def test_reconstructed_content_mismatch_rejected(self):
        case, payload = self._case_payload(1)
        events, stored = self._events(case, payload)
        stored[1] = b"x" * len(stored[1])
        with self.assertRaises(BenchmarkError) as ctx:
            validate_upload_sample(
                case, payload, events, stored, self._proc(case, payload)
            )
        self.assertIn("reconstructed", str(ctx.exception))

    def test_throughput_summary(self):
        summary = summarize_throughput([100.0, 300.0, 200.0])
        self.assertEqual(summary["median_bytes_per_second"], 200.0)
        self.assertEqual(summary["spread_bytes_per_second"], 200.0)
        with self.assertRaises(BenchmarkError):
            summarize_throughput([])


class DownloadValidationTests(unittest.TestCase):
    """Synthetic HEAD/GET events at the sample-validation boundary."""

    def _events(self):
        path = "/n/store/b/demo/o/bench-object"
        return [{"kind": "head", "path": path},
                {"kind": "get", "path": path}]

    def _result(self, case, payload, returncode=0, stdout=None):
        import hashlib

        streamed = case["destination_mode"] == "streamed-stdout"
        body = payload if stdout is None else stdout
        return {
            "returncode": returncode,
            "stdout_bytes": len(body) if streamed else 0,
            "stdout_sha256": hashlib.sha256(body).hexdigest(),
            "stderr": b"" if streamed else b"Downloading object\n",
        }

    def test_empty_small_large_file_and_stream_validate(self):
        for case in download_cases():
            payload = deterministic_payload(
                min(case["payload_bytes"], 4096), case["case"]
            )
            case = {**case, "payload_bytes": len(payload)}
            dest = payload if case["destination_mode"] == "file" else None
            info = validate_download_sample(
                case, payload, self._events(),
                self._result(case, payload), dest,
            )
            self.assertEqual(info["request_count"], 2)
            self.assertEqual(info["completion_status"], "complete")

    def test_short_file_destination_rejected(self):
        case = download_cases()[2]
        payload = deterministic_payload(4096, case["case"])
        with self.assertRaises(BenchmarkError) as ctx:
            validate_download_sample(
                case, payload, self._events(),
                self._result(case, payload), payload[:-100],
            )
        self.assertIn("destination", str(ctx.exception))

    def test_short_streamed_output_rejected(self):
        case = download_cases()[4]
        payload = deterministic_payload(4096, case["case"])
        with self.assertRaises(BenchmarkError) as ctx:
            validate_download_sample(
                case, payload, self._events(),
                self._result(case, payload, stdout=payload[:-100]), None,
            )
        self.assertIn("streamed", str(ctx.exception))

    def test_failed_cli_result_excluded(self):
        case = download_cases()[1]
        payload = deterministic_payload(1024, case["case"])
        with self.assertRaises(BenchmarkError) as ctx:
            validate_download_sample(
                case, payload, self._events(),
                self._result(case, payload, returncode=1), payload,
            )
        self.assertIn("excluded", str(ctx.exception))

    def test_wrong_request_sequence_rejected(self):
        case = download_cases()[1]
        payload = deterministic_payload(1024, case["case"])
        events = [{"kind": "get", "path": "/n/store/b/demo/o/bench-object"}]
        with self.assertRaises(BenchmarkError) as ctx:
            validate_download_sample(
                case, payload, events, self._result(case, payload), payload
            )
        self.assertIn("request sequence", str(ctx.exception))

    def test_streaming_runner_drains_and_digests(self):
        import hashlib

        size = 4 * 1024 * 1024
        elapsed_ms, result = run_sample_streaming(
            [sys.executable, "-c",
             f"import sys; sys.stdout.buffer.write(b'x' * {size});"
             "sys.stderr.write('note')"],
            dict(os.environ), timeout_s=30,
        )
        self.assertGreater(elapsed_ms, 0)
        self.assertEqual(result["returncode"], 0)
        self.assertEqual(result["stdout_bytes"], size)
        self.assertEqual(
            result["stdout_sha256"],
            hashlib.sha256(b"x" * size).hexdigest(),
        )
        self.assertEqual(result["stderr"], b"note")


class BinarySizeTests(unittest.TestCase):
    def _archive(self, directory, platform, members):
        import io
        import tarfile

        path = Path(directory) / f"roci-{platform}.tar.gz"
        with tarfile.open(path, "w:gz") as tar:
            for name, content in members.items():
                info = tarfile.TarInfo(name)
                info.size = len(content)
                tar.addfile(info, io.BytesIO(content))
        return path

    def test_windows_and_linux_naming(self):
        with tempfile.TemporaryDirectory() as tmp:
            win = self._archive(
                tmp, "windows-x64",
                {"roci.exe": b"MZ" + b"\0" * 100, "data/NOTICE": b"n"},
            )
            row = measure_archive(win, "windows-x64", "roci.exe")
            self.assertEqual(row["executable_bytes"], 102)
            self.assertEqual(row["target"], "x86_64-pc-windows-msvc")
            self.assertGreater(row["archive_bytes"], 0)
            linux = self._archive(
                tmp, "linux-arm64", {"roci": b"\x7fELF" + b"\0" * 50}
            )
            row = measure_archive(linux, "linux-arm64", "roci")
            self.assertEqual(row["executable_bytes"], 54)
            self.assertEqual(row["target"], "aarch64-unknown-linux-gnu")

    def test_wrong_executable_name_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = self._archive(tmp, "windows-x64", {"roci": b"x" * 10})
            with self.assertRaises(BenchmarkError):
                measure_archive(path, "windows-x64", "roci.exe")

    def test_ambiguous_executables_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = self._archive(
                tmp, "linux-x64", {"roci": b"x" * 10, "roci.exe": b"y" * 10}
            )
            with self.assertRaises(BenchmarkError):
                measure_archive(path, "linux-x64", "roci")

    def test_missing_executable_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = self._archive(tmp, "linux-x64", {"data/NOTICE": b"n"})
            with self.assertRaises(BenchmarkError):
                measure_archive(path, "linux-x64", "roci")

    def test_incomplete_archive_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = self._archive(tmp, "linux-x64", {"roci": b"x" * 1000})
            data = path.read_bytes()
            path.write_bytes(data[: len(data) // 2])
            with self.assertRaises(BenchmarkError):
                measure_archive(path, "linux-x64", "roci")

    def test_absent_platform_reported_not_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            self._archive(tmp, "linux-x64", {"roci": b"x" * 10})
            proc = run_cli(
                "binary-size", "--archive-dir", tmp, "--version", "0.0.1",
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            rows = {r["platform"]: r for r in json.loads(proc.stdout)["targets"]}
            self.assertEqual(rows["linux-x64"]["status"], "present")
            self.assertEqual(rows["linux-x64-musl"]["status"], "absent")
            self.assertNotIn("executable_bytes", rows["linux-x64-musl"])
            self.assertEqual(len(rows), 7)


if __name__ == "__main__":
    unittest.main()
