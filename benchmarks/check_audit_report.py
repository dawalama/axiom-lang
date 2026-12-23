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
COUNTEREXAMPLE = "rdc-audit/orchestrator_claim_counterexample.ax"
GROW_BOUNDARY = ("grow", "flip `>= -> >` in `base >= limit - base`")


def run(*args):
    return subprocess.check_output([AX, *args], cwd=ROOT, text=True).strip()


def verify(report):
    v = report["verification"]
    if (report["status"] != "ok" or type(v["proved"]) is not int or v["proved"] <= 0
            or any(type(v[k]) is not int or v[k] != 0 for k in ("failed", "unknown"))
            or not isinstance(v["solver"], str) or not v["solver"].strip()):
        raise ValueError(f"Unverified model: {report}")
    return v


def verify_contracts(report):
    counts = verify(report)
    if (report["audit"] != {"mode": "contracts", "unique": None}
            or "contract_only_calls" not in report["verification_manifest"]["proved_statically"]
            or report["public_without_ensures"] != []):
        raise ValueError(f"Missing modular proof or public guarantee: {report}")
    return counts


def check_publication(page, readme, models, mutation, version):
    total = sum(v["proved"] for v in models.values())
    for path, v in models.items():
        marker = f'data-model="{path}">{v["proved"]}</td>'
        if page.count(marker) != 1:
            raise ValueError(f"Missing or stale proof count for {path}")
    if page.count('data-model="') != len(models):
        raise ValueError("Unexpected model in audit report")
    claims = [f"Audits · Axiom v{version}</span>",
              f"<span data-model-count>{len(models)}</span>",
              f"{total:,} proof obligations verified",
              f"{total:,} obligations with zero failed and zero unknown",
              f"Axiom v{version} with Z3 "]
    for text in claims:
        if text not in page:
            raise ValueError(f"Missing or stale audit page claim: {text}")
    check_mutations(page, readme, models[SHORTLIST], mutation, "four-project")


def check_mutations(page, readme, model, mutation, label):
    n = mutation["mutants_total"]
    killed = mutation["mutants_killed"]
    survivors = [(row["function"], row["mutation"]) for row in mutation["surviving_mutants"]]
    expected = [GROW_BOUNDARY] if label == "four-project" and survivors else []
    counts = (n, killed, mutation["mutants_survived"], mutation["mutants_inconclusive"],
              mutation.get("mutants_skipped"))
    if (any(type(x) is not int or x < 0 for x in counts)
            or n == 0 or mutation["profile"] != PROFILE
            or mutation["status"] != ("warning" if expected else "ok")
            or survivors != expected or mutation["mutants_survived"] != len(expected)
            or mutation["mutants_inconclusive"] or mutation["mutants_skipped"]
            or killed + len(expected) != n):
        raise ValueError(f"Review mutation results: {mutation}")
    if label == "state":
        claim = f"XState model kills {killed} of {n} mutations"
        detail = f"kills {killed}/{n} mutants"
    else:
        claim = f"{label} model catches {killed} of {n} mutations"
        detail = f"{killed}/{n} killed"
    if claim not in page:
        raise ValueError(f"Missing or stale mutation count for {label}")
    texts = (f'proves {model["proved"]} obligations', detail)
    for text in texts:
        if text not in readme:
            raise ValueError(f"Missing or stale {label} README claim: {text}")


def check_counterexample(exit_code, report):
    v = report["verification"]
    errors = report["diagnostics"]
    if (exit_code != 1 or report["status"] != "error" or v["failed"] != 1
            or v["unknown"] != 0 or len(errors) != 1 or errors[0]["id"] != "AX-PROOF-001"
            or errors[0]["category"] != "postcondition_violation"):
        raise ValueError("Expected the RDC claim mismatch")
    witness = errors[0]["solver_counterexample"]
    if (not isinstance(witness, dict) or witness.get("Assignment.claimed") != "TaskId::First"
            or witness.get("Assignment.spawned") != "TaskId::Second"
            or witness.get("Assignment.spawn_project") != "Project::Beta"):
        raise ValueError("Missing RDC claim mismatch witness")


def main():
    version = run("--version").removeprefix("axiomc ")
    bench = ROOT / "benchmarks"
    models = {}
    negative = subprocess.run([AX, "check", bench / COUNTEREXAMPLE, f"--profile={PROFILE}",
                               "--format=json"], capture_output=True, text=True)
    check_counterexample(negative.returncode, json.loads(negative.stdout))
    for path in sorted(bench.glob("*-audit/*.ax")):
        name = str(path.relative_to(bench))
        if name == COUNTEREXAMPLE:
            continue
        raw = run("check", path, f"--profile={PROFILE}", "--format=json")
        modular = run("audit", "--contracts", path, f"--profile={PROFILE}", "--format=json")
        models[name] = dict(verify(json.loads(raw)),
                            contract_audit=verify_contracts(json.loads(modular)),
                            sha256=hashlib.sha256(path.read_bytes()).hexdigest())
    mutation = json.loads(run("audit", "--mutations", "--limit=1000", bench / SHORTLIST,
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
