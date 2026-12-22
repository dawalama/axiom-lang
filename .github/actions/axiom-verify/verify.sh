#!/usr/bin/env bash
set -euo pipefail

AXIOMC="${AXIOMC_BIN:-axiomc}"
PROFILE="${AXIOM_PROFILE:-verified-release}"
BASE_REF="${AXIOM_BASE_REF:-}"
FAIL_ON_SPEC_CHANGE="${AXIOM_FAIL_ON_SPEC_CHANGE:-true}"
MIN_COVERAGE="${AXIOM_MIN_COVERAGE:-}"
FAIL_ON_SURVIVORS="${AXIOM_FAIL_ON_SURVIVORS:-false}"
SUMMARY_FILE="${GITHUB_STEP_SUMMARY:-}"

if [[ ! "${AXIOM_FILES:-}" =~ [^[:space:]] ]]; then
  echo "axiom-verify: AXIOM_FILES is empty" >&2
  exit 2
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

for flag in "$FAIL_ON_SPEC_CHANGE" "$FAIL_ON_SURVIVORS"; do
  if [[ "$flag" != true && "$flag" != false ]]; then
    echo "::error::Expected true or false, got $flag" >&2
    exit 2
  fi
done

if [ -n "$BASE_REF" ]; then
  BASE_COMMIT="$(git rev-parse --verify --end-of-options "${BASE_REF}^{commit}")" || {
    echo "::error::Cannot resolve baseline $BASE_REF" >&2
    exit 2
  }
  mkdir "$TMP_DIR/base"
  git archive "$BASE_COMMIT" | tar -x -C "$TMP_DIR/base"
fi

FAILED=0

append_summary() {
  if [ -n "$SUMMARY_FILE" ]; then
    printf "%s\n" "$1" >> "$SUMMARY_FILE"
  fi
}

append_summary "## Axiom Verification Gate (\`--profile=$PROFILE\`)"
append_summary ""
append_summary "| File | Check | Semantic Diff | Mutation Audit |"
append_summary "| --- | --- | --- | --- |"

for f in $AXIOM_FILES; do
  if [[ "$f" = /* || "/$f/" = */../* || "$f" = -* || ! -f "$f" ]]; then
    echo "::error::Axiom file not found: $f"
    FAILED=1
    continue
  fi

  # 1. Verify file under requested profile
  CHECK_JSON="$TMP_DIR/check.json"
  if "$AXIOMC" check "$f" --profile="$PROFILE" --format=json > "$CHECK_JSON"; then
    PROVED="$(python3 -c 'import json,sys
d=json.load(open(sys.argv[1]))
v=d["verification"]
if d["status"] != "ok" or not v["solver"] or v["failed"] != 0 or v["unknown"] != 0:
    sys.exit("invalid or incomplete verification")
print(v["proved"])' "$CHECK_JSON")"
    CHECK_CELL="PASS ($PROVED proved)"
    echo "PASS check: $f ($PROVED proved)"
  else
    CHECK_CELL="FAIL"
    echo "::error file=$f::Axiom verification failed for $f"
    cat "$CHECK_JSON" >&2
    FAILED=1
  fi

  # 2. Optional semantic diff against base-ref
  DIFF_CELL="—"
  if [ -n "$BASE_REF" ]; then
    BASE_FILE="$TMP_DIR/base/$f"
    ENTRY="$(git --literal-pathspecs ls-tree "$BASE_COMMIT" -- "$f")"
    if [ -n "$ENTRY" ]; then
      if [[ ! -f "$BASE_FILE" || -L "$BASE_FILE" ]]; then
        echo "::error::Cannot extract baseline file $f" >&2
        exit 2
      fi
      DIFF_JSON="$TMP_DIR/diff.json"
      STATUS=0
      "$AXIOMC" diff "$BASE_FILE" "$f" --format=json > "$DIFF_JSON" || STATUS=$?
      BROKEN="$(python3 - "$DIFF_JSON" "$STATUS" <<'PYTHON'
import json, sys
d = json.load(open(sys.argv[1]))
status = int(sys.argv[2])
broken = d["contracts_broken"]
if (d["comparison_complete"] is not True or status not in (0, 1)
        or d["spec_approval_required"] is not (status == 1)
        or not isinstance(broken, list) or bool(broken) != bool(status)
        or any(not item["id"].startswith("AX-COMPAT-") for item in broken)
        or d["contracts_checked"] != d["contracts_preserved"] + len(broken)):
    sys.exit("invalid or incomplete compatibility comparison")
print(len(broken))
PYTHON
)" || {
        echo "::error file=$f::Compatibility comparison failed against $BASE_REF" >&2
        cat "$DIFF_JSON" >&2
        exit 2
      }
      if [ "$STATUS" = 1 ]; then
        DIFF_CELL="APPROVAL REQUIRED ($BROKEN broken)"
        echo "::warning file=$f::Specification change detected against $BASE_REF (spec_approval_required=true)"
        if [ "$FAIL_ON_SPEC_CHANGE" = "true" ]; then
          FAILED=1
        fi
      else
        DIFF_CELL="PRESERVED"
        echo "PASS diff: $f preserves all contracts from $BASE_REF"
      fi
    else
      DIFF_CELL="NEW FILE"
    fi
  fi

  # 3. Optional mutation audit gate
  AUDIT_CELL="—"
  if [ -n "$MIN_COVERAGE" ] || [ "$FAIL_ON_SURVIVORS" = "true" ]; then
    AUDIT_ARGS=(audit --mutations "$f" --profile="$PROFILE" --format=json)
    if [ -n "$MIN_COVERAGE" ]; then
      AUDIT_ARGS+=(--min-coverage="$MIN_COVERAGE")
    fi
    if [ "$FAIL_ON_SURVIVORS" = "true" ]; then
      AUDIT_ARGS+=(--fail-on-survivors)
    fi
    AUDIT_JSON="$TMP_DIR/audit.json"
    if "$AXIOMC" "${AUDIT_ARGS[@]}" > "$AUDIT_JSON"; then
      COUNTS="$(python3 -c 'import json,sys
d=json.load(open(sys.argv[1]))
if d["status"] not in ("ok", "warning") or d["mutants_inconclusive"] != 0 or d["mutants_total"] != d["mutants_killed"] + d["mutants_survived"]:
    sys.exit("invalid or incomplete mutation audit")
p=d["spec_coverage_pct"]
print(d["mutants_killed"], d["mutants_total"], "N/A" if p is None else f"{p:.1f}%", d.get("mutants_skipped", "unknown"))' "$AUDIT_JSON")"
      read -r KILLED TOTAL PCT SKIPPED <<< "$COUNTS"
      SCOPE=""
      if [ "$SKIPPED" = "unknown" ]; then
        SCOPE=", sample scope unknown"
      elif [ "$SKIPPED" != 0 ]; then
        SCOPE=", $SKIPPED skipped"
      fi
      AUDIT_CELL="PASS ($KILLED/$TOTAL, $PCT$SCOPE)"
      echo "PASS audit: $f ($KILLED/$TOTAL killed, $PCT$SCOPE)"
    else
      PCT="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); p=d.get("spec_coverage_pct"); print("N/A" if p is None else f"{p:.1f}%")' "$AUDIT_JSON" 2>/dev/null || echo "FAIL")"
      AUDIT_CELL="FAIL ($PCT)"
      echo "::error file=$f::Mutation audit gate failed for $f ($PCT)"
      FAILED=1
    fi
  fi

  append_summary "| \`$f\` | $CHECK_CELL | $DIFF_CELL | $AUDIT_CELL |"
done

exit "$FAILED"
