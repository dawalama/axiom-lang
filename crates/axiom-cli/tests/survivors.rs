use serde_json::{json, Value};
use std::{fs, process::Command};

fn run(source: &str, flags: &[&str], code: i32) -> Value {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "axiom-survivors-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("case.ax"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .current_dir(&dir)
        .args(flags)
        .args(["case.ax", "--format=json"])
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    if code == 2 {
        return Value::Null;
    }
    serde_json::from_slice(&out.stdout).unwrap()
}

const EXPLAIN: &[&str] = &["audit", "--mutations", "--explain-survivors"];

#[test]
fn equivalent_boundary_is_still_a_survivor_in_both_gates() {
    let src = "pub fn clamp(x: U64, max: U64) -> U64
        ensures (result == if (x < max) { x } else { max })
        { if (x < max) {return x;} return max; }";
    let plain = run(src, &["audit", "--mutations"], 0);
    let mut report = run(src, EXPLAIN, 0);
    assert_eq!(
        report["surviving_mutants"][0]
            .as_object_mut()
            .unwrap()
            .remove("equivalence"),
        Some(json!({"status":"proved_equal"}))
    );
    assert_eq!(report, plain);
    let strict = run(
        src,
        &[
            "audit",
            "--mutations",
            "--explain-survivors",
            "--fail-on-survivors",
        ],
        1,
    );
    assert_eq!(strict["mutants_survived"], 1);
    let review = run(
        src,
        &[
            "review",
            "--base=case.ax",
            "--unique=clamp",
            "--explain-survivors",
        ],
        1,
    );
    assert_eq!(review["compatibility"]["passed"], true);
    assert_eq!(review["mutations"]["passed"], false);
    assert_eq!(
        review["mutations"]["surviving"][0]["equivalence"]["status"],
        "proved_equal"
    );
}

#[test]
fn weak_contract_allows_a_difference_at_the_unsigned_boundary() {
    let src = "pub fn full(x: U64) -> Bool
        requires (x >= 18446744073709551615)
        ensures (result or not result)
        {return x < 18446744073709551615;}";
    let report = run(src, EXPLAIN, 0);
    let e = &report["surviving_mutants"][0]["equivalence"];
    assert_eq!(
        e,
        &json!({"status":"solver_difference","inputs":{"x":u64::MAX},"original":false,"mutated":true}),
        "{report}"
    );
}

#[test]
fn equivalence_respects_domain_without_assuming_output_uniqueness() {
    let src = "pub fn smaller(x: U64, y: U64) -> Bool
        requires (x != y)
        ensures (result or not result)
        { return x < y; }";
    let report = run(src, EXPLAIN, 0);
    assert_eq!(
        report["surviving_mutants"][0]["equivalence"]["status"],
        "proved_equal"
    );
}

#[test]
fn unsupported_leaves_and_calls_stay_unclassified() {
    for src in [
        "fn value(x: U64) -> U64 {return x;}
         pub fn gt(x: U64) -> Bool ensures (true) {return value(value(x)) > 0;}",
        "fn inner(x: U64) -> U64 {return x;}
         fn value(x: U64) -> U64 {return inner(x);}
         pub fn gt(x: U64) -> Bool ensures (true) {return value(x) > 0;}",
        "fn value(x: U64) -> U64 requires (x > 0) {return x;}
         pub fn gt(x: U64) -> Bool requires (x > 0) ensures (true) {return value(x) > 0;}",
        "fn value(x: U64) -> U64 {return x / 2;}
         pub fn gt(x: U64) -> Bool ensures (true) {return value(x) > 0;}",
        "pub fn gt(xs: List[U64]) -> Bool ensures (true) {return list_len(xs) > 0;}",
        "pub fn gt(x: U64) -> Bool ensures (true) {return x / 2 > 0;}",
    ] {
        let report = run(src, EXPLAIN, 0);
        let entries = report["surviving_mutants"].as_array().unwrap();
        assert!(!entries.is_empty());
        for entry in entries {
            assert_eq!(entry["equivalence"]["status"], "unsupported", "{report}");
        }
    }
}

#[test]
fn evidence_requires_strict_proofs_and_cannot_hide_invalid_programs() {
    let src = "pub fn bad(x: U64) -> U64 ensures (true) {return x - 1;}";
    run(
        src,
        &[
            "audit",
            "--mutations",
            "--profile=dev",
            "--explain-survivors",
        ],
        2,
    );
    run(src, &["audit", "--contracts", "--explain-survivors"], 2);
    let rejected = run(src, EXPLAIN, 1);
    assert!(rejected.get("surviving_mutants").is_none());
    assert!(rejected["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == "AX-PROOF-006"));
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .env("PATH", "")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(EXPLAIN)
        .args(["../../examples/04_median.ax", "--format=json"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("AX-SMT-001"));
}

#[test]
fn symmetric_helper_swaps_preserve_median() {
    let report = run(
        include_str!("../../../examples/04_median.ax"),
        &[
            "audit",
            "--mutations",
            "--swap-args",
            "--explain-survivors",
            "--fail-on-survivors",
        ],
        1,
    );
    let entries = report["surviving_mutants"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries
            .iter()
            .filter(|e| e["argument_positions"] == json!([2, 3]))
            .count(),
        2
    );
    for e in entries {
        assert_eq!(e["equivalence"]["status"], "proved_equal", "{report}");
    }
}

#[test]
fn helper_uses_actual_arguments_even_when_names_overlap() {
    let src = "fn pick(x: U64, y: U64) -> U64 ensures (true) { let first = x; return first; }
        pub fn caller(x: U64, y: U64) -> U64 ensures (true) {return pick(y, x);}";
    let report = run(
        src,
        &["audit", "--mutations", "--swap-args", "--explain-survivors"],
        0,
    );
    let e = &report["surviving_mutants"][0]["equivalence"];
    assert_eq!(e["status"], "solver_difference", "{report}");
    assert_ne!(e["original"], e["mutated"]);
    assert_eq!(e["original"], e["inputs"]["y"]);
    assert_eq!(e["mutated"], e["inputs"]["x"]);
}
