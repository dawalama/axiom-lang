"""Propose additive loop facts from Axiom ASTs. Never edit a submitted source."""

import json
from pathlib import Path
import sys
from grade import AX, command
from verify_artifacts import inspect


def nodes(tree, stop_at_loop=False):
    if isinstance(tree, dict):
        yield tree
        if stop_at_loop and tree.get("kind") == "while":
            return
        for child in tree.values():
            yield from nodes(child, stop_at_loop)
    elif isinstance(tree, list):
        for child in tree:
            yield from nodes(child, stop_at_loop)


def increments(block):
    for stmt in nodes(block, True):
        if stmt.get("kind") != "assign":
            continue
        value = stmt["value"]["kind"]
        name = stmt["name"]
        if (
            value.get("op") == "add"
            and value["left"]["kind"] == dict(kind="ident", name=name)
            and value["right"]["kind"] == dict(kind="int_lit", value=1)
        ):
            yield name


def proposals(ast, src):
    for loop in nodes(ast):
        if loop.get("kind") != "while" or not loop["invariants"]:
            continue
        metric = (loop.get("decreases") or {}).get("kind", {})
        if metric.get("op") != "sub" or metric["right"]["kind"]["kind"] != "ident":
            continue
        position = metric["right"]["kind"]["name"]
        changed = set(increments(loop["body"]))
        if position not in changed:
            continue
        span = loop["invariants"][0]["span"]
        start, end = span["start"], span["end"]
        old = src[start:end]
        for counter in sorted(changed - {position}):
            fact = f"{counter} <= {position}"
            yield (
                fact,
                src[:start]
                + b"("
                + old
                + b") and ("
                + fact.encode()
                + b")"
                + src[end:],
            )


def attempt(src, out):
    # No hidden tests participate in generating or selecting a candidate.
    src = src.resolve()
    ast = json.loads(command(src.parent, [AX, "ast", src]))
    for index, (fact, body) in enumerate(proposals(ast, src.read_bytes())):
        folder = out / str(index)
        folder.mkdir(parents=True)
        (folder / "solution.ax").write_bytes(body)
        status = inspect(folder, src)
        if status == "rejected":
            check = json.loads((folder / "check.json").read_text())
            if check["exit_code"] != 1 or not check["result"].get("diagnostics"):
                raise ValueError("Incomplete proof")
            continue
        if status not in ("checked", "survivors", "no_mutants"):
            raise ValueError(f"Incomplete evidence or contract change: {status}")
        return folder, fact, status
    return None


if __name__ == "__main__":
    result = attempt(Path(sys.argv[1]), Path(sys.argv[2]))
    if result is None:
        sys.exit("No candidate proved")
    print(*result)
