//! Read-only script-produced drawings. They are not editable stored drawings
//! and never enter the widget's user drawing manager or Host save protocol.
use crate::{
    curve_view::CurvePoint,
    feed::Feed,
    script_text::{LabelText, ScriptTable, label_layout, paint_label, paint_table, paint_tip},
    series::IndicatorData,
    series_view::parse_color,
    wire::{IndicatorFrame, RowOp, WireError},
};
use chrono::{DateTime, Utc};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, pos2};
use egui_charts::widget::{
    Chart, PaneId, PanePrimitive, PanePrimitiveView, Primitive, PrimitiveId, PrimitivePass,
    PrimitiveView, SeriesId,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

const FAMILIES: [&str; 6] = [
    "lines",
    "boxes",
    "labels",
    "polylines",
    "linefills",
    "tables",
];
const MAX_OBJECTS: usize = 5000;
const MAX_DOCUMENT_BYTES: usize = 8_000_000;
// Bound per-object intersections and path processing; oversized polygons remain pending.
const MAX_FILLED_POINTS: usize = 128;
const MAX_STROKE_POINTS: usize = 4096;
#[derive(Debug, Clone, PartialEq)]
pub struct LineGeometry {
    pub at: [DateTime<Utc>; 2],
    pub prices: [f64; 2],
    pub extend: Extend,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawingState {
    pub snapshot: Option<BTreeMap<String, Vec<Value>>>,
    pub bar_index_offset: i64,
    pub bar_index_shift: i64,
    pub bar_index_valid: bool,
    pub missing_snapshot: bool,
}
fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}
fn id(v: &Value) -> Result<u64, WireError> {
    v.get("id")
        .and_then(Value::as_u64)
        .ok_or(WireError::InvalidScriptDrawing)
}
fn validated_items(value: &Value) -> Result<Vec<Value>, WireError> {
    let rows = value.as_array().ok_or(WireError::InvalidScriptDrawing)?;
    if rows.len() > MAX_OBJECTS {
        return Err(WireError::InvalidScriptDrawing);
    }
    let mut ids = BTreeSet::new();
    for row in rows {
        if !ids.insert(id(row)?) {
            return Err(WireError::InvalidScriptDrawing);
        }
    }
    Ok(rows.clone())
}
fn bounded(set: &BTreeMap<String, Vec<Value>>) -> Result<(), WireError> {
    if set.values().map(Vec::len).sum::<usize>() > MAX_OBJECTS
        || serde_json::to_vec(set)?.len() > MAX_DOCUMENT_BYTES
    {
        return Err(WireError::InvalidScriptDrawing);
    }
    Ok(())
}
impl DrawingState {
    /// Stage and validate drawing state before mutating any numeric rows.
    /// Preserve family order: replacing an existing id keeps its position;
    /// new ids append, then drop removes the requested ids.
    pub fn next(&self, frame: &IndicatorFrame, allowed: &BTreeSet<i64>) -> Result<Self, WireError> {
        let replace = frame.op == RowOp::Replace;
        let mut next = if replace {
            Self::default()
        } else {
            self.clone()
        };
        if replace {
            if let Some((row, t)) = frame
                .time
                .iter()
                .enumerate()
                .find(|(_, t)| allowed.contains(t))
            {
                let index = allowed.range(..*t).count();
                let shift = row as i64 - index as i64;
                next.bar_index_shift = shift;
                next.bar_index_offset = frame
                    .bar_index_offset
                    .unwrap_or(0)
                    .checked_add(shift)
                    .ok_or(WireError::InvalidScriptDrawing)?;
                next.bar_index_valid = true;
            } else {
                next.bar_index_offset = frame.bar_index_offset.unwrap_or(0);
            }
        } else if let Some(offset) = frame.bar_index_offset {
            let shifted = offset
                .checked_add(next.bar_index_shift)
                .ok_or(WireError::InvalidScriptDrawing)?;
            next.bar_index_offset = next.bar_index_offset.max(shifted);
        }
        if let Some(raw) = frame.drawings.as_ref().filter(|v| !v.is_null()) {
            let map = raw.as_object().ok_or(WireError::InvalidScriptDrawing)?;
            if map
                .keys()
                .any(|k| k != "t" && !FAMILIES.contains(&k.as_str()))
            {
                return Err(WireError::InvalidScriptDrawing);
            }
            let mut set = BTreeMap::new();
            for family in FAMILIES {
                let items = map
                    .get(family)
                    .map(validated_items)
                    .transpose()?
                    .unwrap_or_default();
                set.insert(family.into(), items);
            }
            bounded(&set)?;
            next.snapshot = Some(set);
            next.missing_snapshot = false;
        }
        if let Some(raw) = frame.drawing_changes.as_ref().filter(|v| !v.is_null()) {
            let changes = raw.as_object().ok_or(WireError::InvalidScriptDrawing)?;
            for (family, change) in changes {
                if !FAMILIES.contains(&family.as_str()) {
                    return Err(WireError::InvalidScriptDrawing);
                }
                let set =
                    validated_items(change.get("set").ok_or(WireError::InvalidScriptDrawing)?)?;
                let drop = change
                    .get("drop")
                    .and_then(Value::as_array)
                    .ok_or(WireError::InvalidScriptDrawing)?;
                if drop.len() > MAX_OBJECTS {
                    return Err(WireError::InvalidScriptDrawing);
                }
                let drops = drop
                    .iter()
                    .map(|v| v.as_u64().ok_or(WireError::InvalidScriptDrawing))
                    .collect::<Result<BTreeSet<_>, _>>()?;
                if let Some(snapshot) = next.snapshot.as_mut() {
                    let items = snapshot.entry(family.clone()).or_default();
                    for item in set {
                        let key = id(&item)?;
                        if let Some(place) = items
                            .iter_mut()
                            .find(|v| v.get("id").and_then(Value::as_u64) == Some(key))
                        {
                            *place = item;
                        } else {
                            items.push(item);
                        }
                    }
                    items.retain(|item| {
                        !item
                            .get("id")
                            .and_then(Value::as_u64)
                            .is_some_and(|key| drops.contains(&key))
                    });
                } else {
                    next.missing_snapshot = true;
                }
            }
            if let Some(snapshot) = next.snapshot.as_ref() {
                bounded(snapshot)?;
            }
        }
        Ok(next)
    }
    pub fn trim_left(&mut self, drop: usize) {
        self.bar_index_offset = self.bar_index_offset.saturating_add(drop as i64);
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScriptTarget {
    Main,
    Local {
        instance: String,
        plot: String,
        pane: String,
    },
    TablePane {
        pane: String,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extend {
    None,
    Left,
    Right,
    Both,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Solid,
    Dashed,
    Dotted,
    ArrowLeft,
    ArrowRight,
    ArrowBoth,
}
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptShape {
    Label {
        id: u64,
        at: DateTime<Utc>,
        bar_anchor: Option<DateTime<Utc>>,
        price: Option<f64>,
        label: LabelText,
    },
    Table {
        id: u64,
        table: ScriptTable,
    },
    Linefill {
        id: u64,
        lines: [LineGeometry; 2],
        fill: Color32,
    },
    Polyline {
        id: u64,
        points: Vec<(DateTime<Utc>, f64)>,
        closed: bool,
        fill: Option<Color32>,
        stroke: Option<Color32>,
        width: f32,
        style: Style,
    },
    Line {
        id: u64,
        at: [DateTime<Utc>; 2],
        prices: [f64; 2],
        extend: Extend,
        stroke: Color32,
        width: f32,
        style: Style,
    },
    Box {
        id: u64,
        at: [DateTime<Utc>; 2],
        prices: [f64; 2],
        extend: Extend,
        fill: Option<Color32>,
        stroke: Option<Color32>,
        width: f32,
        style: Style,
        text: Option<(String, Color32, String, String)>,
    },
}
impl ScriptShape {
    fn prices(&self) -> Vec<f64> {
        match self {
            Self::Line { prices, .. } | Self::Box { prices, .. } => prices.to_vec(),
            Self::Linefill { lines, .. } => lines.iter().flat_map(|l| l.prices).collect(),
            Self::Polyline { points, .. } => points.iter().map(|p| p.1).collect(),
            Self::Label { price, .. } => price.iter().copied().collect(),
            Self::Table { .. } => vec![],
        }
    }
}
#[derive(Debug, Clone)]
pub struct ScriptGroup {
    pub target: ScriptTarget,
    pub behind: bool,
    pub shapes: Vec<ScriptShape>,
}
fn integer(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    let n = v.as_f64()?;
    (n.is_finite() && n.fract() == 0. && n.abs() <= 9_007_199_254_740_991.).then_some(n as i64)
}
fn at(v: &Value, xloc: &str, state: &DrawingState, times: &[i64]) -> Option<DateTime<Utc>> {
    let x = integer(v)?;
    let t = match xloc {
        "bar_index" if state.bar_index_valid => {
            *times.get(usize::try_from(x.checked_sub(state.bar_index_offset)?).ok()?)?
        }
        "bar_time"
            if times.first().is_some_and(|&first| x >= first)
                && times.last().is_some_and(|&last| x <= last) =>
        {
            x
        }
        _ => return None,
    };
    DateTime::from_timestamp_millis(t)
}
fn price(v: &Value, k: &str) -> Option<f64> {
    v.get(k)?.as_f64().filter(|v| v.is_finite())
}
fn color(v: &Value, k: &str) -> Option<Color32> {
    text(v, k).and_then(parse_color)
}
fn extend(v: &Value) -> Option<Extend> {
    Some(match text(v, "extend").unwrap_or("none") {
        "none" => Extend::None,
        "left" => Extend::Left,
        "right" => Extend::Right,
        "both" => Extend::Both,
        _ => return None,
    })
}
fn style(v: &Value, k: &str) -> Option<Style> {
    Some(match text(v, k).unwrap_or("solid") {
        "solid" => Style::Solid,
        "dashed" => Style::Dashed,
        "dotted" => Style::Dotted,
        "arrow_left" => Style::ArrowLeft,
        "arrow_right" => Style::ArrowRight,
        "arrow_both" => Style::ArrowBoth,
        _ => return None,
    })
}
fn width(v: &Value, k: &str) -> f32 {
    v.get(k)
        .and_then(Value::as_f64)
        .unwrap_or(1.)
        .clamp(0., 32.) as f32
}
fn line_geometry(v: &Value, state: &DrawingState, times: &[i64]) -> Option<LineGeometry> {
    let xloc = text(v, "xloc")?;
    Some(LineGeometry {
        at: [
            at(v.get("x1")?, xloc, state, times)?,
            at(v.get("x2")?, xloc, state, times)?,
        ],
        prices: [price(v, "y1")?, price(v, "y2")?],
        extend: extend(v)?,
    })
}
fn force_overlay(v: &Value) -> bool {
    v.get("force_overlay").and_then(Value::as_bool) == Some(true)
}
fn invisible(v: &Value, key: &str) -> bool {
    v.get(key)
        .is_none_or(|c| c.is_null() || c.as_str() == Some("na"))
}
/// Original Math.round(logical) selects the nearest received bar; ties go right.
fn nearest_bar(t: DateTime<Utc>, times: &[i64]) -> Option<DateTime<Utc>> {
    let ms = t.timestamp_millis();
    let i = match times.binary_search(&ms) {
        Ok(i) => i,
        Err(i) if i > 0 && i < times.len() => {
            if (ms as i128 - times[i - 1] as i128) < (times[i] as i128 - ms as i128) {
                i - 1
            } else {
                i
            }
        }
        _ => return None,
    };
    DateTime::from_timestamp_millis(times[i])
}
/// Resolve bar-relative labels against actual native host values after the
/// adapter's offset/stack/NA mapping, never the raw label.y placeholder.
pub fn resolve_label(shape: &mut ScriptShape, chart: &Chart, host: SeriesId) -> bool {
    let ScriptShape::Label {
        bar_anchor,
        price,
        label,
        ..
    } = shape
    else {
        return true;
    };
    let Some(t) = *bar_anchor else {
        return price.is_some();
    };
    let curve = chart.custom_points::<CurvePoint>(host);
    let resolved = if !curve.is_empty() {
        curve
            .binary_search_by_key(&t, |p| p.time)
            .ok()
            .and_then(|i| curve[i].value)
    } else {
        let bars = chart.bars(host);
        bars.binary_search_by_key(&t, |b| b.time)
            .ok()
            .filter(|&i| !bars[i].is_whitespace())
            .map(|i| {
                if label.yloc == "abovebar" {
                    bars[i].high
                } else {
                    bars[i].low
                }
            })
    };
    *price = resolved.filter(|v| v.is_finite());
    price.is_some()
}
fn convert(family: &str, v: &Value, state: &DrawingState, times: &[i64]) -> Option<ScriptShape> {
    let i = id(v).ok()?;
    if family == "tables" {
        return Some(ScriptShape::Table {
            id: i,
            table: ScriptTable::parse(v)?,
        });
    }
    if family == "labels" {
        let label = LabelText::parse(v)?;
        let anchor = at(v.get("x")?, text(v, "xloc")?, state, times)?;
        let (bar_anchor, price) = if label.yloc == "price" {
            (None, Some(price(v, "y")?))
        } else {
            (Some(nearest_bar(anchor, times)?), None)
        };
        return Some(ScriptShape::Label {
            id: i,
            at: anchor,
            bar_anchor,
            price,
            label,
        });
    }
    if family == "linefills" {
        let a = v.get("line1_state")?;
        let b = v.get("line2_state")?;
        if v.get("line1")?.as_u64()? != id(a).ok()? || v.get("line2")?.as_u64()? != id(b).ok()? {
            return None;
        }
        return Some(ScriptShape::Linefill {
            id: i,
            lines: [
                line_geometry(a, state, times)?,
                line_geometry(b, state, times)?,
            ],
            fill: color(v, "color")?,
        });
    }
    let xloc = text(v, "xloc")?;
    if family == "polylines" {
        let fill = color(v, "fill_color");
        let stroke = color(v, "line_color");
        if (fill.is_none() && !invisible(v, "fill_color"))
            || (stroke.is_none() && !invisible(v, "line_color"))
        {
            return None;
        }
        let pts = v.get("points")?.as_array()?;
        if pts.len() < 2
            || pts.len()
                > if fill.is_some() {
                    MAX_FILLED_POINTS
                } else {
                    MAX_STROKE_POINTS
                }
        {
            return None;
        }
        let key = match xloc {
            "bar_time" => "time",
            "bar_index" => "index",
            _ => return None,
        };
        let points = pts
            .iter()
            .map(|p| Some((at(p.get(key)?, xloc, state, times)?, price(p, "price")?)))
            .collect::<Option<Vec<_>>>()?;
        // Original web deliberately uses straight segments even when curved=true.
        return Some(ScriptShape::Polyline {
            id: i,
            points,
            closed: v.get("closed")?.as_bool()?,
            fill,
            stroke,
            width: width(v, "line_width"),
            style: match style(v, "line_style")? {
                Style::Dashed => Style::Dashed,
                Style::Dotted => Style::Dotted,
                _ => Style::Solid,
            },
        });
    }
    let ext = extend(v)?;
    if family == "lines" {
        let stroke = color(v, "color")?;
        Some(ScriptShape::Line {
            id: i,
            at: [
                at(v.get("x1")?, xloc, state, times)?,
                at(v.get("x2")?, xloc, state, times)?,
            ],
            prices: [price(v, "y1")?, price(v, "y2")?],
            extend: ext,
            stroke,
            width: width(v, "width"),
            style: style(v, "style")?,
        })
    } else {
        let text_value = text(v, "text")
            .filter(|t| !t.is_empty())
            .zip(color(v, "text_color"))
            .map(|(t, c)| {
                (
                    t.into(),
                    c,
                    text(v, "text_halign").unwrap_or("center").into(),
                    text(v, "text_valign").unwrap_or("center").into(),
                )
            });
        Some(ScriptShape::Box {
            id: i,
            at: [
                at(v.get("left")?, xloc, state, times)?,
                at(v.get("right")?, xloc, state, times)?,
            ],
            prices: [price(v, "top")?, price(v, "bottom")?],
            extend: ext,
            fill: color(v, "bgcolor"),
            stroke: color(v, "border_color"),
            width: width(v, "border_width"),
            style: match style(v, "border_style")? {
                Style::Dashed => Style::Dashed,
                Style::Dotted => Style::Dotted,
                _ => Style::Solid,
            },
            text: text_value,
        })
    }
}
fn shown(meta: &Value, item: &Value) -> bool {
    matches!(text(meta, "display"), None | Some("all" | "pane"))
        && text(meta, "id").is_some_and(|id| {
            item.get("styles")
                .and_then(|s| s.get(id))
                .and_then(|v| v.get("visible"))
                .and_then(Value::as_bool)
                != Some(false)
        })
}
fn local_host(
    instance: &str,
    pane: &str,
    data: &IndicatorData,
    item: &Value,
) -> Option<ScriptTarget> {
    let first = data.meta.iter().find(|m| {
        shown(m, item)
            && m.get("force_overlay").and_then(Value::as_bool) != Some(true)
            && matches!(text(m, "kind"), Some("plot" | "candle" | "bar"))
    })?;
    Some(ScriptTarget::Local {
        instance: instance.into(),
        plot: text(first, "id")?.into(),
        pane: pane.into(),
    })
}
pub fn plan(feed: &Feed) -> (Vec<ScriptGroup>, usize) {
    let mut out = Vec::new();
    let mut pending = 0;
    let Some(doc) = feed.document.as_ref().filter(|_| feed.loaded) else {
        return (out, pending);
    };
    let times: Vec<_> = feed.bars().map(|b| b.time).collect();
    for item in &doc.indicators {
        if item.get("visible").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(instance) = text(item, "id") else {
            continue;
        };
        let Some(data) = feed.indicators.get(instance) else {
            continue;
        };
        let state = &data.script_drawings;
        pending += usize::from(state.missing_snapshot);
        let Some(set) = state.snapshot.as_ref() else {
            continue;
        };
        let pane = text(item, "paneId").unwrap_or("price");
        let local = if pane != "price"
            && doc.panes.iter().any(|p| {
                text(p, "id") == Some(pane)
                    && p.get("collapsed").and_then(Value::as_bool) != Some(true)
            }) {
            local_host(instance, pane, data, item)
        } else {
            None
        };
        let mut groups: BTreeMap<ScriptTarget, Vec<ScriptShape>> = BTreeMap::new();
        // Labels follow polygons; tables attach to the pane independently.
        for family in [
            "linefills",
            "boxes",
            "lines",
            "polylines",
            "labels",
            "tables",
        ] {
            for v in set.get(family).into_iter().flatten() {
                let main = pane == "price"
                    || force_overlay(v)
                    || (family == "linefills"
                        && ["line1_state", "line2_state"]
                            .iter()
                            .any(|k| v.get(k).is_some_and(force_overlay)));
                let target = if family == "tables" {
                    if main {
                        Some(ScriptTarget::TablePane {
                            pane: "price".into(),
                        })
                    } else if doc.panes.iter().any(|p| {
                        text(p, "id") == Some(pane)
                            && p.get("collapsed").and_then(Value::as_bool) != Some(true)
                    }) {
                        Some(ScriptTarget::TablePane { pane: pane.into() })
                    } else {
                        None
                    }
                } else if main {
                    Some(ScriptTarget::Main)
                } else {
                    local.clone()
                };
                let Some(target) = target else {
                    pending += 1;
                    continue;
                };
                // A line in explicit NA is invisible, not unsupported.
                if matches!(family, "lines" | "linefills") && invisible(v, "color") {
                    continue;
                }
                if family == "polylines" && invisible(v, "fill_color") && invisible(v, "line_color")
                {
                    continue;
                }
                if family == "boxes"
                    && color(v, "bgcolor").is_none()
                    && color(v, "border_color").is_none()
                    && color(v, "text_color").is_none()
                {
                    continue;
                }
                let Some(shape) = convert(family, v, state, &times) else {
                    pending += 1;
                    continue;
                };
                groups.entry(target).or_default().push(shape);
            }
        }
        for (target, shapes) in groups {
            out.push(ScriptGroup {
                behind: target == ScriptTarget::Main && data.behind_chart,
                target,
                shapes,
            });
        }
    }
    (out, pending)
}
/// Original web extension in pane coordinates. Right/left refer to the
/// directed endpoints even for reversed and vertical lines.
pub fn extended_endpoints(a: Pos2, b: Pos2, ext: Extend, rect: Rect) -> Option<[Pos2; 2]> {
    if ![a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()) {
        return None;
    }
    if a.x == b.x {
        return Some(match ext {
            Extend::None => [a, b],
            Extend::Both => [pos2(a.x, rect.top()), pos2(b.x, rect.bottom())],
            Extend::Right => [
                a,
                pos2(
                    b.x,
                    if b.y >= a.y {
                        b.y.max(rect.bottom())
                    } else {
                        b.y.min(rect.top())
                    },
                ),
            ],
            Extend::Left => [
                pos2(
                    a.x,
                    if a.y >= b.y {
                        a.y.max(rect.bottom())
                    } else {
                        a.y.min(rect.top())
                    },
                ),
                b,
            ],
        });
    }
    let dx = (b.x as f64) - (a.x as f64);
    let slope = ((b.y as f64) - (a.y as f64)) / dx;
    let y = |x: f32| (a.y as f64 + slope * (x as f64 - a.x as f64)) as f32;
    let (a, b) = match ext {
        Extend::None => (a, b),
        Extend::Both => (
            pos2(rect.left(), y(rect.left())),
            pos2(rect.right(), y(rect.right())),
        ),
        Extend::Right => {
            let x = if dx > 0. {
                b.x.max(rect.right())
            } else {
                b.x.min(rect.left())
            };
            (a, pos2(x, y(x)))
        }
        Extend::Left => {
            let x = if dx > 0. {
                a.x.min(rect.left())
            } else {
                a.x.max(rect.right())
            };
            (pos2(x, y(x)), b)
        }
    };
    [a.x, a.y, b.x, b.y]
        .iter()
        .all(|v| v.is_finite())
        .then_some([a, b])
}
fn clipped(a: Pos2, b: Pos2, r: Rect) -> Option<[Pos2; 2]> {
    let (ax, ay) = (a.x as f64, a.y as f64);
    let (dx, dy) = (b.x as f64 - ax, b.y as f64 - ay);
    let mut lo: f64 = 0.;
    let mut hi: f64 = 1.;
    for (p, q) in [
        (-dx, ax - r.left() as f64),
        (dx, r.right() as f64 - ax),
        (-dy, ay - r.top() as f64),
        (dy, r.bottom() as f64 - ay),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0. {
                lo = lo.max(t);
            } else {
                hi = hi.min(t);
            }
            if lo > hi {
                return None;
            }
        }
    }
    Some([
        pos2((ax + lo * dx) as f32, (ay + lo * dy) as f32),
        pos2((ax + hi * dx) as f32, (ay + hi * dy) as f32),
    ])
}
fn stroke(p: &Painter, ends: [Pos2; 2], style: Style, color: Color32, width: f32, rect: Rect) {
    if width <= 0. {
        return;
    }
    let Some(path) = clipped(ends[0], ends[1], rect) else {
        return;
    };
    let s = Stroke::new(width, color);
    match style {
        Style::Dashed => p.extend(Shape::dashed_line(&path, s, 6., 4.)),
        Style::Dotted => p.extend(Shape::dashed_line(&path, s, 1., 3.)),
        _ => {
            p.line_segment(path, s);
        }
    }
    let arrow = |from: Pos2, to: Pos2| {
        if !rect.contains(to) {
            return;
        }
        let d = (to - from).normalized();
        if d.length_sq() == 0. {
            return;
        }
        let side = eframe::egui::vec2(-d.y, d.x);
        let size = 6. + width * 2.;
        p.add(Shape::convex_polygon(
            vec![
                to,
                to - d * (size * 0.90) + side * (size * 0.435),
                to - d * (size * 0.90) - side * (size * 0.435),
            ],
            color,
            Stroke::NONE,
        ));
    };
    if matches!(style, Style::ArrowRight | Style::ArrowBoth) {
        arrow(ends[0], ends[1]);
    }
    if matches!(style, Style::ArrowLeft | Style::ArrowBoth) {
        arrow(ends[1], ends[0]);
    }
}
/// Canvas' fill() uses non-zero winding, even on an open stroke path.
/// A tessellated indexed mesh avoids double-blending translucent lobes and
/// fills concave and crossing paths rather than assuming convexity.
pub fn polygon_mesh(points: &[Pos2], color: Color32) -> Option<eframe::egui::Mesh> {
    use lyon_tessellation::{
        BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
        math::point, path::Path,
    };
    if points.len() < 3
        || points.len() > MAX_FILLED_POINTS
        || !points.iter().all(|p| {
            p.x.is_finite() && p.y.is_finite() && p.x.abs() < 10_000_000. && p.y.abs() < 10_000_000.
        })
    {
        return None;
    }
    let mut builder = Path::builder();
    builder.begin(point(points[0].x, points[0].y));
    for p in &points[1..] {
        builder.line_to(point(p.x, p.y));
    }
    builder.close();
    let mut geometry: VertexBuffers<Pos2, u32> = VertexBuffers::new();
    FillTessellator::new()
        .tessellate_path(
            &builder.build(),
            &FillOptions::default().with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut geometry, |v: FillVertex<'_>| {
                pos2(v.position().x, v.position().y)
            }),
        )
        .ok()?;
    let mut mesh = eframe::egui::Mesh::default();
    for p in geometry.vertices {
        mesh.colored_vertex(p, color);
    }
    mesh.indices = geometry.indices;
    Some(mesh)
}
fn polygon_fill(p: &Painter, points: &[Pos2], color: Color32) {
    if let Some(mesh) = polygon_mesh(points, color) {
        p.add(Shape::mesh(mesh));
    }
}
/// Preserve dash phase along vertices and across clipped, offscreen segments.
fn polyline_stroke(
    p: &Painter,
    points: &[Pos2],
    closed: bool,
    style: Style,
    color: Color32,
    width: f32,
    rect: Rect,
) {
    if width <= 0. || points.len() < 2 {
        return;
    }
    let pattern = match style {
        Style::Dashed => Some((6_f64, 4_f64)),
        Style::Dotted => Some((1., 3.)),
        _ => None,
    };
    let count = points.len() - 1 + usize::from(closed);
    let mut phase = 0_f64;
    let s = Stroke::new(width, color);
    for i in 0..count {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let len = (b.x as f64 - a.x as f64).hypot(b.y as f64 - a.y as f64);
        if !len.is_finite() || len == 0. {
            continue;
        }
        if let Some((dash, gap)) = pattern {
            let period = dash + gap;
            if let Some([q, r]) = clipped(a, b, rect) {
                let clipped_len = (r.x as f64 - q.x as f64).hypot(r.y as f64 - q.y as f64);
                let start = (q.x as f64 - a.x as f64).hypot(q.y as f64 - a.y as f64);
                let mut d = -((phase + start).rem_euclid(period));
                while d < clipped_len {
                    let lo = d.max(0.);
                    let hi = (d + dash).min(clipped_len);
                    if hi > lo && clipped_len > 0. {
                        p.line_segment(
                            [
                                q.lerp(r, (lo / clipped_len) as f32),
                                q.lerp(r, (hi / clipped_len) as f32),
                            ],
                            s,
                        );
                    }
                    d += period;
                }
            }
            phase = (phase + len).rem_euclid(period);
        } else if let Some(ends) = clipped(a, b, rect) {
            p.line_segment(ends, s);
        }
    }
}
struct ScriptPrimitive(Arc<Mutex<ScriptGroup>>);
impl ScriptPrimitive {
    fn paint(p: &Painter, view: &PrimitiveView<'_>, g: &ScriptGroup) {
        let rect = view.mapping.rect;
        let p = p.with_clip_rect(rect);
        let x = |t: DateTime<Utc>| {
            // Native time_to_x extrapolates outside held bars; never permit
            // that for a script coordinate whose future session is unknown.
            if view.bars.first().is_some_and(|b| t >= b.time)
                && view.bars.last().is_some_and(|b| t <= b.time)
            {
                view.time_to_x(t)
            } else {
                None
            }
        };
        for shape in &g.shapes {
            match shape {
                ScriptShape::Label {
                    at,
                    price: Some(price),
                    label,
                    ..
                } => {
                    if let Some(x) = x(*at) {
                        paint_label(&p, pos2(x, view.mapping.price_to_y(*price)), label);
                    }
                }
                ScriptShape::Label { .. } | ScriptShape::Table { .. } => {}
                ScriptShape::Linefill { lines, fill, .. } => {
                    let ends = |l: &LineGeometry| {
                        extended_endpoints(
                            pos2(x(l.at[0])?, view.mapping.price_to_y(l.prices[0])),
                            pos2(x(l.at[1])?, view.mapping.price_to_y(l.prices[1])),
                            l.extend,
                            rect,
                        )
                    };
                    if let (Some(a), Some(b)) = (ends(&lines[0]), ends(&lines[1])) {
                        polygon_fill(&p, &[a[0], a[1], b[1], b[0]], *fill);
                    }
                }
                ScriptShape::Polyline {
                    points,
                    closed,
                    fill,
                    stroke,
                    width,
                    style,
                    ..
                } => {
                    let Some(points) = points
                        .iter()
                        .map(|(at, price)| {
                            let y = view.mapping.price_to_y(*price);
                            let x = x(*at)?;
                            (x.is_finite() && y.is_finite()).then_some(pos2(x, y))
                        })
                        .collect::<Option<Vec<_>>>()
                    else {
                        continue;
                    };
                    if let Some(c) = fill {
                        polygon_fill(&p, &points, *c);
                    }
                    if let Some(c) = stroke {
                        polyline_stroke(&p, &points, *closed, *style, *c, *width, rect);
                    }
                }
                ScriptShape::Line {
                    at,
                    prices,
                    extend: ext,
                    stroke: c,
                    width,
                    style,
                    ..
                } => {
                    let (Some(x1), Some(x2)) = (x(at[0]), x(at[1])) else {
                        continue;
                    };
                    let a = pos2(x1, view.mapping.price_to_y(prices[0]));
                    let b = pos2(x2, view.mapping.price_to_y(prices[1]));
                    if let Some(ends) = extended_endpoints(a, b, *ext, rect) {
                        stroke(&p, ends, *style, *c, *width, rect);
                    }
                }
                ScriptShape::Box {
                    at,
                    prices,
                    extend: ext,
                    fill,
                    stroke: border,
                    width,
                    style,
                    text,
                    ..
                } => {
                    let (Some(x1), Some(x2)) = (x(at[0]), x(at[1])) else {
                        continue;
                    };
                    let (mut l, mut r) = (x1.min(x2), x1.max(x2));
                    if matches!(ext, Extend::Left | Extend::Both) {
                        l = rect.left();
                    }
                    if matches!(ext, Extend::Right | Extend::Both) {
                        r = rect.right();
                    }
                    let (a, b) = (
                        view.mapping.price_to_y(prices[0]),
                        view.mapping.price_to_y(prices[1]),
                    );
                    if ![l, r, a, b].iter().all(|v| v.is_finite()) || r < l {
                        continue;
                    }
                    let box_rect = Rect::from_min_max(pos2(l, a.min(b)), pos2(r, a.max(b)));
                    if !box_rect.intersects(rect) {
                        continue;
                    }
                    if let Some(c) = fill {
                        p.rect_filled(box_rect.intersect(rect), 0., *c);
                    }
                    if let Some(c) = border {
                        let points = [
                            box_rect.left_top(),
                            box_rect.right_top(),
                            box_rect.right_bottom(),
                            box_rect.left_bottom(),
                            box_rect.left_top(),
                        ];
                        for edge in points.windows(2) {
                            stroke(&p, [edge[0], edge[1]], *style, *c, *width, rect);
                        }
                    }
                    if let Some((t, c, h, v)) = text {
                        let (x, align) = match h.as_str() {
                            "left" => (l + 4., Align2::LEFT_CENTER),
                            "right" => (r - 4., Align2::RIGHT_CENTER),
                            _ => (box_rect.center().x, Align2::CENTER_CENTER),
                        };
                        let y = match v.as_str() {
                            "top" => box_rect.top() + 9.,
                            "bottom" => box_rect.bottom() - 9.,
                            _ => box_rect.center().y,
                        };
                        p.text(pos2(x, y), align, t, FontId::proportional(12.), *c);
                    }
                }
            }
        }
    }
}
impl Primitive for ScriptPrimitive {
    fn draw_background(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        let g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if g.behind && pass == PrimitivePass::Below {
            Self::paint(p, v, &g);
        }
    }
    fn draw(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        let g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if !g.behind && pass == PrimitivePass::Series {
            Self::paint(p, v, &g);
        }
        if pass == PrimitivePass::Above {
            let rect = v.mapping.rect;
            let Some(mouse) = p.ctx().pointer_hover_pos().filter(|m| rect.contains(*m)) else {
                return;
            };
            let painter = p.with_clip_rect(rect);
            for shape in g.shapes.iter().rev() {
                let ScriptShape::Label {
                    at,
                    price: Some(price),
                    label,
                    ..
                } = shape
                else {
                    continue;
                };
                if label.tooltip.is_empty()
                    || !v.bars.first().is_some_and(|b| *at >= b.time)
                    || !v.bars.last().is_some_and(|b| *at <= b.time)
                {
                    continue;
                }
                let Some(x) = v.time_to_x(*at) else { continue };
                if label_layout(&painter, pos2(x, v.mapping.price_to_y(*price)), label)
                    .is_some_and(|l| l.hit.contains(mouse))
                {
                    paint_tip(&painter, mouse, &label.tooltip, rect);
                    break;
                }
            }
        }
    }
    fn autoscale(
        &self,
        _: &[egui_charts::model::Bar],
        _: std::ops::Range<usize>,
    ) -> Option<(f64, f64)> {
        let g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if g.target == ScriptTarget::Main {
            return None;
        }
        let mut prices = g.shapes.iter().flat_map(ScriptShape::prices);
        let first = prices.next()?;
        Some(prices.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
    }
}
struct ScriptTablePrimitive(Arc<Mutex<ScriptGroup>>);
impl PanePrimitive for ScriptTablePrimitive {
    fn draw(&self, p: &Painter, v: &PanePrimitiveView<'_>, pass: PrimitivePass) {
        if pass != PrimitivePass::Above {
            return;
        }
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let painter = p.with_clip_rect(v.rect);
        for shape in &g.shapes {
            if let ScriptShape::Table { table, .. } = shape {
                paint_table(&painter, table, v.rect)
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptOwner {
    Series(SeriesId),
    Pane(PaneId),
}
#[derive(Default)]
pub struct ScriptDrawingsView {
    // Use group index and target, not editable drawing ids.
    owned: BTreeMap<(usize, ScriptTarget), (ScriptOwner, PrimitiveId, Arc<Mutex<ScriptGroup>>)>,
    pub count: usize,
}
impl ScriptDrawingsView {
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        planned: (Vec<ScriptGroup>, usize),
        mut resolve: impl FnMut(&ScriptTarget) -> Option<SeriesId>,
        mut pane: impl FnMut(&str) -> Option<PaneId>,
    ) -> usize {
        let (groups, mut pending) = planned;
        self.count = 0;
        let mut active = BTreeSet::new();
        for (i, mut g) in groups.into_iter().enumerate() {
            let key = (i, g.target.clone());
            let owner = match &g.target {
                ScriptTarget::TablePane { pane: name } => pane(name).map(ScriptOwner::Pane),
                _ => resolve(&g.target).map(ScriptOwner::Series),
            };
            let Some(owner) = owner else {
                pending += g.shapes.len();
                continue;
            };
            if let ScriptOwner::Series(host) = owner {
                let before = g.shapes.len();
                g.shapes
                    .retain_mut(|shape| resolve_label(shape, chart, host));
                pending += before - g.shapes.len();
            }
            if g.shapes.is_empty() {
                continue;
            }
            if let Some((existing, _, value)) = self.owned.get(&key)
                && *existing == owner
            {
                self.count += g.shapes.len();
                *value.lock().unwrap_or_else(|p| p.into_inner()) = g;
                active.insert(key);
                continue;
            }
            if let Some((_, id, _)) = self.owned.remove(&key) {
                chart.detach_primitive(id);
            }
            let count = g.shapes.len();
            let value = Arc::new(Mutex::new(g));
            let id = match owner {
                ScriptOwner::Series(host) => {
                    chart.attach_primitive(host, ScriptPrimitive(value.clone()))
                }
                ScriptOwner::Pane(host) => {
                    chart.attach_pane_primitive(host, ScriptTablePrimitive(value.clone()))
                }
            };
            if let Some(id) = id {
                self.owned.insert(key.clone(), (owner, id, value));
                self.count += count;
                active.insert(key);
            } else {
                pending += count;
            }
        }
        self.owned.retain(|k, (_, id, _)| {
            let keep = active.contains(k);
            if !keep {
                chart.detach_primitive(*id);
            }
            keep
        });
        pending
    }
}
