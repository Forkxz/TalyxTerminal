//! Public Market order_book Page/Session data, independently scoped from the
//! Chart private stream. The envelope describes a verified subscription (or
//! explicit offline fixture); this module opens no bridge or authorization.
use crate::{
    feed::Feed,
    heatmap_view::{self, ColorMode, Column, Level},
    wire::Document,
};
use eframe::egui::{Color32, Painter};
use egui_charts::{
    theme::Theme,
    widget::{Chart, Primitive, PrimitiveId, PrimitivePass, PrimitiveView, SeriesId},
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use thiserror::Error;

const MAX_BYTES: usize = 8_000_000;
const MAX_BOOKS: usize = 2500;
const MAX_SIDE: usize = 500;
const MAX_CELLS: usize = 300_000;
#[derive(Debug, Error)]
#[error("Invalid, stale, out-of-scope or oversized order-book frame")]
pub struct BookError;

fn indicator(doc: &Document) -> Option<&Value> {
    doc.indicators.iter().find(|i| {
        i.pointer("/definition/source").and_then(Value::as_str) == Some("builtin")
            && i.pointer("/definition/id").and_then(Value::as_str) == Some("liquidity_heatmap")
    })
}
pub fn requested(doc: &Document) -> bool {
    indicator(doc).is_some()
}
fn visible(doc: &Document) -> bool {
    indicator(doc).is_some_and(|i| i.get("visible").and_then(Value::as_bool) == Some(true))
}
fn timeframe_ok(s: &str) -> bool {
    let Some((n, u)) = s.split_at_checked(s.len().saturating_sub(1)) else {
        return false;
    };
    n.parse::<u32>()
        .ok()
        .and_then(|n| {
            n.checked_mul(match u {
                "m" => 60,
                "h" => 3600,
                _ => 0,
            })
        })
        .is_some_and(|n| (60..86400).contains(&n))
}
// DOM is independent of heatmap and accepts normalized fixed/calendar chart timeframes.
fn dom_timeframe_ok(s: &str) -> bool {
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (n, u) = s.split_at(split);
    !n.starts_with('0')
        && n.len() <= 9
        && n.parse::<u32>().ok().is_some_and(|n| n > 0)
        && matches!(u, "s" | "m" | "h" | "d" | "w" | "mo" | "y")
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scope {
    pub chart_id: String,
    pub instrument_id: String,
    pub chart_series_id: String,
    pub chart_timeframe: String,
    pub session_scope: String,
    pub order_book_series: Value,
    pub historical: bool,
    pub live: bool,
    pub replay_cutoff: Option<i64>,
    /// Explicit adapter request for the independent read-only DOM consumer.
    #[serde(default)]
    pub dom: bool,
}
/// Original vocabulary.identity.series_id: sorted UTF-8 JSON of this
/// exact order-book identity (no reference/derived/import/adjustment anchor).
pub fn order_book_series_id(instrument: &str, session: &str) -> String {
    let m = BTreeMap::from([
        ("adjustment", Value::String("not_applicable".into())),
        ("capability", Value::String("order_book".into())),
        ("instrumentId", Value::String(instrument.into())),
        ("priceBasis", Value::String("last".into())),
        ("sessionScope", Value::String(session.into())),
        ("timeframe", Value::String("1m".into())),
        ("version", serde_json::json!(1)),
    ]);
    format!(
        "vs1_{:x}",
        Sha256::digest(serde_json::to_vec(&m).expect("fixed identity JSON"))
    )
}
impl Scope {
    pub fn matches(&self, feed: &Feed) -> bool {
        let Some(d) = feed.document.as_ref() else {
            return false;
        };
        let s = &self.order_book_series;
        let valid_id = |v: &str| {
            !v.is_empty() && v.trim() == v && v.len() <= 256 && !v.chars().any(char::is_control)
        };
        ((requested(d) && timeframe_ok(&self.chart_timeframe))
            || (self.dom && dom_timeframe_ok(&self.chart_timeframe)))
            && feed.loaded
            && valid_id(&self.chart_id)
            && valid_id(&self.instrument_id)
            && valid_id(&self.chart_series_id)
            && self.chart_id == d.id
            && d.instrument.get("instrumentId").and_then(Value::as_str) == Some(&self.instrument_id)
            && d.series.get("instrumentId").and_then(Value::as_str) == Some(&self.instrument_id)
            && d.series.get("seriesId").and_then(Value::as_str) == Some(&self.chart_series_id)
            && d.series.get("timeframe").and_then(Value::as_str) == Some(&self.chart_timeframe)
            && d.series.get("sessionScope").and_then(Value::as_str) == Some(&self.session_scope)
            && (self.historical || self.live)
            && s["identityVersion"].as_u64() == Some(1)
            && s["seriesId"].as_str()
                == Some(order_book_series_id(&self.instrument_id, &self.session_scope).as_str())
            && s["instrumentId"].as_str() == Some(&self.instrument_id)
            && s["capability"] == "order_book"
            && s["timeframe"] == "1m"
            && s["priceBasis"] == "last"
            && s["sessionScope"].as_str() == Some(&self.session_scope)
            && s["adjustment"] == "not_applicable"
            && s["adjustmentAnchor"].is_null()
            && s["importId"].is_null()
            && s["provider"].is_null()
            && s["key"].is_null()
            && s["referenceKind"].is_null()
            && s["valueUnit"].is_null()
            && if feed.replay {
                self.replay_cutoff.is_some()
                    && self.replay_cutoff == feed.replay_at
                    && !self.live
                    && self.historical
            } else {
                self.replay_cutoff.is_none()
            }
    }
    fn series_id(&self) -> Option<&str> {
        self.order_book_series["seriesId"].as_str()
    }
}
fn ns(v: &Value) -> Result<i128, BookError> {
    let s = v.as_str().ok_or(BookError)?;
    if s.len() < 16 || s.len() > 20 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BookError);
    }
    let n = s.parse::<i128>().map_err(|_| BookError)?;
    let ms = i64::try_from(n / 1_000_000).map_err(|_| BookError)?;
    chrono::DateTime::from_timestamp_millis(ms).ok_or(BookError)?;
    Ok(n)
}
fn ms(n: i128) -> i64 {
    (n / 1_000_000) as i64
}
fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| {
            v.as_str()
                .filter(|s| s.len() <= 64)
                .and_then(|s| s.parse().ok())
        })
        .filter(|v| v.is_finite() && *v > 0.)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    pub bids: Vec<[f64; 2]>,
    pub asks: Vec<[f64; 2]>,
}
impl Book {
    fn parse(raw: &Value) -> Result<Self, BookError> {
        let owned;
        let r = if let Some(s) = raw.as_str() {
            if s.len() > 200_000 {
                return Err(BookError);
            }
            owned = serde_json::from_str::<Value>(s).map_err(|_| BookError)?;
            &owned
        } else {
            raw
        };
        if !r.is_object() || (r.get("bids").is_none() && r.get("asks").is_none()) {
            return Err(BookError);
        }
        let side = |key: &str| -> Result<Vec<[f64; 2]>, BookError> {
            let Some(v) = r.get(key) else {
                return Ok(vec![]);
            };
            let a = v.as_array().ok_or(BookError)?;
            if a.len() > MAX_SIDE {
                return Err(BookError);
            }
            let out = a
                .iter()
                .map(|v| {
                    if let Some(p) = v.as_array() {
                        if p.len() != 2 {
                            return Err(BookError);
                        }
                        Ok([
                            number(&p[0]).ok_or(BookError)?,
                            number(&p[1]).ok_or(BookError)?,
                        ])
                    } else if v.is_object() {
                        let p = v
                            .get("price")
                            .or_else(|| v.get("p"))
                            .and_then(number)
                            .ok_or(BookError)?;
                        let q = ["qty", "size", "q", "volume"]
                            .into_iter()
                            .find_map(|k| v.get(k).and_then(number))
                            .ok_or(BookError)?;
                        Ok([p, q])
                    } else {
                        Err(BookError)
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut prices = out.iter().map(|l| l[0]).collect::<Vec<_>>();
            prices.sort_by(f64::total_cmp);
            if prices.windows(2).any(|w| w[0] == w[1])
                || !out.iter().map(|l| l[1]).sum::<f64>().is_finite()
            {
                return Err(BookError);
            }
            Ok(out)
        };
        Ok(Self {
            bids: side("bids")?,
            asks: side("asks")?,
        })
    }
    pub fn cells(&self) -> usize {
        self.bids.len() + self.asks.len()
    }
    /// Preserve received sides in Book; single-channel heatmap treats each
    /// individual level as qty. Reusing one channel ensures dense peak=max
    /// rather than summing bid/ask or quantities across timestamps.
    pub fn display_column(&self, time: i64) -> Column {
        Column {
            time,
            levels: self
                .bids
                .iter()
                .chain(&self.asks)
                .map(|l| Level {
                    price: l[0],
                    long_qty: l[1],
                    short_qty: 0.,
                })
                .collect(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Historical,
    SessionSnapshot,
    StreamUpdate,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub event_ns: i128,
    pub received_ns: Option<i128>,
    pub origin: Origin,
    pub book: Book,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Reset,
    History,
    Session,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    generation: u64,
    scope: Scope,
    kind: Kind,
    payload: Value,
}
pub fn parse_fixture(raw: &str) -> Result<Vec<Envelope>, BookError> {
    if raw.len() > MAX_BYTES {
        return Err(BookError);
    }
    let frames = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|_| BookError))
        .collect::<Result<Vec<_>, _>>()?;
    if frames.is_empty() || frames.len() > 2048 {
        return Err(BookError);
    }
    Ok(frames)
}
pub fn read_fixture(p: &Path) -> Result<Vec<Envelope>, BookError> {
    if std::fs::metadata(p).map_err(|_| BookError)?.len() > MAX_BYTES as u64 {
        return Err(BookError);
    }
    parse_fixture(&std::fs::read_to_string(p).map_err(|_| BookError)?)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cache {
    pub scope: Option<Scope>,
    pub generation: u64,
    pub revision: u64,
    pub records: BTreeMap<i64, Arc<Record>>,
    pub latest_live: Option<Arc<Record>>,
    pub status: Option<String>,
    pub session_ready: bool,
    pub revoked: bool,
    pub history_received: bool,
}
impl Cache {
    pub fn from_fixture(feed: &Feed, frames: Vec<Envelope>) -> Result<Self, BookError> {
        let mut cache = Self::default();
        for f in frames {
            cache.apply(feed, f)?;
        }
        Ok(cache)
    }
    fn insert(&mut self, r: Record) -> Result<(), BookError> {
        if r.book.cells() == 0 {
            if r.origin != Origin::Historical
                && self.latest_live.as_ref().is_none_or(|old| {
                    (r.event_ns, r.received_ns) >= (old.event_ns, old.received_ns)
                })
            {
                self.latest_live = None;
            }
            return Ok(());
        }
        let cutoff = self.scope.as_ref().and_then(|s| s.replay_cutoff);
        // A recorded book stores a *minute bucket* timestamp, not the
        // intraminute capture time. In replay omit the not-yet-closed minute.
        if cutoff.is_some_and(|t| {
            if r.origin == Origin::Historical {
                r.event_ns + 60_000 * 1_000_000 > (i128::from(t) + 1) * 1_000_000
            } else {
                r.event_ns / 1_000_000 > i128::from(t)
            }
        }) {
            return Ok(());
        }
        let key = ms(r.event_ns).div_euclid(60_000) * 60_000;
        // Historical bucket can never replace an exact newer live observation.
        // Session replace and update preserve source timestamp separately.
        if self.records.get(&key).is_some_and(|old| {
            (old.origin == Origin::StreamUpdate && r.origin != Origin::StreamUpdate)
                || (old.origin != Origin::Historical && r.origin == Origin::Historical)
                || (old.origin != Origin::Historical
                    && r.origin != Origin::Historical
                    && (old.event_ns, old.received_ns) > (r.event_ns, r.received_ns))
        }) {
            return Ok(());
        }
        let r = Arc::new(r);
        if r.origin != Origin::Historical
            && self
                .latest_live
                .as_ref()
                .is_none_or(|old| (r.event_ns, r.received_ns) >= (old.event_ns, old.received_ns))
        {
            self.latest_live = Some(r.clone());
        }
        self.records.insert(key, r);
        while self.records.len() > MAX_BOOKS {
            self.records.pop_first();
        }
        if self.records.values().map(|r| r.book.cells()).sum::<usize>() > MAX_CELLS {
            return Err(BookError);
        }
        Ok(())
    }
    fn page(&mut self, raw: &Value, origin: Origin) -> Result<(), BookError> {
        let scope = self.scope.as_ref().ok_or(BookError)?;
        if raw["instrumentId"].as_str() != Some(&scope.instrument_id)
            || raw["seriesId"].as_str() != scope.series_id()
            || raw["revision"].as_u64().is_none()
            || raw["hasMoreBefore"].as_bool().is_none()
            || !raw["forming"].is_null()
        {
            return Err(BookError);
        }
        let cols = raw["columns"].as_object().ok_or(BookError)?;
        let times = cols
            .get("time")
            .and_then(Value::as_array)
            .ok_or(BookError)?;
        if times.len() > 5000 {
            return Err(BookError);
        }
        if times.is_empty() {
            return Ok(());
        }
        let levels = cols.get("levels").and_then(Value::as_array);
        let (bids, asks) = (
            cols.get("bids").and_then(Value::as_array),
            cols.get("asks").and_then(Value::as_array),
        );
        if levels.is_some_and(|l| l.len() != times.len())
            || levels.is_none()
                && (bids.is_none() && asks.is_none()
                    || bids.is_some_and(|l| l.len() != times.len())
                    || asks.is_some_and(|l| l.len() != times.len()))
        {
            return Err(BookError);
        }
        let mut prev = None;
        for (i, t) in times.iter().enumerate() {
            let event_ns = ns(t)?;
            if prev.is_some_and(|old| old >= event_ns)
                || origin == Origin::Historical && event_ns % (60_000 * 1_000_000) != 0
            {
                return Err(BookError);
            }
            prev = Some(event_ns);
            let pair;
            let value = if let Some(l) = levels {
                &l[i]
            } else {
                pair = serde_json::json!({"bids":bids.map_or_else(||serde_json::json!([]),|l|l[i].clone()),
                                       "asks":asks.map_or_else(||serde_json::json!([]),|l|l[i].clone())});
                &pair
            };
            self.insert(Record {
                event_ns,
                received_ns: None,
                origin,
                book: Book::parse(value)?,
            })?;
        }
        Ok(())
    }
    pub fn apply(&mut self, feed: &Feed, e: Envelope) -> Result<(), BookError> {
        if e.generation == 0
            || !e.scope.matches(feed)
            || (!e.scope.dom && !feed.document.as_ref().is_some_and(visible))
        {
            return Err(BookError);
        }
        if matches!(e.kind, Kind::Reset) {
            if e.generation <= self.generation || !e.payload.is_null() {
                return Err(BookError);
            }
            *self = Self {
                scope: Some(e.scope),
                generation: e.generation,
                revision: self.revision.wrapping_add(1),
                ..Self::default()
            };
            return Ok(());
        }
        if self.revoked || self.generation != e.generation || self.scope.as_ref() != Some(&e.scope)
        {
            return Err(BookError);
        }
        let mut next = self.clone();
        match e.kind {
            Kind::History => {
                if !e.scope.historical {
                    return Err(BookError);
                }
                next.page(&e.payload, Origin::Historical)?;
                next.history_received = true;
            }
            Kind::Session => {
                if !e.scope.live || e.scope.replay_cutoff.is_some() {
                    return Err(BookError);
                }
                match e.payload["type"].as_str().ok_or(BookError)? {
                    "replace" => {
                        next.page(&e.payload["page"], Origin::SessionSnapshot)?;
                        next.session_ready = true;
                    }
                    "update" => {
                        if !next.session_ready {
                            return Err(BookError);
                        }
                        let row = &e.payload["row"];
                        let event_ns = ns(&row["time"])?;
                        let received_ns = Some(ns(&e.payload["receivedAt"])?);
                        if next.latest_live.as_ref().is_some_and(|old| {
                            (event_ns, received_ns) < (old.event_ns, old.received_ns)
                        }) {
                            return Err(BookError);
                        }
                        next.insert(Record {
                            event_ns,
                            received_ns,
                            origin: Origin::StreamUpdate,
                            book: Book::parse(row)?,
                        })?;
                    }
                    "status" => {
                        let state = e.payload["state"].as_str().ok_or(BookError)?;
                        ns(&e.payload["since"])?;
                        if !matches!(
                            state,
                            "connecting"
                                | "live"
                                | "delayed"
                                | "history_only"
                                | "market_closed"
                                | "recovering"
                                | "failed"
                        ) {
                            return Err(BookError);
                        }
                        next.status = Some(state.into());
                        if matches!(state, "connecting" | "history_only" | "market_closed") {
                            next.latest_live = None;
                        }
                        if matches!(state, "recovering" | "failed") {
                            next.revoked = true;
                            next.latest_live = None;
                            next.session_ready = false;
                        }
                    }
                    // Market AuxSession order_book never emits trade/point append.
                    _ => return Err(BookError),
                }
            }
            Kind::Reset => unreachable!(),
        }
        next.revision = next.revision.wrapping_add(1);
        *self = next;
        Ok(())
    }
    pub fn active_for(&self, feed: &Feed) -> bool {
        self.scope
            .as_ref()
            .is_some_and(|s| s.matches(feed) && timeframe_ok(&s.chart_timeframe))
            && feed.document.as_ref().is_some_and(visible)
    }
    /// In a separate explicit DOM scope the heatmap need not be present or
    /// visible. A currently active heatmap scope may display its existing
    /// cache without any new subscription or permission.
    pub fn dom_active_for(&self, feed: &Feed) -> bool {
        self.scope
            .as_ref()
            .is_some_and(|s| s.matches(feed) && (s.dom || self.active_for(feed)))
    }
    /// Explicit historical-only adapter result for a recorded DOM preview.
    /// Never substitute for latest(), and never take a live observation.
    /// A stored minute's capture instant is unknown; require its entire
    /// bucket to fit in the received *closed* Chart window.
    pub fn latest_recorded(&self, feed: &Feed) -> Option<&Record> {
        let scope = self.scope.as_ref()?;
        if !self.dom_active_for(feed)
            || !scope.historical
            || scope.live
            || self.revoked
            || !self.history_received
        {
            return None;
        }
        let end = feed.closed().last()?.close_time;
        let first = feed.closed().first()?.time;
        let cutoff = if feed.replay {
            end.min(feed.replay_at?.saturating_add(1))
        } else {
            end
        };
        if cutoff <= first {
            return None;
        }
        self.records.range(first..cutoff).rev().find_map(|(_, r)| {
            (r.origin == Origin::Historical
                && r.event_ns + 60_000 * 1_000_000 <= i128::from(cutoff) * 1_000_000)
                .then_some(r.as_ref())
        })
    }
    /// Live book is queryable only in the verified current generation. Historical
    /// replay uses an actual <= cutoff stored observation; never label as live.
    pub fn latest(&self, feed: &Feed) -> Option<&Record> {
        if !self.dom_active_for(feed) {
            return None;
        }
        if feed.replay {
            self.records.values().next_back().map(Arc::as_ref)
        } else if !self.revoked
            && self.session_ready
            && !matches!(
                self.status.as_deref(),
                Some("connecting" | "history_only" | "market_closed" | "recovering" | "failed")
            )
        {
            self.latest_live.as_deref()
        } else {
            None
        }
    }
}
#[derive(Clone)]
struct Renderer {
    columns: Arc<Vec<Column>>,
    step: f64,
    gain: f64,
    p95: [f64; 3],
    dark: bool,
    text: Color32,
}
impl Primitive for Renderer {
    fn draw(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass == PrimitivePass::Below {
            heatmap_view::paint_grid(
                p,
                v,
                &self.columns,
                self.step,
                ColorMode::Intensity,
                self.p95.map(|v| v / self.gain),
                self.dark,
                self.text,
                "Order-book liquidity · received sizes",
            );
        }
    }
}
#[derive(Default)]
pub struct View {
    owned: Option<(
        PrimitiveId,
        Scope,
        u64,
        u64,
        i64,
        i64,
        f64,
        f64,
        bool,
        Color32,
    )>,
}
impl View {
    pub fn active(&self) -> bool {
        self.owned.is_some()
    }
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        feed: &Feed,
        cache: &Cache,
        theme: &Theme,
        available: bool,
    ) {
        let next = (|| {
            if !available || !cache.active_for(feed) {
                return None;
            }
            let doc = feed.document.as_ref()?;
            if matches!(
                doc.chart_type.as_str(),
                "renko" | "kagi" | "point_figure" | "range" | "line_break"
            ) {
                return None;
            }
            let ind = indicator(doc)?;
            if ind.get("paneId").and_then(Value::as_str).unwrap_or("price") != "price" {
                return None;
            }
            let read = |k: &str, default: f64| match ind.get("params").and_then(|p| p.get(k)) {
                None => Some(default),
                Some(v) => v.as_f64().filter(|v| v.is_finite()),
            };
            let step = read("price_step", 0.)?;
            let gain = read("intensity", 1.)?.max(0.2);
            if step < 0. || gain > 100. {
                return None;
            }
            let first = feed.bars().next()?.time;
            let last = feed.bars().last()?.close_time;
            let last = if feed.replay {
                last.min(feed.replay_at?.saturating_add(1))
            } else {
                last
            };
            if last <= first {
                return None;
            }
            Some((
                cache.scope.as_ref()?.clone(),
                cache.generation,
                cache.revision,
                first,
                last,
                step,
                gain,
                theme.dark,
                theme.chart.axis_text,
            ))
        })();
        if self.owned.as_ref().is_some_and(|o| {
            next.as_ref().is_some_and(|n| {
                (&o.1, o.2, o.3, o.4, o.5, o.6, o.7, o.8, o.9)
                    == (&n.0, n.1, n.2, n.3, n.4, n.5, n.6, n.7, n.8)
            })
        }) {
            return;
        }
        if let Some(old) = self.owned.take() {
            chart.detach_primitive(old.0);
        }
        if let Some((scope, generation, rev, first, last, step, gain, dark, text)) = next {
            let cols = cache
                .records
                .range(first..last)
                .map(|(t, r)| r.book.display_column(*t))
                .collect::<Vec<_>>();
            if cols.is_empty() {
                return;
            }
            let p95 = heatmap_view::channel_p95(&cols);
            if let Some(id) = chart.attach_primitive(
                SeriesId::MAIN,
                Renderer {
                    columns: Arc::new(cols),
                    step,
                    gain,
                    p95,
                    dark,
                    text,
                },
            ) {
                self.owned = Some((
                    id, scope, generation, rev, first, last, step, gain, dark, text,
                ));
            }
        }
    }
}
