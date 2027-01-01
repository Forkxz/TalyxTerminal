//! Actual Chart-private backend tick-level realized-liquidation price profile.
//! The client never bins ticks or estimates liquidation levels. The optional
//! backend window metadata allows stale visible-range results to fail closed.
use crate::{feed::Feed, series_view::parse_color, wire::WireError};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Vec2};
use egui_charts::{
    theme::Theme,
    widget::{Chart, Primitive, PrimitiveId, PrimitivePass, PrimitiveView, SeriesId},
};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

const MAX_ROWS: usize = 256;
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Dock {
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RangeMode {
    LookbackBars,
    Visible,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Row {
    pub price_low: f64,
    pub price_high: f64,
    pub price_mid: f64,
    pub long_usd: f64,
    pub short_usd: f64,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Window {
    pub start_ms: i64,
    pub end_ms: i64,
    pub cutoff_ms: Option<i64>,
    pub mode: RangeMode,
}
#[derive(Clone, Debug, Deserialize, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Colors {
    long: Option<String>,
    short: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub rows: Vec<Row>,
    pub dock: Dock,
    pub window: Option<Window>,
    long: Option<Color32>,
    short: Option<Color32>,
}
impl Profile {
    pub fn parse(
        raw: Value,
        dock: Option<String>,
        colors: Option<Value>,
        window: Option<Value>,
    ) -> Result<Self, WireError> {
        let list = raw.as_array().ok_or(WireError::InvalidProfile)?;
        if list.len() > MAX_ROWS {
            return Err(WireError::InvalidProfile);
        }
        let rows: Vec<Row> = serde_json::from_value(raw).map_err(|_| WireError::InvalidProfile)?;
        if rows.iter().any(|r| {
            ![
                r.price_low,
                r.price_high,
                r.price_mid,
                r.long_usd,
                r.short_usd,
            ]
            .iter()
            .all(|v| v.is_finite())
                || r.price_low < 0.
                || r.price_high <= r.price_low
                || r.price_mid < r.price_low
                || r.price_mid > r.price_high
                || r.long_usd < 0.
                || r.short_usd < 0.
                || !(r.long_usd + r.short_usd).is_finite()
        }) || rows.windows(2).any(|w| w[0].price_high > w[1].price_low)
        {
            return Err(WireError::InvalidProfile);
        }
        let dock = match dock.as_deref() {
            None | Some("left") => Dock::Left,
            Some("right") => Dock::Right,
            _ => return Err(WireError::InvalidProfile),
        };
        let c: Colors = match colors {
            None => Colors::default(),
            Some(v) => serde_json::from_value(v).map_err(|_| WireError::InvalidProfile)?,
        };
        let col = |s: Option<String>| -> Result<Option<Color32>, WireError> {
            s.map(|x| parse_color(&x).ok_or(WireError::InvalidProfile))
                .transpose()
        };
        let window: Option<Window> = window
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| WireError::InvalidProfile)?;
        if window.as_ref().is_some_and(|w| {
            w.start_ms >= w.end_ms
                || chrono::DateTime::from_timestamp_millis(w.start_ms).is_none()
                || chrono::DateTime::from_timestamp_millis(w.end_ms).is_none()
                || w.cutoff_ms
                    .is_some_and(|n| chrono::DateTime::from_timestamp_millis(n).is_none())
        }) {
            return Err(WireError::InvalidProfile);
        }
        Ok(Self {
            rows,
            dock,
            window,
            long: col(c.long)?,
            short: col(c.short)?,
        })
    }
    pub fn colors(&self, theme: &Theme) -> [Color32; 2] {
        let alpha = |c: Color32| {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            Color32::from_rgba_unmultiplied(r, g, b, 179)
        };
        [
            self.long.unwrap_or_else(|| alpha(theme.chart.candle_down)),
            self.short.unwrap_or_else(|| alpha(theme.chart.candle_up)),
        ]
    }
}
pub fn is_definition(i: &Value) -> bool {
    i.pointer("/definition/source").and_then(Value::as_str) == Some("builtin")
        && i.pointer("/definition/id").and_then(Value::as_str) == Some("realized_liquidations")
}
fn mode(i: &Value) -> RangeMode {
    if i.pointer("/params/rangeMode").and_then(Value::as_str) == Some("visible") {
        RangeMode::Visible
    } else {
        RangeMode::LookbackBars
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Long,
    Short,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub side: Side,
}
/// Original frontend pure geometry, viewport-local. Do not rescale prices or
/// recalculate the backend's actual received USD quantities.
pub fn profile_rects(
    rows: &[Row],
    media_width: f64,
    media_height: f64,
    dock: Dock,
    width_ratio: f64,
    price_to_y: impl Fn(f64) -> Option<f64>,
) -> Vec<ProfileRect> {
    if rows.is_empty()
        || !media_width.is_finite()
        || !media_height.is_finite()
        || media_width <= 0.
        || media_height <= 0.
        || !width_ratio.is_finite()
    {
        return vec![];
    }
    let max = rows
        .iter()
        .map(|r| r.long_usd.max(0.) + r.short_usd.max(0.))
        .filter(|v| v.is_finite())
        .fold(0., f64::max);
    if max <= 0. {
        return vec![];
    }
    let max_w = (media_width * width_ratio).max(24.).min(200.);
    let mut out = vec![];
    for row in rows {
        let l = row.long_usd.max(0.);
        let s = row.short_usd.max(0.);
        let total = l + s;
        if !total.is_finite() || total <= 0. {
            continue;
        }
        let y = |p| price_to_y(p).filter(|v| v.is_finite());
        let (top, h) = match (y(row.price_high), y(row.price_low), y(row.price_mid)) {
            (Some(a), Some(b), _) => (a.min(b), ((a - b).abs() - 0.5).max(1.5)),
            (_, _, Some(m)) => (m - 1.5, 3.),
            _ => continue,
        };
        if top + h < 0. || top > media_height {
            continue;
        }
        let w = (total / max * max_w).max(1.);
        let lw = l / total * w;
        let sw = s / total * w;
        let mut add = |x, width, side| {
            if width > 0.25 {
                out.push(ProfileRect {
                    x,
                    y: top,
                    width,
                    height: h,
                    side,
                });
            }
        };
        match dock {
            Dock::Left => {
                add(0., lw, Side::Long);
                add(lw, sw, Side::Short);
            }
            Dock::Right => {
                let x = media_width - w;
                add(x, sw, Side::Short);
                add(x + sw, lw, Side::Long);
            }
        }
    }
    out
}
/// Backend emitted range is inclusive-open/exclusive-close. For the visible
/// variant, only show it while native canonical viewport corresponds to that
/// exact range. Old untagged hosts remain pending: a delayed profile
/// without its calculation window cannot be proven current.
fn window_ready(profile: &Profile, feed: &Feed, item: &Value) -> bool {
    let m = mode(item);
    let Some(w) = profile.window.as_ref() else {
        return false;
    };
    if w.mode != m {
        return false;
    }
    if feed.replay {
        let Some(cutoff) = w.cutoff_ms else {
            return false;
        };
        let Some(last) = feed.closed().last() else {
            return false;
        };
        if cutoff >= last.close_time {
            return false;
        }
    } else if w.cutoff_ms.is_some() {
        return false;
    }
    if m == RangeMode::LookbackBars {
        let n = item
            .pointer("/params/lookbackBars")
            .and_then(Value::as_u64)
            .unwrap_or(200)
            .clamp(20, 2000) as usize;
        let rows = feed.closed();
        let Some(last) = rows.last() else {
            return false;
        };
        let first = &rows[rows.len().saturating_sub(n)];
        if w.start_ms != first.time || w.end_ms != last.close_time {
            return false;
        }
    }
    true
}
fn visible_match(profile: &Profile, v: &PrimitiveView<'_>) -> bool {
    let Some(w) = profile.window.as_ref() else {
        return false;
    };
    let rect = v.mapping.rect;
    let mut visible = (v.visible.start.min(v.bars.len())..v.visible.end.min(v.bars.len()))
        .filter_map(|i| {
            let x = v.index_to_x(i as f64);
            (x >= rect.left() && x <= rect.right() - 1.).then_some(&v.bars[i])
        });
    let Some(first) = visible.next() else {
        return false;
    };
    let last = visible.last().unwrap_or(first);
    let close = last
        .payload
        .as_ref()
        .and_then(|p| p.get("closeTime"))
        .and_then(Value::as_i64);
    first.time.timestamp_millis() == w.start_ms
        && close.is_some_and(|c| c == w.end_ms || c.checked_add(1) == Some(w.end_ms))
}

#[derive(Clone)]
struct Renderer {
    profile: Arc<Profile>,
    colors: [Color32; 2],
    visible: bool,
    text: Color32,
}
impl Primitive for Renderer {
    fn draw(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass != PrimitivePass::Below {
            return;
        }
        let rect = v.mapping.rect;
        if self.visible && !visible_match(&self.profile, v) {
            p.text(
                rect.right_top() + Vec2::new(-10., 36.),
                Align2::RIGHT_TOP,
                "Realized profile · waiting for matching backend view",
                FontId::proportional(11.),
                self.text,
            );
            return;
        }
        let rects = profile_rects(
            &self.profile.rows,
            rect.width() as f64,
            rect.height() as f64,
            self.profile.dock,
            0.22,
            |p| {
                let y = v.mapping.price_to_y(p);
                y.is_finite().then_some((y - rect.top()) as f64)
            },
        );
        let painter = p.with_clip_rect(rect);
        for r in rects {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(rect.left() + r.x as f32, rect.top() + r.y as f32),
                    Vec2::new(r.width as f32, r.height as f32),
                ),
                0.,
                self.colors[if r.side == Side::Long { 0 } else { 1 }],
            );
        }
        painter.text(
            rect.left_top() + Vec2::new(48., 50.),
            Align2::LEFT_TOP,
            "Realized liquidation profile · received tick USD",
            FontId::proportional(11.),
            self.text,
        );
    }
}
#[derive(Default)]
pub struct View {
    owned: BTreeMap<String, (PrimitiveId, Arc<Profile>, [Color32; 2], bool, Color32)>,
    pub pending: usize,
}
impl View {
    pub fn count(&self) -> usize {
        self.owned.len()
    }
    pub fn sync(&mut self, chart: &mut Chart, feed: &Feed, theme: &Theme, available: bool) {
        let mut desired = BTreeMap::new();
        self.pending = 0;
        if available
            && feed.loaded
            && let Some(doc) = &feed.document
        {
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
                let Some(profile) = data.profile.as_ref() else {
                    continue;
                };
                if profile.rows.is_empty() || data.profile_replay != feed.replay {
                    continue;
                }
                if item
                    .get("paneId")
                    .and_then(Value::as_str)
                    .unwrap_or("price")
                    != "price"
                    || matches!(
                        doc.chart_type.as_str(),
                        "renko" | "kagi" | "point_figure" | "range" | "line_break"
                    )
                    || !window_ready(profile, feed, item)
                {
                    self.pending += 1;
                    continue;
                }
                desired.insert(
                    id.to_owned(),
                    (
                        profile.clone(),
                        profile.colors(theme),
                        mode(item) == RangeMode::Visible,
                        theme.chart.axis_text,
                    ),
                );
            }
        }
        self.owned
            .retain(|id, (handle, profile, colors, visible, text)| {
                if desired.get(id).is_some_and(|(p, c, v, t)| {
                    Arc::ptr_eq(p, profile) && c == colors && v == visible && t == text
                }) {
                    true
                } else {
                    chart.detach_primitive(*handle);
                    false
                }
            });
        for (id, (profile, colors, visible, text)) in desired {
            if !self.owned.contains_key(&id) {
                if let Some(handle) = chart.attach_primitive(
                    SeriesId::MAIN,
                    Renderer {
                        profile: profile.clone(),
                        colors,
                        visible,
                        text,
                    },
                ) {
                    self.owned
                        .insert(id, (handle, profile, colors, visible, text));
                } else {
                    self.pending += 1;
                }
            }
        }
    }
}
