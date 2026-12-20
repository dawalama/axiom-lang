"""Fresh Rust comparison with mutable owned inputs. Never overwrites the pilot."""

import sys
from pathlib import Path
from types import SimpleNamespace
import time
from lru_run import API, LUNA, check_manifest, read, save, work, sha
from lru_report import history


def main(action, base, out):
    if action not in ("generate", "grade", "report") or out.resolve() == base.resolve():
        raise ValueError("Use generate, grade or report and a separate directory")
    m = check_manifest(base)
    API["rust"] = (
        API["rust"]
        .replace("step(values:", "step(mut values:")
        .replace(",order:", ",mut order:")
    )
    out.mkdir(parents=True, exist_ok=True)
    meta = dict(pilot=sha(base / "manifest.json"), header=API["rust"])
    if action == "generate" and not (out / "config.json").exists():
        save(out / "config.json", meta)
    if read(out / "config.json") != meta:
        raise ValueError("control mismatch")
    if action == "report":
        rows = list(history(out, LUNA, "rust", m))
        save(out / "results.json", rows)
        print([(r["ticket"], r["turn"], r["category"]) for r in rows])
        return
    args = SimpleNamespace(out=out, action=action)
    suite = read(base / "oracle.json") if action == "grade" else None
    end = time.monotonic() + 900
    while not work(args, LUNA, "rust", m, suite):
        if time.monotonic() > end:
            raise TimeoutError(action)
        time.sleep(1)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
