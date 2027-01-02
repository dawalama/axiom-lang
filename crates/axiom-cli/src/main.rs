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

mod edit;
mod init;
mod replay;
mod review;
mod runner;
mod viz;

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
  axiomc init <dir> [--template=cli|rust-lib|wasm-pkg] [--force]
  axiomc check <file.ax> [--profile=dev|verified-release] [--compat-base <old.ax>] [--format=agent|json|human] [--replay-test] [--no-proofs] [--strict-termination] [--prove-overflow] [--timeout-ms N]
  axiomc check-compat <old.ax> <new.ax> [--format=agent|json|human] [--timeout-ms N]
  axiomc review <file.ax> --base <approved.ax> [--unique=FUNCTION] [--explain-survivors] [--format=agent|json|human]
  axiomc diff <old.ax> <new.ax> [--format=agent|json|human] [--timeout-ms N]
  axiomc query <summary|contract|callers|capabilities> <file.ax> [fn_name]
  axiomc edit <file.ax> <function[,function...]> [--snapshot <hash> --edits <changes.json|-> [--in-place]]
  axiomc patch <file.ax> --node <node_id> --expr <expr> [--expected-sha256 <hex>] [--in-place] [--format=json]
  axiomc fix <file.ax> [--in-place] [--format=json]
  axiomc ast <file.ax>
  axiomc build <file> [--profile=dev|verified-release] [--compat-base <old.ax>] [--target=native|wasm|rust-lib|wasm-pkg|runner] [--entry FUNCTION] [--out-dir DIR] [--skip-proofs] [--prove-overflow]
  axiomc run <file>
  axiomc test <file> [--profile=dev|verified-release] [--format=agent|json|human] [--no-proofs]
  axiomc audit --contracts <file.ax> [--unique=FUNCTION] [--timeout-ms N] [--format=agent|json|human]
  axiomc audit --mutations <file.ax> [--swap-args] [--explain-survivors] [--profile=dev|verified-release] [--limit N] [--min-coverage=PCT] [--fail-on-survivors] [--format=agent|json|human]
  axiomc viz <file.ax> [--compat-base <old.ax>] [--out <path>] [--format=html|json] [--otel-schema] [--metrics <otel.json>] [--profile=dev|verified-release] [--no-proofs] [--timeout-ms N] [--title TITLE]
  axiomc --version

Verification commands default to structured output. Check samples diagnostics for agents.
Use --format=json for all details or --format=human for text.

Exit codes: 0 success, 1 diagnostics or build failure, 2 usage error or incomplete diff.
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
        "init" => init::command(rest),
        "check" => cmd_check(rest),
        "check-compat" => cmd_check_compat(rest),
        "diff" => cmd_diff(rest),
        "query" => cmd_query(rest),
        "edit" => edit::command(rest),
        "patch" => cmd_patch(rest),
        "fix" => cmd_fix(rest),
        "ast" => cmd_ast(rest),
        "build" => cmd_build(rest, false),
        "run" => cmd_build(rest, true),
        "test" => cmd_test(rest),
        "review" => review::run(rest),
        "audit" => cmd_audit(rest),
        "viz" => cmd_viz(rest),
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
    agent: bool,
    replay_test: bool,
    no_proofs: bool,
    strict_termination: bool,
    prove_overflow: bool,
    profile: String,
    compat_base: Option<PathBuf>,
    timeout_ms: u64,
    target: String,
    entry: Option<String>,
    out_dir: Option<PathBuf>,
    run: bool,
}

fn parse_flags(args: &[String], command: &str) -> Result<Flags, String> {
    let mut flags = Flags {
        timeout_ms: 5_000,
        target: "native".to_string(),
        profile: "dev".to_string(),
        run: command == "run",
        agent: command == "check",
        format_json: matches!(command, "check" | "test"),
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
                flags.agent = command == "check" && value == "agent";
                flags.format_json =
                    value == "json" || flags.agent || (command == "test" && value == "agent");
                if !flags.format_json && value != "human" {
                    return Err(format!("unknown format `{value}` for `{command}`"));
                }
            }
            "--replay-test" if command == "check" && inline_value.is_none() => {
                flags.replay_test = true
            }
            "--no-proofs" | "--skip-proofs" => flags.no_proofs = true,
            "--strict-termination" => flags.strict_termination = true,
            "--prove-overflow" => flags.prove_overflow = true,
            "--profile" => {
                let value = take_value(&mut index)?;
                if !matches!(value.as_str(), "dev" | "verified-release") {
                    return Err(format!(
                        "unknown profile `{value}` (expected dev or verified-release)"
                    ));
                }
                flags.profile = value;
            }
            "--compat-base" => {
                let value = take_value(&mut index)?;
                flags.compat_base = Some(PathBuf::from(value));
            }
            "--timeout-ms" => {
                let value = take_value(&mut index)?;
                flags.timeout_ms = value
                    .parse()
                    .map_err(|_| format!("invalid timeout `{value}`"))?;
            }
            "--entry" if command == "build" => {
                flags.entry = Some(take_value(&mut index)?);
            }
            "--target" => {
                let value = take_value(&mut index)?;
                if !matches!(
                    value.as_str(),
                    "native" | "wasm" | "rust-lib" | "wasm-pkg" | "runner"
                ) {
                    return Err(format!(
                        "unknown target `{value}` (expected native, wasm, rust-lib, wasm-pkg, or runner)"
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
    if flags.target == "runner" {
        if command != "build" || flags.profile != "verified-release" || flags.entry.is_none() {
            return Err(
                "--target=runner requires build --profile=verified-release --entry FUNCTION".into(),
            );
        }
    } else if flags.entry.is_some() {
        return Err("--entry requires --target=runner".into());
    }
    if flags.profile == "verified-release" {
        if flags.no_proofs {
            return Err(
                "`--no-proofs` / `--skip-proofs` is forbidden under `--profile=verified-release`"
                    .to_string(),
            );
        }
        flags.prove_overflow = true;
        flags.strict_termination = true;
    }
    if flags.replay_test && (!flags.format_json || flags.no_proofs) {
        return Err("--replay-test requires proofs and --format=json or --format=agent".into());
    }
    Ok(flags)
}

// ---------------------------------------------------------------------------
// Loading & checking
// ---------------------------------------------------------------------------

fn load_program(path: &Path) -> Result<Program, Vec<Diagnostic>> {
    load_program_with_sources(path).map(|(program, _)| program)
}

type SourceDigest = (PathBuf, String);

fn load_program_with_sources(path: &Path) -> Result<(Program, Vec<SourceDigest>), Vec<Diagnostic>> {
    load_root(path, None)
}

// A proposed edit replaces only the root text. Resolve imports from the
// original directory, with the same cycle detection and node ID allocation.
fn load_root(
    path: &Path,
    text: Option<String>,
) -> Result<(Program, Vec<SourceDigest>), Vec<Diagnostic>> {
    let mut sources = Vec::new();
    let mut offset = 1;
    let program = load_program_rec(
        path,
        &mut Default::default(),
        &mut offset,
        &mut sources,
        None,
        text,
    )?;
    Ok((program, sources))
}

fn load_program_rec(
    path: &Path,
    visited: &mut std::collections::HashSet<PathBuf>,
    next_offset: &mut axiom_ast::NodeId,
    sources: &mut Vec<(PathBuf, String)>,
    mut snippets: Option<&mut viz::Sources>,
    root_source: Option<String>,
) -> Result<Program, Vec<Diagnostic>> {
    let canonical = fs::canonicalize(path).map_err(|err| {
        vec![Diagnostic::error(
            "AX-IO-001",
            "io_error",
            format!("cannot resolve `{}`: {err}", path.display()),
        )]
    })?;
    if !visited.insert(canonical) {
        return Ok(Program::default());
    }
    let text = root_source
        .map_or_else(|| fs::read_to_string(path), Ok)
        .map_err(|error| {
            vec![Diagnostic::error(
                "AX-IO-001",
                "io_error",
                format!("cannot read `{}`: {error}", path.display()),
            )]
        })?;
    sources.push((path.to_path_buf(), sha256_hex(text.as_bytes())));
    let file = path.display().to_string();
    if path.extension().and_then(|e| e.to_str()) != Some("ax") {
        return Err(vec![Diagnostic::error(
            "AX-AST-001",
            "ast_error",
            "Compiler input must be .ax source. JSON ASTs are output only.",
        )
        .with_file(file)]);
    }
    let parsed = axiom_parser::parse_with_offset(&text, Some(&file), *next_offset);
    if parsed
        .diagnostics
        .iter()
        .any(|d| matches!(d.severity, Severity::Error))
    {
        return Err(parsed.diagnostics);
    }
    if let Some(index) = snippets.as_deref_mut() {
        index.insert(*next_offset, text);
    }
    *next_offset = parsed.next_id;
    let mut program = parsed.program;

    if !program.imports.is_empty() {
        let base_dir = path.parent().unwrap_or(Path::new("."));
        let mut merged_items = Vec::new();
        for imp in &program.imports {
            let imp_path = base_dir.join(&imp.path);
            let sub = load_program_rec(
                &imp_path,
                visited,
                next_offset,
                sources,
                snippets.as_deref_mut(),
                None,
            )?;
            merged_items.extend(sub.items);
        }
        merged_items.extend(program.items);
        program.items = merged_items;
    }
    Ok(program)
}

#[derive(Default)]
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
    expr_types: Option<axiom_types::Core>,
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
    check_program_with_proofs(
        program,
        file,
        no_proofs,
        timeout_ms,
        strict_termination,
        prove_overflow,
        axiom_smt::ProofMode::Standard(None),
    )
}

fn check_program_with_proofs(
    program: &Program,
    file: &str,
    no_proofs: bool,
    timeout_ms: u64,
    strict_termination: bool,
    prove_overflow: bool,
    proofs: axiom_smt::ProofMode<'_>,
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

    let typed = check_inputs(program);
    outcome.diagnostics.extend(typed.diagnostics);
    if outcome.has_errors() {
        return outcome;
    }

    if !no_proofs {
        let options = axiom_smt::VerifyOptions {
            timeout_ms,
            file: Some(file.to_string()),
            strict_termination,
            prove_overflow,
            require_solver: true,
        };
        let verification =
            axiom_smt::verify_in_mode(program, &typed.program, &typed.expr_types, &options, proofs);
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
    emit(outcome, file, format_json, false, None, None, None);
}

// Rendering happens after checking. Never use a diagnostic sample to decide the verdict.
fn compact_report(value: &mut serde_json::Value) {
    let Some(items) = value["diagnostics"].as_array_mut() else {
        return;
    };
    items.sort_by_key(|d| d["severity"] != "error");
    let mut counts = std::collections::BTreeMap::new();
    for d in items.iter() {
        *counts
            .entry(d["id"].as_str().unwrap_or("unknown").to_owned())
            .or_insert(0usize) += 1;
    }
    let omitted = items.len().saturating_sub(2);
    items.truncate(2);
    for d in items {
        if let Some(map) = d.as_object_mut() {
            map.retain(|_, v| !v.is_null());
        }
        if let Some(model) = d["solver_counterexample"].as_object() {
            // Keep concrete scalar inputs ahead of solver-generated function tables.
            let mut bindings: Vec<_> = model.iter().collect();
            bindings.sort_by_key(|(_, v)| !v.is_number() && !v.is_boolean());
            let mut selected = serde_json::Map::new();
            for (k, v) in bindings
                .into_iter()
                .filter(|(_, v)| v.to_string().len() <= 120)
                .take(8)
            {
                selected.insert(k.clone(), v.clone());
            }
            let skipped = model.len() - selected.len();
            if skipped > 0 {
                d["omitted_bindings"] = skipped.into();
                d["solver_counterexample"] = selected.into();
            }
        }
    }
    value["diagnostic_counts"] = serde_json::json!(counts);
    value["omitted_diagnostics"] = omitted.into();
}

struct ContractAudit<'a> {
    unique: Option<&'a str>,
}

fn emit(
    outcome: &CheckOutcome,
    file: &str,
    format_json: bool,
    agent: bool,
    program: Option<&Program>,
    replay: Option<serde_json::Value>,
    contract_audit: Option<ContractAudit<'_>>,
) {
    if format_json {
        let items: Vec<serde_json::Value> = outcome
            .diagnostics
            .iter()
            .map(|d| {
                let mut diagnostic = serde_json::json!({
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
                });
                if let Some(path) = &d.spec_dependency_path {
                    diagnostic["spec_dependency_path"] = serde_json::json!(path);
                }
                if let Some(inputs) = &d.counterexample_inputs {
                    diagnostic["counterexample_inputs"] = inputs.clone();
                }
                diagnostic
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
            if let Some(audit) = &contract_audit {
                proved_statically.push("contract_only_calls");
                if audit.unique.is_some() {
                    proved_statically.push("unique_result");
                }
            }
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
        if outcome.has_errors() {
            proved_statically.clear();
        }
        let mut value = serde_json::json!({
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
        if let Some(case) = replay {
            value["replay_test"] = case;
        }
        if let Some(ContractAudit { unique }) = contract_audit {
            value["audit"] = serde_json::json!({"mode":"contracts","unique":unique});
        }
        if let Some(program) = program {
            // The existence of a postcondition says nothing about its strength.
            // A helper's proof does not cover a public wrapper's return value.
            let missing: Vec<_> = program
                .items
                .iter()
                .filter_map(|item| match item {
                    axiom_ast::Item::Fn(f) if f.is_pub && !f.is_test && f.ensures.is_empty() => {
                        Some(&f.name)
                    }
                    _ => None,
                })
                .collect();
            value["public_without_ensures"] = serde_json::json!(missing);
        }
        if agent {
            compact_report(&mut value);
            println!("{value}");
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).expect("serialize verification JSON")
            );
        }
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
    let flags = match parse_flags(args, "check") {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("axiomc check: {message}");
            return 2;
        }
    };
    let path = flags.file.clone().unwrap();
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
            emit(
                &outcome,
                &file,
                flags.format_json,
                flags.agent,
                None,
                flags.replay_test.then(replay::unavailable),
                None,
            );
            return 1;
        }
    };
    let mut outcome = check_program(
        &program,
        &file,
        flags.no_proofs,
        flags.timeout_ms,
        flags.strict_termination,
        flags.prove_overflow,
    );
    compare_base(&flags, &program, &file, &mut outcome);
    emit(
        &outcome,
        &file,
        flags.format_json,
        flags.agent,
        Some(&program),
        flags
            .replay_test
            .then(|| replay::generate(&program, &outcome)),
        None,
    );
    if outcome.has_errors() {
        1
    } else {
        0
    }
}

fn cmd_ast(args: &[String]) -> i32 {
    let flags = match parse_flags(args, "ast") {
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

fn compare_base(
    flags: &Flags,
    program: &Program,
    file: &str,
    outcome: &mut CheckOutcome,
) -> Option<serde_json::Value> {
    if outcome.has_errors() {
        return None;
    }
    compare_with_sources(flags, program, file, outcome, &mut Vec::new())
}

fn compare_with_sources(
    flags: &Flags,
    program: &Program,
    file: &str,
    outcome: &mut CheckOutcome,
    digests: &mut Vec<SourceDigest>,
) -> Option<serde_json::Value> {
    let base_path = flags.compat_base.as_ref()?;
    let (Some(new_checked), Some(new_expr_types)) = (&outcome.checked, &outcome.expr_types) else {
        outcome.diagnostics.push(Diagnostic::error(
            "AX-SMT-005",
            "internal_error",
            "missing semantic information for comparison",
        ));
        return None;
    };
    let mut compat_summary = None;
    match load_program_with_sources(base_path) {
        Ok((old_prog, old_sources)) => {
            digests.extend_from_slice(&old_sources);
            let old_typed = check_inputs(&old_prog);
            if old_typed.has_errors() {
                outcome.diagnostics.extend(old_typed.diagnostics);
            } else {
                let compat = axiom_smt::check_compat(
                    &old_prog,
                    &old_typed.program,
                    &old_typed.expr_types,
                    program,
                    new_checked,
                    new_expr_types,
                    &axiom_smt::VerifyOptions {
                        timeout_ms: flags.timeout_ms,
                        file: Some(file.to_owned()),
                        require_solver: true,
                        ..axiom_smt::VerifyOptions::default()
                    },
                );
                compat_summary = Some(serde_json::json!({
                    "path": base_path.display().to_string(),
                    "sha256": old_sources.first().map(|(_, h)| h.as_str()).unwrap_or(""),
                    "proved": compat.proved,
                    "failed": compat.failed,
                    "unknown": compat.unknown,
                }));
                outcome.diagnostics.extend(compat.diagnostics);
            }
        }
        Err(diags) => outcome.diagnostics.extend(diags),
    }
    compat_summary
}

fn cmd_build(args: &[String], run: bool) -> i32 {
    let flags = match parse_flags(args, if run { "run" } else { "build" }) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("axiomc build: {message}");
            return 2;
        }
    };
    if flags.run && flags.target != "native" {
        eprintln!(
            "axiomc run: cannot execute target `{}`; use `build --target={}`",
            flags.target, flags.target
        );
        return 2;
    }
    let path = flags.file.clone().unwrap();
    let file = path.display().to_string();
    let (program, sources) = match load_program_with_sources(&path) {
        Ok(v) => v,
        Err(diagnostics) => {
            for diagnostic in diagnostics {
                eprintln!("{diagnostic}");
            }
            return 1;
        }
    };
    let mut outcome = check_program(
        &program,
        &file,
        flags.no_proofs,
        flags.timeout_ms,
        flags.strict_termination,
        flags.prove_overflow,
    );
    let compat_summary = compare_base(&flags, &program, &file, &mut outcome);
    report(&outcome, &file, false);
    if outcome.has_errors() {
        return 1;
    }
    let metadata = build_artifact_manifest(&flags, &outcome, &sources, compat_summary);
    let (Some(checked), Some(expr_types)) = (outcome.checked, outcome.expr_types) else {
        return 1;
    };
    let is_lib_target = matches!(flags.target.as_str(), "rust-lib" | "wasm-pkg" | "runner");
    if !is_lib_target && !program.functions().any(|f| f.name == "main") {
        eprintln!("axiomc build: program has no `main` function (use --target=rust-lib or --target=wasm-pkg for libraries)");
        return 1;
    }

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

    let manifest_json = serde_json::to_string_pretty(&metadata).expect("serialize JSON manifest");
    if is_lib_target {
        let generated = axiom_codegen_rust::generate_lib(&program, &checked, &expr_types);
        let lib_dir = flags.out_dir.clone().unwrap_or_else(|| {
            source_dir
                .join(".axiom-build")
                .join(format!("{crate_name}-{}", flags.target))
        });
        if let Some(entry) = &flags.entry {
            return match runner::build(&lib_dir, entry, &program, &checked, &generated, metadata) {
                Ok(()) => {
                    println!("built {} (runner)", lib_dir.display());
                    0
                }
                Err(error) => {
                    eprintln!("axiomc build: {error}");
                    1
                }
            };
        }
        if let Err(error) = write_lib_project(
            &lib_dir,
            &crate_name,
            &generated.lib_rs,
            if flags.target == "wasm-pkg" {
                Some(&generated.index_dts)
            } else {
                None
            },
            None,
        ) {
            eprintln!("axiomc build: {error}");
            return 1;
        }
        let check_lib = |offline: bool| -> Result<std::process::ExitStatus, std::io::Error> {
            let mut command = Command::new("cargo");
            command.arg("check").current_dir(&lib_dir);
            if offline {
                command.arg("--offline");
            }
            command.status()
        };
        let status = match check_lib(true) {
            Ok(s) if s.success() => Ok(s),
            Ok(_) => check_lib(false),
            Err(e) => Err(e),
        };
        match status {
            Ok(s) if s.success() => {
                if let Err(err) = fs::write(lib_dir.join("axiom.manifest.json"), &manifest_json) {
                    eprintln!("axiomc build: cannot write verification manifest: {err}");
                    return 1;
                }
                println!("built {} ({})", lib_dir.display(), flags.target);
                return 0;
            }
            Ok(s) => {
                eprintln!("axiomc build: `cargo check` failed for library crate with {s}");
                return 1;
            }
            Err(e) => {
                eprintln!("axiomc build: cannot run cargo: {e}");
                return 1;
            }
        }
    }

    let generated = axiom_codegen_rust::generate(&program, &checked, &expr_types);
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
    if let Err(err) = fs::write(out_dir.join("axiom.manifest.json"), &manifest_json) {
        eprintln!("axiomc build: cannot write verification manifest: {err}");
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

// Two invocations can have the same source filename, even in different projects.
struct TestProject(PathBuf);

impl TestProject {
    fn create() -> std::io::Result<Self> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        let pid = std::process::id();
        for suffix in 0..128 {
            let path = std::env::temp_dir().join(format!("axiom_tests_{pid}_{suffix}"));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for TestProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_report_complete(stdout: &str, names: &[String], passed: usize, failed: usize) -> bool {
    let summary = format!("AXIOM_TEST_SUMMARY passed={passed} failed={failed}");
    let reported = stdout.lines().filter_map(|line| {
        line.strip_prefix("AXIOM_TEST_PASS ")
            .or_else(|| line.strip_prefix("AXIOM_TEST_FAIL "))
    });
    stdout.lines().last() == Some(summary.as_str()) && reported.eq(names.iter().map(String::as_str))
}

#[test]
fn test_runner_projects_are_isolated() {
    let a = TestProject::create().unwrap();
    let b = TestProject::create().unwrap();
    assert_ne!(a.0, b.0);
    drop(a);
    assert!(b.0.is_dir());
}

#[test]
fn test_runner_requires_matching_cases_and_summary() {
    let names = ["first".to_owned(), "second".to_owned()];
    let valid =
        "AXIOM_TEST_PASS first\nAXIOM_TEST_PASS second\nAXIOM_TEST_SUMMARY passed=2 failed=0\n";
    assert!(test_report_complete(valid, &names, 2, 0));
    assert!(!test_report_complete("", &names, 0, 0));
    assert!(!test_report_complete(
        &valid.replace("second", "first"),
        &names,
        2,
        0
    ));
    assert!(!test_report_complete(
        &valid.replace("passed=2", "passed=1"),
        &names,
        2,
        0
    ));
    assert!(!test_report_complete(
        &valid.replace("AXIOM_TEST_PASS first\n", ""),
        &names,
        1,
        0
    ));
}

fn cmd_test(args: &[String]) -> i32 {
    let flags = match parse_flags(args, "test") {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("axiomc test: {msg}");
            return 2;
        }
    };
    let Some(file) = flags.file.clone() else {
        eprintln!("axiomc test: missing input file");
        return 2;
    };
    let program = match load_program(&file) {
        Ok(p) => p,
        Err(diags) => return input_errors(&file, diags, flags.format_json),
    };
    let file_str = file.display().to_string();
    let mut outcome = check_program(
        &program,
        &file_str,
        flags.no_proofs,
        flags.timeout_ms,
        flags.strict_termination,
        flags.prove_overflow,
    );
    compare_base(&flags, &program, &file_str, &mut outcome);
    if outcome.has_errors() {
        report(&outcome, &file_str, flags.format_json);
        return 1;
    }
    let test_names: Vec<String> = program
        .functions()
        .filter(|f| f.is_test)
        .map(|f| f.name.clone())
        .collect();
    if test_names.is_empty() {
        if flags.format_json {
            println!(
                "{}",
                serde_json::json!({
                    "status": "ok",
                    "file": file_str,
                    "passed": 0,
                    "failed": 0,
                    "tests": []
                })
            );
        } else {
            println!("running 0 @test functions in {file_str}");
        }
        return 0;
    }

    let checked = outcome.checked.as_ref().expect("checked");
    let expr_types = outcome.expr_types.as_ref().expect("expr_types");
    let generated = axiom_codegen_rust::generate_test_runner(&program, checked, expr_types);

    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("axiom_test");
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let crate_name = format!("ax_{clean}_tests");
    let project = match TestProject::create() {
        Ok(project) => project,
        Err(err) => {
            eprintln!("axiomc test: cannot create test project: {err}");
            return 1;
        }
    };
    let build_dir = &project.0;
    if let Err(err) = write_project(build_dir, &crate_name, &generated.main_rs) {
        eprintln!("axiomc test: {err}");
        return 1;
    }
    let build = |offline: bool| {
        let mut cargo = Command::new("cargo");
        cargo
            .args(["build", "--quiet", "--target-dir", "target"])
            .current_dir(build_dir);
        if offline {
            cargo.arg("--offline");
        }
        cargo.status().is_ok_and(|status| status.success())
    };
    let built_ok = build(true) || build(false);
    if !built_ok {
        eprintln!("axiomc test: failed to compile generated test runner");
        return 1;
    }
    let bin = build_dir.join("target").join("debug").join(&crate_name);
    let output = match Command::new(&bin).output() {
        Ok(o) => o,
        Err(err) => {
            eprintln!("axiomc test: cannot execute test runner: {err}");
            return 1;
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut results = Vec::new();
    let mut passed = 0usize;
    let mut failed = 0usize;
    for line in stdout.lines() {
        if let Some(name) = line.strip_prefix("AXIOM_TEST_PASS ") {
            passed += 1;
            results.push(serde_json::json!({ "name": name, "status": "ok" }));
            if !flags.format_json {
                println!("test {name} ... ok");
            }
        } else if let Some(name) = line.strip_prefix("AXIOM_TEST_FAIL ") {
            failed += 1;
            results.push(serde_json::json!({ "name": name, "status": "FAILED" }));
            if !flags.format_json {
                println!("test {name} ... FAILED");
            }
        }
    }
    let complete = test_report_complete(&stdout, &test_names, passed, failed);
    let success = complete && failed == 0 && output.status.success();
    if !complete || (failed == 0 && !output.status.success()) {
        eprintln!(
            "axiomc test: incomplete or unsuccessful test runner ({})",
            output.status
        );
    }
    if flags.format_json {
        println!(
            "{}",
            serde_json::json!({
                "status": if success { "ok" } else { "error" },
                "file": file_str,
                "passed": passed,
                "failed": failed,
                "tests": results
            })
        );
    } else {
        println!(
            "\ntest result: {}. {passed} passed; {failed} failed",
            if success { "ok" } else { "FAILED" }
        );
    }
    if success {
        0
    } else {
        1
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

fn write_lib_project(
    dir: &Path,
    crate_name: &str,
    lib_rs: &str,
    index_dts: Option<&str>,
    runner: Option<&str>,
) -> Result<(), String> {
    let src = dir.join("src");
    let runtime_src = dir.join("axiom-rt").join("src");
    fs::create_dir_all(&src).map_err(|e| format!("cannot create lib dir: {e}"))?;
    fs::create_dir_all(&runtime_src).map_err(|e| format!("cannot create runtime dir: {e}"))?;
    fs::write(runtime_src.join("lib.rs"), RUNTIME_LIB)
        .map_err(|e| format!("cannot write runtime: {e}"))?;
    fs::write(dir.join("axiom-rt").join("Cargo.toml"), RUNTIME_CARGO)
        .map_err(|e| format!("cannot write runtime manifest: {e}"))?;
    let crate_type = if index_dts.is_some() {
        "crate-type = [\"cdylib\", \"rlib\"]\n"
    } else {
        ""
    };
    let runner_config = if let Some(code) = runner {
        fs::write(src.join("axiom_runner.rs"), code)
            .map_err(|e| format!("cannot write runner: {e}"))?;
        r#"serde_json = "1"

[[bin]]
name = "axiom-runner"
path = "src/axiom_runner.rs"
"#
    } else {
        ""
    };
    let cargo_toml = format!(
        r#"[package]
name = "{crate_name}"
version = "0.3.0"
edition = "2021"

[workspace]

[lib]
name = "{crate_name}"
path = "src/lib.rs"
{crate_type}
[dependencies]
axiom-rt = {{ path = "axiom-rt" }}
{runner_config}"#
    );
    fs::write(dir.join("Cargo.toml"), cargo_toml)
        .map_err(|e| format!("cannot write Cargo.toml: {e}"))?;
    let lock_path = dir.join("Cargo.lock");
    if !lock_path.exists() {
        fs::write(&lock_path, WORKSPACE_LOCK)
            .map_err(|e| format!("cannot write Cargo.lock: {e}"))?;
    }
    fs::write(src.join("lib.rs"), lib_rs).map_err(|e| format!("cannot write lib.rs: {e}"))?;
    if let Some(dts) = index_dts {
        fs::write(dir.join("index.d.ts"), dts)
            .map_err(|e| format!("cannot write index.d.ts: {e}"))?;
        let pkg_json = format!(
            r#"{{
  "name": "{crate_name}",
  "version": "0.3.0",
  "types": "index.d.ts",
  "sideEffects": false
}}
"#
        );
        fs::write(dir.join("package.json"), pkg_json)
            .map_err(|e| format!("cannot write package.json: {e}"))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Contract compatibility & semantic agent queries
// ---------------------------------------------------------------------------

fn parse_compat_args(args: &[String]) -> Result<([PathBuf; 2], bool, u64), String> {
    let mut files = Vec::new();
    let mut json = true;
    let mut timeout = 5000;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (key, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        let mut value = || {
            inline
                .or_else(|| iter.next().map(String::as_str))
                .ok_or_else(|| format!("missing value for {key}"))
        };
        match key {
            "--format" => {
                json = match value()? {
                    "json" | "agent" => true,
                    "human" => false,
                    f => return Err(format!("invalid format {f}")),
                }
            }
            "--timeout-ms" => timeout = value()?.parse().map_err(|_| "invalid timeout")?,
            k if k.starts_with('-') => return Err(format!("unknown flag {k}")),
            _ => files.push(PathBuf::from(arg)),
        }
    }
    Ok((
        files.try_into().map_err(|_| "expected <old.ax> <new.ax>")?,
        json,
        timeout,
    ))
}

fn check_inputs(program: &Program) -> axiom_types::CheckResult {
    let mut typed = axiom_types::check(program);
    if !typed.has_errors() {
        typed
            .diagnostics
            .extend(axiom_effects::check(program, &typed.program, &typed.expr_types).diagnostics);
    }
    typed
}

fn comparison_input(program: &Program, path: &Path) -> axiom_types::CheckResult {
    let mut typed = check_inputs(program);
    for diagnostic in &mut typed.diagnostics {
        diagnostic
            .file
            .get_or_insert_with(|| path.display().to_string());
    }
    typed
}

// Loading or type checking can fail before a comparison has any verdict.
fn input_errors(file: &Path, diagnostics: Vec<Diagnostic>, json: bool) -> i32 {
    if json {
        report(
            &CheckOutcome {
                diagnostics,
                ..Default::default()
            },
            &file.display().to_string(),
            true,
        );
    } else {
        for diagnostic in diagnostics {
            eprintln!("{diagnostic}");
        }
    }
    1
}

fn cmd_check_compat(args: &[String]) -> i32 {
    let (files, format_json, timeout_ms) = match parse_compat_args(args) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("axiomc: {err}");
            return 2;
        }
    };
    let old_prog = match load_program(&files[0]) {
        Ok(p) => p,
        Err(diags) => return input_errors(&files[0], diags, format_json),
    };
    let new_prog = match load_program(&files[1]) {
        Ok(p) => p,
        Err(diags) => return input_errors(&files[1], diags, format_json),
    };
    let old_typed = comparison_input(&old_prog, &files[0]);
    let new_typed = comparison_input(&new_prog, &files[1]);
    if old_typed.has_errors() || new_typed.has_errors() {
        let diagnostics = old_typed
            .diagnostics
            .into_iter()
            .chain(new_typed.diagnostics)
            .collect();
        return input_errors(&files[1], diagnostics, format_json);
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
    if outcome.has_errors() {
        1
    } else {
        0
    }
}

fn fn_json(sig: &axiom_types::FnSig) -> serde_json::Value {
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
                let mut calls = false;
                f.visit_exprs(&mut |expr| calls |= expr.callee_name() == Some(name));
                if calls {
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

fn find_expr_span_in_program(
    program: &Program,
    target: axiom_ast::NodeId,
) -> Option<axiom_ast::Span> {
    let mut found = None;
    program.visit_exprs(&mut |expr| {
        if expr.id == target {
            found = Some(expr.span);
        }
    });
    found
}

fn cmd_patch(args: &[String]) -> i32 {
    let mut file: Option<PathBuf> = None;
    let mut node_id: Option<axiom_ast::NodeId> = None;
    let mut new_expr: Option<String> = None;
    let mut expected_sha256: Option<String> = None;
    let mut in_place = false;
    let mut format_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--node" => {
                i += 1;
                node_id = args.get(i).and_then(|v| v.parse().ok());
            }
            "--expr" => {
                i += 1;
                new_expr = args.get(i).cloned();
            }
            "--expected-sha256" => {
                i += 1;
                expected_sha256 = args.get(i).cloned();
            }
            "--in-place" => in_place = true,
            "--format=json" => format_json = true,
            other if other.starts_with("--node=") => {
                node_id = other.trim_start_matches("--node=").parse().ok();
            }
            other if other.starts_with("--expr=") => {
                new_expr = Some(other.trim_start_matches("--expr=").to_string());
            }
            other if other.starts_with("--expected-sha256=") => {
                expected_sha256 = Some(other.trim_start_matches("--expected-sha256=").to_string());
            }
            other if other.starts_with('-') => {
                eprintln!("axiomc patch: unknown flag `{other}`");
                return 2;
            }
            _ => file = Some(PathBuf::from(arg)),
        }
        i += 1;
    }
    let (Some(path), Some(target_id), Some(replacement)) = (file, node_id, new_expr) else {
        eprintln!("axiomc patch: usage: axiomc patch <file.ax> --node <id> --expr <expr> [--expected-sha256 <hex>] [--in-place] [--format=json]");
        return 2;
    };
    let source = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("axiomc patch: cannot read `{}`: {e}", path.display());
            return 1;
        }
    };
    if let Some(expected) = expected_sha256 {
        let actual = sha256_hex(source.as_bytes());
        if actual != expected {
            eprintln!(
                "error[AX-PATCH-001]: stale file `{}` (expected sha256 {expected}, found {actual})",
                path.display()
            );
            return 1;
        }
    }
    let parsed = axiom_parser::parse_with_file(&source, Some(&path.display().to_string()));
    let Some(span) = find_expr_span_in_program(&parsed.program, target_id) else {
        eprintln!(
            "axiomc patch: expression node_id `{target_id}` not found in `{}`",
            path.display()
        );
        return 1;
    };
    let start = span.start as usize;
    let end = span.end as usize;
    if start >= end || end > source.len() {
        eprintln!("axiomc patch: invalid span [{start}..{end}] for node `{target_id}`");
        return 1;
    }
    let mut patched = String::with_capacity(source.len() + replacement.len());
    patched.push_str(&source[..start]);
    patched.push_str(&replacement);
    patched.push_str(&source[end..]);

    let reparsed = axiom_parser::parse_with_file(&patched, Some(&path.display().to_string()));
    if reparsed
        .diagnostics
        .iter()
        .any(|d| matches!(d.severity, Severity::Error))
    {
        for d in reparsed.diagnostics {
            eprintln!("{d}");
        }
        return 1;
    }
    let outcome = check_program(
        &reparsed.program,
        &path.display().to_string(),
        false,
        5_000,
        false,
        false,
    );
    if in_place && !outcome.has_errors() {
        if let Err(e) = fs::write(&path, &patched) {
            eprintln!("axiomc patch: cannot write `{}`: {e}", path.display());
            return 1;
        }
    }
    report(&outcome, &path.display().to_string(), format_json);
    if !in_place && !format_json && !outcome.has_errors() {
        println!("{patched}");
    }
    if outcome.has_errors() {
        1
    } else {
        0
    }
}

fn cmd_fix(args: &[String]) -> i32 {
    let mut file: Option<PathBuf> = None;
    let mut in_place = false;
    let mut format_json = false;
    for arg in args {
        match arg.as_str() {
            "--in-place" => in_place = true,
            "--format=json" => format_json = true,
            other if other.starts_with('-') => {
                eprintln!("axiomc fix: unknown flag `{other}`");
                return 2;
            }
            _ => file = Some(PathBuf::from(arg)),
        }
    }
    let Some(path) = file else {
        eprintln!("axiomc fix: usage: axiomc fix <file.ax> [--in-place] [--format=json]");
        return 2;
    };
    let source = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("axiomc fix: cannot read `{}`: {e}", path.display());
            return 1;
        }
    };

    let (fixed, fixes_applied) = match axiom_parser::fix_syntax(&source) {
        Ok(result) => result,
        Err(diagnostics) => {
            if format_json {
                println!(
                    "{}",
                    serde_json::json!({
                        "file": path.display().to_string(),
                        "status": "error",
                        "fixes_applied": [],
                        "diagnostics": diagnostics,
                        "in_place": false
                    })
                );
            } else {
                for diagnostic in diagnostics {
                    eprintln!(
                        "{}: {}: {}",
                        path.display(),
                        diagnostic.id,
                        diagnostic.message
                    );
                }
            }
            return 1;
        }
    };

    if in_place && !fixes_applied.is_empty() {
        if let Err(e) = fs::write(&path, &fixed) {
            eprintln!("axiomc fix: cannot write `{}`: {e}", path.display());
            return 1;
        }
    }
    if format_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "file": path.display().to_string(),
                "status": "parsed",
                "fixed_source": (!in_place && !fixes_applied.is_empty()).then_some(&fixed),
                "fixes_applied": fixes_applied,
                "in_place": in_place,
            }))
            .unwrap_or_default()
        );
    } else if fixes_applied.is_empty() {
        println!("{}: no mechanical fixes needed", path.display());
    } else {
        for f in &fixes_applied {
            println!("fixed: {f}");
        }
    }
    0
}

// ---------------------------------------------------------------------------
// Semantic PR Diff (`axiomc diff`), Artifact Manifest & SHA-256
// ---------------------------------------------------------------------------

fn build_artifact_manifest(
    flags: &Flags,
    outcome: &CheckOutcome,
    sources: &[(PathBuf, String)],
    compat: Option<serde_json::Value>,
) -> serde_json::Value {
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
            "loop_invariants",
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
    let source_entries: Vec<serde_json::Value> = sources
        .iter()
        .map(|(p, h)| serde_json::json!({ "path": p.display().to_string(), "sha256": h }))
        .collect();
    serde_json::json!({
        "schema_version": "1.0",
        "profile": flags.profile,
        "target": flags.target,
        "compiler": format!("axiomc {}", env!("CARGO_PKG_VERSION")),
        "solver": outcome.solver,
        "sources": source_entries,
        "verification": {
            "proved": outcome.proved,
            "failed": outcome.failed,
            "unknown": outcome.unknown,
        },
        "compat_base": compat,
        "verification_manifest": {
            "proved_statically": proved_statically,
            "checked_at_runtime": checked_at_runtime,
            "not_checked": not_checked,
        }
    })
}

fn cmd_diff(args: &[String]) -> i32 {
    let (files, format_json, timeout_ms) = match parse_compat_args(args) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("axiomc: {err}");
            return 2;
        }
    };
    let (old_prog, old_sources) = match load_program_with_sources(&files[0]) {
        Ok(v) => v,
        Err(diags) => return input_errors(&files[0], diags, format_json),
    };
    let (new_prog, new_sources) = match load_program_with_sources(&files[1]) {
        Ok(v) => v,
        Err(diags) => return input_errors(&files[1], diags, format_json),
    };
    let old_typed = comparison_input(&old_prog, &files[0]);
    let new_typed = comparison_input(&new_prog, &files[1]);
    if old_typed.has_errors() || new_typed.has_errors() {
        let diagnostics = old_typed
            .diagnostics
            .into_iter()
            .chain(new_typed.diagnostics)
            .collect();
        return input_errors(&files[1], diagnostics, format_json);
    }

    let old_fns: std::collections::BTreeMap<&str, &axiom_ast::FnDecl> =
        old_prog.functions().map(|f| (f.name.as_str(), f)).collect();
    let new_fns: std::collections::BTreeMap<&str, &axiom_ast::FnDecl> =
        new_prog.functions().map(|f| (f.name.as_str(), f)).collect();

    let mut added: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut modified: Vec<String> = Vec::new();
    let mut unchanged: Vec<String> = Vec::new();
    let mut capability_changes: Vec<serde_json::Value> = Vec::new();

    for name in new_fns.keys() {
        if !old_fns.contains_key(name) {
            added.push((*name).to_string());
        }
    }
    for (name, old_f) in &old_fns {
        match new_fns.get(name) {
            None => removed.push((*name).to_string()),
            Some(new_f) => {
                // Compare canonical AST JSON ignoring spans and node_ids.
                let mut old_v = serde_json::to_value(&old_f.body).expect("serialize old body");
                let mut new_v = serde_json::to_value(&new_f.body).expect("serialize new body");
                strip_loc(&mut old_v);
                strip_loc(&mut new_v);
                let same_body = old_v == new_v
                    && old_f
                        .requires
                        .iter()
                        .map(|e| e.to_source())
                        .collect::<Vec<_>>()
                        == new_f
                            .requires
                            .iter()
                            .map(|e| e.to_source())
                            .collect::<Vec<_>>()
                    && old_f
                        .ensures
                        .iter()
                        .map(|e| e.to_source())
                        .collect::<Vec<_>>()
                        == new_f
                            .ensures
                            .iter()
                            .map(|e| e.to_source())
                            .collect::<Vec<_>>()
                    && old_f.ret.to_string() == new_f.ret.to_string();
                if same_body {
                    unchanged.push((*name).to_string());
                } else {
                    modified.push((*name).to_string());
                }
                if let (Some(os), Some(ns)) = (
                    old_typed.program.fns.get(*name),
                    new_typed.program.fns.get(*name),
                ) {
                    let cap_added: Vec<&String> =
                        ns.caps.iter().filter(|c| !os.caps.contains(c)).collect();
                    let cap_removed: Vec<&String> =
                        os.caps.iter().filter(|c| !ns.caps.contains(c)).collect();
                    if !cap_added.is_empty() || !cap_removed.is_empty() {
                        capability_changes.push(serde_json::json!({
                            "function": name,
                            "added": cap_added,
                            "removed": cap_removed,
                        }));
                    }
                }
            }
        }
    }

    let compat = axiom_smt::check_compat(
        &old_prog,
        &old_typed.program,
        &old_typed.expr_types,
        &new_prog,
        &new_typed.program,
        &new_typed.expr_types,
        &axiom_smt::VerifyOptions {
            timeout_ms,
            file: Some(files[1].display().to_string()),
            ..axiom_smt::VerifyOptions::default()
        },
    );
    let incomplete = compat
        .diagnostics
        .iter()
        .any(|d| d.failure_kind() != axiom_ast::FailureKind::Compatibility);
    let spec_approval_required = !incomplete && (compat.has_errors() || !removed.is_empty());

    let broken: Vec<serde_json::Value> = compat
        .diagnostics
        .iter()
        .map(|d| {
            let mut item = serde_json::json!({
                "id": d.id,
                "category": d.category,
                "message": d.message,
                "solver_counterexample": d.solver_counterexample,
            });
            if let Some(path) = &d.spec_dependency_path {
                item["spec_dependency_path"] = serde_json::json!(path);
            }
            item
        })
        .collect();

    if format_json {
        let report = serde_json::json!({
            "old_file": files[0].display().to_string(),
            "old_sha256": old_sources.first().map(|(_, h)| h.as_str()).unwrap_or(""),
            "new_file": files[1].display().to_string(),
            "new_sha256": new_sources.first().map(|(_, h)| h.as_str()).unwrap_or(""),
            "functions_added": added,
            "functions_modified": modified,
            "functions_removed": removed,
            "functions_unchanged": unchanged.len(),
            "capability_changes": capability_changes,
            "comparison_complete": !incomplete,
            "contracts_checked": compat.checks,
            "contracts_preserved": compat.proved,
            "contracts_broken": broken,
            "spec_approval_required": (!incomplete).then_some(spec_approval_required),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("serialize diff JSON")
        );
    } else {
        println!(
            "Semantic diff: {} -> {}",
            files[0].display(),
            files[1].display()
        );
        println!(
            "  functions: +{} added, ~{} modified, -{} removed, {} unchanged",
            added.len(),
            modified.len(),
            removed.len(),
            unchanged.len()
        );
        println!(
            "  contracts: {}/{} preserved ({} broken)",
            compat.proved, compat.checks, compat.failed
        );
        println!("  capability changes: {}", capability_changes.len());
        println!(
            "  spec approval required: {}",
            if incomplete {
                "comparison incomplete"
            } else if spec_approval_required {
                "YES"
            } else {
                "no"
            }
        );
        for d in &compat.diagnostics {
            println!("  {d}");
        }
    }
    if incomplete {
        2
    } else if spec_approval_required {
        1
    } else {
        0
    }
}

fn strip_loc(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("id");
            map.remove("span");
            for v in map.values_mut() {
                strip_loc(v);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_loc(item);
            }
        }
        _ => {}
    }
}

/// Pure-Rust SHA-256 (FIPS 180-4) with zero external crate dependencies.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

// ---------------------------------------------------------------------------
// `axiomc audit --mutations` — Automated Specification Adequacy / Mutation Coverage
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct AstMutantSite {
    fn_name: String,
    node_id: axiom_ast::NodeId,
    description: String,
    kind: MutationKind,
}

#[derive(Clone, Debug)]
enum MutationKind {
    FlipBinOp(axiom_ast::BinOp),
    FlipBool(bool),
    NegateGuard,
    SwapArguments(usize),
    PerturbInt(u64),
    ReturnErr,
}

struct MutationSites<'a> {
    signatures: Option<&'a CheckedProgram>,
    sites: Vec<AstMutantSite>,
}

impl MutationSites<'_> {
    // Work from the declared parameter types, so swapping two literals
    // cannot silently re-type them in a different numeric context.
    fn collect_swaps(&mut self, owner: &str, expr: &axiom_ast::Expr, args: &[axiom_ast::Expr]) {
        use axiom_types::ParamInfo;
        let Some(checked) = self.signatures else {
            return;
        };
        let Some(sig) = expr.callee_name().and_then(|name| checked.fns.get(name)) else {
            return;
        };
        if !sig.caps.is_empty() || !sig.regions.is_empty() || args.len() != sig.params.len() {
            return;
        }
        for (index, pair) in sig.params.windows(2).enumerate() {
            let [ParamInfo::Value { name: left, ty: a }, ParamInfo::Value { name: right, ty: b }] =
                pair
            else {
                continue;
            };
            if a != b || args[index].to_source() == args[index + 1].to_source() {
                continue;
            }
            self.sites.push(AstMutantSite {
                fn_name: owner.to_owned(),
                node_id: expr.id,
                description: format!("swap `{left}` and `{right}` in `{}`", expr.to_source()),
                kind: MutationKind::SwapArguments(index),
            });
        }
    }
}

fn collect_mutants_block(fn_name: &str, block: &axiom_ast::Block, out: &mut MutationSites<'_>) {
    for stmt in &block.stmts {
        collect_mutants_stmt(fn_name, stmt, out);
    }
}

fn collect_mutants_stmt(fn_name: &str, stmt: &axiom_ast::Stmt, out: &mut MutationSites<'_>) {
    use axiom_ast::StmtKind;
    match &stmt.kind {
        StmtKind::Let { init, .. } => collect_mutants_expr(fn_name, init, out),
        StmtKind::Assign { value, .. } => collect_mutants_expr(fn_name, value, out),
        StmtKind::ExprStmt { expr } => collect_mutants_expr(fn_name, expr, out),
        StmtKind::Return { value } => {
            if let axiom_ast::ExprKind::EnumCtor { variant, .. } = &value.kind {
                if variant == "Ok" {
                    out.sites.push(AstMutantSite {
                        fn_name: fn_name.to_string(),
                        node_id: value.id,
                        description: "replace `Ok(...)` return with `Err(\"mutant\")`".to_string(),
                        kind: MutationKind::ReturnErr,
                    });
                }
            }
            collect_mutants_expr(fn_name, value, out);
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            collect_guard_mutants(fn_name, cond, out);
            collect_mutants_block(fn_name, then_block, out);
            if let Some(eb) = else_block {
                collect_mutants_block(fn_name, eb, out);
            }
        }
        StmtKind::While { cond, body, .. } => {
            collect_guard_mutants(fn_name, cond, out);
            collect_mutants_block(fn_name, body, out);
        }
        StmtKind::For { body, .. } | StmtKind::Region { body, .. } => {
            collect_mutants_block(fn_name, body, out);
        }
        StmtKind::Match { arms, .. } => {
            for arm in arms {
                collect_mutants_block(fn_name, &arm.body, out);
            }
        }
        StmtKind::Break | StmtKind::Continue => {}
    }
}

// A condition is Boolean by construction after the baseline type check.
// Descend through logical operators only. Comparison operands and call
// arguments can have arbitrary types and keep their ordinary mutations.
fn collect_guard_mutants(fn_name: &str, expr: &axiom_ast::Expr, out: &mut MutationSites<'_>) {
    use axiom_ast::{BinOp, ExprKind, UnOp};
    match &expr.kind {
        ExprKind::Binary {
            op: BinOp::And | BinOp::Or,
            left,
            right,
        } => {
            collect_guard_mutants(fn_name, left, out);
            collect_guard_mutants(fn_name, right, out);
        }
        ExprKind::Paren { inner }
        | ExprKind::Unary {
            op: UnOp::Not,
            expr: inner,
        } => collect_guard_mutants(fn_name, inner, out),
        ExprKind::Ident { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::Index { .. } => {
            out.sites.push(AstMutantSite {
                fn_name: fn_name.to_owned(),
                node_id: expr.id,
                description: format!("negate guard `{}`", expr.to_source()),
                kind: MutationKind::NegateGuard,
            });
            collect_mutants_expr(fn_name, expr, out);
        }
        _ => collect_mutants_expr(fn_name, expr, out),
    }
}

fn collect_mutants_expr(fn_name: &str, expr: &axiom_ast::Expr, out: &mut MutationSites<'_>) {
    use axiom_ast::{BinOp, ExprKind};
    match &expr.kind {
        ExprKind::If {
            cond,
            then_value,
            else_value,
        } => {
            collect_guard_mutants(fn_name, cond, out);
            collect_mutants_expr(fn_name, then_value, out);
            collect_mutants_expr(fn_name, else_value, out);
        }
        ExprKind::Binary { op, left, right } => {
            let flipped = match op {
                BinOp::Lt => Some((BinOp::Le, "< -> <=")),
                BinOp::Le => Some((BinOp::Lt, "<= -> <")),
                BinOp::Gt => Some((BinOp::Ge, "> -> >=")),
                BinOp::Ge => Some((BinOp::Gt, ">= -> >")),
                BinOp::Eq => Some((BinOp::Ne, "== -> !=")),
                BinOp::Ne => Some((BinOp::Eq, "!= -> ==")),
                BinOp::Add => Some((BinOp::Sub, "+ -> -")),
                BinOp::Sub => Some((BinOp::Add, "- -> +")),
                _ => None,
            };
            if let Some((new_op, desc)) = flipped {
                out.sites.push(AstMutantSite {
                    fn_name: fn_name.to_string(),
                    node_id: expr.id,
                    description: format!("flip `{desc}` in `{}`", expr.to_source()),
                    kind: MutationKind::FlipBinOp(new_op),
                });
            }
            collect_mutants_expr(fn_name, left, out);
            collect_mutants_expr(fn_name, right, out);
        }
        ExprKind::BoolLit { value } => {
            out.sites.push(AstMutantSite {
                fn_name: fn_name.to_string(),
                node_id: expr.id,
                description: format!("flip bool `{value}` -> `{}`", !value),
                kind: MutationKind::FlipBool(!value),
            });
        }
        ExprKind::IntLit { value: 1 } => {
            out.sites.push(AstMutantSite {
                fn_name: fn_name.to_string(),
                node_id: expr.id,
                description: "perturb literal `1` -> `2`".to_string(),
                kind: MutationKind::PerturbInt(2),
            });
        }
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Try { expr: inner }
        | ExprKind::Paren { inner }
        | ExprKind::Field { base: inner, .. } => collect_mutants_expr(fn_name, inner, out),
        ExprKind::Call { args, .. } => {
            out.collect_swaps(fn_name, expr, args);
            for a in args {
                collect_mutants_expr(fn_name, a, out);
            }
        }
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                collect_mutants_expr(fn_name, &f.value, out);
            }
        }
        ExprKind::EnumCtor {
            payload: Some(p), ..
        } => {
            collect_mutants_expr(fn_name, p, out);
        }
        ExprKind::Index { base, index } => {
            collect_mutants_expr(fn_name, base, out);
            collect_mutants_expr(fn_name, index, out);
        }
        _ => {}
    }
}

fn apply_mutant_block(block: &mut axiom_ast::Block, site: &AstMutantSite) -> bool {
    for stmt in &mut block.stmts {
        if apply_mutant_stmt(stmt, site) {
            return true;
        }
    }
    false
}

fn apply_mutant_stmt(stmt: &mut axiom_ast::Stmt, site: &AstMutantSite) -> bool {
    use axiom_ast::StmtKind;
    match &mut stmt.kind {
        StmtKind::Let { init, .. } => apply_mutant_expr(init, site),
        StmtKind::Assign { value, .. } => apply_mutant_expr(value, site),
        StmtKind::ExprStmt { expr } => apply_mutant_expr(expr, site),
        StmtKind::Return { value } => apply_mutant_expr(value, site),
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            apply_mutant_expr(cond, site)
                || apply_mutant_block(then_block, site)
                || else_block
                    .as_mut()
                    .map(|eb| apply_mutant_block(eb, site))
                    .unwrap_or(false)
        }
        StmtKind::While { cond, body, .. } => {
            apply_mutant_expr(cond, site) || apply_mutant_block(body, site)
        }
        StmtKind::For { body, .. } | StmtKind::Region { body, .. } => {
            apply_mutant_block(body, site)
        }
        StmtKind::Match { arms, .. } => arms
            .iter_mut()
            .any(|arm| apply_mutant_block(&mut arm.body, site)),
        StmtKind::Break | StmtKind::Continue => false,
    }
}

fn apply_mutant_expr(expr: &mut axiom_ast::Expr, site: &AstMutantSite) -> bool {
    if expr.id == site.node_id {
        match &site.kind {
            MutationKind::FlipBinOp(new_op) => {
                if let axiom_ast::ExprKind::Binary { op, .. } = &mut expr.kind {
                    *op = *new_op;
                    return true;
                }
            }
            MutationKind::SwapArguments(index) => {
                if let axiom_ast::ExprKind::Call { args, .. } = &mut expr.kind {
                    if *index + 1 < args.len() {
                        args.swap(*index, *index + 1);
                        return true;
                    }
                }
            }
            MutationKind::NegateGuard => {
                // Each clone receives one edit. Parser IDs grow from 1 and
                // next_id is above every allocated ID, including imports.
                let mut inner = expr.clone();
                inner.id = axiom_ast::NodeId::MAX;
                expr.kind = axiom_ast::ExprKind::Unary {
                    op: axiom_ast::UnOp::Not,
                    expr: Box::new(inner),
                };
                return true;
            }
            MutationKind::FlipBool(v) => {
                expr.kind = axiom_ast::ExprKind::BoolLit { value: *v };
                return true;
            }
            MutationKind::PerturbInt(v) => {
                expr.kind = axiom_ast::ExprKind::IntLit { value: *v };
                return true;
            }
            MutationKind::ReturnErr => {
                let err_str = axiom_ast::Expr {
                    id: axiom_ast::NodeId::MAX,
                    span: expr.span,
                    kind: axiom_ast::ExprKind::StrLit {
                        value: "mutant".to_string(),
                    },
                };
                expr.kind = axiom_ast::ExprKind::EnumCtor {
                    enum_name: None,
                    variant: "Err".to_string(),
                    payload: Some(Box::new(err_str)),
                };
                return true;
            }
        }
    }
    use axiom_ast::ExprKind;
    match &mut expr.kind {
        ExprKind::If {
            cond,
            then_value,
            else_value,
        } => {
            apply_mutant_expr(cond, site)
                || apply_mutant_expr(then_value, site)
                || apply_mutant_expr(else_value, site)
        }
        ExprKind::Binary { left, right, .. } => {
            apply_mutant_expr(left, site) || apply_mutant_expr(right, site)
        }
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Try { expr: inner }
        | ExprKind::Paren { inner }
        | ExprKind::Field { base: inner, .. } => apply_mutant_expr(inner, site),
        ExprKind::Call { args, .. } => args.iter_mut().any(|a| apply_mutant_expr(a, site)),
        ExprKind::StructLit { fields, .. } => fields
            .iter_mut()
            .any(|f| apply_mutant_expr(&mut f.value, site)),
        ExprKind::EnumCtor { payload, .. } => payload
            .as_mut()
            .map(|p| apply_mutant_expr(p, site))
            .unwrap_or(false),
        ExprKind::Index { base, index } => {
            apply_mutant_expr(base, site) || apply_mutant_expr(index, site)
        }
        _ => false,
    }
}

fn join_audit_workers<T>(
    handles: Vec<std::thread::ScopedJoinHandle<'_, Vec<T>>>,
) -> Option<Vec<T>> {
    let mut all = Vec::new();
    let mut crashed = false;
    for handle in handles {
        match handle.join() {
            Ok(batch) => all.extend(batch),
            Err(_) => crashed = true,
        }
    }
    (!crashed).then_some(all)
}

#[test]
fn worker_failure_invalidates_the_whole_audit() {
    std::thread::scope(|s| {
        let good = s.spawn(|| vec![1]);
        let bad = s.spawn(|| panic!("worker failed"));
        assert!(join_audit_workers(vec![good, bad]).is_none());
    });
}

struct Mutations {
    functions_total: usize,
    functions_with_specs: usize,
    functions_eligible: usize,
    eligible: usize,
    skipped: usize,
    total: usize,
    swaps: usize,
    killed_by_contract: usize,
    killed_by_safety: usize,
    no_sites: Vec<String>,
    surviving: Vec<serde_json::Value>,
    unresolved: Vec<serde_json::Value>,
}

struct MutationOptions {
    strict: bool,
    swap_args: bool,
    limit: usize,
    explain: bool,
}

fn explain_survivor(
    original: &Program,
    baseline: &CheckOutcome,
    mutated: &Program,
    outcome: &CheckOutcome,
    name: &str,
) -> serde_json::Value {
    use axiom_smt::LeafComparison;
    use serde_json::json;
    let (Some(old), Some(old_types), Some(new), Some(new_types)) = (
        &baseline.checked,
        &baseline.expr_types,
        &outcome.checked,
        &outcome.expr_types,
    ) else {
        return json!({"status":"inconclusive","reason":"missing type information"});
    };
    for check in [baseline, outcome] {
        if !check.proofs_enabled
            || !check.prove_overflow
            || !check.strict_termination
            || check.failed != 0
            || check.unknown != 0
            || check.proved == 0
            || check.solver.is_none()
        {
            return json!({"status":"inconclusive","reason":"missing strict verification"});
        }
    }
    match axiom_smt::compare_verified_leaves(
        (original, old, old_types),
        (mutated, new, new_types),
        name,
        5000,
    ) {
        Ok(LeafComparison::Equal) => json!({"status":"proved_equal"}),
        Ok(LeafComparison::Difference {
            inputs,
            original,
            mutated,
        }) => {
            json!({"status":"solver_difference","inputs":inputs,"original":original,"mutated":mutated})
        }
        Ok(LeafComparison::Unsupported) => json!({"status":"unsupported"}),
        Err(reason) => json!({"status":"inconclusive","reason":reason}),
    }
}

fn mutations_for(
    program: &Program,
    file: &str,
    baseline: &CheckOutcome,
    proofs: &axiom_smt::AuditProofs,
    options: MutationOptions,
) -> Result<Mutations, &'static str> {
    let MutationOptions {
        strict,
        swap_args,
        limit,
        explain,
    } = options;
    let signatures = if swap_args {
        let Some(checked) = baseline.checked.as_ref() else {
            return Err("missing type information for argument swaps");
        };
        Some(checked)
    } else {
        None
    };
    let mut functions_total = 0usize;
    let mut functions_with_specs = 0usize;
    let mut no_sites = Vec::new();
    let mut groups = Vec::new();
    for item in &program.items {
        if let axiom_ast::Item::Fn(f) = item {
            if !f.is_test {
                functions_total += 1;
                if !f.ensures.is_empty() {
                    functions_with_specs += 1;
                    let mut collected = MutationSites {
                        signatures,
                        sites: Vec::new(),
                    };
                    collect_mutants_block(&f.name, &f.body, &mut collected);
                    let sites = collected.sites;
                    if !sites.is_empty() {
                        groups.push(sites.into_iter());
                    } else {
                        no_sites.push(f.name.clone());
                    }
                }
            }
        }
    }
    let eligible: usize = groups.iter().map(ExactSizeIterator::len).sum();
    let skipped = eligible.saturating_sub(limit);
    let functions_eligible = groups.len();
    // Preserve source order for full audits. For a sample, take one site per
    // function each round so a large helper cannot consume the whole budget.
    let sites: Vec<_> = if skipped == 0 {
        groups.into_iter().flatten().collect()
    } else {
        let mut selected = Vec::with_capacity(limit);
        while selected.len() < limit {
            for group in &mut groups {
                if let Some(site) = group.next() {
                    selected.push(site);
                    if selected.len() == limit {
                        break;
                    }
                }
            }
            groups.retain(|group| group.len() > 0);
        }
        selected
    };

    #[derive(Clone, Copy)]
    enum MutantOutcome {
        ContractKill,
        SafetyKill,
        Inconclusive,
        Survived,
    }

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(sites.len().max(1));

    let results = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(s.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if idx >= sites.len() {
                        break;
                    }
                    let site = &sites[idx];
                    let mut mutated = program.clone();
                    let mut applied = false;
                    for item in &mut mutated.items {
                        if let axiom_ast::Item::Fn(f) = item {
                            if f.name == site.fn_name && apply_mutant_block(&mut f.body, site) {
                                applied = true;
                                break;
                            }
                        }
                    }
                    if !applied {
                        local.push((
                            idx,
                            MutantOutcome::Inconclusive,
                            Some(serde_json::json!({
                                "message": "Could not apply the mutation at this site."
                            })),
                        ));
                        continue;
                    }
                    let outcome = check_program_with_proofs(
                        &mutated,
                        file,
                        false,
                        5_000,
                        strict,
                        strict,
                        axiom_smt::ProofMode::Mutant {
                            proofs,
                            function: &site.fn_name,
                        },
                    );
                    let mut evidence = None;
                    let status = if outcome.has_errors() {
                        use axiom_ast::FailureKind;
                        let mut status = MutantOutcome::SafetyKill;
                        for d in outcome
                            .diagnostics
                            .iter()
                            .filter(|d| d.severity == Severity::Error)
                        {
                            match d.failure_kind() {
                                FailureKind::Contract => status = MutantOutcome::ContractKill,
                                FailureKind::Safety => {}
                                FailureKind::Compatibility | FailureKind::Inconclusive => {
                                    // Preserve the first blocking diagnostic even if
                                    // another obligation produced a counterexample.
                                    evidence = Some(serde_json::json!({
                                        "id": d.id, "message": d.message,
                                        "ast_node_id": d.node_id,
                                        "failed": outcome.failed, "unknown": outcome.unknown,
                                    }));
                                    status = MutantOutcome::Inconclusive;
                                    break;
                                }
                            }
                        }
                        status
                    } else {
                        MutantOutcome::Survived
                    };
                    if explain && matches!(status, MutantOutcome::Survived) {
                        evidence = Some(explain_survivor(
                            program,
                            baseline,
                            &mutated,
                            &outcome,
                            &site.fn_name,
                        ));
                    }
                    local.push((idx, status, evidence));
                }
                local
            }));
        }
        join_audit_workers(handles)
    });
    let Some(mut indexed_results) = results else {
        return Err("mutation worker panicked");
    };
    if indexed_results.len() != sites.len() {
        return Err("incomplete worker results");
    }
    indexed_results.sort_by_key(|(idx, ..)| *idx);

    let mut killed_by_contract = 0usize;
    let mut killed_by_safety = 0usize;
    let mut unresolved = Vec::new();
    let mut surviving = Vec::new();
    for (idx, status, evidence) in indexed_results {
        match status {
            MutantOutcome::ContractKill => killed_by_contract += 1,
            MutantOutcome::SafetyKill => killed_by_safety += 1,
            MutantOutcome::Inconclusive | MutantOutcome::Survived => {
                let entries = if matches!(status, MutantOutcome::Inconclusive) {
                    &mut unresolved
                } else {
                    &mut surviving
                };
                let site = &sites[idx];
                let mut entry = serde_json::json!({
                    "function": site.fn_name,
                    "ast_node_id": site.node_id,
                    "mutation": site.description,
                });
                // Parameter names can also occur at different positions in the caller.
                if let MutationKind::SwapArguments(index) = site.kind {
                    entry["argument_positions"] = serde_json::json!([index + 1, index + 2]);
                }
                if let Some(value) = evidence {
                    let key = if matches!(status, MutantOutcome::Inconclusive) {
                        "reason"
                    } else {
                        "equivalence"
                    };
                    entry[key] = value;
                }
                entries.push(entry);
            }
        }
    }

    let total = sites.len();
    let swaps = sites
        .iter()
        .filter(|s| matches!(s.kind, MutationKind::SwapArguments(_)))
        .count();
    Ok(Mutations {
        functions_total,
        functions_with_specs,
        functions_eligible,
        eligible,
        skipped,
        total,
        swaps,
        killed_by_contract,
        killed_by_safety,
        no_sites,
        surviving,
        unresolved,
    })
}

fn cmd_audit(args: &[String]) -> i32 {
    let mut contracts = false;
    let mut contract_timeout = None;
    let mut unique = None;
    let mut limited = false;
    let mut swap_args = false;
    let mut explain = false;
    let mut mutations = false;
    let mut format_json = true;
    let mut fail_on_survivors = false;
    let mut min_coverage: Option<f64> = None;
    let mut profile = "verified-release".to_string();
    let mut limit: usize = 50;
    let mut file: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--contracts" {
            contracts = true;
        } else if a == "--timeout-ms" || a.starts_with("--timeout-ms=") {
            let value = a.strip_prefix("--timeout-ms=").or_else(|| {
                i += 1;
                args.get(i).map(String::as_str)
            });
            let Some(ms) = value.and_then(|v| v.parse::<std::num::NonZeroU32>().ok()) else {
                eprintln!("expected a positive solver timeout in milliseconds");
                return 2;
            };
            if contract_timeout.replace(u64::from(ms.get())).is_some() {
                eprintln!("expected one solver timeout");
                return 2;
            }
        } else if let Some(name) = a.strip_prefix("--unique=") {
            if name.is_empty() || unique.replace(name).is_some() {
                eprintln!("expected one function name");
                return 2;
            }
        } else if a == "--explain-survivors" {
            explain = true;
        } else if a == "--swap-args" {
            swap_args = true;
        } else if a == "--mutations" {
            mutations = true;
        } else if a == "--format=json" || a == "--format=agent" {
            format_json = true;
        } else if a == "--format=human" {
            format_json = false;
        } else if a == "--fail-on-survivors" {
            fail_on_survivors = true;
        } else if let Some(val) = a.strip_prefix("--min-coverage=") {
            let Ok(pct) = val.parse::<f64>() else {
                eprintln!("invalid minimum coverage");
                return 2;
            };
            if !(0.0..=100.0).contains(&pct) {
                eprintln!("coverage must be in 0..=100");
                return 2;
            }
            min_coverage = Some(pct);
        } else if let Some(val) = a.strip_prefix("--profile=") {
            if !matches!(val, "dev" | "verified-release") {
                eprintln!("invalid audit profile");
                return 2;
            }
            profile = val.to_string();
        } else if a == "--limit" || a.starts_with("--limit=") {
            let val = a.strip_prefix("--limit=").or_else(|| {
                i += 1;
                args.get(i).map(String::as_str)
            });
            let Some(n) = val.and_then(|v| v.parse::<std::num::NonZeroUsize>().ok()) else {
                eprintln!("invalid mutation limit");
                return 2;
            };
            limited = true;
            limit = n.get();
        } else if !a.starts_with("--") && file.is_none() {
            file = Some(a.clone());
        } else {
            eprintln!("axiomc audit: unknown flag `{a}`");
            return 2;
        }
        i += 1;
    }

    if explain && (!mutations || profile != "verified-release") {
        eprintln!("--explain-survivors requires --mutations and verified-release");
        return 2;
    }
    if contracts == mutations
        || (contracts
            && (profile != "verified-release"
                || swap_args
                || limited
                || min_coverage.is_some()
                || fail_on_survivors))
        || (mutations && (unique.is_some() || contract_timeout.is_some()))
    {
        eprintln!("choose --contracts [--unique=FUNCTION] with verified-release or --mutations with mutation options");
        return 2;
    }
    let Some(file) = file else {
        eprintln!("axiomc audit: missing input file");
        return 2;
    };

    let (program, _) = match load_program_with_sources(Path::new(&file)) {
        Ok(loaded) => loaded,
        Err(diagnostics) if contracts => {
            let outcome = CheckOutcome {
                diagnostics,
                ..Default::default()
            };
            emit(
                &outcome,
                &file,
                format_json,
                false,
                None,
                None,
                Some(ContractAudit { unique }),
            );
            return 1;
        }
        Err(diags) => return input_errors(Path::new(&file), diags, format_json),
    };

    let strict = profile == "verified-release";
    if contracts {
        let mode = axiom_smt::ProofMode::Contracts { unique };
        let outcome = check_program_with_proofs(
            &program,
            &file,
            false,
            contract_timeout.unwrap_or(5000),
            true,
            true,
            mode,
        );
        emit(
            &outcome,
            &file,
            format_json,
            false,
            Some(&program),
            None,
            Some(ContractAudit { unique }),
        );
        return i32::from(outcome.has_errors());
    }
    let proofs = axiom_smt::AuditProofs::default();
    let baseline = check_program_with_proofs(
        &program,
        &file,
        false,
        5_000,
        strict,
        strict,
        axiom_smt::ProofMode::Standard(Some(&proofs)),
    );
    if baseline.has_errors() {
        report(&baseline, &file, format_json);
        return 1;
    }

    let Mutations {
        functions_total,
        functions_with_specs,
        functions_eligible,
        eligible,
        skipped,
        total,
        swaps,
        killed_by_contract,
        killed_by_safety,
        no_sites,
        surviving,
        unresolved,
    } = match mutations_for(
        &program,
        &file,
        &baseline,
        &proofs,
        MutationOptions {
            strict,
            swap_args,
            limit,
            explain,
        },
    ) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("axiomc audit: {e}");
            return 1;
        }
    };
    let killed = killed_by_contract + killed_by_safety;
    let inconclusive = unresolved.len();
    let survived = surviving.len();
    let pct_opt = if total == 0 {
        None
    } else {
        Some((killed as f64 / total as f64) * 100.0)
    };
    let gate_failed = (fail_on_survivors && survived > 0)
        || (inconclusive > 0 && (strict || fail_on_survivors || min_coverage.is_some()))
        || min_coverage.is_some_and(|min| pct_opt.is_none_or(|p| p < min));

    if format_json {
        let out = serde_json::json!({
            "status": if gate_failed { "error" } else if killed == total && total > 0 && skipped == 0 { "ok" } else { "warning" },
            "file": file,
            "profile": profile,
            "functions_total": functions_total,
            "functions_with_specs": functions_with_specs,
            "functions_with_mutants": functions_eligible,
            "specified_without_mutants": no_sites,
            "functions_mutated": functions_eligible.min(limit),
            "swap_args": swap_args,
            "argument_swaps": swaps,
            "mutants_skipped": skipped,
            "mutants_total": total,
            "mutants_killed": killed,
            "mutants_killed_by_contract": killed_by_contract,
            "mutants_killed_by_safety": killed_by_safety,
            "mutants_inconclusive": inconclusive,
            "mutants_survived": survived,
            "spec_coverage_pct": pct_opt,
            "surviving_mutants": surviving,
            "inconclusive_mutants": unresolved,
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else {
        let pct_str = pct_opt
            .map(|p| format!("{p:.1}%"))
            .unwrap_or_else(|| "N/A".to_string());
        println!(
            "axiomc audit --mutations ({file}): {killed}/{total} killed ({killed_by_contract} contract, {killed_by_safety} safety/type, {inconclusive} inconclusive; {pct_str} spec coverage; {functions_with_specs}/{functions_total} functions specified)"
        );
        if swap_args {
            println!("  Argument swaps attempted: {swaps}");
        }
        if !no_sites.is_empty() {
            println!(
                "  No generated mutations for specified functions: {}",
                no_sites
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        if skipped > 0 {
            println!(
                "  Sampled {total} of {eligible} mutations across {} of {functions_eligible} eligible functions. Use --limit {eligible} to run all.",
                functions_eligible.min(limit)
            );
        }
        for (label, entries) in [("INCONCLUSIVE", &unresolved), ("SURVIVED", &surviving)] {
            for entry in entries {
                print_mutation(label, entry);
            }
        }
    }
    if gate_failed {
        1
    } else {
        0
    }
}

fn print_mutation(label: &str, entry: &serde_json::Value) {
    let positions = entry
        .get("argument_positions")
        .map(|p| format!(" (arguments {} and {})", p[0], p[1]))
        .unwrap_or_default();
    println!(
        "  {label} [{}] node {}: {}{positions}",
        entry["function"].as_str().unwrap_or(""),
        entry["ast_node_id"],
        entry["mutation"].as_str().unwrap_or("")
    );
    if let Some(reason) = entry.get("reason") {
        println!(
            "    {}",
            reason["message"].as_str().unwrap_or("Inconclusive")
        );
    }
    if let Some(e) = entry.get("equivalence") {
        match e["status"].as_str() {
            Some("proved_equal") => {
                println!("    Same return value proved for all allowed inputs.")
            }
            Some("solver_difference") => println!(
                "    For {}, the solver gives {} originally and {} after the edit.",
                e["inputs"], e["original"], e["mutated"]
            ),
            Some("unsupported") => println!("    Output comparison unsupported for this function."),
            _ => println!(
                "    Output comparison inconclusive: {}",
                e["reason"].as_str().unwrap_or("no evidence")
            ),
        }
    }
}

fn cmd_viz(args: &[String]) -> i32 {
    let mut file: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut format = "html".to_string();
    let mut compat_base = None;
    let mut otel_schema = false;
    let mut metrics_path: Option<PathBuf> = None;
    let mut no_proofs = false;
    let mut timeout_ms: u64 = 5_000;
    let mut profile = "dev".to_string();
    let mut title: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let (key, inline) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (arg.as_str(), None),
        };
        let take_val = |idx: &mut usize| -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| format!("missing value for `{key}`"))
        };
        match key {
            "--out" | "-o" => match take_val(&mut i) {
                Ok(v) => out_path = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("axiomc viz: {e}");
                    return 2;
                }
            },
            "--format" => match take_val(&mut i) {
                Ok(v) if v == "html" || v == "json" => format = v,
                Ok(v) => {
                    eprintln!("axiomc viz: unknown format `{v}` (expected html or json)");
                    return 2;
                }
                Err(e) => {
                    eprintln!("axiomc viz: {e}");
                    return 2;
                }
            },
            "--no-proofs" | "--skip-proofs" => no_proofs = true,
            "--otel-schema" | "--otel" => otel_schema = true,
            "--compat-base" => match take_val(&mut i) {
                Ok(v) if compat_base.is_none() => compat_base = Some(PathBuf::from(v)),
                _ => {
                    eprintln!("axiomc viz: expected one baseline path");
                    return 2;
                }
            },
            "--metrics" => match take_val(&mut i) {
                Ok(v) => metrics_path = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("axiomc viz: {e}");
                    return 2;
                }
            },
            "--profile" => match take_val(&mut i) {
                Ok(v) if v == "dev" || v == "verified-release" => profile = v,
                Ok(v) => {
                    eprintln!("axiomc viz: unknown profile `{v}`");
                    return 2;
                }
                Err(e) => {
                    eprintln!("axiomc viz: {e}");
                    return 2;
                }
            },
            "--timeout-ms" => match take_val(&mut i).and_then(|v| {
                v.parse::<u64>()
                    .map_err(|_| format!("invalid --timeout-ms `{v}`"))
            }) {
                Ok(v) => timeout_ms = v,
                Err(e) => {
                    eprintln!("axiomc viz: {e}");
                    return 2;
                }
            },
            "--title" => match take_val(&mut i) {
                Ok(v) => title = Some(v),
                Err(e) => {
                    eprintln!("axiomc viz: {e}");
                    return 2;
                }
            },
            other if other.starts_with('-') => {
                eprintln!("axiomc viz: unknown flag `{other}`");
                return 2;
            }
            path => {
                if file.is_some() {
                    eprintln!("axiomc viz: unexpected argument `{path}`");
                    return 2;
                }
                file = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let Some(path) = file else {
        eprintln!("axiomc viz: missing <file.ax>");
        return 2;
    };
    let file_str = path.to_string_lossy().to_string();
    if compat_base.is_some() && (no_proofs || otel_schema) {
        eprintln!("axiomc viz: --compat-base requires a diagram with proofs");
        return 2;
    }
    let strict = profile == "verified-release";
    if strict && no_proofs {
        eprintln!("axiomc viz: --no-proofs is forbidden under --profile=verified-release");
        return 2;
    }
    if otel_schema && metrics_path.is_some() {
        eprintln!("axiomc viz: --metrics needs a diagram, not --otel-schema");
        return 2;
    }
    let mut sources = viz::Sources::default();
    let mut digests = Vec::new();
    let mut next_offset = 1;
    let program = match load_program_rec(
        &path,
        &mut Default::default(),
        &mut next_offset,
        &mut digests,
        Some(&mut sources),
        None,
    ) {
        Ok(p) => p,
        Err(diags) => {
            for d in diags {
                eprintln!("error[{}]: {}", d.id, d.message);
            }
            return 1;
        }
    };

    let mut outcome = check_program(&program, &file_str, no_proofs, timeout_ms, strict, strict);
    let compatibility = if compat_base.is_some() {
        let flags = Flags {
            compat_base,
            timeout_ms,
            ..Default::default()
        };
        let comparison = if outcome.has_errors() {
            None
        } else {
            compare_with_sources(&flags, &program, &file_str, &mut outcome, &mut digests)
        };
        if comparison.is_none() {
            for d in &outcome.diagnostics {
                eprintln!("{d}");
            }
            return 1;
        }
        comparison
    } else {
        None
    };
    if let Some(out) = &out_path {
        if let Ok(target) = fs::canonicalize(out) {
            if digests
                .iter()
                .map(|(p, _)| p)
                .chain(metrics_path.iter())
                .any(|input| fs::canonicalize(input).is_ok_and(|p| p == target))
            {
                eprintln!("axiomc viz: output would overwrite an input");
                return 2;
            }
        }
    }

    let failed = outcome.has_errors()
        || outcome.failed > 0
        || outcome.unknown > 0
        || (!no_proofs && outcome.solver.is_none());
    if failed {
        for d in &outcome.diagnostics {
            eprintln!("error[{}]: {}", d.id, d.message);
        }
        if otel_schema {
            return 1;
        }
    }
    if otel_schema {
        let schema = viz::build_otel_schema(&program, &file_str);
        let output = match serde_json::to_string_pretty(&schema) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("axiomc viz: serialization failed: {e}");
                return 1;
            }
        };
        return write_viz(out_path, &output);
    }

    let metrics = match metrics_path {
        Some(mp) => match fs::read_to_string(&mp).and_then(|s| {
            serde_json::from_str::<serde_json::Value>(&s)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        }) {
            Ok(v) => match viz::OtelMetrics::from_json(&v) {
                Ok(metrics) => Some(metrics),
                Err(message) => {
                    eprintln!("axiomc viz: invalid metrics: {message}");
                    return 1;
                }
            },
            Err(e) => {
                eprintln!("axiomc viz: failed to read metrics `{}`: {e}", mp.display());
                return 1;
            }
        },
        None => None,
    };

    let summary = viz::VizSummary {
        compatibility,
        diagnostics: outcome.diagnostics.clone(),
        status: if failed {
            "error"
        } else if no_proofs {
            "skipped"
        } else {
            "verified"
        },
        profile,
        proved: outcome.proved,
        failed: outcome.failed,
        unknown: outcome.unknown,
        proofs_enabled: outcome.proofs_enabled,
        solver: outcome.solver.clone(),
    };
    let data = viz::build_viz_data(
        &program,
        &file_str,
        title.as_deref(),
        &sources,
        &outcome.diagnostics,
        summary,
        metrics.as_ref(),
    );

    let output = if format == "json" {
        match serde_json::to_string_pretty(&data.to_json()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("axiomc viz: serialization failed: {e}");
                return 1;
            }
        }
    } else {
        match viz::render_html(&data) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("axiomc viz: render failed: {e}");
                return 1;
            }
        }
    };

    write_viz(out_path, &output).max(i32::from(failed))
}

fn write_viz(out_path: Option<PathBuf>, output: &str) -> i32 {
    if let Some(out) = out_path {
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = fs::create_dir_all(parent) {
                    eprintln!("axiomc viz: failed to create directory: {e}");
                    return 1;
                }
            }
        }
        if let Err(e) = fs::write(&out, output) {
            eprintln!("axiomc viz: failed to write `{}`: {e}", out.display());
            return 1;
        }
    } else {
        println!("{output}");
    }
    0
}
