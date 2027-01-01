//! Read-only mapping of supported saved Talyx drawings. UTC points are passed to
//! the native library's timestamp-based API, not persisted as fragile bar indexes.
use crate::{
    feed::Feed,
    series_view::{ExternalView, parse_color},
};
use egui_charts::{
    drawings::{Drawing, DrawingToolType},
    model::LineStyle,
    widget::{Chart, PaneId},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct StoredDrawings {
    ids: BTreeMap<String, (usize, Value, PaneId)>,
    pub pending: usize,
}
impl StoredDrawings {
    pub fn count(&self) -> usize {
        self.ids.len()
    }
    pub fn sync(&mut self, chart: &mut Chart, feed: &Feed, panes: &ExternalView) {
        let mut current = BTreeSet::new();
        self.pending = 0;
        if feed.loaded
            && let Some(doc) = feed.document.as_ref()
            && let Some(group) = feed.drawing_group.as_ref()
            && let Some(drawings) = doc.drawings.get(group).and_then(Value::as_array)
        {
            for record in drawings {
                let Some(id) = record.get("id").and_then(Value::as_str) else {
                    self.pending += 1;
                    continue;
                };
                if record.get("visible").and_then(Value::as_bool) == Some(false) {
                    continue;
                }
                if !visible_at(record, doc.timeframe()) {
                    continue;
                }
                // Original default replay anti-spoiler: pre-existing
                // drawings whose every anchor is after the received cutoff
                // are hidden, not erased or modified.
                if let Some(cutoff) = feed.replay_cutoff()
                    && record
                        .get("points")
                        .and_then(Value::as_array)
                        .is_some_and(|points| {
                            !points.is_empty()
                                && points.iter().all(|p| {
                                    p.get("time")
                                        .and_then(Value::as_i64)
                                        .is_some_and(|t| t > cutoff)
                                })
                        })
                {
                    continue;
                }
                let pane_name = record
                    .get("paneId")
                    .and_then(Value::as_str)
                    .unwrap_or("price");
                let Some(pane) = panes.pane(pane_name) else {
                    self.pending += 1;
                    continue;
                };
                let Some((drawing, points)) = convert(record) else {
                    self.pending += 1;
                    continue;
                };
                let key = format!("{group}/{id}");
                if let Some((native, old, old_pane)) = self.ids.get(&key)
                    && old == record
                    && *old_pane == pane
                    && chart.drawings().drawings.iter().any(|d| d.id == *native)
                {
                    current.insert(key);
                    continue;
                }
                if let Some((old, _, _)) = self.ids.remove(&key) {
                    chart.drawings_mut().delete_drawing(old);
                }
                match chart.create_drawing(drawing, &points) {
                    Ok(native) => {
                        if pane != PaneId::MAIN && !chart.move_drawing_to_pane(native, pane) {
                            chart.drawings_mut().delete_drawing(native);
                            self.pending += 1;
                            continue;
                        }
                        self.ids.insert(key.clone(), (native, record.clone(), pane));
                        current.insert(key);
                    }
                    Err(_) => self.pending += 1,
                }
            }
        }
        self.ids.retain(|key, (id, _, _)| {
            if current.contains(key) {
                true
            } else {
                chart.drawings_mut().delete_drawing(*id);
                false
            }
        });
    }
}
pub(crate) fn visible_at(record: &Value, timeframe: &str) -> bool {
    let Some(visibility) = record.get("visibility").and_then(Value::as_object) else {
        return true;
    };
    if visibility.is_empty() {
        return true;
    }
    let Some((i, unit)) = timeframe.char_indices().last() else {
        return false;
    };
    let Some(number) = timeframe[..i].parse::<u64>().ok() else {
        return false;
    };
    let unit = match unit {
        's' => "seconds",
        'm' => "minutes",
        'h' => "hours",
        'd' => "days",
        'w' => "weeks",
        'M' => "months",
        _ => return false,
    };
    let Some(band) = visibility.get(unit) else {
        return true;
    };
    band.get("enabled").and_then(Value::as_bool).unwrap_or(true)
        && band
            .get("from")
            .and_then(Value::as_u64)
            .is_none_or(|n| number >= n)
        && band
            .get("to")
            .and_then(Value::as_u64)
            .is_none_or(|n| number <= n)
}
type Anchors = Vec<(chrono::DateTime<chrono::Utc>, f64)>;
fn convert(record: &Value) -> Option<(Drawing, Anchors)> {
    let (kind, length) = match record.get("tool")?.as_str()? {
        "trendline" => (DrawingToolType::TrendLine, 2),
        "ray" => (DrawingToolType::Ray, 2),
        "extended_line" => (DrawingToolType::ExtendedLine, 2),
        "hline" => (DrawingToolType::HorizontalLine, 1),
        "horizontal_ray" => (DrawingToolType::HorizontalRay, 1),
        "vline" => (DrawingToolType::VerticalLine, 1),
        "cross_line" => (DrawingToolType::CrossLine, 1),
        "rect" => (DrawingToolType::Rect, 2),
        _ => return None,
    };
    let raw = record.get("points")?.as_array()?;
    if raw.len() != length {
        return None;
    }
    let points = raw
        .iter()
        .map(|v| {
            Some((
                chrono::DateTime::from_timestamp_millis(v.get("time")?.as_i64()?)?,
                v.get("price")?.as_f64().filter(|p| p.is_finite())?,
            ))
        })
        .collect::<Option<Anchors>>()?;
    let mut drawing = Drawing::new(0, kind);
    drawing.pane = None;
    drawing.user_edit_enabled = false; // user cannot erase/drag committed data in preview
    drawing.saveable = false; // never issue native persistence or cloud sync
    drawing.locked = false; // the host can unload/update its read-only preview
    drawing.completed = true;
    drawing.text = record
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let style = record.get("style").unwrap_or(&Value::Null);
    if let Some(color) = style
        .get("color")
        .and_then(Value::as_str)
        .and_then(parse_color)
    {
        drawing.color = color.to_srgba_unmultiplied();
    }
    if let Some(color) = style
        .get("textColor")
        .and_then(Value::as_str)
        .and_then(parse_color)
    {
        drawing.text_color = Some(color.to_srgba_unmultiplied());
    }
    if let Some(width) = style.get("lineWidth").and_then(Value::as_f64) {
        drawing.stroke_width = width.clamp(0.5, 20.0) as f32;
    }
    if let Some(size) = style.get("fontSize").and_then(Value::as_f64) {
        drawing.font_size = size.clamp(6.0, 96.0) as f32;
    }
    drawing.line_style = match style.get("lineStyle").and_then(Value::as_str) {
        Some("dashed") => LineStyle::Dashed,
        Some("dotted") => LineStyle::Dotted,
        _ => LineStyle::Solid,
    };
    if let Some(color) = style
        .get("fillColor")
        .and_then(Value::as_str)
        .and_then(parse_color)
    {
        let mut rgba = color.to_srgba_unmultiplied();
        if let Some(opacity) = style.get("fillOpacity").and_then(Value::as_f64) {
            rgba[3] = (rgba[3] as f64 * opacity.clamp(0., 1.)) as u8;
        }
        drawing.fill_color = Some(rgba);
    }
    let settings = record.get("settings").unwrap_or(&Value::Null);
    drawing.extend_left = settings
        .get("extendLeft")
        .and_then(Value::as_bool)
        .unwrap_or(drawing.extend_left);
    drawing.extend_right = settings
        .get("extendRight")
        .and_then(Value::as_bool)
        .unwrap_or(drawing.extend_right);
    Some((drawing, points))
}
