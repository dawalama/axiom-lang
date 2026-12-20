"""Replay the four wrapper-normalized interval drafts without another model call."""

import hashlib
import json
from pathlib import Path
import sys

from run import fix_draft
from verify_artifacts import inspect, compiler_digest


def replay(root, out):
    rows = []
    for name in ("gemma-wrap", "oss-transfer"):
        for ticket in (1, 2):
            original = root / name / "axiom" / str(ticket) / "solution.ax"
            source = original.read_text()
            for repair in (False, True):
                folder = out / name / str(ticket) / ("fix" if repair else "raw")
                folder.mkdir(parents=True)
                body = fix_draft(folder, source) if repair else source
                (folder / "solution.ax").write_text(body)
                status = inspect(folder, None)
                check = json.loads((folder / "check.json").read_text())
                diff = json.loads((folder / "diff.json").read_text())
                if diff["result"].get("spec_approval_required"):
                    raise ValueError(diff)
                if (
                    check["exit_code"] not in (0, 1)
                    or "diagnostics" not in check["result"]
                ):
                    raise ValueError("Incomplete check")
                errors = [
                    d["id"]
                    for d in check["result"]["diagnostics"]
                    if d["severity"] == "error"
                ]
                row = dict(
                    source=hashlib.sha256(source.encode()).hexdigest(),
                    name=name,
                    ticket=ticket,
                    repair=repair,
                    changed=source != body,
                    status=status,
                    diagnostics=sorted(set(errors)),
                    count=len(errors),
                )
                print(name, ticket, repair, status, row["diagnostics"])
                rows.append(row)
    (out / "report.json").write_text(
        json.dumps(dict(compiler=compiler_digest(), rows=rows), indent=2) + "\n"
    )


if __name__ == "__main__":
    replay(Path(sys.argv[1]), Path(sys.argv[2]))
