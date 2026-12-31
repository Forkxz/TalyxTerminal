//! Original Pine hline and fill geometry. A reference line is a real chart price
//! line, and a band uses timestamped two-bound custom data, never a fake close.
use crate::{
    curve_view::{CurveMode, CurvePoint, CurveRenderer, CurveStyle},
    feed::Feed,
    series::{IndicatorData, plot_rows, plotted_value, stack_source},
    series_view::parse_color,
};
use chrono::{DateTime, Utc};
use eframe::egui::{Color32, Painter, Pos2, Shape, Stroke};
use egui_charts::{
    model::{Bar, LineStyle, PriceLine, SeriesScale},
    scales::StudyFormat,
    studies::StudyScale,
    widget::{
        Chart, CustomPoint, PaneId, PriceLineId, Primitive, PrimitivePass, PrimitiveView, SeriesId,
        SeriesOptions,
    },
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub type RichKey = (String, String);
#[derive(Debug, Clone, PartialEq)]
pub struct BandPoint {
    pub time: DateTime<Utc>,
    pub bounds: Option<[f64; 2]>,
    pub color: Color32,
}
impl CustomPoint for BandPoint {
    fn time(&self) -> DateTime<Utc> {
        self.time
    }
    fn prices(&self) -> Vec<f64> {
        self.bounds
            .map_or_else(Vec::new, |[a, b]| vec![a, b, a / 2.0 + b / 2.0])
    }
}
/// Source rows are in logical order, including explicit whitespace. Pine
/// colors a segment with its destination row, and fillgaps permits bridging.
pub fn band_segments(
    points: &[BandPoint],
    bridge: bool,
    visible: std::ops::Range<usize>,
) -> Vec<(usize, usize)> {
    let end = visible.end.saturating_add(1).min(points.len());
    if visible.start >= end {
        return vec![];
    }
    let start = visible.start.saturating_sub(1);
    let mut previous = if bridge {
        (0..start).rev().find(|&i| points[i].bounds.is_some())
    } else {
        None
    };
    let mut pairs = vec![];
    for index in start..end {
        if points[index].bounds.is_none() {
            if !bridge {
                previous = None;
            }
            continue;
        }
        if let Some(p) = previous {
            if points[index].color != Color32::TRANSPARENT {
                pairs.push((p, index));
            }
        }
        previous = Some(index);
    }
    if bridge {
        // Include the right edge of a gap spanning a viewport boundary.
        if let (Some(p), Some(n)) = (
            previous,
            (end..points.len()).find(|&i| points[i].bounds.is_some()),
        ) {
            if points[n].color != Color32::TRANSPARENT {
                pairs.push((p, n));
            }
        }
    }
    pairs.retain(|&(a, b)| b >= visible.start && a < visible.end);
    pairs
}
#[derive(Clone, Copy)]
pub struct BandRenderer {
    pub bridge: bool,
}
/// A crossing is split into two triangles at the screen-space intersection
/// rather than sorting the two bound values or drawing a self-crossing quad.
pub fn band_polygons(ax: f32, bx: f32, ay: [f32; 2], by: [f32; 2]) -> Vec<Vec<Pos2>> {
    if ![ax, bx, ay[0], ay[1], by[0], by[1]]
        .iter()
        .all(|v| v.is_finite())
        || bx <= ax
    {
        return vec![];
    }
    let (d1, d2) = (ay[0] - ay[1], by[0] - by[1]);
    let a = Pos2::new(ax, ay[0]);
    let b = Pos2::new(ax, ay[1]);
    let c = Pos2::new(bx, by[0]);
    let d = Pos2::new(bx, by[1]);
    if d1 * d2 < 0.0 {
        let t = d1 / (d1 - d2);
        let at = a.lerp(c, t);
        vec![vec![a, at, b], vec![at, c, d]]
    } else {
        vec![vec![a, c, d, b]]
    }
}
impl Primitive for BandRenderer {
    fn draw(&self, painter: &Painter, view: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass != PrimitivePass::Below {
            return;
        }
        let points = view.custom_points::<BandPoint>();
        for (i, j) in band_segments(points, self.bridge, view.visible_custom_points()) {
            let (a, b) = (&points[i], &points[j]);
            let (Some(ax), Some(bx), Some(aa), Some(bb)) = (
                view.time_to_x(a.time),
                view.time_to_x(b.time),
                a.bounds,
                b.bounds,
            ) else {
                continue;
            };
            for polygon in band_polygons(
                ax,
                bx,
                aa.map(|p| view.mapping.price_to_y(p)),
                bb.map(|p| view.mapping.price_to_y(p)),
            ) {
                painter.add(Shape::convex_polygon(polygon, b.color, Stroke::NONE));
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RichContent {
    Curve {
        points: Vec<CurvePoint>,
        style: CurveStyle,
    },
    Hline(PriceLine),
    Fill {
        points: Vec<BandPoint>,
        bridge: bool,
    },
}
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedRich {
    pub key: RichKey,
    pub pane: String,
    pub name: String,
    pub content: RichContent,
}
fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}
pub fn is_curve(meta: &Value) -> bool {
    text(meta, "kind") == Some("plot")
        && CurveMode::parse(text(meta, "style").unwrap_or("line")).is_some()
}
fn visible(meta: &Value, style: &Value) -> bool {
    style.get("visible").and_then(Value::as_bool) != Some(false)
        && text(meta, "display") != Some("none")
}
fn color(user: Option<&str>, own: Option<&str>, fallback: Color32) -> Option<Color32> {
    if own == Some("na") {
        return None;
    }
    Some(
        user.and_then(parse_color)
            .or_else(|| own.and_then(parse_color))
            .unwrap_or(fallback),
    )
}
fn level<'a>(meta: &Value, data: &'a IndicatorData, plot: &str, hline: &str) -> Option<Level<'a>> {
    if let Some(id) = text(meta, plot) {
        let source = data
            .meta
            .iter()
            .find(|v| text(v, "kind") == Some("plot") && text(v, "id") == Some(id))?;
        return Some(Level::Plot(
            id.to_owned(),
            data,
            source.get("force_overlay").and_then(Value::as_bool) == Some(true),
            source.get("offset").and_then(Value::as_i64).unwrap_or(0),
        ));
    }
    let id = text(meta, hline)?;
    let p = data
        .meta
        .iter()
        .find(|v| text(v, "kind") == Some("hline") && text(v, "id") == Some(id))?
        .get("price")?
        .as_f64()
        .filter(|n| n.is_finite())?;
    Some(Level::Constant(p))
}
enum Level<'a> {
    Plot(String, &'a IndicatorData, bool, i64),
    Constant(f64),
}
impl Level<'_> {
    fn value(&self, logical: usize, times: &[i64]) -> Option<f64> {
        match self {
            Self::Plot(id, data, _, offset) => {
                let source = source_time(logical, *offset, times)?;
                data.rows.value(id, source)
            }
            Self::Constant(p) => Some(*p),
        }
    }
    fn overlay(&self) -> bool {
        matches!(self, Self::Plot(_, _, true, _))
    }
    fn offset(&self) -> i64 {
        match self {
            Self::Plot(_, _, _, offset) => *offset,
            Self::Constant(_) => 0,
        }
    }
}
fn source_time(logical: usize, offset: i64, times: &[i64]) -> Option<i64> {
    let source = usize::try_from(logical as i128 - i128::from(offset)).ok()?;
    times.get(source).copied()
}
/// Plan Pine fills at real target timestamps. Unknown future slots are pending,
/// not synthetic calendar timestamps.
pub fn plan(feed: &Feed, panes: &[(String, f32)]) -> (Vec<PlannedRich>, usize) {
    let mut out = vec![];
    let mut pending = 0;
    if !feed.loaded {
        return (out, 0);
    }
    let Some(doc) = &feed.document else {
        return (out, 0);
    };
    for (indicator_index, item) in doc.indicators.iter().enumerate() {
        if item.get("visible").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(id) = text(item, "id") else {
            continue;
        };
        let Some(data) = feed.indicators.get(id) else {
            continue;
        };
        let local = text(item, "paneId").unwrap_or("price");
        let mut color_index = 0usize;
        for meta in &data.meta {
            let Some(kind) = text(meta, "kind") else {
                continue;
            };
            if kind != "hline" && kind != "fill" && !is_curve(meta) {
                continue;
            }
            let Some(plot) = text(meta, "id") else {
                pending += 1;
                continue;
            };
            let style = item
                .get("styles")
                .and_then(|v| v.get(plot))
                .unwrap_or(&Value::Null);
            if !visible(meta, style) {
                continue;
            }
            let user = text(style, "color");
            let own = text(meta, "color");
            let mut pane = if meta.get("force_overlay").and_then(Value::as_bool) == Some(true) {
                "price"
            } else {
                local
            };
            let content = if is_curve(meta) {
                let mode = CurveMode::parse(text(meta, "style").unwrap_or("line")).unwrap();
                let line_style = match text(style, "lineStyle").unwrap_or("solid") {
                    "solid" => LineStyle::Solid,
                    "dashed" => LineStyle::Dashed,
                    "dotted" => LineStyle::Dotted,
                    _ => {
                        pending += 1;
                        continue;
                    }
                };
                if !data.rows.plots.contains_key(plot) {
                    continue;
                }
                let fallback = crate::series_view::palette(indicator_index + color_index);
                if user.and_then(parse_color).is_none()
                    && own.and_then(parse_color).is_none()
                    && own != Some("na")
                {
                    color_index += 1;
                }
                let legend_color = color(user, own, fallback).unwrap_or(Color32::TRANSPARENT);
                let dynamic = meta.get("dynamic").and_then(Value::as_bool) == Some(true);
                let invert = meta.get("invert").and_then(Value::as_bool) == Some(true);
                let stack = stack_source(data, meta, item.get("styles").unwrap_or(&Value::Null));
                let (rows, future_clipped) = plot_rows(feed, meta);
                if future_clipped {
                    pending += 1;
                }
                let points = rows
                    .into_iter()
                    .filter_map(|row| {
                        let time = DateTime::from_timestamp_millis(row.target_time)?;
                        let raw = if dynamic {
                            data.color(plot, row.source_time)
                        } else {
                            None
                        };
                        let script = raw
                            .and_then(|v| {
                                if v.is_array() {
                                    v.get(0).and_then(Value::as_str)
                                } else {
                                    v.as_str()
                                }
                            })
                            .or(own);
                        let line = color(user, script, fallback).unwrap_or(Color32::TRANSPARENT);
                        let rgba = line.to_srgba_unmultiplied();
                        // Original theme.withAlpha rewrites hex to .25, but keeps rgba colors from
                        // PyneCore's #RRGGBBAA intact (and preserves explicit na transparency).
                        let fill = if mode == CurveMode::AreaBr
                            && line != Color32::TRANSPARENT
                            && (user.is_some() || script.is_none_or(|s| s.len() != 9))
                        {
                            Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], 64)
                        } else {
                            line
                        };
                        Some(CurvePoint {
                            time,
                            logical: row.logical,
                            value: plotted_value(data, plot, row.source_time, stack, invert),
                            color: line,
                            fill_color: fill,
                        })
                    })
                    .collect();
                let raw_width = style
                    .get("lineWidth")
                    .or_else(|| meta.get("linewidth"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.);
                let width = raw_width.clamp(0.5, 8.) as f32;
                let precision = meta
                    .get("precision")
                    .and_then(Value::as_u64)
                    .map(|x| x.min(16) as usize)
                    .or_else(|| {
                        (text(meta, "format") == Some("percent") && pane == "price")
                            .then(|| {
                                feed.price_format
                                    .as_ref()
                                    .map(|f| f.precision.min(12) as usize)
                            })
                            .flatten()
                    });
                RichContent::Curve {
                    points,
                    style: CurveStyle {
                        mode,
                        behind_chart: data.behind_chart && pane == "price",
                        width,
                        marker_radius: mode.marker_radius(raw_width),
                        line_style,
                        precision,
                        value_format: match text(meta, "format") {
                            Some("percent") => StudyFormat::Percent,
                            Some("volume") => StudyFormat::Volume,
                            _ => precision.map_or(StudyFormat::Price, StudyFormat::Fixed),
                        },
                        trackprice: meta.get("trackprice").and_then(Value::as_bool) == Some(true),
                        future_clipped,
                        stacked: stack.is_some(),
                        abs_volume: invert && text(meta, "format") == Some("volume"),
                        histbase: meta.get("histbase").and_then(Value::as_f64).unwrap_or(0.),
                        legend_color,
                    },
                }
            } else if kind == "hline" {
                if own == Some("na") {
                    continue;
                }
                let Some(price) = meta
                    .get("price")
                    .and_then(Value::as_f64)
                    .filter(|p| p.is_finite())
                else {
                    pending += 1;
                    continue;
                };
                let line_style = match text(style, "lineStyle")
                    .or_else(|| text(meta, "linestyle"))
                    .unwrap_or("solid")
                {
                    "solid" => LineStyle::Solid,
                    "dashed" => LineStyle::Dashed,
                    "dotted" => LineStyle::Dotted,
                    _ => {
                        pending += 1;
                        continue;
                    }
                };
                let width = style
                    .get("lineWidth")
                    .or_else(|| meta.get("linewidth"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.)
                    .clamp(0.5, 8.) as f32;
                let Some(color) = color(user, own, Color32::GRAY) else {
                    continue;
                };
                RichContent::Hline(
                    PriceLine::new(price, color)
                        .with_style(line_style)
                        .with_width(width)
                        .with_axis_label(false),
                )
            } else {
                let (Some(a), Some(b)) = (
                    level(meta, data, "plot1", "hline1"),
                    level(meta, data, "plot2", "hline2"),
                ) else {
                    pending += 1;
                    continue;
                };
                if a.overlay() || b.overlay() {
                    pane = "price";
                }
                let hlines = matches!(a, Level::Constant(_)) && matches!(b, Level::Constant(_));
                let has_plots = data
                    .meta
                    .iter()
                    .any(|m| matches!(text(m, "kind"), Some("plot" | "candle" | "bar")));
                let computed = data.meta.iter().any(|m| {
                    let Some(id) = text(m, "id") else {
                        return false;
                    };
                    let value_key = match text(m, "kind") {
                        Some("plot") => id.to_owned(),
                        Some("candle" | "bar") => format!("{id} (close)"),
                        _ => return false,
                    };
                    data.rows
                        .plots
                        .get(&value_key)
                        .is_some_and(|p| p.values().any(Option::is_some))
                });
                let ready = !hlines || !has_plots || computed;
                let dynamic = meta.get("dynamic").and_then(Value::as_bool) == Some(true);
                let times = feed.bars().map(|b| b.time).collect::<Vec<_>>();
                // Unlike plot(), the original fill() calls seriesOutput with a
                // TARGET logical index: show_last applies to target rows, and
                // the plot boundaries' own show_last never limits their raw values.
                let first = meta
                    .get("show_last")
                    .and_then(Value::as_i64)
                    .map(|n| (times.len() as i128 - i128::from(n)).max(0))
                    .unwrap_or(0);
                let future = a.offset().max(b.offset()).max(0);
                if future > 0 && first < times.len() as i128 + i128::from(future) {
                    pending += 1;
                }
                let first = first.min(times.len() as i128) as usize;
                let color_offset = if a.offset() == b.offset() {
                    a.offset()
                } else {
                    0
                };
                let points = times
                    .iter()
                    .enumerate()
                    .skip(first)
                    .filter_map(|(logical, &target)| {
                        let time = DateTime::from_timestamp_millis(target)?;
                        let raw = if dynamic {
                            source_time(logical, color_offset, &times)
                                .and_then(|source| data.color(plot, source))
                        } else {
                            None
                        };
                        let own = raw
                            .and_then(|v| {
                                if v.is_array() {
                                    v.get(2).and_then(Value::as_str)
                                } else {
                                    v.as_str()
                                }
                            })
                            .or(own);
                        let fill = color(user, own, Color32::TRANSPARENT);
                        let bounds = if ready && fill.is_some() {
                            a.value(logical, &times)
                                .zip(b.value(logical, &times))
                                .map(|(a, b)| [a, b])
                        } else {
                            None
                        };
                        Some(BandPoint {
                            time,
                            bounds,
                            color: fill.unwrap_or(Color32::TRANSPARENT),
                        })
                    })
                    .collect();
                RichContent::Fill {
                    points,
                    bridge: meta.get("fillgaps").and_then(Value::as_bool) == Some(true),
                }
            };
            if pane != "price" && !panes.iter().any(|(p, _)| p == pane) {
                continue;
            }
            if pane == "price" && data.no_scale {
                pending += 1;
                continue;
            }
            let mut name = text(meta, "title")
                .or_else(|| text(item, "name"))
                .unwrap_or(plot)
                .to_owned();
            if matches!(&content, RichContent::Curve { style, .. } if style.stacked) {
                name.push_str(" (stacked total)");
            }
            out.push(PlannedRich {
                key: (id.into(), plot.into()),
                pane: pane.into(),
                name,
                content,
            });
        }
    }
    (out, pending)
}

enum Mounted {
    Hline {
        series: Option<SeriesId>,
        line: PriceLineId,
    },
    Fill(SeriesId),
    Curve(SeriesId),
}
struct Entry {
    plan: PlannedRich,
    mounted: Mounted,
    scale: SeriesScale,
}
#[derive(Default)]
pub struct RichView {
    entries: BTreeMap<RichKey, Entry>,
}
impl RichView {
    pub fn count(&self) -> usize {
        self.entries.len()
    }
    pub fn curve_series(&self, id: &str, plot: &str) -> Option<SeriesId> {
        match self.entries.get(&(id.into(), plot.into()))?.mounted {
            Mounted::Curve(id) => Some(id),
            _ => None,
        }
    }
    pub fn fill_series(&self, id: &str, plot: &str) -> Option<SeriesId> {
        match self.entries.get(&(id.into(), plot.into()))?.mounted {
            Mounted::Fill(id) => Some(id),
            _ => None,
        }
    }
    pub fn line(&self, id: &str, plot: &str) -> Option<PriceLineId> {
        match self.entries.get(&(id.into(), plot.into()))?.mounted {
            Mounted::Hline { line, .. } => Some(line),
            _ => None,
        }
    }
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        feed: &Feed,
        plans: Vec<PlannedRich>,
        panes: &BTreeMap<String, PaneId>,
        main_scale: SeriesScale,
    ) -> usize {
        let mut failed = 0;
        let active = plans.iter().map(|p| p.key.clone()).collect::<BTreeSet<_>>();
        let remove = self
            .entries
            .keys()
            .filter(|k| !active.contains(*k))
            .cloned()
            .collect::<Vec<_>>();
        for key in remove {
            self.remove(chart, &key);
        }
        for plan in plans {
            let pane = panes.get(&plan.pane).copied().unwrap_or(PaneId::MAIN);
            let scale = if pane == PaneId::MAIN {
                main_scale
            } else {
                SeriesScale::Right
            };
            if let Some(entry) = self.entries.get_mut(&plan.key) {
                if entry.plan.pane == plan.pane
                    && entry.scale == scale
                    && entry.plan.name == plan.name
                {
                    match (&entry.mounted, &entry.plan.content, &plan.content) {
                        (
                            Mounted::Curve(id),
                            RichContent::Curve {
                                style: old,
                                points: old_points,
                            },
                            RichContent::Curve { points, style },
                        ) if old == style => {
                            if chart.indicators().any(|(n, _)| n == *id)
                                && (entry.plan.content == plan.content
                                    || chart.set_custom_data(*id, points.clone()))
                            {
                                if hide_curve_tag(old_points, style)
                                    != hide_curve_tag(points, style)
                                {
                                    update_curve_tag(chart, *id, points, style);
                                }
                                entry.plan = plan;
                                continue;
                            }
                        }
                        (
                            Mounted::Fill(id),
                            RichContent::Fill { bridge: old, .. },
                            RichContent::Fill { points, bridge },
                        ) if old == bridge => {
                            if chart.indicators().any(|(n, _)| n == *id)
                                && (entry.plan.content == plan.content
                                    || chart.set_custom_data(*id, points.clone()))
                            {
                                entry.plan = plan;
                                continue;
                            }
                        }
                        (Mounted::Hline { series, line }, _, RichContent::Hline(value))
                            if entry.plan.content == plan.content =>
                        {
                            if let Some(id) = series {
                                chart.set_data(*id, constant_bars(feed, value.price));
                            }
                            if chart.price_line(*line).is_some() {
                                entry.plan = plan;
                                continue;
                            }
                        }
                        _ => {}
                    }
                }
                self.remove(chart, &plan.key);
            }
            let mounted = match &plan.content {
                RichContent::Curve { points, style } => {
                    let id = chart.add_custom_data_series::<CurvePoint>(
                        plan.name.clone(),
                        |study| {
                            study
                                .with_overlay(true)
                                .with_color(style.legend_color)
                                .with_scale(StudyScale::Shared(scale))
                                .with_value_format(style.value_format)
                        },
                        CurveRenderer(style.clone()),
                    );
                    if !chart.move_series_to_pane(id, pane)
                        || !chart.set_custom_data(id, points.clone())
                    {
                        chart.remove_series(id);
                        failed += 1;
                        continue;
                    }
                    chart.set_indicator_user_edit_enabled(id, false);
                    update_curve_tag(chart, id, points, style);
                    if style.abs_volume
                        && !chart.set_indicator_formatter(
                            id,
                            Some(std::sync::Arc::new(
                                egui_charts::scales::CustomPriceFormatter::new(|v| {
                                    StudyFormat::Volume.format(v.abs(), None)
                                }),
                            )),
                        )
                    {
                        chart.remove_series(id);
                        failed += 1;
                        continue;
                    }
                    Mounted::Curve(id)
                }
                RichContent::Hline(line) => {
                    let series = if pane == PaneId::MAIN {
                        None
                    } else {
                        let mut options = SeriesOptions {
                            name: plan.name.clone(),
                            color: Color32::TRANSPARENT,
                            scale,
                            ..Default::default()
                        };
                        options.style.last_value_visible = false;
                        options.style.price_line_visible = false;
                        let id = chart.add_series(options);
                        if !chart.move_series_to_pane(id, pane) {
                            chart.remove_series(id);
                            failed += 1;
                            continue;
                        }
                        chart.set_data(id, constant_bars(feed, line.price));
                        Some(id)
                    };
                    let Some(line) =
                        chart.add_price_line(series.unwrap_or(SeriesId::MAIN), line.clone())
                    else {
                        if let Some(id) = series {
                            chart.remove_series(id);
                        }
                        failed += 1;
                        continue;
                    };
                    Mounted::Hline { series, line }
                }
                RichContent::Fill { points, bridge } => {
                    let id = chart.add_custom_data_series::<BandPoint>(
                        plan.name.clone(),
                        |study| {
                            study
                                .with_overlay(true)
                                .with_color(Color32::TRANSPARENT)
                                .with_scale(StudyScale::Shared(scale))
                        },
                        BandRenderer { bridge: *bridge },
                    );
                    if !chart.move_series_to_pane(id, pane) {
                        chart.remove_series(id);
                        failed += 1;
                        continue;
                    }
                    chart.set_indicator_user_edit_enabled(id, false);
                    if let Some(study) = chart.indicator_mut(id) {
                        let mut settings = study.settings();
                        settings.show_legend_values = false;
                        settings.untagged_plots = vec![0];
                        let _ = study.apply_settings(&[], settings);
                    }
                    if !chart.set_custom_data(id, points.clone()) {
                        chart.remove_series(id);
                        failed += 1;
                        continue;
                    }
                    Mounted::Fill(id)
                }
            };
            self.entries.insert(
                plan.key.clone(),
                Entry {
                    plan,
                    mounted,
                    scale,
                },
            );
        }
        failed
    }
    fn remove(&mut self, chart: &mut Chart, key: &RichKey) {
        if let Some(entry) = self.entries.remove(key) {
            match entry.mounted {
                Mounted::Hline { series, line } => {
                    chart.remove_price_line(line);
                    if let Some(id) = series {
                        chart.remove_series(id);
                    }
                }
                Mounted::Fill(id) | Mounted::Curve(id) => {
                    chart.remove_series(id);
                }
            }
        }
    }
}
fn constant_bars(feed: &Feed, price: f64) -> Vec<Bar> {
    feed.bars()
        .filter_map(|b| {
            DateTime::from_timestamp_millis(b.time)
                .map(|time| Bar::new(time, price, price, price, price, 0.0))
        })
        .collect()
}

fn hide_curve_tag(points: &[CurvePoint], style: &CurveStyle) -> bool {
    style.future_clipped
        || style.stacked
        || points
            .last()
            .is_none_or(|p| p.value.is_none() || p.color == Color32::TRANSPARENT)
}
fn update_curve_tag(chart: &mut Chart, id: SeriesId, points: &[CurvePoint], style: &CurveStyle) {
    let hide = hide_curve_tag(points, style);
    if let Some(study) = chart.indicator_mut(id) {
        let mut settings = study.settings();
        let wanted = if hide { vec![0] } else { vec![] };
        // The custom renderer paints trackprice at the actual shifted terminal.
        // The native study's price line reads the last main bar instead.
        let track = vec![];
        let precision = if style.value_format == StudyFormat::Volume {
            None
        } else {
            style.precision
        };
        if settings.untagged_plots != wanted
            || settings.price_line_plots != track
            || settings.precision != precision
        {
            settings.untagged_plots = wanted;
            settings.price_line_plots = track;
            settings.precision = precision;
            let _ = study.apply_settings(&[], settings);
        }
    }
}
