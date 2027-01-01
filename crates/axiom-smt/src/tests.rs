use super::*;
use axiom_parser::parse;

fn verify_source(source: &str) -> VerifyResult {
    verify_source_with(source, VerifyOptions::default())
}

fn verify_source_with(source: &str, options: VerifyOptions) -> VerifyResult {
    let parsed = parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "unexpected parse errors: {:?}",
        parsed.diagnostics
    );
    let typed = axiom_types::check(&parsed.program);
    assert!(
        !typed.has_errors(),
        "unexpected type errors: {:?}",
        typed.diagnostics
    );
    verify(&parsed.program, &typed.program, &typed.expr_types, &options)
}

#[test]
fn checks_assertions_extractions_and_spec_cycles() {
    if skip_without_z3() {
        return;
    }
    for (src, id) in [
            ("fn f(x: U64) -> U64 ensures (result == 1) { assert(false); return x; }", "AX-PROOF-011"),
            ("type T = U64 where (valid(self)); fn valid(x: T) -> Bool { return true; }", "AX-PROOF-010"),
            ("fn f(x: Option[U64]) -> U64 { return unwrap_some(x); }", "AX-PROOF-012"),
            ("fn f(x: Result[U64, Str]) -> U64 { return unwrap_ok(x); }", "AX-PROOF-012"),
            ("fn f(x: U64) -> Bool requires (g(x)) { return true; } fn g(x: U64) -> Bool ensures (f(x)) { return true; }", "AX-PROOF-010"),
        ] {
            let r = verify_source(src);
            assert!(r.diagnostics.iter().any(|d| d.id == id), "{src}: {:?}", r.diagnostics);
        }
    let r = verify_source("fn f(x: Option[U64]) -> U64 requires (is_some(x)) { assert(is_some(x)); return unwrap_some(x); }");
    assert!(!r.has_errors(), "{:?}", r.diagnostics);
}

#[test]
fn for_loop_exits_do_not_restore_old_assignments() {
    if skip_without_z3() {
        return;
    }
    for jump in ["break", "continue"] {
        let source = format!(
            "fn f(xs: List[U64]) -> U64 ensures (result == 0) {{
                let n: U64 = 0;
                for x in (xs) {{ n = 1; {jump}; }}
                return n;
            }}"
        );
        let result = verify_source(&source);
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{jump}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn missing_semantic_data_fails_closed() {
    if skip_without_z3() {
        return;
    }
    let p = parse("fn f(x: U64) -> U64 { return x; }").program;
    let typed = axiom_types::check(&p);
    for checked in [&typed.program, &CheckedProgram::default()] {
        let r = verify(&p, checked, &BTreeMap::new(), &VerifyOptions::default());
        assert!(r.diagnostics.iter().any(|d| d.id == "AX-SMT-005"));
    }
}

fn skip_without_z3() -> bool {
    if z3_version().is_none() {
        eprintln!("z3 not installed; skipping");
        return true;
    }
    false
}

#[test]
fn proves_clamp_postconditions() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn clamp(x: I64) -> I64 ensures (result >= 0) ensures (result <= 10) {
    if (x < 0) {
        return 0;
    } else {
        if (x > 10) {
            return 10;
        } else {
            return x;
        }
    }
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    assert!(result.proved >= 6, "proved: {}", result.proved);
}

#[test]
fn catches_failed_postcondition_with_counterexample() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source("fn bad(x: I64) -> I64 ensures (result > 0) { return x; }");
    assert!(result.has_errors(), "{:?}", result.diagnostics);
    let diag = result
        .diagnostics
        .iter()
        .find(|d| d.id == "AX-PROOF-001")
        .expect("expected AX-PROOF-001");
    assert_eq!(
        diag.suggested_fix_kind.as_deref(),
        Some("fix_body_or_strengthen_callee_ensures")
    );
    let model = diag.solver_counterexample.as_ref().expect("counterexample");
    assert!(model.get("x").is_some(), "model: {model}");
}

#[test]
fn verified_release_proves_empty_list_length() {
    let options = VerifyOptions {
        prove_overflow: true,
        strict_termination: true,
        ..VerifyOptions::default()
    };
    let result = verify_source_with(
        "fn f() -> List[U64] ensures (list_len(result) == 0) { let empty: List[U64] = list_new(); return empty; }",
        options,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn catches_unproven_precondition() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn need_pos(x: I64) -> I64 requires (x > 0) { return x; }
fn caller(y: I64) -> I64 { return need_pos(y); }
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-002"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn proves_precondition_with_guard() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn need_pos(x: I64) -> I64 requires (x > 0) { return x; }
fn caller(y: I64) -> I64 {
    if (y > 0) {
        return need_pos(y);
    } else {
        return 0;
    }
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn catches_division_by_zero() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source("fn divide(a: I64, b: I64) -> I64 { return a / b; }");
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-003"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn proves_safe_divide_from_prd() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn safe_divide(a: I64, b: I64) -> I64
    requires (b != 0)
    ensures (result * b <= a)
{
    return a / b;
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn rejects_empty_title_refinement() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);
fn make() -> Title { return ""; }
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn accepts_valid_title_refinement() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);
fn make() -> Title { return "hello"; }
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn assumes_refinement_when_matching_payload() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
type Title = Str where (utf8_len(self) >= 1);
fn extract(r: Result[Title, Str]) -> Str ensures (utf8_len(result) >= 0) {
    match (r) {
        Ok(t) => { return t; },
        Err(e) => { return e; },
    }
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn proves_terminating_loop_metric() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn count(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) decreases (n - i) {
        i = i + 1;
    }
    return i;
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    assert!(result.proved >= 2, "proved: {}", result.proved);
}

#[test]
fn catches_non_decreasing_metric() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn spin(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) decreases (i) {
        i = i + 1;
    }
    return i;
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-TERM-003"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn flag_exit_may_leave_the_metric_unchanged() {
    if skip_without_z3() {
        return;
    }
    let source = r#"
fn scan(n: U64, halt: Bool) -> U64 {
    let i: U64 = 0;
    let stop: Bool = false;
    while (i < n and not stop) invariant (i <= n) decreases (n - i) {
        if (halt) {
            stop = true;
        } else {
            i = i + 1;
        }
    }
    return i;
}
"#;
    let options = VerifyOptions {
        prove_overflow: true,
        strict_termination: true,
        ..VerifyOptions::default()
    };
    let result = verify_source_with(source, options);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn stalled_body_still_fails_termination() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn spin(n: U64) -> U64 {
    let i: U64 = 0;
    let stop: Bool = false;
    while (i < n) invariant (i <= n) decreases (n - i) {
        if (stop) {
            i = i + 1;
        } else {
            stop = true;
        }
    }
    return i;
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-TERM-003"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn reports_the_failed_conjunct_on_its_own() {
    if skip_without_z3() {
        return;
    }
    let failed =
        verify_source("fn f(x: U64) -> U64 ensures (result == x and result == 0) { return x; }");
    let posts: Vec<_> = failed
        .diagnostics
        .iter()
        .filter(|d| d.id == "AX-PROOF-001")
        .collect();
    assert_eq!(posts.len(), 1, "{:?}", failed.diagnostics);
    assert!(
        posts[0].message.contains("result == 0"),
        "{:?}",
        posts[0].message
    );
    assert!(
        !posts[0].message.contains(" and "),
        "{:?}",
        posts[0].message
    );

    let proved =
        verify_source("fn g(x: U64) -> U64 ensures (result == x and result >= 0) { return x; }");
    assert!(!proved.has_errors(), "{:?}", proved.diagnostics);

    let caller = verify_source(
        r#"
fn need(x: U64) -> U64 requires (x > 1 and x < 3) { return x; }
fn caller() -> U64 { return need(1); }
"#,
    );
    let pres: Vec<_> = caller
        .diagnostics
        .iter()
        .filter(|d| d.id == "AX-PROOF-002")
        .collect();
    assert_eq!(pres.len(), 1, "{:?}", caller.diagnostics);
    assert!(pres[0].message.contains("x > 1"), "{:?}", pres[0].message);
    assert!(!pres[0].message.contains(" and "), "{:?}", pres[0].message);
}

#[test]
fn strict_termination_requires_metric() {
    if skip_without_z3() {
        return;
    }
    let source = r#"
fn count(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) { i = i + 1; }
    return i;
}
"#;
    let lenient = verify_source(source);
    assert!(
        !lenient.diagnostics.iter().any(|d| d.id == "AX-TERM-001"),
        "{:?}",
        lenient.diagnostics
    );
    let strict = verify_source_with(
        source,
        VerifyOptions {
            strict_termination: true,
            ..VerifyOptions::default()
        },
    );
    assert!(
        strict.diagnostics.iter().any(|d| d.id == "AX-TERM-001"),
        "{:?}",
        strict.diagnostics
    );
}

#[test]
fn catches_refinement_violation_on_assignment() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
type Positive = I64 where (self > 0);
fn f() -> I64 {
    let x: Positive = 1;
    x = -5;
    return 0;
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn catches_refinement_violation_at_call_site() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
type Positive = I64 where (self > 0);
fn need(x: Positive) -> I64 { return x; }
fn caller(y: I64) -> I64 { return need(y); }
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn proves_call_site_refinement_with_guard() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
type Positive = I64 where (self > 0);
fn need(x: Positive) -> I64 { return x; }
fn caller(y: I64) -> I64 {
    if (y > 0) { return need(y); } else { return 0; }
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn does_not_assume_negated_condition_after_non_returning_if() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn f(x: I64) -> I64 ensures (result <= 0) {
    if (x > 0) {
        let y: I64 = x;
    }
    return x;
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn checks_loop_body_for_arbitrary_iterations() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn f(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) decreases (n - i) {
        let d: U64 = 10 / (i - 1);
        i = i + 1;
    }
    return i;
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-003"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn catches_unproven_index_bounds() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source("fn f(items: List[U64], i: U64) -> U64 { return items[i]; }");
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-005"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn proves_guarded_index_bounds() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn f(items: List[U64], i: U64) -> U64 {
    if (i < list_len(items)) {
        return items[i];
    } else {
        return 0;
    }
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn utf8_len_counts_bytes() {
    if skip_without_z3() {
        return;
    }
    // "éé" is 2 characters but 4 UTF-8 bytes.
    let result = verify_source(
        r#"
type Short = Str where (utf8_len(self) <= 2);
fn f() -> Short { return "éé"; }
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
        "{:?}",
        result.diagnostics
    );
    let ok = verify_source(
        r#"
type Short = Str where (utf8_len(self) <= 2);
fn f() -> Short { return "ab"; }
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
}

#[test]
fn proves_postcondition_after_if_else_reassignment() {
    if skip_without_z3() {
        return;
    }
    // Regression test from LLM eval: reassigning a local variable across
    // if/else branches must preserve path precision via SMT `(ite ...)`.
    let result = verify_source(
        r#"
fn compute_quota(max_requests: U64, current_count: U64) -> U64
    ensures (result <= max_requests)
{
    let remaining: U64 = 0;
    if (current_count < max_requests) {
        remaining = max_requests - current_count;
    } else {
        remaining = 0;
    }
    return remaining;
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn catches_vacuous_contradictory_preconditions() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn impossible(x: I64) -> I64
    requires (x > 10)
    requires (x < 5)
    ensures (result == 999)
{
    return x;
}
"#,
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-SPEC-001"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn prove_overflow_catches_and_proves_bounds() {
    if skip_without_z3() {
        return;
    }
    let run_with_overflow = |src: &str| {
        let parsed = parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        verify(
            &parsed.program,
            &typed.program,
            &typed.expr_types,
            &VerifyOptions {
                prove_overflow: true,
                ..VerifyOptions::default()
            },
        )
    };
    let bad = run_with_overflow("fn inc(x: U64) -> U64 { return x + 1; }");
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
        "{:?}",
        bad.diagnostics
    );
    let good = run_with_overflow("fn inc(x: U64) -> U64 requires (x < 1000) { return x + 1; }");
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
}

#[test]
fn compatibility_distinguishes_reviewed_and_weakened_baselines() {
    if skip_without_z3() {
        return;
    }
    let reviewed = "pub fn keep(x: Bool) -> Bool ensures (result == x) {return x;}";
    let weakened = "pub fn keep(x: Bool) -> Bool ensures (true) {return x;}";
    let regressed = "pub fn keep(x: Bool) -> Bool ensures (result == false) {return false;}";
    for source in [reviewed, weakened, regressed] {
        assert!(!verify_source(source).has_errors());
    }
    assert_eq!(check_compat_sources(reviewed, weakened).failed, 1);
    let adjacent = check_compat_sources(weakened, regressed);
    assert_eq!(adjacent.proved, 2);
    assert!(!adjacent.has_errors());
    let anchored = check_compat_sources(reviewed, regressed);
    assert_eq!(anchored.failed, 1);
    let d = &anchored.diagnostics[0];
    assert_eq!(d.id, "AX-COMPAT-005");
    assert_eq!(
        d.solver_counterexample.as_ref().unwrap()["contract_example"],
        serde_json::json!({"inputs":{"x":true},"allowed_result":false,"violated_old_ensures":[1]})
    );
}

#[test]
fn compatibility_examples_separate_inputs_from_allowed_outputs() {
    if skip_without_z3() {
        return;
    }
    let base = r#"
        struct Flag { on: Bool }
        pub fn pick(a: Flag, b: Flag) -> Flag
            requires (a.on and not b.on)
            ensures (result.on == a.on)
            ensures (not b.on)
        {return a;}
    "#;
    // The unchanged body never produces this output. The edited contract permits it.
    let head = base.replace("result.on == a.on", "true");
    let report = check_compat_sources(base, &head);
    assert_eq!(report.failed, 1);
    let d = &report.diagnostics[0];
    assert_eq!(d.id, "AX-COMPAT-005");
    assert_eq!(
        d.solver_counterexample.as_ref().unwrap()["contract_example"],
        serde_json::json!({"inputs":{"a":{"on":true},"b":{"on":false}},
            "allowed_result":{"on":false},"violated_old_ensures":[1]})
    );
    assert!(d.to_string().contains("Violated baseline ensures: #1"));

    let base = "pub fn limited(x: U64) -> U64 requires (x <= 10) {return x;}";
    let head = "pub fn limited(amount: U64) -> U64 requires (amount <= 10) requires (amount < 10) {return amount;}";
    let report = check_compat_sources(base, head);
    assert_eq!(report.failed, 1);
    let d = &report.diagnostics[0];
    assert_eq!(d.id, "AX-COMPAT-004");
    assert_eq!(
        d.solver_counterexample.as_ref().unwrap()["contract_example"],
        serde_json::json!({"inputs":{"x":10},"violated_new_requires":[2]})
    );
    assert!(d.to_string().contains("Violated new requires: #2"));
}

#[test]
fn check_compat_blocks_agent_gaming_and_allows_valid_refactors() {
    if skip_without_z3() {
        return;
    }
    let spec = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct <= 100)
    ensures (result <= price)
{
    return (price * (100 - pct)) / 100;
}
"#;
    // Gaming attempt 1: agent tightens precondition to pct == 0.
    let tightened = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct == 0)
    ensures (result <= price)
{
    return price;
}
"#;
    let r1 = check_compat_sources(spec, tightened);
    assert!(
        r1.diagnostics.iter().any(|d| d.id == "AX-COMPAT-004"),
        "{:?}",
        r1.diagnostics
    );

    // Gaming attempt 2: agent weakens postcondition.
    let weakened = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct <= 100)
{
    return price;
}
"#;
    let r2 = check_compat_sources(spec, weakened);
    assert!(
        r2.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
        "{:?}",
        r2.diagnostics
    );

    // Gaming attempt 3: agent adds an unauthorized Logger capability.
    let escalated = r#"
fn discount(price: U64, pct: U64, cap log: Logger) -> U64
    requires (pct <= 100)
    ensures (result <= price)
{
    log("sneaky");
    return (price * (100 - pct)) / 100;
}
"#;
    let r3 = check_compat_sources(spec, escalated);
    assert!(
        r3.diagnostics.iter().any(|d| d.id == "AX-COMPAT-003"),
        "{:?}",
        r3.diagnostics
    );

    // Valid refactor: same precondition, stronger postcondition.
    let valid = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct <= 100)
    ensures (result <= price)
    ensures (result >= 0)
{
    let off: U64 = (price * pct) / 100;
    return price - off;
}
"#;
    let r4 = check_compat_sources(spec, valid);
    assert!(!r4.has_errors(), "{:?}", r4.diagnostics);
}

#[test]
fn proves_loop_invariant_and_postcondition() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
fn count_to(n: U64) -> U64
    ensures (result == n)
{
    let i: U64 = 0;
    while (i < n) invariant (i <= n) decreases (n - i) {
        i = i + 1;
    }
    return i;
}
"#,
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn catches_broken_loop_invariant_entry_and_preservation() {
    if skip_without_z3() {
        return;
    }
    let bad_entry = verify_source(
        r#"
fn f(n: U64) -> U64 {
    let i: U64 = 5;
    while (i < n) invariant (i <= n) decreases (n - i) {
        i = i + 1;
    }
    return i;
}
"#,
    );
    assert!(
        bad_entry.diagnostics.iter().any(|d| d.id == "AX-PROOF-007"),
        "{:?}",
        bad_entry.diagnostics
    );

    let bad_step = verify_source(
        r#"
fn f(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) invariant (i <= n) decreases (n - i) {
        i = i + 2;
    }
    return i;
}
"#,
    );
    assert!(
        bad_step.diagnostics.iter().any(|d| d.id == "AX-PROOF-008"),
        "{:?}",
        bad_step.diagnostics
    );
}

#[test]
fn warns_on_trivial_tautological_postcondition() {
    if skip_without_z3() {
        return;
    }
    // `result >= 0` is always true for any U64 regardless of body.
    let result = verify_source("fn f(x: U64) -> U64 ensures (result >= 0) { return x; }");
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-SPEC-002"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn tcb_mutation_suite_catches_all_injected_bugs() {
    if skip_without_z3() {
        return;
    }
    let mutants: &[(&str, &str)] = &[
            (
                "broken conservation of funds",
                "fn t(a: U64, b: U64, x: U64) -> U64 requires (x <= a) ensures (result + (b + x) == a + b) { return a - x + 1; }",
            ),
            (
                "missing zero-divisor guard",
                "fn d(a: I64, b: I64) -> I64 { return a / b; }",
            ),
            (
                "off-by-one index bounds",
                "fn g(b: Bytes, i: U64) -> U8 requires (i <= bytes_len(b)) { return b[i]; }",
            ),
            (
                "non-decreasing loop metric",
                "fn l(n: U64) -> U64 { let i: U64 = 0; while (i < n) decreases (n - i) { i = i; } return i; }",
            ),
            (
                "refinement violated on reassign",
                "type Pos = I64 where (self > 0); fn p() -> Pos { let x: Pos = 1; x = 0; return x; }",
            ),
            (
                "wrong clamp upper bound",
                "fn c(x: I64) -> I64 ensures (result <= 10) { if (x > 11) { return 10; } else { return x; } }",
            ),
        ];
    for (label, code) in mutants {
        let res = verify_source(code);
        assert!(
            res.has_errors(),
            "TCB mutation `{label}` escaped verifier! diagnostics: {:?}",
            res.diagnostics
        );
    }
}

#[test]
fn short_circuit_and_or_guards_div_and_overflow() {
    if skip_without_z3() {
        return;
    }
    let code = r#"
fn safe_checks(a: U64, b: U64, x: U64, y: U64) -> Bool {
    if (b != 0 and a / b > 2) {
        return true;
    }
    if (x >= y and x - y > 0) {
        return true;
    }
    if (x < y or x - y == 0) {
        return false;
    }
    return true;
}
"#;
    let parsed = parse(code);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let typed = axiom_types::check(&parsed.program);
    assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
    let res = verify(
        &parsed.program,
        &typed.program,
        &typed.expr_types,
        &VerifyOptions {
            prove_overflow: true,
            ..VerifyOptions::default()
        },
    );
    assert!(!res.has_errors(), "{:?}", res.diagnostics);
}

#[test]
fn callee_spec_with_disjunctive_sub_does_not_emit_spurious_overflow() {
    if skip_without_z3() {
        return;
    }
    let code = r#"
type Money = U64 where (self <= 1000000000);

fn apply_coupon(sub: Money, coupon: Money) -> Money
    ensures (coupon < sub or result == 0)
    ensures (coupon >= sub or result == sub - coupon)
{
    if (coupon >= sub) {
        return 0;
    } else {
        return sub - coupon;
    }
}

fn caller(sub: Money, coupon: Money) -> Money
    ensures (result <= sub)
{
    return apply_coupon(sub, coupon);
}
"#;
    let parsed = parse(code);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let typed = axiom_types::check(&parsed.program);
    assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
    let res = verify(
        &parsed.program,
        &typed.program,
        &typed.expr_types,
        &VerifyOptions {
            prove_overflow: true,
            ..VerifyOptions::default()
        },
    );
    assert!(!res.has_errors(), "{:?}", res.diagnostics);
}

#[test]
fn struct_field_assumes_unsigned_base_bounds() {
    if skip_without_z3() {
        return;
    }
    let code = r#"
type Money = U64 where (self <= 1000000000);
type Qty = U64 where (self >= 1 and self <= 10000);

struct Order {
    unit_cents: Money,
    qty: Qty,
}

fn order_total(o: Order) -> U64
    ensures (result == o.unit_cents * o.qty)
{
    return o.unit_cents * o.qty;
}
"#;
    let parsed = parse(code);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let typed = axiom_types::check(&parsed.program);
    assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
    let res = verify(
        &parsed.program,
        &typed.program,
        &typed.expr_types,
        &VerifyOptions {
            prove_overflow: true,
            ..VerifyOptions::default()
        },
    );
    assert!(!res.has_errors(), "{:?}", res.diagnostics);
}

#[test]
fn struct_invariant_proved_and_rejected() {
    if skip_without_z3() {
        return;
    }
    let ok = verify_source(
        r#"
struct Range {
    lo: U64,
    hi: U64,
} invariant (self.lo <= self.hi)

fn make_range(a: U64, b: U64) -> Range {
    if (a <= b) {
        return Range { lo: a, hi: b };
    } else {
        return Range { lo: b, hi: a };
    }
}

fn span_len(r: Range) -> U64
    ensures (result + r.lo == r.hi)
{
    return r.hi - r.lo;
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

    let bad = verify_source(
        r#"
struct Range {
    lo: U64,
    hi: U64,
} invariant (self.lo <= self.hi)

fn bad_range(a: U64, b: U64) -> Range {
    return Range { lo: a, hi: b };
}
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-009"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn result_payload_specs_proved_and_rejected() {
    if skip_without_z3() {
        return;
    }
    let ok = verify_source(
        r#"
fn safe_sub(a: U64, b: U64) -> Result[U64, Str]
    ensures (b <= a or is_err(result))
    ensures (b > a or is_ok(result))
    ensures (not is_ok(result) or unwrap_ok(result) == a - b)
{
    if (b > a) {
        return Err("underflow");
    }
    return Ok(a - b);
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

    let bad = verify_source(
        r#"
fn buggy_sub(a: U64, b: U64) -> Result[U64, Str]
    ensures (not is_ok(result) or unwrap_ok(result) == a - b)
{
    if (b > a) {
        return Err("underflow");
    }
    return Ok(a);
}
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn string_literal_equality_and_distinctness() {
    if skip_without_z3() {
        return;
    }
    let ok = verify_source(
        r#"
fn lookup_rate(code: Str) -> Result[U64, Str]
    ensures (code != "US-CA" or (is_ok(result) and unwrap_ok(result) == 825))
    ensures (code != "US-OR" or (is_ok(result) and unwrap_ok(result) == 0))
    ensures ((code == "US-CA" or code == "US-OR") or is_err(result))
{
    if (code == "US-CA") {
        return Ok(825);
    } else if (code == "US-OR") {
        return Ok(0);
    } else {
        return Err("unsupported");
    }
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

    let bad = verify_source(
        r#"
fn buggy_rate(code: Str) -> Result[U64, Str]
    ensures (code != "US-CA" or (is_ok(result) and unwrap_ok(result) == 825))
{
    if (code == "US-CA") {
        return Ok(0);
    } else {
        return Err("unsupported");
    }
}
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn map_array_theory_proves_membership_get_and_idempotency() {
    if skip_without_z3() {
        return;
    }
    let ok = verify_source(
        r#"
fn record_once(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (map_contains(seen, key) or is_ok(result))
    ensures (not is_ok(result) or map_contains(unwrap_ok(result), key))
    ensures (not is_ok(result) or is_some(map_get(unwrap_ok(result), key)))
    ensures (not is_ok(result) or unwrap_some(map_get(unwrap_ok(result), key)) == amount)
    ensures (not is_ok(result) or map_len(unwrap_ok(result)) == map_len(seen) + 1)
{
    if (map_contains(seen, key)) {
        return Err("duplicate");
    }
    return Ok(map_insert(seen, key, amount));
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

    let bad = verify_source(
        r#"
fn buggy_record(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (not is_ok(result) or map_contains(unwrap_ok(result), key))
{
    return Ok(seen);
}
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn map_frame_condition_rejects_corrupting_other_entries() {
    if skip_without_z3() {
        return;
    }
    let ok = verify_source(
        r#"
fn record_exact(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (map_contains(seen, key) or is_ok(result))
    ensures (not is_ok(result) or unwrap_ok(result) == map_insert(seen, key, amount))
{
    if (map_contains(seen, key)) {
        return Err("duplicate");
    }
    return Ok(map_insert(seen, key, amount));
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

    let corrupt = verify_source(
        r#"
fn record_corrupt(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (not is_ok(result) or unwrap_ok(result) == map_insert(seen, key, amount))
{
    if (map_contains(seen, key)) {
        return Err("duplicate");
    }
    let tampered: Map[Str, U64] = map_insert(seen, "old_refund", 0);
    return Ok(map_insert(tampered, key, amount));
}
"#,
    );
    assert!(
        corrupt.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        corrupt.diagnostics
    );
}

#[test]
fn soundness_probe_break_cannot_bypass_postcondition() {
    if z3_version().is_none() {
        return;
    }
    // Probe p2_break: setting x = 100 and breaking must NOT verify `result <= 10`.
    let bad_no_inv = verify_source(
        r#"
fn p2_break(flag: Bool) -> U64
    ensures (result <= 10)
{
    let x: U64 = 0;
    while (x < 10) decreases (10 - x) {
        if (flag) {
            x = 100;
            break;
        }
        x = x + 1;
    }
    return x;
}
"#,
    );
    assert!(
        bad_no_inv
            .diagnostics
            .iter()
            .any(|d| d.id == "AX-PROOF-001"),
        "break without invariant must not prove result <= 10: {:?}",
        bad_no_inv.diagnostics
    );

    // Even with invariant(x <= 10), breaking after x = 100 must fail AX-PROOF-008.
    let bad_with_inv = verify_source(
        r#"
fn p2_break_inv(flag: Bool) -> U64
    ensures (result <= 10)
{
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        if (flag) {
            x = 100;
            break;
        }
        x = x + 1;
    }
    return x;
}
"#,
    );
    assert!(
        bad_with_inv
            .diagnostics
            .iter()
            .any(|d| d.id == "AX-PROOF-008"),
        "break violating invariant must fail AX-PROOF-008: {:?}",
        bad_with_inv.diagnostics
    );

    // Valid early break that preserves invariant must pass, while NOT assuming ¬cond (x == 10).
    let valid_break = verify_source(
        r#"
fn valid_early_break(flag: Bool) -> U64
    ensures (result <= 10)
{
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        if (flag) {
            break;
        }
        x = x + 1;
    }
    return x;
}
"#,
    );
    assert!(!valid_break.has_errors(), "{:?}", valid_break.diagnostics);
}

#[test]
fn soundness_probe_continue_must_preserve_invariant_and_decrease() {
    if z3_version().is_none() {
        return;
    }
    // Probe p3b_continue: continuing without decreasing must fail AX-TERM-003.
    let hangs = verify_source(
        r#"
fn p3b_continue(flag: Bool) -> U64 {
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        if (flag) {
            continue;
        }
        x = x + 1;
    }
    return x;
}
"#,
    );
    assert!(
        hangs.diagnostics.iter().any(|d| d.id == "AX-TERM-003"),
        "non-decreasing continue must fail AX-TERM-003: {:?}",
        hangs.diagnostics
    );

    // Continuing after advancing x (strictly decreasing) must pass.
    let valid = verify_source(
        r#"
fn valid_continue(flag: Bool) -> U64
    ensures (result == 10)
{
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        x = x + 1;
        if (flag) {
            continue;
        }
    }
    return x;
}
"#,
    );
    assert!(!valid.has_errors(), "{:?}", valid.diagnostics);
}

#[test]
fn soundness_probe_recursion_and_contradictory_ensures_rejected() {
    if z3_version().is_none() {
        return;
    }
    // Probe p4_recursion: self-recursive function claiming contradictory ensures.
    let rec = verify_source(
        r#"
fn p4_rec(x: I64) -> I64
    ensures (result == x + 1)
    ensures (result == 7)
{
    return p4_rec(x);
}
"#,
    );
    assert!(
        rec.diagnostics.iter().any(|d| d.id == "AX-PROOF-010"),
        "recursive function must be rejected with AX-PROOF-010: {:?}",
        rec.diagnostics
    );

    // Mutual recursion must also be rejected.
    let mutual = verify_source(
        r#"
fn even(n: U64) -> Bool {
    if (n == 0) { return true; }
    return odd(n - 1);
}
fn odd(n: U64) -> Bool {
    if (n == 0) { return false; }
    return even(n - 1);
}
"#,
    );
    assert!(
        mutual.diagnostics.iter().any(|d| d.id == "AX-PROOF-010"),
        "mutual recursion must be rejected with AX-PROOF-010: {:?}",
        mutual.diagnostics
    );

    // Contradictory ensures on a non-recursive function must fail AX-SPEC-003.
    let contra = verify_source(
        r#"
fn impossible(x: I64) -> I64
    ensures (result > 10)
    ensures (result < 5)
{
    return x;
}
"#,
    );
    assert!(
        contra.diagnostics.iter().any(|d| d.id == "AX-SPEC-003"),
        "contradictory ensures must fail AX-SPEC-003: {:?}",
        contra.diagnostics
    );
}

#[test]
fn soundness_probe_f64_rejected_in_specs_and_uninterpreted_in_body() {
    if z3_version().is_none() {
        return;
    }
    // Direct F64 in ensures must be rejected with AX-SMT-004.
    let in_spec = verify_source(
        r#"
fn bad_float_spec() -> F64
    ensures (result == 0.3)
{
    return 0.1 + 0.2;
}
"#,
    );
    assert!(
        in_spec.diagnostics.iter().any(|d| d.id == "AX-SMT-004"),
        "F64 in ensures must fail AX-SMT-004: {:?}",
        in_spec.diagnostics
    );

    // Indirect F64 comparison in body must NOT prove `0.1 + 0.2 == 0.3`.
    let indirect = verify_source(
        r#"
fn sneak_float() -> U64
    ensures (result == 1)
{
    if (0.1 + 0.2 == 0.3) {
        return 1;
    } else {
        return 2;
    }
}
"#,
    );
    assert!(
        indirect.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "F64 comparison must be uninterpreted and not prove 0.1 + 0.2 == 0.3: {:?}",
        indirect.diagnostics
    );
}

#[test]
fn soundness_probe_i64_min_div_rem_neg_overflow() {
    if z3_version().is_none() {
        return;
    }
    let check_strict = |src: &str| {
        let parsed = axiom_parser::parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        verify(
            &parsed.program,
            &typed.program,
            &typed.expr_types,
            &VerifyOptions {
                prove_overflow: true,
                strict_termination: true,
                require_solver: true,
                ..VerifyOptions::default()
            },
        )
    };

    let bad_div = check_strict(
        r#"
fn div_i64(a: I64, b: I64) -> I64
    requires (b != 0)
{
    return a / b;
}
"#,
    );
    assert!(
        bad_div.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
        "I64::MIN / -1 must fail AX-PROOF-006: {:?}",
        bad_div.diagnostics
    );

    let bad_rem = check_strict(
        r#"
fn rem_i64(a: I64, b: I64) -> I64
    requires (b != 0)
{
    return a % b;
}
"#,
    );
    assert!(
        bad_rem.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
        "I64::MIN % -1 must fail AX-PROOF-006: {:?}",
        bad_rem.diagnostics
    );

    let bad_neg = check_strict(
        r#"
fn neg_i64(a: I64) -> I64 {
    return -a;
}
"#,
    );
    assert!(
        bad_neg.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
        "-I64::MIN must fail AX-PROOF-006: {:?}",
        bad_neg.diagnostics
    );

    let safe_all = check_strict(
        r#"
fn safe_ops(a: I64, b: I64) -> I64
    requires (b != 0)
    requires (a > -9223372036854775807)
{
    let q: I64 = a / b;
    let r: I64 = a % b;
    let n: I64 = -a;
    if (q == r) { return n; }
    return q;
}
"#,
    );
    assert!(!safe_all.has_errors(), "{:?}", safe_all.diagnostics);
}

#[test]
fn soundness_probe_int_to_str_before_requires_no_undeclared_utf8_len() {
    if z3_version().is_none() {
        return;
    }
    let ok = verify_source(
        r#"
fn helper(x: I64) -> I64
    requires (x >= 0)
    ensures (result == x)
{
    return x;
}

fn caller(a: I64) -> I64
    requires (a >= 0)
{
    let s: Str = int_to_str(a);
    let n: U64 = utf8_len(s);
    if (n >= 1) {
        return helper(a);
    }
    return 0;
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
}

#[test]
fn pure_function_congruence_proves_modular_helper_specs() {
    if z3_version().is_none() {
        return;
    }
    let ok = verify_source(
        r#"
fn cmp_u64(a: U64, b: U64) -> I64
    ensures (result == -1 or result == 0 or result == 1)
    ensures ((a == b) == (result == 0))
    ensures ((a < b) == (result == -1))
    ensures ((a > b) == (result == 1))
{
    if (a < b) { return -1; }
    else if (a > b) { return 1; }
    else { return 0; }
}

fn lemma_antisymmetric(a: U64, b: U64) -> Bool
    ensures (result == true)
{
    return cmp_u64(a, b) == -cmp_u64(b, a);
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
}

#[test]
fn soundness_probe_pure_call_ensures_does_not_leak_before_call() {
    if z3_version().is_none() {
        return;
    }
    // In dev mode (overflow unchecked statically), `helper(x)` assumes `x + 1 <= U64::MAX`
    // AFTER the call, NOT on an earlier branch that never calls `helper(x)`.
    let exploit = verify_source(
        r#"
fn helper(x: U64) -> U64
    ensures (result == x + 1)
{
    return x + 1;
}

fn exploit(x: U64) -> U64
    ensures (result < 18446744073709551615)
{
    if (x == 18446744073709551615) {
        return x;
    }
    let y: U64 = helper(x);
    return 0;
}
"#,
    );
    assert!(
        exploit.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "callee ensures must not leak to earlier branches: {:?}",
        exploit.diagnostics
    );
}

#[test]
fn match_inside_loop_preserves_arm_assignments_and_break() {
    if z3_version().is_none() {
        return;
    }
    let ok = verify_source(
        r#"
enum Step { Inc, Stop }

fn run_loop(limit: U64, s: Step) -> U64
    requires (limit <= 100)
    ensures (result <= limit)
{
    let i: U64 = 0;
    while (i < limit)
        invariant (i <= limit)
        decreases (limit - i)
    {
        match (s) {
            Step::Inc => { i = i + 1; }
            Step::Stop => { break; }
        }
    }
    return i;
}
"#,
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
}

#[test]
fn strict_machine_arithmetic_rejects_each_first_invalid_value() {
    if skip_without_z3() {
        return;
    }
    for (width, expression) in [
        ("U8", "255 + 1"),
        ("U32", "4294967295 + 1"),
        ("U64", "18446744073709551615 + 1"),
        ("I64", "9223372036854775807 + 1"),
        ("U8", "0 - 1"),
        ("I64", "-9223372036854775808 - 1"),
    ] {
        let source = format!("fn outside() -> {width} {{ return {expression}; }}");
        let result = verify_source_with(
            &source,
            VerifyOptions {
                prove_overflow: true,
                ..Default::default()
            },
        );
        assert_eq!(result.unknown, 0);
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
            "{source} {:?}",
            result.diagnostics
        );
    }
}

fn check_compat_sources(old_src: &str, new_src: &str) -> VerifyResult {
    let old_parsed = axiom_parser::parse(old_src);
    assert!(
        old_parsed.diagnostics.is_empty(),
        "{:?}",
        old_parsed.diagnostics
    );
    let old_checked = axiom_types::check(&old_parsed.program);
    assert!(
        old_checked.diagnostics.is_empty(),
        "{:?}",
        old_checked.diagnostics
    );

    let new_parsed = axiom_parser::parse(new_src);
    assert!(
        new_parsed.diagnostics.is_empty(),
        "{:?}",
        new_parsed.diagnostics
    );
    let new_checked = axiom_types::check(&new_parsed.program);
    assert!(
        new_checked.diagnostics.is_empty(),
        "{:?}",
        new_checked.diagnostics
    );

    check_compat(
        &old_parsed.program,
        &old_checked.program,
        &old_checked.expr_types,
        &new_parsed.program,
        &new_checked.program,
        &new_checked.expr_types,
        &VerifyOptions::default(),
    )
}

#[test]
fn compat_detects_nested_refinement_tightening_and_return_weakening() {
    if skip_without_z3() {
        return;
    }

    // All 6 parameter shapes + Enum payload: tightening Limit from <= 100 to <= 50 must emit AX-COMPAT-004.
    let cases = [
        ("direct", "fn f(x: Limit) -> U64 { return x; }"),
        ("list", "fn f(xs: List[Limit]) -> U64 { return list_len(xs); }"),
        ("map_val", "fn f(m: Map[Str, Limit]) -> U64 { return map_len(m); }"),
        ("option", "fn f(o: Option[Limit]) -> Bool { return is_some(o); }"),
        ("result_ok", "fn f(r: Result[Limit, Str]) -> Bool { return is_ok(r); }"),
        ("struct_field", "struct Wrap { x: Limit }\nfn f(w: Wrap) -> U64 { return w.x; }"),
        ("struct_list", "struct Bag { xs: List[Limit] }\nfn f(b: Bag) -> U64 { return list_len(b.xs); }"),
        ("enum_payload", "enum Entry { Val(Limit), Empty }\nfn f(e: Entry) -> U64 { match (e) { Entry::Val(v) => { return v; } Entry::Empty => { return 0; } } }"),
    ];

    for (label, body) in cases {
        let old_src = format!("type Limit = U64 where (self <= 100);\n{body}");
        let new_src = format!("type Limit = U64 where (self <= 50);\n{body}");
        let res = check_compat_sources(&old_src, &new_src);
        assert!(
            res.diagnostics.iter().any(|d| d.id == "AX-COMPAT-004"),
            "case `{label}` should detect tightened nested refinement with AX-COMPAT-004: {:?}",
            res.diagnostics
        );
    }

    // Relaxing a nested parameter refinement (<= 50 -> <= 100) must remain compatible.
    let relax_old = "type Limit = U64 where (self <= 50);\nfn f(xs: List[Limit]) -> U64 { return list_len(xs); }";
    let relax_new = "type Limit = U64 where (self <= 100);\nfn f(xs: List[Limit]) -> U64 { return list_len(xs); }";
    let relax_res = check_compat_sources(relax_old, relax_new);
    assert!(
        !relax_res.has_errors(),
        "relaxing nested parameter refinement should be compatible: {:?}",
        relax_res.diagnostics
    );

    // Weakening a nested return refinement (<= 50 -> <= 100) must emit AX-COMPAT-005.
    let ret_old =
        "type Limit = U64 where (self <= 50);\nfn f() -> List[Limit] { return list_new(); }";
    let ret_new =
        "type Limit = U64 where (self <= 100);\nfn f() -> List[Limit] { return list_new(); }";
    let ret_res = check_compat_sources(ret_old, ret_new);
    assert!(
        ret_res.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
        "weakening nested return refinement should emit AX-COMPAT-005: {:?}",
        ret_res.diagnostics
    );
}

#[test]
fn compat_detects_changed_spec_helper_functions_in_requires_and_ensures() {
    if skip_without_z3() {
        return;
    }

    // 1. Helper referenced in `requires` modified -> AX-COMPAT-006.
    let req_old = r#"
fn eligible(x: U64) -> Bool {
    return x <= 100;
}
fn apply(x: U64) -> U64
    requires (eligible(x))
{
    return x;
}
"#;
    let req_new = r#"
fn eligible(x: U64) -> Bool {
    return x <= 50;
}
fn apply(x: U64) -> U64
    requires (eligible(x))
{
    return x;
}
"#;
    let req_res = check_compat_sources(req_old, req_new);
    assert!(
        req_res.diagnostics.iter().any(|d| d.id == "AX-COMPAT-006"),
        "changing helper in requires must emit AX-COMPAT-006: {:?}",
        req_res.diagnostics
    );

    // 2. Helper referenced in `ensures` modified -> AX-COMPAT-006.
    let ens_old = r#"
fn fee(x: U64) -> U64 {
    return x / 10;
}
fn quote(x: U64) -> U64
    ensures (result == fee(x))
{
    return fee(x);
}
"#;
    let ens_new = r#"
fn fee(x: U64) -> U64 {
    return x / 20;
}
fn quote(x: U64) -> U64
    ensures (result == fee(x))
{
    return fee(x);
}
"#;
    let ens_res = check_compat_sources(ens_old, ens_new);
    assert!(
        ens_res.diagnostics.iter().any(|d| d.id == "AX-COMPAT-006"),
        "changing helper in ensures must emit AX-COMPAT-006: {:?}",
        ens_res.diagnostics
    );

    // 3. Transitive helper modified -> AX-COMPAT-006.
    let trans_old = r#"
fn cap_limit() -> U64 { return 100; }
fn eligible(x: U64) -> Bool { return x <= cap_limit(); }
fn apply(x: U64) -> U64
    requires (eligible(x))
{
    return x;
}
"#;
    let trans_new = r#"
fn cap_limit() -> U64 { return 50; }
fn eligible(x: U64) -> Bool { return x <= cap_limit(); }
fn apply(x: U64) -> U64
    requires (eligible(x))
{
    return x;
}
"#;
    let trans_res = check_compat_sources(trans_old, trans_new);
    assert!(
        trans_res
            .diagnostics
            .iter()
            .any(|d| d.id == "AX-COMPAT-006"),
        "changing transitive spec helper must emit AX-COMPAT-006: {:?}",
        trans_res.diagnostics
    );

    // 4. Unchanged helper while refactoring caller body -> compatible (no errors).
    let ok_new = r#"
fn eligible(x: U64) -> Bool {
    return x <= 100;
}
fn apply(x: U64) -> U64
    requires (eligible(x))
{
    let y: U64 = x;
    return y;
}
"#;
    let ok_res = check_compat_sources(req_old, ok_new);
    assert!(
        !ok_res.has_errors(),
        "unchanged spec helper must remain compatible: {:?}",
        ok_res.diagnostics
    );

    // 5. Strengthening `ensures` with a brand-new helper not in baseline must remain compatible.
    let add_post_old = "fn f(x: U64) -> U64 { return x; }";
    let add_post_new = "fn id(x: U64) -> U64 { return x; }\nfn f(x: U64) -> U64 ensures (result == id(x)) { return x; }";
    let add_post_res = check_compat_sources(add_post_old, add_post_new);
    assert!(
        !add_post_res.has_errors(),
        "strengthening ensures with a new helper must be compatible: {:?}",
        add_post_res.diagnostics
    );
}

#[test]
fn pure_helper_unfolding_proves_lookup_and_if_branch_assumptions() {
    if skip_without_z3() {
        return;
    }

    // Small pure helpers without boilerplate `ensures` unfold automatically,
    // and branch-guarded assumptions survive across `if` joins.
    let ok = verify_source(
        r#"
enum Rec { Allow, Warn, HumanReview, Block }

fn rec_rank(r: Rec) -> U64 {
    match (r) {
        Rec::Allow => { return 0; }
        Rec::Warn => { return 1; }
        Rec::HumanReview => { return 2; }
        Rec::Block => { return 3; }
    }
}

fn escalate_rec(current: Rec, target: Rec) -> Rec {
    if (rec_rank(target) > rec_rank(current)) {
        return target;
    } else {
        return current;
    }
}

fn fold_flags(cur: Rec, inject: Bool, hidden: Bool) -> Rec
    ensures (rec_rank(result) >= rec_rank(cur))
    ensures (not inject or result == Rec::Block)
    ensures (not hidden or rec_rank(result) >= 2)
{
    let r: Rec = cur;
    if (inject) {
        r = escalate_rec(r, Rec::Block);
    }
    if (hidden) {
        r = escalate_rec(r, Rec::HumanReview);
    }
    return r;
}
"#,
    );
    assert!(
        !ok.has_errors(),
        "pure helper unfolding should prove fold_flags without boilerplate ensures: {:?}",
        ok.diagnostics
    );

    // Soundness check: a buggy helper body must still fail the caller's postcondition.
    let buggy = verify_source(
        r#"
enum Rec { Allow, Warn, HumanReview, Block }

fn rec_rank(r: Rec) -> U64 {
    match (r) {
        Rec::Allow => { return 0; }
        Rec::Warn => { return 1; }
        Rec::HumanReview => { return 2; }
        Rec::Block => { return 3; }
    }
}

fn buggy_escalate(current: Rec, target: Rec) -> Rec {
    return current;
}

fn fold_flags(cur: Rec, inject: Bool) -> Rec
    ensures (not inject or result == Rec::Block)
{
    let r: Rec = cur;
    if (inject) {
        r = buggy_escalate(r, Rec::Block);
    }
    return r;
}
"#,
    );
    assert!(
        buggy.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "buggy unfolded helper must still fail postcondition: {:?}",
        buggy.diagnostics
    );
}

#[test]
fn list_construction_and_indexing_preserve_values_and_bounds() {
    let result = verify_source(
        "fn pair(x: U64, y: U64) -> List[U64]
            ensures (list_len(result) == 2)
            ensures (is_some(list_get(result, 0)) and unwrap_some(list_get(result, 0)) == x)
            ensures (is_some(list_get(result, 1)) and unwrap_some(list_get(result, 1)) == y)
            ensures (is_none(list_get(result, 2)))
        {
            let empty: List[U64] = list_new();
            assert(list_len(empty) == 0);
            let first: List[U64] = list_push(empty, x);
            let both: List[U64] = list_push(first, y);
            assert(is_none(list_get(first, 1)));
            return both;
        }
        fn append(xs: List[Bool], bit: Bool) -> List[Bool]
            requires (list_len(xs) < 1000)
            ensures (list_len(result) == list_len(xs) + 1)
            ensures (unwrap_some(list_get(result, list_len(xs))) == bit)
        { return list_push(xs, bit); }",
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn list_facts_do_not_prove_false_contracts_or_unguarded_access() {
    for (src, id) in [
        (
            "fn f() -> List[U64] ensures (list_len(result) == 1) { return list_new(); }",
            "AX-PROOF-001",
        ),
        (
            "fn f() -> List[U64] ensures (unwrap_some(list_get(result, 0)) == 9) {
            let xs: List[U64] = list_new(); return list_push(xs, 8);
        }",
            "AX-PROOF-001",
        ),
        (
            "fn f(xs: List[Bool]) -> Bool { return unwrap_some(list_get(xs, list_len(xs))); }",
            "AX-PROOF-012",
        ),
        (
            "fn f(xs: List[U64]) -> List[U64] requires (list_len(xs) == 18446744073709551615)
            ensures (list_len(result) == 7) { return list_push(xs, 3); }",
            "AX-PROOF-001",
        ),
    ] {
        let result = verify_source(src);
        assert!(
            result.diagnostics.iter().any(|d| d.id == id),
            "{src}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn scalar_option_equality_uses_tags_and_present_values() {
    for src in [
        "fn f(x: U64) -> Option[U64] ensures (result == Some(x)) { return Some(x); }",
        "fn f(x: Option[Bool]) -> Bool ensures (result == is_none(x)) { return x == None; }",
        "fn f(m: Map[Str, U64], k: Str) -> Bool ensures (result == (map_get(m,k) == Some(1))) { return not (map_get(m,k) != Some(1)); }",
        "fn f(xs: List[U64]) -> Bool ensures (result == (list_get(xs,0) == Some(2))) { return list_get(xs,0) == Some(2); }",
    ] {
        let r = verify_source(src);
        assert!(!r.has_errors(), "{src}: {:?}", r.diagnostics);
    }
    for src in [
        "fn f(x: U64) -> Option[U64] ensures (result == Some(1)) { return Some(x); }",
        "fn f(x: U64) -> Option[U64] ensures (result != Some(x)) { return Some(x); }",
        "fn f(x: Bool) -> Option[Bool] ensures (result == None) { return Some(x); }",
        "fn f(m: Map[Str, U64], k: Str) -> Bool ensures (result == (map_get(m,k) == Some(1))) { return map_contains(m,k); }",
    ] {
        let r = verify_source(src);
        assert!(r.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"), "{src}: {:?}",r.diagnostics);
    }
}

#[test]
fn failed_conjunction_reports_one_reachable_goal() {
    let result =
        verify_source("fn f(x: U64) -> U64 ensures (result == 1 and result != 0) { return 0; }");
    let posts: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| d.id == "AX-PROOF-001")
        .collect();
    assert_eq!(result.failed, 1);
    assert_eq!(posts.len(), 1, "{:?}", result.diagnostics);
    assert_eq!(posts[0].expected_predicate.as_deref(), Some("result == 1"));
}

#[test]
fn narrowing_keeps_guards_and_the_failing_input_together() {
    let result = verify_source(
        "fn f(x: U64) -> U64 ensures (result != 0 and (10 / result > 0 and result == x)) { return 0; }",
    );
    assert_eq!(result.failed, 1, "{:?}", result.diagnostics);
    assert_eq!(result.unknown, 0);
    let post = result
        .diagnostics
        .iter()
        .find(|d| d.id == "AX-PROOF-001")
        .unwrap();
    assert_eq!(post.expected_predicate.as_deref(), Some("result != 0"));
    let result =
        verify_source("fn f(x: U64) -> U64 ensures (result == x and result != 7) { return x; }");
    let post = result
        .diagnostics
        .iter()
        .find(|d| d.id == "AX-PROOF-001")
        .unwrap();
    assert_eq!(post.expected_predicate.as_deref(), Some("result != 7"));
    assert_eq!(post.solver_counterexample.as_ref().unwrap()["x"], 7);
}

#[test]
fn goal_values_require_a_complete_boolean_answer() {
    for bad in [
        "",
        "unknown",
        "((a false))",
        "((a true) (b true))",
        "((a false) (b 0))",
        "(error invalid)",
    ] {
        assert!(model::first_false(bad, 2).is_err(), "{bad}");
    }
    assert_eq!(model::first_false("(((= a b) true) (c false))", 2), Ok(1));
}

#[test]
fn fallthrough_rechecks_an_executable_condition() {
    let result = verify_source_with(
        "fn f(n: U64, limit: F64) -> U64 {
            let i: U64 = 0;
            while (i < n and limit > 0.0) invariant (i <= n) decreases (n - i) {
                i = i + 1;
            }
            return i;
        }",
        VerifyOptions {
            strict_termination: true,
            prove_overflow: true,
            ..VerifyOptions::default()
        },
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn conjunct_diagnostics_must_not_bypass_missing_typed_nodes() {
    let p =
        parse("fn f(x: U64) -> U64 ensures (result == x and result >= 0) { return x; }").program;
    let mut typed = axiom_types::check(&p);
    let root = typed.program.fns["f"].ensures[0].id;
    assert!(typed.expr_types.remove(&root).is_some());
    let result = verify(
        &p,
        &typed.program,
        &typed.expr_types,
        &VerifyOptions::default(),
    );
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-SMT-005"),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn match_payload_survives_branch_join() {
    if skip_without_z3() {
        return;
    }
    for (ty, subject, condition, variant, other) in [
        (
            "Map[Str, U64]",
            "map_get(x, k)",
            "map_get(x, k) == Some(4)",
            "Some(v)",
            "None",
        ),
        (
            "Result[U64, Str]",
            "x",
            "is_ok(x) and unwrap_ok(x) == 4",
            "Ok(v)",
            "Err(e)",
        ),
    ] {
        let src = format!(
            r#"fn read(x: {ty}, k: Str) -> Bool
            ensures (not ({condition}) or result)
        {{
            let found: Bool = false;
            match ({subject}) {{
                {variant} => {{ found = v == 4; }}
                {other} => {{}}
            }}
            return found;
        }}"#
        );
        let good = verify_source(&src);
        assert!(!good.has_errors(), "{:?}", good.diagnostics);
        let bad = verify_source(&src.replace("v == 4", "v == 3"));
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            bad.diagnostics
        );
    }
}

#[test]
fn failing_exit_is_reported_alongside_the_contract() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        "fn choose(x: Bool) -> U64
    ensures (result == 1)
{
    if (x) { return 1; }
    return 2;
}",
    );
    let errors: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| d.id == "AX-PROOF-001")
        .collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].span.unwrap().line, 2);
    assert!(
        errors[0].message.contains("return at line 5, column 12"),
        "{:?}",
        errors[0]
    );
}

#[test]
fn pair_transitions_preserve_distinct_outputs_and_reject_wrong_rows() {
    if skip_without_z3() {
        return;
    }
    let src = r#"fn transition(e: U64, state: U64) -> U64
        ensures (not (e == 7 and state == 1) or result == 2)
        ensures (not (e == 7 and state == 3) or result == 4)
        ensures ((e == 7 and (state == 1 or state == 3)) or result == 0)
    {
        let next: U64 = 0;
        match (e, state) {
            (7, 1) => { next = 2; },
            (7, 3) => { next = 4; },
            _ => {}
        }
        return next;
    }"#;
    let ok = verify_source(src);
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    for bad in [
        src.replace("next = 4", "next = 2"),
        src.replace("_ => {}", "_ => {next = 1;}"),
        src.replace("(7, 3)", "(3, 7)"),
    ] {
        let result = verify_source(&bad);
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            result.diagnostics
        );
    }
}

#[test]
fn match_join_keeps_only_facts_of_possible_continuations() {
    if skip_without_z3() {
        return;
    }
    let src = r#"fn cast(x: Option[U64], ready: Bool) -> U64
        ensures (not (ready and x == Some(1)) or result == 2)
        ensures ((ready and x == Some(1)) or result == 0)
    {
        if (ready) {
            match (x) {
                Some(n) => { if (n == 1) { return 2; } },
                None => {}
            }
        }
        return 0;
    }"#;
    let good = verify_source(src);
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
    for bad in [
        src.replace("n == 1", "n == 2"),
        src.replace("return 0;", "return 1;"),
        src.replace("None => {}", "None => { return 1; }"),
        src.replace("if (ready)", "if (true)"),
        src.replace(
            "return 0;",
            "if (is_some(x) and unwrap_some(x) == 3) { return 2; } return 0;",
        ),
    ] {
        let r = verify_source(&bad);
        assert!(
            r.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{bad}: {:?}",
            r.diagnostics
        );
    }
}

#[test]
fn remove_at_preserves_every_other_position() {
    let result = verify_source(
        "fn remove(xs: List[Str], i: U64, j: U64) -> List[Str]
            ensures (i < list_len(xs) or result == xs)
            ensures (i >= list_len(xs) or list_len(result) == list_len(xs) - 1)
            ensures (j >= i or list_get(result, j) == list_get(xs, j))
            ensures (j < i or j >= list_len(result) or list_get(result, j) == list_get(xs, j + 1))
        { return list_remove_at(xs, i); }
        fn tail(xs: List[U64]) -> List[U64]
            ensures (list_get(result, 0) == list_get(xs, 1))
        { return list_remove_at(xs, 0); }",
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn remove_at_rejects_wrong_order_and_false_length() {
    for contract in [
        "list_get(result, 0) == Some(8)",
        "list_get(result, 1) == Some(7)",
        "list_len(result) == 3",
    ] {
        let result = verify_source(&format!(
            "fn f() -> List[U64] ensures ({contract}) {{
                let xs: List[U64] = list_new();
                xs = list_push(xs, 7);
                xs = list_push(xs, 9);
                xs = list_push(xs, 8);
                return list_remove_at(xs, 1);
            }}"
        ));
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{contract}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn inferred_locals_preserve_proofs_and_refinement_obligations() {
    let ok = verify_source(
        "fn f(xs: List[U64]) -> Bool ensures (result) {
            let n = list_len(xs);
            let past = list_get(xs, n);
            return is_none(past);
        }",
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    let bad = verify_source(
        "type Positive = I64 where (self > 0);
         fn f(n: Positive) -> I64 {
             let copy = n;
             copy = -1;
             return copy;
         }",
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn while_entry_guard_preserves_initial_values_only_when_skipped() {
    let ok = verify_source(
        "fn f(n: U64) -> List[Bool]
            ensures (n != 0 or list_len(result) == 0)
        {
            let out: List[Bool] = list_new();
            let i: U64 = 0;
            while (i < n) invariant (i <= n) decreases (n - i) {
                out = list_push(out, true);
                i = i + 1;
            }
            return out;
        }",
    );
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    for tail in ["i = i + 1;", "break;", "i = i + 1; continue;"] {
        let bad = verify_source(&format!(
            "fn f(n: U64) -> Bool ensures (result == false) {{
                let changed = false;
                let i: U64 = 0;
                while (i < n) invariant (i <= n) decreases (n - i) {{
                    changed = true;
                    {tail}
                }}
                return changed;
            }}"
        ));
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{tail}: {:?}",
            bad.diagnostics
        );
    }
}

#[test]
fn repaired_implication_preserves_guards_and_truth_conditions() {
    let program = "fn check(a: Bool, b: Bool, c: Bool, x: Option[U64]) -> bool
        ensures (result == (not (a or b) or not c or a))
        ensures (is_some(x) ==> unwrap_some(x) == unwrap_some(x))
    { return a || b ==> c ==> a; }";
    let (fixed, _) = axiom_parser::fix_syntax(program).unwrap();
    let ok = verify_source(&fixed);
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    let wrong = program.replace("c ==> a;", "c ==> b;");
    let bad = verify_source(&axiom_parser::fix_syntax(&wrong).unwrap().0);
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn postcondition_identifies_a_returned_helper_without_assuming_its_body() {
    if skip_without_z3() {
        return;
    }
    let src = "fn copy(x: U64) -> U64 ensures (x != 0 or result == 0) {
            let out: U64 = 0; out = x; return out;
        }
        fn relay(x: U64) -> U64 ensures (result == x) {
            let y: U64 = copy(x); return y;
        }";
    let weak = verify_source(src);
    let diag = weak
        .diagnostics
        .iter()
        .find(|d| d.id == "AX-PROOF-001")
        .unwrap();
    assert!(diag.message.contains("`copy`"), "{diag:?}");
    assert_eq!(diag.expected_predicate.as_deref(), Some("result == x"));
    assert!(diag.solver_counterexample.is_some());
    let strong = src.replace("x != 0 or result == 0", "result == x");
    assert!(!verify_source(&strong).has_errors());
    // With a real helper defect, the proof fails inside copy itself.
    let broken = verify_source(&strong.replace("out = x;", "out = 0;"));
    assert!(broken
        .diagnostics
        .iter()
        .any(|d| d.id == "AX-PROOF-001" && !d.message.contains("`copy`")));
}

#[test]
fn postcondition_hint_tracks_the_failed_conjunct_and_return_path() {
    if skip_without_z3() {
        return;
    }
    let helper = "fn copy(x: U64) -> U64 { let y: U64 = 0; y = x; return y; }";
    let branches = verify_source(&format!(
        "{helper}
        fn relay(x: U64) -> U64 ensures (result == x) {{
            let y: U64 = copy(x);
            if (x == 1) {{ return y; }}
            y = 0; return y;
        }}"
    ));
    let failures: Vec<_> = branches
        .diagnostics
        .iter()
        .filter(|d| d.id == "AX-PROOF-001")
        .collect();
    assert_eq!(failures.len(), 2);
    assert_eq!(
        failures
            .iter()
            .filter(|d| d.message.contains("`copy`"))
            .count(),
        1
    );
    for src in [
        format!("{helper} fn relay(x: U64) -> U64 ensures (result >= 0 and x == 1) {{ return copy(x); }}"),
        "fn copy(x: U64) -> U64 { return 0; } fn relay(x: U64) -> U64 ensures (result == x) { return copy(x); }".to_string(),
    ] {
        let r = verify_source(&src);
        let d = r.diagnostics.iter().find(|d| d.id == "AX-PROOF-001").unwrap();
        assert!(!d.message.contains("`copy`"), "{d:?}");
    }
}

#[test]
fn option_record_equality_compares_present_fields() {
    if skip_without_z3() {
        return;
    }
    let record = "struct Entry { amount: U64, held: Bool }";
    for body in [
        "fn store(m: Map[U64, Entry], k: U64, item: Entry) -> Map[U64, Entry]
         ensures (map_get(result, k) == Some(item)) { return map_insert(m, k, item); }",
        "fn copy(item: Entry) -> Option[Entry] ensures (result == Some(item))
         { return Some(Entry { amount: item.amount, held: item.held }); }",
        "fn absent(item: Option[Entry]) -> Bool ensures (result == is_none(item))
         { return item == None; }",
        "fn different(item: Entry) -> Option[Entry] ensures (result != Some(item))
         { return Some(Entry { amount: item.amount, held: not item.held }); }",
    ] {
        let r = verify_source(&format!("{record} {body}"));
        assert!(!r.has_errors(), "{body}: {:?}", r.diagnostics);
    }
    for body in [
        "fn f(item: Entry) -> Option[Entry] ensures (result == Some(item))
         { return Some(Entry { amount: 0, held: item.held }); }",
        "fn f(item: Entry) -> Option[Entry] ensures (result == Some(item))
         { return Some(Entry { amount: item.amount, held: not item.held }); }",
        "fn f(item: Entry) -> Option[Entry] ensures (result == Some(item)) { return None; }",
        "fn f(item: Entry) -> Option[Entry] ensures (result != Some(item)) { return Some(item); }",
        "fn f(m: Map[U64, Entry], k: U64, item: Entry) -> Map[U64, Entry]
         ensures (map_get(result, k) == Some(item)) { return m; }",
    ] {
        let r = verify_source(&format!("{record} {body}"));
        assert!(
            r.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{body}: {:?}",
            r.diagnostics
        );
    }
}

#[test]
fn flat_record_literals_are_interchangeable_as_map_values() {
    if skip_without_z3() {
        return;
    }
    let src = "struct Stock { units: U64, listed: Bool }
        fn store(catalog: Map[U64, Stock], id: U64, n: U64) -> Map[U64, Stock]
            ensures (result == map_insert(catalog, id, Stock { units: n, listed: n > 0 }))
        {
            let item: Stock = Stock { listed: n > 0, units: n };
            return map_insert(catalog, id, item);
        }";
    let ok = verify_source(src);
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    for changed in [
        src.replace("listed: n > 0, units: n", "listed: true, units: n"),
        src.replace("listed: n > 0, units: n", "listed: n > 0, units: 0"),
        src.replace("id, item", "0, item"),
    ] {
        let r = verify_source(&changed);
        assert!(
            r.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{changed}: {:?}",
            r.diagnostics
        );
    }
}

#[test]
fn literal_preconditions_respect_reachability_and_preserve_counts() {
    if skip_without_z3() {
        return;
    }
    let helper = "fn small(x: U64) -> Bool requires (x <= 5) = x < 3;";
    let good = verify_source(&format!(
        "{helper}
        fn good() -> Bool {{ let a: Bool = small(2); return small(2); }}"
    ));
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
    assert_eq!(good.proved, 3);
    let paths = verify_source(&format!(
        "{helper}
        fn safe(x: U64) -> Bool requires (x == 0) {{
            if (x != 0) {{ return small(6); }}
            return small(2);
        }}
        fn bad() -> Bool {{ return small(6); }}"
    ));
    assert_eq!(paths.failed, 1, "{:?}", paths.diagnostics);
    assert_eq!(paths.unknown, 0);
    assert!(paths
        .diagnostics
        .iter()
        .any(|d| d.category == "precondition_violation"));
}

#[test]
fn repeated_goals_cannot_leak_between_branches() {
    if skip_without_z3() {
        return;
    }
    let r = verify_source(
        "fn small(x: U64) -> Bool requires (x <= 5) = x < 3;
         fn f(x: U64) -> Bool {
             if (x <= 5) { return small(x); }
             return small(x);
         }
         fn g(x: U64) -> Bool requires (x == 1) {
             if (x == 0) { return small(6); }
             return small(6);
         }",
    );
    assert_eq!(r.failed, 2, "{:?}", r.diagnostics);
    assert_eq!(r.unknown, 0);
    assert_eq!(
        r.diagnostics
            .iter()
            .filter(|d| d.category == "precondition_violation")
            .count(),
        2
    );
}

fn audit_source(source: &str, proofs: &AuditProofs) -> VerifyResult {
    let parsed = parse(source);
    assert!(parsed.diagnostics.is_empty());
    let typed = axiom_types::check(&parsed.program);
    assert!(!typed.has_errors());
    verify_with_audit_proofs(
        &parsed.program,
        &typed.program,
        &typed.expr_types,
        &VerifyOptions::default(),
        Some(proofs),
    )
}

#[test]
fn audit_reuse_requires_an_entirely_verified_baseline() {
    if skip_without_z3() {
        return;
    }
    let proofs = AuditProofs::default();
    let verify_audit = |source: &str| audit_source(source, &proofs);
    let valid = "fn f(x: Bool) -> Bool ensures (result == x) {
        if (x) { return true; }
        return false;
    }";
    let invalid = format!("{valid} fn bad() -> Bool ensures (result) {{ return false; }}");
    assert!(verify_audit(&invalid).has_errors());
    assert!(proofs.0.get().is_none());

    let baseline = verify_audit(valid);
    assert!(!baseline.has_errors());
    assert!(baseline.proved >= 2);
    let saved = &proofs.0.get().unwrap()["f"];
    assert_eq!(saved.queries.len(), baseline.proved);
    assert_eq!(verify_audit(valid).proved, baseline.proved);

    // Identical function names and query positions are insufficient. Change
    // just the path, just the result, and just the second return in turn.
    for mutant in [
        valid.replace("if (x)", "if (not (x))"),
        valid.replace("return true", "return false"),
        valid.replace("return false", "return true"),
    ] {
        let fresh = verify_source(&mutant);
        let reused = verify_audit(&mutant);
        assert!(fresh.failed > 0);
        assert_eq!(fresh.failed, reused.failed);
        assert_eq!(fresh.proved, reused.proved);
        assert_eq!(reused.unknown, 0);
    }
}

#[test]
fn audit_rechecks_callers_after_helper_body_changes() {
    if skip_without_z3() {
        return;
    }
    let proofs = AuditProofs::default();
    let source = "fn predicate(x: Bool) -> Bool { return x; }
        fn caller(x: Bool) -> Bool ensures (predicate(result) == x) { return x; }";
    for changed in [false, true] {
        let text = if changed {
            source.replacen("return x", "return not (x)", 1)
        } else {
            source.to_owned()
        };
        let result = audit_source(&text, &proofs);
        assert_eq!(result.has_errors(), changed, "{:?}", result.diagnostics);
    }
}

#[test]
fn postconditions_use_input_values_after_parameter_assignment() {
    if skip_without_z3() {
        return;
    }
    let bad = verify_source(
        r#"
fn overwrite(x: U64) -> U64 ensures (result == x) {
    x = 0;
    return x;
}
"#,
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        bad.diagnostics
    );
    let good = verify_source(
        r#"
fn keep(x: U64) -> U64 ensures (result == x) {
    let original = x;
    x = 0;
    return original;
}
"#,
    );
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
}

#[test]
fn prefix_bounds_reject_bad_lengths_limits_and_reads() {
    for (expr, id) in [
        ("list_prefix_lt(xs, 1, 7)", "AX-PROOF-001"),
        ("list_prefix_le(xs, 1, 6)", "AX-PROOF-001"),
        ("list_prefix_le(xs, 2, 9)", "AX-PROOF-001"),
        ("not list_prefix_le(xs, 1, 7)", "AX-PROOF-001"),
        ("xs[1] == 0", "AX-PROOF-005"),
        ("unwrap_some(list_get(xs, 1)) == 0", "AX-PROOF-012"),
    ] {
        let report = verify_source(&format!(
            "fn f() -> Bool ensures (result) {{
            let xs: List[U64] = list_new();
            xs = list_push(xs, 7);
            return {expr};
        }}"
        ));
        assert!(
            report.diagnostics.iter().any(|d| d.id == id),
            "{expr}: {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn prefix_contract_preserves_neighbor_and_rejects_equal_values() {
    let neighbor = "pub fn cut(xs: List[U64], k: U64) -> U64
        ensures (result <= list_len(xs))
        ensures (result == 0 or unwrap_some(list_get(xs, result - 1)) < k)
        { return 0; }";
    let strict = "pub fn cut(xs: List[U64], k: U64) -> U64
        ensures (list_prefix_lt(xs, result, k))
        { return 0; }";
    let compatible = check_compat_sources(neighbor, strict);
    assert!(!compatible.has_errors(), "{:?}", compatible.diagnostics);
    for weak in [
        strict.replace("prefix_lt", "prefix_le"),
        strict.replace("xs, result, k", "xs, 0, k"),
    ] {
        let report = check_compat_sources(strict, &weak);
        assert!(
            report.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
            "{:?}",
            report.diagnostics
        );
    }
}

#[test]
fn prefix_quantification_respects_unsigned_element_bounds() {
    let result = verify_source(
        "fn bounds(xs: List[U64]) -> Bool ensures (result) {
        let n = list_len(xs);
        return list_prefix_le(xs, n, 18446744073709551615)
            and (n == 0 or not list_prefix_lt(xs, n, 0));
    }",
    );
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn bounded_indices_preserve_range_scope_and_reject_unproved_reads() {
    for clause in ["requires", "ensures"] {
        let bad = verify_source(&format!(
            "fn bad(xs: List[U64], n: U64) -> Bool
             {clause} (all_indices(n, j, xs[j] == xs[j])) {{ return true; }}"
        ));
        assert_eq!(bad.unknown, 0);
        assert!(bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-005"));
    }
    let good = verify_source(
        "fn empty(n: U64) -> Bool ensures (result) {
        return all_indices(0, j, false) and all_indices(n, j, j < n);
    }
    fn safe(xs: List[U64], n: U64) -> Bool ensures (result) {
        return all_indices(n, j, j >= list_len(xs) or xs[j] <= 18446744073709551615);
    }
    fn unsigned(xs: List[U64]) -> Bool ensures (result) {
        return all_indices(list_len(xs), i, xs[i] >= 0);
    }",
    );
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
    for (condition, id) in [
        ("all_indices(n, j, xs[j] == xs[j])", "AX-PROOF-005"),
        ("all_indices(2, j, j == 0)", "AX-PROOF-001"),
        ("not all_indices(0, j, false)", "AX-PROOF-001"),
        ("all_indices(0, j, false) and false", "AX-PROOF-001"),
    ] {
        let result = verify_source(&format!(
            "fn bad(xs: List[U64], n: U64) -> Bool ensures (result) {{ return {condition}; }}"
        ));
        assert_eq!(result.unknown, 0);
        assert!(
            result.diagnostics.iter().any(|d| d.id == id),
            "{condition}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn compatible_quantified_contracts_allow_renaming_but_protect_strict_bounds() {
    let src = "fn check(xs: List[U64], limit: U64) -> Bool
        ensures (not result or all_indices(list_len(xs), j, xs[j] < limit))
        { return false; }";
    let renamed = src.replace(", j,", ", k,").replace("[j]", "[k]");
    let ok = check_compat_sources(src, &renamed);
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    let fail = check_compat_sources(src, &src.replace("< limit", "<= limit"));
    assert!(
        fail.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
        "{:?}",
        fail.diagnostics
    );
}

#[test]
fn compatibility_respects_unsigned_list_domains() {
    // A nonempty list of unsigned integers cannot be strictly below zero.
    let old = "fn empty(xs: List[U64]) -> Bool
        ensures (result == list_prefix_lt(xs, list_len(xs), 0))
        { return list_len(xs) == 0; }";
    let new = old.replace("list_prefix_lt(xs, list_len(xs), 0)", "(list_len(xs) == 0)");
    for (a, b) in [(old, new.as_str()), (new.as_str(), old)] {
        let result = check_compat_sources(a, b);
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }
    let changed = old.replace(", 0))", ", 1))");
    let fail = check_compat_sources(old, &changed);
    assert!(fail.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"));
}

#[test]
fn unsigned_list_bounds_apply_to_preconditions_and_result_elements() {
    let pairs = [
        ("fn read(xs: List[U64]) -> Bool requires (list_len(xs) > 0) { return true; }",
         "fn read(xs: List[U64]) -> Bool requires (list_len(xs) > 0 and xs[0] >= 0) { return true; }"),
        ("fn copy(xs: List[U64]) -> List[U64] ensures (all_indices(list_len(result), i, result[i] >= 0)) { return xs; }",
         "fn copy(xs: List[U64]) -> List[U64] ensures (list_len(result) >= 0) { return xs; }"),
    ];
    for (old, new) in pairs {
        let result = check_compat_sources(old, new);
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }
}

#[test]
fn record_inputs_observe_each_original_parameter_on_its_own_path() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
        struct Pair { value: U64, ok: Bool }
        fn inspect(a: Pair, b: Pair, first: Bool) -> Unit
            requires (a.value == 7 and b.value == 18446744073709551615 and a.ok and not b.ok)
        {
            a = b;
            if (first) { assert(a.ok); } else { assert(b.ok); }
            return ();
        }
    "#,
    );
    assert_eq!(
        (result.failed, result.unknown),
        (2, 0),
        "{:?}",
        result.diagnostics
    );
    let mut paths = vec![];
    for diag in &result.diagnostics {
        assert_eq!(diag.id, "AX-PROOF-011");
        let inputs = diag.counterexample_inputs.as_ref().unwrap();
        assert_eq!(inputs["a"], serde_json::json!({"value":7,"ok":true}));
        assert_eq!(
            inputs["b"],
            serde_json::json!({"value":u64::MAX,"ok":false})
        );
        paths.push(inputs["first"].as_bool().unwrap());
        assert!(diag.to_string().contains("Model inputs"));
        assert!(!diag.to_string().contains("ite "));
    }
    paths.sort();
    assert_eq!(paths, [false, true]);
}

#[test]
fn unsupported_or_unobserved_fields_never_produce_partial_inputs() {
    if skip_without_z3() {
        return;
    }
    for fields in ["value: U64, unused: U64", "value: U64, note: Str"] {
        let result = verify_source(&format!(
            "struct Item {{ {fields} }} fn f(s: Item) -> Unit {{ assert(s.value > 0); return (); }}"
        ));
        assert_eq!((result.failed, result.unknown), (1, 0));
        let d = &result.diagnostics[0];
        assert!(d.counterexample_inputs.is_none());
        assert!(d.solver_counterexample.is_some());
    }
}

#[test]
fn model_inputs_retain_scalar_entry_values_and_raw_evidence() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
        fn retry(original: U64, current: U64, renew: Bool) -> Unit
            requires (original == 3 and current == 4 and renew)
        {
            original = current;
            assert(not renew or original != current);
            return ();
        }
    "#,
    );
    assert_eq!((result.failed, result.unknown), (1, 0));
    let diag = &result.diagnostics[0];
    assert_eq!(
        diag.counterexample_inputs,
        Some(serde_json::json!({"original":3,"current":4,"renew":true}))
    );
    assert!(diag.solver_counterexample.is_some());
}

#[test]
fn quantified_offsets_check_every_reachable_unsigned_operation() {
    if skip_without_z3() {
        return;
    }
    for end in ["0 - 1", "18446744073709551615 + 1"] {
        let result = verify_source(&format!(
            "fn f() -> Bool ensures (all_indices({end}, j, true)) {{return true;}}"
        ));
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
            "{:?}",
            result.diagnostics
        );
    }
    for predicate in [
        "j - 1 == 0",
        "j + 18446744073709551615 >= j",
        "xs[j - 1] == 0",
        "(j + 18446744073709551615) - j == 18446744073709551615",
    ] {
        for body in [
            format!("{{return all_indices(2, j, {predicate});}}"),
            format!("ensures (all_indices(2, j, {predicate})) {{return true;}}"),
            format!("requires (all_indices(2, j, {predicate})) {{return true;}}"),
        ] {
            let src = format!("fn f(xs: List[U64]) -> Bool {body}");
            let result = verify_source(&src);
            assert!(
                result.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
                "{src}: {:?}",
                result.diagnostics
            );
        }
    }
    let good = verify_source(
        "fn consecutive(xs: List[U64]) -> Bool
        ensures (result == all_indices(list_len(xs), j, j == 0 or xs[j - 1] <= xs[j]))
        {return all_indices(list_len(xs), j, j == 0 or xs[j - 1] <= xs[j]);}
        fn empty() -> Bool ensures (result) {return all_indices(0, j, j - 1 == 0);}",
    );
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
    let bad = verify_source(
        "fn f(xs: List[U64]) -> Bool {
        return all_indices(list_len(xs), j, xs[j + 1] == xs[j]);}",
    );
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-005"),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn list_witnesses_preserve_entry_order_and_scalar_arguments() {
    if skip_without_z3() {
        return;
    }
    let result = verify_source(
        r#"
        fn wrong(xs: List[U64], ys: List[U64], flag: Bool) -> Bool
            requires (flag and list_len(xs) == 3 and list_len(ys) == 0)
            requires (unwrap_some(list_get(xs, 0)) == 18446744073709551615)
            requires (unwrap_some(list_get(xs, 1)) == 0)
            requires (unwrap_some(list_get(xs, 2)) == 7)
            ensures (result)
        { xs = list_push(xs, 9); return false; }
    "#,
    );
    let diag = result
        .diagnostics
        .iter()
        .find(|d| d.id == "AX-PROOF-001")
        .unwrap();
    assert_eq!(
        diag.counterexample_inputs,
        Some(serde_json::json!({"xs":[u64::MAX,0,7],"ys":[],"flag":true}))
    );
}

#[test]
fn list_witness_budget_is_shared_and_never_truncates() {
    if skip_without_z3() {
        return;
    }
    for (a, b, available) in [(31, 1, true), (32, 1, false), (0, u64::MAX, false)] {
        let result = verify_source(&format!(
            "fn wrong(xs: List[U64], ys: List[U64]) -> Bool
            requires (list_len(xs) == {a} and list_len(ys) == {b})
            ensures (result) {{ return false; }}"
        ));
        let diag = result
            .diagnostics
            .iter()
            .find(|d| d.id == "AX-PROOF-001")
            .unwrap();
        assert!(diag.solver_counterexample.is_some());
        assert_eq!(diag.counterexample_inputs.is_some(), available);
        if let Some(inputs) = &diag.counterexample_inputs {
            assert_eq!(inputs["xs"].as_array().unwrap().len(), 31);
            assert_eq!(inputs["ys"].as_array().unwrap().len(), 1);
        }
    }
}

#[test]
fn list_inputs_need_observable_contents_for_nonempty_lists() {
    if skip_without_z3() {
        return;
    }
    for (condition, expected) in [
        (
            "list_len(flags) == 0",
            Some(serde_json::json!({"flags":[]})),
        ),
        ("list_len(flags) == 1", None),
        (
            "list_len(flags) == 1 and unwrap_some(list_get(flags, 0))",
            Some(serde_json::json!({"flags":[true]})),
        ),
    ] {
        let result = verify_source(&format!("fn wrong(flags: List[Bool]) -> Bool requires ({condition}) ensures (result) {{ return false; }}"));
        let diag = result
            .diagnostics
            .iter()
            .find(|d| d.id == "AX-PROOF-001")
            .unwrap();
        assert_eq!(diag.counterexample_inputs, expected);
    }
}

#[test]
fn quantified_boolean_list_reads_depend_on_the_bound_index() {
    if skip_without_z3() {
        return;
    }
    let src = "fn alternating(xs: List[Bool]) -> Bool
        requires (list_len(xs) == 2)
        ensures (not result)
        { return all_indices(2, j, xs[j] == (j == 0)); }";
    let bad = verify_source(src);
    assert!(
        bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        bad.diagnostics
    );
    assert_eq!(bad.unknown, 0);
    let good = verify_source(&src.replace(
        "ensures (not result)",
        "ensures (result == (xs[0] and not xs[1]))",
    ));
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
}

#[test]
fn record_list_projections_are_indexed_bounded_and_compatible() {
    if skip_without_z3() {
        return;
    }
    let src = "struct Row { enabled: Bool, code: U64 }
        fn valid(rows: List[Row]) -> Bool
            ensures (result == all_indices(list_len(rows), j, not rows[j].enabled or rows[j].code > 0))
        { return all_indices(list_len(rows), j, not rows[j].enabled or rows[j].code > 0); }";
    let good = verify_source(src);
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
    let changed = src.replace("code > 0", "code > 1");
    let diff = check_compat_sources(src, &changed);
    assert!(
        diff.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
        "{:?}",
        diff.diagnostics
    );
    let bad = verify_source(&src.replace("list_len(rows)", "1"));
    assert!(bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-005"));
    // An opaque projection shared between indices would prove this false claim.
    for pred in ["rows[j].enabled == (j == 0)", "rows[j].code == j"] {
        let result = verify_source(&format!(
            "struct Row {{ enabled: Bool, code: U64 }}
            fn impossible(rows: List[Row]) -> Bool requires (list_len(rows) == 2)
            ensures (not result) {{ return all_indices(2,j,{pred}); }}"
        ));
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            result.diagnostics
        );
    }
}

#[test]
fn nested_indices_keep_each_rows_bounds_and_values_local() {
    if skip_without_z3() {
        return;
    }
    // The first row is empty, the second must contain two distinct values.
    // An empty-list witness cannot satisfy the preconditions.
    let src = "struct Row { cells: List[U64] }
        fn valid(rows: List[Row]) -> Bool
            requires (list_len(rows) == 2)
            requires (list_len(rows[0].cells) == 0 and list_len(rows[1].cells) == 2)
            ensures (result == (rows[1].cells[0] == 1 and rows[1].cells[1] == 2))
        { return all_indices(2, i, all_indices(list_len(rows[i].cells), j,
            rows[i].cells[j] == i + j)); }";
    let good = verify_source(src);
    assert!(!good.has_errors(), "{:?}", good.diagnostics);
    for (read, error) in [
        ("rows[i].cells[j + 1]", "AX-PROOF-005"),
        ("rows[i].cells[0]", "AX-PROOF-001"),
    ] {
        let bad = verify_source(&src.replace("rows[i].cells[j]", read));
        assert!(
            bad.diagnostics.iter().any(|d| d.id == error),
            "{:?}",
            bad.diagnostics
        );
    }
}

#[test]
fn nested_signal_mutation() {
    if skip_without_z3() {
        return;
    }
    let graph = include_str!("../../../flow/graph.ax");
    let vertex = graph
        .lines()
        .find(|line| line.starts_with("struct Vertex "))
        .unwrap();
    let (_, rule) = graph.split_once("fn routed").unwrap();
    let (signature, expr) = rule.split_once(" =\n").unwrap();
    let expr = expr.split_once(';').unwrap().0;
    let body = expr.replace("if (nodes[k].signal)", "if (not nodes[k].signal)");
    assert_ne!(expr, body);
    let src =
        format!("{vertex}\nfn routed{signature} ensures (result == ({expr})) {{return {body};}}");
    let result = verify_source(&src);
    assert!(
        result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
        "{:?}",
        result.diagnostics
    );
    assert_eq!(result.unknown, 0);
}

#[test]
fn compatibility_tracks_optional_reads_by_list_index_and_payload() {
    if skip_without_z3() {
        return;
    }
    let base = "fn append(xs: List[U64], value: U64) -> List[U64]
        ensures (list_len(result) == list_len(xs) + 1)
        ensures (list_get(result, list_len(xs)) == Some(value))
        {return list_push(xs, value);}";
    let stronger = base.replace(
        "ensures (list_get",
        "ensures (all_indices(list_len(xs), i, result[i] == xs[i])) ensures (list_get",
    );
    let result = check_compat_sources(base, &stronger);
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    for changed in [
        base.replace("Some(value)", "Some(0)"),
        base.replace("list_get(result, list_len(xs))", "list_get(result, 0)"),
        base.replace("list_get(result,", "list_get(xs,"),
    ] {
        let result = check_compat_sources(base, &changed);
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
            "{changed}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn mutation_rejection_needs_a_counterexample_and_never_credits_skipped_goals() {
    if skip_without_z3() {
        return;
    }
    let proofs = AuditProofs::default();
    let check = |src: &str, mode| {
        let parsed = parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        verify_in_mode(
            &parsed.program,
            &typed.program,
            &typed.expr_types,
            &VerifyOptions {
                strict_termination: true,
                prove_overflow: true,
                ..Default::default()
            },
            mode,
        )
    };
    let original = r#"fn scan(xs: List[U64]) -> U64
        ensures (result == list_len(xs)) {
        let i: U64 = 0;
        while (i < list_len(xs))
            invariant (i <= list_len(xs))
            invariant (all_indices(i, k, xs[k] <= 18446744073709551615))
            decreases (list_len(xs) - i)
        { i = i + 1; }
        return i;
    }"#;
    let standard = ProofMode::Standard(Some(&proofs));
    let mutant = ProofMode::Mutant {
        proofs: &proofs,
        function: "scan",
    };
    let baseline = check(original, standard);
    assert!(!baseline.has_errors(), "{baseline:?}");
    let skipped = check(&original.replace("i + 1", "i + 2"), mutant);
    assert_eq!((skipped.failed, skipped.unknown), (1, 0), "{skipped:?}");
    assert!(skipped.proved < baseline.proved);
    assert_eq!(skipped.diagnostics[0].id, "AX-PROOF-008", "{skipped:?}");
    // A miss in the small domain still requires the full check.
    let equivalent = check(&original.replace("i + 1", "1 + i"), mutant);
    assert!(!equivalent.has_errors(), "{equivalent:?}");
    assert_eq!(equivalent.proved, baseline.proved);
    let late = check(
        &original.replace(
            "i = i + 1;",
            "let offset = i + 18446744073709551607; i = i + 1;",
        ),
        mutant,
    );
    assert_eq!((late.failed, late.unknown), (1, 0), "{late:?}");
    assert_eq!(late.diagnostics[0].id, "AX-PROOF-006");
    let two_failures =
        "fn scan(x: U64) -> U64 ensures (result == 0) ensures (result != 3) { return x; }";
    let full = check(two_failures, ProofMode::Standard(None));
    assert_eq!(full.failed, 2, "{full:?}");
    assert_eq!(check(two_failures, mutant).failed, 1);
}
