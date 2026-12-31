use serde_json::Value;
use std::{fs, process::Command};

fn run(src: &str, flags: &[&str], exit: i32) -> Value {
    let path = std::env::temp_dir().join(format!(
        "axiom-replay-{}-{}.ax",
        std::process::id(),
        std::thread::current().name().unwrap()
    ));
    fs::write(&path, src).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(flags)
        .arg(&path)
        .output()
        .unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

#[test]
fn replay_survives_a_body_edit() {
    let src = "struct Order { paid: Bool, amount: U64 }
pub fn refund(order: Order, limit: U64) -> U64
    requires (order.paid)
    ensures (result <= order.amount and result <= limit)
{ return order.amount; }";
    let flags = [
        "check",
        "--format=agent",
        "--profile=verified-release",
        "--replay-test",
    ];
    let report = run(src, &flags, 1);
    assert_eq!(report["status"], "error");
    let test = &report["replay_test"];
    assert_eq!(test["status"], "generated", "{report}");
    let source = test["source"].as_str().unwrap();
    assert!(source.contains("assert(order.paid)"), "{source}");
    assert!(
        source.contains("result <= order.amount and result <= limit"),
        "{source}"
    );
    let broken = format!("{src}\n{source}");
    let failed = run(&broken, &["test", "--no-proofs", "--format=json"], 1);
    assert_eq!(failed["failed"], 1, "{failed}");
    let fixed = broken.replace(
        "return order.amount;",
        "return if (order.amount <= limit) { order.amount } else { limit };",
    );
    let passed = run(
        &fixed,
        &["test", "--profile=verified-release", "--format=json"],
        0,
    );
    assert_eq!(passed["passed"], 1);
}

#[test]
fn unavailable_without_complete_inputs() {
    let report = run(
        "fn wrong() -> Bool ensures (result) { return false; }",
        &["check", "--format=json", "--replay-test"],
        1,
    );
    assert_eq!(report["replay_test"]["status"], "unavailable", "{report}");
    assert!(report["replay_test"].get("source").is_none());
}

#[test]
fn optional_and_lossless() {
    let src="fn wrong(x: U64) -> Bool requires (x == 18446744073709551615) ensures (result) { return false; }";
    let default = run(src, &["check", "--format=json"], 1);
    assert!(default.get("replay_test").is_none());
    let report = run(src, &["check", "--format=json", "--replay-test"], 1);
    assert!(
        report["replay_test"]["source"]
            .as_str()
            .is_some_and(|s| s.contains("let x: U64 = 18446744073709551615;")),
        "{report}"
    );
}

#[test]
fn missing_evidence_never_becomes_a_test() {
    for src in [
        "fn invalid(",
        "fn skip(xs: List[Str]) -> Bool ensures (result) { return false; }",
        "fn zero(x: U64) -> U64 { return 1 / x; }",
    ] {
        let report = run(src, &["check", "--format=agent", "--replay-test"], 1);
        assert_eq!(report["status"], "error");
        assert_eq!(report["replay_test"]["status"], "unavailable", "{report}");
    }
}

#[test]
fn requires_proofs_and_structured_output() {
    for extra in [vec!["--format=json", "--no-proofs"], vec!["--format=human"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["check", "unused.ax", "--replay-test"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("--replay-test requires"));
    }
}

#[test]
fn list_replay_runs_before_and_after_repair() {
    let src = "fn first(xs: List[U64]) -> U64
        requires (list_len(xs) == 2)
        requires (unwrap_some(list_get(xs, 0)) == 42)
        requires (unwrap_some(list_get(xs, 1)) == 7)
        ensures (result == unwrap_some(list_get(xs, 0)))
        { return 7; }";
    let report = run(
        src,
        &[
            "check",
            "--format=agent",
            "--profile=verified-release",
            "--replay-test",
        ],
        1,
    );
    let test = report["replay_test"]["source"]
        .as_str()
        .unwrap_or_else(|| panic!("{report}"));
    assert!(
        test.contains("xs = list_push(xs, 42);\n    xs = list_push(xs, 7);"),
        "{test}"
    );
    let broken = format!("{src}\n{test}");
    let failed = run(&broken, &["test", "--no-proofs", "--format=json"], 1);
    assert_eq!(failed["failed"], 1, "{failed}");
    let fixed = broken.replace("return 7;", "return unwrap_some(list_get(xs, 0));");
    let passed = run(
        &fixed,
        &["test", "--profile=verified-release", "--format=json"],
        0,
    );
    assert_eq!(passed["passed"], 1);
}

#[test]
fn runtime_success_does_not_discharge_a_loop_proof() {
    let src = "fn count(xs: List[U64]) -> U64
        requires (list_len(xs) == 1)
        ensures (result == list_len(xs))
    {
        let i: U64 = 0;
        let n: U64 = 0;
        while (i < list_len(xs)) invariant (i <= list_len(xs)) decreases (list_len(xs) - i) {
            n = i + 1;
            i = i + 1;
        }
        return n;
    }";
    let report = run(
        src,
        &[
            "check",
            "--format=agent",
            "--profile=verified-release",
            "--replay-test",
        ],
        1,
    );
    assert_eq!(report["replay_test"]["runtime"], "not_run", "{report}");
    let test = report["replay_test"]["source"].as_str().unwrap();
    let replay = format!("{src}\n{test}");
    let passed = run(&replay, &["test", "--no-proofs", "--format=json"], 0);
    assert_eq!(passed["passed"], 1);
    let strict = run(
        &replay,
        &["check", "--format=agent", "--profile=verified-release"],
        1,
    );
    assert_eq!(strict["diagnostic_counts"]["AX-PROOF-001"], 1);
}
