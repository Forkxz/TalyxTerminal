//! Original Developer recovery/checkpoint and file-history workflows.
//! The controller never writes, traverses, or hashes source files itself.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRevision {
    pub revision_id: String,
    pub created_at: String,
    pub reason: String,
    pub size: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileHistory {
    pub source_id: String,
    pub path: String,
    pub revisions: Vec<HistoryRevision>,
    #[serde(default)]
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPreview {
    pub document_id: String,
    pub revision: HistoryRevision,
    pub content: String,
    pub revision_version: String,
    pub observed_buffer_version: u64,
    pub observed_source_version: Value,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointConflict {
    pub checkpoint: Checkpoint,
    pub source_key: String,
    pub name: String,
    pub document_id: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPreview {
    pub conflict: CheckpointConflict,
    pub saved_content: String,
    pub current_content: String,
    pub observed_buffer_version: u64,
    pub observed_source_version: Value,
}
#[derive(Default)]
pub(super) struct Utilities {
    recovery: Vec<Snapshot>,
    checkpoint_conflicts: BTreeMap<String, CheckpointConflict>,
    saved_preview: Option<SavedPreview>,
    history: Option<(String, FileHistory)>,
    history_preview: Option<HistoryPreview>,
    preserved_checkpoint: Option<Checkpoint>,
    pub(super) other_restore_failure: bool,
    mode: Option<&'static str>,
    discard_dialog: Option<(String, u64)>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UtilitiesState {
    pub recovery: Vec<Snapshot>,
    pub checkpoint_conflicts: Vec<CheckpointConflict>,
    pub saved_preview: Option<SavedPreview>,
    pub history: Option<FileHistory>,
    pub history_document_id: Option<String>,
    pub history_preview: Option<HistoryPreview>,
    pub preserved_checkpoint: Option<Checkpoint>,
}
#[derive(Clone, Debug)]
pub(super) enum UtilityOp {
    Recovery,
    VerifyDiscard {
        document: String,
        expected: u64,
        version: Value,
        content: String,
    },
    Discard {
        document: String,
        expected: u64,
    },
    History {
        document: String,
        project: String,
        path: String,
    },
    Revision {
        document: String,
        project: String,
        path: String,
        revision: HistoryRevision,
        buffer_version: u64,
        source_version: Value,
    },
    RestoreRevision {
        document: String,
        project: String,
        path: String,
        preview: HistoryPreview,
    },
    VerifyRevision {
        document: String,
        version: Value,
        content: String,
    },
    SavedText {
        conflict: CheckpointConflict,
        buffer_version: u64,
        source_version: Value,
        current_content: String,
    },
    UseSaved {
        preview: SavedPreview,
    },
    VerifySaved {
        conflict: CheckpointConflict,
        version: u64,
        content: String,
    },
}
impl UtilityOp {
    pub(super) fn endpoint(&self) -> Endpoint {
        match self {
            Self::Recovery => route("GET", "/documents/unsaved".into(), None),
            Self::VerifyDiscard { document, .. } | Self::VerifyRevision { document, .. } => route(
                "GET",
                format!("/documents/{}/text", segment(document)),
                None,
            ),
            Self::Discard { document, expected } => route(
                "POST",
                format!("/documents/{}/discard", segment(document)),
                Some(json!({"expectedVersion":expected})),
            ),
            Self::History { project, path, .. } => route(
                "GET",
                format!(
                    "/projects/{}/history?path={}",
                    segment(project),
                    segment(path)
                ),
                None,
            ),
            Self::Revision {
                project,
                path,
                revision,
                ..
            } => route(
                "GET",
                format!(
                    "/projects/{}/history/{}?path={}",
                    segment(project),
                    segment(&revision.revision_id),
                    segment(path)
                ),
                None,
            ),
            Self::RestoreRevision {
                project,
                path,
                preview,
                ..
            } => action(
                "projects.restore_revision",
                json!({"projectId":project,"path":path,"revisionId":preview.revision.revision_id,"expectedVersion":preview.observed_source_version}),
            ),
            Self::SavedText { conflict, .. } => route(
                "GET",
                format!(
                    "/documents/checkpoints/{}?digest={}",
                    segment(&conflict.checkpoint.checkpoint_id),
                    segment(&conflict.checkpoint.digest)
                ),
                None,
            ),
            Self::UseSaved { preview } => action(
                "documents.restore_checkpoint",
                json!({"checkpoint":preview.conflict.checkpoint,"sourceKeys":[preview.conflict.source_key],
                "resolutions":[{"sourceKey":preview.conflict.source_key,"expectedVersion":preview.observed_buffer_version,"expectedSourceVersion":preview.observed_source_version}]}),
            ),
            Self::VerifySaved { conflict, .. } => route(
                "GET",
                format!("/documents/{}/text", segment(&conflict.document_id)),
                None,
            ),
        }
    }
    pub(super) fn document(&self) -> Option<&str> {
        match self {
            Self::Recovery => None,
            Self::VerifyDiscard { document, .. }
            | Self::Discard { document, .. }
            | Self::History { document, .. }
            | Self::Revision { document, .. }
            | Self::RestoreRevision { document, .. }
            | Self::VerifyRevision { document, .. } => Some(document),
            Self::SavedText { conflict, .. } | Self::VerifySaved { conflict, .. } => {
                Some(&conflict.document_id)
            }
            Self::UseSaved { preview } => Some(&preview.conflict.document_id),
        }
    }
    pub(super) fn writing(&self) -> bool {
        matches!(
            self,
            Self::Discard { .. }
                | Self::RestoreRevision { .. }
                | Self::VerifyRevision { .. }
                | Self::UseSaved { .. }
                | Self::VerifySaved { .. }
        )
    }
}
fn decode_component(raw: &str) -> Option<String> {
    let mut decoded = Vec::new();
    let mut i = 0;
    let b = raw.as_bytes();
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            decoded.push(b[i]);
            i += 1;
        }
    }
    let value = String::from_utf8(decoded).ok()?;
    if value.is_empty() || matches!(value.as_str(), "." | "..") || value.contains(['/', '\\', '\0'])
    {
        None
    } else {
        Some(value)
    }
}
fn project_file(snapshot: &Snapshot) -> Result<(String, String), String> {
    if snapshot.read_only || !matches!(snapshot.source, Source::File { .. }) {
        return Err("Choose a writable project file".into());
    }
    let project = snapshot
        .context
        .project_id
        .clone()
        .ok_or("Missing project")?;
    let root = snapshot
        .context
        .root_uri
        .as_ref()
        .ok_or("Missing project root")?
        .trim_end_matches('/');
    let path = snapshot
        .uri
        .strip_prefix(root)
        .and_then(|p| p.strip_prefix('/'))
        .ok_or("File does not belong to its registered project")?;
    if path.contains('?') || path.contains('#') {
        return Err("Invalid project URI".into());
    }
    let path = path
        .split('/')
        .map(decode_component)
        .collect::<Option<Vec<_>>>()
        .ok_or("Invalid project-relative path")?
        .join("/");
    Ok((project, path))
}
impl Workbench {
    pub fn utilities_state(&self) -> UtilitiesState {
        UtilitiesState {
            recovery: self.utilities.recovery.clone(),
            checkpoint_conflicts: self
                .utilities
                .checkpoint_conflicts
                .values()
                .cloned()
                .collect(),
            saved_preview: self.utilities.saved_preview.clone(),
            history: self.utilities.history.as_ref().map(|(_, h)| h.clone()),
            history_document_id: self.utilities.history.as_ref().map(|(d, _)| d.clone()),
            history_preview: self.utilities.history_preview.clone(),
            preserved_checkpoint: self.utilities.preserved_checkpoint.clone(),
        }
    }
    pub fn refresh_recovery(&mut self) -> Result<(), String> {
        self.mutable()?;
        self.queue.push_back(Op::Utility(UtilityOp::Recovery));
        Ok(())
    }
    pub fn open_recovery(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        let source = self
            .utilities
            .recovery
            .iter()
            .find(|d| d.document_id == id)
            .ok_or("No current recovery record")?
            .source
            .clone();
        self.open_source(source, false)
    }
    /// Explicit original user-only orphan-recovery discard. A fresh read
    /// checks the reviewed snapshot first. The native review passes expectedVersion to the backward-compatible
    /// private discard route for an atomic guard; it is not used for a mounted editor.
    pub fn discard_recovery(
        &mut self,
        id: &str,
        reviewed_version: u64,
        confirmed: bool,
    ) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.shown_documents().iter().any(|d| d == id) || self.busy() {
            return Err("Confirm an unmounted recovery draft after all edits settle".into());
        }
        let snapshot = self
            .utilities
            .recovery
            .iter()
            .find(|d| d.document_id == id && d.version == reviewed_version)
            .ok_or("Refresh the recovery draft before discarding")?;
        self.queue.push_back(Op::Utility(UtilityOp::VerifyDiscard {
            document: id.into(),
            expected: reviewed_version,
            version: snapshot.source_version.clone(),
            content: snapshot.content.clone(),
        }));
        Ok(())
    }
    pub fn history(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        let (project, path) =
            project_file(&self.documents.get(id).ok_or("Unknown document")?.snapshot)?;
        self.utilities.history_preview = None;
        self.queue.push_back(Op::Utility(UtilityOp::History {
            document: id.into(),
            project,
            path,
        }));
        Ok(())
    }
    pub fn compare_revision(&mut self, id: &str, revision: &str) -> Result<(), String> {
        self.mutable()?;
        let doc = self.documents.get(id).ok_or("Unknown document")?;
        let (project, path) = project_file(&doc.snapshot)?;
        let revision = self
            .utilities
            .history
            .as_ref()
            .filter(|(d, h)| d == id && h.path == path)
            .and_then(|(_, h)| h.revisions.iter().find(|r| r.revision_id == revision))
            .ok_or("Choose a known file revision")?
            .clone();
        self.queue.push_back(Op::Utility(UtilityOp::Revision {
            document: id.into(),
            project,
            path,
            revision,
            buffer_version: doc.snapshot.version,
            source_version: doc.snapshot.source_version.clone(),
        }));
        Ok(())
    }
    pub fn restore_revision(
        &mut self,
        id: &str,
        revision: &str,
        confirmed: bool,
    ) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.busy() {
            return Err("Confirm the reviewed file revision after all writes settle".into());
        }
        let doc = self.documents.get(id).ok_or("Unknown document")?;
        let (project, path) = project_file(&doc.snapshot)?;
        let preview = self
            .utilities
            .history_preview
            .clone()
            .filter(|p| p.document_id == id && p.revision.revision_id == revision)
            .ok_or("Compare the exact revision first")?;
        if doc.dirty()
            || doc.review()
            || doc.snapshot.version != preview.observed_buffer_version
            || doc.snapshot.source_version != preview.observed_source_version
            || !preview.observed_source_version.is_string()
        {
            return Err("The document changed since comparison; save or compare again".into());
        }
        self.queue
            .push_back(Op::Utility(UtilityOp::RestoreRevision {
                document: id.into(),
                project,
                path,
                preview,
            }));
        Ok(())
    }
    pub fn compare_saved(&mut self, source_key: &str) -> Result<(), String> {
        self.mutable()?;
        let conflict = self
            .utilities
            .checkpoint_conflicts
            .get(source_key)
            .ok_or("Unknown checkpoint conflict")?
            .clone();
        let doc = self
            .documents
            .get(&conflict.document_id)
            .ok_or("Open the affected document first")?;
        if doc.text != doc.snapshot.content || doc.other.is_some() || doc.uncertain {
            return Err("Reconcile local typing first".into());
        }
        self.queue.push_back(Op::Utility(UtilityOp::SavedText {
            conflict,
            buffer_version: doc.snapshot.version,
            source_version: doc.snapshot.source_version.clone(),
            current_content: doc.snapshot.content.clone(),
        }));
        Ok(())
    }
    pub fn keep_current_saved_conflict(&mut self, source_key: &str) -> Result<(), String> {
        self.mutable()?;
        self.utilities
            .checkpoint_conflicts
            .remove(source_key)
            .ok_or("Unknown checkpoint conflict")?;
        if self
            .utilities
            .saved_preview
            .as_ref()
            .is_some_and(|p| p.conflict.source_key == source_key)
        {
            self.utilities.saved_preview = None;
        }
        self.check_restore_clearance();
        Ok(())
    }
    pub fn use_saved(&mut self, source_key: &str, confirmed: bool) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.busy() {
            return Err("Confirm the saved workspace version after all requests settle".into());
        }
        let preview = self
            .utilities
            .saved_preview
            .clone()
            .filter(|p| {
                p.conflict.source_key == source_key
                    && self.utilities.checkpoint_conflicts.contains_key(source_key)
            })
            .ok_or("Compare the saved version first")?;
        let doc = self
            .documents
            .get(&preview.conflict.document_id)
            .ok_or("Unknown affected document")?;
        if doc.snapshot.read_only
            || doc.other.is_some()
            || doc.uncertain
            || doc.text != doc.snapshot.content
            || doc.snapshot.content != preview.current_content
            || doc.snapshot.version != preview.observed_buffer_version
            || doc.snapshot.source_version != preview.observed_source_version
        {
            return Err("Current input changed since comparison; compare again".into());
        }
        self.queue
            .push_back(Op::Utility(UtilityOp::UseSaved { preview }));
        Ok(())
    }
    fn check_restore_clearance(&mut self) {
        if self.utilities.checkpoint_conflicts.is_empty() && !self.utilities.other_restore_failure {
            self.restore_had_error = false;
            self.error = None;
        }
    }
    pub(super) fn initial_checkpoint(
        &mut self,
        checkpoint: &Checkpoint,
        value: Value,
    ) -> Result<(), String> {
        let got: Checkpoint = deserialize(
            value
                .get("checkpoint")
                .cloned()
                .ok_or("Missing restore checkpoint")?,
        )?;
        if &got != checkpoint {
            return Err("Wrong checkpoint restore receipt".into());
        }
        let rows = value
            .get("documents")
            .and_then(Value::as_array)
            .ok_or("Missing restore outcomes")?;
        for row in rows {
            match row.get("status").and_then(Value::as_str) {
                Some("restored" | "unchanged") => {}
                Some("conflict") => {
                    let source_key = row
                        .get("sourceKey")
                        .and_then(Value::as_str)
                        .filter(|v| !v.is_empty())
                        .ok_or("Missing conflicted source identity")?;
                    let id = row
                        .get("documentId")
                        .and_then(Value::as_str)
                        .filter(|v| !v.is_empty())
                        .ok_or("Missing conflicted document identity")?;
                    let name = row
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or("Missing conflicted document name")?;
                    self.utilities.checkpoint_conflicts.insert(
                        source_key.into(),
                        CheckpointConflict {
                            checkpoint: checkpoint.clone(),
                            source_key: source_key.into(),
                            name: name.into(),
                            document_id: id.into(),
                        },
                    );
                    self.restore_had_error = true;
                }
                _ => {
                    self.utilities.other_restore_failure = true;
                    self.restore_had_error = true;
                }
            }
        }
        if self.restore_had_error {
            self.error = Some(
                "Saved workspace files need recovery or comparison. Current edits are kept.".into(),
            );
            self.utilities.mode = Some("recovery");
        }
        Ok(())
    }
    pub(super) fn apply_utility(&mut self, op: &UtilityOp, value: Value) -> Result<(), String> {
        match op {
            UtilityOp::Recovery => {
                let rows: Vec<Snapshot> = deserialize(
                    value
                        .get("documents")
                        .cloned()
                        .ok_or("Missing recovery records")?,
                )?;
                for row in &rows {
                    row.validate()?;
                    if !row.dirty {
                        return Err("Recovery list contains clean document".into());
                    }
                }
                self.utilities.recovery = rows;
            }
            UtilityOp::VerifyDiscard {
                document,
                expected,
                version,
                content,
            } => {
                let snapshot: Snapshot = deserialize(value)?;
                snapshot.validate()?;
                if snapshot.document_id != *document
                    || snapshot.version != *expected
                    || snapshot.source_version != *version
                    || snapshot.content != *content
                    || !snapshot.dirty
                    || self.shown_documents().iter().any(|d| d == document)
                {
                    return Err("Recovery changed after review; no discard sent".into());
                }
                self.queue.push_front(Op::Utility(UtilityOp::Discard {
                    document: document.clone(),
                    expected: *expected,
                }));
            }
            UtilityOp::Discard { document, .. } => {
                let removed = value
                    .get("removed")
                    .and_then(Value::as_bool)
                    .ok_or("Missing discard outcome")?;
                if value.get("documentId").and_then(Value::as_str) != Some(document)
                    || value.get("discarded").and_then(Value::as_bool) != Some(true)
                {
                    return Err("Invalid discard receipt".into());
                }
                if removed {
                    self.documents.remove(document);
                } else if self.documents.contains_key(document) {
                    self.queue_refresh(document, true);
                }
                self.utilities
                    .recovery
                    .retain(|d| d.document_id != *document);
                self.queue.push_back(Op::Utility(UtilityOp::Recovery));
            }
            UtilityOp::History { document, path, .. } => {
                let history: FileHistory = deserialize(value)?;
                if history.path != *path
                    || history.source_id.is_empty()
                    || history.revisions.iter().any(|r| r.revision_id.is_empty())
                {
                    return Err("Invalid file history identity".into());
                }
                self.utilities.history = Some((document.clone(), history));
                self.utilities.history_preview = None;
            }
            UtilityOp::Revision {
                document,
                revision,
                buffer_version,
                source_version,
                ..
            } => {
                let content = value
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or("Missing revision text")?;
                let version = value
                    .get("version")
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
                    .ok_or("Missing revision version")?;
                self.utilities.history_preview = Some(HistoryPreview {
                    document_id: document.clone(),
                    revision: revision.clone(),
                    content: content.into(),
                    revision_version: version.into(),
                    observed_buffer_version: *buffer_version,
                    observed_source_version: source_version.clone(),
                });
            }
            UtilityOp::RestoreRevision {
                document, preview, ..
            } => {
                if value.get("status").and_then(Value::as_str) != Some("saved") {
                    return Err(value
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("History revision was not saved")
                        .into());
                }
                let version = value
                    .get("version")
                    .filter(|v| v.as_str() == Some(&preview.revision_version))
                    .cloned()
                    .ok_or("Restored digest differs from reviewed revision")?;
                self.queue
                    .push_front(Op::Utility(UtilityOp::VerifyRevision {
                        document: document.clone(),
                        version,
                        content: preview.content.clone(),
                    }));
            }
            UtilityOp::VerifyRevision {
                document,
                version,
                content,
            } => {
                let snapshot: Snapshot = deserialize(value)?;
                snapshot.validate()?;
                if snapshot.document_id != *document
                    || snapshot.source_version != *version
                    || snapshot.content != *content
                    || snapshot.dirty
                    || snapshot.conflict
                {
                    return Err("History restore read-back differs from the verified write".into());
                }
                let doc = self
                    .documents
                    .get_mut(document)
                    .ok_or("Unknown restored document")?;
                doc.accept(snapshot, false)?;
                doc.uncertain = false;
                self.utilities.history_preview = None;
            }
            UtilityOp::SavedText {
                conflict,
                buffer_version,
                source_version,
                current_content,
            } => {
                let got: Checkpoint = deserialize(
                    value
                        .get("checkpoint")
                        .cloned()
                        .ok_or("Missing checkpoint identity")?,
                )?;
                if got != conflict.checkpoint {
                    return Err("Wrong checkpoint comparison".into());
                }
                let rows = value
                    .get("documents")
                    .and_then(Value::as_array)
                    .ok_or("Missing saved checkpoint documents")?;
                let saved = rows
                    .iter()
                    .find(|row| {
                        row.get("sourceKey").and_then(Value::as_str) == Some(&conflict.source_key)
                    })
                    .ok_or("Saved source is missing")?;
                let text = saved
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or("Missing saved text")?;
                self.utilities.saved_preview = Some(SavedPreview {
                    conflict: conflict.clone(),
                    saved_content: text.into(),
                    current_content: current_content.clone(),
                    observed_buffer_version: *buffer_version,
                    observed_source_version: source_version.clone(),
                });
            }
            UtilityOp::UseSaved { preview } => {
                let got: Checkpoint = deserialize(
                    value
                        .get("checkpoint")
                        .cloned()
                        .ok_or("Missing restored checkpoint")?,
                )?;
                if got != preview.conflict.checkpoint {
                    return Err("Wrong saved checkpoint resolution".into());
                }
                let rows = value
                    .get("documents")
                    .and_then(Value::as_array)
                    .ok_or("Missing restore outcome")?;
                if rows.len() != 1 {
                    return Err("Wrong restore resolution scope".into());
                }
                let row = &rows[0];
                if row.get("sourceKey").and_then(Value::as_str)
                    != Some(&preview.conflict.source_key)
                    || row.get("documentId").and_then(Value::as_str)
                        != Some(&preview.conflict.document_id)
                {
                    return Err("Wrong restored source/document identity".into());
                }
                let status = row.get("status").and_then(Value::as_str);
                if !matches!(status, Some("restored" | "unchanged")) {
                    return Err(row
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Saved version could not be restored")
                        .into());
                }
                if status == Some("restored") {
                    self.utilities.preserved_checkpoint = Some(deserialize(
                        row.get("preservedCheckpoint")
                            .cloned()
                            .ok_or("Missing preserved current checkpoint")?,
                    )?);
                }
                let version = row
                    .get("version")
                    .and_then(Value::as_u64)
                    .ok_or("Missing restored buffer version")?;
                self.queue.push_front(Op::Utility(UtilityOp::VerifySaved {
                    conflict: preview.conflict.clone(),
                    version,
                    content: preview.saved_content.clone(),
                }));
            }
            UtilityOp::VerifySaved {
                conflict,
                version,
                content,
            } => {
                let snapshot: Snapshot = deserialize(value)?;
                snapshot.validate()?;
                if snapshot.document_id != conflict.document_id
                    || snapshot.version != *version
                    || snapshot.content != *content
                {
                    return Err("Saved version changed before the authoritative read-back".into());
                }
                let doc = self
                    .documents
                    .get_mut(&conflict.document_id)
                    .ok_or("Unknown restored document")?;
                if doc.text != doc.snapshot.content || doc.other.is_some() {
                    return Err("Local edits moved on; compare again".into());
                }
                doc.accept(snapshot, true)?;
                doc.uncertain = false;
                self.utilities
                    .checkpoint_conflicts
                    .remove(&conflict.source_key);
                self.utilities.saved_preview = None;
                self.check_restore_clearance();
            }
        }
        Ok(())
    }
    pub(super) fn paint_utilities(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy() || self.prepared.is_some();
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Recovery"))
                .clicked()
            {
                self.utilities.mode = Some("recovery");
                let r = self.refresh_recovery();
                self.show_error(r);
            }
            if let Some(id) = self.active.clone() {
                if ui
                    .add_enabled(!busy, egui::Button::new("File history"))
                    .clicked()
                {
                    self.utilities.mode = Some("history");
                    let r = self.history(&id);
                    self.show_error(r);
                }
            }
            if self.utilities.mode.is_some() && ui.button("Close utility").clicked() {
                self.utilities.mode = None;
            }
        });
        match self.utilities.mode {
            Some("recovery") => {
                egui::ScrollArea::vertical()
                    .max_height(220.)
                    .id_salt("developer-recovery")
                    .show(ui, |ui| {
                        ui.heading("Unsaved recovery");
                        for row in self.utilities.recovery.clone() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(&row.name);
                                if ui.add_enabled(!busy, egui::Button::new("Open")).clicked() {
                                    let r = self.open_recovery(&row.document_id);
                                    self.show_error(r);
                                }
                                if ui
                                    .add_enabled(!busy, egui::Button::new("Discard draft…"))
                                    .clicked()
                                {
                                    self.utilities.discard_dialog =
                                        Some((row.document_id.clone(), row.version));
                                }
                            });
                        }
                        for conflict in self
                            .utilities
                            .checkpoint_conflicts
                            .values()
                            .cloned()
                            .collect::<Vec<_>>()
                        {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    egui::Color32::YELLOW,
                                    format!("Saved workspace differs: {}", conflict.name),
                                );
                                if ui
                                    .add_enabled(!busy, egui::Button::new("Compare saved"))
                                    .clicked()
                                {
                                    let r = self.compare_saved(&conflict.source_key);
                                    self.show_error(r);
                                }
                                if ui
                                    .add_enabled(!busy, egui::Button::new("Keep current"))
                                    .clicked()
                                {
                                    let r = self.keep_current_saved_conflict(&conflict.source_key);
                                    self.show_error(r);
                                }
                            });
                        }
                        if let Some(preview) = self.utilities.saved_preview.clone() {
                            ui.label("Current");
                            ui.monospace(preview.current_content);
                            ui.label("Saved workspace version");
                            ui.monospace(preview.saved_content);
                            if ui
                                .add_enabled(!busy, egui::Button::new("Use reviewed saved version"))
                                .clicked()
                            {
                                let r = self.use_saved(&preview.conflict.source_key, true);
                                self.show_error(r);
                            }
                        }
                    });
            }
            Some("history") => {
                if let Some((document, history)) = self.utilities.history.clone() {
                    egui::ScrollArea::vertical()
                        .max_height(220.)
                        .id_salt("developer-history")
                        .show(ui, |ui| {
                            ui.heading(format!("File history · {}", history.path));
                            for warning in &history.warnings {
                                ui.colored_label(egui::Color32::YELLOW, warning);
                            }
                            for revision in &history.revisions {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(format!(
                                        "{} · {}",
                                        revision.created_at, revision.reason
                                    ));
                                    if ui
                                        .add_enabled(!busy, egui::Button::new("Compare"))
                                        .clicked()
                                    {
                                        let r =
                                            self.compare_revision(&document, &revision.revision_id);
                                        self.show_error(r);
                                    }
                                });
                            }
                            if let Some(preview) = self.utilities.history_preview.clone() {
                                ui.label("Reviewed revision");
                                ui.monospace(&preview.content);
                                if ui
                                    .add_enabled(
                                        !busy,
                                        egui::Button::new("Restore reviewed revision"),
                                    )
                                    .clicked()
                                {
                                    let r = self.restore_revision(
                                        &preview.document_id,
                                        &preview.revision.revision_id,
                                        true,
                                    );
                                    self.show_error(r);
                                }
                            }
                        });
                }
            }
            _ => {}
        }
        if let Some((document, version)) = self.utilities.discard_dialog.clone() {
            egui::Window::new("Discard unsaved recovery draft")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label("Discard this unsaved draft? The original source file is kept.");
                    if ui
                        .add_enabled(!busy, egui::Button::new("Discard"))
                        .clicked()
                    {
                        let r = self.discard_recovery(&document, version, true);
                        self.show_error(r);
                        self.utilities.discard_dialog = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.utilities.discard_dialog = None;
                    }
                });
        }
    }
}
