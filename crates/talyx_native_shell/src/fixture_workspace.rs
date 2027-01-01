//! Actual eframe fixture uses only shared Chart43 renderer/editor/participant.
//! The pipe ticket is test-only; no default Shell writer or workspace Save.
use crate::bridge::fixture_editor::{
    Command, EditorWorker, Event, Launch, MarketReady, Request, SlotScope, market_state,
};
use eframe::egui;
use std::time::Duration;
use talyx_chart_native::{
    controls::Action,
    drawing_commit::{DrawingOutcome, DrawingReview},
    drawing_editor_ui::{DrawingEditorUi, EditorContext, EditorEvent, EditorMode},
    feed::Feed,
    panel_participant::{ChartPanelParticipant, PreparedPanel, SaveOperation, Settle},
    scene::{ChartScene, FeedBatch},
};
struct Peer {
    scope: SlotScope,
    feed: Feed,
    scene: ChartScene,
}
/// Shell-only departure policy. Mutation outcomes are borrowed from the
/// shared participant; this never grants a save or changes persisted state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureState {
    Clean,
    Dirty,
    Waiting,
    Unknown,
}

pub struct EditorWorkspace {
    launch: Option<Launch>,
    worker: Option<EditorWorker>,
    participant: Option<ChartPanelParticipant>,
    chart: String,
    feed: Feed,
    scene: ChartScene,
    editor: DrawingEditorUi,
    error: Option<String>,
    authorized: bool,
    multi: bool,
    peer: Option<Peer>,
    captured: Option<String>,
    save_mode: bool,
    prepared: Option<PreparedPanel>,
    save_dispatched: bool,
    save_terminal: bool,
    verified_saved: bool,
    saved_market_state: Option<serde_json::Value>,
    save_status: Option<String>,
    mixed: bool,
    market: Option<MarketReady>,
    prepared_market: Option<serde_json::Value>,
    market_terminal: Option<String>,
}
impl EditorWorkspace {
    pub fn retire(&mut self, reason: String) {
        self.launch = None; // fail closed even before the first claim
        self.authorized = false;
        if self.save_dispatched && !self.save_terminal {
            self.save_status =
                Some("Workspace save outcome unknown; inspect durable receipt, no retry".into());
        }

        if let Some(p) = &mut self.participant {
            let _ = p.disconnected(&self.chart, 1);
            if let Some(peer) = &self.peer {
                let _ = p.disconnected(&peer.scope.chart, peer.scope.epoch);
            }
        }
        self.captured = None;
        self.market = None; // original worker/session retired, no stale list
        if let Some(peer) = &mut self.peer {
            peer.feed = Feed::default();
            peer.scene.reset();
        }

        self.worker = None;
        self.feed = Feed::default();
        self.scene.reset();
        self.editor.invalidate();
        if self.save_terminal {
            self.error = None;
        } else {
            self.error = Some(reason);
        }
    }
    fn drain(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        let mut events = Vec::new();
        let mut closed = false;
        loop {
            match worker.rx.try_recv() {
                Ok(event) => events.push(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        let mut batch = FeedBatch::new(&self.feed);
        let mut peer_batch = self.peer.as_ref().map(|p| FeedBatch::new(&p.feed));
        for event in events {
            match event {
                Event::Ready(ready) => {
                    if self.participant.is_some() {
                        self.retire("Unexpected editor remount".into());
                        return;
                    }
                    let result =
                        ChartPanelParticipant::new(ready.binding, ready.panel, ready.revision);
                    let Ok(mut p) = result else {
                        self.retire("Exact Chart participant scope refused".into());
                        return;
                    };
                    self.chart = ready.chart;
                    if ready.slots.len() != if self.multi { 2 } else { 1 } {
                        self.retire("Incomplete actual editor slot inventory".into());
                        return;
                    }
                    for slot in &ready.slots {
                        if p.open(&slot.chart, slot.epoch).is_err() {
                            self.retire("Chart participant open rejected".into());
                            return;
                        }
                    }
                    if self.multi {
                        let peer = Peer {
                            scope: ready.slots[1].clone(),
                            feed: Feed::default(),
                            scene: ChartScene::new(),
                        };
                        peer_batch = Some(FeedBatch::new(&peer.feed));
                        self.peer = Some(peer);
                    }
                    if self.mixed != ready.market.is_some() {
                        self.retire("Incomplete actual Market participant".into());
                        return;
                    }
                    self.saved_market_state = ready.market.as_ref().map(|m| m.state.clone());
                    self.market = ready.market;
                    self.participant = Some(p);
                    self.authorized = true;
                }
                Event::Frame(frame) => {
                    if !self.authorized || batch.apply(&mut self.feed, *frame).is_err() {
                        self.retire("Invalid authoritative editor frame".into());
                        return;
                    }
                    if let Some(p) = &mut self.participant {
                        let _ = p.observe(&self.chart, 1, &self.feed);
                    }
                }
                Event::SlotFrame(slot, frame) => {
                    if !self.multi || !self.authorized {
                        self.retire("Unexpected multi-slot stream".into());
                        return;
                    }
                    if slot.chart == self.chart && slot.epoch == 1 {
                        if batch.apply(&mut self.feed, *frame).is_err() {
                            self.retire("Invalid target slot frame".into());
                            return;
                        }
                        if let Some(p) = &mut self.participant {
                            let _ = p.observe(&self.chart, 1, &self.feed);
                        }
                    } else {
                        let Some(peer) = &mut self.peer else {
                            self.retire("Missing peer slot".into());
                            return;
                        };
                        if slot.chart != peer.scope.chart
                            || slot.epoch != peer.scope.epoch
                            || peer_batch
                                .as_mut()
                                .is_none_or(|b| b.apply(&mut peer.feed, *frame).is_err())
                        {
                            self.retire("Wrong or invalid peer slot".into());
                            return;
                        }
                        if let Some(p) = &mut self.participant {
                            let _ = p.observe(&slot.chart, slot.epoch, &peer.feed);
                        }
                    }
                }
                Event::Ack(intent, action, result) => {
                    if let Some(p) = &mut self.participant {
                        let _ = p.acknowledge(&intent, &action, Ok(&result), Some(200));
                        let _ = p.observe(&self.chart, 1, &self.feed);
                    }
                }
                Event::SaveResult(prepared, receipt, receipt_hash) => {
                    let Some(p) = &mut self.participant else {
                        self.retire("Save receipt without participant".into());
                        return;
                    };
                    if !self.save_dispatched || self.prepared.as_ref() != Some(prepared.as_ref()) {
                        self.retire("Wrong prepared workspace save receipt; no retry".into());
                        return;
                    }
                    let result = if let Some(ref verified) = receipt {
                        p.on_verified_saved(&prepared, verified)
                    } else {
                        p.cancel_save(&prepared)
                    };
                    if result.is_err() {
                        self.retire("Shared participant refused terminal workspace receipt; outcomes unknown".into());
                        return;
                    }
                    let committed = receipt.is_some();
                    let dirty = p.dirty();
                    if dirty == committed {
                        self.retire("Terminal participant dirty state differs".into());
                        return;
                    }
                    let revision = p.workspace_revision().as_str().unwrap_or("").to_owned();
                    let mut report = serde_json::json!({"committed":committed,"operation":prepared.operation().id,
                        "captureSequence":prepared.sequence(),"panelDigest":prepared.digest(),"state":prepared.state().value(),
                        "workspaceRevision":revision,"saveReceiptHash":receipt_hash,"dirtyAfterTerminal":dirty,"verifiedSavedApplied":committed});
                    if let Some(state) = self.prepared_market.take() {
                        report["marketState"] = state.clone();
                        report["marketDirtyAfterTerminal"] = serde_json::json!(!committed);
                        self.market_terminal = Some(format!(
                            "Market navigation {} · {} · list scope retired",
                            state["area"].as_str().unwrap_or("invalid"),
                            if committed { "persisted" } else { "not saved" }
                        ));
                    }
                    println!("FIXTURE_SAVE_RESULT {}", report);
                    self.save_terminal = true;
                    self.verified_saved = committed;
                    self.save_dispatched = false;
                    self.prepared = None;
                    self.save_status = Some(if committed {
                        format!(
                            "Workspace saved and verified · revision {} · receipt {}",
                            &revision[..8],
                            &receipt_hash[..8]
                        )
                    } else {
                        format!(
                            "Save rolled back · exact dirty current retained · receipt {}",
                            &receipt_hash[..8]
                        )
                    });
                }
                Event::Failed(reason) => {
                    self.retire(reason);
                    return;
                }
            }
        }
        if closed {
            self.retire("Actual editor transport closed; no retry".into());
            return;
        }
        self.scene.sync_batch(&self.feed, batch);
        if let (Some(peer), Some(batch)) = (&mut self.peer, peer_batch) {
            peer.scene.sync_batch(&peer.feed, batch);
        }
    }
    fn peer_current(&self) -> bool {
        if !self.multi {
            return true;
        }
        self.peer
            .as_ref()
            .zip(self.participant.as_ref())
            .is_some_and(|(peer, p)| {
                p.editor_view(&peer.scope.chart, peer.scope.epoch, &peer.feed)
                    .is_ok_and(|view| view.current && view.ready)
            })
    }
    fn capture_cancel(&mut self) -> Result<(), String> {
        if !self.multi || !self.authorized || !self.peer_current() {
            return Err("Both actual editor slots must be current".into());
        }
        if self.mixed {
            let m = self.market.as_ref().ok_or("No actual Market participant")?;
            if !market_state(&m.state) {
                return Err("Market navigation capture unavailable".into());
            }
            self.prepared_market = Some(m.state.clone());
        }
        let p = self.participant.as_mut().ok_or("No mounted participant")?;
        let op = SaveOperation {
            id: uuid::Uuid::new_v4().simple().to_string(),
            binding: p.binding().clone(),
            expected_workspace_revision: p.workspace_revision().clone(),
        };
        let prepared = p.prepare_save(op).map_err(str::to_owned)?;
        let state = p.capture(&prepared).map_err(str::to_owned)?.value().clone();
        let digest = prepared.digest().to_owned();
        let sequence = prepared.sequence();
        if self.save_mode {
            self.captured = Some(format!(
                "Complete panel prepared for explicit save · digest {}",
                &digest[..8]
            ));
            self.prepared = Some(prepared);
            return Ok(());
        }
        p.cancel_save(&prepared).map_err(str::to_owned)?;
        let value = serde_json::json!({"state":state,"digest":digest,"captureSequence":sequence,"dirtyAfterCancel":p.dirty(),
            "workspaceSaveAuthorized":false,"targetEpoch":1,"peerEpoch":self.peer.as_ref().unwrap().scope.epoch});
        // Fixture proof only; exact captured opaque state, no credential.
        println!("FIXTURE_CAPTURE {}", value);
        self.captured = Some(format!(
            "Complete panel captured and cancelled · unsaved revisions preserved · digest {}",
            &digest[..8]
        ));
        Ok(())
    }
    fn confirm_workspace_save(&mut self) -> Result<(), String> {
        if !self.save_mode || !self.authorized || self.save_dispatched || self.save_terminal {
            return Err("No active prepared fixture save".into());
        }
        let prepared = self.prepared.as_ref().ok_or("No exact prepared capture")?;
        self.participant
            .as_ref()
            .ok_or("No active participant")?
            .capture(prepared)
            .map_err(str::to_owned)?;
        self.save_dispatched = true;
        self.worker
            .as_ref()
            .ok_or("No actual save transport")?
            .tx
            .try_send(Command::Save(
                Box::new(prepared.clone()),
                self.prepared_market.clone(),
            ))
            .map_err(|_| "Workspace save dispatch uncertain; no retry".to_owned())
    }
    fn cancel_workspace_save(&mut self) -> Result<(), String> {
        if self.save_dispatched {
            return Err("Cannot cancel dispatched save".into());
        }
        let prepared = self.prepared.as_ref().ok_or("No capture")?;
        self.participant
            .as_mut()
            .ok_or("No participant")?
            .cancel_save(prepared)
            .map_err(str::to_owned)?;
        self.prepared = None;
        self.prepared_market = None;
        self.captured = None;
        Ok(())
    }
    fn editor_event(&mut self, event: EditorEvent) -> Result<(), String> {
        if !self.peer_current() {
            return Err("Peer Chart scope is not current".into());
        }
        let p = self
            .participant
            .as_mut()
            .ok_or("No actual mounted participant")?;
        match event {
            EditorEvent::Review(DrawingReview::Stored(d)) if d.points.is_some() && self.authorized => {
                p.stage_stored(1,&self.feed,d).map_err(str::to_owned)?;
            }
            EditorEvent::Confirm(DrawingReview::Stored(d)) if d.points.is_some() && self.authorized => {
                let view=p.editor_view(&self.chart,1,&self.feed).map_err(str::to_owned)?;
                let intent=view.pending.filter(|pending| !pending.sent && pending.intent.review()==&DrawingReview::Stored(d))
                    .ok_or("Exact reviewed intent changed")?.intent.clone();
                let action=p.confirm_dispatch(&intent,&self.feed,None).map_err(str::to_owned)?;
                if !matches!(action,Action::UpdateDrawingAnchors{..}) {return Err("Fixture only allows anchors".into());}
                if self.worker.as_ref().ok_or("Actual editor transport closed")?.tx.try_send(Command::Edit(Request{intent:intent.clone(),action:action.clone()})).is_err() {
                    let _=p.acknowledge(&intent,&action,Err("Queue unavailable; outcome unknown"),None);
                    return Err("Dispatch unavailable; no retry".into());
                }
            }
            EditorEvent::CancelStored|EditorEvent::StopTrackingStored => {
                let view=p.editor_view(&self.chart,1,&self.feed).map_err(str::to_owned)?;
                let intent=view.pending.ok_or("No matching intent")?.intent.clone();
                if matches!(event,EditorEvent::CancelStored) {p.cancel_review(&intent)} else {p.stop_tracking(&intent)}.map_err(str::to_owned)?;
            }
            EditorEvent::Error(error) => return Err(error),
            _ => return Err("Disposable fixture permits one existing stored anchor update; removal and other actions disabled".into()),
        }
        Ok(())
    }
}
impl EditorWorkspace {
    pub fn new(launch: Launch, multi: bool, save_mode: bool, mixed: bool) -> Self {
        Self {
            launch: Some(launch),
            worker: None,
            participant: None,
            chart: String::new(),
            feed: Feed::default(),
            scene: ChartScene::new(),
            editor: DrawingEditorUi::default(),
            error: None,
            authorized: false,
            multi,
            peer: None,
            captured: None,
            save_mode,
            prepared: None,
            save_dispatched: false,
            save_terminal: false,
            verified_saved: false,
            saved_market_state: None,
            save_status: None,
            mixed,
            market: None,
            prepared_market: None,
            market_terminal: None,
        }
    }
    /// Classify current exact participant/receipt before a voluntary close.
    /// A disconnected attempt is not silently treated as clean.
    pub fn departure_state(&self) -> DepartureState {
        if self.verified_saved || self.launch.is_some() {
            return DepartureState::Clean;
        }
        if self.save_dispatched {
            return if self.worker.is_some() && self.authorized {
                DepartureState::Waiting
            } else {
                DepartureState::Unknown
            };
        }
        if self.save_terminal {
            // An exact abort receipt retains dirty current rows; it is not onSaved.
            return DepartureState::Dirty;
        }
        let Some(p) = &self.participant else {
            // No mounted participant or edit dispatch was possible yet.
            return DepartureState::Clean;
        };
        let Ok(view) = p.editor_view(&self.chart, 1, &self.feed) else {
            return DepartureState::Unknown;
        };
        if view.pending.as_ref().is_some_and(|pending| pending.sent) {
            return if self.worker.is_some() && self.authorized {
                DepartureState::Waiting
            } else {
                DepartureState::Unknown
            };
        }
        if view.completed.is_some_and(|done| {
            matches!(
                done.outcome,
                DrawingOutcome::OutcomeUnknown | DrawingOutcome::RecordDiffers
            )
        }) {
            return DepartureState::Unknown;
        }
        if !self.authorized || !view.current {
            // No claim that the retired/missing document equals saved.
            return DepartureState::Unknown;
        }
        if self.prepared.is_some()
            || p.dirty()
            || self.market.as_ref().map(|m| &m.state) != self.saved_market_state.as_ref()
        {
            DepartureState::Dirty
        } else {
            DepartureState::Clean
        }
    }
    pub fn busy_save(&self) -> bool {
        self.save_dispatched && !self.save_terminal
    }
    pub fn terminal(&self) -> bool {
        self.save_terminal
    }
    pub fn started(&self) -> bool {
        self.launch.is_none()
    }
    pub fn started_or_retired(&self) -> bool {
        self.launch.is_none() || self.error.is_some()
    }
    /// Only actual eframe callback can start/present. Shell render and headless
    /// paint must never claim an editor scope.
    pub fn presented(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            self.retire("Actual native presentation minimized".into());
            return;
        }
        // Real eframe callback only, not a synthetic registration.
        if let Some(launch) = self.launch.take() {
            self.worker = Some(if self.mixed {
                EditorWorker::start_mixed_save_fixture(launch)
            } else if self.save_mode {
                EditorWorker::start_save_fixture(launch)
            } else if self.multi {
                EditorWorker::start_multi(launch)
            } else {
                EditorWorker::start(launch)
            });
        }
        if let Some(worker) = &self.worker {
            worker.presented();
        }
        self.drain();
        ctx.request_repaint_after(Duration::from_millis(80));
    }
    pub fn status_ui(&self, ui: &mut egui::Ui) {
        ui.heading(if self.mixed {
            "TALYX · Disposable mixed native workspace"
        } else {
            "TALYX · Disposable native Chart editor"
        });
        ui.colored_label(
            egui::Color32::LIGHT_YELLOW,
            if self.save_mode {"Authenticated disposable save fixture only · complete captured panel · no production writer"}
            else {"Authenticated fixture only · one existing anchor update · Workspace save disabled"},
        );
        if let Some(status) = &self.save_status {
            ui.colored_label(
                if self.save_terminal {
                    egui::Color32::LIGHT_GREEN
                } else {
                    egui::Color32::LIGHT_RED
                },
                status,
            );
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if let Some(status) = &self.market_terminal {
            ui.label(status);
        }
    }
    pub fn market_ui(&mut self, ui: &mut egui::Ui) {
        if self.mixed
            && let Some(m) = &mut self.market
        {
            let enabled = self.authorized
                && self.prepared.is_none()
                && !self.save_dispatched
                && !self.save_terminal;
            show_market_panel(ui, m, enabled);
        } else if self.mixed {
            ui.label("Market scope unavailable or retired");
        }
    }
    pub fn chart_ui(&mut self, ui: &mut egui::Ui) {
        let mut event = None;
        let mut capture = false;
        let mut confirm_save = false;
        let mut cancel_save = false;
        let peer_current = self.peer_current();
        if let Some(p) = &self.participant {
            if let Ok(view) = p.editor_view(&self.chart, 1, &self.feed) {
                let completed = view
                    .completed
                    .is_some_and(|c| c.outcome == DrawingOutcome::Confirmed);
                if let Some(c) = view.completed {
                    ui.label(c.outcome.label());
                }
                if let Some(failure) = view.failure {
                    ui.colored_label(egui::Color32::LIGHT_RED, failure);
                }
                ui.label(format!(
                    "Actual chart revision {} · {} closed bars · {}",
                    self.feed.revision.unwrap_or(0),
                    self.feed.closed().len(),
                    if completed {
                        "One edit confirmed; further writes locked"
                    } else if self.authorized && view.ready && peer_current {
                        "Exact mounted editor ready"
                    } else {
                        "Waiting or retired"
                    }
                ));
                let mode =
                    if self.authorized && peer_current && !completed && view.failure.is_none() {
                        EditorMode::Editable
                    } else {
                        EditorMode::ReadOnly
                    };
                let ctx = EditorContext::from_slot(
                    &self.scene.chart,
                    mode,
                    self.authorized && peer_current,
                    false,
                    &view,
                );
                event = self.editor.show_stored(ui, &ctx);
                if completed && !self.save_terminal {
                    ui.colored_label(
                        egui::Color32::LIGHT_GREEN,
                        "Verified actual unsaved drawing edit · workspace save separate",
                    );
                }
                if self.multi {
                    let peer = self.peer.as_ref();
                    ui.label(format!(
                        "Peer chart revision {} · epoch {} · {} closed bars",
                        peer.and_then(|p| p.feed.revision).unwrap_or(0),
                        peer.map(|p| p.scope.epoch).unwrap_or(0),
                        peer.map(|p| p.feed.closed().len()).unwrap_or(0)
                    ));
                    let settled = p.settle() == Settle::Ready;
                    ui.label(if self.save_dispatched {
                        "Workspace save pending exact durable receipt; no retry"
                    } else if self.prepared.is_some() {
                        "Complete panel frozen for explicit save confirmation"
                    } else if settled && peer_current && self.authorized {
                        "Both actual editor slots settled"
                    } else {
                        "Capture blocked: both exact slots must settle"
                    });
                    if self.save_mode {
                        capture = ui
                            .add_enabled(
                                completed
                                    && settled
                                    && peer_current
                                    && self.authorized
                                    && self.prepared.is_none()
                                    && (!self.mixed || self.market.is_some())
                                    && !self.save_terminal
                                    && !self.save_dispatched,
                                egui::Button::new("Prepare workspace save"),
                            )
                            .clicked();
                        if self.prepared.is_some() && !self.save_dispatched {
                            ui.horizontal(|ui| {
                                confirm_save = ui
                                    .add_enabled(
                                        self.authorized,
                                        egui::Button::new("Confirm workspace save"),
                                    )
                                    .clicked();
                                cancel_save = ui.button("Cancel workspace save").clicked();
                            });
                        }
                    } else {
                        capture = ui
                            .add_enabled(
                                completed && settled && peer_current && self.authorized,
                                egui::Button::new("Prepare capture and cancel"),
                            )
                            .clicked();
                    }

                    if let Some(text) = &self.captured {
                        ui.colored_label(egui::Color32::LIGHT_GREEN, text);
                    }
                }
            } else {
                ui.label("Awaiting exact current editor scope");
            }
        } else {
            ui.label("Waiting for real Host/worker mounted editor");
        }
        if let Some(event) = event {
            if let Err(error) = self.editor_event(event) {
                self.error = Some(error);
            }
        }
        if capture {
            if let Err(error) = self.capture_cancel() {
                self.error = Some(error);
            }
        }
        if confirm_save {
            if let Err(error) = self.confirm_workspace_save() {
                self.error = Some(error);
            }
        }
        if cancel_save {
            if let Err(error) = self.cancel_workspace_save() {
                self.error = Some(error);
            }
        }
        self.scene
            .chart
            .set_theme_override(Some(egui_charts::theme::Theme::dark()));
        if self.authorized {
            self.scene
                .prepare_paint(&self.feed, &egui_charts::theme::Theme::dark(), None, true);
            if let Some(peer) = &mut self.peer {
                peer.scene
                    .chart
                    .set_theme_override(Some(egui_charts::theme::Theme::dark()));
                peer.scene.prepare_paint(
                    &peer.feed,
                    &egui_charts::theme::Theme::dark(),
                    None,
                    true,
                );
                ui.columns(2, |columns| {
                    columns[0].label("Target Chart · epoch 1 · one explicit edit");
                    self.scene.show(&mut columns[0]);
                    columns[1].label("Peer Chart · epoch 2 · unchanged");
                    peer.scene.show(&mut columns[1]);
                });
            } else {
                self.scene.show(ui);
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(80));
    }
}
impl eframe::App for EditorWorkspace {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.presented(ui.ctx());
        self.status_ui(ui);
        self.market_ui(ui);
        self.chart_ui(ui);
    }
}

/// Actual original Market list presentation and original local Board navigation.
/// This view owns no provider, RPC, save, or worker lifecycle.
pub fn show_market_panel(ui: &mut egui::Ui, m: &mut MarketReady, enabled: bool) {
    ui.group(|ui| {
        ui.strong("Market · original local read-only lists");
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(enabled, |ui| {
                if ui
                    .selectable_label(m.state["area"] == "data", "Sources")
                    .clicked()
                {
                    m.state["area"] = serde_json::json!("data");
                }
                if ui
                    .selectable_label(m.state["area"] == "watchlists", "Watchlists")
                    .clicked()
                {
                    m.state["area"] = serde_json::json!("watchlists");
                }
            });
        });
        if m.state["area"] == "data" {
            if let Some(rows) = m.data["sources"]["sources"].as_array() {
                for row in rows {
                    ui.label(format!(
                        "{} · {}",
                        row["name"]
                            .as_str()
                            .or(row["source"].as_str())
                            .unwrap_or("Source"),
                        row["state"].as_str().unwrap_or("read-only metadata")
                    ));
                }
            }
        } else if let Some(rows) = m.data["watchlists"]["watchlists"].as_array() {
            for row in rows {
                ui.label(format!(
                    "{} · local watchlist (quotes off)",
                    row["name"].as_str().unwrap_or("Unnamed")
                ));
            }
        }
        ui.label("Capture: original Market Board navigation only · no provider or Market writes");
    });
}
