//! Platform saved-layout and module metadata. No module state is rewritten.
use crate::dock::{Axis, DropZone, Node};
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
    // Uninterpreted, read-only snapshot value. Never substitute this for a live module flush.
    #[serde(rename = "state", default, skip_serializing)]
    pub opaque_state: Value,
}

impl PanelInfo {
    pub fn module(&self) -> &str {
        self.kind
            .strip_prefix("module:")
            .unwrap_or(self.kind.as_str())
    }
    pub fn panel_type(&self) -> Option<&str> {
        let panel_type = self
            .launcher_type
            .as_deref()
            .or_else(|| self.opaque_state.get("panelType").and_then(Value::as_str))?;
        let (owner, local) = panel_type.split_once('.')?;
        (owner == self.module() && !local.is_empty()).then_some(panel_type)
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
    // Retain the dock description; opaque panel state is read-only and never emitted.
    pub layout: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedWorkspace {
    #[serde(skip)]
    pub boot_id: String,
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
    pub pid: Option<u32>,
    #[serde(default)]
    pub digest: String,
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

    /// Host reports unreadable manifests under the stable source:folder key,
    /// with no definition or launcher. Do not invent a usable manifest.
    pub fn unreadable(&self) -> bool {
        self.state == "failed"
            && self
                .id
                .strip_prefix(&format!("{}:", self.source))
                .is_some_and(|folder| !folder.is_empty())
            && self.manifest.panels.is_empty()
    }

    pub fn attention(&self) -> bool {
        self.enabled && self.state == "failed"
    }

    pub fn can_launch_preview(&self) -> bool {
        self.launcher() && !self.attention()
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
    #[serde(skip)]
    pub boot_id: String,
    pub workspaces: SavedList,
    pub modules: Vec<Module>,
    #[serde(default)]
    pub unreadable_modules: Vec<Module>,
    #[serde(default)]
    pub open: Vec<OpenRecord>,
}

impl Catalog {
    /// The original definitions route omits unreadable modules. Supplement
    /// only Host's explicit source:folder failure records; do not replace
    /// readable definitions or fabricate launch capabilities from list rows.
    pub fn include_unreadable(&mut self, statuses: Vec<Module>) {
        for row in statuses {
            if row.unreadable()
                && !self
                    .modules
                    .iter()
                    .chain(&self.unreadable_modules)
                    .any(|m| m.id == row.id)
            {
                self.unreadable_modules.push(row);
            }
        }
    }

    pub fn module_rows(&self) -> impl Iterator<Item = &Module> {
        self.modules.iter().chain(&self.unreadable_modules)
    }

    pub fn normalize(&mut self) {
        self.workspaces
            .saved
            .sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        self.modules
            .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.unreadable_modules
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
    pub loaded_boot: String,
    pub id: String,
    pub title: String,
    pub panels: Vec<PanelInfo>,
    pub selected: Option<String>,
    pub saved: bool,
    pub preview: Option<Summary>,
    pub info: Option<SavedInfo>,
    pub mode: LayoutMode,
    pub dock: Option<Node>,
    pub dock_error: Option<String>,
}

/// A local tab is not an authoritative Host window. Never display mounted
/// business-module state when its catalog/boot/snapshot is no longer current.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewState {
    Current { ordinary_busy: bool },
    Reload(SavedInfo),
    Reopen(SavedInfo),
    Unavailable(&'static str),
}
impl Catalog {
    pub fn preview_state(&self, workspace: &NativeWorkspace, verified: bool) -> PreviewState {
        if !workspace.saved {
            return PreviewState::Current {
                ordinary_busy: false,
            };
        }
        if !verified || self.boot_id.is_empty() {
            return PreviewState::Unavailable(
                "Host catalog unavailable · refresh to verify this preview",
            );
        }
        let Some(old) = &workspace.info else {
            return PreviewState::Unavailable("Saved identity unavailable");
        };
        let mut matches = self
            .workspaces
            .saved
            .iter()
            .filter(|row| row.workspace_id == old.workspace_id);
        let Some(current) = matches.next() else {
            return PreviewState::Unavailable(
                "Saved workspace is missing or unreadable · old preview hidden",
            );
        };
        if matches.next().is_some() {
            return PreviewState::Unavailable(
                "Ambiguous saved workspace identity · old preview hidden",
            );
        }
        let mut opened = self
            .open
            .iter()
            .filter(|r| r.workspace_id == old.workspace_id);
        let open = opened.next();
        if opened.next().is_some()
            || open.is_some_and(|r| r.snapshot_id.as_deref() != Some(current.snapshot_id.as_str()))
        {
            return PreviewState::Unavailable(
                "Host has a different open snapshot · do not displace it",
            );
        }
        if workspace.loaded_boot != self.boot_id
            || old.snapshot_id != current.snapshot_id
            || old.revision != current.revision
        {
            return PreviewState::Reload(current.clone());
        }
        if let Some(open) = open {
            PreviewState::Current {
                ordinary_busy: open.has_window || open.unsaved == Some(true),
            }
        } else {
            PreviewState::Reopen(current.clone())
        }
    }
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
        let (dock, dock_error) = match Node::parse(
            &loaded.workspace.layout,
            loaded.workspace.panels.iter().map(|p| p.id.clone()),
        ) {
            Ok(d) => (d, None),
            Err(e) => (None, Some(e)),
        };
        Ok(Self {
            loaded_boot: loaded.boot_id,
            id: loaded.info.workspace_id.clone(),
            title: loaded.info.name.clone(),
            panels: loaded.workspace.panels,
            selected,
            saved: true,
            preview: loaded.info.summary.clone(),
            info: Some(loaded.info),
            mode: LayoutMode::Tabbed,
            dock,
            dock_error,
        })
    }

    pub fn scratch(id: String) -> Self {
        Self {
            loaded_boot: String::new(),
            id,
            title: "Untitled".into(),
            panels: vec![],
            selected: None,
            saved: false,
            preview: None,
            info: None,
            mode: LayoutMode::Tabbed,
            dock: None,
            dock_error: None,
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
            opaque_state: Value::Null,
        });
        if let Some(dock) = &mut self.dock {
            let target = self
                .selected
                .as_deref()
                .and_then(|id| dock.active_group(id))
                .map(str::to_owned)
                .or_else(|| dock.groups().first().map(|g| g.id.clone()));
            if let Some(target) = target {
                dock.insert_tab(&target, id.clone());
            }
        }
        self.selected = Some(id);
        true
    }

    pub fn grid(&self) -> Option<Node> {
        if self.saved || self.dock.is_some() {
            return self.dock.clone();
        }
        let active = self
            .selected
            .clone()
            .or_else(|| self.panels.first().map(|p| p.id.clone()))?;
        let views: Vec<_> = self.panels.iter().map(|p| p.id.clone()).collect();
        if views.is_empty() {
            return None;
        }
        Some(match self.mode {
            LayoutMode::Tabbed => Node::group("native-group-0".into(), views, active),
            mode => Node::Split {
                axis: if mode == LayoutMode::Rows {
                    Axis::Vertical
                } else {
                    Axis::Horizontal
                },
                children: views
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| {
                        (
                            1.,
                            Node::group(format!("native-group-{i}"), vec![id.clone()], id),
                        )
                    })
                    .collect(),
            },
        })
    }
    pub fn preset(&mut self, mode: LayoutMode) {
        if !self.saved {
            self.mode = mode;
            self.dock = None;
        }
    }
    pub fn select_panel(&mut self, id: &str) {
        if self.panels.iter().any(|p| p.id == id) {
            self.selected = Some(id.into());
            if let Some(dock) = &mut self.dock {
                dock.select(id);
            }
        }
    }
    pub fn move_panel(
        &mut self,
        panel: &str,
        target: &str,
        zone: DropZone,
        new_group: &str,
    ) -> bool {
        if self.saved {
            return false;
        }
        let Some(mut grid) = self.grid() else {
            return false;
        };
        if !grid.move_panel(panel, target, zone, new_group) {
            return false;
        }
        self.dock = Some(grid);
        self.select_panel(panel);
        true
    }
    pub fn resize(&mut self, path: &[usize], index: usize, delta: f32) -> bool {
        if self.saved {
            return false;
        }
        self.resize_preview(path, index, delta)
    }
    /// A local divider adjustment only; saved workspaces remain immutable.
    pub fn resize_preview(&mut self, path: &[usize], index: usize, delta: f32) -> bool {
        let Some(mut grid) = self.grid() else {
            return false;
        };
        if !grid.resize(path, index, delta) {
            return false;
        }
        self.dock = Some(grid);
        true
    }
    /// Preview actual group dimensions. Every group's active tab is painted last.
    pub fn summary(&self) -> Summary {
        if let Some(grid) = self.grid() {
            let mut tiles = vec![];
            for g in grid.groups() {
                for id in g
                    .tabs
                    .iter()
                    .filter(|id| *id != &g.active)
                    .chain(std::iter::once(&g.active))
                {
                    if let Some(p) = self.panels.iter().find(|p| &p.id == id) {
                        let [x, y, w, h] = g.rect;
                        tiles.push(Tile {
                            module: p.module().into(),
                            x,
                            y,
                            w,
                            h,
                        });
                    }
                }
            }
            Summary { tiles }
        } else if self.saved {
            self.preview.clone().unwrap_or_default()
        } else {
            Summary::default()
        }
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
        let grid = self.grid();
        let active_group = grid
            .as_ref()
            .and_then(|g| g.active_group(active))
            .map(str::to_owned);
        let encoded=grid.as_ref().map(Node::encode).unwrap_or_else(||json!({"root":{"type":"branch","size":1000,"data":[]},"width":1000,"height":1000,"orientation":"HORIZONTAL"}));
        // Validate the exact emitted grid against the panel list before any Host call.
        Node::parse(
            &json!({"grid":encoded}),
            self.panels.iter().map(|p| p.id.clone()),
        )?;
        let mut value = json!({
            "name":name, "summary":self.summary(),
            "workspace":{"version":6,"panels":states,"activePanelId":active,
                "layout":{"grid":encoded,"panels":entries,"activeGroup":active_group}}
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
        if let Some(dock) = &mut self.dock {
            dock.remove(id);
            if dock.empty() {
                self.dock = None;
            }
        }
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
