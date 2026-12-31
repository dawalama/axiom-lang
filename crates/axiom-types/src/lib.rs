//! Type, name-resolution and exhaustiveness checking for Axiom.
//!
//! Function signatures are explicit. Unannotated locals take the static type
//! of their initializer. This pass builds the `CheckedProgram` tables used by
//! the effect checker, the SMT verifier and the Rust code generator.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
mod core;
use core::Resolution;
pub use core::{Core, CoreExpr, IndexKind, Integer, Op};

use axiom_ast::{
    BinOp, Block, Diagnostic, EnumDecl, Expr, ExprKind, FnDecl, Item, MatchArm, NodeId, Param,
    Pattern, Program, Severity, Span, Stmt, StmtKind, StructDecl, TypeAliasDecl, TypeExpr,
    TypeKind, UnOp,
};

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    U8,
    U32,
    U64,
    I64,
    F64,
    Bool,
    Str,
    Bytes,
    Unit,
    Named(String),
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Option(Box<Type>),
    Result(Box<Type>, Box<Type>),
    Own { region: String, inner: Box<Type> },
    Borrow { region: String, inner: Box<Type> },
    Never,
    Error,
}

impl Type {
    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            Type::U8 | Type::U32 | Type::U64 | Type::I64 | Type::F64
        )
    }

    pub fn is_integer(&self) -> bool {
        self.integer().is_some()
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Type::Error)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::U8 => write!(f, "U8"),
            Type::U32 => write!(f, "U32"),
            Type::U64 => write!(f, "U64"),
            Type::I64 => write!(f, "I64"),
            Type::F64 => write!(f, "F64"),
            Type::Bool => write!(f, "Bool"),
            Type::Str => write!(f, "Str"),
            Type::Bytes => write!(f, "Bytes"),
            Type::Unit => write!(f, "Unit"),
            Type::Named(name) => write!(f, "{name}"),
            Type::List(inner) => write!(f, "List[{inner}]"),
            Type::Map(k, v) => write!(f, "Map[{k}, {v}]"),
            Type::Option(inner) => write!(f, "Option[{inner}]"),
            Type::Result(ok, err) => write!(f, "Result[{ok}, {err}]"),
            Type::Own { region, inner } => write!(f, "own[{region}] {inner}"),
            Type::Borrow { region, inner } => write!(f, "borrow[{region}] {inner}"),
            Type::Never => write!(f, "Never"),
            Type::Error => write!(f, "<error>"),
        }
    }
}

// ---------------------------------------------------------------------------
// Checked program tables
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct StructInfo {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub boundary: Option<String>,
    pub invariants: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct EnumInfo {
    pub name: String,
    pub variants: Vec<(String, Option<Type>)>,
}

impl EnumInfo {
    pub fn variant(&self, name: &str) -> Option<&Option<Type>> {
        self.variants
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t)
    }
}

#[derive(Clone, Debug)]
pub struct AliasInfo {
    pub name: String,
    pub base: Type,
    pub predicate: Option<Expr>,
}

#[derive(Clone, Debug)]
pub enum ParamInfo {
    Value { name: String, ty: Type },
    Region { name: String },
    Cap { name: String, cap: String },
}

impl ParamInfo {
    pub fn name(&self) -> &str {
        match self {
            ParamInfo::Value { name, .. }
            | ParamInfo::Region { name }
            | ParamInfo::Cap { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub is_test: bool,
    pub name: String,
    pub decl_id: NodeId,
    pub params: Vec<ParamInfo>,
    pub ret: Type,
    pub caps: Vec<String>,
    pub regions: Vec<String>,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
}

impl FnSig {
    pub fn value_params(&self) -> impl Iterator<Item = (&str, &Type)> {
        self.params.iter().filter_map(|p| match p {
            ParamInfo::Value { name, ty } => Some((name.as_str(), ty)),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CheckedProgram {
    pub structs: BTreeMap<String, StructInfo>,
    pub enums: BTreeMap<String, EnumInfo>,
    pub aliases: BTreeMap<String, AliasInfo>,
    pub fns: BTreeMap<String, FnSig>,
}

impl CheckedProgram {
    pub fn resolve_named(&self, ty: &Type) -> Type {
        let mut current = ty.clone();
        let mut guard = 0;
        while let Type::Named(name) = &current {
            match self.aliases.get(name) {
                Some(alias) if guard < 64 => {
                    current = alias.base.clone();
                    guard += 1;
                }
                _ => break,
            }
        }
        current
    }

    /// Resolve aliases everywhere in a type (also inside containers).
    pub fn normalize(&self, ty: &Type) -> Type {
        match self.resolve_named(ty) {
            Type::List(inner) => Type::List(Box::new(self.normalize(&inner))),
            Type::Map(k, v) => {
                Type::Map(Box::new(self.normalize(&k)), Box::new(self.normalize(&v)))
            }
            Type::Option(inner) => Type::Option(Box::new(self.normalize(&inner))),
            Type::Result(ok, err) => Type::Result(
                Box::new(self.normalize(&ok)),
                Box::new(self.normalize(&err)),
            ),
            Type::Own { region, inner } => Type::Own {
                region,
                inner: Box::new(self.normalize(&inner)),
            },
            Type::Borrow { region, inner } => Type::Borrow {
                region,
                inner: Box::new(self.normalize(&inner)),
            },
            other => other,
        }
    }

    pub fn fn_sig(&self, name: &str) -> Option<&FnSig> {
        self.fns.get(name)
    }
}

pub const CAPABILITIES: &[&str] = &[
    "DbRead",
    "DbWrite",
    "NetHttp",
    "NetListen",
    "FsRead",
    "FsWrite",
    "Clock",
    "Random",
    "Logger",
];

pub fn is_known_capability(name: &str) -> bool {
    CAPABILITIES.contains(&name)
}

// One inventory for parsing builtin names, arity checking, and effect requirements.
// All three semantic passes match the enum exhaustively.
macro_rules! builtins {
    ($($variant:ident => ($name:literal, $arity:literal, $cap:expr),)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Builtin { $($variant,)* }

        pub const BUILTIN_FUNCTIONS: &[&str] = &[$($name,)*];

        impl Builtin {
            pub fn lookup(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)* _ => None }
            }
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }
            pub fn arity(self) -> usize {
                match self { $(Self::$variant => $arity,)* }
            }
            pub fn capability(self) -> Option<&'static str> {
                match self { $(Self::$variant => $cap,)* }
            }
        }
    };
}

builtins! {
    Utf8Len => ("utf8_len", 1, None),
    StrLen => ("str_len", 1, None),
    BytesLen => ("bytes_len", 1, None),
    ListLen => ("list_len", 1, None),
    AllIndices => ("all_indices", 3, None),
    ListPrefixLt => ("list_prefix_lt", 3, None),
    ListPrefixLe => ("list_prefix_le", 3, None),
    MapLen => ("map_len", 1, None),
    Log => ("log", 1, Some("Logger")),
    LogWarn => ("log_warn", 1, Some("Logger")),
    ClockNow => ("clock_now", 0, Some("Clock")),
    FsRead => ("fs_read", 1, Some("FsRead")),
    FsWrite => ("fs_write", 2, Some("FsWrite")),
    RandomU64 => ("random_u64", 0, Some("Random")),
    StrAppend => ("str_append", 2, None),
    StrContains => ("str_contains", 2, None),
    StrSplit => ("str_split", 2, None),
    StrToBytes => ("str_to_bytes", 1, None),
    BytesGet => ("bytes_get", 2, None),
    BytesSlice => ("bytes_slice", 3, None),
    BytesToStr => ("bytes_to_str", 1, None),
    IntToStr => ("int_to_str", 1, None),
    U64ToStr => ("u64_to_str", 1, None),
    U8ToU32 => ("u8_to_u32", 1, None),
    U8ToU64 => ("u8_to_u64", 1, None),
    U8ToI64 => ("u8_to_i64", 1, None),
    U32ToU64 => ("u32_to_u64", 1, None),
    U32ToI64 => ("u32_to_i64", 1, None),
    U64ToI64 => ("u64_to_i64", 1, None),
    I64ToU64 => ("i64_to_u64", 1, None),
    U64ToU32 => ("u64_to_u32", 1, None),
    U64ToU8 => ("u64_to_u8", 1, None),
    U32ToU8 => ("u32_to_u8", 1, None),
    I64ToU32 => ("i64_to_u32", 1, None),
    I64ToU8 => ("i64_to_u8", 1, None),
    ParseU64Bytes => ("parse_u64_bytes", 1, None),
    ListNew => ("list_new", 0, None),
    ListPush => ("list_push", 2, None),
    ListGet => ("list_get", 2, None),
    ListRemoveAt => ("list_remove_at", 2, None),
    MapNew => ("map_new", 0, None),
    MapInsert => ("map_insert", 3, None),
    MapGet => ("map_get", 2, None),
    MapContains => ("map_contains", 2, None),
    MapRemove => ("map_remove", 2, None),
    Assert => ("assert", 1, None),
    IsOk => ("is_ok", 1, None),
    IsErr => ("is_err", 1, None),
    UnwrapOk => ("unwrap_ok", 1, None),
    IsSome => ("is_some", 1, None),
    IsNone => ("is_none", 1, None),
    UnwrapSome => ("unwrap_some", 1, None),
}

pub fn builtin_capability(name: &str) -> Option<&'static str> {
    Builtin::lookup(name)?.capability()
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub struct CheckResult {
    pub program: CheckedProgram,
    /// Typed operations for checked expressions, keyed by AST node id.
    pub expr_types: Core,
    pub diagnostics: Vec<Diagnostic>,
}

impl CheckResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| matches!(d.severity, Severity::Error))
    }
}

pub fn check(program: &Program) -> CheckResult {
    let mut checker = DeclChecker::default();
    checker.collect(program);
    let checked = std::mem::take(&mut checker.checked);
    let mut diagnostics = std::mem::take(&mut checker.diagnostics);
    let mut expr_types = BTreeMap::new();

    for f in program.functions() {
        let mut body = BodyChecker::new(&checked, f, &mut diagnostics, &mut expr_types);
        body.check(f);
    }

    for alias in checked.aliases.values() {
        if let Some(predicate) = &alias.predicate {
            let mut body =
                BodyChecker::for_predicate(&checked, alias, &mut diagnostics, &mut expr_types);
            body.check_predicate(predicate);
        }
    }

    for info in checked.structs.values() {
        for inv in &info.invariants {
            let mut body = BodyChecker::for_struct_invariant(
                &checked,
                info,
                &mut diagnostics,
                &mut expr_types,
            );
            body.check_predicate(inv);
        }
    }

    CheckResult {
        program: checked,
        expr_types,
        diagnostics,
    }
}

// ---------------------------------------------------------------------------
// Declaration collection & signature checking
// ---------------------------------------------------------------------------

#[derive(Default)]
struct DeclChecker {
    checked: CheckedProgram,
    diagnostics: Vec<Diagnostic>,
    seen: HashSet<String>,
}

impl DeclChecker {
    fn collect(&mut self, program: &Program) {
        for item in &program.items {
            let (name, span) = match item {
                Item::Fn(f) => (f.name.clone(), f.span),
                Item::Struct(s) => (s.name.clone(), s.span),
                Item::Enum(e) => (e.name.clone(), e.span),
                Item::TypeAlias(t) => (t.name.clone(), t.span),
            };
            if matches!(
                name.as_str(),
                "U8" | "U32"
                    | "U64"
                    | "I64"
                    | "F64"
                    | "Bool"
                    | "Str"
                    | "Bytes"
                    | "Unit"
                    | "List"
                    | "Map"
                    | "Option"
                    | "Result"
                    | "Never"
            ) {
                self.error(
                    "AX-TYPE-001",
                    format!("`{name}` is a builtin type and cannot be redefined"),
                    span,
                );
                continue;
            }
            if !self.seen.insert(name.clone()) {
                self.error(
                    "AX-TYPE-001",
                    format!("duplicate definition of `{name}`"),
                    span,
                );
            }
        }

        for item in &program.items {
            match item {
                Item::Struct(s) => self.collect_struct(s),
                Item::Enum(e) => self.collect_enum(e),
                Item::TypeAlias(t) => self.collect_alias(t),
                Item::Fn(_) => {}
            }
        }
        // Second alias pass so alias-of-alias resolves regardless of order.
        for item in &program.items {
            if let Item::TypeAlias(t) = item {
                self.collect_alias(t);
            }
        }
        for item in &program.items {
            match item {
                Item::Fn(f) => self.collect_fn(f),
                Item::Struct(s) if s.boundary.is_some() => {
                    for field in &s.fields {
                        let ty = type_from_expr(&self.checked, &field.ty);
                        if !self.json_field_supported(&ty) {
                            let message = format!(
                                "JSON field `{}.{}` cannot round-trip `{ty}`. Use a scalar, bytes, a JSON boundary record, a list or a single option layer",
                                s.name, field.name
                            );
                            self.diagnostics.push(
                                Diagnostic::error("AX-TYPE-017", "unsupported_json_field", message)
                                    .at(field.id, field.span)
                                    .with_fix_kind("use_json_boundary_type"),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Both Some(None) and None would become null. A list or a record
    // between options provides a distinct representation.
    fn json_field_supported(&self, ty: &Type) -> bool {
        match self.checked.resolve_named(ty) {
            Type::U8
            | Type::U32
            | Type::U64
            | Type::I64
            | Type::F64
            | Type::Bool
            | Type::Str
            | Type::Bytes => true,
            Type::List(inner) => self.json_field_supported(&inner),
            Type::Option(inner) => {
                !matches!(self.checked.resolve_named(&inner), Type::Option(_))
                    && self.json_field_supported(&inner)
            }
            Type::Named(name) => self
                .checked
                .structs
                .get(&name)
                .is_some_and(|s| s.boundary.is_some()),
            _ => false,
        }
    }

    fn collect_struct(&mut self, s: &StructDecl) {
        if self.checked.structs.contains_key(&s.name) {
            return;
        }
        let mut fields = Vec::new();
        for field in &s.fields {
            let ty = self.resolve_type(&field.ty);
            fields.push((field.name.clone(), ty));
        }
        if fields.iter().map(|(n, _)| n).collect::<HashSet<_>>().len() != fields.len() {
            self.error(
                "AX-TYPE-001",
                format!("duplicate field in struct `{}`", s.name),
                s.span,
            );
        }
        self.checked.structs.insert(
            s.name.clone(),
            StructInfo {
                name: s.name.clone(),
                fields,
                boundary: s.boundary.clone(),
                invariants: s.invariants.clone(),
            },
        );
    }

    fn collect_enum(&mut self, e: &EnumDecl) {
        if self.checked.enums.contains_key(&e.name) {
            return;
        }
        let mut variants = Vec::new();
        for variant in &e.variants {
            let payload = variant.payload.as_ref().map(|t| self.resolve_type(t));
            if variants
                .iter()
                .any(|(n, _): &(String, _)| n == &variant.name)
            {
                self.error(
                    "AX-TYPE-001",
                    format!("duplicate variant `{}` in enum `{}`", variant.name, e.name),
                    variant.span,
                );
            }
            if matches!(variant.name.as_str(), "Some" | "None" | "Ok" | "Err") {
                self.error(
                    "AX-TYPE-001",
                    format!(
                        "variant name `{}` is reserved for builtin Option/Result constructors",
                        variant.name
                    ),
                    variant.span,
                );
            }
            variants.push((variant.name.clone(), payload));
        }
        self.checked.enums.insert(
            e.name.clone(),
            EnumInfo {
                name: e.name.clone(),
                variants,
            },
        );
    }

    fn collect_alias(&mut self, t: &TypeAliasDecl) {
        let base = self.resolve_type(&t.base);
        self.checked.aliases.insert(
            t.name.clone(),
            AliasInfo {
                name: t.name.clone(),
                base,
                predicate: t.predicate.clone(),
            },
        );
    }

    fn collect_fn(&mut self, f: &FnDecl) {
        if self.checked.fns.contains_key(&f.name) {
            return;
        }
        let mut params = Vec::new();
        let mut caps = Vec::new();
        let mut regions = Vec::new();
        let mut names = HashSet::new();
        for p in &f.params {
            if !names.insert(p.name().to_string()) {
                self.error(
                    "AX-TYPE-014",
                    format!("duplicate parameter `{}`", p.name()),
                    f.span,
                );
            }
            match p {
                Param::Value { name, ty, .. } => params.push(ParamInfo::Value {
                    name: name.clone(),
                    ty: self.resolve_type(ty),
                }),
                Param::Region { name, .. } => {
                    if regions.contains(name) {
                        self.error(
                            "AX-TYPE-014",
                            format!("duplicate region parameter `{name}`"),
                            f.span,
                        );
                    }
                    regions.push(name.clone());
                    params.push(ParamInfo::Region { name: name.clone() });
                }
                Param::Cap {
                    name, cap, span, ..
                } => {
                    if !is_known_capability(cap) {
                        self.error(
                            "AX-TYPE-013",
                            format!(
                                "unknown capability `{cap}` (known: {})",
                                CAPABILITIES.join(", ")
                            ),
                            *span,
                        );
                    }
                    caps.push(cap.clone());
                    params.push(ParamInfo::Cap {
                        name: name.clone(),
                        cap: cap.clone(),
                    });
                }
            }
        }
        let ret = self.resolve_type(&f.ret);
        self.checked.fns.insert(
            f.name.clone(),
            FnSig {
                is_test: f.is_test,
                name: f.name.clone(),
                decl_id: f.id,
                params,
                ret,
                caps,
                regions,
                requires: f.requires.clone(),
                ensures: f.ensures.clone(),
            },
        );
    }

    fn resolve_type(&mut self, t: &TypeExpr) -> Type {
        resolve_type_impl(&self.checked, t, &mut self.diagnostics)
    }

    fn error(&mut self, id: &str, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(Diagnostic::error(id, "type_error", message).at(0, span));
    }
}

fn resolve_type_impl(
    env: &CheckedProgram,
    t: &TypeExpr,
    diagnostics: &mut Vec<Diagnostic>,
) -> Type {
    match &t.kind {
        TypeKind::Name { name } => match name.as_str() {
            "U8" => Type::U8,
            "U32" => Type::U32,
            "U64" => Type::U64,
            "I64" => Type::I64,
            "F64" => Type::F64,
            "Bool" => Type::Bool,
            "Str" => Type::Str,
            "Bytes" => Type::Bytes,
            "Unit" => Type::Unit,
            other => {
                if env.structs.contains_key(other)
                    || env.enums.contains_key(other)
                    || env.aliases.contains_key(other)
                {
                    Type::Named(other.to_string())
                } else {
                    diagnostics.push(
                        Diagnostic::error(
                            "AX-TYPE-002",
                            "type_error",
                            format!("unknown type `{other}`"),
                        )
                        .at(t.id, t.span),
                    );
                    Type::Error
                }
            }
        },
        TypeKind::List { elem } => Type::List(Box::new(resolve_type_impl(env, elem, diagnostics))),
        TypeKind::Map { key, value } => Type::Map(
            Box::new(resolve_type_impl(env, key, diagnostics)),
            Box::new(resolve_type_impl(env, value, diagnostics)),
        ),
        TypeKind::Option { elem } => {
            Type::Option(Box::new(resolve_type_impl(env, elem, diagnostics)))
        }
        TypeKind::Result { ok, err } => Type::Result(
            Box::new(resolve_type_impl(env, ok, diagnostics)),
            Box::new(resolve_type_impl(env, err, diagnostics)),
        ),
        TypeKind::Own { region, inner } => Type::Own {
            region: region.clone(),
            inner: Box::new(resolve_type_impl(env, inner, diagnostics)),
        },
        TypeKind::Borrow { region, inner } => Type::Borrow {
            region: region.clone(),
            inner: Box::new(resolve_type_impl(env, inner, diagnostics)),
        },
    }
}

/// Resolve a `TypeExpr` against a checked program, discarding diagnostics.
/// Used by downstream passes (SMT, codegen) on already-validated programs.
pub fn type_from_expr(env: &CheckedProgram, t: &TypeExpr) -> Type {
    let mut sink = Vec::new();
    resolve_type_impl(env, t, &mut sink)
}

// ---------------------------------------------------------------------------
// Function body checking
// ---------------------------------------------------------------------------

struct BodyChecker<'a> {
    env: &'a CheckedProgram,
    fn_name: String,
    ret: Type,
    scopes: Vec<HashMap<String, Type>>,
    regions: Vec<String>,
    loop_depth: usize,
    diagnostics: &'a mut Vec<Diagnostic>,
    expr_types: &'a mut Core,
}

impl<'a> BodyChecker<'a> {
    fn new(
        env: &'a CheckedProgram,
        f: &FnDecl,
        diagnostics: &'a mut Vec<Diagnostic>,
        expr_types: &'a mut Core,
    ) -> Self {
        let sig = env.fns.get(&f.name);
        let (ret, regions) = match sig {
            Some(sig) => (sig.ret.clone(), sig.regions.clone()),
            None => (Type::Error, Vec::new()),
        };
        let mut checker = Self {
            env,
            fn_name: f.name.clone(),
            ret,
            scopes: vec![HashMap::new()],
            regions,
            loop_depth: 0,
            diagnostics,
            expr_types,
        };
        if let Some(sig) = sig {
            for param in &sig.params {
                if let ParamInfo::Value { name, ty } = param {
                    checker.scopes[0].insert(name.clone(), ty.clone());
                }
            }
        }
        checker
    }

    fn for_predicate(
        env: &'a CheckedProgram,
        alias: &AliasInfo,
        diagnostics: &'a mut Vec<Diagnostic>,
        expr_types: &'a mut Core,
    ) -> Self {
        let mut scope = HashMap::new();
        scope.insert("self".to_string(), alias.base.clone());
        Self {
            env,
            fn_name: format!("refinement<{}>", alias.name),
            ret: Type::Bool,
            scopes: vec![scope],
            regions: Vec::new(),
            loop_depth: 0,
            diagnostics,
            expr_types,
        }
    }

    fn for_struct_invariant(
        env: &'a CheckedProgram,
        info: &StructInfo,
        diagnostics: &'a mut Vec<Diagnostic>,
        expr_types: &'a mut Core,
    ) -> Self {
        let mut scope = HashMap::new();
        scope.insert("self".to_string(), Type::Named(info.name.clone()));
        Self {
            env,
            fn_name: format!("invariant<{}>", info.name),
            ret: Type::Bool,
            scopes: vec![scope],
            regions: Vec::new(),
            loop_depth: 0,
            diagnostics,
            expr_types,
        }
    }

    fn check(&mut self, f: &FnDecl) {
        if f.is_test {
            if f.is_pub || f.name == "main" || !f.ensures.is_empty() {
                self.error(
                    "AX-TYPE-016",
                    "runtime tests cannot be public, main, or have postconditions",
                    f.id,
                    f.span,
                );
            }
            let has_value_params = f.params.iter().any(|p| matches!(p, Param::Value { .. }));
            if has_value_params {
                self.error(
                    "AX-TYPE-016",
                    format!("`@test` function `{}` cannot take value parameters", f.name),
                    f.id,
                    f.span,
                );
            }
            if !matches!(self.env.resolve_named(&self.ret), Type::Unit | Type::Error) {
                self.error(
                    "AX-TYPE-016",
                    format!(
                        "`@test` function `{}` must return `Unit`, found `{}`",
                        f.name, self.ret
                    ),
                    f.id,
                    f.span,
                );
            }
        }
        for req in &f.requires {
            let ty = self.check_expr(req, Some(&Type::Bool));
            if !matches!(self.env.resolve_named(&ty), Type::Bool | Type::Error) {
                self.error(
                    "AX-TYPE-003",
                    format!("`requires` clause must be Bool, found `{ty}`"),
                    req.id,
                    req.span,
                );
            }
        }
        if !f.ensures.is_empty() {
            self.scopes
                .push(HashMap::from([("result".to_string(), self.ret.clone())]));
            for ens in &f.ensures {
                let ty = self.check_expr(ens, Some(&Type::Bool));
                if !matches!(self.env.resolve_named(&ty), Type::Bool | Type::Error) {
                    self.error(
                        "AX-TYPE-003",
                        format!("`ensures` clause must be Bool, found `{ty}`"),
                        ens.id,
                        ens.span,
                    );
                }
            }
            self.scopes.pop();
        }
        let returns = self.check_block(&f.body);
        let ret = self.env.resolve_named(&self.ret);
        if !matches!(ret, Type::Unit | Type::Never | Type::Error) && !returns {
            self.error(
                "AX-TYPE-004",
                format!(
                    "function `{}` can complete without returning a value of type `{}`",
                    self.fn_name, self.ret
                ),
                f.id,
                f.span,
            );
        }
    }

    fn check_predicate(&mut self, predicate: &Expr) {
        let ty = self.check_expr(predicate, Some(&Type::Bool));
        let resolved = self.env.resolve_named(&ty);
        if !matches!(resolved, Type::Bool | Type::Error) {
            self.error(
                "AX-TYPE-003",
                format!("refinement predicate must be Bool, found `{ty}`"),
                predicate.id,
                predicate.span,
            );
        }
    }

    fn error(&mut self, id: &str, message: impl Into<String>, node: NodeId, span: Span) {
        self.diagnostics
            .push(Diagnostic::error(id, "type_error", message).at(node, span));
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str, ty: Type, node: NodeId, span: Span) {
        let already_declared = self.scopes.iter().any(|scope| scope.contains_key(name));
        if already_declared {
            self.error(
                "AX-TYPE-012",
                format!("`{name}` is already declared in this scope; Axiom forbids shadowing"),
                node,
                span,
            );
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), ty);
        }
    }

    fn lookup(&self, name: &str) -> Option<Type> {
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }

    fn resolve_type_expr(&mut self, t: &TypeExpr) -> Type {
        resolve_type_impl(self.env, t, self.diagnostics)
    }

    fn compatible(&self, expected: &Type, actual: &Type) -> bool {
        if actual.is_error() || expected.is_error() || matches!(actual, Type::Never) {
            return true;
        }
        let e = self.env.normalize(expected);
        let a = self.env.normalize(actual);
        match (&e, &a) {
            (Type::List(x), Type::List(y)) | (Type::Option(x), Type::Option(y)) => {
                self.compatible(x, y)
            }
            (Type::Map(k1, v1), Type::Map(k2, v2)) => {
                self.compatible(k1, k2) && self.compatible(v1, v2)
            }
            (Type::Result(o1, e1), Type::Result(o2, e2)) => {
                self.compatible(o1, o2) && self.compatible(e1, e2)
            }
            (
                Type::Own { inner: i1, .. } | Type::Borrow { inner: i1, .. },
                Type::Own { inner: i2, .. } | Type::Borrow { inner: i2, .. },
            ) => self.compatible(i1, i2),
            (Type::Own { inner, .. } | Type::Borrow { inner, .. }, other) => {
                self.compatible(inner, other)
            }
            (other, Type::Own { inner, .. } | Type::Borrow { inner, .. }) => {
                self.compatible(other, inner)
            }
            _ => e == a,
        }
    }

    fn expect_condition(&mut self, expr: &Expr) -> bool {
        let ty = self.check_expr(expr, Some(&Type::Bool));
        match self.env.resolve_named(&ty) {
            Type::Bool | Type::Error => true,
            other => {
                self.error(
                    "AX-TYPE-003",
                    format!("condition must be Bool, found `{other}`"),
                    expr.id,
                    expr.span,
                );
                false
            }
        }
    }

    /// Returns true when the block definitely returns.
    fn check_block(&mut self, block: &Block) -> bool {
        self.push_scope();
        let mut returns = false;
        for stmt in &block.stmts {
            let stmt_returns = self.check_stmt(stmt);
            returns = returns || stmt_returns;
        }
        self.pop_scope();
        returns
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> bool {
        match &stmt.kind {
            StmtKind::Let { name, ty, init } => {
                let annotation = ty.as_ref().map(|t| self.resolve_type_expr(t));
                let actual = self.check_expr(init, annotation.as_ref());
                // Infer only from the initializer. Later uses cannot widen a
                // refinement or silently choose a width for an integer literal.
                let declared = annotation.unwrap_or_else(|| actual.clone());
                if !self.compatible(&declared, &actual) {
                    self.error(
                        "AX-TYPE-003",
                        format!("cannot initialize `{name}: {declared}` with `{actual}`"),
                        init.id,
                        init.span,
                    );
                }
                self.declare(name, declared, stmt.id, stmt.span);
                false
            }
            StmtKind::Assign { name, value } => {
                match self.lookup(name) {
                    Some(ty) => {
                        let actual = self.check_expr(value, Some(&ty));
                        if !self.compatible(&ty, &actual) {
                            self.error(
                                "AX-TYPE-003",
                                format!("cannot assign `{actual}` to `{name}: {ty}`"),
                                value.id,
                                value.span,
                            );
                        }
                    }
                    None => {
                        self.error(
                            "AX-TYPE-006",
                            format!("unknown variable `{name}`"),
                            stmt.id,
                            stmt.span,
                        );
                        self.check_expr(value, None);
                    }
                }
                false
            }
            StmtKind::ExprStmt { expr } => {
                let ty = self.check_expr(expr, None);
                let resolved = self.env.resolve_named(&ty);
                if !matches!(resolved, Type::Unit | Type::Never | Type::Error) {
                    self.error(
                        "AX-TYPE-009",
                        format!(
                            "expression statement must have type Unit, found `{ty}`; bind the value with an explicit `let`"
                        ),
                        expr.id,
                        expr.span,
                    );
                }
                matches!(resolved, Type::Never)
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expect_condition(cond);
                let then_returns = self.check_block(then_block);
                let else_returns = match else_block {
                    Some(block) => self.check_block(block),
                    None => false,
                };
                then_returns && else_returns
            }
            StmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                self.expect_condition(cond);
                for inv in invariants {
                    let ty = self.check_expr(inv, Some(&Type::Bool));
                    let resolved = self.env.resolve_named(&ty);
                    if !matches!(resolved, Type::Bool | Type::Error) {
                        self.error(
                            "AX-TYPE-003",
                            format!("`invariant` clause must be Bool, found `{ty}`"),
                            inv.id,
                            inv.span,
                        );
                    }
                }
                if let Some(metric) = decreases {
                    let ty = self.check_expr(metric, None);
                    let resolved = self.env.resolve_named(&ty);
                    if !resolved.is_integer() && !resolved.is_error() {
                        self.error(
                            "AX-TYPE-003",
                            format!("`decreases` metric must be an integer, found `{ty}`"),
                            metric.id,
                            metric.span,
                        );
                    }
                }
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
                false
            }
            StmtKind::For { item, iter, body } => {
                let iter_ty = self.check_expr(iter, None);
                let elem = match self.env.resolve_named(&iter_ty) {
                    Type::List(inner) => *inner,
                    Type::Bytes => Type::U8,
                    Type::Error => Type::Error,
                    other => {
                        self.error(
                            "AX-TYPE-003",
                            format!("`for` requires `List[_]` or `Bytes`, found `{other}`"),
                            iter.id,
                            iter.span,
                        );
                        Type::Error
                    }
                };
                self.push_scope();
                self.declare(item, elem, stmt.id, stmt.span);
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
                self.pop_scope();
                false
            }
            StmtKind::Match { subject, arms } => {
                let subject_ty = self.check_expr(subject, None);
                self.check_match(&subject_ty, arms, stmt.id, stmt.span)
            }
            StmtKind::Region { name, body } => {
                if self.regions.contains(name) {
                    self.error(
                        "AX-TYPE-014",
                        format!("region `{name}` is already in scope"),
                        stmt.id,
                        stmt.span,
                    );
                }
                self.regions.push(name.clone());
                let returns = self.check_block(body);
                self.regions.pop();
                returns
            }
            StmtKind::Return { value } => {
                let ret = self.ret.clone();
                let actual = self.check_expr(value, Some(&ret));
                if !self.compatible(&ret, &actual) {
                    self.error(
                        "AX-TYPE-003",
                        format!("cannot return `{actual}` from a function returning `{ret}`"),
                        value.id,
                        value.span,
                    );
                }
                true
            }
            StmtKind::Break => {
                if self.loop_depth == 0 {
                    self.error(
                        "AX-TYPE-015",
                        "`break` can only be used inside a `while` or `for` loop",
                        stmt.id,
                        stmt.span,
                    );
                }
                false
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    self.error(
                        "AX-TYPE-015",
                        "`continue` can only be used inside a `while` or `for` loop",
                        stmt.id,
                        stmt.span,
                    );
                }
                false
            }
        }
    }

    fn check_match(
        &mut self,
        subject: &Type,
        arms: &[MatchArm],
        stmt_id: NodeId,
        span: Span,
    ) -> bool {
        let subj = self.env.resolve_named(subject);
        let mut covered: HashSet<String> = HashSet::new();
        let mut has_wildcard = false;
        let mut all_return = !arms.is_empty();

        for arm in arms {
            match &arm.pattern {
                Pattern::Wildcard | Pattern::Binding { .. } => has_wildcard = true,
                Pattern::Variant { variant, .. } => {
                    covered.insert(variant.clone());
                }
                Pattern::BoolLit { value } => {
                    covered.insert(value.to_string());
                }
                _ => {}
            }
            self.push_scope();
            self.check_pattern(&arm.pattern, &subj, arm.id, arm.span);
            let returns = self.check_block(&arm.body);
            all_return = all_return && returns;
            self.pop_scope();
        }

        let exhaustive = has_wildcard
            || match &subj {
                Type::Bool => covered.contains("true") && covered.contains("false"),
                Type::Option(_) => covered.contains("Some") && covered.contains("None"),
                Type::Result(_, _) => covered.contains("Ok") && covered.contains("Err"),
                Type::Named(name) => match self.env.enums.get(name) {
                    Some(info) => info.variants.iter().all(|(v, _)| covered.contains(v)),
                    None => false,
                },
                Type::Error => true,
                _ => false,
            };

        if !exhaustive {
            let missing = match &subj {
                Type::Bool => ["true", "false"]
                    .iter()
                    .filter(|v| !covered.contains(**v))
                    .map(|v| format!("`{v}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                Type::Option(_) => ["Some", "None"]
                    .iter()
                    .filter(|v| !covered.contains(**v))
                    .map(|v| format!("`{v}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                Type::Result(_, _) => ["Ok", "Err"]
                    .iter()
                    .filter(|v| !covered.contains(**v))
                    .map(|v| format!("`{v}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                Type::Named(name) => match self.env.enums.get(name) {
                    Some(info) => info
                        .variants
                        .iter()
                        .filter(|(v, _)| !covered.contains(v))
                        .map(|(v, _)| format!("`{v}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    None => "a wildcard arm".to_string(),
                },
                _ => "a wildcard arm".to_string(),
            };
            self.error(
                "AX-TYPE-005",
                format!("non-exhaustive match: missing {missing}"),
                stmt_id,
                span,
            );
        }

        all_return && exhaustive
    }

    fn check_pattern(&mut self, pattern: &Pattern, subject: &Type, node: NodeId, span: Span) {
        match pattern {
            Pattern::Wildcard => {}
            Pattern::Binding { name } => self.declare(name, subject.clone(), node, span),
            Pattern::IntLit { value } => {
                let resolved = self.env.resolve_named(subject);
                if !matches!(
                    resolved,
                    Type::U8 | Type::U32 | Type::U64 | Type::I64 | Type::Error
                ) {
                    self.error(
                        "AX-TYPE-003",
                        format!("integer pattern cannot match `{subject}`"),
                        node,
                        span,
                    );
                } else {
                    let out_of_range = resolved
                        .integer()
                        .is_some_and(|width| i128::from(*value) > width.bounds().1);
                    if out_of_range {
                        self.error(
                            "AX-TYPE-016",
                            format!("integer pattern `{value}` is out of range for `{resolved}`"),
                            node,
                            span,
                        );
                    }
                }
            }
            Pattern::BoolLit { .. } => {
                if !matches!(subject, Type::Bool | Type::Error) {
                    self.error(
                        "AX-TYPE-003",
                        format!("boolean pattern cannot match `{subject}`"),
                        node,
                        span,
                    );
                }
            }
            Pattern::StrLit { .. } => {
                if !matches!(subject, Type::Str | Type::Error) {
                    self.error(
                        "AX-TYPE-003",
                        format!("string pattern cannot match `{subject}`"),
                        node,
                        span,
                    );
                }
            }
            Pattern::Variant {
                enum_name,
                variant,
                payload,
            } => {
                let payload_ty = match (subject, enum_name) {
                    (Type::Option(inner), None) if variant == "Some" => Some((**inner).clone()),
                    (Type::Option(_), None) if variant == "None" => None,
                    (Type::Result(ok, _), None) if variant == "Ok" => Some((**ok).clone()),
                    (Type::Result(_, err), None) if variant == "Err" => Some((**err).clone()),
                    (Type::Named(name), Some(en)) => {
                        if name != en {
                            self.error(
                                "AX-TYPE-003",
                                format!("pattern enum `{en}` cannot match subject `{name}`"),
                                node,
                                span,
                            );
                        }
                        match self.env.enums.get(name) {
                            Some(info) => info.variant(variant).cloned().flatten(),
                            None => None,
                        }
                    }
                    (Type::Named(name), None) => match self.env.enums.get(name) {
                        Some(info) => info.variant(variant).cloned().flatten(),
                        None => None,
                    },
                    (Type::Error, _) => None,
                    _ => {
                        self.error(
                            "AX-TYPE-003",
                            format!("variant pattern cannot match `{subject}`"),
                            node,
                            span,
                        );
                        None
                    }
                };
                match (payload, payload_ty) {
                    (Some(inner), Some(ty)) => self.check_pattern(inner, &ty, node, span),
                    (Some(inner), None) => self.check_pattern(inner, &Type::Error, node, span),
                    (None, Some(_)) => self.error(
                        "AX-TYPE-003",
                        format!("variant `{variant}` requires a payload pattern"),
                        node,
                        span,
                    ),
                    (None, None) => {}
                }
            }
        }
    }

    fn is_int_literal(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::IntLit { .. } => true,
            ExprKind::Paren { inner } => self.is_int_literal(inner),
            _ => false,
        }
    }

    fn check_expr(&mut self, expr: &Expr, expected: Option<&Type>) -> Type {
        let mut resolution = Resolution::Plain;
        let ty = self.check_expr_inner(expr, expected, &mut resolution);
        self.expr_types.insert(
            expr.id,
            CoreExpr::lower(self.env, expr, ty.clone(), resolution),
        );
        ty
    }

    fn check_expr_inner(
        &mut self,
        expr: &Expr,
        expected: Option<&Type>,
        resolution: &mut Resolution,
    ) -> Type {
        match &expr.kind {
            ExprKind::IntLit { value } => {
                let expected = expected.map(|t| self.env.resolve_named(t));
                match expected {
                    Some(t) if t.is_integer() => {
                        let out_of_range = t
                            .integer()
                            .is_some_and(|width| i128::from(*value) > width.bounds().1);
                        if out_of_range {
                            self.error(
                                "AX-TYPE-016",
                                format!("integer literal `{value}` is out of range for `{t}`"),
                                expr.id,
                                expr.span,
                            );
                        }
                        t
                    }
                    Some(other) => {
                        self.error(
                            "AX-TYPE-003",
                            format!(
                                "integer literal cannot have type `{other}` (Axiom has no implicit conversions)"
                            ),
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                    None => {
                        self.error(
                            "AX-TYPE-010",
                            "integer literal requires a type context; annotate the binding, for example `let name: U64 = 0`",
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                }
            }
            ExprKind::FloatLit { .. } => Type::F64,
            ExprKind::BoolLit { .. } => Type::Bool,
            ExprKind::StrLit { .. } => Type::Str,
            ExprKind::BytesLit { .. } => Type::Bytes,
            ExprKind::Unit => Type::Unit,
            ExprKind::Ident { name } => match self.lookup(name) {
                Some(ty) => ty,
                None => {
                    self.error(
                        "AX-TYPE-006",
                        format!("unknown variable `{name}`"),
                        expr.id,
                        expr.span,
                    );
                    Type::Error
                }
            },
            ExprKind::Field { base, field } => {
                let base_ty = self.check_expr(base, None);
                match self.env.resolve_named(&base_ty) {
                    Type::Named(name) => match self.env.structs.get(&name) {
                        Some(info) => match info.fields.iter().find(|(f, _)| f == field) {
                            Some((_, ty)) => ty.clone(),
                            None => {
                                self.error(
                                    "AX-TYPE-008",
                                    format!("struct `{name}` has no field `{field}`"),
                                    expr.id,
                                    expr.span,
                                );
                                Type::Error
                            }
                        },
                        None => {
                            self.error(
                                "AX-TYPE-008",
                                format!("type `{name}` has no fields"),
                                expr.id,
                                expr.span,
                            );
                            Type::Error
                        }
                    },
                    Type::Error => Type::Error,
                    other => {
                        self.error(
                            "AX-TYPE-008",
                            format!("type `{other}` has no fields"),
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                }
            }
            ExprKind::Call { callee, args } => self.check_call(callee, args, expected, resolution),
            ExprKind::StructLit { name, fields } => self.check_struct_lit(name, fields, expr),
            ExprKind::EnumCtor {
                enum_name,
                variant,
                payload,
            } => self.check_enum_ctor(
                enum_name.as_deref(),
                variant,
                payload.as_deref(),
                expr,
                expected,
            ),
            ExprKind::Binary { op, left, right } => {
                self.check_binary(*op, left, right, expr, expected)
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnOp::Neg => {
                    let expected_num = expected
                        .map(|t| self.env.resolve_named(t))
                        .filter(|t| t.is_numeric());
                    // Allow `-9223372036854775808` (`I64::MIN`) without flagging
                    // `9223372036854775808` as out of range for `I64`.
                    if matches!(expected_num, Some(Type::I64) | None) && core::min_magnitude(inner)
                    {
                        return Type::I64;
                    }
                    let ty = self.check_expr(inner, expected_num.as_ref());
                    let resolved = self.env.resolve_named(&ty);
                    if matches!(resolved, Type::I64 | Type::F64 | Type::Error) {
                        resolved
                    } else {
                        self.error(
                            "AX-TYPE-011",
                            format!(
                                "unary `-` requires a signed numeric operand (`I64` or `F64`), found `{ty}`"
                            ),
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                }
                UnOp::Not => {
                    let ty = self.check_expr(inner, Some(&Type::Bool));
                    match self.env.resolve_named(&ty) {
                        Type::Bool | Type::Error => Type::Bool,
                        other => {
                            self.error(
                                "AX-TYPE-011",
                                format!("`not` requires Bool, found `{other}`"),
                                expr.id,
                                expr.span,
                            );
                            Type::Error
                        }
                    }
                }
            },
            ExprKind::Index { base, index } => {
                let base_ty = self.check_expr(base, None);
                let index_ty = self.check_expr(index, Some(&Type::U64));
                if !self.compatible(&Type::U64, &index_ty) {
                    self.error(
                        "AX-TYPE-003",
                        format!("index must be U64, found `{index_ty}`"),
                        index.id,
                        index.span,
                    );
                }
                match self.env.resolve_named(&base_ty) {
                    Type::List(inner) => {
                        *resolution = Resolution::Index(IndexKind::List);
                        *inner
                    }
                    Type::Bytes => {
                        *resolution = Resolution::Index(IndexKind::Bytes);
                        Type::U8
                    }
                    Type::Str => {
                        *resolution = Resolution::Index(IndexKind::Utf8);
                        Type::U8
                    }
                    Type::Error => Type::Error,
                    other => {
                        self.error(
                            "AX-TYPE-011",
                            format!("type `{other}` cannot be indexed"),
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                }
            }
            ExprKind::Try { expr: inner } => {
                let ret_resolved = self.env.resolve_named(&self.ret);
                let inner_expected = match (&ret_resolved, expected) {
                    (Type::Result(_, err), Some(ok)) => {
                        Some(Type::Result(Box::new(ok.clone()), err.clone()))
                    }
                    (Type::Option(_), Some(ok)) => Some(Type::Option(Box::new(ok.clone()))),
                    _ => None,
                };
                let inner_ty = self.check_expr(inner, inner_expected.as_ref());
                match self.env.resolve_named(&inner_ty) {
                    Type::Result(ok, err) => {
                        match &ret_resolved {
                            Type::Result(_, ret_err) => {
                                if !self.compatible(ret_err, &err) {
                                    self.error(
                                        "AX-TYPE-003",
                                        format!(
                                            "`?` error type `{err}` does not match function return error type `{ret_err}`"
                                        ),
                                        expr.id,
                                        expr.span,
                                    );
                                }
                            }
                            Type::Error => {}
                            other => {
                                self.error(
                                    "AX-TYPE-011",
                                    format!(
                                        "`?` on `Result` requires the enclosing function to return `Result[_, _]`, found `{other}`"
                                    ),
                                    expr.id,
                                    expr.span,
                                );
                            }
                        }
                        *ok
                    }
                    Type::Option(ok) => {
                        if !matches!(ret_resolved, Type::Option(_) | Type::Error) {
                            self.error(
                                "AX-TYPE-011",
                                format!(
                                    "`?` on `Option` requires the enclosing function to return `Option[_]`, found `{ret_resolved}`"
                                ),
                                expr.id,
                                expr.span,
                            );
                        }
                        *ok
                    }
                    Type::Error => Type::Error,
                    other => {
                        self.error(
                            "AX-TYPE-011",
                            format!("`?` requires `Result[_, _]` or `Option[_]`, found `{other}`"),
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                }
            }
            ExprKind::If {
                cond,
                then_value,
                else_value,
            } => {
                self.expect_condition(cond);
                let (first, second) =
                    if self.is_int_literal(then_value) && !self.is_int_literal(else_value) {
                        (else_value, then_value)
                    } else {
                        (then_value, else_value)
                    };
                let a = self.check_expr(first, expected);
                let b = self.check_expr(second, Some(&a));
                let ty = self.env.resolve_named(&a);
                if a.is_error() || b.is_error() {
                    Type::Error
                } else if ty == self.env.resolve_named(&b) && (ty.is_integer() || ty == Type::Bool)
                {
                    ty
                } else {
                    self.error(
                        "AX-TYPE-011",
                        format!("if branches must both be Bool or the same integer type, found `{a}` and `{b}`"),
                        expr.id,
                        expr.span,
                    );
                    Type::Error
                }
            }
            ExprKind::Paren { inner } => self.check_expr(inner, expected),
        }
    }

    fn check_binary(
        &mut self,
        op: BinOp,
        left: &Expr,
        right: &Expr,
        expr: &Expr,
        expected: Option<&Type>,
    ) -> Type {
        match op {
            BinOp::And | BinOp::Or => {
                let lt = self.check_expr(left, Some(&Type::Bool));
                let rt = self.check_expr(right, Some(&Type::Bool));
                for ty in [&lt, &rt] {
                    if !matches!(self.env.resolve_named(ty), Type::Bool | Type::Error) {
                        self.error(
                            "AX-TYPE-011",
                            format!("`{op}` requires Bool operands, found `{lt}` and `{rt}`"),
                            expr.id,
                            expr.span,
                        );
                        break;
                    }
                }
                Type::Bool
            }
            _ => {
                let expected_operand = expected
                    .map(|t| self.env.resolve_named(t))
                    .filter(|t| t.is_numeric());
                let (lt, rt) = if self.is_int_literal(left) && !self.is_int_literal(right) {
                    let rt = self.check_expr(right, expected_operand.as_ref());
                    let lt = self.check_expr(left, Some(&rt));
                    (lt, rt)
                } else {
                    let lt = self.check_expr(left, expected_operand.as_ref());
                    let rt = self.check_expr(right, Some(&lt));
                    (lt, rt)
                };
                let l = self.env.resolve_named(&lt);
                let r = self.env.resolve_named(&rt);
                if op.is_arithmetic() {
                    if l.is_numeric() && l == r {
                        l
                    } else if l.is_error() || r.is_error() {
                        Type::Error
                    } else {
                        self.error(
                            "AX-TYPE-011",
                            format!(
                                "`{op}` requires matching numeric operands, found `{l}` and `{r}`"
                            ),
                            expr.id,
                            expr.span,
                        );
                        Type::Error
                    }
                } else if op.is_comparison() {
                    if l == r || l.is_error() || r.is_error() {
                        let orderable = l.is_numeric() || l == Type::Str || l == Type::Bool;
                        if matches!(op, BinOp::Eq | BinOp::Ne) || orderable {
                            Type::Bool
                        } else {
                            self.error(
                                "AX-TYPE-011",
                                format!("type `{l}` cannot be ordered with `{op}`"),
                                expr.id,
                                expr.span,
                            );
                            Type::Bool
                        }
                    } else {
                        let (msg, fix_kind) = match (&l, &r) {
                            (Type::Option(inner), other) | (other, Type::Option(inner))
                                if self.env.resolve_named(inner) == *other =>
                            {
                                (
                                    format!(
                                        "cannot compare `{l}` with `{r}`; unwrap the Option first (e.g., `is_some(x) and unwrap_some(x) == ...`)"
                                    ),
                                    Some("unwrap_option_with_unwrap_some"),
                                )
                            }
                            (Type::Result(inner, _), other) | (other, Type::Result(inner, _))
                                if self.env.resolve_named(inner) == *other =>
                            {
                                (
                                    format!(
                                        "cannot compare `{l}` with `{r}`; unwrap the Result first (e.g., `is_ok(x) and unwrap_ok(x) == ...`)"
                                    ),
                                    Some("unwrap_result_with_unwrap_ok"),
                                )
                            }
                            _ => (format!("cannot compare `{l}` with `{r}`"), None),
                        };
                        let mut diag = Diagnostic::error("AX-TYPE-003", "type_error", msg)
                            .at(expr.id, expr.span);
                        if let Some(kind) = fix_kind {
                            diag = diag.with_fix_kind(kind);
                        }
                        self.diagnostics.push(diag);
                        Type::Bool
                    }
                } else {
                    Type::Error
                }
            }
        }
    }

    fn check_arg(
        &mut self,
        name: &str,
        args: &[Expr],
        index: usize,
        expected: &Type,
        node: NodeId,
        span: Span,
    ) -> Type {
        match args.get(index) {
            Some(arg) => {
                let actual = self.check_expr(arg, Some(expected));
                if !self.compatible(expected, &actual) {
                    self.error(
                        "AX-TYPE-003",
                        format!(
                            "argument {} of `{name}` expects `{expected}`, found `{actual}`",
                            index + 1
                        ),
                        arg.id,
                        arg.span,
                    );
                }
                actual
            }
            None => {
                self.error(
                    "AX-TYPE-007",
                    format!("`{name}` is missing argument {}", index + 1),
                    node,
                    span,
                );
                Type::Error
            }
        }
    }

    // Only follow fields of a named record or of an exactly indexed
    // record. An arbitrary call could hide a dependency on a bound index.
    fn index_record_source(&self, expr: &Expr) -> bool {
        match self
            .expr_types
            .get(&expr.id)
            .and_then(|t| t.operation(expr))
        {
            Some(Op::Ident(_)) => true,
            Some(Op::Index(IndexKind::List, list, index)) => {
                self.index_list_source(list) && self.index_predicate_term(index)
            }
            _ => false,
        }
    }

    fn index_list_source(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Ident { .. } => true,
            ExprKind::Field { base, .. } => self.index_record_source(base),
            _ => false,
        }
    }

    // The quantified body must lower to an exact SMT term. In particular,
    // an opaque result from a call could accidentally be shared by all indices.
    fn index_predicate_term(&self, expr: &Expr) -> bool {
        let Some(typed) = self.expr_types.get(&expr.id) else {
            return false;
        };
        if !matches!(typed.ty, Type::Bool | Type::U64) {
            return false;
        }
        match typed.operation(expr) {
            Some(Op::Bool(_) | Op::Int(_, _) | Op::Ident(_)) => true,
            Some(Op::Field(base, _)) => self.index_record_source(base),
            // check_builtin validates each binder, end and predicate in its
            // own scope. Do not walk the inner predicate a second time.
            Some(Op::Builtin(Builtin::AllIndices, [_, _, _])) => true,
            Some(Op::Paren(arg) | Op::Unary(UnOp::Not, arg)) => self.index_predicate_term(arg),
            Some(Op::Binary(op, _, a, b))
                if op.is_comparison()
                    || matches!(op, BinOp::And | BinOp::Or | BinOp::Add | BinOp::Sub) =>
            {
                self.index_predicate_term(a) && self.index_predicate_term(b)
            }
            Some(Op::If(guard, yes, no)) => [guard, yes, no]
                .into_iter()
                .all(|part| self.index_predicate_term(part)),
            Some(Op::Index(IndexKind::List, base, index)) => {
                self.index_list_source(base) && self.index_predicate_term(index)
            }
            Some(Op::Builtin(Builtin::ListLen, [base])) => self.index_list_source(base),
            _ => false,
        }
    }

    fn check_builtin(
        &mut self,
        builtin: Builtin,
        args: &[Expr],
        call: &Expr,
        expected: Option<&Type>,
    ) -> Type {
        let name = builtin.name();
        let arity = builtin.arity();
        if args.len() != arity {
            self.error(
                "AX-TYPE-007",
                format!("`{name}` expects {arity} argument(s), found {}", args.len()),
                call.id,
                call.span,
            );
        }
        match builtin {
            Builtin::Utf8Len | Builtin::StrLen => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                Type::U64
            }
            Builtin::BytesLen => {
                self.check_arg(name, args, 0, &Type::Bytes, call.id, call.span);
                Type::U64
            }
            Builtin::AllIndices => {
                let [end, binder, body] = args else {
                    return Type::Error;
                };
                let ExprKind::Ident { name: index } = &binder.kind else {
                    self.error(
                        "AX-TYPE-003",
                        "all_indices needs a fresh index name as its second argument",
                        binder.id,
                        binder.span,
                    );
                    return Type::Error;
                };
                if matches!(
                    index.as_str(),
                    "self" | "result" | "_" | "Self" | "crate" | "super"
                ) {
                    self.error(
                        "AX-TYPE-012",
                        "reserved name for all_indices index",
                        binder.id,
                        binder.span,
                    );
                    return Type::Error;
                }
                self.check_arg(name, args, 0, &Type::U64, call.id, call.span);
                self.push_scope();
                self.declare(index, Type::U64, binder.id, binder.span);
                self.check_expr(binder, None);
                self.check_arg(name, args, 2, &Type::Bool, call.id, call.span);
                self.pop_scope();
                for expr in [end, body] {
                    if !self.index_predicate_term(expr) {
                        self.error(
                            "AX-TYPE-003",
                            "all_indices supports U64 and Bool values, addition, subtraction, comparisons, Boolean operators, if, list_len and direct U64 or Bool list reads",
                            expr.id,
                            expr.span,
                        );
                    }
                }
                Type::Bool
            }
            Builtin::ListPrefixLt | Builtin::ListPrefixLe => {
                self.check_arg(
                    name,
                    args,
                    0,
                    &Type::List(Box::new(Type::U64)),
                    call.id,
                    call.span,
                );
                self.check_arg(name, args, 1, &Type::U64, call.id, call.span);
                self.check_arg(name, args, 2, &Type::U64, call.id, call.span);
                Type::Bool
            }
            Builtin::ListLen => {
                match args.first() {
                    Some(arg) => match self.env.resolve_named(&self.check_expr(arg, None)) {
                        Type::List(_) | Type::Error => {}
                        other => {
                            self.error(
                                "AX-TYPE-003",
                                format!("`list_len` expects List[_], found `{other}`"),
                                arg.id,
                                arg.span,
                            );
                        }
                    },
                    None => self.error(
                        "AX-TYPE-007",
                        "`list_len` is missing argument 1",
                        call.id,
                        call.span,
                    ),
                }
                Type::U64
            }
            Builtin::Log | Builtin::LogWarn => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                Type::Unit
            }
            Builtin::ClockNow => Type::I64,
            Builtin::RandomU64 => Type::U64,
            Builtin::FsRead => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                Type::Result(Box::new(Type::Str), Box::new(Type::Str))
            }
            Builtin::FsWrite => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                self.check_arg(name, args, 1, &Type::Str, call.id, call.span);
                Type::Result(Box::new(Type::Unit), Box::new(Type::Str))
            }
            Builtin::StrContains => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                self.check_arg(name, args, 1, &Type::Str, call.id, call.span);
                Type::Bool
            }
            Builtin::StrSplit => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                self.check_arg(name, args, 1, &Type::Str, call.id, call.span);
                Type::List(Box::new(Type::Str))
            }
            Builtin::ListGet | Builtin::ListRemoveAt => {
                let list_ty = self.check_arg(
                    name,
                    args,
                    0,
                    &Type::List(Box::new(Type::Error)),
                    call.id,
                    call.span,
                );
                self.check_arg(name, args, 1, &Type::U64, call.id, call.span);
                if builtin == Builtin::ListRemoveAt {
                    return list_ty;
                }
                match self.env.resolve_named(&list_ty) {
                    Type::List(elem) => Type::Option(elem),
                    _ => Type::Option(Box::new(Type::Error)),
                }
            }
            Builtin::MapNew => match expected.map(|t| self.env.resolve_named(t)) {
                Some(Type::Map(k, v)) => Type::Map(k, v),
                _ => {
                    self.error(
                        "AX-TYPE-010",
                        "cannot infer the key/value types of `map_new`; add an explicit `Map[K, V]` annotation",
                        call.id,
                        call.span,
                    );
                    Type::Map(Box::new(Type::Error), Box::new(Type::Error))
                }
            },
            Builtin::MapLen => {
                match args.first() {
                    Some(arg) => match self.env.resolve_named(&self.check_expr(arg, None)) {
                        Type::Map(_, _) | Type::Error => {}
                        other => {
                            self.error(
                                "AX-TYPE-003",
                                format!("`map_len` expects Map[_, _], found `{other}`"),
                                arg.id,
                                arg.span,
                            );
                        }
                    },
                    None => self.error(
                        "AX-TYPE-007",
                        "`map_len` is missing argument 1",
                        call.id,
                        call.span,
                    ),
                }
                Type::U64
            }
            Builtin::MapInsert => {
                let map_ty = self.check_arg(
                    name,
                    args,
                    0,
                    &Type::Map(Box::new(Type::Error), Box::new(Type::Error)),
                    call.id,
                    call.span,
                );
                match self.env.resolve_named(&map_ty) {
                    Type::Map(k, v) => {
                        self.check_arg(name, args, 1, &k, call.id, call.span);
                        self.check_arg(name, args, 2, &v, call.id, call.span);
                        Type::Map(k, v)
                    }
                    _ => {
                        for idx in 1..3 {
                            if let Some(a) = args.get(idx) {
                                self.check_expr(a, None);
                            }
                        }
                        Type::Map(Box::new(Type::Error), Box::new(Type::Error))
                    }
                }
            }
            Builtin::MapGet => {
                let map_ty = self.check_arg(
                    name,
                    args,
                    0,
                    &Type::Map(Box::new(Type::Error), Box::new(Type::Error)),
                    call.id,
                    call.span,
                );
                match self.env.resolve_named(&map_ty) {
                    Type::Map(k, v) => {
                        self.check_arg(name, args, 1, &k, call.id, call.span);
                        Type::Option(v)
                    }
                    _ => {
                        if let Some(a) = args.get(1) {
                            self.check_expr(a, None);
                        }
                        Type::Option(Box::new(Type::Error))
                    }
                }
            }
            Builtin::MapContains => {
                let map_ty = self.check_arg(
                    name,
                    args,
                    0,
                    &Type::Map(Box::new(Type::Error), Box::new(Type::Error)),
                    call.id,
                    call.span,
                );
                match self.env.resolve_named(&map_ty) {
                    Type::Map(k, _) => {
                        self.check_arg(name, args, 1, &k, call.id, call.span);
                    }
                    _ => {
                        if let Some(a) = args.get(1) {
                            self.check_expr(a, None);
                        }
                    }
                }
                Type::Bool
            }
            Builtin::MapRemove => {
                let map_ty = self.check_arg(
                    name,
                    args,
                    0,
                    &Type::Map(Box::new(Type::Error), Box::new(Type::Error)),
                    call.id,
                    call.span,
                );
                match self.env.resolve_named(&map_ty) {
                    Type::Map(k, v) => {
                        self.check_arg(name, args, 1, &k, call.id, call.span);
                        Type::Map(k, v)
                    }
                    _ => {
                        if let Some(a) = args.get(1) {
                            self.check_expr(a, None);
                        }
                        Type::Map(Box::new(Type::Error), Box::new(Type::Error))
                    }
                }
            }
            Builtin::StrAppend => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                self.check_arg(name, args, 1, &Type::Str, call.id, call.span);
                Type::Str
            }
            Builtin::StrToBytes => {
                self.check_arg(name, args, 0, &Type::Str, call.id, call.span);
                Type::Bytes
            }
            Builtin::BytesGet => {
                self.check_arg(name, args, 0, &Type::Bytes, call.id, call.span);
                self.check_arg(name, args, 1, &Type::U64, call.id, call.span);
                Type::Option(Box::new(Type::U8))
            }
            Builtin::BytesSlice => {
                self.check_arg(name, args, 0, &Type::Bytes, call.id, call.span);
                self.check_arg(name, args, 1, &Type::U64, call.id, call.span);
                self.check_arg(name, args, 2, &Type::U64, call.id, call.span);
                Type::Option(Box::new(Type::Bytes))
            }
            Builtin::BytesToStr => {
                self.check_arg(name, args, 0, &Type::Bytes, call.id, call.span);
                Type::Result(Box::new(Type::Str), Box::new(Type::Str))
            }
            Builtin::Assert => {
                self.check_arg(name, args, 0, &Type::Bool, call.id, call.span);
                Type::Unit
            }
            Builtin::IsOk | Builtin::IsErr => {
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(arg, None);
                    match self.env.resolve_named(&ty) {
                        Type::Result(_, _) | Type::Error => {}
                        other => self.error(
                            "AX-TYPE-003",
                            format!("`{name}` expects `Result[_, _]`, found `{other}`"),
                            arg.id,
                            arg.span,
                        ),
                    }
                }
                Type::Bool
            }
            Builtin::UnwrapOk => {
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(arg, None);
                    match self.env.resolve_named(&ty) {
                        Type::Result(ok, _) => *ok,
                        Type::Error => Type::Error,
                        other => {
                            self.error(
                                "AX-TYPE-003",
                                format!("`unwrap_ok` expects `Result[_, _]`, found `{other}`"),
                                arg.id,
                                arg.span,
                            );
                            Type::Error
                        }
                    }
                } else {
                    Type::Error
                }
            }
            Builtin::IsSome | Builtin::IsNone => {
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(arg, None);
                    match self.env.resolve_named(&ty) {
                        Type::Option(_) | Type::Error => {}
                        other => self.error(
                            "AX-TYPE-003",
                            format!("`{name}` expects `Option[_]`, found `{other}`"),
                            arg.id,
                            arg.span,
                        ),
                    }
                }
                Type::Bool
            }
            Builtin::UnwrapSome => {
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(arg, None);
                    match self.env.resolve_named(&ty) {
                        Type::Option(inner) => *inner,
                        Type::Error => Type::Error,
                        other => {
                            self.error(
                                "AX-TYPE-003",
                                format!("`unwrap_some` expects `Option[_]`, found `{other}`"),
                                arg.id,
                                arg.span,
                            );
                            Type::Error
                        }
                    }
                } else {
                    Type::Error
                }
            }
            Builtin::ListNew => match expected.map(|t| self.env.resolve_named(t)) {
                Some(Type::List(inner)) => Type::List(inner),
                _ => {
                    self.error(
                        "AX-TYPE-010",
                        "cannot infer the element type of `list_new`; add an explicit `List[_]` annotation",
                        call.id,
                        call.span,
                    );
                    Type::List(Box::new(Type::Error))
                }
            },
            Builtin::ListPush => {
                let list_ty = self.check_arg(
                    name,
                    args,
                    0,
                    &Type::List(Box::new(Type::Error)),
                    call.id,
                    call.span,
                );
                match self.env.resolve_named(&list_ty) {
                    Type::List(elem) => {
                        self.check_arg(name, args, 1, &elem, call.id, call.span);
                        Type::List(elem)
                    }
                    _ => {
                        if let Some(item) = args.get(1) {
                            self.check_expr(item, None);
                        }
                        Type::List(Box::new(Type::Error))
                    }
                }
            }
            Builtin::IntToStr => {
                self.check_arg(name, args, 0, &Type::I64, call.id, call.span);
                Type::Str
            }
            Builtin::U64ToStr => {
                self.check_arg(name, args, 0, &Type::U64, call.id, call.span);
                Type::Str
            }
            Builtin::U8ToU32 => {
                self.check_arg(name, args, 0, &Type::U8, call.id, call.span);
                Type::U32
            }
            Builtin::U8ToU64 => {
                self.check_arg(name, args, 0, &Type::U8, call.id, call.span);
                Type::U64
            }
            Builtin::U8ToI64 => {
                self.check_arg(name, args, 0, &Type::U8, call.id, call.span);
                Type::I64
            }
            Builtin::U32ToU64 => {
                self.check_arg(name, args, 0, &Type::U32, call.id, call.span);
                Type::U64
            }
            Builtin::U32ToI64 => {
                self.check_arg(name, args, 0, &Type::U32, call.id, call.span);
                Type::I64
            }
            Builtin::U64ToI64 => {
                self.check_arg(name, args, 0, &Type::U64, call.id, call.span);
                Type::Option(Box::new(Type::I64))
            }
            Builtin::I64ToU64 => {
                self.check_arg(name, args, 0, &Type::I64, call.id, call.span);
                Type::Option(Box::new(Type::U64))
            }
            Builtin::U64ToU32 => {
                self.check_arg(name, args, 0, &Type::U64, call.id, call.span);
                Type::Option(Box::new(Type::U32))
            }
            Builtin::U64ToU8 => {
                self.check_arg(name, args, 0, &Type::U64, call.id, call.span);
                Type::Option(Box::new(Type::U8))
            }
            Builtin::U32ToU8 => {
                self.check_arg(name, args, 0, &Type::U32, call.id, call.span);
                Type::Option(Box::new(Type::U8))
            }
            Builtin::I64ToU32 => {
                self.check_arg(name, args, 0, &Type::I64, call.id, call.span);
                Type::Option(Box::new(Type::U32))
            }
            Builtin::I64ToU8 => {
                self.check_arg(name, args, 0, &Type::I64, call.id, call.span);
                Type::Option(Box::new(Type::U8))
            }
            Builtin::ParseU64Bytes => {
                self.check_arg(name, args, 0, &Type::Bytes, call.id, call.span);
                Type::Result(Box::new(Type::U64), Box::new(Type::Str))
            }
        }
    }

    fn check_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        expected: Option<&Type>,
        resolution: &mut Resolution,
    ) -> Type {
        let ExprKind::Ident { name } = &callee.kind else {
            self.error(
                "AX-TYPE-006",
                "only named functions can be called (Axiom has no methods)",
                callee.id,
                callee.span,
            );
            for arg in args {
                self.check_expr(arg, None);
            }
            return Type::Error;
        };

        if let Some(sig) = self.env.fns.get(name).cloned() {
            if sig.is_test {
                self.error(
                    "AX-TYPE-016",
                    "runtime tests can only run through the test runner",
                    callee.id,
                    callee.span,
                );
            }
            let value_params: Vec<Type> = sig
                .params
                .iter()
                .filter_map(|p| match p {
                    ParamInfo::Value { ty, .. } => Some(ty.clone()),
                    _ => None,
                })
                .collect();
            if value_params.len() != args.len() {
                self.error(
                    "AX-TYPE-007",
                    format!(
                        "`{name}` expects {} value argument(s), found {}",
                        value_params.len(),
                        args.len()
                    ),
                    callee.id,
                    callee.span,
                );
            }
            for (index, ty) in value_params.iter().enumerate() {
                if let Some(arg) = args.get(index) {
                    let actual = self.check_expr(arg, Some(ty));
                    if !self.compatible(ty, &actual) {
                        self.error(
                            "AX-TYPE-003",
                            format!(
                                "argument {} of `{name}` expects `{ty}`, found `{actual}`",
                                index + 1
                            ),
                            arg.id,
                            arg.span,
                        );
                    }
                }
            }
            for arg in args.iter().skip(value_params.len()) {
                self.check_expr(arg, None);
            }
            *resolution = Resolution::Function;
            return sig.ret;
        }

        if let Some(builtin) = Builtin::lookup(name) {
            *resolution = Resolution::Builtin(builtin);
            return self.check_builtin(builtin, args, callee, expected);
        }

        // `@boundary(json)` structs expose `<Struct>_parse_json(raw: Bytes) ->
        // Result[Struct, Str]` so Axiom code (which has no method calls) can
        // invoke its own boundary parser.
        if let Some(struct_name) = name.strip_suffix("_to_json") {
            if let Some(info) = self.env.structs.get(struct_name).cloned() {
                if info.boundary.is_some() {
                    *resolution = Resolution::Boundary;
                    let expected_struct = Type::Named(struct_name.to_string());
                    if args.len() != 1 {
                        self.error(
                            "AX-TYPE-007",
                            format!("`{name}` expects 1 value argument, found {}", args.len()),
                            callee.id,
                            callee.span,
                        );
                    }
                    if let Some(arg) = args.first() {
                        let actual = self.check_expr(arg, Some(&expected_struct));
                        if !self.compatible(&expected_struct, &actual) {
                            self.error(
                                "AX-TYPE-003",
                                format!("`{name}` expects `{expected_struct}`, found `{actual}`"),
                                arg.id,
                                arg.span,
                            );
                        }
                    }
                    for arg in args.iter().skip(1) {
                        self.check_expr(arg, None);
                    }
                    return Type::Str;
                }
            }
        }

        if let Some(struct_name) = name.strip_suffix("_parse_json") {
            if let Some(info) = self.env.structs.get(struct_name).cloned() {
                if info.boundary.is_some() {
                    *resolution = Resolution::Boundary;
                    if args.len() != 1 {
                        self.error(
                            "AX-TYPE-007",
                            format!("`{name}` expects 1 value argument, found {}", args.len()),
                            callee.id,
                            callee.span,
                        );
                    }
                    if let Some(arg) = args.first() {
                        let actual = self.check_expr(arg, Some(&Type::Bytes));
                        if !self.compatible(&Type::Bytes, &actual) {
                            self.error(
                                "AX-TYPE-003",
                                format!("`{name}` expects `Bytes`, found `{actual}`"),
                                arg.id,
                                arg.span,
                            );
                        }
                    }
                    for arg in args.iter().skip(1) {
                        self.check_expr(arg, None);
                    }
                    return Type::Result(
                        Box::new(Type::Named(struct_name.to_string())),
                        Box::new(Type::Str),
                    );
                }
            }
        }

        self.error(
            "AX-TYPE-006",
            format!("unknown function `{name}`"),
            callee.id,
            callee.span,
        );
        for arg in args {
            self.check_expr(arg, None);
        }
        Type::Error
    }

    fn check_struct_lit(
        &mut self,
        name: &str,
        fields: &[axiom_ast::FieldInit],
        expr: &Expr,
    ) -> Type {
        let info = self.env.structs.get(name).cloned();
        match info {
            None => {
                self.error(
                    "AX-TYPE-002",
                    format!("unknown struct `{name}`"),
                    expr.id,
                    expr.span,
                );
                for field in fields {
                    self.check_expr(&field.value, None);
                }
                Type::Error
            }
            Some(info) => {
                let mut seen = HashSet::new();
                for field in fields {
                    if !seen.insert(field.name.clone()) {
                        self.error(
                            "AX-TYPE-008",
                            format!("duplicate field `{}` in `{name}` literal", field.name),
                            field.value.id,
                            field.value.span,
                        );
                    }
                    match info.fields.iter().find(|(n, _)| n == &field.name) {
                        Some((_, ty)) => {
                            let ty = ty.clone();
                            let actual = self.check_expr(&field.value, Some(&ty));
                            if !self.compatible(&ty, &actual) {
                                self.error(
                                    "AX-TYPE-003",
                                    format!(
                                        "field `{}` of `{name}` expects `{ty}`, found `{actual}`",
                                        field.name
                                    ),
                                    field.value.id,
                                    field.value.span,
                                );
                            }
                        }
                        None => {
                            self.error(
                                "AX-TYPE-008",
                                format!("unknown field `{}` on struct `{name}`", field.name),
                                field.value.id,
                                field.value.span,
                            );
                            self.check_expr(&field.value, None);
                        }
                    }
                }
                for (fname, _) in &info.fields {
                    if !seen.contains(fname) {
                        self.error(
                            "AX-TYPE-008",
                            format!("missing field `{fname}` in `{name}` literal"),
                            expr.id,
                            expr.span,
                        );
                    }
                }
                Type::Named(name.to_string())
            }
        }
    }

    fn check_enum_ctor(
        &mut self,
        enum_name: Option<&str>,
        variant: &str,
        payload: Option<&Expr>,
        expr: &Expr,
        expected: Option<&Type>,
    ) -> Type {
        if let Some(name) = enum_name {
            let info = self.env.enums.get(name).cloned();
            match info {
                None => {
                    self.error(
                        "AX-TYPE-002",
                        format!("unknown enum `{name}`"),
                        expr.id,
                        expr.span,
                    );
                    if let Some(p) = payload {
                        self.check_expr(p, None);
                    }
                    Type::Error
                }
                Some(info) => {
                    let payload_ty = info.variant(variant).cloned();
                    match payload_ty {
                        None => {
                            self.error(
                                "AX-TYPE-008",
                                format!("enum `{name}` has no variant `{variant}`"),
                                expr.id,
                                expr.span,
                            );
                            if let Some(p) = payload {
                                self.check_expr(p, None);
                            }
                            Type::Error
                        }
                        Some(Some(ty)) => {
                            match payload {
                                Some(p) => {
                                    let actual = self.check_expr(p, Some(&ty));
                                    if !self.compatible(&ty, &actual) {
                                        self.error(
                                            "AX-TYPE-003",
                                            format!(
                                                "variant `{name}::{variant}` expects `{ty}`, found `{actual}`"
                                            ),
                                            p.id,
                                            p.span,
                                        );
                                    }
                                }
                                None => self.error(
                                    "AX-TYPE-007",
                                    format!("variant `{name}::{variant}` requires a payload"),
                                    expr.id,
                                    expr.span,
                                ),
                            }
                            Type::Named(name.to_string())
                        }
                        Some(None) => {
                            if let Some(p) = payload {
                                self.check_expr(p, None);
                                self.error(
                                    "AX-TYPE-007",
                                    format!("variant `{name}::{variant}` takes no payload"),
                                    p.id,
                                    p.span,
                                );
                            }
                            Type::Named(name.to_string())
                        }
                    }
                }
            }
        } else {
            let expected = expected.map(|t| self.env.resolve_named(t));
            match variant {
                "Some" => {
                    let inner = match &expected {
                        Some(Type::Option(inner)) => Some((**inner).clone()),
                        _ => None,
                    };
                    match (payload, &inner) {
                        (Some(p), Some(ty)) => {
                            let actual = self.check_expr(p, Some(ty));
                            if !self.compatible(ty, &actual) {
                                self.error(
                                    "AX-TYPE-003",
                                    format!("`Some` expects `{ty}`, found `{actual}`"),
                                    p.id,
                                    p.span,
                                );
                            }
                        }
                        (Some(p), None) => return Type::Option(Box::new(self.check_expr(p, None))),
                        (None, _) => self.error(
                            "AX-TYPE-007",
                            "`Some` requires a payload",
                            expr.id,
                            expr.span,
                        ),
                    }
                    Type::Option(Box::new(inner.unwrap_or(Type::Error)))
                }
                "None" => {
                    if let Some(p) = payload {
                        self.check_expr(p, None);
                        self.error("AX-TYPE-007", "`None` takes no payload", p.id, p.span);
                    }
                    match expected {
                        Some(Type::Option(inner)) => Type::Option(inner),
                        _ => {
                            self.error(
                                "AX-TYPE-010",
                                "cannot infer the element type of `None`; add an explicit type annotation",
                                expr.id,
                                expr.span,
                            );
                            Type::Option(Box::new(Type::Error))
                        }
                    }
                }
                "Ok" | "Err" => {
                    let (ok_ty, err_ty) = match &expected {
                        Some(Type::Result(ok, err)) => ((**ok).clone(), (**err).clone()),
                        _ => (Type::Error, Type::Error),
                    };
                    if ok_ty.is_error() && err_ty.is_error() {
                        self.error(
                            "AX-TYPE-010",
                            format!(
                                "cannot infer the type of `{variant}`; add an explicit `Result[_, _]` annotation"
                            ),
                            expr.id,
                            expr.span,
                        );
                    }
                    let target = if variant == "Ok" { &ok_ty } else { &err_ty };
                    match payload {
                        Some(p) => {
                            let actual = self.check_expr(p, Some(target));
                            if !target.is_error() && !self.compatible(target, &actual) {
                                self.error(
                                    "AX-TYPE-003",
                                    format!("`{variant}` expects `{target}`, found `{actual}`"),
                                    p.id,
                                    p.span,
                                );
                            }
                        }
                        None => self.error(
                            "AX-TYPE-007",
                            format!("`{variant}` requires a payload"),
                            expr.id,
                            expr.span,
                        ),
                    }
                    Type::Result(Box::new(ok_ty), Box::new(err_ty))
                }
                _ => {
                    self.error(
                        "AX-TYPE-006",
                        format!(
                            "unknown constructor `{variant}` (unqualified constructors are only `Some`, `None`, `Ok`, `Err`; qualify enum variants as `Enum::Variant`)"
                        ),
                        expr.id,
                        expr.span,
                    );
                    if let Some(p) = payload {
                        self.check_expr(p, None);
                    }
                    Type::Error
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_parser::parse;

    fn run(source: &str) -> CheckResult {
        let parsed = parse(source);
        assert!(
            parsed.diagnostics.is_empty(),
            "unexpected parse errors: {:?}",
            parsed.diagnostics
        );
        check(&parsed.program)
    }

    fn assert_ok(source: &str) {
        let result = run(source);
        assert!(
            !result.has_errors(),
            "unexpected type errors: {:?}",
            result.diagnostics
        );
    }

    fn assert_err(source: &str, id: &str) {
        let result = run(source);
        assert!(
            result.diagnostics.iter().any(|d| d.id == id),
            "expected {id}, got {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn runtime_tests_are_isolated() {
        assert_err("@test fn fail() -> Unit { assert(false); return (); } fn f() -> Unit { fail(); return (); }", "AX-TYPE-016");
        assert_err(
            "@test pub fn fail() -> Unit { assert(false); return (); }",
            "AX-TYPE-016",
        );
    }

    #[test]
    fn documented_builtin_signatures_typecheck() {
        let reference = include_str!("../../../docs/llms.txt");
        let section = reference
            .split_once("## 4. Builtin Functions")
            .unwrap()
            .1
            .split_once("## 5.")
            .unwrap()
            .0;
        let mut checked = 0;
        for example in section.split('`').skip(1).step_by(2) {
            let Some((call, result)) = example.split_once(" -> ") else {
                continue;
            };
            let (name, params) = call.strip_suffix(')').unwrap().split_once('(').unwrap();
            let builtin = Builtin::lookup(name).expect("unknown builtin in docs/llms.txt");
            // Exercise the generic signatures with distinct key and value types.
            let instantiate = |s: &str| s.replace('K', "Str").replace(['T', 'V'], "U64");
            let args: Vec<_> = params
                .split(", ")
                .filter_map(|arg| arg.split_once(": ").map(|(n, _)| n))
                .collect();
            assert_eq!(args.len(), builtin.arity(), "{example}");
            assert_ok(&format!(
                "fn probe({}) -> {} {{ return {name}({}); }}",
                instantiate(params),
                instantiate(result),
                args.join(", ")
            ));
            checked += 1;
        }
        assert!(checked >= 18, "missing typed signatures in docs/llms.txt");
        assert_ok("fn equal(a: Str, b: Str) -> Bool { return a == b; }");
    }

    #[test]
    fn accepts_well_typed_program() {
        assert_ok(
            r#"
enum Shape { Circle(F64), Square(F64), Point }

fn area(s: Shape) -> F64 {
    match (s) {
        Shape::Circle(radius) => { return 3.14 * radius * radius; },
        Shape::Square(side) => { return side * side; },
        Shape::Point => { return 0.0; },
    }
}
"#,
        );
    }

    #[test]
    fn rejects_non_exhaustive_match() {
        assert_err(
            r#"
enum Shape { Circle(F64), Square(F64) }

fn area(s: Shape) -> F64 {
    match (s) {
        Shape::Circle(radius) => { return radius; },
    }
}
"#,
            "AX-TYPE-005",
        );
    }

    #[test]
    fn rejects_missing_return() {
        assert_err(
            "fn f(x: U64) -> U64 { if (x > 0) { return x; } }",
            "AX-TYPE-004",
        );
    }

    #[test]
    fn bounded_indices_are_local_and_only_admit_exact_terms() {
        for (args, id) in [
            ("n, n, n == 0", "AX-TYPE-012"),
            ("n, result, true", "AX-TYPE-012"),
            ("n, 0, true", "AX-TYPE-003"),
            ("n, j, j", "AX-TYPE-003"),
            ("true, j, true", "AX-TYPE-003"),
            ("n, j", "AX-TYPE-007"),
            ("n, j, j * 2 > 0", "AX-TYPE-003"),
            ("n, j, ok(j)", "AX-TYPE-003"),
            ("n, j, all_indices(n, k, ok(j))", "AX-TYPE-003"),
            ("n, j, all_indices(n, j, true)", "AX-TYPE-012"),
        ] {
            let src = format!(
                "fn ok(k: U64) -> Bool = true; fn f(n: U64) -> Bool {{ return all_indices({args}); }}"
            );
            assert_err(&src, id);
        }
        assert_err(
            "fn f(n: U64) -> Bool { return all_indices(n, i, true) and i == 0; }",
            "AX-TYPE-006",
        );
    }

    #[test]
    fn indexed_fields_reject_opaque_list_and_index_expressions() {
        for read in ["rows[choose(i)].ok", "items(rows)[i].ok"] {
            assert_err(
                &format!(
                    "struct Row {{ ok: Bool }}
                    fn choose(i: U64) -> U64 = i;
                    fn items(xs: List[Row]) -> List[Row] {{ return xs; }}
                    fn f(rows: List[Row]) -> Bool {{
                        return all_indices(list_len(rows), i, {read});
                    }}"
                ),
                "AX-TYPE-003",
            );
        }
    }

    #[test]
    fn prefix_bounds_require_u64_elements_length_and_limit() {
        for name in ["list_prefix_lt", "list_prefix_le"] {
            for args in ["flags, 1, 2", "xs, true, 2", "xs, 1, true"] {
                assert_err(&format!("fn f(xs: List[U64], flags: List[Bool]) -> Bool {{ return {name}({args}); }}"), "AX-TYPE-003");
            }
            assert_err(
                &format!("fn f(xs: List[U64]) -> Bool {{ return {name}(xs, 0); }}"),
                "AX-TYPE-007",
            );
        }
    }

    #[test]
    fn remove_at_requires_a_list_and_u64_index() {
        assert_ok("fn f(a: List[Bool]) -> List[Bool] { return list_remove_at(a, 1); }");
        assert_err(
            "fn f(a: List[Bool]) -> List[Bool] { return list_remove_at(a, true); }",
            "AX-TYPE-003",
        );
        assert_err(
            "fn f() -> U64 { return list_remove_at(1, 0); }",
            "AX-TYPE-003",
        );
    }

    #[test]
    fn infers_locals_from_the_initializer_only() {
        assert_ok(
            "fn f(xs: List[U8], n: U8) -> Option[U8] {
            let i = list_len(xs);
            let value = list_get(xs, i);
            let backup = Some(n);
            value = backup;
            return value;
        }",
        );
        for init in [
            "0",
            "list_new()",
            "map_new()",
            "None",
            "Some(1)",
            "Ok(true)",
        ] {
            assert_err(
                &format!("fn f() -> Unit {{ let x = {init}; return (); }}"),
                "AX-TYPE-010",
            );
        }
        assert_err(
            "fn f(n: U8) -> U8 { let x = n; x = 256; return x; }",
            "AX-TYPE-016",
        );
        assert_err(
            "fn f(n: U8) -> U8 { let x = n; x = false; return x; }",
            "AX-TYPE-003",
        );
    }

    #[test]
    fn rejects_type_mismatch() {
        assert_err("fn f() -> U64 { return true; }", "AX-TYPE-003");
    }

    #[test]
    fn rejects_unknown_variable() {
        assert_err("fn f() -> U64 { return y; }", "AX-TYPE-006");
    }

    #[test]
    fn rejects_shadowing() {
        assert_err(
            "fn f() -> U64 { let x: U64 = 1; let x: U64 = 2; return x; }",
            "AX-TYPE-012",
        );
    }

    #[test]
    fn rejects_ok_without_context() {
        assert_err("fn f() -> Unit { Ok(1); return (); }", "AX-TYPE-010");
    }

    #[test]
    fn names_a_typed_binding_for_a_bare_integer() {
        let result = run("fn f() -> Unit { 1; return (); }");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.message.contains("let name: U64 = 0")),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn accepts_refinement_predicate_with_builtin_call() {
        assert_ok("type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);");
    }

    #[test]
    fn rejects_unused_non_unit_expression() {
        assert_err(
            "fn f() -> U64 { let x: U64 = 1; x + 2; return 0; }",
            "AX-TYPE-009",
        );
    }

    #[test]
    fn accepts_result_constructor_with_context() {
        assert_ok("fn f() -> Result[U64, Str] { return Ok(1); }");
    }

    #[test]
    fn checks_result_match_exhaustiveness() {
        assert_ok(
            r#"
fn f(r: Result[U64, Str]) -> U64 {
    match (r) {
        Ok(v) => { return v; },
        Err(e) => { let _e: Str = e; return 0; },
    }
}
"#,
        );
    }

    #[test]
    fn try_operator_propagates_result_and_rejects_mismatch() {
        assert_ok(
            r#"
fn f(r: Result[U64, Str]) -> Result[U64, Str] {
    let v: U64 = r?;
    return Ok(v);
}
"#,
        );
        assert_err(
            r#"
fn f(r: Result[U64, Str]) -> U64 {
    let v: U64 = r?;
    return v;
}
"#,
            "AX-TYPE-011",
        );
    }

    #[test]
    fn comparing_option_with_inner_suggests_unwrap_some() {
        let parsed = axiom_parser::parse(
            r#"
fn f(m: Map[Str, U64], k: Str, v: U64) -> Bool {
    return map_get(m, k) == v;
}
"#,
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check(&parsed.program);
        let diag = checked
            .diagnostics
            .iter()
            .find(|d| d.id == "AX-TYPE-003")
            .expect("expected AX-TYPE-003");
        assert_eq!(
            diag.suggested_fix_kind.as_deref(),
            Some("unwrap_option_with_unwrap_some")
        );
    }

    #[test]
    fn rejects_out_of_range_integer_literals() {
        assert_err("fn f() -> U8 { let x: U8 = 300; return x; }", "AX-TYPE-016");
        assert_err(
            "fn f() -> U32 { let x: U32 = 5000000000; return x; }",
            "AX-TYPE-016",
        );
        assert_err(
            "fn f(x: U8) -> U8 { match (x) { 300 => { return 1; } _ => { return 0; } } }",
            "AX-TYPE-016",
        );
        assert_err("fn f(a: U64) -> U64 { return -a; }", "AX-TYPE-011");
        assert_err(
            "fn f() -> U64 { let x: U64 = -5; return x; }",
            "AX-TYPE-011",
        );
        assert_ok("fn f() -> U8 { let x: U8 = 255; return x; }");
    }
}
