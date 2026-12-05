#!/usr/bin/env python3
"""Run named, input-traceable source-only checks; optional native text tier stays local."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "rjtd/crates/rjtd-model/tests/fixtures/interpretation"


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def run(command, root, timeout):
    return subprocess.run(command, cwd=root, capture_output=True, text=True,
                          encoding="utf-8", errors="replace", timeout=timeout)


def checked_path(base, relative):
    path = (base / relative).resolve()
    if not path.is_relative_to(base.resolve()):
        raise ValueError(f"path escapes the manifest directory: {relative}")
    return path


def test_results(checks, output, returncode):
    found = dict(re.findall(r"^test (\S+) \.\.\. (ok|FAILED|ignored[^\n]*)$",
                            output, re.MULTILINE))
    results = []
    for check in checks:
        result = found.get(check["test"])
        status = "passed" if result == "ok" else "failed"
        if result is None:
            status = "missing"
        elif result.startswith("ignored"):
            status = "skipped"
        results.append({**check, "status": status})
    # Compilation/process errors must not become green through partial test output.
    if returncode:
        results.append({"id": "cargo-process", "status": "failed",
                        "returncode": returncode})
    return results


def portable_checks(root, manifest, timeout, offline):
    command = ["cargo", "test", "--package", "rjtd-model", "--no-default-features",
               "--locked", "--no-fail-fast", "--color", "never"]
    if offline:
        command.append("--offline")
    for target in sorted({check["target"] for check in manifest["checks"]}):
        if target not in {"portable_interpretation", "source_inspection"}:
            raise ValueError(f"unsupported test target: {target}")
        command.extend(["--test", target])
    command.extend(["--", "--nocapture"])
    result = run(command, root / "rjtd", timeout)
    checks = test_results(manifest["checks"], result.stdout, result.returncode)
    if any(check["status"] != "passed" for check in checks):
        print(result.stdout + result.stderr, file=sys.stderr)
    return {"command": command, "checks": checks}


def native_checks(path, root, timeout, offline):
    if path is None:
        return [{"id": "native-text", "status": "skipped",
                 "reason": "No --native-manifest supplied; native assertions did not run."}]
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if manifest.get("scope") != "rjtd-local-native-text-v1" or not manifest.get("cases"):
        raise ValueError("native manifest must have scope rjtd-local-native-text-v1 and cases")
    results = []
    for case in manifest["cases"]:
        record = {"id": case["id"], "distribution": case["distribution"],
                  "authoring_version": case["authoring_version"], "status": "unsupported"}
        results.append(record)
        if case["kind"] != "native-authored-document" or not case["authoring_version"]:
            record["reason"] = "Native authoring and exact application version are required."
            continue
        source = checked_path(path.parent, case["path"])
        expected = checked_path(path.parent, case["expected_text_path"])
        if not source.is_file() or not expected.is_file():
            record.update(status="missing", reason="Input or expected CLI text is missing.")
            continue
        if source.stat().st_size > 64 * 1024 * 1024 or expected.stat().st_size > 1024 * 1024:
            record.update(status="unsupported", reason="Exceeds this runner's input/text limits.")
            continue
        source_hash, expected_hash = sha256(source.read_bytes()), sha256(expected.read_bytes())
        record.update(input_sha256=source_hash, expected_text_sha256=expected_hash)
        if source_hash != case["sha256"] or expected_hash != case["expected_text_sha256"]:
            record.update(status="failed", reason="Input or expected-text SHA256 mismatch.")
            continue
        command = ["cargo", "run", "--quiet", "--package", "rjtd-cli", "--locked"]
        if offline:
            command.append("--offline")
        command.extend(["--", "cat", str(source)])
        # Preserve exact output bytes: do not normalize whitespace or line endings.
        result = subprocess.run(command, cwd=root / "rjtd", capture_output=True, timeout=timeout)
        record.update(status="passed" if result.returncode == 0 and result.stdout == expected.read_bytes()
                      else "failed", returncode=result.returncode,
                      actual_text_sha256=sha256(result.stdout),
                      command=[*command[:-1], case["path"]])
        if record["status"] == "failed":
            record["reason"] = "CLI failure or exact text mismatch; text is omitted from the report."
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT, help="checkout or source snapshot root")
    parser.add_argument("--revision", help="required source identity for a snapshot without .git")
    parser.add_argument("--native-manifest", type=Path)
    parser.add_argument("--require-native", action="store_true")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--timeout", type=int, default=300, help="seconds per Cargo invocation")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    try:
        return check(args)
    except (OSError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
        failure = json.dumps({"result": "failed", "error": str(error)}, ensure_ascii=False) + "\n"
        if args.output:
            args.output.write_text(failure, encoding="utf-8")
        print(failure, end="", file=sys.stderr)
        return 1


def check(args):
    root = args.root.resolve()
    fixture_root = root / FIXTURES.relative_to(ROOT)
    manifest = json.loads((fixture_root / "manifest.json").read_text(encoding="utf-8"))
    if manifest["scope"] != "rjtd-local-interpretation-v1":
        raise ValueError("unsupported portable manifest scope")
    revision = run(["git", "rev-parse", "HEAD"], root, 10)
    if revision.returncode and not args.revision:
        raise ValueError("provide --revision for a snapshot without Git metadata")
    dirty = run(["git", "status", "--porcelain", "--untracked-files=normal"], root, 10)
    report = {"scope": manifest["scope"], "revision": args.revision or revision.stdout.strip(),
              "working_tree_dirty": bool(dirty.stdout) if dirty.returncode == 0 else None,
              "cargo_version": run(["cargo", "--version"], root, 10).stdout.strip(),
              "manifest_sha256": sha256((fixture_root / "manifest.json").read_bytes()),
              "required_tiers": ["portable", "native"] if args.require_native else ["portable"],
              "fixtures": [], "source_sha256": {}, "unsupported": manifest["unsupported"]}
    for target in sorted({check["target"] for check in manifest["checks"]}):
        source = root / f"rjtd/crates/rjtd-model/tests/{target}.rs"
        report["source_sha256"][str(source.relative_to(root))] = sha256(source.read_bytes())
    for fixture in manifest["fixtures"]:
        path = checked_path(fixture_root, fixture["path"])
        data = path.read_bytes() if path.is_file() else None
        status = "missing" if data is None else "passed" if (
            len(data) == fixture["size_bytes"] and sha256(data) == fixture["sha256"]
        ) else "failed"
        report["fixtures"].append({**fixture, "status": status})
    if all(fixture["status"] == "passed" for fixture in report["fixtures"]):
        report["portable"] = portable_checks(root, manifest, args.timeout, args.offline)
    else:
        report["portable"] = {"checks": [{"id": "portable-tests", "status": "skipped",
                                           "reason": "Fixture integrity failed."}]}
    report["native"] = native_checks(args.native_manifest.resolve() if args.native_manifest else None,
                                     root, args.timeout, args.offline)
    required = report["fixtures"] + report["portable"]["checks"]
    native_failed = any(case["status"] in {"failed", "missing"} for case in report["native"])
    if args.require_native:
        required += report["native"]
    report["result"] = "passed" if all(case["status"] == "passed" for case in required) and not native_failed else "failed"
    output = json.dumps(report, ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(output, encoding="utf-8")
    print(output, end="")
    return 0 if report["result"] == "passed" else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
        print(json.dumps({"result": "failed", "error": str(error)}, ensure_ascii=False), file=sys.stderr)
        sys.exit(1)
