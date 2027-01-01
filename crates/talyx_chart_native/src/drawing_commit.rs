//! Explicit reviewable drawing mutations at the exact active Chart revision.
//! Stored geometry stays a read-only canvas preview; its anchors can be edited explicitly.
//! No workspace save, bulk replace, sync peers, or automatic retry.
use crate::feed::Feed;
use egui_charts::{
    drawings::DrawingToolType,
    model::LineStyle,
    widget::{Chart, PaneId},
};
use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub local_id: usize,
    pub chart_id: String,
    pub group: String,
    pub base_revision: u64,
    pub record_id: String,
    pub record: Value,
}
fn fresh_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "native-{now:x}-{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
pub fn eligible(chart: &Chart, id: usize) -> bool {
    chart.drawings().drawings.iter().any(|d| {
        d.id == id
            && d.completed
            && d.user_edit_enabled
            && !d.locked
            && d.visible
            && tool(d.tool_type).is_some()
    }) && chart.drawing_pane(id) == Some(PaneId::MAIN)
}
fn tool(kind: DrawingToolType) -> Option<(&'static str, usize)> {
    Some(match kind {
        DrawingToolType::TrendLine => ("trendline", 2),
        DrawingToolType::Ray => ("ray", 2),
        DrawingToolType::ExtendedLine => ("extended_line", 2),
        DrawingToolType::HorizontalLine => ("hline", 1),
        DrawingToolType::HorizontalRay => ("horizontal_ray", 1),
        DrawingToolType::VerticalLine => ("vline", 1),
        DrawingToolType::CrossLine => ("cross_line", 1),
        DrawingToolType::Rect => ("rect", 2),
        _ => return None,
    })
}
fn rgba(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
}
pub fn record(chart: &Chart, local: usize, id: &str) -> Result<Value, &'static str> {
    if !eligible(chart, local) {
        return Err(
            "Only completed, visible, unlocked local supported price-pane drawings can be added",
        );
    }
    let d = chart
        .drawings()
        .drawings
        .iter()
        .find(|d| d.id == local)
        .ok_or("Missing local drawing")?;
    let (tool, expected) = tool(d.tool_type).ok_or("Unsupported local tool")?;
    let anchors = chart
        .drawing_points(local)
        .ok_or("Drawing anchors are not mapped to UTC")?;
    if anchors.len() != expected || anchors.iter().any(|(_, p)| !p.is_finite()) {
        return Err("Invalid drawing anchors");
    }
    let points = anchors
        .iter()
        .map(|(time, price)| json!({"time":time.timestamp_millis(),"price":price}))
        .collect::<Vec<_>>();
    if !d.stroke_width.is_finite() || !d.font_size.is_finite() {
        return Err("Invalid drawing style");
    }
    let line_style = match d.line_style {
        LineStyle::Solid => "solid",
        LineStyle::Dashed => "dashed",
        LineStyle::Dotted => "dotted",
        _ => return Err("This local dash style cannot be mapped exactly"),
    };
    if d.text
        .as_ref()
        .is_some_and(|text| text.chars().count() > 4000)
    {
        return Err("Drawing text exceeds Chart limit");
    }
    let mut style = json!({"color":rgba(d.color),"lineWidth":d.stroke_width.clamp(0.5,20.0),"lineStyle":line_style,"fontSize":d.font_size.clamp(1.0,96.0)});
    if let Some(color) = d.fill_color {
        style["fillColor"] = json!(rgba(color));
    }
    if let Some(color) = d.text_color {
        style["textColor"] = json!(rgba(color));
    }
    Ok(json!({"id":id,"tool":tool,"points":points,"paneId":"price",
        "text":d.text.as_ref().filter(|s|!s.is_empty()),"style":style,
        "settings":{"extendLeft":d.extend_left,"extendRight":d.extend_right},
        "visibility":{},"locked":d.locked,"visible":d.visible,"sync":null}))
}
impl Draft {
    pub fn review(chart: &Chart, feed: &Feed, local_id: usize) -> Result<Self, &'static str> {
        if !feed.loaded
            || feed.partial
            || !feed.complete_window()
            || feed.replay
            || !feed.presentation_current()
        {
            return Err("A complete live Chart document is required");
        }
        let doc = feed.document.as_ref().ok_or("No current Chart document")?;
        let group = feed
            .drawing_group
            .clone()
            .ok_or("No active drawing group")?;
        let rev = feed.revision.ok_or("No document revision")?;
        let id = fresh_id();
        let record = record(chart, local_id, &id)?;
        Ok(Self {
            local_id,
            chart_id: doc.id.clone(),
            group,
            base_revision: rev,
            record_id: id,
            record,
        })
    }
    pub fn matches_current(&self, chart: &Chart, feed: &Feed) -> bool {
        feed.loaded
            && !feed.partial
            && feed.complete_window()
            && !feed.replay
            && feed.presentation_current()
            && feed
                .document
                .as_ref()
                .is_some_and(|doc| doc.id == self.chart_id)
            && feed.drawing_group.as_ref() == Some(&self.group)
            && feed.revision == Some(self.base_revision)
            && record(chart, self.local_id, &self.record_id)
                .is_ok_and(|record| record == self.record)
    }
    /// Remove only this exact still-present local geometry after the owning
    /// shared tracker independently confirms HTTP AND authoritative document.
    /// Unknown/rejected or altered geometry stays visible for review.
    pub fn retire_confirmed_local(&self, chart: &mut Chart, outcome: &DrawingOutcome) -> bool {
        if outcome != &DrawingOutcome::Confirmed
            || !record(chart, self.local_id, &self.record_id).is_ok_and(|r| r == self.record)
        {
            return false;
        }
        chart.drawings_mut().delete_drawing(self.local_id);
        true
    }
    pub fn confirmed(&self, feed: &Feed) -> bool {
        feed.loaded
            && feed.document.as_ref().is_some_and(|doc| {
                doc.id == self.chart_id
                    && doc
                        .drawings
                        .get(&self.group)
                        .and_then(Value::as_array)
                        .is_some_and(|records| {
                            records.iter().any(|v| {
                                v.get("id").and_then(Value::as_str) == Some(&self.record_id)
                            })
                        })
            })
            && feed.revision.is_some_and(|r| r > self.base_revision)
    }
}

/// A deliberately narrow stored-drawing edit: only anchors or removal of one
/// visible, unlocked, unsynced supported price-pane drawing. The original whole
/// record is retained for review; other fields are never reconstructed.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDraft {
    pub chart_id: String,
    pub group: String,
    pub base_revision: u64,
    pub record_id: String,
    pub before: Value,
    /// None means delete; Some is the exact replacement anchors.
    pub points: Option<Value>,
}

fn group_records(feed: &Feed) -> Option<&Vec<Value>> {
    let doc = feed.document.as_ref()?;
    doc.drawings.get(feed.drawing_group.as_ref()?)?.as_array()
}
fn live_document(feed: &Feed) -> bool {
    feed.loaded
        && !feed.partial
        && feed.complete_window()
        && !feed.replay
        && feed.presentation_current()
}
fn valid_points(points: &Value, length: usize) -> bool {
    points.as_array().is_some_and(|rows| {
        rows.len() == length
            && rows.iter().all(|p| {
                p.as_object().is_some_and(|p| p.len() == 2)
                    && p.get("time")
                        .and_then(Value::as_i64)
                        .and_then(chrono::DateTime::from_timestamp_millis)
                        .is_some()
                    && p.get("price")
                        .and_then(Value::as_f64)
                        .is_some_and(f64::is_finite)
            })
    })
}
fn point_count(record: &Value) -> Option<usize> {
    Some(match record.get("tool")?.as_str()? {
        "trendline" | "ray" | "extended_line" | "rect" => 2,
        "hline" | "horizontal_ray" | "vline" | "cross_line" => 1,
        _ => return None,
    })
}
fn stored_eligible(record: &Value, timeframe: &str) -> bool {
    record
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        && record
            .get("paneId")
            .and_then(Value::as_str)
            .unwrap_or("price")
            == "price"
        && record.get("locked").and_then(Value::as_bool) == Some(false)
        && record.get("visible").and_then(Value::as_bool) == Some(true)
        && record.get("sync").is_none_or(Value::is_null)
        && crate::drawing_view::visible_at(record, timeframe)
        && point_count(record).is_some_and(|n| valid_points(&record["points"], n))
}
pub fn stored_candidates(feed: &Feed) -> Vec<Value> {
    if !live_document(feed) {
        return vec![];
    }
    let Some(doc) = &feed.document else {
        return vec![];
    };
    group_records(feed)
        .into_iter()
        .flatten()
        .filter(|record| stored_eligible(record, doc.timeframe()))
        .cloned()
        .collect()
}
fn same_points(a: &Value, b: &Value) -> bool {
    let (Some(a), Some(b)) = (a.as_array(), b.as_array()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a["time"].as_i64() == b["time"].as_i64() && a["price"].as_f64() == b["price"].as_f64()
        })
}
/// Exact record scope keyed by Chart identity, drawing group, record ID and
/// reviewed base revision; both standalone and mounted authority retain it.
pub type StoredKey = (String, String, String, u64);
impl StoredDraft {
    pub fn key(&self) -> StoredKey {
        (
            self.chart_id.clone(),
            self.group.clone(),
            self.record_id.clone(),
            self.base_revision,
        )
    }

    pub fn review(
        feed: &Feed,
        before: &Value,
        points: Option<Value>,
    ) -> Result<Self, &'static str> {
        if !live_document(feed) {
            return Err("A complete live Chart document is required");
        }
        let doc = feed.document.as_ref().ok_or("No current Chart document")?;
        if !stored_eligible(before, doc.timeframe()) {
            return Err(
                "Only visible unlocked unsynced supported price-pane drawings are editable",
            );
        }
        let id = before["id"].as_str().ok_or("Missing record ID")?;
        let group = feed.drawing_group.clone().ok_or("No drawing group")?;
        let base_revision = feed.revision.ok_or("No document revision")?;
        // Reject duplicate/ambiguous identity as well as a stale editor.
        let matches = group_records(feed)
            .ok_or("Missing active drawing group")?
            .iter()
            .filter(|record| record["id"].as_str() == Some(id))
            .collect::<Vec<_>>();
        if matches.len() != 1 || matches[0] != before {
            return Err("Stored drawing changed; refresh and review again");
        }
        if let Some(ref new) = points {
            if !valid_points(new, point_count(before).unwrap()) {
                return Err("Invalid UTC anchors or non-finite price");
            }
            if same_points(new, &before["points"]) {
                return Err("No anchor change");
            }
        }
        Ok(Self {
            chart_id: doc.id.clone(),
            group,
            base_revision,
            record_id: id.to_owned(),
            before: before.clone(),
            points,
        })
    }
    pub fn matches_current(&self, feed: &Feed) -> bool {
        Self::review(feed, &self.before, self.points.clone()).is_ok_and(|d| d == *self)
    }
    pub fn action(&self) -> crate::controls::Action {
        match &self.points {
            Some(points) => crate::controls::Action::UpdateDrawingAnchors {
                base_revision: self.base_revision,
                id: self.record_id.clone(),
                points: points.clone(),
            },
            None => crate::controls::Action::DeleteDrawing {
                base_revision: self.base_revision,
                id: self.record_id.clone(),
            },
        }
    }
    pub fn confirmed(&self, feed: &Feed) -> bool {
        if !live_document(feed)
            || !feed.revision.is_some_and(|r| r > self.base_revision)
            || !feed
                .document
                .as_ref()
                .is_some_and(|doc| doc.id == self.chart_id)
            || feed.drawing_group.as_ref() != Some(&self.group)
        {
            return false;
        }
        let Some(records) = group_records(feed) else {
            return false;
        };
        let matching = records
            .iter()
            .filter(|r| r["id"].as_str() == Some(&self.record_id))
            .collect::<Vec<_>>();
        match &self.points {
            None => matching.is_empty(),
            Some(points) => {
                if matching.len() != 1
                    || !point_count(&self.before)
                        .is_some_and(|n| valid_points(&matching[0]["points"], n))
                    || !same_points(points, &matching[0]["points"])
                {
                    return false;
                }
                let mut expected = self.before.clone();
                // Preserve every other original field byte-for-byte as a JSON value;
                // the server may normalize numeric anchor representations.
                expected["points"] = matching[0]["points"].clone();
                expected == *matching[0]
            }
        }
    }
}

/// Both standalone Chart and embedded panel participant use this exact
/// transport-free review representation and reconciliation state machine.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawingReview {
    Add(Draft),
    Stored(StoredDraft),
}
impl DrawingReview {
    pub fn action(&self) -> crate::controls::Action {
        match self {
            Self::Add(d) => crate::controls::Action::AddDrawing {
                base_revision: d.base_revision,
                record: d.record.clone(),
            },
            Self::Stored(d) => d.action(),
        }
    }
    pub fn chart_id(&self) -> &str {
        match self {
            Self::Add(d) => &d.chart_id,
            Self::Stored(d) => &d.chart_id,
        }
    }
    pub fn revision(&self) -> u64 {
        match self {
            Self::Add(d) => d.base_revision,
            Self::Stored(d) => d.base_revision,
        }
    }
    pub fn group(&self) -> &str {
        match self {
            Self::Add(d) => &d.group,
            Self::Stored(d) => &d.group,
        }
    }
    /// Exact HTTP returned canonical record may contain original backend
    /// defaults in addition to the explicitly reviewed add fields.
    fn matches_ack_records(&self, records: &[Value]) -> bool {
        match self {
            Self::Add(d) => {
                let matches = records
                    .iter()
                    .filter(|r| r["id"].as_str() == Some(&d.record_id))
                    .collect::<Vec<_>>();
                matches.len() == 1 && reviewed_values(&d.record, matches[0])
            }
            Self::Stored(d) => {
                let matches = records
                    .iter()
                    .filter(|r| r["id"].as_str() == Some(&d.record_id))
                    .collect::<Vec<_>>();
                match &d.points {
                    None => matches.is_empty(),
                    Some(points) => {
                        if matches.len() != 1 || !same_points(points, &matches[0]["points"]) {
                            return false;
                        }
                        let mut expected = d.before.clone();
                        expected["points"] = matches[0]["points"].clone();
                        expected == *matches[0]
                    }
                }
            }
        }
    }
}
/// Original backend models add default object fields. Every explicit reviewed
/// field must survive; arrays retain order, numeric normalization is allowed
/// only where the same exact finite numeric value is represented.
fn reviewed_values(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|w| reviewed_values(v, w))),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(v, w)| reviewed_values(v, w))
        }
        (Value::Number(a), Value::Number(b)) => {
            if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
                x == y
            } else if let (Some(x), Some(y)) = (a.as_u64(), b.as_u64()) {
                x == y
            } else {
                let safe_integer = |n: &serde_json::Number| {
                    n.as_i64().is_none_or(|x| x.unsigned_abs() <= (1u64 << 53))
                        && n.as_u64().is_none_or(|x| x <= (1u64 << 53))
                };
                safe_integer(a)
                    && safe_integer(b)
                    && a.as_f64()
                        .zip(b.as_f64())
                        .is_some_and(|(x, y)| x.is_finite() && y.is_finite() && x == y)
            }
        }
        _ => expected == actual,
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawingOutcome {
    WaitingHttp,
    AwaitingAuthoritative,
    Confirmed,
    OutcomeUnknown,
    Rejected(u16),
    RecordDiffers,
}
impl DrawingOutcome {
    pub fn terminal(&self) -> bool {
        matches!(
            self,
            Self::Confirmed | Self::OutcomeUnknown | Self::Rejected(_) | Self::RecordDiffers
        )
    }
    pub fn label(&self) -> String {
        match self{
        Self::WaitingHttp=>"Drawing command sent once; awaiting HTTP response.".into(),
        Self::AwaitingAuthoritative=>"Exact drawing HTTP response accepted; awaiting authoritative document.".into(),
        Self::Confirmed=>"HTTP and authoritative document confirm drawing edit. Workspace save is separate.".into(),
        Self::OutcomeUnknown=>"Drawing outcome unknown; inspect the current document. No automatic retry.".into(),
        Self::Rejected(s)=>format!("Chart rejected drawing edit (HTTP {s}); no retry."),
        Self::RecordDiffers=>"Authoritative drawing document differs or advanced; edit outcome not confirmed. No retry.".into(),
    }
    }
}
#[derive(Debug, Clone, PartialEq)]
enum DrawingAck {
    Waiting,
    Accepted { revision: u64, records: Value },
    Unknown,
    Rejected(u16),
}
/// Dispatched once by the actual authenticated transport. Not an authorization
/// token or workspace Save. HTTP success alone never removes a local draft.
#[derive(Debug, Clone, PartialEq)]
pub struct SentDrawing {
    review: DrawingReview,
    ack: DrawingAck,
}
impl SentDrawing {
    pub fn new(review: DrawingReview) -> Self {
        Self {
            review,
            ack: DrawingAck::Waiting,
        }
    }
    pub fn review(&self) -> &DrawingReview {
        &self.review
    }
    pub fn acknowledge(
        &mut self,
        action: &crate::controls::Action,
        result: Result<&Value, &str>,
        status: Option<u16>,
    ) -> bool {
        if action != &self.review.action() || self.ack != DrawingAck::Waiting {
            return false;
        }
        self.ack = match (result, status) {
            (Ok(v), Some(200..=299))
                if v["chartId"].as_str() == Some(self.review.chart_id())
                    && v["document"]["id"].as_str() == Some(self.review.chart_id())
                    && self
                        .review
                        .revision()
                        .checked_add(1)
                        .is_some_and(|n| v["revision"].as_u64() == Some(n))
                    && v["drawingGroup"].as_str() == Some(self.review.group())
                    && v["syncedCharts"].as_array().is_some_and(Vec::is_empty) =>
            {
                let records = v["document"]["drawings"]
                    .get(self.review.group())
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                if records
                    .as_array()
                    .is_some_and(|r| self.review.matches_ack_records(r))
                {
                    DrawingAck::Accepted {
                        revision: v["revision"].as_u64().unwrap(),
                        records,
                    }
                } else {
                    DrawingAck::Unknown
                }
            }
            (Err(_), Some(s @ (400 | 404 | 409 | 422))) => DrawingAck::Rejected(s),
            _ => DrawingAck::Unknown,
        };
        true
    }
    pub fn reconcile(&self, feed: &Feed) -> DrawingOutcome {
        let DrawingAck::Accepted { revision, records } = &self.ack else {
            return match self.ack {
                DrawingAck::Waiting => DrawingOutcome::WaitingHttp,
                DrawingAck::Unknown => DrawingOutcome::OutcomeUnknown,
                DrawingAck::Rejected(s) => DrawingOutcome::Rejected(s),
                DrawingAck::Accepted { .. } => unreachable!(),
            };
        };
        if !live_document(feed)
            || !feed.presentation_current()
            || feed.revision.is_none_or(|r| r < *revision)
        {
            return DrawingOutcome::AwaitingAuthoritative;
        }
        if feed.revision != Some(*revision)
            || !feed
                .document
                .as_ref()
                .is_some_and(|d| d.id == self.review.chart_id())
            || feed.drawing_group.as_deref() != Some(self.review.group())
        {
            return DrawingOutcome::RecordDiffers;
        }
        let actual = feed
            .document
            .as_ref()
            .unwrap()
            .drawings
            .get(self.review.group())
            .cloned()
            .unwrap_or_else(|| json!([]));
        if &actual == records
            && actual
                .as_array()
                .is_some_and(|r| self.review.matches_ack_records(r))
        {
            DrawingOutcome::Confirmed
        } else {
            DrawingOutcome::RecordDiffers
        }
    }
}
