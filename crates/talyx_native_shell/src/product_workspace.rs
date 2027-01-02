//! Actual main Dock product mounts. The independent plugin crates own
//! UI/domain/model state; Shell owns exact authorized window transport,
//! true mounted inventory and outer lifecycle. No plugin reducer copied.
use crate::{
    bridge::fixture_editor::{MarketReady, digest, market_state},
    bridge::{
        Endpoint,
        product::{
            Binding, Event, HostSettingOperation, ModuleKey, Operation, Request, Worker,
            unavailable,
        },
    },
    chart_canvas::{Canvas, CanvasRequest},
    fixture_workspace::show_market_panel,
    model::{Catalog, NativeWorkspace, PanelInfo},
    theme::Theme,
};
use eframe::egui;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use talyx_agent_native as agent;
use talyx_chart_native::panel_participant::{
    ChartPanelParticipant, EditIntent, PanelBinding, PanelState, PreparedPanel, SaveOperation,
    Settle, VerifiedCommitReceipt, WorkspaceRevision,
};
use talyx_chart_native::{
    controls::{Action, Controls},
    drawing_commit::DrawingReview,
    drawing_editor_ui::{DrawingEditorUi, EditorContext, EditorEvent, EditorMode},
    indicator_editor::Editor as IndicatorEditor,
};
use talyx_developer_native as developer;
use talyx_quant_native as quant;

pub struct ProductWorkspace {
    pub snapshot: String,
    ticket: Option<String>,
    mount: Option<Mount>,
    pub error: Option<String>,
    retired: bool,
    leaving: bool,
    review_save: bool,
}
struct Mount {
    endpoint: Endpoint,
    binding: Binding,
    panels: BTreeMap<ModuleKey, String>,
    baseline: BTreeMap<ModuleKey, Value>,
    baseline_grid: Value,
    chart_request: CanvasRequest,
    chart: Option<Canvas>,
    chart_participant: Option<ChartPanelParticipant>,
    chart_epoch: u64,
    chart_editor: DrawingEditorUi,
    indicator_editor: IndicatorEditor,
    chart_controls: Option<Controls>,
    chart_inflight: Option<EditIntent>,
    chart_edit_error: Option<String>,
    save_flow: Option<SaveFlow>,
    save_terminal: Option<SaveTerminal>,
    reopen_requested: bool,
    discard_requested: bool,
    discard_sent: bool,
    discard_complete: bool,
    market_state: Value,
    market_data: Value,
    market: Option<MarketReady>,
    quant: quant::QuantPanel,
    agent: agent::AgentController,
    agent_view: agent::AgentPane,
    developer: developer::Workbench,
    rendered: BTreeSet<ModuleKey>,
    worker: Option<Worker>,
    ready: bool,
    last_unsaved: bool,
    pending: BTreeSet<(ModuleKey, u64)>,
    developer_handoffs: BTreeSet<u64>,
    appearance: HostAppearance,
    error: Option<String>,
}
#[derive(Clone)]
struct ThemeReceipt {
    theme: Theme,
    source: String,
}
#[derive(Default)]
struct HostAppearance {
    global: Option<ThemeReceipt>,
    workspace: Option<ThemeReceipt>,
    pending: BTreeMap<u64, HostSettingOperation>,
    next: u64,
    dirty: bool,
    error: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveStage {
    Preparing,
    Writing,
    DeveloperPost,
    Finishing,
}
struct SaveFlow {
    stage: SaveStage,
    prepared: PreparedPanel,
    grid: Value,
    active: String,
    proposal: Option<Value>,
    intermediate: Option<Value>,
}
struct SaveTerminal {
    message: String,
    revision: Option<String>,
    ticket: Option<String>,
}
fn key(p: &PanelInfo) -> Option<ModuleKey> {
    ModuleKey::ALL.into_iter().find(|m| p.module() == m.name())
}
fn error_field<'a>(e: &'a Value, k: &str, default: &'a str) -> &'a str {
    e[k].as_str().unwrap_or(default)
}
fn unknown(e: &Value) -> bool {
    e["execution"] == "unknown"
        || e["effects"] == "may_have_occurred"
        || e["outcomeUnknown"] == true
}

impl Mount {
    fn new(endpoint: Endpoint, w: &NativeWorkspace, catalog: &Catalog) -> Result<Self, String> {
        let info = w
            .info
            .clone()
            .ok_or("Exact saved native product workspace required")?;
        if w.panels.len() != 5 || w.dock_error.is_some() || w.loaded_boot != catalog.boot_id {
            return Err("Exact saved five-panel product layout required".into());
        }
        let grid = w.grid().ok_or("Original saved grid unavailable")?;
        let groups = grid.groups();
        let mut panels = BTreeMap::new();
        let mut baseline = BTreeMap::new();
        for p in &w.panels {
            let module = key(p).ok_or("Unsupported native product module")?;
            let expected = match module {
                ModuleKey::Chart => "chart.main",
                ModuleKey::Market => "market.main",
                ModuleKey::Quant => "quant.workspace",
                ModuleKey::Agent => "agent.chat",
                ModuleKey::Developer => "developer.main",
            };
            if p.panel_type() != Some(expected)
                || panels.insert(module, p.id.clone()).is_some()
                || groups
                    .iter()
                    .filter(|g| g.active == p.id && g.tabs == [p.id.clone()])
                    .count()
                    != 1
            {
                return Err(
                    "Every actual product pane must have exact visible original module scope"
                        .into(),
                );
            }
            baseline.insert(module, p.opaque_state["state"].clone());
        }
        let binding = Binding::identity(info.clone(), catalog.boot_id.clone(), &catalog.modules)?;
        let qscope = quant::Scope {
            workspace_id: w.id.clone(),
            panel_id: panels[&ModuleKey::Quant].clone(),
            generation: binding.generation,
        };
        let mut quant = quant::QuantPanel::new(qscope, baseline[&ModuleKey::Quant].clone())?;
        quant.mount()?;
        let ascope = agent::Scope {
            workspace_id: w.id.clone(),
            panel_id: panels[&ModuleKey::Agent].clone(),
            generation: binding.generation,
        };
        let agent = agent::AgentController::new(
            ascope,
            serde_json::from_value(baseline[&ModuleKey::Agent].clone())
                .map_err(|_| "Original Agent saved state unsupported")?,
        )?;
        let dscope = developer::Scope {
            workspace_id: w.id.clone(),
            panel_id: panels[&ModuleKey::Developer].clone(),
            mount_id: format!("native-product-{}", binding.generation),
            module_generation: binding.generation,
            epoch: 1,
        };
        let mut developer =
            developer::Workbench::new(dscope, baseline[&ModuleKey::Developer].clone())?;
        developer.start_restore()?;
        let chart =
            PanelState::parse(baseline[&ModuleKey::Chart].clone()).map_err(str::to_owned)?;
        if chart.chart_ids().len() != 1 {
            return Err("Exact one original Chart slot supported in this product preview".into());
        }
        let chart_id = chart.chart_ids()[0].clone();
        let c = &binding.modules[&ModuleKey::Chart];
        let chart_request = CanvasRequest {
            scope: info,
            chart_id: chart_id.clone(),
            expected_revision: chart.revision(&chart_id),
            boot_id: binding.boot.clone(),
            pid: c.pid,
            digest: c.digest.clone(),
        };
        let mstate = baseline[&ModuleKey::Market].clone();
        if !market_state(&mstate) {
            return Err("Unchanged Market compatibility route unsupported".into());
        }
        Ok(Self {
            endpoint,
            binding,
            panels,
            baseline,
            baseline_grid: grid.encode(),
            chart_request,
            chart: None,
            chart_participant: None,
            chart_epoch: 0,
            chart_editor: DrawingEditorUi::default(),
            indicator_editor: IndicatorEditor::default(),
            chart_controls: None,
            chart_inflight: None,
            chart_edit_error: None,
            save_flow: None,
            save_terminal: None,
            reopen_requested: false,
            discard_requested: false,
            discard_sent: false,
            discard_complete: false,
            market_state: mstate,
            market_data: json!({}),
            market: None,
            quant,
            agent,
            agent_view: agent::AgentPane::new(),
            developer,
            rendered: BTreeSet::new(),
            worker: None,
            ready: false,
            last_unsaved: false,
            pending: BTreeSet::new(),
            developer_handoffs: BTreeSet::new(),
            appearance: HostAppearance {
                dirty: true,
                ..Default::default()
            },
            error: None,
        })
    }
    fn render(&mut self, ui: &mut egui::Ui, panel: &PanelInfo, active: bool) -> bool {
        let Some(module) = key(panel) else {
            return false;
        };
        if self.panels.get(&module) != Some(&panel.id) {
            return false;
        }
        self.rendered.insert(module);
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return true;
        }
        let ready = self.ready;
        ui.add_enabled_ui(ready, |ui| match module {
            ModuleKey::Agent => {
                if ready {
                    self.agent.presence(active, true);
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.agent_view.show(ui, &mut self.agent));
            }
            ModuleKey::Quant => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.quant.show(ui));
            }
            ModuleKey::Developer => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.developer.ui(ui));
            }
            ModuleKey::Chart => {
                if let Some(c) = &mut self.chart {
                    let event = if let Some(p) = &self.chart_participant {
                        if let Ok(view) = p.editor_view(
                            &self.chart_request.chart_id,
                            self.chart_epoch,
                            c.product_feed(),
                        ) {
                            if let Some(done) = view.completed {
                                ui.label(done.outcome.label());
                            }
                            if let Some(failure) = view.failure {
                                ui.colored_label(egui::Color32::LIGHT_RED, failure);
                            }
                            let editable = self.chart_controls.is_some()
                                && self.ready
                                && !self.indicator_editor.capture_blocked()
                                && !self.chart_controls.as_ref().is_some_and(|c| c.pending)
                                && view.completed.is_none();
                            self.chart_editor.show_stored(
                                ui,
                                &EditorContext::from_slot(
                                    &c.product_scene().chart,
                                    if editable {
                                        EditorMode::Editable
                                    } else {
                                        EditorMode::ReadOnly
                                    },
                                    editable,
                                    self.chart_inflight.is_some(),
                                    &view,
                                ),
                            )
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(e) = &self.chart_edit_error {
                        ui.colored_label(egui::Color32::LIGHT_RED, e);
                    }
                    ui.checkbox(&mut self.indicator_editor.open, "Indicators");
                    if self.indicator_editor.open {ui.small("Disposable preview: reviewed built-in SMA add/update; other catalog entries are not qualified.");}
                    let available = self.ready && self.chart_controls.is_some() && c.loaded()
                        && c.error.is_none() && !c.presentation_pending();
                    let busy = self.chart_inflight.is_some()
                        || self.chart_controls.as_ref().is_some_and(|c| c.pending)
                        || self.chart_participant.as_ref().is_none_or(|p| p.settle()!=Settle::Ready)
                        || self.save_flow.is_some() || self.save_terminal.is_some();
                    if let Some(action) = self.indicator_editor.show(ui.ctx(), c.product_feed(), available, busy) {
                        if self.chart_controls.as_mut().is_some_and(|controls| controls.send(action.clone())) {
                            self.indicator_editor.sent(&action);
                        }
                    }
                    c.ui(ui);
                    if let Some(event) = event {
                        self.chart_edit_error = self.chart_event(event).err();
                    }
                } else {
                    ui.spinner();
                    ui.label("Connecting actual original Chart window stream");
                }
            }
            ModuleKey::Market => {
                if let Some(m) = &mut self.market {
                    show_market_panel(ui, m, true);
                } else {
                    ui.spinner();
                    ui.label("Original Market compatibility loading");
                }
            }
        });
        true
    }
    fn submit(&mut self, module: ModuleKey, id: u64, operation: Operation) {
        let request = Request {
            module,
            id,
            generation: self.binding.generation,
            operation,
        };
        if let Some(worker) = &self.worker {
            if worker.send(request).is_ok() {
                self.pending.insert((module, id));
                return;
            }
        }
        self.reply(
            module,
            id,
            Err(unavailable(
                "Request not sent; actual product window unavailable",
            )),
        );
    }
    fn issue_appearance(&mut self, operation: HostSettingOperation) -> bool {
        let Some(id) = self.appearance.next.checked_add(1) else {
            return false;
        };
        self.appearance.next = id;
        if self.ready
            && self
                .worker
                .as_ref()
                .is_some_and(|w| w.setting(id, self.binding.generation, operation))
        {
            self.appearance.pending.insert(id, operation);
            true
        } else {
            self.appearance.error = Some("Original appearance request not sent".into());
            false
        }
    }
    fn sync_appearance(&mut self) {
        if self.appearance.dirty
            && self.appearance.pending.is_empty()
            && self.save_flow.is_none()
            && self.save_terminal.is_none()
        {
            self.appearance.dirty = false;
            self.issue_appearance(HostSettingOperation::ReadGlobal);
            self.issue_appearance(HostSettingOperation::ReadWorkspace);
        }
    }
    fn appearance_reply(&mut self, id: u64, result: Result<Value, Value>) {
        let Some(operation) = self.appearance.pending.remove(&id) else {
            return;
        };
        if operation.writes() {
            self.appearance.dirty = true;
        }
        let value = match result {
            Ok(v) => v,
            Err(e) => {
                self.appearance.error =
                    Some(error_field(&e, "message", "Original appearance request refused").into());
                return;
            }
        };
        let scope = if operation.global() {
            "global"
        } else {
            &self.binding.info.workspace_id
        };
        let entry = &value["values"]["themePreset"];
        let theme = match entry["value"].as_str() {
            Some("dark") => Theme::Dark,
            Some("light") => Theme::Light,
            _ => {
                self.appearance.error = Some("Original theme receipt invalid".into());
                return;
            }
        };
        let source = entry["source"].as_str().unwrap_or("");
        if value["module"] != "platform"
            || value["workspaceId"] != scope
            || value["values"].as_object().is_none_or(|v| v.len() != 1)
            || entry["globalOnly"] != false
            || !matches!(source, "default" | "global" | "workspace")
            || operation.global() && source == "workspace"
        {
            self.appearance.error = Some("Foreign original appearance receipt".into());
            return;
        }
        let slot = ThemeReceipt {
            theme,
            source: source.into(),
        };
        if operation.global() {
            self.appearance.global = Some(slot);
        } else {
            self.appearance.workspace = Some(slot);
        }
    }
    fn requests(&mut self) {
        if !self.ready {
            return;
        }
        self.sync_appearance();
        for r in self.agent.take_requests() {
            if r.scope != *self.agent.scope() {
                continue;
            }
            let path = match r.route {
                agent::Route::Conversation => "/conversation",
                agent::Route::Settings => "/settings",
                agent::Route::Bots => "/bots",
            };
            self.submit(
                ModuleKey::Agent,
                r.id,
                Operation::Private {
                    method: "POST".into(),
                    path: path.into(),
                    body: Some(json!({"operation":r.operation,"value":r.value})),
                },
            );
        }
        for r in self.quant.take_requests() {
            if r.scope != *self.quant.scope() {
                continue;
            }
            let operation = match r.command.wire() {
                quant::Wire::Action { name, input } => Operation::Action {
                    cap: name,
                    body: input,
                },
                quant::Wire::Route { method, path, body } => {
                    Operation::Private { method, path, body }
                }
                quant::Wire::Compatibility { .. } => Operation::Unsupported,
            };
            self.submit(ModuleKey::Quant, r.id, operation);
        }
        while let Some(r) = self.developer.take_request() {
            if r.scope != *self.developer.scope() {
                continue;
            }
            let operation = match r.endpoint {
                developer::Endpoint::Action { name, input } => Operation::Action {
                    cap: name,
                    body: input,
                },
                developer::Endpoint::Route { method, path, body } => {
                    Operation::Private { method, path, body }
                }
            };
            self.submit(ModuleKey::Developer, r.id, operation);
        }
        while let Some(h) = self.developer.take_handoff() {
            if h.scope != *self.developer.scope() {
                continue;
            }
            if let Some(developer::Endpoint::Action { name, input }) = h.operation.read_action() {
                let request = Request {
                    module: ModuleKey::Developer,
                    id: h.id,
                    generation: self.binding.generation,
                    operation: Operation::DeveloperReadHandoff {
                        cap: name,
                        body: input,
                    },
                };
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|w| w.send(request).is_ok())
                {
                    self.developer_handoffs.insert(h.id);
                    continue;
                }
            }
            self.reply_developer_handoff(h.id,Err(json!({"code":"unsupported","message":"Only original scoped read-only Developer handoffs are selected in this native product","execution":"not_started","effects":"none"})));
        }
    }
    fn reply_developer_handoff(&mut self, id: u64, result: Result<Value, Value>) {
        self.developer_handoffs.remove(&id);
        let outcome = match result {
            Ok(value) => developer::Outcome::Ok { value },
            Err(e) => developer::Outcome::Error {
                error: developer::Error {
                    code: error_field(&e, "code", "unavailable").into(),
                    message: error_field(&e, "message", "Original Developer read handoff refused")
                        .into(),
                    outcome_unknown: unknown(&e),
                },
            },
        };
        self.developer
            .complete_handoff(&self.developer.scope().clone(), id, outcome);
    }
    fn reply(&mut self, module: ModuleKey, id: u64, result: Result<Value, Value>) {
        self.pending.remove(&(module, id));
        match module {
            ModuleKey::Agent => {
                let _ = self.agent.accept(agent::Response {
                    id,
                    scope: self.agent.scope().clone(),
                    result,
                });
            }
            ModuleKey::Quant => {
                let outcome = match result {
                    Ok(value) => quant::Outcome::Ok { value },
                    Err(e) if unknown(&e) => quant::Outcome::Unknown {
                        message: error_field(&e, "message", "Original Quant outcome unknown")
                            .into(),
                    },
                    Err(e) => quant::Outcome::Rejected {
                        code: error_field(&e, "code", "unavailable").into(),
                        message: error_field(&e, "message", "Original Quant refused").into(),
                    },
                };
                self.quant.receive(quant::Reply {
                    scope: self.quant.scope().clone(),
                    id,
                    outcome,
                });
            }
            ModuleKey::Developer => {
                let outcome = match result {
                    Ok(value) => developer::Outcome::Ok { value },
                    Err(e) => developer::Outcome::Error {
                        error: developer::Error {
                            code: error_field(&e, "code", "unavailable").into(),
                            message: error_field(&e, "message", "Original Developer rejected")
                                .into(),
                            outcome_unknown: unknown(&e),
                        },
                    },
                };
                self.developer.complete(developer::Reply {
                    scope: self.developer.scope().clone(),
                    id,
                    outcome,
                });
            }
            ModuleKey::Market => match result {
                Ok(v) => {
                    let (k, field) = if id == 1 {
                        ("sources", "sources")
                    } else if id == 2 {
                        ("watchlists", "watchlists")
                    } else {
                        return;
                    };
                    if v["nextCursor"] == Value::Null
                        && v[field].as_array().is_some_and(|a| a.len() <= 40)
                    {
                        self.market_data[k] = v;
                        if self.market_data["sources"].is_object()
                            && self.market_data["watchlists"].is_object()
                        {
                            self.market = Some(MarketReady {
                                panel: self.panels[&ModuleKey::Market].clone(),
                                state: self.market_state.clone(),
                                inventory_digest: digest(&self.market_data),
                                data: self.market_data.clone(),
                            });
                        }
                    }
                }
                Err(_) => {
                    self.error = Some("Original Market scoped read unavailable".into());
                }
            },
            ModuleKey::Chart => {}
        }
    }
    fn notice(&mut self, module: ModuleKey, name: &str, value: Value) {
        match module {
            ModuleKey::Agent => {
                let scope = self.agent.scope().clone();
                let event = match name {
                    "agent.conversation_changed" if value["workspaceId"] == scope.workspace_id => {
                        value["conversationId"].as_str().map(|id| {
                            agent::Event::ConversationChanged {
                                workspace_id: scope.workspace_id.clone(),
                                conversation_id: id.to_owned(),
                            }
                        })
                    }
                    "agent.bots_changed" if value["workspaceId"] == scope.workspace_id => {
                        Some(agent::Event::BotsChanged {
                            workspace_id: scope.workspace_id.clone(),
                        })
                    }
                    "agent.settings_changed" => Some(agent::Event::SettingsChanged),
                    _ => None,
                };
                if let Some(event) = event {
                    self.agent.notify(&scope, event);
                }
            }
            ModuleKey::Quant => {
                self.quant.module_event(&self.quant.scope().clone(), name);
            }
            ModuleKey::Developer => {
                let scope = self.developer.scope().clone();
                if name == "developer.projects_changed" {
                    self.developer.projects_changed(&scope);
                } else if name == "developer.document_changed" {
                    if let Ok(event) = serde_json::from_value::<developer::DocumentChanged>(value) {
                        self.developer.document_changed(&scope, event);
                    }
                }
            }
            _ => {}
        }
    }
    fn drain(&mut self) {
        let mut events = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(event) = worker.rx.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                Event::Ready { session } => {
                    self.ready = true;
                    let identity = &self.binding.modules[&ModuleKey::Chart];
                    let pb = PanelBinding {
                        workspace_id: self.binding.info.workspace_id.clone(),
                        panel_id: self.panels[&ModuleKey::Chart].clone(),
                        host_boot: self.binding.boot.clone(),
                        presentation: session.clone(),
                        module_generation: format!("{}-{}", identity.pid, identity.digest),
                        owner_generation: format!("native-product-{}", self.binding.generation),
                    };
                    self.chart_participant =
                        PanelState::parse(self.baseline[&ModuleKey::Chart].clone())
                            .ok()
                            .zip(WorkspaceRevision::parse(Some(&self.binding.info.revision)).ok())
                            .and_then(|(p, r)| ChartPanelParticipant::new(pb, p, r).ok());
                    if self.chart_participant.is_none() {
                        self.retire_scope("Original shared Chart participant scope invalid".into());
                        continue;
                    }
                    self.chart_controls = Controls::new(
                        &self.endpoint.chart_origin(),
                        &self.binding.info.workspace_id,
                        &self.chart_request.chart_id,
                        &session,
                    )
                    .ok();
                    if let Some(worker) = &self.worker {
                        self.chart = Some(Canvas::new_product(
                            self.endpoint.clone(),
                            self.chart_request.clone(),
                            session,
                            worker.alive.clone(),
                        ));
                    }
                    self.submit(
                        ModuleKey::Market,
                        1,
                        Operation::Action {
                            cap: "market.read_source".into(),
                            body: json!({"view":"list"}),
                        },
                    );
                    self.submit(
                        ModuleKey::Market,
                        2,
                        Operation::Action {
                            cap: "market.read_watchlist".into(),
                            body: json!({"view":"list","includeQuotes":false,"limit":40}),
                        },
                    );
                }
                Event::Reply {
                    module,
                    id,
                    generation,
                    result,
                } if generation == self.binding.generation
                    && self.pending.contains(&(module, id)) =>
                {
                    self.reply(module, id, result)
                }
                Event::HostSettingReply {
                    id,
                    generation,
                    result,
                } if generation == self.binding.generation => self.appearance_reply(id, result),
                Event::HostSettingsChanged => self.appearance.dirty = true,
                Event::DeveloperHandoffReply {
                    id,
                    generation,
                    result,
                } if generation == self.binding.generation
                    && self.developer_handoffs.contains(&id) =>
                {
                    self.reply_developer_handoff(id, result)
                }
                Event::Notice {
                    module,
                    name,
                    value,
                } if self.ready => self.notice(module, &name, value),
                Event::SaveReceipt { finish, result } if finish && self.discard_sent => {
                    self.discard_receipt(result)
                }
                Event::SaveReceipt { finish, result } => self.save_receipt(finish, result),
                Event::Retired(error) => self.retire_scope(error),
                _ => {}
            }
        }
    }
    fn advance_discard(&mut self) {
        if !self.discard_requested
            || self.discard_sent
            || self.discard_complete
            || (!self.pending.is_empty() || !self.developer_handoffs.is_empty())
            || !self.appearance.pending.is_empty()
            || self.agent.busy()
        {
            return;
        }
        let Some(t) = self.save_terminal.as_ref() else {
            return;
        };
        let payload = json!({"discard":true,"ticket":t.ticket,"revision":t.revision});
        if self.worker.as_ref().is_some_and(|w| w.save(true, payload)) {
            self.discard_sent = true;
        } else {
            self.discard_receipt(Err(unavailable("Original discard request not sent")));
        }
    }
    fn discard_receipt(&mut self, result: Result<Value, Value>) {
        self.discard_sent = false;
        self.discard_requested = false;
        let Some(t) = self.save_terminal.as_mut() else {
            return;
        };
        let verified = result.ok().filter(|v| {
            v["status"] == "discarded"
                && v["workspaceId"] == self.binding.info.workspace_id
                && v["snapshotId"] == self.binding.info.snapshot_id
                && v["revision"].as_str() == t.revision.as_deref()
        });
        let ticket = verified
            .as_ref()
            .and_then(|v| v["reopenTicket"].as_str())
            .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()));
        t.ticket = ticket.map(str::to_owned);
        if t.ticket.is_some() {
            t.message="Original discarded Chart edit and restored exact saved rows; opening fresh workspace.".into();
            self.discard_complete = true;
            self.reopen_requested = true;
        } else {
            t.message =
                "Original discard outcome unavailable. Inspect saved workspace before any retry."
                    .into();
        }
    }
    fn retire_scope(&mut self, error: String) {
        self.ready = false;
        self.appearance.pending.clear();
        self.appearance.global = None;
        self.appearance.workspace = None;
        self.appearance.dirty = false;
        self.appearance.error = Some("Original appearance scope retired".into());
        if self.discard_requested || self.discard_sent {
            self.discard_receipt(Err(unavailable(
                "Original discard window retired; inspect original state",
            )));
        }
        if self.save_flow.is_some() {
            self.save_terminal=Some(SaveTerminal{message:"Workspace save receipt unavailable; inspect original persisted state and module effects; no retry".into(),revision:None,ticket:None});
            self.save_flow = None;
        }
        let retirement = self.indicator_editor.retire_owner();
        self.indicator_editor.inherit_retirement(retirement);
        self.chart_controls = None;
        self.chart = None;
        self.market = None;
        self.worker = None;
        self.error = Some(error);
        // A queued command may or may not have crossed the original Host.
        // Retiring never fabricates not_started, receipt or automatic replay.
        let handoffs = std::mem::take(&mut self.developer_handoffs);
        for id in handoffs {
            self.reply_developer_handoff(
                id,
                Err(unavailable(
                    "Original Developer read scope retired; receipt unavailable",
                )),
            );
        }
        let pending = std::mem::take(&mut self.pending);
        for (module, id) in pending {
            self.reply(module,id,Err(json!({"code":"connection_lost","message":"Original operation receipt unavailable after window retirement; verify actual state before retry","execution":"unknown","effects":"may_have_occurred"})));
        }
    }
    fn observe_chart(&mut self) {
        let (Some(canvas), Some(participant)) = (&mut self.chart, &mut self.chart_participant)
        else {
            return;
        };
        canvas.drain();
        let epoch = u64::from(canvas.generation);
        let id = self.chart_request.chart_id.as_str();
        if epoch == 0 {
            return;
        }
        if epoch != self.chart_epoch {
            if self.chart_epoch != 0 {
                let retirement = self.indicator_editor.retire_owner();
                self.indicator_editor.inherit_retirement(retirement);
            }
            if participant.open(id, epoch).is_err() {
                return;
            }
            self.chart_epoch = epoch;
        }
        if canvas.error.is_some() || !canvas.loaded() || canvas.presentation_pending() {
            let _ = participant.disconnected(id, epoch);
            if canvas.error.is_some() && self.indicator_editor.blocked() {
                let retirement = self.indicator_editor.retire_owner();
                self.indicator_editor.inherit_retirement(retirement);
            }
            return;
        }
        if let Some(response) = self.chart_controls.as_mut().and_then(|c| c.poll()) {
            if matches!(
                response.action,
                Action::ReadIndicatorCatalog(_) | Action::CommitIndicator(_)
            ) {
                self.indicator_editor.receive(&response);
            } else if let Some(intent) = self.chart_inflight.take() {
                let _ = participant.acknowledge(
                    &intent,
                    &response.action,
                    response.result.as_ref().map_err(String::as_str),
                    response.http_status,
                );
            }
        }
        let _ = participant.observe(id, epoch, canvas.product_feed());
        self.indicator_editor.observe(canvas.product_feed());
    }
    fn chart_event(&mut self, event: EditorEvent) -> Result<(), String> {
        if self.indicator_editor.capture_blocked()
            || self.chart_controls.as_ref().is_some_and(|c| c.pending)
        {
            return Err("Settle the original indicator edit before drawing changes".into());
        }
        let c = self.chart.as_ref().ok_or("Chart unavailable")?;
        let feed = c.product_feed();
        let p = self
            .chart_participant
            .as_mut()
            .ok_or("Chart participant unavailable")?;
        let id = &self.chart_request.chart_id;
        let epoch = self.chart_epoch;
        match event {
            EditorEvent::Review(DrawingReview::Stored(d)) if d.points.is_some() => {
                p.stage_stored(epoch, feed, d).map_err(str::to_owned)?;
            }
            EditorEvent::Confirm(DrawingReview::Stored(d)) if d.points.is_some() => {
                let controls = self
                    .chart_controls
                    .as_mut()
                    .ok_or("No original authenticated Chart controls")?;
                let intent = p
                    .editor_view(id, epoch, feed)
                    .map_err(str::to_owned)?
                    .pending
                    .filter(|i| !i.sent && i.intent.review() == &DrawingReview::Stored(d))
                    .ok_or("Review changed")?
                    .intent
                    .clone();
                let action = p
                    .confirm_dispatch(&intent, feed, None)
                    .map_err(str::to_owned)?;
                if !matches!(action, Action::UpdateDrawingAnchors { .. })
                    || !controls.send(action.clone())
                {
                    let _ = p.acknowledge(
                        &intent,
                        &action,
                        Err("Original transport unavailable"),
                        None,
                    );
                    return Err("Chart outcome unresolved; no retry".into());
                }
                self.chart_inflight = Some(intent);
            }
            EditorEvent::CancelStored | EditorEvent::StopTrackingStored => {
                let intent = p
                    .editor_view(id, epoch, feed)
                    .map_err(str::to_owned)?
                    .pending
                    .ok_or("No matching review")?
                    .intent
                    .clone();
                if matches!(event, EditorEvent::CancelStored) {
                    p.cancel_review(&intent)
                } else {
                    p.stop_tracking(&intent)
                }
                .map_err(str::to_owned)?;
            }
            EditorEvent::Error(e) => return Err(e),
            _ => {
                return Err(
                    "Only reviewed existing anchors are selected in this disposable product".into(),
                );
            }
        }
        Ok(())
    }
    fn can_save(&self) -> bool {
        !self.indicator_editor.capture_blocked()
            && !self.chart_controls.as_ref().is_some_and(|c| c.pending)
            && self.ready
            && self
                .worker
                .as_ref()
                .is_some_and(|w| w.alive.load(std::sync::atomic::Ordering::Acquire))
            && self.save_flow.is_none()
            && self.save_terminal.is_none()
            && self.pending.is_empty()
            && self.developer_handoffs.is_empty()
            && self.appearance.pending.is_empty()
            && !self.agent.busy()
            && !self.developer.state().busy
            && matches!(
                self.quant.prepare_leave("save"),
                quant::LeaveDecision::Allow
            )
            && self.market.is_some()
            && self
                .chart_participant
                .as_ref()
                .is_some_and(|p| p.settle() == Settle::Ready)
    }
    fn start_save(&mut self, grid: Value, active: String) -> Result<(), String> {
        if !self.can_save() {
            return Err("Wait for actual mounted participants to settle".into());
        }
        let participant = self
            .chart_participant
            .as_mut()
            .ok_or("No live shared Chart participant")?;
        let op = SaveOperation {
            id: format!("native-save-{}", uuid::Uuid::new_v4().simple()),
            binding: participant.binding().clone(),
            expected_workspace_revision: participant.workspace_revision().clone(),
        };
        let prepared = participant.prepare_save(op).map_err(str::to_owned)?;
        if let Err(e) = self
            .developer
            .begin_prepare_save(prepared.operation().id.clone())
        {
            let _ = participant.cancel_save(&prepared);
            return Err(e);
        }
        self.save_flow = Some(SaveFlow {
            stage: SaveStage::Preparing,
            prepared,
            grid,
            active,
            proposal: None,
            intermediate: None,
        });
        Ok(())
    }
    fn save_failure(&mut self, message: String, flow: SaveFlow) {
        if self.developer.state().prepared.is_some() {
            let _ = self.developer.finish_workspace_save(
                &self.developer.scope().clone(),
                &flow.prepared.operation().id,
                false,
            );
        }
        if let Some(p) = &mut self.chart_participant {
            let _ = p.cancel_save(&flow.prepared);
        }
        self.save_terminal = Some(SaveTerminal {
            message,
            revision: None,
            ticket: None,
        });
    }
    fn advance_save(&mut self) {
        let Some(mut flow) = self.save_flow.take() else {
            return;
        };
        match flow.stage {
            SaveStage::Preparing => {
                let state = self.developer.state();
                if let Some(dev) = state.prepared {
                    if dev.submission_id != flow.prepared.operation().id
                        || dev.scope != *self.developer.scope()
                    {
                        self.save_failure(
                            "Foreign original Developer preparation refused".into(),
                            flow,
                        );
                        return;
                    }
                    if self.indicator_editor.capture_blocked() {
                        self.save_failure(
                            "Original Chart indicator edit did not settle before capture".into(),
                            flow,
                        );
                        return;
                    }
                    let chart = match self
                        .chart_participant
                        .as_ref()
                        .and_then(|p| p.capture(&flow.prepared).ok())
                    {
                        Some(p) => p.value().clone(),
                        None => {
                            self.save_failure(
                                "Shared Chart observation changed before save; no snapshot written"
                                    .into(),
                                flow,
                            );
                            return;
                        }
                    };
                    let states = json!({
                        "chart":chart,"market":self.market.as_ref().map(|m|m.state.clone()),
                        "quant":self.quant.capture_state(),"agent":self.agent.capture_state(),"developer":dev.state
                    });
                    let body = json!({"submission":flow.prepared.operation().id,"snapshot":self.binding.info.snapshot_id,
                        "revision":self.binding.info.revision,"grid":flow.grid,"activePanel":flow.active,"states":states,
                        "chartCapture":{"sequence":flow.prepared.sequence(),"digest":flow.prepared.digest()}});
                    if !self
                        .worker
                        .as_ref()
                        .is_some_and(|w| w.save(false, body.clone()))
                    {
                        self.save_failure(
                            "Original save not sent; prepared source writes remain".into(),
                            flow,
                        );
                        return;
                    }
                    flow.proposal = Some(body);
                    flow.stage = SaveStage::Writing;
                } else if !state.busy
                    && let Some(error) = state.error
                {
                    self.save_failure(
                        format!("Developer prepare failed; no workspace save: {error}"),
                        flow,
                    );
                    return;
                }
            }
            SaveStage::DeveloperPost => {
                let state = self.developer.state();
                if !state.busy
                    && self.pending.is_empty()
                    && self.developer_handoffs.is_empty()
                    && self.appearance.pending.is_empty()
                {
                    let Some(receipt) = &flow.intermediate else {
                        self.save_failure("Missing original saved receipt".into(), flow);
                        return;
                    };
                    // Only actual completed original callback, not a synthetic
                    // participant success. Any source failure requests rollback.
                    let body = json!({"submission":flow.prepared.operation().id,"revision":receipt["revision"],"accepted":state.error.is_none()});
                    if !self.worker.as_ref().is_some_and(|w| w.save(true, body)) {
                        self.save_failure(
                            "Original post-save result uncertain; do not retry".into(),
                            flow,
                        );
                        return;
                    }
                    flow.stage = SaveStage::Finishing;
                }
            }
            _ => {}
        }
        self.save_flow = Some(flow);
    }
    fn save_receipt(&mut self, finish: bool, result: Result<Value, Value>) {
        let Some(mut flow) = self.save_flow.take() else {
            return;
        };
        if (finish && flow.stage != SaveStage::Finishing)
            || (!finish && flow.stage != SaveStage::Writing)
        {
            self.save_failure(
                "Foreign workspace save reply; inspect original state".into(),
                flow,
            );
            return;
        }
        let v = match result {
            Ok(v) => v,
            Err(e) => {
                self.save_failure(format!("Workspace save not confirmed: {}. Prepared source writes remain; inspect original state.",error_field(&e,"message","unavailable")),flow);
                return;
            }
        };
        if v["submission"] != flow.prepared.operation().id
            || v["snapshotId"] != self.binding.info.snapshot_id
            || v["workspaceId"] != self.binding.info.workspace_id
        {
            self.save_failure(
                "Foreign workspace save receipt; inspect original state".into(),
                flow,
            );
            return;
        }
        let rev = v["revision"].as_str().unwrap_or("").to_owned();
        if v["status"] == "partial_rollback"
            && rev == self.binding.info.revision
            && v["failedRevision"]
                .as_str()
                .is_some_and(|x| x != rev && WorkspaceRevision::parse(Some(x)).is_ok())
            && v["chartSavedRevision"].as_u64()
                == flow.prepared.state().revision(&self.chart_request.chart_id)
            && v["reopenTicket"].is_null()
        {
            if !finish && self.developer.state().prepared.is_some() {
                let _ = self.developer.finish_workspace_save(
                    &self.developer.scope().clone(),
                    &flow.prepared.operation().id,
                    false,
                );
            }
            if let Some(p) = &mut self.chart_participant {
                let _ = p.cancel_save(&flow.prepared);
            }
            self.save_terminal=Some(SaveTerminal{message:"Partial save: original workspace snapshot restored; Chart saved and committed Developer source effects remain. Inspect original state; no automatic reopen or retry.".into(),revision:Some(rev),ticket:None});
            return;
        }
        if let Some(ticket) = v["reopenTicket"]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            if v["status"] == "rolled_back" && rev == self.binding.info.revision {
                if !finish && self.developer.state().prepared.is_some() {
                    let _ = self.developer.finish_workspace_save(
                        &self.developer.scope().clone(),
                        &flow.prepared.operation().id,
                        false,
                    );
                }
                if let Some(p) = &mut self.chart_participant {
                    let _ = p.cancel_save(&flow.prepared);
                }
                self.save_terminal=Some(SaveTerminal{message:if self.chart_participant.as_ref().is_some_and(|p|p.dirty()) {"Workspace save rolled back. Dirty Chart edit retained; reopening saved workspace explicitly discards that edit. Committed source changes remain."} else {"Workspace save rolled back. Original snapshot restored; committed source changes remain."}.into(),revision:Some(rev),ticket:Some(ticket.into())});
                return;
            }
        }
        let expected = flow.proposal.as_ref();
        let capture_ok = expected.is_some_and(|p| p["chartCapture"] == v["chartCapture"]);
        let panels_ok = v["workspace"]["panels"].as_array().is_some_and(|ps| {
            ps.len() == 5
                && ps.iter().all(|p| {
                    let kind = p["kind"]
                        .as_str()
                        .unwrap_or("")
                        .trim_start_matches("module:");
                    expected.is_some_and(|e| e["states"].get(kind) == p["state"].get("state"))
                })
        });
        let r = WorkspaceRevision::parse(Some(&rev));
        if !capture_ok || !panels_ok || r.is_err() || rev == self.binding.info.revision {
            self.save_failure(
                "Invalid independently persisted capture receipt; inspect original state".into(),
                flow,
            );
            return;
        }
        if !finish && v["status"] == "awaiting_post_saved" {
            let scope = self.developer.scope().clone();
            let op = &flow.prepared.operation().id;
            let result = self
                .developer
                .finish_workspace_save(&scope, op, true)
                .and_then(|_| self.developer.workspace_on_saved(&scope, op));
            flow.intermediate = Some(v);
            if let Err(e) = result {
                let body = json!({"submission":op,"revision":rev,"accepted":false});
                if self.worker.as_ref().is_some_and(|w| w.save(true, body)) {
                    flow.stage = SaveStage::Finishing;
                } else {
                    self.save_failure(
                        format!(
                            "Original Developer post-save failed; rollback receipt unknown: {e}"
                        ),
                        flow,
                    );
                    return;
                }
            } else {
                flow.stage = SaveStage::DeveloperPost;
            }
            self.save_flow = Some(flow);
            return;
        }
        if finish
            && v["status"] == "saved"
            && flow
                .intermediate
                .as_ref()
                .is_some_and(|x| x["revision"] == v["revision"] && x["workspace"] == v["workspace"])
        {
            let receipt = VerifiedCommitReceipt {
                operation: flow.prepared.operation().clone(),
                capture_sequence: flow.prepared.sequence(),
                panel_digest: flow.prepared.digest().to_owned(),
                persisted_panel_state: flow.prepared.state().value().clone(),
                workspace_revision: r.unwrap(),
            };
            if self
                .chart_participant
                .as_mut()
                .is_none_or(|p| p.on_verified_saved(&flow.prepared, &receipt).is_err())
            {
                self.save_failure("Original snapshot saved but shared Chart local receipt no longer settles; reopen verified snapshot".into(),flow);
                return;
            }
            if let Some(ticket) = v["reopenTicket"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                self.save_terminal=Some(SaveTerminal{message:"Workspace saved. All five captured module states and original post-save callbacks verified.".into(),revision:Some(rev),ticket:Some(ticket.into())});
                return;
            }
        }
        self.save_failure(
            "Unexpected workspace save receipt; inspect original persisted state".into(),
            flow,
        );
    }
    fn unsaved(&self, grid: &Value) -> bool {
        self.indicator_editor.capture_blocked()
            || self.chart_participant.as_ref().is_some_and(|p| p.dirty())
            || grid != &self.baseline_grid
            || self.quant.capture_state() != self.baseline[&ModuleKey::Quant]
            || serde_json::to_value(self.agent.capture_state())
                .ok()
                .as_ref()
                != Some(&self.baseline[&ModuleKey::Agent])
            || self.developer.capture_state() != self.baseline[&ModuleKey::Developer]
            || self
                .market
                .as_ref()
                .is_some_and(|m| m.state != self.market_state)
    }
    fn can_depart(&self) -> bool {
        if self.indicator_editor.capture_blocked()
            || self.chart_controls.as_ref().is_some_and(|c| c.pending)
        {
            return false;
        }
        if self.save_flow.is_some() || self.discard_requested || self.discard_sent {
            return false;
        }
        if self.save_terminal.is_some() {
            return self.pending.is_empty()
                && self.developer_handoffs.is_empty()
                && self.appearance.pending.is_empty()
                && !self.agent.busy();
        }
        self.chart_inflight.is_none()
            && self
                .chart_participant
                .as_ref()
                .is_none_or(|p| p.settle() == Settle::Ready)
            && !self.agent.busy()
            && matches!(
                self.quant.prepare_leave("close"),
                quant::LeaveDecision::Allow
            )
            && matches!(self.developer.prepare_leave(), developer::Leave::Allow)
            && self.pending.is_empty()
            && self.developer_handoffs.is_empty()
            && self.appearance.pending.is_empty()
    }
}
impl ProductWorkspace {
    pub fn new(snapshot: String, ticket: String) -> Self {
        Self {
            snapshot,
            ticket: Some(ticket),
            mount: None,
            error: None,
            retired: false,
            leaving: false,
            review_save: false,
        }
    }
    pub fn prepare(&mut self, endpoint: Endpoint, w: &NativeWorkspace, catalog: &Catalog) {
        if self.retired {
            return;
        }
        if let Some(m) = &mut self.mount {
            m.rendered.clear();
            m.drain();
            m.observe_chart();
            if m.error.is_none()
                && !m
                    .binding
                    .matches_catalog(&catalog.boot_id, &catalog.modules)
            {
                m.retire_scope(
                    "Original native product worker generation changed · reopen workspace".into(),
                );
            }
            if m.discard_complete {
                self.leaving = true;
            }
            if self.leaving
                && m.pending.is_empty()
                && m.developer_handoffs.is_empty()
                && m.appearance.pending.is_empty()
                && !m.agent.busy()
            {
                let retirement = m.indicator_editor.retire_owner();
                m.indicator_editor.inherit_retirement(retirement);
                m.worker = None;
                m.chart = None;
                self.retired = true;
            }
            return;
        }
        match Mount::new(endpoint, w, catalog) {
            Ok(m) => self.mount = Some(m),
            Err(e) => self.error = Some(e),
        }
    }
    pub fn save_ui(
        &mut self,
        ui: &mut egui::Ui,
        grid: Option<Value>,
        active: Option<String>,
    ) -> bool {
        let Some(m) = &mut self.mount else {
            return false;
        };
        if self.retired && !m.reopen_requested {
            ui.label("Original native product scope retired; no save");
            return true;
        }
        if let Some(terminal) = &m.save_terminal {
            ui.heading(&terminal.message);
            ui.label("The old mount is frozen. Reopen from the original saved snapshot or explicitly leave.");
            if ui
                .add_enabled(
                    terminal.ticket.is_some()
                        && !self.leaving
                        && !m.discard_requested
                        && !m.discard_sent,
                    egui::Button::new(if terminal.message.contains("Dirty Chart edit retained") {
                        "Discard Chart edit and reopen saved workspace"
                    } else {
                        "Reopen saved workspace"
                    }),
                )
                .clicked()
            {
                if terminal.message.contains("Dirty Chart edit retained") {
                    m.discard_requested = true;
                } else {
                    m.reopen_requested = true;
                    self.leaving = true;
                }
                m.agent.leave();
                m.requests();
            }
            if m.discard_requested || m.discard_sent {
                ui.spinner();
                ui.label(
                    "Waiting for original explicit close and saved rows; no new window admission",
                );
            } else if self.leaving {
                ui.spinner();
                ui.label("Retiring original native window before fresh mount");
            }
            return true;
        }
        if let Some(flow) = &m.save_flow {
            ui.spinner();
            ui.label(match flow.stage {
                SaveStage::Preparing => {
                    "Preparing real Developer documents/checkpoint and shared Chart"
                }
                SaveStage::Writing => "Saving exact original captured workspace and Chart onSaved",
                SaveStage::DeveloperPost => "Settling actual Developer onSaved",
                SaveStage::Finishing => "Verifying final original save/rollback receipt",
            });
            return true;
        }
        if ui
            .add_enabled(
                m.can_save() && grid.is_some() && active.is_some(),
                egui::Button::new("Review workspace save"),
            )
            .clicked()
        {
            self.review_save = true;
        }
        if self.review_save {
            ui.label("Capture displayed five modules, flush original Developer files and checkpoint, save exact original snapshot, then actual post-save callbacks. Committed source saves are not rolled back.");
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(m.can_save(), egui::Button::new("Confirm workspace save"))
                    .clicked()
                {
                    if let (Some(grid), Some(active)) = (grid, active) {
                        if let Err(e) = m.start_save(grid, active) {
                            m.save_terminal = Some(SaveTerminal {
                                message: e,
                                revision: None,
                                ticket: None,
                            });
                        }
                    }
                    self.review_save = false;
                }
                if ui.button("Cancel").clicked() {
                    self.review_save = false;
                }
            });
        }
        m.save_flow.is_some() || m.save_terminal.is_some()
    }
    pub fn discarding(&self) -> bool {
        self.mount.as_ref().is_some_and(|m| m.discard_sent)
    }
    pub fn poll_discard(&mut self) {
        if let Some(m) = &mut self.mount {
            if m.discard_sent {
                if let Some(w) = &m.worker {
                    w.presented();
                }
                m.drain();
                if m.discard_complete {
                    self.leaving = true;
                    m.worker = None;
                    m.chart = None;
                    self.retired = true;
                } else if m.worker.is_none() {
                    m.discard_receipt(Err(unavailable("Original window retired during discard")));
                    self.retired = true;
                }
            }
        }
    }
    pub fn holds_save(&self) -> bool {
        self.mount
            .as_ref()
            .is_some_and(|m| m.save_flow.is_some() || m.save_terminal.is_some())
    }
    pub fn take_reopen(&mut self, catalog: &Catalog) -> Option<(crate::model::SavedInfo, String)> {
        if !self.retired {
            return None;
        }
        let m = self.mount.as_mut()?;
        if !m.reopen_requested {
            return None;
        }
        let terminal = m.save_terminal.as_mut()?;
        let info = catalog
            .workspaces
            .saved
            .iter()
            .find(|x| {
                x.snapshot_id == self.snapshot && Some(&x.revision) == terminal.revision.as_ref()
            })?
            .clone();
        if catalog
            .open
            .iter()
            .any(|x| x.workspace_id == info.workspace_id && x.has_window)
        {
            return None;
        }
        Some((info, terminal.ticket.take()?))
    }
    pub fn panel(&mut self, ui: &mut egui::Ui, panel: &PanelInfo, active: bool) -> bool {
        if self.retired {
            ui.label("Original native product scope retired");
            return true;
        }
        if self.leaving {
            ui.spinner();
            ui.label("Leaving actual native workspace; settling original presence");
            return true;
        }
        if let Some(m) = &mut self.mount {
            return m.render(ui, panel, active);
        }
        ui.label(
            self.error
                .as_deref()
                .unwrap_or("Preparing original native module mounts"),
        );
        true
    }
    /// Called only AFTER a real eframe frame painted all actual native module
    /// controllers / Chart and unchanged Market compatibility panes.
    pub fn presented(&mut self, grid: Value) {
        if self.retired {
            return;
        }
        let Some(m) = &mut self.mount else {
            return;
        };
        if m.error.is_some() {
            return;
        }
        if m.save_flow.is_some() || m.save_terminal.is_some() {
            if let Some(worker) = &m.worker {
                worker.presented();
                m.requests();
            }
            m.advance_save();
            m.advance_discard();
            return;
        }
        if self.leaving {
            if let Some(worker) = &m.worker {
                worker.presented();
                m.requests();
            }
            return;
        }
        if m.rendered.len() != 5 {
            if m.worker.is_some() {
                let retirement = m.indicator_editor.retire_owner();
                m.indicator_editor.inherit_retirement(retirement);
                self.retired = true;
                m.worker = None;
            }
            return;
        }
        let unsaved = m.unsaved(&grid);
        if let Some(worker) = &m.worker {
            worker.presented();
            if m.ready && m.last_unsaved != unsaved {
                worker.shown(unsaved);
                m.last_unsaved = unsaved;
            }
            m.requests();
        } else if let Some(ticket) = self.ticket.take() {
            m.last_unsaved = unsaved;
            m.worker = Some(Worker::start(
                m.endpoint.clone(),
                m.binding.clone(),
                ticket,
                unsaved,
            ));
        }
    }
    pub fn effective_theme(&self) -> Option<Theme> {
        let m = self.mount.as_ref()?;
        if self.retired || !m.ready || m.appearance.dirty || !m.appearance.pending.is_empty() {
            return None;
        }
        m.appearance.workspace.as_ref().map(|v| v.theme)
    }
    pub fn host_appearance_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Original Host appearance");
        let Some(m) = self.mount.as_mut() else {
            ui.label("Waiting for original workspace");
            return;
        };
        if self.retired || !m.ready {
            ui.label("Original workspace settings unavailable");
            return;
        }
        let pending = !m.appearance.pending.is_empty() || m.appearance.dirty;
        if pending {
            ui.label("Waiting for original settings receipt");
        }
        if let Some(message) = &m.appearance.error {
            ui.colored_label(egui::Color32::LIGHT_RED, message);
        }
        if let Some(v) = &m.appearance.global {
            ui.label(format!("Global theme: {:?} ({})", v.theme, v.source));
        }
        if let Some(v) = &m.appearance.workspace {
            ui.label(format!("Workspace theme: {:?} ({})", v.theme, v.source));
        }
        let enabled =
            !pending && m.save_flow.is_none() && m.save_terminal.is_none() && !self.leaving;
        let mut selected = None;
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Global Dark").clicked() {
                    selected = Some(HostSettingOperation::WriteGlobal(false));
                }
                if ui.button("Global Light").clicked() {
                    selected = Some(HostSettingOperation::WriteGlobal(true));
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Workspace Dark").clicked() {
                    selected = Some(HostSettingOperation::WriteWorkspace(false));
                }
                if ui.button("Workspace Light").clicked() {
                    selected = Some(HostSettingOperation::WriteWorkspace(true));
                }
            });
            if ui.button("Follow global").clicked() {
                selected = Some(HostSettingOperation::ResetWorkspace);
            }
            if ui.button("Read Host theme").clicked() {
                m.appearance.dirty = true;
                m.appearance.error = None;
            }
        });
        if let Some(operation) = selected {
            m.appearance.error = None;
            m.issue_appearance(operation);
        }
        ui.label("Applied only after verified original Host receipt.");
    }
    pub fn can_depart(&self) -> bool {
        self.mount.as_ref().is_none_or(|m| m.can_depart())
    }
    pub fn leaving(&self) -> bool {
        self.leaving
    }
    pub fn departed(&self) -> bool {
        self.retired
    }
    pub fn actual_owner(&self) -> bool {
        !self.retired
            && self.mount.as_ref().is_some_and(|m| {
                m.ready
                    && m.worker
                        .as_ref()
                        .is_some_and(|w| w.alive.load(std::sync::atomic::Ordering::Acquire))
            })
    }
    pub fn started(&self) -> bool {
        self.mount.as_ref().is_some_and(|m| m.worker.is_some())
    }
    pub fn begin_departure(&mut self) {
        if !self.can_depart() {
            return;
        }
        if let Some(m) = &mut self.mount {
            if m.ready {
                self.leaving = true;
                m.agent.leave();
                m.requests();
                return;
            }
        }
        self.retire();
    }
    pub fn retire(&mut self) {
        self.retired = true;
        if let Some(m) = &mut self.mount {
            let retirement = m.indicator_editor.retire_owner();
            m.indicator_editor.inherit_retirement(retirement);
            m.chart = None;
            m.worker = None;
        }
    }
}
