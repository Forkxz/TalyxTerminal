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
        if !feed.loaded || feed.partial || !feed.complete_window() || feed.replay {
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
            && feed
                .document
                .as_ref()
                .is_some_and(|doc| doc.id == self.chart_id)
            && feed.drawing_group.as_ref() == Some(&self.group)
            && feed.revision == Some(self.base_revision)
            && record(chart, self.local_id, &self.record_id)
                .is_ok_and(|record| record == self.record)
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
    feed.loaded && !feed.partial && feed.complete_window() && !feed.replay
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
impl StoredDraft {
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
