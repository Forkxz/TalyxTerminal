//! Platform saved-layout and module metadata. No module state is rewritten.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
    #[serde(skip)]
    pub launcher_type: Option<String>,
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
    pub icon: Option<String>,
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
    pub fn icon(&self) -> &str {
        self.manifest
            .panels
            .values()
            .next()
            .and_then(|p| p.icon.as_deref())
            .unwrap_or("blocks")
    }

    pub fn launcher(&self) -> bool {
        self.launcher_type().is_some()
    }

    pub fn launcher_type(&self) -> Option<String> {
        if self.id == "platform" || !self.enabled {
            return None;
        }
        self.manifest
            .panels
            .iter()
            .find(|(_, panel)| panel.launcher)
            .map(|(key, _)| format!("{}.{}", self.id, key))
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LayoutMode {
    #[default]
    Tabbed,
    Columns,
    Rows,
}

#[derive(Debug, Clone)]
pub struct NativeWorkspace {
    pub id: String,
    pub title: String,
    pub panels: Vec<PanelInfo>,
    pub selected: Option<String>,
    pub saved: bool,
    pub preview: Option<Summary>,
    pub info: Option<SavedInfo>,
    pub mode: LayoutMode,
}

impl NativeWorkspace {
    pub fn from_loaded(loaded: LoadedWorkspace) -> Result<Self, String> {
        loaded.validate()?;
        let mut loaded = loaded;
        for p in &mut loaded.workspace.panels {
            if let Some(title) = loaded.workspace.layout["panels"][&p.id]["title"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
            {
                p.title = Some(title.to_owned());
            }
        }
        let selected = loaded
            .workspace
            .active_panel_id
            .filter(|id| loaded.workspace.panels.iter().any(|p| &p.id == id))
            .or_else(|| loaded.workspace.panels.first().map(|p| p.id.clone()));
        Ok(Self {
            id: loaded.info.workspace_id.clone(),
            title: loaded.info.name.clone(),
            panels: loaded.workspace.panels,
            selected,
            saved: true,
            preview: loaded.info.summary.clone(),
            info: Some(loaded.info),
            mode: LayoutMode::Tabbed,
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
            info: None,
            mode: LayoutMode::Tabbed,
        }
    }

    pub fn add_panel(&mut self, id: String, module: &Module) -> bool {
        if self.saved
            || self.panels.len() >= 64
            || !module.launcher()
            || self.panels.iter().any(|p| p.id == id)
        {
            return false;
        }
        self.panels.push(PanelInfo {
            id: id.clone(),
            kind: format!("module:{}", module.id),
            title: Some(module.name.clone()),
            launcher_type: module.launcher_type(),
        });
        self.selected = Some(id);
        true
    }

    /// Predictable tabbed/equal-split native arrangement; the official layout v6 format is the source of truth.
    /// Saved Host layouts remain immutable in this shell, as it has no module state flush capability.
    pub fn summary(&self) -> Summary {
        if self.saved {
            return self.preview.clone().unwrap_or_default();
        }
        let n = self.panels.len().max(1) as f32;
        let mut tiles: Vec<_> = self
            .panels
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (x, y, w, h) = match self.mode {
                    LayoutMode::Tabbed => (0., 0., 1., 1.),
                    LayoutMode::Columns => (i as f32 / n, 0., 1. / n, 1.),
                    LayoutMode::Rows => (0., i as f32 / n, 1., 1. / n),
                };
                Tile {
                    module: p.module().to_owned(),
                    x,
                    y,
                    w,
                    h,
                }
            })
            .collect();
        if self.mode == LayoutMode::Tabbed {
            if let Some(i) = self
                .panels
                .iter()
                .position(|p| Some(&p.id) == self.selected.as_ref())
            {
                let active = tiles.remove(i);
                tiles.push(active);
            }
        }
        Summary { tiles }
    }

    pub fn save_request(&self, name: &str) -> Result<Value, String> {
        if self.saved || self.info.is_some() {
            return Err(
                "Existing saved layouts are read-only until module state flush is migrated".into(),
            );
        }
        let name = validate_name(name)?;
        if self.panels.len() > 64 {
            return Err("This native layout supports at most 64 panels".into());
        }
        let mut states = Vec::new();
        let mut entries = serde_json::Map::new();
        for p in &self.panels {
            let panel_type = p
                .launcher_type
                .as_deref()
                .ok_or("Panel has no valid launcher type")?;
            states.push(
                json!({"id":p.id,"kind":p.kind,"state":{"panelType":panel_type,"state":null}}),
            );
            entries.insert(p.id.clone(),json!({"id":p.id,"contentComponent":"module","title":p.label(),"params":{"panelId":p.id}}));
        }
        let active = self
            .selected
            .as_deref()
            .filter(|id| self.panels.iter().any(|p| p.id == *id))
            .or_else(|| self.panels.first().map(|p| p.id.as_str()))
            .unwrap_or("");
        let views: Vec<_> = self.panels.iter().map(|p| p.id.as_str()).collect();
        let n = views.len();
        let mut groups = Vec::new();
        let active_group = if n == 0 {
            None
        } else if self.mode == LayoutMode::Tabbed {
            groups.push(json!({"type":"leaf","size":1000,"data":{"id":"native-group-0","views":views,"activeView":active}}));
            Some("native-group-0".to_owned())
        } else {
            let mut current = None;
            for (i, id) in views.iter().enumerate() {
                let gid = format!("native-group-{i}");
                let size = (1000 * (i + 1) / n) - (1000 * i / n);
                groups.push(json!({"type":"leaf","size":size,"data":{"id":gid,"views":[id],"activeView":id}}));
                if *id == active {
                    current = Some(gid);
                }
            }
            current
        };
        let mut value = json!({
            "name":name,
            "summary":self.summary(),
            "workspace":{"version":6,"panels":states,"activePanelId":active,
                "layout":{"grid":{"root":{"type":"branch","size":1000,"data":groups},
                    "width":1000,"height":1000,"orientation":if self.mode==LayoutMode::Rows{"VERTICAL"}else{"HORIZONTAL"}},
                    "panels":entries,"activeGroup":active_group}}
        });
        if active_group.is_none() {
            value["workspace"]["layout"]
                .as_object_mut()
                .unwrap()
                .remove("activeGroup");
        }
        Ok(value)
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

/// Server validates this as well; local check avoids avoidable writes.
pub fn validate_name(name: &str) -> Result<&str, String> {
    let clean = name.trim();
    if clean.is_empty() || clean.chars().count() > 200 {
        Err("A workspace name is 1–200 characters".into())
    } else {
        Ok(clean)
    }
}
