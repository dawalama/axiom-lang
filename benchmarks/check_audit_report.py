"""Recompute the model results quoted on the audit page. No upstream code runs here."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
AX = ROOT / "target/debug/axiomc"
SHORTLIST = "shortlist-audit/shortlist.ax"
STATE = "state-audit/states.ax"
PROFILE = "verified-release"


def run(*args):
    return subprocess.check_output([AX, *args], cwd=ROOT, text=True).strip()


def verify(report):
    v = report["verification"]
    if (report["status"] != "ok" or type(v["proved"]) is not int or v["proved"] <= 0
            or any(type(v[k]) is not int or v[k] != 0 for k in ("failed", "unknown"))
            or not isinstance(v["solver"], str) or not v["solver"].strip()):
        raise ValueError(f"Unverified model: {report}")
    return v


def check_publication(page, readme, models, mutation, version):
    total = sum(v["proved"] for v in models.values())
    for path, v in models.items():
        marker = f'data-model="{path}">{v["proved"]}</td>'
        if page.count(marker) != 1:
            raise ValueError(f"Missing or stale proof count for {path}")
    if page.count('data-model="') != len(models):
        raise ValueError("Unexpected model in audit report")
    claims = [f"{total:,} proof obligations verified",
              f"{total:,} obligations with zero failed and zero unknown",
              f"Axiom v{version} with Z3 "]
    for text in claims:
        if text not in page:
            raise ValueError(f"Missing or stale audit page claim: {text}")
    check_mutations(page, readme, models[SHORTLIST], mutation, "four-project")


def check_mutations(page, readme, model, mutation, label):
    n = mutation["mutants_total"]
    if (mutation["status"] != "ok" or mutation["profile"] != PROFILE
            or type(n) is not int or n <= 0 or mutation["mutants_killed"] != n
            or mutation["mutants_survived"] != 0 or mutation["mutants_inconclusive"] != 0
            or mutation["surviving_mutants"] != []):
        raise ValueError(f"Review mutation results: {mutation}")
    if f"{label} model catches {n} of {n} mutations" not in page:
        raise ValueError(f"Missing or stale mutation count for {label}")
    for text in (f'proves {model["proved"]} obligations', f"{n}/{n} killed"):
        if text not in readme:
            raise ValueError(f"Missing or stale {label} README claim: {text}")


def main():
    version = run("--version").removeprefix("axiomc ")
    bench = ROOT / "benchmarks"
    models = {}
    for path in sorted(bench.glob("*-audit/*.ax")):
        name = str(path.relative_to(bench))
        raw = run("check", path, f"--profile={PROFILE}", "--format=json")
        models[name] = dict(verify(json.loads(raw)),
                            sha256=hashlib.sha256(path.read_bytes()).hexdigest())
    mutation = json.loads(run("audit", "--mutations", bench / SHORTLIST,
                              f"--profile={PROFILE}", "--format=json"))
    state_mutation = json.loads(run("audit", "--mutations", bench / STATE,
                                    f"--profile={PROFILE}", "--format=json"))
    page = (ROOT / "docs/audits.html").read_text()
    check_mutations(page, (bench / "state-audit/README.md").read_text(),
                    models[STATE], state_mutation, "state")
    check_publication(page,
                      (bench / "shortlist-audit/README.md").read_text(),
                      models, mutation, version)
    print(json.dumps({"compiler": version, "profile": PROFILE, "models": models,
                      "shortlist_mutations": mutation, "state_mutations": state_mutation,
                      "upstream_executed": False}, indent=2))


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as exc:
        sys.exit(f"{exc}\n{exc.output}")
    except (ValueError, KeyError, TypeError, OSError) as exc:
        sys.exit(f"Audit report check failed: {exc}")
