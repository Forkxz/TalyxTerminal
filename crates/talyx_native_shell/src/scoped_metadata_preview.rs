//! Shared one-shot, read-only saved-module metadata presentation lifecycle.
//! Module-specific route/contract/projection stays with its adapter.
use crate::{
    bridge::Endpoint,
    model::{Module, PanelInfo, SavedInfo},
};
use serde_json::Value;
use std::{sync::mpsc, thread};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Identity {
    pub scope: SavedInfo,
    pub boot: String,
    pub pid: u32,
    pub digest: String,
    panel: String,
    state: Value,
}

pub(crate) struct ScopedPreview<D> {
    pub snapshot: String,
    mounted: Option<Identity>,
    pending: Option<mpsc::Receiver<Result<D, String>>>,
    pub data: Option<D>,
    pub error: Option<String>,
    retired: bool,
}
impl<D: Send + 'static> ScopedPreview<D> {
    pub fn new(snapshot: String) -> Self {
        Self {
            snapshot,
            mounted: None,
            pending: None,
            data: None,
            error: None,
            retired: false,
        }
    }
    pub fn mounted(&self) -> bool {
        self.mounted.is_some()
    }
    pub fn retire(&mut self) {
        self.pending = None;
        self.data = None;
        self.retired = true;
        self.error = Some("Saved module scope retired; reopen a fresh read-only preview".into());
    }
    pub fn present<R: Send + 'static>(
        &mut self,
        endpoint: Endpoint,
        scope: SavedInfo,
        boot: String,
        panel: &PanelInfo,
        module: &Module,
        module_id: &str,
        panel_id: &str,
        route: impl FnOnce(&PanelInfo) -> Result<R, String>,
        load: impl FnOnce(Endpoint, Identity, R) -> Result<D, String> + Send + 'static,
    ) -> bool {
        if self.retired {
            return false;
        }
        let Some(pid) = module.pid else {
            self.retire();
            return false;
        };
        if scope.snapshot_id != self.snapshot
            || module.id != module_id
            || module.source != "official"
            || !module.enabled
            || module.state != "ready"
            || module.digest.is_empty()
            || !module.manifest.panels.contains_key(panel_id)
        {
            self.retire();
            return false;
        }
        let identity = Identity {
            scope,
            boot,
            pid,
            digest: module.digest.clone(),
            panel: panel.id.clone(),
            state: panel.opaque_state.clone(),
        };
        if self.mounted.as_ref().is_some_and(|old| old != &identity) {
            self.retire();
            return false;
        }
        if self.mounted.is_none() {
            self.mounted = Some(identity.clone());
            match route(panel) {
                Ok(parsed) => {
                    let (tx, rx) = mpsc::sync_channel(1);
                    self.pending = Some(rx);
                    thread::spawn(move || {
                        let _ = tx.send(load(endpoint, identity, parsed));
                    });
                }
                Err(error) => {
                    self.error = Some(error);
                    self.retired = true;
                }
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(data)) => {
                    self.data = Some(data);
                    self.pending = None;
                    return true;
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
        false
    }
}
