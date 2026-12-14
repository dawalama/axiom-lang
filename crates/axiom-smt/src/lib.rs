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
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 5_000,
            file: None,
            strict_termination: false,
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
        result.diagnostics.push(Diagnostic::warning(
            "AX-SMT-001",
            "solver_unavailable",
            "Z3 was not found on PATH; refinement and contract proofs were skipped. Install Z3 to enable verification.",
        ));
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

    for f in program.functions() {
        let Some(sig) = checked.fns.get(&f.name) else {
            continue;
        };
        let mut builder = Builder::new(checked, expr_types, options, f, sig);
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

struct Builder<'a> {
    checked: &'a CheckedProgram,
    expr_types: &'a BTreeMap<NodeId, Type>,
    options: &'a VerifyOptions,
    sig: FnSig,
    body: &'a Block,
    ret_ty: Type,
    decls: Vec<String>,
    declared_sorts: HashSet<String>,
    declared_funs: HashSet<String>,
    env: HashMap<String, Term>,
    assumptions: Vec<String>,
    obligations: Vec<Obligation>,
    fresh: u64,
    assuming: HashSet<String>,
    pending: Vec<Diagnostic>,
}

impl<'a> Builder<'a> {
    fn new(
        checked: &'a CheckedProgram,
        expr_types: &'a BTreeMap<NodeId, Type>,
        options: &'a VerifyOptions,
        f: &'a FnDecl,
        sig: &FnSig,
    ) -> Self {
        Self {
            checked,
            expr_types,
            options,
            sig: sig.clone(),
            body: &f.body,
            ret_ty: sig.ret.clone(),
            decls: Vec::new(),
            declared_sorts: HashSet::new(),
            declared_funs: HashSet::new(),
            env: HashMap::new(),
            assumptions: Vec::new(),
            obligations: Vec::new(),
            fresh: 0,
            assuming: HashSet::new(),
            pending: Vec::new(),
        }
    }

    // -- setup --------------------------------------------------------------

    fn run(&mut self) {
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
            if matches!(sort, "Str" | "Bytes" | "List") {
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
            Type::F64 => "Real".to_string(),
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
                self.assume(&format!("(or (= {t} 0) (= {t} 1))"));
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
        self.assuming.remove(name);
    }

    fn predicate_goal(&mut self, predicate: &Expr, term: &Term) -> String {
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
                decreases,
                body,
            } => {
                let env_before = self.env.clone();
                let mark = self.assumptions.len();
                // Obligations inside the body must hold for an arbitrary
                // iteration, not just the first one: havoc everything the body
                // may assign before checking.
                let assigned: HashSet<String> = {
                    let mut set = HashSet::new();
                    collect_assigned(body, &mut set);
                    set
                };
                self.havoc_names(&assigned);

                let cond_term = self.translate(cond).smt;
                self.assume(&cond_term);

                let metric = decreases.as_ref().map(|metric| {
                    (
                        self.translate(metric).smt,
                        metric.id,
                        metric.span,
                        metric.to_source(),
                    )
                });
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

                self.walk_block(body);
                let env_body = self.env.clone();

                if let Some((before, node, span, source)) = &metric {
                    if let Some(metric_expr) = decreases {
                        let after = self.translate(metric_expr).smt;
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

                self.assumptions.truncate(mark);
                self.env = self.join_envs(&env_before, &env_body, &env_before);
                let cond_after = self.translate(cond).smt;
                self.assume(&neg(&cond_after));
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
                self.walk_block(body);
                let env_body = self.env.clone();
                self.assumptions.truncate(mark);
                self.env = self.join_envs(&env_before, &env_body, &env_before);
                false
            }
            StmtKind::Match { subject, arms } => {
                let subject_term = self.translate(subject);
                let mut all_return = !arms.is_empty();
                let mut assigned: HashSet<String> = HashSet::new();
                for arm in arms {
                    let env_mark = self.env.clone();
                    let amark = self.assumptions.len();
                    self.bind_pattern(&arm.pattern, &subject_term);
                    let returns = self.walk_block(&arm.body);
                    all_return = all_return && returns;
                    collect_assigned(&arm.body, &mut assigned);
                    self.assumptions.truncate(amark);
                    self.env = env_mark;
                }
                self.havoc_names(&assigned);
                all_return
            }
            StmtKind::Region { body, .. } => self.walk_block(body),
            StmtKind::Return { value } => {
                let term = self.translate(value);
                self.check_return(&term, value.id, value.span);
                true
            }
        }
    }

    fn check_return(&mut self, term: &Term, node: NodeId, span: Span) {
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
                if let Some(tag) = self.variant_tag(&subject_ty, variant) {
                    self.assume(&format!("(= {} {tag})", subject.smt));
                }
                if let Some(inner) = payload {
                    if let Pattern::Binding { name } = &**inner {
                        let payload_ty = self
                            .ctor_payload_ty(&subject_ty, variant)
                            .unwrap_or(Type::Error);
                        let sort = self.sort_of(&payload_ty);
                        let sym = self.fresh(&format!("m_{name}"));
                        self.declare_const(&sym, &sort);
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

    fn join_envs(
        &mut self,
        before: &HashMap<String, Term>,
        a: &HashMap<String, Term>,
        b: &HashMap<String, Term>,
    ) -> HashMap<String, Term> {
        let mut out = HashMap::new();
        for (name, old) in before {
            let term = match (a.get(name), b.get(name)) {
                (Some(x), Some(y)) if x.smt == y.smt => x.clone(),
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
        match &expr.kind {
            ExprKind::IntLit { value } => Term {
                smt: int_lit(*value),
                ty,
            },
            ExprKind::FloatLit { value } => Term {
                smt: real_lit(*value),
                ty: Type::F64,
            },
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
                        // A struct field of refinement type satisfies its
                        // predicate for every well-typed struct value.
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
                // Early-return path: inner is Err/None (tag 0).
                let mark = self.assumptions.len();
                self.assume(&format!("(= {} 0)", inner_term.smt));
                let err_ret = Term {
                    smt: "0".to_string(),
                    ty: self.ret_ty.clone(),
                };
                self.check_return(&err_ret, expr.id, expr.span);
                self.assumptions.truncate(mark);
                // Success path: inner is Ok/Some (tag 1), yielding unwrapped value.
                self.assume(&format!("(= {} 1)", inner_term.smt));
                let ok_term = self.opaque(&ty, "try_ok");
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
        self.declare_sort("Str");
        self.declare_fun("utf8_len", &["Str"], "Int");
        let sym = self.fresh("s");
        self.declare_const(&sym, "Str");
        // Byte length, matching `axiom_rt::utf8_len` (and `str_to_bytes`).
        let len = value.len();
        self.assume(&format!("(= (utf8_len {sym}) {len})"));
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
        let l = self.translate(left).smt;
        let r = self.translate(right).smt;
        let smt = match op {
            BinOp::Add => format!("(+ {l} {r})"),
            BinOp::Sub => format!("(- {l} {r})"),
            BinOp::Mul => format!("(* {l} {r})"),
            BinOp::Div => {
                self.obligation(
                    format!("(not (= {r} 0))"),
                    ObligationKind::DivisionByZero,
                    right.id,
                    right.span,
                    format!("{} != 0", right.to_source()),
                    "add_nonzero_guard",
                );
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
        if let Some(p) = payload {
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
        }
        let tag = self.variant_tag(ty, variant).unwrap_or(0);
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
        Term {
            smt: sym,
            ty: ty.clone(),
        }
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
            let result = self.opaque(&sig.ret, &format!("call_{name}"));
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
            self.assume_refinement(&result);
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
                        Term {
                            smt: format!("(utf8_len {})", term.smt),
                            ty: Type::U64,
                        }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "bytes_len" => {
                self.declare_fun("bytes_len", &["Bytes"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        Term {
                            smt: format!("(bytes_len {})", term.smt),
                            ty: Type::U64,
                        }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "list_len" => {
                self.declare_fun("list_len", &["List"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        Term {
                            smt: format!("(list_len {})", term.smt),
                            ty: Type::U64,
                        }
                    }
                    None => self.opaque(&ty, "len"),
                }
            }
            "map_len" => {
                self.declare_fun("map_len", &["Map"], "Int");
                match args.first() {
                    Some(arg) => {
                        let term = self.translate(arg);
                        Term {
                            smt: format!("(map_len {})", term.smt),
                            ty: Type::U64,
                        }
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

fn int_lit(value: i64) -> String {
    if value < 0 {
        format!("(- {})", value.unsigned_abs())
    } else {
        value.to_string()
    }
}

fn real_lit(value: f64) -> String {
    if !value.is_finite() {
        return "0.0".to_string();
    }
    let text = format!("{value}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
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
}
