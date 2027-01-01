//! Native display of the original backend's already-projected Kagi and P&F
//! rows. Keep canonical bars for time, crosshair, scale and studies, and
//! paint special geometry on that same main-series mapping. Never invoke
//! egui-charts' own Japanese projection engines on projected data.
use crate::{
    adapter::render_bar,
    feed::Feed,
    series_view::parse_color,
    wire::{Bar, Document},
};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Shape, Stroke, vec2};
use egui_charts::{
    model::{Bar as RenderBar, BarColors},
    theme::Theme,
    widget::{Chart, Primitive, PrimitiveId, PrimitivePass, PrimitiveView, SeriesId},
};
use std::ops::Range;

const MAX_MARKS_PER_COLUMN: usize = 4097;
const MAX_VISIBLE_MARKS: usize = 50_000;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProjectionMode {
    Kagi,
    PointFigure(Option<f64>),
}
pub fn mode(feed: &Feed, document_style: bool) -> Option<ProjectionMode> {
    if !document_style {
        return None;
    }
    match feed.document.as_ref()?.chart_type.as_str() {
        "kagi" => Some(ProjectionMode::Kagi),
        "point_figure" => Some(ProjectionMode::PointFigure(
            feed.box_size
                .filter(|v| feed.loaded && v.is_finite() && *v > 0.),
        )),
        _ => None,
    }
}
pub fn main_bar(bar: &Bar, special: bool) -> Option<RenderBar> {
    let mut row = render_bar(bar)?;
    if special {
        // Rendering-only transparent OHLC host; its prices, payload and
        // spacing remain exact. Native candles are restored on style switch.
        let mut colors = BarColors::default();
        colors.color = Some(Color32::TRANSPARENT);
        colors.border = Some(Color32::TRANSPARENT);
        colors.wick = Some(Color32::TRANSPARENT);
        row.colors = Some(Box::new(colors));
    }
    Some(row)
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    up: Color32,
    down: Color32,
}
impl Look {
    fn new(doc: &Document, theme: &Theme) -> Self {
        let appearance = doc.display.get("appearance");
        let color = |key, fallback| {
            appearance
                .and_then(|v| v.get(key))
                .and_then(serde_json::Value::as_str)
                .and_then(parse_color)
                .unwrap_or(fallback)
        };
        Self {
            up: color("up", theme.chart.candle_up),
            down: color("down", theme.chart.candle_down),
        }
    }
    fn color(self, up: bool) -> Color32 {
        if up { self.up } else { self.down }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KagiSegment {
    pub from: usize,
    pub to: usize,
    pub price_from: f64,
    pub price_to: f64,
    pub yang: bool,
}
/// Yang/yin thickness depends on every *preceding received* column. The
/// original web Kagi's prior-open shoulder/waist turn is not a second
/// price projection; these are just segments between existing bar points.
pub fn kagi_segments(bars: &[RenderBar], visible: Range<usize>) -> Vec<KagiSegment> {
    let end = visible.end.min(bars.len());
    let start = visible.start.min(end);
    if start >= end {
        return vec![];
    }
    let mut yang = bars[0].close >= bars[0].open;
    let mut out = Vec::new();
    for i in 0..end {
        let b = &bars[i];
        let shown = i >= start.saturating_sub(1);
        if i >= start && i > 0 {
            out.push(KagiSegment {
                from: i - 1,
                to: i,
                price_from: b.open,
                price_to: b.open,
                yang,
            });
        }
        let turn = if i == 0 { b.open } else { bars[i - 1].open };
        let turns = if b.close > b.open {
            !yang && b.close > turn
        } else {
            yang && b.close < turn
        };
        if turns {
            if shown {
                out.push(KagiSegment {
                    from: i,
                    to: i,
                    price_from: b.open,
                    price_to: turn,
                    yang,
                });
                out.push(KagiSegment {
                    from: i,
                    to: i,
                    price_from: turn,
                    price_to: b.close,
                    yang: !yang,
                });
            }
            yang = !yang;
        } else if shown {
            out.push(KagiSegment {
                from: i,
                to: i,
                price_from: b.open,
                price_to: b.close,
                yang,
            });
        }
    }
    out
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointColumn {
    pub up: bool,
    pub count: usize,
    pub start: f64,
    pub box_size: f64,
}
impl PointColumn {
    pub fn level(&self, i: usize) -> f64 {
        self.start + i as f64 * self.box_size * if self.up { 1. } else { -1. }
    }
    pub fn bounds(&self) -> (f64, f64) {
        let end = self.level(self.count - 1);
        (
            self.start.min(end) - self.box_size / 2.,
            self.start.max(end) + self.box_size / 2.,
        )
    }
}
pub fn point_column(bar: &RenderBar, b: f64) -> Option<PointColumn> {
    if !b.is_finite() || b <= 0. || !bar.open.is_finite() || !bar.close.is_finite() {
        return None;
    }
    let units = (bar.close - bar.open).abs() / b;
    let n = units.round();
    // The original backend makes integral steps. Permit floating-point
    // rounding error, but don't invent boxes for an incompatible input.
    if !units.is_finite()
        || n < 0.
        || n >= MAX_MARKS_PER_COLUMN as f64
        || (units - n).abs() > 1e-7 * n.max(1.)
    {
        return None;
    }
    let out = PointColumn {
        up: bar.close > bar.open,
        count: n as usize + 1,
        start: bar.open,
        box_size: b,
    };
    let (lo, hi) = out.bounds();
    (lo.is_finite() && hi.is_finite()).then_some(out)
}
pub fn point_bounds(
    bars: &[RenderBar],
    visible: Range<usize>,
    box_size: f64,
) -> Option<(f64, f64)> {
    let end = visible.end.min(bars.len());
    if visible.start >= end {
        return None;
    }
    bars[visible.start..end]
        .iter()
        .filter_map(|b| point_column(b, box_size))
        .map(|c| c.bounds())
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct ProjectedPrimitive {
    mode: ProjectionMode,
    look: Look,
}
impl ProjectedPrimitive {
    fn message(p: &Painter, v: &PrimitiveView<'_>, text: &str) {
        p.text(
            v.mapping.rect.center_top() + vec2(0., 14.),
            Align2::CENTER_TOP,
            text,
            FontId::proportional(13.),
            Color32::GRAY,
        );
    }
    fn xy(v: &PrimitiveView<'_>, i: usize, price: f64) -> Option<Pos2> {
        let pos = Pos2::new(v.index_to_x(i as f64), v.mapping.price_to_y(price));
        pos.is_finite().then_some(pos)
    }
    fn paint_kagi(&self, p: &Painter, v: &PrimitiveView<'_>) {
        for s in kagi_segments(v.bars, v.visible.clone()) {
            if let (Some(a), Some(b)) = (
                Self::xy(v, s.from, s.price_from),
                Self::xy(v, s.to, s.price_to),
            ) {
                p.line_segment(
                    [a, b],
                    Stroke::new(if s.yang { 3. } else { 1. }, self.look.color(s.yang)),
                );
            }
        }
    }
    fn paint_points(&self, p: &Painter, v: &PrimitiveView<'_>, box_size: Option<f64>) {
        let Some(b) = box_size else {
            Self::message(p, v, "Awaiting backend Point & Figure box size");
            return;
        };
        let end = v.visible.end.min(v.bars.len());
        let start = v.visible.start.min(end);
        let cols: Vec<_> = (start..end)
            .filter_map(|i| Some((i, point_column(&v.bars[i], b)?)))
            .collect();
        if cols.iter().map(|(_, c)| c.count).sum::<usize>() > MAX_VISIBLE_MARKS {
            Self::message(p, v, "Zoom in to display bounded Point & Figure marks");
            return;
        }
        if cols.len() != end - start {
            Self::message(p, v, "Some Point & Figure columns exceed valid box limits");
        }
        let half = (v.mapping.bar_spacing.abs() * 0.4).max(1.);
        let width = if v.mapping.bar_spacing.abs() > 12. {
            2.
        } else {
            1.
        };
        for (i, col) in cols {
            let x = v.index_to_x(i as f64);
            let stroke = Stroke::new(width, self.look.color(col.up));
            for j in 0..col.count {
                let level = col.level(j);
                let a = v.mapping.price_to_y(level + b / 2.);
                let z = v.mapping.price_to_y(level - b / 2.);
                if !x.is_finite() || !a.is_finite() || !z.is_finite() {
                    continue;
                }
                let top = a.min(z);
                let bottom = a.max(z);
                if bottom < v.mapping.rect.top() || top > v.mapping.rect.bottom() {
                    continue;
                }
                let gap = (bottom - top) * 0.1;
                if col.up {
                    p.line_segment(
                        [
                            Pos2::new(x - half, top + gap),
                            Pos2::new(x + half, bottom - gap),
                        ],
                        stroke,
                    );
                    p.line_segment(
                        [
                            Pos2::new(x + half, top + gap),
                            Pos2::new(x - half, bottom - gap),
                        ],
                        stroke,
                    );
                } else {
                    p.add(Shape::ellipse_stroke(
                        Pos2::new(x, (top + bottom) / 2.),
                        vec2(half, ((bottom - top) * 0.4).max(0.5)),
                        stroke,
                    ));
                }
            }
        }
    }
}
impl Primitive for ProjectedPrimitive {
    fn draw(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass != PrimitivePass::Series {
            return;
        }
        match self.mode {
            ProjectionMode::Kagi => self.paint_kagi(p, v),
            ProjectionMode::PointFigure(b) => self.paint_points(p, v, b),
        }
    }
    fn autoscale(&self, bars: &[RenderBar], visible: Range<usize>) -> Option<(f64, f64)> {
        if let ProjectionMode::PointFigure(Some(b)) = self.mode {
            point_bounds(bars, visible, b)
        } else {
            None
        }
    }
}
#[derive(Default)]
pub struct ProjectionView {
    owned: Option<(PrimitiveId, ProjectedPrimitive)>,
}
impl ProjectionView {
    pub fn active(&self) -> bool {
        self.owned.is_some()
    }
    pub fn sync(&mut self, chart: &mut Chart, feed: &Feed, document_style: bool, theme: &Theme) {
        let next = mode(feed, document_style)
            .zip(feed.document.as_ref())
            .filter(|_| feed.loaded)
            .map(|(mode, doc)| ProjectedPrimitive {
                mode,
                look: Look::new(doc, theme),
            });
        if self.owned.as_ref().map(|(_, p)| *p) == next {
            return;
        }
        if let Some((id, _)) = self.owned.take() {
            chart.detach_primitive(id);
        }
        if let Some(p) = next
            && let Some(id) = chart.attach_primitive(SeriesId::MAIN, p)
        {
            self.owned = Some((id, p));
        }
    }
}
