//! Canonical AST for the Axiom language plus shared diagnostics.
//!
//! The AST is the single source of truth: text (`.ax`) is parsed into it and
//! agents may inspect it as JSON. Every node carries a
//! stable `NodeId` so diagnostics can point at exact AST nodes.

pub mod visit;

use std::fmt;

use serde::{Deserialize, Serialize};

pub type NodeId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub column: u32,
}

impl Span {
    pub fn new(start: usize, end: usize, line: usize, column: usize) -> Self {
        Self {
            start: start as u32,
            end: end as u32,
            line: line as u32,
            column: column as u32,
        }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
            line: if self.line == 0 {
                other.line
            } else {
                self.line
            },
            column: if self.line == 0 {
                other.column
            } else {
                self.column
            },
        }
    }

    pub fn synthetic() -> Self {
        Self::default()
    }
}

// ---------------------------------------------------------------------------
// Program & items
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportDecl {
    pub id: NodeId,
    pub span: Span,
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    #[serde(default)]
    pub imports: Vec<ImportDecl>,
    pub items: Vec<Item>,
}

impl Program {
    pub fn functions(&self) -> impl Iterator<Item = &FnDecl> {
        self.items.iter().filter_map(|i| match i {
            Item::Fn(f) => Some(f),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    TypeAlias(TypeAliasDecl),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FnDecl {
    pub id: NodeId,
    pub span: Span,
    pub name: String,
    #[serde(default)]
    pub is_pub: bool,
    #[serde(default)]
    pub is_test: bool,
    pub params: Vec<Param>,
    pub ret: TypeExpr,
    #[serde(default)]
    pub requires: Vec<Expr>,
    #[serde(default)]
    pub ensures: Vec<Expr>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Param {
    Value {
        id: NodeId,
        span: Span,
        name: String,
        ty: TypeExpr,
    },
    Region {
        id: NodeId,
        span: Span,
        name: String,
    },
    Cap {
        id: NodeId,
        span: Span,
        name: String,
        cap: String,
    },
}

impl Param {
    pub fn name(&self) -> &str {
        match self {
            Param::Value { name, .. } | Param::Region { name, .. } | Param::Cap { name, .. } => {
                name
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructDecl {
    pub id: NodeId,
    pub span: Span,
    pub name: String,
    #[serde(default)]
    pub is_pub: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<String>,
    pub fields: Vec<Field>,
    #[serde(default)]
    pub invariants: Vec<Expr>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub id: NodeId,
    pub span: Span,
    pub name: String,
    pub ty: TypeExpr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnumDecl {
    pub id: NodeId,
    pub span: Span,
    pub name: String,
    #[serde(default)]
    pub is_pub: bool,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    pub id: NodeId,
    pub span: Span,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<TypeExpr>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TypeAliasDecl {
    pub id: NodeId,
    pub span: Span,
    pub name: String,
    #[serde(default)]
    pub is_pub: bool,
    pub base: TypeExpr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate: Option<Expr>,
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TypeExpr {
    pub id: NodeId,
    pub span: Span,
    pub kind: TypeKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TypeKind {
    Name {
        name: String,
    },
    List {
        elem: Box<TypeExpr>,
    },
    Map {
        key: Box<TypeExpr>,
        value: Box<TypeExpr>,
    },
    Option {
        elem: Box<TypeExpr>,
    },
    Result {
        ok: Box<TypeExpr>,
        err: Box<TypeExpr>,
    },
    Own {
        region: String,
        inner: Box<TypeExpr>,
    },
    Borrow {
        region: String,
        inner: Box<TypeExpr>,
    },
}

impl TypeExpr {
    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            TypeKind::Name { name } => Some(name),
            _ => None,
        }
    }
}

impl fmt::Display for TypeExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            TypeKind::Name { name } => write!(f, "{name}"),
            TypeKind::List { elem } => write!(f, "List[{elem}]"),
            TypeKind::Map { key, value } => write!(f, "Map[{key}, {value}]"),
            TypeKind::Option { elem } => write!(f, "Option[{elem}]"),
            TypeKind::Result { ok, err } => write!(f, "Result[{ok}, {err}]"),
            TypeKind::Own { region, inner } => write!(f, "own[{region}] {inner}"),
            TypeKind::Borrow { region, inner } => write!(f, "borrow[{region}] {inner}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: NodeId,
    pub span: Span,
    pub stmts: Vec<Stmt>,
}

/// Collect names assigned anywhere in this block, including nested branches.
pub fn collect_assigned(block: &Block, out: &mut std::collections::HashSet<String>) {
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stmt {
    pub id: NodeId,
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StmtKind {
    Let {
        name: String,
        ty: Option<TypeExpr>,
        init: Expr,
    },
    Assign {
        name: String,
        value: Expr,
    },
    ExprStmt {
        expr: Expr,
    },
    If {
        cond: Expr,
        then_block: Block,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        #[serde(default)]
        invariants: Vec<Expr>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decreases: Option<Expr>,
        body: Block,
    },
    For {
        item: String,
        iter: Expr,
        body: Block,
    },
    Match {
        subject: Expr,
        arms: Vec<MatchArm>,
    },
    Region {
        name: String,
        body: Block,
    },
    Return {
        value: Expr,
    },
    Break,
    Continue,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchArm {
    pub id: NodeId,
    pub span: Span,
    pub pattern: Pattern,
    pub body: Block,
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expr {
    pub id: NodeId,
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExprKind {
    IntLit {
        value: u64,
    },
    FloatLit {
        value: f64,
    },
    BoolLit {
        value: bool,
    },
    StrLit {
        value: String,
    },
    BytesLit {
        value: Vec<u8>,
    },
    Unit,
    Ident {
        name: String,
    },
    Field {
        base: Box<Expr>,
        field: String,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    StructLit {
        name: String,
        fields: Vec<FieldInit>,
    },
    EnumCtor {
        #[serde(default)]
        enum_name: Option<String>,
        variant: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<Box<Expr>>,
    },
    If {
        cond: Box<Expr>,
        then_value: Box<Expr>,
        else_value: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Try {
        expr: Box<Expr>,
    },
    Paren {
        inner: Box<Expr>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldInit {
    pub name: String,
    pub value: Expr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        )
    }

    pub fn is_arithmetic(self) -> bool {
        matches!(
            self,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod
        )
    }
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
        };
        write!(f, "{s}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnOp {
    Neg,
    Not,
}

impl fmt::Display for UnOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnOp::Neg => write!(f, "-"),
            UnOp::Not => write!(f, "not "),
        }
    }
}

impl Expr {
    /// Render back to canonical Axiom source (used in diagnostics and proofs).
    pub fn to_source(&self) -> String {
        match &self.kind {
            ExprKind::IntLit { value } => value.to_string(),
            ExprKind::FloatLit { value } => format!("{value:?}"),
            ExprKind::BoolLit { value } => value.to_string(),
            ExprKind::StrLit { value } => format!("\"{}\"", escape_str(value)),
            ExprKind::BytesLit { value } => format!("b\"{}\"", escape_bytes(value)),
            ExprKind::Unit => "()".to_string(),
            ExprKind::Ident { name } => name.clone(),
            ExprKind::Field { base, field } => format!("{}.{}", base.to_source(), field),
            ExprKind::Call { callee, args } => {
                let rendered: Vec<String> = args.iter().map(Expr::to_source).collect();
                format!("{}({})", callee.to_source(), rendered.join(", "))
            }
            ExprKind::StructLit { name, fields } => {
                let rendered: Vec<String> = fields
                    .iter()
                    .map(|f| format!("{}: {}", f.name, f.value.to_source()))
                    .collect();
                format!("{name} {{ {} }}", rendered.join(", "))
            }
            ExprKind::EnumCtor {
                enum_name,
                variant,
                payload,
            } => {
                let path = match enum_name {
                    Some(e) => format!("{e}::{variant}"),
                    None => variant.clone(),
                };
                match payload {
                    Some(p) => format!("{path}({})", p.to_source()),
                    None => path,
                }
            }
            ExprKind::Binary { op, left, right } => {
                format!("{} {op} {}", left.to_source(), right.to_source())
            }
            ExprKind::Unary { op, expr } => format!("{op}{}", expr.to_source()),
            ExprKind::Index { base, index } => {
                format!("{}[{}]", base.to_source(), index.to_source())
            }
            ExprKind::Try { expr } => format!("{}?", expr.to_source()),
            ExprKind::If {
                cond,
                then_value,
                else_value,
            } => format!(
                "if ({}) {{ {} }} else {{ {} }}",
                cond.to_source(),
                then_value.to_source(),
                else_value.to_source()
            ),
            ExprKind::Paren { inner } => format!("({})", inner.to_source()),
        }
    }
}

pub fn escape_str(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
        .replace('\r', "\\r")
}

pub fn escape_bytes(value: &[u8]) -> String {
    let mut out = String::new();
    for byte in value {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(*byte as char),
            other => out.push_str(&format!("\\x{other:02x}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pattern {
    Wildcard,
    Binding {
        name: String,
    },
    IntLit {
        value: u64,
    },
    BoolLit {
        value: bool,
    },
    StrLit {
        value: String,
    },
    Variant {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enum_name: Option<String>,
        variant: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<Box<Pattern>>,
    },
}

impl Pattern {
    pub fn binding_name(&self) -> Option<&str> {
        match self {
            Pattern::Binding { name } => Some(name),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Deterministic machine code, e.g. `AX-PARSE-001`.
    pub id: String,
    pub category: String,
    pub severity: Severity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_predicate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solver_counterexample: Option<serde_json::Value>,
    /// Complete source-level inputs observed in the same failing solver model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counterexample_inputs: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_fix_kind: Option<String>,
    /// Approved function through the changed helper, in dependency order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_dependency_path: Option<Vec<String>>,
}

/// Only explicitly recognized failures count as evidence in CI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Compatibility,
    Contract,
    Safety,
    Inconclusive,
}

impl Diagnostic {
    pub fn failure_kind(&self) -> FailureKind {
        match self.id.as_str() {
            "AX-COMPAT-001" | "AX-COMPAT-002" | "AX-COMPAT-003" | "AX-COMPAT-004"
            | "AX-COMPAT-005" | "AX-COMPAT-006" => FailureKind::Compatibility,
            "AX-PROOF-001" | "AX-PROOF-002" | "AX-PROOF-004" | "AX-PROOF-007" | "AX-PROOF-008"
            | "AX-PROOF-009" => FailureKind::Contract,
            "AX-PROOF-003" | "AX-PROOF-005" | "AX-PROOF-006" | "AX-PROOF-011" | "AX-PROOF-012"
            | "AX-TERM-002" | "AX-TERM-003" => FailureKind::Safety,
            _ => FailureKind::Inconclusive,
        }
    }

    pub fn error(id: &str, category: &str, message: impl Into<String>) -> Self {
        Self {
            id: id.to_string(),
            category: category.to_string(),
            severity: Severity::Error,
            message: message.into(),
            file: None,
            node_id: None,
            span: None,
            expected_predicate: None,
            solver_counterexample: None,
            counterexample_inputs: None,
            suggested_fix_kind: None,
            spec_dependency_path: None,
        }
    }

    pub fn warning(id: &str, category: &str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            ..Self::error(id, category, message)
        }
    }

    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    pub fn at(mut self, node_id: NodeId, span: Span) -> Self {
        self.node_id = Some(node_id);
        self.span = Some(span);
        self
    }

    pub fn with_predicate(mut self, predicate: impl Into<String>) -> Self {
        self.expected_predicate = Some(predicate.into());
        self
    }

    pub fn with_counterexample(mut self, model: serde_json::Value) -> Self {
        self.solver_counterexample = Some(model);
        self
    }

    pub fn with_fix_kind(mut self, kind: impl Into<String>) -> Self {
        self.suggested_fix_kind = Some(kind.into());
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        match self.span {
            Some(span) => write!(
                f,
                "{sev}[{}] {}:{}:{}: {}",
                self.id,
                self.file.as_deref().unwrap_or("<input>"),
                span.line,
                span.column,
                self.message
            )?,
            None => write!(f, "{sev}[{}]: {}", self.id, self.message)?,
        }
        if let Some(inputs) = &self.counterexample_inputs {
            write!(f, "\n  Model inputs: {inputs}")?;
        } else if let Some(serde_json::Value::Object(map)) = &self.solver_counterexample {
            if let Some(example) = map
                .get("contract_example")
                .filter(|e| e["inputs"].is_object())
            {
                write!(f, "\n  Baseline inputs: {}", example["inputs"])?;
                if let Some(value) = example.get("allowed_result") {
                    write!(f, "\n  Result permitted by the new contract: {value}")?;
                }
                for (key, label) in [
                    ("violated_old_ensures", "Violated baseline ensures"),
                    ("violated_new_requires", "Violated new requires"),
                ] {
                    if let Some(indices) = example[key].as_array().filter(|a| !a.is_empty()) {
                        let list = indices.iter().map(|i| format!("#{i}")).collect::<Vec<_>>();
                        write!(f, "\n  {label}: {}", list.join(", "))?;
                    }
                }
            } else if !map.is_empty() {
                let pairs: Vec<String> = map
                    .iter()
                    .filter(|(k, v)| {
                        // Hide default-zero builtin length functions in human text unless non-zero.
                        !(matches!(
                            k.as_str(),
                            "bytes_len" | "list_len" | "map_len" | "utf8_len"
                        ) && v.as_i64() == Some(0)
                            && map.len() > 1)
                    })
                    .map(|(k, v)| match v {
                        serde_json::Value::String(s) if s.contains("::") => format!("{k} = {s}"),
                        other => format!("{k} = {other}"),
                    })
                    .collect();
                if !pairs.is_empty() {
                    write!(f, "\n  counterexample: {}", pairs.join(", "))?;
                }
            }
        }
        Ok(())
    }
}

#[test]
fn unknown_diagnostics_never_count_as_verification_evidence() {
    for id in [
        "AX-SMT-002",
        "AX-PROOF-999",
        "AX-COMPAT-999",
        "AX-INTERNAL-001",
    ] {
        assert_eq!(
            Diagnostic::error(id, "test", "test").failure_kind(),
            FailureKind::Inconclusive
        );
    }
}
