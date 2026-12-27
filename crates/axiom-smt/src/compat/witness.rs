use super::*;
use serde_json::{json, Value};

// Only direct scalars and flat records have a complete source-level rendering.
// A compatibility example describes the contracts, never the function body.
#[derive(Default)]
pub(super) struct Example {
    inputs: Vec<(String, contracts::Witness)>,
    result: Option<contracts::Witness>,
    terms: Vec<String>,
    clauses: usize,
    values: Vec<Value>,
}

impl Example {
    pub(super) fn new(b: &Builder<'_>, result: Option<&Term>, clauses: &[String]) -> Self {
        let mut example = Self::default();
        for (name, ty) in b.sig.value_params() {
            if !b.supported_witness(ty) {
                return Self::default();
            }
            let Some(term) = b.env.get(name) else {
                return Self::default();
            };
            if term.smt == "compat_result" {
                return Self::default();
            }
            let witness = example.observe(b, term);
            example.inputs.push((name.into(), witness));
        }
        if let Some(term) = result {
            if !b.supported_witness(&term.ty) {
                return Self::default();
            }
            example.result = Some(example.observe(b, term));
        }
        // SMT-LIB get-value requires ground, quantifier-free expressions.
        if clauses
            .iter()
            .all(|s| !s.contains("(forall ") && !s.contains("(exists "))
        {
            example.clauses = clauses.len();
            example.terms.extend_from_slice(clauses);
        }
        example
    }

    fn observe(&mut self, b: &Builder<'_>, term: &Term) -> contracts::Witness {
        let Type::Named(name) = &term.ty else {
            self.terms.push(term.smt.clone());
            return contracts::Witness::Scalar(term.smt.clone());
        };
        // contract_predicates already declared these projections.
        let mut fields = Vec::new();
        for (field, _) in &b.checked.structs[name].fields {
            let key = format!(
                "(field_{}_{} {})",
                sanitize(name),
                sanitize(field),
                term.smt
            );
            self.terms.push(key.clone());
            fields.push((field.clone(), key));
        }
        contracts::Witness::Fields(fields)
    }

    pub(super) fn query(
        &mut self,
        session: &mut Z3Session,
        decls: &[String],
        assumptions: &str,
        goal: &str,
    ) -> Result<String, String> {
        session.query_observed(decls, assumptions, goal, &self.terms, &mut self.values)
    }

    pub(super) fn render(&self, raw: &str) -> Value {
        let mut model = model_to_json(raw);
        if self.values.is_empty() {
            return model;
        }
        let split = self.values.len() - self.clauses;
        let bindings: HashMap<_, _> = self
            .terms
            .iter()
            .cloned()
            .zip(self.values[..split].iter().cloned())
            .collect();
        let mut inputs = serde_json::Map::new();
        for (name, witness) in &self.inputs {
            let Ok(v) = witness.decode(&bindings) else {
                return model;
            };
            inputs.insert(name.clone(), v);
        }
        let mut example = json!({"inputs":inputs});
        let label = if let Some(witness) = &self.result {
            let Ok(v) = witness.decode(&bindings) else {
                return model;
            };
            example["allowed_result"] = v;
            "violated_old_ensures"
        } else {
            "violated_new_requires"
        };
        if self.clauses > 0 {
            let indices: Vec<_> = self.values[split..]
                .iter()
                .enumerate()
                .filter_map(|(i, v)| (v.as_bool() == Some(false)).then_some(i + 1))
                .collect();
            example[label] = json!(indices);
        }
        model["contract_example"] = example;
        model
    }
}
