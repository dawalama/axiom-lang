//! Interactive SVG flow & state visualizer for Axiom programs (`axiomc viz`)
//! with layered call-graph layout and OpenTelemetry (OTel) schema and metrics snapshots.

use std::collections::{BTreeMap, BTreeSet};

use axiom_ast::visit::visit_expr;
use axiom_ast::{
    Diagnostic, EnumDecl, ExprKind, FnDecl, Item, Param, Program, Severity, Span, StructDecl,
    TypeExpr, TypeKind,
};
use serde_json::{json, Value};

const TEMPLATE_HTML: &str = include_str!("viz_template.html");

#[derive(Default)]
pub struct OtelFnMetric {
    pub calls: u64,
    pub errors: u64,
    pub p95_ms: Option<f64>,
}

#[derive(Default)]
pub struct OtelMetrics {
    pub window: Option<String>,
    pub functions: BTreeMap<String, OtelFnMetric>,
    pub edges: BTreeMap<String, u64>,
}

impl OtelMetrics {
    pub fn from_json(v: &Value) -> Result<Self, &'static str> {
        if v.get("functions").is_none() && v.get("edges").is_none() {
            return Err("expected a functions or edges object");
        }
        let mut out = Self::default();
        if let Some(window) = v.get("window") {
            out.window = Some(
                window
                    .as_str()
                    .ok_or("expected a window string")?
                    .to_owned(),
            );
        }
        let mut total = 0u64;
        if let Some(fns) = v.get("functions") {
            for (name, val) in fns.as_object().ok_or("expected a functions object")? {
                let calls = val
                    .get("calls")
                    .and_then(Value::as_u64)
                    .ok_or("expected an unsigned call count")?;
                total = total.checked_add(calls).ok_or("total calls exceed U64")?;
                let errors = val
                    .get("errors")
                    .map(|x| {
                        x.as_u64()
                            .filter(|n| *n <= calls)
                            .ok_or("invalid error count")
                    })
                    .transpose()?
                    .unwrap_or(0);
                let p95_ms = val
                    .get("p95_ms")
                    .map(|x| x.as_f64().filter(|n| *n >= 0.0).ok_or("invalid p95_ms"))
                    .transpose()?;
                out.functions.insert(
                    name.clone(),
                    OtelFnMetric {
                        calls,
                        errors,
                        p95_ms,
                    },
                );
            }
        }
        if let Some(edges) = v.get("edges") {
            for (name, val) in edges.as_object().ok_or("expected an edges object")? {
                out.edges
                    .insert(name.clone(), val.as_u64().ok_or("invalid edge count")?);
            }
        }
        Ok(out)
    }

    pub fn total_calls(&self) -> u64 {
        self.functions.values().map(|m| m.calls).sum()
    }
}

// Each file has local byte spans and a distinct range of AST node IDs.
#[derive(Default)]
pub struct Sources(BTreeMap<axiom_ast::NodeId, String>);
impl Sources {
    pub fn insert(&mut self, start: axiom_ast::NodeId, text: String) {
        self.0.insert(start, text);
    }
    fn file_start(&self, id: axiom_ast::NodeId) -> Option<axiom_ast::NodeId> {
        self.0.range(..=id).next_back().map(|(start, _)| *start)
    }
    fn at(&self, id: axiom_ast::NodeId) -> &str {
        self.0
            .range(..=id)
            .next_back()
            .map_or("", |(_, s)| s.as_str())
    }
}

pub struct VizSummary {
    pub compatibility: Option<Value>,
    pub status: &'static str,
    pub profile: String,
    pub diagnostics: Vec<Diagnostic>,
    pub proved: usize,
    pub failed: usize,
    pub unknown: usize,
    pub proofs_enabled: bool,
    pub solver: Option<String>,
}

pub struct VizLane {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub struct VizNode {
    pub id: String,
    pub title: String,
    pub tag: Option<String>,
    pub subtitle: Option<String>,
    pub signature: Option<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub cls: String,
    pub deep: Vec<String>,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub diagnostics: Vec<String>,
    pub source: Option<String>,
    pub calls: Option<u64>,
    pub errors: Option<u64>,
    pub p95_ms: Option<f64>,
}

pub struct VizEdge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub detail: Option<String>,
    pub guard: Option<String>,
    pub weight: usize,
    pub live_count: Option<u64>,
    pub cls: String,
}

pub struct VizView {
    pub lanes: Vec<VizLane>,
    pub nodes: Vec<VizNode>,
    pub edges: Vec<VizEdge>,
}

pub struct VizData {
    pub title: String,
    pub file: String,
    pub summary: VizSummary,
    pub otel_window: Option<String>,
    pub otel_total_calls: Option<u64>,
    pub states: VizView,
    pub flow: VizView,
}

impl VizData {
    pub fn to_json(&self) -> Value {
        let map_view = |v: &VizView| -> Value {
            let lanes: Vec<Value> = v
                .lanes
                .iter()
                .map(|l| json!({ "label": l.label, "x": l.x, "y": l.y, "w": l.w, "h": l.h }))
                .collect();
            let nodes: Vec<Value> = v
                .nodes
                .iter()
                .map(|n| {
                    json!({
                        "id": n.id,
                        "title": n.title,
                        "tag": n.tag,
                        "subtitle": n.subtitle,
                        "signature": n.signature,
                        "x": n.x,
                        "y": n.y,
                        "w": n.w,
                        "cls": n.cls,
                        "deep": n.deep,
                        "requires": n.requires,
                        "ensures": n.ensures,
                        "diagnostics": n.diagnostics,
                        "source": n.source,
                        "calls": n.calls,
                        "errors": n.errors,
                        "p95_ms": n.p95_ms,
                    })
                })
                .collect();
            let edges: Vec<Value> = v
                .edges
                .iter()
                .map(|e| {
                    json!({
                        "from": e.from,
                        "to": e.to,
                        "label": e.label,
                        "detail": e.detail,
                        "guard": e.guard,
                        "weight": e.weight,
                        "live_count": e.live_count,
                        "cls": e.cls,
                    })
                })
                .collect();
            json!({ "lanes": lanes, "nodes": nodes, "edges": edges })
        };
        json!({
            "title": self.title,
            "file": self.file,
            "summary": {
                "status":self.summary.status,
                "compatibility":self.summary.compatibility,
                "profile":self.summary.profile,
                "diagnostics": self.summary.diagnostics,
                "proved": self.summary.proved,
                "failed": self.summary.failed,
                "unknown": self.summary.unknown,
                "proofs_enabled": self.summary.proofs_enabled,
                "solver": self.summary.solver,
            },
            "otel": {
                "enabled": self.otel_window.is_some() || self.otel_total_calls.is_some(),
                "window": self.otel_window,
                "total_calls": self.otel_total_calls,
            },
            "states": map_view(&self.states),
            "flow": map_view(&self.flow),
        })
    }
}

pub fn build_otel_schema(program: &Program, file: &str) -> Value {
    let service = std::path::Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("axiom-service");

    let mut functions = Vec::new();
    let mut capabilities = BTreeSet::new();
    let mut states = Vec::new();

    for item in &program.items {
        match item {
            Item::Fn(f) if !f.is_test => {
                let mut fn_caps = Vec::new();
                for p in &f.params {
                    if let Param::Cap { cap, .. } = p {
                        capabilities.insert(cap.clone());
                        fn_caps.push(cap.clone());
                    }
                }
                functions.push(json!({
                    "name": f.name,
                    "visibility": if f.is_pub { "pub" } else { "private" },
                    "requires_count": f.requires.len(),
                    "ensures_count": f.ensures.len(),
                    "capabilities": fn_caps,
                }));
            }
            Item::Enum(e) => {
                let variants: Vec<&str> = e.variants.iter().map(|v| v.name.as_str()).collect();
                states.push(json!({
                    "enum": e.name,
                    "variants": variants,
                }));
            }
            _ => {}
        }
    }

    json!({
        "schema_version": "axiom-otel/v1",
        "service": service,
        "file": file,
        "metrics": [
            {
                "name": "axiom.fn.calls",
                "type": "counter",
                "unit": "{call}",
                "attributes": ["axiom.fn", "axiom.visibility", "axiom.outcome"]
            },
            {
                "name": "axiom.fn.duration_ms",
                "type": "histogram",
                "unit": "ms",
                "attributes": ["axiom.fn"]
            },
            {
                "name": "axiom.state.transitions",
                "type": "counter",
                "unit": "{transition}",
                "attributes": ["axiom.fn", "axiom.state.from", "axiom.state.to"]
            },
            {
                "name": "axiom.cap.calls",
                "type": "counter",
                "unit": "{call}",
                "attributes": ["axiom.fn", "axiom.cap"]
            }
        ],
        "functions": functions,
        "states": states,
        "capabilities": capabilities.into_iter().collect::<Vec<_>>(),
    })
}

fn slice_span(source: &str, span: Span) -> Option<String> {
    let start = span.start as usize;
    let end = span.end as usize;
    if start < end
        && end <= source.len()
        && source.is_char_boundary(start)
        && source.is_char_boundary(end)
    {
        Some(source[start..end].trim().to_string())
    } else {
        None
    }
}

fn format_type(ty: &TypeExpr) -> String {
    match &ty.kind {
        TypeKind::Name { name } => name.clone(),
        TypeKind::List { elem } => format!("List<{}>", format_type(elem)),
        TypeKind::Map { key, value } => {
            format!("Map<{}, {}>", format_type(key), format_type(value))
        }
        TypeKind::Option { elem } => format!("Option<{}>", format_type(elem)),
        TypeKind::Result { ok, err } => {
            format!("Result<{}, {}>", format_type(ok), format_type(err))
        }
        TypeKind::Own { region, inner } => format!("own({region}) {}", format_type(inner)),
        TypeKind::Borrow { region, inner } => format!("&{region} {}", format_type(inner)),
    }
}

fn type_base_names(ty: &TypeExpr, out: &mut BTreeSet<String>) {
    match &ty.kind {
        TypeKind::Name { name } => {
            out.insert(name.clone());
        }
        TypeKind::List { elem } | TypeKind::Option { elem } => type_base_names(elem, out),
        TypeKind::Map { key, value } => {
            type_base_names(key, out);
            type_base_names(value, out);
        }
        TypeKind::Own { inner, .. } | TypeKind::Borrow { inner, .. } => type_base_names(inner, out),
        TypeKind::Result { ok, err } => {
            type_base_names(ok, out);
            type_base_names(err, out);
        }
    }
}

fn fn_signature(f: &FnDecl) -> String {
    let vis = if f.is_test {
        "@test fn "
    } else if f.is_pub {
        "pub fn "
    } else {
        "fn "
    };
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| match p {
            Param::Value { name, ty, .. } => format!("{name}: {}", format_type(ty)),
            Param::Region { name, .. } => format!("region {name}"),
            Param::Cap { name, cap, .. } => format!("cap {name}: {cap}"),
        })
        .collect();
    format!(
        "{vis}{}({}) -> {}",
        f.name,
        params.join(", "),
        format_type(&f.ret)
    )
}

fn scan_fn_calls(f: &FnDecl) -> BTreeMap<String, usize> {
    let mut calls = BTreeMap::new();
    f.visit_exprs(&mut |expr| {
        if let Some(callee) = expr.callee_name() {
            *calls.entry(callee.to_string()).or_insert(0) += 1;
        }
    });
    calls
}

fn diag_for_fn(f: &FnDecl, diagnostics: &[Diagnostic], sources: &Sources) -> Vec<String> {
    let mut out = Vec::new();
    for d in diagnostics {
        if sources.0.len() > 1
            && d.node_id
                .is_none_or(|id| sources.file_start(id) != sources.file_start(f.id))
        {
            continue;
        }
        let in_span = d
            .span
            .map(|s| s.start >= f.span.start && s.end <= f.span.end && f.span.end > f.span.start)
            .unwrap_or(false);
        let mentions = d.message.contains(&format!("`{}`", f.name));
        if (in_span || mentions) && matches!(d.severity, Severity::Error | Severity::Warning) {
            if d.counterexample_inputs.is_some()
                || d.solver_counterexample
                    .as_ref()
                    .is_some_and(|c| c.get("contract_example").is_some())
            {
                out.push(d.to_string());
                continue;
            }
            let mut msg = format!("[{}] {}", d.id, d.message);
            if let Some(ce) = &d.solver_counterexample {
                msg.push_str(&format!(" | counterexample: {ce}"));
            }
            out.push(msg);
        }
    }
    out
}

/// Place a list of items into a lane, wrapping into multiple sub-columns if `count > max_rows`
/// so large programs stay widescreen instead of becoming a tall skinny column.
fn place_grid(
    count: usize,
    max_rows: usize,
    start_x: f64,
    node_w: f64,
    row_step: f64,
    top_pad: f64,
) -> (Vec<(f64, f64)>, f64, f64) {
    let cols = count.div_ceil(max_rows).max(1);
    let rows = count.div_ceil(cols).max(1);
    let sub_gap = 22.0;
    let pad_x = 16.0;
    let mut coords = Vec::with_capacity(count);
    for idx in 0..count {
        let c = idx / rows;
        let r = idx % rows;
        let x = start_x + pad_x + (c as f64) * (node_w + sub_gap);
        let y = top_pad + 20.0 + (r as f64 + 0.5) * row_step;
        coords.push((x, y));
    }
    let lane_w = pad_x * 2.0 + (cols as f64) * node_w + ((cols - 1) as f64) * sub_gap;
    let lane_h = (top_pad + (rows as f64) * row_step).max(170.0);
    (coords, lane_w, lane_h)
}

fn build_flow_view(
    program: &Program,
    source: &Sources,
    diagnostics: &[Diagnostic],
    proofs_enabled: bool,
    metrics: Option<&OtelMetrics>,
) -> VizView {
    let mut enums: Vec<&EnumDecl> = Vec::new();
    let mut structs: Vec<&StructDecl> = Vec::new();
    let mut non_test_fns: Vec<&FnDecl> = Vec::new();
    let mut test_fns: Vec<&FnDecl> = Vec::new();
    let mut caps: BTreeSet<String> = BTreeSet::new();

    for item in &program.items {
        match item {
            Item::Enum(e) => enums.push(e),
            Item::Struct(s) => structs.push(s),
            Item::Fn(f) => {
                for p in &f.params {
                    if let Param::Cap { cap, .. } = p {
                        caps.insert(cap.clone());
                    }
                }
                if f.is_test {
                    test_fns.push(f);
                } else {
                    non_test_fns.push(f);
                }
            }
            Item::TypeAlias(_) => {}
        }
    }

    // Build call graph for non-test functions to organize them into horizontal layers.
    let fn_names: BTreeSet<String> = non_test_fns.iter().map(|f| f.name.clone()).collect();
    let mut calls_map: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut in_deg: BTreeMap<String, usize> = fn_names.iter().map(|n| (n.clone(), 0)).collect();
    let mut out_deg: BTreeMap<String, usize> = fn_names.iter().map(|n| (n.clone(), 0)).collect();

    for f in &non_test_fns {
        let calls = scan_fn_calls(f);
        let filtered: BTreeMap<String, usize> = calls
            .into_iter()
            .filter(|(c, _)| fn_names.contains(c) && c != &f.name)
            .collect();
        *out_deg.entry(f.name.clone()).or_insert(0) += filtered.len();
        for callee in filtered.keys() {
            *in_deg.entry(callee.clone()).or_insert(0) += 1;
        }
        calls_map.insert(f.name.clone(), filtered);
    }

    // Topological layer assignment (0 = Entrypoints/Orchestrators, 1 = Core Steps, 2+ = Helpers).
    let mut layer_of: BTreeMap<String, usize> = BTreeMap::new();
    let mut standalone_fns: Vec<&FnDecl> = Vec::new();
    let mut active_fns: Vec<&FnDecl> = Vec::new();
    for f in &non_test_fns {
        let ind = in_deg.get(&f.name).copied().unwrap_or(0);
        let outd = out_deg.get(&f.name).copied().unwrap_or(0);
        if ind == 0 && outd == 0 {
            standalone_fns.push(f);
        } else {
            active_fns.push(f);
            if ind == 0 {
                layer_of.insert(f.name.clone(), 0);
            }
        }
    }

    // Relax layers along call edges (bounded to avoid cycles).
    for _ in 0..active_fns.len().max(1) {
        let mut changed = false;
        for f in &active_fns {
            let cur = layer_of.get(&f.name).copied().unwrap_or(0);
            if let Some(callees) = calls_map.get(&f.name) {
                for callee in callees.keys() {
                    let next = (cur + 1).min(3);
                    let entry = layer_of.entry(callee.clone()).or_insert(0);
                    if next > *entry {
                        *entry = next;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut layered: BTreeMap<usize, Vec<&FnDecl>> = BTreeMap::new();
    for f in &active_fns {
        let l = layer_of.get(&f.name).copied().unwrap_or(0);
        layered.entry(l).or_default().push(f);
    }
    // If there are no call edges at all, put standalone functions in layer 0.
    if layered.is_empty() && !standalone_fns.is_empty() {
        layered.insert(0, std::mem::take(&mut standalone_fns));
    }

    let mut nodes = Vec::new();
    let mut lanes = Vec::new();
    let mut edges = Vec::new();

    let node_w = 236.0;
    let lane_gap = 96.0;
    let row_step = 184.0;
    let top_pad = 48.0;
    let max_rows = 6;
    let mut col_x = 40.0;

    // 1. Call-graph layers (left -> right)
    let total_layers = layered.len();
    for (idx, (_layer_id, fns)) in layered.iter().enumerate() {
        let label = match (idx, total_layers) {
            (0, 1) => "Functions",
            (0, _) => "Entry points",
            (1, 2) => "Helpers",
            (1, _) => "Callees",
            (2, _) => "Helpers",
            _ => "Dependencies",
        };
        let (coords, lane_w, lane_h) =
            place_grid(fns.len(), max_rows, col_x, node_w, row_step, top_pad);
        for (f, (x, y)) in fns.iter().zip(coords) {
            nodes.push(make_fn_node(
                f,
                x,
                y,
                node_w,
                false,
                source,
                diagnostics,
                proofs_enabled,
                metrics,
            ));
        }
        lanes.push(VizLane {
            label: label.to_string(),
            x: col_x,
            y: 20.0,
            w: lane_w,
            h: lane_h,
        });
        col_x += lane_w + lane_gap;
    }

    // 2. Standalone / utility functions (if any)
    if !standalone_fns.is_empty() {
        let (coords, lane_w, lane_h) = place_grid(
            standalone_fns.len(),
            max_rows,
            col_x,
            node_w,
            row_step,
            top_pad,
        );
        for (f, (x, y)) in standalone_fns.iter().zip(coords) {
            nodes.push(make_fn_node(
                f,
                x,
                y,
                node_w,
                false,
                source,
                diagnostics,
                proofs_enabled,
                metrics,
            ));
        }
        lanes.push(VizLane {
            label: "Standalone API".to_string(),
            x: col_x,
            y: 20.0,
            w: lane_w,
            h: lane_h,
        });
        col_x += lane_w + lane_gap;
    }

    // 3. Capabilities (effect boundaries)
    if !caps.is_empty() {
        let cap_list: Vec<String> = caps.iter().cloned().collect();
        let (coords, lane_w, lane_h) =
            place_grid(cap_list.len(), max_rows, col_x, 200.0, row_step, top_pad);
        for (cap, (x, y)) in cap_list.iter().zip(coords) {
            nodes.push(VizNode {
                id: format!("cap:{cap}"),
                title: cap.clone(),
                tag: Some("capability".to_string()),
                subtitle: Some("Effect boundary".to_string()),
                signature: Some(format!("cap {cap}")),
                x,
                y,
                w: 200.0,
                cls: "cap".to_string(),
                deep: Vec::new(),
                requires: Vec::new(),
                ensures: Vec::new(),
                diagnostics: Vec::new(),
                source: None,
                calls: None,
                errors: None,
                p95_ms: None,
            });
        }
        lanes.push(VizLane {
            label: "Capabilities".to_string(),
            x: col_x,
            y: 20.0,
            w: lane_w,
            h: lane_h,
        });
        col_x += lane_w + lane_gap;
    }

    // 4. Types & State (placed neatly on the right, toggleable edges)
    let type_count = enums.len() + structs.len();
    if type_count > 0 {
        let (coords, lane_w, lane_h) =
            place_grid(type_count, max_rows, col_x, 204.0, row_step, top_pad);
        let mut idx = 0;
        for e in &enums {
            let (x, y) = coords[idx];
            idx += 1;
            let variants: Vec<&str> = e.variants.iter().map(|v| v.name.as_str()).collect();
            nodes.push(VizNode {
                id: format!("type:{}", e.name),
                title: e.name.clone(),
                tag: Some("enum".to_string()),
                subtitle: Some(format!("{} variants", e.variants.len())),
                signature: Some(format!("enum {} {{ {} }}", e.name, variants.join(", "))),
                x,
                y,
                w: 204.0,
                cls: "type".to_string(),
                deep: variants.iter().take(4).map(|v| format!("· {v}")).collect(),
                requires: Vec::new(),
                ensures: Vec::new(),
                diagnostics: Vec::new(),
                source: slice_span(source.at(e.id), e.span),
                calls: None,
                errors: None,
                p95_ms: None,
            });
        }
        for s in &structs {
            let (x, y) = coords[idx];
            idx += 1;
            let fields: Vec<String> = s
                .fields
                .iter()
                .map(|f| format!("{}: {}", f.name, format_type(&f.ty)))
                .collect();
            let invs: Vec<String> = s
                .invariants
                .iter()
                .filter_map(|inv| slice_span(source.at(s.id), inv.span))
                .collect();
            nodes.push(VizNode {
                id: format!("type:{}", s.name),
                title: s.name.clone(),
                tag: Some("struct".to_string()),
                subtitle: Some(format!(
                    "{} fields{}",
                    s.fields.len(),
                    if invs.is_empty() {
                        String::new()
                    } else {
                        format!(" · {} inv", invs.len())
                    }
                )),
                signature: Some(format!("struct {} {{ {} }}", s.name, fields.join(", "))),
                x,
                y,
                w: 204.0,
                cls: "type".to_string(),
                deep: fields.iter().take(4).cloned().collect(),
                requires: Vec::new(),
                ensures: invs,
                diagnostics: Vec::new(),
                source: slice_span(source.at(s.id), s.span),
                calls: None,
                errors: None,
                p95_ms: None,
            });
        }
        lanes.push(VizLane {
            label: "Types & State".to_string(),
            x: col_x,
            y: 20.0,
            w: lane_w,
            h: lane_h,
        });
        col_x += lane_w + lane_gap;
    }

    // 5. Tests
    if !test_fns.is_empty() {
        let (coords, lane_w, lane_h) =
            place_grid(test_fns.len(), max_rows, col_x, node_w, row_step, top_pad);
        for (f, (x, y)) in test_fns.iter().zip(coords) {
            nodes.push(make_fn_node(
                f,
                x,
                y,
                node_w,
                true,
                source,
                diagnostics,
                proofs_enabled,
                metrics,
            ));
        }
        lanes.push(VizLane {
            label: "Tests".to_string(),
            x: col_x,
            y: 20.0,
            w: lane_w,
            h: lane_h,
        });
    }

    // Build edges
    let all_fn_ids: BTreeSet<String> = program.functions().map(|f| f.name.clone()).collect();
    let known_types: BTreeSet<String> = enums
        .iter()
        .map(|e| e.name.clone())
        .chain(structs.iter().map(|s| s.name.clone()))
        .collect();

    for f in program.functions() {
        let from_id = format!("fn:{}", f.name);
        let calls = scan_fn_calls(f);

        for (callee, count) in &calls {
            if all_fn_ids.contains(callee) && callee != &f.name {
                let to_id = format!("fn:{callee}");
                let edge_key = format!("{from_id}->{to_id}");
                let live_count = metrics.and_then(|m| m.edges.get(&edge_key).copied());
                let cls = if f.is_test {
                    "test".to_string()
                } else if metrics.is_some() && live_count.unwrap_or(0) == 0 {
                    "nodata".to_string()
                } else {
                    String::new()
                };
                edges.push(VizEdge {
                    from: from_id.clone(),
                    to: to_id,
                    label: if f.is_test {
                        "tests".to_string()
                    } else if let Some(lc) = live_count {
                        format!("{lc} calls")
                    } else if *count > 1 {
                        format!("×{count}")
                    } else {
                        String::new()
                    },
                    detail: Some(format!("{} invokes {}", f.name, callee)),
                    guard: None,
                    weight: *count,
                    live_count,
                    cls,
                });
            }
        }

        for p in &f.params {
            if let Param::Cap { name, cap, .. } = p {
                let to_id = format!("cap:{cap}");
                let edge_key = format!("{from_id}->{to_id}");
                let live_count = metrics.and_then(|m| m.edges.get(&edge_key).copied());
                edges.push(VizEdge {
                    from: from_id.clone(),
                    to: to_id,
                    label: format!("cap {name}"),
                    detail: Some(format!("{} requires capability {cap}", f.name)),
                    guard: None,
                    weight: 2,
                    live_count,
                    cls: "cap".to_string(),
                });
            }
        }

        if !f.is_test {
            let mut used = BTreeSet::new();
            for p in &f.params {
                if let Param::Value { ty, .. } = p {
                    type_base_names(ty, &mut used);
                }
            }
            type_base_names(&f.ret, &mut used);
            for t in used {
                if known_types.contains(&t) {
                    edges.push(VizEdge {
                        from: from_id.clone(),
                        to: format!("type:{t}"),
                        label: String::new(),
                        detail: Some(format!("{} uses type {t}", f.name)),
                        guard: None,
                        weight: 1,
                        live_count: None,
                        cls: "type-edge".to_string(),
                    });
                }
            }
        }
    }

    VizView {
        lanes,
        nodes,
        edges,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_fn_node(
    f: &FnDecl,
    x: f64,
    y: f64,
    w: f64,
    is_test_col: bool,
    source: &Sources,
    diagnostics: &[Diagnostic],
    proofs_enabled: bool,
    metrics: Option<&OtelMetrics>,
) -> VizNode {
    let f_diags = diag_for_fn(f, diagnostics, source);
    let source = source.at(f.id);
    let reqs: Vec<String> = f
        .requires
        .iter()
        .filter_map(|e| slice_span(source, e.span))
        .collect();
    let enss: Vec<String> = f
        .ensures
        .iter()
        .filter_map(|e| slice_span(source, e.span))
        .collect();
    let failed = !proofs_enabled && !f_diags.is_empty();
    let otel = metrics.and_then(|m| m.functions.get(&f.name));
    let high_err = otel
        .map(|m| m.calls > 0 && (m.errors as f64 / m.calls as f64) >= 0.02)
        .unwrap_or(false);

    let cls = if is_test_col {
        if failed {
            "test failed"
        } else {
            "test"
        }
    } else if failed {
        "failed"
    } else if high_err {
        "warn"
    } else if proofs_enabled && (!reqs.is_empty() || !enss.is_empty()) {
        "proved"
    } else if f.is_pub {
        "pub"
    } else {
        ""
    };

    let mut deep = Vec::new();
    for r in reqs.iter().take(2) {
        deep.push(format!("req: {r}"));
    }
    for e in enss.iter().take(2) {
        deep.push(format!("ens: {e}"));
    }
    let sub = if is_test_col {
        "@test".to_string()
    } else if let Some(m) = otel {
        let lat = m
            .p95_ms
            .map(|ms| format!(" · p95 {ms:.1}ms"))
            .unwrap_or_default();
        let err = if m.errors > 0 {
            format!(" · {} err", m.errors)
        } else {
            String::new()
        };
        format!("→ {}{err}{lat}", format_type(&f.ret))
    } else {
        format!(
            "→ {} · {} req · {} ens",
            format_type(&f.ret),
            reqs.len(),
            enss.len()
        )
    };

    VizNode {
        id: format!("fn:{}", f.name),
        title: f.name.clone(),
        tag: Some(if is_test_col {
            "test".to_string()
        } else if failed {
            "diagnostic".to_string()
        } else if high_err {
            "otel warn".to_string()
        } else if proofs_enabled && (!reqs.is_empty() || !enss.is_empty()) {
            "z3 proved".to_string()
        } else if f.is_pub {
            "pub fn".to_string()
        } else {
            "fn".to_string()
        }),
        subtitle: Some(sub),
        signature: Some(fn_signature(f)),
        x,
        y,
        w,
        cls: cls.to_string(),
        deep,
        requires: reqs,
        ensures: enss,
        diagnostics: f_diags,
        source: slice_span(source, f.span),
        calls: otel.map(|m| m.calls),
        errors: otel.map(|m| m.errors),
        p95_ms: otel.and_then(|m| m.p95_ms),
    }
}

fn build_states_view(
    program: &Program,
    source: &Sources,
    metrics: Option<&OtelMetrics>,
) -> VizView {
    let enums: Vec<&EnumDecl> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Enum(e) => Some(e),
            _ => None,
        })
        .collect();

    if enums.is_empty() {
        return VizView {
            lanes: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };
    }

    let mut nodes = Vec::new();
    let mut lanes = Vec::new();
    let mut edges = Vec::new();

    let mut variant_to_enum: BTreeMap<String, String> = BTreeMap::new();
    let lane_gap = 130.0;
    let row_step = 104.0;
    let mut col_x = 40.0;

    for e in &enums {
        let (coords, lane_w, lane_h) =
            place_grid(e.variants.len(), 6, col_x, 200.0, row_step, 48.0);
        for (v, (x, y)) in e.variants.iter().zip(coords) {
            variant_to_enum.insert(v.name.clone(), e.name.clone());
            let lower = v.name.to_lowercase();
            let cls = if lower.contains("fail")
                || lower.contains("cancel")
                || lower.contains("reject")
                || lower.contains("error")
                || lower.contains("abort")
            {
                "state terminal"
            } else if lower.contains("done")
                || lower.contains("complete")
                || lower.contains("settle")
                || lower.contains("ok")
                || lower.contains("accept")
            {
                "state goal"
            } else {
                "state"
            };
            nodes.push(VizNode {
                id: format!("state:{}::{}", e.name, v.name),
                title: v.name.clone(),
                tag: Some(e.name.clone()),
                subtitle: v
                    .payload
                    .as_ref()
                    .map(|p| format!("payload: {}", format_type(p))),
                signature: Some(format!("{}::{}", e.name, v.name)),
                x,
                y,
                w: 200.0,
                cls: cls.to_string(),
                deep: Vec::new(),
                requires: Vec::new(),
                ensures: Vec::new(),
                diagnostics: Vec::new(),
                source: slice_span(source.at(e.id), e.span),
                calls: None,
                errors: None,
                p95_ms: None,
            });
        }
        lanes.push(VizLane {
            label: format!("enum {}", e.name),
            x: col_x,
            y: 20.0,
            w: lane_w,
            h: lane_h,
        });
        col_x += lane_w + lane_gap;
    }

    let mut seen_edges: BTreeSet<(String, String, String)> = BTreeSet::new();
    for f in program.functions() {
        if f.is_test || f.ret.name() == Some("Bool") {
            continue;
        }
        for ens in &f.ensures {
            let mut enum_ctors = Vec::new();
            visit_expr(ens, &mut |expr| {
                if let ExprKind::EnumCtor {
                    enum_name, variant, ..
                } = &expr.kind
                {
                    enum_ctors.push((enum_name.clone(), variant.clone()));
                }
            });
            let refs: Vec<(String, String)> = enum_ctors
                .into_iter()
                .filter_map(|(en, var)| {
                    en.or_else(|| variant_to_enum.get(&var).cloned())
                        .map(|e| (e, var))
                })
                .collect();
            if refs.len() >= 2 {
                let guard = slice_span(source.at(f.id), ens.span);
                let first = &refs[0];
                for target in &refs[1..] {
                    if first == target {
                        continue;
                    }
                    let from_id = format!("state:{}::{}", first.0, first.1);
                    let to_id = format!("state:{}::{}", target.0, target.1);
                    let key = (from_id.clone(), to_id.clone(), f.name.clone());
                    if seen_edges.insert(key) {
                        let edge_key = format!("{from_id}->{to_id}");
                        let live_count = metrics.and_then(|m| m.edges.get(&edge_key).copied());
                        let lower_to = target.1.to_lowercase();
                        let cls = if metrics.is_some() && live_count.unwrap_or(0) == 0 {
                            "nodata"
                        } else if lower_to.contains("fail")
                            || lower_to.contains("cancel")
                            || lower_to.contains("reject")
                        {
                            "failed"
                        } else {
                            "ok"
                        };
                        edges.push(VizEdge {
                            from: from_id,
                            to: to_id,
                            label: if let Some(lc) = live_count {
                                format!("{lc} · {}", f.name)
                            } else {
                                f.name.clone()
                            },
                            detail: Some(format!("Contract in {}", f.name)),
                            guard: guard.clone(),
                            weight: 2,
                            live_count,
                            cls: cls.to_string(),
                        });
                    }
                }
            }
        }
    }

    VizView {
        lanes,
        nodes,
        edges,
    }
}

pub fn build_viz_data(
    program: &Program,
    file: &str,
    title: Option<&str>,
    source: &Sources,
    diagnostics: &[Diagnostic],
    summary: VizSummary,
    metrics: Option<&OtelMetrics>,
) -> VizData {
    let states = build_states_view(program, source, metrics);
    let flow = build_flow_view(
        program,
        source,
        diagnostics,
        summary.status == "verified" && summary.proved > 0,
        metrics,
    );
    let title = title.map(|s| s.to_string()).unwrap_or_else(|| {
        std::path::Path::new(file)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(file)
            .to_string()
    });
    VizData {
        title,
        file: file.to_string(),
        summary,
        otel_window: metrics.and_then(|m| m.window.clone()),
        otel_total_calls: metrics.map(|m| m.total_calls()),
        states,
        flow,
    }
}

pub fn render_html(data: &VizData) -> Result<String, serde_json::Error> {
    let json = serde_json::to_string(&data.to_json())?;
    let safe_json = json.replace('<', "\\u003c");
    let safe_title = data
        .title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    Ok(TEMPLATE_HTML
        .replace(
            "__TITLE__",
            &safe_title.replace("__DATA_JSON__", "&#95;_DATA_JSON__"),
        )
        .replace("__DATA_JSON__", &safe_json))
}
