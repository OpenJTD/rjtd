"""Regression checks for evidence reporting, without invoking Cargo or native applications."""
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True

SPEC = importlib.util.spec_from_file_location("check_interpretation", Path(__file__).with_name("check-interpretation.py"))
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)


class ReportingTests(unittest.TestCase):
    def test_missing_and_ignored_tests_are_not_successful(self):
        checks = [{"id": name, "test": name} for name in ["ran", "ignored_case", "absent"]]
        results = CHECK.test_results(checks, "test ran ... ok\ntest ignored_case ... ignored, private input\n", 0)
        self.assertEqual([r["status"] for r in results], ["passed", "skipped", "missing"])

    def test_process_failure_survives_partial_success(self):
        results = CHECK.test_results([{"id": "ran", "test": "ran"}], "test ran ... ok\n", 101)
        self.assertEqual(results[-1]["status"], "failed")

    def test_fixture_path_cannot_escape_its_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(ValueError):
                CHECK.checked_path(Path(directory), "../outside")

    def test_native_tier_is_explicit_when_not_requested(self):
        self.assertEqual(CHECK.native_checks(None, Path("."), 1, True)[0]["status"], "skipped")

    def test_setup_failure_replaces_a_stale_success_report(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            output = root / "report.json"
            output.write_text('{"result":"passed"}')
            with patch.object(sys, "argv", ["check", "--root", str(root), "--output", str(output)]), \
                    patch.object(CHECK.sys, "stderr"):
                self.assertEqual(CHECK.main(), 1)
            self.assertEqual(json.loads(output.read_text())["result"], "failed")

    def native_case(self, change=None, actual=b"A\n", returncode=0):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            source, expected = b"private test bytes", b"A\n"
            (base / "input.jtd").write_bytes(source)
            (base / "expected.txt").write_bytes(expected)
            case = {"id": "native-local", "distribution": "private-local",
                    "authoring_version": "test application version", "kind": "native-authored-document",
                    "path": "input.jtd", "sha256": hashlib.sha256(source).hexdigest(),
                    "expected_text_path": "expected.txt", "expected_text_sha256": hashlib.sha256(expected).hexdigest()}
            if change:
                change(case, base)
            manifest = base / "manifest.json"
            manifest.write_text(json.dumps({"scope": "rjtd-local-native-text-v1", "cases": [case]}))
            result = subprocess.CompletedProcess([], returncode, stdout=actual, stderr=b"")
            with patch.object(CHECK.subprocess, "run", return_value=result) as invoke:
                records = CHECK.native_checks(manifest, base, 1, True)
            return records[0], invoke.call_count

    def test_missing_native_file_is_not_skipped_as_success(self):
        record, calls = self.native_case(lambda _, base: (base / "input.jtd").unlink())
        self.assertEqual((record["status"], calls), ("missing", 0))

    def test_native_input_identity_is_checked_before_execution(self):
        record, calls = self.native_case(lambda case, _: case.update(sha256="0" * 64))
        self.assertEqual((record["status"], calls), ("failed", 0))

    def test_imported_input_is_not_native_evidence(self):
        record, calls = self.native_case(lambda case, _: case.update(kind="imported-document"))
        self.assertEqual((record["status"], calls), ("unsupported", 0))

    def test_native_text_is_compared_exactly_and_omitted_from_report(self):
        record, _ = self.native_case()
        self.assertEqual(record["status"], "passed")
        self.assertEqual(record["distribution"], "private-local")
        self.assertNotIn("private test bytes", json.dumps(record))
        record, _ = self.native_case(actual=b"A\r\n")
        self.assertEqual(record["status"], "failed")
        record, _ = self.native_case(returncode=1)
        self.assertEqual(record["status"], "failed")


if __name__ == "__main__":
    unittest.main()
