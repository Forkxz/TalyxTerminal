//! Native presentation adapter for supported backend-computed line plots and comparisons.
use crate::{
    color_view::{ColorView, is_color},
    feed::Feed,
    marker_view::{Anchor, MarkerView, is_marker},
    ohlc_view::{is_ohlc, plan as ohlc_plan},
    rich_view::{RichView, is_curve, plan as rich_plan},
    script_drawings::{ScriptDrawingsView, ScriptTarget},
    series::{IndicatorData, RowData, plot_rows, plotted_value, stack_source},
};
use eframe::egui::Color32;
use egui_charts::{
    ChartType,
    model::{Bar, BarColors, SeriesDisplayFormat, SeriesFormat, SeriesScale},
    scales::{CustomPriceFormatter, DefaultPriceFormatter, PriceScaleMode, StudyFormat},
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeriesFormatter {
    Decimal(u32),
    AbsVolume,
}
impl SeriesFormatter {
    fn formatter(self) -> Arc<dyn egui_charts::scales::PriceFormatter> {
        match self {
            Self::Decimal(p) => Arc::new(DefaultPriceFormatter::with_precision(p.min(16) as usize)),
            Self::AbsVolume => Arc::new(CustomPriceFormatter::new(|v| {
                StudyFormat::Volume.format(v.abs(), None)
            })),
        }
    }
}

struct PlannedSeries {
    key: Key,
    pane: String,
    options: SeriesOptions,
    formatter: Option<SeriesFormatter>,
    stack_peer: Option<Key>,
    main_layer: Option<bool>, // OHLC overlay behind/on top of chart bars
    bars: Vec<Bar>,
}

#[derive(Default)]
pub struct ExternalView {
    series: BTreeMap<Key, (SeriesId, SeriesOptions, String, Option<SeriesFormatter>)>,
    panes: BTreeMap<String, PaneId>,
    pub pending_outputs: usize,
    last_revision: Option<u64>,
    pub rich: RichView,
    pub markers: MarkerView,
    pub colors: ColorView,
    pub scripts: ScriptDrawingsView,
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
        self.series.len()
            + self.rich.count()
            + self.markers.output_count
            + self.colors.output_count
            + self.scripts.count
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
                    if matches!(str_at(meta, "kind"), Some("hline" | "fill"))
                        || is_curve(meta)
                        || is_marker(meta)
                        || is_color(meta)
                    {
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
                    if is_ohlc(meta) {
                        // Web shown() only includes pane/all or an unspecified display.
                        if !matches!(str_at(meta, "display"), None | Some("all" | "pane")) {
                            continue;
                        }
                        if data.no_scale && pane == "price" {
                            pending += 1;
                            continue;
                        }
                        let user = str_at(style, "color");
                        let script = str_at(meta, "color");
                        let fallback = palette(index + missing_colors);
                        if user.and_then(parse_color).is_none()
                            && script.and_then(parse_color).is_none()
                        {
                            missing_colors += 1;
                        }
                        let plan = ohlc_plan(feed, data, meta, user, fallback);
                        pending += usize::from(plan.pending);
                        let candle = str_at(meta, "kind") == Some("candle");
                        let mut options = SeriesOptions {
                            name: str_at(meta, "title").unwrap_or(plot).into(),
                            chart_type: if candle {
                                ChartType::Candles
                            } else {
                                ChartType::Bars
                            },
                            color: plan.legend_color,
                            up_color: plan.legend_color,
                            down_color: plan.legend_color,
                            candle_border_width: if candle { 1. } else { 0. },
                            scale: if pane == "price" {
                                main_scale
                            } else {
                                SeriesScale::Right
                            },
                            ..Default::default()
                        };
                        options.style.price_line_visible = false;
                        options.style.last_value_visible = plan.terminal_label
                            && doc
                                .display
                                .pointer("/scales/indicatorLabels")
                                .and_then(Value::as_bool)
                                != Some(false);
                        let precision = meta
                            .get("precision")
                            .and_then(Value::as_u64)
                            .and_then(|v| u32::try_from(v).ok())
                            .or_else(|| {
                                if pane == "price" {
                                    feed.price_format.as_ref().map(|f| f.precision)
                                } else {
                                    None
                                }
                            });
                        let mut formatter = precision.map(SeriesFormatter::Decimal);
                        if let Some(kind) = match str_at(meta, "format") {
                            Some("volume") => Some(SeriesFormat::Volume),
                            Some("percent") => Some(SeriesFormat::Percentage),
                            _ => None,
                        } {
                            let mut format = SeriesDisplayFormat::default();
                            format.kind = kind;
                            format.precision = if kind == SeriesFormat::Volume {
                                2
                            } else {
                                precision.unwrap_or(2).min(12) as u8
                            };
                            format.min_move = 10f64.powi(-i32::from(format.precision));
                            options.style.display_format = Some(format);
                            formatter = None;
                        }
                        desired.push(PlannedSeries {
                            key: Key::Indicator(id.into(), plot.into()),
                            pane: pane.into(),
                            options,
                            formatter,
                            stack_peer: None,
                            main_layer: (pane == "price").then_some(data.behind_chart),
                            bars: plan.bars,
                        });
                        continue;
                    }
                    let columns = matches!(str_at(meta, "style"), Some("histogram" | "columns"));
                    let dynamic = meta
                        .get("dynamic")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    // Curves are handled by the native custom-data renderer, including
                    // explicit gaps, steps and area. Only direct columns are left here.
                    // The raw peer value is applied once at the source row.
                    // Special no-scale remains pending.
                    if str_at(meta, "kind") != Some("plot")
                        || !columns
                        || data.no_scale && pane == "price"
                    {
                        pending += 1;
                        continue;
                    }
                    if !data.rows.plots.contains_key(plot) {
                        continue;
                    }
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
                    let mut options = SeriesOptions {
                        name: name.into(),
                        color,
                        width,
                        chart_type: ChartType::Columns,
                        up_color: color,
                        down_color: color,
                        scale: if pane == "price" {
                            main_scale
                        } else {
                            SeriesScale::Right
                        },
                        columns_base: Some(
                            meta.get("histbase").and_then(Value::as_f64).unwrap_or(0.),
                        ),
                        ..Default::default()
                    };
                    let stack =
                        stack_source(data, meta, item.get("styles").unwrap_or(&Value::Null));
                    let invert = meta.get("invert").and_then(Value::as_bool) == Some(true);
                    let (bars, future_clipped) = indicator_bars(
                        feed, data, meta, plot, stack, invert, dynamic, user, script, fallback,
                    );
                    if future_clipped {
                        pending += 1;
                    }
                    let show_terminal = !future_clipped
                        && bars.last().is_some_and(|b| {
                            !b.is_whitespace()
                                && b.colors.as_ref().and_then(|c| c.color).unwrap_or(color)
                                    != Color32::TRANSPARENT
                        });
                    options.style.last_value_visible = show_terminal && stack.is_none();
                    // The widget legend reads rendered prices, whereas the original
                    // React legend reads raw values. Do not mislabel the sum as its
                    // raw contribution until raw-value legend parity exists.
                    if stack.is_some() {
                        options.name.push_str(" (stacked total)");
                    }
                    options.style.price_line_visible = show_terminal
                        && meta.get("trackprice").and_then(Value::as_bool) == Some(true);
                    let mut formatter = precision.map(SeriesFormatter::Decimal);
                    if let Some(kind) = match str_at(meta, "format") {
                        Some("volume") => Some(SeriesFormat::Volume),
                        Some("percent") => Some(SeriesFormat::Percentage),
                        _ => None,
                    } {
                        let mut format = SeriesDisplayFormat::default();
                        format.kind = kind;
                        // Native signed compact volume uses K/M/B; the original range-sensitive
                        // decimal precision is intentionally not claimed as pixel parity.
                        format.precision = if kind == SeriesFormat::Volume {
                            2
                        } else {
                            precision
                                .or_else(|| {
                                    (pane == "price")
                                        .then(|| feed.price_format.as_ref().map(|f| f.precision))
                                        .flatten()
                                })
                                .unwrap_or(2)
                                .min(12) as u8
                        };
                        format.min_move = 10f64.powi(-i32::from(format.precision));
                        options.style.display_format = Some(format);
                        formatter = (kind == SeriesFormat::Volume && invert)
                            .then_some(SeriesFormatter::AbsVolume);
                    }
                    desired.push(PlannedSeries {
                        key: Key::Indicator(id.into(), plot.into()),
                        pane: pane.into(),
                        formatter,
                        stack_peer: stack.map(|peer| Key::Indicator(id.into(), peer.into())),
                        main_layer: None,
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
                    stack_peer: None,
                    main_layer: None,
                    formatter: data
                        .price_format
                        .as_ref()
                        .map(|f| SeriesFormatter::Decimal(f.precision)),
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
        let color_plan = self.colors.plan(feed);
        let script_plan = crate::script_drawings::plan(feed);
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
            .chain(
                color_plan
                    .backgrounds
                    .keys()
                    .filter(|name| name.as_str() != "price")
                    .cloned(),
            )
            .chain(script_plan.0.iter().filter_map(|g| match &g.target {
                ScriptTarget::TablePane { pane } if pane != "price" => Some(pane.clone()),
                _ => None,
            }))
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
        // The original stacked histogram paints the sum first and its raw
        // peer over it. Remounting a hidden sum must not reverse that order.
        let stack_pairs = desired
            .iter()
            .filter_map(|s| {
                s.stack_peer
                    .as_ref()
                    .map(|peer| (s.key.clone(), peer.clone()))
            })
            .collect::<Vec<_>>();
        for s in desired {
            let (id, old_options, old_pane, old_formatter) =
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
            if *old_formatter != s.formatter {
                chart.set_series_formatter(*id, s.formatter.map(SeriesFormatter::formatter));
                *old_formatter = s.formatter;
            }
            chart.set_data(*id, s.bars);
            if let Some(behind) = s.main_layer
                && let (Some(at), Some(main)) =
                    (chart.series_order(*id), chart.series_order(SeriesId::MAIN))
                && (behind && at > main || !behind && at < main)
            {
                chart.set_series_order(*id, main);
            }
        }
        for (sum, peer) in stack_pairs {
            if let (Some((sum, _, _, _)), Some((peer, _, _, _))) =
                (self.series.get(&sum), self.series.get(&peer))
            {
                if sum != peer
                    && chart.series_pane(*sum) == chart.series_pane(*peer)
                    && let (Some(sum_order), Some(peer_order)) =
                        (chart.series_order(*sum), chart.series_order(*peer))
                    && sum_order > peer_order
                {
                    chart.set_series_order(*sum, peer_order);
                }
            }
        }
        self.pending_outputs += self.rich.sync(chart, feed, rich, &self.panes, rich_scale);
        self.pending_outputs += self.colors.sync(chart, feed, color_plan, &self.panes);
        self.pending_outputs += self.scripts.sync(
            chart,
            script_plan,
            |target| match target {
                ScriptTarget::Main => Some(SeriesId::MAIN),
                ScriptTarget::Local {
                    instance,
                    plot,
                    pane: _,
                } => self
                    .series
                    .get(&Key::Indicator(instance.clone(), plot.clone()))
                    .map(|(id, _, _, _)| *id)
                    .or_else(|| self.rich.curve_series(instance, plot)),
                ScriptTarget::TablePane { .. } => None,
            },
            |pane| {
                if pane == "price" {
                    Some(PaneId::MAIN)
                } else {
                    self.panes.get(pane).copied()
                }
            },
        );
        self.pending_outputs += self.markers.sync(chart, feed, |anchor| match anchor {
            Anchor::Main => Some(SeriesId::MAIN),
            Anchor::Local { instance, plot } => self
                .series
                .get(&Key::Indicator(instance.clone(), plot.clone()))
                .map(|(id, _, _, _)| *id),
        });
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
    meta: &Value,
    plot: &str,
    stack: Option<&str>,
    invert: bool,
    dynamic: bool,
    user: Option<&str>,
    script: Option<&str>,
    fallback: Color32,
) -> (Vec<Bar>, bool) {
    let (rows, future) = plot_rows(feed, meta);
    let bars = rows
        .into_iter()
        .filter_map(|row| {
            let time = chrono::DateTime::from_timestamp_millis(row.target_time)?;
            let Some(value) = plotted_value(data, plot, row.source_time, stack, invert) else {
                return Some(Bar::whitespace(time));
            };
            let mut bar = Bar::new(time, value, value, value, value, 0.0);
            if dynamic {
                let raw = data.color(plot, row.source_time);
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
            Some(bar)
        })
        .collect();
    (bars, future)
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
pub(crate) fn palette(i: usize) -> Color32 {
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
