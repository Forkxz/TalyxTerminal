//! Workspace alert stream, independent of the per-chart stream.
//! The backend alone evaluates alerts and delivers notifications. Explicit
//! single-threshold updates preserve the complete backend spec and revision;
//! this stream never fires alerts or executes workspace panel commands.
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
pub struct AlertFields {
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
/// Retain the complete wire record, including channels and condition fields
/// that the read-only panel does not render. Never reconstruct a partial spec.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    fields: AlertFields,
    raw: Value,
}
impl std::ops::Deref for Alert {
    type Target = AlertFields;
    fn deref(&self) -> &AlertFields {
        &self.fields
    }
}
impl<'de> Deserialize<'de> for Alert {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        let fields = serde_json::from_value(raw.clone()).map_err(serde::de::Error::custom)?;
        Ok(Self { fields, raw })
    }
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fired {
    pub id: String,
    pub alert_id: String,
    pub alert_name: Option<String>,
    pub timeframe: Option<String>,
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
pub(crate) fn valid_id(s: &str) -> bool {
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
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_id(&self.alert_id)
            && valid_id(&self.instrument_id)
            && valid_text(&self.symbol)
            && valid_text(&self.message)
            && self.alert_name.as_deref().is_none_or(valid_text)
            && self.timeframe.as_deref().is_none_or(valid_text)
            && self.at >= 0
            && self.bar_time >= 0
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
    pub epoch: u64, // invalidates reviews on every replacement snapshot or reset
    pub alerts: Vec<Alert>, // preserve snapshot / insertion order, including equal prices
    pub health: Option<Health>,
    pub defaults: Option<Defaults>,
    pub fired: Vec<Fired>, // only events received this connection; not historical log
}
impl WorkspaceAlerts {
    pub fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        }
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
                    epoch: self.epoch.wrapping_add(1),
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
const SPEC_FIELDS: [&str; 7] = [
    "target",
    "conditions",
    "frequency",
    "expiresAt",
    "message",
    "name",
    "channels",
];
const RECORD_FIELDS: [&str; 10] = [
    "id",
    "revision",
    "state",
    "reason",
    "source",
    "outdated",
    "createdAt",
    "updatedAt",
    "lastFiredAt",
    "fireCount",
];
impl Alert {
    fn spec(&self) -> Option<Value> {
        let map = self.raw.as_object()?;
        // Fail closed if a future backend adds fields we cannot classify.
        if map.keys().any(|key| {
            !SPEC_FIELDS.contains(&key.as_str()) && !RECORD_FIELDS.contains(&key.as_str())
        }) {
            return None;
        }
        let spec = SPEC_FIELDS
            .into_iter()
            .map(|k| Some((k.to_owned(), map.get(k)?.clone())))
            .collect::<Option<serde_json::Map<String, Value>>>()?;
        let channels = spec.get("channels")?.as_object()?;
        if ["toast", "sound", "mobile"]
            .iter()
            .any(|k| !channels.get(*k).is_some_and(Value::is_boolean))
            || channels.keys().any(|k| {
                ![
                    "toast",
                    "sound",
                    "mobile",
                    "soundId",
                    "soundDuration",
                    "soundVolume",
                ]
                .contains(&k.as_str())
            })
        {
            return None;
        }
        Some(Value::Object(spec))
    }
    pub fn channel_summary(&self) -> String {
        let Some(channels) = self.raw.get("channels").and_then(Value::as_object) else {
            return "unknown".into();
        };
        let enabled = ["toast", "sound", "mobile"]
            .into_iter()
            .filter(|k| channels.get(*k).and_then(Value::as_bool) == Some(true))
            .collect::<Vec<_>>();
        if enabled.is_empty() {
            "none".into()
        } else {
            enabled.join(", ")
        }
    }
    pub fn threshold(&self, doc: &Document, now: i64) -> Option<f64> {
        if self.state != AlertStatus::Active {
            return None;
        }
        self.plain_price(doc, now)
    }
    fn plain_price(&self, doc: &Document, now: i64) -> Option<f64> {
        if self.outdated
            || self.reason.is_some()
            || self.source.is_some()
            || self.expires_at.is_some_and(|t| t <= now)
            || self.revision == u64::MAX
        {
            return None;
        }
        let AlertTarget::Series {
            instrument,
            series,
            chart_id,
        } = &self.target
        else {
            return None;
        };
        if instrument.get("instrumentId") != doc.instrument.get("instrumentId")
            || self.target.instrument_id().is_none()
            || series != &doc.series
            || chart_id.as_ref().is_some_and(|id| id != &doc.id)
        {
            return None;
        }
        // Strict subset of the web drag: only one plain comparison, no
        // channel, volume, drawing, indicator or moving/compound condition.
        if self.conditions.len() != 1 {
            return None;
        }
        let c = &self.conditions[0];
        if !price_field(&c.left)
            || !matches!(
                c.op.as_str(),
                "greater" | "less" | "crossing" | "crossing_up" | "crossing_down"
            )
            || c.right2.is_some()
        {
            return None;
        }
        let spec = self.spec()?;
        let condition = spec.get("conditions")?.get(0)?.as_object()?;
        if condition
            .keys()
            .any(|k| !["left", "op", "right", "right2", "amount", "bars"].contains(&k.as_str()))
            || condition.get("amount").is_some_and(|v| !v.is_null())
            || condition.get("bars").is_some_and(|v| !v.is_null())
        {
            return None;
        }
        let right = c.right.as_ref()?;
        if right.as_object()?.len() != 2 || c.left.as_object()?.len() != 2 {
            return None;
        }
        value(right)
    }
}
/// Immutable confirmed payload. The constructor copies the existing full spec;
/// callers cannot fabricate an arbitrary POST body via the typed Control action.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertPriceUpdate {
    before: Alert,
    spec: Value,
    epoch: u64,
    chart_id: String,
    instrument_id: String,
    new_price: f64,
}
impl AlertPriceUpdate {
    pub fn review(
        state: &WorkspaceAlerts,
        doc: &Document,
        alert_id: &str,
        price: f64,
        now: i64,
    ) -> Option<Self> {
        if !state.ready
            || !price.is_finite()
            || !state
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
        {
            return None;
        }
        let a = state.alerts.iter().find(|a| a.id == alert_id)?;
        if a.threshold(doc, now)? == price {
            return None;
        }
        let mut spec = a.spec()?;
        *spec.pointer_mut("/conditions/0/right/value")? = serde_json::json!(price);
        Some(Self {
            before: a.clone(),
            spec,
            epoch: state.epoch,
            chart_id: doc.id.clone(),
            instrument_id: a.target.instrument_id()?.to_owned(),
            new_price: price,
        })
    }
    pub fn alert_id(&self) -> &str {
        &self.before.id
    }
    pub fn revision(&self) -> u64 {
        self.before.revision
    }
    pub fn price(&self) -> f64 {
        self.new_price
    }
    pub fn same_epoch(&self, state: &WorkspaceAlerts) -> bool {
        state.ready && state.epoch == self.epoch
    }
    pub fn matches_current(&self, state: &WorkspaceAlerts, doc: &Document, now: i64) -> bool {
        self.same_epoch(state)
            && self.chart_id == doc.id
            && doc.instrument.get("instrumentId").and_then(Value::as_str)
                == Some(&self.instrument_id)
            && state
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
            && state
                .alerts
                .iter()
                .any(|a| a == &self.before && a.threshold(doc, now).is_some())
    }
    pub fn request(&self) -> Value {
        serde_json::json!({"alertId":self.before.id,"revision":self.before.revision,"spec":self.spec})
    }
    pub fn matches_record(&self, a: &Alert) -> bool {
        a.valid()
            && a.id == self.before.id
            && a.revision == self.before.revision + 1
            && a.state == AlertStatus::Active
            && a.spec().as_ref() == Some(&self.spec)
    }
    pub fn matches_response(&self, v: Value) -> bool {
        serde_json::from_value::<Alert>(v).is_ok_and(|a| self.matches_record(&a))
    }
    pub fn confirmed_on_stream(&self, state: &WorkspaceAlerts) -> bool {
        self.same_epoch(state) && state.alerts.iter().any(|a| self.matches_record(a))
    }
}

/// Single existing plain-price alert state transition, never a bulk action.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertStateUpdate {
    before: Alert,
    spec: Value,
    epoch: u64,
    chart_id: String,
    instrument: Value,
    series: Value,
    desired: AlertStatus,
}
impl AlertStateUpdate {
    pub fn review(state: &WorkspaceAlerts, doc: &Document, id: &str, now: i64) -> Option<Self> {
        if !state.ready
            || !state
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
        {
            return None;
        }
        let before = state.alerts.iter().find(|a| a.id == id)?;
        let desired = match before.state {
            AlertStatus::Active => AlertStatus::Paused,
            AlertStatus::Paused => AlertStatus::Active,
            _ => return None,
        };
        before.plain_price(doc, now)?;
        let AlertTarget::Series {
            instrument, series, ..
        } = &before.target
        else {
            return None;
        };
        // State changes may restart evaluation. Require the complete instrument
        // identity as well as the series and current document, not merely ID.
        if instrument != &doc.instrument || series != &doc.series {
            return None;
        }
        Some(Self {
            before: before.clone(),
            spec: before.spec()?,
            epoch: state.epoch,
            chart_id: doc.id.clone(),
            instrument: doc.instrument.clone(),
            series: doc.series.clone(),
            desired,
        })
    }
    pub fn original(&self) -> &Alert {
        &self.before
    }
    pub fn alert_id(&self) -> &str {
        &self.before.id
    }
    pub fn revision(&self) -> u64 {
        self.before.revision
    }
    pub fn desired(&self) -> &AlertStatus {
        &self.desired
    }
    pub fn matches_current(&self, state: &WorkspaceAlerts, doc: &Document, now: i64) -> bool {
        self.chart_id == doc.id
            && self.instrument == doc.instrument
            && self.series == doc.series
            && self.epoch == state.epoch
            && Self::review(state, doc, self.alert_id(), now).as_ref() == Some(self)
    }
    pub fn request(&self) -> Value {
        serde_json::json!({"alertId":self.before.id,"revision":self.before.revision,"state":self.desired.as_str()})
    }
    pub fn matches_record(&self, a: &Alert) -> bool {
        a.valid()
            && a.id == self.before.id
            && a.revision == self.before.revision + 1
            && a.state == self.desired
            && a.spec().as_ref() == Some(&self.spec)
    }
    pub fn matches_response(&self, v: Value) -> bool {
        serde_json::from_value::<Alert>(v).is_ok_and(|a| self.matches_record(&a))
    }
    pub fn confirmed_on_stream(&self, state: &WorkspaceAlerts) -> bool {
        state.ready
            && state.epoch == self.epoch
            && state.alerts.iter().any(|a| self.matches_record(a))
    }
}

/// Shared dispatched-intent type used by the one in-flight UI slot.
#[derive(Debug, Clone, PartialEq)]
pub enum AlertMutation {
    Price(AlertPriceUpdate),
    State(AlertStateUpdate),
}
impl From<AlertPriceUpdate> for AlertMutation {
    fn from(v: AlertPriceUpdate) -> Self {
        Self::Price(v)
    }
}
impl From<AlertStateUpdate> for AlertMutation {
    fn from(v: AlertStateUpdate) -> Self {
        Self::State(v)
    }
}
impl AlertMutation {
    pub fn alert_id(&self) -> &str {
        match self {
            Self::Price(u) => u.alert_id(),
            Self::State(u) => u.alert_id(),
        }
    }
    pub fn revision(&self) -> u64 {
        match self {
            Self::Price(u) => u.revision(),
            Self::State(u) => u.revision(),
        }
    }
    pub fn matches_record(&self, a: &Alert) -> bool {
        match self {
            Self::Price(u) => u.matches_record(a),
            Self::State(u) => u.matches_record(a),
        }
    }
    pub fn matches_response(&self, v: Value) -> bool {
        serde_json::from_value::<Alert>(v).is_ok_and(|a| self.matches_record(&a))
    }
    pub fn confirmed_on_stream(&self, state: &WorkspaceAlerts) -> bool {
        match self {
            Self::Price(u) => u.confirmed_on_stream(state),
            Self::State(u) => u.confirmed_on_stream(state),
        }
    }
}

/// A dispatched revision-guarded edit is distinct from an unsent review.
/// The caller owns one immutable authenticated workspace stream for its whole
/// lifetime. Invalidate unsent reviews on epoch changes, but do not discard
/// dispatched intent: its commit may have survived a lost HTTP reply or delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlertAck {
    Waiting,
    Accepted,
    Ambiguous,
    Rejected(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertReconciliation {
    WaitingHttp,
    AwaitingAuthoritative,
    OutcomeUnknown,
    Confirmed,
    DesiredStateObserved,
    CurrentStateDiffers,
    RecordRemoved,
    Rejected(u16),
}
impl AlertReconciliation {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Confirmed
                | Self::DesiredStateObserved
                | Self::CurrentStateDiffers
                | Self::RecordRemoved
                | Self::Rejected(_)
        )
    }
    pub fn label(self) -> String {
        match self {
            Self::WaitingHttp => "Sent explicit revision-guarded update; awaiting HTTP result.".into(),
            Self::AwaitingAuthoritative => "HTTP accepted exact update; awaiting authoritative workspace record.".into(),
            Self::OutcomeUnknown => "Update outcome unknown; awaiting authoritative workspace record. No automatic retry.".into(),
            Self::Confirmed => "HTTP accepted and authoritative workspace record matches exact update.".into(),
            Self::DesiredStateObserved => "Authoritative workspace record matches desired update; HTTP outcome was unconfirmed. No automatic retry.".into(),
            Self::CurrentStateDiffers => "Authoritative workspace record differs or has advanced; original update outcome is not confirmed. No automatic retry.".into(),
            Self::RecordRemoved => "Alert is absent from the authoritative workspace; original update outcome is not confirmed. No automatic retry.".into(),
            Self::Rejected(status) => format!("Chart Host rejected alert update (HTTP {status}); no automatic retry."),
        }
    }
}

#[derive(Debug)]
pub struct SentAlertUpdate {
    update: AlertMutation,
    ack: AlertAck,
}
impl SentAlertUpdate {
    pub fn new(update: impl Into<AlertMutation>) -> Self {
        Self {
            update: update.into(),
            ack: AlertAck::Waiting,
        }
    }
    pub fn update(&self) -> &AlertMutation {
        &self.update
    }
    /// Only the response to the exact dispatched typed action is accepted.
    /// Route-level contract rejections are known; a failed transport, 5xx,
    /// malformed body or unexpected successful record is ambiguous.
    pub fn acknowledge(
        &mut self,
        action: &(impl Clone + Into<AlertMutation>),
        result: Result<&Value, &str>,
        status: Option<u16>,
    ) -> bool {
        if action.clone().into() != self.update || self.ack != AlertAck::Waiting {
            return false;
        }
        self.ack = match (result, status) {
            (Ok(value), Some(200..=299)) if self.update.matches_response(value.clone()) => {
                AlertAck::Accepted
            }
            (Err(_), Some(status @ (404 | 409 | 422))) => AlertAck::Rejected(status),
            _ => AlertAck::Ambiguous,
        };
        true
    }
    /// Reconcile only an authoritative ready/healthy record from the fixed
    /// workspace subscription, not an unsent review, HTTP body or local guess.
    /// A match without matching HTTP confirmation proves current desired
    /// state, not necessarily that this specific requester caused it.
    pub fn reconcile(&self, state: &WorkspaceAlerts) -> AlertReconciliation {
        match self.ack {
            AlertAck::Waiting => return AlertReconciliation::WaitingHttp,
            AlertAck::Rejected(status) => return AlertReconciliation::Rejected(status),
            _ => {}
        }
        let waiting = if self.ack == AlertAck::Accepted {
            AlertReconciliation::AwaitingAuthoritative
        } else {
            AlertReconciliation::OutcomeUnknown
        };
        if !state.ready
            || !state
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
        {
            return waiting;
        }
        let Some(record) = state.alerts.iter().find(|a| a.id == self.update.alert_id()) else {
            return AlertReconciliation::RecordRemoved;
        };
        if self.update.matches_record(record) {
            if self.ack == AlertAck::Accepted {
                AlertReconciliation::Confirmed
            } else {
                AlertReconciliation::DesiredStateObserved
            }
        } else if record.revision > self.update.revision() {
            AlertReconciliation::CurrentStateDiffers
        } else {
            // Initial record or a pre-commit reconnect snapshot: neither
            // proves rejection nor authorizes another send.
            waiting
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

/// A new alert has no client-supplied ID or idempotency key. Unlike updates,
/// even one newly observed identical record cannot prove this caller created it.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertCreate {
    spec: Value,
    epoch: u64,
    before: BTreeSet<(String, u64)>,
}
/// Limit native creation to canonical live OHLCV series already presented by
/// Chart. Verify the original vocabulary.identity.series_id material exactly;
/// never invent a symbol, normalize a different timeframe or change adjustment.
fn create_series_ok(doc: &Document) -> bool {
    use sha2::{Digest, Sha256};
    let Some(i) = doc.instrument["instrumentId"].as_str() else {
        return false;
    };
    let s = &doc.series;
    let Some(tf) = s["timeframe"].as_str() else {
        return false;
    };
    let split = tf.find(|c: char| !c.is_ascii_digit()).unwrap_or(tf.len());
    let (n, unit) = tf.split_at(split);
    if doc.chart_type != "candles"
        || !valid_id(&doc.id)
        || !valid_id(i)
        || i.trim() != i
        || s["instrumentId"].as_str() != Some(i)
        || s["identityVersion"].as_u64() != Some(1)
        || s["capability"] != "ohlcv"
        || n.starts_with('0')
        || n.parse::<u32>().ok().is_none_or(|v| v == 0)
        || !matches!(unit, "s" | "m" | "h" | "d" | "w" | "mo" | "y")
        || !s["referenceKind"].is_null()
        || !s["valueUnit"].is_null()
        || !s["provider"].is_null()
        || !s["key"].is_null()
        || !s["importId"].is_null()
        || s["priceBasis"]
            .as_str()
            .is_none_or(|v| v.is_empty() || v == "reference")
        || s["sessionScope"].as_str().is_none_or(str::is_empty)
        || s["adjustment"].as_str().is_none_or(str::is_empty)
        || !(s["adjustmentAnchor"].is_null()
            || (s["adjustmentAnchor"] == "latest"
                && matches!(s["adjustment"].as_str(), Some("split" | "split_dividend"))))
    {
        return false;
    }
    let payload = BTreeMap::from([
        ("version", serde_json::json!(1)),
        ("instrumentId", serde_json::json!(i)),
        ("capability", s["capability"].clone()),
        ("timeframe", s["timeframe"].clone()),
        ("priceBasis", s["priceBasis"].clone()),
        ("sessionScope", s["sessionScope"].clone()),
        ("adjustment", s["adjustment"].clone()),
    ]);
    let expected = format!(
        "vs1_{:x}",
        Sha256::digest(serde_json::to_vec(&payload).expect("fixed series identity JSON"))
    );
    s["seriesId"].as_str() == Some(expected.as_str())
}
fn creation_scope(state: &WorkspaceAlerts) -> bool {
    state.ready
        && state
            .health
            .as_ref()
            .is_some_and(|h| h.alert_store.state == "ok")
}
#[derive(Debug, Clone, PartialEq)]
pub struct NewPriceAlert {
    pub threshold: f64,
    pub op: String,
    pub frequency: String,
    pub name: String,
    pub message: String,
    pub toast: bool,
}
impl AlertCreate {
    pub fn review(state: &WorkspaceAlerts, doc: &Document, input: &NewPriceAlert) -> Option<Self> {
        if !creation_scope(state)
            || state.alerts.len() >= MAX_ALERTS
            || !create_series_ok(doc)
            || !input.threshold.is_finite()
            || !matches!(
                input.op.as_str(),
                "greater" | "less" | "crossing" | "crossing_up" | "crossing_down"
            )
            || !matches!(
                input.frequency.as_str(),
                "once" | "once_per_bar" | "once_per_bar_close" | "once_per_minute"
            )
            || input.name.chars().count() > 64
            || input.message.chars().count() > 2000
            || input.name.len() > MAX_TEXT
            || input.message.len() > MAX_TEXT
            || input.name.chars().any(char::is_control)
            || input.message.chars().any(|c| c.is_control() && c != '\n')
        {
            return None;
        }
        let name = (!input.name.trim().is_empty()).then_some(input.name.trim());
        let spec = serde_json::json!({
            "target":{"kind":"series","instrument":doc.instrument,"series":doc.series,"chartId":doc.id},
            "conditions":[{"left":{"kind":"price","field":"close"},"op":input.op,
                "right":{"kind":"value","value":if input.threshold == 0. { 0. } else { input.threshold }},"right2":null,"amount":null,"bars":null}],
            "frequency":input.frequency,"name":name,"message":input.message,"expiresAt":null,
            "channels":{"toast":input.toast,"sound":false,"mobile":false,
                "soundId":null,"soundDuration":null,"soundVolume":null}
        });
        if state
            .alerts
            .iter()
            .any(|a| a.spec().as_ref() == Some(&spec))
        {
            return None;
        }
        Some(Self {
            spec,
            epoch: state.epoch,
            before: state
                .alerts
                .iter()
                .map(|a| (a.id.clone(), a.revision))
                .collect(),
        })
    }
    pub fn matches_current(&self, state: &WorkspaceAlerts, doc: &Document) -> bool {
        creation_scope(state)
            && state.epoch == self.epoch
            && state.alerts.len() < MAX_ALERTS
            && self.spec["target"]["chartId"].as_str() == Some(doc.id.as_str())
            && self.spec["target"]["instrument"] == doc.instrument
            && self.spec["target"]["series"] == doc.series
            && create_series_ok(doc)
            && state
                .alerts
                .iter()
                .map(|a| (a.id.clone(), a.revision))
                .collect::<BTreeSet<_>>()
                == self.before
            && !state
                .alerts
                .iter()
                .any(|a| a.spec().as_ref() == Some(&self.spec))
    }
    pub fn spec(&self) -> &Value {
        &self.spec
    }
    pub fn request(&self) -> Value {
        serde_json::json!({"spec":self.spec})
    }
    pub fn key(&self) -> String {
        self.spec.to_string()
    }
    fn new_id(&self, id: &str) -> bool {
        !self.before.iter().any(|(before, _)| before == id)
    }
    pub fn matches_record(&self, a: &Alert) -> bool {
        a.valid() && self.new_id(&a.id) && a.revision == 1 && a.spec().as_ref() == Some(&self.spec)
    }
    pub fn candidates(&self, state: &WorkspaceAlerts) -> Vec<String> {
        if !creation_scope(state) {
            return Vec::new();
        }
        state
            .alerts
            .iter()
            .filter(|a| self.matches_record(a))
            .map(|a| a.id.clone())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    WaitingHttp,
    AwaitingRecord(String),
    Unknown(Option<usize>),
    Confirmed(String),
    RecordDiffers(String),
    Rejected(u16),
}
impl CreateOutcome {
    pub fn terminal(&self) -> bool {
        matches!(
            self,
            Self::Confirmed(_) | Self::RecordDiffers(_) | Self::Rejected(_)
        )
    }
    pub fn label(&self) -> String {
        match self {
            Self::WaitingHttp => "Creation dispatched once; awaiting HTTP result.".into(),
            Self::AwaitingRecord(id) => {
                format!("HTTP returned new ID {id}; awaiting authoritative record.")
            }
            Self::Unknown(Some(n)) => format!(
                "Creation outcome unknown; {n} matching new record(s) observed. Cannot attribute any to this request. No retry."
            ),
            Self::Unknown(None) => {
                "Creation outcome unknown; no verified current workspace records. No retry.".into()
            }
            Self::Confirmed(id) => {
                format!("HTTP and authoritative workspace confirm created alert {id}.")
            }
            Self::RecordDiffers(id) => {
                format!("HTTP returned {id}, but current record differs or advanced. No retry.")
            }
            Self::Rejected(status) => {
                format!("Chart Host rejected creation (HTTP {status}). No retry.")
            }
        }
    }
}
#[derive(Debug)]
pub struct SentAlertCreate {
    review: AlertCreate,
    ack: CreateOutcome,
}
impl SentAlertCreate {
    pub fn new(review: AlertCreate) -> Self {
        Self {
            review,
            ack: CreateOutcome::WaitingHttp,
        }
    }
    pub fn acknowledge(
        &mut self,
        review: &AlertCreate,
        response: Result<&Value, &str>,
        status: Option<u16>,
    ) -> bool {
        if review != &self.review || self.ack != CreateOutcome::WaitingHttp {
            return false;
        }
        self.ack = match (response, status) {
            (Ok(v), Some(200..=299)) => serde_json::from_value::<Alert>(v.clone())
                .ok()
                .filter(|a| self.review.matches_record(a))
                .map(|a| CreateOutcome::AwaitingRecord(a.id.to_owned()))
                .unwrap_or(CreateOutcome::Unknown(None)),
            (Err(_), Some(s @ (400 | 404 | 409 | 422))) => CreateOutcome::Rejected(s),
            _ => CreateOutcome::Unknown(None),
        };
        true
    }
    pub fn reconcile(&self, state: &WorkspaceAlerts) -> CreateOutcome {
        if !creation_scope(state) {
            return self.ack.clone();
        }
        match &self.ack {
            CreateOutcome::AwaitingRecord(id) => match state.alerts.iter().find(|a| &a.id == id) {
                Some(a) if self.review.matches_record(a) => CreateOutcome::Confirmed(id.clone()),
                Some(_) => CreateOutcome::RecordDiffers(id.clone()),
                None => self.ack.clone(),
            },
            CreateOutcome::Unknown(_) => {
                CreateOutcome::Unknown(Some(self.review.candidates(state).len()))
            }
            _ => self.ack.clone(),
        }
    }
}
