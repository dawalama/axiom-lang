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
        if op == "bounds" {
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
    // Check the actual positions against the original named requirements
    // after expanding the metric sources, before projecting any units.
    let mut columns = names
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if columns.len() < width {
        return None;
    }
    let requested = columns.split_off(width);
    if columns.contains(&0) {
        return None;
    }
    let check = |sources: &[u64]| {
        tables::aligned_checked(columns, requested, sources.to_vec())
            .ok()?
            .then_some(())
    };
    if op == "thresholds" {
        let mut positions = Vec::new();
        let mut expected = Vec::new();
        while let Some(index) = parts.next() {
            positions.push(index.parse().ok()?);
            expected.push(parts.next()?.parse().ok()?);
        }
        check(&positions)?;
        return Some(
            tables::filter_schema_checked(units, positions, expected)
                .ok()?
                .to_json(),
        );
    }
    let amount = parts.next()?.parse().ok()?;
    let keys = parts.next()?.parse::<usize>().ok()?;
    let mut sources = parts
        .by_ref()
        .take(keys)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if sources.len() != keys || sources.iter().any(|&k| k >= width as u64) {
        return None;
    }
    for metric in parts {
        sources.push(tables::metric_source_checked(metric.into(), amount, width as u64).ok()?);
    }
    if sources.len() == keys {
        return None;
    }
    check(&sources)?;
    let result = tables::project_units_checked(units, sources).ok()?;
    Some(format!("{result:?}"))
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
        if op == "difference" {
            let mut ids = parts.map(|v| v.parse::<u64>().unwrap());
            let expected = ids.next().unwrap();
            println!("{}", tables::first_difference(ids.collect(), expected));
            continue;
        }
        if op == "bind" {
            let width = parts.next().unwrap().parse::<usize>().unwrap();
            let mut ids = parts.map(|v| v.parse::<u64>().unwrap());
            let columns: Vec<_> = ids.by_ref().take(width).collect();
            let positions: Vec<_> = ids
                .map(|name| tables::column(columns.clone(), name))
                .collect();
            match tables::missing_checked(positions.clone(), width as u64) {
                Ok(first) => println!("[{first},{positions:?}]"),
                Err(_) => println!("null"),
            }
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
        if matches!(op, "all" | "any" | "bounds") {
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
