use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};

const ROUTE_KEYS: &[&str] = &[
    "objectId",
    "runId",
    "runCell",
    "compareRunId",
    "view",
    "tab",
    "section",
    "side",
    "sweep",
    "library",
    "itemId",
    "versionId",
    "libraryTab",
    "objects",
    "objectsSort",
    "packages",
    "from",
];
const BROWSING_KEYS: &[&str] = &[
    "runId",
    "runCell",
    "compareRunId",
    "view",
    "tab",
    "section",
    "all",
    "libraryTab",
];
fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
}
fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum LeaveDecision {
    Allow,
    Block { message: String },
    Confirm { message: String },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChanged {
    pub derived: bool,
    pub state: Value,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Home,
    Presets,
    Objects,
    Detail,
    Part,
    Kernel,
    Runs,
    Run,
    RunPart,
    RunTable,
    Library,
    LibraryValues,
    BindingLibrary,
    LibraryDetail,
    Packages,
    Validation,
    NotebookExtract,
    SignalPreflight,
    Task,
    TaskCancel,
    Mutation,
}
impl Slot {
    fn for_command(c: &Command) -> Self {
        use Command::*;
        match c {
            Home { .. } => Self::Home,
            ListObjects { .. } => Self::Objects,
            ReadObject {
                part: ObjectPart::Summary,
                ..
            } => Self::Detail,
            ReadObject {
                part: ObjectPart::Kernel,
                ..
            } => Self::Kernel,
            ReadObject { .. } => Self::Part,
            ReadResources {
                part: ResourcePart::Presets,
                ..
            } => Self::Presets,
            ReadResources { .. } => Self::Packages,
            ListRuns { .. } => Self::Runs,
            ReadRun {
                part: RunPart::Summary,
                ..
            } => Self::Run,
            ReadRun { .. } => Self::RunPart,
            ReadRunTable { .. } => Self::RunTable,
            ReadLibrary { .. } => Self::Library,
            BrowseBindingLibrary { .. } => Self::BindingLibrary,
            ReadLibraryDetail { .. } => Self::LibraryDetail,
            ReadLibraryValues { .. } => Self::LibraryValues,
            ValidateObject { .. } | ValidateSweep { .. } | ValidateWalk { .. } => Self::Validation,
            ValidateNotebookExtract { .. } => Self::NotebookExtract,
            SignalInputPreflight { .. } => Self::SignalPreflight,
            ReadTask { .. } => Self::Task,
            CancelTask { .. } => Self::TaskCancel,
            _ => Self::Mutation,
        }
    }
}
/// Exact original read_object/code page assembly. Only the original entry
/// text becomes editable; other project file offsets are checked, not copied
/// into an editor or persisted. Python chunk offsets are Unicode characters.
#[derive(Debug, Clone, Serialize)]
pub struct SourceRead {
    pub object_id: String,
    pub revision: Revision,
    pub entry: String,
    pub total: usize,
    pub received: usize,
    pub next: Option<String>,
    pub offsets: BTreeMap<String, usize>,
    pub entry_text: String,
    pub complete: bool,
}
impl SourceRead {
    fn apply(&mut self, v: &Value, cursor: Option<&str>) -> Result<(), String> {
        if self.complete
            || self.next.as_deref() != cursor
            || v["chars"].as_u64() != Some(self.total as u64)
        {
            return Err("Source page scope or cursor changed".into());
        }
        let chunks = v["files"].as_array().ok_or("Missing source chunks")?;
        for chunk in chunks {
            let name = text(chunk, "file")
                .filter(|s| {
                    !s.is_empty()
                        && !s.starts_with('/')
                        && !s.contains('\\')
                        && !s.split('/').any(|p| p.is_empty() || p == "." || p == "..")
                })
                .ok_or("Invalid project file identity")?;
            let body = chunk["text"].as_str().ok_or("Missing source text")?;
            let count = body.chars().count();
            let offset = self.offsets.entry(name.clone()).or_default();
            if chunk["from"].as_u64() != Some(*offset as u64) || count == 0 {
                return Err("Original source chunk was duplicated or incomplete".into());
            }
            *offset = offset.checked_add(count).ok_or("Source size overflow")?;
            self.received = self
                .received
                .checked_add(count)
                .ok_or("Source size overflow")?;
            if name == self.entry {
                self.entry_text.push_str(body);
            }
        }
        if self.received > self.total {
            return Err("Source page exceeds original character count".into());
        }
        self.next = match v.get("nextOffset") {
            Some(Value::Null) if self.received == self.total => None,
            Some(n) if n.as_u64() == Some(self.received as u64) && self.received < self.total => {
                Some(self.received.to_string())
            }
            _ => return Err("Source page has invalid continuation".into()),
        };
        self.complete = self.next.is_none() && self.offsets.contains_key(&self.entry);
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct NotebookExtractPreview {
    pub object_id: String,
    pub revision: Revision,
    pub target_kind: Kind,
    pub cells: Option<Vec<String>>,
    pub result: Value,
}
#[derive(Default, Debug, Clone, Serialize)]
pub struct Feed {
    pub home: Option<Value>,
    pub presets: Vec<Value>,
    pub objects: Vec<ObjectRow>,
    pub objects_total: Option<u64>,
    pub folders: Vec<Value>,
    pub objects_next: Option<String>,
    pub detail: Option<ObjectRow>,
    pub object_part: Option<Value>,
    pub source_read: Option<SourceRead>,
    pub binding_library: Option<Value>,
    pub binding_query: Option<String>,
    pub binding_kind: Option<BindingLibraryKind>,
    pub library_detail: Option<Value>,
    pub library_detail_part: Option<LibraryDetailPart>,
    pub library_detail_compare: Option<String>,
    pub library_detail_next: Option<String>,
    pub object_part_cursor: Option<String>,
    pub kernel: Option<Value>,
    pub last_cell_result: Option<Value>,
    pub notebook_extract: Option<NotebookExtractPreview>,
    pub notebook_extract_created: Option<Value>,
    pub runs: Vec<Value>,
    pub runs_next: Option<String>,
    pub run: Option<Value>,
    pub run_part: Option<Value>,
    pub run_table: Option<Value>,
    pub library: Option<Value>,
    pub library_values: Option<Value>,
    pub library_values_query: Option<(String, String, String, String)>,
    pub last_publication: Option<Value>,
    pub import_preview: Option<Value>,
    pub import_config: Option<ImportConfig>,
    pub import_unresolved: BTreeMap<String, Value>,
    pub library_next: Option<String>,
    pub packages: Option<Value>,
    pub validation: Option<Value>,
    pub signal_preflight: Option<Value>,
    pub last_task: Option<Value>,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct UiState {
    pub search: String,
    pub publish_name: String,
    pub publish_note: String,
    pub import_file: String,
    pub import_kind: Option<ImportKind>,
    pub import_date: String,
    pub import_symbol: String,
    pub import_value: String,
    pub import_available_at: String,
    pub import_valid_until: String,
    pub import_field: String,
    pub import_market: String,
    pub import_currency: String,
    pub import_calendar: String,
    pub import_timezone: String,
    pub import_timing: Option<ImportTiming>,
    pub import_non_trading: Option<NonTrading>,
    pub import_net: bool,
    pub import_name: String,
    pub import_note: String,
    pub import_resolutions: BTreeMap<String, String>,
    pub library_start: String,
    pub library_end: String,
    pub library_as_of: String,
    pub folder: Option<String>,
    pub kind: Option<Kind>,
    pub new_kind: Option<Kind>,
    pub new_name: String,
    pub preset: Option<String>,
    pub edit_name: String,
    pub formula: String,
    pub code: String,
    pub params: String,
    pub data: String,
    pub run_settings: String,
    pub binding_search: String,
    pub binding_key: String,
    pub binding_version: String,
    pub draft_id: Option<String>,
    pub draft_revision: Option<Revision>,
    pub edit_folder: String,
    pub cell_id: Option<String>,
    pub cell_source: String,
    pub extract_cells: Vec<String>,
    pub extract_all: bool,
    pub extract_kind: Option<Kind>,
    pub extract_name: String,
    pub run_note: String,
    pub confirm: Option<Command>,
    pub section: Option<ObjectPart>,
    pub new_folder: String,
    pub run_axis_name: String,
    pub run_axis_values: String,
    pub run_axes: Vec<Axis>,
    pub walk_train: u64,
    pub walk_test: u64,
    pub last_task_poll: f64,
}

/// A single instance of Quant's original workspace panel. The embedder must
/// route each outgoing Request through its authorized original module client
/// and echo the exact scope and id on reply. There is no shared/global state.
pub struct QuantPanel {
    scope: Scope,
    state: Map<String, Value>,
    target: Target,
    feed: Feed,
    next_id: u64,
    pending: BTreeMap<u64, Command>,
    queue: VecDeque<Request>,
    changes: VecDeque<StateChanged>,
    pub(crate) ui: UiState,
    pub(crate) draft_dirty: bool,
    pub(crate) error: Option<String>,
    pub(crate) unknown: Option<String>,
    pub(crate) invalidated: bool,
    mounted: bool,
    active_task: Option<ActiveTask>,
}
impl QuantPanel {
    /// Saved opaque state is preserved on untouched captures. Canonical targets
    /// and pre-v0.4 state are interpreted as in QuantShell.readShellState.
    pub fn new(scope: Scope, initial: Value) -> Result<Self, String> {
        if !scope.valid() {
            return Err("Invalid panel scope".into());
        }
        let mut state = initial.as_object().cloned().unwrap_or_default();
        if ["workId", "topicId", "workbench"]
            .iter()
            .any(|k| state.contains_key(*k))
        {
            state.clear();
        }
        if !state.contains_key("view") {
            if let Some(v) = state
                .get("strategyView")
                .filter(|v| matches!(v.as_str(), Some("work" | "results")))
                .cloned()
            {
                state.insert("view".into(), v);
            }
        }
        let target = if state.len() == 1 {
            if let Some(v) = state.get("objectId").and_then(Value::as_str) {
                let t = Target::parse(v);
                state = Self::navigate_state(&Map::new(), &t);
                t
            } else {
                Self::target_of(&state)
            }
        } else {
            Self::target_of(&state)
        };
        if !target.valid() {
            return Err("Invalid saved Quant target".into());
        }
        Ok(Self {
            scope,
            state,
            target,
            feed: Feed::default(),
            next_id: 1,
            pending: BTreeMap::new(),
            queue: VecDeque::new(),
            changes: VecDeque::new(),
            ui: UiState::default(),
            draft_dirty: false,
            error: None,
            unknown: None,
            invalidated: false,
            mounted: false,
            active_task: None,
        })
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn target(&self) -> &Target {
        &self.target
    }
    pub fn feed(&self) -> &Feed {
        &self.feed
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn unknown(&self) -> Option<&str> {
        self.unknown.as_deref()
    }
    pub fn capture_state(&self) -> Value {
        Value::Object(self.state.clone())
    }
    pub fn take_state_changes(&mut self) -> Vec<StateChanged> {
        self.changes.drain(..).collect()
    }
    pub fn take_requests(&mut self) -> Vec<Request> {
        self.queue.drain(..).collect()
    }
    pub fn busy(&self) -> bool {
        self.pending.values().any(Command::is_write)
            || self
                .active_task
                .as_ref()
                .is_some_and(|t| !t.status_unavailable)
    }
    pub fn active_task(&self) -> Option<&ActiveTask> {
        self.active_task.as_ref()
    }
    /// Polling is idempotent and can only address the exact accepted TaskRef.
    /// The embedding Shell owns the actual scheduling and original task API auth.
    pub fn poll_task(&mut self) -> Result<(), String> {
        let t = self.active_task.as_ref().ok_or("No accepted task")?;
        if self
            .pending
            .values()
            .any(|c| matches!(c, Command::ReadTask { .. } | Command::CancelTask { .. }))
        {
            return Ok(());
        }
        self.enqueue(Command::ReadTask {
            task_id: t.task_id.clone(),
        })
    }
    pub fn request_cancel_task(&mut self) -> Result<(), String> {
        let t = self.active_task.as_ref().ok_or("No accepted task")?;
        if t.cancel_attempted || t.status_unavailable {
            return Err("Cancellation already requested or task status unavailable; inspect original task status.".into());
        }
        let id = t.task_id.clone();
        // A previous read might return out of order. Retire only that observation;
        // never cancel/replay the actual action.
        self.pending
            .retain(|_, c| !matches!(c, Command::ReadTask { .. }));
        self.queue.retain(|q| self.pending.contains_key(&q.id));
        self.enqueue(Command::CancelTask { task_id: id })?;
        self.active_task.as_mut().unwrap().cancel_attempted = true;
        Ok(())
    }
    pub fn reading(&self) -> bool {
        self.pending.values().any(|c| !c.is_write())
    }
    pub fn draft_dirty(&self) -> bool {
        self.draft_dirty
    }
    pub fn set_draft_dirty(&mut self, dirty: bool) {
        self.draft_dirty = dirty;
        if dirty {
            self.feed.validation = None;
            self.feed.signal_preflight = None;
            self.pending.retain(|_, c| {
                !matches!(
                    c,
                    Command::ValidateObject { .. } | Command::SignalInputPreflight { .. }
                )
            });
            self.queue.retain(|q| self.pending.contains_key(&q.id));
        }
    }
    pub fn all(&self) -> bool {
        self.state.get("all").and_then(Value::as_bool) == Some(true)
    }
    pub fn mount(&mut self) -> Result<(), String> {
        if self.mounted || self.invalidated {
            return Err("Panel cannot mount twice or after retirement".into());
        }
        self.mounted = true;
        self.enqueue(Command::ReadResources {
            part: ResourcePart::Presets,
            cursor: None,
        })?;
        if matches!(self.target, Target::Object { .. } | Target::Run { .. }) {
            self.enqueue(Command::Adopt {
                state: self.capture_state(),
            })?;
        } else {
            self.refresh()?;
        }
        Ok(())
    }
    pub fn prepare_leave(&self, _reason: &str) -> LeaveDecision {
        if self.pending.values().any(Command::is_write)
            || self.draft_dirty
            || self.unknown.is_some()
        {
            return LeaveDecision::Block{message:"Save or discard changes and reconcile any uncertain action before leaving this research.".into()};
        }
        // Detaching an accepted saved-cell task does not stop the original kernel.
        // Private interactive kernel sockets still belong to compatibility.
        LeaveDecision::Allow
    }
    pub fn dispose(&mut self) {
        self.invalidated = true;
        self.pending.clear();
        self.queue.clear();
        self.changes.clear();
        // UI detach is not cancellation. Original task continues under Host ownership.
        self.active_task = None;
    }
    pub fn accept_target(&mut self, target: &str) -> Result<(), String> {
        self.navigate(Target::parse(target))
    }
    pub fn navigate(&mut self, target: Target) -> Result<(), String> {
        if self.active_task.is_some() {
            return Err("Wait for the accepted task to finish or close this panel; closing does not cancel it.".into());
        }
        if !matches!(self.prepare_leave("detach"), LeaveDecision::Allow) {
            return Err("Finish pending edits before navigation.".into());
        }
        if !target.valid() {
            return Err("Invalid target".into());
        }
        self.cancel_reads();
        self.set_target(target);
        self.refresh()
    }
    fn cancel_reads(&mut self) {
        self.pending.retain(|_, c| {
            c.is_write()
                || matches!(
                    c,
                    Command::ReadResources {
                        part: ResourcePart::Presets,
                        ..
                    }
                )
        });
        self.queue.retain(|q| self.pending.contains_key(&q.id));
    }
    fn set_target(&mut self, t: Target) {
        let before = self.state.clone();
        self.state = Self::navigate_state(&self.state, &t);
        let derived = before
            .keys()
            .chain(self.state.keys())
            .all(|k| BROWSING_KEYS.contains(&k.as_str()) || before.get(k) == self.state.get(k));
        if before != self.state {
            self.changes.push_back(StateChanged {
                derived,
                state: self.capture_state(),
            });
        }
        self.target = t;
        let presets = std::mem::take(&mut self.feed.presets);
        self.feed = Feed {
            presets,
            ..Default::default()
        };
        self.ui.draft_id = None;
        self.ui.draft_revision = None;
        self.ui.confirm = None;
        self.ui.section = None;
        self.ui.cell_id = None;
        self.ui.extract_cells.clear();
        self.ui.extract_name.clear();
        self.ui.extract_all = false;
        self.ui.extract_kind = None;
        self.ui.publish_name.clear();
        self.ui.publish_note.clear();
        self.ui.library_start.clear();
        self.ui.library_end.clear();
        self.ui.library_as_of.clear();
        self.ui.import_resolutions.clear();
        self.ui.run_axes.clear();
        self.ui.run_axis_name.clear();
        self.ui.run_axis_values.clear();
        self.error = None;
        self.draft_dirty = false;
    }
    fn target_of(state: &Map<String, Value>) -> Target {
        let v = Value::Object(state.clone());
        if state.get("library").and_then(Value::as_bool) == Some(true) {
            return Target::Library {
                item_id: text(&v, "itemId"),
                version_id: text(&v, "versionId"),
            };
        }
        if state.get("packages").and_then(Value::as_bool) == Some(true) {
            return Target::Packages;
        }
        if state.get("objects").and_then(Value::as_bool) == Some(true) {
            return Target::Objects;
        }
        if let Some(run_id) = text(&v, "runId") {
            return Target::Run {
                run_id,
                cell: v.get("runCell").and_then(Value::as_u64),
                compare_to: text(&v, "compareRunId"),
            };
        }
        if let Some(object_id) = text(&v, "objectId") {
            return Target::Object { object_id };
        }
        Target::Home
    }
    fn navigate_state(state: &Map<String, Value>, target: &Target) -> Map<String, Value> {
        let mut m = state.clone();
        for key in ROUTE_KEYS {
            m.remove(*key);
        }
        match target {
            Target::Home => {}
            Target::Objects => {
                m.insert("objects".into(), json!(true));
            }
            Target::Packages => {
                m.insert("packages".into(), json!(true));
                if let Some(o) = state.get("objectId") {
                    m.insert("from".into(), o.clone());
                }
            }
            Target::Library {
                item_id,
                version_id,
            } => {
                m.insert("library".into(), json!(true));
                if let Some(x) = item_id {
                    m.insert("itemId".into(), json!(x));
                }
                if let Some(x) = version_id {
                    m.insert("versionId".into(), json!(x));
                }
            }
            Target::Object { object_id } => {
                m.insert("objectId".into(), json!(object_id));
            }
            Target::Run {
                run_id,
                cell,
                compare_to,
            } => {
                m.insert("runId".into(), json!(run_id));
                m.insert("view".into(), json!("results"));
                if let Some(c) = cell {
                    m.insert("runCell".into(), json!(c));
                }
                if let Some(c) = compare_to {
                    if c != run_id {
                        m.insert("compareRunId".into(), json!(c));
                    }
                }
            }
        }
        m
    }
    fn enqueue(&mut self, command: Command) -> Result<(), String> {
        if self.invalidated || !self.mounted {
            return Err("Panel is not mounted".into());
        }
        if command.is_write()
            && !matches!(command, Command::CancelTask { .. })
            && (self.busy() || self.unknown.is_some())
        {
            return Err("One action is unresolved; do not retry.".into());
        }
        if !command.is_write() {
            let slot = Slot::for_command(&command);
            self.pending.retain(|_, c| Slot::for_command(c) != slot);
            self.queue.retain(|q| self.pending.contains_key(&q.id));
        }
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Request counter exhausted")?;
        self.pending.insert(id, command.clone());
        self.queue.push_back(Request {
            scope: self.scope.clone(),
            id,
            command,
        });
        Ok(())
    }
    pub fn refresh(&mut self) -> Result<(), String> {
        if self.busy() || self.draft_dirty || self.unknown.is_some() {
            return Err("Unresolved change blocks refresh".into());
        }
        match self.target.clone() {
            Target::Home => self.enqueue(Command::Home { all: self.all() }),
            Target::Objects => {
                self.feed.objects.clear();
                self.feed.objects_next = None;
                self.enqueue(Command::ListObjects {
                    all: self.all(),
                    kind: self.ui.kind,
                    query: self.ui.search.clone(),
                    folder: self.ui.folder.clone(),
                    cursor: None,
                })
            }
            Target::Object { object_id } => {
                self.feed.object_part = None;
                self.feed.notebook_extract = None;
                self.feed.signal_preflight = None;
                self.pending.retain(|_, c| {
                    !matches!(
                        c,
                        Command::ValidateNotebookExtract { .. }
                            | Command::SignalInputPreflight { .. }
                    )
                });
                self.queue.retain(|q| self.pending.contains_key(&q.id));
                self.ui.extract_cells.clear();
                self.feed.runs.clear();
                self.feed.runs_next = None;
                self.enqueue(Command::ReadObject {
                    object_id: object_id.clone(),
                    part: ObjectPart::Summary,
                    cursor: None,
                })?;
                self.enqueue(Command::ListRuns {
                    object_id,
                    all: self.all(),
                    cursor: None,
                })
            }
            Target::Run {
                run_id,
                cell,
                compare_to,
            } => {
                self.feed.run_part = None;
                self.feed.run_table = None;
                self.enqueue(Command::ReadRun {
                    run_id,
                    part: RunPart::Summary,
                    cell,
                    compare_to,
                })
            }
            Target::Library {
                item_id,
                version_id,
            } => {
                self.feed.library = None;
                self.feed.library_next = None;
                self.enqueue(Command::ReadLibrary {
                    item_id,
                    version_id,
                    query: self.ui.search.clone(),
                    cursor: None,
                })
            }
            Target::Packages => self.enqueue(Command::ReadResources {
                part: ResourcePart::Packages,
                cursor: None,
            }),
        }
    }
    pub fn set_all(&mut self, all: bool) -> Result<(), String> {
        if self.busy() || self.draft_dirty || self.unknown.is_some() {
            return Err("Unresolved edit".into());
        }
        if self.all() != all {
            self.state.insert("all".into(), json!(all));
            self.changes.push_back(StateChanged {
                derived: true,
                state: self.capture_state(),
            });
            self.refresh()?;
        }
        Ok(())
    }
    pub fn search(
        &mut self,
        query: String,
        kind: Option<Kind>,
        folder: Option<String>,
    ) -> Result<(), String> {
        if !matches!(self.target, Target::Objects | Target::Library { .. }) {
            return Err("Search is only available in object/library directory".into());
        }
        self.ui.search = query;
        self.ui.kind = kind;
        self.ui.folder = folder;
        self.refresh()
    }
    /// Host calls this on original Quant events. Do not replace drafts or retry
    /// writes: stale authoritative data is flagged and can be refreshed explicitly.
    pub fn module_event(&mut self, scope: &Scope, name: &str) -> bool {
        if &self.scope != scope
            || self.invalidated
            || !matches!(
                name,
                "quant.object_changed"
                    | "quant.object_run_changed"
                    | "quant.library_changed"
                    | "quant.optional_packages_changed"
                    | "quant.packages_changed"
                    | "quant.research_completed"
                    | "quant.research_lists_changed"
            )
        {
            return false;
        }
        if self.active_task.is_some() {
            return self.poll_task().is_ok();
        }
        if self.draft_dirty || self.busy() || self.unknown.is_some() {
            self.error = Some(
                "Research changed elsewhere. Finish or discard your draft, then reload.".into(),
            );
            return true;
        }
        self.refresh().is_ok()
    }
    pub fn read_kernel(&mut self) -> Result<(), String> {
        let Some(o) = self
            .feed
            .detail
            .as_ref()
            .filter(|o| o.kind == Kind::Notebook && o.workspace_id == self.scope.workspace_id)
        else {
            return Err("Open this workspace's notebook".into());
        };
        self.enqueue(Command::ReadObject {
            object_id: o.object_id.clone(),
            part: ObjectPart::Kernel,
            cursor: None,
        })
    }
    pub fn read_part(&mut self, part: ObjectPart) -> Result<(), String> {
        if part == ObjectPart::Kernel {
            return self.read_kernel();
        }
        if self.draft_dirty {
            return Err("Save or discard the current draft before opening another section.".into());
        }
        let Target::Object { object_id } = self.target.clone() else {
            return Err("No object selected".into());
        };
        self.feed.object_part = None;
        if part == ObjectPart::Code {
            self.feed.source_read = None;
            self.ui.code.clear();
        }
        self.ui.section = Some(part);
        self.enqueue(Command::ReadObject {
            object_id,
            part,
            cursor: None,
        })
    }
    pub fn more_object_part(&mut self) -> Result<(), String> {
        if self.draft_dirty {
            return Err("Save or discard the current draft before paging.".into());
        }
        let (Target::Object { object_id }, Some(part), Some(cursor)) = (
            self.target.clone(),
            self.ui.section,
            self.feed.object_part_cursor.clone(),
        ) else {
            return Err("No next page".into());
        };
        self.enqueue(Command::ReadObject {
            object_id,
            part,
            cursor: Some(cursor),
        })
    }
    pub fn publication_request_id(&self) -> String {
        format!(
            "quant-native:{}:{}:{}",
            self.scope.panel_id, self.scope.generation, self.next_id
        )
    }
    pub fn read_library_values(
        &mut self,
        start: String,
        end: String,
        as_of: String,
        cursor: Option<String>,
    ) -> Result<(), String> {
        let Target::Library {
            version_id: Some(version_id),
            ..
        } = self.target.clone()
        else {
            return Err("Select exact immutable library version".into());
        };
        if !self
            .feed
            .library
            .as_ref()
            .is_some_and(|v| field(&v["selectedVersion"], "versionId") == version_id)
            || start.is_empty()
            || end.is_empty()
            || as_of.is_empty()
        {
            return Err("Select a loaded version and explicit start/end/as-of dates".into());
        }
        let query = (
            version_id.clone(),
            start.clone(),
            end.clone(),
            as_of.clone(),
        );
        if let Some(c) = cursor.as_ref() {
            if self.feed.library_values_query.as_ref() != Some(&query)
                || self
                    .feed
                    .library_values
                    .as_ref()
                    .and_then(|v| text(v, "nextCursor"))
                    .as_ref()
                    != Some(c)
            {
                return Err(
                    "Use the exact previous value query and cursor, or start a new query".into(),
                );
            }
        } else {
            self.feed.library_values = None;
            self.feed.library_values_query = None;
        }
        self.enqueue(Command::ReadLibraryValues {
            version_id,
            start,
            end,
            as_of,
            cursor,
        })
    }
    pub fn select_sweep_cell(&mut self, cell: u64) -> Result<(), String> {
        let Target::Run {
            run_id,
            cell: None,
            compare_to,
        } = self.target.clone()
        else {
            return Err("Open the sweep parent grid first".into());
        };
        if !self.feed.run.as_ref().is_some_and(|r| {
            field(r, "runId") == run_id
                && field(r, "runKind") == "sweep"
                && field(r, "state") == "completed"
        }) || !self.feed.run_part.as_ref().is_some_and(|p| {
            field(p, "runId") == run_id
                && field(p, "part") == "sweep"
                && p["data"]["cells"].as_array().is_some_and(|rows| {
                    rows.iter().any(|r| {
                        r["index"].as_u64().or_else(|| r["cell"].as_u64()) == Some(cell)
                            && field(r, "state") == "completed"
                    })
                })
        }) {
            return Err("Select an authoritative completed sweep cell".into());
        }
        self.navigate(Target::Run {
            run_id,
            cell: Some(cell),
            compare_to,
        })
    }
    pub fn read_run_part(&mut self, part: RunPart) -> Result<(), String> {
        let Target::Run {
            run_id,
            cell,
            compare_to,
        } = self.target.clone()
        else {
            return Err("No run selected".into());
        };
        if !self
            .feed
            .run
            .as_ref()
            .is_some_and(|v| field(v, "runId") == run_id)
        {
            return Err("Wait for the authorized original run summary".into());
        }
        self.feed.run_part = None;
        self.enqueue(Command::ReadRun {
            run_id,
            part,
            cell,
            compare_to,
        })
    }
    pub fn read_run_table(
        &mut self,
        table: RunTable,
        cursor: Option<String>,
    ) -> Result<(), String> {
        let Target::Run { run_id, cell, .. } = self.target.clone() else {
            return Err("No run selected".into());
        };
        self.enqueue(Command::ReadRunTable {
            run_id,
            table,
            cell,
            cursor,
        })
    }
    pub fn more(&mut self) -> Result<(), String> {
        match self.target.clone() {
            Target::Objects => {
                let c = self
                    .feed
                    .objects_next
                    .clone()
                    .ok_or("No next object page")?;
                self.enqueue(Command::ListObjects {
                    all: self.all(),
                    kind: self.ui.kind,
                    query: self.ui.search.clone(),
                    folder: self.ui.folder.clone(),
                    cursor: Some(c),
                })
            }
            Target::Object { object_id } => {
                let c = self.feed.runs_next.clone().ok_or("No next run page")?;
                self.enqueue(Command::ListRuns {
                    object_id,
                    all: self.all(),
                    cursor: Some(c),
                })
            }
            Target::Library {
                item_id,
                version_id,
            } => {
                let c = self
                    .feed
                    .library_next
                    .clone()
                    .ok_or("No next library page")?;
                self.enqueue(Command::ReadLibrary {
                    item_id,
                    version_id,
                    query: self.ui.search.clone(),
                    cursor: Some(c),
                })
            }
            _ => Err("No next page".into()),
        }
    }
    pub fn submit(&mut self, mut command: Command) -> Result<(), String> {
        if self.busy() || self.unknown.is_some() {
            return Err("Unresolved action: reconcile first".into());
        }
        let current = self.feed.detail.as_ref();
        let current_id = current.map(|o| o.object_id.as_str());
        let exact_revision = |id: &str, rv: &Revision| {
            current.is_some_and(|o| o.object_id == id && o.revision().as_ref() == Some(rv))
                && (!self.draft_dirty || self.ui.draft_revision.as_ref() == Some(rv))
        };
        let is_selected_run = |id: &str| {
            matches!(&self.target,Target::Run{run_id,..} if run_id==id)
                && self
                    .feed
                    .run
                    .as_ref()
                    .is_some_and(|v| field(v, "runId") == id)
        };
        let is_sweep = matches!(
            &command,
            Command::StartSweep { .. } | Command::ValidateSweep { .. }
        );
        match &mut command {
            Command::ValidateNotebookExtract {
                object_id,
                revision,
                target_kind,
                cells,
            }
            | Command::CreateNotebookExtract {
                object_id,
                revision,
                target_kind,
                cells,
                ..
            } => {
                if self.draft_dirty
                    || self.active_task.is_some()
                    || *target_kind == Kind::Notebook
                    || !exact_revision(object_id, revision)
                    || !current.is_some_and(|o| {
                        o.kind == Kind::Notebook && o.workspace_id == self.scope.workspace_id
                    })
                    || !self.feed.object_part.as_ref().is_some_and(|part| {
                        field(part, "part") == "notebook"
                            && field(part, "objectId") == object_id
                            && part["version"].as_u64() == Some(revision.version)
                            && field(part, "projectDigest") == revision.project_digest
                            && cells.as_ref().is_none_or(|ids| {
                                !ids.is_empty()
                                    && ids.iter().collect::<std::collections::BTreeSet<_>>().len()
                                        == ids.len()
                                    && part["cells"].as_array().is_some_and(|rows| {
                                        ids.iter().all(|id| {
                                            rows.iter().any(|r| {
                                                field(r, "cellId") == id
                                                    && field(r, "cellType") == "code"
                                            })
                                        })
                                    })
                            })
                    })
                {
                    return Err("Select saved code cells on the current notebook page, or all saved code cells, at the exact revision".into());
                }
            }
            Command::CreateObject {
                copy_of,
                kind,
                name,
                ..
            } => {
                if self.draft_dirty {
                    return Err("Save current draft first".into());
                }
                if name.as_ref().is_some_and(|v| v.trim().is_empty()) {
                    return Err("Name cannot be empty".into());
                }
                if let Some(id) = copy_of
                    && !current.is_some_and(|o| o.object_id == *id && o.kind == *kind)
                    && !self
                        .feed
                        .objects
                        .iter()
                        .any(|o| o.object_id == *id && o.kind == *kind)
                {
                    return Err("Copy needs authoritative object".into());
                }
            }
            Command::UpdateObject {
                object_id,
                revision,
                patch,
            } => {
                if !exact_revision(object_id, revision) || patch.empty() {
                    return Err("Require current object version/digest and changes".into());
                }
                if let Some(mode) = patch.mode {
                    if self.draft_dirty
                        || !current.is_some_and(|o| {
                            mode.valid(o.kind)
                                && o.workspace_id == self.scope.workspace_id
                                && o.mode.as_deref() != Some(mode.key())
                        })
                        || patch.write_as_code.is_some()
                        || patch.code.is_some()
                        || patch.formula.is_some()
                        || patch.name.is_some()
                        || patch.params.is_some()
                        || patch.data.is_some()
                        || patch.run.is_some()
                        || patch.library_inputs.is_some()
                    {
                        return Err(
                            "Save edits first, then switch one supported original research mode"
                                .into(),
                        );
                    }
                }
                if patch.write_as_code.is_some() {
                    if patch.write_as_code != Some(true)
                        || self.draft_dirty
                        || !current.is_some_and(|o| {
                            o.kind == Kind::Signal
                                && o.workspace_id == self.scope.workspace_id
                                && o.mode.as_deref() == Some("formula")
                        })
                        || patch.mode.is_some()
                        || patch.code.is_some()
                        || patch.formula.is_some()
                        || patch.name.is_some()
                        || patch.params.is_some()
                        || patch.data.is_some()
                        || patch.run.is_some()
                        || patch.library_inputs.is_some()
                    {
                        return Err(
                            "Save the original signal formula before converting to code".into()
                        );
                    }
                }
                if patch.code.is_some()
                    && !current.is_some_and(|o| {
                        (o.kind == Kind::Strategy || o.mode.as_deref() == Some("code"))
                            && o.workspace_id == self.scope.workspace_id
                            && self.feed.source_read.as_ref().is_some_and(|source| {
                                source.complete
                                    && source.object_id == o.object_id
                                    && source.revision == *revision
                                    && o.entry.as_deref() == Some(source.entry.as_str())
                            })
                    })
                {
                    return Err(
                        "Read the complete original entry source at the current revision first"
                            .into(),
                    );
                }
                if let Some(bindings) = patch.library_inputs.as_ref() {
                    if self.draft_dirty
                        || !current.is_some_and(|o| {
                            o.kind == Kind::Signal
                                && matches!(
                                    o.mode.as_deref(),
                                    Some("formula" | "tabular_ml" | "code")
                                )
                                && o.workspace_id == self.scope.workspace_id
                        })
                        || bindings.len() != 1
                        || patch.mode.is_some()
                        || patch.write_as_code.is_some()
                        || patch.code.is_some()
                        || patch.formula.is_some()
                        || patch.name.is_some()
                        || patch.params.is_some()
                        || patch.data.is_some()
                        || patch.run.is_some()
                        || !bindings.iter().all(|(key, vid)| {
                            !key.trim().is_empty()
                                && key.len() <= 128
                                && key.trim() == key
                                && !key.chars().any(char::is_control)
                                && match vid {
                                    None => current.is_some_and(|o| {
                                        o.extra
                                            .get("libraryInputs")
                                            .or_else(|| o.settings.get("libraryInputs"))
                                            .is_some_and(|b| {
                                                b.get(key).is_some_and(Value::is_string)
                                            })
                                    }),
                                    Some(id) => {
                                        !id.is_empty()
                                            && self.feed.binding_library.as_ref().is_some_and(|b| {
                                                b["item"]["kind"] == "signal"
                                                    && field(&b["selectedVersion"], "versionId")
                                                        == id
                                                    || b["items"].as_array().is_some_and(|rows| {
                                                        rows.iter().any(|r| {
                                                            r["kind"] == "signal"
                                                                && field(r, "latestVersionId") == id
                                                        })
                                                    })
                                            })
                                    }
                                }
                        })
                    {
                        return Err("Choose an exact original signal snapshot version or remove an existing named Signal binding after saving other edits".into());
                    }
                }
                if patch.name.as_ref().is_some_and(|v| v.trim().is_empty()) {
                    return Err("Name cannot be empty".into());
                }
                if let Some(data) = patch.data.take() {
                    patch.data = Some(serialize_data_settings(data)?);
                }
            }
            Command::MoveObject {
                object_id,
                revision,
                ..
            } => {
                if !exact_revision(object_id, revision) || self.draft_dirty {
                    return Err("Require current revision and no draft".into());
                }
            }
            Command::DeleteObject { object_id } => {
                if current_id != Some(object_id) || self.draft_dirty {
                    return Err("Open current object and finish edits before deleting".into());
                }
            }
            Command::BrowseBindingLibrary {
                object_id,
                kind,
                query,
                cursor,
                version_id,
            } => {
                if current_id != Some(object_id)
                    || !current.is_some_and(|o| {
                        binding_kind_for(o) == Some(*kind)
                            && o.workspace_id == self.scope.workspace_id
                    })
                    || self.draft_dirty
                {
                    return Err("Open a saved Signal or Allocation in this workspace to select the matching Library versions".into());
                }
                if version_id.as_ref().is_some_and(|id| id.trim().is_empty())
                    || (version_id.is_some() && (cursor.is_some() || !query.trim().is_empty()))
                {
                    return Err("Choose either catalog search or exact version".into());
                }
                if cursor.is_some()
                    && (self.feed.binding_kind != Some(*kind)
                        || self.feed.binding_query.as_deref() != Some(query.as_str())
                        || !self
                            .feed
                            .binding_library
                            .as_ref()
                            .is_some_and(|v| text(v, "nextCursor") == *cursor))
                {
                    return Err("Use the exact upstream catalog cursor and query".into());
                }
            }
            Command::SignalInputPreflight {
                object_id,
                revision,
            } => {
                if self.draft_dirty
                    || !exact_revision(object_id, revision)
                    || !current.is_some_and(|o| {
                        o.kind == Kind::Signal
                            && o.workspace_id == self.scope.workspace_id
                            && matches!(o.mode.as_deref(), Some("multi_factor" | "tabular_ml"))
                    })
                {
                    return Err(
                        "Save exact Signal settings before the original local-only preflight"
                            .into(),
                    );
                }
                self.feed.signal_preflight = None;
            }
            Command::SignalFactorEdit {
                object_id,
                revision,
                old_version_id,
                new_version_id,
                params,
            } => {
                if self.draft_dirty
                    || !exact_revision(object_id, revision)
                    || !current.is_some_and(|o| {
                        o.kind == Kind::Signal
                            && o.workspace_id == self.scope.workspace_id
                            && o.mode.as_deref() == Some("multi_factor")
                    })
                {
                    return Err(
                        "Open exact saved multi-factor Signal and finish other edits".into(),
                    );
                }
                let computed = self
                    .signal_factor_params(old_version_id.as_deref(), new_version_id.as_deref())?;
                if params.as_ref().is_some_and(|p| p != &computed) {
                    return Err("Factor selection changed, review exact current list".into());
                }
                *params = Some(computed);
            }
            Command::AllocationPoolEdit {
                object_id,
                revision,
                version_id,
                remove,
                params,
            } => {
                if self.draft_dirty
                    || !exact_revision(object_id, revision)
                    || !current.is_some_and(|o| {
                        o.kind == Kind::Allocation && o.workspace_id == self.scope.workspace_id
                    })
                {
                    return Err("Open the exact saved Allocation and finish any draft first".into());
                }
                let computed = self.allocation_pool_params(version_id, *remove)?;
                if params.as_ref().is_some_and(|p| p != &computed) {
                    return Err(
                        "Allocation pool preview changed; review the original current pool".into(),
                    );
                }
                *params = Some(computed);
            }
            Command::ReadLibraryDetail {
                item_id,
                version_id,
                part,
                compare_to,
                cursor,
            } => {
                if !matches!(&self.target,Target::Library{item_id:Some(i),version_id:Some(v)} if i==item_id&&v==version_id)
                    || !self.feed.library.as_ref().is_some_and(|l| {
                        field(&l["item"], "itemId") == item_id
                            && field(&l["selectedVersion"], "versionId") == version_id
                    })
                {
                    return Err("Open an exact immutable Library version first".into());
                }
                if *part == LibraryDetailPart::Summary {
                    if cursor.is_some()
                        || !compare_to.as_ref().is_some_and(|other| {
                            other != version_id
                                && self.feed.library.as_ref().is_some_and(|l| {
                                    l["versions"].as_array().is_some_and(|rows| {
                                        rows.iter().any(|r| field(r, "versionId") == other)
                                    })
                                })
                        })
                    {
                        return Err(
                            "Select a different version of this exact Library item to compare"
                                .into(),
                        );
                    }
                } else if compare_to.is_some() {
                    return Err("Only the original summary supports version comparison".into());
                }
                if cursor.is_some()
                    && (matches!(part, LibraryDetailPart::Report | LibraryDetailPart::Summary)
                        || self.feed.library_detail_part != Some(*part)
                        || self.feed.library_detail_next.as_ref() != cursor.as_ref())
                {
                    return Err("Continue the exact previous Library detail page".into());
                }
            }
            Command::ValidateObject { object_id, .. } => {
                if current_id != Some(object_id) {
                    return Err("Open current object first".into());
                }
            }
            Command::StartRun { object_id, .. } => {
                if current_id != Some(object_id)
                    || self.draft_dirty
                    || current.is_some_and(|o| {
                        o.kind == Kind::Notebook || o.workspace_id != self.scope.workspace_id
                    })
                {
                    return Err("Require saved research object in this workspace".into());
                }
            }
            Command::StartSweep {
                object_id, axes, ..
            }
            | Command::ValidateSweep { object_id, axes }
            | Command::StartWalk {
                object_id, axes, ..
            }
            | Command::ValidateWalk {
                object_id, axes, ..
            } => {
                if current_id != Some(object_id)
                    || self.draft_dirty
                    || !current.is_some_and(|o| {
                        (o.kind == Kind::Strategy || (o.kind == Kind::Allocation && is_sweep))
                            && o.workspace_id == self.scope.workspace_id
                    })
                    || axes.is_empty()
                    || axes.iter().any(|a| a.name.trim().is_empty())
                {
                    return Err(
                        "Require saved strategy in this workspace and named sweep axes.".into(),
                    );
                }
            }
            Command::ExpandCell { run_id, cell } => {
                if !is_selected_run(run_id)
                    || !matches!(&self.target,Target::Run{cell:Some(c),..} if c==cell)
                    || !self.feed.run.as_ref().is_some_and(|r| {
                        field(r, "workspaceId") == self.scope.workspace_id
                            && field(r, "objectKind") == "strategy"
                            && field(r, "runKind") == "sweep"
                            && field(r, "state") == "completed"
                            && r["cell"].as_u64() == Some(*cell)
                            && r["reportBuilt"] == false
                    })
                {
                    return Err(
                        "Select exact completed strategy sweep cell with no expanded report".into(),
                    );
                }
            }
            Command::CancelRun { run_id } | Command::AnnotateRun { run_id, .. } => {
                if !is_selected_run(run_id) {
                    return Err("Open current run first".into());
                }
            }
            Command::PreviewImport {
                config,
                preview_id,
                cursor,
            } => {
                if !matches!(
                    self.target,
                    Target::Library {
                        item_id: None,
                        version_id: None
                    }
                ) || !config.valid()
                {
                    return Err("Select the Library directory and complete a workspace-relative CSV/Parquet import".into());
                }
                if preview_id.is_some() || cursor.is_some() {
                    if self.feed.import_config.as_ref() != Some(&*config)
                        || !self.feed.import_preview.as_ref().is_some_and(|p| {
                            text(p, "previewId") == *preview_id
                                && text(p, "nextCursor") == *cursor
                                && cursor.is_some()
                        })
                    {
                        return Err("Use the exact previous import preview and cursor".into());
                    }
                } else {
                    self.feed.import_preview = None;
                    self.feed.import_config = None;
                    self.feed.import_unresolved.clear();
                    self.ui.import_resolutions.clear();
                }
            }
            Command::PublishImport {
                preview_id,
                name,
                resolutions,
                request_id,
                ..
            } => {
                let valid_target = matches!(
                    self.target,
                    Target::Library {
                        item_id: None,
                        version_id: None
                    }
                );
                let Some(p) = self
                    .feed
                    .import_preview
                    .as_ref()
                    .filter(|p| field(p, "previewId") == preview_id)
                else {
                    return Err("Preview this workspace file first".into());
                };
                let counts = &p["counts"];
                let need = counts["ambiguous"]
                    .as_u64()
                    .unwrap_or(u64::MAX)
                    .saturating_add(counts["unmatched"].as_u64().unwrap_or(u64::MAX));
                if !valid_target
                    || self.feed.import_config.is_none()
                    || name.trim().is_empty()
                    || request_id.is_empty()
                    || request_id.len() > 128
                    || need != self.feed.import_unresolved.len() as u64
                    || resolutions.len() != self.feed.import_unresolved.len()
                    || !self.feed.import_unresolved.iter().all(|(key, row)| {
                        resolutions.get(key).is_some_and(|choice| {
                            !choice.trim().is_empty()
                                && (choice == "skip"
                                    || !row["candidates"].is_array()
                                    || row["candidates"]
                                        .as_array()
                                        .unwrap()
                                        .iter()
                                        .any(|r| field(r, "instrumentId") == choice))
                        })
                    })
                {
                    return Err("Read and explicitly resolve all ambiguous/unmatched rows before publication".into());
                }
            }
            Command::RerunSnapshot {
                item_id,
                base_version_id,
                request_id,
                ..
            } => {
                if !matches!(&self.target,Target::Library{item_id:Some(i),version_id:Some(v)} if i==item_id&&v==base_version_id)
                    || request_id.is_empty()
                    || request_id.len() > 128
                    || !self.feed.library.as_ref().is_some_and(|l| {
                        field(&l["item"], "itemId") == item_id
                            && field(&l["selectedVersion"], "versionId") == base_version_id
                            && l["selectedVersion"]["canRerun"] == true
                            && l["selectedVersion"]["sourceKind"] != "import"
                    })
                {
                    return Err("Select an exact original rerunnable snapshot version".into());
                }
            }
            Command::PublishRun {
                run_id,
                cell,
                name,
                request_id,
                ..
            } => {
                if !is_selected_run(run_id)
                    || !matches!(&self.target,Target::Run{cell:c,..} if c==cell)
                    || name.trim().is_empty()
                    || request_id.is_empty()
                    || request_id.len() > 128
                    || !self.feed.run.as_ref().is_some_and(|r| {
                        field(r, "workspaceId") == self.scope.workspace_id
                            && field(r, "state") == "completed"
                            && matches!(
                                field(r, "objectKind"),
                                "signal" | "strategy" | "allocation"
                            )
                            && (field(r, "runKind") != "sweep" || cell.is_some())
                    })
                {
                    return Err("Select a complete research run/cell in this workspace and name the immutable snapshot".into());
                }
            }
            Command::RunCell {
                object_id,
                cell_id,
                timeout_seconds,
            } => {
                if self.draft_dirty
                    || !current.is_some_and(|o| {
                        o.object_id == *object_id
                            && o.kind == Kind::Notebook
                            && o.workspace_id == self.scope.workspace_id
                    })
                    || timeout_seconds.is_some_and(|n| !(1..=3600).contains(&n))
                    || !self.feed.object_part.as_ref().is_some_and(|v| {
                        field(v, "part") == "notebook"
                            && field(v, "objectId") == object_id
                            && v["cells"].as_array().is_some_and(|a| {
                                a.iter().any(|c| {
                                    field(c, "cellId") == cell_id
                                        && field(c, "cellType") == "code"
                                        && c.get("source").is_some_and(Value::is_string)
                                })
                            })
                    })
                {
                    return Err(
                        "Require a loaded saved code cell in this workspace with no unsaved edit."
                            .into(),
                    );
                }
            }
            Command::ControlKernel {
                object_id,
                session_id,
                execution_id,
                op,
            } => {
                if self.draft_dirty
                    || !current.is_some_and(|o| {
                        o.object_id == *object_id
                            && o.kind == Kind::Notebook
                            && o.workspace_id == self.scope.workspace_id
                    })
                    || session_id.is_empty()
                    || !self.feed.kernel.as_ref().is_some_and(|k| {
                        field(k, "objectId") == object_id
                            && field(k, "sessionId") == session_id
                            && (if *op == KernelOp::Interrupt {
                                execution_id.as_ref().is_some_and(|id| {
                                    k["running"].as_array().is_some_and(|a| {
                                        a.iter().any(|r| field(r, "executionId") == id)
                                    })
                                })
                            } else {
                                execution_id.is_none()
                            })
                    })
                {
                    return Err(
                        "Require exact original current kernel session/execution; refresh status."
                            .into(),
                    );
                }
            }
            Command::AddCell {
                object_id,
                revision,
                ..
            }
            | Command::ReplaceCell {
                object_id,
                revision,
                ..
            }
            | Command::DeleteCell {
                object_id,
                revision,
                ..
            } => {
                if !exact_revision(object_id, revision)
                    || !current.is_some_and(|o| o.kind == Kind::Notebook)
                {
                    return Err("Require current notebook revision".into());
                }
                if !self.feed.object_part.as_ref().is_some_and(|v| {
                    field(v, "part") == "notebook" && field(v, "objectId") == object_id
                }) {
                    return Err("Load notebook cells before editing".into());
                }
            }
            Command::CreateFolder { name, .. } | Command::RenameFolder { name, .. } => {
                if name.trim().is_empty() || self.draft_dirty {
                    return Err("Enter name and finish draft".into());
                }
            }
            Command::OpenCompatibility { state } => {
                if *state != self.capture_state()
                    || !matches!(self.prepare_leave("detach"), LeaveDecision::Allow)
                {
                    return Err("Compatibility requires exact clean panel state".into());
                }
            }
            _ => return Err("Use scoped read/navigation methods".into()),
        }
        if let Command::StartWalk { ref window, .. } | Command::ValidateWalk { ref window, .. } =
            command
            && !window.valid()
        {
            return Err("Walk-forward train and test length must be positive.".into());
        }
        if let Command::ReplaceCell { ref cell_id, .. } | Command::DeleteCell { ref cell_id, .. } =
            command
        {
            let cell = self
                .feed
                .object_part
                .as_ref()
                .and_then(|v| v.get("cells"))
                .and_then(Value::as_array)
                .and_then(|rows| rows.iter().find(|v| field(v, "cellId") == cell_id));
            if cell.is_none()
                || (matches!(command, Command::ReplaceCell { .. })
                    && cell
                        .and_then(|v| v.get("source"))
                        .and_then(Value::as_str)
                        .is_none())
            {
                return Err("Load the exact complete cell before editing.".into());
            }
        }
        if let Command::CreateNotebookExtract {
            object_id,
            revision,
            target_kind,
            cells,
            preview_digest,
            name,
        } = &command
        {
            if name.trim().is_empty()
                || !self.feed.notebook_extract.as_ref().is_some_and(|p| {
                    p.object_id == *object_id
                        && p.revision == *revision
                        && p.target_kind == *target_kind
                        && p.cells == *cells
                        && p.result["valid"] == true
                        && field(&p.result, "previewDigest") == preview_digest
                })
                || self
                    .pending
                    .values()
                    .any(|c| matches!(c, Command::ValidateNotebookExtract { .. }))
            {
                return Err(
                    "Review a valid exact original notebook extraction preview first".into(),
                );
            }
        }
        if matches!(command, Command::ValidateNotebookExtract { .. }) {
            self.feed.notebook_extract = None;
        }
        self.error = None;
        self.enqueue(command)
    }
    /// Uncertain writes cannot be replayed. The host/user first reconciles actual
    /// worker state, then explicitly reloads. No synthetic completion is assumed.
    pub fn reconcile_after_review(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("Action is still in flight".into());
        }
        self.unknown = None;
        if self
            .active_task
            .as_ref()
            .is_some_and(|t| t.status_unavailable)
        {
            self.active_task = None;
        }
        self.draft_dirty = false;
        self.ui.draft_id = None;
        self.ui.draft_revision = None;
        self.refresh()
    }
    pub fn receive(&mut self, reply: Reply) -> bool {
        if reply.scope != self.scope || self.invalidated {
            return false;
        }
        let Some(command) = self.pending.remove(&reply.id) else {
            return false;
        };
        match reply.outcome {
            Outcome::Rejected { code, message } => {
                self.error = Some(format!("{code}: {message}"));
                if matches!(command, Command::ReadTask { .. })
                    && matches!(code.as_str(), "not_found" | "permission_denied")
                {
                    if let Some(t) = self.active_task.as_mut() {
                        t.status_unavailable = true;
                    }
                    self.unknown = Some(format!("Task result unavailable: {code}: {message}"));
                } else if matches!(command, Command::CancelTask { .. }) {
                    if let Some(t) = self.active_task.as_mut() {
                        t.cancel_uncertain = true;
                    }
                }
            }
            Outcome::Unknown { message } => {
                self.error = Some(message.clone());
                if matches!(command, Command::CancelTask { .. }) {
                    if let Some(t) = self.active_task.as_mut() {
                        t.cancel_uncertain = true;
                    }
                } else if command.is_write() {
                    self.unknown = Some(message);
                }
            }
            Outcome::Ok { value } => {
                if let Err(e) = self.apply(&command, value, reply.id) {
                    self.error = Some(e.clone());
                    if matches!(
                        command,
                        Command::ReadTask { .. } | Command::CancelTask { .. }
                    ) {
                        if let Some(t) = self.active_task.as_mut() {
                            t.status_unavailable = true;
                        }
                        self.unknown = Some(e);
                    } else if command.is_write() {
                        self.unknown = Some(e);
                    }
                }
            }
        }
        true
    }
    fn apply(&mut self, c: &Command, v: Value, request_id: u64) -> Result<(), String> {
        use Command::*;
        match c {
            Adopt { .. } => {
                let mut state = v.as_object().ok_or("Invalid adopted state")?.clone();
                let t = Self::target_of(&state);
                if !t.valid() {
                    return Err("Invalid adopted target".into());
                } // preserve original unsupported keys if translation omitted them
                for (key, val) in &self.state {
                    if !ROUTE_KEYS.contains(&key.as_str()) && !state.contains_key(key) {
                        state.insert(key.clone(), val.clone());
                    }
                }
                if state != self.state {
                    self.state = state;
                    self.changes.push_back(StateChanged {
                        derived: false,
                        state: self.capture_state(),
                    });
                }
                self.target = t;
                self.refresh()?;
            }
            Home { all } => {
                if field(&v, "workspaceId") != self.scope.workspace_id
                    || field(&v, "scope") != if *all { "all" } else { "workspace" }
                    || !v.get("recent").is_some_and(Value::is_array)
                {
                    return Err("Invalid home scope".into());
                }
                self.feed.home = Some(v);
            }
            ReadResources { part, .. } => {
                if v.get("part") != Some(&json!(part)) {
                    return Err("Wrong resource part".into());
                }
                if *part == ResourcePart::Presets {
                    self.feed.presets = v
                        .get("items")
                        .and_then(Value::as_array)
                        .ok_or("Missing presets")?
                        .clone()
                } else {
                    self.feed.packages = Some(v)
                }
            }
            ListObjects { all, cursor, .. } => {
                let rows: Vec<ObjectRow> =
                    serde_json::from_value(v.get("items").ok_or("Missing items")?.clone())
                        .map_err(|e| e.to_string())?;
                if rows
                    .iter()
                    .any(|r| !r.valid() || (!*all && r.workspace_id != self.scope.workspace_id))
                {
                    return Err("Invalid object list scope".into());
                }
                let mut seen = std::collections::BTreeSet::new();
                if cursor.is_some() {
                    for o in &self.feed.objects {
                        seen.insert(o.object_id.clone());
                    }
                }
                if rows.iter().any(|r| !seen.insert(r.object_id.clone())) {
                    return Err("Repeated object page; reload after directory changed".into());
                }
                if cursor.is_none() {
                    self.feed.objects.clear();
                }
                self.feed.objects.extend(rows);
                self.feed.folders = v
                    .get("folders")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                self.feed.objects_total = v.get("total").and_then(Value::as_u64);
                self.feed.objects_next = text(&v, "nextCursor");
            }
            ReadObject {
                object_id,
                part: ObjectPart::Summary,
                ..
            } => {
                let row: ObjectRow = serde_json::from_value(v).map_err(|e| e.to_string())?;
                if !row.valid() || row.object_id != *object_id {
                    return Err("Object identity mismatch".into());
                }
                if self
                    .feed
                    .detail
                    .as_ref()
                    .is_some_and(|o| o.object_id == row.object_id && o.version > row.version)
                {
                    return Err("Older object revision discarded".into());
                }
                if self.draft_dirty {
                    if row.revision() != self.ui.draft_revision {
                        return Err(
                            "Object changed while editing; discard draft and reload to reconcile."
                                .into(),
                        );
                    }
                } else {
                    self.populate_draft(&row);
                }
                let notebook =
                    row.kind == Kind::Notebook && row.workspace_id == self.scope.workspace_id;
                let id = row.object_id.clone();
                self.feed.detail = Some(row);
                if notebook && !self.draft_dirty {
                    self.ui.section = Some(ObjectPart::Notebook);
                    self.enqueue(Command::ReadObject {
                        object_id: id.clone(),
                        part: ObjectPart::Notebook,
                        cursor: None,
                    })?;
                    self.enqueue(Command::ReadObject {
                        object_id: id,
                        part: ObjectPart::Kernel,
                        cursor: None,
                    })?;
                }
            }
            ReadObject {
                object_id,
                part,
                cursor,
            } => {
                if field(&v, "objectId") != object_id || v.get("part") != Some(&json!(part)) {
                    return Err("Object part identity mismatch".into());
                }
                if *part == ObjectPart::Kernel {
                    if text(&v, "state").is_none() {
                        return Err("Invalid kernel status".into());
                    }
                    self.feed.kernel = Some(v);
                    return Ok(());
                }
                if matches!(part, ObjectPart::Code | ObjectPart::Notebook) {
                    let current = self.feed.detail.as_ref().ok_or("Missing current object")?;
                    if v.get("version").and_then(Value::as_u64) != Some(current.version)
                        || text(&v, "projectDigest") != current.project_digest
                    {
                        return Err("Object revision changed while reading".into());
                    }
                }
                if *part == ObjectPart::Code {
                    let current = self
                        .feed
                        .detail
                        .as_ref()
                        .ok_or("Missing original project")?;
                    if current.kind != Kind::Notebook
                        && current.workspace_id == self.scope.workspace_id
                    {
                        if let Some(entry) = current.entry.as_ref().filter(|s| s.ends_with(".py")) {
                            let rev = current
                                .revision()
                                .ok_or("Missing current source revision")?;
                            let total = v["chars"]
                                .as_u64()
                                .and_then(|n| usize::try_from(n).ok())
                                .filter(|n| *n <= 16_000_000)
                                .ok_or("Original source size exceeds native editor bound")?;
                            let mut source = if cursor.is_none() {
                                SourceRead {
                                    object_id: object_id.clone(),
                                    revision: rev.clone(),
                                    entry: entry.clone(),
                                    total,
                                    received: 0,
                                    next: None,
                                    offsets: BTreeMap::new(),
                                    entry_text: String::new(),
                                    complete: false,
                                }
                            } else {
                                self.feed
                                    .source_read
                                    .clone()
                                    .filter(|s| {
                                        s.object_id == *object_id
                                            && s.revision == rev
                                            && s.entry == *entry
                                    })
                                    .ok_or("Missing exact original source page context")?
                            };
                            source.apply(&v, cursor.as_deref())?;
                            if source.complete {
                                self.ui.code = source.entry_text.clone();
                            }
                            self.feed.source_read = Some(source);
                        }
                    }
                }
                self.feed.object_part_cursor = text(&v, "nextCursor").or_else(|| {
                    v.get("nextOffset")
                        .and_then(Value::as_u64)
                        .map(|n| n.to_string())
                });
                // Show each exact authoritative page. Don't concatenate chunks or edit code based on a partial file.
                if *part == ObjectPart::Notebook {
                    self.ui.extract_cells.clear();
                    if cursor.is_none() {
                        self.ui.cell_id = None;
                    }
                }
                self.feed.object_part = Some(v);
            }
            ListRuns {
                object_id, cursor, ..
            } => {
                let items = v
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or("Missing run rows")?;
                if items.iter().any(|r| {
                    text(r, "runId").is_none()
                        || r.get("objectId")
                            .is_some_and(|i| i.as_str() != Some(object_id))
                }) {
                    return Err("Invalid run list".into());
                }
                if cursor.is_none() {
                    self.feed.runs.clear()
                }
                self.feed.runs.extend(items.clone());
                self.feed.runs_next = text(&v, "nextCursor");
            }
            ReadRun {
                run_id,
                part,
                cell,
                compare_to,
            } => {
                if field(&v, "runId") != run_id
                    || (cell.is_some()
                        && v.get("cell").is_some()
                        && v.get("cell").and_then(Value::as_u64) != *cell)
                {
                    return Err("Run identity mismatch".into());
                }
                if *part == RunPart::Summary {
                    if field(&v, "workspaceId") != self.scope.workspace_id
                        && text(&v, "editableObjectId").is_none()
                    {
                        return Err("Open this report in the workspace that ran it.".into());
                    }
                    self.ui.run_note = text(&v, "note").unwrap_or_default();
                    let next = if field(&v, "state") != "completed" {
                        None
                    } else if field(&v, "runKind") == "sweep" && cell.is_none() {
                        Some(RunPart::Sweep)
                    } else if field(&v, "runKind") == "walk_forward" {
                        Some(RunPart::WalkForward)
                    } else {
                        Some(RunPart::Results)
                    };
                    self.feed.run = Some(v);
                    if let Some(part) = next {
                        self.enqueue(Command::ReadRun {
                            run_id: run_id.clone(),
                            part,
                            cell: *cell,
                            compare_to: compare_to.clone(),
                        })?;
                    }
                } else {
                    if v.get("part") != Some(&serde_json::to_value(part).unwrap()) {
                        return Err("Report section identity mismatch".into());
                    }
                    self.feed.run_part = Some(v);
                }
            }
            ReadRunTable { run_id, .. } => {
                if v.get("runId").is_some_and(|x| x.as_str() != Some(run_id)) {
                    return Err("Run table mismatch".into());
                }
                self.feed.run_table = Some(v);
            }
            ReadLibraryValues {
                version_id,
                start,
                end,
                as_of,
                ..
            } => {
                if field(&v["meta"], "versionId") != version_id
                    || matches!(&self.target,Target::Library{item_id:Some(item),..} if field(&v["meta"],"itemId")!=item)
                    || !v["rows"].is_array()
                    || !v["columns"].is_array()
                {
                    return Err("Immutable values identity or row shape mismatch".into());
                }
                self.feed.library_values = Some(v);
                self.feed.library_values_query = Some((
                    version_id.clone(),
                    start.clone(),
                    end.clone(),
                    as_of.clone(),
                ));
            }
            BrowseBindingLibrary {
                object_id,
                kind,
                query,
                cursor,
                version_id,
            } => {
                if !self.feed.detail.as_ref().is_some_and(|o| {
                    o.object_id == *object_id && binding_kind_for(o) == Some(*kind)
                }) {
                    return Err("Upstream binding target retired".into());
                }
                if let Some(id) = version_id {
                    if field(&v["selectedVersion"], "versionId") != id
                        || v["item"]["kind"] != kind.key()
                    {
                        return Err("Original upstream signal version mismatch".into());
                    }
                    self.feed.binding_library = Some(v);
                    self.feed.binding_query = None;
                } else {
                    let rows = v["items"]
                        .as_array()
                        .filter(|r| r.iter().all(|item| item["kind"] == kind.key()))
                        .ok_or("Invalid upstream signal catalog")?;
                    if cursor.is_some() {
                        let mut old = self
                            .feed
                            .binding_library
                            .take()
                            .ok_or("Missing previous upstream catalog")?;
                        old["items"]
                            .as_array_mut()
                            .ok_or("Invalid previous upstream catalog")?
                            .extend(rows.clone());
                        old["nextCursor"] = v["nextCursor"].clone();
                        self.feed.binding_library = Some(old);
                    } else {
                        self.feed.binding_library = Some(v);
                    }
                    self.feed.binding_query = Some(query.clone());
                }
                self.feed.binding_kind = Some(*kind);
            }
            ReadLibraryDetail {
                item_id,
                version_id,
                part,
                compare_to,
                ..
            } => {
                if !matches!(&self.target,Target::Library{item_id:Some(i),version_id:Some(v)} if i==item_id&&v==version_id)
                {
                    return Err("Retired Library detail".into());
                }
                match part {
                    LibraryDetailPart::Refs => {
                        if !v["items"].as_array().is_some_and(|rows| {
                            rows.iter().all(|r| {
                                !field(r, "versionId").is_empty() && !field(r, "ownerId").is_empty()
                            })
                        }) {
                            return Err("Library reference item mismatch".into());
                        }
                    }
                    LibraryDetailPart::Summary => {
                        if field(&v["item"], "itemId") != item_id
                            || field(&v["selectedVersion"], "versionId") != version_id
                            || field(&v["compare"], "baseVersionId") != version_id
                            || text(&v["compare"], "otherVersionId") != *compare_to
                        {
                            return Err("Original comparison mismatch".into());
                        }
                    }
                    LibraryDetailPart::Source => {
                        if field(&v["item"], "itemId") != item_id
                            || field(&v, "versionId") != version_id
                            || !v["files"].is_array()
                        {
                            return Err("Original frozen source mismatch".into());
                        }
                    }
                    LibraryDetailPart::Report => {
                        if !v["file"].is_object()
                            && (field(&v["item"], "itemId") != item_id
                                || field(&v, "versionId") != version_id
                                || v.get("report").is_none())
                        {
                            return Err("Original frozen report mismatch".into());
                        }
                    }
                    LibraryDetailPart::Table => {
                        if !v["file"].is_object()
                            && (!v["columns"].is_array() || !v["rows"].is_array())
                        {
                            return Err("Original snapshot table mismatch".into());
                        }
                    }
                }
                self.feed.library_detail_next = text(&v, "nextCursor")
                    .or_else(|| v["nextOffset"].as_u64().map(|n| n.to_string()));
                self.feed.library_detail_part = Some(*part);
                self.feed.library_detail_compare = compare_to.clone();
                self.feed.library_detail = Some(v);
            }
            ReadLibrary {
                item_id,
                version_id,
                cursor,
                ..
            } => {
                if let Some(i) = item_id
                    && v.get("item")
                        .and_then(|x| x.get("itemId"))
                        .and_then(Value::as_str)
                        != Some(i)
                {
                    return Err("Library item mismatch".into());
                }
                if let Some(i) = version_id
                    && v.get("selectedVersion")
                        .and_then(|x| x.get("versionId"))
                        .and_then(Value::as_str)
                        != Some(i)
                {
                    return Err("Library version mismatch".into());
                }
                self.feed.library_next = text(&v, "nextCursor");
                if cursor.is_some() {
                    let mut old = self
                        .feed
                        .library
                        .take()
                        .ok_or("Missing previous library page")?;
                    let key = if item_id.is_some() || version_id.is_some() {
                        "versions"
                    } else {
                        "items"
                    };
                    let rows = v
                        .get(key)
                        .and_then(Value::as_array)
                        .ok_or("Missing original library page rows")?;
                    old.get_mut(key)
                        .and_then(Value::as_array_mut)
                        .ok_or("Invalid previous library page")?
                        .extend(rows.clone());
                    old["nextCursor"] = v["nextCursor"].clone();
                    self.feed.library = Some(old);
                } else {
                    self.feed.library = Some(v)
                }
            }
            SignalInputPreflight {
                object_id,
                revision,
            } => {
                if !self.feed.detail.as_ref().is_some_and(|row| {
                    row.object_id == *object_id
                        && row.kind == Kind::Signal
                        && row.workspace_id == self.scope.workspace_id
                        && row.revision().as_ref() == Some(revision)
                }) || field(&v, "mode") != "signal_inputs"
                    || !v["issues"].is_array()
                    || !v["valid"].is_boolean()
                {
                    return Err("Original Signal preflight result mismatch".into());
                }
                self.feed.signal_preflight = Some(v);
            }
            ValidateObject { .. } | ValidateSweep { .. } | ValidateWalk { .. } => {
                if v.get("valid").and_then(Value::as_bool).is_none() {
                    return Err("Invalid validation response".into());
                }
                self.feed.validation = Some(v);
            }
            ValidateNotebookExtract {
                object_id,
                revision,
                target_kind,
                cells,
            } => {
                if !self.feed.detail.as_ref().is_some_and(|row| {
                    row.object_id == *object_id
                        && row.kind == Kind::Notebook
                        && row.workspace_id == self.scope.workspace_id
                        && row.revision().as_ref() == Some(revision)
                }) || field(&v, "mode") != "notebook_extract"
                    || v["targetKind"] != json!(target_kind)
                    || v["kind"] != json!(target_kind)
                    || v["expectedVersion"].as_u64() != Some(revision.version)
                    || field(&v, "expectedProjectDigest") != revision.project_digest
                    || v["valid"].as_bool().is_none()
                    || v["cellCount"].as_u64().is_none()
                    || !v["previewDigest"].as_str().is_some_and(|s| {
                        s.len() == 64 && s.bytes().all(|ch| ch.is_ascii_hexdigit())
                    })
                    || !v["notTaken"].is_array()
                    || !v["conflicts"].is_array()
                    || !v["createPayload"].is_object()
                    || v["createPayload"]["kind"] != json!(target_kind)
                    || (v["valid"] == true
                        && (v["cellCount"] == 0
                            || cells.as_ref().is_some_and(|ids| {
                                v["cellCount"].as_u64() != Some(ids.len() as u64)
                            })))
                {
                    return Err("Stale or malformed original notebook extraction preview".into());
                }
                self.feed.notebook_extract = Some(NotebookExtractPreview {
                    object_id: object_id.clone(),
                    revision: revision.clone(),
                    target_kind: *target_kind,
                    cells: cells.clone(),
                    result: v,
                });
            }
            CreateNotebookExtract {
                object_id,
                target_kind,
                ..
            } => {
                let row: ObjectRow =
                    serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                if !row.valid()
                    || row.kind != *target_kind
                    || row.object_id == *object_id
                    || row.workspace_id != self.scope.workspace_id
                    || !v["notTaken"].is_array()
                {
                    return Err(
                        "Notebook extraction creation receipt identity mismatch; reconcile".into(),
                    );
                }
                self.cancel_reads();
                self.set_target(Target::Object {
                    object_id: row.object_id.clone(),
                });
                self.feed.notebook_extract_created = Some(
                    json!({"sourceNotebookId":object_id,"objectId":row.object_id,"notTaken":v["notTaken"]}),
                );
                self.refresh()?;
            }
            CreateObject { kind, .. } => {
                let row: ObjectRow = serde_json::from_value(v).map_err(|e| e.to_string())?;
                if !row.valid() || row.kind != *kind || row.workspace_id != self.scope.workspace_id
                {
                    return Err("Create result identity mismatch; reconcile".into());
                }
                self.cancel_reads();
                self.set_target(Target::Object {
                    object_id: row.object_id.clone(),
                });
                self.refresh()?;
            }
            SignalFactorEdit {
                object_id,
                revision,
                params,
                ..
            } => {
                let row: ObjectRow = serde_json::from_value(v).map_err(|e| e.to_string())?;
                let expected = params
                    .as_ref()
                    .and_then(|p| p.get("inputs"))
                    .and_then(Value::as_array)
                    .ok_or("Missing reviewed factor inputs")?;
                let actual = row.settings["params"]["inputs"]
                    .as_array()
                    .ok_or("Missing original factor receipt")?;
                let refs = row
                    .extra
                    .get("refs")
                    .and_then(Value::as_array)
                    .ok_or("Missing original factor references")?;
                let identity = |rows: &[Value]| {
                    rows.iter()
                        .map(|r| text(r, "versionId").unwrap_or_default())
                        .collect::<Vec<_>>()
                };
                let ref_count = refs
                    .iter()
                    .filter(|r| field(r, "bindingKind").starts_with("multi_factor:"))
                    .count();
                if !row.valid()
                    || row.kind != Kind::Signal
                    || row.mode.as_deref() != Some("multi_factor")
                    || row.object_id != *object_id
                    || row.workspace_id != self.scope.workspace_id
                    || row.version <= revision.version
                    || identity(actual) != identity(expected)
                    || ref_count != expected.len()
                    || expected.iter().enumerate().any(|(i, r)| {
                        !refs.iter().any(|reference| {
                            field(reference, "bindingKind") == format!("multi_factor:{i}")
                                && field(reference, "versionId") == field(r, "versionId")
                        })
                    })
                {
                    return Err("Original multi-factor receipt did not confirm ordered immutable references; reconcile".into());
                }
                self.draft_dirty = false;
                self.populate_draft(&row);
                self.feed.detail = Some(row);
                self.refresh()?;
            }
            AllocationPoolEdit {
                object_id,
                revision,
                version_id,
                remove,
                ..
            } => {
                let row: ObjectRow = serde_json::from_value(v).map_err(|e| e.to_string())?;
                let count = row.settings["params"]["pool"]
                    .as_array()
                    .map(|pool| {
                        pool.iter()
                            .filter(|r| field(r, "versionId") == version_id)
                            .count()
                    })
                    .unwrap_or(usize::MAX);
                let refs = row
                    .extra
                    .get("refs")
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .filter(|r| {
                                field(r, "versionId") == version_id
                                    && field(r, "bindingKind").starts_with("pool:")
                            })
                            .count()
                    })
                    .unwrap_or(usize::MAX);
                let desired = usize::from(!*remove);
                if !row.valid()
                    || row.kind != Kind::Allocation
                    || row.object_id != *object_id
                    || row.workspace_id != self.scope.workspace_id
                    || row.version <= revision.version
                    || count != desired
                    || refs != desired
                {
                    return Err("Allocation pool receipt did not confirm the exact original snapshot reference; reconcile original object".into());
                }
                self.draft_dirty = false;
                self.populate_draft(&row);
                self.feed.detail = Some(row);
                self.refresh()?;
            }
            UpdateObject {
                object_id,
                revision,
                ..
            }
            | MoveObject {
                object_id,
                revision,
                ..
            } => {
                let row: ObjectRow = serde_json::from_value(v).map_err(|e| e.to_string())?;
                if !row.valid() || row.object_id != *object_id || row.version <= revision.version {
                    return Err(
                        "Write outcome is not a newer exact object; reload to reconcile".into(),
                    );
                }
                if let UpdateObject { patch, .. } = c {
                    if let Some(bindings) = patch.library_inputs.as_ref() {
                        let actual = row
                            .extra
                            .get("libraryInputs")
                            .or_else(|| row.settings.get("libraryInputs"))
                            .and_then(Value::as_object)
                            .ok_or("Missing original named Signal inputs")?;
                        let refs = row
                            .extra
                            .get("refs")
                            .and_then(Value::as_array)
                            .ok_or("Missing named Signal references")?;
                        if row.kind != Kind::Signal
                            || row.workspace_id != self.scope.workspace_id
                            || bindings.iter().any(|(key, expected)| {
                                let reference = format!("libraryInput:{key}");
                                let matches = refs
                                    .iter()
                                    .filter(|r| field(r, "bindingKind") == reference)
                                    .collect::<Vec<_>>();
                                match expected {
                                    Some(id) => {
                                        actual.get(key).and_then(Value::as_str) != Some(id.as_str())
                                            || matches.len() != 1
                                            || field(matches[0], "versionId") != id
                                    }
                                    None => {
                                        actual.get(key).is_some_and(|v| !v.is_null())
                                            || !matches.is_empty()
                                    }
                                }
                            })
                        {
                            return Err(
                                "Original named Signal reference outcome mismatch; reconcile"
                                    .into(),
                            );
                        }
                    }
                }
                self.draft_dirty = false;
                self.populate_draft(&row);
                self.feed.detail = Some(row);
                self.refresh()?;
            }
            DeleteObject { object_id } => {
                if text(&v, "objectId").as_deref() != Some(object_id)
                    || v.get("deleted").and_then(Value::as_bool) != Some(true)
                {
                    return Err("Delete result identity mismatch".into());
                }
                self.cancel_reads();
                self.set_target(Target::Objects);
                self.refresh()?;
            }
            StartRun { object_id, .. }
            | StartSweep { object_id, .. }
            | StartWalk { object_id, .. } => {
                // Original quant.start_run is a task action and returns {taskId}.
                // An embedding adapter may also await the exact completed result,
                // but never treat taskId as a runId.
                if let Some(task_id) = text(&v, "taskId") {
                    if !task_id.starts_with("t_")
                        || text(&v, "runId").is_some()
                        || self.active_task.is_some()
                    {
                        return Err("Malformed or duplicate TaskRef".into());
                    }
                    self.active_task = Some(ActiveTask {
                        task_id,
                        action: "quant.start_run".into(),
                        cell_id: None,
                        publication_run: None,
                        publication_kind: None,
                        expansion: None,
                        library_task: None,
                        object_id: object_id.clone(),
                        origin_request: request_id,
                        progress: Value::Null,
                        cancel_attempted: false,
                        cancel_uncertain: false,
                        status_unavailable: false,
                    });
                    self.feed.last_task = None;
                    self.poll_task()?;
                } else {
                    self.finish_run(object_id, v)?;
                }
            }
            ExpandCell { run_id, cell } => {
                let task_id = text(&v, "taskId")
                    .filter(|id| id.starts_with("t_"))
                    .ok_or("Missing original expansion TaskRef")?;
                let run = self
                    .feed
                    .run
                    .as_ref()
                    .filter(|r| field(r, "runId") == run_id && r["cell"].as_u64() == Some(*cell))
                    .ok_or("Sweep cell changed")?;
                if self.active_task.is_some() {
                    return Err("Duplicate expansion task".into());
                }
                self.active_task = Some(ActiveTask {
                    task_id,
                    action: "quant.analyze_run".into(),
                    cell_id: None,
                    publication_run: None,
                    publication_kind: None,
                    expansion: Some((run_id.clone(), *cell)),
                    library_task: None,
                    object_id: field(run, "objectId").into(),
                    origin_request: request_id,
                    progress: Value::Null,
                    cancel_attempted: false,
                    cancel_uncertain: false,
                    status_unavailable: false,
                });
                self.feed.last_task = None;
                self.poll_task()?;
            }
            PreviewImport {
                config, preview_id, ..
            } => {
                let task_id = text(&v, "taskId")
                    .filter(|id| id.starts_with("t_"))
                    .ok_or("Missing original import preview TaskRef")?;
                self.active_task = Some(ActiveTask {
                    task_id,
                    action: "quant.preview_snapshot_import".into(),
                    cell_id: None,
                    publication_run: None,
                    publication_kind: None,
                    expansion: None,
                    library_task: Some(LibraryTask::Preview {
                        config: config.clone(),
                        preview_id: preview_id.clone(),
                    }),
                    object_id: String::new(),
                    origin_request: request_id,
                    progress: Value::Null,
                    cancel_attempted: false,
                    cancel_uncertain: false,
                    status_unavailable: false,
                });
                self.feed.last_task = None;
                self.poll_task()?;
            }
            PublishImport { preview_id, .. } => {
                let task_id = text(&v, "taskId")
                    .filter(|id| id.starts_with("t_"))
                    .ok_or("Missing original import publication TaskRef")?;
                let kind = self
                    .feed
                    .import_config
                    .as_ref()
                    .ok_or("Missing original preview configuration")?
                    .kind;
                self.active_task = Some(ActiveTask {
                    task_id,
                    action: "quant.publish_snapshot".into(),
                    cell_id: None,
                    publication_run: None,
                    publication_kind: None,
                    expansion: None,
                    library_task: Some(LibraryTask::PublishImport {
                        preview_id: preview_id.clone(),
                        kind,
                    }),
                    object_id: preview_id.clone(),
                    origin_request: request_id,
                    progress: Value::Null,
                    cancel_attempted: false,
                    cancel_uncertain: false,
                    status_unavailable: false,
                });
                self.feed.last_task = None;
                self.poll_task()?;
            }
            RerunSnapshot {
                item_id,
                base_version_id,
                ..
            } => {
                let task_id = text(&v, "taskId")
                    .filter(|id| id.starts_with("t_"))
                    .ok_or("Missing original rerun TaskRef")?;
                let selected = self
                    .feed
                    .library
                    .as_ref()
                    .ok_or("Missing original selected snapshot")?;
                let kind = text(&selected["item"], "kind").ok_or("Missing snapshot kind")?;
                let base_version = selected["selectedVersion"]["version"]
                    .as_u64()
                    .ok_or("Missing base snapshot version")?;
                self.active_task = Some(ActiveTask {
                    task_id,
                    action: "quant.publish_snapshot".into(),
                    cell_id: None,
                    publication_run: None,
                    publication_kind: None,
                    expansion: None,
                    library_task: Some(LibraryTask::Rerun {
                        item_id: item_id.clone(),
                        base_version_id: base_version_id.clone(),
                        kind,
                        base_version,
                    }),
                    object_id: item_id.clone(),
                    origin_request: request_id,
                    progress: Value::Null,
                    cancel_attempted: false,
                    cancel_uncertain: false,
                    status_unavailable: false,
                });
                self.feed.last_task = None;
                self.poll_task()?;
            }
            PublishRun { run_id, .. } => {
                let task_id = text(&v, "taskId")
                    .filter(|id| id.starts_with("t_"))
                    .ok_or("Missing original publication TaskRef")?;
                if self.active_task.is_some() || text(&v, "versionId").is_some() {
                    return Err("Malformed or duplicate publication task".into());
                }
                let run = self
                    .feed
                    .run
                    .as_ref()
                    .filter(|r| field(r, "runId") == run_id)
                    .ok_or("Publication source run changed")?;
                let kind = match field(run, "objectKind") {
                    "strategy" => "strategy_returns",
                    "signal" => "signal",
                    "allocation" => "allocation",
                    _ => return Err("Invalid publication kind".into()),
                };
                self.active_task = Some(ActiveTask {
                    task_id,
                    action: "quant.publish_snapshot".into(),
                    cell_id: None,
                    publication_run: Some(run_id.clone()),
                    publication_kind: Some(kind.into()),
                    expansion: None,
                    library_task: None,
                    object_id: field(run, "objectId").into(),
                    origin_request: request_id,
                    progress: Value::Null,
                    cancel_attempted: false,
                    cancel_uncertain: false,
                    status_unavailable: false,
                });
                self.feed.last_task = None;
                self.feed.last_publication = None;
                self.poll_task()?;
            }
            RunCell {
                object_id, cell_id, ..
            } => {
                let task_id = text(&v, "taskId")
                    .filter(|id| id.starts_with("t_"))
                    .ok_or("Missing original run_cell task reference")?;
                if self.active_task.is_some() || text(&v, "runId").is_some() {
                    return Err("Malformed or duplicate cell TaskRef".into());
                }
                self.active_task = Some(ActiveTask {
                    task_id,
                    action: "quant.run_cell".into(),
                    cell_id: Some(cell_id.clone()),
                    publication_run: None,
                    publication_kind: None,
                    expansion: None,
                    library_task: None,
                    object_id: object_id.clone(),
                    origin_request: request_id,
                    progress: Value::Null,
                    cancel_attempted: false,
                    cancel_uncertain: false,
                    status_unavailable: false,
                });
                self.feed.last_task = None;
                self.feed.last_cell_result = None;
                self.poll_task()?;
            }
            ControlKernel { object_id, op, .. } => {
                if field(&v, "objectId") != object_id
                    || v["op"] != json!(op)
                    || text(&v, "state").is_none()
                {
                    return Err("Kernel control receipt mismatch".into());
                }
                self.read_kernel()?;
            }
            ReadTask { task_id } | CancelTask { task_id } => self.apply_task(task_id, v)?,
            CancelRun { run_id } | AnnotateRun { run_id, .. } => {
                if field(&v, "runId") != run_id {
                    return Err("Run update identity mismatch".into());
                }
                self.refresh()?;
            }
            AddCell {
                object_id,
                revision,
                ..
            }
            | ReplaceCell {
                object_id,
                revision,
                ..
            }
            | DeleteCell {
                object_id,
                revision,
                ..
            } => {
                if field(&v, "objectId") != object_id
                    || v.get("version")
                        .and_then(Value::as_u64)
                        .is_none_or(|n| n <= revision.version)
                    || text(&v, "projectDigest").is_none()
                {
                    return Err("Notebook write revision mismatch".into());
                }
                let (op, cell_id) = match c {
                    AddCell { .. } => ("add", None),
                    ReplaceCell { cell_id, .. } => ("replace", Some(cell_id.as_str())),
                    DeleteCell { cell_id, .. } => ("delete", Some(cell_id.as_str())),
                    _ => unreachable!(),
                };
                if field(&v, "op") != op
                    || text(&v, "cellId").is_none()
                    || cell_id.is_some_and(|id| field(&v, "cellId") != id)
                {
                    return Err("Notebook write cell receipt mismatch".into());
                }
                self.draft_dirty = false;
                self.ui.cell_id = None;
                self.ui.draft_id = None;
                self.refresh()?;
            }
            CreateFolder { .. } | RenameFolder { .. } => {
                self.refresh()?;
            }
            OpenCompatibility { .. } => {}
        }
        Ok(())
    }
    fn finish_library_publication(&mut self, result: Value, task: Value) -> Result<(), String> {
        let item = text(&result, "itemId").ok_or("Missing immutable item id")?;
        let version = text(&result, "versionId").ok_or("Missing immutable version id")?;
        if result["rowCount"].as_u64().is_none_or(|n| n == 0)
            || result["version"].as_u64().is_none_or(|n| n == 0)
        {
            return Err("Invalid immutable publication".into());
        }
        self.cancel_reads();
        self.set_target(Target::Library {
            item_id: Some(item),
            version_id: Some(version),
        });
        self.feed.last_publication = Some(result);
        self.feed.last_task = Some(task);
        self.refresh()
    }
    fn finish_run(&mut self, object_id: &str, v: Value) -> Result<(), String> {
        if field(&v, "objectId") != object_id || field(&v, "workspaceId") != self.scope.workspace_id
        {
            return Err("Completed run identity mismatch".into());
        }
        let id = text(&v, "runId").ok_or("Missing created run id")?;
        self.cancel_reads();
        self.set_target(Target::Run {
            run_id: id,
            cell: None,
            compare_to: None,
        });
        self.refresh()
    }
    fn apply_task(&mut self, task_id: &str, v: Value) -> Result<(), String> {
        let active = self.active_task.as_ref().ok_or("No accepted task")?;
        if active.task_id != task_id
            || field(&v, "taskId") != task_id
            || field(&v, "module") != "quant"
            || field(&v, "action") != active.action
            || field(&v, "workspaceId") != self.scope.workspace_id
        {
            return Err("Task status identity mismatch; reconcile original task.".into());
        }
        if field(&v, "state") == "running" {
            let a = self.active_task.as_mut().unwrap();
            if a.status_unavailable {
                self.unknown = None;
            }
            a.status_unavailable = false;
            let progress = v.get("progress").cloned().unwrap_or(Value::Null);
            if a.cell_id.as_ref().is_some_and(|id| {
                progress.get("cellId").is_some() && field(&progress, "cellId") != id
            }) {
                return Err("Cell task progress mismatch".into());
            }
            a.progress = progress;
            return Ok(());
        }
        let object_id = active.object_id.clone();
        let cell_id = active.cell_id.clone();
        let publication_run = active.publication_run.clone();
        let publication_kind = active.publication_kind.clone();
        let expansion = active.expansion.clone();
        let library_task = active.library_task.clone();
        let progress = active.progress.clone();
        match field(&v, "state") {
            "completed" | "failed" | "cancelled" => {
                self.active_task = None;
                // Ignore delayed stale poll/cancel acknowledgement now that the
                // original task is conclusively terminal. Never replay it.
                self.pending.retain(|_, c| {
                    !matches!(c, Command::ReadTask { .. } | Command::CancelTask { .. })
                });
                self.queue.retain(|q| self.pending.contains_key(&q.id));
                self.unknown = None;
                if field(&v, "state") == "completed" {
                    let result = v.get("result").cloned().ok_or("Missing task result")?;
                    if let Some(intent) = library_task {
                        match intent {
                            LibraryTask::Preview { config, preview_id } => {
                                let pid = text(&result, "previewId")
                                    .filter(|id| id.starts_with("imp_"))
                                    .ok_or("Invalid original preview receipt")?;
                                if preview_id.as_ref().is_some_and(|p| p != &pid)
                                    || field(&result, "kind") != config.kind.key()
                                    || !result["counts"].is_object()
                                    || !matches!(
                                        self.target,
                                        Target::Library {
                                            item_id: None,
                                            version_id: None
                                        }
                                    )
                                {
                                    return Err("Import preview identity mismatch".into());
                                }
                                for group in ["ambiguous", "unmatched"] {
                                    let rows = result[group]
                                        .as_array()
                                        .ok_or("Invalid original preview rows")?;
                                    for row in rows {
                                        let key = text(row, "rowKey")
                                            .ok_or("Missing original row identity")?;
                                        if self
                                            .feed
                                            .import_unresolved
                                            .get(&key)
                                            .is_some_and(|old| old != row)
                                        {
                                            return Err(
                                                "Import row changed across original preview pages"
                                                    .into(),
                                            );
                                        }
                                        self.feed.import_unresolved.insert(key, row.clone());
                                    }
                                }
                                self.feed.import_preview = Some(result);
                                self.feed.import_config = Some(config);
                                self.feed.last_task = Some(v);
                            }
                            LibraryTask::PublishImport { preview_id, kind } => {
                                if !self
                                    .feed
                                    .import_preview
                                    .as_ref()
                                    .is_some_and(|p| field(p, "previewId") == preview_id)
                                    || field(&result, "kind") != kind.key()
                                    || text(&result, "runId").is_some()
                                    || text(&result, "sourceRunId").is_some()
                                {
                                    return Err("Imported snapshot receipt mismatch; inspect original library".into());
                                }
                                self.finish_library_publication(result, v)?;
                            }
                            LibraryTask::Rerun {
                                item_id,
                                base_version_id,
                                kind,
                                base_version,
                            } => {
                                if field(&result, "itemId") != item_id
                                    || field(&result, "baseVersionId") != base_version_id
                                    || field(&result, "kind") != kind
                                    || result["version"].as_u64().is_none_or(|n| n <= base_version)
                                    || text(&result, "runId").is_none()
                                {
                                    return Err(
                                        "Rerun snapshot receipt mismatch; inspect original library"
                                            .into(),
                                    );
                                }
                                self.finish_library_publication(result, v)?;
                            }
                        }
                    } else if let Some((run, cell)) = expansion {
                        if field(&result, "runId") != run
                            || field(&result, "kind") != "expand_cell"
                            || result["cell"].as_u64() != Some(cell)
                            || result["data"]["cell"].as_u64() != Some(cell)
                            || result["data"]["reportBuilt"] != true
                            || !matches!(&self.target,Target::Run{run_id,cell:Some(c),..} if run_id==&run && c==&cell)
                        {
                            return Err(
                                "Expanded cell receipt mismatch; inspect original run".into()
                            );
                        }
                        self.feed.last_task = Some(v);
                        self.refresh()?;
                    } else if let Some(run) = publication_run {
                        if field(&result, "runId") != run
                            || text(&result, "sourceRunId").is_some_and(|s| s != run)
                            || text(&result, "kind") != publication_kind
                            || result["version"].as_u64().is_none_or(|v| v == 0)
                            || result["rowCount"].as_u64().is_none_or(|v| v == 0)
                        {
                            return Err(
                                "Publication receipt mismatch; inspect original immutable library"
                                    .into(),
                            );
                        }
                        let item = text(&result, "itemId").ok_or("Missing published item id")?;
                        let version =
                            text(&result, "versionId").ok_or("Missing published version id")?;
                        self.cancel_reads();
                        self.set_target(Target::Library {
                            item_id: Some(item),
                            version_id: Some(version),
                        });
                        self.feed.last_publication = Some(result);
                        self.feed.last_task = Some(v);
                        self.refresh()?;
                    } else if let Some(cell) = cell_id {
                        if field(&result, "objectId") != object_id
                            || field(&result, "cellId") != cell
                            || field(&result, "taskId") != task_id
                            || field(&result, "status") != "ok"
                            || text(&result, "executionId").is_none()
                            || text(&result, "sessionId").is_none()
                            || text(&result, "codeDigest").is_none()
                            || result["saved"].as_bool().is_none()
                            || text(&progress, "sessionId")
                                .is_some_and(|id| field(&result, "sessionId") != id)
                            || text(&progress, "executionId")
                                .is_some_and(|id| field(&result, "executionId") != id)
                        {
                            return Err(
                                "Completed cell receipt mismatch; inspect original notebook."
                                    .into(),
                            );
                        }
                        self.feed.last_cell_result = Some(result);
                        self.feed.last_task = Some(v);
                        self.refresh()?;
                    } else {
                        self.finish_run(&object_id, result)?;
                    }
                } else {
                    let e = v.get("error").unwrap_or(&Value::Null);
                    self.error = Some(format!(
                        "Task {}: {}",
                        field(&v, "state"),
                        e.get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("See original task status")
                    ));
                    if e.get("execution").and_then(Value::as_str) == Some("unknown") {
                        self.unknown = Some(self.error.clone().unwrap());
                    } else {
                        self.refresh()?;
                    }
                    self.feed.last_task = Some(v);
                }
                Ok(())
            }
            _ => Err("Invalid original task state".into()),
        }
    }
    fn populate_draft(&mut self, row: &ObjectRow) {
        self.ui.draft_id = Some(row.object_id.clone());
        self.ui.draft_revision = row.revision();
        self.ui.edit_name = row.name.clone();
        self.ui.edit_folder = row.folder.clone().unwrap_or_default();
        self.ui.formula = row
            .settings
            .get("formula")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        self.ui.params =
            serde_json::to_string_pretty(&row.settings.get("params").cloned().unwrap_or(json!({})))
                .unwrap();
        self.ui.data =
            serde_json::to_string_pretty(&row.settings.get("data").cloned().unwrap_or(json!({})))
                .unwrap();
        self.ui.run_settings =
            serde_json::to_string_pretty(&row.settings.get("run").cloned().unwrap_or(json!({})))
                .unwrap();
        if let Some(source) = self.feed.source_read.as_ref().filter(|s| {
            Some(s.revision.clone()) == row.revision()
                && s.object_id == row.object_id
                && row.entry.as_deref() == Some(s.entry.as_str())
        }) {
            // The same authoritative revision remains loaded, but discarding a
            // draft must restore its original saved text, never keep dirty text.
            self.ui.code = if source.complete {
                source.entry_text.clone()
            } else {
                String::new()
            };
        } else {
            self.feed.source_read = None;
            self.ui.code.clear();
        }
    }
    pub(crate) fn signal_factor_params(
        &self,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<Map<String, Value>, String> {
        let row = self
            .feed
            .detail
            .as_ref()
            .filter(|o| o.kind == Kind::Signal && o.mode.as_deref() == Some("multi_factor"))
            .ok_or("Open saved multi-factor Signal")?;
        let mut inputs = row.settings["params"]["inputs"]
            .as_array()
            .cloned()
            .ok_or("Missing original inputs")?;
        if old == new {
            return Err("Choose one add, remove or replace operation".into());
        }
        let position = if let Some(old) = old {
            let matches = inputs
                .iter()
                .enumerate()
                .filter(|(_, r)| field(r, "versionId") == old)
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                return Err("Choose exactly one existing factor snapshot".into());
            }
            Some(matches[0])
        } else {
            None
        };
        let replacement = if let Some(id) = new {
            if inputs.iter().any(|r| field(r, "versionId") == id) {
                return Err("Snapshot already bound".into());
            }
            let lib = self
                .feed
                .binding_library
                .as_ref()
                .filter(|_| self.feed.binding_kind == Some(BindingLibraryKind::Signal))
                .ok_or("Inspect exact immutable Signal snapshot first")?;
            let item = &lib["item"];
            let version = &lib["selectedVersion"];
            if item["kind"] != "signal" || field(version, "versionId") != id {
                return Err("Inspect exact immutable Signal version".into());
            }
            let name = text(item, "name").ok_or("Missing original name")?;
            let item_id = text(item, "itemId").ok_or("Missing original item identity")?;
            let ver = version["version"]
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or("Missing original version number")?;
            let mut record = position
                .map(|i| inputs[i].clone())
                .unwrap_or_else(|| json!({}));
            record["versionId"] = json!(id);
            record["name"] = json!(name);
            record["itemId"] = json!(item_id);
            record["version"] = json!(ver);
            Some(record)
        } else {
            None
        };
        match (position, replacement) {
            (Some(i), Some(v)) => inputs[i] = v,
            (Some(i), None) => {
                inputs.remove(i);
            }
            (None, Some(v)) => inputs.push(v),
            _ => return Err("No factor change".into()),
        }
        Ok(Map::from_iter([("inputs".into(), json!(inputs))]))
    }
    pub(crate) fn allocation_pool_params(
        &self,
        id: &str,
        remove: bool,
    ) -> Result<Map<String, Value>, String> {
        let o = self
            .feed
            .detail
            .as_ref()
            .filter(|o| o.kind == Kind::Allocation)
            .ok_or("Open saved Allocation")?;
        let params = o
            .settings
            .get("params")
            .and_then(Value::as_object)
            .ok_or("Missing original Allocation parameters")?;
        let old = params
            .get("pool")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut next = old.clone();
        let existing = old.iter().filter(|r| field(r, "versionId") == id).count();
        if remove {
            if existing != 1 {
                return Err("Select exactly one existing strategy snapshot row".into());
            }
            next.retain(|r| field(r, "versionId") != id);
        } else {
            if existing != 0 {
                return Err("This immutable snapshot version is already in the pool".into());
            }
            let lib = self
                .feed
                .binding_library
                .as_ref()
                .filter(|_| self.feed.binding_kind == Some(BindingLibraryKind::StrategyReturns))
                .ok_or("Inspect the exact strategy returns snapshot first")?;
            let name = text(&lib["item"], "name")
                .filter(|_| {
                    lib["item"]["kind"] == "strategy_returns"
                        && field(&lib["selectedVersion"], "versionId") == id
                })
                .ok_or("Inspect the exact strategy returns version")?;
            let currency = text(&lib["selectedVersion"], "currency")
                .ok_or("Missing original snapshot currency")?;
            next.push(json!({"ticker":name,"name":name,"group":"Strategies","currency":currency,"from":"","kind":"strategy_returns","versionId":id}));
        }
        let groups = |rows: &Vec<Value>| {
            rows.iter()
                .map(|r| {
                    text(r, "group")
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Other".into())
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        let old_groups = groups(&old);
        let new_groups = groups(&next);
        if old_groups != new_groups
            && params
                .get("budget")
                .and_then(Value::as_array)
                .is_some_and(|rows| !rows.is_empty())
        {
            return Err("Pool group change requires explicit risk-budget shares; use advanced parameters to adjust the budget and pool together".into());
        }
        let removed = old_groups.difference(&new_groups).collect::<Vec<_>>();
        // Match the original PoolSheet: preserve overrides for existing groups
        // and write a default for newly active groups from the same Quant
        // capability specification, rather than duplicating fee constants.
        let capabilities: Value = serde_json::from_str(include_str!(
            "../../../modules/quant/native/allocation_capabilities.json"
        ))
        .map_err(|_| "Invalid original Allocation capability specification")?;
        let defaults = capabilities["defaults"]["costs"]
            .as_array()
            .ok_or("Missing original group cost defaults")?;
        let existing_costs = params.get("costs").and_then(Value::as_array);
        let mut seen = std::collections::BTreeSet::new();
        let mut costs = Vec::new();
        for asset in &next {
            let group = text(asset, "group")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Other".into());
            if !seen.insert(group.clone()) {
                continue;
            }
            let value = existing_costs
                .and_then(|rows| rows.iter().rev().find(|r| field(r, "group") == group))
                .or_else(|| defaults.iter().find(|r| field(r, "group") == group))
                .or_else(|| defaults.iter().find(|r| field(r, "group") == "Other"))
                .ok_or("Missing original group fee")?;
            let bps = value["bps"]
                .as_f64()
                .or_else(|| value["bps"].as_str().and_then(|s| s.parse().ok()))
                .or_else(|| value["bps"].is_null().then_some(0.))
                .filter(|n| n.is_finite())
                .ok_or("Invalid original group fee")?;
            costs.push(json!({"group":group,"bps":bps}));
        }
        let mut patch = Map::new();
        patch.insert("pool".into(), json!(next));
        patch.insert("costs".into(), json!(costs));
        if !removed.is_empty() {
            if let Some(limits) = params.get("group_limits").and_then(Value::as_array) {
                patch.insert(
                    "group_limits".into(),
                    json!(
                        limits
                            .iter()
                            .filter(|r| !removed.iter().any(|g| field(r, "group") == g.as_str()))
                            .cloned()
                            .collect::<Vec<_>>()
                    ),
                );
            }
        }
        Ok(patch)
    }
    pub(crate) fn report(&mut self, res: Result<(), String>) {
        if let Err(e) = res {
            self.error = Some(e)
        }
    }
}

#[cfg(test)]
mod source_draft_tests {
    use super::*;
    #[test]
    fn discard_reverts_same_revision_entry_text() {
        let mut p = QuantPanel::new(
            Scope {
                workspace_id: "ws".into(),
                panel_id: "panel".into(),
                generation: 1,
            },
            json!({}),
        )
        .unwrap();
        let row:ObjectRow=serde_json::from_value(json!({"objectId":"a","kind":"strategy","workspaceId":"ws","name":"Fixture","version":2,"entry":"main.py","projectDigest":"digest","settings":{}})).unwrap();
        p.feed.source_read = Some(SourceRead {
            object_id: "a".into(),
            revision: row.revision().unwrap(),
            entry: "main.py".into(),
            total: 5,
            received: 5,
            next: None,
            offsets: BTreeMap::from([("main.py".into(), 5)]),
            entry_text: "saved".into(),
            complete: true,
        });
        p.ui.code = "unsaved".into();
        p.populate_draft(&row);
        assert_eq!(p.ui.code, "saved");
        assert!(p.feed.source_read.as_ref().unwrap().complete);
    }
}

fn binding_kind_for(o: &ObjectRow) -> Option<BindingLibraryKind> {
    match o.kind {
        Kind::Allocation => Some(BindingLibraryKind::StrategyReturns),
        Kind::Signal => Some(BindingLibraryKind::Signal),
        _ => None,
    }
}
