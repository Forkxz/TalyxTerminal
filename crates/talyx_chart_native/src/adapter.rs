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
