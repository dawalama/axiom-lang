"""Diagnostic replay for observed wrapper errors only. Never feed results to generation."""

import hashlib
import json
from pathlib import Path
import shutil
import sys
from intervals import API, grade
from run import save


def wrapper(lang, answer):
    if lang == "python":
        return answer.removeprefix(API[lang])
    if lang == "typescript" and answer.count("}") == answer.count("{") + 1:
        return answer.rstrip().removesuffix("}")
    if lang == "axiom" and answer.startswith("@@\n"):
        body = answer[3:].strip()
        if body.startswith("{") and body.endswith("}"):
            body = body[1:-1]
        return "@@ body\n" + body
    return answer


def replay(root, out):
    out.mkdir(parents=True)
    rows = []
    for lang in API:
        for stage in (1, 2):
            src = root / lang / str(stage)
            dest = out / lang / str(stage)
            dest.mkdir(parents=True)
            for name in ("usage.json", "prompt.txt", "grade.json"):
                shutil.copyfile(src / name, dest / name)
            answer = (src / "answer.txt").read_text()
            raw = json.loads((src / "grade.json").read_text())
            corrected = wrapper(lang, answer)
            (dest / "answer.txt").write_text(corrected)
            if corrected != answer:
                if raw["public"]:
                    raise ValueError("Unexpected public success")
                rerun = grade(dest, lang, stage)
                save(dest / "replay.json", rerun)
                raw["wrapper_replay"] = rerun["status"]
                raw["wrapper_private_failures"] = rerun.get("private_failures")
            result = dest if corrected != answer else src
            if (result / "check.json").exists():
                check = json.loads((result / "check.json").read_text())
                if diagnostics := check["result"]["diagnostics"]:
                    raw["first_diagnostic"] = diagnostics[0]["id"]
            for key in ("prompt", "answer"):
                raw[key + "_sha256"] = hashlib.sha256(
                    (src / (key + ".txt")).read_bytes()
                ).hexdigest()
            rows.append(raw)
            print(
                lang,
                stage,
                raw["status"],
                raw.get("wrapper_replay"),
                raw.get("first_diagnostic"),
            )
    (out / "report.json").write_text(json.dumps(rows, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]), Path(sys.argv[2]))
