use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The embedding Shell must establish this identity from its authorized context.
/// This is a correlation key, never an authentication credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub workspace_id: String,
    pub panel_id: String,
    pub generation: u64,
}
impl Scope {
    pub fn valid(&self) -> bool {
        !self.workspace_id.is_empty() && !self.panel_id.is_empty() && self.generation > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Signal,
    Allocation,
    Strategy,
    Notebook,
}
impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Signal,
        Self::Allocation,
        Self::Strategy,
        Self::Notebook,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::Allocation => "allocation",
            Self::Strategy => "strategy",
            Self::Notebook => "notebook",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Signal => "Signal",
            Self::Allocation => "Allocation",
            Self::Strategy => "Strategy",
            Self::Notebook => "Notebook",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Target {
    Home,
    Objects,
    Packages,
    Library {
        item_id: Option<String>,
        version_id: Option<String>,
    },
    Object {
        object_id: String,
    },
    Run {
        run_id: String,
        cell: Option<u64>,
        compare_to: Option<String>,
    },
}
impl Target {
    pub fn parse(target: &str) -> Self {
        match target {
            "" | "home" | "research" => Self::Home,
            "objects" => Self::Objects,
            "packages" => Self::Packages,
            "library" => Self::Library {
                item_id: None,
                version_id: None,
            },
            t if t.starts_with("library:") => {
                let rest = &t[8..];
                let (item, version) = rest.split_once(':').unwrap_or((rest, ""));
                Self::Library {
                    item_id: nonempty(item),
                    version_id: nonempty(version),
                }
            }
            t if t.starts_with("run:") => Self::Run {
                run_id: t[4..].into(),
                cell: None,
                compare_to: None,
            },
            t if t.starts_with("object:") => Self::Object {
                object_id: t[7..].into(),
            },
            t => Self::Object {
                object_id: t.into(),
            },
        }
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::Object { object_id } => !object_id.is_empty(),
            Self::Run { run_id, .. } => !run_id.is_empty(),
            Self::Library {
                item_id,
                version_id,
            } => {
                item_id.as_ref().is_none_or(|i| !i.is_empty())
                    && version_id.as_ref().is_none_or(|i| !i.is_empty())
            }
            _ => true,
        }
    }
}
fn nonempty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectPart {
    Summary,
    Options,
    Code,
    Notebook,
    Kernel,
    DataDefaults,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPart {
    Summary,
    Work,
    Results,
    Equity,
    Settings,
    Trades,
    Orders,
    Sweep,
    WalkForward,
    Weights,
    Risk,
    Ic,
    Returns,
    Rolling,
    Periods,
    #[serde(rename = "longShort")]
    LongShort,
    Account,
    Sectors,
    Instruments,
    Style,
    Costs,
    Crisis,
    Turnover,
    #[serde(rename = "industrySize")]
    IndustrySize,
    Styles,
    Overlay,
    Windows,
    Brinson,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingLibraryKind {
    #[default]
    Signal,
    StrategyReturns,
}
impl BindingLibraryKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::StrategyReturns => "strategy_returns",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryDetailPart {
    Refs,
    Source,
    Report,
    Table,
    Summary,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourcePart {
    Presets,
    Packages,
    ResearchLists,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidateMode {
    Formula,
    Code,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunTable {
    Trades,
    Orders,
    Fills,
    Ledger,
    Daily,
    Rebalances,
    Log,
    Cells,
    Windows,
    Values,
    Periods,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellKind {
    Code,
    Markdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revision {
    #[serde(rename = "expectedVersion")]
    pub version: u64,
    #[serde(rename = "expectedProjectDigest")]
    pub project_digest: String,
}
impl Revision {
    pub fn valid(&self) -> bool {
        self.version > 0 && !self.project_digest.is_empty()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResearchMode {
    Formula,
    MultiFactor,
    TabularMl,
    Code,
    Standard,
}
impl ResearchMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Formula => "formula",
            Self::MultiFactor => "multi_factor",
            Self::TabularMl => "tabular_ml",
            Self::Code => "code",
            Self::Standard => "standard",
        }
    }
    pub fn valid(self, kind: Kind) -> bool {
        match kind {
            Kind::Signal => self != Self::Standard,
            Kind::Allocation => matches!(self, Self::Standard | Self::Code),
            _ => false,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ObjectPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<ResearchMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write_as_code: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_inputs: Option<std::collections::BTreeMap<String, Option<String>>>,
}
impl ObjectPatch {
    pub fn empty(&self) -> bool {
        self.mode.is_none()
            && self.write_as_code.is_none()
            && self.name.is_none()
            && self.formula.is_none()
            && self.code.is_none()
            && self.params.is_none()
            && self.data.is_none()
            && self.run.is_none()
            && self.library_inputs.is_none()
    }
}

/// Exact original strategy sweep axis. Validation of parameter names and
/// combination limits remains the original Quant worker's job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Axis {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowType {
    Anchored,
    Rolling,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowUnit {
    Hour,
    Day,
    Week,
    Month,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickBy {
    Sharpe,
    Cagr,
    Calmar,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WalkWindow {
    pub window_type: WindowType,
    pub unit: WindowUnit,
    pub train_length: u64,
    pub test_length: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warmup_bars: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warmup_duration: Option<String>,
}
impl WalkWindow {
    pub fn valid(&self) -> bool {
        self.train_length > 0 && self.test_length > 0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    Signal,
    StrategyReturns,
}
impl ImportKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::StrategyReturns => "strategy_returns",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportTiming {
    #[serde(rename = "closeAt")]
    CloseAt,
    #[serde(rename = "openAt")]
    OpenAt,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NonTrading {
    PreviousClose,
    Error,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportColumns {
    pub date: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportConfig {
    pub file_path: String,
    pub kind: ImportKind,
    pub columns: ImportColumns,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing_rule: Option<ImportTiming>,
    pub non_trading_day: NonTrading,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net_of_cost: Option<bool>,
}
impl ImportConfig {
    pub fn valid(&self) -> bool {
        let path = self.file_path.replace('\\', "/");
        let lower = path.to_ascii_lowercase();
        !path.is_empty()
            && !path.starts_with('/')
            && !path.contains(':')
            && !path
                .split('/')
                .any(|p| p.is_empty() || p == ".." || p == ".")
            && (lower.ends_with(".csv") || lower.ends_with(".parquet"))
            && !self.columns.date.trim().is_empty()
            && !self.columns.value.trim().is_empty()
            && (self.timing_rule.is_some()
                || self
                    .columns
                    .available_at
                    .as_ref()
                    .is_some_and(|s| !s.trim().is_empty()))
            && match self.kind {
                ImportKind::Signal => self
                    .columns
                    .symbol
                    .as_ref()
                    .is_some_and(|s| !s.trim().is_empty()),
                ImportKind::StrategyReturns => {
                    self.currency.as_ref().is_some_and(|s| !s.trim().is_empty())
                        && self
                            .calendar_id
                            .as_ref()
                            .is_some_and(|s| !s.trim().is_empty())
                        && self.net_of_cost.is_some()
                }
            }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LibraryTask {
    Preview {
        config: ImportConfig,
        preview_id: Option<String>,
    },
    PublishImport {
        preview_id: String,
        kind: ImportKind,
    },
    Rerun {
        item_id: String,
        base_version_id: String,
        kind: String,
        base_version: u64,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveTask {
    pub task_id: String,
    pub action: String,
    pub cell_id: Option<String>,
    pub publication_run: Option<String>,
    pub publication_kind: Option<String>,
    pub expansion: Option<(String, u64)>,
    pub library_task: Option<LibraryTask>,
    pub object_id: String,
    pub origin_request: u64,
    pub progress: Value,
    pub cancel_attempted: bool,
    pub cancel_uncertain: bool,
    pub status_unavailable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KernelOp {
    Interrupt,
    Stop,
    Restart,
}

/// Typed commands only. Effects must be authorized by the host against the
/// existing manifest/contract; the panel cannot send arbitrary route/action names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Home {
        all: bool,
    },
    Adopt {
        state: Value,
    },
    ListObjects {
        all: bool,
        kind: Option<Kind>,
        query: String,
        folder: Option<String>,
        cursor: Option<String>,
    },
    ReadObject {
        object_id: String,
        part: ObjectPart,
        cursor: Option<String>,
    },
    ReadResources {
        part: ResourcePart,
        cursor: Option<String>,
    },
    ListRuns {
        object_id: String,
        all: bool,
        cursor: Option<String>,
    },
    ReadRun {
        run_id: String,
        part: RunPart,
        cell: Option<u64>,
        compare_to: Option<String>,
    },
    ReadRunTable {
        run_id: String,
        table: RunTable,
        cell: Option<u64>,
        cursor: Option<String>,
    },
    ReadLibraryValues {
        version_id: String,
        start: String,
        end: String,
        as_of: String,
        cursor: Option<String>,
    },
    PreviewImport {
        config: ImportConfig,
        preview_id: Option<String>,
        cursor: Option<String>,
    },
    PublishImport {
        preview_id: String,
        name: String,
        note: Option<String>,
        resolutions: std::collections::BTreeMap<String, String>,
        request_id: String,
    },
    RerunSnapshot {
        item_id: String,
        base_version_id: String,
        note: Option<String>,
        request_id: String,
    },
    PublishRun {
        run_id: String,
        cell: Option<u64>,
        name: String,
        note: Option<String>,
        request_id: String,
    },
    BrowseBindingLibrary {
        object_id: String,
        #[serde(default)]
        kind: BindingLibraryKind,
        query: String,
        cursor: Option<String>,
        version_id: Option<String>,
    },
    SignalFactorEdit {
        object_id: String,
        revision: Revision,
        old_version_id: Option<String>,
        new_version_id: Option<String>,
        params: Option<Map<String, Value>>,
    },
    SignalInputPreflight {
        object_id: String,
        revision: Revision,
    },
    AllocationPoolEdit {
        object_id: String,
        revision: Revision,
        version_id: String,
        remove: bool,
        params: Option<Map<String, Value>>,
    },
    ReadLibraryDetail {
        item_id: String,
        version_id: String,
        part: LibraryDetailPart,
        compare_to: Option<String>,
        cursor: Option<String>,
    },
    ReadLibrary {
        item_id: Option<String>,
        version_id: Option<String>,
        cursor: Option<String>,
        query: String,
    },
    ValidateNotebookExtract {
        object_id: String,
        revision: Revision,
        target_kind: Kind,
        cells: Option<Vec<String>>,
    },
    CreateNotebookExtract {
        object_id: String,
        revision: Revision,
        target_kind: Kind,
        cells: Option<Vec<String>>,
        preview_digest: String,
        name: String,
    },
    CreateObject {
        kind: Kind,
        name: Option<String>,
        folder: Option<String>,
        preset: Option<String>,
        copy_of: Option<String>,
    },
    UpdateObject {
        object_id: String,
        revision: Revision,
        patch: ObjectPatch,
    },
    MoveObject {
        object_id: String,
        revision: Revision,
        folder: Option<String>,
    },
    DeleteObject {
        object_id: String,
    },
    ValidateObject {
        object_id: String,
        mode: ValidateMode,
        text: String,
    },
    StartRun {
        object_id: String,
        cache_only: bool,
    },
    StartSweep {
        object_id: String,
        axes: Vec<Axis>,
        metric: Option<String>,
        cache_only: bool,
    },
    StartWalk {
        object_id: String,
        axes: Vec<Axis>,
        window: WalkWindow,
        pick_by: PickBy,
        cache_only: bool,
    },
    ValidateSweep {
        object_id: String,
        axes: Vec<Axis>,
    },
    ValidateWalk {
        object_id: String,
        axes: Vec<Axis>,
        window: WalkWindow,
    },
    // These are constructed only for the exact TaskRef accepted from this panel's original action.
    ReadTask {
        task_id: String,
    },
    CancelTask {
        task_id: String,
    },
    ExpandCell {
        run_id: String,
        cell: u64,
    },
    CancelRun {
        run_id: String,
    },
    AnnotateRun {
        run_id: String,
        note: Option<String>,
        starred: Option<bool>,
    },
    RunCell {
        object_id: String,
        cell_id: String,
        timeout_seconds: Option<u64>,
    },
    ControlKernel {
        object_id: String,
        session_id: String,
        execution_id: Option<String>,
        op: KernelOp,
    },
    AddCell {
        object_id: String,
        revision: Revision,
        cell_type: CellKind,
        source: String,
    },
    ReplaceCell {
        object_id: String,
        revision: Revision,
        cell_id: String,
        source: String,
    },
    DeleteCell {
        object_id: String,
        revision: Revision,
        cell_id: String,
    },
    CreateFolder {
        kind: Kind,
        name: String,
    },
    RenameFolder {
        kind: Kind,
        from_name: String,
        name: String,
    },
    /// Original Electron/Shell owns this compatibility handoff; never call a remote service.
    OpenCompatibility {
        state: Value,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Wire {
    Action {
        name: String,
        input: Value,
    },
    Route {
        method: String,
        path: String,
        body: Option<Value>,
    },
    Compatibility {
        state: Value,
    },
}
fn component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char)
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
fn action(name: &str, input: Value) -> Wire {
    Wire::Action {
        name: format!("quant.{name}"),
        input,
    }
}
fn optional(v: &mut Value, k: &str, a: Option<Value>) {
    if let Some(a) = a {
        v[k] = a;
    }
}
fn s(v: &Option<String>) -> Option<Value> {
    v.as_ref().map(|a| json!(a))
}
fn rev(object_id: &str, revision: &Revision) -> Value {
    json!({"objectId":object_id,"expectedVersion":revision.version,"expectedProjectDigest":revision.project_digest})
}
impl Command {
    pub fn is_write(&self) -> bool {
        matches!(
            self,
            Self::Adopt { .. }
                | Self::CreateObject { .. }
                | Self::CreateNotebookExtract { .. }
                | Self::UpdateObject { .. }
                | Self::AllocationPoolEdit { .. }
                | Self::SignalFactorEdit { .. }
                | Self::MoveObject { .. }
                | Self::DeleteObject { .. }
                | Self::StartRun { .. }
                | Self::StartSweep { .. }
                | Self::StartWalk { .. }
                | Self::CancelTask { .. }
                | Self::ExpandCell { .. }
                | Self::CancelRun { .. }
                | Self::AnnotateRun { .. }
                | Self::PreviewImport { .. }
                | Self::PublishImport { .. }
                | Self::RerunSnapshot { .. }
                | Self::PublishRun { .. }
                | Self::RunCell { .. }
                | Self::ControlKernel { .. }
                | Self::AddCell { .. }
                | Self::ReplaceCell { .. }
                | Self::DeleteCell { .. }
                | Self::CreateFolder { .. }
                | Self::RenameFolder { .. }
                | Self::OpenCompatibility { .. }
        )
    }
    pub fn wire(&self) -> Wire {
        use Command::*;
        match self {
            Home { all } => Wire::Route {
                method: "GET".into(),
                path: format!(
                    "/home?scope={}&limit=20",
                    if *all { "all" } else { "workspace" }
                ),
                body: None,
            },
            Adopt { state } => Wire::Route {
                method: "POST".into(),
                path: "/workspace/adopt".into(),
                body: Some(state.clone()),
            },
            ListObjects {
                all,
                kind,
                query,
                folder,
                cursor,
            } => {
                let mut v = json!({"scope":if *all{"all"}else{"workspace"},"limit":200});
                optional(&mut v, "kind", kind.map(|x| json!(x)));
                optional(
                    &mut v,
                    "query",
                    (!query.trim().is_empty()).then(|| json!(query.trim())),
                );
                optional(&mut v, "folder", s(folder));
                optional(&mut v, "cursor", s(cursor));
                action("list_objects", v)
            }
            ReadObject {
                object_id,
                part,
                cursor,
            } => {
                let mut v = json!({"objectId":object_id,"part":part});
                optional(&mut v, "cursor", s(cursor));
                action("read_object", v)
            }
            ReadResources { part, cursor } => {
                let mut v = json!({"part":part,"limit":200});
                optional(&mut v, "cursor", s(cursor));
                action("read_resources", v)
            }
            ListRuns {
                object_id,
                all,
                cursor,
            } => {
                let mut v = json!({"objectId":object_id,"scope":if *all{"all"}else{"workspace"},"limit":100});
                optional(&mut v, "cursor", s(cursor));
                action("list_runs", v)
            }
            ReadRun {
                run_id,
                part,
                cell,
                compare_to,
            } => {
                if *part == RunPart::Summary {
                    let mut v = json!({"runId":run_id,"part":part});
                    optional(&mut v, "cell", cell.map(|x| json!(x)));
                    optional(&mut v, "compareTo", s(compare_to));
                    action("read_run", v)
                } else {
                    let encoded_part = serde_json::to_value(part).unwrap();
                    let mut path = format!(
                        "/runs/{}?part={}",
                        component(run_id),
                        component(encoded_part.as_str().unwrap())
                    );
                    if let Some(cell) = cell {
                        path.push_str(&format!("&cell={cell}"));
                    }
                    if let Some(compare) = compare_to {
                        path.push_str(&format!("&compareTo={}", component(compare)));
                    }
                    Wire::Route {
                        method: "GET".into(),
                        path,
                        body: None,
                    }
                }
            }
            ReadRunTable {
                run_id,
                table,
                cell,
                cursor,
            } => {
                let mut v = json!({"runId":run_id,"table":table,"limit":100});
                optional(&mut v, "cell", cell.map(|x| json!(x)));
                optional(&mut v, "cursor", s(cursor));
                action("read_run_table", v)
            }
            ReadLibraryValues {
                version_id,
                start,
                end,
                as_of,
                cursor,
            } => {
                let mut v = json!({"versionId":version_id,"start":start,"end":end,"asOf":as_of,"format":"rows","limit":100});
                optional(&mut v, "cursor", s(cursor));
                action("read_library_values", v)
            }
            PreviewImport {
                config,
                preview_id,
                cursor,
            } => {
                let mut v = serde_json::to_value(config).expect("typed import");
                optional(&mut v, "previewId", s(preview_id));
                optional(&mut v, "cursor", s(cursor));
                v["limit"] = json!(50);
                action("preview_snapshot_import", v)
            }
            PublishImport {
                preview_id,
                name,
                note,
                resolutions,
                request_id,
            } => {
                let mut v = json!({"source":"from_import","previewId":preview_id,"name":name,"requestId":request_id,"resolutions":resolutions,"onUnmatched":"error"});
                optional(&mut v, "note", s(note));
                action("publish_snapshot", v)
            }
            RerunSnapshot {
                item_id,
                base_version_id,
                note,
                request_id,
            } => {
                let mut v = json!({"source":"rerun","itemId":item_id,"baseVersionId":base_version_id,"requestId":request_id});
                optional(&mut v, "note", s(note));
                action("publish_snapshot", v)
            }
            PublishRun {
                run_id,
                cell,
                name,
                note,
                request_id,
            } => {
                let mut v =
                    json!({"source":"from_run","runId":run_id,"name":name,"requestId":request_id});
                optional(&mut v, "cell", cell.map(|n| json!(n)));
                optional(&mut v, "note", s(note));
                action("publish_snapshot", v)
            }
            BrowseBindingLibrary {
                kind,
                query,
                cursor,
                version_id,
                ..
            } => {
                let mut v = json!({"part":"summary","kind":kind.key(),"limit":100});
                optional(
                    &mut v,
                    "query",
                    (!query.trim().is_empty()).then(|| json!(query.trim())),
                );
                optional(&mut v, "cursor", s(cursor));
                optional(&mut v, "versionId", s(version_id));
                action("read_library", v)
            }
            SignalInputPreflight { object_id, .. } => action(
                "validate_object",
                json!({"objectId":object_id,"mode":"signal_inputs"}),
            ),
            SignalFactorEdit {
                object_id,
                revision,
                params,
                ..
            }
            | AllocationPoolEdit {
                object_id,
                revision,
                params,
                ..
            } => {
                let mut v = rev(object_id, revision);
                if let Some(params) = params {
                    v["params"] = json!(params);
                }
                action("update_object", v)
            }
            ReadLibraryDetail {
                item_id,
                version_id,
                part,
                compare_to,
                cursor,
            } => {
                let mut v =
                    json!({"itemId":item_id,"versionId":version_id,"part":part,"limit":100});
                optional(&mut v, "compareTo", s(compare_to));
                optional(&mut v, "cursor", s(cursor));
                if *part == LibraryDetailPart::Table {
                    v["format"] = json!("rows");
                    v["table"] = json!("values");
                }
                action("read_library", v)
            }
            ReadLibrary {
                item_id,
                version_id,
                cursor,
                query,
            } => {
                let mut v = json!({"part":"summary","limit":100});
                optional(&mut v, "itemId", s(item_id));
                optional(&mut v, "versionId", s(version_id));
                optional(&mut v, "cursor", s(cursor));
                optional(
                    &mut v,
                    "query",
                    (!query.trim().is_empty()).then(|| json!(query.trim())),
                );
                action("read_library", v)
            }
            ValidateNotebookExtract {
                object_id,
                target_kind,
                cells,
                ..
            } => {
                let mut v = json!({"objectId":object_id,"mode":"notebook_extract","targetKind":target_kind});
                optional(&mut v, "cells", cells.as_ref().map(|x| json!(x)));
                action("validate_object", v)
            }
            CreateNotebookExtract {
                object_id,
                revision,
                target_kind,
                cells,
                preview_digest,
                name,
            } => {
                let mut source = rev(object_id, revision);
                source["previewDigest"] = json!(preview_digest);
                optional(&mut source, "cells", cells.as_ref().map(|x| json!(x)));
                action(
                    "create_object",
                    json!({"kind":target_kind,"name":name,"fromNotebook":source}),
                )
            }
            CreateObject {
                kind,
                name,
                folder,
                preset,
                copy_of,
            } => {
                let mut v = json!({"kind":kind});
                optional(&mut v, "name", s(name));
                optional(&mut v, "folder", s(folder));
                optional(&mut v, "preset", s(preset));
                optional(&mut v, "copyOf", s(copy_of));
                action("create_object", v)
            }
            UpdateObject {
                object_id,
                revision,
                patch,
            } => {
                let mut v = rev(object_id, revision);
                for (k, val) in serde_json::to_value(patch).unwrap().as_object().unwrap() {
                    v[k] = val.clone();
                }
                action("update_object", v)
            }
            MoveObject {
                object_id,
                revision,
                folder,
            } => {
                let mut v = rev(object_id, revision);
                v["folder"] = json!(folder);
                action("update_object", v)
            }
            DeleteObject { object_id } => action("delete_object", json!({"objectId":object_id})),
            ValidateObject {
                object_id,
                mode,
                text,
            } => {
                let mut v = json!({"objectId":object_id,"mode":mode});
                v[if *mode == ValidateMode::Formula {
                    "formula"
                } else {
                    "code"
                }] = json!(text);
                action("validate_object", v)
            }
            StartRun {
                object_id,
                cache_only,
            } => action(
                "start_run",
                json!({"objectId":object_id,"mode":"single","cacheOnly":cache_only,"autoFillTicks":false,"autoFillFinancials":false}),
            ),
            StartSweep {
                object_id,
                axes,
                metric,
                cache_only,
            } => {
                let mut v = json!({"objectId":object_id,"mode":"sweep","axes":axes,"cacheOnly":cache_only,"autoFillTicks":false,"autoFillFinancials":false});
                optional(&mut v, "metric", s(metric));
                action("start_run", v)
            }
            StartWalk {
                object_id,
                axes,
                window,
                pick_by,
                cache_only,
            } => {
                let mut v = json!({"objectId":object_id,"mode":"walk_forward","axes":axes,"pickBy":pick_by,"cacheOnly":cache_only,"autoFillTicks":false,"autoFillFinancials":false});
                for (k, value) in serde_json::to_value(window).unwrap().as_object().unwrap() {
                    v[k] = value.clone();
                }
                action("start_run", v)
            }
            ValidateSweep { object_id, axes } => action(
                "validate_object",
                json!({"objectId":object_id,"mode":"sweep","axes":axes}),
            ),
            ValidateWalk {
                object_id,
                axes,
                window,
            } => action(
                "validate_object",
                json!({"objectId":object_id,"mode":"walk_forward","axes":axes,"window":window}),
            ),
            ReadTask { task_id } => Wire::Action {
                name: "platform.tasks.get".into(),
                input: json!({"taskId":task_id}),
            },
            CancelTask { task_id } => Wire::Action {
                name: "platform.tasks.cancel".into(),
                input: json!({"taskId":task_id}),
            },
            ExpandCell { run_id, cell } => action(
                "analyze_run",
                json!({"runId":run_id,"kind":"expand_cell","cell":cell,"cacheOnly":true,"autoFillTicks":false,"autoFillFinancials":false}),
            ),
            CancelRun { run_id } => action("manage_run", json!({"op":"cancel","runId":run_id})),
            AnnotateRun {
                run_id,
                note,
                starred,
            } => {
                let mut v = json!({"op":"annotate","runId":run_id});
                optional(&mut v, "note", s(note));
                optional(&mut v, "starred", starred.map(|x| json!(x)));
                action("manage_run", v)
            }
            RunCell {
                object_id,
                cell_id,
                timeout_seconds,
            } => {
                let mut v = json!({"objectId":object_id,"cellId":cell_id});
                optional(&mut v, "timeoutSeconds", timeout_seconds.map(|n| json!(n)));
                action("run_cell", v)
            }
            ControlKernel {
                object_id,
                session_id,
                execution_id,
                op,
            } => {
                let mut v = json!({"objectId":object_id,"sessionId":session_id,"op":op});
                optional(&mut v, "executionId", s(execution_id));
                action("control_notebook_kernel", v)
            }
            AddCell {
                object_id,
                revision,
                cell_type,
                source,
            } => {
                let mut v = rev(object_id, revision);
                v["op"] = json!("add");
                v["cellType"] = json!(cell_type);
                v["source"] = json!(source);
                action("write_cell", v)
            }
            ReplaceCell {
                object_id,
                revision,
                cell_id,
                source,
            } => {
                let mut v = rev(object_id, revision);
                v["op"] = json!("replace");
                v["cellId"] = json!(cell_id);
                v["source"] = json!(source);
                action("write_cell", v)
            }
            DeleteCell {
                object_id,
                revision,
                cell_id,
            } => {
                let mut v = rev(object_id, revision);
                v["op"] = json!("delete");
                v["cellId"] = json!(cell_id);
                action("write_cell", v)
            }
            CreateFolder { kind, name } => action(
                "manage_folders",
                json!({"op":"create","kind":kind,"name":name}),
            ),
            RenameFolder {
                kind,
                from_name,
                name,
            } => action(
                "manage_folders",
                json!({"op":"rename","kind":kind,"fromName":from_name,"name":name}),
            ),
            OpenCompatibility { state } => Wire::Compatibility {
                state: state.clone(),
            },
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub scope: Scope,
    pub id: u64,
    pub command: Command,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok { value: Value },
    Rejected { code: String, message: String },
    Unknown { message: String },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub scope: Scope,
    pub id: u64,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectRow {
    #[serde(rename = "objectId")]
    pub object_id: String,
    pub kind: Kind,
    pub name: String,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    pub version: u64,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default, rename = "updatedAt")]
    pub updated_at: Option<i64>,
    #[serde(default, rename = "representativeRun")]
    pub representative_run: Option<Value>,
    #[serde(default, rename = "latestRun")]
    pub latest_run: Option<Value>,
    #[serde(default, rename = "projectDigest")]
    pub project_digest: Option<String>,
    #[serde(default)]
    pub settings: Map<String, Value>,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl ObjectRow {
    pub fn valid(&self) -> bool {
        !self.object_id.is_empty() && !self.workspace_id.is_empty() && self.version > 0
    }
    pub fn revision(&self) -> Option<Revision> {
        let r = Revision {
            version: self.version,
            project_digest: self.project_digest.clone()?,
        };
        r.valid().then_some(r)
    }
}

/// Match original TS data-settings normalization when editing data: clear a
/// previous freeze and inactive sibling keys, never merge two universes.
pub fn serialize_data_settings(mut data: Map<String, Value>) -> Result<Map<String, Value>, String> {
    let list = data
        .get("list")
        .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        .cloned()
        .or_else(|| {
            data.get("listId")
                .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
                .cloned()
        });
    let mut index = data.get("index").filter(|v| v.is_object()).cloned();
    let code = data.get("universe").and_then(Value::as_str) == Some("code");
    let symbols = data.get("symbols").cloned().unwrap_or(json!([]));
    let candidates = data.get("candidates").cloned().unwrap_or(Value::Null);
    let active = if list.is_some() {
        "list"
    } else if index.is_some() {
        "index"
    } else if code {
        "code"
    } else {
        "symbols"
    };
    if active == "index" {
        let i = index.as_mut().unwrap();
        let symbol = i
            .get("instrument")
            .and_then(|ins| {
                ["instrumentId", "symbol", "displaySymbol"]
                    .into_iter()
                    .find_map(|k| ins.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()))
            })
            .ok_or("Index must use an authorized instrument identity")?
            .to_owned();
        i["symbol"] = json!(symbol);
        if let Some(at) = i.get("asOf").cloned() {
            i["at"] = at;
        }
    }
    for (key, val) in [
        ("freezeId", Value::Null),
        (
            "symbols",
            if active == "symbols" {
                symbols
            } else {
                Value::Null
            },
        ),
        (
            "list",
            if active == "list" {
                list.unwrap()
            } else {
                Value::Null
            },
        ),
        ("listId", Value::Null),
        (
            "index",
            if active == "index" {
                index.unwrap()
            } else {
                Value::Null
            },
        ),
        (
            "universe",
            if active == "code" {
                json!("code")
            } else {
                Value::Null
            },
        ),
        (
            "candidates",
            if active == "code" {
                candidates
            } else {
                Value::Null
            },
        ),
    ] {
        data.insert(key.into(), val);
    }
    if let Some(v) = data.get("since").cloned() {
        data.insert("start".into(), v);
    }
    if let Some(v) = data.get("until").cloned() {
        data.insert("end".into(), v);
    }
    Ok(data)
}
