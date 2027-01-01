mod witness;
use super::*;
/// Verify that `new_program` is contract-compatible with `old_program`:
/// - No function in `old_program` was removed (`AX-COMPAT-001`).
/// - Value parameter count, normalized base types, and aggregate shapes match (`AX-COMPAT-002`).
/// - Capabilities did not escalate (`AX-COMPAT-003`).
/// - Preconditions (including nested parameter refinements) were not tightened (`AX-COMPAT-004`).
/// - Postconditions (including nested return refinements) were not weakened (`AX-COMPAT-005`).
/// - Functions referenced by specifications did not change (`AX-COMPAT-006`).
pub fn check_compat(
    old_program: &Program,
    old_checked: &CheckedProgram,
    old_expr_types: &axiom_types::Core,
    new_program: &Program,
    new_checked: &CheckedProgram,
    new_expr_types: &axiom_types::Core,
    options: &VerifyOptions,
) -> VerifyResult {
    let solver = z3_version();
    let mut result = VerifyResult {
        solver: solver.clone(),
        ..VerifyResult::default()
    };
    if solver.is_none() {
        result.failed += 1;
        result.diagnostics.push(Diagnostic::error(
            "AX-SMT-001",
            "solver_unavailable",
            "Contract compatibility proofs require Z3 on PATH.",
        ));
        return result;
    }
    for program in [old_program, new_program] {
        for name in find_recursive_functions(program) {
            result.failed += 1;
            result.diagnostics.push(Diagnostic::error(
                "AX-PROOF-010",
                "recursive_termination_unproved",
                format!("cannot compare recursive function `{name}`"),
            ));
        }
    }
    if result.has_errors() {
        return result;
    }
    let mut session = match Z3Session::spawn(options.timeout_ms) {
        Ok(session) => session,
        Err(error) => {
            result
                .diagnostics
                .push(Diagnostic::error("AX-SMT-003", "solver_error", error));
            return result;
        }
    };

    for old_fn in old_program.functions() {
        let Some(old_sig) = old_checked.fns.get(&old_fn.name) else {
            result.failed += 1;
            result.diagnostics.push(
                Diagnostic::error(
                    "AX-SMT-005",
                    "missing_type_information",
                    format!("missing signature for `{}`", old_fn.name),
                )
                .at(old_fn.id, old_fn.span),
            );
            return result;
        };
        let Some(new_fn) = new_program.functions().find(|f| f.name == old_fn.name) else {
            result.failed += 1;
            result.checks += 1;
            result.diagnostics.push(
                Diagnostic::error(
                    "AX-COMPAT-001",
                    "contract_compatibility",
                    format!(
                        "function `{}` was removed in the new specification",
                        old_fn.name
                    ),
                )
                .at(old_fn.id, old_fn.span)
                .with_fix_kind("restore_removed_function"),
            );
            continue;
        };
        let Some(new_sig) = new_checked.fns.get(&new_fn.name) else {
            result.failed += 1;
            result.diagnostics.push(
                Diagnostic::error(
                    "AX-SMT-005",
                    "missing_type_information",
                    format!("missing signature for `{}`", new_fn.name),
                )
                .at(new_fn.id, new_fn.span),
            );
            return result;
        };

        // 1. Check signature base types and aggregate shapes.
        let old_params: Vec<(&str, &Type)> = old_sig.value_params().collect();
        let new_params: Vec<(&str, &Type)> = new_sig.value_params().collect();
        let params_compatible = (!old_fn.is_pub || new_fn.is_pub)
            && old_params.len() == new_params.len()
            && old_params
                .iter()
                .zip(new_params.iter())
                .all(|((_, t1), (_, t2))| {
                    types_structurally_compatible(
                        t1,
                        old_checked,
                        t2,
                        new_checked,
                        &mut HashSet::new(),
                    )
                })
            && types_structurally_compatible(
                &old_sig.ret,
                old_checked,
                &new_sig.ret,
                new_checked,
                &mut HashSet::new(),
            );
        if !params_compatible {
            result.failed += 1;
            result.checks += 1;
            result.diagnostics.push(
                Diagnostic::error(
                    "AX-COMPAT-002",
                    "contract_compatibility",
                    format!(
                        "function `{}` changed its visibility, parameter types, or return type",
                        old_fn.name
                    ),
                )
                .at(new_fn.id, new_fn.span)
                .with_fix_kind("preserve_function_signature"),
            );
            continue;
        }

        // 2. Check capability escalation: new_caps must be a subset of old_caps.
        for cap in &new_sig.caps {
            if !old_sig.caps.contains(cap) {
                result.failed += 1;
                result.checks += 1;
                result.diagnostics.push(
                    Diagnostic::error(
                        "AX-COMPAT-003",
                        "capability_escalation",
                        format!(
                            "function `{}` added unauthorized capability `{cap}`",
                            new_fn.name
                        ),
                    )
                    .at(new_fn.id, new_fn.span)
                    .with_fix_kind("remove_unauthorized_capability"),
                );
            }
        }

        // 2b. Check that functions transitively referenced by the baseline specification did not change.
        let spec_helpers = collect_spec_helper_deps(old_fn, old_sig, old_checked, old_program);
        let mut spec_dep_changed = false;
        for helper in spec_helpers {
            let old_h = old_program.functions().find(|f| f.name == helper);
            let new_h = new_program.functions().find(|f| f.name == helper);
            let same = match (old_h, new_h) {
                (Some(a), Some(b)) => canonical_fn_json(a) == canonical_fn_json(b),
                _ => false,
            };
            if !same {
                spec_dep_changed = true;
                result.failed += 1;
                result.checks += 1;
                result.diagnostics.push(
                    Diagnostic::error(
                        "AX-COMPAT-006",
                        "spec_dependency_changed",
                        format!(
                            "function `{}` depends on specification helper `{helper}`, whose definition changed; human specification approval is required",
                            new_fn.name
                        ),
                    )
                    .at(new_fn.id, new_fn.span)
                    .with_fix_kind("restore_spec_helper_or_approve_spec_change"),
                );
            }
        }
        if spec_dep_changed {
            continue;
        }

        // 3. Build shared SMT context for old and new contracts.
        let empty_rec: HashSet<String> = HashSet::new();
        let mut old_b = Builder::new(
            old_program,
            old_checked,
            old_expr_types,
            options,
            &empty_rec,
            old_fn,
            old_sig,
        );
        let mut new_b = Builder::new(
            new_program,
            new_checked,
            new_expr_types,
            options,
            &empty_rec,
            new_fn,
            new_sig,
        );
        old_b.comparing_contracts = true;
        new_b.comparing_contracts = true;
        old_b.in_spec = true;
        new_b.in_spec = true;

        let mut shared_decls: Vec<String> = Vec::new();
        let mut seen_decls: HashSet<String> = HashSet::new();
        let mut base_bounds: Vec<String> = Vec::new();
        let mut old_pre_terms: Vec<String> = Vec::new();
        let mut new_pre_terms: Vec<String> = Vec::new();

        for (idx, ((old_name, old_ty), (new_name, new_ty))) in
            old_params.iter().zip(new_params.iter()).enumerate()
        {
            let sort = old_b.sort_of(old_ty);
            let sym = format!("compat_p{idx}_{}", sanitize(old_name));
            old_b.declare_const(&sym, &sort);
            new_b.declare_const(&sym, &sort);
            let old_term = Term {
                smt: sym.clone(),
                ty: (*old_ty).clone(),
            };
            let new_term = Term {
                smt: sym,
                ty: (*new_ty).clone(),
            };
            old_b.env.insert((*old_name).to_string(), old_term.clone());
            new_b.env.insert((*new_name).to_string(), new_term.clone());

            let mark = old_b.assumptions.len();
            old_b.assume_bounds(&old_term);
            old_pre_terms.extend(old_b.contract_predicates(&old_term));
            base_bounds.extend(old_b.assumptions.drain(mark..).map(|s| s.to_string()));

            let nmark = new_b.assumptions.len();
            new_pre_terms.extend(new_b.contract_predicates(&new_term));
            base_bounds.extend(new_b.assumptions.drain(nmark..).map(|s| s.to_string()));
        }

        for req in &old_sig.requires {
            let t = old_b.translate(req);
            old_pre_terms.push(t.smt);
        }
        for req in &new_sig.requires {
            let t = new_b.translate(req);
            new_pre_terms.push(t.smt);
        }

        // Shared result symbol for postcondition comparison.
        let ret_sort = old_b.sort_of(&old_sig.ret);
        let ret_sym = "compat_result".to_string();
        old_b.declare_const(&ret_sym, &ret_sort);
        new_b.declare_const(&ret_sym, &ret_sort);
        let old_ret = Term {
            smt: ret_sym.clone(),
            ty: old_sig.ret.clone(),
        };
        let new_ret = Term {
            smt: ret_sym,
            ty: new_sig.ret.clone(),
        };
        let rmark = old_b.assumptions.len();
        old_b.assume_bounds(&old_ret);
        let ret_bounds: Vec<String> = old_b
            .assumptions
            .drain(rmark..)
            .map(|s| s.to_string())
            .collect();

        old_b.env.insert("result".to_string(), old_ret.clone());
        new_b.env.insert("result".to_string(), new_ret.clone());

        let mut old_post_terms: Vec<String> = Vec::new();
        let mut new_post_terms: Vec<String> = Vec::new();
        let rmark2 = old_b.assumptions.len();
        old_post_terms.extend(old_b.contract_predicates(&old_ret));
        let mut ret_bounds = ret_bounds;
        ret_bounds.extend(old_b.assumptions.drain(rmark2..).map(|s| s.to_string()));
        let nrmark = new_b.assumptions.len();
        new_post_terms.extend(new_b.contract_predicates(&new_ret));
        ret_bounds.extend(new_b.assumptions.drain(nrmark..).map(|s| s.to_string()));
        for ens in &old_sig.ensures {
            old_post_terms.push(old_b.translate(ens).smt);
        }
        for ens in &new_sig.ensures {
            new_post_terms.push(new_b.translate(ens).smt);
        }

        result.diagnostics.append(&mut old_b.pending);
        result.diagnostics.append(&mut new_b.pending);
        for d in old_b.decls.iter().chain(new_b.decls.iter()) {
            if seen_decls.insert(d.clone()) {
                shared_decls.push(d.clone());
            }
        }

        let conj = |items: &[String]| -> String {
            if items.is_empty() {
                "true".to_string()
            } else {
                format!("(and {})", items.join(" "))
            }
        };

        // Precondition compatibility: (base_bounds && old_pre) => new_pre
        let mut pre_assumptions = base_bounds.clone();
        pre_assumptions.extend(old_pre_terms.clone());
        let pre_goal = conj(&new_pre_terms);
        result.checks += 1;
        let mut example = witness::Example::new(
            &old_b,
            None,
            &new_pre_terms[new_pre_terms.len() - new_sig.requires.len()..],
        );
        match example.query(
            &mut session,
            &shared_decls,
            &conj(&pre_assumptions),
            &pre_goal,
        ) {
            Ok(out) => {
                let first = out
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                match first {
                    "unsat" => result.proved += 1,
                    "sat" => {
                        result.failed += 1;
                        result.diagnostics.push(
                            Diagnostic::error(
                                "AX-COMPAT-004",
                                "precondition_tightened",
                                format!(
                                    "function `{}` tightened its preconditions; inputs accepted by the previous contract are now rejected",
                                    new_fn.name
                                ),
                            )
                            .at(new_fn.id, new_fn.span)
                            .with_counterexample(example.render(&out))
                            .with_fix_kind("restore_previous_preconditions"),
                        );
                    }
                    _ => {
                        result.unknown += 1;
                        result.diagnostics.push(
                            Diagnostic::error(
                                "AX-SMT-002",
                                "solver_unknown",
                                format!(
                                    "could not prove precondition compatibility for `{}`",
                                    new_fn.name
                                ),
                            )
                            .at(new_fn.id, new_fn.span),
                        );
                    }
                }
            }
            Err(err) => {
                result.unknown += 1;
                result
                    .diagnostics
                    .push(Diagnostic::error("AX-SMT-003", "solver_error", err));
            }
        }

        // Postcondition compatibility: (base_bounds && ret_bounds && old_pre && new_post) => old_post
        let mut post_assumptions = base_bounds;
        post_assumptions.extend(ret_bounds);
        post_assumptions.extend(old_pre_terms);
        post_assumptions.extend(new_post_terms);
        let post_goal = conj(&old_post_terms);
        result.checks += 1;
        let mut example = witness::Example::new(
            &old_b,
            Some(&old_ret),
            &old_post_terms[old_post_terms.len() - old_sig.ensures.len()..],
        );
        match example.query(
            &mut session,
            &shared_decls,
            &conj(&post_assumptions),
            &post_goal,
        ) {
            Ok(out) => {
                let first = out
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                match first {
                    "unsat" => result.proved += 1,
                    "sat" => {
                        result.failed += 1;
                        result.diagnostics.push(
                            Diagnostic::error(
                                "AX-COMPAT-005",
                                "postcondition_weakened",
                                format!(
                                    "function `{}` weakened its postconditions; outputs forbidden by the previous contract are now allowed",
                                    new_fn.name
                                ),
                            )
                            .at(new_fn.id, new_fn.span)
                            .with_counterexample(example.render(&out))
                            .with_fix_kind("restore_previous_postconditions"),
                        );
                    }
                    _ => {
                        result.unknown += 1;
                        result.diagnostics.push(
                            Diagnostic::error(
                                "AX-SMT-002",
                                "solver_unknown",
                                format!(
                                    "could not prove postcondition compatibility for `{}`",
                                    new_fn.name
                                ),
                            )
                            .at(new_fn.id, new_fn.span),
                        );
                    }
                }
            }
            Err(err) => {
                result.unknown += 1;
                result
                    .diagnostics
                    .push(Diagnostic::error("AX-SMT-003", "solver_error", err));
            }
        }

        // 4. Check nested container/aggregate refinements (List, Map, Option, Result, Enum payloads).
        let mut nested_param_pairs: Vec<(Type, Type)> = Vec::new();
        for ((_, old_ty), (_, new_ty)) in old_params.iter().zip(new_params.iter()) {
            collect_nested_type_pairs(
                old_ty,
                old_checked,
                new_ty,
                new_checked,
                &mut HashSet::new(),
                &mut nested_param_pairs,
            );
        }
        check_nested_type_compatibility(
            &nested_param_pairs,
            true,
            new_fn,
            &mut old_b,
            &mut new_b,
            &mut session,
            &mut result,
        );

        let mut nested_ret_pairs: Vec<(Type, Type)> = Vec::new();
        collect_nested_type_pairs(
            &old_sig.ret,
            old_checked,
            &new_sig.ret,
            new_checked,
            &mut HashSet::new(),
            &mut nested_ret_pairs,
        );
        check_nested_type_compatibility(
            &nested_ret_pairs,
            false,
            new_fn,
            &mut old_b,
            &mut new_b,
            &mut session,
            &mut result,
        );
    }

    result
}

fn types_structurally_compatible(
    old_ty: &Type,
    old_checked: &CheckedProgram,
    new_ty: &Type,
    new_checked: &CheckedProgram,
    visited: &mut HashSet<String>,
) -> bool {
    if old_checked.normalize(old_ty) != new_checked.normalize(new_ty) {
        return false;
    }
    let old_r = old_checked.resolve_named(old_ty);
    let new_r = new_checked.resolve_named(new_ty);
    match (old_r, new_r) {
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => {
            types_structurally_compatible(&a, old_checked, &b, new_checked, visited)
        }
        (Type::Map(k1, v1), Type::Map(k2, v2)) => {
            types_structurally_compatible(&k1, old_checked, &k2, new_checked, visited)
                && types_structurally_compatible(&v1, old_checked, &v2, new_checked, visited)
        }
        (Type::Result(o1, e1), Type::Result(o2, e2)) => {
            types_structurally_compatible(&o1, old_checked, &o2, new_checked, visited)
                && types_structurally_compatible(&e1, old_checked, &e2, new_checked, visited)
        }
        (Type::Borrow { inner: a, .. }, Type::Borrow { inner: b, .. }) => {
            types_structurally_compatible(&a, old_checked, &b, new_checked, visited)
        }
        (Type::Named(n1), Type::Named(n2)) if n1 == n2 => {
            if !visited.insert(n1.clone()) {
                return true;
            }
            let ok = if let (Some(s1), Some(s2)) =
                (old_checked.structs.get(&n1), new_checked.structs.get(&n2))
            {
                s1.fields.len() == s2.fields.len()
                    && s1
                        .fields
                        .iter()
                        .zip(s2.fields.iter())
                        .all(|((f1, t1), (f2, t2))| {
                            f1 == f2
                                && types_structurally_compatible(
                                    t1,
                                    old_checked,
                                    t2,
                                    new_checked,
                                    visited,
                                )
                        })
            } else if let (Some(e1), Some(e2)) =
                (old_checked.enums.get(&n1), new_checked.enums.get(&n2))
            {
                e1.variants.len() == e2.variants.len()
                    && e1
                        .variants
                        .iter()
                        .zip(e2.variants.iter())
                        .all(|((v1, p1), (v2, p2))| {
                            v1 == v2
                                && match (p1, p2) {
                                    (None, None) => true,
                                    (Some(t1), Some(t2)) => types_structurally_compatible(
                                        t1,
                                        old_checked,
                                        t2,
                                        new_checked,
                                        visited,
                                    ),
                                    _ => false,
                                }
                        })
            } else {
                true
            };
            visited.remove(&n1);
            ok
        }
        _ => true,
    }
}

fn collect_nested_type_pairs(
    old_ty: &Type,
    old_checked: &CheckedProgram,
    new_ty: &Type,
    new_checked: &CheckedProgram,
    visited: &mut HashSet<String>,
    out: &mut Vec<(Type, Type)>,
) {
    let old_r = old_checked.resolve_named(old_ty);
    let new_r = new_checked.resolve_named(new_ty);
    match (old_r, new_r) {
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => {
            out.push(((*a).clone(), (*b).clone()));
            collect_nested_type_pairs(&a, old_checked, &b, new_checked, visited, out);
        }
        (Type::Map(k1, v1), Type::Map(k2, v2)) => {
            out.push(((*k1).clone(), (*k2).clone()));
            collect_nested_type_pairs(&k1, old_checked, &k2, new_checked, visited, out);
            out.push(((*v1).clone(), (*v2).clone()));
            collect_nested_type_pairs(&v1, old_checked, &v2, new_checked, visited, out);
        }
        (Type::Result(o1, e1), Type::Result(o2, e2)) => {
            out.push(((*o1).clone(), (*o2).clone()));
            collect_nested_type_pairs(&o1, old_checked, &o2, new_checked, visited, out);
            out.push(((*e1).clone(), (*e2).clone()));
            collect_nested_type_pairs(&e1, old_checked, &e2, new_checked, visited, out);
        }
        (Type::Borrow { inner: a, .. }, Type::Borrow { inner: b, .. }) => {
            out.push(((*a).clone(), (*b).clone()));
            collect_nested_type_pairs(&a, old_checked, &b, new_checked, visited, out);
        }
        (Type::Named(n1), Type::Named(n2)) if n1 == n2 => {
            if !visited.insert(n1.clone()) {
                return;
            }
            if let (Some(s1), Some(s2)) =
                (old_checked.structs.get(&n1), new_checked.structs.get(&n2))
            {
                for ((_, f1), (_, f2)) in s1.fields.iter().zip(s2.fields.iter()) {
                    collect_nested_type_pairs(f1, old_checked, f2, new_checked, visited, out);
                }
            } else if let (Some(e1), Some(e2)) =
                (old_checked.enums.get(&n1), new_checked.enums.get(&n2))
            {
                for ((_, p1), (_, p2)) in e1.variants.iter().zip(e2.variants.iter()) {
                    if let (Some(t1), Some(t2)) = (p1, p2) {
                        out.push((t1.clone(), t2.clone()));
                        collect_nested_type_pairs(t1, old_checked, t2, new_checked, visited, out);
                    }
                }
            }
            visited.remove(&n1);
        }
        _ => {}
    }
}

fn check_nested_type_compatibility(
    pairs: &[(Type, Type)],
    is_param: bool,
    new_fn: &FnDecl,
    old_b: &mut Builder<'_>,
    new_b: &mut Builder<'_>,
    session: &mut Z3Session,
    result: &mut VerifyResult,
) {
    let conj = |items: &[String]| -> String {
        if items.is_empty() {
            "true".to_string()
        } else {
            format!("(and {})", items.join(" "))
        }
    };

    for (idx, (old_ty, new_ty)) in pairs.iter().enumerate() {
        let sort = old_b.sort_of(old_ty);
        let prefix = if is_param { "param" } else { "ret" };
        let sym = format!("compat_nested_{prefix}_{idx}");
        old_b.declare_const(&sym, &sort);
        new_b.declare_const(&sym, &sort);

        let old_term = Term {
            smt: sym.clone(),
            ty: old_ty.clone(),
        };
        let new_term = Term {
            smt: sym,
            ty: new_ty.clone(),
        };

        let omark = old_b.assumptions.len();
        old_b.assume_bounds(&old_term);
        let old_preds = old_b.contract_predicates(&old_term);
        let mut bounds: Vec<String> = old_b
            .assumptions
            .drain(omark..)
            .map(|s| s.to_string())
            .collect();

        let nmark = new_b.assumptions.len();
        let new_preds = new_b.contract_predicates(&new_term);
        bounds.extend(new_b.assumptions.drain(nmark..).map(|s| s.to_string()));

        result.diagnostics.append(&mut old_b.pending);
        result.diagnostics.append(&mut new_b.pending);

        if old_preds.is_empty() && new_preds.is_empty() {
            continue;
        }

        let mut shared_decls: Vec<String> = Vec::new();
        let mut seen_decls: HashSet<String> = HashSet::new();
        for d in old_b.decls.iter().chain(new_b.decls.iter()) {
            if seen_decls.insert(d.clone()) {
                shared_decls.push(d.clone());
            }
        }

        let (assumptions, goal) = if is_param {
            let mut a = bounds;
            a.extend(old_preds);
            (a, conj(&new_preds))
        } else {
            let mut a = bounds;
            a.extend(new_preds);
            (a, conj(&old_preds))
        };

        result.checks += 1;
        match session.query(&shared_decls, &conj(&assumptions), &goal) {
            Ok(out) => {
                let first = out
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                match first {
                    "unsat" => result.proved += 1,
                    "sat" => {
                        result.failed += 1;
                        if is_param {
                            result.diagnostics.push(
                                Diagnostic::error(
                                    "AX-COMPAT-004",
                                    "precondition_tightened",
                                    format!(
                                        "function `{}` tightened a nested parameter refinement; inputs accepted by the previous contract are now rejected",
                                        new_fn.name
                                    ),
                                )
                                .at(new_fn.id, new_fn.span)
                                .with_counterexample(model_to_json(&out))
                                .with_fix_kind("restore_previous_preconditions"),
                            );
                        } else {
                            result.diagnostics.push(
                                Diagnostic::error(
                                    "AX-COMPAT-005",
                                    "postcondition_weakened",
                                    format!(
                                        "function `{}` weakened a nested return refinement; outputs forbidden by the previous contract are now allowed",
                                        new_fn.name
                                    ),
                                )
                                .at(new_fn.id, new_fn.span)
                                .with_counterexample(model_to_json(&out))
                                .with_fix_kind("restore_previous_postconditions"),
                            );
                        }
                    }
                    _ => {
                        result.unknown += 1;
                        result.diagnostics.push(
                            Diagnostic::error(
                                "AX-SMT-002",
                                "solver_unknown",
                                format!(
                                    "could not prove nested type compatibility for `{}`",
                                    new_fn.name
                                ),
                            )
                            .at(new_fn.id, new_fn.span),
                        );
                    }
                }
            }
            Err(err) => {
                result.unknown += 1;
                result
                    .diagnostics
                    .push(Diagnostic::error("AX-SMT-003", "solver_error", err));
            }
        }
    }
}

fn collect_spec_helper_deps(
    fn_decl: &FnDecl,
    sig: &axiom_types::FnSig,
    checked: &CheckedProgram,
    program: &Program,
) -> std::collections::BTreeSet<String> {
    let mut deps = std::collections::BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    let user_fns: HashSet<&str> = program.functions().map(|f| f.name.as_str()).collect();

    let mut record_expr = |expr: &Expr| {
        axiom_ast::visit::visit_expr(expr, &mut |e| {
            if let Some(callee) = e.callee_name() {
                if user_fns.contains(callee) && deps.insert(callee.to_string()) {
                    queue.push_back(callee.to_string());
                }
            }
        });
    };

    for e in fn_decl.requires.iter().chain(&fn_decl.ensures) {
        record_expr(e);
    }

    let mut seen_types = HashSet::new();
    for (_, ty) in sig.value_params() {
        collect_type_spec_callees(
            ty,
            checked,
            &user_fns,
            &mut seen_types,
            &mut deps,
            &mut queue,
        );
    }
    collect_type_spec_callees(
        &sig.ret,
        checked,
        &user_fns,
        &mut seen_types,
        &mut deps,
        &mut queue,
    );

    // Transitive closure over helper bodies and contracts.
    while let Some(name) = queue.pop_front() {
        if let Some(helper_fn) = program.functions().find(|f| f.name == name) {
            helper_fn.visit_exprs(&mut |e| {
                if let Some(callee) = e.callee_name() {
                    if user_fns.contains(callee) && deps.insert(callee.to_string()) {
                        queue.push_back(callee.to_string());
                    }
                }
            });
            if let Some(hsig) = checked.fns.get(&name) {
                for (_, ty) in hsig.value_params() {
                    collect_type_spec_callees(
                        ty,
                        checked,
                        &user_fns,
                        &mut seen_types,
                        &mut deps,
                        &mut queue,
                    );
                }
                collect_type_spec_callees(
                    &hsig.ret,
                    checked,
                    &user_fns,
                    &mut seen_types,
                    &mut deps,
                    &mut queue,
                );
            }
        }
    }
    deps
}

fn collect_type_spec_callees(
    ty: &Type,
    checked: &CheckedProgram,
    user_fns: &HashSet<&str>,
    seen_types: &mut HashSet<String>,
    deps: &mut std::collections::BTreeSet<String>,
    queue: &mut std::collections::VecDeque<String>,
) {
    match ty {
        Type::Named(name) => {
            if !seen_types.insert(name.clone()) {
                return;
            }
            if let Some(alias) = checked.aliases.get(name) {
                if let Some(pred) = &alias.predicate {
                    axiom_ast::visit::visit_expr(pred, &mut |e| {
                        if let Some(callee) = e.callee_name() {
                            if user_fns.contains(callee) && deps.insert(callee.to_string()) {
                                queue.push_back(callee.to_string());
                            }
                        }
                    });
                }
                collect_type_spec_callees(&alias.base, checked, user_fns, seen_types, deps, queue);
            } else if let Some(s) = checked.structs.get(name) {
                for inv in &s.invariants {
                    axiom_ast::visit::visit_expr(inv, &mut |e| {
                        if let Some(callee) = e.callee_name() {
                            if user_fns.contains(callee) && deps.insert(callee.to_string()) {
                                queue.push_back(callee.to_string());
                            }
                        }
                    });
                }
                for (_, fty) in &s.fields {
                    collect_type_spec_callees(fty, checked, user_fns, seen_types, deps, queue);
                }
            } else if let Some(en) = checked.enums.get(name) {
                for (_, payload) in &en.variants {
                    if let Some(pty) = payload {
                        collect_type_spec_callees(pty, checked, user_fns, seen_types, deps, queue);
                    }
                }
            }
        }
        Type::List(inner) | Type::Option(inner) | Type::Borrow { inner, .. } => {
            collect_type_spec_callees(inner, checked, user_fns, seen_types, deps, queue);
        }
        Type::Map(k, v) => {
            collect_type_spec_callees(k, checked, user_fns, seen_types, deps, queue);
            collect_type_spec_callees(v, checked, user_fns, seen_types, deps, queue);
        }
        Type::Result(o, e) => {
            collect_type_spec_callees(o, checked, user_fns, seen_types, deps, queue);
            collect_type_spec_callees(e, checked, user_fns, seen_types, deps, queue);
        }
        _ => {}
    }
}

fn canonical_fn_json(f: &FnDecl) -> serde_json::Value {
    let mut v = serde_json::to_value(f).unwrap_or(serde_json::Value::Null);
    strip_loc(&mut v);
    v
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
