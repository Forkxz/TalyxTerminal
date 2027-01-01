//! The renderer is deliberately downstream of Talyx's canonical series.
use crate::wire::Bar;
use egui_charts::{ChartType, model::Bar as RenderBar};
use std::sync::Arc;

/// egui-charts validates volume as finite; render null volume with a zero placeholder
/// while retaining the original null (and exact timestamps) in the domain payload.
pub fn render_bar(bar: &Bar) -> Option<RenderBar> {
    let time = chrono::DateTime::from_timestamp_millis(bar.time)?;
    let mut rendered = RenderBar::new(
        time,
        bar.open,
        bar.high,
        bar.low,
        bar.close,
        bar.volume.unwrap_or(0.0),
    );
    rendered.payload = Some(Arc::new(serde_json::json!({
        "closeTime": bar.close_time, "sourceTime": bar.source_time, "volume": bar.volume
    })));
    Some(rendered)
}

/// Compare every public field of the pinned renderer's plain Bar with
/// exactly the adapter's canonical output, without allocating a JSON map.
/// No reliance on a caller agreeing not to mutate the public widget.
pub(crate) fn same_plain_row(native: &RenderBar, raw: &Bar) -> bool {
    use serde_json::Value;
    let same_f64 = |a: f64, b: f64| a.to_bits() == b.to_bits();
    if chrono::DateTime::from_timestamp_millis(raw.time) != Some(native.time)
        || !same_f64(native.open, raw.open)
        || !same_f64(native.high, raw.high)
        || !same_f64(native.low, raw.low)
        || !same_f64(native.close, raw.close)
        || !same_f64(native.volume, raw.volume.unwrap_or(0.))
        || native.colors.is_some()
    {
        return false;
    }
    let Some(payload) = native.payload.as_deref().and_then(Value::as_object) else {
        return false;
    };
    payload.len() == 3
        && payload.get("closeTime") == Some(&Value::from(raw.close_time))
        && payload.get("sourceTime")
            == Some(&raw.source_time.map(Value::from).unwrap_or(Value::Null))
        && match raw.volume {
            Some(v) => {
                payload.get("volume") == Some(&Value::from(v))
                    && payload
                        .get("volume")
                        .and_then(Value::as_f64)
                        .is_some_and(|n| same_f64(n, v))
            }
            None => payload.get("volume") == Some(&Value::Null),
        }
}

/// Special projected chart types already arrive from Talyx in display-bar order.
/// Do not run native projections a second time.
pub fn document_renderer(kind: &str) -> ChartType {
    match kind {
        "bars" => ChartType::Bars,
        "hollow_candles" => ChartType::HollowCandles,
        "columns" => ChartType::Columns,
        "line" => ChartType::Line,
        "line_markers" => ChartType::LineWithMarkers,
        "step_line" => ChartType::StepLine,
        "area" => ChartType::Area,
        "hlc_area" => ChartType::HlcArea,
        "baseline" => ChartType::Baseline,
        "high_low" => ChartType::HighLow,
        _ => ChartType::Candles,
    }
}
