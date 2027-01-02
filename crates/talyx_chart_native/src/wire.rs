//! The private Chart websocket protocol, matching modules/chart/frontend/wire.ts.
//! UTC milliseconds are preserved, including closeTime and nullable volume.
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WireError {
    #[error("invalid chart JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unequal bar column lengths")]
    ColumnLength,
    #[error("invalid bar at UTC millisecond {0}")]
    InvalidBar(i64),
    #[error("bars arrived out of time order")]
    Unordered,
    #[error("splice requires a valid start index")]
    InvalidSplice,
    #[error("invalid or over-limit workspace alert data")]
    InvalidWorkspace,
    #[error("invalid or over-limit Pine script drawing data")]
    InvalidScriptDrawing,
    #[error("invalid or over-limit estimated liquidation heatmap")]
    InvalidHeatmap,
    #[error("invalid realized liquidation profile")]
    InvalidProfile,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bar {
    pub time: i64,
    pub close_time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: Option<f64>,
    #[serde(default)]
    pub source_time: Option<i64>,
}

impl Bar {
    pub fn validate(&self) -> Result<(), WireError> {
        if chrono::DateTime::from_timestamp_millis(self.time).is_none()
            || chrono::DateTime::from_timestamp_millis(self.close_time).is_none()
            || self
                .source_time
                .is_some_and(|source| self.close_time < source)
            || [self.open, self.high, self.low, self.close]
                .iter()
                .any(|v| !v.is_finite())
            || self.high < self.open.max(self.close)
            || self.low > self.open.min(self.close)
            || self.low > self.high
            || self.volume.is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err(WireError::InvalidBar(self.time));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Replace,
    Append,
    Splice,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BarColumns {
    pub time: Vec<i64>,
    pub close_time: Vec<i64>,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<Option<f64>>,
    pub source_time: Option<Vec<i64>>,
}

impl BarColumns {
    pub fn into_bars(self) -> Result<Vec<Bar>, WireError> {
        let count = self.time.len();
        if [
            self.close_time.len(),
            self.open.len(),
            self.high.len(),
            self.low.len(),
            self.close.len(),
            self.volume.len(),
        ]
        .into_iter()
        .any(|n| n != count)
            || self.source_time.as_ref().is_some_and(|v| v.len() != count)
        {
            return Err(WireError::ColumnLength);
        }
        let mut bars = Vec::with_capacity(count);
        for i in 0..count {
            let bar = Bar {
                time: self.time[i],
                close_time: self.close_time[i],
                open: self.open[i],
                high: self.high[i],
                low: self.low[i],
                close: self.close[i],
                volume: self.volume[i],
                source_time: self.source_time.as_ref().map(|v| v[i]),
            };
            bar.validate()?;
            if bars.last().is_some_and(|last: &Bar| bar.time <= last.time) {
                return Err(WireError::Unordered);
            }
            bars.push(bar);
        }
        Ok(bars)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceFormat {
    pub precision: u32,
    pub min_move: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BarsFrame {
    pub op: Operation,
    #[serde(default)]
    pub replay: bool,
    pub start: Option<usize>,
    pub price_format: Option<PriceFormat>,
    #[serde(default)]
    pub has_more_before: bool,
    #[serde(default)]
    pub has_more_after: bool,
    #[serde(default)]
    pub limit_reached: bool,
    #[serde(default)]
    pub partial: bool,
    #[serde(default)]
    pub live_only: bool,
    pub window_rows: Option<usize>,
    pub box_size: Option<f64>,
    #[serde(flatten)]
    pub columns: BarColumns,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub id: String,
    pub instrument: Value,
    pub series: Value,
    pub chart_type: String,
    #[serde(default)]
    pub projection: Value,
    #[serde(default)]
    pub display: Value,
    #[serde(default)]
    pub indicators: Vec<Value>,
    #[serde(default)]
    pub drawings: Value,
    #[serde(default)]
    pub panes: Vec<Value>,
    #[serde(default)]
    pub comparisons: Vec<Value>,
    #[serde(default)]
    pub layers: Vec<Value>,
}
impl Document {
    pub fn symbol(&self) -> &str {
        self.instrument
            .get("displaySymbol")
            .or_else(|| self.instrument.get("symbol"))
            .and_then(Value::as_str)
            .or_else(|| self.instrument.get("instrumentId").and_then(Value::as_str))
            .unwrap_or("Chart")
    }
    pub fn timeframe(&self) -> &str {
        self.series
            .get("timeframe")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
    }
    pub fn same_series(&self, other: &Self) -> bool {
        same_identity(&self.instrument, &other.instrument, "instrumentId")
            && same_identity(&self.series, &other.series, "seriesId")
            && self.chart_type == other.chart_type
            && self.projection == other.projection
    }
    // Original flows.series_spec groups these ordinary chart types into one
    // standard canonical feed. A type-only Document change therefore need not
    // emit another Bars replacement. Retain rows only for the exact unchanged
    // chart, instrument, series and projection, never a projected generation.
    // same_series remains the stricter visual/indicator ownership boundary.
    pub fn same_canonical_rows(&self, other: &Self) -> bool {
        self.same_series(other)
            || (self.id == other.id
                && self.instrument == other.instrument
                && self.series == other.series
                && self.projection == other.projection
                && ordinary_chart_type(&self.chart_type)
                && ordinary_chart_type(&other.chart_type))
    }
}

pub(crate) fn ordinary_chart_type(kind: &str) -> bool {
    matches!(
        kind,
        "candles"
            | "bars"
            | "hollow_candles"
            | "columns"
            | "line"
            | "line_markers"
            | "step_line"
            | "area"
            | "hlc_area"
            | "baseline"
            | "high_low"
    )
}

fn same_identity(a: &Value, b: &Value, key: &str) -> bool {
    match (a.get(key), b.get(key)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowOp {
    Replace,
    Append,
    Update,
    Splice,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorFrame {
    pub instance_id: String,
    pub op: RowOp,
    pub time: Vec<i64>,
    pub values: BTreeMap<String, Vec<Option<f64>>>,
    #[serde(default)]
    pub colors: BTreeMap<String, Vec<Value>>,
    pub start: Option<usize>,
    pub meta: Option<Vec<Value>>,
    pub behind_chart: Option<bool>,
    pub no_scale: Option<bool>,
    pub status_text: Option<String>,
    pub drawings: Option<Value>,
    pub drawing_changes: Option<Value>,
    pub bar_index_offset: Option<i64>,
    pub profile_rows: Option<Value>,
    pub profile_dock: Option<String>,
    pub profile_colors: Option<Value>,
    pub profile_window: Option<Value>,
    pub heatmap_grid: Option<Value>,
    pub replay: Option<bool>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonFrame {
    pub comparison_id: String,
    pub op: RowOp,
    pub time: Vec<i64>,
    pub value: Vec<Option<f64>>,
    pub price_format: Option<PriceFormat>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Navigation {
    pub request_id: String,
    pub op: String,
    pub at: Option<i64>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub auto_scale: Option<bool>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    Document {
        revision: u64,
        document: Document,
        #[serde(rename = "drawingGroup")]
        drawing_group: Option<String>,
    },
    Bars(Box<BarsFrame>),
    Update {
        bar: Bar,
        #[serde(default)]
        replay: bool,
    },
    PriceFormat {
        #[serde(rename = "priceFormat")]
        price_format: PriceFormat,
    },
    Status {
        state: String,
        problem: Option<Value>,
        since: i64,
        #[serde(rename = "delayMinutes")]
        delay_minutes: Option<f64>,
    },
    Replay {
        active: bool,
        at: Option<i64>,
        end: bool,
    },
    Navigate(Navigation),
    Indicator(Box<IndicatorFrame>),
    Comparison(Box<ComparisonFrame>),
    IndicatorError {
        #[serde(rename = "instanceId")]
        instance_id: String,
        message: String,
    },
    // Remaining event families are explicitly tracked but not rendered in this first migration.
    #[serde(other)]
    Unsupported,
}

#[derive(Debug, Clone)]
pub enum Message {
    Frame(Frame),
    Workspace(crate::workspace_alerts::WorkspaceFrame),
    End(Option<Value>),
}
pub fn parse(payload: &[u8]) -> Result<Message, WireError> {
    let value: Value = serde_json::from_slice(payload)?;
    if let Some(end) = value
        .get("end")
        .filter(|_| value.as_object().is_some_and(|obj| obj.len() == 1))
    {
        return Ok(Message::End((!end.is_null()).then(|| end.clone())));
    }
    Ok(Message::Frame(serde_json::from_value(value)?))
}

/// Parse the separately authorized workspace stream, not chart frames.
pub fn parse_workspace(payload: &[u8]) -> Result<Message, WireError> {
    if payload.len() > crate::workspace_alerts::MAX_WORKSPACE_BYTES {
        return Err(WireError::InvalidWorkspace);
    }
    let value: Value = serde_json::from_slice(payload)?;
    if let Some(end) = value
        .get("end")
        .filter(|_| value.as_object().is_some_and(|o| o.len() == 1))
    {
        return Ok(Message::End((!end.is_null()).then(|| end.clone())));
    }
    Ok(Message::Workspace(
        crate::workspace_alerts::parse_frame(value).map_err(|_| WireError::InvalidWorkspace)?,
    ))
}
