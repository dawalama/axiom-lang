use serde_json::Value;
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn audit(src: &str, flags: &[&str], ok: bool) -> Value {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "axiom-contract-{}-{}.ax",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(flags)
        .arg("--format=json")
        .arg(&path)
        .output()
        .unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(out.status.success(), ok, "{out:?}");
    let json: Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{src} {out:?}"));
    if !ok {
        assert_eq!(
            json["verification_manifest"]["proved_statically"],
            serde_json::json!([])
        );
    }
    json
}

#[test]
fn callers_need_portable_guarantees() {
    let src = "fn helper(x: U64) -> U64 ensures (result <= x) { return x; }
        pub fn client(x: U64) -> U64 ensures (result == x) { return helper(x); }";
    audit(src, &["check", "--profile=verified-release"], true);
    let fail = audit(src, &["audit", "--contracts"], false);
    assert_eq!(fail["diagnostics"][0]["id"], "AX-PROOF-001");
    for exact in [
        src.replace("<= ", "== "),
        src.replace("ensures (result <= x) { return x; }", "= x;"),
    ] {
        let pass = audit(&exact, &["audit", "--contracts", "--unique=client"], true);
        assert_eq!(pass["audit"]["unique"], "client");
        assert_eq!(pass["verification"]["unknown"], 0);
    }
}

#[test]
fn two_candidates_share_only_inputs_and_contract_facts() {
    let src = "pub fn pick(candidate: U64) -> U64 requires (candidate > 0) ensures (result <= candidate) { return candidate; }";
    let flags = ["audit", "--contracts", "--unique=pick"];
    let json = audit(src, &flags, false);
    let diag = &json["diagnostics"][0];
    assert_eq!(diag["id"], "AX-SPEC-004");
    let pair = &diag["solver_counterexample"];
    let input = pair["inputs"]["candidate"].as_u64().unwrap();
    assert!(input > 0);
    let [a, b] = [0, 1].map(|i| pair["results"][i].as_u64().unwrap());
    assert!(a != b && a <= input && b <= input);
    audit(
        "fn pick(x: U8) -> U8 requires (x == 0) ensures (result <= x) { return 0; }",
        &flags,
        true,
    );
    let bad = audit(
        "fn pick(x: Bool) -> Bool ensures (result == x) { return not x; }",
        &flags,
        false,
    );
    assert_eq!(bad["diagnostics"][0]["id"], "AX-PROOF-001");
}

#[test]
fn absent_or_unsupported_contracts_cannot_pass() {
    for src in [
        "fn pick() -> Bool { return true; }",
        "fn other() -> Bool = true;",
        "fn pick(x: Str) -> Str ensures (result == x) { return x; }",
    ] {
        let json = audit(src, &["audit", "--contracts", "--unique=pick"], false);
        assert_eq!(json["diagnostics"][0]["id"], "AX-SPEC-005", "{json}");
    }
    audit(
        "fn pick() -> Bool { return true; }",
        &["audit", "--contracts"],
        false,
    );
}

#[test]
fn reject_incompatible_modes() {
    for flag in [
        "--mutations",
        "--swap-args",
        "--limit=50",
        "--profile=dev",
        "--fail-on-survivors",
        "--min-coverage=98",
        "--unique=",
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["audit", "--contracts", flag, "ignored.ax"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
    }
}

#[test]
fn missing_public_guarantees_and_malformed_sources_fail_closed() {
    audit("fn bad(", &["audit", "--contracts"], false);
    audit(
        "fn helper() -> Bool = true; pub fn bare() -> Bool { return helper(); }",
        &["audit", "--contracts"],
        false,
    );
}

#[test]
fn wrong_worker_cannot_complete_any_active_lease() {
    let src = concat!(
        include_str!("../../../examples/dispatch/job.ax"),
        r#"
    fn wrong_worker(job: Job, sender: U64) -> Job
        requires (job.owner != 0 and not job.done)
        requires (job.attempt > 0 and job.attempt <= 3)
        requires (sender != 0 and sender != job.owner)
        ensures (result.owner == job.owner and result.attempt == job.attempt and not result.done)
    { return step(job, 1, sender, job.attempt); }
    "#
    );
    audit(src, &["audit", "--contracts"], true);
}

#[test]
fn candidate_must_be_in_the_domain_of_spec_helpers() {
    let src = "fn positive(x: U64) -> Bool requires (x > 0) ensures (result == (x == 1)) { return x == 1; }
               fn pick() -> U64 ensures (positive(result)) { return 1; }";
    let json = audit(src, &["audit", "--contracts", "--unique=pick"], false);
    assert_eq!(
        json["diagnostics"][0]["category"], "partial_contract",
        "{json}"
    );
}

#[test]
fn delivery_contract_rejects_reliability_before_price() {
    // Both key orders return an in-range index. Only the caller knows
    // which one implements the purchase policy.
    let caller = include_str!("../../../examples/selection.ax")
        .replace(
            r#"import "../lib/rank.ax";"#,
            include_str!("../../../lib/rank.ax"),
        )
        .replace(
            "lowest(a.fee), highest(a.reliability)",
            "highest(a.reliability), lowest(a.fee)",
        )
        .replace(
            "lowest(b.fee), highest(b.reliability)",
            "highest(b.reliability), lowest(b.fee)",
        );
    let report = audit(&caller, &["audit", "--contracts"], false);
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-PROOF-001"
                && d["expected_predicate"]
                    .as_str()
                    .is_some_and(|p| p.contains("a.fee < b.fee"))),
        "{report}"
    );
}

#[test]
fn ranking_requires_a_key_instead_of_an_unordered_number() {
    let src = concat!(
        include_str!("../../../lib/rank.ax"),
        r#"
        fn bad(fee: U64) -> Ranked
            ensures (result.eligible)
        {
            return rank_offer(rank_empty(1), true, fee, highest(0), 0);
        }
    "#
    );
    let report = audit(src, &["audit", "--contracts"], false);
    let diagnostic = &report["diagnostics"][0];
    assert_eq!(diagnostic["category"], "type_error", "{diagnostic}");
    assert!(diagnostic["message"].as_str().unwrap().contains("RankKey"));
}

#[test]
fn prefix_contract_proves_caller_bounds_and_rejects_skipped_ties() {
    let src = include_str!("../../../examples/lower_bound.ax");
    let bad = src.replace("xs[i] >= key", "xs[i] > key");
    for flags in [
        ["check", "--profile=verified-release"],
        ["audit", "--contracts"],
    ] {
        let pass = audit(src, &flags, true);
        assert_eq!(pass["verification"]["unknown"], 0);
        let fail = audit(&bad, &flags, false);
        assert!(fail["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-PROOF-008"));
    }
}

#[test]
fn callers_use_a_pointwise_guarantee_without_unfolding() {
    let src = include_str!("../../../examples/limits.ax");
    // The caller's j must stay independent of the helper's bound j.
    let weak = src.replace(
        "result == all_indices(list_len(xs), j, xs[j] <= limits[j])",
        "result == result",
    );
    let wrong = src.replace("xs[i] > limits[i]", "xs[i] >= limits[i]");
    for flags in [
        ["check", "--profile=verified-release"],
        ["audit", "--contracts"],
    ] {
        let pass = audit(src, &flags, true);
        assert_eq!(pass["verification"]["unknown"], 0);
        for (source, id) in [(&weak, "AX-PROOF-006"), (&wrong, "AX-PROOF-001")] {
            let fail = audit(source, &flags, false);
            assert_eq!(fail["verification"]["unknown"], 0);
            assert!(
                fail["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["id"] == id),
                "{fail}"
            );
        }
    }
}

#[test]
fn quantified_transform_audit_finds_bad_loop_bounds_and_steps() {
    let src = r#"pub fn clamp(xs: List[U64], limit: U64) -> List[U64]
    ensures (list_len(result) == list_len(xs))
    ensures (all_indices(list_len(xs), j, result[j] == if (xs[j] <= limit) { xs[j] } else { limit }))
{
    let i: U64 = 0;
    let out: List[U64] = list_new();
    while (i < list_len(xs))
        invariant (i <= list_len(xs))
        invariant (list_len(out) == i)
        invariant (all_indices(i, j, out[j] == if (xs[j] <= limit) { xs[j] } else { limit }))
        decreases (list_len(xs) - i)
    {
        let value = if (xs[i] < limit) { xs[i] } else { limit };
        out = list_push(out, value);
        i = i + 1;
    }
    return out;
}
"#;
    let report = audit(
        src,
        &["audit", "--mutations", "--profile=verified-release"],
        true,
    );
    assert_eq!(report["mutants_inconclusive"], 0);
    assert_eq!(report["mutants_killed"], 3);
    assert_eq!(report["mutants_survived"], 1);
    // min(x, limit) returns the same value on either branch at equality.
    assert!(report["surviving_mutants"][0]["mutation"]
        .as_str()
        .unwrap()
        .contains("xs[i] < limit"));
    for (from, to) in [("i + 1", "i + 2"), ("i < list_len", "i <= list_len")] {
        let bad = audit(
            &src.replace(from, to),
            &["check", "--profile=verified-release"],
            false,
        );
        assert_eq!(bad["verification"]["unknown"], 0);
        assert!(bad["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-PROOF-006"));
    }
}

#[test]
fn uniform_counterexample_search_cannot_prove_nonuniform_inputs_safe() {
    let src = "pub fn diff(xs: List[U64]) -> U64
        requires (list_len(xs) == 2)
        requires (all_indices(2, j, xs[j] <= 10))
        ensures (result <= 10)
        { return xs[0] - xs[1]; }";
    let fail = audit(src, &["check", "--profile=verified-release"], false);
    assert_eq!(fail["verification"]["unknown"], 0);
    assert!(fail["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == "AX-PROOF-006"));
}

#[test]
fn conserving_a_total_can_leave_two_valid_allocations() {
    let src = "struct Split { seller: U64, platform: U64, }
        pub fn pay(before: Split, amount: U64) -> Split
            requires (before.seller == 0 and before.platform == 0 and amount == 1)
            ensures (result.seller + result.platform == before.seller + before.platform + amount)
        {
            return Split { seller: before.seller, platform: before.platform + amount };
        }";
    let mutations = audit(
        src,
        &["audit", "--mutations", "--profile=verified-release"],
        true,
    );
    assert_eq!(mutations["mutants_killed"], 1);
    assert_eq!(mutations["mutants_survived"], 0);
    let flags = ["audit", "--contracts", "--unique=pay"];
    let report = audit(src, &flags, false);
    let diag = &report["diagnostics"][0];
    assert_eq!(diag["id"], "AX-SPEC-004");
    let pair = &diag["solver_counterexample"];
    assert_eq!(
        pair["inputs"],
        serde_json::json!({"before":{"seller":0,"platform":0},"amount":1})
    );
    let results = pair["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results.contains(&serde_json::json!({"seller":1,"platform":0})));
    assert!(results.contains(&serde_json::json!({"seller":0,"platform":1})));
    let exact = src.replace(
        "ensures (result.seller +",
        "ensures (result.seller == before.seller) ensures (result.seller +",
    );
    audit(&exact, &flags, true);
}

#[test]
fn uniqueness_checks_omitted_fields_and_rejects_unsupported_structs() {
    let flags = ["audit", "--contracts", "--unique=pick"];
    let src = "struct Item { active: Bool, count: U8, }
        fn pick(x: Item) -> Item ensures (result.active == x.active) { return x; }";
    let fail = audit(src, &flags, false);
    let pair = &fail["diagnostics"][0]["solver_counterexample"];
    let results = pair["results"].as_array().unwrap();
    for r in results {
        assert_eq!(r["active"], pair["inputs"]["x"]["active"]);
        assert!(r["count"].as_u64().unwrap() <= 255);
    }
    assert_ne!(results[0]["count"], results[1]["count"]);
    for unsupported in [
        src.replace("count: U8", "count: List[U64]"),
        src.replace("fn pick", "invariant (self.count <= 10) fn pick"),
        format!(
            "struct Inner {{ n: U64, }} {}",
            src.replace("count: U8", "count: Inner")
        ),
    ] {
        let fail = audit(&unsupported, &flags, false);
        assert_eq!(fail["diagnostics"][0]["id"], "AX-SPEC-005", "{fail}");
    }
}

#[test]
fn composed_failure_keeps_source_inputs_and_raw_model() {
    let src = r#"
        struct Account { balance: U64, locked: Bool }
        fn accepts(s: Account) -> Bool
            ensures (result == (not s.locked and s.balance < 65536))
        { return not s.locked and s.balance < 65536; }

        pub fn settle(s: Account, cost: U64) -> Bool
            requires (not s.locked and cost > 0 and cost <= s.balance)
            ensures (result)
        { return accepts(s); }
    "#;
    let report = audit(src, &["check", "--profile=verified-release"], false);
    let diag = &report["diagnostics"][0];
    assert_eq!(diag["id"], "AX-PROOF-001");
    let inputs = &diag["counterexample_inputs"];
    let balance = inputs["s"]["balance"].as_u64().unwrap();
    assert_eq!(inputs["s"]["locked"], false);
    assert!((1..=balance).contains(&inputs["cost"].as_u64().unwrap()));
    assert!(balance >= 65536);
    assert!(diag["solver_counterexample"].is_object());
}

#[test]
fn callers_rely_on_quantified_record_fields() {
    let src = r#"
struct Selection { flags: List[Bool] }
fn choose() -> Selection
    ensures (list_len(result.flags) == 2)
    ensures (all_indices(list_len(result.flags), i, result.flags[i] == (i == 0)))
{
    let flags: List[Bool] = list_new();
    flags = list_push(flags, true);
    flags = list_push(flags, false);
    return Selection { flags: flags };
}
pub fn selected(i: U64) -> Bool
    requires (i < 2)
    ensures (result == (i == 0))
{
    let choice = choose();
    return choice.flags[i];
}
"#;
    let flags = ["audit", "--contracts"];
    audit(src, &flags, true);
    for (change, id) in [
        (
            src.replace("result.flags[i] == (i == 0)", "true"),
            "AX-PROOF-001",
        ),
        (
            src.replace("list_len(result.flags), i", "3, i"),
            "AX-PROOF-005",
        ),
        (
            src.replace("list_push(flags, false)", "list_push(flags, true)"),
            "AX-PROOF-001",
        ),
    ] {
        let report = audit(&change, &flags, false);
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == id),
            "{report}"
        );
    }
}

#[test]
fn planner_preserves_existing_states_across_helper_edits() {
    let revision = include_str!("../../../flow/revision.ax").replace(
        "import \"leases.ax\";",
        include_str!("../../../flow/leases.ax"),
    );
    let graph =
        include_str!("../../../flow/graph.ax").replace("import \"revision.ax\";", &revision);
    let caller = r#"
fn still_done(g: Graph, i: U64) -> Bool
    requires (i < list_len(g.nodes) and g.nodes[i].state == 3)
    ensures (result)
{
    let p = plan(g);
    return list_len(p.states) == 0 or p.states[i] == 3;
}

// A pending or answered review always protects its own step.
fn protects_review(g: Graph) -> Bool
    ensures (result)
{
    let p = plan(g);
    if (g.target < list_len(g.nodes)) {
        let v = g.nodes[g.target];
        if (v.signal and (v.state == 2 or v.state == 3)) {
            return p.pinned;
        }
    }
    return true;
}
"#;
    // Nested quantifiers over every vertex and its parents need more time on shared runners.
    audit(
        &format!("{graph}{caller}"),
        &["audit", "--contracts", "--timeout-ms=20000"],
        true,
    );
    let flags = ["audit", "--contracts"];
    // A different obligation may be inconclusive. Only a witnessed
    // postcondition failure for the caller counts as a rejection here.
    let require_caller_failure = |fail: &Value| {
        assert!(
            fail["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == "AX-PROOF-001"
                    && d["expected_predicate"] == "result"
                    && d["solver_counterexample"].is_object()),
            "{fail}"
        );
    };
    // Keep the implementation and invalid-graph fallback. Without a public
    // rule for valid graphs, a caller cannot prove a review protects itself.
    let (helpers, plan) = graph.split_once("pub fn plan(").unwrap();
    let guarantee = plan
        .lines()
        .find(|line| line.contains("result.pinned =="))
        .unwrap();
    let weakened = plan.replacen(guarantee, "", 1);
    let fail = audit(
        &format!("{helpers}pub fn plan({weakened}{caller}"),
        &flags,
        false,
    );
    require_caller_failure(&fail);
    // Empty output used to satisfy every per-state guarantee.
    let (spec, _) = graph.split_once("\n{\n    let t = trace(g);").unwrap();
    let fail = audit(&format!("{spec}\n{{ return invalid(); }}"), &flags, false);
    // Other obligations can emit diagnostics first. Require the specific
    // counterexample even when a different query is inconclusive.
    assert!(
        fail["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-PROOF-001"
                && d["expected_predicate"]
                    == "valid_graph(g.nodes) == (list_len(result.states) > 0)"),
        "{fail}"
    );
    // The edit and review paths can meet after different numbers of hops.
    // Swapping their input flags loses protection without changing states.
    let swapped = graph.replacen("reviews[p], changes[p]", "changes[p], reviews[p]", 1);
    assert_ne!(graph, swapped);
    let fail = audit(&swapped, &flags, false);
    assert!(
        fail["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-PROOF-008"
                && d["expected_predicate"]
                    .as_str()
                    .is_some_and(|e| e.contains("path.reviewed") || e.contains("path.changed"))),
        "{fail}"
    );
    let stalled = graph.replacen("if (signal) { 2 } else { 1 }", "0", 1);
    let fail = audit(&stalled, &flags, false);
    assert!(
        fail["diagnostics"].as_array().unwrap().iter().any(
            |d| d["id"] == "AX-PROOF-008" && d["expected_predicate"] == "routed(nodes, states)"
        ),
        "{fail}"
    );
    // A changed expression helper has its own consistent new contract.
    // The planner must still reject resetting completed work to ready.
    let reset = graph.replacen("{ state }", "{ if (state == 3) { 1 } else { state } }", 1);
    let fail = audit(&reset, &flags, false);
    assert!(
        fail["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-PROOF-008"
                && d["expected_predicate"]
                    .as_str()
                    .is_some_and(|e| e.contains("nodes[k].state"))),
        "{fail}"
    );
    // A weaker public postcondition still describes the implementation,
    // but no longer supplies the caller with the fact it needs.
    let weak = graph.replace(
        "g.nodes[k].state == 0 or",
        "g.nodes[k].state == 0 or g.nodes[k].state == 3 or",
    );
    assert_ne!(weak, graph);
    let fail = audit(&format!("{weak}{caller}"), &flags, false);
    require_caller_failure(&fail);
}

#[test]
fn booking_decision_requires_sound_and_complete_private_evidence() {
    let src = include_str!("../../../examples/booking.ax");
    let flags = ["audit", "--contracts"];
    audit(src, &flags, true);
    // Execute the actual JSON assertions as well as checking the typed result.
    audit(src, &["test", "--profile=verified-release"], true);
    for (from, to) in [
        ("return j;", "return i;"),
        ("return i;", "return 0;"),
        ("conflict(xs, i) < i", "conflict(xs, i) == i"),
    ] {
        let broken = src.replacen(from, to, 1);
        assert_ne!(broken, src);
        let fail = audit(&broken, &flags, false);
        assert_eq!(fail["verification"]["unknown"], 0, "{fail}");
        assert!(
            fail["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| matches!(d["id"].as_str(), Some("AX-PROOF-001" | "AX-PROOF-008"))),
            "{fail}"
        );
    }
}

#[test]
fn contract_timeout_is_explicit_and_positive() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/04_median.ax");
    for (flags, expected) in [
        (vec!["--contracts", "--timeout-ms", "10000"], 0),
        (vec!["--contracts", "--timeout-ms=0"], 2),
        (vec!["--contracts", "--timeout-ms=broken"], 2),
        (vec!["--contracts", "--timeout-ms=1", "--timeout-ms=2"], 2),
        (vec!["--mutations", "--timeout-ms=1"], 2),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .arg("audit")
            .args(flags)
            .arg(file)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
    }
}
