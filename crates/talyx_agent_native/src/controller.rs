use crate::attachment::{
    AttachmentPickerIntent, CHUNK_BYTES, PickedAttachment, PickedAttachmentInfo, RawUpload, base64,
};
use crate::bot_experience::{
    ExperienceDocument, ExperienceFile, ExperienceFolderChoice, ExperienceMode, ExperienceSession,
    folder_from_entry, parse_folders, valid_folder,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub workspace_id: String,
    pub panel_id: String,
    pub generation: u64,
}
impl Scope {
    fn valid(&self) -> bool {
        !self.workspace_id.is_empty() && !self.panel_id.is_empty() && self.generation != 0
    }
}
/// Shell executes a navigation intent only after verifying the still-current
/// original scope. No native browser, OS file, panel or provider calls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum NavigationTarget {
    Panel {
        panel_type: String,
        panel_id: String,
    },
    Object {
        module: String,
        panel_type: String,
        object_id: String,
    },
    Source {
        url: String,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationIntent {
    pub scope: Scope,
    pub conversation_id: String,
    pub target: NavigationTarget,
}
fn source_target(url: &str) -> Option<NavigationTarget> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    Some(NavigationTarget::Source {
        url: parsed.to_string(),
    })
}
fn exact_target(v: &Value, kind: &str) -> Option<NavigationTarget> {
    let required = |key: &str| {
        v.get(key)?
            .as_str()
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
    };
    match kind {
        "source" => source_target(v.get("url")?.as_str()?),
        "panel" => Some(NavigationTarget::Panel {
            panel_type: required("type")?,
            panel_id: required("panelId")?,
        }),
        "object" => Some(NavigationTarget::Object {
            module: required("module")?,
            panel_type: required("panelType")?,
            object_id: required("objectId")?,
        }),
        _ => None,
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Chats,
    Bots,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_line_id: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for PanelState {
    fn default() -> Self {
        Self {
            mode: None,
            conversation_id: None,
            object_id: None,
            bot_line_id: None,
            extra: BTreeMap::new(),
        }
    }
}
impl PanelState {
    pub fn mode(&self) -> Mode {
        self.mode.unwrap_or(if self.bot_line_id.is_some() {
            Mode::Bots
        } else {
            Mode::Chats
        })
    }
    pub fn chat_selection(&self) -> Option<&str> {
        self.conversation_id
            .as_deref()
            .or(self.object_id.as_deref())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Conversation,
    Settings,
    Bots,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: u64,
    pub scope: Scope,
    pub route: Route,
    pub operation: String,
    pub value: Value,
}
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut b = f.debug_struct("Request");
        b.field("id", &self.id)
            .field("scope", &self.scope)
            .field("route", &self.route)
            .field("operation", &self.operation);
        if self.operation == "upload_chunk" {
            b.field("value", &"<attachment bytes omitted>");
        } else if self.operation == "experience_save_file" {
            b.field("value", &"<private experience content omitted>");
        } else {
            b.field("value", &self.value);
        }
        b.finish()
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub id: u64,
    pub scope: Scope,
    pub result: Result<Value, Value>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    ConversationChanged {
        workspace_id: String,
        conversation_id: String,
    },
    BotsChanged {
        workspace_id: String,
    },
    SettingsChanged,
    Reopen,
}
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    List {
        offset: u64,
    },
    Restore {
        selected: String,
    },
    Read {
        chat: String,
        before: Option<f64>,
    },
    Events {
        chat: String,
        after: u64,
    },
    Settings,
    Bots,
    BotThread {
        line: String,
    },
    BotCreate,
    BotPatch {
        line: String,
    },
    BotDelete {
        line: String,
    },
    BotSend {
        line: String,
        text: String,
    },
    BotStop {
        line: String,
    },
    BotRoutine {
        line: String,
    },
    BotDecision {
        line: String,
    },
    BotLibrary {
        line: String,
        epoch: u64,
    },
    ExperienceRead {
        line: String,
        epoch: u64,
    },
    ExperienceSave {
        line: String,
        epoch: u64,
    },
    ExperienceRollback {
        line: String,
        epoch: u64,
        backup: String,
    },
    Create,
    Update {
        chat: String,
        archive: bool,
    },
    Send {
        chat: String,
        text: String,
        attachments: Vec<String>,
    },
    Search {
        query: String,
    },
    FindFiles {
        chat: String,
        query: String,
    },
    Attach {
        chat: String,
        path: String,
    },
    RemoveAttachment {
        chat: String,
        attachment_id: String,
    },
    RawStart {
        epoch: u64,
    },
    RawChunk {
        epoch: u64,
        end: usize,
    },
    RawFinish {
        epoch: u64,
    },
    RawCleanup {
        chat: String,
    },
    PermissionRules {
        chat: String,
    },
    RevokePermission {
        chat: String,
    },
    ChatDeletePrepare {
        chat: String,
    },
    ChatDelete {
        chat: String,
    },
    ChatExport {
        chat: String,
    },
    ChatFork {
        chat: String,
    },
    ChatRewrite {
        chat: String,
    },
    Reference {
        chat: String,
        card: String,
        reference: Value,
        epoch: u64,
    },
    OpenAttachment {
        chat: String,
    },
    ChildRead {
        chat: String,
        child: String,
        after: u64,
        epoch: u64,
    },
    ChildStop {
        chat: String,
        child: String,
        epoch: u64,
    },
    ChatQueue {
        chat: String,
        text: Option<String>,
    },
    ChatRetry {
        chat: String,
    },
    ChatRevert {
        chat: String,
    },
    Stop {
        chat: String,
    },
    Decide {
        chat: String,
    },
    Plan {
        chat: String,
    },
    Presence,
}
/// Original server-scoped virtual paths; never open these in Rust or
/// reinterpret them as physical host filenames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileChoice {
    pub path: String,
    pub place: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentSelection {
    pub id: String,
    pub label: String,
}

/// The existing scheduled routine route payload. Creating or enabling a
/// routine is an explicit user action; the original worker owns scheduling.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduledRoutine {
    pub name: String,
    pub instruction: String,
    pub when: String,
    pub rrule: String,
    pub zone: String,
    pub active: bool,
}
impl ScheduledRoutine {
    fn valid(&self) -> bool {
        [
            &self.name,
            &self.instruction,
            &self.when,
            &self.rrule,
            &self.zone,
        ]
        .iter()
        .all(|s| !s.trim().is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub conversation: Value,
    pub cards: Vec<Value>,
    pub turns: Vec<Value>,
    pub watermark: u64,
    pub next_before: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildThread {
    pub child: Value,
    pub cards: Vec<Value>,
    pub cursor: u64,
}
fn id(value: &Value) -> Option<&str> {
    value.get("id")?.as_str().filter(|s| !s.is_empty())
}
fn bool_at(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}
fn valid_owned(value: &Value, scope: &Scope, expected: Option<&str>) -> bool {
    id(value).is_some_and(|x| expected.is_none_or(|y| y == x))
        && str_at(value, "workspaceId") == Some(scope.workspace_id.as_str())
}
fn valid_activity(value: &Value) -> bool {
    value.get("running").and_then(Value::as_bool).is_some()
        && value
            .get("waitingApproval")
            .and_then(Value::as_bool)
            .is_some()
}
fn distinct(rows: &[Value]) -> bool {
    let mut seen = BTreeSet::new();
    rows.iter()
        .all(|item| id(item).is_some_and(|key| seen.insert(key)))
}
fn upsert(rows: &mut Vec<Value>, value: Value) {
    let key = id(&value).expect("validated");
    if let Some(idx) = rows.iter().position(|r| id(r) == Some(key)) {
        rows[idx] = value;
    } else {
        rows.push(value);
    }
}
fn valid_turn(value: &Value, scope: &Scope, chat: &str) -> bool {
    valid_owned(value, scope, None) && str_at(value, "conversationId") == Some(chat)
}
fn valid_snapshot(snapshot: &Snapshot, scope: &Scope, chat: &str) -> bool {
    valid_owned(&snapshot.conversation, scope, Some(chat))
        && snapshot
            .conversation
            .get("activity")
            .is_some_and(valid_activity)
        && distinct(&snapshot.cards)
        && distinct(&snapshot.turns)
        && snapshot
            .cards
            .iter()
            .all(|card| str_at(card, "type").is_some_and(|x| !x.is_empty()))
        && snapshot.turns.iter().all(|t| valid_turn(t, scope, chat))
        && snapshot.next_before.is_none_or(|x| x.is_finite())
}

/// Explicitly scoped controller. No network, storage, credentials or provider calls.
/// Host MUST send each Request through its real scoped, authorized private-route API.
/// Before dispatch, Shell must check scope and current panel ownership; a callback
/// from a replaced generation cannot apply to this instance.
pub struct AgentController {
    scope: Scope,
    state: PanelState,
    selected: Option<String>,
    selected_bot: Option<String>,
    requests: VecDeque<Request>,
    pending: BTreeMap<u64, Pending>,
    next_id: u64,
    list_staging: Vec<Value>,
    list_dirty: bool,
    sync_dirty: bool,
    bot_dirty: bool,
    pub conversations: Vec<Value>,
    pub snapshot: Option<Snapshot>,
    pub child_thread: Option<ChildThread>,
    navigation: Vec<NavigationIntent>,
    selected_child: Option<String>,
    child_epoch: u64,
    child_dirty: bool,
    pub settings: Option<Value>,
    pub bots: Option<Value>,
    pub bot_thread: Option<Value>,
    experience_epoch: u64,
    experience: Option<ExperienceSession>,
    experience_folders: Vec<ExperienceFolderChoice>,
    pub error: Option<String>,
    sent_text: Option<(String, String)>,
    sent_bot_text: Option<(String, String)>,
    pub skipped_bot_recipients: Vec<Value>,
    pub search_matches: Option<Vec<String>>,
    search_query: String,
    pub files: Vec<FileChoice>,
    file_query: String,
    attachments: BTreeMap<String, Vec<AttachmentSelection>>,
    attachment_epoch: u64,
    picker_next: u64,
    picker_pending: Option<AttachmentPickerIntent>,
    picker_outbox: Option<AttachmentPickerIntent>,
    picked_attachment: Option<PickedAttachment>,
    raw_upload: Option<RawUpload>,
    pub permission_rules: Vec<Value>,
    pub last_export: Option<String>,
    pub visible: bool,
    pub active: bool,
}
impl AgentController {
    pub fn new(scope: Scope, state: PanelState) -> Result<Self, String> {
        if !scope.valid() {
            return Err("Invalid Agent panel scope".into());
        }
        let mut c = Self {
            scope,
            state,
            selected: None,
            selected_bot: None,
            requests: VecDeque::new(),
            pending: BTreeMap::new(),
            next_id: 1,
            list_staging: vec![],
            list_dirty: false,
            sync_dirty: false,
            bot_dirty: false,
            conversations: vec![],
            snapshot: None,
            child_thread: None,
            navigation: vec![],
            selected_child: None,
            child_epoch: 0,
            child_dirty: false,
            settings: None,
            bots: None,
            bot_thread: None,
            experience_epoch: 1,
            experience: None,
            experience_folders: vec![],
            error: None,
            sent_text: None,
            sent_bot_text: None,
            skipped_bot_recipients: vec![],
            search_matches: None,
            search_query: String::new(),
            files: vec![],
            file_query: String::new(),
            attachments: BTreeMap::new(),
            attachment_epoch: 1,
            picker_next: 1,
            picker_pending: None,
            picker_outbox: None,
            picked_attachment: None,
            raw_upload: None,
            permission_rules: vec![],
            last_export: None,
            visible: false,
            active: false,
        };
        c.request(Pending::Settings, Route::Settings, "read", json!({}));
        if c.mode() == Mode::Chats {
            c.refresh_list();
            if let Some(id) = c.state.chat_selection().map(str::to_owned) {
                c.restore_chat(id);
            }
        } else {
            c.refresh_bots();
        }
        Ok(c)
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn mode(&self) -> Mode {
        self.state.mode()
    }
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }
    pub fn selected_bot(&self) -> Option<&str> {
        self.selected_bot.as_deref()
    }
    pub fn capture_state(&self) -> PanelState {
        self.state.clone()
    }
    pub fn take_requests(&mut self) -> Vec<Request> {
        self.requests.drain(..).collect()
    }
    pub fn sending(&self) -> bool {
        self.any(|p| matches!(p, Pending::Send { .. }))
    }
    pub fn take_sent_text(&mut self) -> Option<(String, String)> {
        self.sent_text.take()
    }
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
    fn any(&self, test: impl Fn(&Pending) -> bool) -> bool {
        self.pending.values().any(test)
    }
    fn request(&mut self, p: Pending, route: Route, op: &str, value: Value) {
        let Some(next) = self.next_id.checked_add(1) else {
            self.error = Some("Request ID exhausted; reopen panel".into());
            return;
        };
        let id = self.next_id;
        self.next_id = next;
        self.pending.insert(id, p);
        self.requests.push_back(Request {
            id,
            scope: self.scope.clone(),
            route,
            operation: op.into(),
            value,
        });
    }
    fn chat_req(&mut self, p: Pending, op: &str, value: Value) {
        self.request(p, Route::Conversation, op, value);
    }
    fn issue_bot_presence(&mut self, line: Option<&str>) {
        self.request(
            Pending::Presence,
            Route::Bots,
            "presence",
            json!({"id":line,"panelId":self.scope.panel_id}),
        );
    }
    fn presence_for(&mut self, chat: String, active: bool, visible: bool) {
        self.chat_req(Pending::Presence,"presence",json!({"conversationId":chat,"panelId":self.scope.panel_id,"active":active,"visible":visible}));
    }
    pub fn presence(&mut self, active: bool, visible: bool) {
        if self.active == active && self.visible == visible {
            return;
        }
        self.active = active;
        self.visible = visible;
        if let Some(chat) = self.selected.clone() {
            self.presence_for(chat, active, visible);
        }
        if self.mode() == Mode::Bots {
            let line = if visible {
                self.selected_bot.clone()
            } else {
                None
            };
            self.issue_bot_presence(line.as_deref());
        }
    }
    /// Call before replacing/removing this panel, then dispatch these old-scope
    /// presence messages using the still-authorized old owner, never the new scope.
    pub fn leave(&mut self) {
        // Shell can query unsaved_experience before retiring a mount.
        self.retire_experience();
        self.retire_attachment_selection();
        self.close_child();
        self.navigation.clear();
        self.presence(false, false);
    }
    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode() == mode {
            return;
        }
        if !self.can_switch_experience() {
            return;
        }
        self.retire_experience();
        self.retire_attachment_selection();
        if let Some(chat) = self.selected.take() {
            self.presence_for(chat, false, false);
        }
        if self.mode() == Mode::Bots {
            self.issue_bot_presence(None);
        }
        self.close_child();
        self.navigation.clear();
        self.snapshot = None;
        self.selected_bot = None;
        self.bot_thread = None;
        self.state.mode = Some(mode);
        match mode {
            Mode::Chats => {
                self.refresh_list();
                if let Some(i) = self.state.chat_selection().map(str::to_owned) {
                    self.restore_chat(i);
                }
            }
            Mode::Bots => {
                self.refresh_bots();
            }
        }
    }
    fn restore_chat(&mut self, selected: String) {
        self.chat_req(
            Pending::Restore {
                selected: selected.clone(),
            },
            "restore_selection",
            json!({"conversationId":selected}),
        );
    }
    fn adopt_chat(&mut self, chat: Option<String>) {
        if self.selected == chat && chat.is_some() {
            return;
        }
        self.retire_attachment_selection();
        if let Some(old) = self.selected.take() {
            self.presence_for(old, false, false);
        }
        self.selected = chat.clone();
        self.files.clear();
        self.file_query.clear();
        self.permission_rules.clear();
        self.last_export = None;
        self.close_child();
        self.navigation.clear();
        self.snapshot = None;
        self.sync_dirty = false;
        self.state.mode = Some(Mode::Chats);
        self.state.conversation_id = chat.clone();
        self.state.object_id = None;
        if let Some(chat) = chat {
            self.presence_for(chat.clone(), self.active, self.visible);
            self.read_chat(chat, None);
        }
    }
    pub fn select_conversation(&mut self, chat: &str) -> bool {
        if self.mode() != Mode::Chats || !self.conversations.iter().any(|x| id(x) == Some(chat)) {
            return false;
        }
        self.adopt_chat(Some(chat.into()));
        true
    }
    pub fn navigate(
        &mut self,
        mode: Mode,
        conversation_id: Option<String>,
        bot_line: Option<String>,
    ) {
        self.set_mode(mode);
        if self.mode() != mode {
            return;
        }
        if mode == Mode::Chats {
            if let Some(chat) = conversation_id.filter(|s| !s.is_empty()) {
                self.state.conversation_id = Some(chat.clone());
                self.state.object_id = None;
                self.restore_chat(chat);
            }
        } else if let Some(line) = bot_line.filter(|s| !s.is_empty()) {
            if self.selected_bot.as_deref() != Some(&line) && !self.can_switch_experience() {
                return;
            }
            self.state.bot_line_id = Some(line.clone());
            if !self.select_bot(&line) {
                self.refresh_bots();
            }
        }
    }
    fn read_chat(&mut self, chat: String, before: Option<f64>) {
        let mut value = json!({"conversationId":chat});
        if let Some(n) = before {
            value["before"] = json!(n);
        }
        self.chat_req(Pending::Read { chat, before }, "read", value);
    }
    fn child_card(&self, child: &str) -> Option<&Value> {
        let chat = self.selected.as_deref()?;
        self.snapshot.as_ref()?.cards.iter().find(|card| {
            id(card) == Some(child)
                && str_at(card, "type") == Some("child_run")
                && valid_owned(card, &self.scope, Some(child))
                && str_at(card, "conversationId") == Some(chat)
        })
    }
    pub fn selected_child(&self) -> Option<&str> {
        self.selected_child.as_deref()
    }
    pub fn close_child(&mut self) {
        self.selected_child = None;
        self.child_thread = None;
        self.child_dirty = false;
        self.child_epoch = self.child_epoch.saturating_add(1);
    }
    pub fn select_child(&mut self, child: &str) -> bool {
        if self.mode() != Mode::Chats
            || self.child_card(child).is_none()
            || self.child_epoch == u64::MAX
        {
            return false;
        }
        if self.selected_child.as_deref() == Some(child) {
            return true;
        }
        self.close_child();
        self.selected_child = Some(child.into());
        self.read_child(0);
        true
    }
    fn read_child(&mut self, after: u64) {
        let (Some(chat), Some(child)) = (self.selected.clone(), self.selected_child.clone()) else {
            return;
        };
        let epoch = self.child_epoch;
        if self.any(|p| matches!(p,Pending::ChildRead{epoch:e,..} if *e==epoch)) {
            self.child_dirty = true;
            return;
        }
        self.chat_req(
            Pending::ChildRead {
                chat: chat.clone(),
                child: child.clone(),
                after,
                epoch,
            },
            "child_read",
            json!({"conversationId":chat,"childRunId":child,"after":after}),
        );
    }
    fn sync_child(&mut self) {
        let Some(child) = self.selected_child.clone() else {
            return;
        };
        let Some(card) = self.child_card(&child).cloned() else {
            self.close_child();
            return;
        };
        let expected = card
            .get("detailCursor")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if let Some(thread) = &self.child_thread {
            let cursor = thread.cursor;
            if expected > cursor
                || (expected >= cursor && str_at(&thread.child, "state") != str_at(&card, "state"))
            {
                self.read_child(cursor);
            }
        } else {
            self.read_child(0)
        }
    }
    pub fn stop_child(&mut self, child: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.selected_child.as_deref() != Some(child)
            || !self.child_card(child).is_some_and(|c| {
                matches!(
                    str_at(c, "state"),
                    Some("running" | "waiting_approval" | "waiting_business" | "stopping")
                )
            })
            || self.any(|p| matches!(p, Pending::ChildStop { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::ChildStop {
                chat: chat.clone(),
                child: child.into(),
                epoch: self.child_epoch,
            },
            "child_stop",
            json!({"conversationId":chat,"childRunId":child}),
        );
        true
    }
    pub fn load_earlier(&mut self) {
        if let Some(chat) = self.selected.clone()
            && let Some(before) = self.snapshot.as_ref().and_then(|s| s.next_before)
            && !self.any(
                |p| matches!(p,Pending::Read{chat:c,..}|Pending::Events{chat:c,..} if c==&chat),
            )
        {
            self.read_chat(chat, Some(before));
        }
    }
    pub fn refresh_list(&mut self) {
        if self.any(|p| matches!(p, Pending::List { .. })) {
            self.list_dirty = true;
            return;
        }
        self.list_staging.clear();
        self.list_dirty = false;
        self.chat_req(Pending::List { offset: 0 }, "list", json!({"offset":0}));
    }
    pub fn refresh_bots(&mut self) {
        if self.any(|p| matches!(p, Pending::Bots | Pending::BotThread { .. })) {
            self.bot_dirty = true;
            return;
        }
        self.bot_dirty = false;
        self.request(Pending::Bots, Route::Bots, "list", json!({}));
    }
    pub fn select_bot(&mut self, line: &str) -> bool {
        if self.mode() != Mode::Bots
            || !self.bots.as_ref().is_some_and(|b| {
                ["bots", "groups"].iter().any(|k| {
                    b.get(k)
                        .and_then(Value::as_array)
                        .is_some_and(|rows| rows.iter().any(|x| id(x) == Some(line)))
                })
            })
        {
            return false;
        }
        let changed = self.selected_bot.as_deref() != Some(line);
        if changed {
            if !self.can_switch_experience() {
                return false;
            }
            self.retire_experience();
            self.bot_thread = None;
            self.selected_bot = Some(line.into());
            self.state.mode = Some(Mode::Bots);
            self.state.bot_line_id = Some(line.into());
        }
        if changed && self.visible {
            self.issue_bot_presence(Some(line));
        }
        self.request(
            Pending::BotThread { line: line.into() },
            Route::Bots,
            "read",
            json!({"id":line}),
        );
        true
    }
    pub fn bot_writing(&self) -> bool {
        self.any(|p| {
            matches!(
                p,
                Pending::BotCreate
                    | Pending::BotPatch { .. }
                    | Pending::BotDelete { .. }
                    | Pending::BotSend { .. }
                    | Pending::BotStop { .. }
                    | Pending::BotRoutine { .. }
                    | Pending::BotDecision { .. }
                    | Pending::ExperienceSave { .. }
                    | Pending::ExperienceRollback { .. }
            )
        })
    }
    pub fn take_sent_bot_text(&mut self) -> Option<(String, String)> {
        self.sent_bot_text.take()
    }
    pub fn bot_entry(&self, line: &str) -> Option<&Value> {
        let data = self.bots.as_ref()?;
        ["bots", "groups"]
            .iter()
            .filter_map(|k| data.get(k).and_then(Value::as_array))
            .flatten()
            .find(|e| id(e) == Some(line))
    }
    fn is_bot(&self, line: &str) -> bool {
        self.bots
            .as_ref()
            .and_then(|b| b.get("bots"))
            .and_then(Value::as_array)
            .is_some_and(|rows| rows.iter().any(|e| id(e) == Some(line)))
    }
    fn bot_target(&self) -> Option<String> {
        if self.mode() != Mode::Bots || self.bot_writing() {
            return None;
        }
        let line = self.selected_bot.clone()?;
        self.bot_entry(&line)?;
        Some(line)
    }
    pub fn create_bot(&mut self, name: &str, duty: &str) -> bool {
        if self.mode() != Mode::Bots
            || self.bot_writing()
            || name.trim().is_empty()
            || !self.can_switch_experience()
        {
            return false;
        }
        self.request(
            Pending::BotCreate,
            Route::Bots,
            "create",
            json!({"name":name.trim(),"duty":duty.trim()}),
        );
        true
    }
    pub fn create_group(&mut self, members: &[String]) -> bool {
        if self.mode() != Mode::Bots
            || self.bot_writing()
            || members.len() < 2
            || !self.can_switch_experience()
        {
            return false;
        }
        let mut seen = BTreeSet::new();
        if members.iter().any(|m| !self.is_bot(m) || !seen.insert(m)) {
            return false;
        }
        self.request(
            Pending::BotCreate,
            Route::Bots,
            "create_group",
            json!({"members":members}),
        );
        true
    }
    fn patch_bot(&mut self, changes: Value) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        self.request(
            Pending::BotPatch { line: line.clone() },
            Route::Bots,
            "patch",
            json!({"id":line,"changes":changes}),
        );
        true
    }
    /// Original configured model catalog only; no provider discovery/invoke
    /// or permission change is introduced by this choice.
    pub fn set_bot_model(&mut self, model: &str) -> bool {
        if !self
            .selected_bot
            .as_deref()
            .is_some_and(|line| self.is_bot(line))
        {
            return false;
        }
        if model.is_empty()
            || !self
                .settings
                .as_ref()
                .and_then(|v| v.get("models"))
                .and_then(Value::as_array)
                .is_some_and(|rows| {
                    rows.iter().any(|m| {
                        id(m) == Some(model)
                            && m.get("tools").and_then(Value::as_bool) != Some(false)
                    })
                })
        {
            return false;
        }
        self.patch_bot(json!({"model":model}))
    }
    pub fn set_experience_mode(&mut self, mode: ExperienceMode) -> bool {
        if self.bot_writing()
            || !self
                .selected_bot
                .as_deref()
                .is_some_and(|line| self.is_bot(line))
            || !self.can_switch_experience()
        {
            return false;
        }
        self.retire_document();
        self.patch_bot(json!({"experienceMode":mode.key()}))
    }
    pub fn set_experience_folder(&mut self, folder: &str) -> bool {
        if self.bot_writing()
            || !self
                .selected_bot
                .as_deref()
                .is_some_and(|line| self.is_bot(line))
            || !valid_folder(folder)
            || !self.can_switch_experience()
        {
            return false;
        }
        if folder != "/workspace" && !self.experience_folders.iter().any(|f| f.id == folder) {
            return false;
        }
        self.retire_document();
        self.patch_bot(json!({"experienceFolder":folder}))
    }
    pub fn load_experience_folders(&mut self) -> bool {
        if self.mode() != Mode::Bots || self.bot_writing() {
            return false;
        }
        let Some(line) = self.selected_bot.clone().filter(|l| self.is_bot(l)) else {
            return false;
        };
        if self.any(|p|matches!(p,Pending::BotLibrary{line:l,epoch} if l==&line&&*epoch==self.experience_epoch)){return false;}
        self.request(
            Pending::BotLibrary {
                line,
                epoch: self.experience_epoch,
            },
            Route::Bots,
            "library",
            json!({}),
        );
        true
    }
    pub fn experience_folders(&self) -> &[ExperienceFolderChoice] {
        &self.experience_folders
    }
    pub fn experience_session(&self) -> Option<&ExperienceSession> {
        self.experience.as_ref()
    }
    pub fn unsaved_experience(&self) -> bool {
        self.experience
            .as_ref()
            .is_some_and(ExperienceSession::dirty)
    }
    pub fn experience_busy(&self) -> bool {
        self.any(|p|matches!(p,Pending::ExperienceRead{line,epoch}|Pending::ExperienceSave{line,epoch}|Pending::ExperienceRollback{line,epoch,..}
            if self.experience.as_ref().is_some_and(|v|&v.bot_id==line&&v.epoch==*epoch)))
    }
    fn can_switch_experience(&mut self) -> bool {
        if self.unsaved_experience()
            || self.any(|p| {
                matches!(
                    p,
                    Pending::ExperienceSave { .. } | Pending::ExperienceRollback { .. }
                )
            })
        {
            self.error = Some("Save or cancel the experience draft before switching.".into());
            return false;
        }
        true
    }
    fn retire_document(&mut self) {
        self.experience = None;
        self.experience_epoch = self.experience_epoch.checked_add(1).unwrap_or(u64::MAX);
    }
    fn retire_experience(&mut self) {
        self.retire_document();
        self.experience_folders.clear();
    }
    pub fn open_experience(&mut self, file: ExperienceFile) -> bool {
        if self.mode() != Mode::Bots || self.bot_writing() || !self.can_switch_experience() {
            return false;
        }
        let Some(line) = self.selected_bot.clone().filter(|l| self.is_bot(l)) else {
            return false;
        };
        let Some(entry) = self.bot_entry(&line) else {
            return false;
        };
        let Some(mode) = ExperienceMode::from_entry(entry).filter(|m| *m != ExperienceMode::Off)
        else {
            return false;
        };
        let Some(folder) = folder_from_entry(entry) else {
            return false;
        };
        self.retire_document();
        if self.experience_epoch == u64::MAX {
            return false;
        }
        let epoch = self.experience_epoch;
        self.experience = Some(ExperienceSession {
            bot_id: line.clone(),
            epoch,
            file,
            folder,
            mode,
            document: None,
            draft: None,
            stale: false,
        });
        self.request(
            Pending::ExperienceRead {
                line: line.clone(),
                epoch,
            },
            Route::Bots,
            "experience_read",
            json!({"id":line}),
        );
        true
    }
    pub fn close_experience(&mut self) -> bool {
        if !self.can_switch_experience() {
            return false;
        }
        self.retire_document();
        true
    }
    pub fn begin_experience_edit(&mut self) -> bool {
        if self.experience_busy() {
            return false;
        }
        let Some(s) = self.experience.as_mut() else {
            return false;
        };
        if s.stale || s.draft.is_some() {
            return false;
        }
        let Some(document) = s.document.as_ref() else {
            return false;
        };
        s.draft = Some(document.markdown(s.file).to_owned());
        true
    }
    pub fn edit_experience_draft(&mut self, text: &str) -> bool {
        if self.experience_busy() {
            return false;
        }
        let Some(s) = self.experience.as_mut() else {
            return false;
        };
        if s.draft.is_none() {
            return false;
        }
        // Textarea newline semantics: never normalize other text/metadata.
        s.draft = Some(text.replace("\r\n", "\n").replace('\r', "\n"));
        true
    }
    pub fn cancel_experience_edit(&mut self) -> bool {
        if self.experience_busy() {
            return false;
        }
        let Some(s) = self.experience.as_mut() else {
            return false;
        };
        s.draft.take().is_some()
    }
    pub fn save_experience(&mut self) -> bool {
        if self.bot_writing() || self.experience_busy() {
            return false;
        }
        let Some(s) = self.experience.as_ref() else {
            return false;
        };
        if s.stale
            || self.selected_bot.as_deref() != Some(&s.bot_id)
            || !self.bot_entry(&s.bot_id).is_some_and(|b| s.eligible(b))
        {
            return false;
        }
        let Some(draft) = s.draft.clone() else {
            return false;
        };
        let line = s.bot_id.clone();
        let epoch = s.epoch;
        let file = s.file.key();
        self.request(
            Pending::ExperienceSave {
                line: line.clone(),
                epoch,
            },
            Route::Bots,
            "experience_save_file",
            json!({"id":line,"file":file,"content":draft}),
        );
        true
    }
    /// Only the exact backup observed in this bot's current lessons document.
    /// Confirmation is an explicit Pane user action; no optimistic rollback.
    pub fn rollback_experience(&mut self, backup: &str) -> bool {
        if self.bot_writing() || self.experience_busy() {
            return false;
        }
        let Some(s) = self.experience.as_ref() else {
            return false;
        };
        if s.stale
            || s.draft.is_some()
            || s.file != ExperienceFile::Lessons
            || self.selected_bot.as_deref() != Some(&s.bot_id)
            || !self.bot_entry(&s.bot_id).is_some_and(|b| s.eligible(b))
            || !s
                .document
                .as_ref()
                .is_some_and(|d| d.backups.iter().any(|b| b.backup_id == backup))
        {
            return false;
        }
        let line = s.bot_id.clone();
        let epoch = s.epoch;
        self.request(
            Pending::ExperienceRollback {
                line: line.clone(),
                epoch,
                backup: backup.into(),
            },
            Route::Bots,
            "experience_rollback",
            json!({"id":line,"backupId":backup}),
        );
        true
    }
    pub fn rename_bot(&mut self, name: &str) -> bool {
        if name.trim().is_empty() {
            return false;
        }
        self.patch_bot(json!({"name":name.trim()}))
    }
    pub fn change_bot_duty(&mut self, duty: &str) -> bool {
        if !self
            .selected_bot
            .as_deref()
            .is_some_and(|line| self.is_bot(line))
        {
            return false;
        }
        self.patch_bot(json!({"duty":duty}))
    }
    pub fn set_bot_pinned(&mut self, pinned: bool) -> bool {
        self.patch_bot(json!({"pinned":pinned}))
    }
    pub fn set_bot_hidden(&mut self, hidden: bool) -> bool {
        self.patch_bot(json!({"hidden":hidden}))
    }
    pub fn delete_bot_entry(&mut self) -> bool {
        if !self.can_switch_experience() {
            return false;
        }
        let Some(line) = self.bot_target() else {
            return false;
        };
        self.request(
            Pending::BotDelete { line: line.clone() },
            Route::Bots,
            "delete",
            json!({"id":line}),
        );
        true
    }
    pub fn send_bot_text(&mut self, text: &str, include_view: bool) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        if text.trim().is_empty() || text.chars().count() > 30_000 || self.bot_thread.is_none() {
            return false;
        }
        // Original recipient resolution handles direct/group mentions and partial refusal.
        self.request(
            Pending::BotSend {
                line: line.clone(),
                text: text.into(),
            },
            Route::Bots,
            "send",
            json!({"id":line,"text":text,"reply":null,"includeView":include_view,"attachments":{}}),
        );
        true
    }
    pub fn stop_bot(&mut self) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        if !self
            .bot_thread
            .as_ref()
            .is_some_and(|t| bool_at(t, "running"))
        {
            return false;
        }
        self.request(
            Pending::BotStop { line: line.clone() },
            Route::Bots,
            "stop",
            json!({"id":line}),
        );
        true
    }
    pub fn save_bot_schedule(&mut self, spec: &ScheduledRoutine) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        if !self.is_bot(&line) || !spec.valid() {
            return false;
        }
        let mut value = serde_json::to_value(spec).expect("typed routine");
        value["botId"] = json!(line);
        self.request(
            Pending::BotRoutine { line },
            Route::Bots,
            "save_routine",
            value,
        );
        true
    }
    fn own_routine(&self, line: &str, routine: &str) -> bool {
        self.bot_entry(line)
            .and_then(|e| e.get("routines"))
            .and_then(Value::as_array)
            .is_some_and(|rows| rows.iter().any(|r| id(r) == Some(routine)))
    }
    pub fn toggle_bot_routine(&mut self, routine: &str, active: bool) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        if !self.own_routine(&line, routine) {
            return false;
        }
        self.request(
            Pending::BotRoutine { line },
            Route::Bots,
            "toggle_routine",
            json!({"id":routine,"active":active}),
        );
        true
    }
    pub fn delete_bot_routine(&mut self, routine: &str) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        if !self.own_routine(&line, routine) {
            return false;
        }
        self.request(
            Pending::BotRoutine { line },
            Route::Bots,
            "delete_routine",
            json!({"id":routine}),
        );
        true
    }
    pub fn edit_bot_routine(&mut self, routine: &str, name: &str, instruction: &str) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        if !self.own_routine(&line, routine)
            || name.trim().is_empty()
            || instruction.trim().is_empty()
        {
            return false;
        }
        self.request(
            Pending::BotRoutine { line },
            Route::Bots,
            "save_routine",
            json!({"id":routine,"name":name.trim(),"instruction":instruction.trim()}),
        );
        true
    }
    /// Bot approval cards contain a conversation in the thread's authoritative
    /// snapshot. Never infer this from the bot id or allow a stale card.
    pub fn bot_decide(&mut self, approval: &str, version: u64, allow: bool) -> bool {
        let Some(line) = self.bot_target() else {
            return false;
        };
        let current = self
            .bot_thread
            .as_ref()
            .and_then(|t| t.get("blocks"))
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().filter_map(|b| b.get("snapshot")).any(|s| {
                    let Some(conv) = s.get("conversation") else {
                        return false;
                    };
                    let Some(chat) = id(conv) else {
                        return false;
                    };
                    valid_owned(conv, &self.scope, Some(chat))
                        && s.get("cards")
                            .and_then(Value::as_array)
                            .is_some_and(|cards| {
                                cards.iter().any(|c| {
                                    id(c) == Some(approval)
                                        && str_at(c, "type") == Some("approval")
                                        && str_at(c, "state") == Some("waiting")
                                        && str_at(c, "conversationId") == Some(chat)
                                        && c.get("version").and_then(Value::as_u64) == Some(version)
                                })
                            })
                })
            });
        if !current {
            return false;
        }
        self.request(Pending::BotDecision{line},Route::Conversation,"decide",
            json!({"approvalId":approval,"version":version,"decision":if allow{"allow"}else{"deny"},"reason":""}));
        true
    }
    pub fn refresh_current(&mut self) {
        let Some(chat) = self.selected.clone() else {
            return;
        };
        if self.any(|p| matches!(p,Pending::Read{chat:c,..}|Pending::Events{chat:c,..} if c==&chat))
        {
            self.sync_dirty = true;
            return;
        }
        if let Some(after) = self.snapshot.as_ref().map(|s| s.watermark) {
            self.chat_req(
                Pending::Events {
                    chat: chat.clone(),
                    after,
                },
                "events",
                json!({"conversationId":chat,"after":after}),
            );
        } else {
            self.read_chat(chat, None);
        }
    }
    pub fn notify(&mut self, scope: &Scope, event: Event) {
        if scope != &self.scope {
            return;
        }
        match event {
            Event::ConversationChanged {
                workspace_id,
                conversation_id,
            } if workspace_id == self.scope.workspace_id => {
                if self.mode() == Mode::Chats {
                    self.refresh_list();
                    if self.selected.as_deref() == Some(&conversation_id) {
                        self.refresh_current();
                    }
                }
            }
            Event::BotsChanged { workspace_id }
                if workspace_id == self.scope.workspace_id && self.mode() == Mode::Bots =>
            {
                self.refresh_bots()
            }
            Event::SettingsChanged => {
                if !self.any(|p| matches!(p, Pending::Settings)) {
                    self.request(Pending::Settings, Route::Settings, "read", json!({}));
                }
            }
            Event::Reopen => {
                if self.mode() == Mode::Chats {
                    self.refresh_list();
                    self.refresh_current();
                } else {
                    self.refresh_bots();
                }
            }
            _ => {}
        }
    }
    pub fn create(&mut self, model: Option<&str>) -> bool {
        if self.mode() != Mode::Chats || self.any(|p| matches!(p, Pending::Create)) {
            return false;
        }
        let value = match model {
            Some(m) if !m.is_empty() => json!({"modelId":m}),
            _ => json!({}),
        };
        self.chat_req(Pending::Create, "create", value);
        true
    }
    /// Only explicitly editable UI fields in this slice. Permission escalation
    /// is intentionally not offered; original settings UI remains available.
    pub fn update_title(&mut self, title: &str) -> bool {
        if title.trim().is_empty() || title.chars().count() > 160 {
            return false;
        }
        self.update_chat(json!({"title":title}))
    }
    pub fn set_pinned(&mut self, pinned: bool) -> bool {
        self.update_chat(json!({"pinned":pinned}))
    }
    pub fn set_archived(&mut self, archived: bool) -> bool {
        self.update_chat(json!({"archived":archived,"pinned":false}))
    }
    fn update_chat(&mut self, changes: Value) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.snapshot.is_none()
            || self.any(|p| matches!(p,Pending::Update{chat:c,..} if c==&chat))
        {
            return false;
        }
        let archive = bool_at(&changes, "archived");
        self.chat_req(
            Pending::Update {
                chat: chat.clone(),
                archive,
            },
            "update",
            json!({"conversationId":chat,"changes":changes}),
        );
        true
    }
    fn retire_attachment_selection(&mut self) {
        self.attachment_epoch = self.attachment_epoch.checked_add(1).unwrap_or(u64::MAX);
        self.picker_pending = None;
        self.picker_outbox = None;
        self.picked_attachment = None;
        if let Some(upload) = self.raw_upload.as_mut() {
            upload.retired = true;
            upload.file.bytes.clear();
        }
    }
    pub fn request_attachment_picker(&mut self) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.mode() != Mode::Chats
            || self.snapshot.is_none()
            || self.picker_pending.is_some()
            || self.picked_attachment.is_some()
            || self.raw_upload.is_some()
            || self.attachment_epoch == u64::MAX
        {
            return false;
        }
        let Some(next) = self.picker_next.checked_add(1) else {
            return false;
        };
        let intent = AttachmentPickerIntent {
            scope: self.scope.clone(),
            conversation_id: chat,
            selection_epoch: self.attachment_epoch,
            token: self.picker_next,
        };
        self.picker_next = next;
        self.picker_pending = Some(intent.clone());
        self.picker_outbox = Some(intent);
        true
    }
    /// Shell takes this user click and may open the original authorized file
    /// picker. It must revalidate scope and return only explicitly selected
    /// file bytes (no path or directory access is requested by this crate).
    pub fn take_attachment_picker(&mut self) -> Option<AttachmentPickerIntent> {
        self.picker_outbox.take()
    }
    fn picker_current(&self, intent: &AttachmentPickerIntent) -> bool {
        self.picker_pending.as_ref() == Some(intent)
            && intent.scope == self.scope
            && intent.selection_epoch == self.attachment_epoch
            && self.selected.as_deref() == Some(&intent.conversation_id)
            && self.mode() == Mode::Chats
    }
    pub fn dismiss_attachment_picker(&mut self, intent: &AttachmentPickerIntent) -> bool {
        if !self.picker_current(intent) {
            return false;
        }
        self.picker_pending = None;
        self.picker_outbox = None;
        true
    }
    pub fn accept_attachment_picker(
        &mut self,
        intent: &AttachmentPickerIntent,
        name: String,
        bytes: Vec<u8>,
    ) -> bool {
        if !self.dismiss_attachment_picker(intent) {
            return false;
        }
        let Some(file) = PickedAttachment::new(name, bytes) else {
            self.error =
                Some("Use a supported image, PDF or UTF-8 text file (maximum 10 MiB)".into());
            return false;
        };
        self.picked_attachment = Some(file);
        true
    }
    pub fn picked_attachment(&self) -> Option<&PickedAttachmentInfo> {
        self.picked_attachment.as_ref().map(|v| &v.info)
    }
    pub fn discard_picked_attachment(&mut self) -> bool {
        self.picked_attachment.take().is_some()
    }
    pub fn picker_waiting(&self) -> bool {
        self.picker_pending.is_some()
    }
    pub fn cancel_attachment_picker(&mut self) -> bool {
        let Some(intent) = self.picker_pending.clone() else {
            return false;
        };
        self.dismiss_attachment_picker(&intent)
    }
    pub fn raw_attachment_pending(&self) -> bool {
        self.picker_pending.is_some() || self.picked_attachment.is_some() || self.raw_uploading()
    }
    pub fn raw_uploading(&self) -> bool {
        self.raw_upload
            .as_ref()
            .is_some_and(|u| !u.retired && self.selected.as_deref() == Some(&u.chat))
    }
    pub fn upload_picked_attachment(&mut self) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.raw_upload.is_some()
            || self.next_id == u64::MAX
            || self.mode() != Mode::Chats
            || self.snapshot.is_none()
        {
            return false;
        }
        let Some(file) = self.picked_attachment.take() else {
            return false;
        };
        let epoch = self.attachment_epoch;
        let value = json!({"conversationId":chat,"name":file.info.name,"mime":file.info.mime,"size":file.info.size});
        self.raw_upload = Some(RawUpload {
            chat,
            epoch,
            file,
            id: None,
            offset: 0,
            retired: false,
        });
        self.chat_req(Pending::RawStart { epoch }, "upload_start", value);
        true
    }
    fn raw_cleanup(&mut self, report: Option<String>) -> Result<(), String> {
        let Some(upload) = self.raw_upload.take() else {
            return Err("Missing raw upload".into());
        };
        if let Some(id) = upload.id {
            self.chat_req(
                Pending::RawCleanup {
                    chat: upload.chat.clone(),
                },
                "remove_attachment",
                json!({"conversationId":upload.chat,"attachmentId":id}),
            );
        }
        if let Some(error) = report.filter(|_| !upload.retired) {
            self.error = Some(error.clone());
            Err(error)
        } else {
            Ok(())
        }
    }
    fn raw_next(&mut self) -> Result<(), String> {
        let Some(upload) = self.raw_upload.as_ref() else {
            return Err("Missing raw upload".into());
        };
        if upload.retired {
            return self.raw_cleanup(None);
        }
        let id = upload.id.as_ref().ok_or("Missing upload identity")?;
        let epoch = upload.epoch;
        let chat = upload.chat.clone();
        if upload.offset == upload.file.info.size {
            let value = json!({"conversationId":chat,"attachmentId":id});
            self.chat_req(Pending::RawFinish { epoch }, "upload_finish", value);
        } else {
            let end = (upload.offset + CHUNK_BYTES).min(upload.file.info.size);
            let value = json!({"conversationId":chat,"attachmentId":id,"offset":upload.offset,"data":base64(&upload.file.bytes[upload.offset..end])});
            self.chat_req(Pending::RawChunk { epoch, end }, "upload_chunk", value);
        }
        Ok(())
    }
    fn accept_raw(&mut self, p: Pending, result: Result<Value, Value>) -> Result<(), String> {
        if let Pending::RawCleanup { chat } = p {
            if let Err(error) = result {
                if self.selected.as_deref() == Some(&chat) {
                    let message = str_at(&error, "message")
                        .unwrap_or("Original partial attachment cleanup refused")
                        .to_owned();
                    self.error = Some(message.clone());
                    return Err(message);
                }
            }
            return Ok(());
        }
        let (epoch, expected, finish) = match p {
            Pending::RawStart { epoch } => (epoch, 0, false),
            Pending::RawChunk { epoch, end } => (epoch, end, false),
            Pending::RawFinish { epoch } => (epoch, 0, true),
            _ => return Err("Unexpected raw upload receipt".into()),
        };
        let Some(upload) = self.raw_upload.as_mut() else {
            return Err("Unknown raw upload receipt".into());
        };
        if upload.epoch != epoch {
            return Err("Stale raw upload receipt".into());
        }
        let value = match result {
            Ok(v) => v,
            Err(error) => {
                let message = str_at(&error, "message")
                    .unwrap_or("Original attachment upload refused")
                    .to_owned();
                return self.raw_cleanup(Some(message));
            }
        };
        let identity = id(&value).filter(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        });
        let exact = identity.is_some()
            && str_at(&value, "name") == Some(&upload.file.info.name)
            && str_at(&value, "mime") == Some(&upload.file.info.mime)
            && value.get("size").and_then(Value::as_u64) == Some(upload.file.info.size as u64);
        if !exact || upload.id.as_deref().is_some_and(|id| Some(id) != identity) {
            return self.raw_cleanup(Some(
                "Foreign or malformed original attachment receipt".into(),
            ));
        }
        if upload.id.is_none() {
            upload.id = identity.map(str::to_owned);
        }
        if upload.retired {
            return self.raw_cleanup(None);
        }
        if finish {
            if str_at(&value, "state") != Some("complete")
                || !str_at(&value, "digest")
                    .is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return self.raw_cleanup(Some(
                    "Original attachment completion receipt invalid".into(),
                ));
            }
            let upload = self.raw_upload.take().expect("checked");
            let id = upload.id.expect("checked");
            let attachments = self.attachments.entry(upload.chat).or_default();
            if !attachments.iter().any(|a| a.id == id) {
                attachments.push(AttachmentSelection {
                    id,
                    label: upload.file.info.name,
                });
            }
            return Ok(());
        }
        if str_at(&value, "state") != Some("uploading")
            || value.get("received").and_then(Value::as_u64) != Some(expected as u64)
        {
            return self.raw_cleanup(Some("Original attachment offset receipt invalid".into()));
        }
        upload.offset = expected;
        self.raw_next()
    }
    pub fn current_attachments(&self) -> &[AttachmentSelection] {
        self.selected
            .as_ref()
            .and_then(|c| self.attachments.get(c))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    pub fn search_chats(&mut self, query: &str) {
        self.search_query = query.trim().to_owned();
        self.search_matches = None;
        if !self.search_query.is_empty() {
            self.chat_req(
                Pending::Search {
                    query: self.search_query.clone(),
                },
                "search",
                json!({"query":self.search_query}),
            );
        }
    }
    pub fn find_files(&mut self, query: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        self.file_query = query.to_owned();
        self.files.clear();
        self.chat_req(
            Pending::FindFiles {
                chat,
                query: query.into(),
            },
            "find_files",
            json!({"query":query}),
        );
        true
    }
    pub fn attach_file_choice(&mut self, path: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self.files.iter().any(|f| f.path == path)
            || self.any(|p| matches!(p,Pending::Attach{chat:c,path:q} if c==&chat&&q==path))
        {
            return false;
        }
        self.chat_req(
            Pending::Attach {
                chat: chat.clone(),
                path: path.into(),
            },
            "attach_paths",
            json!({"conversationId":chat,"paths":[path]}),
        );
        true
    }
    pub fn remove_attachment(&mut self, attachment_id: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self.current_attachments().iter().any(|a|a.id==attachment_id) ||
            self.any(|p|matches!(p,Pending::RemoveAttachment{chat:c,attachment_id:id} if c==&chat&&id==attachment_id)){return false;}
        self.chat_req(
            Pending::RemoveAttachment {
                chat: chat.clone(),
                attachment_id: attachment_id.into(),
            },
            "remove_attachment",
            json!({"conversationId":chat,"attachmentId":attachment_id}),
        );
        true
    }
    pub fn load_permission_rules(&mut self) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.any(|p| matches!(p,Pending::PermissionRules{chat:c} if c==&chat)) {
            return false;
        }
        self.chat_req(
            Pending::PermissionRules { chat: chat.clone() },
            "permission_rules",
            json!({"conversationId":chat}),
        );
        true
    }
    pub fn revoke_permission(&mut self, rule: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self
            .permission_rules
            .iter()
            .any(|r| id(r) == Some(rule) && str_at(r, "conversationId") == Some(&chat))
            || self.any(|p| matches!(p, Pending::RevokePermission { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::RevokePermission { chat: chat.clone() },
            "revoke_permission",
            json!({"conversationId":chat,"ruleId":rule}),
        );
        true
    }
    pub fn delete_chat(&mut self) -> bool {
        if self.raw_attachment_pending() {
            return false;
        }
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.snapshot.is_none()
            || self.any(|p| {
                matches!(
                    p,
                    Pending::ChatDeletePrepare { .. } | Pending::ChatDelete { .. }
                )
            })
        {
            return false;
        }
        // Original presence route requires conversation existence. Release
        // focus/visibility first and wait for its authoritative acknowledgement.
        self.chat_req(Pending::ChatDeletePrepare{chat:chat.clone()},"presence",
            json!({"conversationId":chat,"panelId":self.scope.panel_id,"active":false,"visible":false}));
        true
    }
    pub fn export_chat(&mut self) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if self.snapshot.is_none() || self.any(|p| matches!(p, Pending::ChatExport { .. })) {
            return false;
        }
        self.chat_req(
            Pending::ChatExport { chat: chat.clone() },
            "export",
            json!({"conversationId":chat}),
        );
        true
    }
    pub fn take_navigation(&mut self) -> Vec<NavigationIntent> {
        std::mem::take(&mut self.navigation)
    }
    fn card_by_id(&self, card: &str) -> Option<&Value> {
        self.snapshot
            .as_ref()?
            .cards
            .iter()
            .find(|v| id(v) == Some(card))
    }
    fn enqueue_navigation(&mut self, chat: String, target: NavigationTarget) {
        self.navigation.push(NavigationIntent {
            scope: self.scope.clone(),
            conversation_id: chat,
            target,
        });
    }
    pub fn open_reference(&mut self, card: &str, reference: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        let Some(bound) = self
            .card_by_id(card)
            .and_then(|v| v.get("references"))
            .and_then(Value::as_array)
            .and_then(|refs| refs.iter().find(|r| id(r) == Some(reference)))
            .cloned()
        else {
            return false;
        };
        if str_at(&bound, "workspaceId") != Some(&self.scope.workspace_id)
            || bound
                .get("target")
                .and_then(|v| exact_target(v, str_at(&bound, "kind")?))
                .is_none()
        {
            return false;
        }
        if self.any(|p| matches!(p, Pending::Reference { .. })) {
            return false;
        }
        self.chat_req(
            Pending::Reference {
                chat,
                card: card.into(),
                reference: bound,
                epoch: self.child_epoch,
            },
            "reference",
            json!({"referenceId":reference}),
        );
        true
    }
    pub fn open_source(&mut self, card: &str, url: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self
            .card_by_id(card)
            .and_then(|v| v.get("sources"))
            .and_then(Value::as_array)
            .is_some_and(|sources| {
                sources
                    .iter()
                    .any(|source| str_at(source, "url") == Some(url))
            })
        {
            return false;
        }
        let Some(target) = source_target(url) else {
            return false;
        };
        self.enqueue_navigation(chat, target);
        true
    }
    pub fn open_card_target(&mut self, card: &str, index: Option<usize>) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        let Some(v) = self.card_by_id(card) else {
            return false;
        };
        let target = if let Some(i) = index {
            if str_at(v, "type") != Some("changes") {
                return false;
            }
            v.get("items")
                .and_then(Value::as_array)
                .and_then(|rows| rows.get(i))
                .and_then(|v| v.get("openTarget"))
        } else {
            if !matches!(str_at(v, "type"), Some("task" | "result" | "summary")) {
                return false;
            }
            v.get("openTarget")
        };
        let Some(target) = target.and_then(|v| exact_target(v, "object")) else {
            return false;
        };
        self.enqueue_navigation(chat, target);
        true
    }
    /// Changes open only their exact original card target or virtual path.
    /// The original backend alone resolves and authorizes the selected file.
    pub fn open_change_item(&mut self, card: &str, index: usize) -> bool {
        if self.open_card_target(card, Some(index)) {
            return true;
        }
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        let Some(path) = self
            .card_by_id(card)
            .filter(|c| str_at(c, "type") == Some("changes"))
            .and_then(|c| c.get("items"))
            .and_then(Value::as_array)
            .and_then(|v| v.get(index))
            .and_then(|v| str_at(v, "objectId"))
            .filter(|v| {
                v.starts_with('/')
                    && !v.contains(['\0', '\\'])
                    && !v.split('/').any(|part| part == "..")
            })
            .map(str::to_owned)
        else {
            return false;
        };
        if self.any(|p| matches!(p, Pending::OpenAttachment { .. })) {
            return false;
        }
        self.chat_req(
            Pending::OpenAttachment { chat: chat.clone() },
            "open_file",
            json!({"conversationId":chat,"path":path}),
        );
        true
    }
    pub fn open_summary_row(&mut self, action: &crate::summary::SummaryAction) -> bool {
        use crate::summary::SummaryAction::*;
        // Reproject on every click; an obsolete rail row cannot open a
        // target removed by rewind or a different conversation.
        let Some(snapshot) = self.snapshot.as_ref() else {
            return false;
        };
        let rail = crate::summary::project(&snapshot.cards);
        if !rail
            .tasks
            .iter()
            .chain(rail.changes.iter())
            .chain(rail.attached.iter())
            .any(|r| &r.action == action)
        {
            return false;
        }
        match action {
            Child { card } => self.select_child(card),
            Module { card, .. } => self.open_card_target(card, None),
            Change { card, index, .. } => self.open_change_item(card, *index),
            Attachment { card, id } => self.open_attachment(card, id),
        }
    }
    pub fn open_attachment(&mut self, card: &str, attachment: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if attachment.is_empty()
            || !attachment
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || !self
                .card_by_id(card)
                .and_then(|v| v.get("materials"))
                .and_then(Value::as_array)
                .is_some_and(|rows| rows.iter().any(|v| id(v) == Some(attachment)))
            || self.any(|p| matches!(p, Pending::OpenAttachment { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::OpenAttachment { chat: chat.clone() },
            "open_file",
            json!({"conversationId":chat,"path":format!("/attachments/{attachment}")}),
        );
        true
    }
    pub fn rewrite_chat(&mut self, card: &str, text: &str, undo_changes: bool) -> bool {
        if self.raw_attachment_pending() {
            return false;
        }
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if text.trim().is_empty()
            || text.chars().count() > 100000
            || !self.card_by_id(card).is_some_and(|v| {
                str_at(v, "type") == Some("answer") && str_at(v, "role") == Some("user")
            })
            || self
                .snapshot
                .as_ref()
                .is_some_and(|s| bool_at(&s.conversation["activity"], "running"))
            || self.any(|p| matches!(p, Pending::ChatRewrite { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::ChatRewrite { chat: chat.clone() },
            "rewrite",
            json!({"conversationId":chat,"itemId":card,"text":text,"undoChanges":undo_changes}),
        );
        true
    }
    pub fn fork_chat(&mut self, item: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self.snapshot.as_ref().is_some_and(|s| {
            s.cards
                .iter()
                .any(|c| id(c) == Some(item) && str_at(c, "type") == Some("answer"))
        }) || self.any(|p| matches!(p, Pending::ChatFork { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::ChatFork { chat: chat.clone() },
            "fork",
            json!({"conversationId":chat,"itemId":item}),
        );
        true
    }
    pub fn queue_chat(&mut self, text: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if text.trim().is_empty()
            || text.chars().count() > 30000
            || !self
                .snapshot
                .as_ref()
                .and_then(|s| s.conversation.get("activity"))
                .is_some_and(|a| bool_at(a, "running"))
            || self.any(|p| matches!(p, Pending::ChatQueue { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::ChatQueue {
                chat: chat.clone(),
                text: Some(text.into()),
            },
            "queue",
            json!({"conversationId":chat,"text":text}),
        );
        true
    }
    pub fn remove_queued(&mut self, index: usize) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        let Some(mut queued) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.conversation.get("queued"))
            .and_then(Value::as_array)
            .cloned()
        else {
            return false;
        };
        if index >= queued.len() || self.any(|p| matches!(p, Pending::ChatQueue { .. })) {
            return false;
        }
        queued.remove(index);
        self.chat_req(
            Pending::ChatQueue {
                chat: chat.clone(),
                text: None,
            },
            "queue",
            json!({"conversationId":chat,"queued":queued}),
        );
        true
    }
    pub fn retry_card(&mut self, card: &str) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self.snapshot.as_ref().is_some_and(|s| {
            !s.conversation
                .get("activity")
                .is_some_and(|a| bool_at(a, "running"))
                && s.cards
                    .iter()
                    .any(|c| id(c) == Some(card) && str_at(c, "type") == Some("error"))
        }) || self.any(|p| matches!(p, Pending::ChatRetry { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::ChatRetry { chat: chat.clone() },
            "retry",
            json!({"conversationId":chat,"cardId":card}),
        );
        true
    }
    pub fn revert_turn(&mut self, turn: &str, redo: bool) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self.snapshot.as_ref().is_some_and(|s| {
            s.turns.iter().any(|t| id(t) == Some(turn))
                && s.cards.iter().any(|c| {
                    str_at(c, "type") == Some("changes") && str_at(c, "turnId") == Some(turn)
                })
        }) || self.any(|p| matches!(p, Pending::ChatRevert { .. }))
        {
            return false;
        }
        self.chat_req(
            Pending::ChatRevert { chat: chat.clone() },
            "revert",
            json!({"conversationId":chat,"turnId":turn,"direction":if redo{"redo"}else{"undo"}}),
        );
        true
    }
    pub fn send_text(&mut self, text: &str, include_view: bool) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        let attachments = self.current_attachments().to_vec();
        if self.raw_attachment_pending()||text.trim().is_empty()&&attachments.is_empty()||text.chars().count()>30_000||self.snapshot.is_none()
            || self.any(|p|matches!(p,Pending::Send{chat:c,..}|Pending::Attach{chat:c,..}|Pending::RemoveAttachment{chat:c,..} if c==&chat)) { return false; }
        let actual = if text.trim().is_empty() {
            format!(
                "Attached {}",
                attachments
                    .iter()
                    .map(|a| a.label.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else {
            text.to_owned()
        };
        let ids: Vec<String> = attachments.into_iter().map(|a| a.id).collect();
        self.chat_req(Pending::Send{chat:chat.clone(),text:text.into(),attachments:ids.clone()},"send",json!({"conversationId":chat,"text":actual,"includeView":include_view,"attachments":ids,"supplemental":true}));
        true
    }
    pub fn stop(&mut self) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self
            .snapshot
            .as_ref()
            .and_then(|s| s.conversation.get("activity"))
            .is_some_and(|a| bool_at(a, "running"))
            || self.any(|p| matches!(p,Pending::Stop{chat:c} if c==&chat))
        {
            return false;
        }
        self.chat_req(
            Pending::Stop { chat: chat.clone() },
            "stop",
            json!({"conversationId":chat}),
        );
        true
    }
    /// A decision always names a current authoritative waiting card and version.
    /// Only a user's explicit one-time allow/deny is exposed here.
    pub fn decide(&mut self, approval_id: &str, version: u64, allow: bool) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        let valid = self.snapshot.as_ref().is_some_and(|s| {
            s.cards.iter().any(|c| {
                id(c) == Some(approval_id)
                    && str_at(c, "type") == Some("approval")
                    && str_at(c, "state") == Some("waiting")
                    && str_at(c, "conversationId") == Some(&chat)
                    && c.get("version").and_then(Value::as_u64) == Some(version)
            })
        });
        if !valid || self.any(|p| matches!(p,Pending::Decide{chat:c} if c==&chat)) {
            return false;
        }
        self.chat_req(Pending::Decide{chat},"decide",json!({"approvalId":approval_id,"version":version,"decision":if allow{"allow"}else{"deny"},"reason":""}));
        true
    }
    pub fn decide_plan(&mut self, card_id: &str, accepted: bool) -> bool {
        let Some(chat) = self.selected.clone() else {
            return false;
        };
        if !self.snapshot.as_ref().is_some_and(|s| {
            s.cards.iter().any(|c| {
                id(c) == Some(card_id)
                    && str_at(c, "type") == Some("plan")
                    && str_at(c, "state") == Some("waiting")
            })
        }) || self.any(|p| matches!(p,Pending::Plan{chat:c} if c==&chat))
        {
            return false;
        }
        self.chat_req(
            Pending::Plan { chat: chat.clone() },
            "plan_decision",
            json!({"conversationId":chat,"cardId":card_id,"accepted":accepted}),
        );
        true
    }

    pub fn accept(&mut self, r: Response) -> Result<(), String> {
        if r.scope != self.scope {
            return Err("Stale or foreign Agent response".into());
        }
        let Some(p) = self.pending.remove(&r.id) else {
            return Err("Unknown or duplicate Agent response".into());
        };
        if matches!(
            p,
            Pending::RawStart { .. }
                | Pending::RawChunk { .. }
                | Pending::RawFinish { .. }
                | Pending::RawCleanup { .. }
        ) {
            return self.accept_raw(p, r.result);
        }
        // A late child response from another selection epoch is not even
        // eligible to surface an error in the replacement child thread.
        if let Pending::ChildRead {
            chat, child, epoch, ..
        }
        | Pending::ChildStop { chat, child, epoch } = &p
        {
            if self.mode() != Mode::Chats
                || self.selected.as_deref() != Some(chat)
                || self.selected_child.as_deref() != Some(child)
                || self.child_epoch != *epoch
            {
                return Ok(());
            }
        }
        if let Pending::Reference { chat, epoch, .. } = &p {
            if self.selected.as_deref() != Some(chat) || self.child_epoch != *epoch {
                return Ok(());
            }
        }
        if let Pending::BotLibrary { line, epoch } = &p {
            if self.mode() != Mode::Bots
                || self.selected_bot.as_deref() != Some(line)
                || self.experience_epoch != *epoch
            {
                return Ok(());
            }
        }
        if let Pending::ExperienceRead { line, epoch }
        | Pending::ExperienceSave { line, epoch }
        | Pending::ExperienceRollback { line, epoch, .. } = &p
        {
            if self.mode() != Mode::Bots
                || self.selected_bot.as_deref() != Some(line)
                || !self
                    .experience
                    .as_ref()
                    .is_some_and(|s| &s.bot_id == line && s.epoch == *epoch)
            {
                return Ok(());
            }
        }
        let value = match r.result {
            Ok(v) => v,
            Err(e) => {
                let message = e
                    .get("message")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        e.get("error")
                            .and_then(|v| v.get("message"))
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("Agent request refused");
                if let Pending::ChatDelete { chat } = p {
                    if self.selected.as_deref() == Some(&chat)
                        && e.get("execution").and_then(Value::as_str) == Some("not_started")
                    {
                        self.presence_for(chat, self.active, self.visible);
                    }
                }
                self.error = Some(message.into());
                return Err(message.into());
            }
        };
        let res = self.apply(p, value);
        if let Err(e) = &res {
            self.error = Some(e.clone());
        }
        res
    }
    fn apply(&mut self, p: Pending, value: Value) -> Result<(), String> {
        match p {
            Pending::RawStart { .. }
            | Pending::RawChunk { .. }
            | Pending::RawFinish { .. }
            | Pending::RawCleanup { .. } => {
                return Err("Raw attachment receipt routed incorrectly".into());
            }
            Pending::List { offset } => {
                let rows = value
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or("Invalid conversation list")?;
                if !distinct(rows) || rows.iter().any(|x| !valid_owned(x, &self.scope, None)) {
                    return Err("Foreign or malformed conversation list".into());
                }
                let next = value.get("nextOffset").ok_or("Missing list cursor")?;
                if !next.is_null() && next.as_u64() != offset.checked_add(25) {
                    return Err("Invalid list cursor".into());
                }
                for row in rows {
                    upsert(&mut self.list_staging, row.clone());
                }
                if let Some(n) = next.as_u64() {
                    self.chat_req(Pending::List { offset: n }, "list", json!({"offset":n}));
                } else {
                    self.conversations = std::mem::take(&mut self.list_staging);
                    if self.list_dirty {
                        self.refresh_list();
                    }
                }
            }
            Pending::Restore { selected } => {
                if self.mode() == Mode::Chats && self.state.chat_selection() == Some(&selected) {
                    let chat = if value.is_null() {
                        None
                    } else {
                        Some(
                            value
                                .as_str()
                                .filter(|x| !x.is_empty())
                                .ok_or("Invalid restore result")?
                                .into(),
                        )
                    };
                    self.adopt_chat(chat);
                }
            }
            Pending::Read { chat, before } => {
                if self.mode() != Mode::Chats || self.selected.as_deref() != Some(&chat) {
                    return Ok(());
                }
                let page: Snapshot =
                    serde_json::from_value(value).map_err(|_| "Malformed conversation snapshot")?;
                if !valid_snapshot(&page, &self.scope, &chat) {
                    return Err("Foreign or malformed conversation snapshot".into());
                }
                if before.is_none() {
                    self.snapshot = Some(page);
                    self.sync_dirty = false;
                    self.refresh_current();
                } else if let Some(s) = &mut self.snapshot {
                    if s.next_before != before {
                        return Ok(());
                    }
                    if page
                        .next_before
                        .is_some_and(|n| before.is_some_and(|b| n >= b))
                    {
                        return Err("Invalid history cursor".into());
                    }
                    let mut earlier = page.cards;
                    let ids: BTreeSet<String> =
                        s.cards.iter().filter_map(id).map(str::to_owned).collect();
                    earlier.retain(|r| id(r).is_some_and(|k| !ids.contains(k)));
                    earlier.append(&mut s.cards);
                    s.cards = earlier;
                    let mut turns = page.turns;
                    for t in s.turns.drain(..) {
                        upsert(&mut turns, t);
                    }
                    turns.sort_by(|a, b| {
                        a["createdAt"]
                            .as_f64()
                            .unwrap_or(0.)
                            .total_cmp(&b["createdAt"].as_f64().unwrap_or(0.))
                    });
                    s.turns = turns;
                    s.next_before = page.next_before;
                }
                if self.sync_dirty {
                    self.sync_dirty = false;
                    self.refresh_current();
                }
                self.sync_child();
            }
            Pending::Events { chat, after } => {
                if self.mode() != Mode::Chats || self.selected.as_deref() != Some(&chat) {
                    return Ok(());
                }
                let Some(mut s) = self.snapshot.clone() else {
                    return Ok(());
                };
                if s.watermark != after {
                    return Ok(());
                }
                let rows = value
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or("Malformed events page")?;
                let mut rewind = false;
                for row in rows {
                    if str_at(row, "conversationId") != Some(&chat)
                        || str_at(row, "workspaceId") != Some(&self.scope.workspace_id)
                    {
                        return Err("Foreign event scope".into());
                    }
                    let seq = row
                        .get("seq")
                        .and_then(Value::as_u64)
                        .ok_or("Malformed event sequence")?;
                    if seq <= s.watermark {
                        continue;
                    }
                    let payload = row.get("payload").ok_or("Missing event payload")?;
                    let activity = row
                        .get("activity")
                        .filter(|v| valid_activity(v))
                        .ok_or("Invalid event activity")?;
                    match str_at(row, "type") {
                        Some("rewind") => {
                            rewind = true;
                            break;
                        }
                        Some("card") => {
                            let mut card = payload.clone();
                            if id(&card).is_none() || str_at(&card, "type").is_none() {
                                return Err("Invalid card".into());
                            }
                            card["turnId"] = json!(str_at(row, "turnId").unwrap_or(""));
                            upsert(&mut s.cards, card);
                        }
                        Some("turn") => {
                            if !valid_turn(payload, &self.scope, &chat) {
                                return Err("Invalid turn scope".into());
                            }
                            upsert(&mut s.turns, payload.clone());
                        }
                        Some("conversation") => {
                            if !valid_owned(payload, &self.scope, Some(&chat)) {
                                return Err("Invalid conversation scope".into());
                            }
                            s.conversation = payload.clone();
                        }
                        Some("child_detail") => {}
                        _ => return Err("Unknown Agent event; refresh required".into()),
                    }
                    s.conversation["activity"] = activity.clone();
                    s.watermark = seq;
                }
                if rewind {
                    self.retire_attachment_selection();
                    self.navigation.clear();
                    self.close_child();
                    self.snapshot = None;
                    self.read_chat(chat, None);
                    return Ok(());
                }
                let next = value.get("nextAfter").ok_or("Missing event cursor")?;
                if !next.is_null() && (next.as_u64() != Some(s.watermark) || s.watermark <= after) {
                    return Err("Invalid event cursor".into());
                }
                self.snapshot = Some(s);
                self.sync_child();
                if let Some(n) = next.as_u64() {
                    self.chat_req(
                        Pending::Events {
                            chat: chat.clone(),
                            after: n,
                        },
                        "events",
                        json!({"conversationId":chat,"after":n}),
                    );
                } else if self.sync_dirty {
                    self.sync_dirty = false;
                    self.refresh_current();
                }
                if self.visible {
                    self.presence_for(chat, self.active, true);
                }
            }
            Pending::Settings => {
                if !value.is_object() || value.get("models").and_then(Value::as_array).is_none() {
                    return Err("Malformed settings".into());
                }
                self.settings = Some(value);
            }
            Pending::Bots => {
                let bots = value
                    .get("bots")
                    .and_then(Value::as_array)
                    .ok_or("Malformed bots list")?;
                let groups = value
                    .get("groups")
                    .and_then(Value::as_array)
                    .ok_or("Malformed groups list")?;
                let all: Vec<_> = bots.iter().chain(groups).cloned().collect();
                if !distinct(&all) {
                    return Err("Invalid bot identities".into());
                }
                self.bots = Some(value);
                if let Some(s) = self.experience.as_ref() {
                    let stale = !self
                        .bot_entry(&s.bot_id)
                        .is_some_and(|entry| s.eligible(entry));
                    if stale {
                        if let Some(s) = self.experience.as_mut() {
                            s.stale = true;
                        }
                    }
                }
                if self.mode() == Mode::Bots
                    && let Some(line) = self.state.bot_line_id.clone()
                {
                    if !self.select_bot(&line) {
                        // An external bot deletion/folder change must not make
                        // an unsaved local draft disappear. Keep the stale editor
                        // reachable for copying/cancelling; never dispatch save.
                        if !self.unsaved_experience() {
                            self.retire_experience();
                            self.selected_bot = None;
                            self.bot_thread = None;
                        }
                    }
                }
                if self.bot_dirty && !self.any(|p| matches!(p, Pending::BotThread { .. })) {
                    self.refresh_bots();
                }
            }
            Pending::BotThread { line } => {
                if self.mode() == Mode::Bots && self.selected_bot.as_deref() == Some(&line) {
                    if id(&value) != Some(&line)
                        || value.get("blocks").and_then(Value::as_array).is_none()
                    {
                        return Err("Foreign or malformed bot thread".into());
                    }
                    for block in value["blocks"].as_array().expect("checked") {
                        if let Some(raw) = block.get("snapshot") {
                            let snapshot: Snapshot = serde_json::from_value(raw.clone())
                                .map_err(|_| "Malformed bot conversation snapshot")?;
                            let chat = id(&snapshot.conversation)
                                .ok_or("Missing bot conversation identity")?;
                            if !valid_snapshot(&snapshot, &self.scope, chat) {
                                return Err("Foreign bot conversation snapshot".into());
                            }
                        }
                    }
                    self.bot_thread = Some(value);
                }
                if self.bot_dirty {
                    self.refresh_bots();
                }
            }
            Pending::BotLibrary { .. } => {
                self.experience_folders = parse_folders(&value)?;
            }
            pending @ (Pending::ExperienceRead { .. } | Pending::ExperienceSave { .. }) => {
                let save = matches!(pending, Pending::ExperienceSave { .. });
                let Some(session) = self.experience.as_mut() else {
                    return Ok(());
                };
                if session.stale {
                    return Err("Experience folder/mode changed; reopen the view".into());
                }
                let document = ExperienceDocument::parse(value, &session.folder, session.mode)?;
                if save {
                    if !session
                        .draft
                        .as_ref()
                        .is_some_and(|d| d == document.markdown(session.file))
                    {
                        return Err("Original experience save receipt did not match draft".into());
                    }
                    session.draft = None;
                }
                session.document = Some(document);
                if save {
                    self.refresh_bots();
                }
            }
            Pending::ExperienceRollback {
                line,
                epoch,
                backup,
            } => {
                if value.get("rolledBackTo").and_then(Value::as_str) != Some(&backup)
                    || value.get("lessonsCount").and_then(Value::as_u64).is_none()
                {
                    return Err("Invalid original experience rollback receipt".into());
                }
                if let Some(session) = self.experience.as_mut() {
                    session.document = None;
                }
                self.request(
                    Pending::ExperienceRead {
                        line: line.clone(),
                        epoch,
                    },
                    Route::Bots,
                    "experience_read",
                    json!({"id":line}),
                );
                self.refresh_bots();
            }
            Pending::BotCreate => {
                let key = id(&value)
                    .ok_or("Missing new bot or group identity")?
                    .to_owned();
                if self.mode() == Mode::Bots {
                    self.state.bot_line_id = Some(key);
                }
                self.refresh_bots();
            }
            Pending::BotDelete { line } => {
                if self.selected_bot.as_deref() == Some(&line) {
                    self.retire_experience();
                    self.issue_bot_presence(None);
                    self.selected_bot = None;
                    self.bot_thread = None;
                    self.state.bot_line_id = None;
                }
                self.refresh_bots();
            }
            Pending::BotSend { line, text } => {
                let skipped = value
                    .get("skipped")
                    .and_then(Value::as_array)
                    .ok_or("Invalid bot send reply")?;
                self.skipped_bot_recipients = skipped.clone();
                self.sent_bot_text = Some((line, text));
                self.refresh_bots();
            }
            Pending::BotPatch { .. }
            | Pending::BotStop { .. }
            | Pending::BotRoutine { .. }
            | Pending::BotDecision { .. } => {
                self.refresh_bots();
            }
            Pending::Create => {
                if !valid_owned(&value, &self.scope, None) {
                    return Err("Foreign or malformed new conversation".into());
                }
                self.refresh_list();
                if self.mode() == Mode::Chats {
                    self.adopt_chat(id(&value).map(str::to_owned));
                }
            }
            Pending::Update { chat, archive } => {
                if !valid_owned(&value, &self.scope, Some(&chat)) {
                    return Err("Foreign or malformed updated conversation".into());
                }
                self.refresh_list();
                if self.selected.as_deref() == Some(&chat) {
                    if archive {
                        self.adopt_chat(None);
                    } else {
                        self.refresh_current();
                    }
                }
            }
            Pending::Search { query } => {
                if query == self.search_query {
                    let matches: Vec<String> =
                        serde_json::from_value(value).map_err(|_| "Invalid search results")?;
                    if matches.iter().any(|m| m.is_empty()) {
                        return Err("Invalid search result identity".into());
                    }
                    self.search_matches = Some(matches);
                }
            }
            Pending::FindFiles { chat, query } => {
                if self.selected.as_deref() == Some(&chat) && query == self.file_query {
                    let files: Vec<FileChoice> = serde_json::from_value(value)
                        .map_err(|_| "Invalid original file choices")?;
                    if files.iter().any(|f| {
                        !(f.place == "workspace" && f.path.starts_with("/workspace/")
                            || f.place == "knowledge" && f.path.starts_with("/knowledge/"))
                            || f.path.split('/').any(|seg| seg == ".." || seg == ".")
                            || f.path.contains('\0')
                    }) {
                        return Err("Invalid original virtual file path".into());
                    }
                    self.files = files;
                }
            }
            Pending::Attach { chat, path } => {
                let ids: Vec<String> = serde_json::from_value(value)
                    .map_err(|_| "Invalid attachment identity receipt")?;
                if ids.len() != 1 || ids[0].is_empty() {
                    return Err("Invalid attachment identity".into());
                }
                let label = path.rsplit('/').next().unwrap_or(&path).to_owned();
                self.attachments
                    .entry(chat)
                    .or_default()
                    .push(AttachmentSelection {
                        id: ids[0].clone(),
                        label,
                    });
            }
            Pending::RemoveAttachment {
                chat,
                attachment_id,
            } => {
                if let Some(rows) = self.attachments.get_mut(&chat) {
                    rows.retain(|a| a.id != attachment_id);
                }
            }
            Pending::PermissionRules { chat } => {
                if self.selected.as_deref() == Some(&chat) {
                    let rows = value.as_array().ok_or("Invalid permission rules")?;
                    if !distinct(rows)
                        || rows
                            .iter()
                            .any(|r| str_at(r, "conversationId") != Some(&chat))
                    {
                        return Err("Foreign permission rule".into());
                    }
                    self.permission_rules = rows.clone();
                }
            }
            Pending::RevokePermission { chat } => {
                if self.selected.as_deref() == Some(&chat) {
                    self.load_permission_rules();
                }
            }
            Pending::ChatDeletePrepare { chat } => {
                if self.selected.as_deref() == Some(&chat) && self.mode() == Mode::Chats {
                    self.chat_req(
                        Pending::ChatDelete { chat: chat.clone() },
                        "delete",
                        json!({"conversationId":chat}),
                    );
                }
            }
            Pending::ChatDelete { chat } => {
                self.attachments.remove(&chat);
                if self.selected.as_deref() == Some(&chat) {
                    // The pre-delete presence ACK already released the old
                    // focus. Do not issue any further request to the gone id.
                    self.retire_attachment_selection();
                    self.selected = None;
                    self.navigation.clear();
                    self.close_child();
                    self.snapshot = None;
                    self.state.conversation_id = None;
                    self.state.object_id = None;
                    self.files.clear();
                    self.permission_rules.clear();
                    self.sync_dirty = false;
                }
                self.refresh_list();
            }
            Pending::ChatExport { chat } => {
                if self.selected.as_deref() == Some(&chat) {
                    self.last_export = Some(
                        str_at(&value, "name")
                            .ok_or("Invalid Markdown export receipt")?
                            .to_owned(),
                    );
                }
            }
            Pending::ChatFork { chat } => {
                if !valid_owned(&value, &self.scope, None) {
                    return Err("Invalid fork receipt".into());
                }
                self.refresh_list();
                if self.selected.as_deref() == Some(&chat) {
                    self.adopt_chat(id(&value).map(str::to_owned));
                }
            }
            Pending::ChildRead {
                chat,
                child,
                after,
                epoch,
            } => {
                if self.mode() != Mode::Chats
                    || self.selected.as_deref() != Some(&chat)
                    || self.selected_child.as_deref() != Some(&child)
                    || self.child_epoch != epoch
                {
                    return Ok(());
                }
                let owner = value
                    .get("child")
                    .filter(|v| {
                        valid_owned(v, &self.scope, Some(&child))
                            && str_at(v, "conversationId") == Some(&chat)
                    })
                    .ok_or("Foreign child details owner")?;
                let rows = value
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or("Malformed child details")?;
                if rows.len() > 50 {
                    return Err("Child details page too large".into());
                }
                let current = self.child_thread.as_ref().map(|t| t.cursor).unwrap_or(0);
                if current != after {
                    return Ok(());
                }
                let mut staged = self.child_thread.clone().unwrap_or(ChildThread {
                    child: owner.clone(),
                    cards: vec![],
                    cursor: 0,
                });
                let mut cursor = after;
                for row in rows {
                    let seq = row
                        .get("seq")
                        .and_then(Value::as_u64)
                        .filter(|n| *n > cursor)
                        .ok_or("Invalid child detail sequence")?;
                    let card = row
                        .get("card")
                        .filter(|c| {
                            id(c).is_some()
                                && str_at(c, "type").is_some()
                                && str_at(c, "childRunId") == Some(&child)
                        })
                        .ok_or("Foreign child detail card")?;
                    upsert(&mut staged.cards, card.clone());
                    cursor = seq;
                }
                let next = value
                    .get("nextAfter")
                    .ok_or("Missing child detail cursor")?;
                if !next.is_null()
                    && (rows.len() != 50 || next.as_u64() != Some(cursor) || cursor <= after)
                {
                    return Err("Invalid child detail cursor".into());
                }
                let owner_cursor = owner
                    .get("detailCursor")
                    .and_then(Value::as_u64)
                    .ok_or("Missing child owner cursor")?;
                if owner_cursor < cursor {
                    return Err("Child details beyond owner cursor".into());
                }
                let dirty = self.child_dirty;
                self.child_dirty = false;
                staged.child = owner.clone();
                staged.cursor = cursor;
                self.child_thread = Some(staged);
                let pending_change = dirty
                    && self.child_card(&child).is_some_and(|card| {
                        let expected = card
                            .get("detailCursor")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        expected > cursor
                            || (expected >= cursor
                                && str_at(card, "state") != str_at(owner, "state"))
                    });
                if next.as_u64().is_some() || pending_change {
                    self.read_child(cursor);
                }
            }
            Pending::ChildStop { chat, child, epoch } => {
                if self.mode() == Mode::Chats
                    && self.selected.as_deref() == Some(&chat)
                    && self.selected_child.as_deref() == Some(&child)
                    && self.child_epoch == epoch
                {
                    if !valid_owned(&value, &self.scope, Some(&child))
                        || str_at(&value, "conversationId") != Some(&chat)
                    {
                        return Err("Foreign child stop receipt".into());
                    }
                    // Stop receipt is not a projection. Refresh original parent and child.
                    self.refresh_current();
                    self.read_child(self.child_thread.as_ref().map(|t| t.cursor).unwrap_or(0));
                }
            }
            Pending::ChatRewrite { chat } => {
                if !valid_owned(&value, &self.scope, Some(&chat)) {
                    return Err("Invalid rewrite receipt".into());
                }
                if self.selected.as_deref() == Some(&chat) {
                    self.close_child();
                    self.refresh_current();
                }
                self.refresh_list();
            }
            Pending::Reference {
                chat,
                card,
                reference,
                epoch,
            } => {
                if self.selected.as_deref() != Some(&chat) || self.child_epoch != epoch {
                    return Ok(());
                }
                let still_bound = self
                    .card_by_id(&card)
                    .and_then(|v| v.get("references"))
                    .and_then(Value::as_array)
                    .is_some_and(|refs| refs.contains(&reference));
                if !still_bound {
                    return Ok(());
                }
                if id(&value) != id(&reference)
                    || str_at(&value, "workspaceId") != Some(&self.scope.workspace_id)
                    || value.get("target") != reference.get("target")
                    || str_at(&value, "kind") != str_at(&reference, "kind")
                {
                    return Err("Foreign or changed reference receipt".into());
                }
                let target = value
                    .get("target")
                    .and_then(|v| exact_target(v, str_at(&value, "kind")?))
                    .ok_or("Invalid reference target")?;
                self.enqueue_navigation(chat, target);
            }
            Pending::OpenAttachment { chat } => {
                // Original file authority already processed the explicit request.
                // No native path, local state or OS action.
                if self.selected.as_deref() != Some(&chat) {
                    return Ok(());
                }
            }
            Pending::ChatQueue { chat, text } => {
                if let Some(text) = text {
                    self.sent_text = Some((chat.clone(), text));
                }
                if self.selected.as_deref() == Some(&chat) {
                    self.refresh_current();
                }
                self.refresh_list();
            }
            Pending::ChatRetry { chat } | Pending::ChatRevert { chat } => {
                if self.selected.as_deref() == Some(&chat) {
                    self.refresh_current();
                }
                self.refresh_list();
            }
            Pending::Send {
                chat,
                text,
                attachments,
            } => {
                if let Some(rows) = self.attachments.get_mut(&chat) {
                    rows.retain(|a| !attachments.contains(&a.id));
                }
                self.sent_text = Some((chat.clone(), text));
                if self.selected.as_deref() == Some(&chat) {
                    self.refresh_current();
                }
                self.refresh_list();
            }
            Pending::Stop { chat } | Pending::Decide { chat } | Pending::Plan { chat } => {
                // Never synthesize a message or approval state from transport success.
                if self.selected.as_deref() == Some(&chat) {
                    self.refresh_current();
                }
                self.refresh_list();
            }
            Pending::Presence => {}
        }
        Ok(())
    }
}
