use std::fs;
use std::process::Command;

fn axiomc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_axiomc"))
}

#[test]
fn viz_json_and_html_for_state_machine() {
    let dir = std::env::temp_dir().join("axiom_viz_test_states");
    let _ = fs::create_dir_all(&dir);
    let ax = dir.join("machine.ax");
    fs::write(
        &ax,
        r#"
enum State { Idle, Active, Done }
enum Event { Start, Finish }

pub fn step(s: State, e: Event) -> State
    ensures (not (e == Event::Start) or result == State::Active)
    ensures (not (e == Event::Finish) or result == State::Done)
{
    match (e) {
        Event::Start => { return State::Active; },
        Event::Finish => { return State::Done; }
    }
}
"#,
    )
    .unwrap();

    // JSON output
    let out = axiomc()
        .args(["viz", ax.to_str().unwrap(), "--format=json", "--no-proofs"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["states"]["nodes"].as_array().unwrap().len(), 5);
    assert!(!json["states"]["edges"].as_array().unwrap().is_empty());
    assert!(!json["flow"]["nodes"].as_array().unwrap().is_empty());

    // HTML output
    let html_path = dir.join("out.html");
    let out = axiomc()
        .args([
            "viz",
            ax.to_str().unwrap(),
            "--out",
            html_path.to_str().unwrap(),
            "--no-proofs",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("window.AXIOM_VIZ"));
    assert!(html.contains("Event::Start"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn viz_otel_schema_and_metrics_overlay() {
    let dir = std::env::temp_dir().join("axiom_viz_test_otel");
    let _ = fs::create_dir_all(&dir);
    let ax = dir.join("calc.ax");
    fs::write(
        &ax,
        r#"
pub fn double(x: I64) -> I64
    requires (x >= 0 and x <= 1000)
    ensures (result == x + x)
{
    return x + x;
}
"#,
    )
    .unwrap();

    // OTel schema
    let out = axiomc()
        .args(["viz", ax.to_str().unwrap(), "--otel-schema"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let schema: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(schema["schema_version"], "axiom-otel/v1");
    assert_eq!(schema["functions"].as_array().unwrap().len(), 1);

    // Metrics overlay
    let metrics_path = dir.join("metrics.json");
    fs::write(
        &metrics_path,
        r#"{"window": "1h", "functions": {"double": {"calls": 420, "errors": 0, "p95_ms": 0.5}}}"#,
    )
    .unwrap();
    let out = axiomc()
        .args([
            "viz",
            ax.to_str().unwrap(),
            "--format=json",
            "--no-proofs",
            "--metrics",
            metrics_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["otel"]["enabled"], true);
    assert_eq!(json["otel"]["total_calls"], 420);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn viz_distinguishes_errors_skips_and_release_proofs() {
    let dir = std::env::temp_dir().join(format!("axiom-viz-status-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("counter.ax");
    fs::write(
        &file,
        "fn bump(n: U64) -> U64 ensures (result > n) { return n + 1; }",
    )
    .unwrap();
    let run = |opts: &[&str]| {
        axiomc()
            .arg("viz")
            .arg(&file)
            .arg("--format=json")
            .args(opts)
            .output()
            .unwrap()
    };
    let skipped = run(&["--no-proofs"]);
    assert!(skipped.status.success());
    let data: serde_json::Value = serde_json::from_slice(&skipped.stdout).unwrap();
    assert_eq!(data["summary"]["status"], "skipped");
    assert_ne!(data["flow"]["nodes"][0]["tag"], "z3 proved");
    let strict = "--profile=verified-release";
    assert_eq!(run(&[strict, "--no-proofs"]).status.code(), Some(2));
    assert_eq!(
        run(&[strict, "--skip-proofs", "--otel-schema"])
            .status
            .code(),
        Some(2)
    );
    let failed = run(&[strict]);
    assert_eq!(failed.status.code(), Some(1));
    let data: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(data["summary"]["status"], "error");
    assert_eq!(data["summary"]["diagnostics"][0]["id"], "AX-PROOF-006");
    assert_ne!(data["flow"]["nodes"][0]["tag"], "z3 proved");
    assert_eq!(run(&[strict, "--otel-schema"]).status.code(), Some(1));
    fs::write(&file, "fn bad(n: U64) -> U64 { return false; }").unwrap();
    let bad = run(&["--no-proofs"]);
    assert_eq!(bad.status.code(), Some(1));
    let data: serde_json::Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(data["summary"]["status"], "error");
    assert_eq!(data["summary"]["proved"], 0);
    let html = axiomc().arg("viz").arg(&file).output().unwrap();
    assert!(!html.status.success());
    assert!(String::from_utf8(html.stdout)
        .unwrap()
        .contains("\"status\":\"error\""));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn viz_rejects_missing_solver_and_reports_contract_failure() {
    let dir = std::env::temp_dir().join(format!("axiom-viz-proof-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("wrong.ax");
    fs::write(
        &file,
        "fn wrong(n: U64) -> U64 ensures (result > n) { return n; }",
    )
    .unwrap();
    for (no_solver, id) in [(true, "AX-SMT-001"), (false, "AX-PROOF-001")] {
        let mut cmd = axiomc();
        if no_solver {
            cmd.env("PATH", &dir);
        }
        let out = cmd
            .arg("viz")
            .arg(&file)
            .arg("--format=json")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(data["summary"]["status"], "error");
        assert_eq!(data["summary"]["diagnostics"][0]["id"], id);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn viz_resolves_imported_spans_and_preserves_inputs() {
    let dir = std::env::temp_dir().join(format!("axiom-viz-import-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let dep = dir.join("dep.ax");
    let root = dir.join("entry.ax");
    let helper = "pub fn helper(x: U64) -> U64 ensures (result == x) { return x; }";
    fs::write(&dep, helper).unwrap();
    fs::write(
        &root,
        "import \"dep.ax\";\nfn caller(y: U64) -> U64 ensures (result == y) { return helper(y); }",
    )
    .unwrap();
    let out = axiomc()
        .arg("viz")
        .arg(&root)
        .args(["--format=json", "--profile=verified-release"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["summary"]["status"], "verified");
    let nodes = data["flow"]["nodes"].as_array().unwrap();
    let node = nodes.iter().find(|n| n["title"] == "helper").unwrap();
    assert_eq!(node["source"], helper.strip_prefix("pub ").unwrap());
    assert_eq!(node["ensures"][0], "result == x");
    let out = axiomc()
        .arg("viz")
        .arg(&root)
        .arg("--out")
        .arg(&dep)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(fs::read_to_string(&dep).unwrap(), helper);
    let metrics = dir.join("snapshot.json");
    for bad in [
        r#"{}"#,
        r#"{"functions":{"helper":{"calls":-1}}}"#,
        r#"{"edges":{"foo":"bad"}}"#,
        r#"{"functions":{"a":{"calls":18446744073709551615},"b":{"calls":1}}}"#,
    ] {
        fs::write(&metrics, bad).unwrap();
        let out = axiomc()
            .arg("viz")
            .arg(&root)
            .args(["--no-proofs", "--metrics"])
            .arg(&metrics)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
    }
    fs::remove_dir_all(dir).unwrap();
}
