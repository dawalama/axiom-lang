"""Build a disposable proof copy for one arbitrary U64 index.

Only use trusted benchmark source and rules. Always verify the returned
program. The original function does not export the additional postcondition.
"""

import json
import re
import subprocess
import tempfile
from pathlib import Path

from grade import AX


def _ast(source):
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "input.ax"
        path.write_bytes(source)
        return json.loads(subprocess.check_output([AX, "ast", path], timeout=30))


def _shape(node):
    if isinstance(node, list):
        return [_shape(child) for child in node]
    if isinstance(node, dict):
        return {k: _shape(v) for k, v in node.items() if k not in ("span", "id")}
    return node


def _loop(fn):
    loops = [
        stmt["kind"] for stmt in fn["body"]["stmts"] if stmt["kind"]["kind"] == "while"
    ]
    if len(loops) != 1 or not loops[0]["invariants"]:
        raise ValueError("expected one top-level while with an invariant")
    return loops[0]


def _mentions_probe(node):
    if isinstance(node, dict):
        return node == {"kind": "ident", "name": "probe"} or any(
            map(_mentions_probe, node.values())
        )
    return isinstance(node, list) and any(map(_mentions_probe, node))


def _binding(fn, callee):
    """Find a single direct top-level let binding for forwarding."""
    matches = []
    for stmt in fn["body"]["stmts"]:
        op = stmt["kind"]
        if op["kind"] == "let":
            expr = op["init"]["kind"]
            if expr["kind"] == "call" and expr["callee"]["kind"] == {
                "kind": "ident",
                "name": callee,
            }:
                matches.append(expr)
    if len(matches) != 1:
        raise ValueError("expected one direct selector binding")
    return matches[0]


def _require_copy(original, generated, callee=None):
    # Compare the original trees after erasing the proof-only additions.
    # An implementation that reads the chosen index can pass its own comparison.
    before, after = _shape(original), _shape(generated)
    after["name"] = before["name"]
    param = after["params"].pop()
    if param != {
        "kind": "value",
        "name": "probe",
        "ty": {"kind": {"kind": "name", "name": "U64"}},
    }:
        raise ValueError("expected a fresh U64 probe")
    if not after["ensures"] or not _mentions_probe(after["ensures"].pop()):
        raise ValueError("expected a probe in the additional postcondition")
    if callee is None:
        if not _mentions_probe(_loop(after)["invariants"].pop()):
            raise ValueError("expected a probe in the additional invariant")
    else:
        # Erase only the forwarding change. All other nodes, including
        # preconditions, arguments and the use of the result, must match.
        call = _binding(after, "probe_" + callee)
        if not call["args"] or call["args"].pop()["kind"] != {
            "kind": "ident",
            "name": "probe",
        }:
            raise ValueError("expected the unchanged probe argument")
        call["callee"]["kind"]["name"] = callee
    if before != after:
        raise ValueError("proof copy changed the implementation")


def index_probe(
    source,
    name,
    *,
    ensures,
    invariant,
    allow_preconditions=False,
    caller=None,
    caller_ensures=None,
):
    """Append a copy with a fresh probe parameter and two trusted expressions.

    With allow_preconditions=True, the proof covers only the original input
    domain. The syntax comparison requires that domain to stay unchanged.
    Optionally add a checked caller copy forwarding the same index.
    """
    if re.search(r"\bprobe\b", source):
        raise ValueError("probe must be fresh")
    if not all(
        isinstance(s, str) and re.search(r"\bprobe\b", s) for s in (ensures, invariant)
    ):
        raise ValueError("both expressions must mention probe")
    if (caller is None) != (caller_ensures is None):
        raise ValueError("provide both caller and caller_ensures")
    if caller in (name, "probe_" + name):
        raise ValueError("expected a distinct caller")
    result = _append(source, name, ensures, allow_preconditions, invariant=invariant)
    if caller is not None:
        if not isinstance(caller_ensures, str) or not re.search(
            r"\bprobe\b", caller_ensures
        ):
            raise ValueError("caller postcondition must mention probe")
        result = _append(
            result, caller, caller_ensures, allow_preconditions, callee=name
        )
    return result


def _append(source, name, ensures, allow_preconditions, *, invariant=None, callee=None):
    raw = source.encode()
    program = _ast(raw)
    items = program["items"]
    matches = [f for f in items if f["name"] == name]
    if len(matches) != 1 or matches[0]["kind"] != "fn":
        raise ValueError("expected a unique function")
    fn = matches[0]
    if (
        fn["is_test"]
        or (fn["requires"] and allow_preconditions is not True)
        or not fn["ensures"]
        or not fn["params"]
        or any(p["kind"] != "value" for p in fn["params"])
    ):
        raise ValueError(
            "expected a function with value inputs, a postcondition and permitted preconditions"
        )
    copy = "probe_" + name
    if any(f["name"] == copy for f in items):
        raise ValueError("proof name already in use")
    start, end = fn["span"]["start"], fn["span"]["end"]
    if not raw.startswith(f"fn {name}(".encode(), start):
        raise ValueError("expected fn name( declaration")
    if callee is None:
        loop = _loop(fn)
        if not loop.get("decreases"):
            raise ValueError("expected a loop with a decreases clause")
        pos = raw.rindex(
            b"decreases",
            loop["invariants"][-1]["span"]["end"],
            loop["decreases"]["span"]["start"],
        )
        edits = [(pos, f"invariant ({invariant})\n        ".encode())]
    else:
        call = _binding(fn, callee)
        if not call["args"]:
            raise ValueError("expected selector arguments")
        edits = [
            (call["callee"]["span"]["start"], b"probe_"),
            (call["args"][-1]["span"]["end"], b", probe"),
        ]
    body = fn["body"]["span"]["start"]
    last = fn["params"][-1]["span"]["end"]
    # Compiler spans are byte offsets, including when comments contain Unicode.
    implementation = raw[body:end]
    for offset, addition in reversed(edits):
        i = offset - body
        implementation = implementation[:i] + addition + implementation[i:]
    clone = (
        raw[start:last].replace(b"fn ", b"fn probe_", 1)
        + b", probe: U64"
        + raw[last:body]
        + f"    ensures ({ensures})\n".encode()
        + implementation
    )
    result = raw + b"\n" + (b"pub " if fn["is_pub"] else b"") + clone + b"\n"
    parsed = _ast(result)
    generated = parsed["items"].pop()
    if generated["name"] != copy or parsed != program:
        raise ValueError("expected only the proof copy to be added")
    _require_copy(fn, generated, callee)
    return result.decode()
