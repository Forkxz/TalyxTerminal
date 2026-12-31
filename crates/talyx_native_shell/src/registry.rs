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
    collections::{HashMap, HashSet},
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
    fn parse(mut observation: ModuleObservation) -> Result<Self, String> {
        if observation.data["view"] != "list" {
            return Err("Unexpected Chart inventory response".into());
        }
        let rows: Vec<ChartRow> = serde_json::from_value(observation.data["charts"].take())
            .map_err(|e| format!("Invalid Chart inventory: {e}"))?;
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
}
impl Registry {
    /// Bind a visible saved panel to a real, declared adapter. No remote calls or writes at mount time.
    /// Scope changes, module generation changes and disposal invalidate stale replies.
    pub fn bind(
        &mut self,
        panel: &PanelInfo,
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
        let available = module.enabled
            && module.state == "ready"
            && module.pid.is_some()
            && !module.digest.is_empty();
        let replace = self.mounts.get(&key).is_none_or(|i| {
            i.adapter != adapter
                || i.scope.snapshot_id != scope.snapshot_id
                || i.scope.revision != scope.revision
                || i.pid != module.pid
                || i.digest != module.digest
                || i.available != available
        });
        if replace {
            self.canvases.remove(&key);
            self.serial += 1;
            let status = if module.enabled
                && module.state == "ready"
                && module.pid.is_some()
                && !module.digest.is_empty()
            {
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
                Adapter::ChartInventory => match ChartInventory::parse(o) {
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
        if self
            .canvases
            .keys()
            .any(|other| other.workspace == key.workspace && other != key)
        {
            return Err("Close the other native canvas in this workspace first".into());
        }
        let i = self.mounts.get(key).ok_or("Adapter is no longer mounted")?;
        let Status::Read(result) = &i.status else {
            return Err("Inspect the Chart workspace first".into());
        };
        if result.observation.other_window || result.observation.unsaved {
            return Err("Another window is active; chart stream refused".into());
        }
        if !result
            .charts
            .iter()
            .any(|r| r.chart_id == chart_id && r.saved)
        {
            return Err("Choose a saved chart from this workspace".into());
        }
        let request = CanvasRequest {
            scope: i.scope.clone(),
            chart_id: chart_id.into(),
            boot_id: result.observation.stamp.boot_id.clone(),
            pid: result
                .observation
                .module
                .pid
                .ok_or("Chart process identity unavailable")?,
            digest: result.observation.module.digest.clone(),
        };
        self.canvases
            .insert(key.clone(), Canvas::new(endpoint, request));
        Ok(())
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
