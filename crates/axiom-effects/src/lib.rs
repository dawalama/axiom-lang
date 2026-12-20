//! Capability and region checking for Axiom.
//!
//! * A function may only perform an effect (I/O, logging, network, ...) if it
//!   holds the matching capability parameter. Functions without capabilities
//!   are provably pure.
//! * Region names referenced by `own[r]` / `borrow[r]` must be in scope, and a
//!   borrow tied to a locally-created region may never escape the function.

use std::collections::{HashMap, HashSet};

use axiom_ast::{
    Block, Diagnostic, Expr, Item, NodeId, Program, Span, Stmt, StmtKind, TypeExpr, TypeKind,
};
use axiom_types::{builtin_capability, type_from_expr, CheckedProgram, ParamInfo, Type};

pub struct EffectResult {
    pub diagnostics: Vec<Diagnostic>,
}

impl EffectResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| matches!(d.severity, axiom_ast::Severity::Error))
    }
}

pub fn check(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
) -> EffectResult {
    let mut diagnostics = Vec::new();

    // Type predicates run without any ambient capabilities or regions.
    for item in &program.items {
        let (name, predicates) = match item {
            Item::Struct(s) => (&s.name, s.invariants.as_slice()),
            Item::TypeAlias(t) => (&t.name, t.predicate.as_slice()),
            _ => continue,
        };
        let mut walker = Walker {
            checked,
            expr_types,
            fn_name: name.clone(),
            held_caps: vec![],
            regions: vec![],
            local_regions: vec![],
            vars: HashMap::new(),
            diagnostics: &mut diagnostics,
        };
        for pred in predicates {
            walker.walk_expr(pred);
        }
    }

    for item in &program.items {
        match item {
            Item::Struct(s) => {
                for field in &s.fields {
                    check_type_regions(&field.ty, &[], &mut diagnostics);
                }
            }
            Item::Enum(e) => {
                for variant in &e.variants {
                    if let Some(payload) = &variant.payload {
                        check_type_regions(payload, &[], &mut diagnostics);
                    }
                }
            }
            Item::TypeAlias(t) => check_type_regions(&t.base, &[], &mut diagnostics),
            Item::Fn(_) => {}
        }
    }

    for f in program.functions() {
        let Some(sig) = checked.fns.get(&f.name) else {
            continue;
        };
        let held_caps = sig.caps.clone();
        let regions = sig.regions.clone();
        let mut vars: HashMap<String, Type> = HashMap::new();
        for param in &sig.params {
            if let ParamInfo::Value { name, ty } = param {
                vars.insert(name.clone(), ty.clone());
            }
        }

        // Signature types may only reference declared region parameters.
        for param in &f.params {
            if let axiom_ast::Param::Value { ty, .. } = param {
                check_type_regions(ty, &regions, &mut diagnostics);
            }
        }
        check_type_regions(&f.ret, &regions, &mut diagnostics);

        let mut walker = Walker {
            checked,
            expr_types,
            fn_name: f.name.clone(),
            held_caps: vec![],
            regions,
            local_regions: Vec::new(),
            vars,
            diagnostics: &mut diagnostics,
        };
        for pred in f.requires.iter().chain(&f.ensures) {
            walker.walk_expr(pred);
        }
        walker.held_caps = held_caps;
        walker.walk_block(&f.body);
    }

    EffectResult { diagnostics }
}

fn check_type_regions(t: &TypeExpr, regions: &[String], diagnostics: &mut Vec<Diagnostic>) {
    match &t.kind {
        TypeKind::Name { .. } => {}
        TypeKind::List { elem } | TypeKind::Option { elem } => {
            check_type_regions(elem, regions, diagnostics)
        }
        TypeKind::Map { key, value } => {
            check_type_regions(key, regions, diagnostics);
            check_type_regions(value, regions, diagnostics);
        }
        TypeKind::Result { ok, err } => {
            check_type_regions(ok, regions, diagnostics);
            check_type_regions(err, regions, diagnostics);
        }
        TypeKind::Own { region, inner } | TypeKind::Borrow { region, inner } => {
            if !regions.contains(region) {
                diagnostics.push(
                    Diagnostic::error(
                        "AX-REGION-001",
                        "region_error",
                        format!(
                            "region `{region}` is not in scope here; declare it as a function parameter (`region {region}`) or an enclosing `region {region} {{ ... }}` block"
                        ),
                    )
                    .at(t.id, t.span),
                );
            }
            check_type_regions(inner, regions, diagnostics);
        }
    }
}

struct Walker<'a> {
    checked: &'a CheckedProgram,
    expr_types: &'a axiom_types::Core,
    fn_name: String,
    held_caps: Vec<String>,
    regions: Vec<String>,
    local_regions: Vec<String>,
    vars: HashMap<String, Type>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Walker<'_> {
    fn error(&mut self, id: &str, message: impl Into<String>, node: NodeId, span: Span) {
        self.diagnostics
            .push(Diagnostic::error(id, "effect_error", message).at(node, span));
    }

    fn walk_block(&mut self, block: &Block) {
        let before: HashSet<String> = self.vars.keys().cloned().collect();
        for stmt in &block.stmts {
            self.walk_stmt(stmt);
        }
        self.vars.retain(|name, _| before.contains(name));
    }

    fn walk_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Let { name, ty, init } => {
                let declared = if let Some(t) = ty {
                    check_type_regions(t, &self.regions, self.diagnostics);
                    type_from_expr(self.checked, t)
                } else if let Some(info) = self.expr_types.get(&init.id) {
                    info.ty.clone()
                } else {
                    self.error(
                        "AX-TYPE-010",
                        "missing type for local initializer",
                        init.id,
                        init.span,
                    );
                    Type::Error
                };
                self.vars.insert(name.clone(), declared);
                self.walk_expr(init);
            }
            StmtKind::Assign { name, value } => {
                if let Some(value_ty) = self.expr_types.get(&value.id).map(|e| e.ty.clone()) {
                    let mut from_value = HashSet::new();
                    local_region_uses(&value_ty, &self.local_regions, &mut from_value);
                    if !from_value.is_empty() {
                        let target_ty = self.vars.get(name).cloned().unwrap_or(Type::Error);
                        let mut from_target = HashSet::new();
                        local_region_uses(&target_ty, &self.local_regions, &mut from_target);
                        let escaped: Vec<String> =
                            from_value.difference(&from_target).cloned().collect();
                        if let Some(region) = escaped.first() {
                            self.error(
                                "AX-REGION-002",
                                format!(
                                    "cannot assign a value borrowed from local region `{region}` to `{name}`; the arena is freed when the region block exits"
                                ),
                                value.id,
                                value.span,
                            );
                        }
                    }
                }
                self.walk_expr(value);
            }
            StmtKind::ExprStmt { expr } => self.walk_expr(expr),
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.walk_expr(cond);
                self.walk_block(then_block);
                if let Some(block) = else_block {
                    self.walk_block(block);
                }
            }
            StmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                self.walk_expr(cond);
                let saved = std::mem::take(&mut self.held_caps);
                for inv in invariants {
                    self.walk_expr(inv);
                }
                if let Some(metric) = decreases {
                    self.walk_expr(metric);
                }
                self.held_caps = saved;
                self.walk_block(body);
            }
            StmtKind::For { iter, body, .. } => {
                self.walk_expr(iter);
                self.walk_block(body);
            }
            StmtKind::Match { subject, arms } => {
                self.walk_expr(subject);
                for arm in arms {
                    self.walk_block(&arm.body);
                }
            }
            StmtKind::Region { name, body } => {
                self.regions.push(name.clone());
                self.local_regions.push(name.clone());
                self.walk_block(body);
                self.local_regions.pop();
                self.regions.pop();
            }
            StmtKind::Return { value } => {
                if let Some(ty) = self.expr_types.get(&value.id).map(|e| e.ty.clone()) {
                    let mut uses = HashSet::new();
                    local_region_uses(&ty, &self.local_regions, &mut uses);
                    if let Some(region) = uses.iter().next() {
                        self.error(
                            "AX-REGION-002",
                            format!(
                                "cannot return a value borrowed from local region `{region}`; the arena is freed when the region block exits"
                            ),
                            value.id,
                            value.span,
                        );
                    }
                }
                self.walk_expr(value);
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn walk_expr(&mut self, expr: &Expr) {
        axiom_ast::visit::visit_expr(expr, &mut |e| {
            if let Some(name) = e.callee_name() {
                self.check_call(name, e);
            }
        });
    }

    fn check_call(&mut self, name: &str, call: &Expr) {
        if let Some(sig) = self.checked.fns.get(name) {
            for cap in &sig.caps {
                if !self.held_caps.contains(cap) {
                    self.error(
                        "AX-CAP-001",
                        format!(
                            "function `{}` calls `{name}`, which requires capability `{cap}`, but `{}` does not hold it",
                            self.fn_name, self.fn_name
                        ),
                        call.id,
                        call.span,
                    );
                }
            }
            for region in &sig.regions {
                if !self.regions.contains(region) {
                    self.error(
                        "AX-REGION-003",
                        format!(
                            "function `{name}` requires region `{region}`, which is not in scope in `{}`",
                            self.fn_name
                        ),
                        call.id,
                        call.span,
                    );
                }
            }
        } else if let Some(cap) = builtin_capability(name) {
            if !self.held_caps.contains(&cap.to_string()) {
                self.error(
                    "AX-CAP-002",
                    format!(
                        "builtin `{name}` requires capability `{cap}`, but `{}` does not hold it",
                        self.fn_name
                    ),
                    call.id,
                    call.span,
                );
            }
        }
    }
}

fn local_region_uses(ty: &Type, local_regions: &[String], out: &mut HashSet<String>) {
    match ty {
        Type::Borrow { region, inner } | Type::Own { region, inner } => {
            if local_regions.contains(region) {
                out.insert(region.clone());
            }
            local_region_uses(inner, local_regions, out);
        }
        Type::List(inner) | Type::Option(inner) => local_region_uses(inner, local_regions, out),
        Type::Map(k, v) => {
            local_region_uses(k, local_regions, out);
            local_region_uses(v, local_regions, out);
        }
        Type::Result(ok, err) => {
            local_region_uses(ok, local_regions, out);
            local_region_uses(err, local_regions, out);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_parser::parse;

    fn run(source: &str) -> Vec<Diagnostic> {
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
        check(&parsed.program, &typed.program, &typed.expr_types).diagnostics
    }

    #[test]
    fn specs_never_inherit_capabilities() {
        let diags = run(r#"
type T = U64 where (self <= random_u64());
struct S { x: U64, } invariant (self.x <= random_u64())
fn draw(cap rng: Random) -> U64 { return random_u64(); }
fn f(cap rng: Random) -> U64 requires (draw() > 0) ensures (result <= random_u64()) {
    while (false) invariant (random_u64() > 0) decreases (random_u64()) { }
    return draw();
}"#);
        assert_eq!(diags.len(), 6, "{diags:?}");
        assert!(diags.iter().all(|d| d.id.starts_with("AX-CAP-")));
    }

    #[test]
    fn rejects_logging_without_capability() {
        let diags = run("fn pure_fn() -> Unit { log(\"hi\"); return (); }");
        assert!(diags.iter().any(|d| d.id == "AX-CAP-002"), "{diags:?}");
    }

    #[test]
    fn accepts_logging_with_capability() {
        let diags = run("fn noisy(cap log: Logger) -> Unit { log(\"hi\"); return (); }");
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn rejects_calling_impure_function_from_pure_one() {
        let diags = run(r#"
fn noisy(cap log: Logger) -> Unit { log("hi"); return (); }
fn pure_fn() -> Unit { noisy(); return (); }
"#);
        assert!(diags.iter().any(|d| d.id == "AX-CAP-001"), "{diags:?}");
    }

    #[test]
    fn accepts_capability_forwarding() {
        let diags = run(r#"
fn noisy(cap log: Logger) -> Unit { log("hi"); return (); }
fn handler(cap log: Logger) -> Unit { noisy(); return (); }
"#);
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn rejects_unknown_region_in_type() {
        let diags = run("fn f(x: borrow[r] Str) -> Unit { return (); }");
        assert!(diags.iter().any(|d| d.id == "AX-REGION-001"), "{diags:?}");
    }

    #[test]
    fn accepts_region_parameter() {
        let diags = run("fn f(region r, x: borrow[r] Str) -> Unit { return (); }");
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn accepts_local_region_block() {
        let diags = run(r#"
fn f() -> Unit {
    region r {
        let x: own[r] Str = "hello";
        log(x);
    }
    return ();
}
"#);
        // logging without Logger is the only error expected; the region itself is valid.
        assert!(
            diags.iter().all(|d| d.id == "AX-CAP-002"),
            "region should be in scope: {diags:?}"
        );
    }

    #[test]
    fn inferred_local_keeps_the_borrow_region() {
        let diags = run(r#"
fn escape() -> Str {
    region r {
        let s: borrow[r] Str = "hello";
        let alias = s;
        return alias;
    }
}
"#);
        assert!(diags.iter().any(|d| d.id == "AX-REGION-002"), "{diags:?}");
    }

    #[test]
    fn rejects_returning_borrow_from_local_region() {
        let diags = run(r#"
fn escape() -> Str {
    region r {
        let s: borrow[r] Str = "hello";
        return s;
    }
}
"#);
        assert!(diags.iter().any(|d| d.id == "AX-REGION-002"), "{diags:?}");
    }

    #[test]
    fn rejects_assigning_local_region_borrow_to_outer_variable() {
        let diags = run(r#"
fn escape() -> Str {
    let out: Str = "";
    region r {
        let s: borrow[r] Str = "hi";
        out = s;
    }
    return out;
}
"#);
        assert!(diags.iter().any(|d| d.id == "AX-REGION-002"), "{diags:?}");
    }

    #[test]
    fn accepts_returning_borrow_from_parameter_region() {
        let diags = run("fn keep(region r, s: borrow[r] Str) -> borrow[r] Str { return s; }");
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn rejects_region_outside_block() {
        let diags = run(r#"
fn f() -> Unit {
    region r { let x: own[r] Str = "a"; }
    let y: own[r] Str = "b";
    return ();
}
"#);
        assert!(diags.iter().any(|d| d.id == "AX-REGION-001"), "{diags:?}");
    }

    #[test]
    fn clock_now_requires_clock_capability() {
        let missing = run("fn f() -> I64 { return clock_now(); }");
        assert!(missing.iter().any(|d| d.id == "AX-CAP-002"), "{missing:?}");
        let ok = run("fn f(cap clk: Clock) -> I64 { return clock_now(); }");
        assert!(ok.is_empty(), "{ok:?}");
    }

    #[test]
    fn fs_and_random_require_capabilities() {
        let missing_fs = run("fn f() -> Result[Str, Str] { return fs_read(\"a.txt\"); }");
        assert!(
            missing_fs.iter().any(|d| d.id == "AX-CAP-002"),
            "{missing_fs:?}"
        );
        let ok_fs = run("fn f(cap r: FsRead) -> Result[Str, Str] { return fs_read(\"a.txt\"); }");
        assert!(ok_fs.is_empty(), "{ok_fs:?}");

        let missing_rng = run("fn g() -> U64 { return random_u64(); }");
        assert!(
            missing_rng.iter().any(|d| d.id == "AX-CAP-002"),
            "{missing_rng:?}"
        );
        let ok_rng = run("fn g(cap rng: Random) -> U64 { return random_u64(); }");
        assert!(ok_rng.is_empty(), "{ok_rng:?}");
    }
}
