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
