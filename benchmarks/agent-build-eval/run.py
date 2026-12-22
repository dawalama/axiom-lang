"""Generate isolated submissions, then grade them in a separate invocation."""

import argparse
import json
import re
import subprocess
import tempfile
import time
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from pathlib import Path

import quota
import tasks
from tasks import LANGUAGES, STAGES, prompt


def save(path, data):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, indent=2))
    tmp.replace(path)


def codex(folder, model, message):
    cmd = [
        "codex",
        "exec",
        "--ignore-user-config",
        "--ephemeral",
        "--skip-git-repo-check",
        "-s",
        "read-only",
        "-m",
        model,
        "--json",
        "-",
    ]
    with tempfile.TemporaryDirectory() as cwd:
        result = subprocess.run(
            cmd, cwd=cwd, input=message, capture_output=True, text=True, timeout=300
        )
    (folder / "events.jsonl").write_text(result.stdout)
    (folder / "stderr.txt").write_text(result.stderr)
    if result.returncode and re.search(
        r"usage_limit_reached|you.ve hit your usage limit|rate_limit_exceeded|too many requests",
        result.stderr + result.stdout,
        re.I,
    ):
        raise quota.Limited()
    result.check_returncode()
    events = [json.loads(line) for line in result.stdout.splitlines()]
    items = [e["item"] for e in events if e["type"] == "item.completed"]
    if any(i["type"] not in ("reasoning", "agent_message") for i in items):
        raise ValueError("Unexpected tool use")
    if events[-1]["type"] != "turn.completed":
        raise ValueError("Incomplete model response")
    usage = events[-1]["usage"]
    answers = [i["text"] for i in items if i["type"] == "agent_message"]
    return answers[-1], dict(
        input=usage["input_tokens"],
        cached=usage["cached_input_tokens"],
        output=usage["output_tokens"],
    )


def fix_draft(folder, source):
    """Keep the original draft. The normal grading path still checks the result."""
    from grade import AX

    draft = folder / "draft.txt"
    draft.write_text(source)
    proc = subprocess.run(
        [AX, "fix", draft, "--format=json"], capture_output=True, text=True, timeout=15
    )
    report = json.loads(proc.stdout)
    save(folder / "fix.json", report)
    if (
        proc.returncode == 1
        and report.get("status") == "error"
        and report.get("diagnostics")
    ):
        return source
    if (
        proc.returncode
        or report.get("status") != "parsed"
        or not isinstance(report.get("fixes_applied"), list)
    ):
        raise ValueError(f"Invalid syntax repair response at {folder}")
    if not report["fixes_applied"]:
        return source
    fixed = report["fixed_source"]
    if not isinstance(fixed, str) or not fixed.strip():
        raise ValueError(f"Missing repaired source at {folder}")
    return fixed


def generate(
    folder,
    task,
    lang,
    stage,
    model,
    seed,
    previous,
    feedback,
    syntax_card,
    fixed=False,
    optional_contracts=False,
    syntax_fix=False,
    fixed_rules=False,
    pair_match=False,
    pair_if=False,
    max_tokens=8192,
    router=None,
):
    message = "Use no tools. " + prompt(
        task,
        lang,
        stage,
        previous,
        feedback,
        syntax_card,
        fixed,
        optional_contracts,
        fixed_rules,
        pair_match,
        pair_if,
    )
    if folder.exists():
        if (folder / "prompt.txt").read_text() != message:
            raise ValueError(f"Prompt mismatch at {folder}")
        # Retain failed provider responses separately from the successful attempt.
        folder.rename(folder.with_name(f"failed-{folder.name}-{time.time_ns()}"))
    folder.mkdir(parents=True)
    (folder / "prompt.txt").write_text(message)
    start = time.monotonic()
    if model.startswith(("tinfoil:", "openrouter:")):
        from tinfoil_worker import Truncated, complete

        name = model.split(":", 1)[1]
        try:
            if model.startswith("openrouter:"):
                from openrouter_worker import complete as routed

                source, usage = routed(name.replace(":", "/", 1), message, *router)
            else:
                source, usage = complete(name, message, max_tokens=max_tokens)
        except Truncated as exc:
            source, usage = "", dict(exc.usage, truncated=True)
        if model.startswith("tinfoil:"):
            usage["max_tokens"] = max_tokens
        usage["cached"] = None
        (folder / "response.txt").write_text(source)
    elif model.startswith("ollama:"):
        from generate import ollama

        source, usage = ollama(folder, model[7:], message, seed)
    elif model.startswith("grok:") or model.startswith("grok-"):
        from generate import grok

        name = model.split(":", 1)[1] if model.startswith("grok:") else model
        source, usage = grok(folder, name, message)
    else:
        source, usage = codex(folder, model, message)
    block = re.search(r"```[^\n]*\n(.*?)```", source, re.S)
    if block:
        source = block[1]
    if fixed:
        source = tasks.interface(task) + source
    source += "\n"
    if fixed_rules and lang == "axiom":
        prefix = tasks.RULES[task].prefix

        source = prefix(stage) + source + "}\n"
    if syntax_fix and lang == "axiom":
        source = fix_draft(folder, source)
    usage.update(seconds=time.monotonic() - start, model=model)
    (folder / ("solution." + LANGUAGES[lang])).write_text(source)
    save(folder / "usage.json", usage)


def work(args, job):
    model, task, lang, trial = job
    root = args.out / model / task / lang / str(trial)
    filename = "solution." + LANGUAGES[lang]
    previous = ""
    for stage in range(1, args.stages + 1):
        feedback = ""
        for turn in range(args.turns):
            folder = root / f"s{stage}t{turn}"
            if not (folder / "usage.json").exists():
                if args.action != "generate":
                    return
                cooldown = quota.marker(args.out, model)
                if quota.remaining(cooldown):
                    if not args.follow:
                        raise SystemExit(f"Provider paused. See {cooldown}")
                    return
                print("Generating", folder, flush=True)
                generate(
                    folder,
                    task,
                    lang,
                    stage,
                    model,
                    1000 * trial + 10 * stage + turn,
                    previous,
                    feedback,
                    not args.no_syntax_card,
                    args.fixed_interface,
                    args.optional_contracts,
                    args.syntax_fix,
                    args.fixed_rules,
                    args.pair_match,
                    args.pair_if,
                    getattr(args, "tinfoil_max_tokens", 8192),
                    getattr(args, "router", None),
                )
            truncated = json.loads((folder / "usage.json").read_text()).get(
                "truncated", False
            )
            if not truncated:
                previous = (folder / filename).read_text()
            if not truncated and args.fixed_rules and lang == "axiom":
                prefix = tasks.RULES[task].prefix

                if not previous.startswith(prefix(stage)):
                    raise ValueError(f"Missing fixed postconditions at {folder}")
                previous = previous[len(prefix(stage)) :].removesuffix("}\n")
            report = folder / "grade.json"
            if not report.exists():
                if args.action != "grade":
                    return
                from grade import evaluate

                print("Grading", folder, flush=True)
                if truncated:
                    from cases import cases

                    scores = dict(
                        correct=False,
                        status="truncated",
                        public_seconds=0,
                        public_feedback="Generation exceeded the completion token limit. Return a complete, shorter solution.",
                        total=sum(
                            group != "public" for group, _, _ in cases(task, stage)
                        ),
                        lines=0,
                        bytes=0,
                    )
                else:
                    scores = evaluate(
                        folder,
                        task,
                        lang,
                        stage,
                        activity_check=args.activity_check,
                        input_feedback=args.input_feedback,
                    )
                if getattr(args, "preserve_search", False):
                    from search_task import check_requirements

                    scores["preserve_search"] = True
                    if not truncated and not check_requirements(previous):
                        scores.update(
                            correct=False,
                            status="changed_contract",
                            public_feedback="Restore the supplied public declaration exactly, including all ensures clauses, immediately followed by the function body. Put helpers after it. "
                            + scores["public_feedback"],
                        )
                if args.rule_feedback and stage == 3 and lang == "axiom":
                    scores["rule_feedback"] = True
                    if scores["status"] == "build_or_public_error":
                        from verify_artifacts import invoke, STRICT
                        from session_contract import activity_feedback

                        check = invoke(
                            folder, "check", "check", folder / filename, STRICT
                        )
                        if check["exit_code"] == 1:
                            feedback_text = activity_feedback(
                                check["result"].get("diagnostics", [])
                            )
                            if feedback_text:
                                scores["public_feedback"] = feedback_text
                if args.input_feedback and lang == "axiom":
                    scores["input_feedback"] = True
                scores["activity_check"] = args.activity_check
                save(report, scores)
            scores = json.loads(report.read_text())
            if scores.get("preserve_search", False) != getattr(
                args, "preserve_search", False
            ):
                raise ValueError(
                    "Use the same search requirements for generation and grading"
                )
            if (
                args.action == "grade"
                and scores.get("activity_check", False) != args.activity_check
                and task == "sessions"
                and stage == 3
            ):
                raise ValueError(
                    "Use a fresh directory when changing public activity checks"
                )
            if (
                args.action == "grade"
                and lang == "axiom"
                and stage == 3
                and scores.get("rule_feedback", False) != args.rule_feedback
            ):
                raise ValueError("Use a fresh directory when changing rule feedback")
            if (
                args.action == "grade"
                and lang == "axiom"
                and scores.get("input_feedback", False) != args.input_feedback
            ):
                raise ValueError("Use a fresh directory when changing input feedback")
            feedback = scores["public_feedback"]
            if not feedback:
                break
    return True


def freeze_budget(root, limit):
    root.mkdir(parents=True, exist_ok=True)
    path = root / "tinfoil-budget.json"
    if path.exists():
        if json.loads(path.read_text()) != {"max_tokens": limit}:
            raise ValueError("Use a new directory for a different token limit")
    else:
        if limit != 8192 and any(root.glob("tinfoil:*/*/*/*/s*t*/prompt.txt")):
            raise ValueError("Cannot change token limit on an existing run")
        save(path, dict(max_tokens=limit))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["generate", "grade", "report"])
    parser.add_argument("out", type=Path)
    parser.add_argument("--models", nargs="+", default=["gpt-6-luna", "gpt-6.3-astra"])
    parser.add_argument(
        "--tasks", nargs="+", choices=STAGES, default=["money", "sessions"]
    )
    parser.add_argument(
        "--languages", nargs="+", choices=LANGUAGES, default=list(LANGUAGES)
    )
    parser.add_argument("--trials", type=int, default=5)
    parser.add_argument("--stages", type=int, choices=range(1, max(map(len, STAGES.values())) + 1), default=3)
    parser.add_argument("--turns", type=int, default=2)
    parser.add_argument("--fixed-interface", action="store_true")
    parser.add_argument(
        "--syntax-fix",
        action="store_true",
        help="Apply parser repairs during Axiom generation",
    )
    parser.add_argument("--fixed-rules", "--session-rules", action="store_true")
    transitions = parser.add_mutually_exclusive_group()
    transitions.add_argument("--pair-match", action="store_true")
    transitions.add_argument("--pair-if", action="store_true")
    parser.add_argument("--input-feedback", action="store_true")
    parser.add_argument("--rule-feedback", action="store_true")
    parser.add_argument("--optional-contracts", action="store_true")
    parser.add_argument(
        "--activity-check",
        action="store_true",
        help="Grade sessions with the extra public activity property",
    )
    parser.add_argument("--reference", type=Path)
    parser.add_argument("--preserve-search", action="store_true")
    parser.add_argument("--no-syntax-card", action="store_true")
    parser.add_argument("--follow", action="store_true")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--tinfoil-max-tokens", type=int, default=8192)
    parser.add_argument("--openrouter-ledger", type=Path)
    parser.add_argument("--openrouter-budget")
    args = parser.parse_args()
    if any(args.stages > len(STAGES[t]) for t in args.tasks):
        parser.error("Requested stage exceeds a selected task history")
    if args.action == "generate" and any(
        m.startswith("openrouter:") for m in args.models
    ):
        from decimal import Decimal

        if not args.openrouter_ledger or not args.openrouter_budget:
            parser.error(
                "OpenRouter requires --openrouter-ledger PATH and --openrouter-budget USD"
            )
        args.router = (args.openrouter_ledger, Decimal(args.openrouter_budget))
    if args.tinfoil_max_tokens < 1:
        parser.error("Expected a positive token limit")
    if (
        any(not re.fullmatch(r"[\w][\w.:-]*", m) for m in args.models)
        or min(args.trials, args.turns) < 1
    ):
        parser.error("Invalid model name or counts")
    jobs = [
        (m, t, language, i)
        for m in args.models
        for t in args.tasks
        for language in args.languages
        for i in range(1, args.trials + 1)
    ]
    if len(set(jobs)) != len(jobs) or args.jobs < 1:
        parser.error("Select distinct jobs and at least one worker")
    if args.input_feedback and (
        args.action != "grade" or "axiom" not in args.languages or args.rule_feedback
    ):
        parser.error("--input-feedback requires grading Axiom without --rule-feedback")
    if args.rule_feedback and (
        not args.fixed_rules or args.tasks != ["sessions"] or args.action != "grade"
    ):
        parser.error("--rule-feedback is for grading fixed session rules")
    if (args.pair_match or args.pair_if) and (
        args.action != "generate"
        or args.tasks != ["sessions"]
        or "axiom" not in args.languages
    ):
        parser.error("--pair-match and --pair-if are for generating Axiom sessions")
    if args.fixed_rules and (
        len(args.tasks) != 1
        or args.tasks[0] not in tasks.RULES
        or args.fixed_interface
        or args.optional_contracts
    ):
        parser.error(
            "--fixed-rules requires sessions, inventory, calendar or cache alone without other contract modes"
        )
    if args.optional_contracts and (
        args.fixed_interface or "axiom" not in args.languages
    ):
        parser.error("--optional-contracts requires Axiom without --fixed-interface")
    if args.fixed_interface and args.languages != ["axiom"]:
        parser.error("--fixed-interface requires --languages axiom")
    if args.preserve_search:
        if (
            args.tasks != ["search"]
            or args.languages != ["axiom"]
            or args.fixed_interface
            or args.syntax_fix
        ):
            parser.error(
                "--preserve-search requires --tasks search --languages axiom and full unedited source"
            )
        args.optional_contracts = True
    if args.action == "generate" and any(m.startswith("tinfoil:") for m in args.models):
        freeze_budget(args.out, args.tinfoil_max_tokens)
    rules = args.out / (
        {
            "cache": "cache-rules.json",
            "inventory": "inventory-rules.json",
            "calendar": "calendar-rules.json",
        }.get(args.tasks[0], "session-rules.json")
    )
    if any(path != rules for path in args.out.glob("*-rules.json")):
        parser.error("Use the task saved with the fixed rules")
    if args.fixed_rules or rules.exists():
        if not args.fixed_rules:
            parser.error("Use --fixed-rules for this run")
        policy = tasks.RULES[args.tasks[0]]

        snapshot = [[policy.public_rules(i), policy.prefix(i)] for i in (1, 2, 3)]
        if args.action == "generate" and not rules.exists():
            if any(args.out.glob("*/*/*/*/s*t*/prompt.txt")):
                parser.error("Use a fresh directory for fixed rules")
            args.out.mkdir(parents=True, exist_ok=True)
            save(rules, snapshot)
        if not rules.exists() or json.loads(rules.read_text()) != snapshot:
            parser.error("Missing or changed fixed rules")
        if args.action == "report":
            for path in args.out.glob("*/*/axiom/*/s*t*/solution.ax"):
                stage = int(path.parent.name[1])
                if not path.read_text().startswith(policy.prefix(stage)):
                    parser.error(f"Missing fixed postconditions at {path}")
    if args.action in ("report", "grade") and (args.out / "generation.json").exists():
        config = json.loads((args.out / "generation.json").read_text())
        if config.get("preserve_search", False) != args.preserve_search:
            parser.error("Use the same search requirements as generation")
    if args.action == "report":
        from report import report

        report(args, jobs)
        return
    if args.action == "generate" and "axiom" in args.languages:
        # Reuse the exact reference for every request in a multi-hour run.
        args.out.mkdir(parents=True, exist_ok=True)
        ref = args.out / "reference.txt"
        reference = args.reference.read_text() if args.reference else tasks.REFERENCE
        if args.preserve_search:
            reference += Path(__file__).with_name("search-requirements.txt").read_text()
            reference += "Keep this exact declaration first at every stage, followed directly by its body. Put any helpers after it. The result bound covers all operations. The other two clauses protect op 1. Implement every additional operation as specified."
        if not reference.strip():
            parser.error("Empty Axiom reference")
        if not ref.exists():
            ref.write_text(reference)
        elif (args.reference or args.preserve_search) and ref.read_text() != reference:
            parser.error("Reference differs from the saved run")
        tasks.REFERENCE = ref.read_text()
        mode = args.out / "generation.json"
        settings = dict(
            fixed_interface=args.fixed_interface, syntax_card=not args.no_syntax_card
        )
        if args.preserve_search:
            settings["preserve_search"] = True
        if args.pair_if:
            settings["pair_if"] = True
        if args.pair_match:
            settings["pair_match"] = True
        if args.syntax_fix:
            settings["syntax_fix"] = True
        if args.optional_contracts:
            settings["optional_contracts"] = True
        if mode.exists() and json.loads(mode.read_text()) != settings:
            parser.error("Generation options differ from the saved run")
        if not mode.exists():
            if (
                args.fixed_interface
                or args.optional_contracts
                or args.syntax_fix
                or args.pair_match
                or args.pair_if
            ) and any(args.out.glob("*/*/axiom/*/s*t*/prompt.txt")):
                parser.error("Use a fresh directory for this prompt change")
            save(mode, settings)
    schedule(args, jobs)


def attempt(args, job):
    try:
        return work(args, job)
    except quota.Limited as exc:
        quota.pause(quota.marker(args.out, job[0]), exc)
        if not args.follow:
            raise
        return None


def schedule(args, jobs):
    """Requeue unfinished trials independently so one slow request cannot stall a batch."""
    deadline = time.monotonic() + 3600
    with ThreadPoolExecutor(args.jobs) as executor:
        pending = {executor.submit(attempt, args, job): job for job in jobs}
        waiting = []
        next_poll = time.monotonic() + 2
        while pending or waiting:
            timeout = max(0, next_poll - time.monotonic())
            if not pending:
                time.sleep(timeout)
            completed, _ = wait(pending, timeout=timeout, return_when=FIRST_COMPLETED)
            for future in completed:
                job = pending.pop(future)
                if not future.result() and args.follow:
                    waiting.append(job)
            if time.monotonic() >= next_poll:
                if waiting and hasattr(args, "out"):
                    cooldown = max(
                        quota.remaining(quota.marker(args.out, job[0]))
                        for job in waiting
                    )
                    if cooldown:
                        deadline = max(deadline, time.monotonic() + cooldown + 3600)
                if waiting and time.monotonic() > deadline:
                    raise SystemExit("Timed out waiting for the other process")
                pending.update(
                    {executor.submit(attempt, args, job): job for job in waiting}
                )
                waiting.clear()
                next_poll = time.monotonic() + 2


if __name__ == "__main__":
    main()
