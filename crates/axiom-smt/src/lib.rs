//! Refinement and contract verification for Axiom.
//!
//! Verification conditions are generated from the typed AST, translated to
//! SMT-LIB2 and discharged by a `z3` subprocess (stdin/stdout, no FFI). When a
//! proof fails, the Z3 model is turned into a JSON counterexample that agents
//! can act on.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use axiom_ast::{
    BinOp, Block, Diagnostic, Expr, ExprKind, FieldInit, FnDecl, NodeId, Pattern, Program, Span,
    Stmt, StmtKind, UnOp,
};
use axiom_types::{type_from_expr, CheckedProgram, FnSig, ParamInfo, Type};

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct VerifyOptions {
    pub timeout_ms: u64,
    pub file: Option<String>,
    /// Reject `while` loops that lack a `decreases(...)` metric and require
    /// every metric to be proven non-negative and strictly decreasing.
    pub strict_termination: bool,
    /// Prove fixed-width integer arithmetic (`+`, `-`, `*`, `/`, `%`, unary `-`)
    /// cannot overflow or underflow statically in Z3 instead of relying solely
    /// on runtime checks.
    pub prove_overflow: bool,
    /// Require Z3 to be installed and runnable; missing solver becomes a fatal
    /// `AX-SMT-001` error (enabled by `--profile=verified-release`).
    pub require_solver: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 5_000,
            file: None,
            strict_termination: false,
            prove_overflow: false,
            require_solver: false,
        }
    }
}

#[derive(Debug, Default)]
pub struct VerifyResult {
    pub diagnostics: Vec<Diagnostic>,
    pub checks: usize,
    pub proved: usize,
    pub failed: usize,
    pub unknown: usize,
    pub solver: Option<String>,
}

impl VerifyResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| matches!(d.severity, axiom_ast::Severity::Error))
    }
}

/// Returns the Z3 version string when a `z3` binary is available on `PATH`.
pub fn z3_version() -> Option<String> {
    let output = Command::new("z3").arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// A single long-lived Z3 process. Each query is wrapped in `(push 1)` /
/// `(pop 1)` so declarations stay scoped to the query, and a trailing
/// `(echo ...)` marker delimits the response.
struct Z3Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Z3Session {
    fn spawn(timeout_ms: u64) -> Result<Self, String> {
        let timeout = format!("-t:{timeout_ms}");
        let mut child = Command::new("z3")
            .args(["-smt2", "-in", &timeout])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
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
            child,
            stdin,
            stdout,
        })
    }

    fn query(&mut self, decls: &[String], assumptions: &str, goal: &str) -> Result<String, String> {
        let mut script = String::from("(push 1)\n");
        for decl in decls {
            script.push_str(decl);
            script.push('\n');
        }
        script.push_str(&format!(
            "(assert (not (=> {assumptions} {goal})))\n(check-sat)\n(get-model)\n(echo \"AXIOM_QUERY_DONE\")\n(pop 1)\n"
        ));
        self.stdin
            .write_all(script.as_bytes())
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

    fn check_sat(&mut self, decls: &[String], assumptions: &str) -> Result<String, String> {
        let mut script = String::from("(push 1)\n");
        for decl in decls {
            script.push_str(decl);
            script.push('\n');
        }
        script.push_str(&format!(
            "(assert {assumptions})\n(check-sat)\n(echo \"AXIOM_QUERY_DONE\")\n(pop 1)\n"
        ));
        self.stdin
            .write_all(script.as_bytes())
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
}

impl Drop for Z3Session {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"(exit)\n");
        let _ = self.stdin.flush();
        let _ = self.child.wait();
    }
}

pub fn verify(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &BTreeMap<NodeId, Type>,
    options: &VerifyOptions,
) -> VerifyResult {
    let solver = z3_version();
    let mut result = VerifyResult {
        solver: solver.clone(),
        ..VerifyResult::default()
    };
    if solver.is_none() {
        let diag = if options.require_solver {
            result.failed += 1;
            Diagnostic::error(
                "AX-SMT-001",
                "solver_unavailable",
                "Z3 was not found on PATH; --profile=verified-release requires Z3 to discharge verification obligations.",
            )
        } else {
            Diagnostic::warning(
                "AX-SMT-001",
                "solver_unavailable",
                "Z3 was not found on PATH; refinement and contract proofs were skipped. Install Z3 to enable verification.",
            )
        };
        result.diagnostics.push(diag);
        return result;
    }

    let mut session = match Z3Session::spawn(options.timeout_ms) {
        Ok(session) => session,
        Err(error) => {
            result.failed += 1;
            result
                .diagnostics
                .push(Diagnostic::error("AX-SMT-003", "solver_error", error));
            return result;
        }
    };

    let recursive_fns = find_recursive_functions(program);

    for f in program.functions() {
        let Some(sig) = checked.fns.get(&f.name) else {
            continue;
        };
        if recursive_fns.contains(&f.name) {
            result.failed += 1;
            let mut diag = Diagnostic::error(
                "AX-PROOF-010",
                "recursive_termination_unproved",
                format!(
                    "function `{}` is recursive; recursive termination proofs are not yet supported in SMT verification",
                    f.name
                ),
            )
            .at(f.id, f.span)
            .with_fix_kind("rewrite_with_terminating_loop");
            diag.file = options.file.clone();
            result.diagnostics.push(diag);
        }
        let mut builder = Builder::new(checked, expr_types, options, &recursive_fns, f, sig);
        builder.run();
        let (diags, proved, failed, unknown) = builder.finish(&mut session);
        result.diagnostics.extend(diags);
        result.proved += proved;
        result.failed += failed;
        result.unknown += unknown;
        result.checks += proved + failed + unknown;
    }
    result
}

/// Verify that `new_program` is contract-compatible with `old_program`:
/// - No function in `old_program` was removed (`AX-COMPAT-001`).
/// - Value parameter count and normalized base types match (`AX-COMPAT-002`).
/// - Capabilities did not escalate (`AX-COMPAT-003`).
/// - Preconditions were not tightened: `old_pre => new_pre` (`AX-COMPAT-004`).
/// - Postconditions were not weakened: `(old_pre && new_post) => old_post` (`AX-COMPAT-005`).
pub fn check_compat(
    old_program: &Program,
    old_checked: &CheckedProgram,
    old_expr_types: &BTreeMap<NodeId, Type>,
    new_program: &Program,
    new_checked: &CheckedProgram,
    new_expr_types: &BTreeMap<NodeId, Type>,
    options: &VerifyOptions,
) -> VerifyResult {
    let solver = z3_version();
    let mut result = VerifyResult {
        solver: solver.clone(),
        ..VerifyResult::default()
    };
    if solver.is_none() {
        let diag = if options.require_solver {
            result.failed += 1;
            Diagnostic::error(
                "AX-SMT-001",
                "solver_unavailable",
                "Z3 was not found on PATH; contract compatibility proofs require Z3.",
            )
        } else {
            Diagnostic::warning(
                "AX-SMT-001",
                "solver_unavailable",
                "Z3 was not found on PATH; contract compatibility proofs were skipped.",
            )
        };
        result.diagnostics.push(diag);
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
            continue;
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
            continue;
        };

        // 1. Check signature base types.
        let old_params: Vec<(&str, &Type)> = old_sig.value_params().collect();
        let new_params: Vec<(&str, &Type)> = new_sig.value_params().collect();
        let params_compatible = old_params.len() == new_params.len()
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
                        "function `{}` changed its parameter or return types",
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
            base_bounds.extend(old_b.assumptions.drain(mark..));

            if let Some(pred) = old_b.refinement_predicate(old_ty) {
                let g = old_b.predicate_goal(&pred, &old_term);
                old_pre_terms.push(g);
            }
            if let Some(pred) = new_b.refinement_predicate(new_ty) {
                let g = new_b.predicate_goal(&pred, &new_term);
                new_pre_terms.push(g);
            }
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
        let ret_bounds: Vec<String> = old_b.assumptions.drain(rmark..).collect();

        old_b.env.insert("result".to_string(), old_ret.clone());
        new_b.env.insert("result".to_string(), new_ret.clone());

        let mut old_post_terms: Vec<String> = Vec::new();
        let mut new_post_terms: Vec<String> = Vec::new();
        if let Some(pred) = old_b.refinement_predicate(&old_sig.ret) {
            old_post_terms.push(old_b.predicate_goal(&pred, &old_ret));
        }
        if let Some(pred) = new_b.refinement_predicate(&new_sig.ret) {
            new_post_terms.push(new_b.predicate_goal(&pred, &new_ret));
        }
        for ens in &old_sig.ensures {
            old_post_terms.push(old_b.translate(ens).smt);
        }
        for ens in &new_sig.ensures {
            new_post_terms.push(new_b.translate(ens).smt);
        }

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

// ---------------------------------------------------------------------------
// Verification conditions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Term {
    smt: String,
    ty: Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObligationKind {
    Ensures,
    Precondition,
    DivisionByZero,
    Refinement,
    TerminationBound,
    TerminationDecrease,
    IndexBounds,
    ArithmeticOverflow,
    LoopInvariantEntry,
    LoopInvariantPreservation,
    StructInvariant,
}

impl ObligationKind {
    fn category(self) -> &'static str {
        match self {
            ObligationKind::Ensures => "postcondition_violation",
            ObligationKind::Precondition => "precondition_violation",
            ObligationKind::DivisionByZero => "division_by_zero",
            ObligationKind::Refinement => "refinement_violation",
            ObligationKind::TerminationBound | ObligationKind::TerminationDecrease => {
                "termination_violation"
            }
            ObligationKind::IndexBounds => "index_out_of_bounds",
            ObligationKind::ArithmeticOverflow => "arithmetic_overflow",
            ObligationKind::LoopInvariantEntry | ObligationKind::LoopInvariantPreservation => {
                "loop_invariant_violation"
            }
            ObligationKind::StructInvariant => "struct_invariant_violation",
        }
    }
}

#[derive(Clone, Debug)]
struct Obligation {
    assumptions: Vec<String>,
    goal: String,
    kind: ObligationKind,
    node: NodeId,
    span: Span,
    expected: String,
    fix: String,
}

enum Outcome {
    Proved,
    Failed(serde_json::Value),
    Unknown(String),
    Error(String),
}

#[derive(Clone)]
struct LoopContext {
    invariants: Vec<Expr>,
    decreases: Option<(Expr, String, NodeId, Span, String)>,
    has_break: bool,
}

struct Builder<'a> {
    checked: &'a CheckedProgram,
    expr_types: &'a BTreeMap<NodeId, Type>,
    options: &'a VerifyOptions,
    recursive_fns: &'a HashSet<String>,
    sig: FnSig,
    fn_span: Span,
    body: &'a Block,
    ret_ty: Type,
    decls: Vec<String>,
    declared_sorts: HashSet<String>,
    declared_funs: HashSet<String>,
    env: HashMap<String, Term>,
    assumptions: Vec<String>,
    entry_assumptions: Vec<String>,
    obligations: Vec<Obligation>,
    fresh: u64,
    assuming: HashSet<String>,
    pending: Vec<Diagnostic>,
    in_spec: bool,
    str_literals: BTreeMap<String, String>,
    loop_stack: Vec<LoopContext>,
    reported_float_specs: HashSet<NodeId>,
}

impl<'a> Builder<'a> {
    fn new(
        checked: &'a CheckedProgram,
        expr_types: &'a BTreeMap<NodeId, Type>,
        options: &'a VerifyOptions,
        recursive_fns: &'a HashSet<String>,
        f: &'a FnDecl,
        sig: &FnSig,
    ) -> Self {
        let mut b = Self {
            checked,
            expr_types,
            options,
            recursive_fns,
            sig: sig.clone(),
            fn_span: f.span,
            body: &f.body,
            ret_ty: sig.ret.clone(),
            decls: Vec::new(),
            declared_sorts: HashSet::new(),
            declared_funs: HashSet::new(),
            env: HashMap::new(),
            assumptions: Vec::new(),
            entry_assumptions: Vec::new(),
            obligations: Vec::new(),
            fresh: 0,
            assuming: HashSet::new(),
            pending: Vec::new(),
            in_spec: false,
            str_literals: BTreeMap::new(),
            loop_stack: Vec::new(),
            reported_float_specs: HashSet::new(),
        };
        b.predeclare_builtins();
        b
    }

    fn predeclare_builtins(&mut self) {
        self.declare_sort("Str");
        self.declare_sort("Bytes");
        self.declare_sort("List");
        self.declare_sort("Map");
        self.declare_sort("F64");
        self.declare_fun("utf8_len", &["Str"], "Int");
        self.declare_fun("bytes_len", &["Bytes"], "Int");
        self.declare_fun("list_len", &["List"], "Int");
        self.declare_fun("map_len", &["Map"], "Int");
        self.declare_fun("tag_of", &["Int"], "Int");
        self.declare_fun("str_concat", &["Str", "Str"], "Str");
        self.declare_fun("str_to_bytes_f", &["Str"], "Bytes");
        self.declare_fun("int_to_str_f", &["Int"], "Str");
    }

    // -- setup --------------------------------------------------------------

    fn run(&mut self) {
        self.in_spec = true;
        let params = self.sig.params.clone();
        for param in &params {
            if let ParamInfo::Value { name, ty } = param {
                let sort = self.sort_of(ty);
                let sym = self.fresh(&format!("p_{name}"));
                self.declare_const(&sym, &sort);
                let term = Term {
                    smt: sym,
                    ty: ty.clone(),
                };
                self.env.insert(name.clone(), term.clone());
                self.assume_bounds(&term);
                self.assume_refinement(&term);
            }
        }

        let requires = self.sig.requires.clone();
        for req in &requires {
            let term = self.translate(req);
            self.assume(&term.smt);
        }
        self.entry_assumptions = self.assumptions.clone();
        self.in_spec = false;

        let body = self.body;
        self.walk_block(body);

        if matches!(self.checked.resolve_named(&self.ret_ty), Type::Unit) {
            let unit = Term {
                smt: "0".to_string(),
                ty: Type::Unit,
            };
            let (node, span) = (self.sig.decl_id, Span::synthetic());
            self.check_return(&unit, node, span);
        }
    }

    // -- declarations -------------------------------------------------------

    fn fresh(&mut self, base: &str) -> String {
        self.fresh += 1;
        let mut clean = String::new();
        for ch in base.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                clean.push(ch);
            } else {
                clean.push('_');
            }
        }
        format!("{clean}!{}", self.fresh)
    }

    fn declare_sort(&mut self, name: &str) {
        if self.declared_sorts.insert(name.to_string()) {
            self.decls.push(format!("(declare-sort {name} 0)"));
        }
    }

    fn declare_const(&mut self, name: &str, sort: &str) {
        if self.declared_funs.insert(name.to_string()) {
            self.decls.push(format!("(declare-const {name} {sort})"));
        }
    }

    fn declare_fun(&mut self, name: &str, args: &[&str], ret: &str) {
        // Custom sorts must be declared before they are referenced.
        let sorts: Vec<&str> = args.iter().copied().chain(std::iter::once(ret)).collect();
        for sort in sorts {
            if matches!(sort, "Str" | "Bytes" | "List" | "Map" | "F64") {
                self.declare_sort(sort);
            }
        }
        if self.declared_funs.insert(name.to_string()) {
            self.decls
                .push(format!("(declare-fun {name} ({}) {ret})", args.join(" ")));
        }
    }

    fn sort_of(&mut self, ty: &Type) -> String {
        match self.checked.resolve_named(ty) {
            Type::U8
            | Type::U32
            | Type::U64
            | Type::I64
            | Type::Unit
            | Type::Never
            | Type::Error => "Int".to_string(),
            Type::F64 => {
                self.declare_sort("F64");
                "F64".to_string()
            }
            Type::Bool => "Bool".to_string(),
            Type::Str => {
                self.declare_sort("Str");
                "Str".to_string()
            }
            Type::Bytes => {
                self.declare_sort("Bytes");
                "Bytes".to_string()
            }
            Type::List(_) => {
                self.declare_sort("List");
                "List".to_string()
            }
            Type::Map(_, _) => {
                self.declare_sort("Map");
                "Map".to_string()
            }
            Type::Option(_) | Type::Result(_, _) => "Int".to_string(),
            Type::Named(name) => {
                if self.checked.enums.contains_key(&name) {
                    "Int".to_string()
                } else if self.checked.structs.contains_key(&name) {
                    let sort = format!("S_{name}");
                    self.declare_sort(&sort);
                    sort
                } else {
                    "Int".to_string()
                }
            }
            Type::Own { inner, .. } | Type::Borrow { inner, .. } => self.sort_of(&inner),
        }
    }

    // -- assumptions --------------------------------------------------------

    fn assume(&mut self, term: &str) {
        self.assumptions.push(term.to_string());
    }

    fn assume_bounds(&mut self, term: &Term) {
        let t = term.smt.clone();
        match self.checked.resolve_named(&term.ty) {
            Type::U8 => {
                self.assume(&format!("(>= {t} 0)"));
                self.assume(&format!("(<= {t} 255)"));
            }
            Type::U32 => {
                self.assume(&format!("(>= {t} 0)"));
                self.assume(&format!("(<= {t} 4294967295)"));
            }
            Type::U64 => {
                self.assume(&format!("(>= {t} 0)"));
                self.assume(&format!("(<= {t} 18446744073709551615)"));
            }
            Type::I64 => {
                self.assume(&format!("(>= {t} (- 9223372036854775808))"));
                self.assume(&format!("(<= {t} 9223372036854775807)"));
            }
            Type::Str => {
                self.declare_fun("utf8_len", &["Str"], "Int");
                self.assume(&format!("(>= (utf8_len {t}) 0)"));
            }
            Type::Bytes => {
                self.declare_fun("bytes_len", &["Bytes"], "Int");
                self.assume(&format!("(>= (bytes_len {t}) 0)"));
            }
            Type::List(_) => {
                self.declare_fun("list_len", &["List"], "Int");
                self.assume(&format!("(>= (list_len {t}) 0)"));
            }
            Type::Map(_, _) => {
                self.declare_fun("map_len", &["Map"], "Int");
                self.assume(&format!("(>= (map_len {t}) 0)"));
            }
            Type::Option(_) | Type::Result(_, _) => {
                self.declare_fun("tag_of", &["Int"], "Int");
                self.assume(&format!("(or (= (tag_of {t}) 0) (= (tag_of {t}) 1))"));
            }
            Type::Named(name) => {
                if let Some(info) = self.checked.enums.get(&name) {
                    let count = info.variants.len();
                    self.assume(&format!("(and (>= {t} 0) (< {t} {count}))"));
                }
            }
            _ => {}
        }
    }

    fn refinement_predicate(&self, ty: &Type) -> Option<Expr> {
        match ty {
            Type::Named(name) => self
                .checked
                .aliases
                .get(name)
                .and_then(|alias| alias.predicate.clone()),
            _ => None,
        }
    }

    fn assume_refinement(&mut self, term: &Term) {
        let Type::Named(name) = &term.ty else {
            return;
        };
        if !self.assuming.insert(name.clone()) {
            return;
        }
        if let Some(predicate) = self.refinement_predicate(&term.ty) {
            let goal = self.predicate_goal(&predicate, term);
            self.assume(&goal);
        }
        if let Some(info) = self.checked.structs.get(name).cloned() {
            for inv in &info.invariants {
                let goal = self.predicate_goal(inv, term);
                self.assume(&goal);
            }
        }
        self.assuming.remove(name);
    }

    fn predicate_goal(&mut self, predicate: &Expr, term: &Term) -> String {
        let prev_spec = self.in_spec;
        self.in_spec = true;
        let saved = self.env.insert("self".to_string(), term.clone());
        let goal = self.translate(predicate);
        match saved {
            Some(old) => {
                self.env.insert("self".to_string(), old);
            }
            None => {
                self.env.remove("self");
            }
        }
        self.in_spec = prev_spec;
        goal.smt
    }

    fn obligation(
        &mut self,
        goal: String,
        kind: ObligationKind,
        node: NodeId,
        span: Span,
        expected: String,
        fix: &str,
    ) {
        self.obligations.push(Obligation {
            assumptions: self.assumptions.clone(),
            goal,
            kind,
            node,
            span,
            expected,
            fix: fix.to_string(),
        });
    }

    // -- control flow -------------------------------------------------------

    /// Walks a block. Returns true when it definitely returns.
    fn walk_block(&mut self, block: &Block) -> bool {
        let before: HashSet<String> = self.env.keys().cloned().collect();
        let mut returns = false;
        for stmt in &block.stmts {
            let stmt_returns = self.walk_stmt(stmt);
            returns = returns || stmt_returns;
        }
        // Let-bindings are scoped to the block; assignments to outer
        // variables stay visible.
        self.env.retain(|name, _| before.contains(name));
        returns
    }

    fn walk_stmt(&mut self, stmt: &Stmt) -> bool {
        match &stmt.kind {
            StmtKind::Let { name, ty, init } => {
                let term = self.translate(init);
                let declared = type_from_expr(self.checked, ty);
                if let Some(predicate) = self.refinement_predicate(&declared) {
                    let goal = self.predicate_goal(&predicate, &term);
                    self.obligation(
                        goal,
                        ObligationKind::Refinement,
                        init.id,
                        init.span,
                        predicate.to_source(),
                        "add_guard_or_narrow_input_type",
                    );
                }
                let bound = Term {
                    smt: term.smt,
                    ty: declared,
                };
                self.env.insert(name.clone(), bound.clone());
                self.assume_refinement(&bound);
                false
            }
            StmtKind::Assign { name, value } => {
                let term = self.translate(value);
                if let Some(old) = self.env.get(name).cloned() {
                    // The new value must still satisfy the declared type's
                    // refinement - otherwise assuming it below would be
                    // unsound (a false assumption proves everything).
                    if let Some(predicate) = self.refinement_predicate(&old.ty) {
                        let goal = self.predicate_goal(&predicate, &term);
                        self.obligation(
                            goal,
                            ObligationKind::Refinement,
                            value.id,
                            value.span,
                            predicate.to_source(),
                            "add_guard_or_narrow_input_type",
                        );
                    }
                    let bound = Term {
                        smt: term.smt,
                        ty: old.ty,
                    };
                    self.env.insert(name.clone(), bound.clone());
                    self.assume_refinement(&bound);
                }
                false
            }
            StmtKind::ExprStmt { expr } => {
                self.translate(expr);
                false
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let cond_term = self.translate(cond).smt;
                let env_before = self.env.clone();
                let mark = self.assumptions.len();

                self.assume(&cond_term);
                let then_returns = self.walk_block(then_block);
                let env_then = self.env.clone();

                self.assumptions.truncate(mark);
                self.env = env_before.clone();
                self.assume(&neg(&cond_term));
                let else_returns = match else_block {
                    Some(block) => self.walk_block(block),
                    None => false,
                };
                let env_else = self.env.clone();

                self.assumptions.truncate(mark);
                self.env = self.join_if_envs(
                    &cond_term,
                    then_returns,
                    else_returns,
                    &env_before,
                    &env_then,
                    &env_else,
                );

                // If exactly one branch can fall through, we know which one we
                // are in afterwards.
                if then_returns && !else_returns {
                    self.assume(&neg(&cond_term));
                } else if !then_returns && else_returns {
                    self.assume(&cond_term);
                }

                then_returns && else_returns
            }
            StmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                // 1. Base case: prove each loop invariant holds on loop entry.
                let prev_spec = self.in_spec;
                self.in_spec = true;
                for inv in invariants {
                    let goal = self.translate(inv);
                    self.obligation(
                        goal.smt,
                        ObligationKind::LoopInvariantEntry,
                        inv.id,
                        inv.span,
                        inv.to_source(),
                        "initialize_loop_variables_to_satisfy_invariant",
                    );
                }
                self.in_spec = prev_spec;

                let env_before = self.env.clone();
                let mark = self.assumptions.len();
                // 2. Inductive step: havoc everything the body may assign,
                // assume all loop invariants and the loop condition, then check
                // body + termination + invariant preservation.
                let assigned: HashSet<String> = {
                    let mut set = HashSet::new();
                    collect_assigned(body, &mut set);
                    set
                };
                self.havoc_names(&assigned);

                self.in_spec = true;
                for inv in invariants {
                    let term = self.translate(inv);
                    self.assume(&term.smt);
                }
                self.in_spec = prev_spec;

                let cond_term = self.translate(cond).smt;
                self.assume(&cond_term);

                self.in_spec = true;
                let metric = decreases.as_ref().map(|metric| {
                    (
                        self.translate(metric).smt,
                        metric.id,
                        metric.span,
                        metric.to_source(),
                    )
                });
                self.in_spec = prev_spec;
                match &metric {
                    Some((before, node, span, source)) => self.obligation(
                        format!("(>= {before} 0)"),
                        ObligationKind::TerminationBound,
                        *node,
                        *span,
                        source.clone(),
                        "add_guard_or_narrow_input_type",
                    ),
                    None if self.options.strict_termination => {
                        let mut diagnostic = Diagnostic::error(
                            "AX-TERM-001",
                            "termination_error",
                            "`while` loop has no `decreases(...)` metric (required by --strict-termination)",
                        )
                        .at(stmt.id, stmt.span);
                        diagnostic.file = self.options.file.clone();
                        self.pending.push(diagnostic);
                    }
                    None => {}
                }

                let loop_decreases = match (&metric, decreases) {
                    (Some((before, node, span, source)), Some(metric_expr)) => Some((
                        metric_expr.clone(),
                        before.clone(),
                        *node,
                        *span,
                        source.clone(),
                    )),
                    _ => None,
                };
                self.loop_stack.push(LoopContext {
                    invariants: invariants.clone(),
                    decreases: loop_decreases,
                    has_break: false,
                });
                let body_diverges = self.walk_block(body);
                let loop_ctx = self.loop_stack.pop().unwrap_or(LoopContext {
                    invariants: Vec::new(),
                    decreases: None,
                    has_break: false,
                });

                // Prove each loop invariant is preserved and termination metric
                // decreases on the sequential fallthrough path. (`continue` and
                // `break` paths check their own obligations at the jump site.)
                if !body_diverges {
                    self.in_spec = true;
                    for inv in invariants {
                        let goal = self.translate(inv);
                        self.obligation(
                            goal.smt,
                            ObligationKind::LoopInvariantPreservation,
                            inv.id,
                            inv.span,
                            inv.to_source(),
                            "preserve_loop_invariant_in_body",
                        );
                    }
                    self.in_spec = prev_spec;

                    if let Some((before, node, span, source)) = &metric {
                        if let Some(metric_expr) = decreases {
                            self.in_spec = true;
                            let after = self.translate(metric_expr).smt;
                            self.in_spec = prev_spec;
                            self.obligation(
                                format!("(< {after} {before})"),
                                ObligationKind::TerminationDecrease,
                                *node,
                                *span,
                                source.clone(),
                                "adjust_decreases_metric",
                            );
                        }
                    }
                }

                // 3. Post-loop: havoc ALL variables assigned anywhere in the loop
                // body (including inside `break` branches), assume loop invariants
                // (verified on entry, end-of-body, `continue`, and `break`), and
                // assume `¬cond` ONLY when no `break` can exit the loop early.
                self.assumptions.truncate(mark);
                self.env = env_before;
                self.havoc_names(&assigned);
                self.in_spec = true;
                for inv in invariants {
                    let term = self.translate(inv);
                    self.assume(&term.smt);
                }
                self.in_spec = prev_spec;
                if !loop_ctx.has_break {
                    let cond_after = self.translate(cond).smt;
                    self.assume(&neg(&cond_after));
                }
                false
            }
            StmtKind::For { item, iter, body } => {
                let iter_term = self.translate(iter);
                let elem_ty = match self.checked.resolve_named(&iter_term.ty) {
                    Type::List(inner) => *inner,
                    Type::Bytes => Type::U8,
                    _ => Type::Error,
                };
                let env_before = self.env.clone();
                let mark = self.assumptions.len();
                let assigned: HashSet<String> = {
                    let mut set = HashSet::new();
                    collect_assigned(body, &mut set);
                    set
                };
                self.havoc_names(&assigned);
                let sort = self.sort_of(&elem_ty);
                let sym = self.fresh(&format!("item_{item}"));
                self.declare_const(&sym, &sort);
                let item_term = Term {
                    smt: sym,
                    ty: elem_ty,
                };
                self.assume_bounds(&item_term);
                self.env.insert(item.clone(), item_term);
                self.loop_stack.push(LoopContext {
                    invariants: Vec::new(),
                    decreases: None,
                    has_break: false,
                });
                self.walk_block(body);
                self.loop_stack.pop();
                self.assumptions.truncate(mark);
                self.env = env_before;
                self.havoc_names(&assigned);
                false
            }
            StmtKind::Match { subject, arms } => {
                let subject_term = self.translate(subject);
                let mut all_return = !arms.is_empty();
                let mut assigned: HashSet<String> = HashSet::new();
                let mut fallthrough_arms: Vec<(Option<String>, HashMap<String, Term>)> = Vec::new();
                let env_before = self.env.clone();
                for arm in arms {
                    let env_mark = self.env.clone();
                    let amark = self.assumptions.len();
                    let cond = self.pattern_cond(&arm.pattern, &subject_term);
                    self.bind_pattern(&arm.pattern, &subject_term);
                    let returns = self.walk_block(&arm.body);
                    all_return = all_return && returns;
                    collect_assigned(&arm.body, &mut assigned);
                    if !returns {
                        fallthrough_arms.push((cond, self.env.clone()));
                    }
                    self.assumptions.truncate(amark);
                    self.env = env_mark;
                }
                if all_return {
                    return true;
                }
                if fallthrough_arms.len() == 1 {
                    let (cond, arm_env) = fallthrough_arms.pop().unwrap();
                    if let Some(c) = cond {
                        self.assume(&c);
                    }
                    for name in &assigned {
                        if env_before.contains_key(name) {
                            if let Some(t) = arm_env.get(name) {
                                self.env.insert(name.clone(), t.clone());
                            }
                        }
                    }
                } else {
                    let all_have_conds = fallthrough_arms.iter().all(|(c, _)| c.is_some());
                    if all_have_conds && !fallthrough_arms.is_empty() {
                        for name in &assigned {
                            let Some(old) = env_before.get(name) else {
                                continue;
                            };
                            let mut iter = fallthrough_arms.iter().rev();
                            let (_, last_env) = iter.next().unwrap();
                            let mut acc = last_env
                                .get(name)
                                .map(|t| t.smt.clone())
                                .unwrap_or_else(|| old.smt.clone());
                            for (cond, arm_env) in iter {
                                let val = arm_env
                                    .get(name)
                                    .map(|t| t.smt.clone())
                                    .unwrap_or_else(|| old.smt.clone());
                                if val != acc {
                                    acc = format!("(ite {} {val} {acc})", cond.as_ref().unwrap());
                                }
                            }
                            self.env.insert(
                                name.clone(),
                                Term {
                                    smt: acc,
                                    ty: old.ty.clone(),
                                },
                            );
                        }
                    } else {
                        self.havoc_names(&assigned);
                    }
                }
                false
            }
            StmtKind::Region { body, .. } => self.walk_block(body),
            StmtKind::Return { value } => {
                let term = self.translate(value);
                self.check_return(&term, value.id, value.span);
                true
            }
            StmtKind::Break => {
                if let Some(ctx) = self.loop_stack.last_mut() {
                    ctx.has_break = true;
                    let invariants = ctx.invariants.clone();
                    let prev_spec = self.in_spec;
                    self.in_spec = true;
                    for inv in &invariants {
                        let goal = self.translate(inv);
                        self.obligation(
                            goal.smt,
                            ObligationKind::LoopInvariantPreservation,
                            inv.id,
                            inv.span,
                            inv.to_source(),
                            "preserve_loop_invariant_before_break",
                        );
                    }
                    self.in_spec = prev_spec;
                }
                true
            }
            StmtKind::Continue => {
                if let Some(ctx) = self.loop_stack.last().cloned() {
                    let prev_spec = self.in_spec;
                    self.in_spec = true;
                    for inv in &ctx.invariants {
                        let goal = self.translate(inv);
                        self.obligation(
                            goal.smt,
                            ObligationKind::LoopInvariantPreservation,
                            inv.id,
                            inv.span,
                            inv.to_source(),
                            "preserve_loop_invariant_before_continue",
                        );
                    }
                    self.in_spec = prev_spec;
                    if let Some((metric_expr, before, node, span, source)) = ctx.decreases {
                        self.in_spec = true;
                        let after = self.translate(&metric_expr).smt;
                        self.in_spec = prev_spec;
                        self.obligation(
                            format!("(< {after} {before})"),
                            ObligationKind::TerminationDecrease,
                            node,
                            span,
                            source,
                            "adjust_decreases_metric",
                        );
                    }
                }
                true
            }
        }
    }

    fn check_return(&mut self, term: &Term, node: NodeId, span: Span) {
        let prev_spec = self.in_spec;
        self.in_spec = true;
        let ensures = self.sig.ensures.clone();
        let saved = self.env.insert("result".to_string(), term.clone());
        for ens in &ensures {
            let goal = self.translate(ens);
            self.obligation(
                goal.smt,
                ObligationKind::Ensures,
                ens.id,
                ens.span,
                ens.to_source(),
                "strengthen_requires_or_add_guard",
            );
        }
        match saved {
            Some(old) => {
                self.env.insert("result".to_string(), old);
            }
            None => {
                self.env.remove("result");
            }
        }
        self.in_spec = prev_spec;
        let ret_ty = self.ret_ty.clone();
        if let Some(predicate) = self.refinement_predicate(&ret_ty) {
            let goal = self.predicate_goal(&predicate, term);
            self.obligation(
                goal,
                ObligationKind::Refinement,
                node,
                span,
                predicate.to_source(),
                "add_guard_or_narrow_input_type",
            );
        }
    }

    fn pattern_cond(&mut self, pattern: &Pattern, subject: &Term) -> Option<String> {
        match pattern {
            Pattern::Wildcard | Pattern::Binding { .. } => Some("true".to_string()),
            Pattern::BoolLit { value } => Some(format!("(= {} {value})", subject.smt)),
            Pattern::IntLit { value } => Some(format!("(= {} {})", subject.smt, int_lit(*value))),
            Pattern::StrLit { value } => {
                let sym = self.string_literal(value);
                Some(format!("(= {} {sym})", subject.smt))
            }
            Pattern::Variant { variant, .. } => {
                let resolved_subj = self.checked.resolve_named(&subject.ty);
                let is_opt_or_res = matches!(resolved_subj, Type::Option(_) | Type::Result(_, _));
                self.variant_tag(&subject.ty, variant).map(|tag| {
                    if is_opt_or_res {
                        self.declare_fun("tag_of", &["Int"], "Int");
                        format!("(= (tag_of {}) {tag})", subject.smt)
                    } else {
                        format!("(= {} {tag})", subject.smt)
                    }
                })
            }
        }
    }

    fn bind_pattern(&mut self, pattern: &Pattern, subject: &Term) {
        match pattern {
            Pattern::Wildcard => {}
            Pattern::Binding { name } => {
                self.env.insert(name.clone(), subject.clone());
                self.assume_refinement(subject);
            }
            Pattern::BoolLit { value } => {
                self.assume(&format!("(= {} {value})", subject.smt));
            }
            Pattern::IntLit { value } => {
                self.assume(&format!("(= {} {})", subject.smt, int_lit(*value)));
            }
            Pattern::StrLit { value } => {
                let sym = self.string_literal(value);
                self.assume(&format!("(= {} {sym})", subject.smt));
            }
            Pattern::Variant {
                variant, payload, ..
            } => {
                let subject_ty = subject.ty.clone();
                let resolved_subj = self.checked.resolve_named(&subject_ty);
                let is_opt_or_res = matches!(resolved_subj, Type::Option(_) | Type::Result(_, _));
                if let Some(tag) = self.variant_tag(&subject_ty, variant) {
                    if is_opt_or_res {
                        self.declare_fun("tag_of", &["Int"], "Int");
                        self.assume(&format!("(= (tag_of {}) {tag})", subject.smt));
                    } else {
                        self.assume(&format!("(= {} {tag})", subject.smt));
                    }
                }
                if let Some(inner) = payload {
                    if let Pattern::Binding { name } = &**inner {
                        let payload_ty = self
                            .ctor_payload_ty(&subject_ty, variant)
                            .unwrap_or(Type::Error);
                        let sort = self.sort_of(&payload_ty);
                        let sym = self.fresh(&format!("m_{name}"));
                        self.declare_const(&sym, &sort);
                        if is_opt_or_res && matches!(variant.as_str(), "Ok" | "Some") {
                            let proj = format!(
                                "{}_{}",
                                if variant == "Ok" {
                                    "ok_val"
                                } else {
                                    "some_val"
                                },
                                sanitize(&sort)
                            );
                            self.declare_fun(&proj, &["Int"], &sort);
                            self.assume(&format!("(= {sym} ({proj} {}))", subject.smt));
                        }
                        let term = Term {
                            smt: sym,
                            ty: payload_ty,
                        };
                        self.assume_bounds(&term);
                        self.env.insert(name.clone(), term.clone());
                        self.assume_refinement(&term);
                    }
                }
            }
        }
    }

    fn variant_tag(&self, subject_ty: &Type, variant: &str) -> Option<i64> {
        match self.checked.resolve_named(subject_ty) {
            Type::Option(_) => Some(if variant == "Some" { 1 } else { 0 }),
            Type::Result(_, _) => Some(if variant == "Ok" { 1 } else { 0 }),
            Type::Named(name) => self
                .checked
                .enums
                .get(&name)
                .and_then(|info| info.variants.iter().position(|(v, _)| v == variant))
                .map(|index| index as i64),
            _ => None,
        }
    }

    fn ctor_payload_ty(&self, subject_ty: &Type, variant: &str) -> Option<Type> {
        match self.checked.resolve_named(subject_ty) {
            Type::Option(inner) if variant == "Some" => Some(*inner),
            Type::Result(ok, _) if variant == "Ok" => Some(*ok),
            Type::Result(_, err) if variant == "Err" => Some(*err),
            Type::Named(name) => self
                .checked
                .enums
                .get(&name)
                .and_then(|info| info.variant(variant).cloned().flatten()),
            _ => None,
        }
    }

    fn join_if_envs(
        &mut self,
        cond: &str,
        then_returns: bool,
        else_returns: bool,
        before: &HashMap<String, Term>,
        then_env: &HashMap<String, Term>,
        else_env: &HashMap<String, Term>,
    ) -> HashMap<String, Term> {
        let mut out = HashMap::new();
        for (name, old) in before {
            let term = if then_returns && !else_returns {
                else_env.get(name).cloned().unwrap_or_else(|| old.clone())
            } else if !then_returns && else_returns {
                then_env.get(name).cloned().unwrap_or_else(|| old.clone())
            } else {
                match (then_env.get(name), else_env.get(name)) {
                    (Some(x), Some(y)) if x.smt == y.smt => x.clone(),
                    (Some(x), Some(y)) => Term {
                        smt: format!("(ite {cond} {} {})", x.smt, y.smt),
                        ty: old.ty.clone(),
                    },
                    _ => {
                        let sort = self.sort_of(&old.ty);
                        let sym = self.fresh(&format!("join_{name}"));
                        self.declare_const(&sym, &sort);
                        let term = Term {
                            smt: sym,
                            ty: old.ty.clone(),
                        };
                        self.assume_bounds(&term);
                        term
                    }
                }
            };
            out.insert(name.clone(), term);
        }
        out
    }

    fn havoc_names(&mut self, names: &HashSet<String>) {
        for name in names {
            if let Some(old) = self.env.get(name).cloned() {
                let sort = self.sort_of(&old.ty);
                let sym = self.fresh(&format!("havoc_{name}"));
                self.declare_const(&sym, &sort);
                let term = Term {
                    smt: sym,
                    ty: old.ty,
                };
                self.assume_bounds(&term);
                self.env.insert(name.clone(), term);
            }
        }
    }

    // -- expression translation ---------------------------------------------

    fn translate(&mut self, expr: &Expr) -> Term {
        let ty = self
            .expr_types
            .get(&expr.id)
            .cloned()
            .unwrap_or(Type::Error);
        if self.in_spec
            && matches!(self.checked.resolve_named(&ty), Type::F64)
            && self.reported_float_specs.insert(expr.id)
        {
            let mut diag = Diagnostic::error(
                "AX-SMT-004",
                "float_in_spec_unsupported",
                "floating-point (`F64`) expressions cannot appear in contracts, refinements, or loop invariants (IEEE-754 arithmetic is not modeled as exact real arithmetic)",
            )
            .at(expr.id, expr.span)
            .with_fix_kind("use_fixed_point_integer_in_spec");
            diag.file = self.options.file.clone();
            self.pending.push(diag);
        }
        match &expr.kind {
            ExprKind::IntLit { value } => Term {
                smt: int_lit(*value),
                ty,
            },
            ExprKind::FloatLit { .. } => self.opaque(&Type::F64, "f64_lit"),
            ExprKind::BoolLit { value } => Term {
                smt: value.to_string(),
                ty,
            },
            ExprKind::StrLit { value } => {
                let sym = self.string_literal(value);
                Term {
                    smt: sym,
                    ty: Type::Str,
                }
            }
            ExprKind::BytesLit { value } => {
                let sym = self.bytes_literal(value);
                Term {
                    smt: sym,
                    ty: Type::Bytes,
                }
            }
            ExprKind::Unit => Term {
                smt: "0".to_string(),
                ty: Type::Unit,
            },
            ExprKind::Ident { name } => match self.env.get(name).cloned() {
                Some(term) => term,
                None => self.opaque(&ty, name),
            },
            ExprKind::Field { base, field } => {
                let base_term = self.translate(base);
                let base_ty = self.checked.resolve_named(&base_term.ty);
                let field_ty = match &base_ty {
                    Type::Named(name) => self.checked.structs.get(name).and_then(|info| {
                        info.fields
                            .iter()
                            .find(|(f, _)| f == field)
                            .map(|(_, t)| t.clone())
                    }),
                    _ => None,
                };
                match (field_ty, base_ty) {
                    (Some(field_ty), Type::Named(name)) => {
                        let fname = format!("field_{}_{}", sanitize(&name), sanitize(field));
                        let fsort = self.sort_of(&field_ty);
                        let bsort = self.sort_of(&Type::Named(name));
                        self.declare_fun(&fname, &[&bsort], &fsort);
                        let term = Term {
                            smt: format!("({fname} {})", base_term.smt),
                            ty: field_ty,
                        };
                        // A struct field satisfies both its base type bounds
                        // (e.g. U64 >= 0) and any refinement predicate. Emit
                        // unconditional bounds into `decls` so short-circuit
                        // `and`/`or` scoping cannot discard them.
                        if let Some(bounds) =
                            int_bounds_smt(&self.checked.resolve_named(&term.ty), &term.smt)
                        {
                            self.decls.push(format!("(assert {bounds})"));
                        }
                        self.assume_bounds(&term);
                        self.assume_refinement(&term);
                        term
                    }
                    _ => self.opaque(&ty, "field"),
                }
            }
            ExprKind::Call { callee, args } => self.translate_call(callee, args, ty),
            ExprKind::StructLit { name, fields } => self.translate_struct_lit(name, fields, &ty),
            ExprKind::EnumCtor {
                variant, payload, ..
            } => self.translate_ctor(variant, payload.as_deref(), &ty),
            ExprKind::Binary { op, left, right } => self.translate_binary(*op, left, right, &ty),
            ExprKind::Unary { op, expr: inner } => {
                let term = self.translate(inner);
                if matches!(self.checked.resolve_named(&ty), Type::F64) {
                    return self.opaque(&Type::F64, "f64_neg");
                }
                if matches!(op, UnOp::Neg)
                    && self.options.prove_overflow
                    && !self.in_spec
                    && matches!(self.checked.resolve_named(&ty), Type::I64)
                {
                    self.obligation(
                        format!("(not (= {} (- 9223372036854775808)))", term.smt),
                        ObligationKind::ArithmeticOverflow,
                        expr.id,
                        expr.span,
                        format!("-{} within I64 bounds", inner.to_source()),
                        "add_overflow_guard_or_narrow_input_type",
                    );
                }
                let smt = match op {
                    UnOp::Neg => format!("(- {})", term.smt),
                    UnOp::Not => format!("(not {})", term.smt),
                };
                Term { smt, ty }
            }
            ExprKind::Index { base, index } => {
                let base_term = self.translate(base);
                let index_term = self.translate(index);
                let length = match self.checked.resolve_named(&base_term.ty) {
                    Type::List(_) => {
                        self.declare_fun("list_len", &["List"], "Int");
                        format!("(list_len {})", base_term.smt)
                    }
                    Type::Bytes => {
                        self.declare_fun("bytes_len", &["Bytes"], "Int");
                        format!("(bytes_len {})", base_term.smt)
                    }
                    Type::Str => {
                        self.declare_fun("utf8_len", &["Str"], "Int");
                        format!("(utf8_len {})", base_term.smt)
                    }
                    _ => "0".to_string(),
                };
                self.obligation(
                    format!("(< {} {length})", index_term.smt),
                    ObligationKind::IndexBounds,
                    index.id,
                    index.span,
                    format!("{} < len({})", index.to_source(), base.to_source()),
                    "add_bounds_guard",
                );
                self.opaque(&ty, "index")
            }
            ExprKind::Try { expr: inner } => {
                let inner_term = self.translate(inner);
                self.declare_fun("tag_of", &["Int"], "Int");
                // Early-return path: inner is Err/None (tag 0).
                let mark = self.assumptions.len();
                self.assume(&format!("(= (tag_of {}) 0)", inner_term.smt));
                let err_ret = self.opaque(&self.ret_ty.clone(), "try_err");
                self.assume_bounds(&err_ret);
                self.assume(&format!("(= (tag_of {}) 0)", err_ret.smt));
                self.check_return(&err_ret, expr.id, expr.span);
                self.assumptions.truncate(mark);
                // Success path: inner is Ok/Some (tag 1), yielding unwrapped value.
                self.assume(&format!("(= (tag_of {}) 1)", inner_term.smt));
                let sort = self.sort_of(&ty);
                let proj = match self.checked.resolve_named(&inner_term.ty) {
                    Type::Option(_) => format!("some_val_{}", sanitize(&sort)),
                    _ => format!("ok_val_{}", sanitize(&sort)),
                };
                self.declare_fun(&proj, &["Int"], &sort);
                let ok_term = Term {
                    smt: format!("({proj} {})", inner_term.smt),
                    ty,
                };
                self.assume_bounds(&ok_term);
                self.assume_refinement(&ok_term);
                ok_term
            }
            ExprKind::Paren { inner } => self.translate(inner),
        }
    }

    fn opaque(&mut self, ty: &Type, base: &str) -> Term {
        let sort = self.sort_of(ty);
        let sym = self.fresh(base);
        self.declare_const(&sym, &sort);
        Term {
            smt: sym,
            ty: ty.clone(),
        }
    }

    fn string_literal(&mut self, value: &str) -> String {
        if let Some(existing) = self.str_literals.get(value) {
            return existing.clone();
        }
        self.declare_sort("Str");
        self.declare_fun("utf8_len", &["Str"], "Int");
        let sym = self.fresh("s");
        self.declare_const(&sym, "Str");
        // Byte length, matching `axiom_rt::utf8_len` (and `str_to_bytes`),
        // plus pairwise distinctness against all other interned string literals.
        let len = value.len();
        self.decls
            .push(format!("(assert (= (utf8_len {sym}) {len}))"));
        for other_sym in self.str_literals.values() {
            self.decls
                .push(format!("(assert (not (= {sym} {other_sym})))"));
        }
        self.str_literals.insert(value.to_string(), sym.clone());
        sym
    }

    fn bytes_literal(&mut self, value: &[u8]) -> String {
        self.declare_sort("Bytes");
        self.declare_fun("bytes_len", &["Bytes"], "Int");
        let sym = self.fresh("b");
        self.declare_const(&sym, "Bytes");
        self.assume(&format!("(= (bytes_len {sym}) {})", value.len()));
        sym
    }

    fn translate_binary(&mut self, op: BinOp, left: &Expr, right: &Expr, ty: &Type) -> Term {
        if matches!(op, BinOp::And | BinOp::Or) {
            let l = self.translate(left).smt;
            let guard = match op {
                BinOp::And => l.clone(),
                BinOp::Or => format!("(not {l})"),
                _ => unreachable!(),
            };
            let mark = self.assumptions.len();
            self.assume(&guard);
            let r = self.translate(right).smt;
            // Keep any assumptions produced while translating `right` (such as
            // pure callee postconditions), but strictly guard them by `guard` so
            // they never leak into paths where `right` is not evaluated.
            let rhs_assumptions = self.assumptions.split_off(mark + 1);
            self.assumptions.truncate(mark);
            for a in rhs_assumptions {
                self.assume(&format!("(=> {guard} {a})"));
            }
            let smt = match op {
                BinOp::And => format!("(and {l} {r})"),
                BinOp::Or => format!("(or {l} {r})"),
                _ => unreachable!(),
            };
            return Term {
                smt,
                ty: ty.clone(),
            };
        }
        let l_term = self.translate(left);
        let r_term = self.translate(right);
        if matches!(self.checked.resolve_named(&l_term.ty), Type::F64)
            || matches!(self.checked.resolve_named(&r_term.ty), Type::F64)
            || matches!(self.checked.resolve_named(ty), Type::F64)
        {
            // F64 is uninterpreted in SMT so IEEE-754 rounding differences can
            // never be unsoundly proved equal to exact real arithmetic.
            return self.opaque(ty, "f64_op");
        }
        let l = l_term.smt;
        let r = r_term.smt;
        let smt = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let op_smt = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    _ => "*",
                };
                let expr_smt = format!("({op_smt} {l} {r})");
                if self.options.prove_overflow && !self.in_spec {
                    if let Some(bounds) = int_bounds_smt(&self.checked.resolve_named(ty), &expr_smt)
                    {
                        self.obligation(
                            bounds,
                            ObligationKind::ArithmeticOverflow,
                            left.id,
                            left.span.merge(right.span),
                            format!(
                                "{} {} {} within {} bounds",
                                left.to_source(),
                                op,
                                right.to_source(),
                                ty
                            ),
                            "add_overflow_guard_or_narrow_input_type",
                        );
                    }
                }
                expr_smt
            }
            BinOp::Div => {
                self.obligation(
                    format!("(not (= {r} 0))"),
                    ObligationKind::DivisionByZero,
                    right.id,
                    right.span,
                    format!("{} != 0", right.to_source()),
                    "add_nonzero_guard",
                );
                if self.options.prove_overflow
                    && !self.in_spec
                    && matches!(self.checked.resolve_named(ty), Type::I64)
                {
                    self.obligation(
                        format!("(not (and (= {l} (- 9223372036854775808)) (= {r} (- 1))))"),
                        ObligationKind::ArithmeticOverflow,
                        left.id,
                        left.span.merge(right.span),
                        format!(
                            "{} / {} within I64 bounds",
                            left.to_source(),
                            right.to_source()
                        ),
                        "add_overflow_guard_or_narrow_input_type",
                    );
                }
                // Euclidean division theorem: a = b*q + r with 0 <= r < |b|,
                // hence q*b <= a whenever b != 0.
                self.assume(&format!(
                    "(=> (not (= {r} 0)) (<= (* (div {l} {r}) {r}) {l}))"
                ));
                format!("(div {l} {r})")
            }
            BinOp::Mod => {
                self.obligation(
                    format!("(not (= {r} 0))"),
                    ObligationKind::DivisionByZero,
                    right.id,
                    right.span,
                    format!("{} != 0", right.to_source()),
                    "add_nonzero_guard",
                );
                if self.options.prove_overflow
                    && !self.in_spec
                    && matches!(self.checked.resolve_named(ty), Type::I64)
                {
                    self.obligation(
                        format!("(not (and (= {l} (- 9223372036854775808)) (= {r} (- 1))))"),
                        ObligationKind::ArithmeticOverflow,
                        left.id,
                        left.span.merge(right.span),
                        format!(
                            "{} % {} within I64 bounds",
                            left.to_source(),
                            right.to_source()
                        ),
                        "add_overflow_guard_or_narrow_input_type",
                    );
                }
                format!("(mod {l} {r})")
            }
            BinOp::Eq => format!("(= {l} {r})"),
            BinOp::Ne => format!("(not (= {l} {r}))"),
            BinOp::Lt => format!("(< {l} {r})"),
            BinOp::Le => format!("(<= {l} {r})"),
            BinOp::Gt => format!("(> {l} {r})"),
            BinOp::Ge => format!("(>= {l} {r})"),
            BinOp::And => format!("(and {l} {r})"),
            BinOp::Or => format!("(or {l} {r})"),
        };
        Term {
            smt,
            ty: ty.clone(),
        }
    }

    fn translate_ctor(&mut self, variant: &str, payload: Option<&Expr>, ty: &Type) -> Term {
        let payload_term = payload.map(|p| {
            let term = self.translate(p);
            if let Some(payload_ty) = self.ctor_payload_ty(ty, variant) {
                if let Some(predicate) = self.refinement_predicate(&payload_ty) {
                    let goal = self.predicate_goal(&predicate, &term);
                    self.obligation(
                        goal,
                        ObligationKind::Refinement,
                        p.id,
                        p.span,
                        predicate.to_source(),
                        "add_guard_or_narrow_input_type",
                    );
                }
            }
            term
        });
        let tag = self.variant_tag(ty, variant).unwrap_or(0);
        if matches!(
            self.checked.resolve_named(ty),
            Type::Option(_) | Type::Result(_, _)
        ) {
            self.declare_fun("tag_of", &["Int"], "Int");
            let sym = self.fresh(&format!("ctor_{variant}"));
            self.declare_const(&sym, "Int");
            self.assume(&format!("(= (tag_of {sym}) {tag})"));
            if let Some(pterm) = payload_term {
                if matches!(variant, "Ok" | "Some") {
                    let sort = self.sort_of(&pterm.ty);
                    let proj = format!(
                        "{}_{}",
                        if variant == "Ok" {
                            "ok_val"
                        } else {
                            "some_val"
                        },
                        sanitize(&sort)
                    );
                    self.declare_fun(&proj, &["Int"], &sort);
                    self.assume(&format!("(= ({proj} {sym}) {})", pterm.smt));
                }
            }
            return Term {
                smt: sym,
                ty: ty.clone(),
            };
        }
        Term {
            smt: tag.to_string(),
            ty: ty.clone(),
        }
    }

    fn translate_struct_lit(&mut self, name: &str, fields: &[FieldInit], ty: &Type) -> Term {
        let sort = self.sort_of(ty);
        let sym = self.fresh("lit");
        self.declare_const(&sym, &sort);
        let field_infos: Vec<(String, Type)> = self
            .checked
            .structs
            .get(name)
            .map(|info| info.fields.clone())
            .unwrap_or_default();
        for field in fields {
            let value = self.translate(&field.value);
            if let Some((_, field_ty)) = field_infos.iter().find(|(f, _)| f == &field.name) {
                if let Some(predicate) = self.refinement_predicate(field_ty) {
                    let goal = self.predicate_goal(&predicate, &value);
                    self.obligation(
                        goal,
                        ObligationKind::Refinement,
                        field.value.id,
                        field.value.span,
                        predicate.to_source(),
                        "add_guard_or_narrow_input_type",
                    );
                }
                let fname = format!("field_{}_{}", sanitize(name), sanitize(&field.name));
                let fsort = self.sort_of(field_ty);
                self.declare_fun(&fname, &[&sort], &fsort);
                self.assume(&format!("(= ({fname} {sym}) {})", value.smt));
            }
        }
        let term = Term {
            smt: sym,
            ty: ty.clone(),
        };
        if let Some(info) = self.checked.structs.get(name).cloned() {
            for inv in &info.invariants {
                let goal = self.predicate_goal(inv, &term);
                let (node, span) = fields
                    .first()
                    .map(|f| (f.value.id, f.value.span))
                    .unwrap_or((inv.id, inv.span));
                self.obligation(
                    goal,
                    ObligationKind::StructInvariant,
                    node,
                    span,
                    inv.to_source(),
                    "establish_struct_invariant",
                );
            }
        }
        term
    }

    fn override_callee_params(
        &mut self,
        sig: &FnSig,
        args: &[Term],
    ) -> Vec<(String, Option<Term>)> {
        let mut saved = Vec::new();
        let mut index = 0;
        for param in &sig.params {
            if let ParamInfo::Value { name, .. } = param {
                if let Some(arg) = args.get(index) {
                    saved.push((name.clone(), self.env.insert(name.clone(), arg.clone())));
                }
                index += 1;
            }
        }
        saved
    }

    fn restore_env(&mut self, saved: Vec<(String, Option<Term>)>) {
        for (name, old) in saved.into_iter().rev() {
            match old {
                Some(term) => {
                    self.env.insert(name, term);
                }
                None => {
                    self.env.remove(&name);
                }
            }
        }
    }

    fn translate_call(&mut self, callee: &Expr, args: &[Expr], ty: Type) -> Term {
        let ExprKind::Ident { name } = &callee.kind else {
            for arg in args {
                self.translate(arg);
            }
            return self.opaque(&ty, "call");
        };
        let name = name.clone();

        if let Some(sig) = self.checked.fns.get(&name).cloned() {
            let arg_terms: Vec<Term> = args.iter().map(|arg| self.translate(arg)).collect();
            let prev_spec = self.in_spec;
            self.in_spec = true;
            for req in &sig.requires {
                let saved = self.override_callee_params(&sig, &arg_terms);
                let goal = self.translate(req);
                self.restore_env(saved);
                self.obligation(
                    goal.smt,
                    ObligationKind::Precondition,
                    req.id,
                    req.span,
                    req.to_source(),
                    "add_guard_or_narrow_input_type",
                );
            }
            self.in_spec = prev_spec;
            let is_pure = sig
                .params
                .iter()
                .all(|p| !matches!(p, ParamInfo::Cap { .. }))
                && !self.recursive_fns.contains(&name);
            let result = if is_pure {
                let param_sorts: Vec<String> = sig
                    .params
                    .iter()
                    .filter_map(|p| match p {
                        ParamInfo::Value { ty, .. } => Some(self.sort_of(ty)),
                        _ => None,
                    })
                    .collect();
                let ret_sort = self.sort_of(&sig.ret);
                let fn_sym = format!("fn_{}", sanitize(&name));
                if param_sorts.is_empty() {
                    self.declare_const(&fn_sym, &ret_sort);
                    Term {
                        smt: fn_sym,
                        ty: sig.ret.clone(),
                    }
                } else {
                    let sort_refs: Vec<&str> = param_sorts.iter().map(String::as_str).collect();
                    self.declare_fun(&fn_sym, &sort_refs, &ret_sort);
                    let arg_smts: Vec<&str> = arg_terms.iter().map(|t| t.smt.as_str()).collect();
                    Term {
                        smt: format!("({fn_sym} {})", arg_smts.join(" ")),
                        ty: sig.ret.clone(),
                    }
                }
            } else {
                self.opaque(&sig.ret, &format!("call_{name}"))
            };
            self.assume_bounds(&result);
            // Passing a value into a parameter of refinement type is an
            // obligation, exactly like `let x: Refined = value;`.
            let params = sig.params.clone();
            let mut value_index = 0;
            for param in &params {
                if let ParamInfo::Value { ty, .. } = param {
                    if let Some(arg) = arg_terms.get(value_index) {
                        if let Some(predicate) = self.refinement_predicate(ty) {
                            let goal = self.predicate_goal(&predicate, arg);
                            let (node, span) = args
                                .get(value_index)
                                .map(|arg_expr| (arg_expr.id, arg_expr.span))
                                .unwrap_or((callee.id, callee.span));
                            self.obligation(
                                goal,
                                ObligationKind::Refinement,
                                node,
                                span,
                                predicate.to_source(),
                                "add_guard_or_narrow_input_type",
                            );
                        }
                    }
                    value_index += 1;
                }
            }
            // Never assume postconditions of an unverified recursive callee.
            // Always push callee postconditions into path-scoped `self.assumptions`
            // (never global `self.decls`) so they only apply on paths AFTER the call.
            if !self.recursive_fns.contains(&name) {
                let assume_key = format!("call_ensures:{}", result.smt);
                if self.assuming.insert(assume_key.clone()) {
                    let prev_spec = self.in_spec;
                    self.in_spec = true;
                    let saved = self.override_callee_params(&sig, &arg_terms);
                    let saved_result = self.env.insert("result".to_string(), result.clone());
                    let ensures = sig.ensures.clone();
                    for ens in &ensures {
                        let term = self.translate(ens);
                        self.assume(&term.smt);
                    }
                    self.restore_env(saved);
                    match saved_result {
                        Some(old) => {
                            self.env.insert("result".to_string(), old);
                        }
                        None => {
                            self.env.remove("result");
                        }
                    }
                    self.in_spec = prev_spec;
                    self.assuming.remove(&assume_key);
                }
                self.assume_refinement(&result);
            }
            return result;
        }

        self.translate_builtin(&name, args, ty)
    }

    fn translate_builtin(&mut self, name: &str, args: &[Expr], ty: Type) -> Term {
        match name {
            "utf8_len" | "str_len" => {
                self.declare_fun("utf8_len", &["Str"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        let smt = format!("(utf8_len {})", term.smt);
                        self.decls.push(format!(
                            "(assert (and (>= {smt} 0) (<= {smt} 18446744073709551615)))"
                        ));
                        Term { smt, ty: Type::U64 }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "bytes_len" => {
                self.declare_fun("bytes_len", &["Bytes"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        let smt = format!("(bytes_len {})", term.smt);
                        self.decls.push(format!(
                            "(assert (and (>= {smt} 0) (<= {smt} 18446744073709551615)))"
                        ));
                        Term { smt, ty: Type::U64 }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "list_len" => {
                self.declare_fun("list_len", &["List"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        let smt = format!("(list_len {})", term.smt);
                        self.decls.push(format!(
                            "(assert (and (>= {smt} 0) (<= {smt} 18446744073709551615)))"
                        ));
                        Term { smt, ty: Type::U64 }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "map_len" => {
                self.declare_fun("map_len", &["Map"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        let smt = format!("(map_len {})", term.smt);
                        self.decls.push(format!(
                            "(assert (and (>= {smt} 0) (<= {smt} 18446744073709551615)))"
                        ));
                        Term { smt, ty: Type::U64 }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "log" | "log_warn" => {
                if let Some(arg) = args.first() {
                    self.translate(arg);
                }
                Term {
                    smt: "0".to_string(),
                    ty: Type::Unit,
                }
            }
            "clock_now" => {
                let term = self.opaque(&Type::I64, "clock_now");
                self.assume_bounds(&term);
                term
            }
            "str_append" => {
                self.declare_fun("str_concat", &["Str", "Str"], "Str");
                self.declare_fun("utf8_len", &["Str"], "Int");
                if args.len() >= 2 {
                    let a = self.translate(&args[0]);
                    let b = self.translate(&args[1]);
                    let smt = format!("(str_concat {} {})", a.smt, b.smt);
                    self.assume(&format!(
                        "(= (utf8_len {smt}) (+ (utf8_len {}) (utf8_len {})))",
                        a.smt, b.smt
                    ));
                    self.assume(&format!("(>= (utf8_len {smt}) 0)"));
                    Term { smt, ty: Type::Str }
                } else {
                    self.opaque(&ty, "concat")
                }
            }
            "str_to_bytes" => {
                self.declare_fun("str_to_bytes_f", &["Str"], "Bytes");
                self.declare_fun("bytes_len", &["Bytes"], "Int");
                self.declare_fun("utf8_len", &["Str"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        let smt = format!("(str_to_bytes_f {})", term.smt);
                        self.assume(&format!("(= (bytes_len {smt}) (utf8_len {}))", term.smt));
                        Term {
                            smt,
                            ty: Type::Bytes,
                        }
                    }
                    None => self.opaque(&ty, "bytes"),
                }
            }
            "int_to_str" | "u64_to_str" => {
                self.declare_fun("int_to_str_f", &["Int"], "Str");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        let smt = format!("(int_to_str_f {})", term.smt);
                        // A decimal rendering of a 64-bit integer is 1..=20 bytes.
                        self.assume(&format!("(>= (utf8_len {smt}) 1)"));
                        self.assume(&format!("(<= (utf8_len {smt}) 20)"));
                        Term { smt, ty: Type::Str }
                    }
                    None => self.opaque(&ty, "str"),
                }
            }
            "u8_to_u32" | "u8_to_u64" | "u8_to_i64" | "u32_to_u64" | "u32_to_i64" => {
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        Term { smt: term.smt, ty }
                    }
                    None => self.opaque(&ty, "cast"),
                }
            }
            "u64_to_i64" | "i64_to_u64" | "u64_to_u32" | "u64_to_u8" | "u32_to_u8"
            | "i64_to_u32" | "i64_to_u8" => match args.first() {
                Some(arg) => {
                    let term = self.translate(arg);
                    self.declare_fun("tag_of", &["Int"], "Int");
                    self.declare_fun("some_val_Int", &["Int"], "Int");
                    let out = self.opaque(&ty, name);
                    self.assume_bounds(&out);
                    let in_range = match name {
                        "u64_to_i64" => format!("(<= {} 9223372036854775807)", term.smt),
                        "i64_to_u64" => format!("(>= {} 0)", term.smt),
                        "u64_to_u32" => format!("(<= {} 4294967295)", term.smt),
                        "u64_to_u8" | "u32_to_u8" => format!("(<= {} 255)", term.smt),
                        "i64_to_u32" => {
                            format!("(and (>= {} 0) (<= {} 4294967295))", term.smt, term.smt)
                        }
                        "i64_to_u8" => format!("(and (>= {} 0) (<= {} 255))", term.smt, term.smt),
                        _ => "false".to_string(),
                    };
                    self.assume(&format!("(= (tag_of {}) (ite {in_range} 1 0))", out.smt));
                    self.assume(&format!(
                        "(=> {in_range} (= (some_val_Int {}) {}))",
                        out.smt, term.smt
                    ));
                    out
                }
                None => self.opaque(&ty, name),
            },
            "assert" => {
                if let Some(arg) = args.first() {
                    let cond = self.translate(arg);
                    self.assume(&cond.smt);
                }
                Term {
                    smt: "0".to_string(),
                    ty: Type::Unit,
                }
            }
            "is_ok" | "is_some" => {
                self.declare_fun("tag_of", &["Int"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        Term {
                            smt: format!("(= (tag_of {}) 1)", term.smt),
                            ty: Type::Bool,
                        }
                    }
                    None => self.opaque(&Type::Bool, "is_ok"),
                }
            }
            "is_err" | "is_none" => {
                self.declare_fun("tag_of", &["Int"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        Term {
                            smt: format!("(= (tag_of {}) 0)", term.smt),
                            ty: Type::Bool,
                        }
                    }
                    None => self.opaque(&Type::Bool, "is_err"),
                }
            }
            "unwrap_ok" | "unwrap_some" => match args.first() {
                Some(arg) => {
                    let term = self.translate(arg);
                    let sort = self.sort_of(&ty);
                    let proj = format!(
                        "{}_{}",
                        if name == "unwrap_ok" {
                            "ok_val"
                        } else {
                            "some_val"
                        },
                        sanitize(&sort)
                    );
                    self.declare_fun(&proj, &["Int"], &sort);
                    let unwrapped = Term {
                        smt: format!("({proj} {})", term.smt),
                        ty,
                    };
                    self.assume_bounds(&unwrapped);
                    self.assume_refinement(&unwrapped);
                    unwrapped
                }
                None => self.opaque(&ty, "unwrap"),
            },
            "map_new" => {
                let term = self.opaque(&ty, "map_new");
                self.assume_bounds(&term);
                self.declare_fun("map_len", &["Map"], "Int");
                self.decls
                    .push(format!("(assert (= (map_len {}) 0))", term.smt));
                if let Type::Map(k, _) = self.checked.resolve_named(&ty) {
                    let ksort = self.sort_of(&k);
                    let has_fn = format!("map_has_{}", sanitize(&ksort));
                    let arr_sort = format!("(Array {ksort} Bool)");
                    self.declare_fun(&has_fn, &["Map"], &arr_sort);
                    self.decls.push(format!(
                        "(assert (= ({has_fn} {}) ((as const {arr_sort}) false)))",
                        term.smt
                    ));
                }
                term
            }
            "map_contains" => {
                if args.len() >= 2 {
                    let m = self.translate(&args[0]);
                    let k = self.translate(&args[1]);
                    let ksort = self.sort_of(&k.ty);
                    let has_fn = format!("map_has_{}", sanitize(&ksort));
                    let arr_sort = format!("(Array {ksort} Bool)");
                    self.declare_fun(&has_fn, &["Map"], &arr_sort);
                    Term {
                        smt: format!("(select ({has_fn} {}) {})", m.smt, k.smt),
                        ty: Type::Bool,
                    }
                } else {
                    self.opaque(&Type::Bool, "map_contains")
                }
            }
            "map_insert" => {
                if args.len() >= 3 {
                    let m = self.translate(&args[0]);
                    let k = self.translate(&args[1]);
                    let v = self.translate(&args[2]);
                    let ksort = self.sort_of(&k.ty);
                    let vsort = self.sort_of(&v.ty);
                    let has_fn = format!("map_has_{}", sanitize(&ksort));
                    let val_fn = format!("map_val_{}_{}", sanitize(&ksort), sanitize(&vsort));
                    let ins_fn = format!("map_ins_f_{}_{}", sanitize(&ksort), sanitize(&vsort));
                    let has_arr = format!("(Array {ksort} Bool)");
                    let val_arr = format!("(Array {ksort} {vsort})");
                    self.declare_fun(&has_fn, &["Map"], &has_arr);
                    self.declare_fun(&val_fn, &["Map"], &val_arr);
                    self.declare_fun(&ins_fn, &["Map", &ksort, &vsort], "Map");
                    self.declare_fun("map_len", &["Map"], "Int");
                    let out = Term {
                        smt: format!("({ins_fn} {} {} {})", m.smt, k.smt, v.smt),
                        ty,
                    };
                    self.assume_bounds(&out);
                    self.decls.push(format!(
                        "(assert (= ({has_fn} {}) (store ({has_fn} {}) {} true)))",
                        out.smt, m.smt, k.smt
                    ));
                    self.decls.push(format!(
                        "(assert (= ({val_fn} {}) (store ({val_fn} {}) {} {})))",
                        out.smt, m.smt, k.smt, v.smt
                    ));
                    self.decls.push(format!(
                        "(assert (= (map_len {}) (ite (select ({has_fn} {}) {}) (map_len {}) (+ (map_len {}) 1))))",
                        out.smt, m.smt, k.smt, m.smt, m.smt
                    ));
                    out
                } else {
                    self.opaque(&ty, "map_ins")
                }
            }
            "map_remove" => {
                if args.len() >= 2 {
                    let m = self.translate(&args[0]);
                    let k = self.translate(&args[1]);
                    let ksort = self.sort_of(&k.ty);
                    let has_fn = format!("map_has_{}", sanitize(&ksort));
                    let rem_fn = format!("map_rem_f_{}", sanitize(&ksort));
                    let has_arr = format!("(Array {ksort} Bool)");
                    self.declare_fun(&has_fn, &["Map"], &has_arr);
                    self.declare_fun(&rem_fn, &["Map", &ksort], "Map");
                    self.declare_fun("map_len", &["Map"], "Int");
                    let out = Term {
                        smt: format!("({rem_fn} {} {})", m.smt, k.smt),
                        ty,
                    };
                    self.assume_bounds(&out);
                    self.decls.push(format!(
                        "(assert (= ({has_fn} {}) (store ({has_fn} {}) {} false)))",
                        out.smt, m.smt, k.smt
                    ));
                    self.decls.push(format!(
                        "(assert (= (map_len {}) (ite (select ({has_fn} {}) {}) (- (map_len {}) 1) (map_len {}))))",
                        out.smt, m.smt, k.smt, m.smt, m.smt
                    ));
                    out
                } else {
                    self.opaque(&ty, "map_rem")
                }
            }
            "map_get" => {
                if args.len() >= 2 {
                    let m = self.translate(&args[0]);
                    let k = self.translate(&args[1]);
                    let ksort = self.sort_of(&k.ty);
                    let has_fn = format!("map_has_{}", sanitize(&ksort));
                    let has_arr = format!("(Array {ksort} Bool)");
                    self.declare_fun(&has_fn, &["Map"], &has_arr);
                    self.declare_fun("tag_of", &["Int"], "Int");
                    let out = self.opaque(&ty, "map_get");
                    self.assume_bounds(&out);
                    self.decls.push(format!(
                        "(assert (= (tag_of {}) (ite (select ({has_fn} {}) {}) 1 0)))",
                        out.smt, m.smt, k.smt
                    ));
                    if let Type::Option(inner) = self.checked.resolve_named(&ty) {
                        let vsort = self.sort_of(&inner);
                        let val_fn = format!("map_val_{}_{}", sanitize(&ksort), sanitize(&vsort));
                        let val_arr = format!("(Array {ksort} {vsort})");
                        let proj = format!("some_val_{}", sanitize(&vsort));
                        self.declare_fun(&val_fn, &["Map"], &val_arr);
                        self.declare_fun(&proj, &["Int"], &vsort);
                        self.decls.push(format!(
                            "(assert (=> (select ({has_fn} {}) {}) (= ({proj} {}) (select ({val_fn} {}) {}))))",
                            m.smt, k.smt, out.smt, m.smt, k.smt
                        ));
                    }
                    out
                } else {
                    self.opaque(&ty, "map_get")
                }
            }
            "parse_u64_bytes" | "bytes_get" | "bytes_slice" | "bytes_to_str" | "list_new"
            | "list_push" => {
                for arg in args {
                    self.translate(arg);
                }
                let term = self.opaque(&ty, "builtin");
                self.assume_bounds(&term);
                term
            }
            _ => {
                for arg in args {
                    self.translate(arg);
                }
                let term = self.opaque(&ty, name);
                self.assume_bounds(&term);
                term
            }
        }
    }

    // -- discharging --------------------------------------------------------

    fn finish(self, session: &mut Z3Session) -> (Vec<Diagnostic>, usize, usize, usize) {
        let mut diagnostics = self.pending.clone();
        let (mut proved, mut failed, mut unknown) = (0usize, 0usize, 0usize);

        // Vacuity check: ensure the function's preconditions and parameter
        // refinements are satisfiable (not contradictory).
        if !self.entry_assumptions.is_empty() {
            let entry = format!("(and {})", self.entry_assumptions.join(" "));
            if let Ok(output) = session.check_sat(&self.decls, &entry) {
                let first = output
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .unwrap_or("");
                if first == "unsat" {
                    failed += 1;
                    let mut diag = Diagnostic::error(
                        "AX-SPEC-001",
                        "vacuous_spec",
                        format!(
                            "function `{}` has contradictory preconditions or parameter refinements and can never be called",
                            self.sig.name
                        ),
                    )
                    .at(self.sig.decl_id, self.fn_span)
                    .with_fix_kind("relax_contradictory_preconditions");
                    diag.file = self.options.file.clone();
                    diagnostics.push(diag);
                }
            }
        }

        // Trivial-postcondition check: warn if `ensures` is already implied by
        // parameter bounds + return type bounds alone (independent of the body).
        if !self.sig.ensures.is_empty() && !self.sig.name.is_empty() {
            let dummy_fn = FnDecl {
                id: self.sig.decl_id,
                span: self.fn_span,
                name: self.sig.name.clone(),
                is_pub: false,
                is_test: false,
                params: Vec::new(),
                ret: axiom_ast::TypeExpr {
                    id: 0,
                    span: Span::synthetic(),
                    kind: axiom_ast::TypeKind::Name {
                        name: "Unit".to_string(),
                    },
                },
                requires: self.sig.requires.clone(),
                ensures: self.sig.ensures.clone(),
                body: self.body.clone(),
            };
            let mut triv_b = Builder::new(
                self.checked,
                self.expr_types,
                self.options,
                self.recursive_fns,
                &dummy_fn,
                &self.sig,
            );
            triv_b.in_spec = true;
            for param in &self.sig.params {
                if let ParamInfo::Value { name, ty } = param {
                    let sort = triv_b.sort_of(ty);
                    let sym = triv_b.fresh(&format!("tp_{name}"));
                    triv_b.declare_const(&sym, &sort);
                    let term = Term {
                        smt: sym,
                        ty: ty.clone(),
                    };
                    triv_b.env.insert(name.clone(), term.clone());
                    triv_b.assume_bounds(&term);
                    triv_b.assume_refinement(&term);
                }
            }
            for req in &self.sig.requires {
                let t = triv_b.translate(req);
                triv_b.assume(&t.smt);
            }
            let rsort = triv_b.sort_of(&self.ret_ty);
            let rsym = triv_b.fresh("t_result");
            triv_b.declare_const(&rsym, &rsort);
            let rterm = Term {
                smt: rsym,
                ty: self.ret_ty.clone(),
            };
            triv_b.assume_bounds(&rterm);
            triv_b.assume_refinement(&rterm);
            triv_b.env.insert("result".to_string(), rterm);

            let mut ens_goals = Vec::new();
            for ens in &self.sig.ensures {
                ens_goals.push(triv_b.translate(ens).smt);
            }
            let assumptions = if triv_b.assumptions.is_empty() {
                "true".to_string()
            } else {
                format!("(and {})", triv_b.assumptions.join(" "))
            };
            let goal = format!("(and {})", ens_goals.join(" "));
            // Check postcondition satisfiability: reject contradictory `ensures`.
            if let Ok(sat_out) =
                session.check_sat(&triv_b.decls, &format!("(and {assumptions} {goal})"))
            {
                let first = sat_out
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                if first == "unsat" {
                    failed += 1;
                    let mut diag = Diagnostic::error(
                        "AX-SPEC-003",
                        "unsatisfiable_postcondition",
                        format!(
                            "postcondition(s) on `{}` are contradictory or unsatisfiable under its preconditions and return type",
                            self.sig.name
                        ),
                    )
                    .at(self.sig.decl_id, self.fn_span)
                    .with_fix_kind("fix_contradictory_postconditions");
                    diag.file = self.options.file.clone();
                    diagnostics.push(diag);
                }
            }
            if let Ok(output) = session.query(&triv_b.decls, &assumptions, &goal) {
                let first = output
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                if first == "unsat" {
                    let mut diag = Diagnostic::warning(
                        "AX-SPEC-002",
                        "trivial_postcondition",
                        format!(
                            "postcondition(s) on `{}` hold for any return value of type `{}` regardless of implementation",
                            self.sig.name, self.ret_ty
                        ),
                    )
                    .at(self.sig.decl_id, self.fn_span)
                    .with_fix_kind("strengthen_postcondition");
                    diag.file = self.options.file.clone();
                    diagnostics.push(diag);
                }
            }
        }

        for obligation in &self.obligations {
            match self.check_obligation(obligation, session) {
                Outcome::Proved => proved += 1,
                Outcome::Failed(model) => {
                    failed += 1;
                    diagnostics.push(make_diagnostic(
                        obligation,
                        model,
                        self.options.file.clone(),
                    ));
                }
                Outcome::Unknown(reason) => {
                    unknown += 1;
                    diagnostics.push(
                        Diagnostic::error(
                            "AX-SMT-002",
                            "solver_unknown",
                            format!(
                                "SMT solver returned unknown for `{}`: {reason}",
                                obligation.expected
                            ),
                        )
                        .at(obligation.node, obligation.span),
                    );
                    if let Some(diag) = diagnostics.last_mut() {
                        diag.file = self.options.file.clone();
                    }
                }
                Outcome::Error(reason) => {
                    unknown += 1;
                    diagnostics.push(
                        Diagnostic::error("AX-SMT-003", "solver_error", reason)
                            .at(obligation.node, obligation.span),
                    );
                    if let Some(diag) = diagnostics.last_mut() {
                        diag.file = self.options.file.clone();
                    }
                }
            }
        }
        (diagnostics, proved, failed, unknown)
    }

    fn check_obligation(&self, obligation: &Obligation, session: &mut Z3Session) -> Outcome {
        let assumptions = if obligation.assumptions.is_empty() {
            "true".to_string()
        } else {
            format!("(and {})", obligation.assumptions.join(" "))
        };
        match session.query(&self.decls, &assumptions, &obligation.goal) {
            Ok(output) => {
                let first = output
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .unwrap_or("");
                match first {
                    "unsat" => Outcome::Proved,
                    "sat" => Outcome::Failed(model_to_json(&output)),
                    "unknown" => {
                        let reason = output
                            .lines()
                            .map(str::trim)
                            .find(|line| line.starts_with("(:reason-unknown"))
                            .unwrap_or("unknown")
                            .to_string();
                        Outcome::Unknown(reason)
                    }
                    other => Outcome::Error(format!("unexpected solver output: {other}")),
                }
            }
            Err(error) => Outcome::Error(error),
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn make_diagnostic(
    obligation: &Obligation,
    model: serde_json::Value,
    file: Option<String>,
) -> Diagnostic {
    let (id, message) = match obligation.kind {
        ObligationKind::Ensures => (
            "AX-PROOF-001",
            format!("Cannot prove postcondition `{}`.", obligation.expected),
        ),
        ObligationKind::Precondition => (
            "AX-PROOF-002",
            format!(
                "Cannot prove precondition `{}` required by the callee.",
                obligation.expected
            ),
        ),
        ObligationKind::DivisionByZero => (
            "AX-PROOF-003",
            format!(
                "Cannot prove divisor is non-zero: `{}`.",
                obligation.expected
            ),
        ),
        ObligationKind::Refinement => (
            "AX-PROOF-004",
            format!(
                "Cannot prove refinement predicate `{}`.",
                obligation.expected
            ),
        ),
        ObligationKind::TerminationBound => (
            "AX-TERM-002",
            format!(
                "Cannot prove termination metric `{}` is non-negative.",
                obligation.expected
            ),
        ),
        ObligationKind::TerminationDecrease => (
            "AX-TERM-003",
            format!(
                "Cannot prove termination metric `{}` strictly decreases.",
                obligation.expected
            ),
        ),
        ObligationKind::IndexBounds => (
            "AX-PROOF-005",
            format!(
                "Cannot prove index is in bounds: `{}`.",
                obligation.expected
            ),
        ),
        ObligationKind::ArithmeticOverflow => (
            "AX-PROOF-006",
            format!(
                "Cannot prove arithmetic does not overflow: `{}`.",
                obligation.expected
            ),
        ),
        ObligationKind::LoopInvariantEntry => (
            "AX-PROOF-007",
            format!(
                "Cannot prove loop invariant `{}` holds on loop entry.",
                obligation.expected
            ),
        ),
        ObligationKind::LoopInvariantPreservation => (
            "AX-PROOF-008",
            format!(
                "Cannot prove loop invariant `{}` is preserved by the loop body.",
                obligation.expected
            ),
        ),
        ObligationKind::StructInvariant => (
            "AX-PROOF-009",
            format!("Cannot prove struct invariant `{}`.", obligation.expected),
        ),
    };
    let mut diagnostic = Diagnostic::error(id, obligation.kind.category(), message)
        .at(obligation.node, obligation.span)
        .with_predicate(obligation.expected.clone())
        .with_counterexample(model)
        .with_fix_kind(obligation.fix.clone());
    diagnostic.file = file;
    diagnostic
}

fn collect_assigned(block: &Block, out: &mut HashSet<String>) {
    for stmt in &block.stmts {
        match &stmt.kind {
            StmtKind::Assign { name, .. } => {
                out.insert(name.clone());
            }
            StmtKind::If {
                then_block,
                else_block,
                ..
            } => {
                collect_assigned(then_block, out);
                if let Some(block) = else_block {
                    collect_assigned(block, out);
                }
            }
            StmtKind::While { body, .. } => collect_assigned(body, out),
            StmtKind::For { body, .. } => collect_assigned(body, out),
            StmtKind::Match { arms, .. } => {
                for arm in arms {
                    collect_assigned(&arm.body, out);
                }
            }
            StmtKind::Region { body, .. } => collect_assigned(body, out),
            _ => {}
        }
    }
}

fn int_bounds_smt(ty: &Type, expr: &str) -> Option<String> {
    match ty {
        Type::U8 => Some(format!("(and (>= {expr} 0) (<= {expr} 255))")),
        Type::U32 => Some(format!("(and (>= {expr} 0) (<= {expr} 4294967295))")),
        Type::U64 => Some(format!(
            "(and (>= {expr} 0) (<= {expr} 18446744073709551615))"
        )),
        Type::I64 => Some(format!(
            "(and (>= {expr} (- 9223372036854775808)) (<= {expr} 9223372036854775807))"
        )),
        _ => None,
    }
}

fn neg(term: &str) -> String {
    format!("(not {term})")
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn int_lit(value: u64) -> String {
    value.to_string()
}

/// Detects all directly or mutually recursive functions via call-graph reachability.
fn find_recursive_functions(program: &Program) -> HashSet<String> {
    let mut graph: HashMap<String, HashSet<String>> = HashMap::new();
    for f in program.functions() {
        let mut callees = HashSet::new();
        collect_calls_in_block(&f.body, &mut callees);
        graph.insert(f.name.clone(), callees);
    }
    let mut recursive = HashSet::new();
    for start in graph.keys() {
        let mut visited = HashSet::new();
        let mut stack: Vec<String> = graph
            .get(start)
            .into_iter()
            .flat_map(|s| s.iter().cloned())
            .collect();
        while let Some(curr) = stack.pop() {
            if &curr == start {
                recursive.insert(start.clone());
                break;
            }
            if visited.insert(curr.clone()) {
                if let Some(nexts) = graph.get(&curr) {
                    for n in nexts {
                        stack.push(n.clone());
                    }
                }
            }
        }
    }
    recursive
}

fn collect_calls_in_block(block: &Block, out: &mut HashSet<String>) {
    for stmt in &block.stmts {
        collect_calls_in_stmt(stmt, out);
    }
}

fn collect_calls_in_stmt(stmt: &Stmt, out: &mut HashSet<String>) {
    match &stmt.kind {
        StmtKind::Let { init, .. } => {
            collect_calls_in_expr(init, out);
        }
        StmtKind::Assign { value, .. } => {
            collect_calls_in_expr(value, out);
        }
        StmtKind::ExprStmt { expr } | StmtKind::Return { value: expr } => {
            collect_calls_in_expr(expr, out);
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            collect_calls_in_expr(cond, out);
            collect_calls_in_block(then_block, out);
            if let Some(eb) = else_block {
                collect_calls_in_block(eb, out);
            }
        }
        StmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            collect_calls_in_expr(cond, out);
            for inv in invariants {
                collect_calls_in_expr(inv, out);
            }
            if let Some(d) = decreases {
                collect_calls_in_expr(d, out);
            }
            collect_calls_in_block(body, out);
        }
        StmtKind::For { iter, body, .. } => {
            collect_calls_in_expr(iter, out);
            collect_calls_in_block(body, out);
        }
        StmtKind::Match { subject, arms } => {
            collect_calls_in_expr(subject, out);
            for arm in arms {
                collect_calls_in_block(&arm.body, out);
            }
        }
        StmtKind::Region { body, .. } => collect_calls_in_block(body, out),
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn collect_calls_in_expr(expr: &Expr, out: &mut HashSet<String>) {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            if let ExprKind::Ident { name } = &callee.kind {
                out.insert(name.clone());
            } else {
                collect_calls_in_expr(callee, out);
            }
            for arg in args {
                collect_calls_in_expr(arg, out);
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_calls_in_expr(left, out);
            collect_calls_in_expr(right, out);
        }
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Try { expr: inner }
        | ExprKind::Paren { inner }
        | ExprKind::Field { base: inner, .. } => {
            collect_calls_in_expr(inner, out);
        }
        ExprKind::Index { base, index } => {
            collect_calls_in_expr(base, out);
            collect_calls_in_expr(index, out);
        }
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                collect_calls_in_expr(&f.value, out);
            }
        }
        ExprKind::EnumCtor { payload, .. } => {
            if let Some(p) = payload {
                collect_calls_in_expr(p, out);
            }
        }
        ExprKind::IntLit { .. }
        | ExprKind::FloatLit { .. }
        | ExprKind::BoolLit { .. }
        | ExprKind::StrLit { .. }
        | ExprKind::BytesLit { .. }
        | ExprKind::Unit
        | ExprKind::Ident { .. } => {}
    }
}

// -- model parsing ----------------------------------------------------------

#[derive(Debug, Clone)]
enum Sexpr {
    Atom(String),
    List(Vec<Sexpr>),
}

fn parse_sexprs(input: &str) -> Vec<Sexpr> {
    let bytes = input.as_bytes();
    let mut index = 0usize;
    let mut top: Vec<Sexpr> = Vec::new();
    let mut stack: Vec<Vec<Sexpr>> = Vec::new();
    while index < bytes.len() {
        match bytes[index] {
            b'(' => {
                stack.push(std::mem::take(&mut top));
                index += 1;
            }
            b')' => {
                let done = std::mem::take(&mut top);
                if let Some(mut parent) = stack.pop() {
                    parent.push(Sexpr::List(done));
                    top = parent;
                } else {
                    top.push(Sexpr::List(done));
                }
                index += 1;
            }
            b if b.is_ascii_whitespace() => index += 1,
            _ => {
                let start = index;
                while index < bytes.len()
                    && !bytes[index].is_ascii_whitespace()
                    && bytes[index] != b'('
                    && bytes[index] != b')'
                {
                    index += 1;
                }
                top.push(Sexpr::Atom(input[start..index].to_string()));
            }
        }
    }
    top
}

fn render_sexpr(sexpr: &Sexpr) -> String {
    match sexpr {
        Sexpr::Atom(atom) => atom.clone(),
        Sexpr::List(items) => format!(
            "({})",
            items.iter().map(render_sexpr).collect::<Vec<_>>().join(" ")
        ),
    }
}

fn base_name(name: &str) -> String {
    let name = name.split('!').next().unwrap_or(name);
    for prefix in [
        "p_", "m_", "call_", "havoc_", "join_", "item_", "lit_", "s_", "b_",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    name.to_string()
}

fn model_to_json(output: &str) -> serde_json::Value {
    let sexprs = parse_sexprs(output);
    let mut map = serde_json::Map::new();
    fn visit(sexprs: &[Sexpr], map: &mut serde_json::Map<String, serde_json::Value>) {
        for sexpr in sexprs {
            let Sexpr::List(items) = sexpr else {
                continue;
            };
            let is_def = matches!(items.first(), Some(Sexpr::Atom(atom)) if atom == "define-fun");
            if !is_def {
                visit(items, map);
                continue;
            }
            if items.len() < 5 {
                continue;
            }
            let Sexpr::Atom(name) = &items[1] else {
                continue;
            };
            let rendered = render_sexpr(&items[4]);
            let value = match rendered.parse::<i64>() {
                Ok(number) => serde_json::Value::from(number),
                Err(_) => serde_json::Value::String(rendered),
            };
            map.entry(base_name(name)).or_insert(value);
        }
    }
    visit(&sexprs, &mut map);
    serde_json::Value::Object(map)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_parser::parse;

    fn verify_source(source: &str) -> VerifyResult {
        verify_source_with(source, VerifyOptions::default())
    }

    fn verify_source_with(source: &str, options: VerifyOptions) -> VerifyResult {
        let parsed = parse(source);
        assert!(
            parsed.diagnostics.is_empty(),
            "unexpected parse errors: {:?}",
            parsed.diagnostics
        );
        let typed = axiom_types::check(&parsed.program);
        assert!(
            !typed.has_errors(),
            "unexpected type errors: {:?}",
            typed.diagnostics
        );
        verify(&parsed.program, &typed.program, &typed.expr_types, &options)
    }

    fn skip_without_z3() -> bool {
        if z3_version().is_none() {
            eprintln!("z3 not installed; skipping");
            return true;
        }
        false
    }

    #[test]
    fn proves_clamp_postconditions() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn clamp(x: I64) -> I64 ensures (result >= 0) ensures (result <= 10) {
    if (x < 0) {
        return 0;
    } else {
        if (x > 10) {
            return 10;
        } else {
            return x;
        }
    }
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
        assert!(result.proved >= 6, "proved: {}", result.proved);
    }

    #[test]
    fn catches_failed_postcondition_with_counterexample() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source("fn bad(x: I64) -> I64 ensures (result > 0) { return x; }");
        assert!(result.has_errors(), "{:?}", result.diagnostics);
        let diag = result
            .diagnostics
            .iter()
            .find(|d| d.id == "AX-PROOF-001")
            .expect("expected AX-PROOF-001");
        let model = diag.solver_counterexample.as_ref().expect("counterexample");
        assert!(model.get("x").is_some(), "model: {model}");
    }

    #[test]
    fn catches_unproven_precondition() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn need_pos(x: I64) -> I64 requires (x > 0) { return x; }
fn caller(y: I64) -> I64 { return need_pos(y); }
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-002"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn proves_precondition_with_guard() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn need_pos(x: I64) -> I64 requires (x > 0) { return x; }
fn caller(y: I64) -> I64 {
    if (y > 0) {
        return need_pos(y);
    } else {
        return 0;
    }
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn catches_division_by_zero() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source("fn divide(a: I64, b: I64) -> I64 { return a / b; }");
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-003"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn proves_safe_divide_from_prd() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn safe_divide(a: I64, b: I64) -> I64
    requires (b != 0)
    ensures (result * b <= a)
{
    return a / b;
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn rejects_empty_title_refinement() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);
fn make() -> Title { return ""; }
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn accepts_valid_title_refinement() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);
fn make() -> Title { return "hello"; }
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn assumes_refinement_when_matching_payload() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
type Title = Str where (utf8_len(self) >= 1);
fn extract(r: Result[Title, Str]) -> Str ensures (utf8_len(result) >= 0) {
    match (r) {
        Ok(t) => { return t; },
        Err(e) => { return e; },
    }
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn proves_terminating_loop_metric() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn count(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) decreases (n - i) {
        i = i + 1;
    }
    return i;
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
        assert!(result.proved >= 2, "proved: {}", result.proved);
    }

    #[test]
    fn catches_non_decreasing_metric() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn spin(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) decreases (i) {
        i = i + 1;
    }
    return i;
}
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-TERM-003"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn strict_termination_requires_metric() {
        if skip_without_z3() {
            return;
        }
        let source = r#"
fn count(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) { i = i + 1; }
    return i;
}
"#;
        let lenient = verify_source(source);
        assert!(
            !lenient.diagnostics.iter().any(|d| d.id == "AX-TERM-001"),
            "{:?}",
            lenient.diagnostics
        );
        let strict = verify_source_with(
            source,
            VerifyOptions {
                strict_termination: true,
                ..VerifyOptions::default()
            },
        );
        assert!(
            strict.diagnostics.iter().any(|d| d.id == "AX-TERM-001"),
            "{:?}",
            strict.diagnostics
        );
    }

    #[test]
    fn catches_refinement_violation_on_assignment() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
type Positive = I64 where (self > 0);
fn f() -> I64 {
    let x: Positive = 1;
    x = -5;
    return 0;
}
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn catches_refinement_violation_at_call_site() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
type Positive = I64 where (self > 0);
fn need(x: Positive) -> I64 { return x; }
fn caller(y: I64) -> I64 { return need(y); }
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn proves_call_site_refinement_with_guard() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
type Positive = I64 where (self > 0);
fn need(x: Positive) -> I64 { return x; }
fn caller(y: I64) -> I64 {
    if (y > 0) { return need(y); } else { return 0; }
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn does_not_assume_negated_condition_after_non_returning_if() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn f(x: I64) -> I64 ensures (result <= 0) {
    if (x > 0) {
        let y: I64 = x;
    }
    return x;
}
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn checks_loop_body_for_arbitrary_iterations() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn f(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) decreases (n - i) {
        let d: U64 = 10 / (i - 1);
        i = i + 1;
    }
    return i;
}
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-003"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn catches_unproven_index_bounds() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source("fn f(items: List[U64], i: U64) -> U64 { return items[i]; }");
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-005"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn proves_guarded_index_bounds() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn f(items: List[U64], i: U64) -> U64 {
    if (i < list_len(items)) {
        return items[i];
    } else {
        return 0;
    }
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn utf8_len_counts_bytes() {
        if skip_without_z3() {
            return;
        }
        // "éé" is 2 characters but 4 UTF-8 bytes.
        let result = verify_source(
            r#"
type Short = Str where (utf8_len(self) <= 2);
fn f() -> Short { return "éé"; }
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-PROOF-004"),
            "{:?}",
            result.diagnostics
        );
        let ok = verify_source(
            r#"
type Short = Str where (utf8_len(self) <= 2);
fn f() -> Short { return "ab"; }
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    }

    #[test]
    fn proves_postcondition_after_if_else_reassignment() {
        if skip_without_z3() {
            return;
        }
        // Regression test from LLM eval: reassigning a local variable across
        // if/else branches must preserve path precision via SMT `(ite ...)`.
        let result = verify_source(
            r#"
fn compute_quota(max_requests: U64, current_count: U64) -> U64
    ensures (result <= max_requests)
{
    let remaining: U64 = 0;
    if (current_count < max_requests) {
        remaining = max_requests - current_count;
    } else {
        remaining = 0;
    }
    return remaining;
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn catches_vacuous_contradictory_preconditions() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn impossible(x: I64) -> I64
    requires (x > 10)
    requires (x < 5)
    ensures (result == 999)
{
    return x;
}
"#,
        );
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-SPEC-001"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn prove_overflow_catches_and_proves_bounds() {
        if skip_without_z3() {
            return;
        }
        let run_with_overflow = |src: &str| {
            let parsed = parse(src);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let typed = axiom_types::check(&parsed.program);
            assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
            verify(
                &parsed.program,
                &typed.program,
                &typed.expr_types,
                &VerifyOptions {
                    prove_overflow: true,
                    ..VerifyOptions::default()
                },
            )
        };
        let bad = run_with_overflow("fn inc(x: U64) -> U64 { return x + 1; }");
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
            "{:?}",
            bad.diagnostics
        );
        let good = run_with_overflow("fn inc(x: U64) -> U64 requires (x < 1000) { return x + 1; }");
        assert!(!good.has_errors(), "{:?}", good.diagnostics);
    }

    #[test]
    fn check_compat_blocks_agent_gaming_and_allows_valid_refactors() {
        if skip_without_z3() {
            return;
        }
        let run_compat = |old_src: &str, new_src: &str| {
            let old_p = parse(old_src);
            let new_p = parse(new_src);
            assert!(old_p.diagnostics.is_empty());
            assert!(new_p.diagnostics.is_empty());
            let old_t = axiom_types::check(&old_p.program);
            let new_t = axiom_types::check(&new_p.program);
            assert!(!old_t.has_errors());
            assert!(!new_t.has_errors());
            check_compat(
                &old_p.program,
                &old_t.program,
                &old_t.expr_types,
                &new_p.program,
                &new_t.program,
                &new_t.expr_types,
                &VerifyOptions::default(),
            )
        };

        let spec = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct <= 100)
    ensures (result <= price)
{
    return (price * (100 - pct)) / 100;
}
"#;
        // Gaming attempt 1: agent tightens precondition to pct == 0.
        let tightened = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct == 0)
    ensures (result <= price)
{
    return price;
}
"#;
        let r1 = run_compat(spec, tightened);
        assert!(
            r1.diagnostics.iter().any(|d| d.id == "AX-COMPAT-004"),
            "{:?}",
            r1.diagnostics
        );

        // Gaming attempt 2: agent weakens postcondition.
        let weakened = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct <= 100)
{
    return price;
}
"#;
        let r2 = run_compat(spec, weakened);
        assert!(
            r2.diagnostics.iter().any(|d| d.id == "AX-COMPAT-005"),
            "{:?}",
            r2.diagnostics
        );

        // Gaming attempt 3: agent adds an unauthorized Logger capability.
        let escalated = r#"
fn discount(price: U64, pct: U64, cap log: Logger) -> U64
    requires (pct <= 100)
    ensures (result <= price)
{
    log("sneaky");
    return (price * (100 - pct)) / 100;
}
"#;
        let r3 = run_compat(spec, escalated);
        assert!(
            r3.diagnostics.iter().any(|d| d.id == "AX-COMPAT-003"),
            "{:?}",
            r3.diagnostics
        );

        // Valid refactor: same precondition, stronger postcondition.
        let valid = r#"
fn discount(price: U64, pct: U64) -> U64
    requires (pct <= 100)
    ensures (result <= price)
    ensures (result >= 0)
{
    let off: U64 = (price * pct) / 100;
    return price - off;
}
"#;
        let r4 = run_compat(spec, valid);
        assert!(!r4.has_errors(), "{:?}", r4.diagnostics);
    }

    #[test]
    fn proves_loop_invariant_and_postcondition() {
        if skip_without_z3() {
            return;
        }
        let result = verify_source(
            r#"
fn count_to(n: U64) -> U64
    ensures (result == n)
{
    let i: U64 = 0;
    while (i < n) invariant (i <= n) decreases (n - i) {
        i = i + 1;
    }
    return i;
}
"#,
        );
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }

    #[test]
    fn catches_broken_loop_invariant_entry_and_preservation() {
        if skip_without_z3() {
            return;
        }
        let bad_entry = verify_source(
            r#"
fn f(n: U64) -> U64 {
    let i: U64 = 5;
    while (i < n) invariant (i <= n) decreases (n - i) {
        i = i + 1;
    }
    return i;
}
"#,
        );
        assert!(
            bad_entry.diagnostics.iter().any(|d| d.id == "AX-PROOF-007"),
            "{:?}",
            bad_entry.diagnostics
        );

        let bad_step = verify_source(
            r#"
fn f(n: U64) -> U64 {
    let i: U64 = 0;
    while (i < n) invariant (i <= n) decreases (n - i) {
        i = i + 2;
    }
    return i;
}
"#,
        );
        assert!(
            bad_step.diagnostics.iter().any(|d| d.id == "AX-PROOF-008"),
            "{:?}",
            bad_step.diagnostics
        );
    }

    #[test]
    fn warns_on_trivial_tautological_postcondition() {
        if skip_without_z3() {
            return;
        }
        // `result >= 0` is always true for any U64 regardless of body.
        let result = verify_source("fn f(x: U64) -> U64 ensures (result >= 0) { return x; }");
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
        assert!(
            result.diagnostics.iter().any(|d| d.id == "AX-SPEC-002"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn tcb_mutation_suite_catches_all_injected_bugs() {
        if skip_without_z3() {
            return;
        }
        let mutants: &[(&str, &str)] = &[
            (
                "broken conservation of funds",
                "fn t(a: U64, b: U64, x: U64) -> U64 requires (x <= a) ensures (result + (b + x) == a + b) { return a - x + 1; }",
            ),
            (
                "missing zero-divisor guard",
                "fn d(a: I64, b: I64) -> I64 { return a / b; }",
            ),
            (
                "off-by-one index bounds",
                "fn g(b: Bytes, i: U64) -> U8 requires (i <= bytes_len(b)) { return b[i]; }",
            ),
            (
                "non-decreasing loop metric",
                "fn l(n: U64) -> U64 { let i: U64 = 0; while (i < n) decreases (n - i) { i = i; } return i; }",
            ),
            (
                "refinement violated on reassign",
                "type Pos = I64 where (self > 0); fn p() -> Pos { let x: Pos = 1; x = 0; return x; }",
            ),
            (
                "wrong clamp upper bound",
                "fn c(x: I64) -> I64 ensures (result <= 10) { if (x > 11) { return 10; } else { return x; } }",
            ),
        ];
        for (label, code) in mutants {
            let res = verify_source(code);
            assert!(
                res.has_errors(),
                "TCB mutation `{label}` escaped verifier! diagnostics: {:?}",
                res.diagnostics
            );
        }
    }

    #[test]
    fn short_circuit_and_or_guards_div_and_overflow() {
        if skip_without_z3() {
            return;
        }
        let code = r#"
fn safe_checks(a: U64, b: U64, x: U64, y: U64) -> Bool {
    if (b != 0 and a / b > 2) {
        return true;
    }
    if (x >= y and x - y > 0) {
        return true;
    }
    if (x < y or x - y == 0) {
        return false;
    }
    return true;
}
"#;
        let parsed = parse(code);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        let res = verify(
            &parsed.program,
            &typed.program,
            &typed.expr_types,
            &VerifyOptions {
                prove_overflow: true,
                ..VerifyOptions::default()
            },
        );
        assert!(!res.has_errors(), "{:?}", res.diagnostics);
    }

    #[test]
    fn callee_spec_with_disjunctive_sub_does_not_emit_spurious_overflow() {
        if skip_without_z3() {
            return;
        }
        let code = r#"
type Money = U64 where (self <= 1000000000);

fn apply_coupon(sub: Money, coupon: Money) -> Money
    ensures (coupon < sub or result == 0)
    ensures (coupon >= sub or result == sub - coupon)
{
    if (coupon >= sub) {
        return 0;
    } else {
        return sub - coupon;
    }
}

fn caller(sub: Money, coupon: Money) -> Money
    ensures (result <= sub)
{
    return apply_coupon(sub, coupon);
}
"#;
        let parsed = parse(code);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        let res = verify(
            &parsed.program,
            &typed.program,
            &typed.expr_types,
            &VerifyOptions {
                prove_overflow: true,
                ..VerifyOptions::default()
            },
        );
        assert!(!res.has_errors(), "{:?}", res.diagnostics);
    }

    #[test]
    fn struct_field_assumes_unsigned_base_bounds() {
        if skip_without_z3() {
            return;
        }
        let code = r#"
type Money = U64 where (self <= 1000000000);
type Qty = U64 where (self >= 1 and self <= 10000);

struct Order {
    unit_cents: Money,
    qty: Qty,
}

fn order_total(o: Order) -> U64
    ensures (result == o.unit_cents * o.qty)
{
    return o.unit_cents * o.qty;
}
"#;
        let parsed = parse(code);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        let res = verify(
            &parsed.program,
            &typed.program,
            &typed.expr_types,
            &VerifyOptions {
                prove_overflow: true,
                ..VerifyOptions::default()
            },
        );
        assert!(!res.has_errors(), "{:?}", res.diagnostics);
    }

    #[test]
    fn struct_invariant_proved_and_rejected() {
        if skip_without_z3() {
            return;
        }
        let ok = verify_source(
            r#"
struct Range {
    lo: U64,
    hi: U64,
} invariant (self.lo <= self.hi)

fn make_range(a: U64, b: U64) -> Range {
    if (a <= b) {
        return Range { lo: a, hi: b };
    } else {
        return Range { lo: b, hi: a };
    }
}

fn span_len(r: Range) -> U64
    ensures (result + r.lo == r.hi)
{
    return r.hi - r.lo;
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

        let bad = verify_source(
            r#"
struct Range {
    lo: U64,
    hi: U64,
} invariant (self.lo <= self.hi)

fn bad_range(a: U64, b: U64) -> Range {
    return Range { lo: a, hi: b };
}
"#,
        );
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-009"),
            "{:?}",
            bad.diagnostics
        );
    }

    #[test]
    fn result_payload_specs_proved_and_rejected() {
        if skip_without_z3() {
            return;
        }
        let ok = verify_source(
            r#"
fn safe_sub(a: U64, b: U64) -> Result[U64, Str]
    ensures (b <= a or is_err(result))
    ensures (b > a or is_ok(result))
    ensures (not is_ok(result) or unwrap_ok(result) == a - b)
{
    if (b > a) {
        return Err("underflow");
    }
    return Ok(a - b);
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

        let bad = verify_source(
            r#"
fn buggy_sub(a: U64, b: U64) -> Result[U64, Str]
    ensures (not is_ok(result) or unwrap_ok(result) == a - b)
{
    if (b > a) {
        return Err("underflow");
    }
    return Ok(a);
}
"#,
        );
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            bad.diagnostics
        );
    }

    #[test]
    fn string_literal_equality_and_distinctness() {
        if skip_without_z3() {
            return;
        }
        let ok = verify_source(
            r#"
fn lookup_rate(code: Str) -> Result[U64, Str]
    ensures (code != "US-CA" or (is_ok(result) and unwrap_ok(result) == 825))
    ensures (code != "US-OR" or (is_ok(result) and unwrap_ok(result) == 0))
    ensures ((code == "US-CA" or code == "US-OR") or is_err(result))
{
    if (code == "US-CA") {
        return Ok(825);
    } else if (code == "US-OR") {
        return Ok(0);
    } else {
        return Err("unsupported");
    }
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

        let bad = verify_source(
            r#"
fn buggy_rate(code: Str) -> Result[U64, Str]
    ensures (code != "US-CA" or (is_ok(result) and unwrap_ok(result) == 825))
{
    if (code == "US-CA") {
        return Ok(0);
    } else {
        return Err("unsupported");
    }
}
"#,
        );
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            bad.diagnostics
        );
    }

    #[test]
    fn map_array_theory_proves_membership_get_and_idempotency() {
        if skip_without_z3() {
            return;
        }
        let ok = verify_source(
            r#"
fn record_once(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (map_contains(seen, key) or is_ok(result))
    ensures (not is_ok(result) or map_contains(unwrap_ok(result), key))
    ensures (not is_ok(result) or is_some(map_get(unwrap_ok(result), key)))
    ensures (not is_ok(result) or unwrap_some(map_get(unwrap_ok(result), key)) == amount)
    ensures (not is_ok(result) or map_len(unwrap_ok(result)) == map_len(seen) + 1)
{
    if (map_contains(seen, key)) {
        return Err("duplicate");
    }
    return Ok(map_insert(seen, key, amount));
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

        let bad = verify_source(
            r#"
fn buggy_record(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (not is_ok(result) or map_contains(unwrap_ok(result), key))
{
    return Ok(seen);
}
"#,
        );
        assert!(
            bad.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            bad.diagnostics
        );
    }

    #[test]
    fn map_frame_condition_rejects_corrupting_other_entries() {
        if skip_without_z3() {
            return;
        }
        let ok = verify_source(
            r#"
fn record_exact(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (map_contains(seen, key) or is_ok(result))
    ensures (not is_ok(result) or unwrap_ok(result) == map_insert(seen, key, amount))
{
    if (map_contains(seen, key)) {
        return Err("duplicate");
    }
    return Ok(map_insert(seen, key, amount));
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);

        let corrupt = verify_source(
            r#"
fn record_corrupt(seen: Map[Str, U64], key: Str, amount: U64) -> Result[Map[Str, U64], Str]
    ensures (not map_contains(seen, key) or is_err(result))
    ensures (not is_ok(result) or unwrap_ok(result) == map_insert(seen, key, amount))
{
    if (map_contains(seen, key)) {
        return Err("duplicate");
    }
    let tampered: Map[Str, U64] = map_insert(seen, "old_refund", 0);
    return Ok(map_insert(tampered, key, amount));
}
"#,
        );
        assert!(
            corrupt.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "{:?}",
            corrupt.diagnostics
        );
    }

    #[test]
    fn soundness_probe_break_cannot_bypass_postcondition() {
        if z3_version().is_none() {
            return;
        }
        // Probe p2_break: setting x = 100 and breaking must NOT verify `result <= 10`.
        let bad_no_inv = verify_source(
            r#"
fn p2_break(flag: Bool) -> U64
    ensures (result <= 10)
{
    let x: U64 = 0;
    while (x < 10) decreases (10 - x) {
        if (flag) {
            x = 100;
            break;
        }
        x = x + 1;
    }
    return x;
}
"#,
        );
        assert!(
            bad_no_inv
                .diagnostics
                .iter()
                .any(|d| d.id == "AX-PROOF-001"),
            "break without invariant must not prove result <= 10: {:?}",
            bad_no_inv.diagnostics
        );

        // Even with invariant(x <= 10), breaking after x = 100 must fail AX-PROOF-008.
        let bad_with_inv = verify_source(
            r#"
fn p2_break_inv(flag: Bool) -> U64
    ensures (result <= 10)
{
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        if (flag) {
            x = 100;
            break;
        }
        x = x + 1;
    }
    return x;
}
"#,
        );
        assert!(
            bad_with_inv
                .diagnostics
                .iter()
                .any(|d| d.id == "AX-PROOF-008"),
            "break violating invariant must fail AX-PROOF-008: {:?}",
            bad_with_inv.diagnostics
        );

        // Valid early break that preserves invariant must pass, while NOT assuming ¬cond (x == 10).
        let valid_break = verify_source(
            r#"
fn valid_early_break(flag: Bool) -> U64
    ensures (result <= 10)
{
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        if (flag) {
            break;
        }
        x = x + 1;
    }
    return x;
}
"#,
        );
        assert!(!valid_break.has_errors(), "{:?}", valid_break.diagnostics);
    }

    #[test]
    fn soundness_probe_continue_must_preserve_invariant_and_decrease() {
        if z3_version().is_none() {
            return;
        }
        // Probe p3b_continue: continuing without decreasing must fail AX-TERM-003.
        let hangs = verify_source(
            r#"
fn p3b_continue(flag: Bool) -> U64 {
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        if (flag) {
            continue;
        }
        x = x + 1;
    }
    return x;
}
"#,
        );
        assert!(
            hangs.diagnostics.iter().any(|d| d.id == "AX-TERM-003"),
            "non-decreasing continue must fail AX-TERM-003: {:?}",
            hangs.diagnostics
        );

        // Continuing after advancing x (strictly decreasing) must pass.
        let valid = verify_source(
            r#"
fn valid_continue(flag: Bool) -> U64
    ensures (result == 10)
{
    let x: U64 = 0;
    while (x < 10)
        invariant (x <= 10)
        decreases (10 - x)
    {
        x = x + 1;
        if (flag) {
            continue;
        }
    }
    return x;
}
"#,
        );
        assert!(!valid.has_errors(), "{:?}", valid.diagnostics);
    }

    #[test]
    fn soundness_probe_recursion_and_contradictory_ensures_rejected() {
        if z3_version().is_none() {
            return;
        }
        // Probe p4_recursion: self-recursive function claiming contradictory ensures.
        let rec = verify_source(
            r#"
fn p4_rec(x: I64) -> I64
    ensures (result == x + 1)
    ensures (result == 7)
{
    return p4_rec(x);
}
"#,
        );
        assert!(
            rec.diagnostics.iter().any(|d| d.id == "AX-PROOF-010"),
            "recursive function must be rejected with AX-PROOF-010: {:?}",
            rec.diagnostics
        );

        // Mutual recursion must also be rejected.
        let mutual = verify_source(
            r#"
fn even(n: U64) -> Bool {
    if (n == 0) { return true; }
    return odd(n - 1);
}
fn odd(n: U64) -> Bool {
    if (n == 0) { return false; }
    return even(n - 1);
}
"#,
        );
        assert!(
            mutual.diagnostics.iter().any(|d| d.id == "AX-PROOF-010"),
            "mutual recursion must be rejected with AX-PROOF-010: {:?}",
            mutual.diagnostics
        );

        // Contradictory ensures on a non-recursive function must fail AX-SPEC-003.
        let contra = verify_source(
            r#"
fn impossible(x: I64) -> I64
    ensures (result > 10)
    ensures (result < 5)
{
    return x;
}
"#,
        );
        assert!(
            contra.diagnostics.iter().any(|d| d.id == "AX-SPEC-003"),
            "contradictory ensures must fail AX-SPEC-003: {:?}",
            contra.diagnostics
        );
    }

    #[test]
    fn soundness_probe_f64_rejected_in_specs_and_uninterpreted_in_body() {
        if z3_version().is_none() {
            return;
        }
        // Direct F64 in ensures must be rejected with AX-SMT-004.
        let in_spec = verify_source(
            r#"
fn bad_float_spec() -> F64
    ensures (result == 0.3)
{
    return 0.1 + 0.2;
}
"#,
        );
        assert!(
            in_spec.diagnostics.iter().any(|d| d.id == "AX-SMT-004"),
            "F64 in ensures must fail AX-SMT-004: {:?}",
            in_spec.diagnostics
        );

        // Indirect F64 comparison in body must NOT prove `0.1 + 0.2 == 0.3`.
        let indirect = verify_source(
            r#"
fn sneak_float() -> U64
    ensures (result == 1)
{
    if (0.1 + 0.2 == 0.3) {
        return 1;
    } else {
        return 2;
    }
}
"#,
        );
        assert!(
            indirect.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "F64 comparison must be uninterpreted and not prove 0.1 + 0.2 == 0.3: {:?}",
            indirect.diagnostics
        );
    }

    #[test]
    fn soundness_probe_i64_min_div_rem_neg_overflow() {
        if z3_version().is_none() {
            return;
        }
        let check_strict = |src: &str| {
            let parsed = axiom_parser::parse(src);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let typed = axiom_types::check(&parsed.program);
            assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
            verify(
                &parsed.program,
                &typed.program,
                &typed.expr_types,
                &VerifyOptions {
                    prove_overflow: true,
                    strict_termination: true,
                    require_solver: true,
                    ..VerifyOptions::default()
                },
            )
        };

        let bad_div = check_strict(
            r#"
fn div_i64(a: I64, b: I64) -> I64
    requires (b != 0)
{
    return a / b;
}
"#,
        );
        assert!(
            bad_div.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
            "I64::MIN / -1 must fail AX-PROOF-006: {:?}",
            bad_div.diagnostics
        );

        let bad_rem = check_strict(
            r#"
fn rem_i64(a: I64, b: I64) -> I64
    requires (b != 0)
{
    return a % b;
}
"#,
        );
        assert!(
            bad_rem.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
            "I64::MIN % -1 must fail AX-PROOF-006: {:?}",
            bad_rem.diagnostics
        );

        let bad_neg = check_strict(
            r#"
fn neg_i64(a: I64) -> I64 {
    return -a;
}
"#,
        );
        assert!(
            bad_neg.diagnostics.iter().any(|d| d.id == "AX-PROOF-006"),
            "-I64::MIN must fail AX-PROOF-006: {:?}",
            bad_neg.diagnostics
        );

        let safe_all = check_strict(
            r#"
fn safe_ops(a: I64, b: I64) -> I64
    requires (b != 0)
    requires (a > -9223372036854775807)
{
    let q: I64 = a / b;
    let r: I64 = a % b;
    let n: I64 = -a;
    if (q == r) { return n; }
    return q;
}
"#,
        );
        assert!(!safe_all.has_errors(), "{:?}", safe_all.diagnostics);
    }

    #[test]
    fn soundness_probe_int_to_str_before_requires_no_undeclared_utf8_len() {
        if z3_version().is_none() {
            return;
        }
        let ok = verify_source(
            r#"
fn helper(x: I64) -> I64
    requires (x >= 0)
    ensures (result == x)
{
    return x;
}

fn caller(a: I64) -> I64
    requires (a >= 0)
{
    let s: Str = int_to_str(a);
    let n: U64 = utf8_len(s);
    if (n >= 1) {
        return helper(a);
    }
    return 0;
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    }

    #[test]
    fn pure_function_congruence_proves_modular_helper_specs() {
        if z3_version().is_none() {
            return;
        }
        let ok = verify_source(
            r#"
fn cmp_u64(a: U64, b: U64) -> I64
    ensures (result == -1 or result == 0 or result == 1)
    ensures ((a == b) == (result == 0))
    ensures ((a < b) == (result == -1))
    ensures ((a > b) == (result == 1))
{
    if (a < b) { return -1; }
    else if (a > b) { return 1; }
    else { return 0; }
}

fn lemma_antisymmetric(a: U64, b: U64) -> Bool
    ensures (result == true)
{
    return cmp_u64(a, b) == -cmp_u64(b, a);
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    }

    #[test]
    fn soundness_probe_pure_call_ensures_does_not_leak_before_call() {
        if z3_version().is_none() {
            return;
        }
        // In dev mode (overflow unchecked statically), `helper(x)` assumes `x + 1 <= U64::MAX`
        // AFTER the call, NOT on an earlier branch that never calls `helper(x)`.
        let exploit = verify_source(
            r#"
fn helper(x: U64) -> U64
    ensures (result == x + 1)
{
    return x + 1;
}

fn exploit(x: U64) -> U64
    ensures (result < 18446744073709551615)
{
    if (x == 18446744073709551615) {
        return x;
    }
    let y: U64 = helper(x);
    return 0;
}
"#,
        );
        assert!(
            exploit.diagnostics.iter().any(|d| d.id == "AX-PROOF-001"),
            "callee ensures must not leak to earlier branches: {:?}",
            exploit.diagnostics
        );
    }

    #[test]
    fn match_inside_loop_preserves_arm_assignments_and_break() {
        if z3_version().is_none() {
            return;
        }
        let ok = verify_source(
            r#"
enum Step { Inc, Stop }

fn run_loop(limit: U64, s: Step) -> U64
    requires (limit <= 100)
    ensures (result <= limit)
{
    let i: U64 = 0;
    while (i < limit)
        invariant (i <= limit)
        decreases (limit - i)
    {
        match (s) {
            Step::Inc => { i = i + 1; }
            Step::Stop => { break; }
        }
    }
    return i;
}
"#,
        );
        assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    }
}
