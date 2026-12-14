//! `axiomc` - the Axiom compiler CLI.
//!
//! Commands:
//!   axiomc check <file> [--format=json] [--no-proofs] [--timeout-ms N]
//!   axiomc ast <file>
//!   axiomc build <file> [--target=native|wasm] [--out-dir DIR] [--skip-proofs]
//!   axiomc run <file>

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use axiom_ast::{Diagnostic, Program, Severity};
use axiom_types::CheckedProgram;

const RUNTIME_LIB: &str = include_str!("../../../runtime/axiom-rt/src/lib.rs");
const WORKSPACE_LOCK: &str = include_str!("../../../Cargo.lock");
const RUNTIME_CARGO: &str = r#"[package]
name = "axiom-rt"
version = "0.1.0"
edition = "2021"

[lib]
name = "axiom_rt"
path = "src/lib.rs"

[dependencies]
bumpalo = "3"
serde_json = "1"
"#;

const HELP: &str = "\
axiomc - the Axiom compiler

Usage:
  axiomc check <file.ax|file.ax.json> [--format=json] [--no-proofs] [--strict-termination] [--prove-overflow] [--timeout-ms N]
  axiomc check-compat <old.ax> <new.ax> [--format=json] [--timeout-ms N]
  axiomc query <summary|contract|callers|capabilities> <file.ax> [fn_name]
  axiomc ast <file.ax|file.ax.json>
  axiomc build <file> [--target=native|wasm] [--out-dir DIR] [--skip-proofs] [--prove-overflow]
  axiomc run <file>
  axiomc --version

Exit codes: 0 success, 1 diagnostics or build failure, 2 usage error.
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        println!("{HELP}");
        return;
    }
    if args[0] == "--version" || args[0] == "-V" {
        println!("axiomc {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let command = args[0].clone();
    let rest = &args[1..];
    let code = match command.as_str() {
        "check" => cmd_check(rest),
        "check-compat" => cmd_check_compat(rest),
        "query" => cmd_query(rest),
        "ast" => cmd_ast(rest),
        "build" => cmd_build(rest, false),
        "run" => cmd_build(rest, true),
        other => {
            eprintln!("axiomc: unknown command `{other}`");
            eprintln!("{HELP}");
            2
        }
    };
    std::process::exit(code);
}

// ---------------------------------------------------------------------------
// Argument helpers
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Flags {
    file: Option<PathBuf>,
    format_json: bool,
    no_proofs: bool,
    strict_termination: bool,
    prove_overflow: bool,
    timeout_ms: u64,
    target: String,
    out_dir: Option<PathBuf>,
    run: bool,
}

fn parse_flags(args: &[String], run: bool) -> Result<Flags, String> {
    let mut flags = Flags {
        timeout_ms: 5_000,
        target: "native".to_string(),
        run,
        ..Flags::default()
    };
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let (key, inline_value) = match arg.split_once('=') {
            Some((key, value)) => (key, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let take_value = |index: &mut usize| -> Result<String, String> {
            if let Some(value) = inline_value.clone() {
                return Ok(value);
            }
            *index += 1;
            args.get(*index)
                .cloned()
                .ok_or_else(|| format!("missing value for `{key}`"))
        };
        match key {
            "--format" => {
                let value = take_value(&mut index)?;
                if value == "json" {
                    flags.format_json = true;
                } else if value != "human" {
                    return Err(format!("unknown format `{value}` (expected json or human)"));
                }
            }
            "--no-proofs" | "--skip-proofs" => flags.no_proofs = true,
            "--strict-termination" => flags.strict_termination = true,
            "--prove-overflow" => flags.prove_overflow = true,
            "--timeout-ms" => {
                let value = take_value(&mut index)?;
                flags.timeout_ms = value
                    .parse()
                    .map_err(|_| format!("invalid timeout `{value}`"))?;
            }
            "--target" => {
                let value = take_value(&mut index)?;
                if value != "native" && value != "wasm" {
                    return Err(format!(
                        "unknown target `{value}` (expected native or wasm)"
                    ));
                }
                flags.target = value;
            }
            "--out-dir" => {
                let value = take_value(&mut index)?;
                flags.out_dir = Some(PathBuf::from(value));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag `{other}`"));
            }
            _ => {
                if flags.file.is_some() {
                    return Err(format!("unexpected extra argument `{arg}`"));
                }
                flags.file = Some(PathBuf::from(arg));
            }
        }
        index += 1;
    }
    if flags.file.is_none() {
        return Err("missing input file".to_string());
    }
    Ok(flags)
}

// ---------------------------------------------------------------------------
// Loading & checking
// ---------------------------------------------------------------------------

fn load_program(path: &Path) -> Result<Program, Vec<Diagnostic>> {
    let text = fs::read_to_string(path).map_err(|error| {
        vec![Diagnostic::error(
            "AX-IO-001",
            "io_error",
            format!("cannot read `{}`: {error}", path.display()),
        )]
    })?;
    let file = path.display().to_string();
    if path.extension().and_then(|e| e.to_str()) == Some("json") {
        serde_json::from_str::<Program>(&text).map_err(|error| {
            vec![Diagnostic::error(
                "AX-AST-001",
                "ast_error",
                format!("invalid canonical AST JSON: {error}"),
            )
            .with_file(file)]
        })
    } else {
        let parsed = axiom_parser::parse_with_file(&text, Some(&file));
        let failed = parsed
            .diagnostics
            .iter()
            .any(|d| matches!(d.severity, Severity::Error));
        if failed {
            Err(parsed.diagnostics)
        } else {
            Ok(parsed.program)
        }
    }
}

struct CheckOutcome {
    diagnostics: Vec<Diagnostic>,
    proved: usize,
    failed: usize,
    unknown: usize,
    solver: Option<String>,
    proofs_enabled: bool,
    prove_overflow: bool,
    strict_termination: bool,
    checked: Option<CheckedProgram>,
    expr_types: Option<std::collections::BTreeMap<axiom_ast::NodeId, axiom_types::Type>>,
}

impl CheckOutcome {
    fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| matches!(d.severity, Severity::Error))
    }
}

fn check_program(
    program: &Program,
    file: &str,
    no_proofs: bool,
    timeout_ms: u64,
    strict_termination: bool,
    prove_overflow: bool,
) -> CheckOutcome {
    let mut outcome = CheckOutcome {
        diagnostics: Vec::new(),
        proved: 0,
        failed: 0,
        unknown: 0,
        solver: None,
        proofs_enabled: !no_proofs,
        prove_overflow,
        strict_termination,
        checked: None,
        expr_types: None,
    };

    let typed = axiom_types::check(program);
    outcome.diagnostics.extend(typed.diagnostics);
    if outcome.has_errors() {
        return outcome;
    }

    let effects = axiom_effects::check(program, &typed.program, &typed.expr_types);
    outcome.diagnostics.extend(effects.diagnostics);
    if outcome.has_errors() {
        outcome.checked = Some(typed.program);
        outcome.expr_types = Some(typed.expr_types);
        return outcome;
    }

    if !no_proofs {
        let options = axiom_smt::VerifyOptions {
            timeout_ms,
            file: Some(file.to_string()),
            strict_termination,
            prove_overflow,
        };
        let verification = axiom_smt::verify(program, &typed.program, &typed.expr_types, &options);
        outcome.proved = verification.proved;
        outcome.failed = verification.failed;
        outcome.unknown = verification.unknown;
        outcome.solver = verification.solver;
        outcome.diagnostics.extend(verification.diagnostics);
    }

    outcome.checked = Some(typed.program);
    outcome.expr_types = Some(typed.expr_types);
    outcome
}

fn report(outcome: &CheckOutcome, file: &str, format_json: bool) {
    if format_json {
        let items: Vec<serde_json::Value> = outcome
            .diagnostics
            .iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.id,
                    "category": d.category,
                    "severity": match d.severity { Severity::Error => "error", Severity::Warning => "warning" },
                    "location": {
                        "file": d.file.clone().unwrap_or_else(|| file.to_string()),
                        "ast_node_id": d.node_id,
                        "line": d.span.map(|s| s.line).unwrap_or(0),
                        "column": d.span.map(|s| s.column).unwrap_or(0),
                    },
                    "message": d.message,
                    "expected_predicate": d.expected_predicate,
                    "solver_counterexample": d.solver_counterexample,
                    "suggested_fix_kind": d.suggested_fix_kind,
                })
            })
            .collect();
        let status = if outcome.has_errors() { "error" } else { "ok" };
        let mut proved_statically = vec![
            "type_safety",
            "match_exhaustiveness",
            "capability_purity",
            "region_escape_safety",
        ];
        let mut checked_at_runtime = vec!["boundary_json_validation"];
        let mut not_checked = vec!["floating_point_rounding", "resource_limits"];
        if outcome.proofs_enabled && outcome.solver.is_some() {
            proved_statically.extend([
                "precondition_satisfiability",
                "requires_ensures_contracts",
                "refinement_predicates",
                "division_by_zero",
                "index_bounds",
                "loop_decreases_termination",
            ]);
            if outcome.prove_overflow {
                proved_statically.push("integer_overflow");
            } else {
                checked_at_runtime.push("integer_overflow");
            }
            if !outcome.strict_termination {
                not_checked.push("loops_without_decreases");
            }
        } else {
            checked_at_runtime.push("integer_overflow");
            not_checked.push("smt_proofs_skipped");
        }
        let value = serde_json::json!({
            "status": status,
            "diagnostics": items,
            "verification": {
                "proved": outcome.proved,
                "failed": outcome.failed,
                "unknown": outcome.unknown,
                "solver": outcome.solver,
            },
            "verification_manifest": {
                "proved_statically": proved_statically,
                "checked_at_runtime": checked_at_runtime,
                "not_checked": not_checked,
            },
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
    } else {
        for diagnostic in &outcome.diagnostics {
            println!("{diagnostic}");
        }
        let errors = outcome
            .diagnostics
            .iter()
            .filter(|d| matches!(d.severity, Severity::Error))
            .count();
        let warnings = outcome.diagnostics.len() - errors;
        if outcome.proved + outcome.failed + outcome.unknown > 0 {
            println!(
                "verification: {} proved, {} failed, {} unknown",
                outcome.proved, outcome.failed, outcome.unknown
            );
        }
        if errors == 0 && warnings == 0 {
            println!("{file}: ok");
        } else {
            println!("{file}: {errors} error(s), {warnings} warning(s)");
        }
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn cmd_check(args: &[String]) -> i32 {
    let flags = match parse_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("axiomc check: {message}");
            return 2;
        }
    };
    let path = flags.file.unwrap();
    let file = path.display().to_string();
    let program = match load_program(&path) {
        Ok(program) => program,
        Err(diagnostics) => {
            let outcome = CheckOutcome {
                diagnostics,
                proved: 0,
                failed: 0,
                unknown: 0,
                solver: None,
                proofs_enabled: !flags.no_proofs,
                prove_overflow: flags.prove_overflow,
                strict_termination: flags.strict_termination,
                checked: None,
                expr_types: None,
            };
            report(&outcome, &file, flags.format_json);
            return 1;
        }
    };
    let outcome = check_program(
        &program,
        &file,
        flags.no_proofs,
        flags.timeout_ms,
        flags.strict_termination,
        flags.prove_overflow,
    );
    report(&outcome, &file, flags.format_json);
    if outcome.has_errors() {
        1
    } else {
        0
    }
}

fn cmd_ast(args: &[String]) -> i32 {
    let flags = match parse_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("axiomc ast: {message}");
            return 2;
        }
    };
    let path = flags.file.unwrap();
    match load_program(&path) {
        Ok(program) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&program).unwrap_or_default()
            );
            0
        }
        Err(diagnostics) => {
            for diagnostic in diagnostics {
                eprintln!("{diagnostic}");
            }
            1
        }
    }
}

fn cmd_build(args: &[String], run: bool) -> i32 {
    let flags = match parse_flags(args, run) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("axiomc build: {message}");
            return 2;
        }
    };
    if flags.run && flags.target == "wasm" {
        eprintln!("axiomc run: cannot execute a wasm target; use `build --target=wasm`");
        return 2;
    }
    let path = flags.file.clone().unwrap();
    let file = path.display().to_string();
    let program = match load_program(&path) {
        Ok(program) => program,
        Err(diagnostics) => {
            for diagnostic in diagnostics {
                eprintln!("{diagnostic}");
            }
            return 1;
        }
    };
    let outcome = check_program(
        &program,
        &file,
        flags.no_proofs,
        flags.timeout_ms,
        flags.strict_termination,
        flags.prove_overflow,
    );
    report(&outcome, &file, false);
    if outcome.has_errors() {
        return 1;
    }
    let (Some(checked), Some(expr_types)) = (outcome.checked, outcome.expr_types) else {
        return 1;
    };
    if !program.functions().any(|f| f.name == "main") {
        eprintln!("axiomc build: program has no `main` function");
        return 1;
    }

    let generated = axiom_codegen_rust::generate(&program, &checked, &expr_types);

    let source_dir = path.parent().unwrap_or(Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");
    let crate_name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let crate_name = if crate_name
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(true)
    {
        format!("ax_{crate_name}")
    } else {
        crate_name
    };
    let build_dir = source_dir.join(".axiom-build").join(&crate_name);
    if let Err(error) = write_project(&build_dir, &crate_name, &generated.main_rs) {
        eprintln!("axiomc build: {error}");
        return 1;
    }

    let run_cargo = |offline: bool| -> Result<std::process::ExitStatus, std::io::Error> {
        let mut command = Command::new("cargo");
        command.arg("build").current_dir(&build_dir);
        if offline {
            command.arg("--offline");
        }
        if flags.target == "wasm" {
            command.args(["--target", "wasm32-unknown-unknown"]);
        }
        command.status()
    };

    let status = match run_cargo(true) {
        Ok(status) if status.success() => Ok(status),
        Ok(_) => run_cargo(false),
        Err(error) => Err(error),
    };

    match status {
        Ok(status) if status.success() => {}
        Ok(status) => {
            eprintln!("axiomc build: `cargo build` failed with {status}");
            if flags.target == "wasm" {
                eprintln!(
                    "hint: the wasm target requires the `wasm32-unknown-unknown` standard library (e.g. `rustup target add wasm32-unknown-unknown`)"
                );
            }
            return 1;
        }
        Err(error) => {
            eprintln!("axiomc build: cannot run cargo: {error}");
            return 1;
        }
    }

    let artifact = if flags.target == "wasm" {
        build_dir
            .join("target")
            .join("wasm32-unknown-unknown")
            .join("debug")
            .join(format!("{crate_name}.wasm"))
    } else {
        build_dir.join("target").join("debug").join(&crate_name)
    };
    let out_dir = flags
        .out_dir
        .clone()
        .unwrap_or_else(|| build_dir.join("dist"));
    if let Err(error) = fs::create_dir_all(&out_dir) {
        eprintln!(
            "axiomc build: cannot create `{}`: {error}",
            out_dir.display()
        );
        return 1;
    }
    let output_path = out_dir.join(artifact.file_name().unwrap_or_default());
    if let Err(error) = fs::copy(&artifact, &output_path) {
        eprintln!(
            "axiomc build: cannot copy artifact `{}`: {error}",
            artifact.display()
        );
        return 1;
    }
    println!("built {}", output_path.display());

    if flags.run {
        match Command::new(&output_path).status() {
            Ok(status) => status.code().unwrap_or(1),
            Err(error) => {
                eprintln!(
                    "axiomc run: cannot execute `{}`: {error}",
                    output_path.display()
                );
                1
            }
        }
    } else {
        0
    }
}

fn write_project(dir: &Path, crate_name: &str, main_rs: &str) -> Result<(), String> {
    let src = dir.join("src");
    let runtime_src = dir.join("axiom-rt").join("src");
    fs::create_dir_all(&src).map_err(|e| format!("cannot create build dir: {e}"))?;
    fs::create_dir_all(&runtime_src).map_err(|e| format!("cannot create runtime dir: {e}"))?;
    fs::write(runtime_src.join("lib.rs"), RUNTIME_LIB)
        .map_err(|e| format!("cannot write runtime: {e}"))?;
    fs::write(dir.join("axiom-rt").join("Cargo.toml"), RUNTIME_CARGO)
        .map_err(|e| format!("cannot write runtime manifest: {e}"))?;
    let cargo_toml = format!(
        r#"[package]
name = "{crate_name}"
version = "0.1.0"
edition = "2021"

[workspace]

[[bin]]
name = "{crate_name}"
path = "src/main.rs"

[dependencies]
axiom-rt = {{ path = "axiom-rt" }}
"#
    );
    fs::write(dir.join("Cargo.toml"), cargo_toml)
        .map_err(|e| format!("cannot write Cargo.toml: {e}"))?;
    let lock_path = dir.join("Cargo.lock");
    if !lock_path.exists() {
        fs::write(&lock_path, WORKSPACE_LOCK)
            .map_err(|e| format!("cannot write Cargo.lock: {e}"))?;
    }
    fs::write(src.join("main.rs"), main_rs).map_err(|e| format!("cannot write main.rs: {e}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Contract compatibility & semantic agent queries
// ---------------------------------------------------------------------------

fn cmd_check_compat(args: &[String]) -> i32 {
    let mut format_json = false;
    let mut timeout_ms = 5_000u64;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--format=json" {
            format_json = true;
        } else if arg == "--format" {
            i += 1;
            if args.get(i).map(String::as_str) == Some("json") {
                format_json = true;
            }
        } else if let Some(val) = arg.strip_prefix("--timeout-ms=") {
            timeout_ms = val.parse().unwrap_or(5_000);
        } else if arg == "--timeout-ms" {
            i += 1;
            if let Some(val) = args.get(i) {
                timeout_ms = val.parse().unwrap_or(5_000);
            }
        } else if arg.starts_with('-') {
            eprintln!("axiomc check-compat: unknown flag `{arg}`");
            return 2;
        } else {
            files.push(PathBuf::from(arg));
        }
        i += 1;
    }
    if files.len() != 2 {
        eprintln!("axiomc check-compat: expected <old.ax> <new.ax>");
        return 2;
    }

    let old_prog = match load_program(&files[0]) {
        Ok(p) => p,
        Err(diags) => {
            for d in diags {
                eprintln!("{d}");
            }
            return 1;
        }
    };
    let new_prog = match load_program(&files[1]) {
        Ok(p) => p,
        Err(diags) => {
            for d in diags {
                eprintln!("{d}");
            }
            return 1;
        }
    };
    let old_typed = axiom_types::check(&old_prog);
    let new_typed = axiom_types::check(&new_prog);
    if old_typed.has_errors() || new_typed.has_errors() {
        for d in old_typed.diagnostics.iter().chain(new_typed.diagnostics.iter()) {
            eprintln!("{d}");
        }
        return 1;
    }

    let new_file = files[1].display().to_string();
    let compat = axiom_smt::check_compat(
        &old_prog,
        &old_typed.program,
        &old_typed.expr_types,
        &new_prog,
        &new_typed.program,
        &new_typed.expr_types,
        &axiom_smt::VerifyOptions {
            timeout_ms,
            file: Some(new_file.clone()),
            ..axiom_smt::VerifyOptions::default()
        },
    );
    let outcome = CheckOutcome {
        diagnostics: compat.diagnostics,
        proved: compat.proved,
        failed: compat.failed,
        unknown: compat.unknown,
        solver: compat.solver,
        proofs_enabled: true,
        prove_overflow: false,
        strict_termination: false,
        checked: None,
        expr_types: None,
    };
    report(&outcome, &new_file, format_json);
    if outcome.has_errors() { 1 } else { 0 }
}

fn cmd_query(args: &[String]) -> i32 {
    if args.len() < 2 {
        eprintln!("axiomc query: usage: axiomc query <summary|contract|callers|capabilities> <file.ax> [fn_name]");
        return 2;
    }
    let kind = args[0].as_str();
    let path = PathBuf::from(&args[1]);
    let target_fn = args.get(2).map(String::as_str);

    let program = match load_program(&path) {
        Ok(p) => p,
        Err(diags) => {
            for d in diags {
                eprintln!("{d}");
            }
            return 1;
        }
    };
    let typed = axiom_types::check(&program);
    if typed.has_errors() {
        for d in typed.diagnostics {
            eprintln!("{d}");
        }
        return 1;
    }

    let fn_json = |sig: &axiom_types::FnSig| {
        let params: Vec<serde_json::Value> = sig
            .params
            .iter()
            .map(|p| match p {
                axiom_types::ParamInfo::Value { name, ty } => serde_json::json!({
                    "kind": "value", "name": name, "type": ty.to_string()
                }),
                axiom_types::ParamInfo::Cap { name, cap } => serde_json::json!({
                    "kind": "cap", "name": name, "cap": cap
                }),
                axiom_types::ParamInfo::Region { name } => serde_json::json!({
                    "kind": "region", "name": name
                }),
            })
            .collect();
        serde_json::json!({
            "name": sig.name,
            "node_id": sig.decl_id,
            "params": params,
            "returns": sig.ret.to_string(),
            "capabilities": sig.caps,
            "pure": sig.caps.is_empty(),
            "requires": sig.requires.iter().map(|e| e.to_source()).collect::<Vec<_>>(),
            "ensures": sig.ensures.iter().map(|e| e.to_source()).collect::<Vec<_>>(),
        })
    };

    let output = match kind {
        "summary" => {
            let functions: Vec<serde_json::Value> =
                typed.program.fns.values().map(fn_json).collect();
            let refinements: Vec<serde_json::Value> = typed
                .program
                .aliases
                .values()
                .map(|a| {
                    serde_json::json!({
                        "name": a.name,
                        "base": a.base.to_string(),
                        "predicate": a.predicate.as_ref().map(|p| p.to_source()),
                    })
                })
                .collect();
            let boundaries: Vec<&str> = typed
                .program
                .structs
                .values()
                .filter(|s| s.boundary.is_some())
                .map(|s| s.name.as_str())
                .collect();
            serde_json::json!({
                "file": path.display().to_string(),
                "functions": functions,
                "refinements": refinements,
                "json_boundaries": boundaries,
            })
        }
        "contract" => {
            let Some(name) = target_fn else {
                eprintln!("axiomc query contract: missing <fn_name>");
                return 2;
            };
            match typed.program.fns.get(name) {
                Some(sig) => fn_json(sig),
                None => {
                    eprintln!("axiomc query contract: unknown function `{name}`");
                    return 1;
                }
            }
        }
        "capabilities" => {
            if let Some(name) = target_fn {
                match typed.program.fns.get(name) {
                    Some(sig) => serde_json::json!({
                        "function": sig.name,
                        "capabilities": sig.caps,
                        "pure": sig.caps.is_empty(),
                    }),
                    None => {
                        eprintln!("axiomc query capabilities: unknown function `{name}`");
                        return 1;
                    }
                }
            } else {
                let map: serde_json::Map<String, serde_json::Value> = typed
                    .program
                    .fns
                    .values()
                    .map(|sig| {
                        (
                            sig.name.clone(),
                            serde_json::json!({ "capabilities": sig.caps, "pure": sig.caps.is_empty() }),
                        )
                    })
                    .collect();
                serde_json::Value::Object(map)
            }
        }
        "callers" => {
            let Some(name) = target_fn else {
                eprintln!("axiomc query callers: missing <fn_name>");
                return 2;
            };
            let mut callers = Vec::new();
            for f in program.functions() {
                if block_calls(&f.body, name) {
                    callers.push(f.name.clone());
                }
            }
            serde_json::json!({
                "callee": name,
                "callers": callers,
            })
        }
        other => {
            eprintln!("axiomc query: unknown query kind `{other}` (expected summary, contract, callers, or capabilities)");
            return 2;
        }
    };

    println!(
        "{}",
        serde_json::to_string_pretty(&output).unwrap_or_default()
    );
    0
}

fn block_calls(block: &axiom_ast::Block, target: &str) -> bool {
    block.stmts.iter().any(|s| stmt_calls(s, target))
}

fn stmt_calls(stmt: &axiom_ast::Stmt, target: &str) -> bool {
    match &stmt.kind {
        axiom_ast::StmtKind::Let { init, .. } => expr_calls(init, target),
        axiom_ast::StmtKind::Assign { value, .. } => expr_calls(value, target),
        axiom_ast::StmtKind::ExprStmt { expr } => expr_calls(expr, target),
        axiom_ast::StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            expr_calls(cond, target)
                || block_calls(then_block, target)
                || else_block
                    .as_ref()
                    .map(|b| block_calls(b, target))
                    .unwrap_or(false)
        }
        axiom_ast::StmtKind::While {
            cond,
            decreases,
            body,
        } => {
            expr_calls(cond, target)
                || decreases
                    .as_ref()
                    .map(|e| expr_calls(e, target))
                    .unwrap_or(false)
                || block_calls(body, target)
        }
        axiom_ast::StmtKind::For { iter, body, .. } => {
            expr_calls(iter, target) || block_calls(body, target)
        }
        axiom_ast::StmtKind::Match { subject, arms } => {
            expr_calls(subject, target) || arms.iter().any(|a| block_calls(&a.body, target))
        }
        axiom_ast::StmtKind::Region { body, .. } => block_calls(body, target),
        axiom_ast::StmtKind::Return { value } => expr_calls(value, target),
    }
}

fn expr_calls(expr: &axiom_ast::Expr, target: &str) -> bool {
    match &expr.kind {
        axiom_ast::ExprKind::Call { callee, args } => {
            let direct = matches!(&callee.kind, axiom_ast::ExprKind::Ident { name } if name == target);
            direct || expr_calls(callee, target) || args.iter().any(|a| expr_calls(a, target))
        }
        axiom_ast::ExprKind::Field { base, .. } => expr_calls(base, target),
        axiom_ast::ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|f| expr_calls(&f.value, target))
        }
        axiom_ast::ExprKind::EnumCtor { payload, .. } => payload
            .as_ref()
            .map(|p| expr_calls(p, target))
            .unwrap_or(false),
        axiom_ast::ExprKind::Binary { left, right, .. } => {
            expr_calls(left, target) || expr_calls(right, target)
        }
        axiom_ast::ExprKind::Unary { expr, .. }
        | axiom_ast::ExprKind::Try { expr } => expr_calls(expr, target),
        axiom_ast::ExprKind::Index { base, index } => {
            expr_calls(base, target) || expr_calls(index, target)
        }
        axiom_ast::ExprKind::Paren { inner } => expr_calls(inner, target),
        _ => false,
    }
}
