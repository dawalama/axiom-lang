//! Safe-Rust code generation for Axiom programs.
//!
//! The generated crate is ordinary safe Rust (`#![forbid(unsafe_code)]` in the
//! emitted file) that depends on the small `axiom-rt` runtime. Regions become
//! bump-arena handles, capabilities become zero-sized token references, and
//! `@boundary(json)` structs get a strict `parse_json` constructor that
//! re-checks every refinement predicate at the trust boundary.

use std::collections::{HashMap, HashSet};

use axiom_ast::{
    BinOp, Block, EnumDecl, Expr, FnDecl, Item, MatchArm, Param, Pattern, Program, Stmt, StmtKind,
    StructDecl, UnOp,
};
use axiom_types::{
    type_from_expr, Builtin, CheckedProgram, IndexKind, Integer, Op, ParamInfo, Type,
};

pub struct GeneratedSource {
    pub main_rs: String,
}

pub struct GeneratedLib {
    pub lib_rs: String,
    pub index_dts: String,
    wrappers: HashSet<String>,
}

impl GeneratedLib {
    /// Rust symbol and whether its boundary returns a Result.
    pub fn boundary(&self, function: &str) -> (String, bool) {
        let name = exported_name(function);
        if self.wrappers.contains(function) {
            (format!("{name}_checked"), true)
        } else {
            (name, false)
        }
    }
}

fn exported_name(name: &str) -> String {
    if name == "main" {
        "axiom_main".into()
    } else {
        rust_ident(name)
    }
}

pub fn generate(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
) -> GeneratedSource {
    let mut generator = Generator::new(program, checked, expr_types, false);
    generator.generate_program(program);
    GeneratedSource {
        main_rs: generator.out,
    }
}

pub fn generate_lib(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
) -> GeneratedLib {
    let mut generator = Generator::new(program, checked, expr_types, true);
    generator.generate_program(program);
    let index_dts = generate_ts_declarations(program, checked, &generator.wrappers);
    GeneratedLib {
        lib_rs: generator.out,
        index_dts,
        wrappers: generator.wrappers,
    }
}

pub fn generate_test_runner(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &axiom_types::Core,
) -> GeneratedSource {
    let mut generator = Generator::new(program, checked, expr_types, false);
    generator.generate_test_program(program);
    GeneratedSource {
        main_rs: generator.out,
    }
}

struct Generator<'a> {
    checked: &'a CheckedProgram,
    expr_types: &'a axiom_types::Core,
    out: String,
    indent: usize,
    lib_mode: bool,
    wrappers: HashSet<String>,
    private_helpers: HashSet<String>,
    borrowed_exports: HashMap<String, String>,
    cap_names: HashMap<String, String>,
    region_kinds: HashMap<String, bool>,
    self_name: Option<String>,
}

impl<'a> Generator<'a> {
    fn new(
        program: &Program,
        checked: &'a CheckedProgram,
        expr_types: &'a axiom_types::Core,
        lib_mode: bool,
    ) -> Self {
        let mut called = HashSet::new();
        program.visit_exprs(&mut |expr| {
            if let Some(name) = expr.callee_name() {
                called.insert(name.to_owned());
            }
        });
        let mut borrowed_exports = HashMap::new();
        for f in program
            .functions()
            .filter(|f| f.is_pub && f.name != "main" && called.contains(&f.name))
        {
            let Some(sig) = checked.fns.get(&f.name) else {
                continue;
            };
            let collections: Vec<_> = sig
                .value_params()
                .filter(|(_, ty)| {
                    matches!(checked.resolve_named(ty), Type::List(_) | Type::Map(_, _))
                })
                .collect();
            if collections.is_empty() {
                continue;
            }
            // Keep the owned path for updates, where it can reuse the caller's storage.
            let mut assigned = HashSet::new();
            axiom_ast::collect_assigned(&f.body, &mut assigned);
            if collections.iter().any(|(name, _)| assigned.contains(*name)) {
                continue;
            }
            let mut internal = format!("__axiom_read_{}_", f.id);
            while checked.fns.contains_key(&internal) {
                internal.push('_');
            }
            borrowed_exports.insert(f.name.clone(), internal);
        }
        Self {
            checked,
            borrowed_exports,
            expr_types,
            out: String::new(),
            indent: 0,
            lib_mode,
            wrappers: HashSet::new(),
            private_helpers: program
                .functions()
                .filter(|f| !f.is_pub && f.name != "main")
                .map(|f| f.name.clone())
                .collect(),
            cap_names: HashMap::new(),
            region_kinds: HashMap::new(),
            self_name: None,
        }
    }

    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn blank(&mut self) {
        self.out.push('\n');
    }

    fn generate_program(&mut self, program: &Program) {
        self.line("#![forbid(unsafe_code)]");
        self.line("#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_snake_case, clippy::all)]");
        self.blank();
        for item in &program.items {
            match item {
                Item::Struct(s) => self.generate_struct(s),
                Item::Enum(e) => self.generate_enum(e),
                Item::TypeAlias(t) => {
                    let base = type_from_expr(self.checked, &t.base);
                    let rust = self.rust_type(&base);
                    self.line(&format!("pub type {} = {rust};", rust_ident(&t.name)));
                    self.blank();
                }
                Item::Fn(_) => {}
            }
        }
        for f in program.functions() {
            if self.lib_mode && f.name == "main" {
                continue;
            }
            self.generate_fn(f);
        }
        if !self.lib_mode {
            if let Some(main_fn) = program.functions().find(|f| f.name == "main") {
                self.generate_main_wrapper(main_fn);
            }
        }
    }

    fn generate_test_program(&mut self, program: &Program) {
        self.line("#![forbid(unsafe_code)]");
        self.line("#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_snake_case, clippy::all)]");
        self.blank();
        for item in &program.items {
            match item {
                Item::Struct(s) => self.generate_struct(s),
                Item::Enum(e) => self.generate_enum(e),
                Item::TypeAlias(t) => {
                    let base = type_from_expr(self.checked, &t.base);
                    let rust = self.rust_type(&base);
                    self.line(&format!("pub type {} = {rust};", rust_ident(&t.name)));
                    self.blank();
                }
                Item::Fn(_) => {}
            }
        }
        let mut tests: Vec<&FnDecl> = Vec::new();
        for f in program.functions() {
            self.generate_fn(f);
            if f.is_test {
                tests.push(f);
            }
        }
        self.line("fn main() {");
        self.indent += 1;
        self.line("let mut __passed: usize = 0;");
        self.line("let mut __failed: usize = 0;");
        for t in tests {
            let fn_name = rust_ident(&t.name);
            self.line("let __res = std::panic::catch_unwind(|| {");
            self.indent += 1;
            let mut args = Vec::new();
            for param in &t.params {
                match param {
                    Param::Cap { name, cap, .. } => {
                        let ident = rust_ident(name);
                        self.line(&format!(
                            "let {ident} = axiom_rt::{}::default();",
                            rust_ident(cap)
                        ));
                        args.push(format!("&{ident}"));
                    }
                    Param::Region { name, .. } => {
                        let ident = rust_ident(name);
                        self.line(&format!("let {ident} = axiom_rt::Region::new();"));
                        args.push(format!("&{ident}"));
                    }
                    Param::Value { .. } => {}
                }
            }
            self.line(&format!("{fn_name}({});", args.join(", ")));
            self.indent -= 1;
            self.line("});");
            self.line("match __res {");
            self.indent += 1;
            self.line(&format!(
                "Ok(()) => {{ __passed += 1; println!(\"AXIOM_TEST_PASS {}\"); }}",
                t.name
            ));
            self.line(&format!(
                "Err(_) => {{ __failed += 1; println!(\"AXIOM_TEST_FAIL {}\"); }}",
                t.name
            ));
            self.indent -= 1;
            self.line("}");
        }
        self.line("println!(\"AXIOM_TEST_SUMMARY passed={__passed} failed={__failed}\");");
        self.line("if __failed > 0 { std::process::exit(1); }");
        self.indent -= 1;
        self.line("}");
    }

    // -- declarations -------------------------------------------------------

    fn generate_struct(&mut self, s: &StructDecl) {
        self.line("#[derive(Clone, Debug, PartialEq)]");
        self.line(&format!("pub struct {} {{", rust_ident(&s.name)));
        self.indent += 1;
        for field in &s.fields {
            let ty = type_from_expr(self.checked, &field.ty);
            let rust = self.rust_type(&ty);
            self.line(&format!("pub {}: {rust},", rust_ident(&field.name)));
        }
        self.indent -= 1;
        self.line("}");
        self.blank();
        if self.lib_mode {
            let mut checks = Vec::new();
            for field in &s.fields {
                let ty = type_from_expr(self.checked, &field.ty);
                let value = format!("self.{}", rust_ident(&field.name));
                checks.extend(self.value_guard(&ty, &value));
            }
            for inv in &s.invariants {
                checks.push(self.render_predicate(inv, "(*self).clone()"));
            }
            let cond = conjunction(checks);
            self.line(&format!(
                "impl {} {{ fn __axiom_valid(&self) -> bool {{ {cond} }} }}",
                rust_ident(&s.name)
            ));
        }
        if s.boundary.is_some() {
            self.generate_boundary(s);
        }
    }

    fn generate_enum(&mut self, e: &EnumDecl) {
        self.line("#[derive(Clone, Debug, PartialEq)]");
        self.line(&format!("pub enum {} {{", rust_ident(&e.name)));
        self.indent += 1;
        for variant in &e.variants {
            match &variant.payload {
                Some(payload) => {
                    let ty = type_from_expr(self.checked, payload);
                    let rust = self.rust_type(&ty);
                    self.line(&format!("{}({rust}),", rust_ident(&variant.name)));
                }
                None => self.line(&format!("{},", rust_ident(&variant.name))),
            }
        }
        self.indent -= 1;
        self.line("}");
        self.blank();
        if self.lib_mode {
            self.line(&format!(
                "impl {} {{ fn __axiom_valid(&self) -> bool {{ match self {{",
                rust_ident(&e.name)
            ));
            for variant in &e.variants {
                let name = rust_ident(&variant.name);
                if let Some(payload) = &variant.payload {
                    let ty = type_from_expr(self.checked, payload);
                    let guard = self
                        .value_guard(&ty, "(*v)")
                        .unwrap_or_else(|| "true".into());
                    self.line(&format!("Self::{name}(v) => {guard},"));
                } else {
                    self.line(&format!("Self::{name} => true,"));
                }
            }
            self.line("} } }");
        }
    }

    fn generate_boundary(&mut self, s: &StructDecl) {
        let fields: Vec<(String, Type)> = s
            .fields
            .iter()
            .map(|field| (field.name.clone(), type_from_expr(self.checked, &field.ty)))
            .collect();
        self.line(&format!("impl {} {{", rust_ident(&s.name)));
        self.indent += 1;
        self.line("pub fn parse_json_value(value: &axiom_rt::json::JsonValue) -> Result<Self, axiom_rt::BoundaryErr> {");
        self.indent += 1;
        // Do not let a user field named `value` shadow the input object.
        self.line("if !value.is_object() { return Err(axiom_rt::BoundaryErr::new(\"expected JSON object\")); }");
        for (index, (name, ty)) in fields.iter().enumerate() {
            // A missing optional field has the same representation as null.
            // Pass the declared type through the usual refinement checks.
            let raw = if matches!(self.checked.resolve_named(ty), Type::Option(_)) {
                format!("axiom_rt::json::get_optional_field(value, {name:?}).unwrap_or(&axiom_rt::json::JsonValue::Null)")
            } else {
                format!("axiom_rt::json::get_field(value, {name:?})?")
            };
            let value = self.boundary_value_expr(&raw, name, ty);
            self.line(&format!(
                "let __field_{index}: {} = {value};",
                self.rust_type(ty)
            ));
        }
        let fields_init: Vec<String> = fields
            .iter()
            .enumerate()
            .map(|(index, (name, _))| format!("{}: __field_{index}", rust_ident(name)))
            .collect();
        self.line(&format!(
            "let __out = {} {{ {} }};",
            rust_ident(&s.name),
            fields_init.join(", ")
        ));
        for inv in &s.invariants {
            let prev_self = self.self_name.replace("__out".to_string());
            let cond = self.expr(inv);
            self.self_name = prev_self;
            let inv_src = inv.to_source().replace('"', "'");
            self.line(&format!(
                "if !({cond}) {{ return Err(axiom_rt::BoundaryErr::new(\"struct `{}` violates invariant `{inv_src}`\")); }}",
                s.name
            ));
        }
        self.line("Ok(__out)");
        self.indent -= 1;
        self.line("}");
        self.blank();
        self.line("pub fn parse_json(raw: &[u8]) -> Result<Self, axiom_rt::BoundaryErr> {");
        self.indent += 1;
        self.line("let value = axiom_rt::json::parse(raw)?;");
        self.line("Self::parse_json_value(&value)");
        self.indent -= 1;
        self.line("}");
        self.blank();
        self.line("pub fn to_json_value(&self) -> axiom_rt::json::JsonValue {");
        self.indent += 1;
        self.line("let mut __map = axiom_rt::json::JsonMap::new();");
        for (name, ty) in &fields {
            let val_code = self.to_json_value_expr(&format!("self.{}", rust_ident(name)), ty);
            self.line(&format!("__map.insert({name:?}.to_string(), {val_code});"));
        }
        self.line("axiom_rt::json::JsonValue::Object(__map)");
        self.indent -= 1;
        self.line("}");
        self.blank();
        self.line("pub fn to_json(&self) -> String {");
        self.indent += 1;
        self.line("axiom_rt::json::to_string(&self.to_json_value())");
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("}");
        self.blank();
        self.line(&format!(
            "pub fn {}_parse_json(raw: Vec<u8>) -> Result<{}, String> {{",
            rust_ident(&s.name),
            rust_ident(&s.name)
        ));
        self.indent += 1;
        self.line(&format!(
            "{}::parse_json(&raw).map_err(|error| error.message)",
            rust_ident(&s.name)
        ));
        self.indent -= 1;
        self.line("}");
        self.blank();
        self.line(&format!(
            "pub fn {}_to_json(val: {}) -> String {{",
            rust_ident(&s.name),
            rust_ident(&s.name)
        ));
        self.indent += 1;
        self.line("val.to_json()");
        self.indent -= 1;
        self.line("}");
        self.blank();
    }

    fn to_json_value_expr(&self, access: &str, ty: &Type) -> String {
        match self.checked.resolve_named(ty) {
            Type::U8 | Type::U32 | Type::U64 => {
                format!("axiom_rt::json::JsonValue::from({access} as u64)")
            }
            Type::I64 => format!("axiom_rt::json::JsonValue::from({access})"),
            Type::F64 => format!("axiom_rt::json::JsonValue::from({access})"),
            Type::Bool => format!("axiom_rt::json::JsonValue::from({access})"),
            Type::Str => format!("axiom_rt::json::JsonValue::from({access}.clone())"),
            Type::Bytes => format!(
                "axiom_rt::json::JsonValue::Array({access}.iter().map(|b| axiom_rt::json::JsonValue::from(*b)).collect())"
            ),
            Type::List(elem) => {
                let inner = self.to_json_value_expr("(*__item)", &elem);
                format!(
                    "axiom_rt::json::JsonValue::Array({access}.iter().map(|__item| {inner}).collect())"
                )
            }
            Type::Option(inner) => {
                let some_code = self.to_json_value_expr("(*__v)", &inner);
                format!(
                    "match &{access} {{ Some(__v) => {some_code}, None => axiom_rt::json::JsonValue::Null }}"
                )
            }
            Type::Named(_) => format!("{access}.to_json_value()"),
            _ => unreachable!("unsupported JSON field reached code generation"),
        }
    }

    fn boundary_value_expr(&mut self, val_ref: &str, field_name: &str, ty: &Type) -> String {
        // Check for refinement alias first so nested/list elements also get
        // their refinement predicates validated.
        if let Type::Named(alias_name) = ty {
            if let Some(alias) = self.checked.aliases.get(alias_name).cloned() {
                let inner = self.boundary_value_expr(val_ref, field_name, &alias.base);
                if let Some(predicate) = &alias.predicate {
                    let prev_self = self.self_name.replace("__val".to_string());
                    let condition = self.expr(predicate);
                    self.self_name = prev_self;
                    let pred_src = predicate.to_source().replace('"', "'");
                    return format!(
                        "{{ let __val = {inner}; if !({condition}) {{ return Err(axiom_rt::BoundaryErr::new(\"field `{field_name}` violates refinement `{pred_src}`\")); }} __val }}"
                    );
                }
                return inner;
            }
        }
        match ty {
            Type::U8 => format!(
                "u8::try_from(axiom_rt::json::as_u64({val_ref}, {field_name:?})?).map_err(|_| axiom_rt::BoundaryErr::new(\"field `{field_name}` out of range for u8\"))?"
            ),
            Type::U32 => format!(
                "u32::try_from(axiom_rt::json::as_u64({val_ref}, {field_name:?})?).map_err(|_| axiom_rt::BoundaryErr::new(\"field `{field_name}` out of range for u32\"))?"
            ),
            Type::U64 => format!("axiom_rt::json::as_u64({val_ref}, {field_name:?})?"),
            Type::I64 => format!("axiom_rt::json::as_i64({val_ref}, {field_name:?})?"),
            Type::F64 => format!("axiom_rt::json::as_f64({val_ref}, {field_name:?})?"),
            Type::Bool => format!("axiom_rt::json::as_bool({val_ref}, {field_name:?})?"),
            Type::Str => format!("axiom_rt::json::as_str({val_ref}, {field_name:?})?"),
            Type::Bytes => format!("axiom_rt::json::as_bytes({val_ref}, {field_name:?})?"),
            Type::List(elem) => {
                let elem_expr = self.boundary_value_expr("__item", field_name, elem);
                format!(
                    "{{ let __arr = axiom_rt::json::as_array({val_ref}, {field_name:?})?; let mut __out = Vec::with_capacity(__arr.len()); for __item in __arr {{ __out.push({elem_expr}); }} __out }}"
                )
            }
            Type::Option(inner) => {
                let inner_expr = self.boundary_value_expr("__v", field_name, inner);
                format!(
                    "{{ let __v = {val_ref}; if __v.is_null() {{ None }} else {{ Some({inner_expr}) }} }}"
                )
            }
            Type::Named(struct_name) => {
                if let Some(info) = self.checked.structs.get(struct_name) {
                    if info.boundary.is_some() {
                        return format!(
                            "{}::parse_json_value({val_ref})?",
                            rust_ident(struct_name)
                        );
                    }
                }
                format!(
                    "return Err(axiom_rt::BoundaryErr::new(\"unsupported boundary field type for `{field_name}`\"))"
                )
            }
            _ => format!(
                "return Err(axiom_rt::BoundaryErr::new(\"unsupported boundary field type for `{field_name}`\"))"
            ),
        }
    }

    // -- functions ----------------------------------------------------------

    fn generate_fn(&mut self, f: &FnDecl) {
        self.cap_names.clear();
        self.region_kinds.clear();
        let name = exported_name(&f.name);
        let ret = type_from_expr(self.checked, &f.ret);
        let ret_rust = self.rust_type(&ret);
        let params = self.rust_params(f, false);
        let exported = self.lib_mode && f.is_pub;
        let vis = if exported { "pub " } else { "" };
        let guards = if exported {
            self.collect_boundary_guards(f)
        } else {
            Vec::new()
        };
        if let Some(internal) = self.borrowed_exports.get(&f.name).cloned() {
            // The Rust host keeps its owned signature. Both paths enter the
            // same implementation, including every boundary assertion.
            if exported {
                let args = self.forward_args(f, true);
                self.line(&format!(
                    "pub fn {name}({}) -> {ret_rust} {{",
                    params.join(", ")
                ));
                self.indent += 1;
                self.line(&format!("self::{internal}({args})"));
                self.indent -= 1;
                self.line("}");
                self.blank();
            }
            let borrowed = self.rust_params(f, true);
            self.line(&format!(
                "fn {internal}({}) -> {ret_rust} {{",
                borrowed.join(", ")
            ));
        } else {
            self.line(&format!(
                "{vis}fn {name}({}) -> {ret_rust} {{",
                params.join(", ")
            ));
        }
        self.indent += 1;
        for (cond, msg) in &guards {
            self.line(&format!("assert!({cond}, {msg:?});"));
        }
        // A reassigned parameter needs its own value, even inside a branch.
        let mut assigned = HashSet::new();
        axiom_ast::collect_assigned(&f.body, &mut assigned);
        for param in &f.params {
            if let Param::Value { name, ty, .. } = param {
                if assigned.contains(name) {
                    let id = rust_ident(name);
                    let value =
                        if self.borrows_collection(&f.name, &type_from_expr(self.checked, ty)) {
                            format!("{id}.clone()")
                        } else {
                            id.clone()
                        };
                    self.line(&format!("let mut {id} = {value};"));
                }
            }
        }
        self.block(&f.body);
        self.indent -= 1;
        self.line("}");
        self.blank();

        if exported && !guards.is_empty() {
            self.wrappers.insert(f.name.clone());
            self.line(&format!(
                "pub fn {name}_checked({}) -> Result<{ret_rust}, axiom_rt::BoundaryErr> {{",
                params.join(", ")
            ));
            self.indent += 1;
            for (cond, msg) in &guards {
                self.line(&format!(
                    "if !({cond}) {{ return Err(axiom_rt::BoundaryErr::new({msg:?})); }}"
                ));
            }
            let args = self.forward_args(f, false);
            self.line(&format!("Ok({name}({args}))"));
            self.indent -= 1;
            self.line("}");
            self.blank();
        }
    }

    fn render_predicate(&mut self, pred: &Expr, value: &str) -> String {
        let prev = self.self_name.replace(value.to_owned());
        let cond = self.expr(pred);
        self.self_name = prev;
        cond
    }

    // Emit a borrowed traversal. Named aggregate methods keep recursive
    // collections finite at generation time. Validate children before parents.
    fn value_guard(&mut self, ty: &Type, value: &str) -> Option<String> {
        match ty {
            Type::Named(name) => {
                if let Some(alias) = self.checked.aliases.get(name) {
                    let mut checks: Vec<_> =
                        self.value_guard(&alias.base, value).into_iter().collect();
                    if let Some(pred) = &alias.predicate {
                        let val = if self.is_copy(ty) {
                            value.to_owned()
                        } else {
                            format!("{value}.clone()")
                        };
                        checks.push(self.render_predicate(pred, &val));
                    }
                    (!checks.is_empty()).then(|| conjunction(checks))
                } else {
                    Some(format!("{value}.__axiom_valid()"))
                }
            }
            Type::Own { inner, .. } | Type::Borrow { inner, .. } => self.value_guard(inner, value),
            Type::List(inner) | Type::Option(inner) => self
                .value_guard(inner, "(*v)")
                .map(|cond| format!("{value}.iter().all(|v| {cond})")),
            Type::Map(key, val) => {
                let checks: Vec<_> = [self.value_guard(key, "(*k)"), self.value_guard(val, "(*v)")]
                    .into_iter()
                    .flatten()
                    .collect();
                (!checks.is_empty())
                    .then(|| format!("{value}.iter().all(|(k,v)| {})", conjunction(checks)))
            }
            Type::Result(ok, err) => {
                let good = self.value_guard(ok, "(*v)");
                let bad = self.value_guard(err, "(*v)");
                (good.is_some() || bad.is_some()).then(|| {
                    format!(
                        "(match &{value} {{ Ok(v) => {}, Err(v) => {} }})",
                        good.unwrap_or_else(|| "true".into()),
                        bad.unwrap_or_else(|| "true".into())
                    )
                })
            }
            _ => None,
        }
    }

    fn collect_boundary_guards(&mut self, f: &FnDecl) -> Vec<(String, String)> {
        let mut guards = Vec::new();
        for param in &f.params {
            if let Param::Value { name, ty, .. } = param {
                let ty = type_from_expr(self.checked, ty);
                if let Some(cond) = self.value_guard(&ty, &rust_ident(name)) {
                    guards.push((cond, format!("Axiom boundary precondition violated in `{}`: invalid parameter `{name}`", f.name)));
                }
            }
        }
        for req in &f.requires {
            let cond = self.expr(req);
            let req_src = req.to_source().replace('"', "'");
            let msg = format!(
                "Axiom boundary precondition violated in `{}`: requires `{req_src}`",
                f.name
            );
            guards.push((cond, msg));
        }
        guards
    }

    fn forward_args(&self, f: &FnDecl, borrow: bool) -> String {
        f.params
            .iter()
            .map(|param| match param {
                Param::Value { name, ty, .. }
                    if borrow
                        && self.borrows_collection(&f.name, &type_from_expr(self.checked, ty)) =>
                {
                    format!("&{}", rust_ident(name))
                }
                Param::Value { name, .. }
                | Param::Region { name, .. }
                | Param::Cap { name, .. } => rust_ident(name),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn borrows_collection(&self, function: &str, ty: &Type) -> bool {
        (self.private_helpers.contains(function) || self.borrowed_exports.contains_key(function))
            && matches!(
                self.checked.resolve_named(ty),
                Type::List(_) | Type::Map(_, _)
            )
    }

    fn rust_params(&mut self, f: &FnDecl, internal: bool) -> Vec<String> {
        let mut out = Vec::new();
        for param in &f.params {
            match param {
                Param::Value { name, ty, .. } => {
                    let ty = type_from_expr(self.checked, ty);
                    let prefix = if (internal || !f.is_pub) && self.borrows_collection(&f.name, &ty)
                    {
                        "&"
                    } else {
                        ""
                    };
                    out.push(format!(
                        "{}: {prefix}{}",
                        rust_ident(name),
                        self.rust_type(&ty)
                    ));
                }
                Param::Region { name, .. } => {
                    self.region_kinds.insert(name.clone(), true);
                    out.push(format!("{}: &axiom_rt::Region", rust_ident(name)));
                }
                Param::Cap { name, cap, .. } => {
                    self.cap_names.insert(cap.clone(), name.clone());
                    out.push(format!(
                        "{}: &axiom_rt::{}",
                        rust_ident(name),
                        rust_ident(cap)
                    ));
                }
            }
        }
        out
    }

    fn generate_main_wrapper(&mut self, main_fn: &FnDecl) {
        self.cap_names.clear();
        self.region_kinds.clear();
        self.line("fn main() {");
        self.indent += 1;
        let mut has_value_params = false;
        for param in &main_fn.params {
            match param {
                Param::Cap { name, cap, .. } => {
                    self.line(&format!(
                        "let {} = axiom_rt::{}::default();",
                        rust_ident(name),
                        rust_ident(cap)
                    ));
                }
                Param::Region { name, .. } => {
                    self.line(&format!(
                        "let {} = axiom_rt::Region::new();",
                        rust_ident(name)
                    ));
                }
                Param::Value { .. } => has_value_params = true,
            }
        }
        if has_value_params {
            self.line(
                "compile_error!(\"Axiom `main` may only take capability and region parameters\");",
            );
        }
        let args: Vec<String> = main_fn
            .params
            .iter()
            .map(|param| match param {
                Param::Cap { name, .. } => format!("&{}", rust_ident(name)),
                Param::Region { name, .. } => format!("&{}", rust_ident(name)),
                Param::Value { name, .. } => rust_ident(name),
            })
            .collect();
        self.line(&format!("axiom_main({});", args.join(", ")));
        self.indent -= 1;
        self.line("}");
    }

    // -- statements ---------------------------------------------------------

    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            self.stmt(stmt);
        }
    }

    // The old value is discarded only in a direct self-assignment. Rust's
    // method call evaluates the arguments before mutating the collection,
    // including arguments that read the old value.
    fn collection_update(&mut self, name: &str, value: &Expr) -> Option<String> {
        let Op::Builtin(op, args) = self.expr_types.get(&value.id)?.operation(value)? else {
            return None;
        };
        let first = args.first()?;
        let Op::Ident(source) = self.expr_types.get(&first.id)?.operation(first)? else {
            return None;
        };
        if source != name {
            return None;
        }
        let target = rust_ident(name);
        match (op, args) {
            (Builtin::ListPush, [_, item]) => Some(format!("{target}.push({});", self.expr(item))),
            (Builtin::MapInsert, [_, key, item]) => Some(format!(
                "{target}.insert({}, {});",
                self.expr(key),
                self.expr(item)
            )),
            _ => None,
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Let { name, ty, init } => {
                let declared = ty
                    .as_ref()
                    .map(|t| type_from_expr(self.checked, t))
                    .or_else(|| self.expr_type(init).cloned())
                    .expect("checked local initializer must have a type");
                let rust = self.rust_type(&declared);
                let value = self.expr(init);
                self.line(&format!("let mut {}: {rust} = {value};", rust_ident(name)));
            }
            StmtKind::Assign { name, value } => {
                if let Some(update) = self.collection_update(name, value) {
                    self.line(&update);
                    return;
                }
                let value = self.expr(value);
                self.line(&format!("{} = {value};", rust_ident(name)));
            }
            StmtKind::ExprStmt { expr } => {
                let value = self.expr(expr);
                self.line(&format!("{value};"));
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let cond = self.expr(cond);
                self.line(&format!("if {cond} {{"));
                self.indent += 1;
                self.block(then_block);
                self.indent -= 1;
                match else_block {
                    Some(block) => {
                        self.line("} else {");
                        self.indent += 1;
                        self.block(block);
                        self.indent -= 1;
                        self.line("}");
                    }
                    None => self.line("}"),
                }
            }
            StmtKind::While {
                cond,
                invariants: _,
                decreases: _,
                body,
            } => {
                let cond = self.expr(cond);
                self.line(&format!("while {cond} {{"));
                self.indent += 1;
                self.block(body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::For { item, iter, body } => {
                let iter = self.expr(iter);
                self.line(&format!("for {} in {iter} {{", rust_ident(item)));
                self.indent += 1;
                self.block(body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::Match { subject, arms } => {
                let subject = self.expr(subject);
                self.line(&format!("match {subject} {{"));
                self.indent += 1;
                for arm in arms {
                    self.match_arm(arm);
                }
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::Region { name, body } => {
                let previous = self.region_kinds.insert(name.clone(), false);
                self.line("{");
                self.indent += 1;
                self.line(&format!(
                    "let {} = axiom_rt::Region::new();",
                    rust_ident(name)
                ));
                self.block(body);
                self.indent -= 1;
                self.line("}");
                match previous {
                    Some(kind) => {
                        self.region_kinds.insert(name.clone(), kind);
                    }
                    None => {
                        self.region_kinds.remove(name);
                    }
                }
            }
            StmtKind::Return { value } => {
                let value = self.expr(value);
                self.line(&format!("return {value};"));
            }
            StmtKind::Break => self.line("break;"),
            StmtKind::Continue => self.line("continue;"),
        }
    }

    fn match_arm(&mut self, arm: &MatchArm) {
        let (pattern, is_string) = match &arm.pattern {
            Pattern::StrLit { value } => (format!("__matched if __matched == {value:?}"), true),
            other => (self.pattern(other), false),
        };
        let _ = is_string;
        self.line(&format!("{pattern} => {{"));
        self.indent += 1;
        self.block(&arm.body);
        self.indent -= 1;
        self.line("},");
    }

    fn pattern(&self, pattern: &Pattern) -> String {
        match pattern {
            Pattern::Wildcard => "_".to_string(),
            Pattern::Binding { name } => rust_ident(name),
            Pattern::IntLit { value } => value.to_string(),
            Pattern::BoolLit { value } => value.to_string(),
            Pattern::StrLit { value } => value.clone(),
            Pattern::Variant {
                enum_name,
                variant,
                payload,
            } => {
                let head = match enum_name {
                    Some(name) => format!("{}::{}", rust_ident(name), rust_ident(variant)),
                    None => rust_ident(variant),
                };
                match payload {
                    Some(inner) => format!("{head}({})", self.pattern(inner)),
                    None => head,
                }
            }
        }
    }

    // -- expressions --------------------------------------------------------

    fn expr(&mut self, expr: &Expr) -> String {
        let Some(op) = self
            .expr_types
            .get(&expr.id)
            .and_then(|e| e.operation(expr))
        else {
            return "compile_error!(\"missing typed expression\")".into();
        };
        match op {
            Op::Int(value, width) if value == i128::from(i64::MIN) => {
                format!("{}::MIN", width.rust_name())
            }
            Op::Int(value, width) => format!("{value}{}", width.rust_name()),
            Op::Float(value) => format!("{value:?}f64"),
            Op::Bool(value) => value.to_string(),
            Op::Str(value) => format!("{value:?}.to_string()"),
            Op::Bytes(value) => {
                let items: Vec<String> = value.iter().map(|b| format!("{b}u8")).collect();
                format!("vec![{}]", items.join(", "))
            }
            Op::Unit => "()".to_string(),
            Op::Ident(name) => {
                if name == "self" {
                    if let Some(alias) = &self.self_name {
                        return alias.clone();
                    }
                }
                let ident = rust_ident(name);
                // Axiom values have value semantics; clone non-Copy values so
                // a binding can be used more than once.
                match self.expr_type(expr) {
                    Some(ty) if !self.is_copy(ty) => format!("{ident}.clone()"),
                    _ => ident,
                }
            }
            Op::Field(base, field) => {
                // Copy or clone just the selected field. Reading a scalar
                // must not duplicate the record's lists on every iteration.
                let place = format!("{}.{}", self.read_operand(base), rust_ident(field));
                if self.expr_type(expr).is_some_and(|ty| self.is_copy(ty)) {
                    place
                } else {
                    format!("{place}.clone()")
                }
            }
            Op::Function(name, args) => self.call(name, args),
            Op::Builtin(b, args) => self.builtin_call(b, args),
            Op::Boundary(name, args) => {
                let rendered: Vec<_> = args.iter().map(|arg| self.expr(arg)).collect();
                format!("{}({})", rust_ident(name), rendered.join(", "))
            }
            Op::Struct(name, fields) => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|field| {
                        format!("{}: {}", rust_ident(&field.name), self.expr(&field.value))
                    })
                    .collect();
                format!("{} {{ {} }}", rust_ident(name), fields.join(", "))
            }
            Op::Constructor(enum_name, variant, payload) => {
                let head = match enum_name {
                    Some(name) => format!("{}::{}", rust_ident(name), rust_ident(variant)),
                    None => rust_ident(variant),
                };
                match payload {
                    Some(inner) => format!("{head}({})", self.expr(inner)),
                    None => head,
                }
            }
            Op::If(cond, then_value, else_value) => format!(
                "(if {} {{ {} }} else {{ {} }})",
                self.expr(cond),
                self.expr(then_value),
                self.expr(else_value)
            ),
            Op::Binary(op, width, left, right) => self.binary(op, width, left, right),
            Op::Unary(op, inner) => {
                let is_i64 = self
                    .expr_type(expr)
                    .map(|t| matches!(self.checked.resolve_named(t), Type::I64))
                    .unwrap_or(false);
                let inner = self.expr(inner);
                match op {
                    UnOp::Neg if is_i64 => format!("axiom_rt::neg_i64({inner})"),
                    UnOp::Neg => format!("(-{inner})"),
                    UnOp::Not => format!("(!{inner})"),
                }
            }
            Op::Index(IndexKind::List, base, index) => {
                let place = self.list_place(base, index);
                if self.expr_type(expr).is_some_and(|ty| self.is_copy(ty)) {
                    place
                } else {
                    format!("{place}.clone()")
                }
            }
            Op::Index(IndexKind::Utf8, base, index) => {
                format!(
                    "{}.as_bytes()[({}) as usize]",
                    self.expr(base),
                    self.expr(index)
                )
            }
            Op::Index(IndexKind::Bytes, base, index) => {
                format!("{}[({}) as usize]", self.expr(base), self.expr(index))
            }
            Op::Try(inner) => format!("({}?)", self.expr(inner)),
            Op::Paren(inner) => format!("({})", self.expr(inner)),
        }
    }

    fn expr_type(&self, expr: &Expr) -> Option<&Type> {
        self.expr_types.get(&expr.id).map(|e| &e.ty)
    }

    fn is_copy(&self, ty: &Type) -> bool {
        match self.checked.resolve_named(ty) {
            Type::U8
            | Type::U32
            | Type::U64
            | Type::I64
            | Type::F64
            | Type::Bool
            | Type::Unit
            | Type::Never
            | Type::Error => true,
            Type::Own { inner, .. } | Type::Borrow { inner, .. } => self.is_copy(&inner),
            _ => false,
        }
    }

    fn binary(&mut self, op: BinOp, width: Option<Integer>, left: &Expr, right: &Expr) -> String {
        let l = self.expr(left);
        let r = self.expr(right);
        let suffix = width.map(Integer::rust_name);
        match op {
            BinOp::Add => match suffix {
                Some(sfx) => format!("axiom_rt::add_{sfx}({l}, {r})"),
                None => format!("({l} + {r})"),
            },
            BinOp::Sub => match suffix {
                Some(sfx) => format!("axiom_rt::sub_{sfx}({l}, {r})"),
                None => format!("({l} - {r})"),
            },
            BinOp::Mul => match suffix {
                Some(sfx) => format!("axiom_rt::mul_{sfx}({l}, {r})"),
                None => format!("({l} * {r})"),
            },
            BinOp::Div => match suffix {
                Some(sfx) => format!("axiom_rt::div_{sfx}({l}, {r})"),
                None => format!("({l} / {r})"),
            },
            BinOp::Mod => match suffix {
                Some(sfx) => format!("axiom_rt::rem_{sfx}({l}, {r})"),
                None => format!("({l} % {r})"),
            },
            BinOp::Eq => format!("({l} == {r})"),
            BinOp::Ne => format!("({l} != {r})"),
            BinOp::Lt => format!("({l} < {r})"),
            BinOp::Le => format!("({l} <= {r})"),
            BinOp::Gt => format!("({l} > {r})"),
            BinOp::Ge => format!("({l} >= {r})"),
            BinOp::And => format!("({l} && {r})"),
            BinOp::Or => format!("({l} || {r})"),
        }
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> String {
        if let Some(sig) = self.checked.fns.get(name).cloned() {
            let fn_name = if let Some(internal) = self.borrowed_exports.get(name) {
                format!("self::{internal}")
            } else if name == "main" {
                "axiom_main".to_string()
            } else {
                rust_ident(name)
            };
            let mut rendered_args = Vec::new();
            let mut value_index = 0;
            for param in &sig.params {
                match param {
                    ParamInfo::Value { ty, .. } => {
                        if let Some(arg) = args.get(value_index) {
                            if self.borrows_collection(name, ty) {
                                rendered_args.push(format!("&({})", self.read_operand(arg)));
                            } else {
                                rendered_args.push(self.expr(arg));
                            }
                        }
                        value_index += 1;
                    }
                    ParamInfo::Region { name } => {
                        let arg = match self.region_kinds.get(name) {
                            Some(true) => rust_ident(name),
                            Some(false) => format!("&{}", rust_ident(name)),
                            None => "&axiom_rt::Region::new()".to_string(),
                        };
                        rendered_args.push(arg);
                    }
                    ParamInfo::Cap { cap, .. } => {
                        let arg = match self.cap_names.get(cap) {
                            Some(name) => rust_ident(name),
                            None => missing_capability(cap),
                        };
                        rendered_args.push(arg);
                    }
                }
            }
            return format!("{fn_name}({})", rendered_args.join(", "));
        }

        "compile_error!(\"missing function signature\")".into()
    }

    fn list_place(&mut self, base: &Expr, index: &Expr) -> String {
        format!(
            "{}[({}) as usize]",
            self.read_operand(base),
            self.expr(index)
        )
    }

    // In a borrowing position, read a place directly. Other expressions
    // still evaluate once, producing an owned temporary when necessary.
    fn read_operand(&mut self, expr: &Expr) -> String {
        match self
            .expr_types
            .get(&expr.id)
            .and_then(|e| e.operation(expr))
        {
            Some(Op::Ident(name)) if name != "self" => rust_ident(name),
            Some(Op::Index(IndexKind::List, base, index)) => self.list_place(base, index),
            Some(Op::Field(base, field)) => {
                format!("{}.{}", self.read_operand(base), rust_ident(field))
            }
            _ => self.expr(expr),
        }
    }

    fn builtin_call(&mut self, builtin: Builtin, args: &[Expr]) -> String {
        let rendered: Vec<String> = args
            .iter()
            .enumerate()
            .map(|(i, arg)| {
                if i == 0
                    && matches!(
                        builtin,
                        Builtin::ListLen
                            | Builtin::ListPrefixLt
                            | Builtin::ListPrefixLe
                            | Builtin::ListGet
                            | Builtin::MapLen
                            | Builtin::MapGet
                            | Builtin::MapContains
                    )
                {
                    self.read_operand(arg)
                } else {
                    self.expr(arg)
                }
            })
            .collect();
        let a = rendered.first().map(String::as_str).unwrap_or("");
        match builtin {
            Builtin::Utf8Len | Builtin::StrLen => format!("axiom_rt::utf8_len(&{a})"),
            Builtin::BytesLen => format!("axiom_rt::bytes_len(&{a})"),
            Builtin::AllIndices => format!("(0u64..({a})).all(|{}| {})", rendered[1], rendered[2]),
            Builtin::ListLen => format!("({a}.len() as u64)"),
            Builtin::MapLen => format!("({a}.len() as u64)"),
            Builtin::Log
            | Builtin::LogWarn
            | Builtin::ClockNow
            | Builtin::FsRead
            | Builtin::FsWrite
            | Builtin::RandomU64 => {
                let required = builtin.capability().expect("effectful builtin");
                let Some(cap) = self.cap_names.get(required) else {
                    return missing_capability(required);
                };
                let cap = rust_ident(cap);
                match builtin {
                    Builtin::Log => format!("{cap}.log(&{a})"),
                    Builtin::LogWarn => format!("{cap}.warn(&{a})"),
                    Builtin::ClockNow => format!("{cap}.now_unix_secs()"),
                    Builtin::FsRead => format!("{cap}.read_to_string(&{a})"),
                    Builtin::FsWrite => format!("{cap}.write_str(&{a}, &{})", rendered[1]),
                    Builtin::RandomU64 => format!("{cap}.next_u64()"),
                    _ => unreachable!(),
                }
            }
            Builtin::StrAppend => format!("format!(\"{{}}{{}}\", {}, {})", a, rendered[1]),
            Builtin::StrContains => format!("{a}.contains(&{})", rendered[1]),
            Builtin::StrSplit => format!(
                "{a}.split(&{}).map(str::to_string).collect::<Vec<String>>()",
                rendered[1]
            ),
            Builtin::StrToBytes => format!("{a}.into_bytes()"),
            Builtin::BytesGet => format!("{a}.get({} as usize).copied()", rendered[1]),
            Builtin::BytesSlice => format!(
                "axiom_rt::bytes_slice(&{a}, {}, {})",
                rendered[1], rendered[2]
            ),
            Builtin::BytesToStr => format!("axiom_rt::bytes_to_str({a})"),
            Builtin::ListNew => "Vec::new()".to_string(),
            Builtin::ListPush => format!("{{ let mut __v = {a}; __v.push({}); __v }}", rendered[1]),
            // A U64 index can exceed usize on Wasm32. Never wrap to an earlier item.
            Builtin::ListGet => format!(
                "(match (&({a}), usize::try_from({})) {{ (xs, Ok(i)) => xs.get(i).cloned(), _ => None }})",
                rendered[1]
            ),
            Builtin::ListPrefixLt | Builtin::ListPrefixLe => {
                let cmp = if builtin == Builtin::ListPrefixLt { "<" } else { "<=" };
                format!(
                    "(|xs: &[u64], end: u64, bound: u64| usize::try_from(end).ok().and_then(|n| xs.get(..n)).is_some_and(|part| part.iter().all(|&x| x {cmp} bound)))(&({a}), {}, {})",
                    rendered[1], rendered[2]
                )
            }
            Builtin::ListRemoveAt => format!(
                "(match ({a}, usize::try_from({})) {{ (mut xs, Ok(i)) if i < xs.len() => {{ xs.remove(i); xs }}, (xs, _) => xs }})",
                rendered[1]
            ),
            Builtin::MapNew => "std::collections::BTreeMap::new()".to_string(),
            Builtin::MapInsert => format!(
                "{{ let mut __m = {a}; __m.insert({}, {}); __m }}",
                rendered[1], rendered[2]
            ),
            Builtin::MapGet => format!("{a}.get(&{}).cloned()", rendered[1]),
            Builtin::MapContains => format!("{a}.contains_key(&{})", rendered[1]),
            Builtin::MapRemove => {
                format!("{{ let mut __m = {a}; __m.remove(&{}); __m }}", rendered[1])
            }
            Builtin::IntToStr | Builtin::U64ToStr => format!("{a}.to_string()"),
            Builtin::U8ToU32 => format!("u32::from({a})"),
            Builtin::U8ToU64 | Builtin::U32ToU64 => format!("u64::from({a})"),
            Builtin::U8ToI64 | Builtin::U32ToI64 => format!("i64::from({a})"),
            Builtin::U64ToI64 => format!("i64::try_from({a}).ok()"),
            Builtin::I64ToU64 => format!("u64::try_from({a}).ok()"),
            Builtin::U64ToU32 | Builtin::I64ToU32 => format!("u32::try_from({a}).ok()"),
            Builtin::U64ToU8 | Builtin::U32ToU8 | Builtin::I64ToU8 => {
                format!("u8::try_from({a}).ok()")
            }
            Builtin::ParseU64Bytes => format!("axiom_rt::parse_u64_bytes(&{a})"),
            Builtin::Assert => format!("assert!({a}, \"Axiom assertion failed\")"),
            Builtin::IsOk => format!("{a}.is_ok()"),
            Builtin::IsErr => format!("{a}.is_err()"),
            Builtin::UnwrapOk => format!("{a}.expect(\"Axiom unwrap_ok on Err\")"),
            Builtin::IsSome => format!("{a}.is_some()"),
            Builtin::IsNone => format!("{a}.is_none()"),
            Builtin::UnwrapSome => format!("{a}.expect(\"Axiom unwrap_some on None\")"),
        }
    }

    // -- types --------------------------------------------------------------

    fn rust_type(&self, ty: &Type) -> String {
        match self.checked.resolve_named(ty) {
            int @ (Type::U8 | Type::U32 | Type::U64 | Type::I64) => {
                int.integer().unwrap().rust_name().into()
            }
            Type::F64 => "f64".to_string(),
            Type::Bool => "bool".to_string(),
            Type::Str => "String".to_string(),
            Type::Bytes => "Vec<u8>".to_string(),
            Type::Unit => "()".to_string(),
            Type::List(inner) => format!("Vec<{}>", self.rust_type(&inner)),
            Type::Map(k, v) => format!(
                "std::collections::BTreeMap<{}, {}>",
                self.rust_type(&k),
                self.rust_type(&v)
            ),
            Type::Option(inner) => format!("Option<{}>", self.rust_type(&inner)),
            Type::Result(ok, err) => {
                format!("Result<{}, {}>", self.rust_type(&ok), self.rust_type(&err))
            }
            Type::Own { inner, .. } | Type::Borrow { inner, .. } => self.rust_type(&inner),
            Type::Named(name) => rust_ident(&name),
            Type::Never => "!".to_string(),
            Type::Error => "()".to_string(),
        }
    }
}

const RUST_KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "abstract", "become", "box", "do", "final", "macro", "override",
    "priv", "try", "typeof", "unsized", "virtual", "yield",
];

fn missing_capability(name: &str) -> String {
    format!(
        "compile_error!({:?})",
        format!("missing Axiom capability {name}")
    )
}

fn conjunction(checks: Vec<String>) -> String {
    match checks.len() {
        0 => "true".into(),
        1 => checks.into_iter().next().unwrap(),
        _ => format!("({})", checks.join(" && ")),
    }
}

fn rust_ident(name: &str) -> String {
    if RUST_KEYWORDS.contains(&name) {
        format!("r#{name}")
    } else {
        name.to_string()
    }
}

fn ts_type(checked: &CheckedProgram, ty: &Type) -> String {
    match checked.resolve_named(ty) {
        Type::U8 | Type::U32 | Type::F64 => "number".to_string(),
        Type::U64 | Type::I64 => "bigint".to_string(),
        Type::Bool => "boolean".to_string(),
        Type::Str => "string".to_string(),
        Type::Bytes => "Uint8Array".to_string(),
        Type::Unit => "void".to_string(),
        Type::List(inner) => format!("Array<{}>", ts_type(checked, &inner)),
        Type::Map(k, v) => format!("Record<{}, {}>", ts_type(checked, &k), ts_type(checked, &v)),
        Type::Option(inner) => format!("{} | null", ts_type(checked, &inner)),
        Type::Result(ok, err) => format!(
            "{{ ok: true; value: {} }} | {{ ok: false; error: {} }}",
            ts_type(checked, &ok),
            ts_type(checked, &err)
        ),
        Type::Own { inner, .. } | Type::Borrow { inner, .. } => ts_type(checked, &inner),
        Type::Named(name) => name,
        Type::Never | Type::Error => "never".to_string(),
    }
}

fn generate_ts_declarations(
    program: &Program,
    checked: &CheckedProgram,
    wrappers: &HashSet<String>,
) -> String {
    let mut out = String::from("// Auto-generated TypeScript declarations from Axiom\n\n");
    for item in &program.items {
        match item {
            Item::TypeAlias(t) => {
                let base = type_from_expr(checked, &t.base);
                out.push_str(&format!(
                    "export type {} = {};\n",
                    t.name,
                    ts_type(checked, &base)
                ));
            }
            Item::Struct(s) => {
                out.push_str(&format!("export interface {} {{\n", s.name));
                for f in &s.fields {
                    let ty = type_from_expr(checked, &f.ty);
                    out.push_str(&format!("  {}: {};\n", f.name, ts_type(checked, &ty)));
                }
                out.push_str("}\n");
                if s.boundary.is_some() {
                    out.push_str(&format!(
                        "export function {}_parse_json(raw: Uint8Array): {{ ok: true; value: {} }} | {{ ok: false; error: string }};\n",
                        s.name, s.name
                    ));
                    out.push_str(&format!(
                        "export function {}_to_json(val: {}): string;\n",
                        s.name, s.name
                    ));
                }
                out.push('\n');
            }
            Item::Enum(e) => {
                let variants: Vec<String> = e
                    .variants
                    .iter()
                    .map(|v| match &v.payload {
                        Some(p) => {
                            let ty = type_from_expr(checked, p);
                            format!(
                                "{{ variant: {:?}; value: {} }}",
                                v.name,
                                ts_type(checked, &ty)
                            )
                        }
                        None => format!("{{ variant: {:?} }}", v.name),
                    })
                    .collect();
                out.push_str(&format!(
                    "export type {} = {};\n\n",
                    e.name,
                    variants.join(" | ")
                ));
            }
            Item::Fn(f) if f.is_pub && f.name != "main" => {
                if let Some(sig) = checked.fns.get(&f.name) {
                    let params: Vec<String> = sig
                        .value_params()
                        .map(|(n, ty)| format!("{n}: {}", ts_type(checked, ty)))
                        .collect();
                    let ret_ts = ts_type(checked, &sig.ret);
                    out.push_str(&format!(
                        "export function {}({}): {};\n",
                        f.name,
                        params.join(", "),
                        ret_ts
                    ));
                    if wrappers.contains(&f.name) {
                        out.push_str(&format!(
                            "export function {}_checked({}): {{ ok: true; value: {} }} | {{ ok: false; error: string }};\n",
                            f.name,
                            params.join(", "),
                            ret_ts
                        ));
                    }
                }
            }
            Item::Fn(_) => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_parser::parse;

    fn generate_source(source: &str) -> String {
        let parsed = parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        generate(&parsed.program, &typed.program, &typed.expr_types).main_rs
    }

    #[test]
    fn generates_structs_enums_and_functions() {
        let code = generate_source(
            r#"
enum Shape { Circle(F64), Point }

fn area(s: Shape) -> F64 {
    match (s) {
        Shape::Circle(r) => { return 3.14 * r * r; },
        Shape::Point => { return 0.0; },
    }
}
"#,
        );
        assert!(code.contains("pub enum Shape"));
        assert!(code.contains("fn area"));
        assert!(code.contains("match s"));
    }

    #[test]
    fn generates_boundary_parser_with_refinement_checks() {
        let code = generate_source(
            r#"
type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);
@boundary(json)
struct Article { id: U64, rank: U8, title: Title }

fn main() -> Unit { return (); }
"#,
        );
        assert!(code.contains("impl Article"));
        assert!(code.contains("parse_json"));
        assert!(code.contains("violates refinement"));
        assert!(code.contains("fn main()"));
        assert!(code.contains("axiom_main()"));
        assert!(code.contains("pub fn Article_parse_json"));
        assert!(code.contains("u8::try_from") || code.contains("u32::try_from"));
    }

    #[test]
    fn codegen_cannot_synthesize_missing_capabilities() {
        let code = generate_source("fn read(cap clock: Clock) -> I64 { return clock_now(); } fn bad() -> I64 { return read() + clock_now(); }");
        assert_eq!(code.matches("compile_error!").count(), 2);
        assert!(!code.contains("Clock::default()"));
    }

    #[test]
    fn generates_capability_and_region_threading() {
        let code = generate_source(
            r#"
fn helper(region r, cap log: Logger, x: borrow[r] Str) -> Unit {
    log(x);
    return ();
}

fn main(cap log: Logger) -> Unit {
    region r {
        let x: own[r] Str = "hello";
        helper(x);
    }
    return ();
}
"#,
        );
        assert!(code.contains("log: &axiom_rt::Logger"));
        assert!(code.contains("r: &axiom_rt::Region"));
        assert!(code.contains("helper(&r, log, x.clone())"));
    }

    #[test]
    fn uses_euclidean_division_helpers() {
        let code = generate_source("fn d(a: I64, b: I64) -> I64 { return a / b; }");
        assert!(code.contains("axiom_rt::div_i64(a, b)"));
    }

    #[test]
    fn escapes_rust_keywords() {
        let code = generate_source("fn f(move: U64) -> U64 { return move; }");
        assert!(code.contains("r#move: u64"));
    }

    #[test]
    fn generates_try_operator_and_clock_now() {
        let code = generate_source(
            r#"
fn parse_both(a: Bytes, b: Bytes, cap clk: Clock) -> Result[U64, Str] {
    let x: U64 = parse_u64_bytes(a)?;
    let y: U64 = parse_u64_bytes(b)?;
    let now: I64 = clock_now();
    return Ok(x + y);
}
"#,
        );
        assert!(code.contains("axiom_rt::parse_u64_bytes(&a.clone())?"));
        assert!(code.contains("clk.now_unix_secs()"));
    }

    #[test]
    fn indexed_records_clone_only_for_owned_reads() {
        let code = generate_source(
            "struct Row { values: List[U64] }
            fn get(xs: List[Row], i: U64) -> Row { return xs[i]; }
            fn first(xs: List[Row], i: U64) -> U64 { return xs[i].values[0]; }",
        );
        assert!(code.contains("xs[(i) as usize].clone()"), "{code}");
        assert!(code.contains("xs[(i) as usize].values["), "{code}");
        assert!(!code.contains("xs.clone()"), "{code}");
    }

    #[test]
    fn projecting_a_field_does_not_clone_the_enclosing_graph() {
        let code = generate_source(
            "struct Group { members: List[U64], count: U64 }
            struct Graph { group: Group }
            fn inspect(g: Graph) -> List[U64] {
                let xs = g.group.members;
                return list_push(xs, g.group.count);
            }",
        );
        assert!(
            code.contains("g.group.members.clone()") && code.contains("g.group.count"),
            "{code}"
        );
        assert!(
            !code.contains("g.clone()") && !code.contains("g.group.clone()"),
            "{code}"
        );
    }

    #[test]
    fn collection_reads_borrow_but_owned_results_and_distinct_updates_clone() {
        let code = generate_source(
            r#"
struct Batch { items: List[U64] }
fn read(xs: List[U64], m: Map[U64, U64]) -> Option[U64] {
    if (map_contains(m, list_len(xs))) { return map_get(m, map_len(m)); }
    return list_get(xs, 0);
}
pub fn inspect(batch: Batch, index: Map[U64, U64]) -> Option[U64] {
    return read(batch.items, index);
}
fn extend(xs: List[U64]) -> List[U64] {
    let ys: List[U64] = list_push(xs, 1);
    ys = list_push(ys, list_len(ys));
    return ys;
}
"#,
        );
        let (readers, writer) = code.split_once("fn extend").unwrap();
        assert!(readers.contains("fn read(xs: &Vec<u64>, m: &std::collections::BTreeMap"));
        assert!(readers.contains("fn inspect(batch: Batch, index: std::collections::BTreeMap"));
        assert!(!readers.contains(".clone()"), "{readers}");
        assert!(readers.contains("m.get(") && readers.contains(".cloned()"));
        assert!(writer.contains("xs.clone()"));
        assert!(writer.contains("ys.push("));
        assert!(!writer.contains("let mut __v = ys.clone()"));
    }

    #[test]
    fn mixed_map_updates_and_nested_reads_do_not_copy_the_table() {
        let code = generate_source(
            r#"
pub fn present(m: Map[U64, U64], key: U64) -> Bool {
    return map_contains(m, key);
}
pub fn pair(m: Map[U64, U64], key: U64) -> Bool {
    return present(m, key) and present(m, 0);
}
pub fn update(m: Map[U64, U64], key: U64) -> Bool {
    m = map_insert(m, key, 1);
    return pair(m, key);
}
"#,
        );
        assert!(code.contains("m.insert("), "{code}");
        assert!(!code.contains(".clone()"), "{code}");
    }

    #[test]
    fn public_readers_borrow_internally_and_updates_keep_owned_inputs() {
        let code = generate_source(
            r#"
pub fn contains(m: Map[U64, U64], key: U64) -> Bool {
    return map_contains(m, key);
}
pub fn extend(xs: List[U64], flag: Bool) -> List[U64] {
    if (flag) { xs = list_push(xs, 7); }
    return xs;
}
fn process(m: Map[U64, U64], xs: List[U64]) -> List[U64] {
    return extend(xs, contains(m, list_len(xs)));
}
"#,
        );
        assert!(code.contains("m: &std::collections::BTreeMap"), "{code}");
        assert!(!code.contains("m.clone()"), "{code}");
        assert!(code.contains("fn extend(xs: Vec<u64>"), "{code}");
        assert!(code.contains("extend(xs.clone(),"), "{code}");
    }

    #[test]
    fn list_get_does_not_truncate_u64_indices_on_wasm32() {
        let code = generate_source(
            "fn at(xs: List[U64], i: U64) -> Option[U64] { return list_get(xs, i); }",
        );
        assert!(code.contains("usize::try_from("));
        assert!(code.contains("_ => None"));
        assert!(!code.contains("as usize"));
    }

    #[test]
    fn inferred_local_uses_checked_element_width() {
        let code = generate_source(
            "fn first(xs: List[U8]) -> Option[U8] {
            let item = list_get(xs, 0); return item;
        }",
        );
        assert!(code.contains("let mut item: Option<u8>"), "{code}");
    }

    #[test]
    fn list_remove_at_checks_host_width_and_length() {
        let code = generate_source(
            "fn cut(xs: List[Str], i: U64) -> List[Str] { return list_remove_at(xs, i); }",
        );
        assert!(code.contains("usize::try_from("));
        assert!(code.contains("if i < xs.len()"));
        assert!(code.contains("(xs, _) => xs"));
        assert!(!code.contains("as usize"));
    }

    #[test]
    fn generates_map_and_nested_boundary_json() {
        let code = generate_source(
            r#"
type Tag = Str where (utf8_len(self) >= 1);

@boundary(json)
struct Author {
    name: Tag,
}

@boundary(json)
struct Post {
    author: Author,
    tags: List[Tag],
    subtitle: Option[Str],
}

fn demo() -> Map[Str, U64] {
    let counts: Map[Str, U64] = map_new();
    counts = map_insert(counts, "a", 1);
    return counts;
}
"#,
        );
        assert!(code.contains("Author::parse_json_value"));
        assert!(code.contains("axiom_rt::json::as_array"));
        assert!(code.contains("axiom_rt::json::get_optional_field"));
        assert!(code.contains("std::collections::BTreeMap"));
    }

    #[test]
    fn lib_mode_emits_boundary_guards_checked_wrapper_and_bigint_ts() {
        let source = r#"
type FeeBps = U64 where (self <= 10000);

pub fn compute_fee(amount: U64, bps: FeeBps) -> U64
    requires (amount <= 1000000000000)
    ensures (result <= amount)
{
    return (amount * bps) / 10000;
}
"#;
        let parsed = parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let typed = axiom_types::check(&parsed.program);
        assert!(!typed.has_errors(), "{:?}", typed.diagnostics);
        let lib = generate_lib(&parsed.program, &typed.program, &typed.expr_types);
        assert!(lib.lib_rs.contains("pub fn compute_fee("));
        assert!(lib.lib_rs.contains("assert!((bps <= 10000u64)"));
        assert!(lib.lib_rs.contains("assert!((amount <= 1000000000000u64)"));
        assert!(lib.lib_rs.contains("pub fn compute_fee_checked("));
        assert!(lib.lib_rs.contains("Result<u64, axiom_rt::BoundaryErr>"));
        assert!(lib
            .index_dts
            .contains("export function compute_fee(amount: bigint, bps: bigint): bigint;"));
        assert!(lib
            .index_dts
            .contains("export function compute_fee_checked(amount: bigint, bps: bigint):"));
    }
}
