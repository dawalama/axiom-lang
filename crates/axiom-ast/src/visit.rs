//! Read-only, preorder traversal for queries and analyses that include specifications.
use super::*;

impl Program {
    pub fn visit_exprs(&self, visit: &mut impl FnMut(&Expr)) {
        for item in &self.items {
            match item {
                Item::Fn(f) => f.visit_exprs(visit),
                Item::TypeAlias(a) => {
                    if let Some(e) = &a.predicate {
                        visit_expr(e, visit);
                    }
                }
                Item::Struct(s) => {
                    for e in &s.invariants {
                        visit_expr(e, visit);
                    }
                }
                Item::Enum(_) => {}
            }
        }
    }
}

impl FnDecl {
    pub fn visit_exprs(&self, visit: &mut impl FnMut(&Expr)) {
        for e in self.requires.iter().chain(&self.ensures) {
            visit_expr(e, visit);
        }
        visit_block(&self.body, visit);
    }
}

impl Expr {
    pub fn callee_name(&self) -> Option<&str> {
        if let ExprKind::Call { callee, .. } = &self.kind {
            if let ExprKind::Ident { name } = &callee.kind {
                return Some(name);
            }
        }
        None
    }
}

fn visit_block(block: &Block, out: &mut impl FnMut(&Expr)) {
    for stmt in &block.stmts {
        visit_stmt(stmt, out);
    }
}

fn visit_stmt(stmt: &Stmt, out: &mut impl FnMut(&Expr)) {
    match &stmt.kind {
        StmtKind::Let { init, .. } => {
            visit_expr(init, out);
        }
        StmtKind::Assign { value, .. } => {
            visit_expr(value, out);
        }
        StmtKind::ExprStmt { expr } | StmtKind::Return { value: expr } => {
            visit_expr(expr, out);
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            visit_expr(cond, out);
            visit_block(then_block, out);
            if let Some(eb) = else_block {
                visit_block(eb, out);
            }
        }
        StmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            visit_expr(cond, out);
            for inv in invariants {
                visit_expr(inv, out);
            }
            if let Some(d) = decreases {
                visit_expr(d, out);
            }
            visit_block(body, out);
        }
        StmtKind::For { iter, body, .. } => {
            visit_expr(iter, out);
            visit_block(body, out);
        }
        StmtKind::Match { subject, arms } => {
            visit_expr(subject, out);
            for arm in arms {
                visit_block(&arm.body, out);
            }
        }
        StmtKind::Region { body, .. } => visit_block(body, out),
        StmtKind::Break | StmtKind::Continue => {}
    }
}

pub fn visit_expr(expr: &Expr, out: &mut impl FnMut(&Expr)) {
    out(expr);
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            visit_expr(callee, out);
            for arg in args {
                visit_expr(arg, out);
            }
        }
        ExprKind::If {
            cond,
            then_value,
            else_value,
        } => {
            visit_expr(cond, out);
            visit_expr(then_value, out);
            visit_expr(else_value, out);
        }
        ExprKind::Binary { left, right, .. } => {
            visit_expr(left, out);
            visit_expr(right, out);
        }
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Try { expr: inner }
        | ExprKind::Paren { inner }
        | ExprKind::Field { base: inner, .. } => {
            visit_expr(inner, out);
        }
        ExprKind::Index { base, index } => {
            visit_expr(base, out);
            visit_expr(index, out);
        }
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                visit_expr(&f.value, out);
            }
        }
        ExprKind::EnumCtor { payload, .. } => {
            if let Some(p) = payload {
                visit_expr(p, out);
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
