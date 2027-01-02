//! Refinement and contract verification for Axiom.
//!
//! Verification conditions are generated from the typed AST, translated to
//! SMT-LIB2 and discharged by a `z3` subprocess (stdin/stdout, no FFI). When a
//! proof fails, the Z3 model is turned into a JSON counterexample that agents
//! can act on.

mod builtins;
mod cache;
mod compat;
mod contracts;
mod equivalence;
mod finite;
mod model;
mod session;
mod term;

pub use compat::check_compat;
pub use equivalence::{compare_verified_leaves, LeafComparison};
use model::model_to_json;
use session::Z3Session;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use term::Int;

use axiom_ast::{
    BinOp, Block, Diagnostic, Expr, FieldInit, FnDecl, NodeId, Pattern, Program, Span, Stmt,
    StmtKind, UnOp,
};
use axiom_types::{
    type_from_expr, Builtin, CheckedProgram, FnSig, IndexKind, Integer, Op, ParamInfo, Type,
};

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
    /// `AX-SMT-001` error. Enabled by default and for all CLI proof runs.
    pub require_solver: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 5_000,
            file: None,
            strict_termination: false,
            prove_overflow: false,
            require_solver: true,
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

pub fn verify(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
    options: &VerifyOptions,
) -> VerifyResult {
    verify_with_audit_proofs(program, checked, expr_types, options, None)
}

/// Shared only within one mutation audit. Only a complete, successful baseline
/// publishes proofs. Workers never add results from mutated programs.
#[derive(Default)]
pub struct AuditProofs(OnceLock<HashMap<String, FunctionProofs>>);

struct FunctionProofs {
    decls: Vec<String>,
    queries: Vec<(Vec<Arc<str>>, String)>,
}

impl FunctionProofs {
    fn proves(&self, index: usize, obligation: &Obligation) -> bool {
        self.queries
            .get(index)
            .is_some_and(|(path, goal)| *goal == obligation.goal && *path == obligation.assumptions)
    }
}

pub fn verify_with_audit_proofs(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
    options: &VerifyOptions,
    audit: Option<&AuditProofs>,
) -> VerifyResult {
    verify_in_mode(
        program,
        checked,
        expr_types,
        options,
        ProofMode::Standard(audit),
    )
}

#[derive(Clone, Copy)]
pub enum ProofMode<'a> {
    Standard(Option<&'a AuditProofs>),
    /// Run the changed function first. Stop only on a failed verification.
    Mutant {
        proofs: &'a AuditProofs,
        function: &'a str,
    },
    Contracts {
        unique: Option<&'a str>,
    },
}

pub fn verify_in_mode(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
    options: &VerifyOptions,
    mode: ProofMode<'_>,
) -> VerifyResult {
    let audit = match mode {
        ProofMode::Standard(cache) => cache,
        ProofMode::Mutant { proofs, .. } => Some(proofs),
        ProofMode::Contracts { .. } => None,
    };
    let baseline = audit.and_then(|cache| cache.0.get());
    let mut recording = audit
        .filter(|_| baseline.is_none() && matches!(mode, ProofMode::Standard(_)))
        .map(|_| HashMap::new());
    let solver = z3_version();
    let mut result = VerifyResult {
        solver: solver.clone(),
        ..VerifyResult::default()
    };
    if solver.is_none() {
        let diag = if options.require_solver || matches!(mode, ProofMode::Contracts { .. }) {
            result.failed += 1;
            Diagnostic::error(
                "AX-SMT-001",
                "solver_unavailable",
                "Z3 was not found on PATH; verification requires Z3 to discharge proof obligations.",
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

    // A rejected helper can make its callers' assumptions contradictory.
    // Establish the local verdict first, regardless of declaration order.
    let first = match mode {
        ProofMode::Mutant { function, .. } => {
            let Some(f) = program.functions().find(|f| f.name == function) else {
                result.failed += 1;
                result.diagnostics.push(Diagnostic::error(
                    "AX-SMT-005",
                    "missing_mutated_function",
                    format!("cannot find mutated function `{function}`"),
                ));
                return result;
            };
            Some(f)
        }
        _ => None,
    };
    for f in first.into_iter().chain(
        program
            .functions()
            .filter(|f| first.is_none_or(|m| m.id != f.id)),
    ) {
        let Some(sig) = checked.fns.get(&f.name) else {
            result.failed += 1;
            result.diagnostics.push(
                Diagnostic::error(
                    "AX-SMT-005",
                    "missing_type_information",
                    format!("missing signature for `{}`", f.name),
                )
                .at(f.id, f.span),
            );
            return result;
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
            continue;
        }
        let mut builder = Builder::new(
            program,
            checked,
            expr_types,
            options,
            &recursive_fns,
            f,
            sig,
        );
        builder.contracts_only = matches!(mode, ProofMode::Contracts { .. });
        builder.run();
        let previous = baseline
            .and_then(|map| map.get(&f.name))
            .filter(|proofs| proofs.decls == builder.decls);
        let (diags, proved, failed, unknown) = builder.finish(
            &mut session,
            previous,
            matches!(mode, ProofMode::Mutant { .. }),
        );
        if let Some(map) = &mut recording {
            if failed == 0 && unknown == 0 && proved == builder.obligations.len() {
                map.insert(
                    f.name.clone(),
                    FunctionProofs {
                        decls: builder.decls,
                        queries: builder
                            .obligations
                            .into_iter()
                            .map(|o| (o.assumptions, o.goal))
                            .collect(),
                    },
                );
            }
        }
        result.diagnostics.extend(diags);
        result.proved += proved;
        result.failed += failed;
        result.unknown += unknown;
        result.checks += proved + failed + unknown;
        if first.is_some_and(|m| m.id == f.id)
            && (failed != 0 || unknown != 0 || result.has_errors())
        {
            return result;
        }
    }
    if !result.has_errors() && result.failed == 0 && result.unknown == 0 {
        if let ProofMode::Contracts { unique } = mode {
            match contracts::target(program, checked, unique) {
                Err(diag) => {
                    result.failed += 1;
                    result.diagnostics.push(*diag);
                }
                Ok(Some((f, sig))) => {
                    let mut b = Builder::new(
                        program,
                        checked,
                        expr_types,
                        options,
                        &recursive_fns,
                        f,
                        sig,
                    );
                    b.check_unique(&mut session, &mut result);
                }
                Ok(None) => {}
            }
        }
        if let (Some(cache), Some(map)) = (audit, recording) {
            let _ = cache.0.set(map);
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
    Assertion,
    Variant,
    Ensures(Span),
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
            ObligationKind::Assertion => "assertion_failure",
            ObligationKind::Variant => "invalid_extraction",
            ObligationKind::Ensures(_) => "postcondition_violation",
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
    assumptions: Vec<Arc<str>>,
    goal: String,
    kind: ObligationKind,
    node: NodeId,
    span: Span,
    expected: String,
    fix: String,
    returned_helper: Option<Rc<str>>,
    /// Top-level `and` parts. The obligation itself is still one query so a
    /// proof that succeeds does not become several solver calls. On failure,
    /// report the first false part in the same counterexample.
    conjuncts: Vec<Conjunct>,
}

#[derive(Clone, Debug)]
struct Conjunct {
    returned_helper: Option<Rc<str>>,
    goal: String,
    node: NodeId,
    span: Span,
    expected: String,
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
    program: &'a Program,
    checked: &'a CheckedProgram,
    expr_types: &'a axiom_types::Core,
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
    // Diagnostic provenance only. Exact terms follow aliases, but not arithmetic
    // or a join of different results. Never use this map as a proof assumption.
    opaque_calls: HashMap<String, Rc<str>>,
    list_witnesses: Vec<String>,
    assumptions: Vec<Arc<str>>,
    entry_env: HashMap<String, Term>,
    entry_assumptions: Vec<Arc<str>>,
    obligations: Vec<Obligation>,
    diagnostics_only: bool,
    fresh: u64,
    assuming: HashSet<String>,
    contracts_only: bool,
    comparing_bodies: bool,
    comparing_contracts: bool,
    unfold_depth: usize,
    pending: Vec<Diagnostic>,
    in_spec: bool,
    in_index_predicate: bool,
    in_index_bound: bool,
    str_literals: BTreeMap<String, String>,
    loop_stack: Vec<LoopContext>,
    reported_float_specs: HashSet<NodeId>,
}

impl<'a> Builder<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        program: &'a Program,
        checked: &'a CheckedProgram,
        expr_types: &'a axiom_types::Core,
        options: &'a VerifyOptions,
        recursive_fns: &'a HashSet<String>,
        f: &'a FnDecl,
        sig: &FnSig,
    ) -> Self {
        let mut b = Self {
            program,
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
            opaque_calls: HashMap::new(),
            list_witnesses: Vec::new(),
            assumptions: Vec::new(),
            entry_env: HashMap::new(),
            entry_assumptions: Vec::new(),
            obligations: Vec::new(),
            diagnostics_only: false,
            fresh: 0,
            assuming: HashSet::new(),
            contracts_only: false,
            comparing_bodies: false,
            comparing_contracts: false,
            unfold_depth: 0,
            pending: Vec::new(),
            in_spec: false,
            in_index_predicate: false,
            in_index_bound: false,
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

    // A uniform list has a compact model even when the loop index approaches
    // U64::MAX. Only constrain independent input and loop-head values during
    // counterexample search. Derived lists retain their full semantics.
    fn suggest_uniform_list(&mut self, term: &Term) {
        if matches!(&term.ty, Type::List(inner) if **inner == Type::U64) {
            let items = self.list_items(&Type::U64);
            let array = format!("({items} {})", term.smt);
            self.list_witnesses.push(format!(
                "(= {array} ((as const (Array Int Int)) (select {array} 0)))"
            ));
        }
    }

    fn assume_inputs(&mut self) {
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
                self.suggest_uniform_list(&term);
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
    }

    fn run(&mut self) {
        self.assume_inputs();
        // Assertions can fail after reassignment, even without postconditions.
        self.entry_env = self.env.clone();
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
        self.assumptions.push(Arc::from(term));
    }

    fn assume_bounds(&mut self, term: &Term) {
        let t = term.smt.clone();
        let resolved = self.checked.resolve_named(&term.ty);
        if let Some(width) = resolved.integer() {
            for bound in Int(&t).bounds(width) {
                self.assume(&bound.render());
            }
            return;
        }
        match resolved {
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

    // Contract predicates belong on their respective side of the implication.
    fn contract_predicates(&mut self, term: &Term) -> Vec<String> {
        let mut visited = HashSet::new();
        self.contract_predicates_inner(term, &mut visited)
    }

    fn contract_predicates_inner(
        &mut self,
        term: &Term,
        visited: &mut HashSet<String>,
    ) -> Vec<String> {
        let mut predicates = Vec::new();
        let mut struct_info: Option<(String, Vec<(String, Type)>)> = None;
        let mut ty = &term.ty;
        while let Type::Named(name) = ty {
            if let Some(alias) = self.checked.aliases.get(name) {
                predicates.extend(alias.predicate.iter().cloned());
                ty = &alias.base;
            } else {
                if let Some(info) = self.checked.structs.get(name) {
                    predicates.extend(info.invariants.iter().cloned());
                    struct_info = Some((name.clone(), info.fields.clone()));
                }
                break;
            }
        }
        // Compatibility compares two contracts without inheriting facts
        // from either body or guarded expression. Put list element type
        // bounds in the common domain, independently of the clauses.
        if matches!(ty, Type::List(inner) if **inner == Type::U64) {
            self.bounded_u64_list_item(&term.smt);
        }
        let mut out: Vec<String> = predicates
            .iter()
            .map(|p| self.predicate_goal(p, term))
            .collect();
        if let Some((struct_name, fields)) = struct_info {
            if visited.insert(struct_name.clone()) {
                let base_sort = self.sort_of(&Type::Named(struct_name.clone()));
                for (field_name, field_ty) in fields {
                    let fname =
                        format!("field_{}_{}", sanitize(&struct_name), sanitize(&field_name));
                    let fsort = self.sort_of(&field_ty);
                    self.declare_fun(&fname, &[&base_sort], &fsort);
                    let field_term = Term {
                        smt: format!("({fname} {})", term.smt),
                        ty: field_ty,
                    };
                    self.assume_bounds(&field_term);
                    out.extend(self.contract_predicates_inner(&field_term, visited));
                }
                visited.remove(&struct_name);
            }
        }
        out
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
        let key = format!("predicate:{}", predicate.id);
        if !self.assuming.insert(key.clone()) {
            self.pending.push(
                Diagnostic::error(
                    "AX-PROOF-010",
                    "recursive_specification",
                    "recursive refinement or invariant dependency",
                )
                .at(predicate.id, predicate.span),
            );
            return "false".into();
        }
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
        self.assuming.remove(&key);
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
            returned_helper: None,
            conjuncts: Vec::new(),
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
                let declared = ty
                    .as_ref()
                    .map(|t| type_from_expr(self.checked, t))
                    // translate reports AX-SMT-005 if the typed initializer is missing.
                    .or_else(|| self.expr_types.get(&init.id).map(|e| e.ty.clone()))
                    .unwrap_or(Type::Error);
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
                let then_assumptions: Vec<Arc<str>> = if then_returns {
                    Vec::new()
                } else {
                    self.assumptions.drain(mark + 1..).collect()
                };

                self.assumptions.truncate(mark);
                self.env = env_before.clone();
                self.assume(&neg(&cond_term));
                let else_returns = match else_block {
                    Some(block) => self.walk_block(block),
                    None => false,
                };
                let env_else = self.env.clone();
                let else_assumptions: Vec<Arc<str>> = if else_returns {
                    Vec::new()
                } else {
                    self.assumptions.drain(mark + 1..).collect()
                };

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
                    self.assumptions.extend(else_assumptions);
                } else if !then_returns && else_returns {
                    self.assume(&cond_term);
                    self.assumptions.extend(then_assumptions);
                } else if !then_returns && !else_returns {
                    for a in then_assumptions {
                        self.assume(&format!("(=> {cond_term} {a})"));
                    }
                    let neg_cond = neg(&cond_term);
                    for a in else_assumptions {
                        self.assume(&format!("(=> {neg_cond} {a})"));
                    }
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
                    self.prove_predicate(
                        inv,
                        ObligationKind::LoopInvariantEntry,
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
                    axiom_ast::collect_assigned(body, &mut set);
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
                        self.prove_predicate(
                            inv,
                            ObligationKind::LoopInvariantPreservation,
                            "preserve_loop_invariant_in_body",
                        );
                    }
                    self.in_spec = prev_spec;

                    if let Some((before, node, span, source)) = &metric {
                        if let Some(metric_expr) = decreases {
                            self.in_spec = true;
                            let after = self.translate(metric_expr).smt;
                            self.in_spec = prev_spec;
                            // The condition runs in the program. Preserve its runtime
                            // arithmetic checks and conservative treatment of floats.
                            let still_running = self.translate(cond).smt;
                            // A path that makes the condition false has left the loop.
                            // Continue and a still-true condition must still decrease.
                            self.obligation(
                                format!("(=> {still_running} (< {after} {before}))"),
                                ObligationKind::TerminationDecrease,
                                *node,
                                *span,
                                source.clone(),
                                "decrease_metric_or_make_condition_false",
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
                // A false guard in the entry state skips the entire body, even
                // when it contains a break. Only retranslate simple comparisons
                // without calls, partial operations or side effects.
                let skipped = self.skipped_while(cond);
                let before = skipped.as_ref().map(|_| self.env.clone());
                self.havoc_names(&assigned);
                if let (Some(guard), Some(before)) = (skipped, before) {
                    for name in &assigned {
                        if let (Some(old), Some(new)) = (before.get(name), self.env.get(name)) {
                            self.assume(&format!("(=> {guard} (= {} {}))", new.smt, old.smt));
                        }
                    }
                }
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
                    axiom_ast::collect_assigned(body, &mut set);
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
                let mut continuations = Vec::new();
                let env_before = self.env.clone();
                for arm in arms {
                    let env_mark = self.env.clone();
                    let amark = self.assumptions.len();
                    let cond = self.pattern_cond(&arm.pattern, &subject_term);
                    self.bind_pattern(&arm.pattern, &subject_term);
                    let returns = self.walk_block(&arm.body);
                    all_return = all_return && returns;
                    axiom_ast::collect_assigned(&arm.body, &mut assigned);
                    if !returns {
                        fallthrough_arms.push((cond, self.env.clone()));
                        // bind_pattern includes the arm test. Nested early exits
                        // add further conditions on reaching the end of this arm.
                        // A wildcard can overlap other patterns, so retain the
                        // union of these paths, never their intersection.
                        let facts = &self.assumptions[amark..];
                        continuations.push(if facts.is_empty() {
                            "true".to_string()
                        } else {
                            format!("(and {})", facts.join(" "))
                        });
                    }
                    self.assumptions.truncate(amark);
                    self.env = env_mark;
                }
                if all_return {
                    return true;
                }
                if !continuations.is_empty() && !continuations.iter().any(|s| s == "true") {
                    self.assume(&format!("(or {})", continuations.join(" ")));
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
                        self.prove_predicate(
                            inv,
                            ObligationKind::LoopInvariantPreservation,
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
                        self.prove_predicate(
                            inv,
                            ObligationKind::LoopInvariantPreservation,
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

    fn returned_helper(&self, predicate: &Expr) -> Option<Rc<str>> {
        let result = self.env.get("result")?;
        let helper = self.opaque_calls.get(&result.smt)?;
        let mut uses_result = false;
        axiom_ast::visit::visit_expr(predicate, &mut |e| {
            uses_result |=
                matches!(&e.kind, axiom_ast::ExprKind::Ident { name } if name == "result");
        });
        uses_result.then(|| Rc::clone(helper))
    }

    /// Preserve short-circuit assumptions and keep one proof obligation.
    fn prove_predicate(&mut self, expr: &Expr, kind: ObligationKind, fix: &str) {
        let mut conjuncts = Vec::new();
        let goal = self.translate_recording(expr, Some(&mut conjuncts)).smt;
        // Body unfolding and the triviality probe use the translated facts
        // but discard nested obligations. Avoid copying their entire paths.
        if self.diagnostics_only || self.unfold_depth != 0 {
            return;
        }
        self.obligations.push(Obligation {
            assumptions: self.assumptions.clone(),
            goal,
            kind,
            node: expr.id,
            span: expr.span,
            expected: expr.to_source(),
            fix: fix.to_string(),
            returned_helper: self.returned_helper(expr),
            conjuncts: if conjuncts.len() > 1 {
                conjuncts
            } else {
                Vec::new()
            },
        });
    }

    fn check_return(&mut self, term: &Term, node: NodeId, span: Span) {
        if !self.sig.ensures.is_empty() {
            // Callers instantiate postconditions with the original arguments.
            // Keep the path assumptions and the evaluated return value, but
            // resolve parameter names in the same scope as the caller.
            let prev_spec = self.in_spec;
            self.in_spec = true;
            std::mem::swap(&mut self.env, &mut self.entry_env);
            self.env.insert("result".to_string(), term.clone());
            for ens in &self.sig.ensures.clone() {
                self.prove_predicate(
                    ens,
                    ObligationKind::Ensures(span),
                    "fix_body_or_strengthen_callee_ensures",
                );
            }
            self.env.remove("result");
            std::mem::swap(&mut self.env, &mut self.entry_env);
            self.in_spec = prev_spec;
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
                        // Values assigned in an arm survive the join, but arm-local
                        // assumptions do not. Keep the projection in the term itself.
                        let sym = if is_opt_or_res && matches!(variant.as_str(), "Ok" | "Some") {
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
                            format!("({proj} {})", subject.smt)
                        } else {
                            let fresh = self.fresh(&format!("m_{name}"));
                            self.declare_const(&fresh, &sort);
                            fresh
                        };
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

    fn skipped_while(&mut self, cond: &Expr) -> Option<String> {
        use axiom_ast::ExprKind;
        let ExprKind::Binary { op, left, right } = &cond.kind else {
            return None;
        };
        let simple = |e: &Expr| {
            matches!(e.kind, ExprKind::Ident { .. } | ExprKind::IntLit { .. })
                && self
                    .expr_types
                    .get(&e.id)
                    .is_some_and(|entry| self.checked.resolve_named(&entry.ty).is_integer())
        };
        (op.is_comparison() && simple(left) && simple(right))
            .then(|| neg(&self.translate(cond).smt))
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
                self.suggest_uniform_list(&term);
                self.assume_bounds(&term);
                self.env.insert(name.clone(), term);
            }
        }
    }

    // -- expression translation ---------------------------------------------

    fn translate(&mut self, expr: &Expr) -> Term {
        self.translate_recording(expr, None)
    }

    // Only pass the collector down the top-level conjunction. Reuse typed
    // translation so nested guards and missing semantic data behave identically.
    fn translate_recording(&mut self, expr: &Expr, parts: Option<&mut Vec<Conjunct>>) -> Term {
        let Some((ty, op)) = self
            .expr_types
            .get(&expr.id)
            .and_then(|e| Some((e.ty.clone(), e.operation(expr)?)))
        else {
            self.pending.push(
                Diagnostic::error(
                    "AX-SMT-005",
                    "missing_type_information",
                    "missing type for expression during verification",
                )
                .at(expr.id, expr.span),
            );
            return self.opaque(&Type::Error, "untyped");
        };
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
        let term = match op {
            Op::Int(value, _) => Term {
                smt: term::numeral(value),
                ty,
            },
            Op::Float(_) => self.opaque(&Type::F64, "f64_lit"),
            Op::Bool(value) => Term {
                smt: value.to_string(),
                ty,
            },
            Op::Str(value) => {
                let sym = self.string_literal(value);
                Term {
                    smt: sym,
                    ty: Type::Str,
                }
            }
            Op::Bytes(value) => {
                let sym = self.bytes_literal(value);
                Term {
                    smt: sym,
                    ty: Type::Bytes,
                }
            }
            Op::Unit => Term {
                smt: "0".to_string(),
                ty: Type::Unit,
            },
            Op::Ident(name) => match self.env.get(name).cloned() {
                Some(term) => term,
                None => self.opaque(&ty, name),
            },
            Op::Field(base, field) => {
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
                        // In all_indices the index is local. Keep its bounds
                        // with the quantified facts collected by assume_bounds.
                        if !self.in_index_predicate {
                            if let Some(width) = self.checked.resolve_named(&term.ty).integer() {
                                let bounds = Int(&term.smt).fits(width).render();
                                self.decls.push(format!("(assert {bounds})"));
                            }
                        }
                        self.assume_bounds(&term);
                        self.assume_refinement(&term);
                        term
                    }
                    _ => self.opaque(&ty, "field"),
                }
            }
            Op::Function(name, args) if self.comparing_bodies => {
                self.inline_comparison_call(name, args, ty)
            }
            Op::Function(name, args) => self.translate_call(name, args, ty),
            Op::Builtin(b, args) => self.translate_builtin(b, args, ty),
            Op::Boundary(name, args) => {
                for arg in args {
                    self.translate(arg);
                }
                let term = self.opaque(&ty, name);
                self.assume_bounds(&term);
                term
            }
            Op::Struct(name, fields) => self.translate_struct_lit(name, fields, &ty),
            Op::Constructor(_, variant, payload) => self.translate_ctor(variant, payload, &ty),
            Op::If(cond, then_value, else_value) => {
                let guard = self.translate(cond).smt;
                let yes = self.translate_guarded(&guard, then_value, None);
                let no = self.translate_guarded(&format!("(not {guard})"), else_value, None);
                Term {
                    smt: format!("(ite {guard} {yes} {no})"),
                    ty,
                }
            }
            Op::Binary(BinOp::And, width, left, right) => {
                return self.translate_binary(BinOp::And, width, left, right, &ty, parts)
            }
            Op::Binary(op, width, left, right) => {
                self.translate_binary(op, width, left, right, &ty, None)
            }
            Op::Unary(op, inner) => {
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
                        Int(&term.smt).negatable().render(),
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
            Op::Index(kind, base, index) => {
                let base_term = self.translate(base);
                let index_term = self.translate(index);
                let (function, sort) = match kind {
                    IndexKind::List => ("list_len", "List"),
                    IndexKind::Bytes => ("bytes_len", "Bytes"),
                    IndexKind::Utf8 => ("utf8_len", "Str"),
                };
                self.declare_fun(function, &[sort], "Int");
                let length = format!("({function} {})", base_term.smt);
                self.obligation(
                    format!("(< {} {length})", index_term.smt),
                    ObligationKind::IndexBounds,
                    index.id,
                    index.span,
                    format!("{} < len({})", index.to_source(), base.to_source()),
                    "add_bounds_guard",
                );
                // A free placeholder here would share one value across every
                // bound index in all_indices, even on a nonuniform list.
                let record = matches!(self.checked.resolve_named(&ty),
                    Type::Named(name) if self.checked.structs.contains_key(&name));
                if matches!(kind, IndexKind::List)
                    && (record || matches!(ty, Type::U64 | Type::Bool))
                {
                    self.list_read(&base_term, &index_term, ty)
                } else {
                    self.opaque(&ty, "index")
                }
            }
            Op::Try(inner) => {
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
            Op::Paren(inner) => return self.translate_recording(inner, parts),
        };
        if let Some(parts) = parts {
            parts.push(Conjunct {
                returned_helper: self.returned_helper(expr),
                goal: term.smt.clone(),
                node: expr.id,
                span: expr.span,
                expected: expr.to_source(),
            });
        }
        term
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

    // Obligations are checked on the selected path. Facts learned from a
    // conditional call hold only on that path, even after the expression joins.
    fn translate_guarded(
        &mut self,
        guard: &str,
        expr: &Expr,
        parts: Option<&mut Vec<Conjunct>>,
    ) -> String {
        let mark = self.assumptions.len();
        self.assume(guard);
        let result = self.translate_recording(expr, parts).smt;
        let facts = self.assumptions.split_off(mark + 1);
        self.assumptions.truncate(mark);
        // All these facts hold under the same guard. Keep it once, including
        // when this entire expression is nested under another guard.
        match facts.as_slice() {
            [] => {}
            [fact] => self.assume(&format!("(=> {guard} {fact})")),
            _ => self.assume(&format!("(=> {guard} (and {}))", facts.join(" "))),
        }
        result
    }

    fn equality_scalar(&self, ty: &Type) -> bool {
        matches!(
            self.checked.resolve_named(ty),
            Type::Bool | Type::U8 | Type::U32 | Type::U64 | Type::I64 | Type::Str | Type::Bytes
        )
    }

    // Option constructors and lookups get fresh handles. Compare tags first,
    // then compare the payloads only when both values are present.
    fn option_equality(&mut self, inner: &Type, left: &str, right: &str) -> Option<String> {
        let fields = match self.checked.resolve_named(inner) {
            Type::Named(name) => {
                let info = self.checked.structs.get(&name)?;
                if !info.fields.iter().all(|(_, ty)| self.equality_scalar(ty)) {
                    return None;
                }
                Some((name, info.fields.clone()))
            }
            ty if self.equality_scalar(&ty) => None,
            _ => return None,
        };
        let sort = self.sort_of(inner);
        let proj = format!("some_val_{}", sanitize(&sort));
        self.declare_fun("tag_of", &["Int"], "Int");
        self.declare_fun(&proj, &["Int"], &sort);
        let lhs = format!("({proj} {left})");
        let rhs = format!("({proj} {right})");
        let payloads_equal = if let Some((name, fields)) = fields {
            // Record literals have fresh handles too. Use the same projections
            // as field access, including every field of the declared record.
            let mut terms = Vec::new();
            for (field, ty) in fields {
                let key = format!("field_{}_{}", sanitize(&name), sanitize(&field));
                let field_sort = self.sort_of(&ty);
                self.declare_fun(&key, &[&sort], &field_sort);
                terms.push(format!("(= ({key} {lhs}) ({key} {rhs}))"));
            }
            if terms.is_empty() {
                "true".to_string()
            } else {
                format!("(and {})", terms.join(" "))
            }
        } else {
            format!("(= {lhs} {rhs})")
        };
        Some(format!(
            "(and (= (tag_of {left}) (tag_of {right})) (or (= (tag_of {left}) 0) {payloads_equal}))"
        ))
    }

    fn translate_binary(
        &mut self,
        op: BinOp,
        width: Option<Integer>,
        left: &Expr,
        right: &Expr,
        ty: &Type,
        mut parts: Option<&mut Vec<Conjunct>>,
    ) -> Term {
        if matches!(op, BinOp::And | BinOp::Or) {
            let l = self.translate_recording(left, parts.as_deref_mut()).smt;
            let guard = match op {
                BinOp::And => l.clone(),
                BinOp::Or => format!("(not {l})"),
                _ => unreachable!(),
            };
            let r = self.translate_guarded(&guard, right, parts);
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
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            if let Type::Option(inner) = self.checked.resolve_named(&l_term.ty) {
                if let Some(equal) = self.option_equality(&inner, &l_term.smt, &r_term.smt) {
                    return Term {
                        smt: if op == BinOp::Eq { equal } else { neg(&equal) },
                        ty: Type::Bool,
                    };
                }
            }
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
                // Quantified offsets must be valid U64 values even in specifications.
                if self.in_index_predicate
                    || self.in_index_bound
                    || (self.options.prove_overflow && !self.in_spec)
                {
                    if let Some(bounds) = width.map(|w| Int(&expr_smt).fits(w).render()) {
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
            BinOp::Div | BinOp::Mod => {
                self.obligation(
                    Int(&r).nonzero().render(),
                    ObligationKind::DivisionByZero,
                    right.id,
                    right.span,
                    format!("{} != 0", right.to_source()),
                    "add_nonzero_guard",
                );
                if self.options.prove_overflow && !self.in_spec && width == Some(Integer::I64) {
                    self.obligation(
                        Int(&l).signed_division_fits(Int(&r)).render(),
                        ObligationKind::ArithmeticOverflow,
                        left.id,
                        left.span.merge(right.span),
                        format!(
                            "{} {op} {} within I64 bounds",
                            left.to_source(),
                            right.to_source()
                        ),
                        "add_overflow_guard_or_narrow_input_type",
                    );
                }
                if op == BinOp::Mod {
                    format!("(mod {l} {r})")
                } else {
                    // Euclidean division theorem: a = b*q + r with 0 <= r < |b|,
                    // hence q*b <= a whenever b != 0.
                    self.assume(&format!(
                        "(=> (not (= {r} 0)) (<= (* (div {l} {r}) {r}) {l}))"
                    ));
                    format!("(div {l} {r})")
                }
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
            // Compatibility compares two independently translated predicates.
            // Match option constructors by their inputs, never allocation order.
            let sym = match (self.comparing_contracts, variant, &payload_term) {
                (true, "Some", Some(value)) => {
                    let sort = self.sort_of(&value.ty);
                    let ctor = format!("compat_some_{}", sanitize(&sort));
                    self.declare_fun(&ctor, &[&sort], "Int");
                    format!("({ctor} {})", value.smt)
                }
                (true, "None", None) => {
                    self.declare_const("compat_none", "Int");
                    "compat_none".into()
                }
                _ => {
                    let sym = self.fresh(&format!("ctor_{variant}"));
                    self.declare_const(&sym, "Int");
                    sym
                }
            };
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
        // Equal flat record literals must remain interchangeable as arguments
        // to pure functions such as map_insert. Use declaration order even when
        // the source writes fields in a different order.
        if !field_infos.is_empty() && field_infos.iter().all(|(_, ty)| self.equality_scalar(ty)) {
            let ctor = format!("record_{}", sanitize(name));
            let mut sorts = Vec::new();
            let mut args = Vec::new();
            for (field, field_ty) in &field_infos {
                sorts.push(self.sort_of(field_ty));
                let proj = format!("field_{}_{}", sanitize(name), sanitize(field));
                args.push(format!("({proj} {sym})"));
            }
            let refs: Vec<_> = sorts.iter().map(String::as_str).collect();
            self.declare_fun(&ctor, &refs, &sort);
            self.assume(&format!("(= {sym} ({ctor} {}))", args.join(" ")));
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

    fn translate_call(&mut self, name: &str, args: &[Expr], ty: Type) -> Term {
        let name = name.to_owned();
        if let Some(sig) = self.checked.fns.get(&name).cloned() {
            let arg_terms: Vec<Term> = args.iter().map(|arg| self.translate(arg)).collect();
            if self.recursive_fns.contains(&name) {
                return self.opaque(&ty, "recursive");
            }
            let prev_spec = self.in_spec;
            self.in_spec = true;
            for req in &sig.requires {
                let saved = self.override_callee_params(&sig, &arg_terms);
                self.prove_predicate(
                    req,
                    ObligationKind::Precondition,
                    "add_guard_or_narrow_input_type",
                );
                self.restore_env(saved);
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
                            let (node, span) = (args[value_index].id, args[value_index].span);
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
                let mut used_body = false;
                // Path-scoped SMT body unfolding for small, loop-free pure helpers
                // (e.g. enum-to-int lookup tables, predicate helpers, small guards).
                if is_pure
                    && !self.contracts_only
                    && self.unfold_depth < 3
                    && !matches!(self.checked.resolve_named(&sig.ret), Type::F64)
                {
                    let unfold_key = format!("unfold:{}", result.smt);
                    if self.assuming.insert(unfold_key.clone()) {
                        if let Some(callee_fn) = self.program.functions().find(|f| f.name == name) {
                            let mut budget = 24usize;
                            // Expression bodies already export their exact value as a generated
                            // postcondition. Expanding the body again duplicates the entire call tree.
                            let expression_body = matches!(callee_fn.body.stmts.as_slice(),
                                [stmt] if stmt.span == callee_fn.body.span && !sig.ensures.is_empty());
                            if !expression_body
                                && is_unfoldable_stmts(&callee_fn.body.stmts, &mut budget)
                            {
                                let prev_spec = self.in_spec;
                                let obl_mark = self.obligations.len();
                                self.in_spec = true;
                                self.unfold_depth += 1;
                                let saved = self.override_callee_params(&sig, &arg_terms);
                                let unfolded = self.unfold_stmts(&callee_fn.body.stmts);
                                self.restore_env(saved);
                                self.unfold_depth -= 1;
                                self.in_spec = prev_spec;
                                self.obligations.truncate(obl_mark);
                                if let Some(body_smt) = unfolded {
                                    used_body = true;
                                    self.assume(&format!("(= {} {body_smt})", result.smt));
                                }
                            }
                        }
                        self.assuming.remove(&unfold_key);
                    }
                }
                if !self.in_spec && !used_body {
                    self.opaque_calls.insert(result.smt.clone(), Rc::from(name));
                }
            }
            return result;
        }

        self.pending.push(Diagnostic::error(
            "AX-SMT-005",
            "missing_signature",
            format!("missing signature for {name}"),
        ));
        self.opaque(&ty, "invalid")
    }

    fn unfold_stmts(&mut self, stmts: &[Stmt]) -> Option<String> {
        let first = stmts.first()?;
        match &first.kind {
            StmtKind::Return { value } => Some(self.translate(value).smt),
            StmtKind::Let { name, init, .. } => {
                let term = self.translate(init);
                let prev = self.env.insert(name.clone(), term);
                let rest = self.unfold_stmts(&stmts[1..]);
                match prev {
                    Some(old) => {
                        self.env.insert(name.clone(), old);
                    }
                    None => {
                        self.env.remove(name);
                    }
                }
                rest
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let cond_smt = self.translate(cond).smt;
                let then_smt = self.unfold_stmts(&then_block.stmts)?;
                let else_smt = match else_block {
                    Some(eb) => self.unfold_stmts(&eb.stmts)?,
                    None => self.unfold_stmts(&stmts[1..])?,
                };
                Some(format!("(ite {cond_smt} {then_smt} {else_smt})"))
            }
            StmtKind::Match { subject, arms } => {
                let subj = self.translate(subject);
                let mut iter = arms.iter().rev();
                let last = iter.next()?;
                let mut acc = self.unfold_stmts(&last.body.stmts)?;
                for arm in iter {
                    let cond = self.pattern_cond(&arm.pattern, &subj)?;
                    let body = self.unfold_stmts(&arm.body.stmts)?;
                    acc = format!("(ite {cond} {body} {acc})");
                }
                Some(acc)
            }
            _ => None,
        }
    }

    // -- discharging --------------------------------------------------------

    // A changed guard or increment can break an invariant on a short list,
    // while the overflow check alone may require a model near U64::MAX.
    // Search for a violation on the same path with the arithmetic in bounds.
    // Only a counterexample transfers. A miss leaves every goal outstanding.
    fn loop_counterexample(&self, index: usize) -> Result<Option<Diagnostic>, String> {
        let arithmetic = &self.obligations[index];
        if !arithmetic
            .assumptions
            .iter()
            .any(|a| a.contains("(forall ((all_index!"))
        {
            return Ok(None);
        }
        let Some(inv) = self.obligations[index + 1..]
            .iter()
            .take_while(|o| o.assumptions.starts_with(&arithmetic.assumptions))
            .find(|o| o.kind == ObligationKind::LoopInvariantPreservation)
        else {
            return Ok(None);
        };
        let mut probe = inv.clone();
        probe.assumptions.push(arithmetic.goal.clone().into());
        let mut inputs = None;
        let (output, part) = Z3Session::recover_counterexample(
            self.options.timeout_ms,
            &self.decls,
            &probe,
            |session| {
                inputs = self.model_inputs(session)?;
                Ok(())
            },
        )?;
        let Outcome::Failed(mut model) = Self::interpret_query(Ok(output)) else {
            return Ok(None);
        };
        decode_enum_tags(&mut model, &self.sig, self.checked);
        let mut diagnostic = make_diagnostic(
            inv,
            part.map(|i| &inv.conjuncts[i]),
            model,
            self.options.file.clone(),
        );
        diagnostic.counterexample_inputs = inputs;
        Ok(Some(diagnostic))
    }

    fn finish(
        &self,
        session: &mut Z3Session,
        baseline: Option<&FunctionProofs>,
        mutant: bool,
    ) -> (Vec<Diagnostic>, usize, usize, usize) {
        let mut diagnostics = self.pending.clone();
        let (mut proved, mut failed, mut unknown) = (0usize, 0usize, 0usize);

        // Vacuity check: ensure the function's preconditions and parameter
        // refinements are satisfiable (not contradictory).
        if !self.entry_assumptions.is_empty() {
            let entry = format!("(and {})", self.entry_assumptions.join(" "));
            match session.check_sat(&self.decls, &entry) {
                Ok(true) => {}
                Err(err) => {
                    unknown += 1;
                    diagnostics.push(
                        Diagnostic::error("AX-SMT-003", "solver_error", err)
                            .at(self.sig.decl_id, self.fn_span),
                    );
                }
                Ok(false) => {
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
                self.program,
                self.checked,
                self.expr_types,
                self.options,
                self.recursive_fns,
                &dummy_fn,
                &self.sig,
            );
            triv_b.contracts_only = self.contracts_only;
            triv_b.in_spec = true;
            triv_b.diagnostics_only = true;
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
            // Try empty lists before asking Z3 for a quantified model.
            // Only SAT transfers from this restricted query.
            let mut check_contract = |predicate: &str| {
                let query = format!("(and {assumptions} {predicate})");
                if !triv_b.list_witnesses.is_empty() && query.contains("(forall ") {
                    let probe = format!("(and {query} {})", triv_b.list_witnesses.join(" "));
                    if session.check_sat(&triv_b.decls, &probe)? {
                        return Ok(true);
                    }
                }
                session.check_sat(&triv_b.decls, &query)
            };
            // Check postcondition satisfiability: reject contradictory `ensures`.
            match check_contract(&goal) {
                Ok(true) => {}
                Err(err) => {
                    unknown += 1;
                    diagnostics.push(
                        Diagnostic::error("AX-SMT-003", "solver_error", err)
                            .at(self.sig.decl_id, self.fn_span),
                    );
                }
                Ok(false) => {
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
            match check_contract(&format!("(not {goal})")) {
                Err(err) => {
                    unknown += 1;
                    diagnostics.push(
                        Diagnostic::error("AX-SMT-003", "solver_error", err)
                            .at(self.sig.decl_id, self.fn_span),
                    );
                }
                Ok(true) => {}
                Ok(false) => {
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

        // A literal precondition can recur on many paths. Share only a proof
        // obtained with no assumptions. Even a false constant may occur on
        // an unreachable path, so leave those checks in their original scope.
        let mut literals = BTreeMap::new();
        for obligation in &self.obligations {
            if obligation.kind == ObligationKind::Precondition
                && obligation
                    .goal
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b" ()<>=+-*".contains(&b))
            {
                *literals.entry(obligation.goal.as_str()).or_insert(0usize) += 1;
            }
        }
        let mut shared = HashSet::new();
        for (goal, count) in literals {
            if count < 2 {
                continue;
            }
            match session.check_sat(&[], &format!("(not {goal})")) {
                Ok(false) => {
                    shared.insert(goal);
                }
                Ok(true) => {}
                Err(err) => {
                    unknown += 1;
                    diagnostics.push(Diagnostic::error("AX-SMT-003", "solver_error", err));
                }
            }
        }
        let mut proofs = cache::Proofs::default();
        let mut previous: &[Arc<str>] = &[];
        let mut started = false;
        let witness = format!("(and true {})", self.list_witnesses.join(" "));

        for (index, obligation) in self.obligations.iter().enumerate() {
            // The position is only a lookup hint. Compare the complete SMT
            // input by content, including the ordered path, before reuse.
            // Keep the last actually submitted path as the solver stack.
            if baseline.is_some_and(|proofs| proofs.proves(index, obligation)) {
                proved += 1;
                continue;
            }
            if obligation.kind == ObligationKind::Precondition
                && shared.contains(obligation.goal.as_str())
            {
                proved += 1;
                continue;
            }
            if mutant && obligation.kind == ObligationKind::ArithmeticOverflow {
                match self.loop_counterexample(index) {
                    Ok(Some(diagnostic)) => {
                        failed += 1;
                        diagnostics.push(diagnostic);
                        break;
                    }
                    Ok(None) => {}
                    Err(reason) => {
                        unknown += 1;
                        diagnostics.push(
                            Diagnostic::error("AX-SMT-003", "solver_error", reason)
                                .at(obligation.node, obligation.span),
                        );
                        break;
                    }
                }
            }
            if proofs.contains(&obligation.assumptions, &obligation.goal) {
                proved += 1;
                continue;
            }
            let mut inputs = None;
            let output = session.check_obligation(
                &self.decls,
                started.then_some(previous),
                obligation,
                // Overflow can force a huge loop index. After a failure Z3
                // can keep choosing that index on subsequent paths.
                ((obligation.kind == ObligationKind::ArithmeticOverflow || failed > 0)
                    && !self.list_witnesses.is_empty()
                    && obligation
                        .assumptions
                        .iter()
                        .any(|a| a.contains("(forall ")))
                .then_some(witness.as_str()),
                |session| {
                    inputs = self.model_inputs(session)?;
                    Ok(())
                },
            );
            let mut part = None;
            let output = output.map(|(output, index)| {
                part = index.map(|i| &obligation.conjuncts[i]);
                output
            });
            started = true;
            previous = &obligation.assumptions;
            match Self::interpret_query(output) {
                Outcome::Proved => {
                    proofs.record(&obligation.assumptions, &obligation.goal);
                    proved += 1;
                }
                Outcome::Failed(mut model) => {
                    failed += 1;
                    decode_enum_tags(&mut model, &self.sig, self.checked);
                    let mut diagnostic =
                        make_diagnostic(obligation, part, model, self.options.file.clone());
                    diagnostic.counterexample_inputs = inputs;
                    diagnostics.push(diagnostic);
                    // A counterexample rejects this mutant. Never record skipped
                    // goals as proved, or discard diagnostics already collected.
                    if mutant {
                        break;
                    }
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
        if started {
            if let Err(err) = session.end_paths(previous.len()) {
                unknown += 1;
                diagnostics.push(Diagnostic::error("AX-SMT-003", "solver_error", err));
            }
        }
        (diagnostics, proved, failed, unknown)
    }

    fn interpret_query(output: Result<String, String>) -> Outcome {
        match output {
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

fn decode_enum_tags(model: &mut serde_json::Value, sig: &FnSig, checked: &CheckedProgram) {
    let Some(map) = model.as_object_mut() else {
        return;
    };
    let mut enum_for_key: HashMap<String, String> = HashMap::new();
    for (param_name, param_ty) in sig.value_params() {
        if let Type::Named(enum_name) = checked.resolve_named(param_ty) {
            if checked.enums.contains_key(&enum_name) {
                enum_for_key.insert(param_name.to_string(), enum_name);
            }
        }
    }
    for (struct_name, info) in &checked.structs {
        for (field_name, field_ty) in &info.fields {
            if let Type::Named(enum_name) = checked.resolve_named(field_ty) {
                if checked.enums.contains_key(&enum_name) {
                    enum_for_key.insert(format!("{struct_name}.{field_name}"), enum_name);
                }
            }
        }
    }
    for (key, val) in map.iter_mut() {
        if let Some(tag) = val.as_i64().and_then(|n| usize::try_from(n).ok()) {
            if let Some(enum_name) = enum_for_key.get(key) {
                if let Some(info) = checked.enums.get(enum_name) {
                    if let Some((variant, _)) = info.variants.get(tag) {
                        *val = serde_json::Value::String(format!("{enum_name}::{variant}"));
                    }
                }
            }
        }
    }
}

fn make_diagnostic(
    obligation: &Obligation,
    part: Option<&Conjunct>,
    model: serde_json::Value,
    file: Option<String>,
) -> Diagnostic {
    let (node, span, expected) = match part {
        Some(p) => (p.node, p.span, &p.expected),
        None => (obligation.node, obligation.span, &obligation.expected),
    };
    let (id, message) = match obligation.kind {
        ObligationKind::Ensures(exit) => (
            "AX-PROOF-001",
            format!(
                "Cannot prove postcondition `{expected}` for the return at line {}, column {}.",
                exit.line, exit.column
            ),
        ),
        ObligationKind::Precondition => (
            "AX-PROOF-002",
            format!(
                "Cannot prove precondition `{}` required by the callee.",
                expected
            ),
        ),
        ObligationKind::DivisionByZero => (
            "AX-PROOF-003",
            format!(
                "Cannot prove divisor is non-zero: `{}`.",
                expected
            ),
        ),
        ObligationKind::Refinement => (
            "AX-PROOF-004",
            format!(
                "Cannot prove refinement predicate `{}`.",
                expected
            ),
        ),
        ObligationKind::TerminationBound => (
            "AX-TERM-002",
            format!(
                "Cannot prove termination metric `{}` is non-negative.",
                expected
            ),
        ),
        ObligationKind::TerminationDecrease => (
            "AX-TERM-003",
            format!(
                "Cannot prove termination metric `{}` strictly decreases while the loop condition remains true.",
                expected
            ),
        ),
        ObligationKind::IndexBounds => (
            "AX-PROOF-005",
            format!(
                "Cannot prove index is in bounds: `{}`.",
                expected
            ),
        ),
        ObligationKind::ArithmeticOverflow => (
            "AX-PROOF-006",
            format!(
                "Cannot prove arithmetic does not overflow: `{}`.",
                expected
            ),
        ),
        ObligationKind::LoopInvariantEntry => (
            "AX-PROOF-007",
            format!(
                "Cannot prove loop invariant `{}` holds on loop entry.",
                expected
            ),
        ),
        ObligationKind::LoopInvariantPreservation => (
            "AX-PROOF-008",
            format!(
                "Cannot prove loop invariant `{}` is preserved by the loop body.",
                expected
            ),
        ),
        ObligationKind::Assertion => (
            "AX-PROOF-011",
            format!("Cannot prove assertion `{}`.", expected),
        ),
        ObligationKind::Variant => (
            "AX-PROOF-012",
            format!("Cannot prove `{}` before extraction.", expected),
        ),
        ObligationKind::StructInvariant => (
            "AX-PROOF-009",
            format!("Cannot prove struct invariant `{}`.", expected),
        ),
    };
    let mut message = message;
    if let ObligationKind::Ensures(_) = obligation.kind {
        let helper = match part {
            Some(p) => &p.returned_helper,
            None => &obligation.returned_helper,
        };
        if let Some(name) = helper {
            message.push_str(&format!(
                " This return uses the result of `{name}`. Check whether `{name}` computes the required value and whether its `ensures` clauses guarantee it."
            ));
        }
    }
    let mut diagnostic = Diagnostic::error(id, obligation.kind.category(), message)
        .at(node, span)
        .with_predicate(expected.clone())
        .with_counterexample(model)
        .with_fix_kind(obligation.fix.clone());
    diagnostic.file = file;
    diagnostic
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
        f.visit_exprs(&mut |expr| {
            if let Some(name) = expr.callee_name() {
                callees.insert(name.to_owned());
            }
        });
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

fn is_unfoldable_stmts(stmts: &[Stmt], budget: &mut usize) -> bool {
    let Some(first) = stmts.first() else {
        return false;
    };
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    match &first.kind {
        StmtKind::Return { value } => is_unfoldable_expr(value),
        StmtKind::Let { init, .. } => {
            is_unfoldable_expr(init) && is_unfoldable_stmts(&stmts[1..], budget)
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            if !is_unfoldable_expr(cond) || !is_unfoldable_stmts(&then_block.stmts, budget) {
                return false;
            }
            match else_block {
                Some(eb) => is_unfoldable_stmts(&eb.stmts, budget),
                None => is_unfoldable_stmts(&stmts[1..], budget),
            }
        }
        StmtKind::Match { subject, arms } => {
            if arms.is_empty() || !is_unfoldable_expr(subject) {
                return false;
            }
            arms.iter().all(|arm| {
                matches!(
                    arm.pattern,
                    Pattern::Wildcard
                        | Pattern::BoolLit { .. }
                        | Pattern::IntLit { .. }
                        | Pattern::Variant { payload: None, .. }
                ) && is_unfoldable_stmts(&arm.body.stmts, budget)
            })
        }
        _ => false,
    }
}

fn is_unfoldable_expr(expr: &Expr) -> bool {
    let mut ok = true;
    axiom_ast::visit::visit_expr(expr, &mut |e| {
        if matches!(
            e.kind,
            axiom_ast::ExprKind::Try { .. } | axiom_ast::ExprKind::FloatLit { .. }
        ) {
            ok = false;
        }
    });
    ok
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests;
