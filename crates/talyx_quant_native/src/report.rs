//! Render Quant's own original Plotly-shaped report data using egui.
//! Does not implement the Chart plugin, OHLC, indicators or orderflow.
//! Unsupported semantics are explicitly refused rather than redrawn inaccurately.
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::Value;
use std::collections::BTreeMap;
fn label(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").into()
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisKind {
    Numeric,
    Time,
    Category,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TraceKind {
    Line,
    Markers,
    LineMarkers,
    Bar,
}
#[derive(Debug, Clone)]
struct Point {
    x: f64,
    y: Option<f64>,
    label: String,
}
#[derive(Debug, Clone)]
struct Trace {
    name: String,
    kind: TraceKind,
    role: String,
    side: String,
    points: Vec<Point>,
}
#[derive(Debug)]
struct XYPlot {
    key: String,
    kind: AxisKind,
    traces: Vec<Trace>,
    ticks: BTreeMap<String, f64>,
    ymin: f64,
    ymax: f64,
    xmin: f64,
    xmax: f64,
    suffix: String,
    tick_format: String,
    overlay_bars: bool,
    y_ticks: Vec<(f64, String)>,
}
fn timestamp(s: &str) -> Option<f64> {
    if let Ok(v) = DateTime::parse_from_rfc3339(s) {
        return Some(v.timestamp_millis() as f64);
    }
    if let Ok(v) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(v.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis() as f64);
    }
    for fmt in ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(v) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(v.and_utc().timestamp_millis() as f64);
        }
    }
    None
}
fn axis_label(kind: AxisKind, x: f64, categories: &BTreeMap<String, f64>) -> String {
    match kind {
        AxisKind::Numeric => format!("{x:.2}"),
        AxisKind::Time => DateTime::from_timestamp_millis(x as i64)
            .map(|t| t.format("%Y-%m-%d").to_string())
            .unwrap_or_default(),
        AxisKind::Category => categories
            .iter()
            .find_map(|(k, v)| ((*v - x).abs() < 0.1).then(|| k.clone()))
            .unwrap_or_default(),
    }
}
impl XYPlot {
    fn parse(v: &Value) -> Result<Self, String> {
        if let Some(message) = v.get("unavailable").and_then(Value::as_str) {
            return Err(message.into());
        }
        let layout = v.get("layout").ok_or("No original figure layout")?;
        let key = label(&layout["meta"], "key");
        let data = v["data"].as_array().ok_or("No original traces")?;
        let kind = if layout["xaxis"]["type"] == "category" {
            AxisKind::Category
        } else if layout["xaxis"]["type"] == "date" {
            AxisKind::Time
        } else if data
            .iter()
            .flat_map(|t| t["x"].as_array().into_iter().flatten())
            .all(|x| x.is_number())
        {
            AxisKind::Numeric
        } else if data
            .iter()
            .flat_map(|t| t["x"].as_array().into_iter().flatten())
            .all(|x| x.as_str().and_then(timestamp).is_some())
        {
            AxisKind::Time
        } else if data
            .iter()
            .flat_map(|t| t["x"].as_array().into_iter().flatten())
            .all(|x| x.is_string())
        {
            AxisKind::Category
        } else {
            return Err("Unsupported mixed original x-axis".into());
        };
        if layout["xaxis"]["type"] == "log"
            || layout["yaxis"]["type"] == "log"
            || layout["barmode"] == "stack"
            || layout["barmode"] == "relative"
            || layout.as_object().is_some_and(|m| {
                m.keys().any(|k| {
                    (k.starts_with("xaxis") && k != "xaxis")
                        || (k.starts_with("yaxis") && k != "yaxis")
                })
            })
        {
            return Err(
                "Original multi-axis/log/stacked chart requires the original report renderer"
                    .into(),
            );
        }
        let mut categories = BTreeMap::new();
        let mut traces = Vec::new();
        let (mut xmin, mut xmax, mut ymin, mut ymax) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for t in data {
            if t.get("stackgroup").is_some()
                || t.get("fill")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s != "none")
                || t.get("yaxis")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s != "y")
                || t.get("xaxis")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s != "x")
                || t.get("connectgaps").and_then(Value::as_bool) == Some(true)
            {
                return Err(
                    "Original shaded/multi-axis/gap-bridged trace requires original renderer"
                        .into(),
                );
            }
            let trace_kind = match t["type"].as_str() {
                Some("scatter" | "scattergl") => match t["mode"].as_str().unwrap_or("lines") {
                    "lines" => TraceKind::Line,
                    "markers" => TraceKind::Markers,
                    "lines+markers" => TraceKind::LineMarkers,
                    _ => return Err("Unsupported original scatter mode".into()),
                },
                Some("bar") if t["orientation"].as_str() != Some("h") => TraceKind::Bar,
                _ => {
                    return Err(format!(
                        "Original trace type {} not migrated",
                        label(t, "type")
                    ));
                }
            };
            let xs = t["x"].as_array().ok_or("Missing original x array")?;
            let ys = t["y"].as_array().ok_or("Missing original y array")?;
            if xs.len() != ys.len() {
                return Err("Original paired coordinate length mismatch".into());
            }
            if xs.len() > 100_000 {
                return Err(
                    "Large original figure; open original report. No hidden truncation.".into(),
                );
            }
            let mut points = Vec::with_capacity(xs.len());
            for (x, y) in xs.iter().zip(ys) {
                let xvalue = match kind {
                    AxisKind::Numeric => x.as_f64().ok_or("Invalid numeric original x")?,
                    AxisKind::Time => x
                        .as_str()
                        .and_then(timestamp)
                        .ok_or("Invalid original date")?,
                    AxisKind::Category => {
                        let k = x.as_str().ok_or("Invalid original category")?;
                        let n = categories.len() as f64;
                        *categories.entry(k.into()).or_insert(n)
                    }
                };
                let yvalue = if y.is_null() {
                    None
                } else {
                    Some(
                        y.as_f64()
                            .filter(|n| n.is_finite())
                            .ok_or("Non-numeric original y")?,
                    )
                };
                if let Some(y) = yvalue {
                    xmin = xmin.min(xvalue);
                    xmax = xmax.max(xvalue);
                    ymin = ymin.min(y);
                    ymax = ymax.max(y);
                }
                points.push(Point {
                    x: xvalue,
                    y: yvalue,
                    label: if let Some(s) = x.as_str() {
                        s.into()
                    } else {
                        x.to_string()
                    },
                });
            }
            if trace_kind == TraceKind::Bar {
                ymin = ymin.min(0.);
                ymax = ymax.max(0.);
            }
            traces.push(Trace {
                name: label(t, "name"),
                kind: trace_kind,
                role: label(&t["meta"], "role"),
                side: label(&t["meta"], "side"),
                points,
            });
        }
        if !xmin.is_finite() || !ymin.is_finite() {
            return Err("Original figure contains no finite points".into());
        }
        if xmax == xmin {
            xmin -= 0.5;
            xmax += 0.5;
        } else if traces.iter().any(|t| t.kind == TraceKind::Bar) && kind == AxisKind::Category {
            xmin -= 0.5;
            xmax += 0.5;
        }
        if ymax == ymin {
            let p = (ymin.abs() * 0.02).max(0.01);
            ymin -= p;
            ymax += p;
        }
        let y_ticks = layout["yaxis"]["tickvals"]
            .as_array()
            .zip(layout["yaxis"]["ticktext"].as_array())
            .map(|(a, b)| {
                a.iter()
                    .zip(b)
                    .filter_map(|(x, t)| Some((x.as_f64()?, t.as_str()?.into())))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            key,
            kind,
            traces,
            ticks: categories,
            ymin,
            ymax,
            xmin,
            xmax,
            suffix: label(&layout["yaxis"], "ticksuffix"),
            tick_format: label(&layout["yaxis"], "tickformat"),
            overlay_bars: layout["barmode"] == "overlay",
            y_ticks,
        })
    }
    fn format_y(&self, y: f64) -> String {
        if self.tick_format == ".1%" {
            format!("{:.1}%", y * 100.)
        } else if self.tick_format == ".2f" {
            format!("{y:.2}{}", self.suffix)
        } else {
            format!("{y:.3}{}", self.suffix)
        }
    }
    fn draw(&self, ui: &mut Ui) {
        ui.strong(if self.key.is_empty() {
            "Original Quant figure"
        } else {
            &self.key
        });
        ui.horizontal_wrapped(|ui| {
            for (i, t) in self.traces.iter().enumerate() {
                ui.colored_label(
                    color(&t.role, i),
                    if t.name.is_empty() { &t.role } else { &t.name },
                );
            }
        });
        let (response, p) = ui.allocate_painter(
            Vec2::new(ui.available_width().max(160.), 220.),
            Sense::hover(),
        );
        let r = Rect::from_min_max(
            response.rect.min + Vec2::new(9., 10.),
            response.rect.max - Vec2::new(74., 29.),
        );
        let to = |x: f64, y: f64| {
            Pos2::new(
                r.left() + r.width() * ((x - self.xmin) / (self.xmax - self.xmin)) as f32,
                r.bottom() - r.height() * ((y - self.ymin) / (self.ymax - self.ymin)) as f32,
            )
        };
        let foreground = ui.visuals().text_color();
        let grid = ui.visuals().widgets.noninteractive.bg_stroke.color;
        p.rect_stroke(r, 1., Stroke::new(1., grid), StrokeKind::Inside);
        let yt = if self.y_ticks.is_empty() {
            (0..=4)
                .map(|i| {
                    let y = self.ymin + (self.ymax - self.ymin) * i as f64 / 4.;
                    (y, self.format_y(y))
                })
                .collect()
        } else {
            self.y_ticks.clone()
        };
        for (v, s) in yt {
            if v >= self.ymin && v <= self.ymax {
                let y = to(self.xmin, v).y;
                p.line_segment(
                    [Pos2::new(r.left(), y), Pos2::new(r.right(), y)],
                    Stroke::new(0.5, grid),
                );
                p.text(
                    Pos2::new(r.right() + 4., y),
                    egui::Align2::LEFT_CENTER,
                    s,
                    FontId::proportional(11.),
                    foreground,
                );
            }
        }
        if self.kind == AxisKind::Category {
            let mut ticks: Vec<_> = self.ticks.iter().collect();
            ticks.sort_by(|a, b| a.1.total_cmp(b.1));
            let step = (ticks.len() / 8).max(1);
            for (k, v) in ticks.into_iter().step_by(step) {
                let x = to(*v, self.ymin).x;
                p.text(
                    Pos2::new(x, r.bottom() + 7.),
                    egui::Align2::CENTER_TOP,
                    k,
                    FontId::proportional(10.),
                    foreground,
                );
            }
        } else {
            for i in 0..=3 {
                let v = self.xmin + (self.xmax - self.xmin) * i as f64 / 3.;
                p.text(
                    Pos2::new(to(v, self.ymin).x, r.bottom() + 7.),
                    egui::Align2::CENTER_TOP,
                    axis_label(self.kind, v, &self.ticks),
                    FontId::proportional(10.),
                    foreground,
                );
            }
        }
        let bars = if self.overlay_bars {
            1.
        } else {
            self.traces
                .iter()
                .filter(|t| t.kind == TraceKind::Bar)
                .count()
                .max(1) as f32
        };
        let bar_width = (r.width()
            / self
                .traces
                .iter()
                .map(|t| t.points.len())
                .max()
                .unwrap_or(1)
                .max(1) as f32
            * 0.7
            / bars)
            .clamp(1., 32.);
        let mut bar_idx = 0;
        let mut nearest: Option<(f32, String)> = None;
        let pointer = response.hover_pos().filter(|v| r.contains(*v));
        for (idx, t) in self.traces.iter().enumerate() {
            let col = color(&t.role, idx);
            let mut last = None;
            for point in &t.points {
                let Some(y) = point.y else {
                    last = None;
                    continue;
                };
                let xy = to(point.x, y);
                match t.kind {
                    TraceKind::Line | TraceKind::LineMarkers => {
                        if let Some(prev) = last {
                            p.line_segment([prev, xy], Stroke::new(1.6, col));
                        }
                        if t.kind == TraceKind::LineMarkers {
                            p.circle_filled(xy, 2.3, col);
                        }
                        last = Some(xy);
                    }
                    TraceKind::Markers => {
                        p.circle_filled(xy, 2.8, col);
                    }
                    TraceKind::Bar => {
                        let x = if self.overlay_bars {
                            xy.x
                        } else {
                            xy.x + (bar_idx as f32 - (bars - 1.) / 2.) * bar_width
                        };
                        let base = to(point.x, 0.).y;
                        let col = if t.role == "updown" {
                            let down = t.side == "down" || (t.side != "up" && y < 0.);
                            if down {
                                Color32::from_rgb(227, 112, 110)
                            } else {
                                Color32::from_rgb(110, 197, 157)
                            }
                        } else {
                            col
                        };
                        p.rect_filled(
                            Rect::from_two_pos(
                                Pos2::new(x - bar_width * 0.45, base),
                                Pos2::new(x + bar_width * 0.45, xy.y),
                            ),
                            0.,
                            col,
                        );
                    }
                }
                if let Some(pos) = pointer {
                    let d = (xy - pos).length_sq();
                    if nearest.as_ref().is_none_or(|(old, _)| d < *old) {
                        nearest = Some((
                            d,
                            format!(
                                "{}: {} · {} (raw: {})",
                                if t.name.is_empty() { &t.role } else { &t.name },
                                point.label,
                                self.format_y(y),
                                y
                            ),
                        ));
                    }
                }
            }
            if t.kind == TraceKind::Bar {
                bar_idx += 1;
            }
        }
        if let Some((d, tip)) = nearest.filter(|(d, _)| *d <= 225.) {
            let _ = d;
            response.on_hover_text(tip);
        }
    }
}
fn color(role: &str, i: usize) -> Color32 {
    match role {
        "main" => Color32::from_rgb(237, 177, 86),
        "benchmark" => Color32::from_gray(152),
        "drawdown" => Color32::from_rgb(227, 112, 110),
        "attention" => Color32::from_rgb(234, 148, 55),
        _ => [
            Color32::from_rgb(100, 171, 230),
            Color32::from_rgb(110, 197, 157),
            Color32::from_rgb(197, 143, 232),
            Color32::from_rgb(238, 202, 104),
        ][i % 4],
    }
}
// Signal's original React view receives section arrays, rather than backend
// figures. Port its plot builders; the original research numbers are unchanged.
fn signal_figures(value: &Value) -> Vec<Value> {
    use serde_json::json;
    let mut out = Vec::new();
    let data = &value["data"];
    let sections = &data["sections"];
    let get = |name: &str| {
        if value["part"] == name {
            data
        } else {
            &sections[name]
        }
    };
    fn trace(kind: &str, name: &str, role: &str, key: &str, x: &Value, y: &Value) -> Option<Value> {
        let xs = x.as_array()?;
        let ys = y.as_array()?;
        if xs.is_empty() || xs.len() != ys.len() || !ys.iter().any(Value::is_number) {
            return None;
        }
        Some(
            json!({"type":kind,"mode":"lines","name":name,"meta":{"role":role,"key":key},"x":x,"y":y}),
        )
    }
    fn fig(out: &mut Vec<Value>, key: &str, traces: Vec<Value>, axis: &str, ys: Value) {
        if !traces.is_empty() {
            out.push(json!({"data":traces,"layout":{"meta":{"key":key},"xaxis":{"type":axis},"yaxis":ys}}))
        }
    }
    let returns = get("returns");
    if let Some(groups) = returns["groups"].as_object() {
        let mut t = Vec::new();
        for (i, (key, series)) in groups.iter().enumerate() {
            if let Some(mut v) = trace(
                "scatter",
                key,
                "group",
                &format!("q:{key}"),
                &returns["dates"],
                series,
            ) {
                v["meta"]["index"] = json!(i);
                v["meta"]["of"] = json!(groups.len());
                t.push(v);
            }
        }
        let series: &[(&str, &str, &str, &str)] =
            if returns["effectivePortfolioMode"] == "long_only" {
                &[
                    ("topGroupNet", "Top group net", "main", "top_net"),
                    (
                        "equalWeightCurve",
                        "Equal-weight benchmark",
                        "benchmark",
                        "ew_bench",
                    ),
                    ("excessCurve", "Excess return", "secondary", "excess"),
                ]
            } else {
                &[
                    ("longShortNet", "Long-short net", "main", "ls_net"),
                    (
                        "longShortGross",
                        "Long-short gross",
                        "benchmark",
                        "ls_gross",
                    ),
                ]
            };
        for (field, name, role, key) in series {
            t.extend(trace(
                "scatter",
                name,
                role,
                key,
                &returns["dates"],
                &returns[field],
            ));
        }
        fig(
            &mut out,
            "signal-quantiles",
            t,
            "date",
            json!({"tickformat":".2f"}),
        );
    }
    let diagnostics = &returns["diagnostics"];
    if let (Some(forward), Some(path)) = (
        diagnostics["forward"].as_array(),
        diagnostics["eventPath"].as_array(),
    ) {
        let xs = json!(path.iter().map(|p| p["offset"].clone()).collect::<Vec<_>>());
        let mut traces = Vec::new();
        for group in forward.iter().filter_map(|g| g["group"].as_str()) {
            let ys = json!(path.iter().map(|p| p[group].clone()).collect::<Vec<_>>());
            traces.extend(trace(
                "scatter",
                group,
                "group",
                &format!("q:{group}"),
                &xs,
                &ys,
            ));
        }
        fig(
            &mut out,
            "signal-event-path",
            traces,
            "linear",
            json!({"tickformat":".1%"}),
        );
    }
    let ic = get("ic");
    for (field, key, name, kind) in [
        (
            "cumulativeIc",
            "signal-ic-cumulative",
            "Cumulative Rank IC",
            "scatter",
        ),
        ("dailyIc", "signal-ic-daily", "Daily Rank IC", "bar"),
    ] {
        fig(
            &mut out,
            key,
            trace(kind, name, "main", field, &ic["dates"], &ic[field])
                .into_iter()
                .collect(),
            "date",
            json!({"zeroline":true}),
        );
    }
    if let Some(rows) = ic["decay"].as_array() {
        let xs = json!(
            rows.iter()
                .map(|r| format!("{}d", r["holding"]))
                .collect::<Vec<_>>()
        );
        let ys = json!(rows.iter().map(|r| r["rankIc"].clone()).collect::<Vec<_>>());
        fig(
            &mut out,
            "signal-ic-decay",
            trace("bar", "Rank IC by holding", "main", "ic_decay", &xs, &ys)
                .into_iter()
                .collect(),
            "category",
            json!({"zeroline":true}),
        );
    }
    let turnover = get("turnover");
    if let Some(values) = turnover["dailyTurnover"].as_array() {
        let ys = json!(
            values
                .iter()
                .map(|v| v.as_f64().map(|x| x * 100.))
                .collect::<Vec<_>>()
        );
        fig(
            &mut out,
            "signal-turnover",
            trace(
                "scatter",
                "Daily turnover",
                "main",
                "turnover",
                &turnover["dates"],
                &ys,
            )
            .into_iter()
            .collect(),
            "date",
            json!({"ticksuffix":"%"}),
        );
    }
    out
}

// Allocation's original two-axis equity/drawdown figure is rendered as two
// adjacent native charts, so percent drawdown can never share the equity scale.
fn allocation_figures(value: &Value) -> Vec<Value> {
    use serde_json::json;
    let data = &value["data"];
    let mut out = Vec::new();
    let daily = data["work"]["daily"]
        .as_array()
        .or_else(|| data["daily"].as_array());
    if let Some(rows) = daily.filter(|x| {
        x.len() >= 2
            && x.iter()
                .all(|p| p["date"].is_string() && p["equity"].is_number())
    }) {
        let xs = json!(rows.iter().map(|p| p["date"].clone()).collect::<Vec<_>>());
        let ys = json!(rows.iter().map(|p| p["equity"].clone()).collect::<Vec<_>>());
        let mut ts = vec![
            json!({"type":"scatter","mode":"lines","x":xs,"y":ys,"name":"Allocation","meta":{"role":"main","key":"alloc_eq"}}),
        ];
        if rows.iter().any(|p| p["benchmark"].is_number()) {
            let b = json!(
                rows.iter()
                    .map(|p| p["benchmark"].clone())
                    .collect::<Vec<_>>()
            );
            ts.push(json!({"type":"scatter","mode":"lines","x":xs,"y":b,"name":data["metrics"]["benchmarkLabel"].as_str().unwrap_or("Benchmark"),"meta":{"role":"benchmark","key":"benchmark"}}));
        }
        out.push(json!({"data":ts,"layout":{"meta":{"key":"alloc-equity"},"xaxis":{"type":"date"},"yaxis":{"tickformat":".2f"}}}));
        let mut peak: f64 = 1.;
        let dd: Vec<_> = rows
            .iter()
            .map(|p| {
                let v = p["equity"].as_f64().unwrap();
                peak = peak.max(v);
                if peak > 0. {
                    (v / peak - 1.) * 100.
                } else {
                    0.
                }
            })
            .collect();
        out.push(json!({"data":[{"type":"scatter","mode":"lines","x":xs,"y":dd,"name":"Drawdown","meta":{"role":"drawdown","key":"alloc_dd"}}],"layout":{"meta":{"key":"alloc-drawdown"},"xaxis":{"type":"date"},"yaxis":{"ticksuffix":"%"}}}));
    }
    let weights = if value["part"] == "weights" {
        data
    } else {
        &data["sections"]["weights"]
    };
    if let Some(periods) = weights["periods"].as_array().filter(|x| !x.is_empty()) {
        let xs = json!(
            periods
                .iter()
                .rev()
                .map(|p| p["date"].clone())
                .collect::<Vec<_>>()
        );
        let ys = json!(
            periods
                .iter()
                .rev()
                .map(|p| p["turnover"].as_f64().map(|v| v * 100.))
                .collect::<Vec<_>>()
        );
        out.push(json!({"data":[{"type":"bar","x":xs,"y":ys,"name":"Turnover","meta":{"role":"main","key":"alloc_to"}}],"layout":{"meta":{"key":"alloc-turnover"},"xaxis":{"type":"date"},"yaxis":{"ticksuffix":"%"}}}));
    }
    out
}

fn walk_forward_figures(value: &Value) -> Vec<Value> {
    if value["part"] != "walk_forward" {
        return Vec::new();
    }
    let Some(points) = value["data"]["stitched"].as_array() else {
        return Vec::new();
    };
    if points.is_empty() {
        return Vec::new();
    }
    let mut x = Vec::with_capacity(points.len());
    let mut y = Vec::with_capacity(points.len());
    for p in points {
        let Some(t) = p
            .get(0)
            .and_then(Value::as_i64)
            .and_then(DateTime::from_timestamp_millis)
        else {
            return Vec::new();
        };
        let Some(eq) = p.get(1).filter(|v| v.is_number() || v.is_null()) else {
            return Vec::new();
        };
        x.push(t.to_rfc3339());
        y.push(eq.clone());
    }
    vec![
        serde_json::json!({"data":[{"type":"scatter","mode":"lines","name":"Out of sample equity","meta":{"role":"main","key":"stitched"},"x":x,"y":y}],"layout":{"meta":{"key":"strategy.walk_forward.stitched"},"xaxis":{"type":"date"},"yaxis":{"tickformat":".2f"}}}),
    ]
}

/// Each real figure is shown from its original projection. Unsupported figures
/// carry a visible limitation rather than a misleading approximation.
pub(crate) fn render_figures(ui: &mut Ui, value: &Value, kind: Option<&str>) -> usize {
    fn visit<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        if v.get("layout")
            .and_then(|l| l.get("meta"))
            .and_then(|m| m.get("key"))
            .is_some()
            && v.get("data").is_some_and(Value::is_array)
            || v.get("unavailable").is_some_and(Value::is_string)
                && v.get("key").is_some_and(Value::is_string)
        {
            out.push(v);
            return;
        }
        if let Some(map) = v.as_object() {
            for child in map.values() {
                visit(child, out)
            }
        } else if let Some(arr) = v.as_array() {
            for child in arr {
                if child.is_object() || child.is_array() {
                    visit(child, out)
                }
            }
        }
    }
    let derived = match kind {
        Some("signal") => signal_figures(value),
        Some("allocation") => allocation_figures(value),
        Some("strategy") => walk_forward_figures(value),
        _ => Vec::new(),
    };
    let mut figures = Vec::new();
    visit(value, &mut figures);
    figures.extend(derived.iter());
    for (i, fig) in figures.iter().enumerate() {
        ui.push_id(i, |ui| match XYPlot::parse(fig) {
            Ok(plot) => plot.draw(ui),
            Err(message) => {
                ui.label(format!(
                    "{}: {message}",
                    fig["layout"]["meta"]["key"]
                        .as_str()
                        .or_else(|| fig["key"].as_str())
                        .unwrap_or("Figure")
                ));
            }
        });
    }
    figures.len()
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn signal_figures_match_original_sections() {
        let v = json!({"part":"results","data":{"sections":{"returns":{
            "dates":["2025-01-01","2025-01-02"],"groups":{"Q1":[1.,2.]},
            "effectivePortfolioMode":"long_only","topGroupNet":[1.,1.1],"equalWeightCurve":[1.,1.02],
            "excessCurve":[0.,0.08]},"ic":{"dates":["2025-01-01","2025-01-02"],"dailyIc":[null,0.5],
            "cumulativeIc":[0.,0.5],"decay":[{"holding":5,"rankIc":0.5}]},
            "turnover":{"dates":["2025-01-01","2025-01-02"],"dailyTurnover":[null,0.125]}}}});
        let figs = signal_figures(&v);
        assert_eq!(figs.len(), 5);
        assert_eq!(figs[0]["data"][1]["meta"]["key"], "top_net");
        assert_eq!(figs[4]["data"][0]["y"], json!([null, 12.5]));
        for f in figs {
            assert!(XYPlot::parse(&f).is_ok(), "{f}");
        }
    }

    #[test]
    fn allocation_uses_original_peak_and_unscaled_equity() {
        let v = json!({"part":"results","data":{"inputSettings":{},"work":{"daily":[{"date":"2025-01-01","equity":1.1},{"date":"2025-01-02","equity":1.0}]},"sections":{"weights":{"periods":[{"date":"2025-01-02","turnover":0.25}]}}}});
        let figs = allocation_figures(&v);
        assert_eq!(figs.len(), 3);
        assert_eq!(figs[0]["data"][0]["y"], json!([1.1, 1.]));
        assert_eq!(figs[1]["data"][0]["y"][1], json!((1. / 1.1 - 1.) * 100.));
        assert_eq!(figs[2]["data"][0]["y"], json!([25.]));
    }

    #[test]
    fn exact_dates_and_gaps() {
        let v = json!({"layout":{"meta":{"key":"strategy.equity"},"yaxis":{"tickvals":[1.,1.1],"ticktext":["0%","+10%"]}},"data":[{"type":"scatter","mode":"lines","meta":{"role":"main","key":"run"},"name":"This run","x":["2025-01-01","2025-01-02","2025-01-05"],"y":[1.,null,1.1]}]});
        let p = XYPlot::parse(&v).unwrap();
        assert_eq!(p.kind, AxisKind::Time);
        assert_eq!(p.traces[0].points[1].y, None);
        assert_eq!(p.xmax - p.xmin, 4. * 86_400_000.);
        assert_eq!(p.y_ticks[1], (1.1, "+10%".into()));
    }
    #[test]
    fn refuse_unsupported_without_silent_render() {
        let v = json!({"layout":{"meta":{"key":"bad"},"barmode":"stack"},"data":[{"type":"bar","x":["a"],"y":[2]}]});
        assert!(XYPlot::parse(&v).is_err());
    }
}
