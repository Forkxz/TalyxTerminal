//! Native Developer portal, template/package, project and module actions.
//! Original backend owns all filesystem/contract generation. The Shell owns
//! Platform module lifecycle and native IDE handoff, not an independent host.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalTemplate {
    pub provider: String,
    pub module_id: String,
    pub support_id: String,
    pub template_id: String,
    pub title: String,
    pub help: String,
    pub category: String,
    pub icon: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalEntry {
    pub provider: String,
    pub module_id: String,
    pub support_id: String,
    pub entry_id: String,
    pub title: String,
    pub help: String,
    pub category: String,
    pub icon: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeState {
    pub enabled: bool,
    pub state: String,
    pub problem: Option<String>,
    pub source: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalProject {
    pub project_id: Option<String>,
    pub name: String,
    pub root: String,
    pub root_uri: String,
    pub status: String,
    pub last_opened: Option<String>,
    pub module_id: Option<String>,
    pub module_name: Option<String>,
    pub module_version: Option<String>,
    pub installed_in_modules_dir: bool,
    pub runtime: Option<RuntimeState>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalModule {
    pub module_id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub state: String,
    pub problem: Option<String>,
    pub source_type: Option<String>,
    pub repo: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalData {
    pub templates: Vec<PortalTemplate>,
    pub entries: Vec<PortalEntry>,
    pub projects: Vec<LocalProject>,
    pub external_modules: Vec<ExternalModule>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HelpItem {
    pub support: String,
    pub name: String,
    pub source: Source,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub id: String,
    pub name: String,
    pub directory: String,
    pub installed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectModule {
    pub module: Option<ModuleInfo>,
    pub runtime: Option<RuntimeState>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedModule {
    pub module_id: String,
    pub name: String,
    pub project_id: String,
    pub root_uri: String,
    pub directory: String,
    pub open_file: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackageFile {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageReceipt {
    pub module_id: String,
    pub name: String,
    pub version: String,
    pub file: PackageFile,
    pub files_count: u64,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenTarget {
    pub module: String,
    pub panel_type: String,
    pub object_id: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleOperation {
    Use,
    Reload,
    Enable,
    Disable,
    Uninstall,
    Logs,
    OpenVsCode,
    DebugVsCode,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum HandoffKind {
    OpenTarget {
        target: OpenTarget,
    },
    Install {
        project_id: String,
        module_id: String,
        directory: String,
    },
    Reload {
        project_id: String,
        module_id: String,
        directory: String,
        installed_in_modules_dir: bool,
        runtime_source: String,
    },
    Enable {
        module_id: String,
    },
    Disable {
        module_id: String,
    },
    Uninstall {
        module_id: String,
    },
    Logs {
        module_id: String,
    },
    ReferenceDefinitions,
    ReferenceCatalog {
        cursor: u64,
    },
    ReferenceGuide {
        module: String,
        topic: Option<String>,
        cursor: u64,
    },
    Ide {
        project_id: String,
        route: Endpoint,
    },
}
impl HandoffKind {
    /// Exact original user-authorized read action. Other operations are not
    /// implemented here and must use the Shell's existing authority.
    pub fn read_action(&self) -> Option<Endpoint> {
        let (name, input) = match self {
            Self::Logs { module_id } => (
                "platform.modules.logs",
                json!({"id":module_id,"tail":LOG_TAIL,"maxChars":LOG_CHARS}),
            ),
            Self::ReferenceDefinitions => ("platform.modules.definitions", json!({})),
            Self::ReferenceCatalog { cursor } => ("platform.ai.catalog", json!({"cursor":cursor})),
            Self::ReferenceGuide {
                module,
                topic,
                cursor,
            } => (
                "platform.ai.guide",
                json!({"module":module,"topic":topic,"cursor":cursor}),
            ),
            _ => return None,
        };
        Some(Endpoint::Action {
            name: name.into(),
            input,
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Handoff {
    pub scope: Scope,
    pub id: u64,
    pub operation: HandoffKind,
}
#[derive(Default)]
pub(super) struct Portal {
    data: Option<PortalData>,
    pub(super) help: Vec<HelpItem>,
    help_cursor: Option<String>,
    status: BTreeMap<String, ProjectModule>,
    created: Option<CreatedModule>,
    packaged: Option<PackageReceipt>,
    pending: Option<(Handoff, Option<String>, bool)>,
    next_handoff: u64,
    name_input: String,
    author_input: String,
    template: Option<(String, String)>,
    output_input: String,
    show_portal: bool,
    pub(super) show_help: bool,
    show_module: bool,
    confirmation: Option<(String, ModuleOperation)>,
    forget_dialog: Option<String>,
    pub(super) references: crate::reference::References,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalState {
    pub data: Option<PortalData>,
    pub help: Vec<HelpItem>,
    pub help_has_more: bool,
    pub status: BTreeMap<String, ProjectModule>,
    pub created: Option<CreatedModule>,
    pub packaged: Option<PackageReceipt>,
    pub pending_handoff: Option<Handoff>,
    pub references: ReferenceState,
}
#[derive(Clone, Debug)]
pub(super) enum PortalOp {
    Read,
    Help(Option<String>),
    ReferenceSupports,
    ReferenceSource {
        title: String,
        source: Source,
    },
    Entry(PortalEntry),
    Create {
        provider: String,
        template: String,
        name: String,
        id: String,
        author: Option<String>,
    },
    Package {
        project: String,
        module_id: String,
        output: Option<String>,
    },
    Status(String),
    Forget {
        project: String,
        root_uri: String,
        root_identity: String,
    },
}
impl PortalOp {
    pub(super) fn endpoint(&self) -> Endpoint {
        match self {
            Self::Read => action("portal.read", json!({})),
            Self::Help(cursor) => action("help", json!({"cursor":cursor,"limit":50})),
            Self::ReferenceSupports => route("GET", "/help".into(), None),
            Self::ReferenceSource { source, .. } => action(
                "documents.read_source",
                json!({"source":source,"full":true}),
            ),
            Self::Entry(entry) => action(
                "entries.open",
                json!({"moduleId":entry.module_id,"supportId":entry.support_id,"entryId":entry.entry_id}),
            ),
            Self::Create {
                provider,
                template,
                name,
                id,
                author,
            } => action(
                "projects.create_module",
                json!({"name":name,"moduleId":id,"templateProvider":provider,"templateId":template,"author":author}),
            ),
            Self::Package {
                project, output, ..
            } => action(
                "projects.package_module",
                json!({"projectId":project,"outputPath":output}),
            ),
            Self::Status(project) => action("projects.module_status", json!({"projectId":project})),
            Self::Forget {
                project,
                root_uri,
                root_identity,
            } => action(
                "projects.remove",
                json!({"projectId":project,"mode":"forget","expectedRootUri":root_uri,"rootIdentity":root_identity}),
            ),
        }
    }
}
pub fn module_identifier(name: &str) -> String {
    let mut out = String::new();
    let mut separator = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if out.is_empty() && !c.is_ascii_lowercase() {
                continue;
            }
            if separator && !out.is_empty() {
                out.push('_');
            }
            separator = false;
            out.push(c);
            if out.len() >= 64 {
                break;
            }
        } else {
            separator = true;
        }
    }
    out.truncate(64);
    out
}
fn module_id_valid(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}
fn relative_uri(root: &str, path: &str) -> Result<String, String> {
    if !root.starts_with("file:") {
        return Err("Invalid created project URI".into());
    }
    let parts = path
        .split('/')
        .map(|p| {
            if p.is_empty() || matches!(p, "." | "..") || p.contains(['\\', ':', '\0']) {
                Err("Invalid module entry path".to_string())
            } else {
                Ok(segment(p))
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(format!(
        "{}/{}",
        root.trim_end_matches('/'),
        parts.join("/")
    ))
}
impl Workbench {
    pub fn portal_state(&self) -> PortalState {
        PortalState {
            data: self.portal.data.clone(),
            help: self.portal.help.clone(),
            help_has_more: self.portal.help_cursor.is_some(),
            status: self.portal.status.clone(),
            created: self.portal.created.clone(),
            packaged: self.portal.packaged.clone(),
            pending_handoff: self.portal.pending.as_ref().map(|(h, _, _)| h.clone()),
            references: self.reference_state(),
        }
    }
    pub(super) fn handoff_busy(&self) -> bool {
        self.portal.pending.is_some()
    }
    pub fn refresh_portal(&mut self) -> Result<(), String> {
        self.mutable()?;
        self.queue.push_back(Op::Portal(PortalOp::Read));
        Ok(())
    }
    pub fn refresh_help(&mut self) -> Result<(), String> {
        self.mutable()?;
        self.queue.push_back(Op::Portal(PortalOp::Help(None)));
        Ok(())
    }
    pub fn more_help(&mut self) -> Result<(), String> {
        self.mutable()?;
        let cursor = self
            .portal
            .help_cursor
            .clone()
            .ok_or("No further help page")?;
        self.queue
            .push_back(Op::Portal(PortalOp::Help(Some(cursor))));
        Ok(())
    }
    pub fn open_help(&mut self, index: usize) -> Result<(), String> {
        let source = self
            .portal
            .help
            .get(index)
            .ok_or("Choose a known reference")?
            .source
            .clone();
        self.open_source(source, true)
    }
    pub fn open_portal_entry(&mut self, provider: &str, entry_id: &str) -> Result<(), String> {
        self.mutable()?;
        let entry = self
            .portal
            .data
            .as_ref()
            .and_then(|p| {
                p.entries
                    .iter()
                    .find(|v| v.provider == provider && v.entry_id == entry_id)
            })
            .ok_or("Choose an enabled declared creation entry")?
            .clone();
        self.queue.push_back(Op::Portal(PortalOp::Entry(entry)));
        Ok(())
    }
    pub fn open_portal_project(&mut self, root: &str) -> Result<(), String> {
        self.mutable()?;
        let p = self
            .portal
            .data
            .as_ref()
            .and_then(|p| p.projects.iter().find(|v| v.root == root))
            .ok_or("Choose a current portal project")?
            .clone();
        if let Some(id) = p.project_id {
            self.activate_project(&id)
        } else {
            self.open_project(p.root)
        }
    }
    pub fn create_module(
        &mut self,
        provider: &str,
        template: &str,
        name: String,
        id: Option<String>,
        author: Option<String>,
        confirmed: bool,
    ) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.busy() {
            return Err("Confirm the selected module template and name".into());
        }
        if !self.portal.data.as_ref().is_some_and(|p| {
            p.templates
                .iter()
                .any(|v| v.provider == provider && v.template_id == template)
        }) {
            return Err("Choose a currently available module template".into());
        }
        let name = name.trim().to_owned();
        let id = id.unwrap_or_else(|| module_identifier(&name));
        if name.is_empty()
            || name.chars().count() > 80
            || !module_id_valid(&id)
            || author
                .as_ref()
                .is_some_and(|a| a.trim().is_empty() || a.chars().count() > 80)
        {
            return Err("Invalid module name, id or author".into());
        }
        self.queue.push_back(Op::Portal(PortalOp::Create {
            provider: provider.into(),
            template: template.into(),
            name,
            id,
            author,
        }));
        Ok(())
    }
    fn project_clean(&self, project: &str) -> bool {
        !self.documents.values().any(|d| {
            d.snapshot.context.project_id.as_deref() == Some(project) && (d.dirty() || d.review())
        })
    }
    pub fn save_project(&mut self, project: &str) -> Result<(), String> {
        if !self.projects.contains_key(project) {
            return Err("Unknown project".into());
        }
        let docs = self
            .documents
            .iter()
            .filter(|(_, d)| d.snapshot.context.project_id.as_deref() == Some(project) && d.dirty())
            .map(|(id, _)| id.clone())
            .collect();
        self.start_flow(docs, None, None)
    }
    pub fn module_status(&mut self, project: &str) -> Result<(), String> {
        self.mutable()?;
        if !self.projects.contains_key(project) {
            return Err("Unknown project".into());
        }
        self.queue
            .push_back(Op::Portal(PortalOp::Status(project.into())));
        Ok(())
    }
    pub fn package_module(
        &mut self,
        project: &str,
        output: Option<String>,
        confirmed: bool,
    ) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.busy() || !self.project_clean(project) {
            return Err("Save and confirm the module before packaging".into());
        }
        let m = self
            .portal
            .status
            .get(project)
            .and_then(|s| s.module.as_ref())
            .ok_or("Refresh the registered module status first")?;
        if output
            .as_ref()
            .is_some_and(|p| p.is_empty() || p.chars().count() > 1000)
        {
            return Err("Invalid optional package destination".into());
        }
        self.queue.push_back(Op::Portal(PortalOp::Package {
            project: project.into(),
            module_id: m.id.clone(),
            output,
        }));
        Ok(())
    }
    pub fn forget_project(&mut self, project: &str, confirmed: bool) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.busy() || !self.project_clean(project) {
            return Err("Save and explicitly confirm removing this project listing".into());
        }
        if self.shown_documents().iter().any(|id| {
            self.documents
                .get(id)
                .is_some_and(|d| d.snapshot.context.project_id.as_deref() == Some(project))
                && self.shown_in_embedded(id)
        }) {
            return Err("Close embedded project views first".into());
        }
        let p = self.projects.get(project).ok_or("Unknown project")?;
        if p.read_only || p.status == "reference" {
            return Err("Cannot remove a reference project".into());
        }
        self.queue.push_back(Op::Portal(PortalOp::Forget {
            project: project.into(),
            root_uri: p.root_uri.clone(),
            root_identity: p.root_identity.clone(),
        }));
        Ok(())
    }
    pub(super) fn issue_handoff(
        &mut self,
        operation: HandoffKind,
        project: Option<String>,
    ) -> Result<(), String> {
        if self.portal.pending.is_some() {
            return Err("Platform operation already in progress".into());
        }
        self.portal.next_handoff = self
            .portal
            .next_handoff
            .checked_add(1)
            .ok_or("Platform operation id exhausted")?;
        self.portal.pending = Some((
            Handoff {
                scope: self.scope.clone(),
                id: self.portal.next_handoff,
                operation,
            },
            project,
            false,
        ));
        Ok(())
    }
    /// A user action in the native Developer UI; common Host operations go
    /// through Shell's original authority. No process or module runs here.
    pub fn request_module_operation(
        &mut self,
        project: &str,
        operation: ModuleOperation,
        confirmed: bool,
    ) -> Result<(), String> {
        self.mutable()?;
        if !confirmed || self.busy() {
            return Err("Confirm the original project operation after pending work settles".into());
        }
        let p = self
            .projects
            .get(project)
            .ok_or("Unknown registered project")?;
        if p.read_only || p.status != "available" {
            return Err("Project is unavailable or read-only".into());
        }
        if matches!(
            operation,
            ModuleOperation::OpenVsCode | ModuleOperation::DebugVsCode
        ) {
            let debug = operation == ModuleOperation::DebugVsCode;
            if debug
                && !self
                    .portal
                    .status
                    .get(project)
                    .and_then(|s| s.runtime.as_ref())
                    .is_some_and(|r| r.state == "ready" && r.enabled)
            {
                return Err("Refresh a running module before requesting IDE debug".into());
            }
            return self.issue_handoff(
                HandoffKind::Ide {
                    project_id: project.into(),
                    route: route(
                        "POST",
                        format!(
                            "/projects/{}/{}",
                            segment(project),
                            if debug { "debug" } else { "vscode" }
                        ),
                        None,
                    ),
                },
                Some(project.into()),
            );
        }
        let status = self
            .portal
            .status
            .get(project)
            .ok_or("Refresh original module status")?;
        let m = status
            .module
            .as_ref()
            .ok_or("No module manifest in this project")?;
        let runtime = status.runtime.as_ref();
        if matches!(
            operation,
            ModuleOperation::Use | ModuleOperation::Reload | ModuleOperation::Uninstall
        ) && !self.project_clean(project)
        {
            return Err("Save project files before changing its runtime".into());
        }
        let intent = match operation {
            ModuleOperation::Use if runtime.is_none() => HandoffKind::Install {
                project_id: project.into(),
                module_id: m.id.clone(),
                directory: m.directory.clone(),
            },
            ModuleOperation::Reload if runtime.is_some_and(|r| r.enabled) => HandoffKind::Reload {
                project_id: project.into(),
                module_id: m.id.clone(),
                directory: m.directory.clone(),
                installed_in_modules_dir: m.installed,
                runtime_source: runtime.expect("guard").source.clone(),
            },
            ModuleOperation::Enable if runtime.is_some_and(|r| !r.enabled) => HandoffKind::Enable {
                module_id: m.id.clone(),
            },
            ModuleOperation::Disable if runtime.is_some_and(|r| r.enabled) => {
                HandoffKind::Disable {
                    module_id: m.id.clone(),
                }
            }
            ModuleOperation::Uninstall if runtime.is_some_and(|r| r.source == "installed") => {
                HandoffKind::Uninstall {
                    module_id: m.id.clone(),
                }
            }
            ModuleOperation::Logs if runtime.is_some() => HandoffKind::Logs {
                module_id: m.id.clone(),
            },
            _ => return Err("The operation does not match the current module status".into()),
        };
        self.issue_handoff(intent, Some(project.into()))
    }
    pub fn take_handoff(&mut self) -> Option<Handoff> {
        let (h, _, taken) = self.portal.pending.as_mut()?;
        if *taken {
            return None;
        }
        *taken = true;
        Some(h.clone())
    }
    pub fn complete_handoff(&mut self, scope: &Scope, id: u64, outcome: Outcome) -> bool {
        if scope != &self.scope
            || !self
                .portal
                .pending
                .as_ref()
                .is_some_and(|(h, _, taken)| h.id == id && *taken)
        {
            return false;
        }
        let (handoff, project, _) = self.portal.pending.take().expect("checked");
        let read_only = handoff.operation.read_action().is_some();
        match outcome {
            Outcome::Ok { value } => {
                if read_only {
                    if let Err(error) = self.apply_read_handoff(&handoff.operation, value, project)
                    {
                        self.error(error);
                    }
                    return true;
                }
                if let Some(project) = project {
                    self.queue.push_back(Op::Portal(PortalOp::Status(project)));
                }
                self.queue.push_back(Op::Portal(PortalOp::Read));
            }
            Outcome::Error { error } => {
                if error.outcome_unknown && !read_only {
                    if let Some(project) = project {
                        self.portal.status.remove(&project);
                    }
                }
                self.error(format!("{}: {}", error.code, error.message));
            }
        }
        true
    }
    pub(super) fn apply_portal(&mut self, op: &PortalOp, value: Value) -> Result<(), String> {
        match op {
            PortalOp::Read => {
                let data: PortalData = deserialize(value)?;
                if data
                    .templates
                    .iter()
                    .any(|a| a.provider.is_empty() || a.template_id.is_empty())
                    || data.entries.iter().any(|a| {
                        a.module_id.is_empty() || a.support_id.is_empty() || a.entry_id.is_empty()
                    })
                {
                    return Err("Invalid Developer portal declarations".into());
                }
                self.portal.data = Some(data);
            }
            PortalOp::Help(cursor) => {
                let rows: Vec<HelpItem> = deserialize(
                    value
                        .get("entries")
                        .cloned()
                        .ok_or("Missing help entries")?,
                )?;
                let next: Option<String> =
                    deserialize(value.get("nextCursor").cloned().unwrap_or(Value::Null))?;
                if next.is_some() && next == *cursor {
                    return Err("Repeated help cursor".into());
                }
                if cursor.is_none() {
                    self.portal.help.clear();
                }
                self.portal.help.extend(rows);
                self.portal.help_cursor = next;
            }
            PortalOp::ReferenceSupports => self.apply_reference_supports(value)?,
            PortalOp::ReferenceSource { title, source } => {
                self.apply_reference_source(title, source, value)?
            }
            PortalOp::Entry(_) => {
                if let Some(target) = value.get("openTarget").filter(|v| !v.is_null()) {
                    let target: OpenTarget = deserialize(target.clone())?;
                    if target.module.is_empty()
                        || target.panel_type.is_empty()
                        || target.object_id.is_empty()
                    {
                        return Err("Invalid original open target".into());
                    }
                    if target.module == "developer"
                        && target.panel_type == "main"
                        && self.accept_target(&target.object_id)?
                    {
                    } else {
                        self.issue_handoff(HandoffKind::OpenTarget { target }, None)?;
                    }
                } else if let Some(source) = value.get("documentSource").filter(|v| !v.is_null()) {
                    self.open_source(deserialize(source.clone())?, false)?;
                } else {
                    return Err("Original creation entry did not return a target".into());
                }
            }
            PortalOp::Create { id, .. } => {
                let created: CreatedModule = deserialize(value)?;
                if created.module_id != *id
                    || created.project_id.is_empty()
                    || created.directory.is_empty()
                {
                    return Err("Wrong newly created module identity".into());
                }
                let uri = relative_uri(&created.root_uri, &created.open_file)?;
                self.portal.created = Some(created.clone());
                self.queue.push_back(Op::Projects);
                self.queue.push_back(Op::Open {
                    source: Source::File {
                        uri,
                        project_id: Some(created.project_id.clone()),
                    },
                    reference: false,
                    destination: Destination::Main,
                });
                self.queue.push_back(Op::Portal(PortalOp::Read));
                self.queue
                    .push_back(Op::Portal(PortalOp::Status(created.project_id)));
            }
            PortalOp::Package { module_id, .. } => {
                let pkg: PackageReceipt = deserialize(value)?;
                if pkg.module_id != *module_id
                    || pkg.file.path.is_empty()
                    || pkg.file.bytes == 0
                    || pkg.files_count == 0
                    || pkg.file.sha256.len() != 64
                    || !pkg.file.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                {
                    return Err("Invalid package receipt".into());
                }
                self.portal.packaged = Some(pkg);
            }
            PortalOp::Status(project) => {
                let status: ProjectModule = deserialize(value)?;
                if status.module.as_ref().is_some_and(|m| {
                    !module_id_valid(&m.id)
                        || m.directory.is_empty()
                        || self
                            .projects
                            .get(project)
                            .is_some_and(|p| !p.root.is_empty() && p.root != m.directory)
                }) {
                    return Err("Invalid original module status".into());
                }
                self.portal.status.insert(project.clone(), status);
            }
            PortalOp::Forget { project, .. } => {
                if value.get("projectId").and_then(Value::as_str) != Some(project)
                    || value.get("mode").and_then(Value::as_str) != Some("forget")
                    || value.get("removed").and_then(Value::as_bool) != Some(true)
                {
                    return Err("Incorrect project removal receipt".into());
                }
                let docs = self
                    .tabs
                    .iter()
                    .filter(|id| {
                        self.documents.get(*id).is_some_and(|d| {
                            d.snapshot.context.project_id.as_deref() == Some(project)
                        })
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                for doc in docs {
                    self.close_tab(&doc);
                }
                self.projects.remove(project);
                self.portal.status.remove(project);
                if self.active_project.as_deref() == Some(project) {
                    self.active_project = None;
                }
                self.queue.push_back(Op::Projects);
                self.queue.push_back(Op::Portal(PortalOp::Read));
            }
        }
        Ok(())
    }
    pub(super) fn paint_portal(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy() || self.prepared.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Module portal"))
                .clicked()
            {
                self.portal.show_portal = !self.portal.show_portal;
                if self.portal.show_portal {
                    let r = self.refresh_portal();
                    self.show_error(r);
                }
            }
            if ui
                .add_enabled(!busy, egui::Button::new("SDK help"))
                .clicked()
            {
                self.portal.show_help = !self.portal.show_help;
                if self.portal.show_help {
                    let r = self.refresh_help();
                    self.show_error(r);
                }
            }
            if let Some(project) = self.active_project.clone() {
                if ui
                    .add_enabled(!busy, egui::Button::new("Module tools"))
                    .clicked()
                {
                    self.portal.show_module = !self.portal.show_module;
                    if self.portal.show_module {
                        let r = self.module_status(&project);
                        self.show_error(r);
                    }
                }
            }
        });
        if self.portal.show_portal {
            egui::CollapsingHeader::new("New TALYX module / local projects")
                .default_open(true)
                .show(ui, |ui| {
                    if let Some(portal) = self.portal.data.clone() {
                        ui.horizontal_wrapped(|ui| {
                            for template in &portal.templates {
                                if ui
                                    .selectable_label(
                                        self.portal.template.as_ref()
                                            == Some(&(
                                                template.provider.clone(),
                                                template.template_id.clone(),
                                            )),
                                        &template.title,
                                    )
                                    .on_hover_text(&template.help)
                                    .clicked()
                                {
                                    self.portal.template = Some((
                                        template.provider.clone(),
                                        template.template_id.clone(),
                                    ));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.portal.name_input);
                            ui.weak(format!(
                                "id: {}",
                                module_identifier(&self.portal.name_input)
                            ));
                            if ui
                                .add_enabled(
                                    !busy
                                        && self.portal.template.is_some()
                                        && !self.portal.name_input.trim().is_empty(),
                                    egui::Button::new("Create selected template"),
                                )
                                .clicked()
                            {
                                let (provider, template) = self.portal.template.clone().unwrap();
                                let author = (!self.portal.author_input.trim().is_empty())
                                    .then(|| self.portal.author_input.trim().to_owned());
                                let r = self.create_module(
                                    &provider,
                                    &template,
                                    self.portal.name_input.clone(),
                                    None,
                                    author,
                                    true,
                                );
                                self.show_error(r);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Author (optional)");
                            ui.text_edit_singleline(&mut self.portal.author_input);
                        });
                        for entry in &portal.entries {
                            if ui
                                .add_enabled(!busy, egui::Button::new(&entry.title))
                                .on_hover_text(&entry.help)
                                .clicked()
                            {
                                let r = self.open_portal_entry(&entry.provider, &entry.entry_id);
                                self.show_error(r);
                            }
                        }
                        egui::CollapsingHeader::new("Local module projects").show(ui, |ui| {
                            for p in &portal.projects {
                                if ui
                                    .add_enabled(
                                        !busy,
                                        egui::Button::new(format!("{} · {}", p.name, p.status)),
                                    )
                                    .on_hover_text(&p.root)
                                    .clicked()
                                {
                                    let r = self.open_portal_project(&p.root);
                                    self.show_error(r);
                                }
                            }
                        });
                        egui::CollapsingHeader::new("Installed external modules").show(ui, |ui| {
                            for p in &portal.external_modules {
                                ui.label(format!("{} · {} · {}", p.name, p.version, p.state));
                            }
                        });
                    } else {
                        ui.weak("Loading original module portal");
                    }
                });
        }
        if self.portal.show_help {
            egui::CollapsingHeader::new("SDK and development documentation")
                .default_open(true)
                .show(ui, |ui| {
                    for (index, entry) in self.portal.help.clone().iter().enumerate() {
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(format!("{} · {}", entry.support, entry.name)),
                            )
                            .clicked()
                        {
                            let r = self.view_help(index);
                            self.show_error(r);
                        }
                    }
                    if ui
                        .add_enabled(
                            !busy && self.portal.help_cursor.is_some(),
                            egui::Button::new("More"),
                        )
                        .clicked()
                    {
                        let r = self.more_help();
                        self.show_error(r);
                    }
                });
        }
        if self.portal.show_module {
            if let Some(project) = self.active_project.clone() {
                egui::CollapsingHeader::new("Current project / module")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(!busy, egui::Button::new("Save project"))
                                .clicked()
                            {
                                let r = self.save_project(&project);
                                self.show_error(r);
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Open in VS Code"))
                                .clicked()
                            {
                                self.portal.confirmation =
                                    Some((project.clone(), ModuleOperation::OpenVsCode));
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Remove project listing…"))
                                .clicked()
                            {
                                self.portal.forget_dialog = Some(project.clone());
                            }
                        });
                        if let Some(status) = self.portal.status.get(&project).cloned() {
                            if let Some(m) = status.module {
                                ui.label(format!("{} ({})", m.name, m.id));
                                ui.horizontal_wrapped(|ui| {
                                    let runtime = status.runtime.as_ref();
                                    let next = if runtime.is_none() {
                                        ModuleOperation::Use
                                    } else if runtime.is_some_and(|r| r.enabled) {
                                        ModuleOperation::Reload
                                    } else {
                                        ModuleOperation::Enable
                                    };
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new(format!("{next:?} in TALYX")),
                                        )
                                        .clicked()
                                    {
                                        self.portal.confirmation = Some((project.clone(), next));
                                    }
                                    if runtime.is_some() {
                                        if ui
                                            .add_enabled(!busy, egui::Button::new("Logs"))
                                            .clicked()
                                        {
                                            let r = self.request_module_operation(
                                                &project,
                                                ModuleOperation::Logs,
                                                true,
                                            );
                                            self.show_error(r);
                                        }
                                        if ui
                                            .add_enabled(
                                                !busy && runtime.is_some_and(|r| r.enabled),
                                                egui::Button::new("Disable"),
                                            )
                                            .clicked()
                                        {
                                            self.portal.confirmation =
                                                Some((project.clone(), ModuleOperation::Disable));
                                        }
                                        if ui
                                            .add_enabled(
                                                !busy
                                                    && runtime
                                                        .is_some_and(|r| r.source == "installed"),
                                                egui::Button::new("Uninstall…"),
                                            )
                                            .clicked()
                                        {
                                            self.portal.confirmation =
                                                Some((project.clone(), ModuleOperation::Uninstall));
                                        }
                                        if ui
                                            .add_enabled(
                                                !busy
                                                    && runtime.is_some_and(|r| {
                                                        r.enabled && r.state == "ready"
                                                    }),
                                                egui::Button::new("Debug in VS Code"),
                                            )
                                            .clicked()
                                        {
                                            self.portal.confirmation = Some((
                                                project.clone(),
                                                ModuleOperation::DebugVsCode,
                                            ));
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.portal.output_input)
                                            .hint_text("Optional ZIP destination"),
                                    );
                                    if ui
                                        .add_enabled(!busy, egui::Button::new("Package ZIP"))
                                        .clicked()
                                    {
                                        let output = (!self.portal.output_input.trim().is_empty())
                                            .then(|| self.portal.output_input.clone());
                                        let r = self.package_module(&project, output, true);
                                        self.show_error(r);
                                    }
                                });
                                if let Some(receipt) = &self.portal.packaged {
                                    ui.label(format!(
                                        "Packaged {} files · {} bytes",
                                        receipt.files_count, receipt.file.bytes
                                    ));
                                    ui.monospace(&receipt.file.path);
                                }
                            }
                        }
                    });
            }
        }
        if let Some((project, operation)) = self.portal.confirmation.clone() {
            egui::Window::new("Confirm original project operation")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(format!(
                        "{operation:?} through the original Host for the selected project?"
                    ));
                    if ui.button("Confirm").clicked() {
                        let r = self.request_module_operation(&project, operation, true);
                        self.show_error(r);
                        self.portal.confirmation = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.portal.confirmation = None;
                    }
                });
        }
        if let Some(project) = self.portal.forget_dialog.clone() {
            egui::Window::new("Remove project listing")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(
                        "Remove from Developer's list only. The project folder and files are kept.",
                    );
                    if ui.button("Remove listing").clicked() {
                        let r = self.forget_project(&project, true);
                        self.show_error(r);
                        self.portal.forget_dialog = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.portal.forget_dialog = None;
                    }
                });
        }
    }
}
