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

#[test]
fn v05_high_leverage_features_end_to_end() {
    let tmp = std::env::temp_dir().join("axiom_v05_features_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let src = tmp.join("features.ax");
    fs::write(
        &src,
        r#"
@boundary(json)
pub struct Range {
    lo: U64,
    hi: U64,
} invariant (self.lo <= self.hi)

pub fn classify(x: U64) -> U64
    ensures (x < 100 or result == 2)
    ensures (x >= 100 or x < 10 or result == 1)
    ensures (x >= 10 or result == 0)
{
    if (x >= 100) {
        return 2;
    } else if (x >= 10) {
        return 1;
    } else {
        return 0;
    }
}

pub fn count_even_until(limit: U64) -> U64 {
    let i: U64 = 0;
    let count: U64 = 0;
    while (i < limit) {
        i = i + 1;
        if (i == 6) {
            break;
        }
        if (i % 2 != 0) {
            continue;
        }
        count = count + 1;
    }
    return count;
}

pub fn checked_sub(a: U64, b: U64) -> Result[U64, Str]
    ensures (b <= a or is_err(result))
    ensures (b > a or is_ok(result))
    ensures (not is_ok(result) or unwrap_ok(result) == a - b)
{
    if (b > a) {
        return Err("underflow");
    }
    return Ok(a - b);
}

@test
fn test_else_if_and_loop_controls() -> Unit {
    assert(classify(5) == 0);
    assert(classify(50) == 1);
    assert(classify(150) == 2);
    assert(count_even_until(10) == 2);
    return ();
}

@test
fn test_json_round_trip_and_invariant() -> Unit {
    let r: Range = Range { lo: 10, hi: 25 };
    let serialized: Str = Range_to_json(r);
    let parsed: Result[Range, Str] = Range_parse_json(str_to_bytes(serialized));
    assert(is_ok(parsed));
    assert(unwrap_ok(parsed).lo == 10);
    assert(unwrap_ok(parsed).hi == 25);

    let bad: Result[Range, Str] = Range_parse_json(str_to_bytes("{\"lo\":30,\"hi\":10}"));
    assert(is_err(bad));
    return ();
}

@test
fn test_result_helpers() -> Unit {
    let ok: Result[U64, Str] = checked_sub(10, 4);
    assert(is_ok(ok));
    assert(unwrap_ok(ok) == 6);
    let err: Result[U64, Str] = checked_sub(4, 10);
    assert(is_err(err));
    return ();
}
"#,
    )
    .unwrap();

    let out = Command::new(axiomc())
        .args(["test", src.to_str().unwrap(), "--format=json"])
        .output()
        .expect("run axiomc test");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["status"], "ok");
    assert_eq!(report["passed"], 3);
    assert_eq!(report["failed"], 0);
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("axiom_test_{label}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn verified_release_fails_hard_without_z3() {
    let tmp = unique_temp_dir("no_z3_release");
    let src = tmp.join("simple.ax");
    let out_dir = tmp.join("out");
    fs::write(
        &src,
        r#"
fn add_one(x: U64) -> U64
    requires (x < 100)
    ensures (result == x + 1)
{
    return x + 1;
}
fn main() -> Unit { return (); }
"#,
    )
    .unwrap();

    // Run `axiomc check --profile=verified-release` with empty PATH (Z3 unavailable).
    let check_out = Command::new(axiomc())
        .env("PATH", "")
        .args([
            "check",
            src.to_str().unwrap(),
            "--profile=verified-release",
            "--format=json",
        ])
        .output()
        .expect("run axiomc check without z3");
    assert!(
        !check_out.status.success(),
        "verified-release check MUST fail without Z3: stdout={}",
        String::from_utf8_lossy(&check_out.stdout)
    );
    let check_json: serde_json::Value = serde_json::from_slice(&check_out.stdout).unwrap();
    assert_eq!(check_json["status"], "error");
    assert!(
        check_json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "AX-SMT-001"),
        "expected AX-SMT-001 error: {check_json}"
    );

    // Run `axiomc build --profile=verified-release` with empty PATH: must fail and NOT write manifest.
    let build_out = Command::new(axiomc())
        .env("PATH", "")
        .args([
            "build",
            src.to_str().unwrap(),
            "--profile=verified-release",
            "--target=rust-lib",
            "--out-dir",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run axiomc build without z3");
    assert!(
        !build_out.status.success(),
        "verified-release build MUST fail without Z3"
    );
    assert!(
        !out_dir.join("axiom.manifest.json").exists(),
        "no manifest may be written when Z3 is missing"
    );
}

#[test]
fn randomized_differential_soundness_gate() {
    // Deterministically generate diverse well-typed Axiom programs covering
    // branches, loops with break/continue, I64 div/rem/neg, and U64 math.
    // Every program that passes `--profile=verified-release` MUST execute
    // across boundary & pseudo-random inputs without panicking or violating
    // its stated contract at runtime.
    let tmp = unique_temp_dir("diff_soundness");
    let src = tmp.join("diff_suite.ax");

    let mut code = String::new();
    let mut test_calls = String::new();
    let mut seed: u64 = 0x5EED_CAFE_1234_5678;
    let mut next_u64 = || -> u64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    // Generate 12 parameterized verified functions (loops, breaks, continues, branches, div/rem/neg)
    for idx in 0..12 {
        let bound = (next_u64() % 20) + 5;
        let step = (next_u64() % 3) + 1;
        let cap = bound + step;
        match idx % 4 {
            0 => {
                // Loop with early break preserving invariant
                code.push_str(&format!(
                    r#"
fn diff_break_{idx}(limit: U64, stop_at: U64) -> U64
    requires (limit <= {bound})
    ensures (result <= {bound})
{{
    let i: U64 = 0;
    while (i < limit)
        invariant (i <= limit)
        decreases (limit - i)
    {{
        if (i == stop_at) {{
            break;
        }}
        i = i + 1;
    }}
    return i;
}}
"#
                ));
                test_calls.push_str(&format!(
                    "    assert(diff_break_{idx}({bound}, 3) <= {bound});\n    assert(diff_break_{idx}(0, 0) <= {bound});\n"
                ));
            }
            1 => {
                // Loop with continue preserving invariant and strictly decreasing
                code.push_str(&format!(
                    r#"
fn diff_cont_{idx}(limit: U64) -> U64
    requires (limit <= {bound})
    ensures (result <= {bound})
{{
    let i: U64 = 0;
    let acc: U64 = 0;
    while (i < limit)
        invariant (i <= limit)
        invariant (acc <= i)
        decreases (limit - i)
    {{
        i = i + 1;
        if (i % 2 == 0) {{
            continue;
        }}
        acc = acc + 1;
    }}
    return acc;
}}
"#
                ));
                test_calls.push_str(&format!(
                    "    assert(diff_cont_{idx}({bound}) <= {bound});\n    assert(diff_cont_{idx}(0) == 0);\n"
                ));
            }
            2 => {
                // Guarded I64 division, remainder, and negation
                code.push_str(&format!(
                    r#"
fn diff_i64_{idx}(a: I64, b: I64) -> I64
    requires (a >= -100000 and a <= 100000)
    requires (b != 0 and b >= -1000 and b <= 1000)
    ensures (result >= -100000 and result <= 100000)
    ensures (result * b <= a)
{{
    let q: I64 = a / b;
    let r: I64 = a % b;
    let neg_r: I64 = -r;
    if (neg_r > 0) {{
        return q;
    }}
    return q;
}}
"#
                ));
                let a = (next_u64() % 2000) as i64 - 1000;
                let b = ((next_u64() % 17) as i64) + 1;
                test_calls.push_str(&format!(
                    "    assert(diff_i64_{idx}({a}, {b}) * {b} <= {a});\n    assert(diff_i64_{idx}({a}, -{b}) * (-{b}) <= {a});\n"
                ));
            }
            _ => {
                // Multi-branch clamping with U64 arithmetic
                code.push_str(&format!(
                    r#"
fn diff_clamp_{idx}(x: U64) -> U64
    requires (x <= 1000000)
    ensures (result >= {step} and result <= {cap})
{{
    if (x < {step}) {{
        return {step};
    }} else if (x > {cap}) {{
        return {cap};
    }} else {{
        return x;
    }}
}}
"#
                ));
                test_calls.push_str(&format!(
                    "    assert(diff_clamp_{idx}(0) >= {step} and diff_clamp_{idx}(0) <= {cap});\n    assert(diff_clamp_{idx}(999999) >= {step} and diff_clamp_{idx}(999999) <= {cap});\n"
                ));
            }
        }
    }

    code.push_str(&format!(
        r#"
@test
fn run_differential_checks() -> Unit {{
{test_calls}    return ();
}}
"#
    ));
    fs::write(&src, &code).unwrap();

    // Must pass `--profile=verified-release` AND execute all runtime assertions with zero panics.
    let out = Command::new(axiomc())
        .args([
            "test",
            src.to_str().unwrap(),
            "--profile=verified-release",
            "--format=json",
        ])
        .output()
        .expect("run differential soundness suite");
    assert!(
        out.status.success(),
        "differential soundness gate failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["status"], "ok");
    assert_eq!(report["passed"], 1);
    assert_eq!(report["failed"], 0);
}

#[test]
fn limited_audit_samples_across_functions_and_reports_skipped_sites() {
    let tmp = unique_temp_dir("audit_sampling");
    let file = tmp.join("sample.ax");
    fs::write(
        &file,
        r#"
fn add_one(x: U64) -> U64
    requires (x < 100)
    ensures (result == x + 1)
{
    return x + 1;
}

pub fn accepted() -> Bool
    ensures (true)
{
    return true;
}
"#,
    )
    .unwrap();
    let audit = |limit: usize| {
        let output = Command::new(axiomc())
            .args(["audit", "--mutations"])
            .arg(&file)
            .args([
                "--format=json",
                "--fail-on-survivors",
                &format!("--limit={limit}"),
            ])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.success(), report)
    };
    let (ok, first) = audit(1);
    assert!(ok);
    assert_eq!(first["status"], "warning");
    assert_eq!(first["functions_mutated"], 1);
    assert_eq!(first["mutants_killed"], 1);

    let (ok, sample) = audit(2);
    assert!(!ok);
    assert_eq!(sample["functions_with_mutants"], 2);
    assert_eq!(sample["functions_mutated"], 2);
    assert_eq!(sample["mutants_total"], 2);
    assert_eq!(sample["surviving_mutants"][0]["function"], "accepted");
    let skipped = sample["mutants_skipped"].as_u64().unwrap();
    assert!(skipped > 0);

    let (ok, full) = audit(100);
    assert!(!ok);
    assert_eq!(full["mutants_skipped"], 0);
    assert_eq!(full["mutants_total"], skipped + 2);
    assert_eq!(full["surviving_mutants"], sample["surviving_mutants"]);
}

#[test]
fn audit_mutations_reports_spec_coverage_and_surviving_mutants() {
    let tmp = unique_temp_dir("audit_mutations");
    let strong = tmp.join("strong.ax");
    let weak = tmp.join("weak.ax");

    fs::write(
        &strong,
        r#"
fn add_one(x: U64) -> U64
    requires (x < 100)
    ensures (result == x + 1)
{
    return x + 1;
}
"#,
    )
    .unwrap();

    fs::write(
        &weak,
        r#"
fn weak_discount(price: U64) -> U64
    requires (price >= 10 and price <= 1000)
    ensures (result <= price)
{
    return price - 1;
}
"#,
    )
    .unwrap();

    let out_strong = Command::new(axiomc())
        .args([
            "audit",
            "--mutations",
            strong.to_str().unwrap(),
            "--format=json",
        ])
        .output()
        .expect("run axiomc audit on strong spec");
    assert!(out_strong.status.success());
    let j_strong: serde_json::Value = serde_json::from_slice(&out_strong.stdout).unwrap();
    assert!(j_strong["mutants_total"].as_u64().unwrap() >= 2);
    assert_eq!(j_strong["mutants_survived"], 0);
    assert_eq!(j_strong["spec_coverage_pct"], 100.0);

    let out_weak = Command::new(axiomc())
        .args([
            "audit",
            "--mutations",
            weak.to_str().unwrap(),
            "--fail-on-survivors",
            "--format=json",
        ])
        .output()
        .expect("run axiomc audit on weak spec");
    assert!(
        !out_weak.status.success(),
        "--fail-on-survivors must exit non-zero when mutants survive"
    );
    let j_weak: serde_json::Value = serde_json::from_slice(&out_weak.stdout).unwrap();
    assert_eq!(j_weak["status"], "error");
    assert_eq!(j_weak["functions_total"], 1);
    assert_eq!(j_weak["functions_with_specs"], 1);
    assert!(
        j_weak["mutants_survived"].as_u64().unwrap() >= 1,
        "weak spec should allow a mutant to survive: {j_weak}"
    );
}

#[test]
fn i64_min_literal_verifies_and_compiles() {
    let tmp = unique_temp_dir("i64_min_lit");
    let src = tmp.join("min.ax");
    fs::write(
        &src,
        r#"
fn get_min() -> I64
    ensures (result < 0)
{
    let x: I64 = -9223372036854775808;
    return x;
}

@test
fn test_i64_min() -> Unit {
    assert(get_min() < 0);
}
"#,
    )
    .unwrap();

    let out = Command::new(axiomc())
        .args(["test", src.to_str().unwrap(), "--profile=verified-release"])
        .output()
        .expect("run axiomc test on I64::MIN literal");
    assert!(
        out.status.success(),
        "I64::MIN literal should verify and compile cleanly:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn checked_and_widening_integer_casts_verify_and_run() {
    let tmp = unique_temp_dir("int_casts");
    let src = tmp.join("casts.ax");
    fs::write(
        &src,
        r#"
fn widen_sum(a: U8, b: U32) -> U64
    ensures (result == u8_to_u64(a) + u32_to_u64(b))
{
    return u8_to_u64(a) + u32_to_u64(b);
}

fn safe_signed_delta(a: U64, b: U64) -> Option[I64]
    requires (a <= 1000000 and b <= 1000000)
    ensures (is_some(result))
{
    let sa: I64 = u64_to_i64(a)?;
    let sb: I64 = u64_to_i64(b)?;
    return Some(sa - sb);
}

fn nonneg_to_u64(x: I64) -> Option[U64]
    ensures (not (x >= 0) or is_some(result))
    ensures (not (x < 0) or is_none(result))
{
    return i64_to_u64(x);
}

fn clamp_u8(x: U64) -> U8
    ensures (not (x <= 255) or u8_to_u64(result) == x)
    ensures (not (x > 255) or result == 255)
{
    match (u64_to_u8(x)) {
        Some(v) => { return v; }
        None => { return 255; }
    }
}

@test
fn test_casts_runtime() -> Unit {
    assert(widen_sum(200, 1000) == 1200);
    assert(is_some(safe_signed_delta(10, 25)));
    assert(is_none(i64_to_u64(-1)));
    assert(is_none(u64_to_i64(9223372036854775808)));
    assert(clamp_u8(42) == 42);
    assert(clamp_u8(999) == 255);
    return ();
}
"#,
    )
    .unwrap();

    let out = Command::new(axiomc())
        .args(["test", src.to_str().unwrap(), "--profile=verified-release"])
        .output()
        .expect("run axiomc test on integer casts");
    assert!(
        out.status.success(),
        "integer casts should verify and pass runtime tests:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn source_only_inputs_and_invalid_gate_flags() {
    let dir = unique_temp_dir("source_only");
    fs::write(dir.join("input.ax"), "fn f() -> Unit { return (); }").unwrap();
    let run = |args: &[&str]| {
        Command::new(axiomc())
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap()
    };
    let ast = run(&["ast", "input.ax"]);
    assert!(ast.status.success());
    fs::write(dir.join("out.ax.json"), ast.stdout).unwrap();
    fs::write(dir.join("import.ax"), "import \"out.ax.json\";").unwrap();
    for name in ["out.ax.json", "import.ax"] {
        let out = run(&["check", name, "--format=json"]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("AX-AST-001"));
    }
    for flag in [
        "--min-coverage=NaN",
        "--min-coverage=bad",
        "--min-coverage=101",
        "--min-coverage=-1",
        "--limit=0",
        "--limit=oops",
        "--profile=typo",
    ] {
        assert_eq!(
            run(&["audit", "--mutations", "input.ax", flag])
                .status
                .code(),
            Some(2),
            "{flag}"
        );
    }
    for cmd in ["diff", "check-compat"] {
        assert_eq!(
            run(&[cmd, "input.ax", "input.ax", "--timeout-ms=bad"])
                .status
                .code(),
            Some(2)
        );
        let output = Command::new(axiomc())
            .current_dir(&dir)
            .env("PATH", "")
            .args([cmd, "input.ax", "input.ax", "--format=json"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("AX-SMT-001"));
    }
}

#[test]
fn compatibility_includes_struct_inputs_outputs_and_visibility() {
    let dir = unique_temp_dir("invariant_compat");
    let program = |limit| {
        format!("struct S {{ n: U64, }} invariant (self.n <= {limit}) pub fn accept(x: S) -> Unit {{ return (); }} pub fn make() -> S {{ return S {{ n: 0 }}; }}")
    };
    fs::write(dir.join("base.ax"), program(10)).unwrap();
    let run = |args: &[&str]| {
        Command::new(axiomc())
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap()
    };
    for (source, code) in [
        (program(9), "AX-COMPAT-004"),
        (program(11), "AX-COMPAT-005"),
        (program(10).replace("pub fn", "fn"), "AX-COMPAT-002"),
    ] {
        fs::write(dir.join("new.ax"), source).unwrap();
        for args in [
            &["check", "new.ax", "--compat-base=base.ax", "--format=json"][..],
            &["diff", "base.ax", "new.ax", "--format=json"],
            &["check-compat", "base.ax", "new.ax", "--format=json"],
        ] {
            let out = run(args);
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert_eq!(out.status.code(), Some(1), "{args:?} {stdout}");
            assert!(
                stdout.contains(code),
                "{args:?} {stdout} {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

#[test]
fn nested_rust_host_guards_and_manifest_failure() {
    let dir = unique_temp_dir("guarded_host");
    let source = r#"
type Small = U64 where (self <= 10);
struct Interval { lo: Small, hi: Small, } invariant (self.lo <= self.hi)
enum Entry { Empty, Range(Interval) }
fn helper() -> Unit { return (); }
pub fn accept(data: Map[Str, List[Option[Result[Entry, Small]]]]) -> Unit { helper(); return (); }
pub fn same_size(xs: List[U64], ys: List[U64]) -> Bool
    requires (list_len(xs) > 0)
    ensures (result == (list_len(xs) == list_len(ys)))
{ return list_len(xs) == list_len(ys); }
pub fn twice(xs: List[U64]) -> Bool
    requires (list_len(xs) > 0)
    ensures (result)
{ return same_size(xs, xs); }
"#;
    fs::write(dir.join("host.ax"), source).unwrap();
    let build = || {
        Command::new(axiomc())
            .current_dir(&dir)
            .args([
                "build",
                "host.ax",
                "--target=wasm-pkg",
                "--profile=verified-release",
                "--out-dir=lib",
            ])
            .output()
            .unwrap()
    };
    fs::create_dir_all(dir.join("lib/axiom.manifest.json")).unwrap();
    let fail = build();
    assert!(!fail.status.success());
    assert!(
        String::from_utf8_lossy(&fail.stderr).contains("cannot write verification manifest"),
        "{}",
        String::from_utf8_lossy(&fail.stderr)
    );
    fs::remove_dir(dir.join("lib/axiom.manifest.json")).unwrap();
    let out = build();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dts = fs::read_to_string(dir.join("lib/index.d.ts")).unwrap();
    assert!(dts.contains("function accept_checked(") && !dts.contains("function helper("));
    let lib_path = dir.join("lib/src/lib.rs");
    let mut lib = fs::read_to_string(&lib_path).unwrap();
    assert!(!lib.contains("pub fn helper("));
    assert!(!lib.contains("xs.clone()"), "{lib}");
    lib.push_str(r#"
#[test]
fn foreign_values() {
    let public: fn(Vec<u64>, Vec<u64>) -> bool = same_size;
    assert!(twice(vec![7, 8]));
    assert!(!public(vec![1], vec![]));
    assert!(same_size_checked(vec![], vec![]).is_err());
    assert!(std::panic::catch_unwind(|| public(vec![], vec![])).is_err());
    let input = |entry| std::collections::BTreeMap::from([("x".to_string(),vec![None, Some(entry)])]);
    let range = |lo,hi| input(Ok(Entry::Range(Interval {lo,hi})));
    assert!(accept_checked(range(1,10)).is_ok());
    assert!(accept_checked(range(8,3)).is_err());
    assert!(accept_checked(range(1,11)).is_err());
    assert!(accept_checked(input(Err(11))).is_err());
    assert!(std::panic::catch_unwind(|| accept(range(8,3))).is_err());
}
"#);
    fs::write(lib_path, lib).unwrap();
    let out = Command::new("cargo")
        .current_dir(dir.join("lib"))
        .args(["test", "--offline"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
fn executable(path: &std::path::Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn action_distinguishes_changes_from_incomplete_comparisons() {
    let dir = unique_temp_dir("action");
    let script = workspace_root().join(".github/actions/axiom-verify/verify.sh");
    fs::write(
        dir.join("entry.ax"),
        "import \"types.ax\"; fn f(x: T) -> Unit { return (); }",
    )
    .unwrap();
    fs::write(dir.join("types.ax"), "type T = U64 where (self <= 10);").unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["add", "entry.ax", "types.ax"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--no-gpg-sign",
            "-qm",
            "base",
        ],
    ] {
        assert!(Command::new("git")
            .current_dir(&dir)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let run = |base: &str, fail: &str, bin: PathBuf| {
        Command::new("bash")
            .arg(&script)
            .current_dir(&dir)
            .env("AXIOM_FILES", "entry.ax")
            .env("AXIOM_BASE_REF", base)
            .env("AXIOM_FAIL_ON_SPEC_CHANGE", fail)
            .env("AXIOMC_BIN", bin)
            .env("REAL_COMPILER", axiomc())
            .env_remove("GITHUB_STEP_SUMMARY")
            .output()
            .unwrap()
    };
    assert!(run("HEAD", "true", axiomc()).status.success());
    assert!(!run("bad-ref", "false", axiomc()).status.success());
    fs::write(dir.join("types.ax"), "type T = U64 where (self <= 5);").unwrap();
    assert_eq!(run("HEAD", "true", axiomc()).status.code(), Some(1));
    let allowed = run("HEAD", "false", axiomc());
    assert!(
        allowed.status.success()
            && String::from_utf8_lossy(&allowed.stdout).contains("spec_approval_required=true")
    );
    let mock = dir.join("mock");
    for response in ["echo '{}'", "echo '{\"spec_approval_required\": false}'; exit 2", "echo '{\"comparison_complete\":true,\"spec_approval_required\":false,\"contracts_broken\":[],\"contracts_checked\":1,\"contracts_preserved\":1}'; exit 1"] {
        executable(&mock, &format!("#!/bin/sh\nif [ \"$1\" = diff ]; then {response}; else exec \"$REAL_COMPILER\" \"$@\"; fi\n"));
        assert_eq!(run("HEAD","false",mock.clone()).status.code(), Some(2));
    }
}

#[cfg(unix)]
#[test]
fn inconclusive_mutations_cannot_pass_a_gate() {
    let dir = unique_temp_dir("inconclusive");
    fs::write(
        dir.join("test.ax"),
        "fn inc(x: U64) -> U64 requires (x < 20) ensures (result == x + 1) { return x + 1; }",
    )
    .unwrap();
    // Let the baseline run normally, then simulate loss of the solver.
    executable(
        &dir.join("z3"),
        r#"#!/bin/sh
if [ -e started ]; then exit 1; fi
if [ "$1" != "--version" ]; then touch started; fi
PATH="$ORIGINAL_PATH" exec z3 "$@"
"#,
    );
    let path = std::env::var_os("PATH").unwrap();
    let out = Command::new(axiomc())
        .current_dir(&dir)
        .env("ORIGINAL_PATH", &path)
        .env(
            "PATH",
            format!("{}:{}", dir.display(), path.to_string_lossy()),
        )
        .args([
            "audit",
            "--mutations",
            "test.ax",
            "--min-coverage=0",
            "--format=json",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["mutants_inconclusive"], json["mutants_total"]);
    let entries = json["inconclusive_mutants"].as_array().unwrap();
    assert_eq!(
        entries.len() as u64,
        json["mutants_total"].as_u64().unwrap()
    );
    assert_eq!(entries[0]["function"], "inc");
    for entry in entries {
        let reason = &entry["reason"];
        assert!(
            reason["id"].as_str().unwrap().starts_with("AX-SMT-"),
            "{entry}"
        );
        assert!(!reason["message"].as_str().unwrap().is_empty());
        assert!(entry.get("equivalence").is_none());
    }
    assert!(json["surviving_mutants"].as_array().unwrap().is_empty());
    assert_eq!(json["spec_coverage_pct"], 0.0);
    assert_eq!(json["status"], "error");

    executable(
        &dir.join("z3"),
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "Z3 test"; exit 0; fi
while read -r line; do
  case "$line" in *AXIOM_QUERY_DONE*) echo unknown; echo AXIOM_QUERY_DONE;; "(exit)") exit 0;; esac
done
"#,
    );
    fs::write(dir.join("test.ax"), "fn f(x: U64) -> U64 { return x; }").unwrap();
    let out = Command::new(axiomc())
        .current_dir(&dir)
        .env("PATH", &dir)
        .args(["check", "test.ax", "--format=json"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("AX-SMT-003"));
}

#[test]
fn shared_traversal_includes_specifications() {
    let source = "
struct Count { n: U64, } invariant (self.n <= 10)
fn positive(n: U64) -> Bool { return n > 0; }
fn use_count(n: U64) -> Unit requires (positive(n)) { return (); }
";
    let dir = unique_temp_dir("visit");
    let path = dir.join("visit.ax");
    fs::write(&path, source).unwrap();
    let out = Command::new(axiomc())
        .current_dir(&dir)
        .args(["query", "callers", "visit.ax", "positive"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["callers"], serde_json::json!(["use_count"]));
    let parsed = axiom_parser::parse(source);
    let axiom_ast::Item::Struct(item) = &parsed.program.items[0] else {
        panic!()
    };
    let out = Command::new(axiomc())
        .current_dir(&dir)
        .args([
            "patch",
            "visit.ax",
            "--node",
            &item.invariants[0].id.to_string(),
            "--expr",
            "self.n <= 9",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("self.n <= 9"));
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn verified_builtins_match_rust_at_integer_and_utf8_boundaries() {
    let dir = unique_temp_dir("builtin_matrix");
    let mut code = String::from(
        r#"
type NonEmpty = Str where (utf8_len(self) > 0);
fn first_byte(s: NonEmpty) -> U8 { return s[0]; }
fn encoded_len(s: Str) -> U64 ensures (result == str_len(s)) {
    return bytes_len(str_to_bytes(s));
}
fn appended(xs: List[U64]) -> List[U64] ensures (list_len(xs) != 2 or list_get(result, 2) == Some(7)) {
    if (list_len(xs) == 2) { xs = list_push(xs, 7); }
    return xs;
}
fn copied(xs: List[U64]) -> List[U64] ensures (result == xs) {
    return xs;
}
fn lookup(m: Map[U64, U64], k: U64) -> Option[U64]
    ensures (result == map_get(m, k))
{
    return map_get(m, k);
}
struct Selection { flags: List[Bool] }
struct Entry { enabled: Bool, code: U64, bits: List[Bool] }
fn verify_matrix() -> Unit {
    let flags: List[Bool] = list_new();
    flags = list_push(flags, true);
    flags = list_push(flags, false);
    let choice = Selection { flags: flags };
    let blank: List[Bool] = list_new();
    let rows: List[Entry] = list_new();
    rows = list_push(rows, Entry { enabled: true, code: 0, bits: blank });
    rows = list_push(rows, Entry { enabled: false, code: 1, bits: flags });
    assert(all_indices(list_len(rows), i,
        all_indices(list_len(rows[i].bits), j, rows[i].bits[j] == (j < i))));
    assert(not all_indices(list_len(rows), i,
        all_indices(list_len(rows[i].bits), j, rows[i].bits[j])));
    assert(all_indices(list_len(rows), i, rows[i].enabled == (i == 0) and rows[i].code == i));
    assert(all_indices(list_len(choice.flags), i, choice.flags[i] == (i == 0)));
    assert(encoded_len("é🙂") == 6);
    assert(utf8_len(str_append("é", "a")) == 3);
    let empty: List[U64] = list_new();
    let first: List[U64] = list_push(empty, 7);
    let pair: List[U64] = list_push(first, 9);
    assert(list_len(empty) == 0 and list_len(pair) == 2);
    assert(all_indices(0, i, false));
    assert(all_indices(list_len(pair), i, pair[i] <= 9));
    assert(not all_indices(list_len(pair), i, pair[i] < 9));
    assert(list_prefix_lt(list_new(), 0, 0));
    assert(list_prefix_lt(pair, 1, 8));
    assert(not list_prefix_lt(pair, 2, 9));
    assert(list_prefix_le(pair, 2, 9));
    assert(not list_prefix_le(pair, 2, 8));
    assert(not list_prefix_lt(pair, 3, 10));
    assert(not list_prefix_le(pair, 4294967296, 18446744073709551615));
    assert(pair[1] == unwrap_some(list_get(pair, 1)));
    assert(is_none(list_get(first, 1)));
    assert(unwrap_some(list_get(pair, 0)) == 7);
    assert(unwrap_some(list_get(pair, 1)) == 9);
    assert(is_none(list_get(pair, 4294967296)));
    assert(is_none(list_get(pair, 18446744073709551615)));
    assert(list_get(appended(pair), 2) == Some(7));
    let saved: List[U64] = copied(pair);
    pair = list_push(pair, list_len(pair));
    assert(list_len(saved) == 2 and list_len(pair) == 3);
    assert(list_get(pair, 2) == Some(2));
    let table: Map[U64, U64] = map_new();
    table = map_insert(table, 2, 9);
    let snapshot: Map[U64, U64] = table;
    table = map_insert(table, 2, unwrap_some(lookup(table, 2)) + 1);
    assert(lookup(snapshot, 2) == Some(9));
    assert(lookup(table, 2) == Some(10));
    assert(lookup(map_insert(table, 2, 11), 2) == Some(11));
    assert(lookup(table, 2) == Some(10));
"#,
    );
    let widths = [
        ("u8", 0, 255),
        ("u32", 0, u32::MAX as i128),
        ("u64", 0, u64::MAX as i128),
        ("i64", i64::MIN as i128, i64::MAX as i128),
    ];
    for (source, min, max) in widths {
        for (target, lo, hi) in widths {
            if source == target {
                continue;
            }
            let mut values = vec![min, max, lo - 1, lo, hi, hi + 1, 0];
            values.sort();
            values.dedup();
            for v in values.into_iter().filter(|v| (min..=max).contains(v)) {
                let call = format!("{source}_to_{target}({v})");
                if min >= lo && max <= hi {
                    code.push_str(&format!("assert({call} == {v});\n"));
                } else if (lo..=hi).contains(&v) {
                    code.push_str(&format!(
                        "assert(is_some({call})); assert(unwrap_some({call}) == {v});\n"
                    ));
                } else {
                    code.push_str(&format!("assert(is_none({call}));\n"));
                }
            }
        }
    }
    code.push_str(
        r#"
    return ();
}
@test
fn run_matrix() -> Unit {
    verify_matrix();
    assert(first_byte("é") == 195);
    return ();
}
"#,
    );
    fs::write(dir.join("matrix.ax"), code).unwrap();
    let out = Command::new(axiomc())
        .current_dir(&dir)
        .args([
            "test",
            "matrix.ax",
            "--profile=verified-release",
            "--format=json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passed"], 1);
}

#[test]
fn diff_and_check_compat_require_approval_for_nested_refinement_and_spec_helper_changes() {
    let dir = unique_temp_dir("compat_v091");

    // 1. Nested List[Limit] refinement tightening must fail check-compat and set spec_approval_required=true in diff.
    let list_old = dir.join("list_old.ax");
    let list_new = dir.join("list_new.ax");
    fs::write(
        &list_old,
        "type Limit = U64 where (self <= 100);\npub fn count(xs: List[Limit]) -> U64 { return list_len(xs); }\n",
    )
    .unwrap();
    fs::write(
        &list_new,
        "type Limit = U64 where (self <= 50);\npub fn count(xs: List[Limit]) -> U64 { return list_len(xs); }\n",
    )
    .unwrap();

    let diff_list = Command::new(axiomc())
        .args([
            "diff",
            list_old.to_str().unwrap(),
            list_new.to_str().unwrap(),
            "--format=json",
        ])
        .output()
        .unwrap();
    assert_eq!(diff_list.status.code(), Some(1));
    let j_list: serde_json::Value = serde_json::from_slice(&diff_list.stdout).unwrap();
    assert_eq!(j_list["comparison_complete"], true);
    assert_eq!(j_list["spec_approval_required"], true);

    // 2. Helper function referenced by `requires` changed -> diff sets comparison_complete=true, spec_approval_required=true.
    let helper_old = dir.join("helper_old.ax");
    let helper_new = dir.join("helper_new.ax");
    fs::write(
        &helper_old,
        "fn eligible(x: U64) -> Bool { return x <= 100; }\npub fn accept(x: U64) -> U64 requires (eligible(x)) { return x; }\n",
    )
    .unwrap();
    fs::write(
        &helper_new,
        "fn eligible(x: U64) -> Bool { return x <= 50; }\npub fn accept(x: U64) -> U64 requires (eligible(x)) { return x; }\n",
    )
    .unwrap();

    let diff_helper = Command::new(axiomc())
        .args([
            "diff",
            helper_old.to_str().unwrap(),
            helper_new.to_str().unwrap(),
            "--format=json",
        ])
        .output()
        .unwrap();
    assert_eq!(diff_helper.status.code(), Some(1));
    let j_helper: serde_json::Value = serde_json::from_slice(&diff_helper.stdout).unwrap();
    assert_eq!(j_helper["comparison_complete"], true);
    assert_eq!(j_helper["spec_approval_required"], true);
    assert!(j_helper["contracts_broken"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == "AX-COMPAT-006"));
}

#[test]
fn agent_reports_preserve_exit_status_counts_and_verification_scope() {
    let tmp = unique_temp_dir("agent_report");
    let path = tmp.join("probe.ax");
    for (code, expected) in [
        ("fn f() -> U64 ensures (result == 7) { return 7; } pub fn api() -> U64 { return f(); }", 0),
        ("fn f() -> U64 { let mut x: U64 = 0; return x; }", 1),
        ("struct Row { n: U64 } fn fail(r: Row) -> Unit { assert(r.n > 0); return (); }", 1),
        ("fn f(x: U64) -> U64 ensures (result > 5) ensures (result > 6) ensures (result > 7) { return x; }", 1),
    ] {
        fs::write(&path, code).unwrap();
        let run = |format: &str| {
            let out = Command::new(axiomc())
                .arg("check").arg(&path).args(["--profile=verified-release",format])
                .output().unwrap();
            assert_eq!(out.status.code(), Some(expected), "{out:?}");
            serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
        };
        let full = run("--format=json");
        let short = run("--format=agent");
        for field in ["status","verification","verification_manifest"] {
            assert_eq!(short[field],full[field]);
        }
        if expected == 0 {
            assert_eq!(short["public_without_ensures"], serde_json::json!(["api"]));
            assert_eq!(full["public_without_ensures"], short["public_without_ensures"]);
        } else if code.contains("let mut") {
            assert!(short.get("public_without_ensures").is_none());
        }
        let count = full["diagnostics"].as_array().unwrap().len();
        assert_eq!(short["diagnostics"].as_array().unwrap().len(),count.min(2));
        assert_eq!(short["omitted_diagnostics"],count.saturating_sub(2));
        if code.contains("struct Row") {
            for report in [&full, &short] {
                assert_eq!(report["diagnostics"][0]["counterexample_inputs"]["r"]["n"], 0);
            }
        }
        if code.contains("result > 5") {
            assert_eq!(short["diagnostic_counts"]["AX-PROOF-001"],3);
            assert!(short["diagnostics"][0]["solver_counterexample"].get("x").is_some());
        }
    }
    fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn fix_previews_source_without_claiming_verification_and_refuses_partial_writes() {
    let dir = std::env::temp_dir().join(format!("axiom_fix_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("draft.ax");
    let run = |args: &[&str]| {
        Command::new(axiomc())
            .arg("fix")
            .arg(&path)
            .arg("--format=json")
            .args(args)
            .output()
            .unwrap()
    };
    let draft = "fn f(xs: List[U64>) -> U64 ensures (result == 1) { return 0; }";
    fs::write(&path, draft).unwrap();
    let preview = run(&[]);
    assert!(preview.status.success());
    let json: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    let fixed = draft.replace("U64>", "U64]");
    assert_eq!(json["status"], "parsed");
    assert_eq!(json["fixed_source"], fixed);
    assert!(json.get("verification").is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), draft);
    assert!(run(&["--in-place"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), fixed);
    let check = Command::new(axiomc())
        .arg("check")
        .arg(&path)
        .args(["--profile=verified-release", "--format=json"])
        .output()
        .unwrap();
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stdout).contains("AX-PROOF-001"));
    let broken = draft.replace("0;", "0");
    fs::write(&path, &broken).unwrap();
    let error = run(&["--in-place"]);
    assert_eq!(error.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&error.stdout).unwrap();
    assert_eq!(json["status"], "error");
    assert_eq!(json["in_place"], false);
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn patch_rejects_generated_pair_guards_but_accepts_row_literals() {
    let dir = unique_temp_dir("pair_patch");
    let source =
        "fn f(a: U64, b: U64) -> U64 { match (a,b) { (7,2) => {return 1;} _ => {return 0;} } }";
    let path = dir.join("pair.ax");
    fs::write(&path, source).unwrap();
    let parsed = axiom_parser::parse(source);
    let axiom_ast::Item::Fn(f) = &parsed.program.items[0] else {
        panic!()
    };
    let axiom_ast::StmtKind::If { cond, .. } = &f.body.stmts[0].kind else {
        panic!()
    };
    let mut literal = None;
    parsed.program.visit_exprs(&mut |e| {
        if matches!(e.kind, axiom_ast::ExprKind::IntLit { value: 7 }) {
            literal = Some(e.id);
        }
    });
    for (id, ok) in [(cond.id, false), (literal.unwrap(), true)] {
        let output = Command::new(axiomc())
            .current_dir(&dir)
            .args([
                "patch",
                "pair.ax",
                "--node",
                &id.to_string(),
                "--expr",
                "8",
                "--in-place",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            if ok {
                source.replace("(7,2)", "(8,2)")
            } else {
                source.to_owned()
            }
        );
    }
}

#[test]
fn expression_rules_are_executable_proved_and_protected() {
    let dir = unique_temp_dir("predicate");
    let source = r#"
fn minimum(a: U64, b: U64) -> U64 = if (a < b) { a } else { b };
fn previous(n: U32) -> U32 requires (n > 0) = n - 1;
fn byte(x: U8) -> U8 = x;
fn sign(x: I64) -> I64 = if (x < 0) { -1 } else { 1 };
fn small(x: U64) -> Bool = x < 10;
fn eligible(x: U64, open: Bool) -> Bool = open and small(x);
pub fn accept(x: U64, open: Bool) -> Bool
    ensures (result == (open and x < 10))
{ return eligible(x, open); }
@test
fn edges() -> Unit {
    assert(minimum(7, 3) == 3);
    assert(minimum(2, 9) == 2);
    assert(previous(1) == 0);
    assert(byte(255) == 255);
    assert(sign(-20) == -1);
    assert(accept(9, true));
    assert(not accept(10, true));
    assert(not accept(9, false));
    return ();
}
"#;
    let cli = |args: &[&str]| {
        Command::new(axiomc())
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(dir.join("rules.ax"), source).unwrap();
    for cmd in ["check", "test"] {
        let out = cli(&[cmd, "rules.ax", "--profile=verified-release"]);
        assert!(out.status.success(), "{out:?}");
    }
    let out = cli(&[
        "audit",
        "--mutations",
        "rules.ax",
        "--profile=verified-release",
        "--format=json",
    ]);
    assert!(out.status.success(), "{out:?}");
    let audit: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(audit["mutants_killed_by_contract"].as_u64().unwrap() > 0);
    assert_eq!(audit["mutants_inconclusive"], 0);

    for (draft, code) in [
        (
            source.replace("return eligible(x, open);", "return small(x);"),
            "AX-PROOF-001",
        ),
        ("fn f(x: U64) -> Bool = x;".into(), "AX-TYPE-"),
        ("fn f(x: U64) -> U64 = x < 10;".into(), "AX-TYPE-"),
        ("fn f(x: U64) -> U64 = x + 1;".into(), "AX-PROOF-"),
        (
            "fn f(x: U64) -> U64 ensures (result > x) = x;".into(),
            "AX-PROOF-001",
        ),
        (
            "fn f(x: U64) -> U64 requires (x > 0) = x - 1; fn g() -> U64 = f(0);".into(),
            "AX-PROOF-002",
        ),
        (
            "fn valid(x: U64) -> Bool requires (x > 0) = x < 5; fn f() -> Bool = valid(0);".into(),
            "AX-PROOF-002",
        ),
        ("fn f(x: U64) -> Bool = x - 1 < 5;".into(), "AX-PROOF-"),
        ("fn f(x: U64) -> Bool = f(x);".into(), "AX-PROOF-010"),
        (
            "fn f(x: U64) -> Bool ensures (result) = x < 5;".into(),
            "AX-PROOF-001",
        ),
    ] {
        fs::write(dir.join("bad.ax"), draft).unwrap();
        let out = cli(&[
            "check",
            "bad.ax",
            "--profile=verified-release",
            "--format=json",
        ]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(code),
            "{out:?}"
        );
    }
    fs::write(
        dir.join("changed.ax"),
        source.replace("x < 10;", "x <= 10;"),
    )
    .unwrap();
    let out = cli(&["diff", "rules.ax", "changed.ax", "--format=json"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["spec_approval_required"], true);
    fs::write(dir.join("changed.ax"), source.replace("a < b", "a > b")).unwrap();
    let out = cli(&["diff", "rules.ax", "changed.ax", "--format=json"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["spec_approval_required"], true);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn conditional_values_are_lazy_in_contracts_and_compiled_code() {
    let dir = unique_temp_dir("if_value");
    let src = r#"
fn distance(a: U64, b: U64) -> U64
    ensures (result == (if (a >= b) { a - b } else { b - a }))
{
    return if (a < b) { b - a } else { a - b };
}
fn valid(x: U64) -> Bool = if (x == 0) { false } else { 8 / x > 0 };
pub fn price(x: U64) -> U64
    ensures (result == (if (x == 0) { 1 } else if (x <= 8) { 2 } else { 3 }))
{
    let tier: U64 = if (valid(x)) { 2 } else if (x == 0) { 1 } else { 3 };
    return tier;
}
@test
fn examples() -> Unit {
    assert(distance(0, 9) == 9);
    assert(distance(9, 0) == 9);
    assert(price(0) == 1);
    assert(price(8) == 2);
    assert(price(9) == 3);
    return ();
}
"#;
    let invoke = |args: &[&str]| {
        Command::new(axiomc())
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(dir.join("rules.ax"), src).unwrap();
    for cmd in ["check", "test"] {
        let out = invoke(&[cmd, "rules.ax", "--profile=verified-release"]);
        assert!(out.status.success(), "{out:?}");
    }
    let out = invoke(&[
        "audit",
        "--mutations",
        "rules.ax",
        "--profile=verified-release",
        "--format=json",
    ]);
    assert!(out.status.success(), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["mutants_inconclusive"], 0);
    assert!(report["mutants_total"].as_u64().unwrap() >= 5);
    fs::write(dir.join("changed.ax"), src.replace("x <= 8", "x <= 7")).unwrap();
    let out = invoke(&["diff", "rules.ax", "changed.ax", "--format=json"]);
    assert_eq!(out.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["spec_approval_required"], true);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn conditional_values_reject_invalid_or_unsafe_branches() {
    let dir = unique_temp_dir("if_value_errors");
    let invalid = [
        ("fn f(b: Bool) -> U64 { return if (b) { 1 }; }", "AX-PARSE-"),
        ("fn f(b: Bool) -> U64 { return if (b) { 1 } else { false }; }", "AX-TYPE-"),
        ("fn f(x: U64) -> U64 { return if (x) { 1 } else { 0 }; }", "AX-TYPE-"),
        ("fn f(b: Bool, x: U64) -> U64 { return if (b) { 0 } else { 9 / x }; }", "AX-PROOF-003"),
        ("fn f(x: U64) -> U64 { return if (x == 0) { x - 1 } else { 0 }; }", "AX-PROOF-006"),
        ("fn safe(x: U64) -> U64 requires (x > 0) { return x; } fn f(x: U64) -> U64 { return if (x == 0) { safe(x) } else { 0 }; }", "AX-PROOF-002"),
        ("fn f(b: Bool) -> Bool = if (b) { true } else { f(b) };", "AX-PROOF-010"),
        ("fn f(b: Bool) -> Bool = if (b) { true } else { clock_now() > 0 };", "AX-CAP-002"),
        // An early return from `x?` establishes is_some(x) only on the selected path.
        (
            "fn f(b: Bool, x: Option[U64]) -> Option[U64] ensures (b or is_some(result)) {
                let n: U64 = if (b) { x? } else { 0 };
                return x;
            }",
            "AX-PROOF-001",
        ),
        (
            "fn f(b: Bool) -> U64 { return if (b) { 0 } else { 18446744073709551615 + 1 }; }",
            "AX-PROOF-006",
        ),
    ];
    for (src, code) in invalid {
        fs::write(dir.join("bad.ax"), src).unwrap();
        let out = Command::new(axiomc())
            .current_dir(&dir)
            .args([
                "check",
                "bad.ax",
                "--profile=verified-release",
                "--format=json",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{src}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(code),
            "{src}: {out:?}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

fn strict_mutations(source: &str) -> serde_json::Value {
    mutation_report(source, &[], true)
}

fn mutation_report(source: &str, flags: &[&str], success: bool) -> serde_json::Value {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = unique_temp_dir(&format!("guard_mutants_{id}"));
    let file = dir.join("input.ax");
    fs::write(&file, source).unwrap();
    let out = Command::new(axiomc())
        .args([
            "audit",
            "--mutations",
            "--profile=verified-release",
            "--format=json",
        ])
        .args(flags)
        .arg(&file)
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(out.status.success(), success, "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn audit_without_mutants_has_no_coverage_and_fails_a_threshold() {
    let src = "fn identity(x: U64) -> U64 ensures (result == x) { return x; }";
    let report = strict_mutations(src);
    assert_eq!(report["mutants_total"], 0);
    assert_eq!(report["status"], "warning");
    assert_eq!(
        report.get("spec_coverage_pct"),
        Some(&serde_json::Value::Null)
    );
    let gated = mutation_report(src, &["--min-coverage=1"], false);
    assert_eq!(gated["status"], "error");
}

#[test]
fn audit_distinguishes_guard_strength_and_missing_sites() {
    let weak = "struct Flags { blocked: Bool }
        fn ready(permissions: Bool, f: Flags, waiting: Bool) -> U64
            ensures (result <= 4)
        {
            if (permissions and not (f.blocked or waiting)) { return 4; }
            return 0;
        }
        fn identity(x: U64) -> U64 ensures (result == x) { return x; }";
    let report = strict_mutations(weak);
    assert_eq!(
        report["specified_without_mutants"],
        serde_json::json!(["identity"])
    );
    assert_eq!(report["mutants_total"], 3);
    assert_eq!(report["mutants_survived"], 3);
    let sites = report["surviving_mutants"].as_array().unwrap();
    for (site, guard) in sites.iter().zip(["permissions", "f.blocked", "waiting"]) {
        assert_eq!(site["mutation"], format!("negate guard `{guard}`"));
    }
    let exact = weak.replace(
        "result <= 4",
        "(result == 4) == (permissions and not f.blocked and not waiting)",
    );
    let report = strict_mutations(&exact);
    assert_eq!(report["mutants_killed_by_contract"], 3);
    assert_eq!(report["mutants_inconclusive"], 0);
}

#[test]
fn audit_rejects_local_fault_before_caller_assumptions_become_inconsistent() {
    let caller = "fn client() -> U64 requires (enabled()) ensures (result == 2) { return 2; }";
    let helper = "fn enabled() -> Bool ensures (result) { return true; }";
    for src in [format!("{caller}\n{helper}"), format!("{helper}\n{caller}")] {
        let report = strict_mutations(&src);
        assert_eq!(report["mutants_killed_by_contract"], 1, "{report}");
        assert_eq!(report["mutants_inconclusive"], 0);
    }
}

#[test]
fn surviving_helper_edit_still_checks_caller_and_call_guard() {
    let report = strict_mutations(
        "fn client(x: Bool) -> U64 ensures (result == 4) {
            return if (enabled(x)) { 4 } else { 2 };
        }
        fn enabled(x: Bool) -> Bool ensures (true) { return true; }",
    );
    assert_eq!(report["mutants_total"], 2);
    assert_eq!(report["mutants_killed_by_contract"], 2, "{report}");
}

#[test]
fn swapping_equal_type_arguments_exposes_a_weak_caller_contract() {
    let weak = "fn choose(left: U64, right: U64) -> U64 = left;
        pub fn call(a: U64, b: U64) -> U64
            ensures (result == a or result == b) { return choose(a, b); }";
    let ordinary = strict_mutations(weak);
    assert_eq!(ordinary["mutants_total"], 0);
    let flags = ["--swap-args", "--fail-on-survivors"];
    let report = mutation_report(weak, &flags, false);
    assert_eq!(report["argument_swaps"], 1);
    assert_eq!(report["mutants_survived"], 1);
    assert_eq!(report["surviving_mutants"][0]["function"], "call");
    assert_eq!(
        report["surviving_mutants"][0]["argument_positions"],
        serde_json::json!([1, 2])
    );
    assert_eq!(
        report["surviving_mutants"][0]["mutation"],
        "swap `left` and `right` in `choose(a, b)`"
    );
    let exact = weak.replace("result == a or result == b", "result == a");
    let report = mutation_report(&exact, &flags, true);
    assert_eq!(report["mutants_killed_by_contract"], 1);
    assert_eq!(report["mutants_inconclusive"], 0);
}

#[test]
fn argument_swaps_skip_specs_tests_unequal_types_and_identical_arguments() {
    let src = "fn pick(x: U64, y: U64, z: U64, enabled: Bool) -> U64 = x;
        pub fn call(a: U64, b: U64, flag: Bool) -> U64
            ensures (result == pick(a, b, a, flag))
        { return pick(a, a, b, flag); }
        @test fn test_pick() -> Unit { assert(pick(2, 3, 4, true) == 2); return (); }";
    let report = mutation_report(src, &["--swap-args"], true);
    assert_eq!(report["argument_swaps"], 1, "{report}");
    assert_eq!(report["mutants_total"], 1);
    assert_eq!(report["mutants_survived"], 1);
    assert_eq!(
        report["surviving_mutants"][0]["argument_positions"],
        serde_json::json!([2, 3])
    );
    assert_eq!(
        report["surviving_mutants"][0]["mutation"],
        "swap `y` and `z` in `pick(a, a, b, flag)`"
    );
    let capped = mutation_report(
        &src.replace("return pick(a, a, b", "return pick(a, b, a"),
        &["--swap-args", "--limit=1"],
        true,
    );
    assert_eq!(capped["mutants_skipped"], 1);
    assert_eq!(capped["argument_swaps"], 1);
    assert_eq!(capped["mutants_killed_by_contract"], 1);
}

#[test]
fn verification_defaults_to_agent_reports_and_human_text_is_opt_in() {
    let dir = unique_temp_dir("agent_default");
    let path = dir.join("probe.ax");
    for args in [
        &["check", "probe.ax"][..],
        &["test", "probe.ax"],
        &["audit", "--contracts", "probe.ax"],
        &["audit", "--mutations", "probe.ax"],
        &["review", "probe.ax", "--base", "probe.ax"],
        &["diff", "probe.ax", "probe.ax"],
        &["check-compat", "probe.ax", "probe.ax"],
    ] {
        let run = |format: Option<&str>| {
            Command::new(axiomc())
                .current_dir(&dir)
                .args(args)
                .args(format)
                .output()
                .unwrap()
        };
        fs::write(
            &path,
            "pub fn below(x: U64) -> Bool ensures (result == (x < 2)) {return x < 2;}",
        )
        .unwrap();
        let default = run(None);
        assert!(default.status.success(), "{args:?}: {default:?}");
        let parse = |out: &std::process::Output| {
            serde_json::from_slice::<serde_json::Value>(&out.stdout)
                .unwrap_or_else(|_| panic!("{args:?}: {out:?}"))
        };
        let report = parse(&default);
        assert_eq!(report, parse(&run(Some("--format=agent"))));
        if args[0] == "check" {
            assert_eq!(report["omitted_diagnostics"], 0);
        } else {
            assert_eq!(report, parse(&run(Some("--format=json"))));
        }
        let text = run(Some("--format=human"));
        assert_eq!(text.status, default.status);
        assert!(!text.stdout.is_empty());
        assert!(serde_json::from_slice::<serde_json::Value>(&text.stdout).is_err());
        fs::write(&path, "fn broken(").unwrap();
        let error = run(None);
        assert!(!error.status.success());
        assert_eq!(parse(&error)["status"], "error");
    }
}

#[test]
fn comparison_diagnostics_identify_the_invalid_baseline() {
    let dir = unique_temp_dir("invalid_baseline");
    fs::write(dir.join("base.ax"), "fn f() -> U64 { return false; }").unwrap();
    fs::write(dir.join("candidate.ax"), "fn f() -> U64 { return 0; }").unwrap();
    for command in ["diff", "check-compat"] {
        let output = Command::new(axiomc())
            .current_dir(&dir)
            .args([command, "base.ax", "candidate.ax"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["diagnostics"][0]["location"]["file"], "base.ax");
    }
}

#[test]
fn dependency_paths_follow_the_baseline_contract_and_exclude_body_only_calls() {
    let dir = unique_temp_dir("dependency_path");
    let original = r#"
fn limit(x: U64) -> Bool { return x <= 9; }
fn eligible(x: U64) -> Bool { return limit(x); }
pub fn linked(x: U64) -> Bool ensures (result == eligible(x)) { return eligible(x); }
pub fn independent(x: U64) -> Bool ensures (result == (x <= 9)) { return eligible(x); }
"#;
    fs::write(dir.join("approved.ax"), original).unwrap();
    fs::write(
        dir.join("edit.ax"),
        original.replace("return x <= 9", "return 9 >= x"),
    )
    .unwrap();
    for (command, key) in [
        ("diff", "contracts_broken"),
        ("check-compat", "diagnostics"),
    ] {
        let output = Command::new(axiomc())
            .current_dir(&dir)
            .args([command, "approved.ax", "edit.ax"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let errors = report[key].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{report}");
        assert_eq!(errors[0]["id"], "AX-COMPAT-006");
        assert_eq!(
            errors[0]["spec_dependency_path"],
            serde_json::json!(["linked", "eligible", "limit"])
        );
    }
}

#[test]
fn independent_rule_allows_a_rewrite_and_rejects_a_wrong_decision() {
    let dir = unique_temp_dir("independent_rule");
    let original = r#"
fn eligible(x: U64) -> Bool { return x <= 9; }
pub fn accept(x: U64) -> Bool ensures (result == (x <= 9)) { return eligible(x); }
"#;
    fs::write(dir.join("approved.ax"), original).unwrap();
    for (decision, valid) in [("9 >= x", true), ("x <= 10", false)] {
        fs::write(
            dir.join("edit.ax"),
            original.replace("return x <= 9", &format!("return {decision}")),
        )
        .unwrap();
        let run = |args: &[&str]| {
            let out = Command::new(axiomc())
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            (out.status.code(), json)
        };
        let (code, diff) = run(&["diff", "approved.ax", "edit.ax"]);
        assert_eq!(code, Some(0), "{diff}");
        assert_eq!(diff["comparison_complete"], true);
        assert_eq!(diff["spec_approval_required"], false);
        let (code, report) = run(&["check", "edit.ax", "--profile=verified-release"]);
        assert_eq!(code, Some(if valid { 0 } else { 1 }), "{report}");
        assert_eq!(report["verification"]["unknown"], 0);
        if !valid {
            assert_eq!(report["diagnostics"][0]["id"], "AX-PROOF-001");
        }
    }
}

#[test]
fn removing_a_json_boundary_from_an_existing_signature_requires_approval() {
    let dir = unique_temp_dir("json_projection");
    let approved = r#"
@boundary(json)
struct Decision { accepted: Bool }
pub fn decide(x: Bool) -> Decision ensures (result.accepted == x) {
    return Decision { accepted: x };
}
pub fn consume(xs: List[Decision]) -> U64 { return list_len(xs); }
"#;
    fs::write(dir.join("approved.ax"), approved).unwrap();
    fs::write(dir.join("edit.ax"), approved.replace("@boundary(json)", "")).unwrap();
    let diff = |a: &str, b: &str| {
        let output = Command::new(axiomc())
            .current_dir(&dir)
            .args(["diff", a, b])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), report)
    };
    let (code, report) = diff("approved.ax", "edit.ax");
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["comparison_complete"], true);
    assert_eq!(report["spec_approval_required"], true);
    let broken = report["contracts_broken"].as_array().unwrap();
    assert_eq!(broken.len(), 2);
    assert!(broken.iter().all(|d| d["id"] == "AX-COMPAT-002"));
    let (code, report) = diff("edit.ax", "approved.ax");
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["spec_approval_required"], false);
}
