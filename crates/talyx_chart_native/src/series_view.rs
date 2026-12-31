//! Native presentation adapter for supported backend-computed line plots and comparisons.
use crate::{
    feed::Feed,
    rich_view::{RichView, plan as rich_plan},
    series::{IndicatorData, RowData},
};
use eframe::egui::Color32;
use egui_charts::{
    ChartType,
    model::{AreaStyle, Bar, BarColors, LinePlotStyle, LineStyle, SeriesScale},
    scales::{DefaultPriceFormatter, PriceScaleMode},
    widget::{Chart, PaneId, SeriesId, SeriesOptions},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Indicator(String, String),
    Comparison(String),
}

struct PlannedSeries {
    key: Key,
    pane: String,
    options: SeriesOptions,
    precision: Option<u32>,
    bars: Vec<Bar>,
}

#[derive(Default)]
pub struct ExternalView {
    series: BTreeMap<Key, (SeriesId, SeriesOptions, String, Option<u32>)>,
    panes: BTreeMap<String, PaneId>,
    pub pending_outputs: usize,
    last_revision: Option<u64>,
    pub rich: RichView,
}
impl ExternalView {
    pub fn pane(&self, name: &str) -> Option<PaneId> {
        if name == "price" {
            Some(PaneId::MAIN)
        } else {
            self.panes.get(name).copied()
        }
    }
    pub fn count(&self) -> usize {
        self.series.len() + self.rich.count()
    }
    pub fn sync(&mut self, chart: &mut Chart, feed: &Feed) {
        let mut desired = Vec::new();
        let document_changed = self.last_revision != feed.revision || !feed.loaded;
        self.last_revision = if feed.loaded { feed.revision } else { None };
        let mut pane_order = Vec::new();
        let mut pending = 0;
        let mut rich_scale = SeriesScale::Right;
        if feed.loaded
            && let Some(doc) = &feed.document
        {
            let scale_mode = doc.display.pointer("/scale/mode").and_then(Value::as_str);
            let main_scale =
                if doc.display.pointer("/scale/side").and_then(Value::as_str) == Some("left") {
                    SeriesScale::Left
                } else {
                    SeriesScale::Right
                };
            rich_scale = main_scale;
            if document_changed {
                chart.set_series_scale(SeriesId::MAIN, main_scale);
                chart.price_scale_mut().options_mut().mode = match scale_mode {
                    Some("percent") => PriceScaleMode::Percentage,
                    Some("log") => PriceScaleMode::Logarithmic,
                    Some("indexed") => PriceScaleMode::IndexedTo100,
                    _ => PriceScaleMode::Normal,
                };
                chart.price_scale_mut().options_mut().invert_scale = doc
                    .display
                    .pointer("/scale/invert")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            }
            for pane in &doc.panes {
                let Some(id) = str_at(pane, "id") else {
                    continue;
                };
                if !pane
                    .get("collapsed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    let factor = pane.get("height").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                    pane_order.push((id.to_owned(), factor));
                }
            }
            for (index, item) in doc.indicators.iter().enumerate() {
                let Some(id) = str_at(item, "id") else {
                    continue;
                };
                if !item.get("visible").and_then(Value::as_bool).unwrap_or(true) {
                    continue;
                }
                let Some(data) = feed.indicators.get(id) else {
                    continue;
                };
                if data.rich_outputs_pending {
                    pending += 1;
                }
                let mut missing_colors = 0;
                for meta in &data.meta {
                    let Some(plot) = str_at(meta, "id") else {
                        continue;
                    };
                    if matches!(str_at(meta, "kind"), Some("hline" | "fill")) {
                        continue;
                    }
                    let style = item
                        .get("styles")
                        .and_then(|v| v.get(plot))
                        .unwrap_or(&Value::Null);
                    if style.get("visible").and_then(Value::as_bool) == Some(false)
                        || str_at(meta, "display") == Some("none")
                    {
                        continue;
                    }
                    let pane = if meta
                        .get("force_overlay")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        "price"
                    } else {
                        str_at(item, "paneId").unwrap_or("price")
                    };
                    if pane != "price" && !pane_order.iter().any(|(id, _)| id == pane) {
                        continue;
                    }
                    let kind = match str_at(meta, "style").unwrap_or("line") {
                        "line" => Some(ChartType::Line),
                        "stepline" => Some(ChartType::StepLine),
                        "histogram" | "columns" => Some(ChartType::Columns),
                        "area" => Some(ChartType::Area),
                        _ => None,
                    };
                    let dynamic = meta
                        .get("dynamic")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let line_style = match str_at(style, "lineStyle").unwrap_or("solid") {
                        "solid" => Some(LineStyle::Solid),
                        "dashed" => Some(LineStyle::Dashed),
                        "dotted" => Some(LineStyle::Dotted),
                        _ => None,
                    };
                    // Native support is deliberately limited to plot shapes that have direct
                    // corresponding geometry. Dynamic area fill / broken line semantics,
                    // offsets, stacked columns, special output formats and own-scale placement
                    // remain pending rather than silently translated as an ordinary line.
                    if str_at(meta, "kind") != Some("plot")
                        || kind.is_none()
                        || line_style.is_none()
                        || (kind == Some(ChartType::Area) && dynamic)
                        || meta.get("offset").and_then(Value::as_i64).unwrap_or(0) != 0
                        || meta
                            .get("show_last")
                            .and_then(Value::as_i64)
                            .is_some_and(|n| n > 0)
                        || meta.get("stackWith").is_some_and(|v| !v.is_null())
                        || matches!(str_at(meta, "format"), Some("volume" | "percent"))
                        || data.no_scale && pane == "price"
                    {
                        pending += 1;
                        continue;
                    }
                    if !data.rows.plots.contains_key(plot) {
                        continue;
                    }
                    let kind = kind.unwrap();
                    let user = str_at(style, "color");
                    let script = str_at(meta, "color");
                    let fallback = palette(index + missing_colors);
                    if user.and_then(parse_color).is_none()
                        && script.and_then(parse_color).is_none()
                        && script != Some("na")
                    {
                        missing_colors += 1;
                    }
                    let color = plot_color(user, script, fallback);
                    let name = str_at(meta, "title")
                        .or_else(|| str_at(item, "name"))
                        .unwrap_or(plot);
                    let width = style
                        .get("lineWidth")
                        .or_else(|| meta.get("linewidth"))
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0)
                        .clamp(0.5, 8.) as f32;
                    let precision = meta
                        .get("precision")
                        .and_then(Value::as_u64)
                        .and_then(|v| u32::try_from(v).ok());
                    let mut line = LinePlotStyle::default();
                    line.color = color;
                    line.width = width;
                    line.style = line_style.unwrap();
                    let mut options = SeriesOptions {
                        name: name.into(),
                        color,
                        width,
                        chart_type: kind,
                        up_color: color,
                        down_color: color,
                        scale: if pane == "price" {
                            main_scale
                        } else {
                            SeriesScale::Right
                        },
                        ..Default::default()
                    };
                    match kind {
                        ChartType::Columns => {
                            options.columns_base =
                                Some(meta.get("histbase").and_then(Value::as_f64).unwrap_or(0.))
                        }
                        ChartType::Area => {
                            let mut area = AreaStyle::default();
                            area.line = line;
                            area.top_fill = color;
                            area.bottom_fill = Color32::TRANSPARENT;
                            options.area_style = Some(area);
                        }
                        _ => options.line_style = Some(line),
                    }
                    let bars = indicator_bars(feed, data, plot, dynamic, user, script, fallback);
                    desired.push(PlannedSeries {
                        key: Key::Indicator(id.into(), plot.into()),
                        pane: pane.into(),
                        precision,
                        options,
                        bars,
                    });
                }
            }
            for (index, item) in doc.comparisons.iter().enumerate() {
                let Some(id) = str_at(item, "id") else {
                    continue;
                };
                if !item.get("visible").and_then(Value::as_bool).unwrap_or(true) {
                    continue;
                }
                let Some(data) = feed.comparisons.get(id) else {
                    continue;
                };
                let Some(scale) = str_at(item, "scale") else {
                    pending += 1;
                    continue;
                };
                let scale = match scale {
                    "new_left" => SeriesScale::Left,
                    "new_right" => SeriesScale::Right,
                    "same_percent" => main_scale,
                    _ => {
                        pending += 1;
                        continue;
                    }
                };
                let color = str_at(item, "color")
                    .and_then(parse_color)
                    .unwrap_or(palette(index + 3));
                let symbol = item
                    .pointer("/instrument/displaySymbol")
                    .or_else(|| item.pointer("/instrument/symbol"))
                    .and_then(Value::as_str)
                    .unwrap_or(id);
                desired.push(PlannedSeries {
                    key: Key::Comparison(id.into()),
                    pane: "price".into(),
                    precision: data.price_format.as_ref().map(|f| f.precision),
                    options: SeriesOptions {
                        name: symbol.into(),
                        color,
                        scale,
                        chart_type: ChartType::Line,
                        ..Default::default()
                    },
                    bars: values_to_bars(feed, &data.rows, "value"),
                });
            }
        }
        let (rich, rich_pending) = rich_plan(feed, &pane_order);
        self.pending_outputs = pending + rich_pending;
        let active = desired
            .iter()
            .map(|s| s.key.clone())
            .collect::<BTreeSet<_>>();
        self.series.retain(|key, (id, _, _, _)| {
            if active.contains(key) {
                true
            } else {
                chart.remove_series(*id);
                false
            }
        });
        let used = desired
            .iter()
            .filter(|s| s.pane != "price")
            .map(|s| s.pane.clone())
            .chain(
                rich.iter()
                    .filter(|p| p.pane != "price")
                    .map(|p| p.pane.clone()),
            )
            .collect::<BTreeSet<_>>();
        // Create stable native panes in document order, preserve them across indicator value updates.
        for (pane, factor) in &pane_order {
            if pane == "price" {
                if document_changed {
                    chart.set_pane_stretch_factor(PaneId::MAIN, *factor);
                }
            } else if used.contains(pane) && !self.panes.contains_key(pane) {
                let native = chart.add_pane();
                chart.set_preserve_empty_pane(native, true);
                chart.set_pane_stretch_factor(native, *factor);
                self.panes.insert(pane.clone(), native);
            }
        }
        for s in desired {
            let (id, old_options, old_pane, old_precision) =
                self.series.entry(s.key).or_insert_with(|| {
                    let id = chart.add_series(s.options.clone());
                    (id, s.options.clone(), String::new(), None)
                });
            if *old_options != s.options {
                chart.set_series_options(*id, s.options.clone());
                *old_options = s.options;
            }
            if *old_pane != s.pane {
                let target = self.panes.get(&s.pane).copied().unwrap_or(PaneId::MAIN);
                chart.move_series_to_pane(*id, target);
                *old_pane = s.pane;
            }
            if *old_precision != s.precision {
                chart.set_series_formatter(
                    *id,
                    s.precision.map(|p| {
                        Arc::new(DefaultPriceFormatter::with_precision(p.min(16) as usize))
                            as Arc<dyn egui_charts::scales::PriceFormatter>
                    }),
                );
                *old_precision = s.precision;
            }
            chart.set_data(*id, s.bars);
        }
        self.pending_outputs += self.rich.sync(chart, feed, rich, &self.panes, rich_scale);
        if document_changed {
            let mut at = 1;
            for (name, factor) in &pane_order {
                if let Some(pane) = self.panes.get(name).copied() {
                    chart.move_pane(pane, at);
                    chart.set_pane_stretch_factor(pane, *factor);
                    at += 1;
                }
            }
        }
        self.panes.retain(|name, id| {
            if used.contains(name) {
                true
            } else {
                chart.remove_pane(*id);
                false
            }
        });
    }
}
fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}
fn values_to_bars(feed: &Feed, data: &RowData, plot: &str) -> Vec<Bar> {
    feed.bars()
        .filter_map(|bar| {
            let time = chrono::DateTime::from_timestamp_millis(bar.time)?;
            let rendered = match data.value(plot, bar.time) {
                Some(value) => Bar::new(time, value, value, value, value, 0.0),
                None => Bar::whitespace(time),
            };
            Some(rendered)
        })
        .collect()
}
// Pine's explicit na color hides the geometry while retaining its value and time
// (and therefore scale participation); a null/missing row inherits the script color.
// A user color override cannot make a script's na color visible.
fn plot_color(user: Option<&str>, script: Option<&str>, fallback: Color32) -> Color32 {
    if script == Some("na") {
        return Color32::TRANSPARENT;
    }
    user.and_then(parse_color)
        .or_else(|| script.and_then(parse_color))
        .unwrap_or(fallback)
}
fn indicator_bars(
    feed: &Feed,
    data: &IndicatorData,
    plot: &str,
    dynamic: bool,
    user: Option<&str>,
    script: Option<&str>,
    fallback: Color32,
) -> Vec<Bar> {
    let mut bars = values_to_bars(feed, &data.rows, plot);
    if !dynamic {
        return bars;
    }
    for bar in &mut bars {
        if bar.is_whitespace() {
            continue;
        }
        let raw = data.color(plot, bar.time.timestamp_millis());
        let own = raw
            .and_then(|value| {
                if value.is_array() {
                    value.get(0).and_then(Value::as_str)
                } else {
                    value.as_str()
                }
            })
            .or(script);
        let mut colors = BarColors::default();
        colors.color = Some(plot_color(user, own, fallback));
        bar.colors = Some(Box::new(colors));
    }
    bars
}
pub(crate) fn parse_color(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if !matches!(h.len(), 6 | 8) || !h.is_ascii() {
        return None;
    }
    let part = |offset| u8::from_str_radix(&h[offset..offset + 2], 16).ok();
    Some(Color32::from_rgba_unmultiplied(
        part(0)?,
        part(2)?,
        part(4)?,
        if h.len() == 8 { part(6)? } else { 255 },
    ))
}
fn palette(i: usize) -> Color32 {
    const RGB: [[u8; 3]; 5] = [
        [74, 170, 250],
        [245, 178, 60],
        [157, 116, 253],
        [67, 209, 176],
        [244, 117, 146],
    ];
    let [r, g, b] = RGB[i % RGB.len()];
    Color32::from_rgb(r, g, b)
}
