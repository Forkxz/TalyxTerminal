//! Actual main Dock product mounts. The independent plugin crates own
//! UI/domain/model state; Shell owns exact authorized window transport,
//! true mounted inventory and outer lifecycle. No plugin reducer copied.
use crate::{
    bridge::fixture_editor::{MarketReady, digest, market_state},
    bridge::{
        Endpoint,
        product::{Binding, Event, ModuleKey, Operation, Request, Worker, unavailable},
    },
    chart_canvas::{Canvas, CanvasRequest},
    fixture_workspace::show_market_panel,
    model::{Catalog, NativeWorkspace, PanelInfo},
};
use eframe::egui;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use talyx_agent_native as agent;
use talyx_chart_native::panel_participant::PanelState;
use talyx_developer_native as developer;
use talyx_quant_native as quant;

pub struct ProductWorkspace {
    pub snapshot: String,
    ticket: Option<String>,
    mount: Option<Mount>,
    pub error: Option<String>,
    retired: bool,
    leaving: bool,
}
struct Mount {
    endpoint: Endpoint,
    binding: Binding,
    panels: BTreeMap<ModuleKey, String>,
    baseline: BTreeMap<ModuleKey, Value>,
    baseline_grid: Value,
    chart_request: CanvasRequest,
    chart: Option<Canvas>,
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
    error: Option<String>,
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
                    c.ui(ui);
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
    fn requests(&mut self) {
        if !self.ready {
            return;
        }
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
                Event::Notice {
                    module,
                    name,
                    value,
                } if self.ready => self.notice(module, &name, value),
                Event::Retired(error) => self.retire_scope(error),
                _ => {}
            }
        }
    }
    fn retire_scope(&mut self, error: String) {
        self.ready = false;
        self.chart = None;
        self.market = None;
        self.worker = None;
        self.error = Some(error);
        // A queued command may or may not have crossed the original Host.
        // Retiring never fabricates not_started, receipt or automatic replay.
        let pending = std::mem::take(&mut self.pending);
        for (module, id) in pending {
            self.reply(module,id,Err(json!({"code":"connection_lost","message":"Original operation receipt unavailable after window retirement; verify actual state before retry","execution":"unknown","effects":"may_have_occurred"})));
        }
    }
    fn unsaved(&self, grid: &Value) -> bool {
        grid != &self.baseline_grid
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
        !self.agent.busy()
            && matches!(
                self.quant.prepare_leave("close"),
                quant::LeaveDecision::Allow
            )
            && matches!(self.developer.prepare_leave(), developer::Leave::Allow)
            && self.pending.is_empty()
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
        }
    }
    pub fn prepare(&mut self, endpoint: Endpoint, w: &NativeWorkspace, catalog: &Catalog) {
        if self.retired {
            return;
        }
        if let Some(m) = &mut self.mount {
            m.rendered.clear();
            m.drain();
            if m.error.is_none()
                && !m
                    .binding
                    .matches_catalog(&catalog.boot_id, &catalog.modules)
            {
                m.retire_scope(
                    "Original native product worker generation changed · reopen workspace".into(),
                );
            }
            if self.leaving && m.pending.is_empty() && !m.agent.busy() {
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
        if self.leaving {
            if let Some(worker) = &m.worker {
                worker.presented();
                m.requests();
            }
            return;
        }
        if m.rendered.len() != 5 {
            if m.worker.is_some() {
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
            m.chart = None;
            m.worker = None;
        }
    }
}
