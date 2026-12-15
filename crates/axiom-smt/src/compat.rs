use super::*;
/// Verify that `new_program` is contract-compatible with `old_program`:
/// - No function in `old_program` was removed (`AX-COMPAT-001`).
/// - Value parameter count and normalized base types match (`AX-COMPAT-002`).
/// - Capabilities did not escalate (`AX-COMPAT-003`).
/// - Preconditions were not tightened: `old_pre => new_pre` (`AX-COMPAT-004`).
/// - Postconditions were not weakened: `(old_pre && new_post) => old_post` (`AX-COMPAT-005`).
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

        // 1. Check signature base types.
        let old_params: Vec<(&str, &Type)> = old_sig.value_params().collect();
        let new_params: Vec<(&str, &Type)> = new_sig.value_params().collect();
        let params_compatible = (!old_fn.is_pub || new_fn.is_pub)
            && old_params.len() == new_params.len()
            && old_params
                .iter()
                .zip(new_params.iter())
                .all(|((_, t1), (_, t2))| old_checked.normalize(t1) == new_checked.normalize(t2))
            && old_checked.normalize(&old_sig.ret) == new_checked.normalize(&new_sig.ret);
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

        // 3. Build shared SMT context for old and new contracts.
        let empty_rec: HashSet<String> = HashSet::new();
        let mut old_b = Builder::new(
            old_checked,
            old_expr_types,
            options,
            &empty_rec,
            old_fn,
            old_sig,
        );
        let mut new_b = Builder::new(
            new_checked,
            new_expr_types,
            options,
            &empty_rec,
            new_fn,
            new_sig,
        );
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
            base_bounds.extend(old_b.assumptions.drain(mark..).map(|s| s.to_string()));

            old_pre_terms.extend(old_b.contract_predicates(&old_term));
            new_pre_terms.extend(new_b.contract_predicates(&new_term));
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
        old_post_terms.extend(old_b.contract_predicates(&old_ret));
        new_post_terms.extend(new_b.contract_predicates(&new_ret));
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
        match session.query(&shared_decls, &conj(&pre_assumptions), &pre_goal) {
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
                            .with_counterexample(model_to_json(&out))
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
        match session.query(&shared_decls, &conj(&post_assumptions), &post_goal) {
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
                            .with_counterexample(model_to_json(&out))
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
    }

    result
}
