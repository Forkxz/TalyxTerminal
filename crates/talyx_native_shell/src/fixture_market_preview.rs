//! Explicit feature-only restored Market view. Exact original public reads
//! through existing bridge, no writer ticket, provider request or new route.
use crate::{
    bridge::fixture_editor::{MarketReady, digest, market_state},
    bridge::{Endpoint, ModuleRead},
    fixture_workspace::show_market_panel,
    model::{Module, PanelInfo, SavedInfo},
};
use eframe::egui;
use serde_json::{Value, json};
use std::{sync::mpsc, thread};
pub struct MarketPreview {
    pub snapshot: String,
    pub mounted: Option<(SavedInfo, String, u32, String)>,
    pending: Option<mpsc::Receiver<Result<MarketReady, String>>>,
    ready: Option<MarketReady>,
    error: Option<String>,
    retired: bool,
}
impl MarketPreview {
    pub fn new(snapshot: String) -> Self {
        Self {
            snapshot,
            mounted: None,
            pending: None,
            ready: None,
            error: None,
            retired: false,
        }
    }
    pub fn retire(&mut self) {
        self.pending = None;
        self.ready = None;
        self.retired = true;
        self.error = Some("Saved Market scope retired; reopen in a fresh preview".into());
    }
    pub fn present(
        &mut self,
        endpoint: Endpoint,
        scope: SavedInfo,
        boot: String,
        panel: &PanelInfo,
        module: &Module,
    ) {
        let Some(pid) = module.pid else {
            self.retire();
            return;
        };
        let identity = (scope.clone(), boot.clone(), pid, module.digest.clone());
        if self.retired {
            return;
        }
        if self.mounted.as_ref().is_some_and(|old| old != &identity) {
            self.retire();
            return;
        }
        if self.mounted.is_none() {
            if panel.kind != "module:market"
                || panel.panel_type() != Some("market.main")
                || !market_state(&panel.opaque_state["state"])
                || module.id != "market"
                || module.source != "official"
                || !module.enabled
                || module.state != "ready"
                || module.digest.is_empty()
                || !module.manifest.panels.contains_key("main")
            {
                self.retire();
                return;
            }
            self.mounted = Some(identity.clone());
            let panel_id = panel.id.clone();
            let state = panel.opaque_state["state"].clone();
            let (tx, rx) = mpsc::sync_channel(1);
            self.pending = Some(rx);
            thread::spawn(move || {
                let result = (|| {
                    let mut client = endpoint.connect()?;
                    if client.stamp().boot_id != boot {
                        return Err("Original Host changed".into());
                    }
                    let mut data = json!({});
                    for (key, action, body) in [
                        ("sources", "read_source", json!({"view":"list"})),
                        (
                            "watchlists",
                            "read_watchlist",
                            json!({"view":"list","includeQuotes":false,"limit":40}),
                        ),
                    ] {
                        let read = client.read_module(&ModuleRead {
                            scope: scope.clone(),
                            module: "market".into(),
                            action: action.into(),
                            body,
                        })?;
                        if read.stamp.boot_id != boot
                            || read.module.pid != Some(pid)
                            || read.module.digest != identity.3
                            || read.other_window
                            || read.unsaved
                        {
                            return Err("Original Market/snapshot scope changed".into());
                        }
                        data[key] = read.data;
                    }
                    if data["sources"]["nextCursor"] != Value::Null
                        || data["watchlists"]["nextCursor"] != Value::Null
                        || data["sources"]["sources"]
                            .as_array()
                            .is_none_or(|rows| rows.len() > 40)
                        || data["watchlists"]["watchlists"]
                            .as_array()
                            .is_none_or(|rows| rows.len() > 40)
                        || serde_json::to_vec(&data).map_err(|_| "Invalid data")?.len() > 128 * 1024
                    {
                        return Err("Original Market bounded read lists unavailable".into());
                    }
                    let inventory_digest = digest(&data);
                    Ok(MarketReady {
                        panel: panel_id,
                        state,
                        data,
                        inventory_digest,
                    })
                })();
                let _ = tx.send(result);
            });
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(data)) => {
                    self.ready = Some(data);
                    self.pending = None;
                }
                Ok(Err(error)) => {
                    self.error = Some(error);
                    self.pending = None;
                    self.retired = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.retire(),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("Saved Market navigation restored · read-only");
        if let Some(data) = &mut self.ready {
            show_market_panel(ui, data, false);
        } else if let Some(error) = &self.error {
            ui.label(error);
        } else {
            ui.spinner();
            ui.label("Verifying original Market read lists…");
        }
    }
}
