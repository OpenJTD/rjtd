#!/usr/bin/env python3
"""Deterministic, bounded mutation smoke checks; not coverage-guided fuzzing."""
import argparse
import hashlib
import json
from pathlib import Path
import random
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def row_frames():
    # Markers in an opaque item, a cell, then a framed row with an excessive count.
    words = [
        0x1f, 65,
        0x1c, 0x10, 17, 0, 0x8f, 5, 30, 0, 1, 0x1d, 0x1f, 0xffff, 0, 17, 0, 0x10, 0x1f,
        0x1c, 0x30, 12, 0, 2, 8, 0xff, 0, 12, 0, 0x30, 0x1f, 66,
        0x1c, 0x10, 15, 0, 0x8f, 0xffff, 1, 0, 0, 0xffff, 0, 15, 0, 0x10, 0x1f, 67,
    ]
    return b"".join(word.to_bytes(2, "big") for word in words)


def mutations(data, count, rng):
    yield b""
    yield b"\0"
    yield data
    yield data[:-1]
    yield data + b"\xff"
    yield bytes(128 * 1024 + 1)  # Target's bounded-reader rejection.
    for index in range(count):
        changed = bytearray(data)
        position = rng.randrange(len(changed) + 1)
        operation = index % 6
        if operation == 0:
            del changed[position:]
        elif operation == 1 and changed:
            at = min(position, len(changed) - 1)
            changed[at] ^= 1 << rng.randrange(8)
        elif operation == 2:
            changed[position:position] = bytes(rng.randrange(256) for _ in range(rng.randrange(1, 17)))
        elif operation == 3:
            del changed[position:position + rng.randrange(1, 33)]
        elif operation == 4:
            end = min(position + 8, len(changed))
            changed[position:end] = b"\xff" * (end - position)
        else:
            changed[position:position] = changed[position:position + 32]
        yield bytes(changed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mutations", type=int, default=32, help="mutations per public synthetic seed")
    parser.add_argument("--seed", type=int, default=20261018, help="deterministic PRNG seed")
    parser.add_argument("--timeout", type=float, default=2, help="seconds per target process")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--failure-dir", type=Path, default=ROOT / "tmp/malformed-inputs")
    parser.add_argument("--root", type=Path, default=ROOT, help="checkout or physical source snapshot")
    parser.add_argument("--revision", help="explicit source identity for snapshots without Git metadata")
    args = parser.parse_args()
    if not 0 <= args.mutations <= 10000 or args.timeout <= 0:
        parser.error("mutations must be in [0,10000] and timeout must be positive")
    try:
        return check(args)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        failure = json.dumps({"result": "failed", "error": str(error)}) + "\n"
        if args.output:
            args.output.write_text(failure, encoding="utf-8")
        print(failure, end="", file=sys.stderr)
        return 1


def check(args):
    root = args.root.resolve()
    cargo_flags = ["--locked"] + (["--offline"] if args.offline else [])
    build = ["cargo", "build", "--package", "rjtd-model", "--no-default-features",
             "--example", "fuzz_interpretation", *cargo_flags]
    subprocess.run(build, cwd=root / "rjtd", check=True, timeout=300, stdout=sys.stderr)
    metadata = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1", *cargo_flags],
                              cwd=root / "rjtd", check=True, capture_output=True, timeout=30)
    target = Path(json.loads(metadata.stdout)["target_directory"])
    binary = target / "debug/examples" / ("fuzz_interpretation.exe" if sys.platform == "win32" else "fuzz_interpretation")
    revision = subprocess.run(["git", "rev-parse", "HEAD"], cwd=root, capture_output=True, text=True, timeout=10)
    report = {"scope": "rjtd-bounded-mutation-smoke-v1", "revision": args.revision or revision.stdout.strip() or None,
              "generator_seed": args.seed, "mutations_per_seed": args.mutations,
              "timeout_seconds": args.timeout, "build_command": build,
              "target_source_sha256": hashlib.sha256((root / "rjtd/crates/rjtd-model/examples/fuzz_interpretation.rs").read_bytes()).hexdigest(),
              "limits": "128 KiB input, 256 KiB cumulative decoded streams/decompression, 4096 records; source-only, no rendering",
              "coverage_guided": False, "native_inputs": False, "targets": []}
    with tempfile.TemporaryDirectory(prefix="rjtd-mutation-") as directory:
        document = Path(directory) / "synthetic.cfb"
        subprocess.run([str(binary), "--write-synthetic-seed", str(document)], check=True, timeout=10)
        regular = Path(directory) / "synthetic-regular.cfb"
        subprocess.run([str(binary), "--write-regular-seed", str(regular)], check=True, timeout=10)
        for flag, path in [("--write-synthetic-seed", document), ("--write-regular-seed", regular)]:
            replay = path.with_name(path.stem + "-replay.cfb")
            subprocess.run([str(binary), flag, str(replay)], check=True, timeout=10)
            if replay.read_bytes() != path.read_bytes():
                raise ValueError("synthetic CFB generator is not reproducible")
        report["generated_cfb_seeds_reproduced"] = True
        fixtures = root / "rjtd/crates/rjtd-model/tests/fixtures/interpretation"
        seeds = [("document", "synthetic-cfb", document.read_bytes()),
                 ("document", "synthetic-regular-cfb", regular.read_bytes()),
                 ("document-text", "marker-unicode", (fixtures / "marker-unicode.bin").read_bytes()),
                 ("document-text", "named-style-tail", (fixtures / "named-style-tail.bin").read_bytes()),
                 ("document-text", "row-frames", row_frames())]
        rng = random.Random(args.seed)
        for kind, identity, data in seeds:
            record = {"target": kind, "seed_id": identity, "seed_sha256": hashlib.sha256(data).hexdigest(),
                      "executed": 0, "accepted": 0, "rejected": 0, "failures": []}
            report["targets"].append(record)
            for index, payload in enumerate(mutations(data, args.mutations, rng)):
                failure = None
                try:
                    result = subprocess.run([str(binary), kind], input=payload, capture_output=True, timeout=args.timeout)
                    status = result.stdout.strip()
                    if result.returncode or status not in {b"accepted", b"rejected", b"rejected-input-limit"}:
                        failure = {"reason": "panic/process failure or invalid target output", "returncode": result.returncode,
                                   "stderr": result.stderr.decode("utf-8", errors="replace")[-4000:]}
                    else:
                        record["accepted" if status == b"accepted" else "rejected"] += 1
                except subprocess.TimeoutExpired:
                    failure = {"reason": "timeout"}
                record["executed"] += 1
                if failure:
                    args.failure_dir.mkdir(parents=True, exist_ok=True)
                    path = args.failure_dir / f"{identity}-{index}-{hashlib.sha256(payload).hexdigest()[:12]}.bin"
                    path.write_bytes(payload)
                    record["failures"].append({**failure, "case": index, "input": str(path)})
                    break
    report["result"] = "failed" if any(row["failures"] for row in report["targets"]) else "passed"
    output = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.write_text(output, encoding="utf-8")
    print(output, end="")
    return int(report["result"] == "failed")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(json.dumps({"result": "failed", "error": str(error)}), file=sys.stderr)
        sys.exit(1)
