use super::*;

fn scalar(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Bool | Type::U8 | Type::U32 | Type::U64 | Type::I64
    )
}

pub(super) fn target<'a>(
    program: &'a Program,
    checked: &'a CheckedProgram,
    unique: Option<&str>,
) -> Result<Option<(&'a FnDecl, &'a FnSig)>, Box<Diagnostic>> {
    let mut target = None;
    for f in program.functions().filter(|f| !f.is_test) {
        // verify_in_mode already validated each signature.
        let sig = &checked.fns[&f.name];
        if sig.ensures.is_empty() {
            if f.is_pub && !matches!(checked.resolve_named(&sig.ret), Type::Unit) {
                return Err(Box::new(
                    Diagnostic::error(
                        "AX-SPEC-005",
                        "missing_contract",
                        format!("public function `{}` needs a postcondition", f.name),
                    )
                    .at(f.id, f.span),
                ));
            }
        } else if unique.is_none_or(|name| name == f.name) {
            target = Some((f, sig));
        }
    }
    if target.is_none() {
        return Err(Box::new(Diagnostic::error(
            "AX-SPEC-005",
            "missing_contract",
            match unique {
                Some(name) => format!("expected a non-test function `{name}` with a postcondition"),
                None => {
                    "contract audit requires at least one non-test function with a postcondition"
                        .into()
                }
            },
        )));
    }
    Ok(target.filter(|_| unique.is_some()))
}

impl Builder<'_> {
    pub(super) fn check_unique(&mut self, session: &mut Z3Session, result: &mut VerifyResult) {
        result.checks += 1;
        let diag = match self.unique_result(session) {
            Ok(None) => {
                result.proved += 1;
                return;
            }
            Ok(Some(diag)) => {
                result.failed += 1;
                diag
            }
            Err(err) => {
                result.unknown += 1;
                Diagnostic::error("AX-SMT-003", "solver_error", err)
            }
        };
        result
            .diagnostics
            .push(diag.at(self.sig.decl_id, self.fn_span));
    }

    // This builder is fresh. In particular, no path through the implementation
    // can constrain either candidate. Both see the same inputs and pure helpers.
    fn unique_result(&mut self, session: &mut Z3Session) -> Result<Option<Diagnostic>, String> {
        if !scalar(&self.sig.ret)
            || !self
                .sig
                .params
                .iter()
                .all(|p| matches!(p, ParamInfo::Value{ty,..} if scalar(ty)))
        {
            return Ok(Some(Diagnostic::error(
                "AX-SPEC-005",
                "unsupported_contract",
                "result uniqueness requires Bool, U8, U32, U64 or I64 parameters and result",
            )));
        }
        self.contracts_only = true;

        self.assume_inputs();
        let inputs: Vec<_> = self
            .sig
            .value_params()
            .map(|(name, _)| (name.to_owned(), self.env[name].smt.clone()))
            .collect();
        let left = self.candidate();
        let right = self.candidate();
        if let Some(diag) = self.pending.pop() {
            return Ok(Some(diag));
        }
        // Candidate results need not occur in the body. Check that partial
        // operations in the specification are defined on these paths too.
        for ob in &self.obligations {
            let negated = format!("(and true {} (not {}))", ob.assumptions.join(" "), ob.goal);
            if session.check_sat(&self.decls, &negated)? {
                return Ok(Some(Diagnostic::error(
                    "AX-SPEC-005",
                    "partial_contract",
                    format!(
                        "cannot establish `{}` for arbitrary contract candidates",
                        ob.expected
                    ),
                )));
            }
        }
        let assumptions = format!("(and true {})", self.assumptions.join(" "));
        let output = session.query(&self.decls, &assumptions, &format!("(= {left} {right})"))?;
        match output.lines().next().map(str::trim) {
            Some("unsat") => Ok(None),
            Some("sat") => {
                let mut values = model::scalar_values(&output);
                let mut take = |sym: &str| {
                    values
                        .remove(sym)
                        .ok_or_else(|| format!("missing scalar witness for {sym}"))
                };
                let mut args = serde_json::Map::new();
                for (name, sym) in inputs {
                    args.insert(name, take(&sym)?);
                }
                let a = take(&left)?;
                let b = take(&right)?;
                if a == b {
                    return Err("expected distinct contract results".into());
                }
                let args = serde_json::Value::Object(args);
                Ok(Some(
                    Diagnostic::error(
                        "AX-SPEC-004",
                        "ambiguous_postcondition",
                        format!(
                            "the contract of `{}` permits both {a} and {b} for {args}",
                            self.sig.name
                        ),
                    )
                    .with_counterexample(serde_json::json!({"inputs":args,"results":[a,b]}))
                    .with_fix_kind("clarify_postcondition"),
                ))
            }
            _ => Err(format!("could not establish result uniqueness: {output}")),
        }
    }

    fn candidate(&mut self) -> String {
        let sym = self.fresh("candidate");
        let sort = self.sort_of(&self.sig.ret.clone());
        self.declare_const(&sym, &sort);
        let term = Term {
            smt: sym.clone(),
            ty: self.sig.ret.clone(),
        };
        self.assume_bounds(&term);
        self.env.insert("result".into(), term);
        for clause in &self.sig.ensures.clone() {
            let predicate = self.translate(clause);
            self.assume(&predicate.smt);
        }
        sym
    }
}
