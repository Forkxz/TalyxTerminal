//! Scoped read-only native Chart panel, reusing the pinned Chart branch reducer,
//! wire protocol and single shared presentation scene. Never creates/edits/deletes charts,
//! sends view/replay commands, registers a window, or persists a workspace.
use crate::{
    bridge::{Bridge, Endpoint, ModuleRead},
    model::SavedInfo,
};
use eframe::egui;
use egui_charts::{ChartType, theme::Theme};
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    feed::Feed,
    projection_view::ProjectionMode,
    scene::{ChartScene, FeedBatch, SceneUpdate},
    transport::{self, Event, Source},
    wire::{Frame, Message},
};

#[derive(Debug, Clone)]
pub struct CanvasRequest {
    pub scope: SavedInfo,
    pub chart_id: String,
    pub expected_revision: Option<u64>,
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
                r["chartId"].as_str() == Some(self.chart_id.as_str())
                    && r["saved"] == true
                    && self
                        .expected_revision
                        .is_none_or(|rev| r["revision"].as_u64() == Some(rev))
            })
        }) {
            return Err(
                "Selected saved chart identity/revision is no longer available in this workspace"
                    .into(),
            );
        }
        Ok(())
    }
}

#[cfg(feature = "fixture-recorded-market")]
use crate::recorded_fixture::{FixtureConfig, Page};
#[cfg(feature = "fixture-recorded-market")]
struct AttemptCancel(Arc<AtomicBool>);
#[cfg(feature = "fixture-recorded-market")]
impl Drop for AttemptCancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}
pub enum CanvasEvent {
    Reset(&'static str),
    Verified,
    Data(Box<Message>),
    Failed(String),
    #[cfg(feature = "fixture-recorded-market")]
    Recorded {
        generation: u32,
        page: Page,
    },
    #[cfg(feature = "fixture-recorded-market")]
    RecordedRefused {
        generation: u32,
    },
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
        Self::spawn(
            endpoint,
            request,
            #[cfg(feature = "fixture-recorded-market")]
            None,
        )
    }
    /// Actual original normal Chart stream under the genuine native
    /// window's existing authorized session. Same Canvas/FeedBatch/scene,
    /// no second read-only observer owner and no private route fallback.
    #[cfg(feature = "fixture-native-plugins")]
    fn product(
        endpoint: Endpoint,
        request: CanvasRequest,
        session: String,
        live: Arc<AtomicBool>,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        thread::spawn(move || {
            let _ = tx.send(CanvasEvent::Reset(
                "Connecting original native window Chart stream",
            ));
            let url = match transport::chart_url(
                &endpoint.chart_origin(),
                &request.scope.workspace_id,
                &request.chart_id,
                &session,
            ) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(CanvasEvent::Failed(e.into()));
                    return;
                }
            };
            let source = transport::spawn(Source::Live(url));
            let mut initial_document = true;
            while live.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                let event = match source.rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Event::Connecting) => continue,
                    Ok(Event::Connected) => CanvasEvent::Verified,
                    Ok(Event::Data(message)) => {
                        if let Message::Frame(Frame::Document {
                            document, revision, ..
                        }) = message.as_ref()
                        {
                            if document.id != request.chart_id
                                || (initial_document
                                    && request.expected_revision.is_some_and(|r| r != *revision))
                            {
                                let _ = tx.send(CanvasEvent::Failed(
                                    "Original window Chart identity/revision changed".into(),
                                ));
                                return;
                            }
                            initial_document = false;
                        }
                        CanvasEvent::Data(message)
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    _ => {
                        let _ = tx.send(CanvasEvent::Failed(
                            "Original window Chart stream stopped; no replay".into(),
                        ));
                        return;
                    }
                };
                if tx.send(event).is_err() {
                    return;
                }
            }
        });
        Self { rx, stop }
    }
    fn spawn(
        endpoint: Endpoint,
        request: CanvasRequest,
        #[cfg(feature = "fixture-recorded-market")] fixture: Option<FixtureConfig>,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        thread::spawn(move || {
            run(
                endpoint,
                request,
                &tx,
                &cancel,
                #[cfg(feature = "fixture-recorded-market")]
                fixture,
            )
        });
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
    stop: &Arc<AtomicBool>,
    #[cfg(feature = "fixture-recorded-market")] fixture: Option<FixtureConfig>,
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
        #[cfg(feature = "fixture-recorded-market")]
        let mut recorded_rx: Option<Receiver<Result<Page, String>>> = None;
        #[cfg(feature = "fixture-recorded-market")]
        let mut recorded_started = false;
        #[cfg(feature = "fixture-recorded-market")]
        let attempt_cancel = AttemptCancel(Arc::new(AtomicBool::new(false)));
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
                    if let Message::Frame(Frame::Document {
                        document, revision, ..
                    }) = message.as_ref()
                    {
                        if document.id != request.chart_id
                            || request
                                .expected_revision
                                .is_some_and(|expected| expected != *revision)
                        {
                            let _ = tx.send(CanvasEvent::Failed(
                                "Stream chart identity/revision mismatch".into(),
                            ));
                            return;
                        }
                        #[cfg(feature = "fixture-recorded-market")]
                        if !recorded_started {
                            if let Some(config) = fixture.as_ref() {
                                recorded_started = true;
                                recorded_rx = Some(config.start_read(
                                    endpoint.clone(),
                                    request.clone(),
                                    bridge.stamp().session_id.clone(),
                                    document.clone(),
                                    *revision,
                                    attempt_cancel.0.clone(),
                                ));
                            }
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
            // Handle transport first. An ended/reset worker drops this generation's
            // result receiver; it cannot publish a late page into a new observer.
            #[cfg(feature = "fixture-recorded-market")]
            if let Some(result) = recorded_rx.as_ref().and_then(|rx| match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Recorded fixture reader ended".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            }) {
                recorded_rx = None;
                if let Err(reason) = &result {
                    eprintln!("Recorded fixture read refused: {reason}");
                }
                let page = result.ok().filter(|page| {
                    if request.verify(&mut bridge).is_err() {
                        eprintln!("Recorded fixture observer revalidation refused");
                        return false;
                    }
                    bridge.catalog().is_ok_and(|catalog| {
                        catalog.boot_id == request.boot_id
                            && catalog.modules.iter().any(|m| {
                                m.id == "market"
                                    && m.source == "official"
                                    && m.enabled
                                    && m.state == "ready"
                                    && m.pid.map(u64::from) == page.scope["marketPid"].as_u64()
                                    && !m.digest.is_empty()
                                    && page.scope["marketDigest"] == m.digest
                            })
                    })
                });
                let event = match page {
                    Some(page) => CanvasEvent::Recorded {
                        generation: attempt + 1,
                        page,
                    },
                    None => CanvasEvent::RecordedRefused {
                        generation: attempt + 1,
                    },
                };
                if tx.send(event).is_err() {
                    return;
                }
            }
        }
    }
}
pub struct Canvas {
    pub request: CanvasRequest,
    worker: Option<CanvasWorker>,
    feed: Feed,
    scene: ChartScene,
    theme_dark: Option<bool>,
    pub generation: u32,
    pub status: String,
    pub error: Option<String>,
    #[cfg(feature = "fixture-recorded-market")]
    fixture: Option<FixtureConfig>,
    #[cfg(feature = "fixture-recorded-market")]
    pending_recorded: Option<(u32, Page)>,
    #[cfg(feature = "fixture-recorded-market")]
    recorded_state: &'static str,
}
impl Canvas {
    pub fn new(endpoint: Endpoint, request: CanvasRequest) -> Self {
        Self::from_worker(
            CanvasWorker::start(endpoint, request.clone()),
            request,
            #[cfg(feature = "fixture-recorded-market")]
            None,
        )
    }
    #[cfg(feature = "fixture-native-plugins")]
    pub(crate) fn new_product(
        endpoint: Endpoint,
        request: CanvasRequest,
        session: String,
        live: Arc<AtomicBool>,
    ) -> Self {
        Self::from_worker(
            CanvasWorker::product(endpoint, request.clone(), session, live),
            request,
            #[cfg(feature = "fixture-recorded-market")]
            None,
        )
    }
    #[cfg(feature = "fixture-recorded-market")]
    pub(crate) fn new_recorded_fixture(
        endpoint: Endpoint,
        request: CanvasRequest,
        fixture: FixtureConfig,
    ) -> Self {
        Self::from_worker(
            CanvasWorker::spawn(endpoint, request.clone(), Some(fixture.clone())),
            request,
            Some(fixture),
        )
    }
    fn from_worker(
        worker: CanvasWorker,
        request: CanvasRequest,
        #[cfg(feature = "fixture-recorded-market")] fixture: Option<FixtureConfig>,
    ) -> Self {
        Self {
            request,
            worker: Some(worker),
            feed: Feed::default(),
            scene: ChartScene::new(),
            theme_dark: None,
            generation: 0,
            status: "Connecting".into(),
            error: None,
            #[cfg(feature = "fixture-recorded-market")]
            fixture,
            #[cfg(feature = "fixture-recorded-market")]
            pending_recorded: None,
            #[cfg(feature = "fixture-recorded-market")]
            recorded_state: "waiting",
        }
    }
    fn reset(&mut self) {
        self.feed = Feed::default();
        self.scene.reset();
        self.theme_dark = None;
        #[cfg(feature = "fixture-recorded-market")]
        {
            self.pending_recorded = None;
            self.recorded_state = "reset";
            self.report_recorded();
        }
    }
    #[cfg(feature = "fixture-recorded-market")]
    fn report_recorded(&self) {
        if let Some(config) = &self.fixture {
            config.report(
                self.recorded_state,
                self.generation,
                &self.feed,
                self.scene.orderbook(),
                self.scene.main_series_matches_feed(&self.feed),
            );
        }
    }
    pub fn stored_drawings(&self) -> usize {
        self.scene.stored_drawings()
    }
    pub fn backend_plots(&self) -> usize {
        self.scene.backend_plots()
    }
    pub fn script_objects(&self) -> usize {
        self.scene.script_objects()
    }
    pub fn special_projection_active(&self) -> bool {
        self.scene.projection_active()
    }
    pub fn main_series_matches_feed(&self) -> bool {
        self.scene.main_series_matches_feed(&self.feed)
    }
    /// Count actual widget series (including MAIN), not only adapter handles.
    pub fn widget_series_count(&self) -> usize {
        self.scene.chart.series().count()
    }
    #[cfg(feature = "fixture-native-plugins")]
    pub(crate) fn product_feed(&self) -> &Feed {
        &self.feed
    }
    #[cfg(feature = "fixture-native-plugins")]
    pub(crate) fn product_scene(&self) -> &ChartScene {
        &self.scene
    }
    pub fn document_revision(&self) -> Option<u64> {
        self.feed.revision
    }
    pub fn closed_bars(&self) -> usize {
        if self.feed.presentation_current() {
            self.feed.closed().len()
        } else {
            0
        }
    }
    pub fn last_close(&self) -> Option<f64> {
        if self.feed.presentation_current() {
            self.feed.bars().last().map(|b| b.close)
        } else {
            None
        }
    }
    pub fn document_id(&self) -> Option<&str> {
        self.feed.document.as_ref().map(|d| d.id.as_str())
    }
    pub fn loaded(&self) -> bool {
        self.feed.presentation_current()
    }
    pub fn presentation_pending(&self) -> bool {
        self.scene.presentation_pending()
    }
    #[cfg(feature = "fixture-replay-recording")]
    pub fn replay_recording_diagnostics(&self) -> serde_json::Value {
        json!({"pending":self.presentation_pending(),"loaded":self.loaded(),
            "replay":self.feed.replay,"revision":self.document_revision(),
            "closedBars":self.closed_bars(),"lastClose":self.last_close(),
            "renderedBars":self.scene.chart.bars(egui_charts::widget::SeriesId::MAIN).len(),
            "backendOutputs":self.backend_plots(),"storedDrawings":self.stored_drawings(),
            "canonical":self.main_series_matches_feed(),"error":self.error})
    }
    pub fn drain(&mut self) {
        let mut batch = FeedBatch::new(&self.feed);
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
                    batch.mark_reset();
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
                #[cfg(feature = "fixture-recorded-market")]
                CanvasEvent::Recorded { generation, page } => {
                    if self.fixture.is_some() && generation == self.generation {
                        self.pending_recorded = Some((generation, page));
                    }
                }
                #[cfg(feature = "fixture-recorded-market")]
                CanvasEvent::RecordedRefused { generation } => {
                    if self.fixture.is_some() && generation == self.generation {
                        self.pending_recorded = None;
                        self.recorded_state = "refused";
                        self.report_recorded();
                    }
                }
                CanvasEvent::Data(message) => {
                    if let Message::Frame(frame) = *message {
                        match batch.apply(&mut self.feed, frame) {
                            Ok(_) => {}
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
        if self.scene.sync_batch(&self.feed, batch) == SceneUpdate::Rejected {
            self.reset();
            self.error = Some("Shared Chart scene rejected the canonical rows".into());
            self.worker = None;
            return;
        }
        #[cfg(feature = "fixture-recorded-market")]
        if self.feed.loaded && self.pending_recorded.is_some() {
            let (generation, page) = self.pending_recorded.take().unwrap();
            if self.fixture.is_some() && generation == self.generation {
                self.recorded_state = match page.cache(&self.feed, generation) {
                    Ok(cache) if cache.latest_recorded(&self.feed).is_some() => {
                        if self.scene.set_orderbook_cache(&self.feed, cache)
                            == SceneUpdate::Rejected
                        {
                            "refused"
                        } else {
                            self.scene.set_dom_visible(true);
                            "recorded"
                        }
                    }
                    _ => {
                        eprintln!(
                            "Recorded fixture page not matched to a closed received Chart minute"
                        );
                        "refused"
                    }
                };
                self.report_recorded();
            }
        }
        // Local canvas never reports view ranges or executes incoming navigation.
        self.feed.navigation = None;
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.drain();
        // Per-widget theme override keeps the shell and other charts untouched.
        let dark = ui.visuals().dark_mode;
        if self.theme_dark != Some(dark) {
            self.scene.chart.set_theme_override(Some(if dark {
                Theme::dark()
            } else {
                Theme::light()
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
            if self.presentation_pending() {
                ui.label("Replay/live transition pending");
            } else {
                ui.label(format!(
                    "{} closed bars · {} backend outputs · {} Pine objects · {} stored drawings",
                    self.closed_bars(),
                    self.backend_plots(),
                    self.script_objects(),
                    self.stored_drawings()
                ));
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
        if self.feed.loaded {
            // Shared scene owns the replay/live coherence decision. The
            // Shell must not advertise stale counts, or offer local view
            // controls while that same scene withholds the previous rows.
            if !self.presentation_pending() {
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
                    if self.scene.pending_outputs() > 0 {
                        ui.label(format!("{} pending outputs", self.scene.pending_outputs()));
                    }
                    if ui.button("Latest / 120").clicked() {
                        self.scene.chart.set_visible_bars(120);
                        self.scene.chart.scroll_to_real_time(false);
                    }
                    let mut visual = self.scene.visual();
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
                    if visual != self.scene.visual()
                        && self.scene.set_visual(&self.feed, visual) == SceneUpdate::Rejected
                    {
                        self.reset();
                        self.error = Some("Shared Chart scene rejected the local style".into());
                        self.worker = None;
                        return;
                    }
                    match self.scene.projection_mode(&self.feed) {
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
            }
            if self.error.is_some() {
                return;
            }
            let theme = if dark { Theme::dark() } else { Theme::light() };
            #[cfg(feature = "fixture-recorded-market")]
            if self.fixture.is_some() && !self.presentation_pending() {
                ui.label(
                    egui::RichText::new("DISPOSABLE FIXTURE · recorded order book only").small(),
                );
                if self.recorded_state == "refused" {
                    ui.label("Recorded fixture authorization/result refused; no book displayed.");
                }
                self.scene.show_dom(
                    ui,
                    &self.feed,
                    &theme,
                    self.worker.is_some(),
                    talyx_chart_native::dom_view::Context::RecordedOnly,
                );
            }
            // Default Shell has no authorized workspace-alert or Market subscription.
            self.scene
                .prepare_paint(&self.feed, &theme, None, self.worker.is_some());
            if ui.available_height() > 45. && ui.available_width() > 60. {
                self.scene.show(ui);
                for _ in self.scene.chart.drain_events() {}
            }
        } else {
            ui.label("Waiting for a fresh replacement window; no stale bars displayed.");
        }
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

/// Explicit stopped recording adapter for the disposable native replay lab.
/// The channel reuses production Canvas::drain, but has no Endpoint, Host,
/// network thread, or ability to send any command. No Verified event is
/// issued: these are archived ordinary-flow frames, not a native live lease.
#[cfg(feature = "fixture-replay-recording")]
pub struct ReplayRecordingCanvas {
    pub canvas: Canvas,
    tx: SyncSender<CanvasEvent>,
}
#[cfg(feature = "fixture-replay-recording")]
impl ReplayRecordingCanvas {
    pub fn new(request: CanvasRequest) -> Result<Self, String> {
        if std::env::var("TALYX_NATIVE_DISPOSABLE_REPLAY_RECORDING").as_deref() != Ok("yes")
            || request.expected_revision.is_none()
            || request.chart_id.is_empty()
        {
            return Err("Explicit exact stopped replay recording required".into());
        }
        let (tx, rx) = mpsc::sync_channel(128);
        let worker = CanvasWorker {
            rx,
            stop: Arc::new(AtomicBool::new(false)),
        };
        let mut canvas = Canvas::from_worker(
            worker,
            request,
            #[cfg(feature = "fixture-recorded-market")]
            None,
        );
        canvas.status = "DISPOSABLE · recorded ordinary flow · Host stopped".into();
        Ok(Self { canvas, tx })
    }
    pub fn append_recorded(&self, frames: &[serde_json::Value]) -> Result<(), String> {
        if frames.is_empty() || frames.len() > 32 {
            return Err("Invalid bounded recording group".into());
        }
        for value in frames {
            let message = talyx_chart_native::wire::parse(value.to_string().as_bytes())
                .map_err(|e| format!("Recorded Chart frame rejected: {e}"))?;
            let Message::Frame(frame) = &message else {
                return Err("Only recorded Chart frames accepted".into());
            };
            if let Frame::Document {
                document, revision, ..
            } = frame
            {
                if document.id != self.canvas.request.chart_id
                    || Some(*revision) != self.canvas.request.expected_revision
                {
                    return Err("Recorded document differs from saved Chart scope".into());
                }
            }
            self.tx
                .try_send(CanvasEvent::Data(Box::new(message)))
                .map_err(|_| "Recorded fixture channel retired or full".to_owned())?;
        }
        Ok(())
    }
}

#[cfg(feature = "fixture-recorded-market")]
impl Drop for Canvas {
    fn drop(&mut self) {
        if let Some(config) = &self.fixture {
            // Module/tab disposal retires the entire scene. Test signal only.
            config.report(
                "disposed",
                self.generation,
                &Feed::default(),
                &Default::default(),
                true,
            );
        }
    }
}
