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

pub(super) fn first_false(output: &str, count: usize) -> Result<usize, String> {
    let exprs = parse_sexprs(output);
    let [Sexpr::List(pairs)] = exprs.as_slice() else {
        return Err("invalid Z3 goal values".into());
    };
    if pairs.len() != count {
        return Err("incomplete Z3 goal values".into());
    }
    let mut index = None;
    for (i, pair) in pairs.iter().enumerate() {
        let Sexpr::List(pair) = pair else {
            return Err("invalid Z3 goal pair".into());
        };
        match pair.as_slice() {
            [_, Sexpr::Atom(v)] if v == "true" => {}
            [_, Sexpr::Atom(v)] if v == "false" => {
                index.get_or_insert(i);
            }
            _ => return Err("non-Boolean Z3 goal value".into()),
        }
    }
    index.ok_or_else(|| "counterexample has no false conjunct".into())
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

fn base_name(name: &str) -> Option<String> {
    let name = name.split('!').next().unwrap_or(name);
    if matches!(
        name,
        "str_concat"
            | "str_to_bytes_f"
            | "int_to_str_f"
            | "tag_of"
            | "try_err"
            | "parse_u64_bytes_f"
    ) || name.starts_with("fn_")
        || name.starts_with("some_val_")
        || name.starts_with("ok_val_")
        || name.starts_with("map_has_")
        || name.starts_with("map_val_")
        || name.starts_with("list_get_")
        || name.starts_with("bytes_get_")
        || name.starts_with("f64_")
    {
        return None;
    }
    if let Some(rest) = name.strip_prefix("field_") {
        if let Some((struct_name, field_name)) = rest.split_once('_') {
            return Some(format!("{struct_name}.{field_name}"));
        }
    }
    for prefix in [
        "p_", "m_", "call_", "havoc_", "join_", "item_", "lit_", "s_", "b_",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return Some(rest.to_string());
        }
    }
    Some(name.to_string())
}

fn parse_model_value(sexpr: &Sexpr) -> Option<serde_json::Value> {
    match sexpr {
        Sexpr::Atom(atom) => {
            if atom.starts_with("S_") && atom.contains("!val!") {
                return None;
            }
            if atom == "true" {
                return Some(serde_json::Value::Bool(true));
            }
            if atom == "false" {
                return Some(serde_json::Value::Bool(false));
            }
            if let Ok(number) = atom.parse::<i64>() {
                return Some(serde_json::Value::from(number));
            }
            Some(serde_json::Value::String(atom.clone()))
        }
        Sexpr::List(items) => {
            if items.len() == 2 {
                if let (Sexpr::Atom(op), Sexpr::Atom(num)) = (&items[0], &items[1]) {
                    if op == "-" {
                        if let Ok(n) = num.parse::<i64>() {
                            return Some(serde_json::Value::from(-n));
                        }
                        if num == "9223372036854775808" {
                            return Some(serde_json::Value::from(i64::MIN));
                        }
                    }
                }
            }
            Some(serde_json::Value::String(render_sexpr(sexpr)))
        }
    }
}

pub(super) fn model_to_json(output: &str) -> serde_json::Value {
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
            let Some(clean_name) = base_name(name) else {
                continue;
            };
            let Some(value) = parse_model_value(&items[4]) else {
                continue;
            };
            map.entry(clean_name).or_insert(value);
        }
    }
    visit(&sexprs, &mut map);
    serde_json::Value::Object(map)
}

fn scalar_value(value: &Sexpr) -> Option<serde_json::Value> {
    if let Sexpr::Atom(n) = value {
        if let Ok(n) = n.parse::<u64>() {
            return Some(n.into());
        }
    }
    parse_model_value(value).filter(|v| v.is_boolean() || v.is_number())
}

// Keep full SMT symbols here. Source-name normalization merges fresh candidates.
pub(super) fn scalar_values(output: &str) -> std::collections::HashMap<String, serde_json::Value> {
    let mut values = std::collections::HashMap::new();
    for expr in parse_sexprs(output) {
        let Sexpr::List(defs) = expr else { continue };
        for def in defs {
            let Sexpr::List(parts) = def else { continue };
            if let [Sexpr::Atom(op), Sexpr::Atom(name), Sexpr::List(params), _, value] =
                parts.as_slice()
            {
                if op == "define-fun" && params.is_empty() {
                    if let Some(v) = scalar_value(value) {
                        values.insert(name.clone(), v);
                    }
                }
            }
        }
    }
    values
}

pub(super) fn observations(raw: &str, count: usize) -> Result<Vec<serde_json::Value>, String> {
    let expressions = parse_sexprs(raw);
    let [Sexpr::List(pairs)] = expressions.as_slice() else {
        return Err("malformed compatibility witness".into());
    };
    if pairs.len() != count {
        return Err("incomplete compatibility witness".into());
    }
    pairs
        .iter()
        .map(|pair| {
            if let Sexpr::List(parts) = pair {
                if let [_, value] = parts.as_slice() {
                    return scalar_value(value)
                        .ok_or_else(|| "invalid compatibility witness value".into());
                }
            }
            Err("invalid compatibility witness value".into())
        })
        .collect()
}

#[test]
fn compatibility_values_must_be_complete_scalars() {
    assert!(observations("((x 1))", 2).is_err());
    assert!(observations("((x unknown))", 1).is_err());
    assert!(observations("(error)", 1).is_err());
    assert_eq!(
        observations("((x 18446744073709551615) (y (- 9223372036854775808)))", 2).unwrap(),
        vec![serde_json::json!(u64::MAX), serde_json::json!(i64::MIN)]
    );
}
