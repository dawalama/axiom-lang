use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn axiomc() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_axiomc"))
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn verified_release_profile_blocks_skip_proofs_and_writes_manifest() {
    let root = workspace_root();
    let example = root.join("examples/01_safe_math.ax");

    // 1. `--no-proofs` MUST be rejected under `--profile=verified-release`.
    let rejected = Command::new(axiomc())
        .args([
            "check",
            example.to_str().unwrap(),
            "--profile=verified-release",
            "--no-proofs",
        ])
        .output()
        .expect("run axiomc");
    assert_eq!(rejected.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("forbidden under `--profile=verified-release`"),
        "stderr: {stderr}"
    );

    // 2. Valid overflow-safe program builds under `--profile=verified-release`
    //    and emits `axiom.manifest.json` with SHA-256 hashes.
    let tmp = std::env::temp_dir().join("axiom_v04_release_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let src = tmp.join("safe_inc.ax");
    fs::write(
        &src,
        "fn inc(x: U64) -> U64 requires (x < 1000) ensures (result == x + 1) { return x + 1; }\n",
    )
    .unwrap();
    let out_dir = tmp.join("pkg");
    let built = Command::new(axiomc())
        .args([
            "build",
            src.to_str().unwrap(),
            "--profile=verified-release",
            "--target=rust-lib",
            "--out-dir",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run axiomc build");
    assert!(
        built.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let manifest_text = fs::read_to_string(out_dir.join("axiom.manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest_text).unwrap();
    assert_eq!(manifest["profile"], "verified-release");
    assert_eq!(manifest["verification"]["failed"], 0);
    assert!(manifest["sources"][0]["sha256"]
        .as_str()
        .map(|s| s.len() == 64)
        .unwrap_or(false));
    let proved = manifest["verification_manifest"]["proved_statically"]
        .as_array()
        .unwrap();
    assert!(proved.iter().any(|v| v == "integer_overflow"));
}

#[test]
fn semantic_diff_detects_transformative_refactor_vs_contract_break() {
    let root = workspace_root();
    let step8 = root.join("benchmarks/evolution-eval/step8_policy_change.ax");
    let step9 = root.join("benchmarks/evolution-eval/step9_transformative_refactor.ax");

    let diff = Command::new(axiomc())
        .args([
            "diff",
            step8.to_str().unwrap(),
            step9.to_str().unwrap(),
            "--format=json",
        ])
        .output()
        .expect("run axiomc diff");
    assert!(
        diff.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&diff.stdout),
        String::from_utf8_lossy(&diff.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&diff.stdout).unwrap();
    assert_eq!(report["spec_approval_required"], false);
    assert_eq!(report["contracts_broken"].as_array().unwrap().len(), 0);
    let modified: Vec<&str> = report["functions_modified"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(modified.contains(&"transfer"), "{modified:?}");
    assert!(modified.contains(&"transfer_with_fee"), "{modified:?}");
    assert!(modified.contains(&"tiered_fee_bps"), "{modified:?}");
    assert!(
        report["functions_unchanged"].as_u64().unwrap() >= 6,
        "{report}"
    );
}

#[test]
fn spec_mutation_coverage_rejects_behavioral_mutants() {
    let tmp = std::env::temp_dir().join("axiom_v04_spec_mutants");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // Behavioral mutants targeting the strengthened specs in step1 & step8.
    let mutants: &[(&str, &str)] = &[
        (
            "always charge zero fees",
            "type FeeBps = U64 where (self <= 10000);
fn tiered_fee_bps(amount: U64) -> FeeBps
    ensures (result <= 250)
    ensures (amount < 100000 or result == 50)
    ensures (amount >= 100000 or result == 250)
{ return 0; }",
        ),
        (
            "always charge max fee",
            "type FeeBps = U64 where (self <= 10000);
fn tiered_fee_bps(amount: U64) -> FeeBps
    ensures (result <= 250)
    ensures (amount < 100000 or result == 50)
    ensures (amount >= 100000 or result == 250)
{ return 250; }",
        ),
        (
            "no-op transfer (preserves sum, violates exact balance)",
            "struct TransferOut { sender_after: U64, receiver_after: U64 }
fn transfer(sender: U64, receiver: U64, amount: U64) -> TransferOut
    requires (amount <= sender)
    ensures (result.sender_after == sender - amount)
    ensures (result.receiver_after == receiver + amount)
    ensures (result.sender_after + result.receiver_after == sender + receiver)
{ return TransferOut { sender_after: sender, receiver_after: receiver }; }",
        ),
        (
            "opposite-direction transfer",
            "struct TransferOut { sender_after: U64, receiver_after: U64 }
fn transfer(sender: U64, receiver: U64, amount: U64) -> TransferOut
    requires (amount <= sender)
    requires (amount <= receiver)
    ensures (result.sender_after == sender - amount)
    ensures (result.receiver_after == receiver + amount)
{ return TransferOut { sender_after: sender + amount, receiver_after: receiver - amount }; }",
        ),
        (
            "no-op transfer_with_fee (preserves sum, violates exact fee/balances)",
            "type Money = U64 where (self <= 100000000000);
type FeeBps = U64 where (self <= 10000);
struct FeeTransferOut { sender_after: U64, receiver_after: U64, fee: U64 }
fn transfer_with_fee(sender: Money, receiver: Money, amount: Money, fee_bps: FeeBps) -> FeeTransferOut
    requires (sender >= amount + (amount * fee_bps) / 10000)
    ensures (result.fee == (amount * fee_bps) / 10000)
    ensures (result.sender_after == sender - amount - result.fee)
    ensures (result.receiver_after == receiver + amount)
    ensures (result.sender_after + result.receiver_after + result.fee == sender + receiver)
    ensures (result.fee <= amount)
{ return FeeTransferOut { sender_after: sender, receiver_after: receiver, fee: 0 }; }",
        ),
    ];

    let mut rejected = 0usize;
    for (idx, (label, code)) in mutants.iter().enumerate() {
        let path = tmp.join(format!("mutant_{idx}.ax"));
        fs::write(&path, code).unwrap();
        let out = Command::new(axiomc())
            .args(["check", path.to_str().unwrap(), "--format=json"])
            .output()
            .expect("run axiomc check");
        assert!(
            !out.status.success(),
            "behavioral mutant `{label}` escaped spec verification!"
        );
        rejected += 1;
    }
    assert_eq!(rejected, mutants.len());
}

#[test]
fn differential_runtime_matches_smt_semantics() {
    let tmp = std::env::temp_dir().join("axiom_v04_diff_rt");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let src = tmp.join("diff_check.ax");
    fs::write(
        &src,
        r#"
type Tag = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 4);

@boundary(json)
struct Item {
    tag: Tag,
}

fn euclid_div(a: I64, b: I64) -> I64
    requires (b != 0)
    ensures (result * b <= a)
{
    return a / b;
}

fn main(cap log: Logger) -> Unit {
    let q: I64 = euclid_div(-7, 2);
    log(int_to_str(q));
    let n: U64 = utf8_len("éé");
    log(u64_to_str(n));
    let ok_json: Bytes = str_to_bytes("{\"tag\":\"éé\"}");
    match (Item_parse_json(ok_json)) {
        Ok(it) => { log(it.tag); },
        Err(e) => { log(e); },
    }
    let bad_json: Bytes = str_to_bytes("{\"tag\":\"ééa\"}");
    match (Item_parse_json(bad_json)) {
        Ok(_) => { log("UNEXPECTED_OK"); },
        Err(_) => { log("REJECTED_5_BYTES"); },
    }
    return ();
}
"#,
    )
    .unwrap();

    let run = Command::new(axiomc())
        .args(["run", src.to_str().unwrap()])
        .output()
        .expect("run axiomc run");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    // Last 4 lines are the program's log output.
    let tail = &lines[lines.len().saturating_sub(4)..];
    assert_eq!(
        tail,
        &["-4", "4", "éé", "REJECTED_5_BYTES"],
        "stdout:\n{stdout}"
    );
}

#[test]
fn evolution_stages_pass_verified_release_profile() {
    let root = workspace_root().join("benchmarks/evolution-eval");
    let stages = [
        "step1_transfer.ax",
        "step2_fees.ax",
        "step3_refunds.ax",
        "step4_multicurrency.ax",
        "step5_daily_limits.ax",
        "step6_account_freeze.ax",
        "step7_idempotency.ax",
        "step8_policy_change.ax",
        "step9_transformative_refactor.ax",
    ];
    for stage in stages {
        let path = root.join(stage);
        let out = Command::new(axiomc())
            .args([
                "check",
                path.to_str().unwrap(),
                "--profile=verified-release",
            ])
            .output()
            .expect("run axiomc check");
        assert!(
            out.status.success(),
            "stage `{stage}` failed --profile=verified-release:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn real_rust_host_consumes_axiom_rust_lib() {
    let root = workspace_root();
    let step8 = root.join("benchmarks/evolution-eval/step8_policy_change.ax");
    let tmp = std::env::temp_dir().join("axiom_v04_host_integration");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let lib_dir = tmp.join("ledger_core");
    let build_lib = Command::new(axiomc())
        .args([
            "build",
            step8.to_str().unwrap(),
            "--profile=verified-release",
            "--target=rust-lib",
            "--out-dir",
            lib_dir.to_str().unwrap(),
        ])
        .output()
        .expect("build rust-lib");
    assert!(
        build_lib.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&build_lib.stderr)
    );
    let lib_rs = fs::read_to_string(lib_dir.join("src/lib.rs")).unwrap();
    assert!(
        lib_rs.contains("pub fn transfer_checked("),
        "expected checked host boundary wrapper in generated lib.rs"
    );

    // Create a real host Rust binary crate that imports the verified Axiom crate.
    let host_dir = tmp.join("host_app");
    fs::create_dir_all(host_dir.join("src")).unwrap();
    fs::write(
        host_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "host_app"
version = "0.1.0"
edition = "2021"

[workspace]

[dependencies]
step8_policy_change = {{ path = {:?} }}
"#,
            lib_dir
        ),
    )
    .unwrap();
    fs::copy(root.join("Cargo.lock"), host_dir.join("Cargo.lock")).unwrap();
    fs::write(
        host_dir.join("src/main.rs"),
        r##"
use step8_policy_change::{
    tiered_fee_bps, transfer, transfer_checked, transfer_with_fee, transfer_with_fee_checked,
    TransferRequest_parse_json,
};

fn main() {
    assert_eq!(tiered_fee_bps(50_000), 250);
    assert_eq!(tiered_fee_bps(100_000), 50);
    let t = transfer(1000, 200, 300);
    assert_eq!(t.sender_after, 700);
    assert_eq!(t.receiver_after, 500);
    // Unverified host passing invalid preconditions or refinement violations is rejected.
    assert!(transfer_checked(100, 200, 500).is_err());
    assert!(transfer_with_fee_checked(10000, 500, 5000, 20_000).is_err());
    assert!(transfer_with_fee_checked(10000, 500, 5000, 250).is_ok());
    let f = transfer_with_fee(10000, 500, 5000, 250);
    assert_eq!(f.fee, 125);
    assert_eq!(f.sender_after, 4875);
    let parsed = TransferRequest_parse_json(
        br#"{"from_id":"a1","to_id":"a2","amount":100,"fee_bps":50}"#.to_vec(),
    )
    .expect("valid json");
    assert_eq!(parsed.amount, 100);
    let bad = TransferRequest_parse_json(
        br#"{"from_id":"","to_id":"a2","amount":100,"fee_bps":50}"#.to_vec(),
    );
    assert!(bad.is_err());
    println!("HOST_INTEGRATION_OK");
}
"##,
    )
    .unwrap();

    let run_host = Command::new("cargo")
        .args(["run", "--offline"])
        .current_dir(&host_dir)
        .output()
        .expect("run host app");
    assert!(
        run_host.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_host.stdout),
        String::from_utf8_lossy(&run_host.stderr)
    );
    assert!(String::from_utf8_lossy(&run_host.stdout).contains("HOST_INTEGRATION_OK"));
}
