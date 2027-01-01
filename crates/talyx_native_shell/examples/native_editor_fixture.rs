//! Actual eframe fixture uses only shared Chart43 renderer/editor/participant.
//! The pipe ticket is test-only; no default Shell writer or workspace Save.
use eframe::egui;
use std::{
    io::{self, BufRead},
    time::Duration,
};
use talyx_chart_native::{
    controls::Action,
    drawing_commit::{DrawingOutcome, DrawingReview},
    drawing_editor_ui::{DrawingEditorUi, EditorContext, EditorEvent, EditorMode},
    feed::Feed,
    panel_participant::{ChartPanelParticipant, SaveOperation, Settle},
    scene::{ChartScene, FeedBatch},
};
use talyx_native_shell::{
    bridge::{
        Endpoint,
        fixture_editor::{EditorWorker, Event, Launch, Request, SlotScope},
    },
    theme::Theme,
};
struct Peer {
    scope: SlotScope,
    feed: Feed,
    scene: ChartScene,
}
struct App {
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
}
impl App {
    fn retire(&mut self, reason: String) {
        self.authorized = false;
        if let Some(p) = &mut self.participant {
            let _ = p.disconnected(&self.chart, 1);
            if let Some(peer) = &self.peer {
                let _ = p.disconnected(&peer.scope.chart, peer.scope.epoch);
            }
        }
        self.captured = None;
        if let Some(peer) = &mut self.peer {
            peer.feed = Feed::default();
            peer.scene.reset();
        }

        self.worker = None;
        self.feed = Feed::default();
        self.scene.reset();
        self.editor.invalidate();
        self.error = Some(reason);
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
                if self.worker.as_ref().ok_or("Actual editor transport closed")?.tx.try_send(Request{intent:intent.clone(),action:action.clone()}).is_err() {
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
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false)) {
            self.retire("Actual native presentation minimized".into());
            return;
        }
        // Real eframe callback only, not a synthetic registration.
        if let Some(launch) = self.launch.take() {
            self.worker = Some(if self.multi {
                EditorWorker::start_multi(launch)
            } else {
                EditorWorker::start(launch)
            });
        }
        if let Some(worker) = &self.worker {
            worker.presented();
        }
        self.drain();
        ui.heading("TALYX · Disposable native Chart editor");
        ui.colored_label(
            egui::Color32::LIGHT_YELLOW,
            "Authenticated fixture only · one existing anchor update · Workspace save disabled",
        );
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        let mut event = None;
        let mut capture = false;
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
                if completed {
                    ui.colored_label(
                        egui::Color32::LIGHT_GREEN,
                        "Verified actual unsaved drawing edit · no workspace save",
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
                    ui.label(if settled && peer_current && self.authorized {
                        "Both actual editor slots settled"
                    } else {
                        "Capture blocked: both exact slots must settle"
                    });
                    capture = ui
                        .add_enabled(
                            completed && settled && peer_current && self.authorized,
                            egui::Button::new("Prepare capture and cancel"),
                        )
                        .clicked();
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
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let multi = args.len() == 5 && args[4] == "multi";
    if args.len() != 4 && !multi {
        return Err("usage: native_editor_fixture HOST ORIGIN SNAPSHOT DRAWING; ticket via private stdin pipe".into());
    }
    let mut ticket = String::new();
    io::stdin().lock().read_line(&mut ticket)?;
    let launch = Launch {
        endpoint: Endpoint::new(&args[0], &args[1])?,
        snapshot: args[2].clone(),
        drawing: args[3].clone(),
        ticket: ticket.trim().into(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180., 760.]),
        ..Default::default()
    };
    eframe::run_native(
        "TALYX · Disposable native editor",
        options,
        Box::new(|cc| {
            Theme::Dark.apply(&cc.egui_ctx);
            Ok(Box::new(App {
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
            }))
        }),
    )?;
    Ok(())
}
