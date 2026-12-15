#!/usr/bin/env bash
set -euo pipefail

AXIOMC="${AXIOMC_BIN:-axiomc}"
PROFILE="${AXIOM_PROFILE:-verified-release}"
BASE_REF="${AXIOM_BASE_REF:-}"
FAIL_ON_SPEC_CHANGE="${AXIOM_FAIL_ON_SPEC_CHANGE:-true}"
MIN_COVERAGE="${AXIOM_MIN_COVERAGE:-}"
FAIL_ON_SURVIVORS="${AXIOM_FAIL_ON_SURVIVORS:-false}"
SUMMARY_FILE="${GITHUB_STEP_SUMMARY:-}"

if [ -z "${AXIOM_FILES:-}" ]; then
  echo "axiom-verify: AXIOM_FILES is empty" >&2
  exit 2
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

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
  if [ ! -f "$f" ]; then
    echo "::error::Axiom file not found: $f"
    FAILED=1
    continue
  fi

  # 1. Verify file under requested profile
  CHECK_JSON="$TMP_DIR/check.json"
  if "$AXIOMC" check "$f" --profile="$PROFILE" --format=json > "$CHECK_JSON"; then
    PROVED="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print((d.get("verification") or {}).get("proved", 0))' "$CHECK_JSON")"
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
    BASE_FILE="$TMP_DIR/base_$(basename "$f")"
    if git show "${BASE_REF}:${f}" > "$BASE_FILE" 2>/dev/null; then
      DIFF_JSON="$TMP_DIR/diff.json"
      "$AXIOMC" diff "$BASE_FILE" "$f" --format=json > "$DIFF_JSON" || true
      APPROVAL="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("true" if d.get("spec_approval_required") else "false")' "$DIFF_JSON")"
      BROKEN="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(len(d.get("contracts_broken", [])))' "$DIFF_JSON")"
      if [ "$APPROVAL" = "true" ]; then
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
      PCT="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); p=d.get("spec_coverage_pct"); print("N/A" if p is None else f"{p:.1f}%")' "$AUDIT_JSON")"
      KILLED="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d.get("mutants_killed", 0))' "$AUDIT_JSON")"
      TOTAL="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d.get("mutants_total", 0))' "$AUDIT_JSON")"
      AUDIT_CELL="PASS ($KILLED/$TOTAL, $PCT)"
      echo "PASS audit: $f ($KILLED/$TOTAL killed, $PCT)"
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
