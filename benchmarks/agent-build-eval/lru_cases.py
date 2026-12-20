"""Freeze the four-ticket LRU pilot. Only the grader reads the private traces."""

import hashlib
import json
from pathlib import Path
import random
import subprocess

BASE = Path(__file__).resolve().parent
PUBLIC = [
    (3, [(2, "a", 0), (1, "a", 0), (1, "b", 1), (2, "a", 0)]),
    (2, [(1, "a", 1), (1, "b", 2), (2, "a", 0), (1, "c", 3), (2, "b", 0)]),
    (2, [(1, "a", 1), (1, "b", 2), (3, "a", 0), (4, "a", 0), (1, "c", 3), (4, "a", 0)]),
    (2, [(1, "a", 1), (1, "b", 2), (1, "a", 3), (1, "c", 4), (5, "a", 0), (6, "", 0)]),
]


def histories(stage, seed):
    rng = random.Random(seed)
    for i in range(48):
        capacity = 1 + i % 5
        keys = ["", "x", "X", "π", "__proto__", "constructor", "9", "a b", "💡"]
        rng.shuffle(keys)
        keys = keys[: capacity + 2]
        present = set()
        ops = []
        for _ in range(18):
            op = rng.choice(
                ([1, 1, 2], [1, 1, 2], [1, 1, 2, 3, 4], [1, 1, 1, 2, 3, 4, 5, 6])[
                    stage - 1
                ]
            )
            k = rng.choice(keys)
            if (
                stage < 4
                and op == 1
                and (k in present or (stage == 1 and len(present) >= capacity))
            ):
                op = 2
            if op == 1:
                present.add(k)
            ops.append((op, k, rng.choice([0, 1, 7, 65535]) if op == 1 else 0))
        yield capacity, ops


def reference(traces):
    root = BASE / "runs/lru-ref/node_modules/lru-cache"
    lock = json.loads((BASE / "lru/package-lock.json").read_text())["packages"][
        "node_modules/lru-cache"
    ]
    installed = json.loads((root.parent / ".package-lock.json").read_text())[
        "packages"
    ]["node_modules/lru-cache"]
    if (
        installed["integrity"] != lock["integrity"]
        or json.loads((root / "package.json").read_text())["version"] != "11.6.0"
    ):
        raise ValueError("Unexpected LRU reference")
    out = subprocess.check_output(
        ["node", BASE / "lru/reference.cjs", root], input=json.dumps(traces), text=True
    )
    return [json.loads(row) for row in out.splitlines()]


def freeze(folder):
    groups = {}
    seen = set()
    for split, seed in (("public", 0), ("development", 19371), ("blind", 917355)):
        for stage in range(1, 5):
            traces = (
                [PUBLIC[stage - 1]]
                if not seed
                else list(histories(stage, seed + stage))
            )
            for t in traces:
                if repr(t) in seen:
                    raise ValueError("repeated trace")
                seen.add(repr(t))
            groups[f"{split}-{stage}"] = traces
    traces = sum(groups.values(), [])
    answers = reference(traces)
    if answers != reference(traces) or len(answers) != len(traces):
        raise ValueError("unstable reference")
    for (_, ops), rows in zip(traces, answers, strict=True):
        if len(ops) != len(rows):
            raise ValueError("incomplete reference")
    expected = [
        ([None, None, None, 0], ["b", "a"]),
        ([None, None, 1, None, None], ["a", "c"]),
        ([None, None, 1, 1, None, 0], ["b", "c"]),
        ([None, None, None, None, 1, None], []),
    ]
    for rows, (replies, order) in zip(answers[:4], expected, strict=True):
        if [x["reply"] for _, x in rows] != replies or rows[-1][1]["order"] != order:
            raise ValueError("hand example differs")
    frozen = {}
    for key, items in groups.items():
        frozen[key] = answers[: len(items)]
        del answers[: len(items)]
    encoded = json.dumps(frozen, separators=(",", ":")).encode()
    path = folder / "oracle.json"
    if path.exists() and path.read_bytes() != encoded:
        raise ValueError("changed oracle")
    path.write_bytes(encoded)
    return hashlib.sha256(encoded).hexdigest()


if __name__ == "__main__":
    print(freeze(BASE / "runs/lru"))
