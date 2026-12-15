//! Safe-Rust code generation for Axiom programs.
//!
//! The generated crate is ordinary safe Rust (`#![forbid(unsafe_code)]` in the
//! emitted file) that depends on the small `axiom-rt` runtime. Regions become
//! bump-arena handles, capabilities become zero-sized token references, and
//! `@boundary(json)` structs get a strict `parse_json` constructor that
//! re-checks every refinement predicate at the trust boundary.

use std::collections::{BTreeMap, HashMap};

use axiom_ast::{
    BinOp, Block, EnumDecl, Expr, ExprKind, FnDecl, Item, MatchArm, NodeId, Param, Pattern,
    Program, Stmt, StmtKind, StructDecl, UnOp,
};
use axiom_types::{type_from_expr, CheckedProgram, ParamInfo, Type};

pub struct GeneratedSource {
    pub main_rs: String,
}

pub struct GeneratedLib {
    pub lib_rs: String,
    pub index_dts: String,
}

pub fn generate(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &BTreeMap<NodeId, Type>,
) -> GeneratedSource {
    let mut generator = Generator::new(checked, expr_types, false);
    generator.generate_program(program);
    GeneratedSource {
        main_rs: generator.out,
    }
}

pub fn generate_lib(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &BTreeMap<NodeId, Type>,
) -> GeneratedLib {
    let mut generator = Generator::new(checked, expr_types, true);
    generator.generate_program(program);
    let index_dts = generate_ts_declarations(program, checked);
    GeneratedLib {
        lib_rs: generator.out,
        index_dts,
    }
}

pub fn generate_test_runner(
    program: &Program,
    checked: &CheckedProgram,
    expr_types: &BTreeMap<NodeId, Type>,
) -> GeneratedSource {
    let mut generator = Generator::new(checked, expr_types, false);
    generator.generate_test_program(program);
    GeneratedSource {
        main_rs: generator.out,
    }
}

struct Generator<'a> {
    checked: &'a CheckedProgram,
    expr_types: &'a BTreeMap<NodeId, Type>,
    out: String,
    indent: usize,
    lib_mode: bool,
    cap_names: HashMap<String, String>,
    region_kinds: HashMap<String, bool>,
    self_name: Option<String>,
}

impl<'a> Generator<'a> {
    fn new(
        checked: &'a CheckedProgram,
        expr_types: &'a BTreeMap<NodeId, Type>,
        lib_mode: bool,
    ) -> Self {
        Self {
            checked,
            expr_types,
            out: String::new(),
            indent: 0,
            lib_mode,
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
        for (name, ty) in &fields {
            let resolved = self.checked.resolve_named(ty);
            if let Type::Option(inner) = resolved {
                let inner_expr = self.boundary_value_expr("__v", name, &inner);
                self.line(&format!(
                    "let {}: {} = match axiom_rt::json::get_optional_field(value, {:?}) {{",
                    rust_ident(name),
                    self.rust_type(ty),
                    name
                ));
                self.indent += 1;
                self.line(&format!("Some(__v) => Some({inner_expr}),"));
                self.line("None => None,");
                self.indent -= 1;
                self.line("};");
            } else {
                let raw_expr = format!("axiom_rt::json::get_field(value, {:?})?", name);
                let val_expr = self.boundary_value_expr(&raw_expr, name, ty);
                self.line(&format!(
                    "let {}: {} = {val_expr};",
                    rust_ident(name),
                    self.rust_type(ty),
                ));
            }
        }
        let fields_init: Vec<String> = fields
            .iter()
            .map(|(name, _)| format!("{}: {}", rust_ident(name), rust_ident(name)))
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
                let inner = self.to_json_value_expr("__item", &elem);
                format!(
                    "axiom_rt::json::JsonValue::Array({access}.iter().map(|__item| {inner}).collect())"
                )
            }
            Type::Option(inner) => {
                let some_code = self.to_json_value_expr("__v", &inner);
                format!(
                    "match &{access} {{ Some(__v) => {some_code}, None => axiom_rt::json::JsonValue::Null }}"
                )
            }
            Type::Named(struct_name) => {
                if self
                    .checked
                    .structs
                    .get(&struct_name)
                    .and_then(|s| s.boundary.as_ref())
                    .is_some()
                {
                    format!("{access}.to_json_value()")
                } else {
                    "axiom_rt::json::JsonValue::Null".to_string()
                }
            }
            _ => "axiom_rt::json::JsonValue::Null".to_string(),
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
        let name = if f.name == "main" {
            "axiom_main".to_string()
        } else {
            rust_ident(&f.name)
        };
        let ret = type_from_expr(self.checked, &f.ret);
        let ret_rust = self.rust_type(&ret);
        let params = self.rust_params(&f.params);
        let vis = if self.lib_mode { "pub " } else { "" };
        let guards = if self.lib_mode {
            self.collect_boundary_guards(f)
        } else {
            Vec::new()
        };
        self.line(&format!(
            "{vis}fn {name}({}) -> {ret_rust} {{",
            params.join(", ")
        ));
        self.indent += 1;
        for (cond, msg) in &guards {
            self.line(&format!("assert!({cond}, {msg:?});"));
        }
        self.block(&f.body);
        self.indent -= 1;
        self.line("}");
        self.blank();

        if self.lib_mode && !guards.is_empty() {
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
            let forward_args: Vec<String> = f
                .params
                .iter()
                .map(|param| match param {
                    Param::Value { name, .. }
                    | Param::Region { name, .. }
                    | Param::Cap { name, .. } => rust_ident(name),
                })
                .collect();
            self.line(&format!("Ok({name}({}))", forward_args.join(", ")));
            self.indent -= 1;
            self.line("}");
            self.blank();
        }
    }

    fn collect_boundary_guards(&mut self, f: &FnDecl) -> Vec<(String, String)> {
        let mut guards = Vec::new();
        for param in &f.params {
            if let Param::Value { name, ty, .. } = param {
                let mut cur = type_from_expr(self.checked, ty);
                let mut preds = Vec::new();
                while let Type::Named(alias_name) = &cur {
                    if let Some(alias) = self.checked.aliases.get(alias_name).cloned() {
                        if let Some(pred) = alias.predicate {
                            preds.push(pred);
                        }
                        cur = alias.base;
                    } else {
                        break;
                    }
                }
                // Check base refinements before outer refinements.
                preds.reverse();
                let ident = rust_ident(name);
                let self_expr = if self.is_copy(&cur) {
                    ident
                } else {
                    format!("{ident}.clone()")
                };
                for pred in preds {
                    let prev_self = self.self_name.replace(self_expr.clone());
                    let cond = self.expr(&pred);
                    self.self_name = prev_self;
                    let pred_src = pred.to_source().replace('"', "'");
                    let msg = format!(
                        "Axiom boundary precondition violated in `{}`: parameter `{name}` violates refinement `{pred_src}`",
                        f.name
                    );
                    guards.push((cond, msg));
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

    fn rust_params(&mut self, params: &[Param]) -> Vec<String> {
        let mut out = Vec::new();
        for param in params {
            match param {
                Param::Value { name, ty, .. } => {
                    let ty = type_from_expr(self.checked, ty);
                    out.push(format!("{}: {}", rust_ident(name), self.rust_type(&ty)));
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

    fn stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Let { name, ty, init } => {
                let declared = type_from_expr(self.checked, ty);
                let rust = self.rust_type(&declared);
                let value = self.expr(init);
                self.line(&format!("let mut {}: {rust} = {value};", rust_ident(name)));
            }
            StmtKind::Assign { name, value } => {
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
        match &expr.kind {
            ExprKind::IntLit { value } => {
                let suffix = match self.expr_type(expr) {
                    Some(Type::U8) => "u8",
                    Some(Type::U32) => "u32",
                    Some(Type::U64) => "u64",
                    Some(Type::I64) => "i64",
                    _ => "",
                };
                format!("{value}{suffix}")
            }
            ExprKind::FloatLit { value } => format!("{value:?}f64"),
            ExprKind::BoolLit { value } => value.to_string(),
            ExprKind::StrLit { value } => format!("{value:?}.to_string()"),
            ExprKind::BytesLit { value } => {
                let items: Vec<String> = value.iter().map(|b| format!("{b}u8")).collect();
                format!("vec![{}]", items.join(", "))
            }
            ExprKind::Unit => "()".to_string(),
            ExprKind::Ident { name } => {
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
            ExprKind::Field { base, field } => {
                format!("{}.{}", self.expr(base), rust_ident(field))
            }
            ExprKind::Call { callee, args } => self.call(callee, args),
            ExprKind::StructLit { name, fields } => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|field| {
                        format!("{}: {}", rust_ident(&field.name), self.expr(&field.value))
                    })
                    .collect();
                format!("{} {{ {} }}", rust_ident(name), fields.join(", "))
            }
            ExprKind::EnumCtor {
                enum_name,
                variant,
                payload,
            } => {
                let head = match enum_name {
                    Some(name) => format!("{}::{}", rust_ident(name), rust_ident(variant)),
                    None => rust_ident(variant),
                };
                match payload {
                    Some(inner) => format!("{head}({})", self.expr(inner)),
                    None => head,
                }
            }
            ExprKind::Binary { op, left, right } => self.binary(*op, left, right, expr),
            ExprKind::Unary { op, expr: inner } => {
                let is_i64 = self
                    .expr_type(expr)
                    .map(|t| matches!(self.checked.resolve_named(t), Type::I64))
                    .unwrap_or(false);
                if matches!(op, UnOp::Neg) && is_i64 {
                    if let ExprKind::IntLit {
                        value: 9_223_372_036_854_775_808,
                    } = inner.kind
                    {
                        return "i64::MIN".to_string();
                    }
                }
                let inner = self.expr(inner);
                match op {
                    UnOp::Neg if is_i64 => format!("axiom_rt::neg_i64({inner})"),
                    UnOp::Neg => format!("(-{inner})"),
                    UnOp::Not => format!("(!{inner})"),
                }
            }
            ExprKind::Index { base, index } => {
                let base_code = self.expr(base);
                let index_code = self.expr(index);
                match self.expr_type(base) {
                    Some(Type::Str) => {
                        format!("{base_code}.as_bytes()[({index_code}) as usize]")
                    }
                    _ => format!("{base_code}[({index_code}) as usize]"),
                }
            }
            ExprKind::Try { expr: inner } => format!("({}?)", self.expr(inner)),
            ExprKind::Paren { inner } => format!("({})", self.expr(inner)),
        }
    }

    fn expr_type(&self, expr: &Expr) -> Option<&Type> {
        self.expr_types.get(&expr.id)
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

    fn binary(&mut self, op: BinOp, left: &Expr, right: &Expr, node: &Expr) -> String {
        let l = self.expr(left);
        let r = self.expr(right);
        let operand_ty = self.expr_type(left).cloned().unwrap_or(Type::Error);
        let resolved = self.checked.resolve_named(&operand_ty);
        let _ = node;
        let suffix = match resolved {
            Type::I64 => Some("i64"),
            Type::U64 => Some("u64"),
            Type::U8 => Some("u8"),
            Type::U32 => Some("u32"),
            _ => None,
        };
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

    fn call(&mut self, callee: &Expr, args: &[Expr]) -> String {
        let ExprKind::Ident { name } = &callee.kind else {
            let args: Vec<String> = args.iter().map(|arg| self.expr(arg)).collect();
            return format!("({})", args.join(", "));
        };
        let name = name.clone();

        if let Some(sig) = self.checked.fns.get(&name).cloned() {
            if name == "main" {
                // Calling the entry point is not meaningful; emit the wrapper name anyway.
            }
            let fn_name = if name == "main" {
                "axiom_main".to_string()
            } else {
                rust_ident(&name)
            };
            let mut rendered_args = Vec::new();
            let mut value_index = 0;
            for param in &sig.params {
                match param {
                    ParamInfo::Value { .. } => {
                        if let Some(arg) = args.get(value_index) {
                            rendered_args.push(self.expr(arg));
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
                            None => format!("&axiom_rt::{}::default()", rust_ident(cap)),
                        };
                        rendered_args.push(arg);
                    }
                }
            }
            return format!("{fn_name}({})", rendered_args.join(", "));
        }

        self.builtin_call(&name, args)
    }

    fn builtin_call(&mut self, name: &str, args: &[Expr]) -> String {
        let rendered: Vec<String> = args.iter().map(|arg| self.expr(arg)).collect();
        let a = rendered.first().cloned().unwrap_or_default();
        match name {
            "utf8_len" | "str_len" => format!("axiom_rt::utf8_len(&{a})"),
            "bytes_len" => format!("axiom_rt::bytes_len(&{a})"),
            "list_len" => format!("({a}.len() as u64)"),
            "map_len" => format!("({a}.len() as u64)"),
            "log" => match self.cap_names.get("Logger") {
                Some(cap) => format!("{}.log(&{a})", rust_ident(cap)),
                None => format!("println!(\"{{}}\", {a})"),
            },
            "log_warn" => match self.cap_names.get("Logger") {
                Some(cap) => format!("{}.warn(&{a})", rust_ident(cap)),
                None => format!("eprintln!(\"warning: {{}}\", {a})"),
            },
            "clock_now" => match self.cap_names.get("Clock") {
                Some(cap) => format!("{}.now_unix_secs()", rust_ident(cap)),
                None => "axiom_rt::Clock::default().now_unix_secs()".to_string(),
            },
            "fs_read" => match self.cap_names.get("FsRead") {
                Some(cap) => format!("{}.read_to_string(&{a})", rust_ident(cap)),
                None => format!("axiom_rt::FsRead::default().read_to_string(&{a})"),
            },
            "fs_write" => match self.cap_names.get("FsWrite") {
                Some(cap) => format!("{}.write_str(&{a}, &{})", rust_ident(cap), rendered[1]),
                None => format!(
                    "axiom_rt::FsWrite::default().write_str(&{a}, &{})",
                    rendered[1]
                ),
            },
            "random_u64" => match self.cap_names.get("Random") {
                Some(cap) => format!("{}.next_u64()", rust_ident(cap)),
                None => "axiom_rt::Random::default().next_u64()".to_string(),
            },
            "str_append" => format!("format!(\"{{}}{{}}\", {}, {})", a, rendered[1]),
            "str_contains" => format!("{a}.contains(&{})", rendered[1]),
            "str_split" => format!(
                "{a}.split(&{}).map(str::to_string).collect::<Vec<String>>()",
                rendered[1]
            ),
            "str_to_bytes" => format!("{a}.into_bytes()"),
            "bytes_get" => format!("{a}.get({} as usize).copied()", rendered[1]),
            "bytes_slice" => format!(
                "axiom_rt::bytes_slice(&{a}, {}, {})",
                rendered[1], rendered[2]
            ),
            "bytes_to_str" => format!("axiom_rt::bytes_to_str({a})"),
            "list_new" => "Vec::new()".to_string(),
            "list_push" => format!("{{ let mut __v = {a}; __v.push({}); __v }}", rendered[1]),
            "list_get" => format!("{a}.get({} as usize).cloned()", rendered[1]),
            "map_new" => "std::collections::BTreeMap::new()".to_string(),
            "map_insert" => format!(
                "{{ let mut __m = {a}; __m.insert({}, {}); __m }}",
                rendered[1], rendered[2]
            ),
            "map_get" => format!("{a}.get(&{}).cloned()", rendered[1]),
            "map_contains" => format!("{a}.contains_key(&{})", rendered[1]),
            "map_remove" => format!("{{ let mut __m = {a}; __m.remove(&{}); __m }}", rendered[1]),
            "int_to_str" | "u64_to_str" => format!("{a}.to_string()"),
            "u8_to_u32" => format!("u32::from({a})"),
            "u8_to_u64" | "u32_to_u64" => format!("u64::from({a})"),
            "u8_to_i64" | "u32_to_i64" => format!("i64::from({a})"),
            "u64_to_i64" => format!("i64::try_from({a}).ok()"),
            "i64_to_u64" => format!("u64::try_from({a}).ok()"),
            "u64_to_u32" | "i64_to_u32" => format!("u32::try_from({a}).ok()"),
            "u64_to_u8" | "u32_to_u8" | "i64_to_u8" => format!("u8::try_from({a}).ok()"),
            "parse_u64_bytes" => format!("axiom_rt::parse_u64_bytes(&{a})"),
            "assert" => format!("assert!({a}, \"Axiom assertion failed\")"),
            "is_ok" => format!("{a}.is_ok()"),
            "is_err" => format!("{a}.is_err()"),
            "unwrap_ok" => format!("{a}.expect(\"Axiom unwrap_ok on Err\")"),
            "is_some" => format!("{a}.is_some()"),
            "is_none" => format!("{a}.is_none()"),
            "unwrap_some" => format!("{a}.expect(\"Axiom unwrap_some on None\")"),
            _ => format!("{name}({})", rendered.join(", ")),
        }
    }

    // -- types --------------------------------------------------------------

    fn rust_type(&self, ty: &Type) -> String {
        match self.checked.resolve_named(ty) {
            Type::U8 => "u8".to_string(),
            Type::U32 => "u32".to_string(),
            Type::U64 => "u64".to_string(),
            Type::I64 => "i64".to_string(),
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

fn generate_ts_declarations(program: &Program, checked: &CheckedProgram) -> String {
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
            Item::Fn(f) if f.name != "main" => {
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
                    let has_guards = !f.requires.is_empty()
                        || sig.value_params().any(|(_, ty)| {
                            matches!(ty, Type::Named(name) if checked.aliases.get(name).and_then(|a| a.predicate.as_ref()).is_some())
                        });
                    if has_guards {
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

fn compute_fee(amount: U64, bps: FeeBps) -> U64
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
