//! Worker-computed Pine annotation markers. Source rows are resolved against
//! received logical bars; no future time, local anchor, or signal is invented.
use crate::{
    feed::Feed,
    series::IndicatorData,
    series_view::{palette, parse_color},
};
use chrono::DateTime;
use egui_charts::{
    model::{Marker, MarkerPos, MarkerShape},
    widget::{Chart, SeriesId},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}
pub fn is_marker(meta: &Value) -> bool {
    matches!(text(meta, "kind"), Some("shape" | "char" | "arrow"))
}
fn shown(meta: &Value, item: &Value) -> bool {
    matches!(text(meta, "display"), None | Some("all" | "pane"))
        && text(meta, "id").is_some_and(|id| {
            item.get("styles")
                .and_then(|v| v.get(id))
                .and_then(|v| v.get("visible"))
                .and_then(Value::as_bool)
                != Some(false)
        })
}
fn forced(meta: &Value) -> bool {
    meta.get("force_overlay").and_then(Value::as_bool) == Some(true)
}
fn script_color<'a>(
    data: &'a IndicatorData,
    meta: &'a Value,
    plot: &str,
    time: i64,
    fallback: &str,
    part: usize,
) -> Option<&'a str> {
    let dynamic = meta.get("dynamic").and_then(Value::as_bool) == Some(true);
    let row = dynamic.then(|| data.color(plot, time)).flatten();
    row.and_then(|v| if v.is_array() { v.get(part) } else { Some(v) })
        .and_then(Value::as_str)
        .or_else(|| text(meta, fallback))
}
fn shape(style: &str) -> MarkerShape {
    match style {
        "xcross" | "cross" | "flag" | "square" | "diamond" => MarkerShape::Square,
        "triangleup" | "arrowup" | "labelup" => MarkerShape::ArrowUp,
        "triangledown" | "arrowdown" | "labeldown" => MarkerShape::ArrowDown,
        _ => MarkerShape::Circle,
    }
}
fn size(s: &str) -> f32 {
    match s {
        "tiny" => 0.5,
        "small" => 0.75,
        "large" => 1.5,
        "huge" => 2.,
        _ => 1.,
    }
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Anchor {
    Main,
    Local { instance: String, plot: String },
}
pub struct MarkerOutput {
    pub anchor: Anchor,
    pub markers: Vec<(usize, usize, Marker)>, // source logical, output index, marker
}
/// Exact subset of web attachTarget: main price bars and first visible local
/// native histogram/columns or OHLC. Other local custom/fallback hosts
/// remain pending rather than attaching to a different series or fake bars.
fn local_anchor(instance: &str, data: &IndicatorData, item: &Value) -> Option<Anchor> {
    let first = data.meta.iter().find(|m| {
        shown(m, item) && !forced(m) && matches!(text(m, "kind"), Some("plot" | "candle" | "bar"))
    })?;
    if !crate::ohlc_view::is_ohlc(first)
        && !(text(first, "kind") == Some("plot")
            && matches!(text(first, "style"), Some("histogram" | "columns")))
    {
        return None;
    }
    Some(Anchor::Local {
        instance: instance.into(),
        plot: text(first, "id")?.into(),
    })
}
/// Original markerOutput first filters source rows, then applies logical
/// offset. NA applies to the selected dynamic color channel; textcolor and
/// the UI color override are deliberately not used (as in the web adapter).
pub fn plan(feed: &Feed) -> (Vec<MarkerOutput>, usize) {
    let mut out = vec![];
    let mut pending = 0;
    let Some(doc) = feed.document.as_ref().filter(|_| feed.loaded) else {
        return (out, pending);
    };
    let times: Vec<_> = feed.bars().map(|b| b.time).collect();
    for item in &doc.indicators {
        if item.get("visible").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(instance) = text(item, "id") else {
            continue;
        };
        let Some(data) = feed.indicators.get(instance) else {
            continue;
        };
        let pane = text(item, "paneId").unwrap_or("price");
        for (order, meta) in data
            .meta
            .iter()
            .enumerate()
            .filter(|(_, m)| is_marker(m) && shown(m, item))
        {
            let Some(plot) = text(meta, "id") else {
                continue;
            };
            let anchor = if pane == "price" || forced(meta) {
                Some(Anchor::Main)
            } else if doc.panes.iter().any(|p| {
                text(p, "id") == Some(pane)
                    && p.get("collapsed").and_then(Value::as_bool) != Some(true)
            }) {
                local_anchor(instance, data, item)
            } else {
                continue;
            };
            let Some(anchor) = anchor else {
                pending += 1;
                continue;
            };
            let offset = meta.get("offset").and_then(Value::as_i64).unwrap_or(0) as i128;
            let first = meta
                .get("show_last")
                .and_then(Value::as_u64)
                .map(|n| {
                    times
                        .len()
                        .saturating_sub(usize::try_from(n).unwrap_or(usize::MAX))
                })
                .unwrap_or(0);
            let mut markers = vec![];
            let mut future = false;
            for (source, &time) in times.iter().enumerate().skip(first) {
                let Some(value) = data.rows.value(plot, time).filter(|v| *v != 0.) else {
                    continue;
                };
                let arrow = text(meta, "kind") == Some("arrow");
                let up = value > 0.;
                let (fallback, part) = if arrow && up {
                    ("colorup", 0)
                } else if arrow {
                    ("colordown", 1)
                } else {
                    ("color", 0)
                };
                let color = script_color(data, meta, plot, time, fallback, part);
                if color == Some("na") {
                    continue;
                }
                let target = source as i128 + offset;
                if target < 0 {
                    continue;
                }
                if target >= times.len() as i128 {
                    future = true;
                    continue;
                }
                let Some(target_time) = DateTime::from_timestamp_millis(times[target as usize])
                else {
                    continue;
                };
                let color = color.and_then(parse_color).unwrap_or_else(|| palette(0));
                let mut m = Marker::new(target_time).with_color(color).with_id(format!(
                    "talyx-pine:{}",
                    serde_json::json!([instance, plot, time])
                ));
                if arrow {
                    m = m
                        .with_pos(if up {
                            MarkerPos::BelowBar
                        } else {
                            MarkerPos::AboveBar
                        })
                        .with_shape(if up {
                            MarkerShape::ArrowUp
                        } else {
                            MarkerShape::ArrowDown
                        });
                } else {
                    let char_marker = text(meta, "kind") == Some("char");
                    let location = text(meta, "location").unwrap_or("abovebar");
                    m = m
                        .with_shape(if char_marker {
                            MarkerShape::Circle
                        } else {
                            shape(text(meta, "style").unwrap_or("xcross"))
                        })
                        .with_size(size(text(meta, "size").unwrap_or("auto")));
                    m.text = if char_marker {
                        let c = text(meta, "char").unwrap_or("");
                        Some(match text(meta, "text").filter(|s| !s.is_empty()) {
                            Some(t) => format!("{c} {t}"),
                            None => c.into(),
                        })
                    } else {
                        text(meta, "text").map(str::to_owned)
                    };
                    if location == "absolute" {
                        m = m.at_price(value, MarkerPos::AtPriceMiddle);
                    } else {
                        m = m.with_pos(if matches!(location, "belowbar" | "bottom") {
                            MarkerPos::BelowBar
                        } else {
                            MarkerPos::AboveBar
                        });
                    }
                }
                markers.push((source, order, m));
            }
            pending += usize::from(future);
            out.push(MarkerOutput { anchor, markers });
        }
    }
    (out, pending)
}
#[derive(Default)]
pub struct MarkerView {
    // Only remove exact IDs published by this adapter in the preceding sync.
    // Other set_markers users and independent Chart mark sources are untouched.
    owned: BTreeMap<usize, BTreeSet<String>>,
    pub output_count: usize,
}
impl MarkerView {
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        feed: &Feed,
        mut resolve: impl FnMut(&Anchor) -> Option<SeriesId>,
    ) -> usize {
        let (outputs, mut pending) = plan(feed);
        let mut next: BTreeMap<usize, Vec<(usize, usize, Marker)>> = BTreeMap::new();
        self.output_count = 0;
        for mut output in outputs {
            let Some(id) = resolve(&output.anchor) else {
                pending += 1;
                continue;
            };
            // egui-charts can interpolate or extrapolate a marker time and
            // choose the nearest bar. We only permit exact received host rows;
            // a local relative marker on price whitespace has no proven anchor.
            let bars = chart.bars(id);
            let before = output.markers.len();
            output.markers.retain(|(_, _, m)| {
                bars.binary_search_by_key(&m.time, |bar| bar.time)
                    .ok()
                    .is_some_and(|i| !bars[i].is_whitespace() || m.price.is_some())
            });
            pending += usize::from(before != output.markers.len());
            next.entry(id.0).or_default().extend(output.markers);
            self.output_count += 1;
        }
        let mut published = BTreeMap::new();
        let targets: BTreeSet<_> = self.owned.keys().chain(next.keys()).copied().collect();
        for target in targets {
            let id = SeriesId(target);
            // A removed native series has already removed its markers.
            if chart.marker_options(id).is_none() {
                if next.contains_key(&target) {
                    pending += 1;
                }
                continue;
            }
            let old = self.owned.get(&target);
            let mut markers: Vec<_> = chart
                .markers(id)
                .iter()
                .filter(|m| {
                    !m.id
                        .as_ref()
                        .is_some_and(|key| old.is_some_and(|ids| ids.contains(key)))
                })
                .cloned()
                .collect();
            let mut rows = next.remove(&target).unwrap_or_default();
            rows.sort_by_key(|(source, order, m)| (m.time, *source, *order));
            let ids = rows
                .iter()
                .filter_map(|(_, _, m)| m.id.clone())
                .collect::<BTreeSet<_>>();
            markers.extend(rows.into_iter().map(|(_, _, m)| m));
            // Preserve the original order of marks owned by other callers.
            if chart.set_markers(id, markers) {
                if !ids.is_empty() {
                    published.insert(target, ids);
                }
            } else {
                pending += 1;
            }
        }
        self.owned = published;
        pending
    }
}
