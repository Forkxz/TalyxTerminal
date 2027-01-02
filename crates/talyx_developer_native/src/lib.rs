//! Native Developer panel. The owner provides an authenticated, scoped Host
//! transport. This crate never opens paths, sockets, credentials, or processes.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
mod text_editor;
pub use text_editor::*;
mod embeds;
pub use embeds::*;
use embeds::{Destination, EmbeddedView};
mod utilities;
pub use utilities::*;
use utilities::{Utilities, UtilityOp};
mod reference;
pub use reference::*;
mod portal;
pub use portal::*;
use portal::{Portal, PortalOp};
mod language;
use language::Language;
pub use language::*;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub workspace_id: String,
    pub panel_id: String,
    pub mount_id: String,
    pub module_generation: u64,
    pub epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Source {
    File {
        uri: String,
        #[serde(default)]
        project_id: Option<String>,
    },
    Contribution {
        provider_id: String,
        source_key: String,
        #[serde(default)]
        target: Option<Value>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub project_id: String,
    pub root_identity: String,
    pub root_uri: String,
    pub context_id: String,
    pub name: String,
    pub status: String,
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub uri: String,
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub checkpoint_id: String,
    pub digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentContext {
    pub context_id: String,
    pub project_id: Option<String>,
    pub root_uri: Option<String>,
    #[serde(default)]
    pub language_materials: Vec<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub document_id: String,
    pub uri: String,
    pub name: String,
    pub source: Source,
    pub context: DocumentContext,
    pub content: String,
    pub base_content: Option<String>,
    pub version: u64,
    pub source_version: Value,
    pub dirty: bool,
    pub conflict: bool,
    pub read_only: bool,
    pub language: String,
    pub external_state: String,
    pub error: Option<String>,
}
impl Snapshot {
    fn base(&self) -> &str {
        self.base_content.as_deref().unwrap_or(&self.content)
    }
    fn validate(&self) -> Result<(), String> {
        if self.document_id.is_empty()
            || self.uri.is_empty()
            || self.version == 0
            || self.version > 9_007_199_254_740_991
            || !matches!(self.external_state.as_str(), "present" | "deleted")
            || !valid_version(&self.source_version)
            || self.dirty != (self.content != self.base())
        {
            return Err("Invalid authoritative Developer document snapshot".into());
        }
        Ok(())
    }
}
fn valid_version(v: &Value) -> bool {
    v.is_null() || v.is_string() || v.as_i64().is_some() || v.as_u64().is_some()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentReceipt {
    pub document_id: String,
    pub uri: String,
    pub name: String,
    pub version: u64,
    pub dirty: bool,
    pub conflict: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveReceipt {
    document_id: String,
    version: u64,
    status: String,
    message: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionText {
    pub content: String,
    pub version: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Versions {
    pub base: VersionText,
    pub disk: VersionText,
    pub unsaved: Snapshot,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub snapshot: Snapshot,
    pub text: String,
    /// Authoritative different buffer, not a synthetic merge.
    pub other: Option<Snapshot>,
    pub uncertain: bool,
    pub comparison: Option<Versions>,
}
impl Document {
    pub fn dirty(&self) -> bool {
        self.text != self.snapshot.base()
            || self.snapshot.dirty
            || self.other.is_some()
            || self.uncertain
    }
    pub fn review(&self) -> bool {
        self.other.is_some() || self.snapshot.conflict || self.uncertain
    }
    fn accept(&mut self, snapshot: Snapshot, force_external: bool) -> Result<(), String> {
        snapshot.validate()?;
        if snapshot.document_id != self.snapshot.document_id
            || snapshot.uri != self.snapshot.uri
            || snapshot.version < self.snapshot.version
            || self
                .other
                .as_ref()
                .is_some_and(|old| old.version > snapshot.version)
        {
            return Err("Stale or foreign Developer document snapshot".into());
        }
        let acknowledged = &self.snapshot.content;
        if !force_external
            && self.text != *acknowledged
            && snapshot.content != *acknowledged
            && snapshot.content != self.text
        {
            self.other = Some(snapshot);
        } else {
            if force_external || self.text == *acknowledged {
                self.text = snapshot.content.clone();
            }
            self.snapshot = snapshot;
            self.other = None;
        }
        self.comparison = None;
        Ok(())
    }
}

/// A typed request targets an existing contract action or the module's original
/// private frontend route. Scope and request id must be checked by the caller
/// before dispatch and echoed only for the actual result. No generic executor.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Endpoint {
    Action {
        name: String,
        input: Value,
    },
    Route {
        method: String,
        path: String,
        body: Option<Value>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub scope: Scope,
    pub id: u64,
    pub endpoint: Endpoint,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Error {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub outcome_unknown: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok { value: Value },
    Error { error: Error },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reply {
    pub scope: Scope,
    pub id: u64,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentChanged {
    pub document_id: String,
    pub version: u64,
    pub kind: String,
    pub origin: String,
}

#[derive(Clone, Debug)]
enum ReadReason {
    Open(DocumentReceipt, Destination),
    Embedded(Destination),
    Refresh { explicit: bool },
    Saved { ok: bool, message: String },
}
#[derive(Clone, Debug)]
enum Op {
    Projects,
    OpenProject(String),
    ActivateProject(String),
    Tree {
        project: String,
        path: String,
    },
    Open {
        source: Source,
        reference: bool,
        destination: Destination,
    },
    Read {
        document: String,
        reason: ReadReason,
    },
    Edit {
        document: String,
        expected: u64,
        content: String,
    },
    Save {
        document: String,
        expected: u64,
    },
    Compare(String),
    Resolve {
        document: String,
        expected: u64,
        version: Value,
        external: bool,
    },
    Restore(Checkpoint),
    Utility(UtilityOp),
    Portal(PortalOp),
    LanguageResolve {
        document: String,
        generation: u64,
    },
    Checkpoint {
        submission: String,
        selections: Vec<Value>,
    },
}
fn segment(s: &str) -> String {
    // Percent-encode a single path/query component; never construct a Host URL.
    s.as_bytes()
        .iter()
        .map(|&b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
fn action(name: &str, input: Value) -> Endpoint {
    Endpoint::Action {
        name: format!("developer.{name}"),
        input,
    }
}
fn route(method: &str, path: String, body: Option<Value>) -> Endpoint {
    Endpoint::Route {
        method: method.into(),
        path,
        body,
    }
}
impl Op {
    fn endpoint(&self) -> Endpoint {
        match self {
            Self::Projects => route("GET", "/projects".into(), None),
            Self::OpenProject(directory) => route(
                "POST",
                "/projects/open".into(),
                Some(json!({"directory": directory, "create": false})),
            ),
            Self::ActivateProject(project) => route(
                "POST",
                format!("/projects/{}/activate", segment(project)),
                Some(json!({})),
            ),
            Self::Tree { project, path } => route(
                "GET",
                format!(
                    "/projects/{}/files?path={}",
                    segment(project),
                    segment(path)
                ),
                None,
            ),
            Self::Open {
                source, reference, ..
            } => action(
                "documents.open",
                json!({"source":source,"reference":reference}),
            ),
            Self::Read { document, .. } => route(
                "GET",
                format!("/documents/{}/text", segment(document)),
                None,
            ),
            Self::Edit {
                document,
                expected,
                content,
            } => action(
                "documents.edit",
                json!({"documentId":document,"expectedVersion":expected,"content":content}),
            ),
            Self::Save { document, expected } => action(
                "documents.save",
                json!({"documentId":document,"expectedVersion":expected}),
            ),
            Self::Compare(document) => route(
                "GET",
                format!("/documents/{}/versions", segment(document)),
                None,
            ),
            Self::Resolve {
                document,
                expected,
                version,
                external,
            } => route(
                "POST",
                format!("/documents/{}/resolve", segment(document)),
                Some(
                    json!({"mode": if *external {"external"} else {"mine"}, "expectedVersion":expected, "expectedSourceVersion":version}),
                ),
            ),
            Self::Utility(op) => op.endpoint(),
            Self::Portal(op) => op.endpoint(),
            Self::LanguageResolve { document, .. } => route(
                "POST",
                "/language/resolve".into(),
                Some(json!({"documentId":document})),
            ),
            Self::Restore(checkpoint) => action(
                "documents.restore_checkpoint",
                json!({"checkpoint":checkpoint}),
            ),
            Self::Checkpoint {
                submission,
                selections,
            } => action(
                "documents.create_checkpoint",
                json!({"submissionId":submission,"documents":selections}),
            ),
        }
    }
    fn writing(&self) -> bool {
        matches!(
            self,
            Self::Edit { .. } | Self::Save { .. } | Self::Resolve { .. }
        ) || matches!(self,Self::Utility(op) if op.writing())
    }
    fn document(&self) -> Option<&str> {
        match self {
            Self::Read { document, .. }
            | Self::Edit { document, .. }
            | Self::Save { document, .. }
            | Self::Resolve { document, .. }
            | Self::Compare(document) => Some(document),
            Self::Utility(op) => op.document(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedSave {
    pub scope: Scope,
    pub submission_id: String,
    pub state: Value,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Leave {
    Allow,
    Confirm { message: String },
}

#[derive(Clone, Debug)]
struct SaveFlow {
    documents: VecDeque<String>,
    workspace_submission: Option<String>,
    close_after: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub scope: Scope,
    pub projects: Vec<Project>,
    pub active_project_id: Option<String>,
    pub documents: BTreeMap<String, Document>,
    pub tabs: Vec<String>,
    pub active_document_id: Option<String>,
    pub tree: Vec<FileEntry>,
    pub error: Option<String>,
    pub busy: bool,
    pub prepared: Option<PreparedSave>,
    pub leave: Leave,
    pub persisted_state: Value,
    pub capture_state: Value,
    pub embedded: Vec<EmbeddedState>,
    pub utilities: UtilitiesState,
    pub portal: PortalState,
    pub language: LanguageState,
}

/// One Developer session model, shared by multiple embedded views in a Shell
/// integration if they belong to the same mount authority. Do not move it to
/// a different scope/generation or replay unresolved commands after reconnect.
pub struct Workbench {
    scope: Scope,
    persisted: Value,
    projects: BTreeMap<String, Project>,
    documents: BTreeMap<String, Document>,
    tabs: Vec<String>,
    active_project: Option<String>,
    active: Option<String>,
    tree: BTreeMap<(String, String), Vec<FileEntry>>,
    expanded: BTreeSet<(String, String)>,
    embedded: BTreeMap<String, EmbeddedView>,
    view_turn: u64,
    utilities: Utilities,
    portal: Portal,
    language: Language,
    queue: VecDeque<Op>,
    pending: Option<(u64, Op)>,
    next_id: u64,
    flow: Option<SaveFlow>,
    prepared: Option<PreparedSave>,
    post_saved: Option<String>,
    error: Option<String>,
    folder_input: String,
    editor: bool,
    tree_width: f32,
    close_request: Option<String>,
    restored: bool,
    restoring: bool,
    restore_had_error: bool,
}
fn deserialize<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}
impl Workbench {
    pub fn new(scope: Scope, persisted: Value) -> Result<Self, String> {
        if scope.workspace_id.is_empty()
            || scope.panel_id.is_empty()
            || scope.mount_id.is_empty()
            || scope.module_generation == 0
            || !(persisted.is_null() || persisted.is_object())
        {
            return Err("Invalid Developer scope or saved state".into());
        }
        let p = if persisted.is_null() {
            json!({})
        } else {
            persisted
        };
        let active_project = p
            .get("activeProjectId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let editor = p.get("view").and_then(Value::as_str).map_or(
            active_project.is_some()
                || p.get("checkpoint").is_some()
                || p.get("activeSource").is_some_and(|v| !v.is_null())
                || p.get("sources")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty()),
            |v| v == "editor",
        );
        let tree_width = p
            .get("treeWidth")
            .and_then(Value::as_f64)
            .unwrap_or(240.0)
            .clamp(100.0, 600.0) as f32;
        Ok(Self {
            scope,
            persisted: p,
            projects: BTreeMap::new(),
            documents: BTreeMap::new(),
            tabs: Vec::new(),
            active_project,
            active: None,
            tree: BTreeMap::new(),
            expanded: BTreeSet::new(),
            embedded: BTreeMap::new(),
            view_turn: 0,
            utilities: Utilities::default(),
            portal: Portal::default(),
            language: Language::default(),
            queue: VecDeque::new(),
            pending: None,
            next_id: 1,
            flow: None,
            prepared: None,
            post_saved: None,
            error: None,
            folder_input: String::new(),
            editor,
            tree_width,
            close_request: None,
            restored: false,
            restoring: false,
            restore_had_error: false,
        })
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn state(&self) -> State {
        State {
            scope: self.scope.clone(),
            projects: self.projects.values().cloned().collect(),
            active_project_id: self.active_project.clone(),
            documents: self.documents.clone(),
            tabs: self.tabs.clone(),
            active_document_id: self.active.clone(),
            tree: self.tree_rows(),
            error: self.error.clone(),
            busy: self.busy(),
            prepared: self.prepared.clone(),
            leave: self.prepare_leave(),
            persisted_state: self.persisted.clone(),
            capture_state: self.capture_state(),
            embedded: self.embedded_states(),
            utilities: self.utilities_state(),
            portal: self.portal_state(),
            language: self.language_state(),
        }
    }
    pub fn document(&self, id: &str) -> Option<&Document> {
        self.documents.get(id)
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
            || !self.queue.is_empty()
            || self.flow.is_some()
            || self.handoff_busy()
    }
    fn mutable(&self) -> Result<(), String> {
        if self.flow.is_some() || self.prepared.is_some() || self.restoring || self.handoff_busy() {
            Err("Developer save/restore in progress".into())
        } else {
            Ok(())
        }
    }
    fn has_queued_read(&self, id: &str) -> bool {
        self.queue
            .iter()
            .any(|op| matches!(op,Op::Read{document,..} if document==id))
    }
    fn queue_refresh(&mut self, id: &str, explicit: bool) {
        if !self.has_queued_read(id) {
            self.queue.push_front(Op::Read {
                document: id.into(),
                reason: ReadReason::Refresh { explicit },
            });
        }
    }
    pub fn refresh_projects(&mut self) -> Result<(), String> {
        self.mutable()?;
        self.queue.push_back(Op::Projects);
        Ok(())
    }
    /// The original saved checkpoint is authorized only by a workspace restore
    /// operation; it updates buffers via the original backend (not local disk).
    pub fn start_restore(&mut self) -> Result<(), String> {
        if self.restored || self.restoring || self.busy() || !self.tabs.is_empty() {
            return Err("Already opened or restoring".into());
        }
        let mut ops = VecDeque::from([Op::Projects]);
        if let Some(value) = self.persisted.get("checkpoint").filter(|v| !v.is_null()) {
            ops.push_back(Op::Restore(deserialize(value.clone())?));
        }
        if let Some(sources) = self.persisted.get("sources").filter(|v| !v.is_null()) {
            for source in deserialize::<Vec<Source>>(sources.clone())? {
                ops.push_back(Op::Open {
                    source,
                    reference: false,
                    destination: Destination::Main,
                });
            }
        }
        if let Some(active) = self.persisted.get("activeSource").filter(|v| !v.is_null()) {
            ops.push_back(Op::Open {
                source: deserialize(active.clone())?,
                reference: false,
                destination: Destination::Main,
            });
        }
        self.restoring = true;
        self.queue = ops;
        Ok(())
    }
    pub fn open_project(&mut self, directory: String) -> Result<(), String> {
        self.mutable()?;
        if directory.trim().is_empty() {
            return Err("Choose a directory to open".into());
        }
        self.queue.push_back(Op::OpenProject(directory));
        Ok(())
    }
    pub fn activate_project(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        self.projects.get(id).ok_or("Unknown project")?;
        self.queue.push_back(Op::ActivateProject(id.into()));
        Ok(())
    }
    pub fn tree(&mut self, project: &str, path: &str) -> Result<(), String> {
        self.mutable()?;
        if !self.projects.contains_key(project) {
            return Err("Unknown project".into());
        }
        if !path.is_empty()
            && !self
                .tree
                .values()
                .flatten()
                .any(|e| e.path == path && e.kind == "directory")
        {
            return Err("Choose a known folder".into());
        }
        self.queue.push_back(Op::Tree {
            project: project.into(),
            path: path.into(),
        });
        Ok(())
    }
    pub fn open_tree_file(&mut self, project: &str, uri: &str) -> Result<(), String> {
        self.mutable()?;
        if self.projects.contains_key(project)
            && self.tree.iter().any(|((p, _), rows)| {
                p == project && rows.iter().any(|e| e.uri == uri && e.kind == "file")
            })
        {
            self.open_source(
                Source::File {
                    uri: uri.into(),
                    project_id: Some(project.into()),
                },
                false,
            )
        } else {
            Err("Choose an authorized file from the current project tree".into())
        }
    }
    /// Explicit original OpenTarget/embedded source request; the Host remains
    /// authoritative about this source and any project registration.
    pub fn open_source(&mut self, source: Source, reference: bool) -> Result<(), String> {
        self.mutable()?;
        self.queue.push_back(Op::Open {
            source,
            reference,
            destination: Destination::Main,
        });
        Ok(())
    }
    pub fn accept_target(&mut self, target: &str) -> Result<bool, String> {
        if let Some(uri) = target.strip_prefix("file:") {
            self.open_source(
                Source::File {
                    uri: uri.into(),
                    project_id: None,
                },
                false,
            )?;
            Ok(true)
        } else if let Some(folder) = target.strip_prefix("folder:") {
            self.open_project(folder.into())?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    pub fn select(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        if !self.tabs.iter().any(|t| t == id) {
            return Err("Document is not a tab".into());
        }
        self.active = Some(id.into());
        self.editor = true;
        Ok(())
    }
    pub fn edit(&mut self, id: &str, text: String) -> Result<(), String> {
        self.mutable()?;
        let doc = self.documents.get_mut(id).ok_or("Unknown document")?;
        if doc.snapshot.read_only {
            return Err("This source is read-only".into());
        }
        if doc.review() {
            return Err("Compare or reconcile this document first".into());
        }
        // Keep the exact local string; Egui is not a filesystem writer.
        doc.text = text;
        self.sync_view_events();
        Ok(())
    }
    pub fn reread(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        self.documents.get(id).ok_or("Unknown document")?;
        self.queue_refresh(id, true);
        Ok(())
    }
    pub fn document_changed(&mut self, scope: &Scope, event: DocumentChanged) -> bool {
        if scope != &self.scope {
            return false;
        }
        if let Some(entry) = self.documents.get(&event.document_id) {
            if event.version != entry.snapshot.version
                || matches!(event.kind.as_str(), "saved" | "resolved")
                || matches!(event.origin.as_str(), "disk" | "source")
            {
                self.queue_refresh(&event.document_id, false);
            }
        }
        true
    }
    pub fn projects_changed(&mut self, scope: &Scope) -> bool {
        if scope != &self.scope {
            return false;
        }
        if !self.queue.iter().any(|op| matches!(op, Op::Projects)) {
            self.queue.push_back(Op::Projects);
        }
        true
    }
    pub fn compare(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        self.documents.get(id).ok_or("Unknown document")?;
        self.queue.push_back(Op::Compare(id.into()));
        Ok(())
    }
    /// Choosing another buffer uses the exact version shown. Choosing disk uses
    /// the original route's exact buffer/source pair. Never write a blind merge.
    pub fn resolve_review(&mut self, id: &str, external: bool) -> Result<(), String> {
        self.mutable()?;
        if self.busy() {
            return Err("Wait for Developer requests to finish".into());
        }
        let doc = self.documents.get_mut(id).ok_or("Unknown document")?;
        if doc.snapshot.read_only {
            return Err("This source is read-only".into());
        }
        let compared = doc.comparison.clone().ok_or("Compare before resolving")?;
        if let Some(other) = doc.other.clone() {
            if compared.unsaved.version != other.version
                || compared.unsaved.content != other.content
            {
                return Err("The other buffer moved on; compare again".into());
            }
            if external {
                doc.text = other.content.clone();
            }
            doc.snapshot = other;
            doc.other = None;
            doc.uncertain = false;
            doc.comparison = None;
            if doc.snapshot.conflict {
                return Err("Disk changed too; compare again".into());
            }
            return Ok(());
        }
        if compared.unsaved.version != doc.snapshot.version
            || compared.unsaved.content != doc.snapshot.content
        {
            return Err("The buffer moved on; compare again".into());
        }
        if doc.uncertain && !doc.snapshot.conflict {
            // Explicit choice after an authoritative comparison; a lost ACK
            // never retries on its own. The next edit will carry the observed version.
            if external {
                doc.text = doc.snapshot.content.clone();
            }
            doc.uncertain = false;
            doc.comparison = None;
            return Ok(());
        }
        if !external && doc.text != doc.snapshot.content {
            return Err("Reconcile unsent typing before resolving the disk version".into());
        }
        self.queue.push_back(Op::Resolve {
            document: id.into(),
            expected: doc.snapshot.version,
            version: compared.disk.version,
            external,
        });
        Ok(())
    }
    pub fn save(&mut self, id: &str) -> Result<(), String> {
        self.start_flow(vec![id.into()], None, None)
    }
    pub fn save_and_close(&mut self, id: &str) -> Result<(), String> {
        self.start_flow(vec![id.into()], None, Some(id.into()))
    }
    fn start_flow(
        &mut self,
        ids: Vec<String>,
        submission: Option<String>,
        close_after: Option<String>,
    ) -> Result<(), String> {
        self.mutable()?;
        for id in &ids {
            let doc = self.documents.get(id).ok_or("Unknown document")?;
            if doc.review() {
                return Err("Compare or reconcile before saving".into());
            }
            if doc.snapshot.read_only && doc.dirty() {
                return Err("Read-only source has unsaved changes".into());
            }
        }
        self.error = None;
        self.flow = Some(SaveFlow {
            documents: ids.into(),
            workspace_submission: submission,
            close_after,
        });
        Ok(())
    }
    pub fn begin_prepare_save(&mut self, submission_id: String) -> Result<(), String> {
        if !self.restored || self.restore_had_error {
            return Err("Workspace restore is not fully verified".into());
        }
        if submission_id.is_empty() {
            return Err("A unique Host submission id is required".into());
        }
        self.start_flow(self.shown_documents(), Some(submission_id), None)
    }
    /// The coordinator must call only for the exact preparation and verified
    /// workspace persistence result. Rejecting it leaves the old layout state;
    /// already-authorized source saves are not rolled back (original behavior).
    pub fn finish_workspace_save(
        &mut self,
        scope: &Scope,
        submission: &str,
        accepted: bool,
    ) -> Result<(), String> {
        if scope != &self.scope {
            return Err("Foreign scope".into());
        }
        let prepared = self
            .prepared
            .as_ref()
            .ok_or("No prepared Developer state")?;
        if prepared.submission_id != submission {
            return Err("Foreign save submission".into());
        }
        if accepted {
            self.persisted = prepared.state.clone();
            self.post_saved = Some(submission.into());
        } else {
            self.post_saved = None;
        }
        self.prepared = None;
        Ok(())
    }
    /// Corresponds to the original onSaved callback: only for a fully
    /// confirmed original workspace save and one exact submission.
    pub fn workspace_on_saved(&mut self, scope: &Scope, submission: &str) -> Result<(), String> {
        if scope != &self.scope || self.post_saved.as_deref() != Some(submission) {
            return Err("No matching verified workspace save".into());
        }
        self.post_saved = None;
        self.start_flow(self.shown_documents(), None, None)
    }
    pub fn capture_state(&self) -> Value {
        if !self.restored || self.restore_had_error {
            return self.persisted.clone();
        }
        let mut value = self.persisted.clone();
        let map = value.as_object_mut().expect("validated saved object");
        map.insert(
            "view".into(),
            json!(if self.editor { "editor" } else { "home" }),
        );
        map.insert("activeProjectId".into(), json!(self.active_project));
        map.insert(
            "sources".into(),
            json!(
                self.tabs
                    .iter()
                    .filter_map(|id| self.documents.get(id))
                    .map(|d| &d.snapshot.source)
                    .collect::<Vec<_>>()
            ),
        );
        map.insert(
            "activeSource".into(),
            json!(
                self.active
                    .as_ref()
                    .and_then(|id| self.documents.get(id))
                    .map(|d| &d.snapshot.source)
            ),
        );
        map.insert("treeWidth".into(), json!(self.tree_width));
        value
    }
    pub fn prepare_leave(&self) -> Leave {
        if self.busy()
            || self.prepared.is_some()
            || self.restore_had_error
            || self.documents.values().any(|d| d.dirty() || d.review())
        {
            Leave::Confirm {
                message: "Save or discard unsaved documents in Developer before closing.".into(),
            }
        } else {
            Leave::Allow
        }
    }
    pub fn request_close_tab(&mut self, id: &str) -> Result<bool, String> {
        self.mutable()?;
        let doc = self.documents.get(id).ok_or("Unknown document")?;
        if !self.shown_in_embedded(id)
            && (doc.dirty()
                || doc.review()
                || self
                    .pending
                    .as_ref()
                    .is_some_and(|(_, op)| op.document() == Some(id)))
        {
            self.close_request = Some(id.into());
            Ok(false)
        } else {
            self.close_tab(id);
            Ok(true)
        }
    }
    fn close_tab(&mut self, id: &str) {
        self.tabs.retain(|t| t != id);
        if self.active.as_deref() == Some(id) {
            self.active = self.tabs.last().cloned();
        }
        self.close_request = None;
    }
    fn show(&mut self, id: &str) {
        if !self.tabs.iter().any(|t| t == id) {
            self.tabs.push(id.into());
        }
        self.active = Some(id.into());
        self.editor = true;
        if let Some(doc) = self.documents.get(id) {
            if !doc.snapshot.read_only && matches!(doc.snapshot.source, Source::File { .. }) {
                self.active_project = doc.snapshot.context.project_id.clone();
            }
        }
    }
    fn error(&mut self, err: String) {
        self.error = Some(err);
        if self.restoring {
            self.restore_had_error = true;
            self.utilities.other_restore_failure = true;
        }
        self.flow = None;
    }
    fn schedule(&mut self) -> Option<Op> {
        while let Some(op) = self.queue.pop_front() {
            let destination = match &op {
                Op::Open { destination, .. } => Some(destination),
                Op::Read {
                    reason: ReadReason::Open(_, destination) | ReadReason::Embedded(destination),
                    ..
                } => Some(destination),
                _ => None,
            };
            if destination.is_none_or(|d| self.destination_valid(d)) {
                return Some(op);
            }
        }
        if self.restoring {
            self.restored = true;
            self.restoring = false;
            if let Some(project) = &self.active_project {
                if self.projects.contains_key(project)
                    && !self.tree.contains_key(&(project.clone(), String::new()))
                {
                    return Some(Op::Tree {
                        project: project.clone(),
                        path: String::new(),
                    });
                }
            }
        }
        if let Some(flow) = self.flow.as_mut() {
            while let Some(id) = flow.documents.front().cloned() {
                let doc = match self.documents.get(&id) {
                    Some(d) => d,
                    None => {
                        self.error("Document no longer exists".into());
                        return None;
                    }
                };
                if doc.review() || (doc.snapshot.read_only && doc.dirty()) {
                    self.error("Unresolved or read-only document prevents saving".into());
                    return None;
                }
                if doc.text != doc.snapshot.content {
                    return Some(Op::Edit {
                        document: id,
                        expected: doc.snapshot.version,
                        content: doc.text.clone(),
                    });
                }
                if doc.dirty() {
                    return Some(Op::Save {
                        document: id,
                        expected: doc.snapshot.version,
                    });
                }
                flow.documents.pop_front();
            }
            if let Some(submission) = flow.workspace_submission.clone() {
                let selections=self.tabs.iter().filter_map(|id|self.documents.get(id)).filter(|d|!d.snapshot.read_only)
                    .map(|d|json!({"documentId":d.snapshot.document_id,"expectedVersion":d.snapshot.version})).collect::<Vec<_>>();
                if !selections.is_empty() {
                    return Some(Op::Checkpoint {
                        submission: submission.clone(),
                        selections,
                    });
                }
                let mut state = self.capture_state();
                state.as_object_mut().expect("capture").remove("checkpoint");
                self.prepared = Some(PreparedSave {
                    scope: self.scope.clone(),
                    submission_id: submission.clone(),
                    state,
                });
            } else if let Some(id) = flow.close_after.clone() {
                self.close_tab(&id);
            }
            self.flow = None;
        }
        if self.prepared.is_some() || self.restore_had_error {
            return None;
        }
        // Like the original shared model, only one edit is in flight at a time.
        self.shown_documents().iter().find_map(|id| {
            let doc = self.documents.get(id)?;
            if !doc.review() && !doc.snapshot.read_only && doc.text != doc.snapshot.content {
                Some(Op::Edit {
                    document: id.clone(),
                    expected: doc.snapshot.version,
                    content: doc.text.clone(),
                })
            } else {
                None
            }
        })
    }
    pub fn take_request(&mut self) -> Option<Request> {
        self.reconcile_language();
        if self.pending.is_some() || self.handoff_busy() {
            return None;
        }
        let op = self.schedule()?;
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1)?;
        let endpoint = op.endpoint();
        self.pending = Some((id, op));
        Some(Request {
            scope: self.scope.clone(),
            id,
            endpoint,
        })
    }
    pub fn complete(&mut self, reply: Reply) -> bool {
        if reply.scope != self.scope || self.pending.as_ref().map(|(id, _)| *id) != Some(reply.id) {
            return false;
        }
        let (_, op) = self.pending.take().expect("checked");
        match reply.outcome {
            Outcome::Ok { value } => {
                if let Err(err) = self.apply(&op, value) {
                    if op.writing() {
                        if let Some(doc) = op.document().and_then(|id| self.documents.get_mut(id)) {
                            doc.uncertain = true;
                        }
                    }
                    self.language_resolution_failed(&op);
                    self.error(err);
                }
            }
            Outcome::Error { error } => {
                self.language_resolution_failed(&op);
                if op.writing() {
                    if let Some(doc) = op.document().and_then(|id| self.documents.get_mut(id)) {
                        doc.uncertain = true;
                        doc.comparison = None;
                    }
                }
                self.error(format!("{}: {}", error.code, error.message));
            }
        }
        self.sync_view_events();
        true
    }
    fn apply(&mut self, op: &Op, value: Value) -> Result<(), String> {
        match op {
            Op::Projects => {
                let projects = deserialize::<Vec<Project>>(
                    value.get("projects").cloned().ok_or("Missing projects")?,
                )?;
                if projects
                    .iter()
                    .any(|p| p.project_id.is_empty() || p.root_uri.is_empty())
                {
                    return Err("Invalid project identity".into());
                }
                self.projects = projects
                    .into_iter()
                    .map(|p| (p.project_id.clone(), p))
                    .collect();
            }
            Op::OpenProject(_) | Op::ActivateProject(_) => {
                let p: Project =
                    deserialize(value.get("project").cloned().ok_or("Missing project")?)?;
                if p.project_id.is_empty() || p.root_uri.is_empty() {
                    return Err("Invalid project identity".into());
                }
                if let Op::ActivateProject(id) = op {
                    if id != &p.project_id {
                        return Err("Foreign project receipt".into());
                    }
                }
                self.active_project = Some(p.project_id.clone());
                self.editor = true;
                self.queue.push_front(Op::Tree {
                    project: p.project_id.clone(),
                    path: String::new(),
                });
                self.projects.insert(p.project_id.clone(), p);
            }
            Op::Tree { project, path } => {
                let rows: Vec<FileEntry> =
                    deserialize(value.get("entries").cloned().ok_or("Missing entries")?)?;
                if rows.iter().any(|r| {
                    r.uri.is_empty()
                        || r.path.is_empty()
                        || !matches!(
                            r.kind.as_str(),
                            "file" | "directory" | "missing" | "unavailable"
                        )
                }) {
                    return Err("Invalid project tree response".into());
                }
                self.tree.insert((project.clone(), path.clone()), rows);
            }
            Op::Open { destination, .. } => {
                if !self.destination_valid(destination) {
                    return Ok(());
                }
                let receipt: DocumentReceipt = deserialize(value)?;
                if receipt.document_id.is_empty() || receipt.uri.is_empty() || receipt.version == 0
                {
                    return Err("Invalid open receipt".into());
                }
                self.queue.push_front(Op::Read {
                    document: receipt.document_id.clone(),
                    reason: ReadReason::Open(receipt, destination.clone()),
                });
            }
            Op::Read { document, reason } => {
                let snapshot: Snapshot = deserialize(value)?;
                snapshot.validate()?;
                if snapshot.document_id != *document {
                    return Err("Foreign document snapshot".into());
                }
                let destination = match reason {
                    ReadReason::Open(_, destination) | ReadReason::Embedded(destination) => {
                        Some(destination)
                    }
                    _ => None,
                };
                if destination.is_some_and(|destination| !self.destination_valid(destination)) {
                    return Ok(());
                }
                if let Some(destination) = destination {
                    self.validate_destination_snapshot(destination, &snapshot)?;
                }
                if let ReadReason::Open(receipt, _) = reason {
                    if snapshot.uri != receipt.uri || snapshot.version < receipt.version {
                        return Err("Invalid open/text identity".into());
                    }
                }
                if let Some(doc) = self.documents.get_mut(document) {
                    doc.accept(snapshot, false)?;
                    if matches!(reason, ReadReason::Refresh { explicit: true })
                        && doc.other.is_none()
                        && doc.text == doc.snapshot.content
                    {
                        doc.uncertain = false;
                    }
                } else {
                    self.documents.insert(
                        document.clone(),
                        Document {
                            text: snapshot.content.clone(),
                            snapshot,
                            other: None,
                            uncertain: false,
                            comparison: None,
                        },
                    );
                }
                if let Some(destination) = destination {
                    self.bind_destination(destination, document);
                }
                if let ReadReason::Saved { ok, message } = reason {
                    let doc = &self.documents[document];
                    if !ok || doc.dirty() || doc.review() {
                        return Err(if message.is_empty() {
                            "File remains unsaved or changed".into()
                        } else {
                            message.clone()
                        });
                    }
                }
            }
            Op::Edit {
                document,
                expected,
                content,
            } => {
                let receipt: DocumentReceipt = deserialize(value)?;
                let doc = self
                    .documents
                    .get_mut(document)
                    .ok_or("Unknown edited document")?;
                let next = if *content == doc.snapshot.content {
                    *expected
                } else {
                    expected.checked_add(1).ok_or("Version exhausted")?
                };
                if receipt.document_id != *document
                    || receipt.uri != doc.snapshot.uri
                    || receipt.version != next
                    || doc.snapshot.version != *expected
                {
                    return Err("Wrong edit receipt identity/version".into());
                }
                // Receipt acknowledges a buffer, not a file save. Preserve the
                // old saved baseline explicitly before replacing the content.
                let mut candidate = doc.snapshot.clone();
                candidate.base_content = Some(doc.snapshot.base().to_owned());
                candidate.content = content.clone();
                candidate.version = receipt.version;
                candidate.dirty = receipt.dirty;
                candidate.conflict = receipt.conflict;
                candidate.validate()?;
                doc.snapshot = candidate;
            }
            Op::Save { document, expected } => {
                let receipt: SaveReceipt = deserialize(value)?;
                if receipt.document_id != *document
                    || receipt.version != *expected
                    || !matches!(receipt.status.as_str(), "saved" | "clean" | "conflict")
                {
                    return Err("Wrong save receipt".into());
                }
                let ok = receipt.status != "conflict";
                self.queue.push_front(Op::Read {
                    document: document.clone(),
                    reason: ReadReason::Saved {
                        ok,
                        message: receipt.message.unwrap_or_default(),
                    },
                });
            }
            Op::Compare(document) => {
                let versions: Versions = deserialize(value)?;
                versions.unsaved.validate()?;
                if versions.unsaved.document_id != *document
                    || !valid_version(&versions.disk.version)
                    || !valid_version(&versions.base.version)
                {
                    return Err("Invalid compare result".into());
                }
                let doc = self
                    .documents
                    .get_mut(document)
                    .ok_or("Unknown compared document")?;
                doc.accept(versions.unsaved.clone(), false)?;
                doc.comparison = Some(versions);
            }
            Op::Resolve {
                document, external, ..
            } => {
                let snapshot: Snapshot = deserialize(value)?;
                if snapshot.document_id != *document {
                    return Err("Foreign resolve response".into());
                }
                let doc = self
                    .documents
                    .get_mut(document)
                    .ok_or("Unknown resolved document")?;
                doc.accept(snapshot, *external)?;
                doc.uncertain = false;
                if !external && !doc.review() {
                    self.flow = Some(SaveFlow {
                        documents: VecDeque::from([document.clone()]),
                        workspace_submission: None,
                        close_after: None,
                    });
                }
            }
            Op::Restore(checkpoint) => self.initial_checkpoint(checkpoint, value)?,
            Op::Utility(op) => self.apply_utility(op, value)?,
            Op::Portal(op) => self.apply_portal(op, value)?,
            Op::LanguageResolve {
                document,
                generation,
            } => self.accept_language_resolution(document, *generation, value)?,
            Op::Checkpoint {
                submission,
                selections,
            } => {
                let checkpoint: Checkpoint = deserialize(
                    value
                        .get("checkpoint")
                        .cloned()
                        .ok_or("Missing checkpoint")?,
                )?;
                let docs = value
                    .get("documents")
                    .and_then(Value::as_array)
                    .ok_or("Missing checkpoint document receipts")?;
                if checkpoint.checkpoint_id.is_empty()
                    || checkpoint.digest.is_empty()
                    || docs.len() != selections.len()
                    || !selections.iter().all(|s| {
                        docs.iter().any(|d| {
                            d.get("capturedDocumentId") == s.get("documentId")
                                && d.get("version") == s.get("expectedVersion")
                        })
                    })
                {
                    return Err("Invalid checkpoint selection receipt".into());
                }
                if self.shown_documents().iter().any(|id| {
                    self.documents
                        .get(id)
                        .is_none_or(|d| d.dirty() || d.review())
                }) {
                    return Err("Workspace changed during preparation".into());
                }
                if self
                    .flow
                    .as_ref()
                    .and_then(|f| f.workspace_submission.as_ref())
                    != Some(submission)
                {
                    return Err("Wrong preparation".into());
                }
                let mut state = self.capture_state();
                state
                    .as_object_mut()
                    .expect("capture")
                    .insert("checkpoint".into(), json!(checkpoint));
                self.prepared = Some(PreparedSave {
                    scope: self.scope.clone(),
                    submission_id: submission.clone(),
                    state,
                });
                self.flow = None;
            }
        }
        Ok(())
    }
    fn tree_rows(&self) -> Vec<FileEntry> {
        self.active_project
            .as_deref()
            .map_or_else(Vec::new, |project| {
                Self::rows_for_tree(&self.tree, &self.expanded, project)
            })
    }
    fn rows_for_tree(
        tree: &BTreeMap<(String, String), Vec<FileEntry>>,
        expanded: &BTreeSet<(String, String)>,
        project: &str,
    ) -> Vec<FileEntry> {
        fn visit(
            out: &mut Vec<FileEntry>,
            tree: &BTreeMap<(String, String), Vec<FileEntry>>,
            expanded: &BTreeSet<(String, String)>,
            project: &str,
            path: &str,
            depth: usize,
        ) {
            if depth > 128 {
                return;
            }
            if let Some(rows) = tree.get(&(project.into(), path.into())) {
                for row in rows {
                    if matches!(
                        row.path.rsplit('/').next().unwrap_or(""),
                        ".git"
                            | "node_modules"
                            | "__pycache__"
                            | ".venv"
                            | ".pytest_cache"
                            | ".ruff_cache"
                    ) {
                        continue;
                    }
                    out.push(row.clone());
                    if row.kind == "directory"
                        && row.path != path
                        && expanded.contains(&(project.into(), row.path.clone()))
                    {
                        visit(out, tree, expanded, project, &row.path, depth + 1);
                    }
                }
            }
        }
        let mut out = Vec::new();
        visit(&mut out, tree, expanded, project, "", 0);
        out
    }
    fn show_error(&mut self, result: Result<(), String>) {
        if let Err(err) = result {
            self.error = Some(err);
        }
    }
    /// Transport-free native egui view usable directly inside Shell's Dock.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let blocked =
            self.flow.is_some() || self.prepared.is_some() || self.restoring || self.handoff_busy();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.editor { "⌂ Home" } else { "Editor" })
                .clicked()
            {
                self.editor = !self.editor;
            }
            ui.separator();
            ui.label(egui::RichText::new("Developer").strong());
            if ui
                .add_enabled(!blocked, egui::Button::new("Refresh projects"))
                .clicked()
            {
                let r = self.refresh_projects();
                self.show_error(r);
            }
            ui.add_enabled(
                !blocked,
                egui::TextEdit::singleline(&mut self.folder_input)
                    .hint_text("Folder to open…")
                    .desired_width(200.0),
            );
            if ui
                .add_enabled(!blocked, egui::Button::new("Open folder"))
                .clicked()
            {
                let r = self.open_project(self.folder_input.clone());
                self.show_error(r);
            }
            if let Some(id) = self.active.clone() {
                if ui
                    .add_enabled(!blocked, egui::Button::new("Save"))
                    .clicked()
                {
                    let r = self.save(&id);
                    self.show_error(r);
                }
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if self.busy() {
            ui.label("Developer: waiting for original worker");
        }
        self.paint_portal(ui);
        self.paint_reference_views(ui);
        self.paint_utilities(ui);
        let projects = self.projects.values().cloned().collect::<Vec<_>>();
        if !self.editor {
            ui.heading("Source projects");
            for p in &projects {
                if ui
                    .add_enabled(
                        !blocked,
                        egui::Button::new(format!("{}  ·  {}", p.name, p.status)),
                    )
                    .clicked()
                {
                    let r = self.activate_project(&p.project_id);
                    self.show_error(r);
                }
            }
            ui.weak("Original Developer service keeps project authority. Full IDE, language and module-management views remain available in the original compatible frontend.");
            return;
        }
        ui.separator();
        ui.horizontal(|ui| {
            let height = ui.available_height();
            ui.allocate_ui_with_layout(
                egui::vec2(self.tree_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.heading("Projects / files");
                    egui::ScrollArea::vertical().id_salt("tree").show(ui, |ui| {
                        for p in &projects {
                            if ui
                                .selectable_label(
                                    self.active_project.as_ref() == Some(&p.project_id),
                                    &p.name,
                                )
                                .clicked()
                                && !blocked
                            {
                                let r = self.activate_project(&p.project_id);
                                self.show_error(r);
                            }
                        }
                        if let Some(project) = self.active_project.clone() {
                            if ui
                                .add_enabled(!blocked, egui::Button::new("Refresh files"))
                                .clicked()
                            {
                                let r = self.tree(&project, "");
                                self.show_error(r);
                            }
                            for row in self.tree_rows() {
                                let depth = row.path.matches('/').count();
                                ui.horizontal(|ui| {
                                    ui.add_space(depth as f32 * 10.0);
                                    let directory = row.kind == "directory";
                                    let name = row.path.rsplit('/').next().unwrap_or(&row.path);
                                    let text = if directory {
                                        format!(
                                            "{} {name}",
                                            if self
                                                .expanded
                                                .contains(&(project.clone(), row.path.clone()))
                                            {
                                                "▾"
                                            } else {
                                                "▸"
                                            }
                                        )
                                    } else {
                                        format!("  {name}")
                                    };
                                    if ui
                                        .add_enabled(
                                            !blocked && (directory || row.kind == "file"),
                                            egui::Button::new(text),
                                        )
                                        .clicked()
                                    {
                                        if directory {
                                            let key = (project.clone(), row.path.clone());
                                            if !self.expanded.remove(&key) {
                                                self.expanded.insert(key);
                                                let r = self.tree(&project, &row.path);
                                                self.show_error(r);
                                            }
                                        } else {
                                            let r = self.open_tree_file(&project, &row.uri);
                                            self.show_error(r);
                                        }
                                    }
                                });
                            }
                        }
                    });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    for id in self.tabs.clone() {
                        if let Some(doc) = self.documents.get(&id) {
                            let label = format!(
                                "{}{}",
                                doc.snapshot.name,
                                if doc.review() {
                                    " !"
                                } else if doc.dirty() {
                                    " •"
                                } else {
                                    ""
                                }
                            );
                            if ui
                                .selectable_label(self.active.as_ref() == Some(&id), label)
                                .clicked()
                                && !blocked
                            {
                                let r = self.select(&id);
                                self.show_error(r);
                            }
                            if ui
                                .add_enabled(!blocked, egui::Button::new("×").small())
                                .clicked()
                            {
                                if let Err(e) = self.request_close_tab(&id) {
                                    self.error = Some(e);
                                }
                            }
                        }
                    }
                });
                ui.separator();
                if let Some(id) = self.active.clone() {
                    if let Some(doc) = self.documents.get(&id) {
                        let review = doc.review();
                        let read_only = doc.snapshot.read_only;
                        let mut text = doc.text.clone();
                        let comparison = doc.comparison.clone();
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "{} · v{}",
                                doc.snapshot.language, doc.snapshot.version
                            ));
                            if read_only {
                                ui.label("Read only");
                            }
                            if review {
                                ui.colored_label(egui::Color32::YELLOW, "Review required");
                            }
                        });
                        if review || comparison.is_some() {
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(!blocked, egui::Button::new("Refresh"))
                                    .clicked()
                                {
                                    let r = self.reread(&id);
                                    self.show_error(r);
                                }
                                if ui
                                    .add_enabled(!blocked, egui::Button::new("Compare"))
                                    .clicked()
                                {
                                    let r = self.compare(&id);
                                    self.show_error(r);
                                }
                                if ui
                                    .add_enabled(
                                        !blocked && comparison.is_some() && !read_only,
                                        egui::Button::new("Use external"),
                                    )
                                    .clicked()
                                {
                                    let r = self.resolve_review(&id, true);
                                    self.show_error(r);
                                }
                                if ui
                                    .add_enabled(
                                        !blocked && comparison.is_some() && !read_only,
                                        egui::Button::new("Keep mine"),
                                    )
                                    .clicked()
                                {
                                    let r = self.resolve_review(&id, false);
                                    self.show_error(r);
                                }
                            });
                            if let Some(c) = comparison {
                                egui::CollapsingHeader::new("Comparison: other buffer / disk")
                                    .default_open(true)
                                    .show(ui, |ui| {
                                        ui.label("Authoritative buffer");
                                        ui.monospace(c.unsaved.content);
                                        ui.label("Disk / source");
                                        ui.monospace(c.disk.content);
                                    });
                            }
                        }
                        self.language_toolbar(&id, ui, !blocked && !read_only && !review);
                        if let Some(current) = self.documents.get(&id) {
                            text = current.text.clone();
                        }
                        let save_shortcut =
                            ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S));
                        egui::ScrollArea::vertical()
                            .id_salt(("editor", &id))
                            .show(ui, |ui| {
                                let output = egui::TextEdit::multiline(&mut text)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(22)
                                    .interactive(!blocked && !read_only && !review)
                                    .id_salt(&id)
                                    .show(ui);
                                if let Some(cursor) = output.cursor_range {
                                    self.language_cursor(&id, cursor.primary.index.into());
                                }
                                if output.response.changed() {
                                    let r = self.edit(&id, text);
                                    self.show_error(r);
                                }
                            });
                        if save_shortcut && !blocked && !read_only {
                            let r = self.save(&id);
                            self.show_error(r);
                        }
                    }
                } else {
                    ui.heading("No file open");
                    ui.label("Choose a project file.");
                }
            });
        });
        if let Some(id) = self.close_request.clone() {
            egui::Window::new("Unsaved Developer document")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label("Save the latest version before closing, or review the source first.");
                    if ui
                        .add_enabled(!blocked, egui::Button::new("Save and close"))
                        .clicked()
                    {
                        let r = self.save_and_close(&id);
                        self.show_error(r);
                    }
                    if ui
                        .add_enabled(!blocked, egui::Button::new("Compare / discard"))
                        .clicked()
                    {
                        let r = self.compare(&id);
                        self.show_error(r);
                        self.close_request = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.close_request = None;
                    }
                });
        }
    }
}
