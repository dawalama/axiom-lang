//! Build a checked entry point and embed the same contract used by query.
use std::{fs, path::Path, process::Command};

use axiom_types::{CheckedProgram, ParamInfo, Type};
use serde_json::{json, Value};

fn supported(ty: &Type) -> bool {
    match ty {
        Type::U8 | Type::U32 | Type::U64 | Type::I64 | Type::Bool | Type::Str => true,
        Type::List(inner) => supported(inner),
        _ => false,
    }
}

pub fn build(
    out: &Path,
    entry: &str,
    program: &axiom_ast::Program,
    checked: &CheckedProgram,
    generated: &axiom_codegen_rust::GeneratedLib,
    mut metadata: Value,
) -> Result<(), String> {
    let proof = &metadata["verification"];
    if metadata["sources"].as_array().map(Vec::len) != Some(1) {
        return Err("runner requires a single source file without imports".into());
    }
    if proof["proved"].as_u64().unwrap_or(0) == 0
        || proof["failed"] != 0
        || proof["unknown"] != 0
        || !metadata["solver"].is_string()
    {
        return Err("runner requires complete verification".into());
    }
    let sig = checked
        .fns
        .get(entry)
        .filter(|sig| !sig.is_test && program.functions().any(|f| f.is_pub && f.id == sig.decl_id))
        .ok_or_else(|| format!("expected a public function named `{entry}`"))?;
    if sig.ensures.is_empty()
        || !sig.caps.is_empty()
        || !supported(&sig.ret)
        || !sig
            .params
            .iter()
            .all(|p| matches!(p, ParamInfo::Value { ty, .. } if supported(ty)))
    {
        return Err(
            "runner requires a pure function with ensures and integer, Bool, Str or List values"
                .into(),
        );
    }
    metadata["runner"] = json!({"protocol":"axiom.batch.v1","contract":super::fn_json(sig)});
    let (symbol, guarded) = generated.boundary(entry);
    let width = sig.params.len();
    let args = (1..=width)
        .map(|i| format!("argument!({i})"))
        .collect::<Vec<_>>()
        .join(", ");
    let call = format!("axiom_entry::{symbol}({args})");
    let result = if guarded {
        format!("{call}.map_err(precondition)?")
    } else {
        call
    };
    let manifest = serde_json::to_string_pretty(&metadata).map_err(|e| e.to_string())?;
    let template = include_str!("runner_main.rs.in");
    let code = format!(
        r#"{template}
const DESCRIPTION: &str = {manifest:?};
const WIDTH: usize = {width};

#[allow(unused_mut, unused_variables, unused_macros)]
fn invoke(mut values: std::vec::IntoIter<Value>) -> Result<Value, Value> {{
    macro_rules! argument {{
        ($index:literal) => {{
            serde_json::from_value(values.next().unwrap())
                .map_err(|_| json!({{"code":"argument","argument":$index}}))?
        }};
    }}
    Ok(json!({result}))
}}
"#
    );
    super::write_lib_project(out, "axiom_entry", &generated.lib_rs, None, Some(&code))?;
    let cargo = |offline: bool| {
        let mut cmd = Command::new("cargo");
        cmd.current_dir(out)
            .args(["build", "--bin", "axiom-runner", "--target-dir", "target"]);
        if offline {
            cmd.arg("--offline");
        }
        cmd.status().map_err(|e| e.to_string())
    };
    if !cargo(true)?.success() && !cargo(false)?.success() {
        return Err("failed to compile runner".into());
    }
    fs::write(out.join("axiom.manifest.json"), manifest).map_err(|e| e.to_string())
}
