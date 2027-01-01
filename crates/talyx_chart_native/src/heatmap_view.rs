//! Original Chart-private estimated liquidation grid, not realized liquidations
//! or Market order-book data. No simulation, Market request or forward fill is
//! performed here. The backend supplies all USD-equivalent cluster quantities.
use crate::{feed::Feed, wire::WireError};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect};
use egui_charts::{
    theme::Theme,
    widget::{Chart, Primitive, PrimitiveId, PrimitivePass, PrimitiveView, SeriesId},
};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

pub const MAX_COLUMNS: usize = 2500;
pub const MAX_LEVELS: usize = 120;
pub const MAX_CELLS: usize = MAX_COLUMNS * MAX_LEVELS;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    Bipolar,
    Intensity,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Level {
    pub price: f64,
    pub long_qty: f64,
    pub short_qty: f64,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub time: i64,
    pub levels: Vec<Level>,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grid {
    pub color_mode: ColorMode,
    pub price_step: f64,
    pub columns: Vec<Column>,
}

impl Grid {
    pub fn parse(raw: Value) -> Result<Self, WireError> {
        let cols = raw
            .get("columns")
            .and_then(Value::as_array)
            .ok_or(WireError::InvalidHeatmap)?;
        if cols.len() > MAX_COLUMNS
            || cols.iter().any(|c| {
                c.get("levels")
                    .and_then(Value::as_array)
                    .is_none_or(|l| l.is_empty() || l.len() > MAX_LEVELS)
            })
        {
            return Err(WireError::InvalidHeatmap);
        }
        let g: Self = serde_json::from_value(raw).map_err(|_| WireError::InvalidHeatmap)?;
        if !g.price_step.is_finite()
            || g.price_step < 0.
            || (!g.columns.is_empty() && g.price_step <= 0.)
            || g.columns.windows(2).any(|w| w[0].time >= w[1].time)
            || g.columns.iter().any(|c| {
                chrono::DateTime::from_timestamp_millis(c.time).is_none()
                    || c.levels.windows(2).any(|w| w[0].price >= w[1].price)
                    || c.levels.iter().any(|l| {
                        !l.price.is_finite()
                            || l.price <= 0.
                            || !(l.price + g.price_step).is_finite()
                            || !l.long_qty.is_finite()
                            || l.long_qty < 0.
                            || !l.short_qty.is_finite()
                            || l.short_qty < 0.
                            || !(l.long_qty + l.short_qty).is_finite()
                    })
            })
        {
            return Err(WireError::InvalidHeatmap);
        }
        Ok(g)
    }
    pub fn cells(&self) -> usize {
        self.columns.iter().map(|c| c.levels.len()).sum()
    }
}
pub fn is_definition(item: &Value) -> bool {
    item.pointer("/definition/source").and_then(Value::as_str) == Some("builtin")
        && item.pointer("/definition/id").and_then(Value::as_str) == Some("liquidation_heatmap")
}

// Same original web 256-bin log2 histogram. Independent long/short P95;
// zero cells are absent from the histograms, never normalized as data.
pub fn channel_p95(columns: &[Column]) -> [f64; 3] {
    let mut hist = [[0usize; 256]; 3];
    let mut totals = [0usize; 3];
    for c in columns {
        for l in &c.levels {
            for (i, q) in [l.long_qty + l.short_qty, l.long_qty, l.short_qty]
                .into_iter()
                .enumerate()
            {
                if q > 0. && q.is_finite() {
                    let b = ((q.log2() + 32.) * 3.).floor().clamp(0., 255.) as usize;
                    hist[i][b] += 1;
                    totals[i] += 1;
                }
            }
        }
    }
    std::array::from_fn(|i| {
        if totals[i] == 0 {
            return 1.;
        }
        let target = (totals[i] as f64 * 0.95).ceil() as usize;
        let mut acc = 0;
        for (b, n) in hist[i].iter().enumerate() {
            acc += n;
            if acc >= target {
                return 2_f64.powf((b as f64 + 0.5) / 3. - 32.);
            }
        }
        2_f64.powf(255.5 / 3. - 32.)
    })
}
/// Unmultiplied RGBA matches original web heatColor/bipolarHeatColor;
/// quantize alpha to original 3 decimal CSS precision before native byte.
pub fn heat_rgba(mode: ColorMode, l: &Level, p95: [f64; 3], dark: bool) -> Option<[u8; 4]> {
    let r = |q: f64, i: usize| (q / p95[i].max(1e-9)).clamp(0., 1.);
    let (t, rgb, exp) = match mode {
        ColorMode::Bipolar => {
            let lr = r(l.long_qty, 1);
            let sr = r(l.short_qty, 2);
            if lr >= sr {
                (lr, [195. + lr * 55., 52. + lr * 96., 58. - lr * 24.], 1.35)
            } else {
                (sr, [24. + sr * 42., 145. + sr * 85., 168. + sr * 72.], 1.35)
            }
        }
        ColorMode::Intensity => {
            let t = r(l.long_qty + l.short_qty, 0);
            let rgb = if t < 0.45 {
                let k = t / 0.45;
                [18. + k * 24., 62. + k * 108., 150. + k * 65.]
            } else {
                let k = (t - 0.45) / 0.55;
                [42. + k * 210., 170. + k * 34., 215. - k * 175.]
            };
            (t, rgb, 1.3)
        }
    };
    if t < 0.04 {
        return None;
    }
    let a = if dark {
        0.06 + t.powf(exp) * 0.38
    } else {
        0.05 + t.powf(exp) * 0.30
    };
    let byte = |n: f64| n.round().clamp(0., 255.) as u8;
    Some([
        byte(rgb[0]),
        byte(rgb[1]),
        byte(rgb[2]),
        byte((a * 1000.).round() / 1000. * 255.),
    ])
}
#[derive(Debug, Clone, PartialEq)]
pub struct PaintColumn {
    pub x: f32,
    pub width: f32,
    pub inferred_step: f64,
    pub levels: Vec<Level>,
}
fn inferred_step(c: &Column) -> f64 {
    let mut prices = c.levels.iter().map(|l| l.price).collect::<Vec<_>>();
    prices.sort_by(f64::total_cmp);
    let min = prices
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|v| *v > 1e-12)
        .fold(f64::INFINITY, f64::min);
    if min.is_finite() { min } else { 0. }
}
/// Web display-only dense zoom: retain per-price peak per channel (not sum
/// across timestamps, not new USD quantities). Input x is pane-local.
pub fn display_columns(visible: &[(&Column, f32)], spacing: f32, width: f32) -> Vec<PaintColumn> {
    if visible.is_empty() || !width.is_finite() || width <= 0. || !spacing.is_finite() {
        return vec![];
    }
    let min_dx = visible
        .windows(2)
        .map(|w| (w[1].1 - w[0].1).abs())
        .fold(f32::INFINITY, f32::min);
    if min_dx >= 2. {
        let w = spacing.max(2.).min(min_dx).max(2.);
        return visible
            .iter()
            .filter(|(_, x)| x.is_finite() && x + w >= 0. && x - w <= width)
            .map(|(c, x)| PaintColumn {
                x: *x,
                width: w,
                inferred_step: inferred_step(c),
                levels: c.levels.clone(),
            })
            .collect();
    }
    let bucket = (width / 360.).ceil().clamp(2., 4.);
    let mut bins: BTreeMap<i32, (f64, BTreeMap<u64, Level>)> = BTreeMap::new();
    for (c, x) in visible {
        if !x.is_finite() || x + bucket < 0. || x - bucket > width {
            continue;
        }
        let (step, slot) = bins.entry((x / bucket).floor() as i32).or_default();
        let d = inferred_step(c);
        if d > 0. && (*step <= 0. || d < *step) {
            *step = d;
        }
        for l in &c.levels {
            let old = slot.entry(l.price.to_bits()).or_insert_with(|| l.clone());
            old.long_qty = old.long_qty.max(l.long_qty);
            old.short_qty = old.short_qty.max(l.short_qty);
        }
    }
    bins.into_iter()
        .map(|(k, (step, v))| PaintColumn {
            inferred_step: step,
            x: (k as f32 + 0.5) * bucket,
            width: bucket,
            levels: v.into_values().collect(),
        })
        .collect()
}

#[derive(Clone)]
struct Renderer {
    grid: Arc<Grid>,
    range: std::ops::Range<usize>,
    p95: [f64; 3],
    dark: bool,
    text: Color32,
}
impl Primitive for Renderer {
    fn draw(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass != PrimitivePass::Below || v.bars.is_empty() || self.range.is_empty() {
            return;
        }
        paint_grid(
            p,
            v,
            &self.grid.columns[self.range.clone()],
            self.grid.price_step,
            self.grid.color_mode,
            self.p95,
            self.dark,
            self.text,
            "Estimated liquidation clusters · USD · backend model",
        );
    }
}
/// Shared native heatmap painter. Single book levels use a single qty
/// channel; dual estimated liquidation input keeps distinct channels.
pub fn paint_grid(
    p: &Painter,
    v: &PrimitiveView<'_>,
    cols: &[Column],
    price_step: f64,
    mode: ColorMode,
    p95: [f64; 3],
    dark: bool,
    text: Color32,
    label: &str,
) {
    if v.bars.is_empty() || cols.is_empty() {
        return;
    }
    let rect = v.mapping.rect;
    let first = v.visible.start.min(v.bars.len() - 1);
    let last = v
        .visible
        .end
        .saturating_sub(1)
        .min(v.bars.len() - 1)
        .max(first);
    let from = v.bars[first].time.timestamp_millis();
    let to = v.bars[last].time.timestamp_millis();
    let pad = (to.saturating_sub(from) as f64 * 0.15).max(120_000.) as i64;
    let start = cols
        .partition_point(|c| c.time < from.saturating_sub(pad))
        .saturating_sub(1);
    let end = cols
        .partition_point(|c| c.time < to.saturating_add(pad))
        .saturating_add(1)
        .min(cols.len());
    let visible = cols[start.min(end)..end]
        .iter()
        .filter_map(|c| {
            let dt = chrono::DateTime::from_timestamp_millis(c.time)?;
            let x = v.time_to_x(dt)? - rect.left();
            x.is_finite().then_some((c, x))
        })
        .collect::<Vec<_>>();
    let painter = p.with_clip_rect(rect);
    for c in display_columns(&visible, v.mapping.bar_spacing.abs(), rect.width()) {
        for l in &c.levels {
            let y = v.mapping.price_to_y(l.price);
            let step = if price_step > 0. {
                price_step
            } else {
                c.inferred_step
            };
            let next = v.mapping.price_to_y(l.price + step);
            if !y.is_finite() || !next.is_finite() {
                continue;
            }
            let h = if step > 0. {
                (y - next).abs().max(2.5)
            } else {
                3.
            };
            if y + h / 2. < rect.top() || y - h / 2. > rect.bottom() {
                continue;
            }
            if let Some([r, g, b, a]) = heat_rgba(mode, l, p95, dark) {
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(rect.left() + c.x - c.width / 2., y - h / 2.),
                        eframe::egui::vec2(c.width + 0.5, h),
                    ),
                    0.,
                    Color32::from_rgba_unmultiplied(r, g, b, a),
                );
            }
        }
    }
    // Expose estimated rather than actual liquidation truth. No order or alert.
    painter.text(
        rect.left_top() + eframe::egui::vec2(48., 34.),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(11.),
        text,
    );
}
#[derive(Default)]
pub struct HeatmapView {
    owned: BTreeMap<
        String,
        (
            PrimitiveId,
            Arc<Grid>,
            std::ops::Range<usize>,
            bool,
            Color32,
        ),
    >,
    pub pending: usize,
}
impl HeatmapView {
    pub fn count(&self) -> usize {
        self.owned.len()
    }
    pub fn sync(&mut self, chart: &mut Chart, feed: &Feed, theme: &Theme, available: bool) {
        let mut wanted = BTreeMap::new();
        self.pending = 0;
        if available
            && feed.loaded
            && let Some(doc) = &feed.document
            && let (Some(first), Some(last)) = (feed.bars().next(), feed.bars().last())
        {
            // Original catalog overlay is on price pane; don't draw values on an
            // unrelated study/unit scale. Unsupported separate pane is explicit.
            for item in &doc.indicators {
                if !is_definition(item)
                    || item.get("visible").and_then(Value::as_bool) == Some(false)
                {
                    continue;
                }
                let Some(id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let Some(data) = feed.indicators.get(id) else {
                    continue;
                };
                let Some(grid) = &data.heatmap else {
                    continue;
                };
                if grid.columns.is_empty() || data.heatmap_replay != feed.replay {
                    continue;
                }
                if item
                    .get("paneId")
                    .and_then(Value::as_str)
                    .unwrap_or("price")
                    != "price"
                    || doc.chart_type != "candles"
                        && matches!(
                            doc.chart_type.as_str(),
                            "renko" | "kagi" | "point_figure" | "range" | "line_break"
                        )
                {
                    self.pending += 1;
                    continue;
                }
                let max = if feed.replay {
                    let Some(at) = feed.replay_at else {
                        continue;
                    };
                    // Backend has already applied calculation-bar close cutoff;
                    // additionally cap to received replay bar-start clock.
                    at.min(last.time)
                } else {
                    last.time
                };
                let start = grid.columns.partition_point(|c| c.time < first.time);
                let end = grid.columns.partition_point(|c| c.time <= max);
                if start < end {
                    wanted.insert(id.to_owned(), (grid.clone(), start..end));
                }
            }
        }
        self.owned.retain(|id, (handle, grid, range, dark, text)| {
            if wanted.get(id).is_some_and(|(g, r)| {
                Arc::ptr_eq(g, grid)
                    && r == range
                    && *dark == theme.dark
                    && *text == theme.chart.axis_text
            }) {
                true
            } else {
                chart.detach_primitive(*handle);
                false
            }
        });
        for (id, (grid, range)) in wanted {
            if self.owned.contains_key(&id) {
                continue;
            }
            let p95 = channel_p95(&grid.columns[range.clone()]);
            if let Some(handle) = chart.attach_primitive(
                SeriesId::MAIN,
                Renderer {
                    grid: grid.clone(),
                    range: range.clone(),
                    p95,
                    dark: theme.dark,
                    text: theme.chart.axis_text,
                },
            ) {
                self.owned
                    .insert(id, (handle, grid, range, theme.dark, theme.chart.axis_text));
            } else {
                self.pending += 1;
            }
        }
    }
}
