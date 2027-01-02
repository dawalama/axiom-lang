use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

struct Project(PathBuf);
impl Project {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("axiom-runner-{}-{label}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn build(&self, example: &str, entry: &str, flags: &[&str]) -> Output {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(example);
        Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .arg("build")
            .arg(path)
            .args(["--target=runner", "--entry", entry, "--out-dir"])
            .arg(&self.0)
            .args(flags)
            .output()
            .unwrap()
    }
    fn runner(&self) -> Command {
        Command::new(
            self.0
                .join("target/debug")
                .join(format!("axiom-runner{}", std::env::consts::EXE_SUFFIX)),
        )
    }
    fn send(&self, input: &str, success: bool) -> Value {
        let mut child = self
            .runner()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let reply = child.wait_with_output().unwrap();
        assert_eq!(reply.status.success(), success, "{:?}", reply);
        let body: Value = serde_json::from_slice(&reply.stdout).unwrap();
        assert_eq!(body["protocol"], "axiom.batch.v1");
        assert_eq!(body.get("results").is_some(), success);
        assert_eq!(body.get("error").is_some(), !success);
        body
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
const STRICT: &[&str] = &["--profile=verified-release"];

#[test]
fn batch_contract_identity_and_checked_rebuild() {
    let project = Project::new("batch");
    let built = project.build("04_median.ax", "median", STRICT);
    assert!(built.status.success(), "{built:?}");
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("axiom.manifest.json")).unwrap()).unwrap();
    let described = project.runner().arg("--describe").output().unwrap();
    assert!(described.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&described.stdout).unwrap(),
        manifest
    );
    assert_eq!(manifest["runner"]["contract"]["params"][0]["name"], "a");
    let result = project.send(
        "[[9,2,4],[0,7,7],[18446744073709551615,1,18446744073709551615]]",
        true,
    );
    assert_eq!(result["entry"], "median");
    assert_eq!(result["results"], json!([4, 7, u64::MAX]));
    assert_eq!(result["sha256"], manifest["sources"][0]["sha256"]);
    assert_eq!(project.send("[]", true)["results"], json!([]));
    for (bad, code) in [
        ("null", "invalid_batch"),
        ("[[]] junk", "invalid_batch"),
        ("[1]", "invalid_row"),
        ("[[1,2]]", "arity"),
        ("[[1,-1,0]]", "argument"),
        ("[[1,18446744073709551616,0]]", "argument"),
        ("[[1,true,0]]", "argument"),
        ("[[1,1.0,0]]", "argument"),
    ] {
        assert_eq!(project.send(bad, false)["error"]["code"], code);
    }
    let built = project.build("limits.ax", "within", STRICT);
    assert!(built.status.success(), "{built:?}");
    let result = project.send("[[[5],[7]],[[9],[7]]]", true);
    assert_eq!(result["entry"], "within");
    assert_ne!(result["sha256"], manifest["sources"][0]["sha256"]);
    assert_eq!(result["results"], json!([true, false]));
    let error = &project.send("[[[],[]],[[1],[]]]", false)["error"];
    assert_eq!(error["row"], 2);
    assert_eq!(error["code"], "precondition");
    assert!(error["message"].as_str().unwrap().contains("list_len"));
    let error = &project.send("[[[1],[false]]]", false)["error"];
    assert_eq!(error["argument"], 2);
}

#[test]
fn reject_unverified_private_and_unsupported_entries() {
    let project = Project::new("invalid");
    for (file, name, flags, message) in [
        ("04_median.ax", "median", &[][..], "verified-release"),
        (
            "04_median.ax",
            "median",
            &["--profile=verified-release", "--skip-proofs"][..],
            "forbidden",
        ),
        ("04_median.ax", "between", STRICT, "public function"),
        ("04_median.ax", "missing", STRICT, "public function"),
        ("selection.ax", "choose_quote", STRICT, "single source"),
        ("05_stock.ax", "restock", STRICT, "pure function"),
    ] {
        let result = project.build(file, name, flags);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{result:?}"
        );
        assert!(!project.0.join("axiom.manifest.json").exists());
    }
}
