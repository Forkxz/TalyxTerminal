//! Explicit reviewable drawing add commands. Existing server drawings stay read-only;
//! a new local preview can be added to the active open Chart at its exact revision.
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
