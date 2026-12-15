"""Count bytes and queries sent to a real Z3 while checking one .ax file."""

import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time


def proxy():
    solver = os.environ["AXIOM_REAL_Z3"]
    if "--version" in sys.argv:
        os.execv(solver, [solver, "--version"])
    size = longest = checks = models = 0
    with subprocess.Popen([solver, *sys.argv[1:]], stdin=subprocess.PIPE) as child:
        for line in sys.stdin.buffer:
            size += len(line)
            longest = max(longest, len(line))
            checks += line.startswith(b"(check-sat)")
            models += line.startswith(b"(get-model)")
            child.stdin.write(line)
            if line.startswith(b"(echo "):
                child.stdin.flush()
            if line.startswith(b"(exit)"):
                break
        child.stdin.close()
        Path(os.environ["AXIOM_METRICS"]).write_text(json.dumps({
            "bytes": size, "max_line_bytes": longest, "queries": checks, "model_requests": models
        }))
    sys.exit(child.returncode)


def suite(args):
    paths = [
        "checkout-evolution/axiom/checkout_v24.ax",
        "workflow-eval/axiom/workflow_v8.ax",
        "evolution-eval/step8_policy_change.ax",
        "dayjs-audit/calendar.ax",
        "governor-audit/gcra.ax",
        "semver-audit/semver.ax",
    ]
    compilers = {"current": args.compiler}
    if args.baseline:
        compilers["baseline"] = args.baseline
    for path in paths:
        rows = {label: [] for label in compilers}
        for i in range(args.runs):
            for label in (reversed(compilers) if i % 2 else compilers):
                cmd = [sys.executable, __file__, Path(__file__).parent / path,
                       "--compiler", compilers[label], "--profile", args.profile]
                row = json.loads(subprocess.check_output(cmd, timeout=180))
                if not row["queries"] or not row["proved"]:
                    raise RuntimeError(f"No proof evidence for {path}")
                rows[label].append(row)
        for label, runs in rows.items():
            times = [r.pop("seconds") for r in runs]
            if any(r != runs[0] for r in runs):
                raise RuntimeError(f"Inconsistent solver results for {path}: {runs}")
            print(json.dumps(dict(source=path, compiler=label, median_seconds=statistics.median(times),
                                  samples=times, **runs[0])), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sources = parser.add_mutually_exclusive_group(required=True)
    sources.add_argument("source", nargs="?")
    sources.add_argument("--suite", action="store_true", help="measure six representative programs")
    parser.add_argument("--baseline", help="second compiler for paired runs with --suite")
    parser.add_argument("--runs", type=int, default=3, help="runs per compiler with --suite")
    parser.add_argument("--compiler", default="target/debug/axiomc")
    parser.add_argument("--profile", default="verified-release", choices=["dev", "verified-release"])
    args = parser.parse_args()
    if args.suite:
        if args.runs < 1:
            parser.error("--runs must be positive")
        suite(args)
        return
    if args.baseline:
        parser.error("--baseline requires --suite")
    solver = shutil.which("z3")
    if not solver:
        parser.error("Z3 is required")
    with tempfile.TemporaryDirectory() as tmp:
        wrapper = Path(tmp) / "z3"
        wrapper.write_text("#!/usr/bin/env python3\n" + Path(__file__).read_text())
        wrapper.chmod(0o700)
        metrics = Path(tmp) / "metrics.json"
        env = dict(os.environ, AXIOM_REAL_Z3=solver, AXIOM_METRICS=str(metrics),
                   PATH=tmp + os.pathsep + os.environ["PATH"])
        start = time.monotonic()
        proc = subprocess.run([args.compiler, "check", args.source, "--profile=" + args.profile,
                               "--format=json"], env=env, stdout=subprocess.PIPE)
        elapsed = time.monotonic() - start
        if proc.returncode:
            sys.stderr.buffer.write(proc.stdout)
            sys.exit(proc.returncode)
        report = json.loads(proc.stdout)
        verification = report["verification"]
        if report["status"] != "ok" or verification["unknown"] or verification["failed"] or not verification["solver"]:
            raise RuntimeError(f"Incomplete verification: {report}")
        print(json.dumps(dict(json.loads(metrics.read_text()), seconds=round(elapsed, 3),
                              profile=args.profile, **verification)))


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "z3":
        proxy()
    else:
        main()
