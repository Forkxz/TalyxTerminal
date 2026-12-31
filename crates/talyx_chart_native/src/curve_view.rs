//! Pine line-family geometry. Numeric whitespace and explicit na color are
//! separate: ordinary curves bridge absent values; broken curves do not.
use chrono::{DateTime, Utc};
use eframe::egui::{Color32, Mesh, Painter, Pos2, Shape, Stroke};
use egui_charts::{
    model::LineStyle,
    widget::{CustomPoint, Primitive, PrimitivePass, PrimitiveView},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveMode {
    Line,
    Step,
    Area,
    LineBr,
    StepBr,
    AreaBr,
    Circles,
    Cross,
    StepDiamond,
}
impl CurveMode {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "line" => Self::Line,
            "stepline" => Self::Step,
            "area" => Self::Area,
            "linebr" => Self::LineBr,
            "steplinebr" => Self::StepBr,
            "areabr" => Self::AreaBr,
            "circles" => Self::Circles,
            "cross" => Self::Cross,
            "stepline_diamond" => Self::StepDiamond,
            _ => return None,
        })
    }
    fn broken(self) -> bool {
        matches!(self, Self::LineBr | Self::StepBr | Self::AreaBr)
    }
    fn stepped(self) -> bool {
        matches!(self, Self::Step | Self::StepBr | Self::StepDiamond)
    }
    fn point_only(self) -> bool {
        matches!(self, Self::Circles | Self::Cross)
    }
    /// The original Talyx web code uses round LineSeries point markers for
    /// BOTH circles and cross, rather than a literal cross symbol. Its pinned
    /// Lightweight Charts 5.3.0 default marker radius is lineWidth/2 + 2.
    pub fn marker_radius(self, raw_width: f64) -> Option<f32> {
        let radius = match self {
            Self::Circles | Self::Cross if raw_width > 0. => raw_width + 1.,
            Self::StepDiamond => raw_width / 2. + 2.,
            _ => return None,
        };
        // Keep pathological wire widths bounded for the native painter.
        (radius.is_finite() && radius > 0.).then(|| radius.min(64.) as f32)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct CurvePoint {
    pub time: DateTime<Utc>,
    pub logical: usize,
    pub value: Option<f64>,
    pub color: Color32,
    pub fill_color: Color32,
}
impl CustomPoint for CurvePoint {
    fn time(&self) -> DateTime<Utc> {
        self.time
    }
    fn prices(&self) -> Vec<f64> {
        self.value.into_iter().collect()
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct CurveStyle {
    pub mode: CurveMode,
    pub behind_chart: bool,
    pub width: f32,
    pub marker_radius: Option<f32>,
    pub line_style: LineStyle,
    /// The historical base for areabr only; ordinary area reaches the pane bottom.
    pub histbase: f64,
    pub legend_color: Color32,
    pub precision: Option<usize>,
    pub value_format: egui_charts::scales::StudyFormat,
    pub trackprice: bool,
    pub stacked: bool,
    pub abs_volume: bool,
    /// A positive logical offset extends past the received window: omit the
    /// terminal price line/tag rather than present a clipped value as latest.
    pub future_clipped: bool,
}
pub fn adjacent(a: &CurvePoint, b: &CurvePoint) -> bool {
    a.value.is_some() && b.value.is_some() && b.logical == a.logical.saturating_add(1)
}
/// Every segment is colored by the destination row. A na color suppresses
/// painting but never converts a finite price into a missing data value.
pub fn curve_segments(
    points: &[CurvePoint],
    mode: CurveMode,
    visible: std::ops::Range<usize>,
) -> Vec<(usize, usize)> {
    if mode.point_only() {
        return vec![];
    }
    let end = visible.end.saturating_add(1).min(points.len());
    if visible.start >= end {
        return vec![];
    }
    let start = visible.start.saturating_sub(1);
    let mut prev = if !mode.broken() {
        (0..start).rev().find(|&i| points[i].value.is_some())
    } else {
        None
    };
    let mut pairs = vec![];
    for i in start..end {
        if points[i].value.is_none() {
            if mode.broken() {
                prev = None;
            }
            continue;
        }
        if let Some(p) = prev {
            if (!mode.broken() || adjacent(&points[p], &points[i]))
                && points[i].color != Color32::TRANSPARENT
            {
                pairs.push((p, i));
            }
        }
        prev = Some(i);
    }
    if !mode.broken() {
        if let (Some(p), Some(n)) = (
            prev,
            (end..points.len()).find(|&i| points[i].value.is_some()),
        ) {
            if points[n].color != Color32::TRANSPARENT {
                pairs.push((p, n));
            }
        }
    }
    pairs.retain(|&(a, b)| b >= visible.start && a < visible.end);
    pairs
}
pub fn isolated_points(
    points: &[CurvePoint],
    mode: CurveMode,
    visible: std::ops::Range<usize>,
) -> Vec<usize> {
    if !mode.broken() {
        return vec![];
    }
    (visible.start.min(points.len())..visible.end.min(points.len()))
        .filter(|&i| {
            let x = &points[i];
            x.value.is_some()
                && x.color != Color32::TRANSPARENT
                && (i == 0 || !adjacent(&points[i - 1], x))
                && (i + 1 == points.len() || !adjacent(x, &points[i + 1]))
        })
        .collect()
}
/// Only existing finite, visible, non-clear source/target rows receive
/// markers. Match the web renderer's reverse painting order at overlaps.
pub fn marker_indices(
    points: &[CurvePoint],
    style: &CurveStyle,
    visible: std::ops::Range<usize>,
) -> Vec<usize> {
    if style.marker_radius.is_none() {
        return vec![];
    }
    (visible.start.min(points.len())..visible.end.min(points.len()))
        .rev()
        .filter(|&i| {
            let p = &points[i];
            p.value.is_some_and(f64::is_finite) && p.color != Color32::TRANSPARENT
        })
        .collect()
}
pub fn curve_path(a: Pos2, b: Pos2, mode: CurveMode) -> Vec<Pos2> {
    if mode.stepped() {
        vec![a, Pos2::new(b.x, a.y), b]
    } else {
        vec![a, b]
    }
}
/// Clip dashed geometry before tessellation: a long gap or offscreen value
/// must not generate a path-length-proportional number of invisible shapes.
pub fn clip_segment(a: Pos2, b: Pos2, rect: eframe::egui::Rect) -> Option<(f32, f32)> {
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let delta = b - a;
    for (p, q) in [
        (-delta.x, a.x - rect.left()),
        (delta.x, rect.right() - a.x),
        (-delta.y, a.y - rect.top()),
        (delta.y, rect.bottom() - a.y),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
            continue;
        }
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
    Some((lo, hi))
}
/// Dash pattern per original broken-line renderer, restarting per segment.
fn paint_path(painter: &Painter, path: &[Pos2], stroke: Stroke, style: LineStyle) {
    let (on, off): (f32, f32) = match style {
        LineStyle::Dashed => (6., 4.),
        LineStyle::Dotted => (2., 3.),
        _ => (0., 0.),
    };
    if on == 0. {
        painter.add(Shape::line(path.to_vec(), stroke));
        return;
    }
    let period = on + off;
    let mut initial = 0.0f32;
    let clip = painter.clip_rect().expand(stroke.width);
    for pair in path.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let length = start.distance(end);
        if !length.is_finite() || length <= 0. {
            continue;
        }
        if let Some((lo, hi)) = clip_segment(start, end, clip) {
            let from = start.lerp(end, lo);
            let to = start.lerp(end, hi);
            let visible_length = from.distance(to);
            let mut phase = (initial + (lo * length) % period) % period;
            let mut travelled = 0.0f32;
            while travelled < visible_length {
                let remaining = if phase < on {
                    on - phase
                } else {
                    period - phase
                };
                let step = remaining.min(visible_length - travelled);
                if step <= 0. || travelled + step == travelled {
                    break;
                }
                if phase < on {
                    painter.line_segment(
                        [
                            from.lerp(to, travelled / visible_length),
                            from.lerp(to, (travelled + step) / visible_length),
                        ],
                        stroke,
                    );
                }
                travelled += step;
                phase = (phase + step) % period;
            }
        }
        initial = (initial + length % period) % period;
    }
}
/// Transparent-to-source gradient with actual line vertices, not fabricated
/// numerical points. AreaBr instead shades against its explicit clipped base.
fn gradient_area(painter: &Painter, a: Pos2, b: Pos2, top: f32, bottom: f32, color: Color32) {
    if bottom <= top || b.x <= a.x || color == Color32::TRANSPARENT {
        return;
    }
    let shade = |y: f32| {
        let [r, g, b, alpha] = color.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(
            r,
            g,
            b,
            (alpha as f32 * (1. - ((y - top) / (bottom - top)).clamp(0., 1.))).round() as u8,
        )
    };
    let mut polygon = vec![a, b, Pos2::new(b.x, bottom), Pos2::new(a.x, bottom)];
    // Clip polygon against both horizontal bounds, rather than clamping
    // endpoints (which would move the x-position where a line crosses a bound).
    for (bound, keep_above) in [(top, false), (bottom, true)] {
        let inside = |p: Pos2| {
            if keep_above {
                p.y <= bound
            } else {
                p.y >= bound
            }
        };
        let mut clipped = vec![];
        for (&u, &v) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
            if inside(u) {
                clipped.push(u);
            }
            if inside(u) != inside(v) {
                let t = (bound - u.y) / (v.y - u.y);
                clipped.push(u.lerp(v, t));
            }
        }
        polygon = clipped;
    }
    if polygon.len() < 3 {
        return;
    }
    let mut mesh = Mesh::default();
    for p in polygon {
        mesh.colored_vertex(p, shade(p.y));
    }
    for i in 2..mesh.vertices.len() as u32 {
        mesh.add_triangle(0, i - 1, i);
    }
    painter.add(Shape::mesh(mesh));
}
/// Price tracking is tied to the latest displayed source row, not the most
/// recent main-bar index (which is empty for negative offsets). Never substitute
/// an older finite row for an explicit missing/hidden/unknown future terminal.
pub fn tracked_value(points: &[CurvePoint], style: &CurveStyle) -> Option<(f64, Color32)> {
    if !style.trackprice || style.future_clipped {
        return None;
    }
    let point = points.last()?;
    let value = point.value.filter(|v| v.is_finite())?;
    (point.color != Color32::TRANSPARENT).then_some((value, point.color))
}

#[derive(Clone)]
pub struct CurveRenderer(pub CurveStyle);
impl Primitive for CurveRenderer {
    fn draw(&self, painter: &Painter, view: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass == PrimitivePass::Above {
            if let Some((value, color)) = tracked_value(view.custom_points::<CurvePoint>(), &self.0)
            {
                let rect = view.mapping.rect;
                let y = view.mapping.price_to_y(value);
                if y.is_finite() && rect.y_range().contains(y) {
                    paint_path(
                        painter,
                        &[Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                        Stroke::new(1., color),
                        LineStyle::Dashed,
                    );
                }
            }
            return;
        }
        let expected = if self.0.behind_chart {
            PrimitivePass::Below
        } else {
            PrimitivePass::Series
        };
        if pass != expected {
            return;
        }
        let points = view.custom_points::<CurvePoint>();
        let visible = view.visible_custom_points();
        let rect = view.mapping.rect;
        for (i, j) in curve_segments(points, self.0.mode, visible.clone()) {
            let (a, b) = (&points[i], &points[j]);
            let (Some(ax), Some(bx), Some(ay), Some(by)) = (
                view.time_to_x(a.time),
                view.time_to_x(b.time),
                a.value,
                b.value,
            ) else {
                continue;
            };
            let a = Pos2::new(ax, view.mapping.price_to_y(ay));
            let b = Pos2::new(bx, view.mapping.price_to_y(by));
            if !a.is_finite() || !b.is_finite() || b.x <= a.x {
                continue;
            }
            let dest = &points[j];
            match self.0.mode {
                CurveMode::Area => {
                    gradient_area(painter, a, b, rect.top(), rect.bottom(), dest.fill_color)
                }
                CurveMode::AreaBr => {
                    let base = view.mapping.price_to_y(self.0.histbase);
                    let base = if base.is_finite() {
                        base.clamp(rect.top(), rect.bottom())
                    } else {
                        rect.bottom()
                    };
                    for p in crate::rich_view::band_polygons(a.x, b.x, [a.y, base], [b.y, base]) {
                        painter.add(Shape::convex_polygon(p, dest.fill_color, Stroke::NONE));
                    }
                }
                _ => {}
            }
            paint_path(
                painter,
                &curve_path(a, b, self.0.mode),
                Stroke::new(self.0.width, dest.color),
                self.0.line_style,
            );
        }
        for i in isolated_points(points, self.0.mode, visible.clone()) {
            let p = &points[i];
            if let (Some(x), Some(value)) = (view.time_to_x(p.time), p.value) {
                let at = Pos2::new(x, view.mapping.price_to_y(value));
                if at.is_finite() {
                    painter.circle_filled(at, (self.0.width * 0.6).max(1.5), p.color);
                }
            }
        }
        if let Some(radius) = self.0.marker_radius {
            for i in marker_indices(points, &self.0, visible) {
                let p = &points[i];
                if let (Some(x), Some(value)) = (view.time_to_x(p.time), p.value) {
                    let at = Pos2::new(x, view.mapping.price_to_y(value));
                    if at.is_finite() {
                        painter.circle_filled(at, radius, p.color);
                    }
                }
            }
        }
    }
}
