//! Render one solver witness as an ordinary Axiom test. Never execute user code here.
use super::{check_inputs, CheckOutcome};
use axiom_ast::{visit::visit_expr, Diagnostic, Program};
use axiom_types::{CheckedProgram, Type};
use serde_json::{json, Value};
use std::fmt::Write;

pub(super) fn generate(program: &Program, outcome: &CheckOutcome) -> Value {
    for d in &outcome.diagnostics {
        if d.id == "AX-PROOF-001" && d.counterexample_inputs.is_some() {
            if let Some(case) = render(program, outcome, d) {
                return case;
            }
        }
    }
    unavailable()
}

pub(super) fn unavailable() -> Value {
    json!({"status":"unavailable","reason":"No supported postcondition with complete inputs and a type-checked test."})
}

fn literal(value: &Value, ty: &Type, checked: &CheckedProgram) -> Option<String> {
    match ty {
        Type::Named(name) => {
            let fields = &checked.structs.get(name)?.fields;
            let mut parts = Vec::new();
            for (field, ty) in fields {
                let src = literal(value.get(field)?, ty, checked)?;
                parts.push(format!("{field}: {src}"));
            }
            Some(format!("{name} {{ {} }}", parts.join(", ")))
        }
        Type::Bool => Some(value.as_bool()?.to_string()),
        Type::U8 | Type::U32 | Type::U64 => Some(value.as_u64()?.to_string()),
        Type::I64 => Some(match value.as_i64()? {
            i64::MIN => "(-9223372036854775807 - 1)".into(),
            n => n.to_string(),
        }),
        _ => None,
    }
}

fn render(program: &Program, outcome: &CheckOutcome, d: &Diagnostic) -> Option<Value> {
    let checked = outcome.checked.as_ref()?;
    let inputs = d.counterexample_inputs.as_ref()?;
    let node = d.node_id?;
    // A diagnostic may point inside a conjunction. Preserve the whole clause.
    let (function, clause) = program.functions().find_map(|f| {
        f.ensures
            .iter()
            .find(|e| {
                let mut found = false;
                visit_expr(e, &mut |part| found |= part.id == node);
                found
            })
            .map(|e| (f, e))
    })?;
    // Lowered rules can depend on grouping absent from their rendered text.
    if function
        .requires
        .iter()
        .chain([clause])
        .any(|e| e.span.start == e.span.end)
    {
        return None;
    }
    let sig = checked.fns.get(&function.name)?;
    let mut name = format!("replay_{}_{}", function.name, node);
    while checked.fns.contains_key(&name) {
        name.push('_');
    }
    let mut source = format!("@test\nfn {name}() -> Unit {{\n");
    let mut args = Vec::new();
    for (arg, ty) in sig.value_params() {
        if arg == "result" {
            return None;
        }
        let value = inputs.get(arg)?;
        if let Type::List(inner) = ty {
            writeln!(source, "    let {arg}: {ty} = list_new();").ok()?;
            for item in value.as_array()? {
                let src = literal(item, inner, checked)?;
                writeln!(source, "    {arg} = list_push({arg}, {src});").ok()?;
            }
        } else {
            let src = literal(value, ty, checked)?;
            writeln!(source, "    let {arg}: {ty} = {src};").ok()?;
        }
        args.push(arg);
    }
    for req in &function.requires {
        writeln!(source, "    assert({});", req.to_source()).ok()?;
    }
    writeln!(
        source,
        "    let result = {}({});",
        function.name,
        args.join(", ")
    )
    .ok()?;
    writeln!(
        source,
        "    assert({});\n    return ();\n}}",
        clause.to_source()
    )
    .ok()?;

    // Specification-only constructs may be illegal in an executable assertion.
    // Keep the snippet IDs disjoint from all loaded modules.
    let parsed = axiom_parser::parse_with_offset(&source, None, 1 << 62);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let mut combined = program.clone();
    combined.items.extend(parsed.program.items);
    if check_inputs(&combined).has_errors() {
        return None;
    }
    Some(
        json!({"status":"generated","runtime":"not_run","function":function.name,"ast_node_id":node,"source":source}),
    )
}
