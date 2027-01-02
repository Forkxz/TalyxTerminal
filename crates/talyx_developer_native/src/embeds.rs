//! Original Developer document/project embedded views sharing the workbench's
//! authoritative document controller. The caller supplies view identity/group
//! only from the original authorized mount, never from untrusted props.
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Position {
    pub line: usize,
    pub column: Option<usize>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Marker {
    pub uri: Option<String>,
    pub line: usize,
    pub column: Option<usize>,
    pub end_line: Option<usize>,
    pub end_column: Option<usize>,
    pub severity: String,
    pub message: String,
    pub title: Option<String>,
    pub detail: Option<String>,
    pub source: Option<String>,
}
impl Marker {
    fn valid(&self, project: bool) -> bool {
        self.line > 0
            && self.column.is_none_or(|v| v > 0)
            && self.end_line.is_none_or(|v| v > 0)
            && self.end_column.is_none_or(|v| v > 0)
            && matches!(self.severity.as_str(), "error" | "warning" | "information")
            && !self.message.is_empty()
            && self.message.chars().count() <= 2000
            && self
                .title
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.chars().count() <= 200)
            && self
                .detail
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.chars().count() <= 4000)
            && self
                .source
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.chars().count() <= 80)
            && if project {
                self.uri.as_ref().is_some_and(|s| !s.is_empty())
            } else {
                self.uri.is_none()
            }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentViewProps {
    pub source: Option<Source>,
    pub document_id: Option<String>,
    #[serde(default)]
    pub read_only: bool,
    pub position: Option<Position>,
    pub position_request_id: Option<String>,
    #[serde(default)]
    pub markers: Vec<Marker>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectViewProps {
    pub project_id: Option<String>,
    pub root_uri: String,
    pub tree_title: Option<String>,
    pub file: Option<String>,
    pub position: Option<Position>,
    pub position_request_id: Option<String>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub tree: bool,
}
#[derive(Clone, Debug)]
pub(super) enum Props {
    Document(DocumentViewProps),
    Project(ProjectViewProps),
}
impl Props {
    fn read_only(&self) -> bool {
        match self {
            Self::Document(p) => p.read_only,
            Self::Project(p) => p.read_only,
        }
    }
    fn position(&self) -> Option<&Position> {
        match self {
            Self::Document(p) => p.position.as_ref(),
            Self::Project(p) => p.position.as_ref(),
        }
    }
    fn position_request(&self) -> Option<&str> {
        match self {
            Self::Document(p) => p.position_request_id.as_deref(),
            Self::Project(p) => p.position_request_id.as_deref(),
        }
    }
    fn markers(&self) -> &[Marker] {
        match self {
            Self::Document(p) => &p.markers,
            Self::Project(p) => &p.markers,
        }
    }
    fn valid(&self) -> bool {
        if self
            .position()
            .is_some_and(|p| p.line == 0 || p.column == Some(0))
        {
            return false;
        }
        if self.position_request().is_some_and(str::is_empty) {
            return false;
        }
        match self {
            Self::Document(p) => {
                p.document_id.as_ref().is_none_or(|id| !id.is_empty())
                    && (p.document_id.is_some() || p.source.is_some())
                    && p.markers.len() <= 100
                    && p.markers.iter().all(|m| m.valid(false))
            }
            Self::Project(p) => {
                !p.root_uri.is_empty()
                    && p.project_id.as_ref().is_none_or(|s| !s.is_empty())
                    && p.file.as_ref().is_none_or(|s| !s.is_empty())
                    && p.markers.len() <= 200
                    && p.markers.iter().all(|m| m.valid(true))
            }
        }
    }
    fn identity(&self) -> Value {
        match self {
            Self::Document(p) => json!({"documentId":p.document_id,"source":p.source}),
            Self::Project(p) => {
                json!({"projectId":p.project_id,"rootUri":p.root_uri,"file":p.file,"position":p.position,"positionRequestId":p.position_request_id})
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Main,
    Embedded { id: String, turn: u64 },
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "event",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ViewEvent {
    Changed {
        document_id: String,
        version: u64,
        dirty: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        uri: Option<String>,
    },
    Opened {
        uri: String,
    },
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedState {
    pub view_id: String,
    pub group: String,
    pub document_ids: Vec<String>,
    pub active_document_id: Option<String>,
    pub read_only: bool,
}
pub(super) struct EmbeddedView {
    group: String,
    turn: u64,
    props: Props,
    documents: Vec<String>,
    active: Option<String>,
    positioned: Option<String>,
    apply_position: bool,
    expanded: BTreeSet<String>,
    last_emitted: Option<ViewEvent>,
    events: VecDeque<ViewEvent>,
}
impl EmbeddedView {
    fn state(&self, id: &str) -> EmbeddedState {
        EmbeddedState {
            view_id: id.into(),
            group: self.group.clone(),
            document_ids: self.documents.clone(),
            active_document_id: self.active.clone(),
            read_only: self.props.read_only(),
        }
    }
    fn is_project(&self) -> bool {
        matches!(self.props, Props::Project(_))
    }
}
impl Workbench {
    /// Bind a view under an already authorized original Developer mount. This
    /// local registry never grants cross-workspace or cross-generation access.
    pub fn mount_document_view(
        &mut self,
        id: String,
        group: String,
        props: DocumentViewProps,
    ) -> Result<(), String> {
        self.mount_embedded(id, group, Props::Document(props))
    }
    pub fn mount_project_view(
        &mut self,
        id: String,
        group: String,
        props: ProjectViewProps,
    ) -> Result<(), String> {
        self.mount_embedded(id, group, Props::Project(props))
    }
    fn mount_embedded(&mut self, id: String, group: String, props: Props) -> Result<(), String> {
        self.mutable()?;
        if id.is_empty() || group.is_empty() || !props.valid() || self.embedded.contains_key(&id) {
            return Err("Invalid or duplicate Developer view mount".into());
        }
        self.validate_project_props(&props)?;
        self.view_turn = self
            .view_turn
            .checked_add(1)
            .ok_or("View sequence exhausted")?;
        let turn = self.view_turn;
        let mut view = EmbeddedView {
            group,
            turn,
            props: props.clone(),
            documents: Vec::new(),
            active: None,
            positioned: None,
            apply_position: true,
            expanded: BTreeSet::new(),
            last_emitted: None,
            events: VecDeque::new(),
        };
        if let Props::Project(p) = &props {
            if let Some(project) = &p.project_id {
                self.queue.push_back(Op::Tree {
                    project: project.clone(),
                    path: String::new(),
                });
            }
        }
        self.queue_view_open(&id, turn, &props)?;
        view.positioned = None;
        self.embedded.insert(id, view);
        Ok(())
    }
    fn validate_project_props(&self, props: &Props) -> Result<(), String> {
        if let Props::Project(p) = props {
            if let Some(id) = &p.project_id {
                if self
                    .projects
                    .get(id)
                    .is_none_or(|project| project.root_uri != p.root_uri)
                {
                    return Err("Project editor root does not match the registered project".into());
                }
            }
            if p.file
                .as_ref()
                .is_some_and(|uri| !uri_under_root(&p.root_uri, uri))
            {
                return Err("Requested file is outside the project editor root".into());
            }
        }
        Ok(())
    }
    fn queue_view_open(&mut self, id: &str, turn: u64, props: &Props) -> Result<(), String> {
        let destination = Destination::Embedded {
            id: id.into(),
            turn,
        };
        match props {
            Props::Document(p) => {
                if let Some(doc) = &p.document_id {
                    self.queue.push_back(Op::Read {
                        document: doc.clone(),
                        reason: ReadReason::Embedded(destination),
                    });
                } else if let Some(source) = &p.source {
                    self.queue.push_back(Op::Open {
                        source: source.clone(),
                        reference: false,
                        destination,
                    });
                } else {
                    return Err("Choose a source or an open document".into());
                }
            }
            Props::Project(p) => {
                if let Some(uri) = &p.file {
                    self.queue.push_back(Op::Open {
                        source: Source::File {
                            uri: uri.clone(),
                            project_id: p.project_id.clone(),
                        },
                        reference: false,
                        destination,
                    });
                }
            }
        }
        Ok(())
    }
    pub fn update_document_view(
        &mut self,
        id: &str,
        props: DocumentViewProps,
    ) -> Result<(), String> {
        self.update_embedded(id, Props::Document(props))
    }
    pub fn update_project_view(&mut self, id: &str, props: ProjectViewProps) -> Result<(), String> {
        self.update_embedded(id, Props::Project(props))
    }
    fn update_embedded(&mut self, id: &str, props: Props) -> Result<(), String> {
        self.mutable()?;
        if !props.valid() {
            return Err("Invalid Developer view props".into());
        }
        self.validate_project_props(&props)?;
        let view = self.embedded.get(id).ok_or("Unknown Developer view")?;
        if std::mem::discriminant(&view.props) != std::mem::discriminant(&props) {
            return Err("Cannot change view kind".into());
        }
        let changed = view.props.identity() != props.identity();
        let project_changed = matches!((&view.props,&props),(Props::Project(old),Props::Project(new)) if old.project_id!=new.project_id||old.root_uri!=new.root_uri);
        if changed {
            if project_changed || !view.is_project() {
                if !matches!(self.prepare_view_leave(id), Leave::Allow)
                    && self.documents_for_view(id).iter().any(|doc| {
                        self.documents
                            .get(doc)
                            .is_some_and(|d| d.dirty() || d.review())
                    })
                {
                    return Err("Save or reconcile the old view before replacing its source".into());
                }
            }
            self.view_turn = self
                .view_turn
                .checked_add(1)
                .ok_or("View sequence exhausted")?;
            let turn = self.view_turn;
            if project_changed {
                if let Props::Project(p) = &props {
                    if let Some(project) = &p.project_id {
                        self.queue.push_back(Op::Tree {
                            project: project.clone(),
                            path: String::new(),
                        });
                    }
                }
            }
            self.queue_view_open(id, turn, &props)?;
            let view = self.embedded.get_mut(id).expect("view");
            view.turn = turn;
            view.positioned = None;
            view.apply_position = true;
            view.last_emitted = None;
            if project_changed || !view.is_project() {
                view.documents.clear();
                view.active = None;
                view.expanded.clear();
            }
        }
        self.embedded.get_mut(id).expect("view").props = props;
        Ok(())
    }
    pub(super) fn destination_valid(&self, destination: &Destination) -> bool {
        match destination {
            Destination::Main => true,
            Destination::Embedded { id, turn } => {
                self.embedded.get(id).is_some_and(|v| v.turn == *turn)
            }
        }
    }
    pub(super) fn validate_destination_snapshot(
        &self,
        destination: &Destination,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        if let Destination::Embedded { id, turn } = destination {
            if let Some(view) = self.embedded.get(id).filter(|v| v.turn == *turn) {
                if let Props::Project(p) = &view.props {
                    if !uri_under_root(&p.root_uri, &snapshot.uri)
                        || p.project_id
                            .as_ref()
                            .is_some_and(|id| snapshot.context.project_id.as_ref() != Some(id))
                    {
                        return Err(
                            "Authoritative source is outside the mounted project editor identity"
                                .into(),
                        );
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn bind_destination(&mut self, destination: &Destination, doc: &str) {
        match destination {
            Destination::Main => self.show(doc),
            Destination::Embedded { id, turn } => {
                let Some(view) = self.embedded.get_mut(id).filter(|v| v.turn == *turn) else {
                    return;
                };
                if !view.is_project() {
                    view.documents.clear();
                }
                if !view.documents.iter().any(|id| id == doc) {
                    view.documents.push(doc.into());
                }
                view.active = Some(doc.into());
                view.positioned = None;
                if view.is_project() {
                    if let Some(snapshot) = self.documents.get(doc) {
                        view.events.push_back(ViewEvent::Opened {
                            uri: snapshot.snapshot.uri.clone(),
                        });
                    }
                }
            }
        }
    }
    pub fn embedded_states(&self) -> Vec<EmbeddedState> {
        self.embedded.iter().map(|(id, v)| v.state(id)).collect()
    }
    pub fn take_view_events(&mut self, id: &str) -> Result<Vec<ViewEvent>, String> {
        self.sync_view_events();
        let view = self.embedded.get_mut(id).ok_or("Unknown view")?;
        Ok(view.events.drain(..).collect())
    }
    pub(super) fn sync_view_events(&mut self) {
        for view in self.embedded.values_mut() {
            if let Some(doc) = view.active.as_ref().and_then(|id| self.documents.get(id)) {
                let event = ViewEvent::Changed {
                    document_id: doc.snapshot.document_id.clone(),
                    version: doc.snapshot.version,
                    dirty: doc.dirty(),
                    uri: view.is_project().then(|| doc.snapshot.uri.clone()),
                };
                if view.last_emitted.as_ref() != Some(&event) {
                    view.last_emitted = Some(event.clone());
                    view.events.push_back(event);
                }
            }
        }
    }
    pub fn view_open_file(&mut self, id: &str, uri: &str) -> Result<(), String> {
        self.mutable()?;
        let view = self.embedded.get(id).ok_or("Unknown view")?;
        let Props::Project(props) = &view.props else {
            return Err("Not a project editor".into());
        };
        let project = props.project_id.clone().ok_or("No project registered")?;
        if !self.tree.iter().any(|((p, _), rows)| {
            p == &project && rows.iter().any(|r| r.uri == uri && r.kind == "file")
        }) {
            return Err("Choose a file in the original project tree".into());
        }
        self.view_turn = self
            .view_turn
            .checked_add(1)
            .ok_or("View sequence exhausted")?;
        let destination = Destination::Embedded {
            id: id.into(),
            turn: self.view_turn,
        };
        let view = self.embedded.get_mut(id).expect("view");
        view.turn = self.view_turn;
        view.positioned = None;
        view.apply_position = false;
        self.queue.push_back(Op::Open {
            source: Source::File {
                uri: uri.into(),
                project_id: Some(project),
            },
            reference: false,
            destination,
        });
        Ok(())
    }
    pub fn view_select(&mut self, id: &str, document: &str) -> Result<(), String> {
        self.mutable()?;
        let view = self.embedded.get_mut(id).ok_or("Unknown view")?;
        if !view.documents.iter().any(|d| d == document) {
            return Err("Foreign view tab".into());
        }
        view.active = Some(document.into());
        view.positioned = None;
        view.apply_position = false;
        self.sync_view_events();
        Ok(())
    }
    pub fn view_edit(&mut self, id: &str, text: String) -> Result<(), String> {
        let view = self.embedded.get(id).ok_or("Unknown view")?;
        if view.props.read_only() {
            return Err("Read-only embedded editor".into());
        }
        let document = view.active.clone().ok_or("No embedded document")?;
        self.edit(&document, text)
    }
    pub fn view_save(&mut self, id: &str) -> Result<(), String> {
        let view = self.embedded.get(id).ok_or("Unknown view")?;
        if view.props.read_only() {
            return Err("Read-only embedded editor".into());
        }
        let document = view.active.clone().ok_or("No embedded document")?;
        self.save(&document)
    }
    fn documents_for_view(&self, id: &str) -> Vec<String> {
        self.embedded
            .get(id)
            .map_or_else(Vec::new, |v| v.documents.clone())
    }
    pub(super) fn shown_documents(&self) -> Vec<String> {
        let mut docs = self.tabs.clone();
        for view in self.embedded.values() {
            for doc in &view.documents {
                if !docs.contains(doc) {
                    docs.push(doc.clone());
                }
            }
        }
        docs
    }
    fn group_shown(&self, group: &str, id: &str) -> bool {
        (group == self.scope.mount_id && self.tabs.iter().any(|d| d == id))
            || self
                .embedded
                .values()
                .any(|v| v.group == group && v.documents.iter().any(|d| d == id))
    }
    fn shown_outside_group(&self, group: &str, id: &str) -> bool {
        (group != self.scope.mount_id && self.tabs.iter().any(|d| d == id))
            || self
                .embedded
                .values()
                .any(|v| v.group != group && v.documents.iter().any(|d| d == id))
    }
    pub(super) fn shown_in_embedded(&self, id: &str) -> bool {
        self.embedded
            .values()
            .any(|v| v.documents.iter().any(|d| d == id))
    }
    pub fn prepare_group_leave(&self, group: &str) -> Leave {
        if self.busy()
            || self.prepared.is_some()
            || self.restore_had_error
            || self.documents.iter().any(|(id, d)| {
                (d.dirty() || d.review())
                    && self.group_shown(group, id)
                    && !self.shown_outside_group(group, id)
            })
        {
            Leave::Confirm {
                message: "Save or discard unsaved documents in Developer before closing.".into(),
            }
        } else {
            Leave::Allow
        }
    }
    pub fn prepare_view_leave(&self, id: &str) -> Leave {
        self.embedded.get(id).map_or(
            Leave::Confirm {
                message: "Unknown view".into(),
            },
            |v| self.prepare_group_leave(&v.group),
        )
    }
    /// Idempotent scope-local unmount. Caller must resolve a last-view dirty
    /// guard first; do not discard or cancel writes just because a view closes.
    pub fn unmount_view(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        if !matches!(self.prepare_view_leave(id), Leave::Allow) {
            return Err("Last view requires confirmation or in-flight flush".into());
        }
        self.embedded.remove(id).ok_or("Unknown view")?;
        Ok(())
    }
    pub fn paint_view(&mut self, id: &str, ui: &mut egui::Ui) -> Result<(), String> {
        let blocked =
            self.flow.is_some() || self.prepared.is_some() || self.restoring || self.handoff_busy();
        let view = self.embedded.get(id).ok_or("Unknown Developer view")?;
        let document = view.active.clone();
        let tabs = view.documents.clone();
        let props = view.props.clone();
        let expanded = view.expanded.clone();
        if let Props::Project(p) = &props {
            if p.tree {
                ui.horizontal(|ui| {
                    ui.label(p.tree_title.as_deref().unwrap_or(&p.root_uri));
                    if let Some(project) = &p.project_id {
                        if ui
                            .add_enabled(!blocked, egui::Button::new("Refresh files"))
                            .clicked()
                        {
                            self.queue.push_back(Op::Tree {
                                project: project.clone(),
                                path: String::new(),
                            });
                        }
                    }
                });
                if let Some(project) = &p.project_id {
                    let expanded_keys = expanded
                        .iter()
                        .map(|path| (project.clone(), path.clone()))
                        .collect::<BTreeSet<_>>();
                    let rows = Self::rows_for_tree(&self.tree, &expanded_keys, project);
                    egui::CollapsingHeader::new("Project files")
                        .default_open(true)
                        .show(ui, |ui| {
                            for row in rows {
                                ui.horizontal(|ui| {
                                    ui.add_space(row.path.matches('/').count() as f32 * 10.0);
                                    let directory = row.kind == "directory";
                                    let marker_count = p
                                        .markers
                                        .iter()
                                        .filter(|m| m.uri.as_ref() == Some(&row.uri))
                                        .count();
                                    let label = format!(
                                        "{} {} {}",
                                        if directory {
                                            if expanded.contains(&row.path) {
                                                "▾"
                                            } else {
                                                "▸"
                                            }
                                        } else {
                                            "·"
                                        },
                                        row.path.rsplit('/').next().unwrap_or(&row.path),
                                        if marker_count > 0 {
                                            format!("({marker_count})")
                                        } else {
                                            String::new()
                                        }
                                    );
                                    if ui
                                        .add_enabled(
                                            !blocked && (directory || row.kind == "file"),
                                            egui::Button::new(label),
                                        )
                                        .clicked()
                                    {
                                        if directory {
                                            let v = self.embedded.get_mut(id).expect("view");
                                            if !v.expanded.remove(&row.path) {
                                                v.expanded.insert(row.path.clone());
                                                self.queue.push_back(Op::Tree {
                                                    project: project.clone(),
                                                    path: row.path,
                                                });
                                            }
                                        } else {
                                            let r = self.view_open_file(id, &row.uri);
                                            self.show_error(r);
                                        }
                                    }
                                });
                            }
                        });
                }
            }
            ui.horizontal_wrapped(|ui| {
                for tab in &tabs {
                    if let Some(doc) = self.documents.get(tab) {
                        if ui
                            .selectable_label(
                                document.as_ref() == Some(tab),
                                format!(
                                    "{}{}",
                                    doc.snapshot.name,
                                    if doc.dirty() { " •" } else { "" }
                                ),
                            )
                            .clicked()
                            && !blocked
                        {
                            let r = self.view_select(id, tab);
                            self.show_error(r);
                        }
                    }
                }
            });
        }
        let Some(document) = document else {
            ui.label("No document open");
            return Ok(());
        };
        let doc = self
            .documents
            .get(&document)
            .ok_or("Missing embedded document")?;
        let mut value = doc.text.clone();
        let review = doc.review();
        let read_only = props.read_only() || doc.snapshot.read_only;
        let version = doc.snapshot.version;
        let uri = doc.snapshot.uri.clone();
        let name = doc.snapshot.name.clone();
        ui.horizontal(|ui| {
            ui.label(format!("{} · v{version}", name));
            if read_only {
                ui.label("Read only");
            }
            if review {
                ui.colored_label(egui::Color32::YELLOW, "Review in Developer workbench");
            }
            if ui
                .add_enabled(!blocked && !read_only && !review, egui::Button::new("Save"))
                .clicked()
            {
                let r = self.view_save(id);
                self.show_error(r);
            }
        });
        self.language_toolbar(&document, ui, !blocked && !read_only && !review);
        if let Some(current) = self.documents.get(&document) {
            value = current.text.clone();
        }
        for marker in props
            .markers()
            .iter()
            .filter(|m| m.uri.as_ref().is_none_or(|value| value == &uri))
        {
            let tone = match marker.severity.as_str() {
                "error" => egui::Color32::LIGHT_RED,
                "warning" => egui::Color32::YELLOW,
                _ => egui::Color32::LIGHT_BLUE,
            };
            ui.colored_label(
                tone,
                format!(
                    "Line {}: {}{}",
                    marker.line,
                    marker
                        .title
                        .as_ref()
                        .map_or(String::new(), |t| format!("{t}: ")),
                    marker.message
                ),
            );
            if let Some(detail) = &marker.detail {
                ui.weak(detail);
            }
        }
        let widget = ui.make_persistent_id(("developer-embedded", id, &document));
        let pending_position = props.position().and_then(|p| {
            let key = props.position_request().unwrap_or("initial").to_owned();
            let view = self.embedded.get_mut(id)?;
            if !view.apply_position {
                return None;
            }
            if view.positioned.as_ref() == Some(&key) {
                None
            } else {
                view.positioned = Some(key);
                Some(p.clone())
            }
        });
        if let Some(position) = pending_position {
            let index = char_index_for_position(&value, &position);
            let mut state = egui::TextEdit::load_state(ui.ctx(), widget).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(index),
                )));
            state.store(ui.ctx(), widget);
            ui.memory_mut(|m| m.request_focus(widget));
        }
        let save_shortcut = ui.memory(|m| m.has_focus(widget))
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        egui::ScrollArea::vertical()
            .id_salt(("developer-embedded-scroll", id))
            .show(ui, |ui| {
                let output = egui::TextEdit::multiline(&mut value)
                    .code_editor()
                    .id(widget)
                    .desired_rows(14)
                    .desired_width(f32::INFINITY)
                    .interactive(!blocked && !read_only && !review)
                    .show(ui);
                if let Some(cursor) = output.cursor_range {
                    self.language_cursor(&document, cursor.primary.index.into());
                }
                if output.response.changed() {
                    let r = self.view_edit(id, value.clone());
                    self.show_error(r);
                }
            });
        if save_shortcut && !blocked && !read_only && !review {
            let r = self.view_save(id);
            self.show_error(r);
        }
        self.sync_view_events();
        Ok(())
    }
}
/// Position columns are 1-based UTF-16 units (the existing contract), while
/// egui positions are Unicode scalar indices. Clamp off-line and split-pair
/// positions without corrupting Unicode text.
pub fn char_index_for_position(text: &str, position: &Position) -> usize {
    let mut index = 0;
    let mut lines = text.split_inclusive('\n');
    for _ in 1..position.line.max(1) {
        let Some(line) = lines.next() else {
            return text.chars().count();
        };
        index += line.chars().count();
    }
    let Some(line) = lines.next() else {
        return text.chars().count();
    };
    let max = position.column.unwrap_or(1).saturating_sub(1);
    let mut offset = 0;
    for c in line.chars() {
        if c == '\n' || c == '\r' || offset + c.len_utf16() > max {
            break;
        }
        offset += c.len_utf16();
        index += 1;
    }
    index
}

fn uri_under_root(root: &str, uri: &str) -> bool {
    let root = root.trim_end_matches('/');
    if !root.starts_with("file:") || !uri.starts_with("file:") {
        return false;
    }
    let Some(path) = uri.strip_prefix(root).and_then(|p| p.strip_prefix('/')) else {
        return false;
    };
    if path.is_empty() || path.contains('?') || path.contains('#') {
        return false;
    }
    for segment in path.split('/') {
        let mut bytes = Vec::new();
        let raw = segment.as_bytes();
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'%' {
                if i + 2 >= raw.len() {
                    return false;
                }
                let Ok(hex) = std::str::from_utf8(&raw[i + 1..i + 3]) else {
                    return false;
                };
                let Ok(byte) = u8::from_str_radix(hex, 16) else {
                    return false;
                };
                bytes.push(byte);
                i += 3;
            } else {
                bytes.push(raw[i]);
                i += 1;
            }
        }
        if bytes.is_empty()
            || bytes == b"."
            || bytes == b".."
            || bytes.iter().any(|b| matches!(*b, b'/' | b'\\' | 0))
        {
            return false;
        }
    }
    true
}
