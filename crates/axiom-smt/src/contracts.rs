use super::*;

pub(super) fn scalar(ty: &Type) -> bool {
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

// Name each observable scalar so the diagnostic reads the same model that
// witnessed ambiguity. Struct handles themselves have no value semantics.
pub(super) enum Witness {
    Scalar(String),
    Fields(Vec<(String, String)>),
}

impl Witness {
    pub(super) fn observe(b: &Builder<'_>, term: &Term, terms: &mut Vec<String>) -> Self {
        let Type::Named(name) = &term.ty else {
            terms.push(term.smt.clone());
            return Self::Scalar(term.smt.clone());
        };
        let mut fields = Vec::new();
        for (field, _) in &b.checked.structs[name].fields {
            let key = format!(
                "(field_{}_{} {})",
                sanitize(name),
                sanitize(field),
                term.smt
            );
            terms.push(key.clone());
            fields.push((field.clone(), key));
        }
        Self::Fields(fields)
    }

    fn equality(&self, other: &Self) -> Result<String, String> {
        match (self, other) {
            (Self::Scalar(a), Self::Scalar(b)) => Ok(format!("(= {a} {b})")),
            (Self::Fields(a), Self::Fields(b)) if a.len() == b.len() && !a.is_empty() => {
                let mut terms = Vec::new();
                for ((name, x), (other, y)) in a.iter().zip(b) {
                    if name != other {
                        return Err("mismatched candidate fields".into());
                    }
                    terms.push(format!("(= {x} {y})"));
                }
                Ok(format!("(and {})", terms.join(" ")))
            }
            _ => Err("mismatched candidate shapes".into()),
        }
    }

    pub(super) fn decode(
        &self,
        values: &HashMap<String, serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let read = |sym: &str| {
            values
                .get(sym)
                .cloned()
                .ok_or_else(|| format!("missing scalar witness for {sym}"))
        };
        match self {
            Self::Scalar(sym) => read(sym),
            Self::Fields(fields) => {
                let mut obj = serde_json::Map::new();
                for (field, sym) in fields {
                    obj.insert(field.clone(), read(sym)?);
                }
                Ok(serde_json::Value::Object(obj))
            }
        }
    }
}

impl Builder<'_> {
    pub(super) fn supported_witness(&self, ty: &Type) -> bool {
        match ty {
            Type::Named(name) => self.checked.structs.get(name).is_some_and(|info| {
                info.invariants.is_empty()
                    && !info.fields.is_empty()
                    && info.fields.iter().all(|(_, ty)| scalar(ty))
            }),
            _ => scalar(ty),
        }
    }

    fn witness(&mut self, term: &Term) -> Witness {
        let Type::Named(name) = &term.ty else {
            return Witness::Scalar(term.smt.clone());
        };
        let sort = self.sort_of(&term.ty);
        let mut fields = Vec::new();
        for (field, ty) in self.checked.structs[name].fields.clone() {
            let projection = format!("field_{}_{}", sanitize(name), sanitize(&field));
            let field_sort = self.sort_of(&ty);
            self.declare_fun(&projection, &[&sort], &field_sort);
            let sym = self.fresh("witness");
            self.declare_const(&sym, &field_sort);
            self.assume(&format!("(= {sym} ({projection} {}))", term.smt));
            self.assume_bounds(&Term {
                smt: sym.clone(),
                ty,
            });
            fields.push((field, sym));
        }
        Witness::Fields(fields)
    }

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
        if !self.supported_witness(&self.sig.ret)
            || !self
                .sig
                .params
                .iter()
                .all(|p| matches!(p, ParamInfo::Value{ty,..} if self.supported_witness(ty)))
        {
            return Ok(Some(Diagnostic::error(
                "AX-SPEC-005",
                "unsupported_contract",
                "result uniqueness requires Bool, U8, U32, U64, I64 or plain structs of those scalars",
            )));
        }
        self.contracts_only = true;

        self.assume_inputs();
        let mut inputs = Vec::new();
        for (name, _) in self.sig.clone().value_params() {
            inputs.push((name.to_owned(), self.witness(&self.env[name].clone())));
        }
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
        let output = session.query(&self.decls, &assumptions, &left.equality(&right)?)?;
        match output.lines().next().map(str::trim) {
            Some("unsat") => Ok(None),
            Some("sat") => {
                let values = model::scalar_values(&output);
                let mut args = serde_json::Map::new();
                for (name, witness) in inputs {
                    args.insert(name, witness.decode(&values)?);
                }
                let a = left.decode(&values)?;
                let b = right.decode(&values)?;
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

    fn candidate(&mut self) -> Witness {
        let sym = self.fresh("candidate");
        let sort = self.sort_of(&self.sig.ret.clone());
        self.declare_const(&sym, &sort);
        let term = Term {
            smt: sym.clone(),
            ty: self.sig.ret.clone(),
        };
        self.assume_bounds(&term);
        let witness = self.witness(&term);
        self.env.insert("result".into(), term);
        for clause in &self.sig.ensures.clone() {
            let predicate = self.translate(clause);
            self.assume(&predicate.smt);
        }
        witness
    }
}

// Only observe terms that the verifier already declared. A model may omit
// unused fields or assign a value outside their source type. Never fill
// missing fields with defaults or label a partial projection as input.
impl Builder<'_> {
    pub(super) fn model_inputs(
        &self,
        session: &mut Z3Session,
    ) -> Result<Option<serde_json::Value>, String> {
        if self.sig.params.is_empty() {
            return Ok(None);
        }
        let mut terms = Vec::new();
        let mut inputs = Vec::new();
        let mut lists = Vec::new();
        for param in &self.sig.params {
            let ParamInfo::Value { name, ty } = param else {
                return Ok(None);
            };
            let Some(term) = self.entry_env.get(name) else {
                return Ok(None);
            };
            if let Type::List(inner) = ty {
                if !scalar(inner) {
                    return Ok(None);
                }
                let length = format!("(list_len {})", term.smt);
                terms.push(length.clone());
                lists.push((name, inner.as_ref(), &term.smt, length));
                continue;
            }
            if !self.supported_witness(ty) {
                return Ok(None);
            }
            if let Type::Named(record) = ty {
                for (field, _) in &self.checked.structs[record].fields {
                    let projection = format!("field_{}_{}", sanitize(record), sanitize(field));
                    if !self.declared_funs.contains(&projection) {
                        return Ok(None);
                    }
                }
            }
            inputs.push((name, ty, Witness::observe(self, term, &mut terms)));
        }
        let values = session.values(&terms)?;
        let bindings: HashMap<_, _> = terms.into_iter().zip(values).collect();
        let mut result = serde_json::Map::new();
        for (name, ty, witness) in inputs {
            let value = witness.decode(&bindings)?;
            let valid = match ty {
                Type::Named(record) => self.checked.structs[record]
                    .fields
                    .iter()
                    .all(|(field, kind)| fits(kind, &value[field])),
                _ => fits(ty, &value),
            };
            if !valid {
                return Ok(None);
            }
            result.insert(name.clone(), value);
        }
        // Observe lengths first. Never allocate from an unbounded model value
        // or turn a truncated prefix into a purported entry argument.
        const MAX_ITEMS: usize = 32;
        let mut reads = Vec::new();
        let mut ranges = Vec::new();
        for (name, inner, list, length) in lists {
            let Some(len) = bindings[&length].as_u64() else {
                return Ok(None);
            };
            if len > (MAX_ITEMS - reads.len()) as u64 {
                return Ok(None);
            }
            let items = Self::list_items_name(if *inner == Type::Bool { "Bool" } else { "Int" });
            if len > 0 && !self.declared_funs.contains(&items) {
                return Ok(None);
            }
            let start = reads.len();
            for i in 0..len {
                reads.push(format!("(select ({items} {list}) {i})"));
            }
            ranges.push((name, inner, start..reads.len()));
        }
        // Both get-value queries run before the failing solver scope is popped.
        let elements = if reads.is_empty() {
            vec![]
        } else {
            session.values(&reads)?
        };
        for (name, inner, range) in ranges {
            let values = &elements[range];
            if !values.iter().all(|v| fits(inner, v)) {
                return Ok(None);
            }
            result.insert(name.clone(), serde_json::Value::Array(values.to_vec()));
        }
        Ok(Some(result.into()))
    }
}

fn fits(ty: &Type, value: &serde_json::Value) -> bool {
    match ty {
        Type::Bool => value.is_boolean(),
        Type::U8 => value.as_u64().is_some_and(|v| u8::try_from(v).is_ok()),
        Type::U32 => value.as_u64().is_some_and(|v| u32::try_from(v).is_ok()),
        Type::U64 => value.is_u64(),
        Type::I64 => value.is_i64(),
        _ => false,
    }
}
