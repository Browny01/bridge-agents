//! Generative UI: `ui.show(spec)` puts metrics, tables, charts, forms, diagrams and text in
//! the conversation, laid out in rows, columns, grids and tabs.
//!
//! Data never passes through the model. A component's `data` (rows from the cell, a CSV or
//! JSON file in the workspace, or a handle) is stored as a dataset blob and the spec keeps
//! only its handle. Bridge asks the runtime for what it shows: a page of table rows
//! (`ui.data` with offset, sort and filter) or a chart's points, thinned to what fits the
//! screen. A form's submission comes back to the agent as a small typed user message.

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

const KINDS: &[&str] = &[
    "metric", "table", "chart", "form", "diagram", "text", "row", "column", "grid", "tabs",
];
const CHARTS: &[&str] = &["line", "area", "bar", "scatter", "pie"];
const FIELDS: &[&str] = &["text", "textarea", "number", "select", "checkbox", "date"];
/// Spec size without data, components per `ui.show`, and nesting depth.
const MAX_SPEC: usize = 32 * 1024;
const MAX_NODES: usize = 40;
const MAX_DEPTH: usize = 5;
pub const MAX_ROWS: usize = 200_000;

/// Rows with named columns. Cells are JSON numbers, strings, booleans or null.
#[derive(Debug, Clone, PartialEq)]
pub struct Dataset {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

impl Dataset {
    /// From rows a cell passed: objects (`[{date, revenue}]`) or arrays with a header row.
    pub fn from_value(v: &Value) -> Result<Dataset> {
        let items = v.as_array().context("data must be an array of rows")?;
        let mut columns: Vec<String> = Vec::new();
        let mut rows = Vec::with_capacity(items.len());
        match items.first() {
            None => {}
            Some(Value::Object(_)) => {
                for item in items {
                    let o = item.as_object().context("every row must be an object")?;
                    for k in o.keys() {
                        if !columns.contains(k) {
                            if columns.len() >= 50 {
                                bail!("data has more than 50 columns");
                            }
                            columns.push(k.clone());
                        }
                    }
                }
                for item in items {
                    rows.push(
                        columns
                            .iter()
                            .map(|c| item.get(c).cloned().unwrap_or(Value::Null))
                            .collect(),
                    );
                }
            }
            Some(Value::Array(header)) => {
                columns = header
                    .iter()
                    .map(|h| {
                        h.as_str()
                            .map(String::from)
                            .unwrap_or_else(|| h.to_string())
                    })
                    .collect();
                for item in &items[1..] {
                    let r = item.as_array().context("every row must be an array")?;
                    rows.push(
                        (0..columns.len())
                            .map(|i| r.get(i).cloned().unwrap_or(Value::Null))
                            .collect(),
                    );
                }
            }
            Some(_) => bail!("data must be rows: objects, or arrays after a header row"),
        }
        let ds = Dataset { columns, rows };
        ds.check()?;
        Ok(ds)
    }

    /// From a file's text: CSV (or TSV), a JSON array, or JSON lines.
    pub fn from_text(name: &str, text: &str) -> Result<Dataset> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".json") {
            let v: Value = serde_json::from_str(text).context("the file isn't valid JSON")?;
            return Dataset::from_value(&v);
        }
        if lower.ends_with(".jsonl") || lower.ends_with(".ndjson") {
            let rows: Vec<Value> = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(serde_json::from_str)
                .collect::<Result<_, _>>()
                .context("a line isn't valid JSON")?;
            return Dataset::from_value(&Value::Array(rows));
        }
        let sep = if lower.ends_with(".tsv") { '\t' } else { ',' };
        let mut records = csv(text, sep).into_iter();
        let columns = records.next().unwrap_or_default();
        let rows = records
            .filter(|r| !(r.len() == 1 && r[0].is_empty()))
            .map(|r| {
                (0..columns.len())
                    .map(|i| cell(r.get(i).map(String::as_str).unwrap_or("")))
                    .collect()
            })
            .collect();
        let ds = Dataset { columns, rows };
        ds.check()?;
        Ok(ds)
    }

    /// From a stored blob: a dataset written by `store`, or JSON or CSV text.
    pub fn from_blob(bytes: &[u8]) -> Result<Dataset> {
        let text = std::str::from_utf8(bytes).context("the handle isn't text data")?;
        if let Ok(v) = serde_json::from_str::<Value>(text) {
            if let (Some(c), Some(r)) = (v["columns"].as_array(), v["rows"].as_array()) {
                return Ok(Dataset {
                    columns: c
                        .iter()
                        .map(|x| x.as_str().unwrap_or("").to_string())
                        .collect(),
                    rows: r
                        .iter()
                        .map(|x| x.as_array().cloned().unwrap_or_default())
                        .collect(),
                });
            }
            return Dataset::from_value(&v);
        }
        Dataset::from_text("data.csv", text)
    }

    fn check(&self) -> Result<()> {
        if self.rows.len() > MAX_ROWS {
            bail!("data has {} rows; the limit is {MAX_ROWS}", self.rows.len());
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({ "columns": self.columns, "rows": self.rows })
    }

    pub fn column(&self, name: &str) -> Result<usize> {
        self.columns
            .iter()
            .position(|c| c == name)
            .with_context(|| {
                format!(
                    "no column `{name}`; the columns are {}",
                    self.columns.join(", ")
                )
            })
    }

    /// "number", "date" or "text" for each column, from its non-empty cells.
    pub fn kinds(&self) -> Vec<&'static str> {
        (0..self.columns.len())
            .map(|i| {
                let cells = self
                    .rows
                    .iter()
                    .map(|r| &r[i])
                    .filter(|v| !v.is_null())
                    .take(200);
                let (mut n, mut num, mut date) = (0, 0, 0);
                for v in cells {
                    n += 1;
                    if v.is_number() {
                        num += 1;
                    } else if v.as_str().is_some_and(|s| date_ms(s).is_some()) {
                        date += 1;
                    }
                }
                if n > 0 && num == n {
                    "number"
                } else if n > 0 && date == n {
                    "date"
                } else {
                    "text"
                }
            })
            .collect()
    }

    /// A page of rows for a table, optionally filtered (any cell contains the text) and sorted.
    pub fn page(
        &self,
        offset: usize,
        limit: usize,
        sort: Option<&str>,
        desc: bool,
        filter: &str,
    ) -> Result<Value> {
        let needle = filter.trim().to_lowercase();
        let mut idx: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                needle.is_empty()
                    || self.rows[i]
                        .iter()
                        .any(|v| text_of(v).to_lowercase().contains(&needle))
            })
            .collect();
        if let Some(col) = sort.filter(|s| !s.is_empty()) {
            let c = self.column(col)?;
            idx.sort_by(|&a, &b| {
                let o = order(&self.rows[a][c], &self.rows[b][c]);
                if desc { o.reverse() } else { o }
            });
        }
        let total = idx.len();
        let rows: Vec<&Vec<Value>> = idx
            .iter()
            .skip(offset)
            .take(limit.clamp(1, 500))
            .map(|&i| &self.rows[i])
            .collect();
        Ok(
            json!({ "columns": self.columns, "kinds": self.kinds(), "rows": rows, "total": total, "offset": offset }),
        )
    }

    /// A chart's points: `[x, y1, y2, ...]` rows, at most about `points` of them.
    /// Line, area and scatter charts over numbers or dates keep the shape of the first series
    /// (largest-triangle-three-buckets); bar and pie charts add up y by x and keep the largest.
    pub fn series(&self, chart: &str, x: &str, ys: &[String], points: usize) -> Result<Value> {
        let xi = self.column(x)?;
        let yi: Vec<usize> = ys.iter().map(|y| self.column(y)).collect::<Result<_>>()?;
        let points = points.clamp(10, 2000);
        let kinds = self.kinds();
        let num = |v: &Value| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        };
        let total = self.rows.len();
        let cols: Vec<&str> = std::iter::once(x)
            .chain(ys.iter().map(String::as_str))
            .collect();
        if matches!(chart, "bar" | "pie") {
            let mut groups: Vec<(String, Value, Vec<f64>)> = Vec::new();
            let mut at: std::collections::HashMap<String, usize> = Default::default();
            for r in &self.rows {
                let key = text_of(&r[xi]);
                let g = *at.entry(key.clone()).or_insert_with(|| {
                    groups.push((key.clone(), r[xi].clone(), vec![0.0; yi.len()]));
                    groups.len() - 1
                });
                for (k, &c) in yi.iter().enumerate() {
                    groups[g].2[k] += num(&r[c]).unwrap_or(0.0);
                }
            }
            let limit = if chart == "pie" { 8 } else { points.min(60) };
            let grouped = groups.len();
            let mut note = Value::Null;
            if groups.len() > limit {
                groups.sort_by(|a, b| {
                    b.2[0]
                        .partial_cmp(&a.2[0])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let rest = groups.split_off(limit - 1);
                let mut other = vec![0.0; yi.len()];
                for g in &rest {
                    for (k, v) in g.2.iter().enumerate() {
                        other[k] += v;
                    }
                }
                groups.push((
                    "Other".into(),
                    json!(format!("Other ({})", rest.len())),
                    other,
                ));
                note = json!(format!(
                    "largest {} of {grouped} groups, the rest as Other",
                    limit - 1
                ));
            } else if kinds[xi] != "text" {
                groups.sort_by(|a, b| order(&a.1, &b.1));
            }
            let rows: Vec<Value> = groups
                .into_iter()
                .map(|(_, xv, sums)| {
                    let mut row = vec![xv];
                    row.extend(sums.into_iter().map(|s| number((s * 1e6).round() / 1e6)));
                    Value::Array(row)
                })
                .collect();
            return Ok(
                json!({ "columns": cols, "xKind": kinds[xi], "rows": rows, "total": total, "note": note }),
            );
        }
        // Line, area, scatter: x as a number (dates as milliseconds, text by position).
        let xv = |i: usize, r: &Vec<Value>| -> f64 {
            match kinds[xi] {
                "number" => num(&r[xi]).unwrap_or(f64::NAN),
                "date" => r[xi].as_str().and_then(date_ms).unwrap_or(f64::NAN),
                _ => i as f64,
            }
        };
        let mut pts: Vec<(f64, usize)> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (xv(i, r), i))
            .filter(|p| p.0.is_finite())
            .collect();
        if kinds[xi] != "text" {
            pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
        let first_y = |i: usize| num(&self.rows[i][yi[0]]).unwrap_or(0.0);
        let keep = if pts.len() > points {
            lttb(&pts, points, first_y)
        } else {
            pts.iter().map(|p| p.1).collect()
        };
        let rows: Vec<Value> = keep
            .iter()
            .map(|&i| {
                let r = &self.rows[i];
                let mut row = vec![r[xi].clone()];
                row.extend(
                    yi.iter()
                        .map(|&c| num(&r[c]).map(number).unwrap_or(Value::Null)),
                );
                Value::Array(row)
            })
            .collect();
        let note = if keep.len() < pts.len() {
            json!(format!(
                "{} of {} points, chosen to keep the shape",
                keep.len(),
                pts.len()
            ))
        } else {
            Value::Null
        };
        Ok(
            json!({ "columns": cols, "xKind": kinds[xi], "rows": rows, "total": total, "note": note }),
        )
    }
}

/// Largest-triangle-three-buckets: picks `n` of the points (sorted by x) that keep the line's
/// shape, always including the first and last. Returns row indexes.
fn lttb(pts: &[(f64, usize)], n: usize, y: impl Fn(usize) -> f64) -> Vec<usize> {
    let len = pts.len();
    let mut out = vec![pts[0].1];
    let every = (len - 2) as f64 / (n - 2) as f64;
    let mut a = 0usize;
    for b in 0..n - 2 {
        let (start, end) = (
            ((b as f64) * every) as usize + 1,
            (((b + 1) as f64) * every) as usize + 1,
        );
        let (ns, ne) = (end, ((((b + 2) as f64) * every) as usize + 1).min(len));
        let (mut ax, mut ay, mut cnt) = (0.0, 0.0, 0.0);
        for p in &pts[ns.min(len - 1)..ne.max(ns.min(len - 1) + 1)] {
            ax += p.0;
            ay += y(p.1);
            cnt += 1.0;
        }
        let (cx, cy) = (ax / cnt, ay / cnt);
        let (px, py) = (pts[a].0, y(pts[a].1));
        let mut best = (start, -1.0);
        for (j, p) in pts.iter().enumerate().take(end.min(len - 1)).skip(start) {
            let area = ((px - cx) * (y(p.1) - py) - (px - p.0) * (cy - py)).abs();
            if area > best.1 {
                best = (j, area);
            }
        }
        out.push(pts[best.0].1);
        a = best.0;
    }
    out.push(pts[len - 1].1);
    out
}

/// A number as JSON, whole numbers without ".0".
fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn order(a: &Value, b: &Value) -> std::cmp::Ordering {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => text_of(a).cmp(&text_of(b)),
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Milliseconds since 1970 for an ISO date or date-time ("2026-03-01", "2026-03-01T09:30").
fn date_ms(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.len() < 10 || s.as_bytes().get(4) != Some(&b'-') || s.as_bytes().get(7) != Some(&b'-') {
        return None;
    }
    if let Ok(d) = s.parse::<jiff::civil::Date>() {
        return d
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .ok()
            .map(|z| z.timestamp().as_millisecond() as f64);
    }
    if let Ok(t) = s.parse::<jiff::Timestamp>() {
        return Some(t.as_millisecond() as f64);
    }
    s.parse::<jiff::civil::DateTime>()
        .ok()
        .and_then(|d| d.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
        .map(|z| z.timestamp().as_millisecond() as f64)
}

/// A CSV cell as a JSON value: numbers become numbers, empty becomes null.
fn cell(s: &str) -> Value {
    let t = s.trim();
    if t.is_empty() {
        return Value::Null;
    }
    let plain = t.trim_start_matches('-');
    let numeric = !plain.is_empty()
        && plain.chars().all(|c| {
            c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E' || c == '+' || c == '-'
        })
        && plain
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
        && !(plain.len() > 1 && plain.starts_with('0') && !plain.starts_with("0.")); // keep zip codes and ids as text
    if numeric
        && let Ok(n) = t.parse::<f64>()
        && n.is_finite()
    {
        return number(n);
    }
    json!(s)
}

/// RFC 4180 records: quoted fields, doubled quotes, newlines inside quotes.
fn csv(text: &str, sep: char) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    let (mut row, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            c if c == sep => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                out.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        out.push(row);
    }
    out
}

/// Checks a spec and stores each component's data, replacing it with its handle.
/// `load` turns a `data` value (rows, a path or a handle) into a dataset and a short name for
/// the receipt; `store` saves a dataset and returns its handle. Returns the spec as Bridge will
/// get it and one receipt line per dataset.
pub fn prepare(
    spec: &Value,
    load: &dyn Fn(&Value) -> Result<(Dataset, String)>,
    store: &dyn Fn(&Dataset) -> Result<String>,
) -> Result<(Value, Vec<String>)> {
    let root = match spec {
        Value::Array(items) => json!({ "kind": "column", "children": items }),
        other => other.clone(),
    };
    let mut receipts = Vec::new();
    let mut nodes = 0;
    let out = node(&root, 0, &mut nodes, &mut receipts, load, store)?;
    if out.to_string().len() > MAX_SPEC {
        bail!(
            "the spec is over 32 KB without its data; pass rows as `data` instead of writing them into the spec"
        );
    }
    Ok((out, receipts))
}

fn node(
    v: &Value,
    depth: usize,
    nodes: &mut usize,
    receipts: &mut Vec<String>,
    load: &dyn Fn(&Value) -> Result<(Dataset, String)>,
    store: &dyn Fn(&Dataset) -> Result<String>,
) -> Result<Value> {
    *nodes += 1;
    if *nodes > MAX_NODES {
        bail!("more than {MAX_NODES} components in one ui.show");
    }
    if depth > MAX_DEPTH {
        bail!("layouts nest more than {MAX_DEPTH} deep");
    }
    let o = v
        .as_object()
        .context("each component is an object like {kind: 'chart', ...}")?;
    let kind = o.get("kind").and_then(|k| k.as_str()).unwrap_or("");
    if kind.is_empty() {
        bail!(
            "each component needs `kind` ({}), for example ui.show([{{kind: 'metric', label: 'Total', value: 12}}, {{kind: 'chart', type: 'line', data: 'sales.csv', x: 'date', y: 'revenue'}}]); see help(\"ui\")",
            KINDS.join(", ")
        );
    }
    if !KINDS.contains(&kind) {
        bail!("unknown kind `{kind}`; use one of {}", KINDS.join(", "));
    }
    let mut out: Map<String, Value> = o.clone();
    let text = |k: &str| {
        o.get(k)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if let Some(data) = o.get("data") {
        if !matches!(kind, "table" | "chart") {
            bail!("only tables and charts take `data`");
        }
        let (ds, source) = load(data)?;
        let handle = store(&ds)?;
        if kind == "chart" {
            let x = text("x").context("a chart needs `x`, the column along the bottom")?;
            ds.column(x)?;
            let ys = y_columns(o.get("y"))?;
            for y in &ys {
                ds.column(y)?;
            }
            let chart = text("type").unwrap_or("line");
            if !CHARTS.contains(&chart) {
                bail!("chart type `{chart}`; use one of {}", CHARTS.join(", "));
            }
            out.insert("type".into(), json!(chart));
            out.insert("y".into(), json!(ys));
        }
        if let Some(cols) = o.get("columns").and_then(|c| c.as_array()) {
            for c in cols {
                let name = c
                    .as_str()
                    .or_else(|| c["key"].as_str())
                    .context("table columns are names or {key, label}")?;
                ds.column(name)?;
            }
        }
        receipts.push(format!(
            "{kind} of {} rows from {source} → {handle} ({})",
            group(ds.rows.len()),
            ds.columns.join(", ")
        ));
        out.insert("data".into(), json!(handle));
        out.insert("rows".into(), json!(ds.rows.len()));
    } else if matches!(kind, "table" | "chart") {
        bail!("a {kind} needs `data`: rows, a CSV or JSON file in the workspace, or a handle");
    }
    match kind {
        "metric" => {
            text("label").context("a metric needs `label`")?;
            match o.get("value") {
                Some(Value::Number(_)) | Some(Value::String(_)) => {}
                _ => bail!("a metric needs `value`, a number or short text"),
            }
        }
        "diagram" => {
            let code = text("mermaid").context(
                "a diagram needs `mermaid`, Mermaid source such as \"flowchart LR; A-->B\"",
            )?;
            if code.len() > 20_000 {
                bail!("the diagram is over 20 KB");
            }
        }
        "text" => {
            text("text").context("text needs `text` (Markdown)")?;
        }
        "form" => {
            // Every form gets an id, so one ui.show can hold several.
            if text("id").is_none() {
                out.insert("id".into(), json!(format!("form{}", *nodes)));
            }
            let fields = o
                .get("fields")
                .and_then(|f| f.as_array())
                .filter(|f| !f.is_empty())
                .context("a form needs `fields`: [{name, label?, type?}]")?;
            let mut names = Vec::new();
            for f in fields {
                let name = f["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .context("every form field needs `name`")?;
                if names.contains(&name) {
                    bail!("two form fields are named `{name}`");
                }
                names.push(name);
                let t = f["type"].as_str().unwrap_or("text");
                if !FIELDS.contains(&t) {
                    bail!("field type `{t}`; use one of {}", FIELDS.join(", "));
                }
                if t == "select" && f["options"].as_array().is_none_or(|a| a.is_empty()) {
                    bail!("select field `{name}` needs `options`");
                }
            }
        }
        "row" | "column" | "grid" | "tabs" => {
            let children = o
                .get("children")
                .and_then(|c| c.as_array())
                .filter(|c| !c.is_empty())
                .with_context(|| format!("a {kind} needs `children`"))?;
            if kind == "tabs" && children.iter().any(|c| c["label"].as_str().is_none()) {
                bail!("each tab needs a `label`");
            }
            let mut kids = Vec::new();
            for c in children {
                kids.push(node(c, depth + 1, nodes, receipts, load, store)?);
            }
            out.insert("children".into(), Value::Array(kids));
        }
        _ => {}
    }
    Ok(Value::Object(out))
}

fn y_columns(v: Option<&Value>) -> Result<Vec<String>> {
    let ys: Vec<String> = match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => vec![],
    };
    if ys.is_empty() || ys.len() > 8 {
        bail!("a chart needs `y`: a column name or up to 8 of them");
    }
    Ok(ys)
}

fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Finds the components in a shown spec with the given form id (`id` on the form, or the
/// ui block's id for its only form).
pub fn find_form<'a>(spec: &'a Value, id: Option<&str>) -> Vec<&'a Value> {
    let mut out = Vec::new();
    fn walk<'a>(v: &'a Value, id: Option<&str>, out: &mut Vec<&'a Value>) {
        if v["kind"] == "form" && id.is_none_or(|i| v["id"].as_str() == Some(i)) {
            out.push(v);
        }
        for c in v["children"].as_array().into_iter().flatten() {
            walk(c, id, out);
        }
    }
    walk(spec, id, &mut out);
    out
}

/// Checks submitted values against a form's fields and returns them typed: numbers as
/// numbers, checkboxes as booleans, select values only from the options.
pub fn form_values(form: &Value, values: &Value) -> Result<Value> {
    let given = values.as_object().context("values must be an object")?;
    let mut out = Map::new();
    for f in form["fields"].as_array().into_iter().flatten() {
        let name = f["name"].as_str().unwrap_or("");
        let label = f["label"].as_str().unwrap_or(name);
        let t = f["type"].as_str().unwrap_or("text");
        let v = given.get(name).cloned().unwrap_or(Value::Null);
        let empty = v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty());
        if empty {
            if f["required"] == true && t != "checkbox" {
                bail!("{label} is required");
            }
            out.insert(
                name.into(),
                if t == "checkbox" {
                    json!(false)
                } else {
                    Value::Null
                },
            );
            continue;
        }
        let typed = match t {
            "number" => {
                let n = v
                    .as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                    .with_context(|| format!("{label} must be a number"))?;
                if f["min"].as_f64().is_some_and(|m| n < m)
                    || f["max"].as_f64().is_some_and(|m| n > m)
                {
                    bail!("{label} is out of range");
                }
                number(n)
            }
            "checkbox" => json!(v.as_bool().unwrap_or(v.as_str() == Some("true"))),
            "select" => {
                let s = text_of(&v);
                let ok = f["options"].as_array().into_iter().flatten().any(|o| {
                    o.as_str()
                        .map(String::from)
                        .or_else(|| o["value"].as_str().map(String::from))
                        .as_deref()
                        == Some(s.as_str())
                });
                if !ok {
                    bail!("{label} must be one of the options");
                }
                json!(s)
            }
            "date" => {
                let s = text_of(&v);
                if s.parse::<jiff::civil::Date>().is_err() {
                    bail!("{label} must be a date (YYYY-MM-DD)");
                }
                json!(s)
            }
            _ => {
                let s = text_of(&v);
                if s.len() > 10_000 {
                    bail!("{label} is too long");
                }
                json!(s)
            }
        };
        out.insert(name.into(), typed);
    }
    Ok(Value::Object(out))
}

/// One line for the user's transcript: `Trip: city Paris · nights 3`.
pub fn form_summary(form: &Value, values: &Value) -> String {
    let title = form["title"].as_str().unwrap_or("Form");
    let parts: Vec<String> = form["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let label = f["label"].as_str().unwrap_or(name);
            let v = &values[name];
            let shown = match v {
                Value::Null => return None,
                Value::Bool(true) => "yes".into(),
                Value::Bool(false) => "no".into(),
                other => text_of(other),
            };
            Some(format!(
                "{label}: {}",
                shown.chars().take(200).collect::<String>()
            ))
        })
        .collect();
    format!("{title} — {}", parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_and_types() {
        let ds = Dataset::from_text("a.csv", "date,revenue,zip,name\n2026-01-01,10.5,02139,\"Smith, J\"\n2026-01-02,-3,02140,\"say \"\"hi\"\"\"\n").unwrap();
        assert_eq!(ds.columns, ["date", "revenue", "zip", "name"]);
        assert_eq!(ds.rows[0][1], json!(10.5));
        assert_eq!(ds.rows[1][1], json!(-3));
        assert_eq!(ds.rows[0][2], json!("02139"));
        assert_eq!(ds.rows[0][3], json!("Smith, J"));
        assert_eq!(ds.rows[1][3], json!("say \"hi\""));
        assert_eq!(ds.kinds(), ["date", "number", "text", "text"]);
        let objs = Dataset::from_value(&json!([{"a": 1}, {"a": 2, "b": "x"}])).unwrap();
        assert_eq!(objs.columns, ["a", "b"]);
        assert_eq!(objs.rows[0], [json!(1), Value::Null]);
    }

    #[test]
    fn pages_sort_and_filter() {
        let ds = Dataset::from_value(&json!([["n", "v"], ["a", 3], ["b", 1], ["c", 2]])).unwrap();
        let p = ds.page(0, 2, Some("v"), false, "").unwrap();
        assert_eq!(p["rows"], json!([["b", 1], ["c", 2]]));
        assert_eq!(p["total"], 3);
        let f = ds.page(0, 10, None, false, "C").unwrap();
        assert_eq!(f["rows"], json!([["c", 2]]));
    }

    #[test]
    fn series_thin_lines_and_group_bars() {
        let rows: Vec<Value> = (0..10_000)
            .map(|i| json!({"x": i, "y": if i == 5_000 { 1000.0 } else { (i % 7) as f64 }}))
            .collect();
        let ds = Dataset::from_value(&Value::Array(rows)).unwrap();
        let s = ds.series("line", "x", &["y".into()], 300).unwrap();
        let pts = s["rows"].as_array().unwrap();
        assert_eq!(pts.len(), 300);
        assert_eq!(pts[0][0], 0);
        assert_eq!(pts[299][0], 9999);
        assert!(
            pts.iter().any(|p| p[1] == 1000),
            "the spike survives thinning"
        );
        let cats: Vec<Value> = (0..100)
            .map(|i| json!({"c": format!("k{}", i % 20), "v": i}))
            .collect();
        let ds = Dataset::from_value(&Value::Array(cats)).unwrap();
        let pie = ds.series("pie", "c", &["v".into()], 300).unwrap();
        assert_eq!(pie["rows"].as_array().unwrap().len(), 8);
        assert_eq!(pie["rows"][7][0], "Other (13)");
        let total: f64 = pie["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r[1].as_f64().unwrap())
            .sum();
        assert_eq!(total, (0..100).sum::<i32>() as f64);
    }

    #[test]
    fn specs_are_checked_and_data_replaced() {
        let load = |v: &Value| Ok((Dataset::from_value(v)?, "rows".to_string()));
        let store = |_: &Dataset| Ok("h:abc".to_string());
        let (spec, receipts) = prepare(
            &json!([{"kind": "metric", "label": "Users", "value": 12}, {"kind": "chart", "type": "bar", "data": [{"m": "Jan", "n": 3}], "x": "m", "y": "n"}]),
            &load,
            &store,
        )
        .unwrap();
        assert_eq!(spec["kind"], "column");
        assert_eq!(spec["children"][1]["data"], "h:abc");
        assert_eq!(spec["children"][1]["y"], json!(["n"]));
        assert_eq!(receipts, ["chart of 1 rows from rows → h:abc (m, n)"]);
        let bad = prepare(
            &json!({"kind": "chart", "data": [{"m": 1}], "x": "m", "y": "q"}),
            &load,
            &store,
        )
        .unwrap_err();
        assert!(format!("{bad}").contains("no column `q`; the columns are m"));
        assert!(prepare(&json!({"kind": "pie"}), &load, &store).is_err());
    }

    #[test]
    fn form_values_are_typed_and_checked() {
        let form = json!({"kind": "form", "title": "Trip", "fields": [
            {"name": "city", "required": true},
            {"name": "nights", "type": "number", "min": 1},
            {"name": "class", "type": "select", "options": ["economy", {"value": "business", "label": "Business"}]},
            {"name": "insured", "type": "checkbox"}
        ]});
        let v = form_values(
            &form,
            &json!({"city": "Paris", "nights": "3", "class": "business"}),
        )
        .unwrap();
        assert_eq!(
            v,
            json!({"city": "Paris", "nights": 3, "class": "business", "insured": false})
        );
        assert_eq!(
            form_summary(&form, &v),
            "Trip — city: Paris · nights: 3 · class: business · insured: no"
        );
        assert!(form_values(&form, &json!({"nights": 2})).is_err());
        assert!(form_values(&form, &json!({"city": "x", "class": "first"})).is_err());
        assert!(form_values(&form, &json!({"city": "x", "nights": 0})).is_err());
    }
}
