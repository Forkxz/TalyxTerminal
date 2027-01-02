//! Persisted original Chart toolbar configuration. This is not a local visual
//! override, provider selection, history fetch, or workspace writer. The exact
//! original chart commit and canonical document/series stream are authoritative.
use crate::{
    controls::{Action, Response},
    feed::Feed,
    indicator_editor::{CaptureState, OwnerRetirement},
    wire::Document,
};
use eframe::egui;
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

pub const TYPES: &[(&str, &str)] = &[
    ("candles", "Candles"),
    ("bars", "Bars"),
    ("hollow_candles", "Hollow candles"),
    ("columns", "Columns"),
    ("line", "Line"),
    ("line_markers", "Line with markers"),
    ("step_line", "Step line"),
    ("area", "Area"),
    ("hlc_area", "HLC area"),
    ("baseline", "Baseline"),
    ("high_low", "High-low"),
];
// Only original canonical ordinary intervals the shared native time axis can
// represent; no sub-minute coverage guessing, custom calendar months, or
// multi-chart interval propagation.
pub const INTERVALS: &[&str] = &[
    "1m", "2m", "3m", "5m", "10m", "15m", "20m", "30m", "45m", "1h", "2h", "3h", "4h", "6h", "8h",
    "12h", "1d", "2d", "3d", "1w",
];
pub const SCALE_MODES: &[&str] = &["regular", "log", "percent", "indexed"];
pub const SCALE_SIDES: &[&str] = &["left", "right"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    ChartType(String),
    Timeframe(String),
    ScaleMode(String),
    Invert(bool),
    Side(String),
    Precision(Option<u8>),
}

fn live(f: &Feed) -> Option<(&Document, u64, &str)> {
    if !f.loaded || f.partial || !f.complete_window() || !f.presentation_current() || f.replay {
        return None;
    }
    Some((
        f.document.as_ref()?,
        f.revision?,
        f.drawing_group.as_deref()?,
    ))
}
fn ordinary(kind: &str) -> bool {
    TYPES.iter().any(|(name, _)| *name == kind)
}
fn normalized_drawings(value: &Value) -> Option<Value> {
    let mut groups = value.as_object()?.clone();
    if groups.values().any(|v| !v.is_array()) {
        return None;
    }
    groups.retain(|_, v| v.as_array().is_some_and(|rows| !rows.is_empty()));
    Some(Value::Object(groups))
}
fn valid_series_id(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
}
/// Original default-series selection preserves the underlying choice on the
/// same ordinary instrument. Only timeframe and the backend-generated
/// seriesId may differ. This is deliberately narrower than all frontend
/// selection.set fields: no provider changes, comparisons, imports or layers.
fn timeframe_eligible(doc: &Document) -> bool {
    ordinary(&doc.chart_type)
        && doc.comparisons.is_empty()
        && doc.layers.is_empty()
        && doc.series["capability"] == "ohlcv"
        && doc.series["priceBasis"] == "last"
        && doc.series["importId"].is_null()
        && doc.instrument["instrumentId"].is_string()
        && doc.series["instrumentId"] == doc.instrument["instrumentId"]
        && valid_series_id(&doc.series["seriesId"])
        && doc.series["sessionScope"]
            == if matches!(
                doc.instrument["calendarId"].as_str(),
                Some("24_7" | "FX_24_5")
            ) {
                "continuous"
            } else {
                "regular"
            }
}
fn equal_series_without_identity(a: &Value, b: &Value) -> bool {
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
        return false;
    };
    // All remaining opaque fields must stay exact. Do not recompute or
    // infer the changed series identity from the requested timeframe.
    let keep = |k: &str| !matches!(k, "timeframe" | "seriesId");
    a.iter().filter(|(k, _)| keep(k)).count() == b.iter().filter(|(k, _)| keep(k)).count()
        && a.iter()
            .filter(|(k, _)| keep(k))
            .all(|(k, v)| b.get(k) == Some(v))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    before: Document,
    revision: u64,
    group: String,
    expected: Document,
    change: Change,
    command: Value,
}
impl Review {
    pub fn new(feed: &Feed, change: Change) -> Result<Self, &'static str> {
        let (doc, revision, group) =
            live(feed).ok_or("A complete live original Chart is required")?;
        if revision >= (1u64 << 53) - 1 {
            return Err("Chart revision exceeds exact JSON range");
        }
        let mut expected = doc.clone();
        expected.drawings =
            normalized_drawings(&doc.drawings).ok_or("Invalid original drawing groups")?;
        let command = match &change {
            Change::ChartType(kind) => {
                if !ordinary(&doc.chart_type) || !ordinary(kind) || doc.chart_type == *kind {
                    return Err("Only a different ordinary supported Chart type is available");
                }
                expected.chart_type = kind.clone();
                json!({"type":"chart_type.set","chartType":kind})
            }
            Change::Timeframe(tf) => {
                if !timeframe_eligible(doc)
                    || !INTERVALS.contains(&tf.as_str())
                    || doc.timeframe() == tf
                {
                    return Err("Same-instrument original timeframe unavailable for this chart");
                }
                // Leave the original identity in expected until ack validation;
                // only the exact original Host receipt may supply the new ID.
                expected.series["timeframe"] = json!(tf);
                json!({"type":"selection.set","timeframe":tf})
            }
            Change::ScaleMode(mode) => {
                if !SCALE_MODES.contains(&mode.as_str()) {
                    return Err("Unsupported scale mode");
                }
                scale_patch(doc, &mut expected, "mode", json!(mode), json!("regular"))?
            }
            Change::Invert(invert) => {
                scale_patch(doc, &mut expected, "invert", json!(invert), json!(false))?
            }
            Change::Side(side) => {
                if !SCALE_SIDES.contains(&side.as_str()) {
                    return Err("Unsupported scale side");
                }
                scale_patch(doc, &mut expected, "side", json!(side), json!("right"))?
            }
            Change::Precision(value) => {
                if value.is_some_and(|x| x > 8) {
                    return Err("Precision must be default or 0 through 8");
                }
                let mut display = doc
                    .display
                    .as_object()
                    .ok_or("Invalid original display")?
                    .clone();
                match value {
                    Some(x) if display.get("precision") != Some(&json!(x)) => {
                        display.insert("precision".into(), json!(x));
                    }
                    None if display.contains_key("precision") => {
                        display.remove("precision");
                    }
                    _ => return Err("No precision change"),
                }
                expected.display = Value::Object(display);
                json!({"type":"display.update","patch":{"precision":value}})
            }
        };
        Ok(Self {
            before: doc.clone(),
            revision,
            group: group.into(),
            expected,
            change,
            command,
        })
    }
    pub fn chart_id(&self) -> &str {
        &self.before.id
    }
    pub fn request(&self) -> Value {
        json!({"chartId":self.before.id,"baseRevision":self.revision,
        "commands":[self.command.clone()],"syncChartIds":[]})
    }
    pub fn current(&self, feed: &Feed) -> bool {
        live(feed).is_some_and(|(doc, rev, group)| {
            doc == &self.before && rev == self.revision && group == self.group
        })
    }
    pub fn description(&self) -> String {
        match &self.change {
            Change::ChartType(s) => format!("Persist Chart type: {s}"),
            Change::Timeframe(s) => format!("Persist timeframe: {s}"),
            Change::ScaleMode(s) => format!("Persist scale mode: {s}"),
            Change::Invert(x) => format!("Persist invert scale: {x}"),
            Change::Side(s) => format!("Persist scale side: {s}"),
            Change::Precision(x) => format!(
                "Persist precision: {}",
                x.map_or("Market default".into(), |v| v.to_string())
            ),
        }
    }
    fn matches_expected(&self, doc: &Document) -> bool {
        if matches!(self.change, Change::Timeframe(_)) {
            let proposed = &doc.series;
            if proposed["timeframe"] != self.expected.series["timeframe"]
                || !valid_series_id(&proposed["seriesId"])
                || proposed["seriesId"] == self.before.series["seriesId"]
                || !equal_series_without_identity(proposed, &self.before.series)
            {
                return false;
            }
            let mut expected = self.expected.clone();
            expected.series = proposed.clone();
            doc == &expected
        } else {
            doc == &self.expected
        }
    }
}
fn scale_patch(
    before: &Document,
    expected: &mut Document,
    key: &str,
    value: Value,
    fallback: Value,
) -> Result<Value, &'static str> {
    let mut display = before
        .display
        .as_object()
        .ok_or("Invalid original display")?
        .clone();
    let mut scale = match display.get("scale") {
        Some(Value::Object(o)) => o.clone(),
        None | Some(Value::Null) => Map::new(),
        _ => return Err("Invalid original scale"),
    };
    if scale.get(key).unwrap_or(&fallback) == &value {
        return Err("No scale change");
    }
    scale.insert(key.into(), value);
    display.insert("scale".into(), Value::Object(scale.clone()));
    expected.display = Value::Object(display);
    Ok(json!({"type":"display.update","patch":{"scale":scale}}))
}

/// Original Chart confirmation is two independent conditions. A timeout,
/// owner change or ambiguous receipt is sticky and never auto-retried.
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
            Self::Waiting => {
                "Awaiting original configuration receipt and fresh canonical document/bars"
            }
            Self::Confirmed => "Original Chart configuration confirmed",
            Self::Rejected => "Original Host rejected configuration; review again",
            Self::Unknown => {
                "Configuration outcome unknown; no retry or capture until independently recovered"
            }
        }
    }
}
#[derive(Debug)]
pub struct Sent {
    review: Review,
    receipt: Option<Document>,
    terminal: Option<Outcome>,
    since: Instant,
}
impl Sent {
    pub fn new(review: Review) -> Self {
        Self {
            review,
            receipt: None,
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
        if self.terminal.is_some()
            || !matches!(&response.action,Action::CommitChartConfiguration(r) if r==&self.review)
        {
            return;
        }
        if response
            .http_status
            .is_some_and(|s| (400..500).contains(&s))
        {
            self.terminal = Some(Outcome::Rejected);
            return;
        }
        if response.http_status != Some(200) {
            self.interrupt();
            return;
        }
        let exact = response.result.as_ref().ok().and_then(|v| {
            if v["chartId"] != self.review.before.id
                || v["revision"].as_u64() != self.review.revision.checked_add(1)
                || v["drawingGroup"] != self.review.group
                || !v["syncedCharts"].as_array().is_some_and(Vec::is_empty)
            {
                return None;
            }
            serde_json::from_value::<Document>(v["document"].clone())
                .ok()
                .filter(|doc| self.review.matches_expected(doc))
        });
        match exact {
            Some(doc) => self.receipt = Some(doc),
            None => self.interrupt(),
        }
    }
    pub fn observe(&mut self, feed: &Feed) -> Outcome {
        if let Some(o) = self.terminal {
            return o;
        }
        let target = self.review.revision.checked_add(1);
        if feed.revision > target {
            self.interrupt();
        } else if feed.revision == target {
            if feed.drawing_group.as_deref() != Some(&self.review.group)
                || feed.document.as_ref().is_none_or(|d| {
                    !self.review.matches_expected(d)
                        || self.receipt.as_ref().is_some_and(|r| r != d)
                })
            {
                self.interrupt();
            } else if live(feed).is_some_and(|(doc, _, _)| self.receipt.as_ref() == Some(doc)) {
                self.terminal = Some(Outcome::Confirmed);
            }
        }
        if self.since.elapsed() > Duration::from_secs(90) && self.terminal.is_none() {
            self.interrupt();
        }
        self.terminal.unwrap_or(Outcome::Waiting)
    }
}

/// Chart-owned local presenter and capture guard; Shell retains authorized
/// transport, chart mount/owner and actual workspace admission. The embedding
/// uses the same coarse CaptureState and OwnerRetirement as Indicator Editor.
#[derive(Default)]
pub struct Editor {
    pub open: bool,
    pub allow_edits: bool,
    staged: Option<Review>,
    review: Option<Review>,
    sent: Option<Sent>,
    inherited_unknown: bool,
    message: Option<String>,
}
impl Editor {
    pub fn capture_state(&self) -> CaptureState {
        if self.inherited_unknown {
            return CaptureState::OutcomeUnknown;
        }
        if let Some(sent) = &self.sent {
            return if sent.terminal == Some(Outcome::Unknown) {
                CaptureState::OutcomeUnknown
            } else {
                CaptureState::AwaitingReceipt
            };
        }
        if self.review.is_some() {
            CaptureState::Reviewed
        } else if self.staged.is_some() {
            CaptureState::LocalDraft
        } else {
            CaptureState::Ready
        }
    }
    pub fn capture_blocked(&self) -> bool {
        self.capture_state() != CaptureState::Ready
    }
    pub fn blocked(&self) -> bool {
        matches!(
            self.capture_state(),
            CaptureState::AwaitingReceipt | CaptureState::OutcomeUnknown
        )
    }
    pub fn interrupt(&mut self) {
        self.staged = None;
        self.review = None;
        self.allow_edits = false;
        if let Some(sent) = &mut self.sent {
            sent.interrupt();
        }
    }
    pub fn retire_owner(&mut self) -> OwnerRetirement {
        let prior = self.capture_state();
        self.interrupt();
        match prior {
            CaptureState::Ready => OwnerRetirement::Clean,
            CaptureState::LocalDraft => OwnerRetirement::DiscardedLocalDraft,
            CaptureState::Reviewed => OwnerRetirement::DiscardedReview,
            _ => OwnerRetirement::DispatchedUnknown,
        }
    }
    pub fn inherit_retirement(&mut self, receipt: OwnerRetirement) {
        if receipt == OwnerRetirement::DispatchedUnknown {
            self.inherited_unknown = true;
            self.allow_edits = false;
            self.message = Some(Outcome::Unknown.label().into());
        }
    }
    pub fn sent(&mut self, action: &Action) {
        if let Action::CommitChartConfiguration(review) = action {
            if self.blocked() || self.review.as_ref() != Some(review) {
                self.inherit_retirement(OwnerRetirement::DispatchedUnknown);
                return;
            }
            self.sent = Some(Sent::new(review.clone()));
            self.review = None;
            self.staged = None;
            self.allow_edits = false;
        }
    }
    pub fn receive(&mut self, response: &Response) {
        if let Some(sent) = &mut self.sent {
            sent.acknowledge(response);
        }
    }
    pub fn observe(&mut self, feed: &Feed) {
        if let Some(sent) = &mut self.sent {
            let state = sent.observe(feed);
            self.message = Some(state.label().into());
            if matches!(state, Outcome::Confirmed | Outcome::Rejected) {
                self.sent = None;
            }
        }
    }
    fn stage(&mut self, feed: &Feed, change: Change) {
        match Review::new(feed, change) {
            Ok(review) => {
                self.staged = Some(review);
                self.message = None;
            }
            Err(e) => {
                self.message = Some(e.into());
            }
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
        let ready = available && !busy && !self.blocked() && live(feed).is_some();
        egui::Window::new("Chart configuration / Original Host").open(&mut open).default_width(480.0).show(ctx,|ui|{
            if let Some(message)=&self.message{ui.label(message);}
            ui.add_enabled(ready,egui::Checkbox::new(&mut self.allow_edits,"Review original Chart configuration edits"));
            if let Some(review)=self.review.clone(){
                ui.heading(review.description());ui.monospace(review.request()["commands"].to_string());
                ui.horizontal(|ui|{
                    if ui.add_enabled(ready&&self.allow_edits&&review.current(feed),egui::Button::new("Confirm configuration edit")).clicked(){
                        action=Some(Action::CommitChartConfiguration(review));
                    }
                    if ui.button("Cancel review").clicked(){self.review=None;}
                });
                return;
            }
            if let Some(staged)=self.staged.clone(){
                ui.label(staged.description());
                if !staged.current(feed){ui.colored_label(egui::Color32::LIGHT_RED,"Original Chart changed; discard stale draft.");}
                ui.horizontal(|ui|{
                    if ui.add_enabled(ready&&self.allow_edits&&staged.current(feed),egui::Button::new("Review configuration")).clicked(){
                        self.review=self.staged.take();
                    }
                    if ui.button("Discard draft").clicked(){self.staged=None;}
                });
                return;
            }
            let Some(doc)=&feed.document else{ui.label("Original Chart not mounted");return;};
            ui.label(format!("{} · {}",doc.symbol(),doc.timeframe()));
            let enabled=ready&&self.allow_edits;
            ui.add_enabled_ui(enabled,|ui|{
                let mut ty=doc.chart_type.clone();
                ui.horizontal(|ui|{
                    ui.label("Chart type");
                    ui.add_enabled_ui(ordinary(&doc.chart_type),|ui|{egui::ComboBox::from_id_salt("original_chart_type").selected_text(TYPES.iter().find(|(k,_)|*k==ty).map(|(_,label)|*label).unwrap_or(ty.as_str())).show_ui(ui,|ui|{
                        for (key,label) in TYPES{ui.selectable_value(&mut ty,(*key).into(),*label);}
                    });});
                });
                if ty!=doc.chart_type{self.stage(feed,Change::ChartType(ty));return;}
                let mut tf=doc.timeframe().to_owned();
                ui.horizontal(|ui|{
                    ui.label("Timeframe");
                    ui.add_enabled_ui(timeframe_eligible(doc),|ui|{egui::ComboBox::from_id_salt("original_timeframe").selected_text(&tf).show_ui(ui,|ui|{
                        for choice in INTERVALS{ui.selectable_value(&mut tf,(*choice).into(),*choice);}
                    });});
                });
                if tf!=doc.timeframe(){self.stage(feed,Change::Timeframe(tf));return;}
                let old_mode=doc.display.pointer("/scale/mode").and_then(Value::as_str).unwrap_or("regular");
                let mut mode=old_mode.to_owned();
                ui.horizontal(|ui|{ui.label("Scale mode");egui::ComboBox::from_id_salt("original_scale_mode").selected_text(&mode).show_ui(ui,|ui|{
                    for choice in SCALE_MODES{ui.selectable_value(&mut mode,(*choice).into(),*choice);}
                });});
                if mode!=old_mode{self.stage(feed,Change::ScaleMode(mode));return;}
                let mut invert=doc.display.pointer("/scale/invert").and_then(Value::as_bool).unwrap_or(false);
                if ui.checkbox(&mut invert,"Invert price scale").changed(){self.stage(feed,Change::Invert(invert));return;}
                let old_side=doc.display.pointer("/scale/side").and_then(Value::as_str).unwrap_or("right");
                let mut side=old_side.to_owned();
                ui.horizontal(|ui|{ui.label("Price scale side");egui::ComboBox::from_id_salt("original_scale_side").selected_text(&side).show_ui(ui,|ui|{
                    for choice in SCALE_SIDES{ui.selectable_value(&mut side,(*choice).into(),*choice);}
                });});
                if side!=old_side{self.stage(feed,Change::Side(side));return;}
                let old_precision=display_precision(doc);
                let mut precision=old_precision;
                ui.horizontal(|ui|{ui.label("Precision");egui::ComboBox::from_id_salt("original_precision").selected_text(precision.map_or("Market default".to_owned(),|v|v.to_string())).show_ui(ui,|ui|{
                    ui.selectable_value(&mut precision,None,"Market default");
                    for v in 0..=8{ui.selectable_value(&mut precision,Some(v),format!("{v}"));}
                });});
                if precision!=old_precision{self.stage(feed,Change::Precision(precision));}
            });
            if !timeframe_eligible(doc){ui.label("Timeframe changes limited to ordinary same-instrument original bars without imported, compared or research layers.");}
        });
        // Closing a window with a staged/reviewed edit does not silently
        // discard it. It remains a capture blocker; reopen to resolve.
        self.open = open;
        action
    }
}

/// Existing scene replaces local geometry when the authoritative type/series
/// changes. The embedding must refuse configuration admission if any local
/// editable drawing remains, or the original mounted drawing ledger is busy.
pub fn no_local_geometry(chart: &egui_charts::widget::Chart) -> bool {
    !chart
        .drawings()
        .drawings
        .iter()
        .any(|d| d.user_edit_enabled)
}

/// Original display override is a decimal precision, not a modified
/// canonical price. Unsupported/malformed display values use Market.
pub fn display_precision(doc: &Document) -> Option<u8> {
    doc.display
        .get("precision")
        .and_then(Value::as_u64)
        .filter(|x| *x <= 8)
        .map(|x| x as u8)
}

#[cfg(test)]
mod capture_guard {
    use super::*;
    use crate::wire::{Message, parse};
    #[test]
    fn staged_configuration_and_review_block_actual_owner_capture() {
        let mut feed = Feed::default();
        for line in include_str!("../tests/fixtures/alert_chart_fixture.ndjson").lines() {
            if let Message::Frame(frame) = parse(line.as_bytes()).unwrap() {
                feed.apply(frame).unwrap();
            }
        }
        let mut editor = Editor::default();
        assert!(!editor.capture_blocked());
        editor.stage(&feed, Change::ChartType("line".into()));
        assert_eq!(editor.capture_state(), CaptureState::LocalDraft);
        editor.review = editor.staged.take();
        assert_eq!(editor.capture_state(), CaptureState::Reviewed);
        let action = Action::CommitChartConfiguration(editor.review.clone().unwrap());
        editor.sent(&action);
        assert_eq!(editor.capture_state(), CaptureState::AwaitingReceipt);
        let receipt = editor.retire_owner();
        assert_eq!(receipt, OwnerRetirement::DispatchedUnknown);
        let mut next = Editor::default();
        next.inherit_retirement(receipt);
        next.receive(&Response {
            action,
            http_status: Some(409),
            result: Err("late rejection".into()),
        });
        assert!(next.capture_blocked());
        assert_eq!(next.capture_state(), CaptureState::OutcomeUnknown);
    }
}
