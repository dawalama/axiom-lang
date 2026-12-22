//! Function-scoped edits. Match against the original text, never an intermediate edit.
use super::{check_inputs, check_program, load_root, sha256_hex, SourceDigest};
use axiom_ast::{Diagnostic, FnDecl, Severity};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, Write};
use std::ops::Range;
use std::path::Path;

fn error(id: &str, message: impl ToString) -> Value {
    json!({"status":"error","id":id,"message":message.to_string()})
}

fn diagnostics(stage: &str, items: &[Diagnostic]) -> Value {
    json!({"status":"error","stage":stage,"diagnostics":items})
}

fn io_error(err: io::Error) -> Value {
    error("AX-IO-001", err)
}

fn stale() -> Value {
    error(
        "AX-PATCH-001",
        "Source or imports changed. Inspect the function again.",
    )
}

pub(super) fn command(args: &[String]) -> i32 {
    let [file, function, options @ ..] = args else {
        println!(
            "{}",
            error("AX-EDIT-001", "Expected an .ax path and a function name.")
        );
        return 2;
    };
    let mut snapshot = None;
    let mut edits = None;
    let mut write = false;
    let mut opts = options.iter();
    while let Some(flag) = opts.next() {
        match flag.as_str() {
            "--snapshot" if snapshot.is_none() => snapshot = opts.next(),
            "--edits" if edits.is_none() => edits = opts.next(),
            "--in-place" if !write => write = true,
            _ => {
                println!(
                    "{}",
                    error("AX-EDIT-001", format!("Unexpected option {flag}"))
                );
                return 2;
            }
        }
    }
    let request = match (snapshot, edits) {
        (None, None) if options.is_empty() => None,
        (Some(hash), Some(path)) => Some((hash.as_str(), path.as_str())),
        _ => {
            println!(
                "{}",
                error(
                    "AX-EDIT-001",
                    "Provide both --snapshot and --edits, or neither to inspect."
                )
            );
            return 2;
        }
    };
    match run(Path::new(file), function, request, write) {
        Ok(value) => {
            println!("{value}");
            0
        }
        Err(value) => {
            println!("{value}");
            1
        }
    }
}

// Parse the root separately so import-local spans can never select a different file.
// Validate the replacement before resolving any imports from the candidate.
fn targets(path: &Path, text: &str, names: &str) -> Result<Vec<FnDecl>, Value> {
    let parsed = axiom_parser::parse_with_file(text, Some(&path.display().to_string()));
    if parsed
        .diagnostics
        .iter()
        .any(|d| matches!(d.severity, Severity::Error))
    {
        return Err(diagnostics("parse", &parsed.diagnostics));
    }
    let mut targets = Vec::new();
    for name in names.split(',') {
        let mut matches = parsed.program.functions().filter(|f| f.name == name);
        let f = matches.next().ok_or_else(|| {
            error(
                "AX-EDIT-002",
                format!("Function `{name}` not found in root file."),
            )
        })?;
        if matches.next().is_some()
            || f.is_test
            || text.as_bytes().get(f.body.span.start as usize) != Some(&b'{')
        {
            return Err(error(
                "AX-EDIT-002",
                "Select non-test functions with block bodies.",
            ));
        }
        targets.push(f.clone());
    }
    targets.sort_by_key(|f| f.span.start);
    if targets.windows(2).any(|pair| pair[0].name == pair[1].name) {
        return Err(error("AX-EDIT-002", "Duplicate function selector."));
    }
    Ok(targets)
}

fn range(f: &FnDecl) -> Range<usize> {
    f.span.start as usize..f.span.end as usize
}

fn snippets(text: &str, targets: &[FnDecl]) -> Vec<Value> {
    targets
        .iter()
        .map(|f| {
            json!({
                "name": f.name,
                "public": f.is_pub,
                "postconditions": f.ensures.len(),
                "source": &text[range(f)]
            })
        })
        .collect()
}

// An earlier edit may shift both spans and node IDs in later declarations.
fn header(f: &FnDecl, count: usize) -> Value {
    let mut value = json!([
        f.name,
        f.is_pub,
        f.params,
        f.ret,
        f.requires,
        &f.ensures[..count]
    ]);
    super::strip_loc(&mut value);
    value
}

fn replace(
    text: &str,
    functions: &[FnDecl],
    path: &str,
) -> Result<(String, Vec<Range<usize>>), Value> {
    let raw = if path == "-" {
        io::read_to_string(io::stdin().lock())
    } else {
        fs::read_to_string(path)
    }
    .map_err(io_error)?;
    let edits: Vec<[String; 2]> =
        serde_json::from_str(&raw).map_err(|e| error("AX-EDIT-003", e))?;
    let mut out = String::new();
    let mut end = 0;
    let mut expected: Vec<Range<usize>> = Vec::new();
    let mut active = None;
    for (i, [before, after]) in edits.into_iter().enumerate() {
        let invalid = || {
            error("AX-EDIT-003", format!(
                "Replacement {} must match once in the selected functions, in order, without overlap.",
                i + 1
            ))
        };
        let first = before.chars().next().ok_or_else(invalid)?;
        let mut found = None;
        for (index, f) in functions.iter().enumerate() {
            let part = &text[range(f)];
            if let Some(offset) = part.find(&before) {
                if found.is_some() || part[offset + first.len_utf8()..].contains(&before) {
                    return Err(invalid());
                }
                found = Some((index, range(f).start + offset));
            }
        }
        let (index, start) = found.ok_or_else(invalid)?;
        if start < end {
            return Err(invalid());
        }
        if active != Some(index) {
            if index != expected.len() {
                return Err(error("AX-EDIT-003", "Every selected function must change."));
            }
            let original = range(&functions[index]);
            let new_start = out.len() + (original.start - end);
            expected.push(new_start..new_start + original.len());
            active = Some(index);
        }
        expected[index].end = expected[index].end - before.len() + after.len();
        out.push_str(&text[end..start]);
        out.push_str(&after);
        end = start + before.len();
    }
    out.push_str(&text[end..]);
    if expected.len() != functions.len()
        || functions
            .iter()
            .zip(&expected)
            .any(|(f, r)| text[range(f)] == out[r.clone()])
    {
        return Err(error("AX-EDIT-003", "Every selected function must change."));
    }
    Ok((out, expected))
}

fn run(
    path: &Path,
    name: &str,
    request: Option<(&str, &str)>,
    write: bool,
) -> Result<Value, Value> {
    let source = fs::read_to_string(path).map_err(io_error)?;
    let old = targets(path, &source, name)?;
    let (base, inputs) =
        load_root(path, Some(source.clone())).map_err(|ds| diagnostics("load", &ds))?;
    let snapshot =
        sha256_hex(&serde_json::to_vec(&(name, &inputs)).map_err(|e| error("AX-EDIT-001", e))?);
    let Some((expected, edits)) = request else {
        return Ok(
            json!({"status":"inspected","functions":snippets(&source,&old),"snapshot":snapshot}),
        );
    };
    if expected != snapshot {
        return Err(stale());
    }
    let (candidate, ranges) = replace(&source, &old, edits)?;
    let new = targets(path, &candidate, name)?;
    for ((before, after), expected) in old.iter().zip(&new).zip(ranges) {
        let count = before.ensures.len();
        if range(after) != expected
            || after.ensures.len() < count
            || header(before, count) != header(after, count)
        {
            return Err(error(
                "AX-EDIT-004",
                "Change only the body or append ensures clauses.",
            ));
        }
    }
    let (program, after) =
        load_root(path, Some(candidate.clone())).map_err(|ds| diagnostics("load", &ds))?;
    if inputs[1..] != after[1..] {
        return Err(stale());
    }
    let typed = check_inputs(&base);
    if typed.has_errors() {
        return Err(diagnostics("baseline", &typed.diagnostics));
    }
    let file = path.display().to_string();
    let outcome = check_program(&program, &file, false, 5000, true, true);
    if outcome.has_errors()
        || outcome.unknown != 0
        || outcome.failed != 0
        || outcome.solver.is_none()
    {
        return Err(diagnostics("verification", &outcome.diagnostics));
    }
    let (Some(checked), Some(types)) = (&outcome.checked, &outcome.expr_types) else {
        return Err(error("AX-SMT-005", "Missing semantic information."));
    };
    let compat = axiom_smt::check_compat(
        &base,
        &typed.program,
        &typed.expr_types,
        &program,
        checked,
        types,
        &axiom_smt::VerifyOptions {
            file: Some(file),
            timeout_ms: 5000,
            require_solver: true,
            ..Default::default()
        },
    );
    if compat.has_errors()
        || compat.solver.is_none()
        || compat.failed != 0
        || compat.unknown != 0
        || compat.checks != compat.proved
    {
        return Err(diagnostics("compatibility", &compat.diagnostics));
    }
    if write {
        publish(path, &candidate, &inputs)?;
    }
    Ok(
        json!({"status":if write {"applied"} else {"preview"},"functions":snippets(&candidate,&new),
        "profile":"verified-release","proved":outcome.proved,"solver":outcome.solver,
        "compatibility_proved":compat.proved,
        "diagnostics":outcome.diagnostics}),
    )
}

fn publish(path: &Path, candidate: &str, inputs: &[SourceDigest]) -> Result<(), Value> {
    let meta = path.symlink_metadata().map_err(io_error)?;
    if !meta.is_file() || meta.permissions().readonly() {
        return Err(error(
            "AX-IO-001",
            "In-place edits require a writable regular file.",
        ));
    }
    let tmp = path.with_extension(format!("ax.edit-{}", std::process::id()));
    let mut file = fs::File::create_new(&tmp).map_err(io_error)?;
    let commit = || {
        file.set_permissions(meta.permissions()).map_err(io_error)?;
        file.write_all(candidate.as_bytes()).map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        drop(file);
        // Verification may be slow. Re-read the complete input set before publishing.
        for (input, digest) in inputs {
            if &sha256_hex(&fs::read(input).map_err(io_error)?) != digest {
                return Err(stale());
            }
        }
        fs::rename(&tmp, path).map_err(io_error)
    };
    let result = commit();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
