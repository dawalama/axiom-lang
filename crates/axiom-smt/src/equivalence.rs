//! Diagnostic comparison of two independently verified, pure scalar bodies.
use super::*;
use serde_json::Value;

#[derive(Debug)]
pub enum LeafComparison {
    Equal,
    Difference {
        inputs: BTreeMap<String, Value>,
        original: Value,
        mutated: Value,
    },
    Unsupported,
}

type Checked<'a> = (&'a Program, &'a CheckedProgram, &'a axiom_types::Core);

struct Leaf {
    declarations: Vec<String>,
    domain: String,
    parameters: Vec<(String, String)>,
    output: String,
}

fn lower((program, checked, core): Checked<'_>, name: &str) -> Result<Option<Leaf>, String> {
    let f = program
        .functions()
        .find(|f| f.name == name)
        .ok_or("missing function")?;
    let sig = checked.fns.get(name).ok_or("missing signature")?;
    if f.is_test
        || !contracts::scalar(&sig.ret)
        || !sig
            .params
            .iter()
            .all(|p| matches!(p, ParamInfo::Value {ty,..} if contracts::scalar(ty)))
        || !is_unfoldable_stmts(&f.body.stmts, &mut 24)
    {
        return Ok(None);
    }
    let mut supported = true;
    let mut missing = false;
    f.visit_exprs(&mut |expr| {
        // Traversal also visits the untyped callee name after a call.
        if !supported || missing {
            return;
        }
        let Some(item) = core.get(&expr.id) else {
            missing = true;
            return;
        };
        supported &= contracts::scalar(&item.ty)
            && match item.operation(expr) {
                Some(Op::Binary(BinOp::Div | BinOp::Mod, ..)) => false,
                Some(
                    Op::Int(..)
                    | Op::Bool(_)
                    | Op::Ident(_)
                    | Op::If(..)
                    | Op::Binary(..)
                    | Op::Unary(..)
                    | Op::Paren(_),
                ) => true,
                None => {
                    missing = true;
                    false
                }
                _ => false,
            };
    });
    if missing {
        return Err("incomplete expression types".into());
    }
    if !supported {
        return Ok(None);
    }

    let options = VerifyOptions::default();
    let recursive = HashSet::new();
    let mut b = Builder::new(program, checked, core, &options, &recursive, f, sig);
    b.assume_inputs();
    let parameters = sig
        .value_params()
        .map(|(n, _)| {
            b.env
                .get(n)
                .map(|t| (n.to_owned(), t.smt.clone()))
                .ok_or("missing parameter")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let domain = format!("(and true {})", b.assumptions.join(" "));
    // Both strict checks have already discharged safety. Here we want just the
    // value term. No ensures clauses, call facts or fresh opaque values.
    if b.fresh != parameters.len() as u64 {
        return Ok(None);
    }
    let mark = (b.fresh, b.decls.len(), b.assumptions.len());
    // Keep specification translation for mathematical integer operations.
    let Some(output) = b.unfold_stmts(&f.body.stmts) else {
        return Ok(None);
    };
    if !b.pending.is_empty() || !b.obligations.is_empty() {
        return Err("incomplete leaf translation".into());
    }
    if mark != (b.fresh, b.decls.len(), b.assumptions.len()) {
        return Ok(None);
    }
    Ok(Some(Leaf {
        declarations: b.decls,
        domain,
        parameters,
        output,
    }))
}

/// Compare the result of one audit mutation. The caller must have successfully
/// checked both programs under verified-release. This is not a safety check.
pub fn compare_verified_leaves(
    original: Checked<'_>,
    mutated: Checked<'_>,
    name: &str,
    timeout_ms: u64,
) -> Result<LeafComparison, String> {
    let left = original
        .0
        .functions()
        .find(|f| f.name == name)
        .ok_or("missing original")?;
    let right = mutated
        .0
        .functions()
        .find(|f| f.name == name)
        .ok_or("missing mutant")?;
    if left.params != right.params
        || left.ret != right.ret
        || left.requires != right.requires
        || left.ensures != right.ensures
    {
        return Ok(LeafComparison::Unsupported);
    }
    let (Some(a), Some(b)) = (lower(original, name)?, lower(mutated, name)?) else {
        return Ok(LeafComparison::Unsupported);
    };
    if a.declarations != b.declarations || a.parameters != b.parameters || a.domain != b.domain {
        return Err("mismatched input domains".into());
    }
    let mut session = Z3Session::spawn(timeout_ms)?;
    if !session.check_sat(&a.declarations, &a.domain)? {
        return Err("empty input domain".into());
    }
    let goal = format!("(= {} {})", a.output, b.output);
    let mut terms: Vec<_> = a.parameters.iter().map(|(_, s)| s.clone()).collect();
    terms.extend([a.output, b.output]);
    let mut values = Vec::new();
    let response =
        session.query_observed(&a.declarations, &a.domain, &goal, &terms, &mut values)?;
    interpret(&response, a.parameters, values)
}

fn interpret(
    response: &str,
    parameters: Vec<(String, String)>,
    mut values: Vec<Value>,
) -> Result<LeafComparison, String> {
    match response.lines().next().map(str::trim) {
        Some("unsat") if response.trim() == "unsat" && values.is_empty() => {
            Ok(LeafComparison::Equal)
        }
        Some("sat") if values.len() == parameters.len() + 2 => {
            let mutated = values.pop().ok_or("missing mutated output")?;
            let original = values.pop().ok_or("missing original output")?;
            if original == mutated {
                return Err("inconsistent result witness".into());
            }
            let inputs = parameters.into_iter().map(|(n, _)| n).zip(values).collect();
            Ok(LeafComparison::Difference {
                inputs,
                original,
                mutated,
            })
        }
        _ => Err("solver could not decide output equality".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_or_inconsistent_responses_never_prove_equality() {
        for raw in ["", "unknown", "sat", "unsat\n(error unexpected)"] {
            assert!(interpret(raw, vec![], vec![]).is_err());
        }
        assert!(interpret("sat", vec![], vec![0.into(), 0.into()]).is_err());
        assert!(interpret("unsat", vec![], vec![0.into()]).is_err());
    }

    #[test]
    fn comparison_requires_complete_semantic_data() {
        let program =
            axiom_parser::parse("pub fn flag(x: Bool) -> Bool ensures (result == x) { return x; }")
                .program;
        let checked = axiom_types::check(&program);
        assert!(!checked.has_errors());
        let incomplete = axiom_types::Core::new();
        assert!(lower((&program, &checked.program, &incomplete), "flag").is_err());
    }
}
