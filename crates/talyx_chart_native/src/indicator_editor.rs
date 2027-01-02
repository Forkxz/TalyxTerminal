//! Chart-owned native catalog and instance settings. The original Host remains the
//! sole document and Pine execution authority. Drafts never mutate the feed.
use crate::{
    controls::{Action, Response},
    feed::Feed,
    wire::Document,
};
use eframe::egui;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SOURCES: &[&str] = &[
    "open", "high", "low", "close", "hl2", "hlc3", "ohlc4", "hlcc4",
];
const PRICE: &str = "price";
pub const MAX_CATALOG_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub options: Option<Vec<Value>>,
    pub group: Option<String>,
    pub tooltip: Option<String>,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub source: String,
    pub id: String,
    pub title: String,
    pub short_title: String,
    pub description: String,
    pub category: String,
    pub overlay: bool,
    pub digest: String,
    pub inputs: Vec<Input>,
    pub error: Option<String>,
    #[serde(default)]
    pub reads_signals: bool,
    #[serde(default)]
    pub code_signal_channels: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct Catalog {
    pub entries: Vec<Entry>,
}

fn scalar(v: &Value) -> bool {
    v.is_boolean() || v.is_string() || v.is_number()
}
fn id(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.as_bytes()[0].is_ascii_alphanumeric()
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}
impl Catalog {
    pub fn parse(value: &Value) -> Result<Self, &'static str> {
        let raw = value
            .get("entries")
            .and_then(Value::as_array)
            .ok_or("Invalid indicator catalog")?;
        if raw.len() > 4096 {
            return Err("Indicator catalog too large");
        }
        let entries: Vec<Entry> = serde_json::from_value(Value::Array(raw.clone()))
            .map_err(|_| "Invalid indicator definition")?;
        let mut keys = BTreeSet::new();
        for e in &entries {
            if !matches!(e.source.as_str(), "builtin" | "user" | "derived")
                || e.id.is_empty()
                || e.id.len() > 256
                || e.inputs.len() > 512
                || !keys.insert((&e.source, &e.id))
            {
                return Err("Ambiguous indicator catalog");
            }
            let mut inputs = BTreeSet::new();
            for i in &e.inputs {
                if i.id.is_empty() || !inputs.insert(&i.id) {
                    return Err("Ambiguous indicator inputs");
                }
            }
        }
        Ok(Self { entries })
    }
    pub fn entry(&self, definition: &Value) -> Option<&Entry> {
        self.entries.iter().find(|e| {
            definition["source"].as_str() == Some(&e.source)
                && definition["id"].as_str() == Some(&e.id)
        })
    }
    pub fn categories(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.source == "builtin" && e.available())
            .map(|e| e.category.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    pub fn search<'a>(
        &'a self,
        query: &str,
        section: &str,
        favorites: &BTreeSet<String>,
    ) -> Vec<&'a Entry> {
        let words = query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let mut result = self
            .entries
            .iter()
            .filter(|e| {
                // Market capability data has not been admitted; do not manufacture coverage.
                if e.source == "derived" || e.requires_market() {
                    return false;
                }
                if !words.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        e.title, e.short_title, e.id, e.description, e.category
                    )
                    .to_lowercase();
                    words.iter().all(|w| hay.contains(w))
                } else {
                    match section {
                        "Favorites" => favorites.contains(&e.key()),
                        "My indicators" => e.source == "user",
                        "Built-in" => e.source == "builtin",
                        _ => e.source == "builtin" && e.category == section,
                    }
                }
            })
            .collect::<Vec<_>>();
        result.sort_by(|a, b| {
            a.title
                .to_lowercase()
                .cmp(&b.title.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        result
    }
}
impl Entry {
    pub fn key(&self) -> String {
        format!("{}:{}", self.source, self.id)
    }
    fn requires_market(&self) -> bool {
        self.source == "builtin"
            && matches!(
                self.id.as_str(),
                "footprint"
                    | "cumulative_volume_delta"
                    | "funding_rate"
                    | "open_interest"
                    | "liquidation_flow"
                    | "realized_liquidations"
                    | "liquidation_heatmap"
                    | "derivatives_basis"
                    | "long_short_account_ratio"
                    | "top_trader_ratio"
                    | "taker_buy_sell_ratio"
                    | "liquidity_heatmap"
                    | "book_imbalance"
            )
    }
    pub fn available(&self) -> bool {
        self.error.is_none()
            && !self.requires_market()
            && !self.reads_signals
            && self.code_signal_channels.is_empty()
            && self.inputs.iter().all(|i| i.kind != "signal_channel")
            && self.source == "builtin"
    }
    pub fn default_params(&self) -> Map<String, Value> {
        self.inputs
            .iter()
            .filter(|i| scalar(&i.default))
            .map(|i| (i.id.clone(), i.default.clone()))
            .collect()
    }
}
impl Input {
    pub fn valid(&self, value: &Value) -> bool {
        if !scalar(value) {
            return false;
        }
        if self.kind == "source" {
            return value.as_str().is_some_and(|s| SOURCES.contains(&s));
        }
        if let Some(options) = &self.options
            && !options.is_empty()
        {
            return options.iter().any(|v| v == value);
        }
        match self.kind.as_str() {
            "bool" => value.is_boolean(),
            "color" => value.as_str().is_some_and(|s| {
                s.len() == 9 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
            }),
            "int" | "float" | "time" => value.as_f64().is_some_and(|n| {
                n.is_finite()
                    && (self.kind == "float" || n.fract() == 0.0)
                    && self.min.is_none_or(|v| n >= v)
                    && self.max.is_none_or(|v| n <= v)
            }),
            "signal_channel" => false,
            "string" | "enum" | "timeframe" | "symbol" | "session" => value.as_str().is_some(),
            _ => false,
        }
    }
}
fn fresh(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{prefix}-{now:x}-{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
fn live(feed: &Feed) -> Result<(&Document, u64), &'static str> {
    if !feed.loaded
        || feed.partial
        || feed.replay
        || !feed.complete_window()
        || !feed.presentation_current()
    {
        return Err("Complete current live Chart required");
    }
    Ok((
        feed.document.as_ref().ok_or("Missing chart")?,
        feed.revision.ok_or("Missing revision")?,
    ))
}
fn match_row<'a>(records: &'a [Value], instance: &str) -> Option<&'a Value> {
    let mut rows = records
        .iter()
        .filter(|r| r["id"].as_str() == Some(instance));
    let first = rows.next()?;
    if rows.next().is_some() {
        None
    } else {
        Some(first)
    }
}
fn original_drawings(feed: &Feed, doc: &Document) -> Result<(String, Value), &'static str> {
    let group = feed
        .drawing_group
        .clone()
        .ok_or("Missing original drawing group")?;
    let mut expected = doc
        .drawings
        .as_object()
        .ok_or("Invalid original drawings")?
        .clone();
    // Original commands._apply briefly creates the active drawing group,
    // then deletes every empty group before model validation. The actual
    // original receipt retains no invented empty group even on indicator.add.
    if expected.values().any(|items| !items.is_array()) {
        return Err("Invalid original drawing group");
    }
    expected.retain(|_, items| items.as_array().is_some_and(|rows| !rows.is_empty()));
    Ok((group, Value::Object(expected)))
}
fn panes_coherent(doc: &Document) -> bool {
    // Original indicator.update prunes unoccupied panes and their drawings.
    // Never dispatch reviewed settings that could implicitly remove unrelated data.
    doc.panes
        .iter()
        .all(|p| p["id"] == PRICE || doc.indicators.iter().any(|r| r["paneId"] == p["id"]))
}
fn same_document_scope(doc: &Document, before: &Document) -> bool {
    doc.id == before.id
        && doc.same_series(before)
        && doc.instrument == before.instrument
        && doc.series == before.series
        && doc.drawings == before.drawings
        && doc.display == before.display
        && doc.comparisons == before.comparisons
        && doc.layers == before.layers
}
fn normalize_style(v: &Value) -> Option<Value> {
    let o = v.as_object()?;
    if o.keys()
        .any(|k| !matches!(k.as_str(), "visible" | "color" | "lineWidth" | "lineStyle"))
    {
        return None;
    }
    let visible = o.get("visible").unwrap_or(&Value::Null);
    let color = o.get("color").unwrap_or(&Value::Null);
    let width = o.get("lineWidth").unwrap_or(&Value::Null);
    let line = o.get("lineStyle").unwrap_or(&Value::Null);
    if !visible.is_null() && !visible.is_boolean()
        || !color.is_null()
            && !color
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 64)
        || !width.is_null() && !width.as_u64().is_some_and(|v| (1..=10).contains(&v))
        || !line.is_null()
            && !line
                .as_str()
                .is_some_and(|s| matches!(s, "solid" | "dashed" | "dotted"))
    {
        return None;
    }
    Some(json!({"visible":visible,"color":color,"lineWidth":width,"lineStyle":line}))
}
fn normalized_styles(v: &Value) -> Option<Value> {
    let mut m = Map::new();
    for (key, value) in v.as_object()? {
        m.insert(key.clone(), normalize_style(value)?);
    }
    Some(Value::Object(m))
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsDraft {
    pub before: Value,
    pub params: Map<String, Value>,
    pub styles: Map<String, Value>,
    pub visible: bool,
    pub reset: bool,
}
impl SettingsDraft {
    pub fn from_record(record: &Value) -> Option<Self> {
        Some(Self {
            before: record.clone(),
            params: record["params"].as_object()?.clone(),
            styles: record["styles"].as_object()?.clone(),
            visible: record["visible"].as_bool()?,
            reset: false,
        })
    }
    pub fn defaults(&mut self, entry: &Entry) {
        self.params = entry.default_params();
        self.styles.clear();
        self.reset = true;
    }
}

#[derive(Clone, Debug)]
pub struct Review {
    chart_id: String,
    revision: u64,
    document: Document,
    expected_indicators: Vec<Value>,
    expected_panes: Vec<Value>,
    expected_drawings: Value,
    group: String,
    command: Value,
    description: String,
}
impl PartialEq for Review {
    fn eq(&self, other: &Self) -> bool {
        self.chart_id == other.chart_id
            && self.revision == other.revision
            && self.command == other.command
            && self.expected_indicators == other.expected_indicators
            && self.expected_panes == other.expected_panes
            && self.expected_drawings == other.expected_drawings
            && self.group == other.group
            && same_document_scope(&self.document, &other.document)
            && self.document.indicators == other.document.indicators
            && self.document.panes == other.document.panes
    }
}
impl Review {
    pub fn add(feed: &Feed, entry: &Entry) -> Result<Self, &'static str> {
        if !entry.available() {
            return Err("Indicator unavailable in this scope");
        }
        let (doc, rev) = live(feed)?;
        if doc.indicators.len() >= 64 {
            return Err("Chart already has 64 indicators");
        }
        let (group, expected_drawings) = original_drawings(feed, doc)?;
        let instance = fresh("ind");
        let pane = if entry.overlay {
            PRICE.to_owned()
        } else {
            fresh("pane")
        };
        let mut expected_panes = doc.panes.clone();
        if !entry.overlay {
            expected_panes.push(json!({"id":pane,"height":1.0,"collapsed":false}));
        }
        let record = json!({"id":instance,"definition":{"source":entry.source,"id":entry.id},"params":entry.default_params(),
            "paneId":pane,"visible":true,"name":null,"styles":{}});
        let mut expected_indicators = doc.indicators.clone();
        expected_indicators.push(record.clone());
        Ok(Self {
            chart_id: doc.id.clone(),
            revision: rev,
            document: doc.clone(),
            expected_indicators,
            expected_panes,
            expected_drawings,
            group,
            command: json!({"type":"indicator.add","value":record}),
            description: format!("Add {} to {}", entry.title, doc.symbol()),
        })
    }
    pub fn settings(
        feed: &Feed,
        entry: &Entry,
        draft: &SettingsDraft,
    ) -> Result<Self, &'static str> {
        if !entry.available() {
            return Err("Indicator definition unavailable for edits");
        }
        let (doc, rev) = live(feed)?;
        let (group, expected_drawings) = original_drawings(feed, doc)?;
        if !panes_coherent(doc) {
            return Err("Unoccupied original panes; update could prune unrelated drawings");
        }
        let instance = draft.before["id"]
            .as_str()
            .filter(|s| id(s))
            .ok_or("Invalid indicator ID")?;
        let record =
            match_row(&doc.indicators, instance).ok_or("Indicator is missing or ambiguous")?;
        if record != &draft.before
            || record["definition"] != json!({"source":entry.source,"id":entry.id})
        {
            return Err("Indicator changed, refresh settings");
        }
        let old_params = record["params"].as_object().ok_or("Invalid params")?;
        let old_styles = record["styles"].as_object().ok_or("Invalid styles")?;
        let mut patch = Map::new();
        if &draft.params != old_params {
            if draft.params.len() > 512 {
                return Err("Too many inputs");
            }
            if draft.reset {
                if draft.params != entry.default_params() {
                    return Err("Default reset is a separate review");
                }
            } else if old_params.keys().any(|k| !draft.params.contains_key(k)) {
                return Err("Unreviewed input removal");
            }
            for (k, v) in &draft.params {
                if old_params.get(k) == Some(v) {
                    continue;
                }
                let i = entry
                    .inputs
                    .iter()
                    .find(|i| &i.id == k)
                    .ok_or("Unknown input")?;
                if !(draft.reset && v == &i.default) && !i.valid(v) {
                    return Err("Invalid or unsupported input");
                }
            }
            patch.insert("params".into(), Value::Object(draft.params.clone()));
        }
        if &draft.styles != old_styles {
            if draft.reset {
                if !draft.styles.is_empty() {
                    return Err("Invalid reset styles");
                }
            } else {
                if old_styles.keys().any(|k| !draft.styles.contains_key(k)) {
                    return Err("Unreviewed style removal");
                }
                let meta = feed
                    .indicators
                    .get(instance)
                    .ok_or("No authoritative output metadata")?;
                for (key, value) in &draft.styles {
                    if normalized_styles(&Value::Object(Map::from_iter([(
                        key.clone(),
                        value.clone(),
                    )])))
                    .is_none()
                    {
                        return Err("Invalid output style");
                    }
                    if old_styles.get(key) == Some(value) {
                        continue;
                    }
                    if !meta
                        .meta
                        .iter()
                        .any(|m| m["id"].as_str() == Some(key) && style_meta(m))
                    {
                        return Err("Unknown or unavailable output");
                    }
                }
            }
            patch.insert("styles".into(), Value::Object(draft.styles.clone()));
        }
        if record["visible"] != draft.visible {
            patch.insert("visible".into(), json!(draft.visible));
        }
        if patch.is_empty() {
            return Err("No indicator change");
        }
        let mut expected_indicators = doc.indicators.clone();
        let expected = expected_indicators
            .iter_mut()
            .find(|r| r["id"] == instance)
            .ok_or("Missing indicator record")?;
        for (k, v) in &patch {
            expected[k] = if k == "styles" {
                normalized_styles(v).ok_or("Invalid plot style")?
            } else {
                v.clone()
            };
        }
        Ok(Self {
            chart_id: doc.id.clone(),
            revision: rev,
            document: doc.clone(),
            expected_indicators,
            expected_panes: doc.panes.clone(),
            expected_drawings,
            group,
            command: json!({"type":"indicator.update","id":instance,"patch":patch}),
            description: format!("Update {} on {}", entry.title, doc.symbol()),
        })
    }
    pub fn chart_id(&self) -> &str {
        &self.chart_id
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn request(&self) -> Value {
        json!({"chartId":self.chart_id,"baseRevision":self.revision,"commands":[self.command.clone()],"syncChartIds":[]})
    }
    pub fn current(&self, feed: &Feed) -> bool {
        live(feed).is_ok_and(|(doc, rev)| {
            rev == self.revision
                && same_document_scope(doc, &self.document)
                && doc.indicators == self.document.indicators
                && doc.panes == self.document.panes
                && feed.drawing_group.as_ref() == Some(&self.group)
        })
    }
    fn result_matches(&self, doc: &Document) -> bool {
        {
            let mut before = self.document.clone();
            before.drawings = self.expected_drawings.clone();
            same_document_scope(doc, &before)
                && doc.indicators == self.expected_indicators
                && doc.panes == self.expected_panes
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    Confirmed,
    Rejected,
    Unknown,
}
impl Outcome {
    fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Awaiting exact Host receipt and document",
            Self::Confirmed => "Indicator edit confirmed on original Host",
            Self::Rejected => "Host rejected edit; review again",
            Self::Unknown => {
                "Indicator outcome unknown; no retry. Reopen and verify original chart."
            }
        }
    }
}
#[derive(Debug)]
pub struct Sent {
    review: Review,
    receipt: bool,
    terminal: Option<Outcome>,
    since: Instant,
}
impl Sent {
    pub fn new(review: Review) -> Self {
        Self {
            review,
            receipt: false,
            terminal: None,
            since: Instant::now(),
        }
    }
    pub fn interrupt(&mut self) {
        if self.terminal.is_none() {
            self.terminal = Some(Outcome::Unknown);
        }
    }
    pub fn acknowledge(&mut self, response: &Response) {
        if self.terminal.is_some() {
            return;
        }
        if !matches!(&response.action,Action::CommitIndicator(r) if r==&self.review) {
            return;
        }
        if response
            .http_status
            .is_some_and(|s| (400..500).contains(&s))
        {
            self.terminal = Some(Outcome::Rejected);
            return;
        }
        let valid = response.http_status == Some(200)
            && response.result.as_ref().is_ok_and(|v| {
                v["chartId"] == self.review.chart_id
                    && v["drawingGroup"] == self.review.group
                    && v["revision"].as_u64() == self.review.revision.checked_add(1)
                    && v["syncedCharts"].as_array().is_some_and(Vec::is_empty)
                    && serde_json::from_value::<Document>(v["document"].clone())
                        .is_ok_and(|doc| self.review.result_matches(&doc))
            });
        if valid {
            self.receipt = true;
        } else {
            self.terminal = Some(Outcome::Unknown);
        }
    }
    pub fn observe(&mut self, feed: &Feed) -> Outcome {
        if let Some(x) = self.terminal {
            return x;
        }
        let target = self.review.revision.checked_add(1);
        if feed.revision > target
            || (feed.revision == target
                && feed
                    .document
                    .as_ref()
                    .is_some_and(|d| !self.review.result_matches(d)))
        {
            self.terminal = Some(Outcome::Unknown);
        } else if self.receipt
            && live(feed).is_ok_and(|(d, r)| {
                Some(r) == target
                    && self.review.result_matches(d)
                    && feed.drawing_group.as_ref() == Some(&self.review.group)
            })
        {
            self.terminal = Some(Outcome::Confirmed);
        } else if self.since.elapsed() > Duration::from_secs(90) {
            self.interrupt();
        }
        self.terminal.unwrap_or(Outcome::Waiting)
    }
}
fn style_meta(v: &Value) -> bool {
    v["display"] != "none"
        && v["kind"]
            .as_str()
            .is_some_and(|x| matches!(x, "plot" | "hline" | "fill" | "bgcolor" | "candle" | "bar"))
}

/// Coarse Chart-owned capture admission; never exposes drafts, params, or
/// private response data to the workspace coordinator. Re-evaluate from the
/// same mounted owner on prepare AND capture, not only at button press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureState {
    Ready,
    LocalDraft,
    Reviewed,
    AwaitingReceipt,
    OutcomeUnknown,
}

/// Retiring an owner is not permission to discard a selected/reviewed draft.
/// The original workspace coordinator must already have explicitly admitted
/// discard/closure or observed revocation. A dispatched uncertain operation
/// is sticky across replacement of the Editor instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerRetirement {
    Clean,
    DiscardedLocalDraft,
    DiscardedReview,
    DispatchedUnknown,
}

// Shared editor presenter/state. Embeddings must supply their actual authenticated
// owner readiness and use returned typed actions on their existing transport only.
#[derive(Default)]
pub struct Editor {
    pub open: bool,
    pub allow_edits: bool,
    catalog: Option<Catalog>,
    request: Option<u64>,
    serial: u64,
    query: String,
    section: String,
    local_favorites: BTreeSet<String>,
    selected: Option<SettingsDraft>,
    review: Option<Review>,
    sent: Option<Sent>,
    inherited_unknown: bool,
    message: Option<String>,
    style_tab: bool,
    numeric_text: BTreeMap<String, String>,
}
impl Editor {
    pub fn interrupt(&mut self) {
        self.catalog = None;
        self.request = None;
        self.selected = None;
        self.review = None;
        self.allow_edits = false;
        self.numeric_text.clear();
        if let Some(sent) = &mut self.sent {
            sent.interrupt();
        }
    }
    /// Exact local participant state. Merely browsing the catalog (including a
    /// pending read) is Ready, but selecting an instance is conservatively
    /// LocalDraft until the user closes or finishes it. An undispatched review
    /// and an unacknowledged dispatched request are independent blockers.
    pub fn capture_state(&self) -> CaptureState {
        if self.inherited_unknown {
            return CaptureState::OutcomeUnknown;
        }
        if let Some(sent) = &self.sent {
            return if sent.terminal == Some(Outcome::Unknown) {
                CaptureState::OutcomeUnknown
            } else {
                // observe() must drain even a terminal result before capture.
                CaptureState::AwaitingReceipt
            };
        }
        if self.review.is_some() {
            CaptureState::Reviewed
        } else if self.selected.is_some() {
            CaptureState::LocalDraft
        } else {
            CaptureState::Ready
        }
    }
    pub fn capture_blocked(&self) -> bool {
        self.capture_state() != CaptureState::Ready
    }
    /// Existing in-editor dispatch guard; does not substitute for capture.
    pub fn blocked(&self) -> bool {
        matches!(
            self.capture_state(),
            CaptureState::AwaitingReceipt | CaptureState::OutcomeUnknown
        )
    }
    /// Retire a mounted scope only after the embedding's own authorization
    /// and lifecycle checks. Return the coarse state for the owner ledger.
    pub fn retire_owner(&mut self) -> OwnerRetirement {
        let prior = self.capture_state();
        self.interrupt();
        match prior {
            CaptureState::Ready => OwnerRetirement::Clean,
            CaptureState::LocalDraft => OwnerRetirement::DiscardedLocalDraft,
            CaptureState::Reviewed => OwnerRetirement::DiscardedReview,
            CaptureState::AwaitingReceipt | CaptureState::OutcomeUnknown => {
                OwnerRetirement::DispatchedUnknown
            }
        }
    }
    /// Carry a retired uncertain dispatch into the next mounted Editor;
    /// neither a new generation, late receipt, nor catalog refresh clears it.
    /// A verified external recovery must choose an explicitly fresh owner.
    pub fn inherit_retirement(&mut self, retirement: OwnerRetirement) {
        if retirement == OwnerRetirement::DispatchedUnknown {
            self.inherited_unknown = true;
            self.allow_edits = false;
            self.message = Some(Outcome::Unknown.label().into());
        }
    }
    pub fn receive(&mut self, r: &Response) {
        match &r.action {
            Action::ReadIndicatorCatalog(serial) if self.request == Some(*serial) => {
                self.request = None;
                match r
                    .result
                    .as_ref()
                    .map_err(|_| "Catalog request failed")
                    .and_then(Catalog::parse)
                {
                    Ok(cat) => {
                        self.catalog = Some(cat);
                        self.message = None;
                    }
                    Err(e) => {
                        self.catalog = None;
                        self.message = Some(e.into());
                    }
                }
            }
            Action::CommitIndicator(_) => {
                if let Some(sent) = &mut self.sent {
                    sent.acknowledge(r);
                }
            }
            _ => {}
        }
    }
    pub fn observe(&mut self, feed: &Feed) {
        if let Some(sent) = &mut self.sent {
            let state = sent.observe(feed);
            self.message = Some(state.label().into());
            if matches!(state, Outcome::Confirmed | Outcome::Rejected) {
                self.sent = None;
                self.selected = None;
                self.numeric_text.clear();
            }
        }
    }
    pub fn sent(&mut self, action: &Action) {
        match action {
            Action::ReadIndicatorCatalog(serial) => {
                self.request = Some(*serial);
                self.catalog = None;
                self.review = None;
                self.selected = None;
            }
            Action::CommitIndicator(review) => {
                // The embedding must check blocked before dispatch. If it
                // violates that contract, never overwrite the earlier outcome.
                if self.blocked() {
                    self.inherited_unknown = true;
                    return;
                }
                self.sent = Some(Sent::new(review.clone()));
                self.review = None;
                self.allow_edits = false;
            }
            _ => {}
        }
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        feed: &Feed,
        available: bool,
        busy: bool,
    ) -> Option<Action> {
        self.observe(feed);
        if !self.open {
            return None;
        }
        let mut open = self.open;
        let mut action = None;
        if self.section.is_empty() {
            self.section = "Built-in".into();
        }
        let edit_ready = available && !busy && !self.blocked() && live(feed).is_ok();
        egui::Window::new("Indicators / Original Host").open(&mut open).default_width(640.0).default_height(500.0).show(ctx,|ui|{
            ui.horizontal(|ui|{
                if ui.add_enabled(available&&!busy&&self.request.is_none()&&!self.blocked(),egui::Button::new("Refresh catalog")).clicked(){
                    self.serial=self.serial.wrapping_add(1);action=Some(Action::ReadIndicatorCatalog(self.serial));
                }
                ui.add_enabled(edit_ready,egui::Checkbox::new(&mut self.allow_edits,"Review original Chart edits"));
            });
            if let Some(msg)=&self.message {ui.label(msg);}
            if self.request.is_some(){ui.label("Loading original catalog…");}
            let Some(catalog)=&self.catalog else{return;};
            if let Some(review)=self.review.clone(){
                ui.separator();ui.label(review.description());
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    ui.monospace(review.request()["commands"].to_string());
                });
                ui.horizontal(|ui|{
                    if ui.add_enabled(edit_ready&&self.allow_edits&&review.current(feed),egui::Button::new("Confirm indicator edit")).clicked(){
                        action=Some(Action::CommitIndicator(review.clone()));
                    }
                    if ui.button("Cancel review").clicked(){self.review=None;}
                });
                return;
            }
            if let Some(draft)=&mut self.selected{
                let Some(entry)=catalog.entry(&draft.before["definition"]) else {ui.label("Missing original indicator definition");if ui.button("Back").clicked(){self.selected=None;}return;};
                ui.heading(&entry.title);
                let unchanged=feed.document.as_ref().and_then(|d|draft.before["id"].as_str().and_then(|id|match_row(&d.indicators,id)))==Some(&draft.before);
                if !unchanged{ui.colored_label(egui::Color32::LIGHT_RED,"Indicator changed; close and reload settings.");}
                ui.horizontal(|ui|{
                    ui.selectable_value(&mut self.style_tab,false,"Inputs");
                    ui.selectable_value(&mut self.style_tab,true,"Style");
                    ui.checkbox(&mut draft.visible,"Visible");
                    if ui.button("Defaults").clicked(){draft.defaults(entry);self.numeric_text.clear();}
                });
                let mut draft_valid=self.numeric_text.iter().all(|(key,text)|{
                    let Some(input)=entry.inputs.iter().find(|i|&i.id==key) else{return false;};
                    let value=draft.params.get(key).unwrap_or(&input.default);
                    if matches!(input.kind.as_str(),"int"|"float"|"time"){
                        (text.is_empty()&&value.is_null())||text.parse::<f64>().ok().is_some_and(|n|value.as_f64()==Some(n))
                    } else {text==value.as_str().unwrap_or("")}
                });
                egui::ScrollArea::vertical().max_height(320.0).show(ui,|ui|{
                    if draft.reset {ui.label("Default reset staged; review or discard.");}
                    else if self.style_tab{
                        let meta=feed.indicators.get(draft.before["id"].as_str().unwrap_or("")).map(|d|d.meta.as_slice()).unwrap_or(&[]);
                        for output in meta.iter().filter(|v|style_meta(v)){
                            let Some(key)=output["id"].as_str() else {continue;};
                            let mut style=draft.styles.get(key).cloned().unwrap_or(json!({}));
                            let old=style.clone();
                            ui.horizontal(|ui|{
                                ui.label(output["title"].as_str().unwrap_or(key));
                                let mut visible=style["visible"].as_bool().unwrap_or(true);
                                if ui.checkbox(&mut visible,"Show").changed(){style["visible"]=json!(visible);}
                                let mut color=style["color"].as_str().or(output["color"].as_str()).unwrap_or("").to_owned();
                                if ui.text_edit_singleline(&mut color).changed(){style["color"]=if color.is_empty(){Value::Null}else{json!(color)};}
                                if matches!(output["kind"].as_str(),Some("plot"|"hline")){
                                    let mut width=style["lineWidth"].as_u64().or(output["linewidth"].as_u64()).unwrap_or(1).clamp(1,10);
                                    if ui.add(egui::DragValue::new(&mut width).range(1..=10)).changed(){style["lineWidth"]=json!(width);}
                                    let mut line=style["lineStyle"].as_str().or(output["linestyle"].as_str()).unwrap_or("solid").to_owned();
                                    egui::ComboBox::from_id_salt(("plot-style",key)).selected_text(&line).show_ui(ui,|ui|{
                                        for l in ["solid","dashed","dotted"]{ui.selectable_value(&mut line,l.into(),l);}
                                    });
                                    if line!=style["lineStyle"].as_str().or(output["linestyle"].as_str()).unwrap_or("solid"){style["lineStyle"]=json!(line);}
                                }
                            });
                            if style!=old{draft.styles.insert(key.into(),style);}
                        }
                        if meta.is_empty(){ui.label("No authoritative plot metadata yet.");}
                    } else {
                        for i in &entry.inputs{
                            let mut value=draft.params.get(&i.id).unwrap_or(&i.default).clone();
                            let before=value.clone();
                            ui.horizontal(|ui|{
                                let label=ui.label(&i.title); if let Some(tip)=&i.tooltip{label.on_hover_text(tip);}
                                draft_valid &= input_ui(ui,i,&mut value,&mut self.numeric_text);
                            });
                            if i.valid(&value)&&value!=before{draft.params.insert(i.id.clone(),value);}
                        }
                    }
                });
                let mut discard=false;
                ui.horizontal(|ui|{
                    if ui.add_enabled(unchanged&&draft_valid&&edit_ready&&self.allow_edits,egui::Button::new("Review settings")).clicked(){
                        match Review::settings(feed,entry,draft){Ok(r)=>{self.review=Some(r);self.message=None;},Err(e)=>self.message=Some(e.into())}
                    }
                    if ui.button("Back / discard draft").clicked(){discard=true;}
                });
                if discard{self.selected=None;self.numeric_text.clear();}
                return;
            }
            ui.label("Current original Chart instances");
            if let Some(doc)=&feed.document {
                for record in &doc.indicators {
                    let entry=catalog.entry(&record["definition"]);
                    let title=entry.map(|e|e.title.as_str()).or(record["definition"]["id"].as_str()).unwrap_or("Unknown");
                    if ui.add_enabled(entry.is_some_and(Entry::available),egui::Button::new(format!("Settings: {title}"))).clicked(){
                        self.selected=SettingsDraft::from_record(record);self.numeric_text.clear();self.style_tab=false;
                    }
                }
            }
            ui.separator();
            ui.text_edit_singleline(&mut self.query).on_hover_text("Search title, abbreviation, description and ID");
            ui.horizontal_wrapped(|ui|{
                for section in ["Built-in".to_owned(),"My indicators".to_owned(),"Favorites".to_owned()].into_iter().chain(catalog.categories()){
                    if ui.selectable_label(self.section==section,&section).clicked(){self.section=section;self.query.clear();}
                }
            });
            ui.label("Favorites are local to this preview. User scripts are catalog-only; external data and signal-channel definitions are unavailable here.");
            egui::ScrollArea::vertical().max_height(250.0).show(ui,|ui|{
                for e in catalog.search(&self.query,&self.section,&self.local_favorites){
                    ui.horizontal(|ui|{
                        let key=e.key();
                        if ui.button(if self.local_favorites.contains(&key){"★"}else{"☆"}).clicked(){
                            if !self.local_favorites.remove(&key){self.local_favorites.insert(key);}
                        }
                        if ui.add_enabled(edit_ready&&self.allow_edits&&e.available(),egui::Button::new(format!("Add {}",e.title))).on_hover_text(&e.description).clicked(){
                            match Review::add(feed,e){Ok(r)=>{self.review=Some(r);self.message=None;},Err(err)=>self.message=Some(err.into())}
                        }
                        if let Some(err)=&e.error{ui.label(err);}
                    });
                }
            });
        });
        self.open = open;
        action
    }
}
fn input_ui(
    ui: &mut egui::Ui,
    i: &Input,
    v: &mut Value,
    texts: &mut BTreeMap<String, String>,
) -> bool {
    if i.kind == "bool" {
        let mut b = v.as_bool().unwrap_or(false);
        if ui.checkbox(&mut b, "").changed() {
            *v = json!(b);
        }
        return true;
    }
    let options = if i.kind == "source" {
        SOURCES.iter().map(|s| json!(s)).collect()
    } else {
        i.options.clone().unwrap_or_default()
    };
    if !options.is_empty() {
        egui::ComboBox::from_id_salt(("indicator-input", &i.id))
            .selected_text(
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string()),
            )
            .show_ui(ui, |ui| {
                for o in options.iter().filter(|x| scalar(x)) {
                    ui.selectable_value(
                        v,
                        o.clone(),
                        o.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| o.to_string()),
                    );
                }
            });
        return true;
    }
    if matches!(i.kind.as_str(), "int" | "float" | "time") {
        let t = texts.entry(i.id.clone()).or_insert_with(|| {
            if v.is_null() {
                String::new()
            } else {
                v.to_string()
            }
        });
        if ui.text_edit_singleline(t).changed() {
            let next = if i.kind == "float" {
                t.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|x| json!(x))
            } else {
                t.parse::<i64>().ok().map(|x| json!(x))
            };
            if let Some(x) = next
                && i.valid(&x)
            {
                *v = x;
            }
        }
        if !t.is_empty() && t != &v.to_string() {
            ui.label("Check value / bounds");
        }
        if i.kind == "time" {
            ui.label("UTC milliseconds (0 = none)");
        }
        return t.is_empty() && v.is_null()
            || t == &v.to_string()
            || t.parse::<f64>().ok().is_some_and(|n| v.as_f64() == Some(n));
    }
    if matches!(
        i.kind.as_str(),
        "color" | "string" | "enum" | "timeframe" | "symbol" | "session"
    ) {
        let t = texts
            .entry(i.id.clone())
            .or_insert_with(|| v.as_str().unwrap_or("").to_owned());
        if ui.text_edit_singleline(t).changed() {
            let x = json!(t.clone());
            if i.valid(&x) {
                *v = x;
            }
        }
        if i.kind == "color" {
            ui.label("#RRGGBBAA");
        }
        return t == v.as_str().unwrap_or("");
    } else {
        ui.label("Unsupported input");
    }
    true
}

#[cfg(test)]
mod mounted_capture_tests {
    use super::*;
    use crate::wire::{Message, parse};
    fn fixture() -> (Feed, Entry) {
        let mut f = Feed::default();
        for line in include_str!("../tests/fixtures/demo.ndjson").lines() {
            if let Message::Frame(frame) = parse(line.as_bytes()).unwrap() {
                f.apply(frame).unwrap();
            }
        }
        let catalog=Catalog::parse(&json!({"entries":[{"source":"builtin","id":"sma","title":"SMA","shortTitle":"SMA","description":"","category":"Moving Averages","overlay":true,"digest":"fixture","inputs":[{"id":"length","title":"Length","type":"int","default":20}]}]})).unwrap();
        (f, catalog.entries.into_iter().next().unwrap())
    }
    #[test]
    fn mounted_capture_blocks_selected_review_and_pending_exactly() {
        let (f, entry) = fixture();
        let mut e = Editor::default();
        e.open = true;
        assert_eq!(e.capture_state(), CaptureState::Ready);
        // A read-only catalog request has no uncommitted mutation.
        e.sent(&Action::ReadIndicatorCatalog(1));
        assert!(!e.capture_blocked());
        e.selected = SettingsDraft::from_record(&f.document.as_ref().unwrap().indicators[0]);
        assert_eq!(e.capture_state(), CaptureState::LocalDraft);
        assert!(e.capture_blocked());
        e.review = Some(Review::add(&f, &entry).unwrap());
        assert_eq!(e.capture_state(), CaptureState::Reviewed);
        assert!(e.capture_blocked());
        let action = Action::CommitIndicator(e.review.as_ref().unwrap().clone());
        e.sent(&action);
        assert_eq!(e.capture_state(), CaptureState::AwaitingReceipt);
        assert!(e.capture_blocked());
        assert_eq!(e.retire_owner(), OwnerRetirement::DispatchedUnknown);
        assert_eq!(e.capture_state(), CaptureState::OutcomeUnknown);
        assert!(e.capture_blocked());
        let mut next = Editor::default();
        next.inherit_retirement(OwnerRetirement::DispatchedUnknown);
        assert_eq!(next.capture_state(), CaptureState::OutcomeUnknown);
        next.interrupt();
        next.receive(&Response {
            action,
            http_status: Some(409),
            result: Err("late original rejection".into()),
        });
        assert!(next.blocked());
        assert!(next.capture_blocked());
        assert_eq!(next.retire_owner(), OwnerRetirement::DispatchedUnknown);
        next.inherit_retirement(OwnerRetirement::Clean);
        assert!(next.capture_blocked());
    }
    #[test]
    fn mounted_retirement_reports_local_discard_and_never_autoadmits_capture() {
        let (f, entry) = fixture();
        let mut e = Editor::default();
        e.selected = SettingsDraft::from_record(&f.document.as_ref().unwrap().indicators[0]);
        assert!(e.capture_blocked());
        assert_eq!(e.retire_owner(), OwnerRetirement::DiscardedLocalDraft);
        // Only the original owner which explicitly admitted discard receives
        // this receipt; the new owner has no stale draft or mutation.
        assert_eq!(e.capture_state(), CaptureState::Ready);
        e.review = Some(Review::add(&f, &entry).unwrap());
        assert!(e.capture_blocked());
        assert_eq!(e.retire_owner(), OwnerRetirement::DiscardedReview);
        assert_eq!(e.capture_state(), CaptureState::Ready);
    }
}
