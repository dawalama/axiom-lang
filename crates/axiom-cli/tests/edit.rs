use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str, source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("axiom-edit-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.ax"), source).unwrap();
        Self(dir)
    }

    fn source(&self) -> String {
        fs::read_to_string(self.0.join("main.ax")).unwrap()
    }

    fn run(&self, args: &[&str], stdin: &str, ok: bool, solver: bool) -> Value {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_axiomc"));
        cmd.current_dir(&self.0)
            .args(["edit", "main.ax"])
            .args(args);
        if !solver {
            cmd.env("PATH", "");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        if !stdin.is_empty() {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), ok, "{data}");
        assert_eq!(data["status"] == "error", !ok, "{data}");
        data
    }

    fn inspect(&self, name: &str) -> String {
        let data = self.run(&[name], "", true, true);
        assert_eq!(data["status"], "inspected");
        data["snapshot"].as_str().unwrap().to_owned()
    }

    fn reject(&self, name: &str, hash: &str, edits: Value) -> Value {
        let before = self.source();
        let data = self.run(
            &[name, "--snapshot", hash, "--edits", "-", "--in-place"],
            &edits.to_string(),
            false,
            true,
        );
        assert_eq!(self.source(), before);
        data
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preview_and_apply_use_original_ranges_and_preserve_other_functions() {
    let src = "// π\r\nfn keep(x: U64) -> U64 { return x; }\r\npub fn copy(x: U64) -> U64 ensures (result == x) { let y: U64 = x; return y; }\r\n";
    let f = Fixture::new("apply", src);
    let hash = f.inspect("copy");
    let edits = json!([["let y:", "let value:"], ["return y;", "return value;"]]);
    let preview = f.run(
        &["copy", "--edits", "-", "--snapshot", &hash],
        &edits.to_string(),
        true,
        true,
    );
    assert_eq!(preview["status"], "preview");
    assert_eq!(preview["functions"][0]["name"], "copy");
    assert_eq!(preview["functions"][0]["public"], true);
    assert!(preview["functions"][0]["source"]
        .as_str()
        .unwrap()
        .contains("return value;"));
    assert_eq!(preview["profile"], "verified-release");
    assert!(preview["compatibility_proved"].as_u64().unwrap() > 0);
    assert_eq!(f.source(), src);
    fs::write(f.0.join("changes.json"), edits.to_string()).unwrap();
    let applied = f.run(
        &[
            "copy",
            "--snapshot",
            &hash,
            "--edits",
            "changes.json",
            "--in-place",
        ],
        "",
        true,
        true,
    );
    assert_eq!(applied["status"], "applied");
    assert_eq!(preview["functions"], applied["functions"]);
    assert_eq!(
        f.source(),
        src.replace("let y:", "let value:")
            .replace("return y;", "return value;")
    );
    assert_eq!(f.reject("copy", &hash, edits)["id"], "AX-PATCH-001");
}

#[test]
fn edits_are_unambiguous_and_bounded_by_the_original_function() {
    let f = Fixture::new(
        "scope",
        "fn f(x: U64) -> U64 ensures (result == x) { let aaa: U64 = x; return aaa; }",
    );
    let hash = f.inspect("f");
    for changes in [
        json!([]),
        json!([["", "x"]]),
        json!([["a", "x"]]),
        json!([["aaa:", "aaa:"]]),
        json!([["absent", "x"]]),
        json!([["return aaa;", "return x;"], ["let aaa", "let b"]]),
        json!([["let aaa", "let b"], ["aaa:", "b:"]]),
        json!([["let aaa", "let b"], ["b:", "c:"]]),
        json!([["U64 ensures", "U64 requires (x == 0) ensures"]]),
        json!([["result == x", "result >= 0"]]),
        json!([["x: U64", "x: U32"]]),
        json!([["return aaa;", "return x; } fn extra() -> U64 { return 1;"]]),
        json!([["return aaa;", "return ;"]]),
    ] {
        f.reject("f", &hash, changes);
    }
    for args in [
        &["f", "--in-place"][..],
        &["f", "--edits", "-", "--in-place"],
        &["f", "--snapshot", &hash],
        &["f", "--no-proofs"],
    ] {
        f.run(args, "", false, true);
    }
}

#[test]
fn imported_source_is_bound_to_the_snapshot_and_checked() {
    let f = Fixture::new(
        "imports",
        "import \"dep.ax\"; fn f(x: U64) -> U64 ensures (result == x) { return x; }",
    );
    let dep = f.0.join("dep.ax");
    fs::write(
        &dep,
        "pub fn copy(n: U64) -> U64 ensures (result == n) { return n; }",
    )
    .unwrap();
    let hash = f.inspect("f");
    let edits = json!([["return x;", "return copy(x);"]]);
    f.run(
        &["f", "--edits", "-", "--snapshot", &hash],
        &edits.to_string(),
        true,
        true,
    );
    f.run(&["copy"], "", false, true);
    fs::write(
        &dep,
        "pub fn copy(n: U64) -> U64 ensures (result == n) { return 0; }",
    )
    .unwrap();
    assert_eq!(f.reject("f", &hash, edits.clone())["id"], "AX-PATCH-001");
    assert_eq!(
        f.reject("f", &f.inspect("f"), edits)["stage"],
        "verification"
    );
}

#[test]
fn rejects_broken_callers_overflow_and_missing_solver() {
    let f=Fixture::new("strict","fn copy(x: U64) -> U64 { return x; } fn caller(x: U64) -> U64 ensures (result == x) { return copy(x); }");
    let hash = f.inspect("copy");
    for (expr, id) in [("0", "AX-PROOF-001"), ("x + 1", "AX-PROOF-006")] {
        let d = f.reject(
            "copy",
            &hash,
            json!([["return x;", format!("return {expr};")]]),
        );
        assert!(
            d["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["id"] == id),
            "{d}"
        );
    }
    let before = f.source();
    let d = f.run(
        &["copy", "--snapshot", &hash, "--edits", "-", "--in-place"],
        r#"[["return x;", "return (x);"]]"#,
        false,
        false,
    );
    assert_eq!(d["diagnostics"][0]["id"], "AX-SMT-001");
    assert_eq!(f.source(), before);
}

#[test]
fn can_repair_a_missing_guarantee_but_cannot_change_a_specification_helper() {
    let f=Fixture::new("helper","fn copy(x: U64) -> U64 { let y: U64 = 0; y = x; return y; } fn caller(x: U64) -> U64 ensures (result == x) { return copy(x); }");
    let hash = f.inspect("copy");
    let d = f.run(
        &["copy", "--snapshot", &hash, "--edits", "-", "--in-place"],
        r#"[["{ let", "ensures (result == x) { let"]]"#,
        true,
        true,
    );
    assert_eq!(d["functions"][0]["postconditions"], 1);
    let g=Fixture::new("spec","fn allowed(x: U64) -> Bool { return x > 0; } fn valid(x: U64) -> Bool ensures (result == allowed(x)) { return allowed(x); }");
    let rejected = g.reject(
        "allowed",
        &g.inspect("allowed"),
        json!([["x > 0", "x >= 0"]]),
    );
    assert_eq!(rejected["stage"], "compatibility");
    assert_eq!(rejected["diagnostics"][0]["id"], "AX-COMPAT-006");
}

#[test]
fn coordinated_repairs_are_explicit_and_all_or_nothing() {
    let source="fn a(x: U64) -> U64 ensures (result == x) { return 0; }\nfn untouched() -> U64 { return 2; }\nfn b(x: U64) -> U64 ensures (result == x) { return 1; }";
    let f = Fixture::new("group", source);
    let changes = json!([
        ["return 0;", "let n: U64 = x; return n;"],
        ["return 1;", "return x;"]
    ]);
    let a = f.inspect("a");
    assert_eq!(
        f.reject("a", &a, json!([changes[0]]))["stage"],
        "verification"
    );
    assert_eq!(f.reject("a,b", &a, changes.clone())["id"], "AX-PATCH-001");
    let both = f.inspect("a,b");
    for edits in [
        json!([changes[0]]),
        json!([changes[0], ["return 1;", "return 3;"]]),
        json!([changes[0], ["return 2;", "return 0;"], changes[1]]),
        json!([changes[0], ["result == x", "true"], changes[1]]),
        json!([changes[0], ["b(x: U64)", "b(z: U64)"], changes[1]]),
    ] {
        f.reject("a,b", &both, edits);
    }
    let applied = f.run(
        &["a,b", "--snapshot", &both, "--edits", "-", "--in-place"],
        &changes.to_string(),
        true,
        true,
    );
    assert_eq!(applied["functions"].as_array().unwrap().len(), 2);
    assert_eq!(
        f.source(),
        source
            .replace("return 0;", "let n: U64 = x; return n;")
            .replace("return 1;", "return x;")
    );
}

#[test]
fn rejects_invalid_targets_and_unusable_edits() {
    let f = Fixture::new("invalid", "fn positive(n: U64) -> Bool = n > 0;\n@test fn smoke() -> Unit { return (); }\nfn f(x: U64) -> U64 { return x; }");
    for target in ["missing", "positive", "smoke", "f,f"] {
        assert_eq!(f.run(&[target], "", false, true)["id"], "AX-EDIT-002");
    }
    let hash = f.inspect("f");
    let before = f.source();
    for raw in ["not JSON", "[[\"return x;\"]]", "{}"] {
        let data = f.run(
            &["f", "--snapshot", &hash, "--edits", "-", "--in-place"],
            raw,
            false,
            true,
        );
        assert_eq!(data["id"], "AX-EDIT-003");
        assert_eq!(f.source(), before);
    }
}

#[test]
fn overlapping_matches_and_ill_typed_baselines_fail_closed() {
    let f = Fixture::new("overlap", "fn f(aaa: U64) -> U64 { return 0; }");
    let hash = f.inspect("f");
    assert_eq!(
        f.reject("f", &hash, json!([["aa", "x"]]))["id"],
        "AX-EDIT-003"
    );
    let f = Fixture::new("baseline", "fn f() -> U64 { return false; }");
    let hash = f.inspect("f");
    assert_eq!(
        f.reject("f", &hash, json!([["false", "0"]]))["stage"],
        "baseline"
    );
}

#[cfg(unix)]
#[test]
fn applying_through_a_symlink_preserves_both_link_and_target() {
    let f = Fixture::new("link", "fn f() -> U64 { return 0; }");
    let path = f.0.join("main.ax");
    fs::rename(&path, f.0.join("target.ax")).unwrap();
    std::os::unix::fs::symlink("target.ax", &path).unwrap();
    let hash = f.inspect("f");
    assert_eq!(f.reject("f", &hash, json!([["0", "1"]]))["id"], "AX-IO-001");
    assert!(path.is_symlink());
}
