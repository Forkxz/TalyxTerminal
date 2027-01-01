//! Narrow, feature-only native Quant panel. The original Quant module owns
//! research computation and all object/run storage. Only exact existing
//! public non-task reads; never adopt foreign objects, run code or kernels.
use crate::{
    bridge::{Endpoint, ModuleRead},
    model::{Module, PanelInfo, SavedInfo},
};
use eframe::egui;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, sync::mpsc, thread};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Route {
    Objects,
    Selected(String),
}
fn route(panel: &PanelInfo) -> Result<Route, String> {
    if panel.kind != "module:quant" || panel.panel_type() != Some("quant.workspace") {
        return Err("Unsupported Quant panel type".into());
    }
    let s = &panel.opaque_state["state"];
    if s == &json!({"objects":true}) {
        return Ok(Route::Objects);
    }
    let Some(values) = s.as_object() else {
        return Err("Unsupported persisted Quant state".into());
    };
    if values
        .keys()
        .any(|key| !matches!(key.as_str(), "objectId" | "view" | "side"))
        || s.get("view").is_some_and(|v| v != "work")
        || s.get("side").is_some_and(|v| v != "none")
    {
        return Err("Unsupported Quant route; no run, code, library, kernel or adoption".into());
    }
    let id = s["objectId"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .ok_or("Exact saved Quant object ID unavailable; no adoption")?;
    Ok(Route::Selected(id.into()))
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Object {
    object_id: String,
    workspace_id: String,
    kind: String,
    name: String,
    version: u64,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    run_id: String,
    number: u64,
    run_kind: String,
    state: String,
}
#[derive(Debug)]
struct Data {
    objects: Vec<Object>,
    selected: Option<Object>,
    project_digest: Option<String>,
    runs: Vec<Run>,
}
#[derive(Debug, Clone, PartialEq)]
struct Identity {
    scope: SavedInfo,
    boot: String,
    pid: u32,
    digest: String,
    panel: String,
    state: Value,
}
pub struct QuantPreview {
    pub snapshot: String,
    mounted: Option<Identity>,
    pending: Option<mpsc::Receiver<Result<Data, String>>>,
    data: Option<Data>,
    local: Option<String>,
    error: Option<String>,
    retired: bool,
}
fn bounded_page(value: &Value) -> Result<&Vec<Value>, String> {
    let rows = value["items"]
        .as_array()
        .ok_or("Original Quant list malformed")?;
    if rows.len() > 40
        || value["total"].as_u64() != Some(rows.len() as u64)
        || value.get("nextCursor").is_some_and(|v| !v.is_null())
        || serde_json::to_vec(value)
            .map_err(|_| "Quant response malformed")?
            .len()
            > 128 * 1024
    {
        return Err("Complete bounded original Quant list required".into());
    }
    Ok(rows)
}
fn scoped_inventory(value: &Value, workspace: &str) -> Result<Vec<Object>, String> {
    let mut ids = HashSet::new();
    let mut objects = Vec::new();
    for value in bounded_page(value)? {
        let row: Object = serde_json::from_value(value.clone())
            .map_err(|_| "Original Quant object row malformed")?;
        if row.workspace_id != workspace
            || !ids.insert(row.object_id.clone())
            || row.object_id.is_empty()
            || row.name.is_empty()
            || row.version == 0
            || !matches!(
                row.kind.as_str(),
                "signal" | "allocation" | "strategy" | "notebook"
            )
        {
            return Err("Foreign, duplicate or invalid Quant object in workspace list".into());
        }
        objects.push(row);
    }
    Ok(objects)
}
fn load(endpoint: Endpoint, identity: Identity, route: Route) -> Result<Data, String> {
    let mut bridge = endpoint.connect()?;
    if bridge.stamp().boot_id != identity.boot {
        return Err("Host boot changed".into());
    }
    let mut read = |action: &str, body: Value| -> Result<Value, String> {
        let data = bridge.read_module(&ModuleRead {
            scope: identity.scope.clone(),
            module: "quant".into(),
            action: action.into(),
            body,
        })?;
        if data.stamp.boot_id != identity.boot
            || data.module.pid != Some(identity.pid)
            || data.module.digest != identity.digest
            || data.other_window
            || data.unsaved
        {
            return Err("Original Quant generation or saved workspace changed".into());
        }
        Ok(data.data)
    };
    let list = read("list_objects", json!({"scope":"workspace","limit":40}))?;
    let objects = scoped_inventory(&list, &identity.scope.workspace_id)?;
    let mut result = Data {
        objects,
        selected: None,
        project_digest: None,
        runs: vec![],
    };
    if let Route::Selected(id) = route {
        // Original read_object itself is ID-only; exact workspace list is
        // required BEFORE sending this scoped read, never use scope=all.
        let listed = result
            .objects
            .iter()
            .find(|r| r.object_id == id)
            .ok_or("Saved Quant object absent from exact workspace; no adoption")?
            .clone();
        let summary = read("read_object", json!({"objectId":id,"part":"summary"}))?;
        let actual: Object = serde_json::from_value(summary.clone())
            .map_err(|_| "Original Quant summary malformed")?;
        let digest = summary["projectDigest"]
            .as_str()
            .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("Original Quant persisted project digest missing")?;
        if actual != listed {
            return Err("Quant object changed during scoped summary read".into());
        }
        let runs = read(
            "list_runs",
            json!({"objectId":id,"scope":"workspace","limit":40}),
        )?;
        let mut run_ids = HashSet::new();
        for item in bounded_page(&runs)? {
            let row: Run = serde_json::from_value(item.clone())
                .map_err(|_| "Original Quant run row malformed")?;
            if row.run_id.is_empty() || row.number == 0 || !run_ids.insert(row.run_id.clone()) {
                return Err("Invalid original bounded run inventory".into());
            }
            result.runs.push(row);
        }
        // Repeat exact summary after list_runs: identity/version/digest must
        // remain the same. This is read-only point-in-time evidence, not a lock.
        let confirmed = read("read_object", json!({"objectId":id,"part":"summary"}))?;
        if serde_json::from_value::<Object>(confirmed.clone())
            .ok()
            .as_ref()
            != Some(&actual)
            || confirmed["projectDigest"] != digest
        {
            return Err("Quant object changed while reading history".into());
        }
        result.selected = Some(actual);
        result.project_digest = Some(digest.into());
    }
    Ok(result)
}
impl QuantPreview {
    pub fn new(snapshot: String) -> Self {
        Self {
            snapshot,
            mounted: None,
            pending: None,
            data: None,
            local: None,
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
        self.local = None;
        self.retired = true;
        self.error = Some("Saved Quant scope retired; reopen a fresh read-only preview".into());
    }
    pub fn present(
        &mut self,
        endpoint: Endpoint,
        scope: SavedInfo,
        boot: String,
        panel: &PanelInfo,
        module: &Module,
    ) {
        if self.retired {
            return;
        }
        let Some(pid) = module.pid else {
            self.retire();
            return;
        };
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
            return;
        }
        if self.mounted.is_none() {
            let parsed = route(panel);
            if module.id != "quant"
                || module.source != "official"
                || !module.enabled
                || module.state != "ready"
                || module.digest.is_empty()
                || !module.manifest.panels.contains_key("workspace")
            {
                self.retire();
                return;
            }
            self.mounted = Some(identity.clone());
            match parsed {
                Ok(route) => {
                    let (tx, rx) = mpsc::sync_channel(1);
                    self.pending = Some(rx);
                    thread::spawn(move || {
                        let _ = tx.send(load(endpoint, identity, route));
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
                    self.local = data.selected.as_ref().map(|o| o.object_id.clone());
                    self.data = Some(data);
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
        ui.heading("Quant · read-only research workspace");
        ui.small(
            "Original official Quant worker · saved scope only · no adoption, execution or editing",
        );
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
        let Some(data) = &self.data else {
            ui.spinner();
            ui.label("Verifying exact Quant workspace inventory…");
            return;
        };
        ui.label(format!(
            "{} actual persisted Quant objects",
            data.objects.len()
        ));
        ui.separator();
        ui.columns(2, |cols| {
            cols[0].strong("Research objects");
            egui::ScrollArea::vertical()
                .id_salt("quant-scoped-objects")
                .show(&mut cols[0], |ui| {
                    for row in &data.objects {
                        let saved = data
                            .selected
                            .as_ref()
                            .is_some_and(|s| s.object_id == row.object_id);
                        if ui
                            .selectable_label(
                                self.local.as_deref() == Some(&row.object_id),
                                &row.name,
                            )
                            .clicked()
                        {
                            self.local = Some(row.object_id.clone());
                        }
                        ui.small(format!(
                            "{} · version {}{}",
                            row.kind,
                            row.version,
                            if saved { " · saved selection" } else { "" }
                        ));
                        ui.separator();
                    }
                });
            cols[1].strong("Saved object / local selection");
            if let Some(saved) = &data.selected {
                cols[1].label(format!("Saved selection: {}", saved.name));
            } else {
                cols[1].label("Saved route: Objects");
            }
            if let Some(row) = data
                .objects
                .iter()
                .find(|row| Some(row.object_id.as_str()) == self.local.as_deref())
            {
                cols[1].heading(&row.name);
                cols[1].label(format!("{} · version {}", row.kind, row.version));
                cols[1].small(&row.object_id);
                if data.selected.as_ref() == Some(row) {
                    cols[1].label("Verified original persisted summary");
                    if let Some(digest) = &data.project_digest {
                        cols[1].small(format!("Project digest {}", &digest[..12]));
                    }
                    cols[1].separator();
                    cols[1].strong(format!("Persisted runs: {}", data.runs.len()));
                    for run in &data.runs {
                        cols[1].label(format!(
                            "#{} · {} · {}",
                            run.number, run.run_kind, run.state
                        ));
                    }
                    if data.runs.is_empty() {
                        cols[1].small("No persisted run returned by the original worker.");
                    }
                } else {
                    cols[1].label(
                        "Local selection from actual inventory only; saved selection unchanged.",
                    );
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(state: Value) -> PanelInfo {
        PanelInfo {
            id: "q1".into(),
            kind: "module:quant".into(),
            opaque_state: json!({"panelType":"quant.workspace","state":state}),
            ..Default::default()
        }
    }

    #[test]
    fn saved_routes_do_not_adopt_or_execute() {
        assert_eq!(route(&panel(json!({"objects":true}))), Ok(Route::Objects));
        assert_eq!(
            route(&panel(
                json!({"objectId":"known-1","view":"work","side":"none"})
            )),
            Ok(Route::Selected("known-1".into()))
        );
        for state in [
            json!({"objectId":"x","runId":"r"}),
            json!({"objectId":"x","view":"code"}),
            json!({"objectId":"x","side":"library"}),
            json!({"objectId":"x/foreign"}),
            json!({"objects":true,"workspaceId":"foreign"}),
            json!({"objectId":""}),
            json!({}),
        ] {
            assert!(route(&panel(state)).is_err());
        }
    }

    #[test]
    fn inventory_requires_complete_unique_scoped_rows() {
        let row = json!({"objectId":"o1","workspaceId":"w","kind":"signal","name":"Momentum","version":2});
        assert_eq!(
            scoped_inventory(&json!({"items":[row.clone()],"total":1}), "w").unwrap()[0].version,
            2
        );
        assert!(scoped_inventory(&json!({"items":[row.clone()],"total":1}), "foreign").is_err());
        assert!(
            scoped_inventory(&json!({"items":[row.clone(),row.clone()],"total":2}), "w").is_err()
        );
        assert!(scoped_inventory(&json!({"items":[row.clone()],"total":2}), "w").is_err());
        assert!(
            scoped_inventory(
                &json!({"items":[row.clone()],"total":1,"nextCursor":"more"}),
                "w"
            )
            .is_err()
        );
        assert!(bounded_page(&json!({"items":vec![row;41],"total":41})).is_err());
    }
}
