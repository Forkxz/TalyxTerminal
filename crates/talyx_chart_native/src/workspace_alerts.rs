//! Read-only workspace alert stream, independent of the per-chart stream.
//! The backend alone evaluates alerts and delivers notifications. Native UI
//! never sends writes, fires alerts, or executes workspace panel commands.
use crate::{series_view::parse_color, wire::Document};
use eframe::egui::Color32;
use egui_charts::{
    model::{LineStyle, PriceLine},
    widget::{Chart, PriceLineId, SeriesId},
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

pub const MAX_WORKSPACE_BYTES: usize = 8_000_000;
const MAX_ALERTS: usize = 2000;
const MAX_FIRED: usize = 100;
const MAX_TEXT: usize = 4096;

#[derive(Debug, Error)]
#[error("Invalid or out-of-sequence workspace alert frame")]
pub struct WorkspaceError;
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertStatus {
    Active,
    Paused,
    Triggered,
    Expired,
}
impl AlertStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Triggered => "triggered",
            Self::Expired => "expired",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlertTarget {
    Series {
        instrument: Value,
        series: Value,
        #[serde(rename = "chartId")]
        chart_id: Option<String>,
    },
    Watchlist {
        #[serde(rename = "watchlistId")]
        watchlist_id: String,
        timeframe: String,
    },
}
impl AlertTarget {
    pub fn instrument_id(&self) -> Option<&str> {
        match self {
            Self::Series { instrument, .. } => instrument.get("instrumentId")?.as_str(),
            _ => None,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Self::Series {
                instrument, series, ..
            } => format!(
                "{} · {}",
                instrument
                    .get("displaySymbol")
                    .or_else(|| instrument.get("symbol"))
                    .and_then(Value::as_str)
                    .or_else(|| self.instrument_id())
                    .unwrap_or("Instrument"),
                series
                    .get("timeframe")
                    .and_then(Value::as_str)
                    .unwrap_or("")
            ),
            Self::Watchlist {
                watchlist_id,
                timeframe,
            } => format!("Watchlist {watchlist_id} · {timeframe}"),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AlertCondition {
    pub left: Value,
    pub op: String,
    pub right: Option<Value>,
    pub right2: Option<Value>,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub id: String,
    pub revision: u64,
    pub state: AlertStatus,
    pub target: AlertTarget,
    pub conditions: Vec<AlertCondition>,
    pub frequency: String,
    pub name: Option<String>,
    pub message: String,
    pub created_at: i64,
    pub last_fired_at: Option<i64>,
    pub fire_count: u64,
    pub outdated: bool,
    pub reason: Option<Value>,
    pub source: Option<Value>,
    pub expires_at: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fired {
    pub id: String,
    pub alert_id: String,
    pub alert_name: Option<String>,
    pub at: i64,
    pub bar_time: i64,
    pub instrument_id: String,
    pub symbol: String,
    pub message: String,
    pub delivered: BTreeMap<String, String>,
    pub value: Option<f64>,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HealthStatus {
    pub state: String,
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub pine: HealthStatus,
    pub alert_store: HealthStatus,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Defaults {
    pub toast: bool,
    pub sound: bool,
    #[serde(default)]
    pub mobile: bool,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkspaceFrame {
    Snapshot {
        alerts: Vec<Alert>,
        #[serde(rename = "alertDefaults")]
        alert_defaults: Defaults,
        health: Health,
    },
    Alert {
        value: Alert,
    },
    AlertRemoved {
        id: String,
    },
    Fired {
        event: Fired,
    },
    FiredCleared {
        id: Option<String>,
    },
    Health {
        #[serde(flatten)]
        health: Health,
    },
    AlertDefaults {
        value: Defaults,
    },
    // Other workspace families carry commands/catalog/templates etc. They
    // are explicitly ignored here; no chart navigation or actions are executed.
    #[serde(other)]
    Ignored,
}
fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
fn valid_text(s: &str) -> bool {
    s.len() <= MAX_TEXT
}
fn valid_operand(v: &Value) -> bool {
    match v.get("kind").and_then(Value::as_str) {
        Some("value") => v
            .get("value")
            .and_then(Value::as_f64)
            .is_some_and(f64::is_finite),
        Some("price") => matches!(
            v.get("field").and_then(Value::as_str),
            Some("close" | "open" | "high" | "low" | "hl2" | "hlc3" | "ohlc4" | "volume")
        ),
        Some("indicator" | "drawing" | "alertcondition") => v.is_object(),
        _ => false,
    }
}
fn valid_health(h: &Health) -> bool {
    matches!(
        h.pine.state.as_str(),
        "ok" | "starting" | "restarting" | "down"
    ) && matches!(h.alert_store.state.as_str(), "ok" | "failing")
        && h.pine.reason.as_deref().is_none_or(valid_text)
        && h.alert_store.reason.as_deref().is_none_or(valid_text)
}
impl Alert {
    fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.revision > 0
            && self.name.as_deref().is_none_or(valid_text)
            && valid_text(&self.message)
            && matches!(
                self.frequency.as_str(),
                "once" | "once_per_bar" | "once_per_bar_close" | "once_per_minute"
            )
            && match &self.target {
                AlertTarget::Series {
                    instrument,
                    series,
                    chart_id,
                } => {
                    self.target.instrument_id().is_some_and(valid_id)
                        && instrument.is_object()
                        && series.is_object()
                        && chart_id.as_deref().is_none_or(valid_id)
                }
                AlertTarget::Watchlist {
                    watchlist_id,
                    timeframe,
                } => valid_id(watchlist_id) && valid_id(timeframe),
            }
            && !self.conditions.is_empty()
            && self.conditions.len() <= 5
            && self.conditions.iter().all(|c| {
                valid_id(&c.op)
                    && valid_operand(&c.left)
                    && c.right.as_ref().is_none_or(valid_operand)
                    && c.right2.as_ref().is_none_or(valid_operand)
            })
    }
}
impl Fired {
    fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_id(&self.alert_id)
            && valid_id(&self.instrument_id)
            && valid_text(&self.symbol)
            && valid_text(&self.message)
            && self.alert_name.as_deref().is_none_or(valid_text)
            && self.value.is_none_or(f64::is_finite)
            && self.delivered.len() <= 16
            && self
                .delivered
                .iter()
                .all(|(k, v)| valid_id(k) && matches!(v.as_str(), "sent" | "failed"))
    }
}
/// Parse only the exact workspace stream, not a chart frame. Reject oversized
/// bodies and malformed alerts before any existing state is changed.
pub fn parse_frame(value: Value) -> Result<WorkspaceFrame, WorkspaceError> {
    if !value.is_object() || value.get("type").and_then(Value::as_str).is_none() {
        return Err(WorkspaceError);
    }
    let bounded = |v: &Value| serde_json::to_vec(v).is_ok_and(|b| b.len() <= 32_768);
    match value["type"].as_str() {
        Some("snapshot")
            if !value["alerts"]
                .as_array()
                .is_some_and(|a| a.len() <= MAX_ALERTS && a.iter().all(bounded)) =>
        {
            return Err(WorkspaceError);
        }
        Some("alert") if !bounded(&value["value"]) => return Err(WorkspaceError),
        Some("fired") if !bounded(&value["event"]) => return Err(WorkspaceError),
        _ => {}
    }
    let f: WorkspaceFrame = serde_json::from_value(value).map_err(|_| WorkspaceError)?;
    let valid = match &f {
        WorkspaceFrame::Snapshot { alerts, health, .. } => {
            let mut ids = BTreeSet::new();
            alerts.len() <= MAX_ALERTS
                && valid_health(health)
                && alerts.iter().all(|a| a.valid() && ids.insert(&a.id))
        }
        WorkspaceFrame::Alert { value } => value.valid(),
        WorkspaceFrame::AlertRemoved { id } => valid_id(id),
        WorkspaceFrame::Fired { event } => event.valid(),
        WorkspaceFrame::FiredCleared { id } => id.as_deref().is_none_or(valid_id),
        WorkspaceFrame::Health { health } => valid_health(health),
        _ => true,
    };
    valid.then_some(f).ok_or(WorkspaceError)
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkspaceAlerts {
    pub ready: bool,
    pub alerts: Vec<Alert>, // preserve snapshot / insertion order, including equal prices
    pub health: Option<Health>,
    pub defaults: Option<Defaults>,
    pub fired: Vec<Fired>, // only events received this connection; not historical log
}
impl WorkspaceAlerts {
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn apply(&mut self, f: WorkspaceFrame) -> Result<bool, WorkspaceError> {
        if !self.ready && !matches!(f, WorkspaceFrame::Snapshot { .. }) {
            return Err(WorkspaceError);
        }
        match f {
            WorkspaceFrame::Snapshot {
                alerts,
                health,
                alert_defaults,
            } => {
                *self = Self {
                    ready: true,
                    alerts,
                    health: Some(health),
                    defaults: Some(alert_defaults),
                    fired: vec![],
                };
                Ok(true)
            }
            WorkspaceFrame::Alert { value } => {
                if let Some(old) = self.alerts.iter_mut().find(|a| a.id == value.id) {
                    // Equal revisions are legitimate firing/health updates.
                    if value.revision < old.revision {
                        return Err(WorkspaceError);
                    }
                    let change = *old != value;
                    *old = value;
                    Ok(change)
                } else {
                    if self.alerts.len() >= MAX_ALERTS {
                        return Err(WorkspaceError);
                    }
                    self.alerts.push(value);
                    Ok(true)
                }
            }
            WorkspaceFrame::AlertRemoved { id } => {
                let n = self.alerts.len();
                self.alerts.retain(|a| a.id != id);
                Ok(n != self.alerts.len())
            }
            WorkspaceFrame::Fired { event } => {
                if let Some(old) = self.fired.iter_mut().find(|f| f.id == event.id) {
                    let changed = *old != event;
                    *old = event;
                    Ok(changed)
                } else {
                    self.fired.push(event);
                    if self.fired.len() > MAX_FIRED {
                        self.fired.remove(0);
                    }
                    Ok(true)
                }
            }
            WorkspaceFrame::FiredCleared { id } => {
                let n = self.fired.len();
                self.fired
                    .retain(|f| id.as_ref().is_some_and(|id| *id != f.id));
                Ok(n != self.fired.len())
            }
            WorkspaceFrame::Health { health } => {
                let changed = self.health.as_ref() != Some(&health);
                self.health = Some(health);
                Ok(changed)
            }
            WorkspaceFrame::AlertDefaults { value } => {
                let changed = self.defaults.as_ref() != Some(&value);
                self.defaults = Some(value);
                Ok(changed)
            }
            WorkspaceFrame::Ignored => Ok(false),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct AlertLine {
    pub alert_id: String,
    pub price: f64,
    /// Original web prefers a later single-value alert at a duplicate price.
    /// This field is a selection fact, NOT an available native drag action.
    pub single_value: bool,
}
fn value(v: &Value) -> Option<f64> {
    (v.get("kind").and_then(Value::as_str) == Some("value"))
        .then(|| v.get("value")?.as_f64())
        .flatten()
        .filter(|n| n.is_finite())
}
fn price_field(v: &Value) -> bool {
    v.get("kind").and_then(Value::as_str) == Some("price")
        && v.get("field")
            .and_then(Value::as_str)
            .is_some_and(|f| f != "volume")
}
pub fn lines_from_alerts(state: &WorkspaceAlerts, instrument: &str) -> Vec<AlertLine> {
    if !state.ready || instrument.is_empty() {
        return vec![];
    }
    let mut map: BTreeMap<u64, AlertLine> = BTreeMap::new();
    for a in &state.alerts {
        if a.state != AlertStatus::Active || a.target.instrument_id() != Some(instrument) {
            continue;
        }
        let single = a
            .conditions
            .iter()
            .flat_map(|c| [c.right.as_ref(), c.right2.as_ref()])
            .flatten()
            .filter(|v| value(v).is_some())
            .count()
            == 1;
        for c in a.conditions.iter().filter(|c| price_field(&c.left)) {
            for p in [c.right.as_ref(), c.right2.as_ref()]
                .into_iter()
                .flatten()
                .filter_map(value)
            {
                let key = if p == 0. { 0 } else { p.to_bits() };
                if map
                    .get(&key)
                    .is_none_or(|existing| !existing.single_value && single)
                {
                    map.insert(
                        key,
                        AlertLine {
                            alert_id: a.id.clone(),
                            price: p,
                            single_value: single,
                        },
                    );
                }
            }
        }
    }
    let mut out = map.into_values().collect::<Vec<_>>();
    out.sort_by(|a, b| a.price.total_cmp(&b.price));
    out
}
#[derive(Clone, Debug, PartialEq)]
struct Look {
    color: Color32,
    width: f32,
    style: LineStyle,
}
fn look(doc: &Document, accent: Color32) -> Look {
    let l = doc.display.get("alertLine");
    Look {
        color: l
            .and_then(|v| v.get("color"))
            .and_then(Value::as_str)
            .and_then(parse_color)
            .unwrap_or(accent),
        width: l
            .and_then(|v| v.get("width"))
            .and_then(Value::as_f64)
            .unwrap_or(1.)
            .clamp(1., 4.) as f32,
        style: match l.and_then(|v| v.get("style")).and_then(Value::as_str) {
            Some("solid") => LineStyle::Solid,
            Some("dotted") => LineStyle::Dotted,
            _ => LineStyle::Dashed,
        },
    }
}
#[derive(Default)]
pub struct AlertLineView {
    owned: Vec<PriceLineId>,
    previous: Vec<AlertLine>,
    look: Option<Look>,
}
impl AlertLineView {
    pub fn count(&self) -> usize {
        self.owned.len()
    }
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        doc: Option<&Document>,
        state: &WorkspaceAlerts,
        accent: Color32,
    ) {
        let lines = doc
            .and_then(|d| d.instrument.get("instrumentId"))
            .and_then(Value::as_str)
            .map(|id| lines_from_alerts(state, id))
            .unwrap_or_default();
        let look = doc.map(|d| look(d, accent));
        if self.previous == lines
            && self.look == look
            && self.owned.len() == lines.len()
            && self.owned.iter().all(|id| chart.price_line(*id).is_some())
        {
            return;
        }
        for id in self.owned.drain(..) {
            chart.remove_price_line(id);
        }
        if let Some(l) = &look {
            for line in &lines {
                // Native axis label approximates the original custom main-axis tag.
                if let Some(id) = chart.add_price_line(
                    SeriesId::MAIN,
                    PriceLine::new(line.price, l.color)
                        .with_width(l.width)
                        .with_style(l.style)
                        .with_title("Alert")
                        .with_axis_label(true),
                ) {
                    self.owned.push(id)
                }
            }
        }
        self.previous = lines;
        self.look = look;
    }
}
