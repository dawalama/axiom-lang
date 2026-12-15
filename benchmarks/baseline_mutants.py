"""Run matched Rust and TypeScript edits on disposable copies of a benchmark."""

from pathlib import Path
import re
import shutil
import subprocess
import tempfile


def unit_failure(command, cwd):
    result = subprocess.run(command, cwd=cwd, capture_output=True, text=True, timeout=120)
    if result.returncode == 0:
        success = (r"test result: ok\. [1-9]\d* passed" if command[0] == "cargo"
                   else r"All [1-9]\d* unit test(?:s| suites) passed\.")
        if not re.search(success, result.stdout):
            raise RuntimeError(f"{command} produced no test summary: {result.stdout}")
        return False
    # Only credit test assertions. Broken builds and launcher errors abort the run.
    if command[0] == "cargo":
        if (result.returncode == 101 and "test result: FAILED" in result.stdout
                and "assertion " in result.stdout):
            return True
    elif result.returncode == 1 and "AssertionError [ERR_ASSERTION]" in result.stderr:
        return True
    raise RuntimeError(f"{command} failed unexpectedly: {result.stdout} {result.stderr}")


def run_baselines(suite, name, mutants):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        rust, ts = root / "rust", root / "ts"
        shutil.copytree(suite / "rust", rust, ignore=shutil.ignore_patterns("target"))
        shutil.copytree(suite / "ts", ts, ignore=shutil.ignore_patterns("dist"))
        fixtures = root / "hidden_tests"
        shutil.copytree(suite / "hidden_tests", fixtures, ignore=shutil.ignore_patterns("rust_harness"))
        cargo = ["--offline", "--locked"]
        tsc = ["tsc", "--strict", "--target", "es2020", "--module", "commonjs",
               "--outDir", "dist", f"{name}.ts"]
        commands = {
            "rust": (rust / "src/lib.rs", ["cargo", "check", *cargo], ["cargo", "test", *cargo, "--lib"]),
            "ts": (ts / f"{name}.ts", tsc, ["node", "unit_tests.js"]),
        }
        results = {m["id"]: {} for m in mutants}
        for lang, (file, build, tests) in commands.items():
            cwd = root / lang
            original = file.read_text()
            subprocess.run(build, cwd=cwd, check=True)
            if unit_failure(tests, cwd):
                raise RuntimeError(f"unmodified {lang} unit tests failed")
            if lang == "ts":
                total = 0
                for script in sorted(fixtures.glob("run_ts*.js")):
                    output = subprocess.check_output(["node", script], text=True)
                    print(output.strip())
                    passed, cases = map(int, re.search(r"(\d+)/(\d+) passed", output).groups())
                    if passed != cases:
                        raise RuntimeError(output)
                    total += cases
                if total != {"checkout": 72, "workflow": 30}[name]:
                    raise RuntimeError(f"unexpected TypeScript case count: {total}")
            for m in mutants:
                old, new = m[lang]
                if original.count(old) != 1 or old == new:
                    raise ValueError(f"{m['id']}: expected one {lang} edit of {old!r}")
                file.write_text(original.replace(old, new))
                # All chosen changes are type-correct. If one stops compiling, investigate.
                compiled = subprocess.run(build, cwd=cwd, capture_output=True, text=True, timeout=120)
                if compiled.returncode:
                    raise RuntimeError(f"{m['id']} build failed: {compiled.stdout} {compiled.stderr}")
                results[m["id"]][lang] = unit_failure(tests, cwd)
        return results
