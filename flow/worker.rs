use std::io::{self, BufRead};
use tables::{decide_checked, plan_checked, revise, Graph, Lease};

// One reply per request. If any checked call fails, discard the entire batch.
fn batch(op: &str, raw: &str) -> Option<String> {
    let mut output = String::from("[");
    for (i, group) in raw.split(';').enumerate() {
        let values = group
            .split_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        if i > 0 {
            output.push(',');
        }
        if op == "round" {
            let [remainder, divisor, parity] = values.as_slice() else {
                return None;
            };
            if *parity > 1 {
                return None;
            }
            let up = tables::round_up_checked(*remainder, *divisor, *parity == 1).ok()?;
            output.push_str(if up { "true" } else { "false" });
        } else if op == "bounds" {
            output.push_str(&tables::bounds_checked(values).ok()?.to_json());
        } else {
            output.push_str(if tables::accepts_checked(values, op == "all").ok()? {
                "true"
            } else {
                "false"
            });
        }
    }
    output.push(']');
    Some(output)
}

// Labels stay in the host. Only symbol IDs, positions and metric names cross here.
fn schema(line: &str) -> Option<String> {
    let (plan, names) = line.split_once(" | ")?;
    let mut parts = plan.split_whitespace();
    let op = parts.next()?;
    let width = parts.next()?.parse::<usize>().ok()?;
    let units = parts
        .by_ref()
        .take(width)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if units.len() != width {
        return None;
    }
    let mut columns = names
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if columns.len() < width {
        return None;
    }
    let requested = columns.split_off(width);
    if columns.contains(&0) || requested.is_empty() {
        return None;
    }
    let positions = tables::resolve(columns.clone(), requested.clone());
    if !tables::aligned_checked(columns, requested.clone(), positions.clone()).ok()? {
        let missing = positions
            .iter()
            .zip(&requested)
            .position(|(&p, &name)| p == width as u64 && name != 0)?;
        return Some(format!(r#"{{"missing":{missing}}}"#));
    }
    if op == "thresholds" {
        let mut expected = Vec::new();
        for &pos in &positions {
            let value = parts.next()?;
            // Text, date and blank checks impose no unit constraint.
            let actual = *units.get(pos as usize)?;
            expected.push(if value == "-" {
                actual
            } else {
                value.parse().ok()?
            });
        }
        if parts.next().is_some() {
            return None;
        }
        let result = tables::filter_schema_checked(units, positions.clone(), expected).ok()?;
        if result.first < positions.len() as u64 {
            return Some(format!(r#"{{"conflict":{}}}"#, result.first));
        }
        return Some(format!(
            r#"{{"sources":{positions:?},"units":{:?}}}"#,
            result.units
        ));
    }
    let keys = parts.next()?.parse::<usize>().ok()?;
    if keys == 0 || keys >= positions.len() || requested[..keys].contains(&0) {
        return None;
    }
    let mut amount = None;
    for &pos in &positions[keys..] {
        let metric = parts.next()?;
        let source = tables::metric_source_checked(metric.into(), pos, width as u64).ok()?;
        if source != pos {
            return None;
        }
        if source != width as u64 && *amount.get_or_insert(source) != source {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    let result = tables::project_units_checked(units, positions.clone()).ok()?;
    Some(format!(r#"{{"sources":{positions:?},"units":{result:?}}}"#))
}

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        if let Some(raw) = line.strip_prefix("graph ") {
            let graph = Graph::parse_json(raw.as_bytes()).expect("graph request");
            println!("{}", plan_checked(graph).expect("plan").to_json());
            continue;
        }
        let mut parts = line.split_whitespace();
        let op = parts.next().unwrap();
        if matches!(op, "thresholds" | "project") {
            println!("{}", schema(&line).as_deref().unwrap_or("null"));
            continue;
        }
        if op == "omit" {
            let mut args = parts.map(|s| s.parse::<u64>().unwrap());
            let first = args.next().unwrap();
            let end = args.next().unwrap();
            match tables::without_span_checked(args.collect(), first, end) {
                Ok(ids) => println!("{ids:?}"),
                Err(_) => println!("null"),
            }
            continue;
        }
        if op == "difference" {
            let mut ids = parts.map(|v| v.parse::<u64>().unwrap());
            let expected = ids.next().unwrap();
            println!("{}", tables::first_difference(ids.collect(), expected));
            continue;
        }
        if op == "window" {
            let mut args = parts.map(|v| v.parse::<u64>().unwrap());
            let page = tables::window_checked(
                args.next().unwrap(),
                args.next().unwrap(),
                args.next().unwrap(),
            );
            println!(
                "{}",
                page.map(|v| v.to_json()).unwrap_or_else(|_| "null".into())
            );
            continue;
        }
        if op == "controls" {
            let kind = parts.next().unwrap().into();
            let operator = parts.next().unwrap().into();
            println!("{}", tables::controls(kind, operator).to_json());
            continue;
        }
        if op == "fields" {
            println!("{}", tables::fields(parts.next().unwrap().into()).to_json());
            continue;
        }
        if matches!(op, "all" | "any" | "bounds" | "round") {
            let result = batch(op, &line[op.len()..]);
            println!("{}", result.as_deref().unwrap_or("null"));
            continue;
        }
        let mut args = parts.map(|v| v.parse::<u64>().unwrap());
        let mut next = || args.next().unwrap();
        let state = Lease {
            attempt: next(),
            active: next() == 1,
            deadline: next(),
            closed: next() == 1,
        };
        match op {
            "edit" => println!("{:?}", revise(state, next() == 1, next(), next())),
            "lease" => {
                let decision = decide_checked(state, next(), next(), next(), next() == 1).unwrap();
                println!("{decision:?}");
            }
            _ => panic!("unknown decision"),
        }
    }
}
