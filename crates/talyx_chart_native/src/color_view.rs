//! Pine price-bar and pane backgrounds are presentation only; they never
//! change the canonical OHLC rows, user drawings, or stored document.
use crate::{feed::Feed, series::IndicatorData, series_view::parse_color};
use chrono::{DateTime, Utc};
use eframe::egui::{Color32, Painter, Rect, pos2};
use egui_charts::{
    ChartType,
    model::{Bar, BarColors},
    widget::{
        Chart, PaneId, PanePrimitive, PanePrimitiveView, PrimitiveId, PrimitivePass, SeriesId,
    },
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

type Layer = BTreeMap<i64, Color32>;
fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}
pub fn is_color(meta: &Value) -> bool {
    matches!(text(meta, "kind"), Some("bgcolor" | "barcolor"))
}
pub fn has_colors(feed: &Feed) -> bool {
    feed.indicators
        .values()
        .any(|d| d.meta.iter().any(is_color))
}
fn shown(meta: &Value, item: &Value) -> bool {
    matches!(text(meta, "display"), None | Some("all" | "pane"))
        && text(meta, "id").is_some_and(|id| {
            item.get("styles")
                .and_then(|s| s.get(id))
                .and_then(|s| s.get("visible"))
                .and_then(Value::as_bool)
                != Some(false)
        })
}
fn forced(meta: &Value) -> bool {
    meta.get("force_overlay").and_then(Value::as_bool) == Some(true)
}

/// The source web colorOf walks calls backwards, reading target-offset.
/// It does not use show_last or numeric value columns. A later NA, absent
/// or empty color leaves the earlier paint intact (even with a user color).
fn layer(times: &[i64], data: &IndicatorData, item: &Value, metas: &[&Value]) -> Layer {
    let mut output = Layer::new();
    for (logical, &target) in times.iter().enumerate() {
        for meta in metas.iter().rev() {
            let Some(id) = text(meta, "id") else {
                continue;
            };
            let offset = meta.get("offset").and_then(Value::as_i64).unwrap_or(0);
            let source = logical as i128 - offset as i128;
            if !(0..times.len() as i128).contains(&source) {
                continue;
            }
            let Some(raw) = data
                .color(id, times[source as usize])
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "na")
            else {
                continue;
            };
            let user = item
                .get("styles")
                .and_then(|v| v.get(id))
                .and_then(|v| text(v, "color"))
                .and_then(parse_color);
            if let Some(c) = user.or_else(|| parse_color(raw)) {
                output.insert(target, c);
                break;
            }
        }
    }
    output
}
#[derive(Default)]
pub struct ColorPlan {
    pub bars: Layer,
    pub backgrounds: BTreeMap<String, Vec<Layer>>,
    pub bar_calls: usize,
    pub bg_calls: usize,
}
#[derive(Default)]
pub struct ColorView {
    // Registered views persist through row updates; new or rebuilt views
    // append in document order, like ChartView's Map<object, provider>.
    registered: Vec<(String, Value)>,
    pane_order: BTreeMap<String, Vec<String>>,
    backgrounds: BTreeMap<String, (PaneId, PrimitiveId, Arc<Mutex<Vec<Layer>>>)>,
    painted: BTreeMap<DateTime<Utc>, OwnedPaint>,
    pub output_count: usize,
}
impl ColorView {
    pub fn active(&self) -> bool {
        !self.registered.is_empty() || !self.painted.is_empty() || !self.backgrounds.is_empty()
    }
    pub fn plan(&mut self, feed: &Feed) -> ColorPlan {
        let mut plan = ColorPlan::default();
        let Some(doc) = feed.document.as_ref().filter(|_| feed.loaded) else {
            self.registered.clear();
            self.pane_order.clear();
            return plan;
        };
        let mut new_order = BTreeMap::<String, Vec<String>>::new();
        let mut candidates = Vec::new();
        for item in &doc.indicators {
            let Some(id) = text(item, "id") else {
                continue;
            };
            let pane = text(item, "paneId").unwrap_or("price");
            new_order.entry(pane.into()).or_default().push(id.into());
            let Some(data) = feed.indicators.get(id) else {
                continue;
            };
            if item.get("visible").and_then(Value::as_bool) == Some(false)
                || !data.meta.iter().any(|m| is_color(m) && shown(m, item))
            {
                continue;
            }
            let key = json!([
                pane,
                item.get("styles"),
                item.get("definition"),
                item.get("params"),
                doc.display.get("appearance"),
                doc.display.pointer("/scales/indicatorLabels"),
                doc.display.get("scale"),
                doc.instrument,
                doc.series,
                data.presentation_revision,
                data.behind_chart,
                data.no_scale,
                feed.price_format
                    .as_ref()
                    .map(|f| (f.precision, f.min_move))
            ]);
            candidates.push((id.to_owned(), key));
        }
        let mut reordered = BTreeSet::new();
        for (pane, next) in &new_order {
            if let Some(prev) = self.pane_order.get(pane) {
                let old_common: Vec<_> = prev.iter().filter(|id| next.contains(id)).collect();
                let new_common: Vec<_> = next.iter().filter(|id| prev.contains(id)).collect();
                if old_common != new_common {
                    reordered.extend(next.iter().cloned());
                }
            }
        }
        self.pane_order = new_order;
        self.registered.retain(|(id, key)| {
            !reordered.contains(id) && candidates.iter().any(|(n, k)| n == id && k == key)
        });
        for (id, key) in candidates {
            if !self.registered.iter().any(|(n, _)| n == &id) {
                self.registered.push((id, key));
            }
        }
        let times: Vec<_> = feed.bars().map(|b| b.time).collect();
        for (id, _) in &self.registered {
            let Some(item) = doc.indicators.iter().find(|v| text(v, "id") == Some(id)) else {
                continue;
            };
            let Some(data) = feed.indicators.get(id) else {
                continue;
            };
            let pane = text(item, "paneId").unwrap_or("price");
            let bars: Vec<_> = data
                .meta
                .iter()
                .filter(|m| text(m, "kind") == Some("barcolor") && shown(m, item))
                .collect();
            if !bars.is_empty() {
                plan.bar_calls += bars.len();
                plan.bars.extend(layer(&times, data, item, &bars));
            }
            let bg: Vec<_> = data
                .meta
                .iter()
                .filter(|m| text(m, "kind") == Some("bgcolor") && shown(m, item))
                .collect();
            for target in if pane == "price" {
                vec!["price"]
            } else {
                vec![pane, "price"]
            } {
                if target != "price"
                    && !doc.panes.iter().any(|p| {
                        text(p, "id") == Some(target)
                            && p.get("collapsed").and_then(Value::as_bool) != Some(true)
                    })
                {
                    continue;
                }
                let metas: Vec<_> = bg
                    .iter()
                    .copied()
                    .filter(|m| pane == "price" || (target == "price") == forced(m))
                    .collect();
                if !metas.is_empty() {
                    plan.bg_calls += metas.len();
                    plan.backgrounds
                        .entry(target.into())
                        .or_default()
                        .push(layer(&times, data, item, &metas));
                }
            }
        }
        plan
    }
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        feed: &Feed,
        mut plan: ColorPlan,
        panes: &BTreeMap<String, PaneId>,
    ) -> usize {
        self.output_count = plan.bg_calls;
        let mut pending = 0;
        let kind = chart.chart_type();
        // The source intentionally bypasses footprint. Do not silently
        // recolor any projected or unsupported renderer mode.
        let supported = feed.document.as_ref().is_some_and(|d| {
            matches!(d.chart_type.as_str(), "candles" | "bars" | "hollow_candles")
        }) && matches!(
            kind,
            ChartType::Candles | ChartType::Bars | ChartType::HollowCandles
        );
        if !supported {
            pending += plan.bar_calls;
            plan.bars.clear();
        } else {
            self.output_count += plan.bar_calls;
        }
        self.sync_price_bars(chart, &plan.bars, kind);
        let pane_id = |name: &str| {
            if name == "price" {
                Some(PaneId::MAIN)
            } else {
                panes.get(name).copied()
            }
        };
        self.backgrounds.retain(|name, (id, attachment, _)| {
            let keep = plan.backgrounds.contains_key(name) && pane_id(name) == Some(*id);
            if !keep {
                chart.detach_primitive(*attachment);
            }
            keep
        });
        for (name, layers) in plan.backgrounds {
            let Some(pane) = pane_id(&name) else {
                pending += 1;
                continue;
            };
            if let Some((_, _, value)) = self.backgrounds.get(&name) {
                *value.lock().unwrap_or_else(|p| p.into_inner()) = layers;
            } else {
                let value = Arc::new(Mutex::new(layers));
                if let Some(id) = chart.attach_pane_primitive(pane, Background(value.clone())) {
                    self.backgrounds.insert(name, (pane, id, value));
                } else {
                    pending += 1;
                }
            }
        }
        pending
    }
    fn sync_price_bars(&mut self, chart: &mut Chart, colors: &Layer, kind: ChartType) {
        if colors.is_empty() && self.painted.is_empty() {
            return;
        }
        let mut next = BTreeMap::new();
        let mut changed = false;
        let mut bars = chart.bars(SeriesId::MAIN).to_vec();
        for b in &mut bars {
            let old = b.colors.clone();
            if let Some(p) = self.painted.get(&b.time) {
                p.restore(b);
            }
            if !b.is_whitespace()
                && let Some(&color) = colors.get(&b.time.timestamp_millis())
            {
                let own = OwnedPaint::apply(b, color, kind);
                next.insert(b.time, own);
            }
            changed |= b.colors != old;
        }
        if !changed || chart.set_data(SeriesId::MAIN, bars) {
            self.painted = next;
        }
    }
}
/// Restore only fields still holding this adapter's prior overlay, not
/// independent fields or subsequently changed values. Identical external
/// writes cannot be attributed without an explicit upstream owner API.
struct OwnedPaint {
    base: Option<Box<BarColors>>,
    applied: [Option<Color32>; 3],
}
impl OwnedPaint {
    fn apply(b: &mut Bar, color: Color32, kind: ChartType) -> Self {
        let base = b.colors.clone();
        let body = if kind == ChartType::HollowCandles && b.close >= b.open {
            Color32::TRANSPARENT
        } else {
            color
        };
        let applied = [Some(body), Some(color), Some(color)];
        let c = b
            .colors
            .get_or_insert_with(|| Box::new(BarColors::default()));
        [c.color, c.wick, c.border] = applied;
        Self { base, applied }
    }
    fn restore(&self, b: &mut Bar) {
        let Some(c) = b.colors.as_deref_mut() else {
            return;
        };
        let previous = self.base.as_deref().cloned().unwrap_or_default();
        if c.color == self.applied[0] {
            c.color = previous.color;
        }
        if c.wick == self.applied[1] {
            c.wick = previous.wick;
        }
        if c.border == self.applied[2] {
            c.border = previous.border;
        }
        if self.base.is_none() && *c == BarColors::default() {
            b.colors = None;
        }
    }
}
struct Background(Arc<Mutex<Vec<Layer>>>);
impl PanePrimitive for Background {
    fn draw_background(
        &self,
        painter: &Painter,
        view: &PanePrimitiveView<'_>,
        pass: PrimitivePass,
    ) {
        if pass != PrimitivePass::Below {
            return;
        }
        let layers = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let start = view.visible.start.saturating_sub(1);
        let end = view.visible.end.saturating_add(1).min(view.bars.len());
        if start >= end {
            return;
        }
        let painter = painter.with_clip_rect(view.rect);
        // Each provider is its own alpha-composited background; a later
        // provider's NA does not erase an earlier provider's whole pane.
        for layer in layers.iter() {
            let mut run: Option<(Color32, f32, f32)> = None;
            let flush = |run: Option<(Color32, f32, f32)>| {
                if let Some((color, left, right)) = run {
                    let rect = Rect::from_min_max(
                        pos2(left, view.rect.top()),
                        pos2(right, view.rect.bottom()),
                    )
                    .intersect(view.rect);
                    if rect.is_positive() {
                        painter.rect_filled(rect, 0., color);
                    }
                }
            };
            for i in start..end {
                let Some(&color) = layer.get(&view.bars[i].time.timestamp_millis()) else {
                    flush(run.take());
                    continue;
                };
                let a = view.index_to_x(i as f64 - 0.5);
                let b = view.index_to_x(i as f64 + 0.5);
                if !a.is_finite() || !b.is_finite() {
                    flush(run.take());
                    continue;
                }
                let (left, right) = (a.min(b), a.max(b));
                if let Some((prior, l, r)) = run.take() {
                    if prior == color && left <= r + 0.5 && right >= l - 0.5 {
                        run = Some((color, l.min(left), r.max(right)));
                        continue;
                    }
                    flush(Some((prior, l, r)));
                }
                run = Some((color, left, right));
            }
            flush(run);
        }
    }
}
