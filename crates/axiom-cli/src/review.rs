//! Strict review of one parsed candidate against a separately chosen baseline.
use super::*;
use serde_json::{json, Value};

struct Options<'a> {
    file: &'a str,
    base: &'a str,
    unique: Option<&'a str>,
    json: bool,
    explain: bool,
}

fn options(args: &[String]) -> Option<Options<'_>> {
    let (mut file, mut base, mut unique, mut json) = (None, None, None, None);
    let mut explain = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--explain-survivors" if !explain => explain = true,
            "--format=json" | "--format=agent" if json.is_none() => json = Some(true),
            "--format=human" if json.is_none() => json = Some(false),
            "--base" if base.is_none() => base = Some(args.next()?),
            _ if arg.starts_with("--base=") && base.is_none() => base = arg.strip_prefix("--base="),
            _ if arg.starts_with("--unique=") && unique.is_none() => {
                unique = arg.strip_prefix("--unique=")
            }
            _ if !arg.starts_with('-') && file.is_none() => file = Some(arg),
            _ => return None,
        }
    }
    let base = base?;
    if base.is_empty() || base.starts_with('-') || unique == Some("") {
        return None;
    }
    Some(Options {
        file: file?,
        base,
        unique,
        json: json.unwrap_or(true),
        explain,
    })
}

fn proved(o: &CheckOutcome) -> bool {
    !o.has_errors() && o.solver.is_some() && o.proved > 0 && o.failed == 0 && o.unknown == 0
}

fn proof(o: &CheckOutcome) -> Value {
    json!({"passed":proved(o),"proved":o.proved,"failed":o.failed,"unknown":o.unknown,
           "solver":o.solver,"diagnostics":o.diagnostics})
}

fn evaluate(opts: &Options, report: &mut Value) -> bool {
    let file = opts.file;
    let (program, sources) = match load_program_with_sources(Path::new(file)) {
        Ok(pair) => pair,
        Err(ds) => {
            report["diagnostics"] = json!(ds);
            return false;
        }
    };
    report["sources"] = json!(sources);
    let proofs = axiom_smt::AuditProofs::default();
    let mut checked = check_program_with_proofs(
        &program,
        file,
        false,
        5000,
        true,
        true,
        axiom_smt::ProofMode::Standard(Some(&proofs)),
    );
    report["verification"] = proof(&checked);
    if !proved(&checked) {
        return false;
    }

    let flags = Flags {
        compat_base: Some(opts.base.into()),
        timeout_ms: 5000,
        ..Default::default()
    };
    let start = checked.diagnostics.len();
    let mut digests = Vec::new();
    let comparison = compare_with_sources(&flags, &program, file, &mut checked, &mut digests);
    let ds = &checked.diagnostics[start..];
    let complete = comparison.as_ref().is_some_and(|v| v["unknown"] == 0)
        && ds
            .iter()
            .all(|d| d.failure_kind() == axiom_ast::FailureKind::Compatibility);
    let compatible = complete
        && !checked.has_errors()
        && comparison
            .as_ref()
            .is_some_and(|v| v["failed"] == 0 && v["proved"].as_u64().is_some_and(|n| n > 0));
    report["compatibility"] = json!({"passed":compatible,"comparison_complete":complete,
        "spec_approval_required":complete.then_some(checked.has_errors()),"counts":comparison,"sources":digests,"diagnostics":ds});

    let mode = axiom_smt::ProofMode::Contracts {
        unique: opts.unique,
    };
    let contracts = check_program_with_proofs(&program, file, false, 5000, true, true, mode);
    report["contracts"] = proof(&contracts);
    let m = match mutations_for(
        &program,
        file,
        &checked,
        &proofs,
        MutationOptions {
            strict: true,
            swap_args: true,
            limit: 1000,
            explain: opts.explain,
        },
    ) {
        Ok(m) => m,
        Err(e) => {
            report["error"] = json!(e);
            return false;
        }
    };
    let killed = m.killed_by_contract + m.killed_by_safety;
    let covered = m.total > 0 && m.skipped == 0 && killed == m.total;
    report["mutations"] = json!({"passed":covered,"total":m.total,"killed":killed,
        "by_contract":m.killed_by_contract,"by_safety":m.killed_by_safety,"skipped":m.skipped,
        "surviving":m.surviving,"inconclusive":m.unresolved,"specified_without_mutants":m.no_sites});
    compatible && proved(&contracts) && covered
}

pub(super) fn run(args: &[String]) -> i32 {
    let Some(opts) = options(args) else {
        eprintln!("usage: axiomc review <file.ax> --base <approved.ax> [--unique=FUNCTION] [--explain-survivors] [--format=agent|json|human]");
        return 2;
    };
    let mut report = json!({"file":opts.file,"base":opts.base,"profile":"verified-release","unique":opts.unique,
        "verification":null,"contracts":null,"compatibility":null,"mutations":null});
    let ok = evaluate(&opts, &mut report);
    let status = if ok { "ok" } else { "error" };
    report["status"] = json!(status);
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        println!("Review {} against {} ({status})", opts.file, opts.base);
        println!(
            "  Unique result: {}",
            opts.unique.unwrap_or("not requested")
        );
        for key in ["verification", "compatibility", "contracts", "mutations"] {
            let stage = &report[key];
            let label = match stage["passed"].as_bool() {
                Some(true) => "passed",
                Some(false) => "failed",
                None => "not completed",
            };
            println!("  {key}: {label}");
            print_diagnostics(stage);
        }
        print_diagnostics(&report);
        if let Some(e) = report["error"].as_str() {
            println!("  {e}");
        }
        let m = &report["mutations"];
        if !m.is_null() {
            println!(
                "  {} of {} killed, {} skipped",
                m["killed"], m["total"], m["skipped"]
            );
            for key in ["surviving", "inconclusive", "specified_without_mutants"] {
                if opts.explain && key == "surviving" {
                    if let Some(entries) = m[key].as_array() {
                        for entry in entries {
                            print_mutation("SURVIVED", entry);
                        }
                    }
                } else if m[key].as_array().is_some_and(|a| !a.is_empty()) {
                    println!("  {key}: {}", m[key]);
                }
            }
        }
    }
    i32::from(!ok)
}

fn print_diagnostics(stage: &Value) {
    if let Some(ds) = stage["diagnostics"].as_array() {
        for d in ds {
            match serde_json::from_value::<Diagnostic>(d.clone()) {
                Ok(diag) => println!("    {diag}"),
                Err(_) => println!("    {d}"),
            }
        }
    }
}
