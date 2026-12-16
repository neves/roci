"""Tests for fuzz.py; run: python3 -m unittest discover -s scripts -p 'test_*.py'

The signature test needs the pinned reference environment
(target/reference/bin/python) for cryptography; it is skipped without it.
"""

import random
import unittest

import fuzz


class GetSeedBehaviorTest(unittest.TestCase):
    def test_get_pool_and_sampling_unchanged(self):
        targets = list(fuzz.samples())
        self.assertEqual(len(targets), 3551)
        self.assertNotIn(fuzz.BODY_COMMAND, [name for name, _, _ in targets])
        self.assertEqual(
            [name for name, _, _ in random.Random(42).sample(targets, 3)],
            ["network byoasn get", "cloud-guard target-responder-recipe-responder-rule get",
             "api-gateway usage-plan list"],
        )

    def test_get_invocation_unchanged(self):
        by_name = {name: (case, fields) for name, case, fields in fuzz.samples()}
        case, fields = by_name["compute instance list"]
        argv, steps = fuzz.invocation(42, "compute instance list", 0, case, fields)
        self.assertEqual(argv, ["compute", "instance", "list",
                                "--compartment-id", "sample-a0753e31", "--all"])
        self.assertEqual(steps, [
            {"next": "next", "reply": [
                {"displayName": 'quote " and tab\t', "id": "two words",
                 "isAIEnterpriseEnabled": False,
                 "timeCreated": "2024-06-01T23:59:59+05:30"}]},
            {"reply": [{"displayName": "", "id": "test-01"}]},
        ])


class BodyInvocationTest(unittest.TestCase):
    def setUp(self):
        self.name, self.case, self.fields = fuzz.body_sample()

    def test_body_sample_is_modeled_post(self):
        self.assertEqual(self.name, "network vcn create")
        self.assertEqual(self.case["request"]["method"], "POST")
        self.assertTrue(self.case["request"]["body"])

    def test_deterministic_and_no_endpoint(self):
        first = fuzz.invocation(42, self.name, 0, self.case, self.fields)
        second = fuzz.invocation(42, self.name, 0, self.case, self.fields)
        self.assertEqual(first, second)
        argv, steps = first
        self.assertNotIn("--endpoint", argv)
        self.assertEqual(len(steps), 1)
        self.assertIsInstance(steps[0]["reply"], dict)

    def test_optional_fields_included_and_omitted(self):
        seen = {flag: 0 for flag, _ in fuzz.BODY_OPTIONALS}
        replies = []
        for seed in range(20):
            for index in range(3):
                argv, steps = fuzz.invocation(seed, self.name, index,
                                              self.case, self.fields)
                for flag in seen:
                    seen[flag] += flag in argv
                replies.append(steps[0]["reply"])
        for flag, count in seen.items():
            self.assertGreater(count, 0, flag)
            self.assertLess(count, 60, flag)
        # Response shapes include omitted and explicit-null fields.
        self.assertTrue(any(value is None for reply in replies
                            for value in reply.values()))
        self.assertTrue(any("lifecycleState" not in reply for reply in replies))
        # Enum-like string fields are never synthesized.
        self.assertTrue(all("lifecycleState" not in reply for reply in replies))


class ParityCaseTest(unittest.TestCase):
    def test_body_case_stages_method_and_body_only(self):
        expected = {
            "files": {}, "stdout": "{}\n", "stderr": "", "exitCode": 0,
            "requests": [{
                "method": "POST", "path": "/20160918/vcns",
                "body": '{"compartmentId": "sample-1"}',
                "headers": {"accept": "application/json",
                            "content-type": "application/json",
                            "content-length": "29",
                            "x-content-sha256": "digest",
                            "opc-client-retries": "true"},
                "signature": {"valid": True},
            }],
        }
        case = fuzz.parity_case("fuzz-1-network-vcn-create-0",
                                ["network", "vcn", "create"],
                                [{"reply": {"id": "example"}}], expected)
        self.assertEqual(case["request"], {
            "reply": {"id": "example"}, "path": "/20160918/vcns",
            "method": "POST", "body": '{"compartmentId": "sample-1"}',
        })

    def test_get_case_shape_unchanged(self):
        expected = {
            "files": {}, "stdout": "{}\n", "stderr": "", "exitCode": 0,
            "requests": [{
                "method": "GET", "path": "/20160918/instances",
                "headers": {"accept": "application/json, application/x-json-stream",
                            "content-type": "application/json"},
            }],
        }
        case = fuzz.parity_case("fuzz-1-compute-instance-list-0",
                                ["compute", "instance", "list"],
                                [{"reply": []}], expected)
        self.assertEqual(case["request"], {
            "reply": [], "path": "/20160918/instances",
            "headers": {"accept": "application/json, application/x-json-stream"},
        })


class DestinationTest(unittest.TestCase):
    def test_endpoint_in_argv_refused(self):
        with self.assertRaises(ValueError):
            fuzz.run(["roci"], ["network", "vcn", "create",
                                "--endpoint", "https://example.invalid"],
                     [{"reply": {}}], b"", 1)


try:
    import cryptography  # noqa: F401
except ImportError:
    cryptography = None


@unittest.skipUnless(cryptography, "cryptography is in the reference environment")
class SignatureTest(unittest.TestCase):
    def test_normalize_and_verify(self):
        import base64

        from cryptography.hazmat.primitives import hashes
        from cryptography.hazmat.primitives.asymmetric import padding, rsa

        private = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        headers = {
            "date": "Wed, 16 Dec 2026 19:00:00 GMT",
            "host": "127.0.0.1:1234",
            "content-length": "29",
            "content-type": "application/json",
            "x-content-sha256": "digest",
        }
        signed = "date (request-target) host content-length content-type x-content-sha256"
        message = "\n".join([
            f"date: {headers['date']}",
            "(request-target): post /20160918/vcns",
            f"host: {headers['host']}",
            "content-length: 29",
            "content-type: application/json",
            "x-content-sha256: digest",
        ])
        signature = base64.b64encode(private.sign(
            message.encode(), padding.PKCS1v15(), hashes.SHA256())).decode()
        headers["authorization"] = (
            f'Signature version="1",keyId="tenancy/user/fingerprint",'
            f'algorithm="rsa-sha256",headers="{signed}",signature="{signature}"')
        record = fuzz.normalize_signature(
            headers, "POST", "/20160918/vcns", private.public_key())
        self.assertEqual(record, {
            "algorithm": "rsa-sha256", "headers": signed,
            "keyId": "tenancy/user/fingerprint", "valid": True,
        })
        # A tampered content digest no longer verifies.
        headers["x-content-sha256"] = "other"
        self.assertFalse(fuzz.normalize_signature(
            headers, "POST", "/20160918/vcns", private.public_key())["valid"])


if __name__ == "__main__":
    unittest.main()
