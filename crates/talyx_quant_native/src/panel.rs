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
    Runs,
    Run,
    RunPart,
    RunTable,
    Library,
    Packages,
    Validation,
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
            ValidateObject { .. } => Self::Validation,
            _ => Self::Mutation,
        }
    }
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
    pub object_part_cursor: Option<String>,
    pub runs: Vec<Value>,
    pub runs_next: Option<String>,
    pub run: Option<Value>,
    pub run_part: Option<Value>,
    pub run_table: Option<Value>,
    pub library: Option<Value>,
    pub library_next: Option<String>,
    pub packages: Option<Value>,
    pub validation: Option<Value>,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct UiState {
    pub search: String,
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
    pub draft_id: Option<String>,
    pub draft_revision: Option<Revision>,
    pub edit_folder: String,
    pub cell_id: Option<String>,
    pub cell_source: String,
    pub run_note: String,
    pub confirm: Option<Command>,
    pub section: Option<ObjectPart>,
    pub new_folder: String,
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
            self.pending
                .retain(|_, c| !matches!(c, Command::ValidateObject { .. }));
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
        if self.busy() || self.draft_dirty || self.unknown.is_some() {
            return LeaveDecision::Block{message:"Save or discard changes and reconcile any uncertain action before leaving this research.".into()};
        }
        // Interactive notebook kernels belong to the original compatibility
        // participant; this native first slice never claims it stopped them.
        LeaveDecision::Allow
    }
    pub fn dispose(&mut self) {
        self.invalidated = true;
        self.pending.clear();
        self.queue.clear();
        self.changes.clear();
    }
    pub fn accept_target(&mut self, target: &str) -> Result<(), String> {
        self.navigate(Target::parse(target))
    }
    pub fn navigate(&mut self, target: Target) -> Result<(), String> {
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
        if command.is_write() && (self.busy() || self.unknown.is_some()) {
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
                    run_id: run_id.clone(),
                    part: RunPart::Summary,
                    cell,
                    compare_to: compare_to.clone(),
                })?;
                self.enqueue(Command::ReadRun {
                    run_id,
                    part: RunPart::Results,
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
        if self.draft_dirty || self.busy() || self.unknown.is_some() {
            self.error = Some(
                "Research changed elsewhere. Finish or discard your draft, then reload.".into(),
            );
            return true;
        }
        self.refresh().is_ok()
    }
    pub fn read_part(&mut self, part: ObjectPart) -> Result<(), String> {
        if self.draft_dirty {
            return Err("Save or discard the current draft before opening another section.".into());
        }
        let Target::Object { object_id } = self.target.clone() else {
            return Err("No object selected".into());
        };
        self.feed.object_part = None;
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
    pub fn read_run_part(&mut self, part: RunPart) -> Result<(), String> {
        let Target::Run {
            run_id,
            cell,
            compare_to,
        } = self.target.clone()
        else {
            return Err("No run selected".into());
        };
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
        match &mut command {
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
            Command::ValidateObject { object_id, .. } => {
                if current_id != Some(object_id) {
                    return Err("Open current object first".into());
                }
            }
            Command::StartRun { object_id, .. } => {
                if current_id != Some(object_id)
                    || self.draft_dirty
                    || current.is_some_and(|o| o.kind == Kind::Notebook)
                {
                    return Err("Require saved research object".into());
                }
            }
            Command::CancelRun { run_id } | Command::AnnotateRun { run_id, .. } => {
                if !is_selected_run(run_id) {
                    return Err("Open current run first".into());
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
            }
            Outcome::Unknown { message } => {
                self.error = Some(message.clone());
                if command.is_write() {
                    self.unknown = Some(message);
                }
            }
            Outcome::Ok { value } => {
                if let Err(e) = self.apply(&command, value) {
                    self.error = Some(e.clone());
                    if command.is_write() {
                        self.unknown = Some(e);
                    }
                }
            }
        }
        true
    }
    fn apply(&mut self, c: &Command, v: Value) -> Result<(), String> {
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
                self.feed.detail = Some(row);
            }
            ReadObject {
                object_id,
                part,
                cursor,
            } => {
                if field(&v, "objectId") != object_id || v.get("part") != Some(&json!(part)) {
                    return Err("Object part identity mismatch".into());
                }
                if matches!(part, ObjectPart::Code | ObjectPart::Notebook) {
                    let current = self.feed.detail.as_ref().ok_or("Missing current object")?;
                    if v.get("version").and_then(Value::as_u64) != Some(current.version)
                        || text(&v, "projectDigest") != current.project_digest
                    {
                        return Err("Object revision changed while reading".into());
                    }
                }
                self.feed.object_part_cursor = text(&v, "nextCursor").or_else(|| {
                    v.get("nextOffset")
                        .and_then(Value::as_u64)
                        .map(|n| n.to_string())
                });
                // Show each exact authoritative page. Don't concatenate chunks or edit code based on a partial file.
                if cursor.is_none() && *part == ObjectPart::Notebook {
                    self.ui.cell_id = None;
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
                run_id, part, cell, ..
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
                    self.feed.run = Some(v);
                } else {
                    self.feed.run_part = Some(v);
                }
            }
            ReadRunTable { run_id, .. } => {
                if v.get("runId").is_some_and(|x| x.as_str() != Some(run_id)) {
                    return Err("Run table mismatch".into());
                }
                self.feed.run_table = Some(v);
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
                    let rows = v
                        .get("items")
                        .and_then(Value::as_array)
                        .ok_or("Missing library rows")?;
                    old.get_mut("items")
                        .and_then(Value::as_array_mut)
                        .ok_or("Invalid previous library page")?
                        .extend(rows.clone());
                    self.feed.library = Some(old);
                } else {
                    self.feed.library = Some(v)
                }
            }
            ValidateObject { .. } => {
                if v.get("valid").and_then(Value::as_bool).is_none() {
                    return Err("Invalid validation response".into());
                }
                self.feed.validation = Some(v);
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
            StartRun { object_id, .. } => {
                if field(&v, "objectId") != object_id {
                    return Err("Run creation identity mismatch".into());
                }
                let id = text(&v, "runId").ok_or("Missing created run id")?;
                self.cancel_reads();
                self.set_target(Target::Run {
                    run_id: id,
                    cell: None,
                    compare_to: None,
                });
                self.refresh()?;
            }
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
        self.ui.code.clear();
    }
    pub(crate) fn report(&mut self, res: Result<(), String>) {
        if let Err(e) = res {
            self.error = Some(e)
        }
    }
}
