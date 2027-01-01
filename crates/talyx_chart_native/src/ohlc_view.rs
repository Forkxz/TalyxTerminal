//! Render Pine's four worker-provided OHLC columns without recomputing the bars.
//! Match the web candles() color channels: NA is not an unnamed color.
use crate::{
    feed::Feed,
    series::{IndicatorData, plot_rows},
    series_view::parse_color,
};
use eframe::egui::Color32;
use egui_charts::model::{Bar, BarColors};
use serde_json::Value;

pub fn is_ohlc(meta: &Value) -> bool {
    matches!(
        meta.get("kind").and_then(Value::as_str),
        Some("candle" | "bar")
    )
}
fn text<'a>(meta: &'a Value, key: &str) -> Option<&'a str> {
    meta.get(key)?.as_str()
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    Na,
    Unnamed,
    Color(Color32),
}
impl Paint {
    fn fallback(self, other: Self) -> Self {
        if self == Self::Unnamed { other } else { self }
    }
    fn native(self) -> Color32 {
        match self {
            Self::Color(c) => c,
            _ => Color32::TRANSPARENT,
        }
    }
}
/// Pine color 'na' always wins over a user's override; null/missing
/// dynamic rows fall back to the static metadata's channel.
fn drawn(user: Option<Color32>, script: Option<&str>) -> Paint {
    if script == Some("na") {
        Paint::Na
    } else {
        user.or_else(|| script.and_then(parse_color))
            .map_or(Paint::Unnamed, Paint::Color)
    }
}
fn channel<'a>(row: Option<&'a Value>, fallback: Option<&'a str>, part: usize) -> Option<&'a str> {
    row.and_then(|r| if r.is_array() { r.get(part) } else { Some(r) })
        .and_then(Value::as_str)
        .or(fallback)
}

pub struct OhlcRows {
    pub bars: Vec<Bar>,
    pub pending: bool,
    pub legend_color: Color32,
    pub terminal_label: bool,
}
pub fn plan(
    feed: &Feed,
    data: &IndicatorData,
    meta: &Value,
    user_color: Option<&str>,
    fallback: Color32,
) -> OhlcRows {
    let plot = text(meta, "id").unwrap_or("");
    let candle = text(meta, "kind") == Some("candle");
    let user = user_color.and_then(parse_color);
    let static_body = text(meta, "color");
    let static_wick = text(meta, "wickcolor");
    let static_border = text(meta, "bordercolor");
    // The web's nextColor chooses an explicit user color, then script, then palette.
    let legend_color = user
        .or_else(|| static_body.and_then(parse_color))
        .unwrap_or(fallback);
    let fallback_body = Paint::Color(legend_color);
    let body_static = drawn(user, static_body).fallback(fallback_body);
    let wick_static = drawn(user, static_wick).fallback(body_static);
    let border_static = drawn(user, static_border).fallback(body_static);
    // Dynamic metadata before the first color column arrives still uses static paint.
    let dynamic = meta.get("dynamic").and_then(Value::as_bool) == Some(true)
        && data.color_rows.contains_key(plot);
    let columns = ["open", "high", "low", "close"].map(|k| format!("{plot} ({k})"));
    let (rows, future) = plot_rows(feed, meta);
    let mut pending = future;
    let bars = rows
        .into_iter()
        .filter_map(|row| {
            let time = chrono::DateTime::from_timestamp_millis(row.target_time)?;
            let [Some(open), Some(high), Some(low), Some(close)] = columns
                .each_ref()
                .map(|k| data.rows.value(k, row.source_time))
            else {
                return Some(Bar::whitespace(time));
            };
            // The widget rejects malformed OHLC ranges. Keep this logical slot
            // as whitespace/pending instead of normalizing/fabricating a price.
            if high < open.max(close) || low > open.min(close) {
                pending = true;
                return Some(Bar::whitespace(time));
            }
            let (body, wick, border, hidden) = if dynamic {
                let raw = data.color(plot, row.source_time);
                let body = drawn(user, channel(raw, static_body, 0));
                if candle {
                    let body_fallback = body.fallback(fallback_body);
                    let wick = drawn(user, channel(raw, static_wick, 1)).fallback(body_fallback);
                    let border =
                        drawn(user, channel(raw, static_border, 2)).fallback(body_fallback);
                    // The web emits transparent body for an unnamed dynamic body,
                    // but gives the wick/border the fallback when they name none.
                    (
                        body,
                        wick,
                        border,
                        body == Paint::Na && wick == Paint::Na && border == Paint::Na,
                    )
                } else {
                    (
                        body.fallback(fallback_body),
                        Paint::Na,
                        Paint::Na,
                        body == Paint::Na,
                    )
                }
            } else {
                (
                    body_static,
                    wick_static,
                    border_static,
                    body_static == Paint::Na
                        && (!candle || (wick_static == Paint::Na && border_static == Paint::Na)),
                )
            };
            if hidden {
                return Some(Bar::whitespace(time));
            }
            // No actual volume column is part of plotcandle/plotbar; zero is
            // the upstream widget's required non-negative rendering placeholder.
            let mut bar = Bar::new(time, open, high, low, close, 0.);
            let mut colors = BarColors::default();
            colors.color = Some(body.native());
            if candle {
                colors.wick = Some(wick.native());
                colors.border = Some(border.native());
            }
            bar.colors = Some(Box::new(colors));
            Some(bar)
        })
        .collect::<Vec<_>>();
    let terminal_label = !future
        && bars.last().is_some_and(|b| {
            !b.is_whitespace()
                && b.colors
                    .as_ref()
                    .and_then(|c| c.color)
                    .is_some_and(|color| color != Color32::TRANSPARENT)
        });
    OhlcRows {
        bars,
        pending,
        legend_color,
        terminal_label,
    }
}
