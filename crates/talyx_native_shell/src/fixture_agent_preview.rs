//! Original Agent's fixed metadata-only read branch, never chat content,
//! model/provider, bot automation or mutable conversation actions.
use crate::{
    bridge::Endpoint,
    model::{Module, PanelInfo, SavedInfo},
    scoped_metadata_preview::{Identity, ScopedPreview},
};
use eframe::egui;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

fn route(panel: &PanelInfo) -> Result<Option<String>, String> {
    if panel.kind != "module:agent" || panel.panel_type() != Some("agent.chat") {
        return Err("Unsupported Agent panel type".into());
    }
    let state = &panel.opaque_state["state"];
    let Some(fields) = state.as_object() else {
        return Err("Unsupported persisted Agent state".into());
    };
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "mode" | "conversationId"))
        || state.get("mode").is_some_and(|v| v != "chats")
    {
        return Err("Unsupported Agent route; no bots, code, content or adoption".into());
    }
    match state.get("conversationId") {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .filter(|id| valid_id(id))
            .map(|id| Some(id.into()))
            .ok_or("Invalid saved conversation reference".into()),
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Row {
    id: String,
    workspace_id: String,
    title: String,
    kind: String,
    pinned: bool,
    archived: bool,
    updated_at: f64,
}
#[derive(Debug)]
struct Data {
    rows: Vec<Row>,
    saved: Option<String>,
}
fn projection(value: Value, workspace: &str, saved: Option<String>) -> Result<Data, String> {
    if serde_json::to_vec(&value)
        .map_err(|_| "Malformed Agent metadata")?
        .len()
        > 64 * 1024
        || value
            .as_object()
            .is_none_or(|v| v.len() != 1 || !v.contains_key("result"))
    {
        return Err("Exact inline Agent metadata required; no result file".into());
    }
    let result = &value["result"];
    if result.as_object().is_none_or(|v| {
        v.len() != 2 || !v.contains_key("items") || v.get("nextOffset") != Some(&Value::Null)
    }) {
        return Err("Complete bounded Agent metadata inventory required".into());
    }
    let rows = result["items"]
        .as_array()
        .filter(|rows| rows.len() <= 25)
        .ok_or("Complete bounded Agent metadata inventory required")?;
    let mut ids = HashSet::new();
    let mut parsed = Vec::new();
    for value in rows {
        let row: Row = serde_json::from_value(value.clone())
            .map_err(|_| "Non-metadata or malformed Agent row refused")?;
        if row.workspace_id != workspace
            || !valid_id(&row.id)
            || !ids.insert(row.id.clone())
            || row.kind != "chat"
            || row.title.is_empty()
            || row.title.chars().count() > 160
            || !row.updated_at.is_finite()
            || row.updated_at < 0.
            || row.updated_at >= 1e12
        {
            return Err("Foreign, duplicate or invalid Agent metadata row".into());
        }
        parsed.push(row);
    }
    if saved.as_ref().is_some_and(|id| !ids.contains(id)) {
        return Err("Saved conversation absent from exact workspace; no adoption".into());
    }
    Ok(Data {
        rows: parsed,
        saved,
    })
}
fn load(endpoint: Endpoint, identity: Identity, saved: Option<String>) -> Result<Data, String> {
    let mut bridge = endpoint.connect()?;
    if bridge.stamp().boot_id != identity.boot {
        return Err("Host boot changed".into());
    }
    let data = bridge.read_agent_metadata(&identity.scope)?;
    if data.stamp.boot_id != identity.boot
        || data.module.pid != Some(identity.pid)
        || data.module.digest != identity.digest
        || data.other_window
        || data.unsaved
    {
        return Err("Original Agent generation or saved workspace changed".into());
    }
    projection(data.data, &identity.scope.workspace_id, saved)
}

pub struct AgentPreview {
    inner: ScopedPreview<Data>,
    local: Option<String>,
}
impl AgentPreview {
    pub fn new(snapshot: String) -> Self {
        Self {
            inner: ScopedPreview::new(snapshot),
            local: None,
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
        self.local = None;
    }
    pub fn present(
        &mut self,
        endpoint: Endpoint,
        scope: SavedInfo,
        boot: String,
        panel: &PanelInfo,
        module: &Module,
    ) {
        if self.inner.present(
            endpoint, scope, boot, panel, module, "agent", "chat", route, load,
        ) {
            self.local = self.inner.data.as_ref().and_then(|d| d.saved.clone());
        }
        if self.inner.data.is_none() {
            self.local = None;
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Agent · read-only chat metadata");
        ui.small("Official Agent worker · no messages, model calls, bots or task execution");
        if let Some(error) = &self.inner.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
        let Some(data) = &self.inner.data else {
            ui.spinner();
            ui.label("Verifying exact saved Agent scope…");
            return;
        };
        ui.label(format!(
            "{} actual persisted conversation records",
            data.rows.len()
        ));
        ui.separator();
        ui.columns(2, |cols| {
            cols[0].strong("Chats");
            egui::ScrollArea::vertical()
                .id_salt("agent-metadata")
                .show(&mut cols[0], |ui| {
                    for row in &data.rows {
                        if ui
                            .selectable_label(self.local.as_ref() == Some(&row.id), &row.title)
                            .clicked()
                        {
                            self.local = Some(row.id.clone());
                        }
                        ui.small(format!(
                            "{}{}{}",
                            if row.pinned { "Pinned · " } else { "" },
                            if row.archived { "Archived" } else { "Chat" },
                            if data.saved.as_ref() == Some(&row.id) {
                                " · saved selection"
                            } else {
                                ""
                            }
                        ));
                        ui.separator();
                    }
                });
            cols[1].strong("Saved / local conversation");
            if let Some(row) = data
                .rows
                .iter()
                .find(|r| data.saved.as_ref() == Some(&r.id))
            {
                cols[1].label(format!("Saved selection: {}", row.title));
            } else {
                cols[1].label("No saved conversation selected");
            }
            if let Some(row) = data
                .rows
                .iter()
                .find(|r| self.local.as_ref() == Some(&r.id))
            {
                cols[1].heading(&row.title);
                cols[1].label(format!(
                    "Pinned: {} · Archived: {}",
                    row.pinned, row.archived
                ));
                if let Some(at) = chrono::DateTime::from_timestamp(row.updated_at as i64, 0) {
                    cols[1].small(format!("Updated: {} UTC", at.format("%Y-%m-%d %H:%M:%S")));
                }
                cols[1].small(&row.id);
                if data.saved.as_ref() != Some(&row.id) {
                    cols[1].label("Local metadata selection; saved selection unchanged.");
                }
                cols[1].separator();
                cols[1].label("Metadata only. Conversation messages are not loaded.");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn panel(state: Value) -> PanelInfo {
        PanelInfo {
            id: "a".into(),
            kind: "module:agent".into(),
            opaque_state: json!({"panelType":"agent.chat","state":state}),
            ..Default::default()
        }
    }
    fn row() -> Value {
        json!({"id":"c1","workspaceId":"w","title":"Synthetic","kind":"chat","pinned":true,"archived":false,"updatedAt":10.})
    }
    #[test]
    fn saved_chat_route_only() {
        assert_eq!(route(&panel(json!({}))), Ok(None));
        assert_eq!(
            route(&panel(json!({"mode":"chats","conversationId":"c1"}))),
            Ok(Some("c1".into()))
        );
        for state in [
            json!({"mode":"bots"}),
            json!({"objectId":"c1"}),
            json!({"messageId":"msg"}),
            json!({"conversationId":"../bad"}),
        ] {
            assert!(route(&panel(state)).is_err());
        }
    }
    #[test]
    fn exact_inline_metadata_rejects_content_and_foreign_or_truncated() {
        let valid = json!({"result":{"items":[row()],"nextOffset":null}});
        assert!(projection(valid.clone(), "w", Some("c1".into())).is_ok());
        assert!(projection(valid.clone(), "foreign", None).is_err());
        assert!(projection(valid.clone(), "w", Some("other".into())).is_err());
        let mut content = row();
        content["activeTurn"] = json!({"text":"not metadata"});
        for value in [
            json!({"file":{"name":"large.json"}}),
            json!({"result":{"items":[row()],"nextOffset":25}}),
            json!({"result":{"items":[row(),row()],"nextOffset":null}}),
            json!({"result":{"items":[content],"nextOffset":null}}),
        ] {
            assert!(projection(value, "w", None).is_err());
        }
    }
}
