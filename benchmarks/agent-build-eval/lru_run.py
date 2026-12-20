"""Isolated inference and offline grading for a four-ticket pilot."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import time
from grade import build, command, compare, Rejected, AX
from run import save, codex
from verify_artifacts import inspect
from lru_task import prompt, patch, render, API
from tasks import LANGUAGES

ROOT = Path(__file__).resolve().parent
OPUS = "claude-opus-5-5-medium"
LUNA = "gpt-6-luna"
MODELS = (LUNA, OPUS)
ORACLE = "1296b450700bbcb71b52ce675a7056282257589e9f2efae907cf839b06bb9cff"


def read(p):
    return json.loads(p.read_text())


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def agy_response(events):
    if (
        not events
        or events[0].get("init", {}).get("model") != OPUS
        or events[-1].get("event") != "result"
    ):
        raise ValueError("Incomplete Opus stream or model mismatch")
    for e in events[1:-1]:
        if e.get("event") != "step_update" or e["step_update"]["step_type"] not in (
            "user_input",
            "agent_response",
        ):
            raise ValueError("Unexpected tool or event in Opus stream")
    r = events[-1]["result"]
    if (
        r.get("status") != "SUCCESS"
        or r.get("num_turns") != 1
        or not r.get("response", "").strip()
    ):
        raise ValueError("Incomplete Opus response")
    u = r.get("usage") or {}
    return r["response"], dict(
        input=u.get("input_tokens"),
        output=u.get("output_tokens"),
        cached=u.get("cache_read_tokens"),
        thinking=u.get("thinking_tokens"),
    )


def agy(folder, message):
    with tempfile.TemporaryDirectory() as tmp:
        p = subprocess.run(
            [
                "agy",
                "--no-server",
                "--sandbox",
                "--disable-slash-commands",
                "--model",
                OPUS,
                "--output-format",
                "stream-json",
                "--print-timeout",
                "240s",
                "-p",
                message,
            ],
            cwd=tmp,
            text=True,
            capture_output=True,
            timeout=265,
        )
    (folder / "events.jsonl").write_text(p.stdout)
    (folder / "stderr.txt").write_text(p.stderr)
    p.check_returncode()
    return agy_response([json.loads(s) for s in p.stdout.splitlines()])


def freeze(out):
    from lru_cases import freeze as oracle

    out.mkdir(exist_ok=True, parents=True)
    if oracle(out) != ORACLE:
        raise ValueError("Reference drift")
    suite = read(out / "oracle.json")
    public = []
    for i in range(1, 5):
        trace = suite[f"public-{i}"][0]
        public.append(
            [
                trace[0][0][2],
                [row[0][3:] for row in trace],
                [row[1]["reply"] for row in trace],
                trace[-1][1]["order"],
            ]
        )
    manifest = dict(
        files={
            f: sha(ROOT / f)
            for f in [
                "lru_run.py",
                "lru_task.py",
                "lru_cases.py",
                "lru/reference.cjs",
                "lru/package-lock.json",
                "grade.py",
                "run.py",
                "verify_artifacts.py",
                "short-reference.txt",
            ]
        },
        compiler=sha(AX),
        oracle=ORACLE,
        public=public,
        tools={
            t: subprocess.check_output([t, "--version"], text=True).strip()
            for t in ("node", "rustc", "tsc", "z3", "python3")
        },
    )
    p = out / "manifest.json"
    if p.exists() and read(p) != manifest:
        raise ValueError("Run is frozen")
    save(p, manifest)


def check_manifest(out):
    m = read(out / "manifest.json")
    if (
        any(sha(ROOT / f) != h for f, h in m["files"].items())
        or sha(AX) != m["compiler"]
        or sha(out / "oracle.json") != ORACLE
    ):
        raise ValueError("Changed tools or benchmark")
    return m


def evaluate(d, lang, base, stage, suite):
    src = d / ("solution." + LANGUAGES[lang])
    result = dict(gate=False, feedback="", audit=None)
    if lang == "axiom":
        result["audit"] = inspect(d, base)
        if result["audit"] not in ("rejected", "checked", "survivors", "no_mutants"):
            result["feedback"] = (
                "Compatibility or evidence check failed: " + result["audit"]
            )
            return result
    with tempfile.TemporaryDirectory() as td:
        cwd = Path(td)
        try:
            cmd = build(cwd, "lru", lang, src.read_text())
            if result["audit"] == "rejected":
                raise Rejected("Strict proof rejected")

            def check(split, i):
                # Every expected state becomes the next input. Equality at every
                # prefix proves the entire trace for this pure interface.
                traces = suite[f"{split}-{i}"]
                rows = [
                    (str(t), args, expected)
                    for t, trace in enumerate(traces)
                    for args, expected in trace
                ]
                stdin = "".join(json.dumps(args) + "\n" for _, args, _ in rows)
                return compare(rows, command(cwd, cmd, stdin, timeout=15))

            for i in range(1, stage + 1):
                errors = check("public", i)
                if errors:
                    raise Rejected("Public mismatch: " + json.dumps(errors[0])[:1200])
        except Rejected as e:
            result["feedback"] = str(e)[:2400] or "Public rejection"
            return result
        result["gate"] = True
        for split in ("development", "blind"):
            counts = []
            for i in range(1, stage + 1):
                try:
                    errors = check(split, i)
                    counts.append(len({e["group"] for e in errors}))
                except Rejected:
                    counts.append(len(suite[f"{split}-{i}"]))
            result[split] = counts
    return result


def work(args, model, lang, m, suite):
    old = {}
    base = None
    for stage in range(1, 5):
        current = old
        feedback = ""
        for turn in range(2):
            d = args.out / model / lang / f"s{stage}t{turn}"
            if not (d / "usage.json").exists():
                if args.action != "generate":
                    return False
                msg = prompt(
                    lang,
                    stage,
                    m["public"][:stage],
                    current,
                    feedback,
                    (ROOT / "short-reference.txt").read_text(),
                )
                if d.exists():
                    d.rename(
                        d.with_name("incomplete-" + d.name + "-" + str(time.time_ns()))
                    )
                d.mkdir(parents=True)
                (d / "prompt.txt").write_text(msg)
                print("generate", d, flush=True)
                start = time.monotonic()
                answer, usage = codex(d, model, msg) if model == LUNA else agy(d, msg)
                (d / "answer.txt").write_text(answer)
                save(
                    d / "usage.json",
                    dict(**usage, model=model, seconds=time.monotonic() - start),
                )
            if not (d / "grade.json").exists():
                if args.action != "grade":
                    return False
                print("grade", d, flush=True)
                try:
                    files = patch(current, (d / "answer.txt").read_text())
                except ValueError as exc:
                    files = current
                    result = dict(gate=False, feedback=str(exc), audit=None)
                else:
                    src = d / ("solution." + LANGUAGES[lang])
                    src.write_text(render(lang, stage, files))
                    result = evaluate(d, lang, base, stage, suite)
                save(d / "sections.json", files)
                save(d / "grade.json", result)
            current = read(d / "sections.json")
            grade = read(d / "grade.json")
            feedback = grade["feedback"]
            if grade["gate"]:
                old = current
                base = d / "solution.ax" if lang == "axiom" else None
                break
    return True


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["freeze", "generate", "grade"])
    parser.add_argument("out", type=Path)
    parser.add_argument("--models", nargs="+", choices=MODELS, default=MODELS)
    parser.add_argument("--languages", nargs="+", choices=API, default=list(API))
    parser.add_argument("--jobs", type=int, default=3)
    args = parser.parse_args()
    if args.action == "freeze":
        return freeze(args.out)
    m = check_manifest(args.out)
    suite = read(args.out / "oracle.json") if args.action == "grade" else None
    pending = [(model, lang) for model in args.models for lang in args.languages]
    deadline = time.monotonic() + 2700
    with ThreadPoolExecutor(args.jobs) as pool:
        while pending:
            if time.monotonic() > deadline:
                raise TimeoutError(pending)
            futures = {job: pool.submit(work, args, *job, m, suite) for job in pending}
            pending = [job for job, f in futures.items() if not f.result()]
            if pending:
                time.sleep(1)


if __name__ == "__main__":
    main()
