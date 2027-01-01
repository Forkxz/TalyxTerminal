//! Layout-local, transport-free crosshair dispatch. The caller supplies only
//! the currently attached scenes of ONE Chart layout. No workspace, Host,
//! subscription or docking operation is performed here.
use crate::{
    feed::Feed,
    wire::{Bar, Document},
};
use chrono::{DateTime, Utc};
use eframe::egui;
use egui_charts::widget::{Chart, SeriesId};
use std::collections::BTreeSet;

/// Comparable price scale identity, matching the original web binding fields.
/// A tuple (rather than a delimited string) also avoids accidental collisions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceKey([String; 5]);
impl PriceKey {
    pub fn from_document(doc: &Document) -> Option<Self> {
        let instrument = doc.instrument.get("instrumentId")?.as_str()?;
        if instrument.is_empty() {
            return None;
        }
        let field = |key: &str, fallback: &str| -> Option<String> {
            match doc.series.get(key) {
                None | Some(serde_json::Value::Null) => Some(fallback.to_owned()),
                Some(v) => Some(v.as_str()?.to_owned()),
            }
        };
        Some(Self([
            instrument.to_owned(),
            field("priceBasis", "last")?,
            field("adjustment", "raw")?,
            field("adjustmentAnchor", "")?,
            field("importId", "")?,
        ]))
    }
    /// Reference comparison with the original web's valid normalized records.
    pub fn web_key(&self) -> String {
        self.0.join("|")
    }
}

/// Opaque membership from a particular scene and canonical data generation.
/// A new scene, reset, identity change or rebuilt data retires old samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    instance: u64,
    generation: u64,
    chart_id: String,
    series_id: String,
    price_key: PriceKey,
    replay_cutoff: Option<i64>,
}
impl Member {
    pub(crate) fn new(
        instance: u64,
        generation: u64,
        feed: &Feed,
        available: bool,
    ) -> Option<Self> {
        if !available
            || !feed.crosshair_window_current()
            || feed.partial
            || !feed.complete_window()
            || feed.closed().is_empty()
            || (feed.replay && feed.forming().is_some())
        {
            return None;
        }
        let doc = feed.document.as_ref()?;
        // This first scope is time-based Chart bars only. Price-based brick
        // or column projections have distinct source/element time semantics.
        if !matches!(
            doc.chart_type.as_str(),
            "candles"
                | "bars"
                | "hollow_candles"
                | "line"
                | "line_markers"
                | "step_line"
                | "area"
                | "hlc_area"
                | "baseline"
                | "columns"
                | "high_low"
                | "volume_candles"
                | "footprint"
        ) {
            return None;
        }
        let series_id = doc.series.get("seriesId")?.as_str()?;
        let instrument = doc.instrument.get("instrumentId")?.as_str()?;
        if series_id.is_empty()
            || doc.id.is_empty()
            || doc.series.get("instrumentId")?.as_str()? != instrument
            || doc.series.get("capability")?.as_str()? != "ohlcv"
        {
            return None;
        }
        let cutoff = if feed.replay {
            let last = feed.closed().last()?;
            let end = if last.close_time > last.time {
                last.close_time - 1
            } else {
                last.time
            };
            Some(feed.replay_at.map_or(end, |at| at.max(end)))
        } else {
            None
        };
        Some(Self {
            instance,
            generation,
            chart_id: doc.id.clone(),
            series_id: series_id.to_owned(),
            price_key: PriceKey::from_document(doc)?,
            replay_cutoff: cutoff,
        })
    }
    pub fn chart_id(&self) -> &str {
        &self.chart_id
    }
    pub(crate) fn replay_cutoff(&self) -> Option<i64> {
        self.replay_cutoff
    }
}
// A layout never has two scenes with the same chart ID or scene instance.
pub(crate) fn unique_members(members: &[Member]) -> bool {
    let mut instances = BTreeSet::new();
    let mut ids = BTreeSet::new();
    members
        .iter()
        .all(|m| instances.insert(m.instance) && ids.insert(m.chart_id.clone()))
}

/// A sample is produced by a physical pointer on the source widget, not by
/// a previously received crosshair. Only the native time and optional raw
/// price are shared; no bar indices or pixels cross scene boundaries.
#[derive(Debug, Clone, PartialEq)]
pub struct PointerSample {
    source: Member,
    time: i64,
    price: Option<f64>,
}
impl PointerSample {
    pub fn time(&self) -> i64 {
        self.time
    }
    pub fn price(&self) -> Option<f64> {
        self.price
    }
}

/// A receiver-specific borrow expires when the caller configures/publishes
/// the next frame, preventing queued stale receiver commands.
pub struct PeerCrosshair<'a> {
    target: &'a Member,
    sample: &'a PointerSample,
}

/// One instance per actual layout. Explicit, unique membership must be
/// refreshed before every frame. Publish only physical samples from that
/// frame's final egui pass (egui may discard and re-render a pass);
/// zero (pointer left), multiple (ambiguous) or foreign
/// samples clear the dispatch. Never feed received positions back into it.
#[derive(Default)]
pub struct LayoutCrosshair {
    enabled: bool,
    members: Vec<Member>,
    source: Option<PointerSample>,
}
impl LayoutCrosshair {
    /// Returns true when the effective dispatch changed, allowing an embedding
    /// to request just one follow-up repaint even when market data is idle.
    pub fn configure(&mut self, enabled: bool, members: impl IntoIterator<Item = Member>) -> bool {
        let members: Vec<_> = members.into_iter().collect();
        let enabled = enabled && members.len() >= 2 && unique_members(&members);
        let members = if enabled { members } else { Vec::new() };
        let changed = self.enabled != enabled || self.members != members;
        self.enabled = enabled;
        self.members = members;
        if self
            .source
            .as_ref()
            .is_some_and(|s| !self.members.contains(&s.source))
        {
            self.source = None;
            return true;
        }
        changed
    }
    /// Returns true for a changed (including cleared) physical dispatch.
    /// Request a follow-up repaint only when the result is true.
    pub fn publish_frame(&mut self, samples: impl IntoIterator<Item = PointerSample>) -> bool {
        let mut samples = samples.into_iter();
        let sample = samples.next();
        let next = if self.enabled && samples.next().is_none() {
            sample.filter(|s| self.members.contains(&s.source))
        } else {
            None
        };
        let changed = next != self.source;
        self.source = next;
        changed
    }
    pub fn for_peer<'a>(&'a self, target: &'a Member) -> Option<PeerCrosshair<'a>> {
        let sample = self.source.as_ref()?;
        (self.enabled && self.members.contains(target) && target != &sample.source)
            .then_some(PeerCrosshair { target, sample })
    }
}

/// Original web upperBound selection with explicit valid [open, close)
/// intervals. No time extrapolation into gaps or future whitespace.
pub fn bar_at(feed: &Feed, time: i64) -> Option<(usize, &Bar)> {
    if !feed.crosshair_window_current() {
        return None;
    }
    if !feed.replay
        && let Some(forming) = feed.forming()
        && forming.time <= time
    {
        return (time < forming.close_time).then_some((feed.closed().len(), forming));
    }
    let rows = feed.closed();
    let i = rows.partition_point(|b| b.time <= time).checked_sub(1)?;
    let b = &rows[i];
    (b.time <= time && time < b.close_time).then_some((i, b))
}

fn visible_bar(chart: &Chart, index: usize, bar: &Bar) -> bool {
    let plot = chart.get_rendered_price_rect();
    let time = DateTime::<Utc>::from_timestamp_millis(bar.time);
    if !plot.is_positive()
        || !chart
            .bars(SeriesId::MAIN)
            .get(index)
            .is_some_and(|row| Some(row.time) == time)
    {
        return false;
    }
    time.and_then(|time| chart.time_to_x(time))
        .is_some_and(|x| x.is_finite() && x >= plot.left() && x <= plot.right())
}

pub(crate) fn pointer_sample(
    member: Member,
    chart: &Chart,
    feed: &Feed,
    response: &egui::Response,
) -> Option<PointerSample> {
    // Physical widget hover only; egui-charts' stored *synced* host cursor
    // can never generate a sample in another pane.
    let pos = response.hover_pos()?;
    if !response.contains_pointer()
        || !response.rect.contains(pos)
        || chart.get_hover_bar_idx().is_none()
    {
        return None;
    }
    let plot = chart.get_rendered_price_rect();
    let vol = chart.get_rendered_volume_rect();
    let in_price = plot.is_positive() && plot.contains(pos);
    let in_volume = vol.is_positive() && vol.contains(pos);
    if !in_price
        && !in_volume
        && !chart
            .get_rendered_indicator_panes()
            .iter()
            .any(|p| p.chart_rect.is_positive() && p.chart_rect.contains(pos))
    {
        return None;
    }
    let time = chart.hover_time()?.timestamp_millis();
    let (index, bar) = bar_at(feed, time)?;
    if member.replay_cutoff.is_some_and(|c| time > c) || !visible_bar(chart, index, bar) {
        return None;
    }
    let price = if in_price && !in_volume {
        chart
            .series_price_map(SeriesId::MAIN)
            .map(|map| map.y_to_price(pos.y))
            .filter(|p| p.is_finite())
    } else {
        None
    };
    Some(PointerSample {
        source: member,
        time,
        price,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    Vertical { index: usize, time: i64 },
    Price { index: usize, time: i64, price: f64 },
}
impl Placement {
    pub fn index(self) -> usize {
        match self {
            Self::Vertical { index, .. } | Self::Price { index, .. } => index,
        }
    }
}
pub(crate) fn placement(
    target: &Member,
    chart: &Chart,
    feed: &Feed,
    peer: PeerCrosshair<'_>,
) -> Option<Placement> {
    if target != peer.target || target == &peer.sample.source {
        return None;
    }
    let time = peer.sample.time;
    if target.replay_cutoff.is_some_and(|c| time > c) {
        return None;
    }
    let (index, bar) = bar_at(feed, time)?;
    if !visible_bar(chart, index, bar) {
        return None;
    }
    let price = peer
        .sample
        .price
        .filter(|p| p.is_finite() && peer.sample.source.price_key == target.price_key);
    if let Some(price) = price
        && let Some(map) = chart.series_price_map(SeriesId::MAIN)
    {
        let plot = chart.get_rendered_price_rect();
        let y = map.price_to_y(price);
        if y.is_finite() && y >= plot.top() && y <= plot.bottom() {
            return Some(Placement::Price {
                index,
                time: bar.time,
                price,
            });
        }
    }
    Some(Placement::Vertical {
        index,
        time: bar.time,
    })
}
pub(crate) fn paint(chart: &mut Chart, requested: Option<Placement>) {
    match requested {
        Some(Placement::Vertical { time, .. }) => {
            chart.set_synced_crosshair_time(DateTime::<Utc>::from_timestamp_millis(time))
        }
        Some(Placement::Price { time, price, .. }) => chart.set_crosshair_position(
            DateTime::<Utc>::from_timestamp_millis(time).map(|t| (t, price)),
        ),
        None => chart.set_synced_crosshair_time(None),
    }
}
