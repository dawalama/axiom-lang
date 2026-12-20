"""Replay saved Rust submissions. Change only mutability of owned arguments."""

from concurrent.futures import ThreadPoolExecutor
import csv
from pathlib import Path
import sys
import tempfile

from lru_run import check_manifest, evaluate, read, sha
from lru_task import API


def replay(src, suite):
    source = src.read_text()
    header = API["rust"]
    if not source.startswith(header):
        raise ValueError(src)
    control = header.replace("step(values:", "step(mut values:").replace(
        ",order:", ",mut order:"
    )
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        (d / "solution.rs").write_text(control + source[len(header) :])
        g = evaluate(d, "rust", None, int(src.parent.name[1]), suite)
    orig = read(src.parent / "grade.json")
    return dict(
        model=src.parents[2].name,
        turn=src.parent.name,
        sha256=sha(src),
        original_gate=orig["gate"],
        mutable_gate=g["gate"],
        correct=g["gate"] and not any(g["development"] + g["blind"]),
        development_failures=sum(g["development"]) if g["gate"] else None,
        blind_failures=sum(g["blind"]) if g["gate"] else None,
    )


if __name__ == "__main__":
    root = Path(sys.argv[1])
    check_manifest(root)
    suite = read(root / "oracle.json")
    sources = sorted(root.glob("*/rust/s*t*/solution.rs"))
    with ThreadPoolExecutor(3) as pool:
        rows = list(pool.map(lambda src: replay(src, suite), sources))
    with open(sys.argv[2], "w") as f:
        writer = csv.DictWriter(f, rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
