//! Typed expression IR. The source tree owns operands and spans. The side table
//! stores decisions made during type checking once, including call resolution,
//! integer widths, and the special negative literal at the I64 boundary.
use super::*;
use axiom_ast::FieldInit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integer {
    U8,
    U32,
    U64,
    I64,
}

impl Type {
    pub fn integer(&self) -> Option<Integer> {
        match self {
            Type::U8 => Some(Integer::U8),
            Type::U32 => Some(Integer::U32),
            Type::U64 => Some(Integer::U64),
            Type::I64 => Some(Integer::I64),
            _ => None,
        }
    }
}

impl Integer {
    pub fn bounds(self) -> (i128, i128) {
        match self {
            Self::U8 => (0, u8::MAX.into()),
            Self::U32 => (0, u32::MAX.into()),
            Self::U64 => (0, u64::MAX.into()),
            Self::I64 => (i64::MIN.into(), i64::MAX.into()),
        }
    }

    pub fn rust_name(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::I64 => "i64",
        }
    }
}

pub(super) fn min_magnitude(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::IntLit {value} if value == i64::MIN.unsigned_abs())
}

#[derive(Clone, Copy, Debug)]
pub enum IndexKind {
    List,
    Bytes,
    Utf8,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Resolution {
    Index(IndexKind),
    Plain,
    Integer(Integer),
    SignedMin,
    Function,
    Builtin(Builtin),
    Boundary,
}

#[derive(Clone, Debug)]
pub struct CoreExpr {
    pub ty: Type,
    resolution: Resolution,
}

pub type Core = BTreeMap<NodeId, CoreExpr>;

pub enum Op<'a> {
    Int(i128, Integer),
    Float(f64),
    Bool(bool),
    Str(&'a str),
    Bytes(&'a [u8]),
    Unit,
    Ident(&'a str),
    Field(&'a Expr, &'a str),
    Function(&'a str, &'a [Expr]),
    Builtin(Builtin, &'a [Expr]),
    Boundary(&'a str, &'a [Expr]),
    Struct(&'a str, &'a [FieldInit]),
    Constructor(Option<&'a str>, &'a str, Option<&'a Expr>),
    If(&'a Expr, &'a Expr, &'a Expr),
    Binary(BinOp, Option<Integer>, &'a Expr, &'a Expr),
    Unary(UnOp, &'a Expr),
    Index(IndexKind, &'a Expr, &'a Expr),
    Try(&'a Expr),
    Paren(&'a Expr),
}

impl CoreExpr {
    pub(super) fn lower(env: &CheckedProgram, expr: &Expr, ty: Type, resolved: Resolution) -> Self {
        let resolution = match &expr.kind {
            ExprKind::Unary {
                op: UnOp::Neg,
                expr: inner,
            } if min_magnitude(inner) => Resolution::SignedMin,
            ExprKind::IntLit { .. } | ExprKind::Binary { .. } => env
                .resolve_named(&ty)
                .integer()
                .map_or(Resolution::Plain, Resolution::Integer),
            _ => resolved,
        };
        Self { ty, resolution }
    }

    pub fn operation<'a>(&self, expr: &'a Expr) -> Option<Op<'a>> {
        use ExprKind::*;
        if self.ty.is_error() {
            return None;
        }
        Some(match (&expr.kind, self.resolution) {
            (IntLit { value }, Resolution::Integer(width)) => Op::Int((*value).into(), width),
            (Unary { op: UnOp::Neg, .. }, Resolution::SignedMin) => {
                Op::Int(i64::MIN.into(), Integer::I64)
            }
            (FloatLit { value }, _) => Op::Float(*value),
            (BoolLit { value }, _) => Op::Bool(*value),
            (StrLit { value }, _) => Op::Str(value),
            (BytesLit { value }, _) => Op::Bytes(value),
            (Unit, _) => Op::Unit,
            (Ident { name }, _) => Op::Ident(name),
            (Field { base, field }, _) => Op::Field(base, field),
            (Call { args, .. }, Resolution::Builtin(b)) if args.len() == b.arity() => {
                Op::Builtin(b, args)
            }
            (Call { args, .. }, Resolution::Function) => Op::Function(expr.callee_name()?, args),
            (Call { args, .. }, Resolution::Boundary) => Op::Boundary(expr.callee_name()?, args),
            (StructLit { name, fields }, _) => Op::Struct(name, fields),
            (
                EnumCtor {
                    enum_name,
                    variant,
                    payload,
                },
                _,
            ) => Op::Constructor(enum_name.as_deref(), variant, payload.as_deref()),
            (Binary { op, left, right }, Resolution::Integer(width)) => {
                Op::Binary(*op, Some(width), left, right)
            }
            (Binary { op, left, right }, Resolution::Plain) => Op::Binary(*op, None, left, right),
            (Unary { op, expr }, Resolution::Plain) => Op::Unary(*op, expr),
            (Index { base, index }, Resolution::Index(kind)) => Op::Index(kind, base, index),
            (Try { expr }, _) => Op::Try(expr),
            (
                If {
                    cond,
                    then_value,
                    else_value,
                },
                Resolution::Plain,
            ) => Op::If(cond, then_value, else_value),
            (If { .. }, _) => return None,
            (Paren { inner }, _) => Op::Paren(inner),
            (IntLit { .. } | Call { .. } | Unary { .. } | Binary { .. } | Index { .. }, _) => {
                return None
            }
        })
    }
}
