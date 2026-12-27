use serde_json::Value;
use std::{fs, process::Command};

fn invoke(dir: &std::path::Path, args: &[&str], code: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .current_dir(dir)
        .args(args)
        .arg("--format=json")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    if code == 2 {
        return Value::Null;
    }
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn review_and_visualization_preserve_baseline_evidence() {
    let dir = std::env::temp_dir().join(format!("axiom-review-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = "pub fn allowed(x: U64) -> Bool ensures (result == (x < 10)) {return x < 10;}";
    fs::write(dir.join("approved.ax"), source).unwrap();
    let head = dir.join("head.ax");
    fs::write(&head, source).unwrap();
    let review = |code| {
        invoke(
            &dir,
            &[
                "review",
                "head.ax",
                "--base",
                "approved.ax",
                "--unique=allowed",
            ],
            code,
        )
    };
    let good = review(0);
    assert_eq!(good["status"], "ok");
    assert_eq!(good["mutations"]["killed"], good["mutations"]["total"]);
    assert_eq!(good["contracts"]["passed"], true);
    fs::write(&head, source.replace("< 10", "<= 10")).unwrap();
    let changed = review(1);
    assert_eq!(changed["verification"]["passed"], true);
    assert_eq!(changed["contracts"]["passed"], true);
    assert_eq!(changed["mutations"]["passed"], true);
    assert_eq!(changed["compatibility"]["spec_approval_required"], true);
    let diff = invoke(&dir, &["diff", "approved.ax", "head.ax"], 1);
    let witness = &diff["contracts_broken"][0]["solver_counterexample"]["contract_example"];
    assert_eq!(
        witness,
        &serde_json::json!({"inputs":{"x":10},"allowed_result":true,"violated_old_ensures":[1]})
    );
    assert_eq!(
        changed["compatibility"]["diagnostics"][0]["solver_counterexample"]["contract_example"],
        *witness
    );
    let viz = invoke(
        &dir,
        &[
            "viz",
            "head.ax",
            "--compat-base",
            "approved.ax",
            "--profile=verified-release",
        ],
        1,
    );
    assert_eq!(viz["summary"]["status"], "error");
    assert_eq!(viz["summary"]["compatibility"]["failed"], 1);
    assert!(viz["flow"]["nodes"]
        .to_string()
        .contains("Violated baseline ensures: #1"));
    invoke(
        &dir,
        &[
            "viz",
            "head.ax",
            "--compat-base",
            "approved.ax",
            "--out",
            "approved.ax",
        ],
        2,
    );
    assert_eq!(fs::read_to_string(dir.join("approved.ax")).unwrap(), source);
    invoke(
        &dir,
        &[
            "viz",
            "head.ax",
            "--compat-base",
            "approved.ax",
            "--no-proofs",
        ],
        2,
    );
    invoke(&dir, &["review", "head.ax"], 2);
    invoke(
        &dir,
        &["review", "head.ax", "--base", "approved.ax", "--no-proofs"],
        2,
    );
    let missing = invoke(&dir, &["review", "head.ax", "--base", "missing.ax"], 1);
    assert_eq!(missing["compatibility"]["comparison_complete"], false);
    assert!(missing["compatibility"]["spec_approval_required"].is_null());
    fs::write(&head, source.replace("result == (x < 10)", "true")).unwrap();
    let ambiguous = review(1);
    assert!(
        ambiguous["contracts"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-SPEC-004"),
        "{ambiguous}"
    );
    assert_eq!(ambiguous["mutations"]["passed"], false);
    fs::write(&head, source.replace("return x < 10", "return false")).unwrap();
    let invalid = review(1);
    assert_eq!(invalid["verification"]["passed"], false);
    assert!(invalid["mutations"].is_null());
    fs::remove_dir_all(dir).unwrap();
}
