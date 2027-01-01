//! Native adapter registry. A mount is a local UI lifetime, NOT a registered Host window.
//! Only statically linked native adapters may inspect an existing official module process.
//! They are read-only until the module-specific flush/persist/rollback lifecycle is ported.
use crate::{
    bridge::{Endpoint, ModuleObservation, ModuleRead, ModuleSession},
    chart_canvas::{Canvas, CanvasRequest},
    model::{Module, PanelInfo, SavedInfo},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::mpsc,
    thread,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PanelKey {
    pub workspace: String,
    pub panel: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    ChartInventory,
}
impl Adapter {
    fn match_panel(p: &PanelInfo, m: &Module) -> Option<Self> {
        // Only a compiled-in adapter, exact manifest declaration and official provider.
        if m.source != "official"
            || p.module() != m.id
            || p.panel_type() != Some("chart.main")
            || !m.manifest.panels.contains_key("main")
        {
            return None;
        }
        Some(Self::ChartInventory)
    }
    fn read(self, scope: SavedInfo) -> ModuleRead {
        match self {
            Self::ChartInventory => ModuleRead {
                scope,
                module: "chart".into(),
                action: "read_chart".into(),
                body: json!({"view":"list"}),
            },
        }
    }
}

/// Read-only projection of the actual Electron Chart PanelState v1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelScope {
    Bound {
        revisions: BTreeMap<String, u64>,
        active: String,
    },
    LegacySingle,
    Unavailable(String),
}
impl PanelScope {
    fn parse(panel: &PanelInfo) -> Option<Self> {
        let envelope = &panel.opaque_state;
        let state = &envelope["state"];
        if state["version"].as_u64() != Some(1)
            || ["linkageVersion", "stateVersion"]
                .iter()
                .any(|key| envelope.get(*key).is_some_and(|v| v.as_u64() != Some(1)))
        {
            return None;
        }
        let charts = state["layout"]["charts"].as_array()?;
        let revisions = state["revisions"].as_object()?;
        if charts.is_empty() || charts.len() > 8 || charts.len() != revisions.len() {
            return None;
        }
        let mut exact = BTreeMap::new();
        for chart in charts {
            let id = chart.as_str().filter(|id| {
                (1..=160).contains(&id.len())
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })?;
            let rev = revisions.get(id)?.as_u64().filter(|r| *r < (1 << 53))?;
            if exact.insert(id.to_owned(), rev).is_some() {
                return None;
            }
        }
        let active = state["layout"]["active"].as_str()?;
        if !exact.contains_key(active) {
            return None;
        }
        Some(Self::Bound {
            revisions: exact,
            active: active.to_owned(),
        })
    }
    fn for_panel(panel: &PanelInfo, panels: &[PanelInfo]) -> Self {
        let chart_panels: Vec<_> = panels
            .iter()
            .filter(|p| p.module() == "chart" && p.panel_type() == Some("chart.main"))
            .collect();
        let invalid = || {
            Self::Unavailable(
                "Saved Chart panel scope is unavailable or ambiguous; no live canvas".into(),
            )
        };
        if !chart_panels.iter().any(|p| p.id == panel.id) {
            return invalid();
        }
        if chart_panels.len() == 1 && panel.opaque_state["state"].get("version").is_none() {
            // Existing old/single-panel snapshots may still inspect workspace inventory.
            // Never use this fallback in a workspace with multiple Chart panel declarations.
            if panels.iter().filter(|p| p.module() == "chart").count() == 1 {
                return Self::LegacySingle;
            }
        }
        let mut seen = HashSet::new();
        let mut own = None;
        for other in &chart_panels {
            let Some(parsed @ Self::Bound { .. }) = Self::parse(other) else {
                return invalid();
            };
            if let Self::Bound { revisions, .. } = &parsed {
                if revisions.keys().any(|id| !seen.insert(id.clone())) || seen.len() > 8 {
                    return invalid();
                }
            }
            if other.id == panel.id {
                own = Some(parsed);
            }
        }
        // Unknown Chart panel types cannot be treated as evidence of disjoint scope.
        if panels.iter().filter(|p| p.module() == "chart").count() != chart_panels.len() {
            return invalid();
        }
        own.unwrap_or_else(invalid)
    }
    pub fn expected_revision(&self, id: &str) -> Option<u64> {
        match self {
            Self::Bound { revisions, .. } => revisions.get(id).copied(),
            _ => None,
        }
    }
    pub fn can_open(&self, row: &ChartRow) -> bool {
        row.saved
            && match self {
                Self::Bound { .. } => self.expected_revision(&row.chart_id) == Some(row.revision),
                Self::LegacySingle => true,
                Self::Unavailable(_) => false,
            }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartRow {
    pub chart_id: String,
    pub symbol: String,
    pub timeframe: String,
    pub chart_type: String,
    pub revision: u64,
    pub saved: bool,
}
#[derive(Debug, Clone)]
pub struct ChartInventory {
    pub charts: Vec<ChartRow>,
    pub total: usize,
    pub observation: ModuleObservation,
    pub observed_at: chrono::DateTime<chrono::Local>,
}
impl ChartInventory {
    fn parse(mut observation: ModuleObservation, scope: &PanelScope) -> Result<Self, String> {
        if observation.data["view"] != "list" {
            return Err("Unexpected Chart inventory response".into());
        }
        let mut rows: Vec<ChartRow> = serde_json::from_value(observation.data["charts"].take())
            .map_err(|e| format!("Invalid Chart inventory: {e}"))?;
        if let PanelScope::Bound { revisions, active } = scope {
            // Only the IDs declared by this exact saved panel, active first.
            rows.retain(|row| revisions.contains_key(&row.chart_id));
            let mut seen = HashSet::new();
            if rows.iter().any(|row| !seen.insert(&row.chart_id)) {
                return Err("Duplicate Chart inventory identity".into());
            }
            rows.sort_by_key(|row| (row.chart_id != *active, row.chart_id.clone()));
        }
        let total = rows.len();
        // Do not retain unrelated module state or unbounded output in the UI.
        observation.data = Value::Null;
        Ok(Self {
            charts: rows.into_iter().take(100).collect(),
            total,
            observation,
            observed_at: chrono::Local::now(),
        })
    }
}
#[derive(Debug, Clone)]
pub enum Status {
    Ready,
    Loading,
    Read(ChartInventory),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Instance {
    pub adapter: Adapter,
    pub mount: u64,
    pub status: Status,
    pub panel_scope: PanelScope,
    scope: SavedInfo,
    request: u64,
    pid: Option<u32>,
    digest: String,
    available: bool,
}

#[derive(Debug, Clone)]
pub struct ReadTicket {
    pub key: PanelKey,
    pub mount: u64,
    pub request: u64,
    pub read: ModuleRead,
}
pub struct ReadReply {
    pub ticket: ReadTicket,
    pub result: Result<ModuleObservation, String>,
}

#[derive(Default)]
pub struct Registry {
    mounts: HashMap<PanelKey, Instance>,
    canvases: HashMap<PanelKey, Canvas>,
    serial: u64,
    #[cfg(feature = "fixture-recorded-market")]
    fixture: Option<crate::recorded_fixture::FixtureConfig>,
}
impl Registry {
    #[cfg(feature = "fixture-recorded-market")]
    pub(crate) fn set_recorded_fixture(&mut self, fixture: crate::recorded_fixture::FixtureConfig) {
        self.fixture = Some(fixture);
    }
    /// Bind a visible saved panel to a real, declared adapter. No remote calls or writes at mount time.
    /// Scope changes, module generation changes and disposal invalidate stale replies.
    pub fn bind(
        &mut self,
        panel: &PanelInfo,
        panels: &[PanelInfo],
        scope: Option<&SavedInfo>,
        module: Option<&Module>,
    ) -> Option<PanelKey> {
        let scope = scope?;
        let module = module?;
        let adapter = Adapter::match_panel(panel, module)?;
        let key = PanelKey {
            workspace: scope.workspace_id.clone(),
            panel: panel.id.clone(),
        };
        let panel_scope = PanelScope::for_panel(panel, panels);
        let available = !matches!(&panel_scope, PanelScope::Unavailable(_))
            && module.enabled
            && module.state == "ready"
            && module.pid.is_some()
            && !module.digest.is_empty();
        let replace = self.mounts.get(&key).is_none_or(|i| {
            i.adapter != adapter
                || i.panel_scope != panel_scope
                || i.scope.snapshot_id != scope.snapshot_id
                || i.scope.revision != scope.revision
                || i.pid != module.pid
                || i.digest != module.digest
                || i.available != available
        });
        if replace {
            self.canvases.remove(&key);
            self.serial += 1;
            let status = if let PanelScope::Unavailable(reason) = &panel_scope {
                Status::Failed(reason.clone())
            } else if available {
                Status::Ready
            } else {
                Status::Failed(format!("Chart module is {}", module.state))
            };
            self.mounts.insert(
                key.clone(),
                Instance {
                    adapter,
                    mount: self.serial,
                    status,
                    panel_scope,
                    scope: scope.clone(),
                    request: 0,
                    pid: module.pid,
                    digest: module.digest.clone(),
                    available,
                },
            );
        }
        Some(key)
    }
    pub fn retain_visible(&mut self, visible: &HashSet<PanelKey>) {
        self.mounts.retain(|key, _| visible.contains(key));
        self.canvases.retain(|key, _| visible.contains(key));
    }
    pub fn dispose_all(&mut self) {
        self.mounts.clear();
        self.canvases.clear();
    }
    pub fn can_inspect(&self, key: &PanelKey) -> bool {
        self.mounts
            .get(key)
            .is_some_and(|i| i.available && !matches!(i.status, Status::Loading))
    }
    pub fn get(&self, key: &PanelKey) -> Option<&Instance> {
        self.mounts.get(key)
    }
    pub fn inspect(&mut self, key: &PanelKey) -> Option<ReadTicket> {
        self.canvases.remove(key);
        let i = self.mounts.get_mut(key)?;
        if matches!(i.status, Status::Loading) || !i.available {
            return None;
        }
        self.serial += 1;
        i.request = self.serial;
        // Old data is not left visible after a refresh starts or fails.
        i.status = Status::Loading;
        Some(ReadTicket {
            key: key.clone(),
            mount: i.mount,
            request: i.request,
            read: i.adapter.read(i.scope.clone()),
        })
    }
    pub fn accept(&mut self, reply: ReadReply) -> bool {
        let Some(i) = self.mounts.get_mut(&reply.ticket.key) else {
            return false;
        };
        if i.mount != reply.ticket.mount || i.request != reply.ticket.request {
            return false;
        }
        i.status = match reply.result {
            Ok(o) if o.module.pid != i.pid || o.module.digest != i.digest || o.host_restarted => {
                Status::Failed(
                    "Host/module generation changed. Refresh the Host catalog, then inspect again."
                        .into(),
                )
            }
            Ok(o) => match i.adapter {
                Adapter::ChartInventory => match ChartInventory::parse(o, &i.panel_scope) {
                    Ok(rows) => Status::Read(rows),
                    Err(e) => Status::Failed(e),
                },
            },
            Err(e) => Status::Failed(e),
        };
        true
    }
    pub fn start_canvas(
        &mut self,
        key: &PanelKey,
        chart_id: &str,
        endpoint: Endpoint,
    ) -> Result<(), String> {
        if self.canvases.contains_key(key) {
            return Err("Close this native canvas before opening another chart".into());
        }
        if self.other_canvas(key).is_some() {
            return Err("Close the other native canvas in this workspace first".into());
        }
        let i = self.mounts.get(key).ok_or("Adapter is no longer mounted")?;
        let Status::Read(result) = &i.status else {
            return Err("Inspect the Chart workspace first".into());
        };
        if result.observation.other_window || result.observation.unsaved {
            return Err("Another window is active; chart stream refused".into());
        }
        let row = result
            .charts
            .iter()
            .find(|r| r.chart_id == chart_id && i.panel_scope.can_open(r))
            .ok_or("Choose a saved chart at the verified panel revision")?;
        let request = CanvasRequest {
            scope: i.scope.clone(),
            chart_id: chart_id.into(),
            expected_revision: Some(row.revision),
            boot_id: result.observation.stamp.boot_id.clone(),
            pid: result
                .observation
                .module
                .pid
                .ok_or("Chart process identity unavailable")?,
            digest: result.observation.module.digest.clone(),
        };
        #[cfg(feature = "fixture-recorded-market")]
        if let Some(fixture) = self.fixture.clone() {
            self.canvases.insert(
                key.clone(),
                Canvas::new_recorded_fixture(endpoint, request, fixture),
            );
            return Ok(());
        }
        self.canvases
            .insert(key.clone(), Canvas::new(endpoint, request));
        Ok(())
    }
    pub fn other_canvas(&self, key: &PanelKey) -> Option<&PanelKey> {
        self.canvases
            .keys()
            .find(|other| other.workspace == key.workspace && *other != key)
    }
    pub fn canvas(&mut self, key: &PanelKey) -> Option<&mut Canvas> {
        self.canvases.get_mut(key)
    }
    pub fn close_canvas(&mut self, key: &PanelKey) {
        self.canvases.remove(key);
    }
    /// No native business module is yet able to prepareSave/flush, return exact live state, persist and rollback.
    /// Saved layout replacement stays blocked; no previous state is overwritten.
    pub fn can_overwrite_saved(&self) -> bool {
        false
    }
}

pub struct ReadWorker {
    tx: mpsc::Sender<ReadTicket>,
    rx: mpsc::Receiver<ReadReply>,
}
impl ReadWorker {
    pub fn start(endpoint: Endpoint) -> Self {
        let (tx, commands) = mpsc::channel::<ReadTicket>();
        let (reply, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut session = ModuleSession::new(endpoint);
            while let Ok(ticket) = commands.recv() {
                let result = session.observe(&ticket.read);
                if reply.send(ReadReply { ticket, result }).is_err() {
                    break;
                }
            }
        });
        Self { tx, rx }
    }
    pub fn send(&self, ticket: ReadTicket) -> Result<(), ReadReply> {
        self.tx.send(ticket).map_err(|e| ReadReply {
            ticket: e.0,
            result: Err("Native module worker stopped".into()),
        })
    }
    pub fn drain(&self, registry: &mut Registry) {
        while let Ok(reply) = self.rx.try_recv() {
            registry.accept(reply);
        }
    }
}
