//! Independent native settings participant for the manifest's ten Agent views.
//! Global settings have no fabricated workspace identity. Host supplies the
//! exact view owner/session and authorized original route. No secrets are read
//! or stored in Rust; a password typed by a user is an ephemeral request only.
use egui::{Color32, RichText, ScrollArea, TextEdit, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsView {
    GeneralSettings,
    ChatsSettings,
    BotsSettings,
    PersonalizationSettings,
    ModelsSettings,
    SearchSettings,
    SkillsSettings,
    KnowledgeSettings,
    UsageSettings,
    LimitSettings,
}
impl SettingsView {
    fn kind(self) -> Option<&'static str> {
        match self {
            Self::GeneralSettings => Some("general"),
            Self::ChatsSettings => Some("chat"),
            Self::BotsSettings => Some("bot"),
            _ => None,
        }
    }
    fn workspace(self) -> bool {
        matches!(
            self,
            Self::GeneralSettings
                | Self::ChatsSettings
                | Self::BotsSettings
                | Self::PersonalizationSettings
        )
    }
    fn title(self) -> &'static str {
        match self {
            Self::GeneralSettings => "General",
            Self::ChatsSettings => "Chats",
            Self::BotsSettings => "Bots",
            Self::PersonalizationSettings => "Personalization",
            Self::ModelsSettings => "Models",
            Self::SearchSettings => "Search",
            Self::SkillsSettings => "Skills",
            Self::KnowledgeSettings => "Knowledge",
            Self::UsageSettings => "Usage",
            Self::LimitSettings => "Spending limit",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Global,
    Workspace,
}
impl Level {
    fn label(self) -> &'static str {
        if self == Self::Workspace {
            "workspace"
        } else {
            "global"
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsScope {
    pub workspace_id: Option<String>,
    pub view: SettingsView,
    pub view_id: String,
    pub generation: u64,
    pub level: Level,
}
impl SettingsScope {
    fn valid(&self) -> bool {
        !self.view_id.is_empty()
            && self.generation > 0
            && self.workspace_id.as_ref().is_none_or(|w| !w.is_empty())
            && (self.level == Level::Global || self.workspace_id.is_some() && self.view.workspace())
    }
}
/// Do not Debug/log a request: "credential" may carry a freshly typed secret.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsRequest {
    pub id: u64,
    pub scope: SettingsScope,
    pub operation: String,
    pub value: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResponse {
    pub id: u64,
    pub scope: SettingsScope,
    pub result: Result<Value, Value>,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum Pending {
    Read,
    Page,
    Instructions,
    Memories { offset: u64 },
    Folders,
    Usage,
    Spending,
    Mutation,
}

fn string<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}
fn yes(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn rows<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn label(v: &Value, k: &str) -> String {
    string(v, k).unwrap_or("").to_owned()
}
fn valid_nonempty(s: &str) -> bool {
    !s.trim().is_empty()
}
const GENERAL: &[&str] = &[
    "childModelId",
    "summaryModelId",
    "autoCompact",
    "compactAt",
    "idleCompact",
    "idleCompactMinutes",
    "memoryEnabled",
    "memoryTokens",
];
const CHAT: &[&str] = &[
    "modelId",
    "modelThinking",
    "defaultPermission",
    "childrenEnabled",
    "chatNotification",
];
const BOT: &[&str] = &[
    "modelId",
    "modelThinking",
    "defaultPermission",
    "notifyNeedsYou",
    "notifyResults",
    "notifyChannel",
    "botApprovalMinutes",
    "botRunMinutes",
    "botFailureLimit",
    "botRoundLimit",
];

/// One native settings view. All values are authoritative reads and mutations
/// are one-at-a-time explicit user commands, with no automatic retry.
pub struct SettingsController {
    scope: SettingsScope,
    next: u64,
    requests: VecDeque<SettingsRequest>,
    pending: BTreeMap<u64, Pending>,
    dirty: bool,
    pub settings: Option<Value>,
    pub page: Option<Value>,
    pub instructions: Option<String>,
    pub memories: Vec<Value>,
    pub folders: Option<Value>,
    pub usage: Option<Value>,
    pub spending: Option<Value>,
    pub error: Option<String>,
    usage_group: String,
    usage_month: Option<String>,
}
impl SettingsController {
    pub fn new(scope: SettingsScope) -> Result<Self, String> {
        if !scope.valid() {
            return Err("Invalid Agent settings scope".into());
        }
        let mut c = Self {
            scope,
            next: 1,
            requests: VecDeque::new(),
            pending: BTreeMap::new(),
            dirty: false,
            settings: None,
            page: None,
            instructions: None,
            memories: vec![],
            folders: None,
            usage: None,
            spending: None,
            error: None,
            usage_group: "owner".into(),
            usage_month: None,
        };
        c.refresh();
        Ok(c)
    }
    pub fn scope(&self) -> &SettingsScope {
        &self.scope
    }
    pub fn take_requests(&mut self) -> Vec<SettingsRequest> {
        self.requests.drain(..).collect()
    }
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
    fn request(&mut self, p: Pending, op: &str, value: Value) {
        let Some(next) = self.next.checked_add(1) else {
            self.error = Some("Settings request id exhausted; reopen view".into());
            return;
        };
        let id = self.next;
        self.next = next;
        self.pending.insert(id, p);
        self.requests.push_back(SettingsRequest {
            id,
            scope: self.scope.clone(),
            operation: op.into(),
            value,
        });
    }
    pub fn refresh(&mut self) {
        if self.busy() {
            self.dirty = true;
            return;
        }
        self.dirty = false;
        self.request(Pending::Read, "read", json!({}));
        if let Some(kind) = self.scope.view.kind() {
            self.request(
                Pending::Page,
                "page",
                json!({"scope":self.scope.level.label(),"kind":kind}),
            );
        }
        match self.scope.view {
            SettingsView::PersonalizationSettings => {
                self.request(
                    Pending::Instructions,
                    "instructions",
                    json!({"scope":self.scope.level.label()}),
                );
                self.memories.clear();
                self.request(
                    Pending::Memories { offset: 0 },
                    "memory_list",
                    json!({"status":"active","offset":0}),
                );
            }
            SettingsView::KnowledgeSettings => self.request(Pending::Folders, "folders", json!({})),
            SettingsView::UsageSettings => self.read_usage(),
            SettingsView::LimitSettings => self.request(Pending::Spending, "spending", json!({})),
            _ => {}
        }
    }
    pub fn notify_settings_changed(&mut self, scope: &SettingsScope) {
        if scope == &self.scope {
            self.refresh();
        }
    }
    fn write(&mut self, op: &str, value: Value) -> bool {
        if self.busy() {
            return false;
        }
        self.request(Pending::Mutation, op, value);
        true
    }
    fn defaults_keys(&self) -> &'static [&'static str] {
        match self.scope.view {
            SettingsView::GeneralSettings => GENERAL,
            SettingsView::ChatsSettings => CHAT,
            SettingsView::BotsSettings => BOT,
            _ => &[],
        }
    }
    fn model_known(&self, id: &str) -> bool {
        self.settings.as_ref().is_some_and(|s| {
            rows(s, "models").iter().any(|m| {
                string(m, "id") == Some(id)
                    && m.get("tools").and_then(Value::as_bool) != Some(false)
            })
        })
    }
    fn connection_known(&self, id: &str) -> Option<&Value> {
        self.settings.as_ref().and_then(|s| {
            rows(s, "connections")
                .iter()
                .find(|c| string(c, "id") == Some(id))
        })
    }
    pub fn set_default(&mut self, key: &str, value: Value) -> bool {
        let Some(kind) = self.scope.view.kind() else {
            return false;
        };
        if !self.defaults_keys().contains(&key) || self.page.is_none() {
            return false;
        }
        let valid = match key {
            "modelId" | "childModelId" | "summaryModelId" => {
                value.is_null() || value.as_str().is_some_and(|m| self.model_known(m))
            }
            "defaultPermission" => value
                .as_str()
                .is_some_and(|v| ["read_only", "auto", "full"].contains(&v)),
            "chatNotification" => value
                .as_str()
                .is_some_and(|v| ["never", "background", "always"].contains(&v)),
            "modelThinking" => value.as_object().is_some_and(|m| {
                m.iter()
                    .all(|(id, v)| self.model_known(id) && v.is_string())
            }),
            "notifyChannel" => value.as_str().is_some_and(|v| {
                v.is_empty()
                    || self.page.as_ref().is_some_and(|p| {
                        rows(p, "channels")
                            .iter()
                            .any(|c| string(c, "id") == Some(v))
                    })
            }),
            "autoCompact" | "idleCompact" | "memoryEnabled" | "childrenEnabled"
            | "notifyNeedsYou" | "notifyResults" => value.is_boolean(),
            "compactAt" => value.as_u64().is_some_and(|n| (1..=100).contains(&n)),
            "idleCompactMinutes" | "memoryTokens" | "botApprovalMinutes" | "botRoundLimit" => {
                value.as_u64().is_some_and(|n| n > 0)
            }
            "botRunMinutes" | "botFailureLimit" => value.as_u64().is_some(),
            _ => false,
        };
        if !valid {
            return false;
        }
        let mut changes = serde_json::Map::new();
        changes.insert(key.into(), value);
        self.write(
            "set_defaults",
            json!({"scope":self.scope.level.label(),"kind":kind,"changes":changes}),
        )
    }
    pub fn reset_default(&mut self, key: &str) -> bool {
        let Some(kind) = self.scope.view.kind() else {
            return false;
        };
        if self.scope.level != Level::Workspace
            || !self.defaults_keys().contains(&key)
            || !self
                .page
                .as_ref()
                .and_then(|p| p.get("overrides"))
                .is_some_and(|o| o.get(key).is_some())
        {
            return false;
        }
        self.write(
            "set_defaults",
            json!({"scope":"workspace","kind":kind,"reset":key}),
        )
    }
    pub fn save_instructions(&mut self, text: &str) -> bool {
        if self.scope.view != SettingsView::PersonalizationSettings
            || self.instructions.is_none()
            || text.len() > 1024 * 1024
        {
            return false;
        }
        self.write(
            "instructions",
            json!({"scope":self.scope.level.label(),"text":text}),
        )
    }
    pub fn memory_edit(&mut self, id: &str, rev: u64, body: &str, remove: bool) -> bool {
        if self.scope.view != SettingsView::PersonalizationSettings
            || !self.memories.iter().any(|m| {
                string(m, "id") == Some(id)
                    && m["revision"].as_u64() == Some(rev)
                    && (self.scope.level == Level::Global
                        || m.get("workspaceId").and_then(Value::as_str)
                            == self.scope.workspace_id.as_deref())
            })
        {
            return false;
        }
        self.write(
            "memory_edit",
            json!({"memoryId":id,"expectedRevision":rev,"body":body,"delete":remove}),
        )
    }
    /// Existing local-provider creation only (no credential handling or
    /// silently retargeting an existing connection). Original validates URL.
    pub fn add_local_connection(
        &mut self,
        id: &str,
        name: &str,
        protocol: &str,
        base: &str,
    ) -> bool {
        if self.scope.view != SettingsView::ModelsSettings
            || self.settings.is_none()
            || !valid_nonempty(id)
            || !valid_nonempty(name)
            || !valid_nonempty(base)
            || self.connection_known(id).is_some()
            || !["openai", "ollama"].contains(&protocol)
        {
            return false;
        }
        let provider = if protocol == "ollama" {
            "ollama"
        } else {
            "lmstudio"
        };
        self.write("put_connection",json!({"id":id,"name":name,"providerId":provider,"kind":"local","protocol":protocol,"site":null,"baseUrl":base,"secretRef":null}))
    }
    pub fn add_model(
        &mut self,
        id: &str,
        connection: &str,
        name: &str,
        window: u64,
        output: u64,
        tools: bool,
    ) -> bool {
        if self.scope.view != SettingsView::ModelsSettings
            || !valid_nonempty(id)
            || !valid_nonempty(name)
            || window < 4
            || output == 0
            || output > window / 4
            || self.connection_known(connection).is_none()
            || self.settings.as_ref().is_some_and(|s| {
                rows(s, "models")
                    .iter()
                    .any(|m| string(m, "id") == Some(id))
            })
        {
            return false;
        }
        self.write("put_model",json!({"id":id,"connectionId":connection,"model":name,"contextWindow":window,"maxOutputTokens":output,"tools":tools,"searchMode":"talyx"}))
    }
    pub fn delete_model(&mut self, id: &str) -> bool {
        if self.scope.view != SettingsView::ModelsSettings
            || !self.settings.as_ref().is_some_and(|s| {
                rows(s, "models")
                    .iter()
                    .any(|m| string(m, "id") == Some(id))
            })
        {
            return false;
        }
        self.write("delete_model", json!({"id":id}))
    }
    pub fn delete_local_connection(&mut self, id: &str) -> bool {
        if self.scope.view != SettingsView::ModelsSettings
            || !self.connection_known(id).is_some_and(|c| {
                string(c, "kind") == Some("local") && c.get("secretRef").is_none_or(Value::is_null)
            })
        {
            return false;
        }
        self.write("delete_connection", json!({"id":id}))
    }
    /// A freshly typed key for a presently known original connection only.
    /// No generated local secret references, persistent storage or logs.
    pub fn replace_connection_credential(&mut self, id: &str, key: String) -> bool {
        if self.scope.view != SettingsView::ModelsSettings || key.is_empty() {
            return false;
        }
        let Some(reference) = self
            .connection_known(id)
            .and_then(|c| string(c, "secretRef"))
            .map(str::to_owned)
        else {
            return false;
        };
        self.write(
            "credential",
            json!({"reference":reference,"connectionId":id,"value":key}),
        )
    }
    pub fn configure_search(&mut self, mode: &str, source: &str) -> bool {
        if self.scope.view != SettingsView::SearchSettings || !["auto", "fixed"].contains(&mode) {
            return false;
        }
        let Some(search) = self.settings.as_ref().and_then(|s| s.get("search")) else {
            return false;
        };
        let prices = search.get("prices").cloned().unwrap_or(json!({}));
        let (provider, secret, connection) = match source {
            "exa" => ("exa".into(), Value::Null, Value::Null),
            "tavily"
                if string(search, "secretRef") == Some("search.tavily")
                    && search
                        .get("credential")
                        .is_some_and(|v| yes(v, "configured")) =>
            {
                ("tavily".into(), json!("search.tavily"), Value::Null)
            }
            id if mode == "fixed" => {
                let Some(c) = self.connection_known(id) else {
                    return false;
                };
                let provider = string(c, "providerId").unwrap_or("");
                if string(c, "kind") != Some("official")
                    || !["deepseek", "moonshotai", "zhipuai"].contains(&provider)
                {
                    return false;
                }
                (provider.to_owned(), Value::Null, json!(id))
            }
            _ => return false,
        };
        self.write("search",json!({"mode":mode,"provider":provider,"secretRef":secret,"connectionId":connection,"prices":prices}))
    }
    pub fn bind_knowledge_folder(&mut self, path: &str) -> bool {
        // The caller supplies the user's selected folder path; original backend
        // owns canonical validation and policy. New grants start read-only.
        if self.scope.view != SettingsView::KnowledgeSettings
            || self.folders.is_none()
            || !valid_nonempty(path)
        {
            return false;
        }
        self.write("bind_folder", json!({"path":path,"writable":false}))
    }
    fn folder_exists(&self, id: &str) -> bool {
        self.folders.as_ref().is_some_and(|f| {
            rows(f, "folders")
                .iter()
                .any(|r| string(r, "id") == Some(id))
        })
    }
    pub fn set_folder_access(&mut self, id: &str, writable: bool) -> bool {
        if self.scope.view != SettingsView::KnowledgeSettings || !self.folder_exists(id) {
            return false;
        }
        self.write("folder_access", json!({"id":id,"writable":writable}))
    }
    pub fn unbind_folder(&mut self, id: &str) -> bool {
        if self.scope.view != SettingsView::KnowledgeSettings || !self.folder_exists(id) {
            return false;
        }
        self.write("unbind_folder", json!({"id":id}))
    }
    pub fn select_usage(&mut self, group: &str, month: Option<&str>) -> bool {
        if self.scope.view != SettingsView::UsageSettings
            || !["day", "workspace", "owner", "model"].contains(&group)
            || self.busy()
        {
            return false;
        }
        self.usage_group = group.into();
        self.usage_month = month.filter(|m| !m.is_empty()).map(str::to_owned);
        self.read_usage();
        true
    }
    fn read_usage(&mut self) {
        let mut body = json!({"groupBy":self.usage_group});
        if let Some(m) = &self.usage_month {
            body["month"] = json!(m);
        }
        self.request(Pending::Usage, "read_usage", body);
    }
    pub fn spending_limit(&mut self, limit: Option<&str>) -> bool {
        if self.scope.view != SettingsView::LimitSettings {
            return false;
        }
        if limit.is_some_and(|v| {
            v.parse::<f64>()
                .ok()
                .is_none_or(|n| !n.is_finite() || n < 0.)
        }) {
            return false;
        }
        let Some(usage) = self.settings.as_ref().and_then(|s| s.get("usage")) else {
            return false;
        };
        let Some(zone) = string(usage, "timezone") else {
            return false;
        };
        let Some(currency) = string(usage, "currency") else {
            return false;
        };
        self.write(
            "usage",
            json!({"timezone":zone,"currency":currency,"monthlyLimit":limit}),
        )
    }
    pub fn accept(&mut self, r: SettingsResponse) -> Result<(), String> {
        if r.scope != self.scope {
            return Err("Foreign or stale settings response".into());
        }
        let Some(p) = self.pending.remove(&r.id) else {
            return Err("Unknown or duplicate settings response".into());
        };
        let v = match r.result {
            Ok(v) => v,
            Err(e) => {
                let error = string(&e, "message")
                    .unwrap_or("Original settings request refused")
                    .to_owned();
                self.error = Some(error.clone());
                return Err(error);
            }
        };
        match p {
            Pending::Read => {
                if !v.is_object()
                    || !v.get("connections").is_some_and(Value::is_array)
                    || !v.get("models").is_some_and(Value::is_array)
                {
                    return Err("Invalid original settings".into());
                }
                self.settings = Some(v);
            }
            Pending::Page => {
                if !v.get("defaults").is_some_and(Value::is_object)
                    || !v.get("overrides").is_some_and(Value::is_object)
                {
                    return Err("Invalid defaults page".into());
                }
                self.page = Some(v);
            }
            Pending::Instructions => {
                self.instructions = Some(v.as_str().ok_or("Invalid instructions result")?.into());
            }
            Pending::Memories { offset } => {
                let items = v
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or("Invalid memory page")?;
                for item in items {
                    let id = string(item, "id").ok_or("Missing memory identity")?;
                    let workspace = item.get("workspaceId").and_then(Value::as_str);
                    if workspace.is_some() && workspace != self.scope.workspace_id.as_deref() {
                        return Err("Foreign memory".into());
                    }
                    if !self.memories.iter().any(|m| string(m, "id") == Some(id)) {
                        self.memories.push(item.clone());
                    }
                }
                if let Some(next) = v.get("nextOffset").and_then(Value::as_u64) {
                    if next <= offset {
                        return Err("Invalid memory cursor".into());
                    }
                    self.request(
                        Pending::Memories { offset: next },
                        "memory_list",
                        json!({"status":"active","offset":next}),
                    );
                }
            }
            Pending::Folders => {
                self.folders = Some(v);
            }
            Pending::Usage => {
                self.usage = Some(v);
            }
            Pending::Spending => {
                self.spending = Some(v);
            }
            Pending::Mutation => {
                self.error = None;
                self.refresh();
            }
        }
        if self.dirty && !self.busy() {
            self.refresh();
        }
        Ok(())
    }
}

/// Functional settings view interior; outer settings navigation belongs to Shell.
/// Advanced official/relay provider creation and model discovery still use the
/// original view. This implementation never sends a network test automatically.
#[derive(Default)]
pub struct AgentSettingsPane {
    pending_default: Option<(String, Value)>,
    instruction_draft: String,
    instruction_loaded: Option<String>,
    memory_edit: Option<(String, u64)>,
    memory_body: String,
    memory_delete: Option<(String, u64, String)>,
    connection_id: String,
    connection_name: String,
    connection_url: String,
    connection_protocol: String,
    selected_connection: String,
    model_id: String,
    model_name: String,
    model_window: u64,
    model_output: u64,
    model_tools: bool,
    model_delete: Option<String>,
    credential_id: Option<String>,
    credential: String,
    folder_path: String,
    grant: Option<String>,
    budget: String,
    confirm_budget: bool,
    usage_group: String,
    usage_month: String,
    search_mode: String,
    search_source: String,
}
impl AgentSettingsPane {
    pub fn new() -> Self {
        Self {
            connection_protocol: "openai".into(),
            model_window: 32000,
            model_output: 4096,
            model_tools: true,
            usage_group: "owner".into(),
            search_mode: "auto".into(),
            search_source: "exa".into(),
            ..Default::default()
        }
    }
    pub fn show(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        ui.horizontal(|ui| {
            ui.heading(c.scope.view.title());
            ui.label(c.scope.level.label());
            if ui.button("Reload").clicked() {
                c.refresh();
            }
            if c.busy() {
                ui.spinner();
            }
        });
        if let Some(e) = &c.error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
        ScrollArea::vertical()
            .id_salt("native-agent-settings")
            .show(ui, |ui| match c.scope.view {
                SettingsView::GeneralSettings
                | SettingsView::ChatsSettings
                | SettingsView::BotsSettings => self.defaults(ui, c),
                SettingsView::PersonalizationSettings => self.personalization(ui, c),
                SettingsView::ModelsSettings => self.models(ui, c),
                SettingsView::SearchSettings => self.search(ui, c),
                SettingsView::SkillsSettings => self.skills(ui, c),
                SettingsView::KnowledgeSettings => self.knowledge(ui, c),
                SettingsView::UsageSettings => self.usage(ui, c),
                SettingsView::LimitSettings => self.limit(ui, c),
            });
    }
    fn defaults(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        let Some(page) = c.page.clone() else {
            ui.weak("Loading original defaults");
            return;
        };
        let defaults = &page["defaults"];
        let models = c
            .settings
            .as_ref()
            .map(|s| rows(s, "models").to_vec())
            .unwrap_or_default();
        for key in c.defaults_keys() {
            ui.push_id(key, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(*key);
                    let current = &defaults[*key];
                    if key.ends_with("ModelId") || *key == "modelId" {
                        let mut selection = current.as_str().unwrap_or("").to_owned();
                        egui::ComboBox::from_id_salt("model")
                            .selected_text(if selection.is_empty() {
                                "None".into()
                            } else {
                                selection.clone()
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut selection, String::new(), "None");
                                for m in &models {
                                    if m.get("tools").and_then(Value::as_bool) != Some(false) {
                                        ui.selectable_value(
                                            &mut selection,
                                            label(m, "id"),
                                            label(m, "model"),
                                        );
                                    }
                                }
                            });
                        if selection != current.as_str().unwrap_or("") {
                            c.set_default(
                                key,
                                if selection.is_empty() {
                                    Value::Null
                                } else {
                                    json!(selection)
                                },
                            );
                        }
                    } else if let Some(mut checked) = current.as_bool() {
                        if ui
                            .add_enabled(!c.busy(), egui::Checkbox::new(&mut checked, ""))
                            .changed()
                        {
                            c.set_default(key, json!(checked));
                        }
                    } else if let Some(mut number) = current.as_u64() {
                        if ui
                            .add_enabled(
                                !c.busy(),
                                egui::DragValue::new(&mut number).range(0..=100000),
                            )
                            .changed()
                        {
                            c.set_default(key, json!(number));
                        }
                    } else if *key == "defaultPermission" || *key == "chatNotification" {
                        let options: &[&str] = if *key == "defaultPermission" {
                            &["read_only", "auto", "full"]
                        } else {
                            &["never", "background", "always"]
                        };
                        let mut current_option = current.as_str().unwrap_or("").to_owned();
                        egui::ComboBox::from_id_salt("choice")
                            .selected_text(&current_option)
                            .show_ui(ui, |ui| {
                                for value in options {
                                    ui.selectable_value(
                                        &mut current_option,
                                        (*value).to_owned(),
                                        *value,
                                    );
                                }
                            });
                        if current_option != current.as_str().unwrap_or("") {
                            if *key == "defaultPermission" {
                                self.pending_default = Some(((*key).into(), json!(current_option)));
                            } else {
                                c.set_default(key, json!(current_option));
                            }
                        }
                    } else if *key == "notifyChannel" {
                        let mut selected = current.as_str().unwrap_or("").to_owned();
                        egui::ComboBox::from_id_salt("channel")
                            .selected_text(if selected.is_empty() {
                                "None".into()
                            } else {
                                selected.clone()
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut selected, String::new(), "None");
                                for channel in rows(&page, "channels") {
                                    ui.selectable_value(
                                        &mut selected,
                                        label(channel, "id"),
                                        label(channel, "name"),
                                    );
                                }
                            });
                        if selected != current.as_str().unwrap_or("") {
                            self.pending_default = Some(((*key).into(), json!(selected)));
                        }
                    } else if *key == "modelThinking" {
                        let model = string(defaults, "modelId").unwrap_or("");
                        if let Some(m) = models.iter().find(|m| string(m, "id") == Some(model)) {
                            let levels = m
                                .pointer("/thinkingSchema/properties/effort/enum")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            let mut choice = current
                                .get(model)
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            egui::ComboBox::from_id_salt("thinking")
                                .selected_text(&choice)
                                .show_ui(ui, |ui| {
                                    for level in levels.iter().filter_map(Value::as_str) {
                                        ui.selectable_value(&mut choice, level.to_owned(), level);
                                    }
                                });
                            if !choice.is_empty()
                                && Some(choice.as_str())
                                    != current.get(model).and_then(Value::as_str)
                            {
                                let mut updated = current.clone();
                                if !updated.is_object() {
                                    updated = json!({});
                                }
                                updated[model] = json!(choice);
                                c.set_default(key, updated);
                            }
                        }
                    } else {
                        ui.label(current.to_string());
                    }
                    if c.scope.level == Level::Workspace
                        && page["overrides"].get(*key).is_some()
                        && ui.button("Reset to global").clicked()
                    {
                        c.reset_default(key);
                    }
                });
            });
        }
        if let Some((key, value)) = self.pending_default.clone() {
            ui.colored_label(
                Color32::YELLOW,
                format!("Confirm {key} = {value} for this scope (affects new runs)?"),
            );
            ui.horizontal(|ui| {
                if ui.button("Confirm").clicked() && c.set_default(&key, value) {
                    self.pending_default = None;
                }
                if ui.button("Cancel").clicked() {
                    self.pending_default = None;
                }
            });
        }
    }
    fn personalization(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        ui.heading("Instructions");
        if let Some(saved) = &c.instructions {
            if self.instruction_loaded.as_ref() != Some(saved) {
                self.instruction_loaded = Some(saved.clone());
                self.instruction_draft = saved.clone();
            }
            ui.add(
                TextEdit::multiline(&mut self.instruction_draft)
                    .desired_rows(8)
                    .desired_width(ui.available_width()),
            );
            if ui
                .add_enabled(
                    !c.busy() && self.instruction_draft != *saved,
                    egui::Button::new("Save instructions"),
                )
                .clicked()
            {
                c.save_instructions(&self.instruction_draft);
            }
        }
        ui.separator();
        ui.heading("Memories");
        let scope = c.scope.clone();
        for m in c.memories.clone().into_iter().filter(|m| {
            scope.level == Level::Global
                || m.get("workspaceId").and_then(Value::as_str) == scope.workspace_id.as_deref()
        }) {
            let id = label(&m, "id");
            let rev = m["revision"].as_u64().unwrap_or(0);
            let body = label(&m, "body");
            ui.push_id(&id, |ui| {
                ui.label(&body);
                ui.small(label(&m, "scope"));
                if self.memory_edit.as_ref() == Some(&(id.clone(), rev)) {
                    ui.add(TextEdit::multiline(&mut self.memory_body).desired_rows(2));
                    if ui.button("Save memory").clicked()
                        && c.memory_edit(&id, rev, &self.memory_body, false)
                    {
                        self.memory_edit = None;
                    }
                } else if ui.button("Edit").clicked() {
                    self.memory_edit = Some((id.clone(), rev));
                    self.memory_body = body.clone();
                }
                if ui.button("Delete…").clicked() {
                    self.memory_delete = Some((id.clone(), rev, body));
                }
            });
        }
        if let Some((id, rev, body)) = self.memory_delete.clone() {
            ui.colored_label(Color32::YELLOW, "Delete this memory?");
            ui.horizontal(|ui| {
                if ui.button("Confirm delete").clicked() && c.memory_edit(&id, rev, &body, true) {
                    self.memory_delete = None;
                }
                if ui.button("Cancel").clicked() {
                    self.memory_delete = None;
                }
            });
        }
    }
    fn models(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        let Some(data) = c.settings.clone() else {
            return;
        };
        ui.heading("Connections");
        for connection in rows(&data, "connections") {
            let id = label(connection, "id");
            ui.push_id(&id, |ui| {
                ui.label(format!(
                    "{} · {} · {}",
                    label(connection, "name"),
                    label(connection, "kind"),
                    label(connection, "protocol")
                ));
                ui.small(label(connection, "baseUrl"));
                if connection
                    .get("credential")
                    .is_some_and(|v| yes(v, "configured"))
                {
                    ui.small("Credential configured");
                }
                if connection
                    .get("secretRef")
                    .and_then(Value::as_str)
                    .is_some()
                    && ui.button("Replace key…").clicked()
                {
                    self.credential_id = Some(id.clone());
                    self.credential.clear();
                }
                if string(connection, "kind") == Some("local")
                    && ui.button("Remove local connection…").clicked()
                {
                    self.model_delete = Some(format!("connection:{id}"));
                }
            });
        }
        if let Some(id) = self.credential_id.clone() {
            ui.label("New key (sent once to original credential authority)");
            ui.add(TextEdit::singleline(&mut self.credential).password(true));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.credential.is_empty() && !c.busy(),
                        egui::Button::new("Replace key"),
                    )
                    .clicked()
                {
                    if c.replace_connection_credential(&id, std::mem::take(&mut self.credential)) {
                        self.credential_id = None;
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.credential.clear();
                    self.credential_id = None;
                }
            });
        }
        ui.collapsing("Add local connection", |ui| {
            ui.add(TextEdit::singleline(&mut self.connection_id).hint_text("Unique id"));
            ui.add(TextEdit::singleline(&mut self.connection_name).hint_text("Name"));
            ui.add(TextEdit::singleline(&mut self.connection_url).hint_text("Base URL"));
            egui::ComboBox::from_id_salt("local-protocol")
                .selected_text(&self.connection_protocol)
                .show_ui(ui, |ui| {
                    for protocol in ["openai", "ollama"] {
                        ui.selectable_value(
                            &mut self.connection_protocol,
                            protocol.into(),
                            protocol,
                        );
                    }
                });
            if ui.button("Create connection").clicked() {
                c.add_local_connection(
                    &self.connection_id,
                    &self.connection_name,
                    &self.connection_protocol,
                    &self.connection_url,
                );
            }
        });
        ui.heading("Models");
        for model in rows(&data, "models") {
            let id = label(model, "id");
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} · {}",
                    label(model, "model"),
                    label(model, "connectionId")
                ));
                ui.small(format!(
                    "Context {} · output {}",
                    model["contextWindow"], model["maxOutputTokens"]
                ));
                if ui.button("Remove…").clicked() {
                    self.model_delete = Some(format!("model:{id}"));
                }
            });
        }
        ui.collapsing("Add model", |ui| {
            egui::ComboBox::from_id_salt("connection-select")
                .selected_text(&self.selected_connection)
                .show_ui(ui, |ui| {
                    for connection in rows(&data, "connections") {
                        ui.selectable_value(
                            &mut self.selected_connection,
                            label(connection, "id"),
                            label(connection, "name"),
                        );
                    }
                });
            ui.add(TextEdit::singleline(&mut self.model_id).hint_text("Unique model id"));
            ui.add(TextEdit::singleline(&mut self.model_name).hint_text("Provider model name"));
            ui.horizontal(|ui| {
                ui.label("Context");
                ui.add(egui::DragValue::new(&mut self.model_window).range(4..=10_000_000));
                ui.label("Output reserve");
                ui.add(egui::DragValue::new(&mut self.model_output).range(1..=1_000_000));
            });
            ui.checkbox(&mut self.model_tools, "Supports tools");
            if ui.button("Create model").clicked() {
                c.add_model(
                    &self.model_id,
                    &self.selected_connection,
                    &self.model_name,
                    self.model_window,
                    self.model_output,
                    self.model_tools,
                );
            }
        });
        if let Some(target) = self.model_delete.clone() {
            ui.colored_label(
                Color32::YELLOW,
                format!("Remove {target}? Existing chats may need another model."),
            );
            ui.horizontal(|ui| {
                if ui.button("Confirm remove").clicked() {
                    let ok = if let Some(id) = target.strip_prefix("model:") {
                        c.delete_model(id)
                    } else if let Some(id) = target.strip_prefix("connection:") {
                        c.delete_local_connection(id)
                    } else {
                        false
                    };
                    if ok {
                        self.model_delete = None;
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.model_delete = None;
                }
            });
        }
        ui.weak("Official/relay setup, provider discovery, connection test and advanced model pricing remain in the original settings.");
    }
    fn search(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        let Some(data) = c.settings.clone() else {
            return;
        };
        let search = &data["search"];
        ui.label(format!(
            "Current: {} / {}",
            label(search, "mode"),
            label(search, "provider")
        ));
        egui::ComboBox::from_id_salt("search-mode")
            .selected_text(&self.search_mode)
            .show_ui(ui, |ui| {
                for mode in ["auto", "fixed"] {
                    ui.selectable_value(&mut self.search_mode, mode.into(), mode);
                }
            });
        egui::ComboBox::from_id_salt("search-provider")
            .selected_text(&self.search_source)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.search_source, "exa".into(), "Exa");
                if string(search, "secretRef") == Some("search.tavily")
                    && search
                        .get("credential")
                        .is_some_and(|v| yes(v, "configured"))
                {
                    ui.selectable_value(
                        &mut self.search_source,
                        "tavily".into(),
                        "Tavily (configured)",
                    );
                }
                for connection in rows(&data, "connections") {
                    if string(connection, "kind") == Some("official")
                        && matches!(
                            string(connection, "providerId"),
                            Some("deepseek" | "moonshotai" | "zhipuai")
                        )
                    {
                        ui.selectable_value(
                            &mut self.search_source,
                            label(connection, "id"),
                            label(connection, "name"),
                        );
                    }
                }
            });
        if ui.button("Apply search settings").clicked() {
            c.configure_search(&self.search_mode, &self.search_source);
        }
        ui.weak("Tavily initial credential setup and search price configuration remain original settings.");
    }
    fn skills(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        if let Some(s) = c.settings.as_ref().and_then(|s| s.get("skills")) {
            for skill in rows(s, "items") {
                ui.label(RichText::new(label(skill, "name")).strong());
                ui.label(label(skill, "description"));
            }
        }
    }
    fn knowledge(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        if let Some(f) = c.folders.clone() {
            if let Some(path) = string(&f, "workspaceFolder") {
                ui.small(format!("Current workspace: {path}"));
            }
            for row in rows(&f, "folders") {
                let id = label(row, "id");
                let writable = row
                    .get("writable")
                    .is_some_and(|v| v.as_bool() == Some(true) || v.as_u64() == Some(1));
                ui.horizontal_wrapped(|ui| {
                    ui.label(label(row, "path"));
                    ui.small(if writable {
                        "Read and write"
                    } else {
                        "Read only"
                    });
                    if writable {
                        if ui.button("Read only").clicked() {
                            c.set_folder_access(&id, false);
                        }
                    } else if ui.button("Grant write…").clicked() {
                        self.grant = Some(id.clone());
                    }
                    if ui.button("Remove").clicked() {
                        c.unbind_folder(&id);
                    }
                });
            }
            if let Some(id) = self.grant.clone() {
                ui.colored_label(
                    Color32::YELLOW,
                    "Grant Agent write access to this known folder?",
                );
                ui.horizontal(|ui| {
                    if ui.button("Confirm").clicked() && c.set_folder_access(&id, true) {
                        self.grant = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.grant = None;
                    }
                });
            }
            ui.add(
                TextEdit::singleline(&mut self.folder_path).hint_text("Folder path chosen by user"),
            );
            if ui.button("Add read-only folder").clicked() {
                c.bind_knowledge_folder(&self.folder_path);
            }
        }
    }
    fn usage(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        egui::ComboBox::from_id_salt("usage-group")
            .selected_text(&self.usage_group)
            .show_ui(ui, |ui| {
                for group in ["day", "workspace", "owner", "model"] {
                    ui.selectable_value(&mut self.usage_group, group.into(), group);
                }
            });
        ui.add(
            TextEdit::singleline(&mut self.usage_month).hint_text("Month YYYY-MM (blank current)"),
        );
        if ui.button("Read usage").clicked() {
            c.select_usage(&self.usage_group, Some(&self.usage_month));
        }
        if let Some(data) = &c.usage {
            for group in rows(data, "groups") {
                ui.group(|ui| {
                    let label_text = string(group, "label")
                        .or_else(|| string(group, "key"))
                        .unwrap_or("Unassigned");
                    ui.label(label_text);
                    ui.small(format!(
                        "Requests {} · Input {} · Output {}",
                        group["requests"], group["inputTokens"], group["outputTokens"]
                    ));
                    ui.label(format!("Amounts: {}", group["amounts"]));
                    if group["tokenOnlyRequests"].as_u64().unwrap_or(0) > 0 {
                        ui.small("Unpriced requests present");
                    }
                });
            }
        }
    }
    fn limit(&mut self, ui: &mut Ui, c: &mut SettingsController) {
        if let Some(usage) = c.settings.as_ref().and_then(|s| s.get("usage")) {
            ui.label(format!(
                "Current limit: {} {}",
                usage["monthlyLimit"],
                label(usage, "currency")
            ));
        }
        if let Some(spending) = &c.spending {
            ui.label(format!("Spent this month: {}", spending["spent"]));
            for bot in rows(spending, "bots") {
                ui.small(format!(
                    "{}: {} / {}",
                    label(bot, "name"),
                    bot["spent"],
                    bot["monthlyLimit"]
                ));
            }
        }
        ui.add(
            TextEdit::singleline(&mut self.budget)
                .hint_text("Monthly amount (blank disables limit)"),
        );
        if ui.button("Review change").clicked() {
            self.confirm_budget = true;
        }
        if self.confirm_budget {
            ui.colored_label(
                Color32::YELLOW,
                if self.budget.trim().is_empty() {
                    "Disable overall spending limit?"
                } else {
                    "Set new overall monthly limit?"
                },
            );
            ui.horizontal(|ui| {
                if ui.button("Confirm").clicked()
                    && c.spending_limit(if self.budget.trim().is_empty() {
                        None
                    } else {
                        Some(self.budget.trim())
                    })
                {
                    self.confirm_budget = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_budget = false;
                }
            });
        }
    }
}
