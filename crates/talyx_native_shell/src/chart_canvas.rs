//! Scoped read-only native Chart panel, reusing the pinned Chart branch reducer,
//! wire protocol and rendering adapters. Never creates/edits/deletes charts,
//! sends view/replay commands, registers a window, or persists a workspace.
use crate::{
    bridge::{Bridge, Endpoint, ModuleRead},
    model::SavedInfo,
};
use eframe::egui;
use egui_charts::{
    ChartType,
    model::{BarData, Timeframe},
    widget::{Chart, SeriesId},
};
use serde_json::json;
use std::{
    num::{NonZeroU64, NonZeroUsize},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    adapter::document_renderer,
    drawing_view::StoredDrawings,
    feed::{Feed, MAX_BARS},
    projection_view::{self, ProjectionMode, ProjectionView},
    series_view::ExternalView,
    transport::{self, Event, Source},
    wire::{Document, Frame, Message},
};

#[derive(Debug, Clone)]
pub struct CanvasRequest {
    pub scope: SavedInfo,
    pub chart_id: String,
    pub boot_id: String,
    pub pid: u32,
    pub digest: String,
}
impl CanvasRequest {
    fn verify(&self, bridge: &mut Bridge) -> Result<(), String> {
        if bridge.stamp().boot_id != self.boot_id || self.boot_id.is_empty() {
            return Err("Host restarted; refresh the catalog and inspect again".into());
        }
        let read = ModuleRead {
            scope: self.scope.clone(),
            module: "chart".into(),
            action: "read_chart".into(),
            body: json!({"view":"list"}),
        };
        let observation = bridge.read_module(&read)?;
        if observation.module.pid != Some(self.pid) || observation.module.digest != self.digest {
            return Err("Chart process changed; refresh the catalog and inspect again".into());
        }
        // Client preflight is defense-in-depth: Host atomically admits/revokes the
        // dedicated observer lease, and its backend flow cannot become an Electron target.
        if observation.other_window || observation.unsaved {
            return Err("Another window or unsaved workspace is active; native canvas refused. Close that preview/window yourself before opening this read-only canvas.".into());
        }
        if !observation.data["charts"].as_array().is_some_and(|rows| {
            rows.iter().any(|r| {
                r["chartId"].as_str() == Some(self.chart_id.as_str()) && r["saved"] == true
            })
        }) {
            return Err("Selected saved chart is no longer available in this workspace".into());
        }
        Ok(())
    }
}

pub enum CanvasEvent {
    Reset(&'static str),
    Verified,
    Data(Box<Message>),
    Failed(String),
}
pub struct CanvasWorker {
    pub rx: Receiver<CanvasEvent>,
    stop: Arc<AtomicBool>,
}
impl Drop for CanvasWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl CanvasWorker {
    pub fn start(endpoint: Endpoint, request: CanvasRequest) -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        thread::spawn(move || run(endpoint, request, &tx, &cancel));
        Self { rx, stop }
    }
}
fn transport_lost(err: &str) -> bool {
    err.starts_with("Bridge read failed")
        || err.starts_with("Bridge send failed")
        || err == "Host closed the bridge"
}
fn run(
    endpoint: Endpoint,
    request: CanvasRequest,
    tx: &SyncSender<CanvasEvent>,
    stop: &AtomicBool,
) {
    'attempt: for attempt in 0..3 {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if tx
            .send(CanvasEvent::Reset(if attempt == 0 {
                "Connecting read-only Chart stream"
            } else {
                "Disconnected · revalidating Host session"
            }))
            .is_err()
        {
            return;
        }
        let mut bridge = match endpoint.connect() {
            Ok(b) => b,
            Err(e) => {
                let _ = tx.send(CanvasEvent::Failed(e));
                return;
            }
        };
        if let Err(e) = request.verify(&mut bridge) {
            let _ = tx.send(CanvasEvent::Failed(e));
            return;
        }
        // Use the authenticated session from this actual bridge, not a fake workspace.shown
        // binding or someone else's session. Keep the bridge alive as long as the stream.
        let mut url = match transport::chart_url(
            &endpoint.chart_origin(),
            &request.scope.workspace_id,
            &request.chart_id,
            &bridge.stamp().session_id,
        ) {
            Ok(u) => u,
            Err(e) => {
                let _ = tx.send(CanvasEvent::Failed(e.into()));
                return;
            }
        };
        // Dedicated preview-only Host route isolates our backend observer flow from
        // Electron's ordinary latest-panel routing. An older Host must refuse;
        // never silently fall back to /streams/chart.
        if let Ok(mut path) = url.path_segments_mut() {
            path.clear()
                .extend(["m", "chart", "streams", "native-preview", &request.chart_id]);
        } else {
            let _ = tx.send(CanvasEvent::Failed("Invalid native preview route".into()));
            return;
        }
        url.query_pairs_mut()
            .append_pair("talyx-preview-snapshot", &request.scope.snapshot_id)
            .append_pair("talyx-preview-revision", &request.scope.revision)
            .append_pair("talyx-preview-boot", &request.boot_id)
            .append_pair("talyx-preview-pid", &request.pid.to_string())
            .append_pair("talyx-preview-digest", &request.digest);
        let worker = transport::spawn(Source::Live(url));
        let mut check = Instant::now() + Duration::from_secs(2);
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if Instant::now() >= check {
                if let Err(e) = request.verify(&mut bridge) {
                    if transport_lost(&e) && attempt < 2 {
                        continue 'attempt;
                    }
                    let _ = tx.send(CanvasEvent::Failed(e));
                    return;
                }
                check = Instant::now() + Duration::from_secs(2);
            }
            match worker.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Connecting) => {}
                Ok(Event::Connected) => {
                    if tx.send(CanvasEvent::Verified).is_err() {
                        return;
                    }
                }
                Ok(Event::Data(message)) => {
                    if let Message::Frame(Frame::Document { document, .. }) = message.as_ref() {
                        if document.id != request.chart_id {
                            let _ = tx
                                .send(CanvasEvent::Failed("Stream chart identity mismatch".into()));
                            return;
                        }
                    }
                    if tx.send(CanvasEvent::Data(message)).is_err() {
                        return;
                    }
                }
                Ok(Event::Disconnected) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if attempt < 2 {
                        continue 'attempt;
                    }
                    let _ = tx.send(CanvasEvent::Failed(
                        "Chart stream reconnect exhausted".into(),
                    ));
                    return;
                }
                Ok(Event::Error(e)) => {
                    let _ = tx.send(CanvasEvent::Failed(e));
                    return;
                }
                Ok(Event::Finished) => {
                    let _ = tx.send(CanvasEvent::Failed("Chart stream ended".into()));
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}
pub struct Canvas {
    pub request: CanvasRequest,
    worker: Option<CanvasWorker>,
    feed: Feed,
    chart: Chart,
    external: ExternalView,
    projection: ProjectionView,
    drawings: StoredDrawings,
    last_document: Option<Document>,
    visual: Option<ChartType>,
    theme_dark: Option<bool>,
    pub generation: u32,
    pub status: String,
    pub error: Option<String>,
}
fn empty_chart() -> Chart {
    let mut chart = Chart::new(BarData::from_bars(Vec::new()));
    chart.set_visible_bars(120);
    chart.set_bar_limit(SeriesId::MAIN, NonZeroUsize::new(MAX_BARS + 1));
    chart
}
impl Canvas {
    pub fn new(endpoint: Endpoint, request: CanvasRequest) -> Self {
        let worker = CanvasWorker::start(endpoint, request.clone());
        Self {
            request,
            worker: Some(worker),
            feed: Feed::default(),
            chart: empty_chart(),
            external: ExternalView::default(),
            projection: ProjectionView::default(),
            drawings: StoredDrawings::default(),
            last_document: None,
            visual: None,
            theme_dark: None,
            generation: 0,
            status: "Connecting".into(),
            error: None,
        }
    }
    fn reset(&mut self) {
        self.feed = Feed::default();
        self.chart = empty_chart();
        self.external = ExternalView::default();
        self.projection = ProjectionView::default();
        self.drawings = StoredDrawings::default();
        self.last_document = None;
        self.visual = None;
        self.theme_dark = None;
    }
    pub fn stored_drawings(&self) -> usize {
        self.drawings.count()
    }
    pub fn backend_plots(&self) -> usize {
        self.external.count()
    }
    pub fn script_objects(&self) -> usize {
        self.external.scripts.count
    }
    pub fn special_projection_active(&self) -> bool {
        self.projection.active()
    }
    /// Integration diagnostic: the shared adapter rows actually installed
    /// in the widget must agree with the canonical backend window. Ignore
    /// regular Pine recoloring, which is a rendering-only adapter effect.
    pub fn main_series_matches_feed(&self) -> bool {
        let special = projection_view::mode(&self.feed, self.visual.is_none()).is_some();
        let expected: Vec<_> = self
            .feed
            .bars()
            .filter_map(|b| projection_view::main_bar(b, special))
            .collect();
        let actual = self.chart.bars(SeriesId::MAIN);
        self.feed.loaded
            && !expected.is_empty()
            && actual.len() == expected.len()
            && actual.iter().zip(expected).all(|(a, e)| {
                a.time == e.time
                    && a.open == e.open
                    && a.high == e.high
                    && a.low == e.low
                    && a.close == e.close
                    && a.volume == e.volume
                    && a.payload == e.payload
                    && (!special || a.colors == e.colors)
            })
    }
    pub fn closed_bars(&self) -> usize {
        if self.feed.loaded {
            self.feed.closed().len()
        } else {
            0
        }
    }
    pub fn last_close(&self) -> Option<f64> {
        if self.feed.loaded {
            self.feed.bars().last().map(|b| b.close)
        } else {
            None
        }
    }
    pub fn document_id(&self) -> Option<&str> {
        self.feed.document.as_ref().map(|d| d.id.as_str())
    }
    pub fn loaded(&self) -> bool {
        self.feed.loaded
    }
    pub fn drain(&mut self) {
        let mut dirty = false;
        let mut updates_only = true;
        let was_loaded = self.feed.loaded;
        let old_forming = self.feed.forming().map(|b| b.time);
        for _ in 0..128 {
            let Some(worker) = &self.worker else { break };
            let event = match worker.rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.reset();
                    self.error = Some("Chart stream stopped".into());
                    self.worker = None;
                    return;
                }
            };
            match event {
                CanvasEvent::Reset(status) => {
                    self.generation += 1;
                    self.reset();
                    self.status = status.into();
                    self.error = None;
                    dirty = true;
                    updates_only = false;
                }
                CanvasEvent::Verified => {
                    self.status = "Verified Host stream".into();
                }
                CanvasEvent::Failed(err) => {
                    self.reset();
                    self.status = "Stopped".into();
                    self.error = Some(err);
                    self.worker = None;
                    return;
                }
                CanvasEvent::Data(message) => {
                    if let Message::Frame(frame) = *message {
                        let update = matches!(&frame, Frame::Update { .. });
                        match self.feed.apply(frame) {
                            Ok(changed) => {
                                dirty |= changed;
                                if changed && !update {
                                    updates_only = false;
                                }
                            }
                            Err(e) => {
                                self.reset();
                                self.error = Some(format!("Chart frame rejected: {e}"));
                                self.worker = None;
                                return;
                            }
                        }
                    }
                }
            }
        }
        if !dirty {
            return;
        }
        // Canonical provider bars, not local reprojection. Only same-time forming ticks
        // can use the incremental update path; a new generation always rebuilds.
        if updates_only
            && !self.external.colors.active()
            && !talyx_chart_native::color_view::has_colors(&self.feed)
            && !self.feed.indicators.values().any(|data| {
                data.script_drawings.snapshot.is_some() || data.script_drawings.missing_snapshot
            })
            && was_loaded
            && self.feed.loaded
            && let Some(forming) = self.feed.forming()
            && old_forming.is_none_or(|time| time == forming.time)
            && let Some(bar) = projection_view::main_bar(
                forming,
                projection_view::mode(&self.feed, self.visual.is_none()).is_some(),
            )
        {
            self.chart.update(SeriesId::MAIN, bar);
            return;
        }
        if let Some(doc) = self.feed.document.as_ref() {
            let changed = self
                .last_document
                .as_ref()
                .is_none_or(|old| !old.same_series(doc));
            self.chart.set_symbol(doc.symbol());
            if changed {
                self.chart.drawings_mut().clear_all();
                if let Some(interval) = timeframe(doc.timeframe()) {
                    self.chart.set_timeframe(interval);
                }
                self.visual = None;
            }
            self.last_document = Some(doc.clone());
        }
        self.chart.set_chart_type(self.visual.unwrap_or_else(|| {
            document_renderer(
                self.feed
                    .document
                    .as_ref()
                    .map(|d| d.chart_type.as_str())
                    .unwrap_or("candles"),
            )
        }));
        self.chart
            .set_price_formatter(self.feed.price_format.as_ref().map(|p| {
                Arc::new(egui_charts::scales::DefaultPriceFormatter::with_precision(
                    p.precision.min(16) as usize,
                )) as _
            }));
        self.rebuild_main_bars();
        // Local canvas never reports view ranges or executes incoming navigation.
        // Its own pan/zoom remains independent of backend chart view commands.
        self.feed.navigation = None;
    }
    fn rebuild_main_bars(&mut self) {
        // Shared Chart crate owns the projected-bar host and all script
        // object/indicator rendering. No second projection or Shell painter.
        let special = projection_view::mode(&self.feed, self.visual.is_none()).is_some();
        let bars = if self.feed.loaded {
            self.feed
                .bars()
                .filter_map(|bar| projection_view::main_bar(bar, special))
                .collect()
        } else {
            Vec::new()
        };
        self.chart.set_data(SeriesId::MAIN, bars);
        self.external.sync(&mut self.chart, &self.feed);
        self.drawings
            .sync(&mut self.chart, &self.feed, &self.external);
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.drain();
        // Per-widget theme override keeps the shell and other charts untouched.
        let dark = ui.visuals().dark_mode;
        if self.theme_dark != Some(dark) {
            self.chart.set_theme_override(Some(if dark {
                egui_charts::theme::Theme::dark()
            } else {
                egui_charts::theme::Theme::light()
            }));
            self.theme_dark = Some(dark);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("NATIVE CHART · READ ONLY").strong());
            ui.label(&self.status);
            if let Some(doc) = &self.feed.document {
                ui.label(format!(
                    "{} · {} · {}",
                    doc.symbol(),
                    doc.timeframe(),
                    doc.chart_type
                ));
            }
            ui.label(format!(
                "{} closed bars · {} backend outputs · {} Pine objects · {} stored drawings",
                self.closed_bars(),
                self.external.count(),
                self.script_objects(),
                self.drawings.count()
            ));
        });
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
        if self.feed.loaded {
            ui.horizontal_wrapped(|ui| {
                if let Some(status) = &self.feed.status {
                    ui.label(format!("Market: {status}"));
                }
                if self.feed.partial || !self.feed.complete_window() {
                    ui.label("History loading");
                }
                if self.feed.replay {
                    ui.label("Backend replay");
                }
                if let Some(minutes) = self.feed.delay_minutes {
                    ui.label(format!("Delay: {minutes} min"));
                }
                if !self.feed.indicator_errors.is_empty() {
                    ui.label(format!(
                        "{} indicator errors",
                        self.feed.indicator_errors.len()
                    ));
                }
                if self.external.pending_outputs > 0 {
                    ui.label(format!("{} pending outputs", self.external.pending_outputs));
                }
                if ui.button("Latest / 120").clicked() {
                    self.chart.set_visible_bars(120);
                    self.chart.scroll_to_real_time(false);
                }
                let mut visual = self.visual;
                egui::ComboBox::from_id_salt("embedded-chart-style")
                    .selected_text(visual.map_or("Document style".into(), |t| format!("{t:?}")))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut visual, None, "Document style");
                        for (label, kind) in [
                            ("Candles", ChartType::Candles),
                            ("OHLC", ChartType::Bars),
                            ("Line", ChartType::Line),
                            ("Area", ChartType::Area),
                        ] {
                            ui.selectable_value(&mut visual, Some(kind), label);
                        }
                    });
                if visual != self.visual {
                    self.visual = visual;
                    self.chart.set_chart_type(visual.unwrap_or_else(|| {
                        document_renderer(
                            self.feed
                                .document
                                .as_ref()
                                .map(|d| d.chart_type.as_str())
                                .unwrap_or("candles"),
                        )
                    }));
                    self.rebuild_main_bars();
                }
                match projection_view::mode(&self.feed, self.visual.is_none()) {
                    Some(ProjectionMode::Kagi) => {
                        ui.label("Backend Kagi geometry");
                    }
                    Some(ProjectionMode::PointFigure(Some(box_size))) => {
                        ui.label(format!("Backend P&F · box {box_size}"));
                    }
                    Some(ProjectionMode::PointFigure(None)) => {
                        ui.label("Waiting for backend P&F box size");
                    }
                    None => {}
                }
            });
            let theme = if dark {
                egui_charts::theme::Theme::dark()
            } else {
                egui_charts::theme::Theme::light()
            };
            self.projection
                .sync(&mut self.chart, &self.feed, self.visual.is_none(), &theme);
            if ui.available_height() > 45. && ui.available_width() > 60. {
                self.chart.show(ui);
                for _ in self.chart.drain_events() {}
            }
        } else {
            ui.label("Waiting for a fresh replacement window; no stale bars displayed.");
        }
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}
fn timeframe(s: &str) -> Option<Timeframe> {
    match s {
        "1m" => Some(Timeframe::Min1),
        "5m" => Some(Timeframe::Min5),
        "15m" => Some(Timeframe::Min15),
        "30m" => Some(Timeframe::Min30),
        "1h" => Some(Timeframe::Hour1),
        "4h" => Some(Timeframe::Hour4),
        "1d" => Some(Timeframe::Day1),
        "1w" => Some(Timeframe::Week1),
        "1M" => Some(Timeframe::Month1),
        _ => {
            let (i, _) = s.char_indices().last()?;
            let (n, u) = s.split_at(i);
            let n: u64 = n.parse().ok()?;
            let factor = match u {
                "s" => 1,
                "m" => 60,
                "h" => 3600,
                "d" => 86400,
                _ => return None,
            };
            NonZeroU64::new(n.checked_mul(factor)?).map(Timeframe::Custom)
        }
    }
}
