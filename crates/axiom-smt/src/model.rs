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

fn render_sexpr(sexpr: &Sexpr) -> String {
    match sexpr {
        Sexpr::Atom(atom) => atom.clone(),
        Sexpr::List(items) => format!(
            "({})",
            items.iter().map(render_sexpr).collect::<Vec<_>>().join(" ")
        ),
    }
}

fn base_name(name: &str) -> String {
    let name = name.split('!').next().unwrap_or(name);
    for prefix in [
        "p_", "m_", "call_", "havoc_", "join_", "item_", "lit_", "s_", "b_",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    name.to_string()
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
            let rendered = render_sexpr(&items[4]);
            let value = match rendered.parse::<i64>() {
                Ok(number) => serde_json::Value::from(number),
                Err(_) => serde_json::Value::String(rendered),
            };
            map.entry(base_name(name)).or_insert(value);
        }
    }
    visit(&sexprs, &mut map);
    serde_json::Value::Object(map)
}
