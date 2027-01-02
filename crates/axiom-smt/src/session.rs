use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;

/// One Z3 process with function-local declarations and explicit response delimiters.
pub(super) struct Z3Session {
    timeout_ms: u64,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

#[derive(Clone, Copy)]
enum Tactic {
    Default,
    Simplify,
}

enum Search<'a> {
    Quick,
    Full(Option<&'a str>),
}

impl Z3Session {
    pub(super) fn spawn(timeout_ms: u64) -> Result<Self, String> {
        let timeout = format!("-t:{timeout_ms}");
        let mut child = Command::new("z3")
            .args(["-smt2", "-in", &timeout])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("failed to spawn z3: {e}"))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "z3 stdin unavailable".to_string())?;
        stdin
            .write_all(b"(set-logic ALL)\n")
            .map_err(|e| format!("failed to write to z3: {e}"))?;
        let stdout = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| "z3 stdout unavailable".to_string())?,
        );
        Ok(Self {
            timeout_ms,
            child,
            stdin,
            stdout,
        })
    }

    fn exchange(&mut self, script: &str) -> Result<String, String> {
        self.stdin
            .write_all(script.as_bytes())
            .and_then(|()| self.stdin.write_all(b"(echo \"AXIOM_QUERY_DONE\")\n"))
            .map_err(|e| format!("failed to write to z3: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("failed to flush z3 input: {e}"))?;

        let mut output = String::new();
        loop {
            let mut line = String::new();
            let read = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("failed to read z3 output: {e}"))?;
            if read == 0 {
                return Err("z3 terminated unexpectedly".to_string());
            }
            if line.trim() == "AXIOM_QUERY_DONE" {
                break;
            }
            output.push_str(&line);
        }
        Ok(output)
    }

    pub(super) fn values(&mut self, terms: &[String]) -> Result<Vec<serde_json::Value>, String> {
        let raw = self.exchange(&format!("(get-value ({}))", terms.join(" ")))?;
        super::model::observations(&raw, terms.len())
    }

    fn solve_observed(
        &mut self,
        script: &str,
        parts: &[super::Conjunct],
        observe: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(String, Option<usize>), String> {
        let mut output = self.exchange(script)?;
        let result = (|| match output.trim() {
            "sat" => {
                let model = self.exchange("(get-model)\n")?;
                if !model.trim().starts_with('(') || model.trim().starts_with("(error") {
                    Err(format!("invalid Z3 model: {model}"))
                } else {
                    output.push_str(&model);
                    observe(self)?;
                    // Read the same counterexample before popping the goal. A second
                    // check-sat could choose different inputs or an unreachable clause.
                    let index = if parts.is_empty() {
                        None
                    } else {
                        let goals = parts
                            .iter()
                            .map(|p| p.goal.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        let values = self.exchange(&format!("(get-value ({goals}))"))?;
                        Some(super::model::first_false(&values, parts.len())?)
                    };
                    Ok((output, index))
                }
            }
            "unsat" | "unknown" => Ok((output, None)),
            _ => Err(format!("unexpected Z3 response: {output}")),
        })();
        self.stdin
            .write_all(b"(pop 1)\n")
            .map_err(|e| e.to_string())?;
        result
    }

    pub(super) fn query(
        &mut self,
        decls: &[String],
        assumptions: &str,
        goal: &str,
    ) -> Result<String, String> {
        self.query_observed(decls, assumptions, goal, &[], &mut Vec::new())
    }

    // Only inspect a failing model. Observations never add constraints or
    // trigger another check-sat, so they cannot alter the compatibility proof.
    pub(super) fn query_observed(
        &mut self,
        decls: &[String],
        assumptions: &str,
        goal: &str,
        terms: &[String],
        values: &mut Vec<serde_json::Value>,
    ) -> Result<String, String> {
        values.clear();
        self.solve_observed(
            &format!(
                "(push 1)\n{}\n(assert (not (=> {assumptions} {goal})))\n(check-sat)\n",
                decls.join("\n")
            ),
            &[],
            |session| {
                if !terms.is_empty() {
                    *values = session.values(terms)?;
                }
                Ok(())
            },
        )
        .map(|(output, _)| output)
    }

    // A finite counterexample also violates the original obligation. No
    // other result from a restricted search can resolve an unknown.
    pub(super) fn recover_counterexample(
        timeout_ms: u64,
        decls: &[String],
        path: &super::Obligation,
        observe: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(String, Option<usize>), String> {
        let Some(path) = super::finite::restrict(path) else {
            return Ok(("unknown".into(), None));
        };
        let result =
            Self::check_isolated(timeout_ms.min(500), Tactic::Default, decls, &path, observe)?;
        if result.0.lines().next().map(str::trim) == Some("sat") {
            Ok(result)
        } else {
            Ok(("unknown".into(), None))
        }
    }

    fn check_isolated(
        timeout_ms: u64,
        tactic: Tactic,
        decls: &[String],
        path: &super::Obligation,
        observe: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(String, Option<usize>), String> {
        let check = match tactic {
            Tactic::Default => "(check-sat)",
            Tactic::Simplify => "(check-sat-using (then simplify solve-eqs smt))",
        };
        Self::spawn(timeout_ms)?.solve_observed(
            &format!(
                "(push 1)\n{}\n(assert (and true {}))\n(assert (not {}))\n{check}\n",
                decls.join("\n"),
                path.assumptions.join(" "),
                path.goal
            ),
            &path.conjuncts,
            observe,
        )
    }

    // Give ordinary proofs a head start. If quantifier instantiation stalls,
    // look for a finite counterexample before spending the full timeout.
    // A miss always gets the original unrestricted check.
    pub(super) fn check_obligation(
        &mut self,
        decls: &[String],
        previous: Option<&[Arc<str>]>,
        path: &super::Obligation,
        witness: Option<&str>,
        mut observe: impl FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(String, Option<usize>), String> {
        let quantified = path.goal.contains("(forall ((all_index!")
            || path
                .assumptions
                .iter()
                .any(|a| a.contains("(forall ((all_index!"));
        let early = quantified && self.timeout_ms >= 1000;
        let answer = self.check_path(
            previous.is_none().then_some(decls),
            (previous.unwrap_or_default(), &path.assumptions),
            &path.goal,
            &path.conjuncts,
            if early {
                Search::Quick
            } else {
                Search::Full(witness)
            },
            &mut observe,
        )?;
        if answer.0.trim() != "unknown" || !quantified {
            return Ok(answer);
        }
        let retry = Self::recover_counterexample(self.timeout_ms, decls, path, &mut observe)?;
        if retry.0.trim() != "unknown" || !early {
            return Ok(retry);
        }
        // Incremental instantiations can hinder proofs about several related
        // lists. Simplify equalities in a clean solver with the *original*
        // path, including every assumption and no finite range constraints.
        let isolated = Self::check_isolated(
            self.timeout_ms.min(1000),
            Tactic::Simplify,
            decls,
            path,
            &mut observe,
        )?;
        if isolated.0.trim() != "unknown" {
            return Ok(isolated);
        }
        // The first attempt popped just the goal, leaving this path active.
        let full = self.check_path(
            None,
            (&path.assumptions, &path.assumptions),
            &path.goal,
            &path.conjuncts,
            Search::Full(witness),
            &mut observe,
        )?;
        if full.0.trim() != "unknown" {
            return Ok(full);
        }
        // Retry the unrestricted formula once with the normal tactic and no
        // accumulated quantifier instantiations. Propagate unknown and errors.
        Self::check_isolated(self.timeout_ms, Tactic::Default, decls, path, observe)
    }

    // Scope declarations once per function. Each path assumption owns a frame,
    // so moving to a sibling drops exactly the suffix that no longer holds.
    // A goal always has its own temporary frame, popped by solve_observed().
    fn check_path(
        &mut self,
        decls: Option<&[String]>,
        (previous, current): (&[Arc<str>], &[Arc<str>]),
        goal: &str,
        parts: &[super::Conjunct],
        search: Search<'_>,
        mut observe: impl FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(String, Option<usize>), String> {
        let mut script = String::new();
        if let Some(decls) = decls {
            script.push_str("(push 1)\n");
            script.push_str(&decls.join("\n"));
            script.push('\n');
        }
        let shared = previous
            .iter()
            .zip(current)
            .take_while(|(x, y)| Arc::ptr_eq(x, y))
            .count();
        if previous.len() > shared {
            script.push_str(&format!("(pop {})\n", previous.len() - shared));
        }
        for assumption in &current[shared..] {
            script.push_str(&format!("(push 1)\n(assert {assumption})\n"));
        }
        if let Search::Full(Some(hint)) = search {
            // A restricted model can disprove a goal, never prove one. solve_observed()
            // pops the restriction before the unrestricted query or next path.
            script.push_str(&format!(
                "(push 1)\n(assert {hint})\n(assert (not {goal}))\n(check-sat)\n"
            ));
            let probe = self.solve_observed(&script, parts, &mut observe)?;
            if probe.0.lines().next().map(str::trim) == Some("sat") {
                return Ok(probe);
            }
            script.clear();
        }
        if matches!(search, Search::Quick) {
            script.push_str("(set-option :timeout 150)\n");
        }
        script.push_str(&format!("(push 1)\n(assert (not {goal}))\n(check-sat)\n"));
        if matches!(search, Search::Quick) {
            script.push_str(&format!("(set-option :timeout {})\n", self.timeout_ms));
        }
        self.solve_observed(&script, parts, observe)
    }

    pub(super) fn end_paths(&mut self, depth: usize) -> Result<(), String> {
        let output = self.exchange(&format!("(pop {})\n", depth + 1))?;
        if !output.trim().is_empty() {
            return Err(format!("failed to close Z3 scope: {output}"));
        }
        Ok(())
    }

    pub(super) fn check_sat(
        &mut self,
        decls: &[String],
        assumptions: &str,
    ) -> Result<bool, String> {
        let output = self.exchange(&format!(
            "(push 1)\n{}\n(assert {assumptions})\n(check-sat)\n(pop 1)\n",
            decls.join("\n")
        ))?;
        match output.trim() {
            "sat" => Ok(true),
            "unsat" => Ok(false),
            other => Err(format!("inconclusive satisfiability check: {other}")),
        }
    }
}

impl Drop for Z3Session {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"(exit)\n");
        let _ = self.stdin.flush();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_check_preserves_large_domains_and_original_inputs() {
        if crate::z3_version().is_none() {
            return;
        }
        let decls = ["(declare-const n Int)".to_owned()];
        let mut path = crate::Obligation {
            assumptions: vec!["(= n 100)".into()],
            goal: "(forall ((all_index!1 Int)) (=> (and (<= 0 all_index!1) (< all_index!1 n)) (< all_index!1 99)))".into(),
            kind: crate::ObligationKind::Assertion,
            node: 0, span: Default::default(), expected: String::new(),
            fix: String::new(), returned_helper: None, conjuncts: vec![],
        };
        for tactic in [Tactic::Default, Tactic::Simplify] {
            let mut seen = vec![];
            path.assumptions = vec!["(= n 100)".into()];
            let failed = Z3Session::check_isolated(1000, tactic, &decls, &path, |s| {
                seen = s.values(&["n".into()])?;
                Ok(())
            })
            .unwrap();
            assert_eq!(failed.0.lines().next(), Some("sat"));
            assert_eq!(seen, vec![serde_json::json!(100)]);
            path.assumptions = vec!["(= n 99)".into()];
            let proved = Z3Session::check_isolated(1000, tactic, &decls, &path, |_| {
                panic!("unexpected counterexample")
            })
            .unwrap();
            assert_eq!(proved.0.trim(), "unsat");
        }
    }

    #[test]
    fn shared_paths_match_independent_queries() {
        if crate::z3_version().is_none() {
            return;
        }
        let mut incremental = Z3Session::spawn(5000).unwrap();
        let mut isolated = Z3Session::spawn(5000).unwrap();
        let decls = ["(declare-const x Int)".to_string()];
        let base = Arc::<str>::from("(>= x 0)");
        let paths = [
            vec![base.clone(), Arc::from("(= x 1)")],
            vec![base.clone(), Arc::from("(= x 2)")],
            vec![base],
            vec![],
        ];
        for _ in 0..2 {
            let mut previous: &[Arc<str>] = &[];
            for (i, path) in paths.iter().enumerate() {
                for goal in ["(= x 1)", "(>= x 0)", "(< x 0)"] {
                    let independent = isolated
                        .query(&decls, &format!("(and true {})", path.join(" ")), goal)
                        .unwrap();
                    let shared = incremental
                        .check_path(
                            (i == 0 && previous.is_empty()).then_some(&decls),
                            (previous, path),
                            goal,
                            &[],
                            Search::Full(Some("(= x 0)")),
                            |_| Ok(()),
                        )
                        .unwrap();
                    assert_eq!(independent.lines().next(), shared.0.lines().next());
                    previous = path;
                }
            }
            incremental.end_paths(previous.len()).unwrap();
        }
    }
}
