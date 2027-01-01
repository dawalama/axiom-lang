//! Counterexample search only. Restrict bounded integer ranges to a small
//! domain, then enumerate every element. Restrictions are asserted outside
//! the formula, including when the quantifier occurs under negation.
use super::model::{parse_sexprs, Sexpr};
use super::Obligation;
use Sexpr::{Atom, List};

const WIDTH: usize = 3;

fn atom(e: &Sexpr, s: &str) -> bool {
    matches!(e, Atom(name) if name == s)
}

fn mentions(expr: &Sexpr, name: &str) -> bool {
    match expr {
        Atom(a) => a == name,
        List(items) => items.iter().any(|e| mentions(e, name)),
    }
}

// Recognize only the exact range emitted by all_indices.
fn range(items: &[Sexpr]) -> Option<(&str, &Sexpr, &Sexpr)> {
    let [op, List(vars), term @ List(imp)] = items else {
        return None;
    };
    let [List(binding)] = vars.as_slice() else {
        return None;
    };
    let [Atom(name), sort] = binding.as_slice() else {
        return None;
    };
    let [arrow, List(bounds), _] = imp.as_slice() else {
        return None;
    };
    let [and, List(lo), List(hi)] = bounds.as_slice() else {
        return None;
    };
    let [le, zero, x] = lo.as_slice() else {
        return None;
    };
    let [lt, y, end] = hi.as_slice() else {
        return None;
    };
    (atom(op, "forall")
        && atom(sort, "Int")
        && atom(arrow, "=>")
        && atom(and, "and")
        && atom(le, "<=")
        && atom(zero, "0")
        && atom(x, name)
        && atom(lt, "<")
        && atom(y, name)
        && name.starts_with("all_index!")
        && !mentions(end, name))
    .then_some((name, end, term))
}

#[derive(Default)]
struct Expansion {
    bindings: Vec<(String, usize)>,
    guards: Vec<String>,
    bytes: usize,
}

impl Expansion {
    fn render(&mut self, expr: &Sexpr, out: &mut String) -> Option<()> {
        // Bound the work even for deeply nested predicates.
        if self.bytes > 2_000_000 {
            return None;
        }
        self.bytes += 3;
        match expr {
            Atom(name) => {
                self.bytes += name.len();
                if let Some((_, index)) = self.bindings.iter().rev().find(|(x, _)| x == name) {
                    out.push_str(&index.to_string());
                } else {
                    out.push_str(name);
                }
            }
            List(items) => {
                if let Some((name, end, term)) = range(items) {
                    let mut limit = String::new();
                    self.render(end, &mut limit)?;
                    self.guards.push(format!("(<= {limit} {WIDTH})"));
                    out.push_str("(and");
                    for index in 0..WIDTH {
                        out.push(' ');
                        self.bindings.push((name.to_owned(), index));
                        self.render(term, out)?;
                        self.bindings.pop();
                    }
                } else {
                    // Never substitute into an unfamiliar binding form.
                    if items.first().is_some_and(|op| {
                        ["forall", "exists", "let", "lambda", "match"]
                            .iter()
                            .any(|s| atom(op, s))
                    }) {
                        return None;
                    }
                    out.push('(');
                    for (i, item) in items.iter().enumerate() {
                        if i != 0 {
                            out.push(' ');
                        }
                        self.render(item, out)?;
                    }
                }
                out.push(')');
            }
        }
        Some(())
    }

    fn formula(&mut self, text: &str) -> Option<String> {
        if !text.contains("(forall ") {
            return Some(text.to_owned());
        }
        if text.contains(['"', '|', ';']) {
            return None;
        }
        // The model parser tolerates truncated solver output. Require a
        // complete internal expression here, and cap recursive traversal.
        let mut depth = 0usize;
        for byte in text.bytes() {
            match byte {
                b'(' if depth >= 256 => return None,
                b'(' => depth += 1,
                b')' => depth = depth.checked_sub(1)?,
                _ => (),
            }
        }
        if depth != 0 {
            return None;
        }
        let terms = parse_sexprs(text);
        let [expr] = terms.as_slice() else {
            return None;
        };
        let mut out = String::new();
        self.render(expr, &mut out)?;
        Some(out)
    }
}

pub(super) fn restrict(path: &Obligation) -> Option<Obligation> {
    let mut limited = path.clone();
    let mut expansion = Expansion::default();
    for assumption in &mut limited.assumptions {
        if assumption.contains("(forall ") {
            *assumption = expansion.formula(assumption)?.into();
        }
    }
    limited.goal = expansion.formula(&path.goal)?;
    for part in &mut limited.conjuncts {
        part.goal = expansion.formula(&part.goal)?;
    }
    if expansion.guards.is_empty() {
        return None;
    }
    limited
        .assumptions
        .extend(expansion.guards.into_iter().map(Into::into));
    Some(limited)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObligationKind, Z3Session};

    fn all(i: &str, end: &str, body: &str) -> String {
        format!("(forall (({i} Int)) (=> (and (<= 0 {i}) (< {i} {end})) {body}))")
    }

    #[test]
    fn unsupported_or_incomplete_ranges_are_not_expanded() {
        let i = "all_index!1";
        for text in [
            all(i, i, "true"),
            all(i, "3", "true").replace("(< ", "(<= "),
            all(i, "3", "true").replace("true", "(let ((x 0)) true)"),
            all(i, "3", "true").trim_end_matches(')').to_owned(),
        ] {
            assert!(Expansion::default().formula(&text).is_none());
        }
    }

    #[test]
    fn restricted_search_can_only_report_real_counterexamples() {
        if crate::z3_version().is_none() {
            return;
        }
        let i = "all_index!1";
        let j = "all_index!10";
        let inner = all(j, i, &format!("(< {j} {i})"));
        let nested = all(i, "3", &inner);
        let beyond = (WIDTH + 1).to_string();
        for (goal, expected) in [
            (nested.clone(), "unknown"),
            (format!("(not {nested})"), "sat"),
            (all(i, "0", "false"), "unknown"),
            (all(i, "2", "false"), "sat"),
            // A truncated enumeration would incorrectly refute this negation.
            (
                format!("(not {})", all(i, &beyond, &format!("(< {i} {WIDTH})"))),
                "unknown",
            ),
            // The second row alone exceeds the limit. Its bound must be
            // instantiated with the outer index before leaving the scope.
            (
                format!(
                    "(not {})",
                    all(
                        i,
                        "2",
                        &all(
                            j,
                            &format!("(ite (= {i} 1) {beyond} 0)"),
                            &format!("(< {j} {WIDTH})")
                        )
                    )
                ),
                "unknown",
            ),
            // Nor can a real violation outside the domain count as a proof.
            (all(i, &beyond, &format!("(< {i} {WIDTH})")), "unknown"),
        ] {
            let path = Obligation {
                assumptions: vec![],
                goal,
                kind: ObligationKind::Assertion,
                node: 0,
                span: Default::default(),
                expected: String::new(),
                fix: String::new(),
                returned_helper: None,
                conjuncts: vec![],
            };
            let mut observed = false;
            let result = Z3Session::recover_counterexample(500, &[], &path, |_| {
                observed = true;
                Ok(())
            })
            .unwrap();
            assert_eq!(result.0.lines().next(), Some(expected), "{}", path.goal);
            assert_eq!(observed, expected == "sat");
            if observed {
                // Adding the goal as a premise makes this path impossible.
                let mut unreachable = path.clone();
                unreachable.assumptions.push(path.goal.clone().into());
                let miss = Z3Session::recover_counterexample(500, &[], &unreachable, |_| {
                    panic!("impossible path produced a model")
                })
                .unwrap();
                assert_eq!(miss.0, "unknown");
                let error = Z3Session::recover_counterexample(500, &[], &path, |_| {
                    Err("missing model input".into())
                });
                assert_eq!(error.unwrap_err(), "missing model input");
            }
        }
    }
}
