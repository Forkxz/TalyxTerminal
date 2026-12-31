//! Platform saved-layout and module metadata. No module state is rewritten.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Tile {
    pub module: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Tile {
    pub fn valid(&self) -> bool {
        [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite())
            && self.x >= 0.0
            && self.y >= 0.0
            && self.w > 0.0
            && self.h > 0.0
            && self.x + self.w <= 1.001
            && self.y + self.h <= 1.001
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Summary {
    #[serde(default)]
    pub tiles: Vec<Tile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedInfo {
    pub snapshot_id: String,
    pub workspace_id: String,
    pub name: String,
    pub saved_at: String,
    pub revision: String,
    pub summary: Option<Summary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavedList {
    pub saved: Vec<SavedInfo>,
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PanelInfo {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub title: Option<String>,
}

impl PanelInfo {
    pub fn module(&self) -> &str {
        self.kind
            .strip_prefix("module:")
            .unwrap_or(self.kind.as_str())
    }
    pub fn label(&self) -> &str {
        self.title.as_deref().unwrap_or(self.module())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLayout {
    pub version: u32,
    pub panels: Vec<PanelInfo>,
    pub active_panel_id: Option<String>,
    // Retain the dock description but intentionally do not read/emit opaque panel state.
    pub layout: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedWorkspace {
    #[serde(flatten)]
    pub info: SavedInfo,
    pub workspace: SavedLayout,
}

impl LoadedWorkspace {
    pub fn validate(&self) -> Result<(), String> {
        if self.workspace.version != 6 {
            return Err(format!(
                "Unsupported saved layout v{}",
                self.workspace.version
            ));
        }
        let mut ids: Vec<&str> = self
            .workspace
            .panels
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        ids.sort_unstable();
        if ids.windows(2).any(|p| p[0] == p[1])
            || self
                .workspace
                .panels
                .iter()
                .any(|p| !p.kind.starts_with("module:"))
        {
            return Err("Malformed saved panel list".into());
        }
        let keys = self
            .workspace
            .layout
            .get("panels")
            .and_then(Value::as_object)
            .ok_or("Saved layout missing panels")?;
        let mut keys: Vec<_> = keys.keys().map(String::as_str).collect();
        keys.sort_unstable();
        if ids != keys {
            return Err("Saved layout panel IDs do not match its panel list".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ManifestPanel {
    #[serde(default)]
    pub launcher: bool,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Manifest {
    #[serde(default)]
    pub panels: BTreeMap<String, ManifestPanel>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Module {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source: String,
    pub enabled: bool,
    pub state: String,
    pub problem: Option<String>,
    #[serde(default)]
    pub manifest: Manifest,
}

impl Module {
    pub fn launcher(&self) -> bool {
        self.id != "platform" && self.enabled && self.manifest.panels.values().any(|p| p.launcher)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpenRecord {
    pub workspace_id: String,
    pub name: Option<String>,
    pub snapshot_id: Option<String>,
    pub has_window: bool,
    pub unsaved: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Catalog {
    pub workspaces: SavedList,
    pub modules: Vec<Module>,
    #[serde(default)]
    pub open: Vec<OpenRecord>,
}

impl Catalog {
    pub fn normalize(&mut self) {
        self.workspaces
            .saved
            .sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        self.modules
            .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }
}

#[derive(Debug, Clone)]
pub struct NativeWorkspace {
    pub id: String,
    pub title: String,
    pub panels: Vec<PanelInfo>,
    pub selected: Option<String>,
    pub saved: bool,
    pub preview: Option<Summary>,
}

impl NativeWorkspace {
    pub fn from_loaded(loaded: LoadedWorkspace) -> Result<Self, String> {
        loaded.validate()?;
        let selected = loaded
            .workspace
            .active_panel_id
            .filter(|id| loaded.workspace.panels.iter().any(|p| &p.id == id))
            .or_else(|| loaded.workspace.panels.first().map(|p| p.id.clone()));
        Ok(Self {
            id: loaded.info.workspace_id,
            title: loaded.info.name,
            panels: loaded.workspace.panels,
            selected,
            saved: true,
            preview: loaded.info.summary,
        })
    }

    pub fn scratch(id: String) -> Self {
        Self {
            id,
            title: "Untitled".into(),
            panels: vec![],
            selected: None,
            saved: false,
            preview: None,
        }
    }

    pub fn add_panel(&mut self, id: String, module: &Module) -> bool {
        if self.saved || !module.launcher() || self.panels.iter().any(|p| p.id == id) {
            return false;
        }
        self.panels.push(PanelInfo {
            id: id.clone(),
            kind: format!("module:{}", module.id),
            title: Some(module.name.clone()),
        });
        self.selected = Some(id);
        true
    }

    pub fn close_panel(&mut self, id: &str) {
        if self.saved {
            return;
        }
        self.panels.retain(|p| p.id != id);
        if self.selected.as_deref() == Some(id) {
            self.selected = self.panels.first().map(|p| p.id.clone());
        }
    }
}
