use super::*;

impl Builder<'_> {
    pub(super) fn translate_builtin(&mut self, builtin: Builtin, args: &[Expr], ty: Type) -> Term {
        let name = builtin.name();
        match builtin {
            Builtin::Utf8Len
            | Builtin::StrLen
            | Builtin::BytesLen
            | Builtin::ListLen
            | Builtin::MapLen => {
                let (function, sort) = match builtin {
                    Builtin::Utf8Len | Builtin::StrLen => ("utf8_len", "Str"),
                    Builtin::BytesLen => ("bytes_len", "Bytes"),
                    Builtin::ListLen => ("list_len", "List"),
                    Builtin::MapLen => ("map_len", "Map"),
                    _ => unreachable!(),
                };
                self.declare_fun(function, &[sort], "Int");
                let arg = self.translate(&args[0]);
                let smt = format!("({function} {})", arg.smt);
                let bounds = Int(&smt).fits(Integer::U64).render();
                if self.diagnostics_only && !self.in_index_predicate && builtin == Builtin::ListLen
                {
                    self.list_witnesses.push(format!("(= {smt} 0)"));
                }
                // Lengths such as rows[i].values.len depend on a bound
                // index. Quantify their bounds alongside the guarded read.
                if self.in_index_predicate {
                    self.assume(&bounds);
                } else {
                    self.decls.push(format!("(assert {bounds})"));
                }
                Term { smt, ty }
            }
            Builtin::Log | Builtin::LogWarn => {
                if let Some(arg) = args.first() {
                    self.translate(arg);
                }
                Term {
                    smt: "0".to_string(),
                    ty: Type::Unit,
                }
            }
            Builtin::ClockNow => {
                let term = self.opaque(&Type::I64, "clock_now");
                self.assume_bounds(&term);
                term
            }
            Builtin::StrAppend => {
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
            Builtin::StrToBytes => {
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
            Builtin::IntToStr | Builtin::U64ToStr => {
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
            Builtin::U8ToU32
            | Builtin::U8ToU64
            | Builtin::U8ToI64
            | Builtin::U32ToU64
            | Builtin::U32ToI64 => match args.first() {
                Some(arg) => {
                    let term = self.translate(arg);
                    Term { smt: term.smt, ty }
                }
                None => self.opaque(&ty, "cast"),
            },
            Builtin::U64ToI64
            | Builtin::I64ToU64
            | Builtin::U64ToU32
            | Builtin::U64ToU8
            | Builtin::U32ToU8
            | Builtin::I64ToU32
            | Builtin::I64ToU8 => match args.first() {
                Some(arg) => {
                    let term = self.translate(arg);
                    self.declare_fun("tag_of", &["Int"], "Int");
                    self.declare_fun("some_val_Int", &["Int"], "Int");
                    let out = self.opaque(&ty, name);
                    self.assume_bounds(&out);
                    let Type::Option(target) = &ty else {
                        unreachable!("checked cast returns Option")
                    };
                    let width = target.integer().expect("checked cast targets an integer");
                    let in_range = Int(&term.smt).fits(width).render();
                    self.assume(&format!("(= (tag_of {}) (ite {in_range} 1 0))", out.smt));
                    self.assume(&format!(
                        "(=> {in_range} (= (some_val_Int {}) {}))",
                        out.smt, term.smt
                    ));
                    out
                }
                None => self.opaque(&ty, name),
            },
            Builtin::Assert => {
                if let Some(arg) = args.first() {
                    let cond = self.translate(arg);
                    // Only isolated runtime tests may rely on the assertion trapping.
                    if !self.sig.is_test || self.in_spec {
                        self.obligation(
                            cond.smt.clone(),
                            ObligationKind::Assertion,
                            arg.id,
                            arg.span,
                            arg.to_source(),
                            "prove_assertion",
                        );
                    }
                    self.assume(&cond.smt);
                }
                Term {
                    smt: "0".to_string(),
                    ty: Type::Unit,
                }
            }
            Builtin::IsOk | Builtin::IsSome => {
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
            Builtin::IsErr | Builtin::IsNone => {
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
            Builtin::UnwrapOk | Builtin::UnwrapSome => match args.first() {
                Some(arg) => {
                    // Keep the array read in the term itself. Compatibility
                    // queries compare contract terms outside their local path
                    // assumptions, so an opaque Option projection loses the index.
                    if builtin == Builtin::UnwrapSome && ty == Type::U64 {
                        if let Some(Op::Builtin(Builtin::ListGet, [xs, i])) =
                            self.expr_types.get(&arg.id).and_then(|e| e.operation(arg))
                        {
                            let list = self.translate(xs);
                            let index = self.translate(i);
                            self.declare_fun("list_len", &["List"], "Int");
                            self.obligation(
                                format!("(< {} (list_len {}))", index.smt, list.smt),
                                ObligationKind::Variant,
                                arg.id,
                                arg.span,
                                format!("is_some({})", arg.to_source()),
                                "guard_extraction",
                            );
                            return self.list_read(&list, &index, Type::U64);
                        }
                    }
                    let term = self.translate(arg);
                    let test = if builtin == Builtin::UnwrapOk {
                        "is_ok"
                    } else {
                        "is_some"
                    };
                    self.obligation(
                        format!("(= (tag_of {}) 1)", term.smt),
                        ObligationKind::Variant,
                        arg.id,
                        arg.span,
                        format!("{test}({})", arg.to_source()),
                        "guard_extraction",
                    );
                    let sort = self.sort_of(&ty);
                    let proj = format!(
                        "{}_{}",
                        if builtin == Builtin::UnwrapOk {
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
            Builtin::ListNew => {
                let out = self.opaque(&ty, "list_new");
                self.declare_fun("list_len", &["List"], "Int");
                self.assume(&format!("(= (list_len {}) 0)", out.smt));
                out
            }
            Builtin::ListPush => {
                let list = self.translate(&args[0]);
                let item = self.translate(&args[1]);
                let out = self.opaque(&ty, "list_push");
                self.assume_bounds(&out);
                let items = self.list_items(&item.ty);
                let len = format!("(list_len {})", list.smt);
                // Leave growth at u64::MAX unconstrained. An impossible length
                // must not contradict the U64 bounds and prove arbitrary goals.
                self.assume(&format!(
                    "(=> (< {len} {}) (and (= (list_len {}) (+ {len} 1)) \
                     (= ({items} {}) (store ({items} {}) {len} {}))))",
                    u64::MAX,
                    out.smt,
                    out.smt,
                    list.smt,
                    item.smt
                ));
                out
            }
            Builtin::ListRemoveAt => {
                let list = self.translate(&args[0]);
                let index = self.translate(&args[1]);
                let out = self.opaque(&ty, "list_remove_at");
                self.assume_bounds(&out);
                if let Type::List(inner) = self.checked.resolve_named(&ty) {
                    let items = self.list_items(&inner);
                    let xs = &list.smt;
                    let i = &index.smt;
                    let ys = &out.smt;
                    // The quantifier binds a symbol outside Axiom's identifier alphabet.
                    // Out-of-range removal returns the original list, including identity.
                    self.assume(&format!(
                        "(ite (< {i} (list_len {xs})) \
                         (and (= (list_len {ys}) (- (list_len {xs}) 1)) \
                         (forall ((remove.j Int)) (=> (and (<= 0 remove.j) (< remove.j (list_len {ys}))) \
                         (= (select ({items} {ys}) remove.j) (select ({items} {xs}) (ite (< remove.j {i}) remove.j (+ remove.j 1))))))) \
                         (= {ys} {xs}))"
                    ));
                }
                out
            }
            Builtin::AllIndices => {
                // The upper bound is evaluated even when the range is empty.
                let outer_bound = self.in_index_bound;
                self.in_index_bound = true;
                let end = self.translate(&args[0]).smt;
                self.in_index_bound = outer_bound;
                let Some(Op::Ident(index)) = self
                    .expr_types
                    .get(&args[1].id)
                    .and_then(|e| e.operation(&args[1]))
                else {
                    self.pending.push(
                        Diagnostic::error(
                            "AX-SMT-005",
                            "missing_type_information",
                            "missing all_indices binding",
                        )
                        .at(args[1].id, args[1].span),
                    );
                    return self.opaque(&ty, "invalid_index");
                };
                // Check reads with a fresh arbitrary index. The same symbol
                // becomes bound in the returned term, never a runtime input.
                let sym = self.fresh("all_index");
                self.declare_const(&sym, "Int");
                let range = format!("(and (<= 0 {sym}) (< {sym} {end}))");
                let saved = self.env.insert(
                    index.to_owned(),
                    Term {
                        smt: sym.clone(),
                        ty: Type::U64,
                    },
                );
                let mark = self.assumptions.len();
                self.assume(&range);
                let previous = self.in_index_predicate;
                self.in_index_predicate = true;
                let predicate = self.translate(&args[2]).smt;
                self.in_index_predicate = previous;
                let facts = self.assumptions.split_off(mark + 1);
                self.assumptions.truncate(mark);
                if let Some(old) = saved {
                    self.env.insert(index.to_owned(), old);
                } else {
                    self.env.remove(index);
                }
                let quantify = |body: &str| format!("(forall (({sym} Int)) (=> {range} {body}))");
                // Preserve guarded element bounds even when proving a negation.
                if !facts.is_empty() {
                    let constraints = facts
                        .iter()
                        .map(AsRef::as_ref)
                        .collect::<Vec<&str>>()
                        .join(" ");
                    self.assume(&quantify(&format!("(and {constraints})")));
                }
                Term {
                    smt: quantify(&predicate),
                    ty,
                }
            }
            Builtin::ListPrefixLt | Builtin::ListPrefixLe => {
                let list = self.translate(&args[0]).smt;
                let end = self.translate(&args[1]).smt;
                let bound = self.translate(&args[2]).smt;
                let cmp = if builtin == Builtin::ListPrefixLt {
                    "<"
                } else {
                    "<="
                };
                self.declare_fun("list_len", &["List"], "Int");
                let item = self.bounded_u64_list_item(&list);
                // Bind only valid prefix indices. The dot prevents capture of
                // Axiom variables. Keep the quantifier inside the Boolean term
                // so negation and conditional uses retain their full meaning.
                let smt = format!(
                    "(and (<= {end} (list_len {list})) (forall ((prefix.j Int)) \
                     (=> (and (<= 0 prefix.j) (< prefix.j {end})) \
                     ({cmp} {item} {bound}))))"
                );
                Term { smt, ty }
            }
            Builtin::ListGet => {
                let list = self.translate(&args[0]);
                let index = self.translate(&args[1]);
                let out = if self.comparing_contracts {
                    self.declare_fun("compat_list_get", &["List", "Int"], "Int");
                    Term {
                        smt: format!("(compat_list_get {} {})", list.smt, index.smt),
                        ty: ty.clone(),
                    }
                } else {
                    self.opaque(&ty, "list_get")
                };
                self.assume_bounds(&out);
                self.declare_fun("list_len", &["List"], "Int");
                let present = format!("(< {} (list_len {}))", index.smt, list.smt);
                self.assume(&format!("(= (tag_of {}) (ite {present} 1 0))", out.smt));
                if let Type::Option(inner) = self.checked.resolve_named(&ty) {
                    let sort = self.sort_of(&inner);
                    let items = self.list_items(&inner);
                    let proj = format!("some_val_{}", sanitize(&sort));
                    self.declare_fun(&proj, &["Int"], &sort);
                    self.assume(&format!(
                        "(=> {present} (= ({proj} {}) (select ({items} {}) {})))",
                        out.smt, list.smt, index.smt
                    ));
                }
                out
            }
            Builtin::MapNew => {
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
            Builtin::MapContains => {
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
            Builtin::MapInsert => {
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
            Builtin::MapRemove => {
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
            Builtin::MapGet => {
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
            Builtin::ParseU64Bytes
            | Builtin::BytesGet
            | Builtin::BytesSlice
            | Builtin::BytesToStr
            | Builtin::StrContains
            | Builtin::StrSplit
            | Builtin::FsRead
            | Builtin::FsWrite
            | Builtin::RandomU64 => {
                for arg in args {
                    self.translate(arg);
                }
                let term = self.opaque(&ty, "builtin");
                self.assume_bounds(&term);
                term
            }
        }
    }

    // SMT arrays store Int. Bind the whole in-range domain, including
    // positions that a prefix predicate may inspect without a direct read.
    pub(super) fn bounded_u64_list_item(&mut self, list: &str) -> String {
        let items = self.list_items(&Type::U64);
        let item = format!("(select ({items} {list}) prefix.j)");
        let fits = Int(&item).fits(Integer::U64).render();
        self.assume(&format!(
            "(forall ((prefix.j Int)) (=> (and (<= 0 prefix.j) (< prefix.j (list_len {list}))) {fits}))"
        ));
        item
    }

    pub(super) fn list_read(&mut self, list: &Term, index: &Term, ty: Type) -> Term {
        let items = self.list_items(&ty);
        let value = Term {
            smt: format!("(select ({items} {}) {})", list.smt, index.smt),
            ty,
        };
        self.assume_bounds(&value);
        value
    }

    pub(super) fn list_items_name(sort: &str) -> String {
        format!("list_items_{}", sanitize(sort))
    }

    pub(super) fn list_items(&mut self, element: &Type) -> String {
        let sort = self.sort_of(element);
        let name = Self::list_items_name(&sort);
        self.declare_fun(&name, &["List"], &format!("(Array Int {sort})"));
        name
    }
}
