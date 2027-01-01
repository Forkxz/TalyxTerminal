//! Original Developer saved workbench reference only. The global project
//! registry is not a workspace binding. Never look up names, paths,
//! availability, source text, checkpoints, runtime tools or open files.
use crate::{
    bridge::{Endpoint, ModuleRead},
    model::{Module, PanelInfo, SavedInfo},
    scoped_metadata_preview::{Identity, ScopedPreview},
};
use eframe::egui;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, PartialEq, Eq)]
struct Route {
    panel_id: String,
    project_reference: String,
    count: usize,
    active: Option<usize>,
}
fn ref_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn route(panel: &PanelInfo) -> Result<Route, String> {
    if panel.kind != "module:developer"
        || panel.panel_type() != Some("developer.main")
        || !ref_id(&panel.id)
    {
        return Err("Unsupported Developer panel type".into());
    }
    let state = &panel.opaque_state["state"];
    let Some(fields) = state.as_object() else {
        return Err("Unsupported persisted Developer state".into());
    };
    if fields.keys().any(|key| {
        !matches!(
            key.as_str(),
            "view" | "activeProjectId" | "sources" | "activeSource" | "treeWidth"
        )
    }) || state["view"] != "editor"
    {
        return Err("Unsupported Developer route; no checkpoint, source open or editor".into());
    }
    let project_reference = state["activeProjectId"]
        .as_str()
        .filter(|id| ref_id(id))
        .ok_or("Exact saved project reference required")?
        .to_owned();
    let empty = vec![];
    let sources = match state.get("sources") {
        None => &empty,
        Some(v) => v
            .as_array()
            .filter(|rows| rows.len() <= 32)
            .ok_or("Bounded saved document reference inventory required")?,
    };
    // The original worker validates literal source shape and scope. Here we
    // only bind its result to the already-authorized saved state's counts;
    // no file URI is parsed, opened, displayed or put in any request.
    let active = match state.get("activeSource") {
        None | Some(Value::Null) => None,
        Some(source) => Some(
            sources
                .iter()
                .position(|s| s == source)
                .ok_or("Saved active document reference absent")?,
        ),
    };
    Ok(Route {
        panel_id: panel.id.clone(),
        project_reference,
        count: sources.len(),
        active,
    })
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Data {
    workspace_id: String,
    snapshot_id: String,
    revision: String,
    panel_id: String,
    project_reference: String,
    document_references: usize,
    active_document_index: Option<usize>,
    reference_only: bool,
}
fn projection(value: Value, scope: &SavedInfo, route: &Route) -> Result<Data, String> {
    if value
        .as_object()
        .is_none_or(|v| v.len() != 8 || !v.contains_key("activeDocumentIndex"))
        || serde_json::to_vec(&value)
            .map_err(|_| "Malformed Developer metadata")?
            .len()
            > 4096
    {
        return Err("Exact original saved-reference projection required".into());
    }
    let result: Data = serde_json::from_value(value)
        .map_err(|_| "Non-metadata or malformed Developer projection refused")?;
    if result.workspace_id != scope.workspace_id
        || result.snapshot_id != scope.snapshot_id
        || result.revision != scope.revision
        || result.panel_id != route.panel_id
        || result.project_reference != route.project_reference
        || result.document_references != route.count
        || result.active_document_index != route.active
        || !result.reference_only
    {
        return Err("Developer saved-reference scope mismatch".into());
    }
    Ok(result)
}
fn load(endpoint: Endpoint, identity: Identity, route: Route) -> Result<Data, String> {
    let mut bridge = endpoint.connect()?;
    if bridge.stamp().boot_id != identity.boot {
        return Err("Host boot changed".into());
    }
    let data=bridge.read_module(&ModuleRead {
        scope:identity.scope.clone(),module:"developer".into(),action:"projects.saved_metadata".into(),
        body:json!({"snapshotId":identity.scope.snapshot_id,"revision":identity.scope.revision,"panelId":route.panel_id})
    })?;
    if data.stamp.boot_id != identity.boot
        || data.module.pid != Some(identity.pid)
        || data.module.digest != identity.digest
        || data.other_window
        || data.unsaved
    {
        return Err("Original Developer generation or saved workspace changed".into());
    }
    projection(data.data, &identity.scope, &route)
}

pub struct DeveloperPreview {
    inner: ScopedPreview<Data>,
}
impl DeveloperPreview {
    pub fn new(snapshot: String) -> Self {
        Self {
            inner: ScopedPreview::new(snapshot),
        }
    }
    pub fn snapshot(&self) -> &str {
        &self.inner.snapshot
    }
    pub fn mounted(&self) -> bool {
        self.inner.mounted()
    }
    pub fn retire(&mut self) {
        self.inner.retire();
    }
    pub fn present(
        &mut self,
        endpoint: Endpoint,
        scope: SavedInfo,
        boot: String,
        panel: &PanelInfo,
        module: &Module,
    ) {
        self.inner.present(
            endpoint,
            scope,
            boot,
            panel,
            module,
            "developer",
            "main",
            route,
            load,
        );
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Developer · saved workbench metadata");
        ui.small("Original official Developer worker · read-only snapshot reference · no editor or file access");
        if let Some(error) = &self.inner.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
        let Some(data) = &self.inner.data else {
            ui.spinner();
            ui.label("Verifying exact saved Developer scope…");
            return;
        };
        ui.separator();
        ui.columns(2, |cols| {
            cols[0].strong("Saved document references");
            cols[0].label(format!("{} persisted references", data.document_references));
            egui::ScrollArea::vertical()
                .id_salt("developer-reference-count")
                .show(&mut cols[0], |ui| {
                    for index in 0..data.document_references {
                        let selected = data.active_document_index == Some(index);
                        ui.label(
                            egui::RichText::new(format!(
                                "Document reference {}{}",
                                index + 1,
                                if selected { " · saved selected" } else { "" }
                            ))
                            .strong(),
                        );
                        ui.separator();
                    }
                });
            cols[1].strong("Saved project reference");
            cols[1].label(&data.project_reference);
            cols[1].colored_label(
                egui::Color32::YELLOW,
                "Registration and availability unverified",
            );
            cols[1].separator();
            cols[1].label(match data.active_document_index {
                Some(index) => format!(
                    "Saved selected document reference: {} of {}",
                    index + 1,
                    data.document_references
                ),
                None => "No saved selected document reference".into(),
            });
            cols[1]
                .label("Reference metadata only. No file paths displayed; no source files read.");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel(state: Value) -> PanelInfo {
        PanelInfo {
            id: "developer-panel".into(),
            kind: "module:developer".into(),
            opaque_state: json!({"panelType":"developer.main","state":state}),
            ..Default::default()
        }
    }
    #[test]
    fn saved_reference_only_route_and_response() {
        let r=route(&panel(json!({"view":"editor","activeProjectId":"unknown-reference","sources":[],"activeSource":null}))).unwrap();
        assert_eq!(r.count, 0);
        let scope = SavedInfo {
            workspace_id: "w".into(),
            snapshot_id: "s".into(),
            revision: "a".repeat(64),
            ..Default::default()
        };
        let exact = json!({"workspaceId":"w","snapshotId":"s","revision":"a".repeat(64),"panelId":"developer-panel","projectReference":"unknown-reference","documentReferences":0,"activeDocumentIndex":null,"referenceOnly":true});
        assert!(projection(exact.clone(), &scope, &r).is_ok());
        for (field, value) in [
            ("workspaceId", json!("other")),
            ("projectReference", json!("other")),
            ("documentReferences", json!(1)),
            ("referenceOnly", json!(false)),
            ("rootUri", json!("file:///other")),
        ] {
            let mut changed = exact.clone();
            changed[field] = value;
            assert!(projection(changed, &scope, &r).is_err());
        }
        for bad in [
            json!({"view":"editor","activeProjectId":"x","checkpoint":{}}),
            json!({"view":"editor","activeProjectId":"x","objectId":"file:secret"}),
            json!({"view":"editor","activeProjectId":"x","activeSource":{}}),
        ] {
            assert!(route(&panel(bad)).is_err());
        }
    }
}
