//! Read-only Market footprint fixture adapter. Actual Market result/session
//! schemas are separate from Chart's private stream. Scope and generation
//! are explicit subscription metadata in the fixture envelope, not claimed
//! Host authorization. No Market connection or account operation is opened.
use crate::{feed::Feed, series_view::parse_color, wire::Document};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, vec2};
use egui_charts::{
    model::{AutoscaleInfo, Bar},
    theme::Theme,
    widget::{Chart, Primitive, PrimitiveId, PrimitivePass, PrimitiveView, SeriesId},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::Path,
};
use thiserror::Error;

const MAX_BYTES: usize = 8_000_000;
const MAX_BARS: usize = 600;
const MAX_LEVELS: usize = 2048;
const MAX_TOTAL_LEVELS: usize = 100_000;
const MIN_SPACING: f32 = 18.;
#[derive(Debug, Error)]
#[error("Invalid, stale, out-of-scope or oversized footprint fixture")]
pub struct FootprintError;
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SideKind {
    Exchange,
    Inferred,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Auto,
    Trades,
}
/// A local display choice, not a Market request identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClusterMode {
    BidAsk,
    Delta,
    Profile,
    DeltaProfile,
}
impl ClusterMode {
    pub fn for_doc(doc: &Document) -> Option<Self> {
        match doc.display.pointer("/footprint/cluster") {
            None => Some(Self::BidAsk),
            Some(v) => match v.as_str()? {
                "bidAsk" => Some(Self::BidAsk),
                "delta" => Some(Self::Delta),
                "profile" => Some(Self::Profile),
                "deltaProfile" => Some(Self::DeltaProfile),
                _ => None,
            },
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BidAsk => "Bid / Ask",
            Self::Delta => "Delta",
            Self::Profile => "Volume Profile",
            Self::DeltaProfile => "Delta Profile",
        }
    }
}
fn default_ratio() -> f64 {
    3.
}
fn default_run() -> usize {
    3
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scope {
    pub chart_id: String,
    pub instrument_id: String,
    pub series_id: String,
    pub timeframe: String,
    pub session_scope: String,
    pub mode: Mode,
    pub requested_step: Option<f64>,
    #[serde(default = "default_ratio")]
    pub imbalance_ratio: f64,
    #[serde(default = "default_run")]
    pub min_imbalance_run: usize,
}
fn str_field<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
}
fn timeframe_ok(t: &str) -> bool {
    let Some((num, unit)) = t.split_at_checked(t.len().saturating_sub(1)) else {
        return false;
    };
    num.parse::<u64>()
        .ok()
        .and_then(|v| {
            v.checked_mul(match unit {
                "m" => 60,
                "h" => 3600,
                "d" => 86400,
                _ => 0,
            })
        })
        .is_some_and(|s| (60..=86400).contains(&s))
}
impl Scope {
    fn for_doc(doc: &Document) -> Option<Self> {
        if doc.chart_type != "footprint" {
            return None;
        }
        let settings = doc.display.get("footprint");
        // Cluster is only a presentation mode; verify it is recognized but
        // do not retire received data just for a different local renderer.
        ClusterMode::for_doc(doc)?;
        let ratio = match settings.and_then(|v| v.get("imbalanceRatio")) {
            None => default_ratio(),
            Some(v) => v
                .as_f64()
                .filter(|v| v.is_finite() && *v > 1. && *v <= 100.)?,
        };
        let run = match settings.and_then(|v| v.get("minImbalanceRun")) {
            None => default_run(),
            Some(v) => usize::try_from(v.as_u64()?)
                .ok()
                .filter(|n| (1..=20).contains(n))?,
        };
        let mode = match settings
            .and_then(|v| v.get("mode"))
            .and_then(Value::as_str)
            .unwrap_or("auto")
        {
            "auto" => Mode::Auto,
            "trades" => Mode::Trades,
            _ => return None,
        };
        let requested_step = match settings.and_then(|v| v.get("step")) {
            None => None,
            Some(v) if v.is_null() => None,
            Some(v) => Some(v.as_f64().filter(|v| v.is_finite() && *v > 0.)?),
        };
        let timeframe = str_field(&doc.series, "timeframe")?;
        if !timeframe_ok(timeframe) {
            return None;
        }
        let instrument_id = str_field(&doc.instrument, "instrumentId")?;
        if str_field(&doc.series, "instrumentId")? != instrument_id {
            return None;
        }
        Some(Self {
            chart_id: doc.id.clone(),
            instrument_id: instrument_id.into(),
            series_id: str_field(&doc.series, "seriesId")?.into(),
            timeframe: timeframe.into(),
            session_scope: str_field(&doc.series, "sessionScope")?.into(),
            mode,
            requested_step,
            imbalance_ratio: ratio,
            min_imbalance_run: run,
        })
    }
    pub fn matches(&self, doc: &Document) -> bool {
        Self::for_doc(doc).as_ref() == Some(self)
    }
}
fn ns_ms<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let s = String::deserialize(d)?;
    if s.len() < 16 || s.len() > 20 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(serde::de::Error::custom(
            "Expected exact nanosecond timestamp string",
        ));
    }
    let n = s.parse::<i128>().map_err(serde::de::Error::custom)?;
    if n % 1_000_000 != 0 {
        return Err(serde::de::Error::custom("Non-millisecond bucket boundary"));
    }
    let ms = i64::try_from(n / 1_000_000).map_err(serde::de::Error::custom)?;
    chrono::DateTime::from_timestamp_millis(ms)
        .ok_or_else(|| serde::de::Error::custom("Timestamp out of range"))?;
    Ok(ms)
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Level {
    pub price: f64,
    pub buy_volume: f64,
    pub sell_volume: f64,
    pub total_volume: f64,
    pub delta: f64,
    pub buy_imbalance: bool,
    pub sell_imbalance: bool,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    pub from_price: f64,
    pub to_price: f64,
    pub count: usize,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FootprintBar {
    #[serde(deserialize_with = "ns_ms")]
    pub time: i64,
    #[serde(deserialize_with = "ns_ms")]
    pub close_time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub buy_volume: f64,
    pub sell_volume: f64,
    pub delta: f64,
    pub poc: f64,
    pub side_kind: SideKind,
    pub buy_imbalance_runs: Vec<Run>,
    pub sell_imbalance_runs: Vec<Run>,
    pub levels: Vec<Level>,
}
fn finite_nonneg(v: f64) -> bool {
    v.is_finite() && v >= 0.
}
fn approx(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.)
}
fn same_price(a: f64, b: f64, step: f64) -> bool {
    a.is_finite()
        && b.is_finite()
        && (a - b).abs() <= (step * 1e-6).max(f64::EPSILON * a.abs().max(b.abs()).max(1.) * 8.)
}
fn totals(v: f64, b: f64, s: f64, d: f64) -> bool {
    finite_nonneg(v)
        && finite_nonneg(b)
        && finite_nonneg(s)
        && approx(d, b - s)
        && (b + s <= v || approx(b + s, v))
}
impl FootprintBar {
    fn validate(&self, step: f64) -> bool {
        if self.close_time <= self.time
            || self.levels.is_empty()
            || self.levels.len() > MAX_LEVELS
            || [self.open, self.high, self.low, self.close, self.poc]
                .iter()
                .any(|n| !n.is_finite())
            || self.high < self.open.max(self.close)
            || self.low > self.open.min(self.close)
            || self.low > self.high
            || !totals(self.volume, self.buy_volume, self.sell_volume, self.delta)
        {
            return false;
        }
        if self.levels.windows(2).any(|w| w[0].price >= w[1].price) {
            return false;
        }
        if !self.levels.iter().all(|l| {
            l.price.is_finite()
                && (l.price + step).is_finite()
                && (l.price <= self.high || same_price(l.price, self.high, step))
                && (l.price + step >= self.low || same_price(l.price + step, self.low, step))
                && totals(l.total_volume, l.buy_volume, l.sell_volume, l.delta)
        }) {
            return false;
        }
        let (v, b, s) = self.levels.iter().fold((0., 0., 0.), |(v, b, s), l| {
            (v + l.total_volume, b + l.buy_volume, s + l.sell_volume)
        });
        if !approx(v, self.volume) || !approx(b, self.buy_volume) || !approx(s, self.sell_volume) {
            return false;
        }
        let max = self
            .levels
            .iter()
            .map(|l| l.total_volume)
            .fold(0., f64::max);
        if !self
            .levels
            .iter()
            .any(|l| same_price(l.price, self.poc, step) && approx(l.total_volume, max))
        {
            return false;
        }
        self.buy_imbalance_runs
            .iter()
            .chain(&self.sell_imbalance_runs)
            .all(|r| {
                r.from_price.is_finite()
                    && r.to_price.is_finite()
                    && r.from_price <= r.to_price
                    && r.count > 0
                    && r.count <= self.levels.len()
            })
            && self.buy_imbalance_runs.len() <= self.levels.len()
            && self.sell_imbalance_runs.len() <= self.levels.len()
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResultFrame {
    symbol: String,
    instrument_id: String,
    timeframe: String,
    price_step: Option<f64>,
    side_kind: SideKind,
    bars: Vec<FootprintBar>,
    total: Option<usize>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SessionFrame {
    Snapshot {
        bars: Vec<FootprintBar>,
        side_kind: SideKind,
        price_step: Option<f64>,
    },
    Bar {
        bar: FootprintBar,
        closed: bool,
        price_step: Option<f64>,
    },
    Status {
        state: String,
        problem: Option<Value>,
    },
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FrameKind {
    Reset,
    Range,
    Session,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    generation: u64,
    scope: Scope,
    kind: FrameKind,
    payload: Value,
}
pub fn read_fixture(path: &Path) -> Result<Vec<Envelope>, FootprintError> {
    if std::fs::metadata(path).map_err(|_| FootprintError)?.len() > MAX_BYTES as u64 {
        return Err(FootprintError);
    }
    let raw = std::fs::read_to_string(path).map_err(|_| FootprintError)?;
    parse_fixture(&raw)
}
pub fn parse_fixture(raw: &str) -> Result<Vec<Envelope>, FootprintError> {
    if raw.len() > MAX_BYTES {
        return Err(FootprintError);
    }
    let out = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Envelope>(l).map_err(|_| FootprintError))
        .collect::<Result<Vec<_>, _>>()?;
    if out.is_empty() || out.len() > 2048 {
        return Err(FootprintError);
    }
    Ok(out)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub bar: FootprintBar,
    pub from_session: bool,
    pub closed: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootprintCache {
    pub scope: Option<Scope>,
    pub generation: u64,
    pub revision: u64,
    pub ready: bool,
    pub session_ready: bool,
    pub revoked: bool,
    pub step: Option<f64>,
    pub records: BTreeMap<i64, Record>,
    pub status: Option<String>,
}
impl FootprintCache {
    fn accept_step(&mut self, step: Option<f64>) -> Result<f64, FootprintError> {
        let step = step
            .filter(|v| v.is_finite() && *v > 0.)
            .ok_or(FootprintError)?;
        if self.step.is_some_and(|v| v != step)
            || self
                .scope
                .as_ref()
                .and_then(|s| s.requested_step)
                .is_some_and(|v| v != step)
        {
            return Err(FootprintError);
        }
        self.step = Some(step);
        Ok(step)
    }
    fn insert(
        &mut self,
        b: FootprintBar,
        step: f64,
        from_session: bool,
        closed: bool,
    ) -> Result<(), FootprintError> {
        if !b.validate(step) {
            return Err(FootprintError);
        }
        if self.scope.as_ref().is_some_and(|s| s.mode == Mode::Trades)
            && b.side_kind != SideKind::Exchange
        {
            return Err(FootprintError);
        }
        if let Some(old) = self.records.get(&b.time) {
            if !from_session && old.from_session {
                return Ok(());
            }
            if from_session && old.from_session && old.closed && !closed {
                return Err(FootprintError);
            }
        }
        self.records.insert(
            b.time,
            Record {
                bar: b,
                from_session,
                closed,
            },
        );
        if self.records.len() > MAX_BARS
            || self
                .records
                .values()
                .map(|r| r.bar.levels.len())
                .sum::<usize>()
                > MAX_TOTAL_LEVELS
        {
            return Err(FootprintError);
        }
        Ok(())
    }
    pub fn apply(&mut self, doc: &Document, e: Envelope) -> Result<(), FootprintError> {
        if e.generation == 0 || !e.scope.matches(doc) {
            return Err(FootprintError);
        }
        if matches!(e.kind, FrameKind::Reset) {
            if e.generation <= self.generation || !e.payload.is_null() {
                return Err(FootprintError);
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
            return Err(FootprintError);
        }
        // Test-sized bounded fixture and transactional reducer: never leave
        // half an invalid frame in the cache.
        let mut next = self.clone();
        match e.kind {
            FrameKind::Range => {
                let r: ResultFrame =
                    serde_json::from_value(e.payload).map_err(|_| FootprintError)?;
                if r.instrument_id != e.scope.instrument_id
                    || r.timeframe != e.scope.timeframe
                    || r.symbol.is_empty()
                    || r.bars.len() > MAX_BARS
                    || r.total.is_some_and(|n| n < r.bars.len())
                    || r.next_cursor.as_ref().is_some_and(|s| s.len() > 4096)
                    || (e.scope.mode == Mode::Trades && r.side_kind != SideKind::Exchange)
                {
                    return Err(FootprintError);
                }
                let step = next.accept_step(r.price_step)?;
                let mut ids = BTreeSet::new();
                for bar in r.bars {
                    if !ids.insert(bar.time) {
                        return Err(FootprintError);
                    }
                    next.insert(bar, step, false, true)?;
                }
                next.ready = true;
            }
            FrameKind::Session => {
                let f: SessionFrame =
                    serde_json::from_value(e.payload).map_err(|_| FootprintError)?;
                match f {
                    SessionFrame::Snapshot {
                        bars,
                        side_kind,
                        price_step,
                    } => {
                        if bars.len() > MAX_BARS
                            || (e.scope.mode == Mode::Trades && side_kind != SideKind::Exchange)
                        {
                            return Err(FootprintError);
                        }
                        let step = next.accept_step(price_step)?;
                        let end = bars.iter().map(|b| b.time).max();
                        let mut ids = BTreeSet::new();
                        for b in bars {
                            if !ids.insert(b.time) {
                                return Err(FootprintError);
                            }
                            let closed = Some(b.time) != end;
                            next.insert(b, step, true, closed)?;
                        }
                        next.session_ready = true;
                        next.ready = true;
                    }
                    SessionFrame::Bar {
                        bar,
                        closed,
                        price_step,
                    } => {
                        if !next.session_ready {
                            return Err(FootprintError);
                        }
                        let step = next.accept_step(price_step.or(next.step))?;
                        next.insert(bar, step, true, closed)?;
                    }
                    SessionFrame::Status { state, problem } => {
                        if !matches!(
                            state.as_str(),
                            "subscribed" | "reconnecting" | "degraded" | "closed"
                        ) || problem.as_ref().is_some_and(|v| !v.is_object())
                        {
                            return Err(FootprintError);
                        }
                        if matches!(state.as_str(), "reconnecting" | "closed") {
                            next.records.clear();
                            next.revoked = true;
                            next.ready = false;
                            next.session_ready = false;
                            next.step = None;
                        }
                        next.status = Some(state);
                    }
                }
            }
            FrameKind::Reset => unreachable!(),
        }
        next.revision = next.revision.wrapping_add(1);
        *self = next;
        Ok(())
    }
    pub fn from_fixture(doc: &Document, frames: Vec<Envelope>) -> Result<Self, FootprintError> {
        let mut cache = Self::default();
        for f in frames {
            cache.apply(doc, f)?;
        }
        Ok(cache)
    }
    pub fn active_for(&self, feed: &Feed, document_style: bool) -> bool {
        document_style
            && feed.loaded
            && self.ready
            && self.step.is_some()
            && feed
                .document
                .as_ref()
                .is_some_and(|d| self.scope.as_ref().is_some_and(|s| s.matches(d)))
    }
    pub fn counts(&self) -> (usize, usize) {
        (
            self.records.len(),
            self.records
                .values()
                .filter(|r| r.bar.side_kind == SideKind::Inferred)
                .count(),
        )
    }
}
/// Web closed-historical partial data rule. Use canonical volume, not the
/// renderer's zero placeholder for absent volume.
pub fn partial(bar: &FootprintBar, ohlc: &Bar, is_last: bool) -> bool {
    if is_last {
        return false;
    }
    let r = ohlc.high - ohlc.low;
    if r <= 0. {
        return false;
    }
    let lo = bar.levels.first().map_or(bar.low, |l| l.price.min(bar.low));
    let hi = bar
        .levels
        .last()
        .map_or(bar.high, |l| l.price.max(bar.high));
    let volume = ohlc
        .payload
        .as_ref()
        .and_then(|v| v.get("volume"))
        .and_then(Value::as_f64);
    let vol_bad = volume
        .filter(|n| n.is_finite() && *n > 0.)
        .map_or(bar.levels.len() <= 1, |v| bar.volume < v * 0.30);
    hi - lo < r * 0.35 && vol_bad
}
pub fn aligned<'a>(
    cache: &'a FootprintCache,
    b: &Bar,
    is_last: bool,
    replay_cutoff: Option<i64>,
) -> Option<&'a FootprintBar> {
    let t = b.time.timestamp_millis();
    let record = cache.records.get(&t)?;
    let bar = &record.bar;
    let close = b.payload.as_ref()?.get("closeTime")?.as_i64()?;
    // The Market bucket is exclusive, while Chart may use inclusive close
    // (one millisecond earlier). Do not alias different bars or future trades.
    if bar.close_time != close && bar.close_time != close.checked_add(1)? {
        return None;
    }
    if replay_cutoff.is_some_and(|cutoff| bar.close_time > cutoff) {
        return None;
    }
    if bar.volume <= 0. || partial(bar, b, is_last) {
        return None;
    }
    Some(bar)
}

/// Original web computeValueArea: start at the nearest received POC,
/// or max-volume bucket if absent. Expand to the larger neighbor, up on
/// ties, until 70% of total volume is included. Bounds are received bucket
/// prices, not inferred market trades or extrapolated price steps.
pub fn value_area(levels: &[Level], poc: Option<f64>) -> Option<(f64, f64)> {
    if levels.is_empty() {
        return None;
    }
    let volumes: Vec<_> = levels
        .iter()
        .map(|l| {
            if l.total_volume > 0. {
                l.total_volume
            } else {
                (l.buy_volume + l.sell_volume).max(0.)
            }
        })
        .collect();
    if volumes.iter().any(|v| !v.is_finite() || *v < 0.) {
        return None;
    }
    let total: f64 = volumes.iter().sum();
    if !total.is_finite() {
        return None;
    }
    let mut center = 0;
    let mut best = f64::INFINITY;
    let mut max_vol = -1.;
    for (i, l) in levels.iter().enumerate() {
        if let Some(p) = poc {
            let d = (l.price - p).abs();
            if d < best {
                center = i;
                best = d;
            }
        } else if volumes[i] > max_vol {
            center = i;
            max_vol = volumes[i];
        }
    }
    let mut lo = center;
    let mut hi = center;
    let mut acc = volumes[center];
    while acc < total * 0.7 && (lo > 0 || hi + 1 < levels.len()) {
        let down = if lo > 0 { volumes[lo - 1] } else { -1. };
        let up = if hi + 1 < levels.len() {
            volumes[hi + 1]
        } else {
            -1.
        };
        if up >= down {
            hi += 1;
            acc += volumes[hi];
        } else {
            lo -= 1;
            acc += volumes[lo];
        }
    }
    Some((levels[lo].price, levels[hi].price))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileWidths {
    pub total: f32,
    pub sell: f32,
    pub buy: f32,
    pub neutral: f32,
}
/// Geometry exactly from the stored base-bucket side and total volumes.
pub fn profile_widths(level: &Level, max_total: f64, col_w: f32) -> ProfileWidths {
    let w = ((level.total_volume / max_total.max(1e-12)).clamp(0., 1.) as f32 * col_w)
        .max(2.)
        .min(col_w);
    let sell = if level.total_volume > 0. {
        (level.sell_volume / level.total_volume).clamp(0., 1.) as f32 * w
    } else {
        0.
    };
    let buy = if level.total_volume > 0. {
        ((level.buy_volume / level.total_volume).max(0.) as f32 * w).min((w - sell).max(0.))
    } else {
        0.
    };
    ProfileWidths {
        total: w,
        sell,
        buy,
        neutral: (w - sell - buy).max(0.),
    }
}
pub fn delta_profile_width(delta: f64, max_abs_delta: f64, half: f32) -> f32 {
    ((delta.abs() / max_abs_delta.max(1e-12)).clamp(0., 1.) as f32 * half)
        .max(2.)
        .min(half)
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    up: Color32,
    down: Color32,
    text: Color32,
    poc: Color32,
    show_candle: bool,
    show_poc: bool,
    show_stacked: bool,
    cluster: ClusterMode,
}
impl Look {
    fn new(doc: &Document, theme: &Theme) -> Self {
        let a = doc.display.get("appearance");
        let f = doc.display.get("footprint");
        let col = |k, d| {
            a.and_then(|v| v.get(k))
                .and_then(Value::as_str)
                .and_then(parse_color)
                .unwrap_or(d)
        };
        let yes = |k| f.and_then(|v| v.get(k)).and_then(Value::as_bool) != Some(false);
        Self {
            up: col("up", theme.chart.candle_up),
            down: col("down", theme.chart.candle_down),
            text: theme.chart.axis_text,
            poc: Color32::YELLOW,
            show_candle: yes("showCandle"),
            show_poc: yes("poc"),
            show_stacked: yes("stacked"),
            cluster: ClusterMode::for_doc(doc).unwrap_or(ClusterMode::BidAsk),
        }
    }
}
#[derive(Clone)]
struct FootprintPrimitive {
    cache: FootprintCache,
    look: Look,
    cutoff: Option<i64>,
}
fn compact(n: f64) -> String {
    if n == 0. {
        return "0".into();
    }
    let a = n.abs();
    let s = if a >= 1e9 {
        format!("{:.1}G", n / 1e9)
    } else if a >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if a >= 1000. {
        format!("{:.1}k", n / 1000.)
    } else if a >= 100. {
        format!("{n:.0}")
    } else if a >= 1. {
        format!("{n:.2}")
    } else if a >= 0.0001 {
        format!("{n:.5}")
    } else {
        return format!("{n:.1e}");
    };
    if !s.contains('.') || s.ends_with(['k', 'M', 'G']) {
        s
    } else {
        s.trim_end_matches('0').trim_end_matches('.').into()
    }
}
impl FootprintPrimitive {
    fn message(&self, p: &Painter, v: &PrimitiveView<'_>, s: &str) {
        p.text(
            v.mapping.rect.center_top() + vec2(0., 5.),
            Align2::CENTER_TOP,
            s,
            FontId::proportional(12.),
            self.look.text,
        );
    }
    fn candle(&self, p: &Painter, v: &PrimitiveView<'_>, b: &Bar, x: f32, width: f32) {
        let y = |price| v.mapping.price_to_y(price);
        let (o, h, l, c) = (y(b.open), y(b.high), y(b.low), y(b.close));
        if [o, h, l, c, x].iter().any(|v| !v.is_finite()) {
            return;
        }
        let color = if b.close >= b.open {
            self.look.up
        } else {
            self.look.down
        };
        p.line_segment([Pos2::new(x, h), Pos2::new(x, l)], Stroke::new(1., color));
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(x - width / 2., o.min(c)),
                Pos2::new(x + width / 2., (o.max(c)).max(o.min(c) + 1.)),
            ),
            0.,
            color,
        );
    }
    fn cluster(
        &self,
        p: &Painter,
        v: &PrimitiveView<'_>,
        b: &Bar,
        f: &FootprintBar,
        x: f32,
        spacing: f32,
        step: f64,
    ) {
        let col_w = (spacing - 2.).min(spacing * 0.86).max(6.);
        let spine = if self.look.show_candle {
            if col_w >= 32. { 3. } else { 2.5 }
        } else {
            1.
        };
        let half = ((col_w - spine) / 2.).max(2.);
        let left = x - spine / 2. - half;
        let right = x + spine / 2. + half;
        let max_side = f
            .levels
            .iter()
            .fold(1e-12f64, |a, l| a.max(l.buy_volume).max(l.sell_volume));
        let max_total = f.levels.iter().fold(1e-12f64, |a, l| a.max(l.total_volume));
        let max_delta = f.levels.iter().fold(1e-12f64, |a, l| a.max(l.delta.abs()));
        let va = value_area(&f.levels, Some(f.poc));
        let mut bottom = f32::NEG_INFINITY;
        let mut drew_numbers = false;
        for l in &f.levels {
            let a = v.mapping.price_to_y(l.price + step);
            let z = v.mapping.price_to_y(l.price);
            if !a.is_finite() || !z.is_finite() {
                continue;
            }
            let top = a.min(z);
            let height = (a - z).abs();
            let gap = if height >= 6. {
                1.
            } else if height >= 3.5 {
                0.5
            } else {
                0.
            };
            let h = (height - gap).max(1.5);
            bottom = bottom.max(top + h);
            if top + h < v.mapping.rect.top() || top > v.mapping.rect.bottom() {
                continue;
            }
            let in_va =
                va.is_some_and(|(lo, hi)| l.price >= lo - step * 0.1 && l.price <= hi + step * 0.1);
            let is_poc = self.look.show_poc && same_price(l.price, f.poc, step);
            let full = Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, top + h));
            let mut poc_rect = full;
            match self.look.cluster {
                ClusterMode::BidAsk => {
                    let detailed = half >= 22. && h >= 13.;
                    drew_numbers |= detailed;
                    let sell = Rect::from_min_size(Pos2::new(left, top), vec2(half, h));
                    let buy = Rect::from_min_size(Pos2::new(x + spine / 2., top), vec2(half, h));
                    for (rect, vol, color, imb) in [
                        (sell, l.sell_volume, self.look.down, l.sell_imbalance),
                        (buy, l.buy_volume, self.look.up, l.buy_imbalance),
                    ] {
                        // Original web VA/volume response (native colors and text).
                        let curve = (vol / max_side).clamp(0., 1.).powf(0.58) as f32;
                        let alpha = if vol <= 0. {
                            if in_va { 0.06 } else { 0.025 }
                        } else if detailed {
                            if imb {
                                if in_va { 0.62 } else { 0.44 }
                            } else if in_va {
                                0.18 + 0.46 * curve
                            } else {
                                0.06 + 0.18 * curve
                            }
                        } else if in_va {
                            0.30 + 0.62 * curve
                        } else {
                            0.09 + 0.22 * curve
                        };
                        p.rect_filled(rect, 0., color.gamma_multiply(alpha));
                        if detailed {
                            p.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                compact(vol),
                                FontId::monospace(10.),
                                self.look
                                    .text
                                    .gamma_multiply(if in_va || imb { 1. } else { 0.76 }),
                            );
                        }
                        if imb && detailed {
                            let rail = if rect.center().x < x {
                                rect.left()
                            } else {
                                rect.right() - 2.
                            };
                            p.rect_filled(
                                Rect::from_min_size(Pos2::new(rail, top), vec2(2., h)),
                                0.,
                                color,
                            );
                        }
                    }
                }
                ClusterMode::Delta => {
                    let detailed = col_w >= 32. && h >= 13.;
                    drew_numbers |= detailed;
                    let curve = (l.delta.abs() / max_delta).clamp(0., 1.).powf(0.58) as f32;
                    let alpha = if detailed {
                        if in_va {
                            0.20 + 0.44 * curve
                        } else {
                            0.08 + 0.20 * curve
                        }
                    } else if in_va {
                        0.30 + 0.58 * curve
                    } else {
                        0.10 + 0.24 * curve
                    };
                    let color = if l.delta >= 0. {
                        self.look.up
                    } else {
                        self.look.down
                    };
                    p.rect_filled(full, 0., color.gamma_multiply(alpha));
                    if detailed {
                        p.text(
                            full.center(),
                            Align2::CENTER_CENTER,
                            format!(
                                "{}{}",
                                if l.delta > 0. { "+" } else { "" },
                                compact(l.delta)
                            ),
                            FontId::monospace(10.),
                            self.look.text.gamma_multiply(if in_va { 1. } else { 0.76 }),
                        );
                    }
                }
                ClusterMode::Profile => {
                    let w = profile_widths(l, max_total, right - left);
                    let alpha = if in_va { 0.72 } else { 0.26 };
                    let mut a = left;
                    for (size, color) in [
                        (w.sell, self.look.down),
                        (w.buy, self.look.up),
                        (w.neutral, self.look.text.gamma_multiply(0.45)),
                    ] {
                        if size > 0. {
                            p.rect_filled(
                                Rect::from_min_size(Pos2::new(a, top), vec2(size, h)),
                                0.,
                                color.gamma_multiply(alpha),
                            );
                            a += size;
                        }
                    }
                    poc_rect = Rect::from_min_size(Pos2::new(left, top), vec2(w.total, h));
                }
                ClusterMode::DeltaProfile => {
                    let w = delta_profile_width(l.delta, max_delta, half);
                    let (a, color) = if l.delta >= 0. {
                        (x + spine / 2., self.look.up)
                    } else {
                        (x - spine / 2. - w, self.look.down)
                    };
                    poc_rect = Rect::from_min_size(Pos2::new(a, top), vec2(w, h));
                    p.rect_filled(
                        poc_rect,
                        0.,
                        color.gamma_multiply(if in_va { 0.76 } else { 0.28 }),
                    );
                }
            }
            if is_poc {
                p.rect_stroke(
                    poc_rect,
                    0.,
                    Stroke::new(1., self.look.poc),
                    StrokeKind::Inside,
                );
            }
        }
        if self.look.show_candle {
            self.candle(p, v, b, x, spine);
        }
        if self.look.show_stacked && self.look.cluster == ClusterMode::BidAsk && drew_numbers {
            for (runs, rail, col) in [
                (&f.sell_imbalance_runs, left - 2., self.look.down),
                (&f.buy_imbalance_runs, right, self.look.up),
            ] {
                for r in runs {
                    let a = v.mapping.price_to_y(r.to_price + step);
                    let z = v.mapping.price_to_y(r.from_price);
                    if a.is_finite() && z.is_finite() {
                        p.rect_filled(
                            Rect::from_min_max(
                                Pos2::new(rail, a.min(z)),
                                Pos2::new(rail + 2., a.max(z)),
                            ),
                            0.,
                            col,
                        );
                    }
                }
            }
        }
        if half >= 22.
            && drew_numbers
            && bottom.is_finite()
            && bottom + 22. < v.mapping.rect.bottom()
        {
            let delta = format!(
                "{}{}{}",
                if f.side_kind == SideKind::Inferred {
                    "~ "
                } else {
                    ""
                },
                if f.delta > 0. { "+" } else { "" },
                compact(f.delta)
            );
            p.text(
                Pos2::new(x, bottom + 4.),
                Align2::CENTER_TOP,
                delta,
                FontId::monospace(10.),
                if f.delta >= 0. {
                    self.look.up
                } else {
                    self.look.down
                },
            );
            p.text(
                Pos2::new(x, bottom + 16.),
                Align2::CENTER_TOP,
                compact(f.volume),
                FontId::monospace(10.),
                self.look.text,
            );
        } else if f.side_kind == SideKind::Inferred && bottom.is_finite() {
            p.text(
                Pos2::new(x, bottom + 2.),
                Align2::CENTER_TOP,
                "~",
                FontId::monospace(10.),
                self.look.text,
            );
        }
    }
}
impl Primitive for FootprintPrimitive {
    fn draw(&self, p: &Painter, v: &PrimitiveView<'_>, pass: PrimitivePass) {
        if pass != PrimitivePass::Series {
            return;
        }
        let Some(step) = self.cache.step else {
            return;
        };
        let end = v.visible.end.min(v.bars.len());
        let start = v.visible.start.min(end);
        let spacing = v.mapping.bar_spacing.abs();
        let mut clusters = 0;
        for i in start..end {
            let b = &v.bars[i];
            let x = v.index_to_x(i as f64);
            if spacing >= MIN_SPACING
                && let Some(f) = aligned(&self.cache, b, i + 1 == v.bars.len(), self.cutoff)
            {
                self.cluster(p, v, b, f, x, spacing, step);
                clusters += 1;
            } else {
                self.candle(p, v, b, x, (spacing * 0.6).clamp(1., 14.));
            }
        }
        if spacing < MIN_SPACING {
            self.message(p, v, "Zoom in for footprint clusters");
        } else if clusters == 0 {
            self.message(p, v, "No complete aligned footprint data; showing candles");
        }
    }
    fn autoscale_info(&self, bars: &[Bar], visible: Range<usize>) -> Option<AutoscaleInfo> {
        let step = self.cache.step?;
        let end = visible.end.min(bars.len());
        let bounds = (visible.start.min(end)..end)
            .filter_map(|i| {
                let b = &bars[i];
                let f = aligned(&self.cache, b, i + 1 == bars.len(), self.cutoff)?;
                Some((f.levels.first()?.price, f.levels.last()?.price + step))
            })
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))?;
        let mut info = AutoscaleInfo::from(bounds);
        info.margins.bottom = 24.;
        Some(info)
    }
}
#[derive(Default)]
pub struct FootprintView {
    owned: Option<(PrimitiveId, Scope, u64, u64, Option<i64>, Look)>,
}
impl FootprintView {
    pub fn active(&self) -> bool {
        self.owned.is_some()
    }
    pub fn sync(
        &mut self,
        chart: &mut Chart,
        cache: &FootprintCache,
        feed: &Feed,
        document_style: bool,
        theme: &Theme,
    ) {
        let next = feed
            .document
            .as_ref()
            .filter(|_| cache.active_for(feed, document_style))
            .and_then(|d| {
                Some((
                    cache.scope.as_ref()?.clone(),
                    cache.generation,
                    cache.revision,
                    if feed.replay {
                        Some(feed.replay_at.unwrap_or(i64::MIN))
                    } else {
                        None
                    },
                    Look::new(d, theme),
                ))
            });
        if self
            .owned
            .as_ref()
            .map(|(_, s, g, r, c, l)| (s.clone(), *g, *r, *c, *l))
            == next
        {
            return;
        }
        if let Some((id, _, _, _, _, _)) = self.owned.take() {
            chart.detach_primitive(id);
        }
        if let Some((scope, generation, revision, cutoff, look)) = next
            && let Some(id) = chart.attach_primitive(
                SeriesId::MAIN,
                FootprintPrimitive {
                    cache: cache.clone(),
                    look,
                    cutoff,
                },
            )
        {
            self.owned = Some((id, scope, generation, revision, cutoff, look));
        }
    }
}
