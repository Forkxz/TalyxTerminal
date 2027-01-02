//! Home, Workspaces, installed Community catalog and native workspace previews.
//! Chart inventory uses a read-only native adapter; other module content remains explicit placeholders.
use crate::{
    bridge::{self, CapabilityScope, Endpoint, ModuleCapabilities, Reply},
    dock::{Axis, DropZone},
    model::{
        Catalog, LayoutMode, NativeWorkspace, PreviewState, SavedInfo, Summary, Tile, validate_name,
    },
    participant_inventory::WorkspaceInventory,
    registry::{PanelScope, ReadWorker, Registry, Status as ModuleStatus},
    theme::{Palette, Theme},
};
use chrono::{Local, Offset, Utc};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::{
    collections::HashSet,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Workspaces,
    Community,
    Workspace,
}

#[derive(Clone)]
enum NameAction {
    Save(NativeWorkspace),
    Rename(SavedInfo),
    LocalRename(String),
}

enum PreflightState {
    Confirm,
    Running,
    Finished(Result<bridge::ReadOnlyPreflight, String>),
}
struct WorkspacePreflight {
    info: SavedInfo,
    state: PreflightState,
}

enum InventoryState {
    Review,
    Running,
    Finished(Result<Vec<bridge::ChartRevision>, String>),
}
struct InventoryReview {
    info: SavedInfo,
    inventory: WorkspaceInventory,
    state: InventoryState,
    mounted: Option<bridge::MountedReadHandle>,
    mount_error: Option<String>,
}

struct NameDialog {
    action: NameAction,
    name: String,
    error: Option<String>,
}

#[cfg(feature = "fixture-native-editor")]
#[derive(Clone, Copy)]
enum DepartureTarget {
    CloseWindow,
    CloseTab,
    Navigate(Screen, bool),
}
#[cfg(feature = "fixture-native-editor")]
struct MixedFixture {
    snapshot: String,
    editor: crate::fixture_workspace::EditorWorkspace,
    mounted: Option<SavedInfo>,
    departure: Option<DepartureTarget>,
    departed: bool,
}
pub struct Shell {
    integrated_preview: bool,
    #[cfg(feature = "fixture-native-plugins")]
    product_preview: Option<crate::product_workspace::ProductWorkspace>,
    #[cfg(feature = "fixture-native-plugins")]
    product_departure: Option<DepartureTarget>,
    #[cfg(feature = "fixture-workspace-preview")]
    focusing_original: bool,
    #[cfg(feature = "fixture-workspace-preview")]
    layout_ticket: Option<String>,
    #[cfg(feature = "fixture-workspace-preview")]
    layout_review: Option<serde_json::Value>,
    #[cfg(feature = "fixture-workspace-preview")]
    layout_pending: bool,
    #[cfg(feature = "fixture-workspace-preview")]
    layout_started: Option<Instant>,
    endpoint: Option<Endpoint>,
    source: &'static str,
    catalog: Catalog,
    ready: bool,
    fetching: bool,
    background_fetch: bool,
    refresh_pending: bool,
    catalog_valid: bool,
    #[cfg(feature = "fixture-native-plugins")]
    product_catalog_before_load: bool,
    catalog_error: Option<String>,
    last_catalog_attempt: Option<Instant>,
    loading_workspace: bool,
    status: Option<String>,
    notice: Option<String>,
    name_dialog: Option<NameDialog>,
    screen: Screen,
    theme: Theme,
    settings: bool,
    query: String,
    community_attention: bool,
    community_detail: Option<String>,
    capability_view: bool,
    capability_request: u64,
    capabilities: Option<(
        u64,
        CapabilityScope,
        Option<Result<ModuleCapabilities, String>>,
    )>,
    workspaces: Vec<NativeWorkspace>,
    active: Option<String>,
    serial: u64,
    dragged_tab: Option<(String, String)>,
    registry: Registry,
    worker: Option<ReadWorker>,
    native_owner: Option<(SavedInfo, bridge::NativeOwnerWorker)>,
    #[cfg(feature = "fixture-native-editor")]
    mixed_fixture: Option<MixedFixture>,
    #[cfg(feature = "fixture-native-editor")]
    market_preview: Option<crate::fixture_market_preview::MarketPreview>,
    #[cfg(feature = "fixture-quant-preview")]
    quant_preview: Option<crate::fixture_quant_preview::QuantPreview>,
    #[cfg(feature = "fixture-agent-preview")]
    agent_preview: Option<crate::fixture_agent_preview::AgentPreview>,
    #[cfg(feature = "fixture-developer-preview")]
    developer_preview: Option<crate::fixture_developer_preview::DeveloperPreview>,
    preflight: Option<WorkspacePreflight>,
    inventory_review: Option<InventoryReview>,
    #[cfg(test)]
    dock_body: Option<Rect>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
    logo: Option<egui::TextureHandle>,
}

impl Shell {
    pub fn live(endpoint: Endpoint) -> Self {
        let mut shell = Self::base(Some(endpoint), "Local Host");
        shell.refresh();
        shell
    }

    /// Explicit launch into a saved workspace; ownership still requires a
    /// presented eframe App::ui frame, not construction/headless rendering.
    pub fn live_open(endpoint: Endpoint, snapshot: String) -> Self {
        let mut shell = Self::live(endpoint.clone());
        shell.loading_workspace = true;
        bridge::fetch_workspace(endpoint, snapshot, shell.tx.clone());
        shell
    }

    #[cfg(feature = "fixture-recorded-market")]
    pub fn live_open_recorded_fixture(
        endpoint: Endpoint,
        snapshot: String,
        fixture: crate::recorded_fixture::FixtureConfig,
    ) -> Self {
        let mut shell = Self::live_open(endpoint, snapshot);
        shell.registry.set_recorded_fixture(fixture);
        shell
    }

    #[cfg(feature = "fixture-native-editor")]
    pub fn live_open_mixed_fixture(launch: bridge::fixture_editor::Launch) -> Self {
        let mut shell = Self::live_open(launch.endpoint.clone(), launch.snapshot.clone());
        shell.mixed_fixture = Some(MixedFixture {
            snapshot: launch.snapshot.clone(),
            editor: crate::fixture_workspace::EditorWorkspace::new(launch, true, true, true),
            mounted: None,
            departure: None,
            departed: false,
        });
        shell
    }
    #[cfg(feature = "fixture-native-editor")]
    pub fn live_open_mixed_preview(endpoint: Endpoint, snapshot: String) -> Self {
        let mut shell = Self::live_open(endpoint, snapshot.clone());
        shell.market_preview = Some(crate::fixture_market_preview::MarketPreview::new(snapshot));
        shell
    }
    #[cfg(feature = "fixture-quant-preview")]
    pub fn live_open_quant_preview(endpoint: Endpoint, snapshot: String) -> Self {
        let mut shell = Self::live_open(endpoint, snapshot.clone());
        shell.quant_preview = Some(crate::fixture_quant_preview::QuantPreview::new(snapshot));
        shell
    }
    #[cfg(feature = "fixture-agent-preview")]
    pub fn live_open_agent_preview(endpoint: Endpoint, snapshot: String) -> Self {
        let mut shell = Self::live_open(endpoint, snapshot.clone());
        shell.agent_preview = Some(crate::fixture_agent_preview::AgentPreview::new(snapshot));
        shell
    }
    #[cfg(feature = "fixture-developer-preview")]
    pub fn live_open_developer_preview(endpoint: Endpoint, snapshot: String) -> Self {
        let mut shell = Self::live_open(endpoint, snapshot.clone());
        shell.developer_preview = Some(crate::fixture_developer_preview::DeveloperPreview::new(
            snapshot,
        ));
        shell
    }
    #[cfg(feature = "fixture-workspace-preview")]
    pub fn live_open_workspace_preview(
        endpoint: Endpoint,
        snapshot: String,
        ticket: String,
    ) -> Self {
        let mut shell = Self::live_open_mixed_preview(endpoint, snapshot.clone());
        shell.integrated_preview = true;
        shell.layout_ticket = Some(ticket);
        shell.quant_preview = Some(crate::fixture_quant_preview::QuantPreview::new(
            snapshot.clone(),
        ));
        shell.agent_preview = Some(crate::fixture_agent_preview::AgentPreview::new(
            snapshot.clone(),
        ));
        shell.developer_preview =
            Some(crate::fixture_developer_preview::DeveloperPreview::compatibility(snapshot));
        shell
    }
    #[cfg(feature = "fixture-native-plugins")]
    pub fn live_open_native_plugins(endpoint: Endpoint, snapshot: String, ticket: String) -> Self {
        let mut shell = Self::live_open(endpoint, snapshot.clone());
        shell.product_preview = Some(crate::product_workspace::ProductWorkspace::new(
            snapshot, ticket,
        ));
        shell
    }
    fn fixture_mode(&self) -> bool {
        #[cfg(feature = "fixture-native-editor")]
        let mixed = self.mixed_fixture.is_some() || self.market_preview.is_some();
        #[cfg(not(feature = "fixture-native-editor"))]
        let mixed = false;
        #[cfg(feature = "fixture-quant-preview")]
        let quant = self.quant_preview.is_some();
        #[cfg(not(feature = "fixture-quant-preview"))]
        let quant = false;
        #[cfg(feature = "fixture-agent-preview")]
        let agent = self.agent_preview.is_some();
        #[cfg(not(feature = "fixture-agent-preview"))]
        let agent = false;
        #[cfg(feature = "fixture-developer-preview")]
        let developer = self.developer_preview.is_some();
        #[cfg(not(feature = "fixture-developer-preview"))]
        let developer = false;
        #[cfg(feature = "fixture-native-plugins")]
        let product = self.product_preview.is_some();
        #[cfg(not(feature = "fixture-native-plugins"))]
        let product = false;
        mixed || quant || agent || developer || product
    }
    #[cfg(feature = "fixture-quant-preview")]
    fn quant_scope(&self) -> Option<SavedInfo> {
        self.single_metadata_scope(
            self.quant_preview.as_ref()?.snapshot(),
            "module:quant",
            "quant.workspace",
        )
    }
    #[cfg(feature = "fixture-agent-preview")]
    fn agent_scope(&self) -> Option<SavedInfo> {
        self.single_metadata_scope(
            self.agent_preview.as_ref()?.snapshot(),
            "module:agent",
            "agent.chat",
        )
    }
    #[cfg(feature = "fixture-developer-preview")]
    fn developer_scope(&self) -> Option<SavedInfo> {
        self.single_metadata_scope(
            self.developer_preview.as_ref()?.snapshot(),
            "module:developer",
            "developer.main",
        )
    }
    #[cfg(any(
        feature = "fixture-quant-preview",
        feature = "fixture-agent-preview",
        feature = "fixture-developer-preview"
    ))]
    fn single_metadata_scope(
        &self,
        snapshot: &str,
        kind: &str,
        panel_type: &str,
    ) -> Option<SavedInfo> {
        if self.screen != Screen::Workspace
            || !matches!(
                self.active_preview_state(),
                Some(PreviewState::Current {
                    ordinary_busy: false
                })
            )
        {
            return None;
        }
        let w = self
            .workspaces
            .iter()
            .find(|w| Some(&w.id) == self.active.as_ref())?;
        let info = w.info.as_ref()?;
        let panel = if self.integrated_preview {
            let mut matches = w
                .panels
                .iter()
                .filter(|p| p.kind == kind && p.panel_type() == Some(panel_type));
            let panel = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            panel
        } else {
            let [panel] = w.panels.as_slice() else {
                return None;
            };
            panel
        };
        if info.snapshot_id != snapshot
            || panel.kind != kind
            || panel.panel_type() != Some(panel_type)
            || w.dock_error.is_some()
        {
            return None;
        }
        let grid = w.grid()?;
        let groups = grid.groups();
        if self.integrated_preview {
            // Exactly one actual visible singleton group for this exact
            // saved module, independent of the other visible Dock groups.
            if groups
                .iter()
                .filter(|g| g.active == panel.id && g.tabs == [panel.id.clone()])
                .count()
                != 1
            {
                return None;
            }
        } else if groups.len() != 1
            || groups[0].active != panel.id
            || groups[0].tabs != [panel.id.clone()]
        {
            return None;
        }
        Some(info.clone())
    }
    #[cfg(any(
        feature = "fixture-quant-preview",
        feature = "fixture-agent-preview",
        feature = "fixture-developer-preview"
    ))]
    fn metadata_claim(
        &self,
        scope: Option<SavedInfo>,
        module_id: &str,
    ) -> Option<(
        SavedInfo,
        String,
        crate::model::PanelInfo,
        crate::model::Module,
        Endpoint,
    )> {
        let scope = scope?;
        let w = self
            .workspaces
            .iter()
            .find(|w| Some(&w.id) == self.active.as_ref())?;
        let panel = if self.integrated_preview {
            let mut matches = w.panels.iter().filter(|panel| panel.module() == module_id);
            let panel = matches.next()?.clone();
            if matches.next().is_some() {
                return None;
            }
            panel
        } else {
            w.panels.first()?.clone()
        };
        let module = self
            .catalog
            .modules
            .iter()
            .find(|m| m.id == module_id)?
            .clone();
        Some((
            scope,
            self.catalog.boot_id.clone(),
            panel,
            module,
            self.endpoint.clone()?,
        ))
    }
    #[cfg(feature = "fixture-native-editor")]
    fn mixed_scope(&self) -> Option<SavedInfo> {
        let snapshot = self
            .mixed_fixture
            .as_ref()
            .map(|f| f.snapshot.as_str())
            .or_else(|| self.market_preview.as_ref().map(|p| p.snapshot.as_str()))?;

        if self.screen != Screen::Workspace
            || !matches!(
                self.active_preview_state(),
                Some(PreviewState::Current {
                    ordinary_busy: false
                })
            )
        {
            return None;
        }
        let w = self
            .workspaces
            .iter()
            .find(|w| Some(&w.id) == self.active.as_ref())?;
        let info = w.info.as_ref()?;
        if info.snapshot_id != snapshot || w.dock_error.is_some() {
            return None;
        }
        let [chart, market] = w.panels.as_slice() else {
            return None;
        };
        if chart.panel_type() != Some("chart.main")
            || market.panel_type() != Some("market.main")
            || chart.kind != "module:chart"
            || market.kind != "module:market"
            || chart.id == market.id
        {
            return None;
        }
        let grid = w.grid()?;
        let groups = grid.groups();
        if groups.len() != 2
            || !groups
                .iter()
                .any(|g| g.active == chart.id && g.tabs == [chart.id.clone()])
            || !groups
                .iter()
                .any(|g| g.active == market.id && g.tabs == [market.id.clone()])
        {
            return None;
        }
        Some(info.clone())
    }
    pub fn offline() -> Self {
        let mut shell = Self::base(None, "Offline · no Host data");
        shell.ready = true;
        shell
    }

    fn base(endpoint: Option<Endpoint>, source: &'static str) -> Self {
        let (tx, rx) = mpsc::channel();
        let worker = endpoint.as_ref().map(|e| ReadWorker::start(e.clone()));
        Self {
            integrated_preview: false,
            #[cfg(feature = "fixture-native-plugins")]
            product_preview: None,
            #[cfg(feature = "fixture-native-plugins")]
            product_departure: None,
            #[cfg(feature = "fixture-workspace-preview")]
            focusing_original: false,
            #[cfg(feature = "fixture-workspace-preview")]
            layout_ticket: None,
            #[cfg(feature = "fixture-workspace-preview")]
            layout_review: None,
            #[cfg(feature = "fixture-workspace-preview")]
            layout_pending: false,
            #[cfg(feature = "fixture-workspace-preview")]
            layout_started: None,
            endpoint,
            source,
            catalog: Catalog::default(),
            ready: false,
            fetching: false,
            background_fetch: false,
            refresh_pending: false,
            catalog_valid: false,
            #[cfg(feature = "fixture-native-plugins")]
            product_catalog_before_load: false,
            catalog_error: None,
            last_catalog_attempt: None,
            loading_workspace: false,
            status: None,
            notice: None,
            name_dialog: None,
            screen: Screen::Home,
            theme: Theme::Dark,
            settings: false,
            query: String::new(),
            community_attention: false,
            community_detail: None,
            capability_view: false,
            capability_request: 0,
            capabilities: None,
            workspaces: vec![],
            active: None,
            serial: 0,
            dragged_tab: None,
            registry: Registry::default(),
            worker,
            native_owner: None,
            #[cfg(feature = "fixture-native-editor")]
            mixed_fixture: None,
            #[cfg(feature = "fixture-native-editor")]
            market_preview: None,
            #[cfg(feature = "fixture-quant-preview")]
            quant_preview: None,
            #[cfg(feature = "fixture-agent-preview")]
            agent_preview: None,
            #[cfg(feature = "fixture-developer-preview")]
            developer_preview: None,
            preflight: None,
            inventory_review: None,
            #[cfg(test)]
            dock_body: None,
            tx,
            rx,
            logo: None,
        }
    }

    fn active_preview_state(&self) -> Option<PreviewState> {
        self.workspaces
            .iter()
            .find(|w| Some(&w.id) == self.active.as_ref())
            .map(|w| self.catalog.preview_state(w, self.catalog_valid))
    }
    fn refresh(&mut self) {
        self.status = None;
        self.refresh_catalog(false);
    }
    fn refresh_catalog(&mut self, background: bool) {
        if self.fetching {
            if !background {
                self.refresh_pending = true;
            }
            return;
        }
        if let Some(endpoint) = &self.endpoint {
            self.fetching = true;
            self.background_fetch = background;
            self.last_catalog_attempt = Some(Instant::now());
            bridge::fetch_catalog(endpoint.clone(), self.tx.clone());
        }
    }

    #[cfg(feature = "fixture-workspace-preview")]
    fn reset_compatibility_adapters(&mut self, snapshot: &str) {
        self.market_preview = Some(crate::fixture_market_preview::MarketPreview::new(
            snapshot.to_owned(),
        ));
        self.quant_preview = Some(crate::fixture_quant_preview::QuantPreview::new(
            snapshot.to_owned(),
        ));
        self.agent_preview = Some(crate::fixture_agent_preview::AgentPreview::new(
            snapshot.to_owned(),
        ));
        self.developer_preview = Some(
            crate::fixture_developer_preview::DeveloperPreview::compatibility(snapshot.to_owned()),
        );
    }
    #[cfg(feature = "fixture-workspace-preview")]
    fn review_layout(&mut self, ctx: &egui::Context) {
        let Some(geometry) = self.layout_review.take() else {
            return;
        };
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Confirm Dock layout only").collapsible(false).resizable(false)
            .anchor(Align2::CENTER_CENTER,Vec2::ZERO).default_width(460.).show(ctx,|ui|{
            ui.label("Save only divider geometry to the exact original saved workspace. All five original module states remain unchanged. This is not a module flush, Chart edit or Developer document save.");
            ui.horizontal(|ui|{
                if ui.button("Confirm layout save").clicked(){confirm=true;}
                if ui.button("Cancel").clicked(){cancel=true;}
            });
        });
        if confirm {
            if let (Some((_, owner)), Some(ticket)) =
                (&self.native_owner, self.layout_ticket.take())
            {
                match owner.request_layout_save(ticket, geometry) {
                    Ok(()) => {
                        self.layout_pending = true;
                        self.layout_started = Some(Instant::now());
                        self.notice = Some("Saving original Dock geometry…".into());
                    }
                    Err(error) => {
                        self.notice = None;
                        self.status = Some(error);
                    }
                }
            }
        } else if !cancel {
            self.layout_review = Some(geometry);
        }
    }
    #[cfg(feature = "fixture-workspace-preview")]
    fn poll_layout_save(&mut self) {
        if !self.layout_pending {
            return;
        }
        let result = self
            .native_owner
            .as_ref()
            .and_then(|(_, owner)| owner.take_layout_save());
        let timed_out = self
            .layout_started
            .is_some_and(|t| t.elapsed() > Duration::from_secs(15));
        let Some(result) = result.or_else(|| {
            timed_out.then(|| {
                Err("Layout save outcome unknown; reopen original saved state; no retry".into())
            })
        }) else {
            return;
        };
        self.layout_pending = false;
        self.layout_started = None;
        self.registry.dispose_all();
        self.native_owner = None;
        match result {
            Ok(receipt) => {
                let snapshot = receipt.loaded.info.snapshot_id.clone();
                match NativeWorkspace::from_loaded(receipt.loaded) {
                    Ok(workspace) => {
                        self.active = Some(workspace.id.clone());
                        if let Some(old) = self.workspaces.iter_mut().find(|w| w.id == workspace.id)
                        {
                            *old = workspace;
                        } else {
                            self.workspaces.push(workspace);
                        }
                        self.reset_compatibility_adapters(&snapshot);
                        self.layout_ticket = Some(receipt.ticket);
                        self.notice = Some(
                            "Dock layout saved and original five module states verified unchanged"
                                .into(),
                        );
                    }
                    Err(error) => {
                        self.notice = None;
                        self.status = Some(format!("Saved layout could not reopen: {error}"))
                    }
                }
            }
            Err(error) => {
                self.notice = None;
                self.status = Some(error);
            }
        }
        self.catalog_valid = false;
        self.refresh_catalog(true);
    }
    fn open_saved(&mut self, info: &SavedInfo) {
        #[cfg(feature = "fixture-native-plugins")]
        if self
            .product_preview
            .as_ref()
            .is_some_and(|p| p.snapshot != info.snapshot_id || p.departed())
        {
            self.status = Some(
                "Relaunch explicit native product preview to mount a fresh original window".into(),
            );
            return;
        }

        #[cfg(feature = "fixture-workspace-preview")]
        if self.integrated_preview
            && self.screen != Screen::Workspace
            && self
                .market_preview
                .as_ref()
                .is_some_and(|p| p.snapshot == info.snapshot_id)
        {
            self.market_preview = Some(crate::fixture_market_preview::MarketPreview::new(
                info.snapshot_id.clone(),
            ));
            self.quant_preview = Some(crate::fixture_quant_preview::QuantPreview::new(
                info.snapshot_id.clone(),
            ));
            self.agent_preview = Some(crate::fixture_agent_preview::AgentPreview::new(
                info.snapshot_id.clone(),
            ));
            self.developer_preview = Some(
                crate::fixture_developer_preview::DeveloperPreview::compatibility(
                    info.snapshot_id.clone(),
                ),
            );
        }

        #[cfg(feature = "fixture-quant-preview")]
        if self
            .quant_preview
            .as_ref()
            .is_some_and(|p| p.snapshot() != info.snapshot_id)
        {
            return;
        }
        #[cfg(feature = "fixture-agent-preview")]
        if self
            .agent_preview
            .as_ref()
            .is_some_and(|p| p.snapshot() != info.snapshot_id)
        {
            return;
        }
        #[cfg(feature = "fixture-developer-preview")]
        if self
            .developer_preview
            .as_ref()
            .is_some_and(|p| p.snapshot() != info.snapshot_id)
        {
            return;
        }
        #[cfg(feature = "fixture-native-editor")]
        if self
            .mixed_fixture
            .as_ref()
            .is_some_and(|f| f.snapshot != info.snapshot_id)
            || self
                .market_preview
                .as_ref()
                .is_some_and(|f| f.snapshot != info.snapshot_id)
        {
            return;
        }
        if self.loading_workspace || !self.catalog_valid {
            return;
        }
        if let Some(endpoint) = &self.endpoint {
            self.loading_workspace = true;
            self.status = None;
            bridge::fetch_catalog_workspace(endpoint.clone(), info.clone(), self.tx.clone());
        }
    }

    fn new_workspace(&mut self) {
        if self.fixture_mode() {
            return;
        }
        self.serial += 1;
        let id = format!("native-{}", uuid::Uuid::new_v4().simple());
        self.active = Some(id.clone());
        self.workspaces.push(NativeWorkspace::scratch(id));
        self.screen = Screen::Workspace;
    }

    fn capability_scope_current(&self, scope: &CapabilityScope) -> bool {
        self.catalog_valid
            && self.screen == Screen::Community
            && self.capability_view
            && self.community_detail.as_deref() == Some(scope.id())
            && self
                .catalog
                .modules
                .iter()
                .any(|m| scope.matches(&self.catalog.boot_id, m))
    }
    fn invalidate_capabilities(&mut self) {
        if self
            .capabilities
            .as_ref()
            .is_some_and(|(_, scope, _)| !self.capability_scope_current(scope))
        {
            self.capabilities = None;
        }
    }
    fn load_capabilities(&mut self) {
        let scope = self
            .community_detail
            .as_ref()
            .and_then(|id| self.catalog.modules.iter().find(|m| &m.id == id))
            .and_then(|m| CapabilityScope::new(&self.catalog.boot_id, m));
        if let Some(scope) = scope.filter(|scope| self.capability_scope_current(scope))
            && let Some(endpoint) = self.endpoint.clone()
        {
            self.capability_request = self.capability_request.wrapping_add(1);
            let request = self.capability_request;
            self.capabilities = Some((request, scope.clone(), None));
            bridge::fetch_capabilities(endpoint, request, scope, self.tx.clone());
        }
    }

    fn drain(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            match reply {
                Reply::Catalog(result) => {
                    self.fetching = false;
                    #[cfg(feature = "fixture-native-plugins")]
                    if std::mem::take(&mut self.product_catalog_before_load) {
                        // This response began before the exact loaded reply.
                        // Do not let a stale open/closed snapshot or old
                        // inventory admit or retire a fresh product mount.
                        self.catalog_valid = false;
                        self.refresh_pending = false;
                        self.refresh_catalog(false);
                        continue;
                    }
                    let previous = self.active_preview_state();
                    self.background_fetch = false;
                    match result {
                        Ok(catalog) => {
                            let boot_changed = self.catalog.boot_id != catalog.boot_id;
                            self.catalog = catalog;
                            self.ready = true;
                            self.catalog_valid = true;
                            self.catalog_error = None;
                            let now = self.active_preview_state();
                            if boot_changed || previous != now {
                                self.registry.dispose_all();
                            }
                            if now
                                .as_ref()
                                .is_some_and(|state| !matches!(state, PreviewState::Current { .. }))
                            {
                                self.notice = None;
                            }
                        }
                        Err(error) => {
                            self.catalog_valid = false;
                            self.catalog_error = Some(error);
                            self.notice = None;
                            self.registry.dispose_all();
                        }
                    }
                    self.invalidate_capabilities();
                    if self.refresh_pending {
                        self.refresh_pending = false;
                        self.refresh_catalog(false);
                    }
                }
                Reply::Capabilities(request, scope, result) => {
                    if self.capability_scope_current(&scope)
                        && let Some((expected, expected_scope, slot)) = self.capabilities.as_mut()
                        && *expected == request
                        && *expected_scope == scope
                    {
                        *slot = Some(result);
                    }
                }
                Reply::Loaded(result) | Reply::Saved(result) => {
                    self.loading_workspace = false;
                    match result.and_then(NativeWorkspace::from_loaded) {
                        Ok(workspace) => {
                            self.active = Some(workspace.id.clone());
                            if let Some(w) =
                                self.workspaces.iter_mut().find(|w| w.id == workspace.id)
                            {
                                // Focusing an unchanged current tab preserves only its local preview
                                // geometry; a changed snapshot or Host boot replaces the tab entirely.
                                if w.info == workspace.info
                                    && w.loaded_boot == workspace.loaded_boot
                                {
                                    w.title = workspace.title;
                                } else {
                                    self.registry.dispose_all();
                                    *w = workspace;
                                }
                            } else {
                                self.workspaces.push(workspace);
                            }
                            self.screen = Screen::Workspace;
                            self.notice = Some("Host workspace and saved layout verified.".into());
                            // The loaded reply can be newer than an in-flight catalog.
                            // Require a fresh catalog before mounting its live modules.
                            #[cfg(feature = "fixture-native-plugins")]
                            if self.product_preview.is_some() && self.fetching {
                                self.product_catalog_before_load = true;
                            }
                            self.catalog_valid = false;
                            self.refresh();
                        }
                        Err(error) => {
                            self.status = Some(error);
                            self.catalog_valid = false;
                            self.registry.dispose_all();
                            self.refresh_catalog(true);
                        }
                    }
                }
                #[cfg(feature = "fixture-workspace-preview")]
                Reply::Focused(result) => {
                    self.focusing_original = false;
                    match result {
                        Ok(()) => {
                            self.status = Some(
                                "Original TALYX window mounted; native preview retired".into(),
                            );
                            self.registry.dispose_all();
                            self.native_owner = None;
                            self.screen = Screen::Workspaces;
                            self.refresh_catalog(true);
                        }
                        Err(error) => {
                            self.notice = None;
                            self.status =
                                Some(format!("Original TALYX window unavailable: {error}"));
                        }
                    }
                }
                Reply::Renamed(result) => {
                    self.loading_workspace = false;
                    match result.and_then(NativeWorkspace::from_loaded) {
                        Ok(workspace) => {
                            if let Some(w) =
                                self.workspaces.iter_mut().find(|w| w.id == workspace.id)
                            {
                                *w = workspace.clone();
                                self.registry.dispose_all();
                            }
                            self.notice =
                                Some(format!("Renamed and verified: {}", workspace.title));
                            self.catalog_valid = false;
                            self.refresh();
                        }
                        Err(error) => self.status = Some(error),
                    }
                }
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui) {
        self.drain();
        if let Some(worker) = &self.worker {
            worker.drain(&mut self.registry);
        }
        let ctx = ui.ctx().clone();
        #[cfg(feature = "fixture-native-plugins")]
        if let Some(theme) = self
            .product_preview
            .as_ref()
            .and_then(|p| p.effective_theme())
        {
            if theme != self.theme {
                self.theme = theme;
                theme.apply(&ctx);
            }
        }
        // Clock and asynchronous response polling. No high-frequency shader repaint.
        ctx.request_repaint_after(if self.fetching || self.loading_workspace {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(1)
        });
        let p = self.theme.palette();
        self.ensure_logo(&ctx);
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        let bounds = ui.available_rect_before_wrap();
        ui.painter().rect_filled(bounds, 0, p.bg);
        #[cfg(feature = "fixture-native-editor")]
        let departure_pending = self
            .mixed_fixture
            .as_ref()
            .is_some_and(|f| f.departure.is_some());
        #[cfg(not(feature = "fixture-native-editor"))]
        let departure_pending = false;
        ui.add_enabled_ui(
            self.name_dialog.is_none() && !self.loading_workspace && !departure_pending,
            |ui| {
                self.header(ui, p);
                ui.separator();
                match self.screen {
                    Screen::Home => self.home(ui, p),
                    Screen::Workspaces => {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(26, 8))
                            .show(ui, |ui| self.manager(ui, p));
                    }
                    Screen::Community => {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(26, 8))
                            .show(ui, |ui| self.community(ui, p));
                    }
                    Screen::Workspace => {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(12, 6))
                            .show(ui, |ui| self.workspace(ui, p));
                    }
                }
            },
        );
        if self.screen != Screen::Workspace {
            self.registry.dispose_all();
        }
        self.invalidate_capabilities();
        self.show_name_dialog(&ctx);
        if self.settings {
            let mut open = self.settings;
            egui::Window::new("Settings")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(310.0)
                .show(&ctx, |ui| {
                    #[cfg(feature = "fixture-native-plugins")]
                    if let Some(product) = &mut self.product_preview {
                        product.host_appearance_ui(ui);
                        return;
                    }
                    ui.label("Appearance");
                    ui.horizontal(|ui| {
                        let mut theme = self.theme;
                        ui.selectable_value(&mut theme, Theme::Dark, "Obsidian");
                        ui.selectable_value(&mut theme, Theme::Light, "Alabaster");
                        if theme != self.theme {
                            self.theme = theme;
                            theme.apply(&ctx);
                        }
                    });
                    ui.separator();
                    ui.label("Native shell preview");
                    ui.label("Theme is local to this native window. No Host settings are changed.");
                });
            self.settings = open;
        }
    }

    fn show_name_dialog(&mut self, ctx: &egui::Context) {
        if self.fixture_mode() {
            self.name_dialog = None;
            return;
        }
        let Some(mut dialog) = self.name_dialog.take() else {
            return;
        };
        let (title, save_label) = match &dialog.action {
            NameAction::Save(_) => ("Save new workspace", "Save to Host"),
            NameAction::Rename(_) => ("Rename saved workspace", "Rename on Host"),
            NameAction::LocalRename(_) => ("Rename scratch workspace", "Rename"),
        };
        let mut submit = false;
        let mut cancel = false;
        egui::Window::new(title).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER,Vec2::ZERO).default_width(380.).show(ctx,|ui|{
            let note=match &dialog.action{
                NameAction::Save(_)=>"Creates a new Host saved layout, with unmounted module placeholders. Existing saved workspaces are not overwritten.",
                NameAction::Rename(_)=>"Only the name changes. The Host checks the saved revision and leaves module state intact.",
                NameAction::LocalRename(_)=>"This name is local until you explicitly save a new layout.",
            };
            ui.label(note);
            ui.add(egui::TextEdit::singleline(&mut dialog.name).hint_text("Workspace name"));
            if let Some(err)=&dialog.error{ui.colored_label(self.theme.palette().danger,err);}
            ui.horizontal(|ui|{
                if ui.button(save_label).clicked(){submit=true;}
                if ui.button("Cancel").clicked(){cancel=true;}
            });
        });
        if cancel {
            return;
        }
        if submit {
            match validate_name(&dialog.name) {
                Err(error) => dialog.error = Some(error),
                Ok(name) => {
                    let name = name.to_owned();
                    self.status = None;
                    self.notice = None;
                    match dialog.action.clone() {
                        NameAction::LocalRename(id) => {
                            if let Some(w) =
                                self.workspaces.iter_mut().find(|w| w.id == id && !w.saved)
                            {
                                w.title = name;
                            }
                            return;
                        }
                        NameAction::Save(w) => {
                            if let Some(endpoint) = self.endpoint.clone() {
                                self.loading_workspace = true;
                                bridge::save_workspace(endpoint, w, name, self.tx.clone());
                                return;
                            }
                        }
                        NameAction::Rename(info) => {
                            if let Some(endpoint) = self.endpoint.clone() {
                                self.loading_workspace = true;
                                bridge::rename_workspace(endpoint, info, name, self.tx.clone());
                                return;
                            }
                        }
                    }
                    dialog.error = Some("Connect to the existing local Host first".into());
                }
            }
        }
        self.name_dialog = Some(dialog);
    }

    #[cfg(feature = "fixture-native-plugins")]
    fn show_product_departure(&mut self, ctx: &egui::Context) {
        let Some(target) = self.product_departure else {
            return;
        };
        let Some(product) = &mut self.product_preview else {
            return;
        };
        if product.departed() {
            self.product_departure = None;
            match target {
                DepartureTarget::CloseWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                DepartureTarget::CloseTab => {
                    let active = self.active.take();
                    self.workspaces.retain(|w| Some(&w.id) != active.as_ref());
                    self.screen = Screen::Home;
                }
                DepartureTarget::Navigate(screen, attention) => {
                    self.navigate(screen, attention, ctx)
                }
            }
            return;
        }
        let mut confirm = false;
        let mut stay = false;
        egui::Window::new("Leave actual native product workspace").collapsible(false).resizable(false)
            .anchor(Align2::CENTER_CENTER,Vec2::ZERO).default_width(470.).show(ctx,|ui|{
            if product.leaving(){ui.spinner();ui.label("Draining original Agent presence and retiring actual window");}
            else{
                ui.label("This preview does not save the outer workspace yet. Already committed original plugin changes remain; local layout/selection changes are not saved. Resolve dirty documents and pending or uncertain requests before leaving.");
                ui.horizontal(|ui|{
                    confirm=ui.add_enabled(product.can_depart(),egui::Button::new("Leave preview")).clicked();
                    stay=ui.button("Stay in workspace").clicked();
                });
            }
        });
        if stay {
            self.product_departure = None;
        }
        if confirm {
            product.begin_departure();
        }
    }
    fn ensure_logo(&mut self, ctx: &egui::Context) {
        if self.logo.is_some() {
            return;
        }
        if let Ok(img) = image::load_from_memory(include_bytes!(
            "../../../web/src/shell/assets/talyx-logo-round.png"
        )) {
            let img = img.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            self.logo = Some(ctx.load_texture(
                "talyx-mark",
                egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
                Default::default(),
            ));
        }
    }

    #[cfg(feature = "fixture-native-editor")]
    fn request_departure(&mut self, target: DepartureTarget, ctx: &egui::Context) -> bool {
        #[cfg(feature = "fixture-native-plugins")]
        if self.product_preview.as_ref().is_some_and(|p| !p.departed()) {
            if matches!(target, DepartureTarget::CloseWindow) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            if self.product_departure.is_none() {
                self.product_departure = Some(target);
            }
            return true;
        }

        #[cfg(feature = "fixture-workspace-preview")]
        if self.layout_pending {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.notice = Some("Wait for the exact layout save result before leaving".into());
            return true;
        }

        use crate::fixture_workspace::DepartureState;
        let Some(fixture) = self.mixed_fixture.as_mut() else {
            return false;
        };
        if fixture.departed {
            return false;
        }
        if fixture.departure.is_some() {
            if matches!(target, DepartureTarget::CloseWindow) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return true;
        }
        if fixture.editor.departure_state() == DepartureState::Clean {
            fixture.departed = true;
            fixture
                .editor
                .retire("Clean native workspace departure".into());
            return false;
        }
        // First request wins; a second WM close cannot replace it.
        fixture.departure = Some(target);
        if matches!(target, DepartureTarget::CloseWindow) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        true
    }
    fn logo_home(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "fixture-native-editor")]
        if self.request_departure(DepartureTarget::Navigate(Screen::Home, false), ctx) {
            return;
        }
        #[cfg(not(feature = "fixture-native-editor"))]
        let _ = ctx;
        self.screen = Screen::Home; // Preserve original logo (not navigation-tab) behavior.
    }
    fn navigate(&mut self, screen: Screen, attention: bool, ctx: &egui::Context) {
        #[cfg(feature = "fixture-native-editor")]
        if screen != Screen::Workspace
            && self.request_departure(DepartureTarget::Navigate(screen, attention), ctx)
        {
            return;
        }
        #[cfg(not(feature = "fixture-native-editor"))]
        let _ = ctx;
        if screen == Screen::Community {
            self.open_community(attention);
        } else {
            self.screen = screen;
            self.query.clear();
        }
    }
    #[cfg(feature = "fixture-native-editor")]
    fn show_departure(&mut self, ctx: &egui::Context) {
        use crate::fixture_workspace::DepartureState;
        let Some(fixture) = self.mixed_fixture.as_mut() else {
            return;
        };
        let Some(target) = fixture.departure else {
            return;
        };
        let state = fixture.editor.departure_state();
        let mut stay = false;
        let mut leave = false;
        egui::Window::new("Leave workspace?")
            .id(egui::Id::unique("native_editor_departure"))
            .collapsible(false).resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(430.0).show(ctx, |ui| {
                match state {
                    DepartureState::Waiting => {
                        ui.label("An edit or workspace save is awaiting the exact authoritative result. Keep the workspace open; no retry or rollback is issued.");
                        ui.spinner();
                    }
                    DepartureState::Dirty => {
                        ui.label("Workspace has unsaved changes. Return to the workspace to explicitly save. Leaving does not save, discard or roll back worker data; dirty current rows may remain while the saved snapshot stays unchanged.");
                    }
                    DepartureState::Unknown => {
                        ui.label("Outcome unknown or current scope unverified. Leaving does not recover, retry, release a fence, or mark anything saved. Inspect the durable receipt before any recovery.");
                    }
                    DepartureState::Clean => {ui.label("No unresolved local workspace changes remain.");}
                }
                ui.horizontal(|ui| {
                    stay = ui.button("Stay in workspace").clicked();
                    leave = ui.add_enabled(state != DepartureState::Waiting,
                        egui::Button::new(match state {
                            DepartureState::Unknown => "Leave with unknown outcome",
                            DepartureState::Dirty => "Leave without saving",
                            _ => "Leave workspace",
                        })).clicked();
                });
            });
        if stay {
            fixture.departure = None;
        }
        if leave {
            fixture.departure = None;
            fixture.departed = true;
            fixture
                .editor
                .retire("Explicit native workspace departure; no save or rollback".into());
            match target {
                DepartureTarget::CloseWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                DepartureTarget::CloseTab => {
                    let active = self.active.take();
                    self.workspaces.retain(|w| Some(&w.id) != active.as_ref());
                    self.screen = Screen::Home;
                }
                DepartureTarget::Navigate(screen, attention) => {
                    self.navigate(screen, attention, ctx)
                }
            }
        }
    }
    fn open_community(&mut self, attention: bool) {
        self.screen = Screen::Community;
        self.community_attention = attention;
        self.community_detail = None;
        self.capability_view = false;
        self.capabilities = None;
        self.query.clear();
    }

    fn header(&mut self, ui: &mut egui::Ui, p: Palette) {
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                if ui
                    .add(egui::Image::new((logo.id(), Vec2::splat(28.0))).sense(Sense::click()))
                    .clicked()
                {
                    self.logo_home(ui.ctx());
                }
            } else if ui.button("TALYX").clicked() {
                self.logo_home(ui.ctx());
            }
            ui.add_space(8.0);
            for (screen, name) in [
                (Screen::Home, "Home"),
                (Screen::Workspaces, "Workspaces"),
                (Screen::Community, "Community"),
            ] {
                if ui.selectable_label(self.screen == screen, name).clicked() {
                    self.navigate(screen, false, ui.ctx());
                }
            }
            let faults = self.catalog.module_rows().filter(|m| m.attention()).count();
            if self.catalog_valid
                && faults > 0
                && ui
                    .button(RichText::new(format!("Needs attention ({faults})")).color(p.danger))
                    .on_hover_text(
                        "Host module startup or manifest failures · open Installed modules",
                    )
                    .clicked()
            {
                self.navigate(Screen::Community, true, ui.ctx());
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Settings").clicked() {
                    self.settings = true;
                }
                if ui
                    .add_enabled(
                        self.endpoint.is_some() && !self.fetching,
                        egui::Button::new("Refresh"),
                    )
                    .clicked()
                {
                    self.refresh();
                }
                ui.label(
                    RichText::new(if self.fetching && !self.background_fetch {
                        "Loading Host…"
                    } else {
                        self.source
                    })
                    .size(11.0)
                    .color(p.muted),
                );
            });
        });
        if (self.fetching && !self.background_fetch) || self.loading_workspace {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading TALYX Host…");
            });
        }
        if let Some(notice) = &self.notice {
            ui.colored_label(p.success, notice);
        }
        if let Some(error) = &self.catalog_error {
            ui.colored_label(p.danger, format!("Host catalog unavailable: {error}"));
            ui.label(
                RichText::new("Saved previews are unavailable until verified again.")
                    .small()
                    .color(p.muted),
            );
        }
        if let Some(error) = &self.status {
            ui.colored_label(p.danger, error);
            if self.ready {
                ui.label(
                    RichText::new("Previously loaded data may be stale.")
                        .small()
                        .color(p.muted),
                );
            }
        }
    }

    fn home(&mut self, ui: &mut egui::Ui, p: Palette) {
        let avail = ui.available_size();
        let h = avail.y.max(505.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(avail.x.max(360.0), h), Sense::hover());
            let painter = ui.painter_at(rect);
            self.theme.backdrop(&painter, rect);
            let side = (rect.width() * 0.044).clamp(24.0, 80.0);
            let top = (rect.height() * 0.044).clamp(16.0, 52.0);
            let clock = Pos2::new(rect.left() + side, rect.top() + top);
            self.paint_clock(&painter, clock, rect.width() - 2.0 * side, rect.height(), p);
            let narrow = rect.width() < 680.0;
            let card_top = rect.top() + rect.height() * 0.54;
            let cards = Rect::from_min_max(
                Pos2::new(rect.left() + side, card_top),
                Pos2::new(rect.right() - side, rect.bottom() - 20.0),
            );
            let (left, right) = if narrow {
                let split = cards.center().y;
                (
                    Rect::from_min_max(cards.min, Pos2::new(cards.right(), split - 5.0)),
                    Rect::from_min_max(Pos2::new(cards.left(), split + 5.0), cards.max),
                )
            } else {
                let first = (cards.width() - 20.0) / 2.2;
                (
                    Rect::from_min_size(cards.min, Vec2::new(first, cards.height())),
                    Rect::from_min_max(
                        Pos2::new(cards.left() + first + 20.0, cards.top()),
                        cards.max,
                    ),
                )
            };
            let recent = self.catalog.workspaces.saved.first().cloned();
            let left_response = ui.interact(left, ui.scope_id().with("recent"), Sense::click());
            card(&painter, left, p, left_response.hovered());
            let header = Rect::from_min_max(left.min, Pos2::new(left.right(), left.top() + 35.0));
            let all = ui.interact(header, ui.scope_id().with("all"), Sense::click());
            painter.text(
                header.left_center() + Vec2::new(16.0, 0.0),
                Align2::LEFT_CENTER,
                if recent.is_some() {
                    "Recent workspace"
                } else {
                    "Workspaces"
                },
                FontId::proportional(14.0),
                p.text,
            );
            painter.text(
                header.right_center() - Vec2::new(16.0, 0.0),
                Align2::RIGHT_CENTER,
                "All workspaces  ›",
                FontId::proportional(12.0),
                p.muted,
            );
            painter.line_segment(
                [header.left_bottom(), header.right_bottom()],
                Stroke::new(1.0, p.edge),
            );
            if let Some(info) = &recent {
                if left.height() > 125.0 {
                    let preview = Rect::from_min_max(
                        left.min + Vec2::new(14.0, 45.0),
                        left.max - Vec2::new(14.0, 52.0),
                    );
                    paint_summary(&painter, preview, info.summary.as_ref(), p);
                }
                let footer = Rect::from_min_max(
                    left.left_bottom() + Vec2::new(16., -48.),
                    left.right_bottom() - Vec2::new(16., 5.),
                );
                let recent_name = Rect::from_min_max(
                    footer.min,
                    Pos2::new(footer.right() - 108., footer.top() + 24.),
                );
                painter.with_clip_rect(recent_name).text(
                    recent_name.left_top(),
                    Align2::LEFT_TOP,
                    &info.name,
                    FontId::proportional(19.),
                    p.text,
                );
                painter.text(
                    footer.right_top() + Vec2::new(0., 5.),
                    Align2::RIGHT_TOP,
                    saved_when(&info.saved_at),
                    FontId::proportional(11.),
                    p.muted,
                );
                if left.height() > 140.0 {
                    let mut names = Vec::new();
                    for tile in info
                        .summary
                        .as_ref()
                        .map(|s| s.tiles.as_slice())
                        .unwrap_or_default()
                    {
                        let name = self
                            .catalog
                            .modules
                            .iter()
                            .find(|m| m.id == tile.module)
                            .map(|m| m.name.as_str())
                            .unwrap_or(&tile.module);
                        if !names.contains(&name) {
                            names.push(name);
                        }
                    }
                    painter.with_clip_rect(footer).text(
                        footer.left_bottom(),
                        Align2::LEFT_BOTTOM,
                        names.join(" · "),
                        FontId::proportional(12.),
                        p.muted,
                    );
                }
            } else {
                painter.text(
                    left.center() + Vec2::new(0.0, 5.0),
                    Align2::CENTER_CENTER,
                    "+ New workspace",
                    FontId::proportional(22.0),
                    p.text,
                );
                if left.height() > 135.0 {
                    painter.text(
                        left.center_bottom() - Vec2::new(0.0, 24.0),
                        Align2::CENTER_CENTER,
                        "Start with an empty native preview",
                        FontId::proportional(12.0),
                        p.muted,
                    );
                }
            }
            if all.clicked() {
                self.screen = Screen::Workspaces;
            } else if left_response.clicked() {
                if let Some(info) = recent {
                    self.open_saved(&info);
                } else {
                    self.new_workspace();
                }
            }
            let community = ui.interact(right, ui.scope_id().with("community"), Sense::click());
            card(&painter, right, p, community.hovered());
            let filtered: Vec<_> = self
                .catalog
                .modules
                .iter()
                .filter(|m| m.launcher())
                .collect();
            if right.height() > 125.0 && !filtered.is_empty() {
                let tile_area = Rect::from_min_max(
                    right.min + Vec2::new(24.0, 24.0),
                    right.max - Vec2::new(24.0, 74.0),
                );
                let box_size = (tile_area.width() / 5.0 - 8.0).clamp(20.0, 66.0);
                let rows = (tile_area.height() / (box_size + 10.0))
                    .floor()
                    .clamp(0.0, 4.0) as usize;
                for i in 0..rows * 5 {
                    let x = i % 5;
                    let y = i / 5;
                    let module = filtered[i % filtered.len()];
                    let tile = Rect::from_min_size(
                        tile_area.min
                            + Vec2::new(x as f32 * (box_size + 10.0), y as f32 * (box_size + 10.0)),
                        Vec2::splat(box_size),
                    );
                    painter.rect(
                        tile,
                        12,
                        p.raised.gamma_multiply(0.8),
                        Stroke::new(1.0, p.edge),
                        StrokeKind::Inside,
                    );
                    module_glyph(
                        &painter,
                        tile.center(),
                        (box_size * 0.40).clamp(14., 28.),
                        module.icon(),
                        p.ember_text,
                    );
                }
            }
            painter.text(
                right.left_bottom() + Vec2::new(18.0, -42.0),
                Align2::LEFT_CENTER,
                "Community",
                FontId::proportional(28.0),
                p.text,
            );
            painter.text(
                right.left_bottom() + Vec2::new(18.0, -18.0),
                Align2::LEFT_CENTER,
                "Installed modules · Native catalog",
                FontId::proportional(12.0),
                p.muted,
            );
            if community.clicked() {
                self.open_community(false);
            }
        });
    }

    fn paint_clock(
        &self,
        painter: &egui::Painter,
        at: Pos2,
        available: f32,
        height: f32,
        p: Palette,
    ) {
        let now = Local::now();
        let hm = now.format("%H:%M").to_string();
        let size = (height * 0.105).clamp(48.0, 92.0);
        let time_galley = painter.layout_no_wrap(hm, FontId::proportional(size), p.text);
        let tw = time_galley.size().x;
        painter.galley(at, time_galley, p.text);
        painter.text(
            at + Vec2::new(tw + 8.0, 8.0),
            Align2::LEFT_TOP,
            now.format("%S").to_string(),
            FontId::proportional(20.0),
            p.subtle,
        );
        painter.text(
            at + Vec2::new(0.0, size + 10.0),
            Align2::LEFT_TOP,
            format!(
                "{}  ·  Local UTC{}",
                now.format("%A, %d %B"),
                now.format("%:z")
            ),
            FontId::proportional(14.0),
            p.muted,
        );
        let width = available.clamp(200.0, 500.0);
        let row_height = 42.0;
        let line_y = at.y + size + 40.0;
        painter.line_segment(
            [Pos2::new(at.x, line_y), Pos2::new(at.x + width, line_y)],
            Stroke::new(1.0, p.edge),
        );
        let world = [
            ("New York", chrono_tz::America::New_York),
            ("London", chrono_tz::Europe::London),
            ("Frankfurt", chrono_tz::Europe::Berlin),
            ("Hong Kong", chrono_tz::Asia::Hong_Kong),
            ("Tokyo", chrono_tz::Asia::Tokyo),
            ("Sydney", chrono_tz::Australia::Sydney),
        ];
        let utc = now.with_timezone(&Utc);
        for (i, (name, tz)) in world.into_iter().enumerate() {
            let city = utc.with_timezone(&tz);
            let pos = Pos2::new(
                at.x + (i % 3) as f32 * width / 3.0,
                line_y + 10.0 + (i / 3) as f32 * row_height,
            );
            painter.text(
                pos,
                Align2::LEFT_TOP,
                name,
                FontId::proportional(11.5),
                p.muted,
            );
            let time = city.format("%H:%M").to_string();
            painter.text(
                pos + Vec2::new(0.0, 14.5),
                Align2::LEFT_TOP,
                &time,
                FontId::proportional(18.0),
                p.text,
            );
            let offset =
                (city.offset().fix().local_minus_utc() - now.offset().local_minus_utc()) / 60;
            let note = if city.date_naive() < now.date_naive() {
                "Yesterday".into()
            } else if city.date_naive() > now.date_naive() {
                "Tomorrow".into()
            } else if offset == 0 {
                "Same time".into()
            } else {
                format!("{:+}h", offset as f32 / 60.0)
            };
            painter.text(
                pos + Vec2::new(56.0, 18.5),
                Align2::LEFT_TOP,
                note,
                FontId::proportional(10.0),
                p.subtle,
            );
        }
    }

    fn manager(&mut self, ui: &mut egui::Ui, p: Palette) {
        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.heading("Workspaces");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button("+ New workspace").clicked() {
                    self.new_workspace();
                }
                ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search workspaces"));
            });
        });
        ui.label(
            RichText::new(
                "Saved Host layouts (preview + rename) · Scratch layouts can be explicitly saved",
            )
            .small()
            .color(p.muted),
        );
        if !self.catalog.workspaces.unreadable.is_empty() {
            ui.colored_label(
                p.ember_text,
                format!(
                    "{} unreadable workspace files",
                    self.catalog.workspaces.unreadable.len()
                ),
            );
        }
        let list: Vec<_> = self
            .catalog
            .workspaces
            .saved
            .iter()
            .filter(|x| x.name.to_lowercase().contains(&self.query.to_lowercase()))
            .cloned()
            .collect();
        if list.is_empty() {
            ui.add_space(25.0);
            ui.label(if self.fetching {
                "Loading saved workspaces…"
            } else if self.ready {
                "No matching saved workspaces"
            } else {
                "Host catalog unavailable"
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for info in list {
                egui::Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.edge))
                    .corner_radius(10)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(112.0, 66.0), Sense::hover());
                            paint_summary(ui.painter(), r, info.summary.as_ref(), p);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&info.name).strong().size(16.0));
                                ui.label(
                                    RichText::new(saved_when(&info.saved_at))
                                        .small()
                                        .color(p.muted),
                                )
                                .on_hover_text(&info.saved_at);
                                let open = self
                                    .catalog
                                    .open
                                    .iter()
                                    .find(|x| x.workspace_id == info.workspace_id);
                                if let Some(open) = open {
                                    ui.colored_label(
                                        p.ember_text,
                                        if open.unsaved == Some(true) {
                                            "Open on Host · unsaved changes not included"
                                        } else if open.has_window {
                                            "Open in another TALYX window · saved preview only"
                                        } else {
                                            "Open on Host · no ordinary window"
                                        },
                                    );
                                }
                                if let Some(local) =
                                    self.workspaces.iter().find(|w| w.id == info.workspace_id)
                                {
                                    let label = match self
                                        .catalog
                                        .preview_state(local, self.catalog_valid)
                                    {
                                        PreviewState::Current { .. } => "Native preview open",
                                        PreviewState::Reload(_) => "Native preview needs reload",
                                        PreviewState::Reopen(_) => "Native preview needs reopen",
                                        PreviewState::Unavailable(_) => {
                                            "Native preview unavailable"
                                        }
                                    };
                                    ui.label(RichText::new(label).small().color(p.muted));
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                let action = self
                                    .workspaces
                                    .iter()
                                    .find(|w| w.id == info.workspace_id)
                                    .map(|w| self.catalog.preview_state(w, self.catalog_valid));
                                let label = match action {
                                    Some(PreviewState::Current { .. }) => "Focus preview",
                                    Some(PreviewState::Reload(_)) => "Reload preview",
                                    Some(PreviewState::Reopen(_)) => "Reopen preview",
                                    _ => "Open workspace",
                                };
                                if ui
                                    .add_enabled(
                                        self.catalog_valid
                                            && !self.loading_workspace
                                            && !matches!(
                                                action,
                                                Some(PreviewState::Unavailable(_))
                                            ),
                                        egui::Button::new(label),
                                    )
                                    .clicked()
                                {
                                    self.open_saved(&info);
                                }
                                if ui
                                    .add_enabled(
                                        self.endpoint.is_some()
                                            && self.catalog_valid
                                            && !self.fetching,
                                        egui::Button::new("Rename"),
                                    )
                                    .clicked()
                                {
                                    self.name_dialog = Some(NameDialog {
                                        action: NameAction::Rename(info.clone()),
                                        name: info.name.clone(),
                                        error: None,
                                    });
                                }
                            });
                        });
                    });
            }
            if self.catalog.open.iter().any(|o| o.snapshot_id.is_none()) {
                ui.label(RichText::new("Unsaved Host workspaces").strong());
                for open in self.catalog.open.iter().filter(|o| o.snapshot_id.is_none()) {
                    ui.label(format!(
                        "{} · not available in saved preview",
                        open.name.as_deref().unwrap_or("Untitled")
                    ));
                }
            }
            for w in self.workspaces.clone().iter().filter(|w| {
                w.saved
                    && !self
                        .catalog
                        .workspaces
                        .saved
                        .iter()
                        .any(|i| i.workspace_id == w.id)
            }) {
                if ui
                    .button(format!("{} · unavailable native tab", w.title))
                    .clicked()
                {
                    self.active = Some(w.id.clone());
                    self.screen = Screen::Workspace;
                }
            }
            for w in self.workspaces.clone().iter().filter(|w| !w.saved) {
                if ui
                    .button(format!("{} · Scratch preview", w.title))
                    .clicked()
                {
                    self.active = Some(w.id.clone());
                    self.screen = Screen::Workspace;
                }
            }
        });
    }

    fn community(&mut self, ui: &mut egui::Ui, p: Palette) {
        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.heading("Community · Installed");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if self.community_detail.is_none() {
                    ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search modules"));
                }
            });
        });
        ui.label(RichText::new("Installed · Host manifest and runtime state. Discover, install and module management not migrated.").small().color(p.muted));
        if !self.catalog_valid {
            ui.colored_label(
                p.danger,
                "Host status unverified · last catalog is read-only",
            );
        }
        if let Some(id) = self.community_detail.clone() {
            if ui.button("‹ Back to installed modules").clicked()
                || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.community_detail = None;
                self.capability_view = false;
                self.capabilities = None;
                return;
            }
            let available = self.catalog_valid
                && self.catalog.modules.iter().any(|m| {
                    m.id == id && CapabilityScope::new(&self.catalog.boot_id, m).is_some()
                });
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(!self.capability_view, "Overview")
                    .clicked()
                {
                    self.capability_view = false;
                    self.capabilities = None;
                }
                if ui
                    .add_enabled(
                        available,
                        egui::Button::new("Panels & capabilities").selected(self.capability_view),
                    )
                    .clicked()
                {
                    self.capability_view = true;
                    self.load_capabilities();
                }
            });
            if self.capability_view {
                ui.heading(format!("{id} · Panels & capabilities"));
                self.show_capabilities(ui, p, available);
                return;
            }
            if let Some(module) = self.catalog.module_rows().find(|m| m.id == id) {
                ui.add_space(8.);
                egui::Frame::new().fill(p.card).stroke(Stroke::new(1., p.edge))
                    .corner_radius(10).inner_margin(18).show(ui, |ui| {
                        ui.heading(&module.name);
                        ui.label(RichText::new(&module.id).monospace().color(p.muted));
                        ui.label(format!("Version: {}", if module.version.is_empty() {"Unavailable"} else {&module.version}));
                        ui.label(format!("Source: {}", module.source));
                        ui.label(format!("Runtime: {}", if !self.catalog_valid {"Unverified"} else if !module.enabled {"Disabled"} else {&module.state}));
                        if module.unreadable() {
                            ui.colored_label(p.danger, "Manifest unreadable · no launcher");
                        }
                        if self.catalog_valid && let Some(pid) = module.pid {
                            ui.label(format!("Process: {pid}"));
                        }
                        if !module.description.is_empty() {
                            ui.label(&module.description);
                        }
                        if let Some(problem) = &module.problem {
                            ui.colored_label(if self.catalog_valid {p.danger} else {p.muted}, problem);
                        }
                        ui.separator();
                        ui.label(RichText::new("Read-only diagnostic · original Host module lifecycle is unchanged.").small().color(p.muted));
                    });
            } else {
                ui.colored_label(
                    p.muted,
                    "This exact module no longer appears in the Host catalog.",
                );
            }
            return;
        }
        let faults = self.catalog.module_rows().filter(|m| m.attention()).count();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.community_attention, false, "All installed");
            ui.add_enabled_ui(self.catalog_valid, |ui| {
                ui.selectable_value(
                    &mut self.community_attention,
                    true,
                    if self.catalog_valid {
                        format!("Needs attention ({faults})")
                    } else {
                        "Needs attention · unverified".into()
                    },
                );
            });
            if self.community_attention && !self.catalog_valid {
                ui.label(
                    RichText::new("Attention unavailable until Host verification")
                        .small()
                        .color(p.muted),
                );
            }
        });
        if self.community_attention && !self.catalog_valid {
            return;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let query = self.query.to_lowercase();
            let rows: Vec<_> = self
                .catalog
                .module_rows()
                .filter(|m| {
                    m.id != "platform"
                        && (!self.community_attention || m.attention())
                        && format!("{} {} {} {}", m.name, m.id, m.description, m.source)
                            .to_lowercase()
                            .contains(&query)
                })
                .cloned()
                .collect();
            if rows.is_empty() {
                ui.label(
                    RichText::new(if self.community_attention {
                        "No verified module failures"
                    } else {
                        "No matching installed modules"
                    })
                    .color(p.muted),
                );
            }
            for module in rows {
                egui::Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.edge))
                    .corner_radius(10)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(45.0), Sense::hover());
                            ui.painter().rect_filled(r, 9, p.raised);
                            module_glyph(
                                ui.painter(),
                                r.center(),
                                24.,
                                module.icon(),
                                p.ember_text,
                            );
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  {}",
                                        module.name,
                                        if module.version.is_empty() {
                                            String::new()
                                        } else {
                                            format!("v{}", module.version)
                                        }
                                    ))
                                    .strong(),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        module.source,
                                        if !self.catalog_valid {
                                            "Unverified"
                                        } else if !module.enabled {
                                            "disabled"
                                        } else if module.unreadable() {
                                            "manifest unreadable"
                                        } else {
                                            &module.state
                                        }
                                    ))
                                    .small()
                                    .color(
                                        if !self.catalog_valid {
                                            p.muted
                                        } else if module.attention() {
                                            p.danger
                                        } else if module.state == "ready" {
                                            p.success
                                        } else {
                                            p.muted
                                        },
                                    ),
                                );
                                ui.label(&module.description);
                                if let Some(problem) = &module.problem {
                                    ui.colored_label(
                                        if self.catalog_valid {
                                            p.danger
                                        } else {
                                            p.muted
                                        },
                                        problem.lines().next().unwrap_or(""),
                                    );
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Details").clicked() {
                                    self.community_detail = Some(module.id.clone());
                                    self.capability_view = false;
                                    self.capabilities = None;
                                }
                                if ui
                                    .add_enabled(
                                        self.catalog_valid && module.can_launch_preview(),
                                        egui::Button::new("Launch preview"),
                                    )
                                    .clicked()
                                {
                                    self.new_workspace();
                                    self.serial += 1;
                                    if let Some(w) = self.workspaces.last_mut() {
                                        w.title = format!("{} workspace", module.name);
                                        w.add_panel(format!("p-{}", self.serial), &module);
                                    }
                                }
                            });
                        });
                    });
            }
        });
    }

    fn show_capabilities(&mut self, ui: &mut egui::Ui, p: Palette, available: bool) {
        ui.label(
            RichText::new("Declared metadata only · not a permission grant or executable action.")
                .small()
                .color(p.muted),
        );
        if !available {
            ui.colored_label(
                p.danger,
                "Capabilities unavailable until the exact Host definition is verified.",
            );
            return;
        }
        if self.capabilities.is_none() {
            ui.label("Definition changed · reload to inspect its current metadata.");
            if ui.button("Reload capabilities").clicked() {
                self.load_capabilities();
            }
            return;
        }
        let Some((_, _, value)) = self.capabilities.as_ref() else {
            return;
        };
        match value {
            None => {
                ui.spinner();
                ui.label("Reading exact Host definition…");
            }
            Some(Err(error)) => {
                ui.colored_label(p.danger, error);
                if ui.button("Retry metadata").clicked() {
                    self.load_capabilities();
                }
            }
            Some(Ok(data)) => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading(format!("Workspace panels ({})", data.panels.len()));
                    if data.panels.is_empty() {
                        ui.label("None");
                    }
                    for panel in &data.panels {
                        ui.label(format!(
                            "{} · {}{}",
                            panel.name,
                            panel.title,
                            if panel.launcher { " · launcher" } else { "" }
                        ));
                    }
                    ui.separator();
                    ui.heading(format!("Declared actions ({})", data.actions.len()));
                    if data.actions.is_empty() {
                        ui.label("None");
                    }
                    for action in &data.actions {
                        egui::Frame::new()
                            .fill(p.card)
                            .stroke(Stroke::new(1., p.edge))
                            .corner_radius(8)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.label(RichText::new(&action.name).monospace().strong());
                                ui.label(
                                    RichText::new(format!(
                                        "Effects: {} · Task: {} · Callers: {}",
                                        action.effects.join(", "),
                                        if action.task { "yes" } else { "no" },
                                        action
                                            .callers
                                            .as_ref()
                                            .map(|v| v.join(", "))
                                            .unwrap_or_else(|| "not declared".into())
                                    ))
                                    .small()
                                    .color(p.muted),
                                );
                                if !action.description.is_empty() {
                                    ui.label(&action.description);
                                }
                            });
                    }
                });
            }
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui, p: Palette) {
        let fixture_mode = self.fixture_mode();
        #[cfg(feature = "fixture-native-plugins")]
        let product_mode = self.product_preview.is_some();
        #[cfg(not(feature = "fixture-native-plugins"))]
        let product_mode = false;
        #[cfg(feature = "fixture-quant-preview")]
        let quant_mode = self.quant_preview.is_some();
        #[cfg(not(feature = "fixture-quant-preview"))]
        let quant_mode = false;
        #[cfg(feature = "fixture-agent-preview")]
        let agent_mode = self.agent_preview.is_some();
        #[cfg(not(feature = "fixture-agent-preview"))]
        let agent_mode = false;
        #[cfg(feature = "fixture-developer-preview")]
        let developer_mode = self.developer_preview.is_some();
        #[cfg(not(feature = "fixture-developer-preview"))]
        let developer_mode = false;
        #[cfg(feature = "fixture-native-editor")]
        let editor_mode = self.mixed_fixture.is_some();
        #[cfg(not(feature = "fixture-native-editor"))]
        let editor_mode = false;
        ui.horizontal_wrapped(|ui| {
            let mut remove = None;
            for w in &self.workspaces {
                let label = if matches!(
                    self.catalog.preview_state(w, self.catalog_valid),
                    PreviewState::Current { .. }
                ) {
                    w.title.clone()
                } else {
                    format!("{} · unavailable", w.title)
                };
                if ui
                    .selectable_label(self.active.as_ref() == Some(&w.id), label)
                    .clicked()
                {
                    self.active = Some(w.id.clone());
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Close native preview only")
                    .clicked()
                {
                    remove = Some(w.id.clone());
                }
            }
            #[cfg(feature = "fixture-native-editor")]
            if remove.is_some() && self.request_departure(DepartureTarget::CloseTab, ui.ctx()) {
                remove = None;
            }
            if let Some(id) = remove {
                self.workspaces.retain(|w| w.id != id);
                if self.active.as_ref() == Some(&id) {
                    self.active = self.workspaces.last().map(|w| w.id.clone());
                }
            }
            if ui
                .add_enabled(!fixture_mode, egui::Button::new("+"))
                .clicked()
            {
                self.new_workspace();
            }
        });
        let Some(w) = self
            .workspaces
            .iter_mut()
            .find(|w| Some(&w.id) == self.active.as_ref())
        else {
            self.screen = Screen::Home;
            return;
        };
        let preview_state = self.catalog.preview_state(w, self.catalog_valid);
        if self.preflight.as_ref().is_some_and(|attempt| {
            w.info.as_ref() != Some(&attempt.info)
                || !matches!(
                    preview_state,
                    PreviewState::Current {
                        ordinary_busy: false
                    }
                )
        }) {
            self.preflight = None;
        }
        if self.inventory_review.as_ref().is_some_and(|review| {
            w.info.as_ref() != Some(&review.info)
                || !matches!(
                    preview_state,
                    PreviewState::Current {
                        ordinary_busy: false
                    }
                )
        }) {
            self.inventory_review = None;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading(&w.title);
            ui.label(
                RichText::new(if product_mode {"Actual native plugin workspace · original Host"} else if self.integrated_preview {
                    "Integrated saved workspace · compatibility preview"
                } else if editor_mode {
                    "Explicit disposable mixed editor"
                } else if quant_mode {
                    "Explicit saved Quant preview · read-only"
                } else if agent_mode {
                    "Explicit saved Agent metadata · read-only"
                } else if developer_mode {
                    "Explicit saved Developer reference · read-only"
                } else if fixture_mode {
                    "Explicit restored mixed preview · read-only"
                } else if w.saved {
                    "Read-only saved layout"
                } else {
                    "Unsaved native scratch"
                })
                .color(p.ember_text),
            );
            if !w.saved && ui.button("Rename scratch").clicked() {
                self.name_dialog = Some(NameDialog {
                    action: NameAction::LocalRename(w.id.clone()),
                    name: w.title.clone(),
                    error: None,
                });
            }
            if !w.saved
                && ui
                    .add_enabled(
                        self.endpoint.is_some() && !self.fetching,
                        egui::Button::new("Save new layout"),
                    )
                    .clicked()
            {
                self.name_dialog = Some(NameDialog {
                    action: NameAction::Save(w.clone()),
                    name: w.title.clone(),
                    error: None,
                });
            }
            #[cfg(feature = "fixture-workspace-preview")]
            if self.integrated_preview && let (Some(info),Some(endpoint))=(&w.info,&self.endpoint) {
                let ready=self.native_owner.as_ref().is_some_and(|(old,owner)|old==info&&owner.is_ready());
                if ui.add_enabled(!self.layout_pending && self.layout_ticket.is_some() && self.layout_review.is_none()
                    && ready && matches!(preview_state,PreviewState::Current{ordinary_busy:false}),
                    egui::Button::new("Save Dock layout")).on_hover_text("Only divider geometry; module state unchanged").clicked() {
                    self.layout_review=w.grid().map(|grid|grid.encode());
                }
                if ui.add_enabled(!self.focusing_original && !self.layout_pending && self.layout_review.is_none() && self.catalog_valid
                    && matches!(preview_state,PreviewState::Current{..}),
                    egui::Button::new("Open in original TALYX"))
                    .on_hover_text("Use the existing actual TALYX shell window and its original business-module UI")
                    .clicked()
                {
                    self.focusing_original=true;
                    bridge::focus_original(endpoint.clone(),info.clone(),self.tx.clone());
                }
            }
            if let Some(info) = &w.info && !fixture_mode {
                if ui
                    .add_enabled(
                        self.endpoint.is_some()
                            && self.catalog_valid
                            && !self.fetching
                            && self.preflight.is_none()
                            && self.inventory_review.is_none()
                            && matches!(preview_state, PreviewState::Current { .. }),
                        egui::Button::new("Rename on Host"),
                    )
                    .clicked()
                {
                    self.name_dialog = Some(NameDialog {
                        action: NameAction::Rename(info.clone()),
                        name: info.name.clone(),
                        error: None,
                    });
                }
                // Only actual eframe presentation can own this diagnostic.
                let compatible=w.panels.len()==1 && w.panels[0].module()=="chart"
                    && w.panels[0].panel_type()==Some("chart.main");
                let owner_ready=self.native_owner.as_ref().is_some_and(|(same,owner)|same==info && owner.is_ready());
                if ui.add_enabled(compatible && owner_ready && self.preflight.is_none() && self.inventory_review.is_none()
                    && matches!(preview_state,PreviewState::Current{ordinary_busy:false}),
                    egui::Button::new("Verify saved state"))
                    .on_disabled_hover_text("Requires one verified saved Chart panel and actual idle native presentation")
                    .clicked()
                {
                    self.registry.dispose_all(); // retire only our observer/canvas
                    self.preflight=Some(WorkspacePreflight{info:info.clone(),state:PreflightState::Confirm});
                }
                if ui.add_enabled(self.preflight.is_none() && self.inventory_review.is_none()
                    && matches!(preview_state,PreviewState::Current{ordinary_busy:false}),
                    egui::Button::new("Review save participants")).clicked()
                {
                    self.registry.dispose_all();
                    self.inventory_review=Some(InventoryReview{info:info.clone(),
                        inventory:WorkspaceInventory::inspect(w,&self.catalog),state:InventoryState::Review,mounted:None,mount_error:None});
                }
            }
        });
        #[cfg(feature = "fixture-native-editor")]
        if let Some(fixture) = &self.mixed_fixture {
            fixture.editor.status_ui(ui);
        }
        #[cfg(feature = "fixture-native-plugins")]
        if let Some(product) = &mut self.product_preview {
            if product.save_ui(ui, w.grid().map(|g| g.encode()), w.selected.clone()) {
                return;
            }
        }
        if !matches!(preview_state, PreviewState::Current { .. }) {
            self.registry.dispose_all();
            let (reason, next) = match preview_state {
                PreviewState::Reload(info) => (
                    "Saved workspace or Host generation changed. Reload the current verified snapshot.",
                    Some((info, "Reload saved preview")),
                ),
                PreviewState::Reopen(info) => (
                    "Workspace closed on Host. Reopen it explicitly to resume native preview.",
                    Some((info, "Reopen saved preview")),
                ),
                PreviewState::Unavailable(reason) => (reason, None),
                PreviewState::Current { .. } => unreachable!(),
            };
            egui::Frame::new().fill(p.card).stroke(Stroke::new(1.,p.ember)).corner_radius(8).inner_margin(18).show(ui,|ui|{
                ui.heading("Preview unavailable");
                ui.colored_label(p.ember_text,reason);
                ui.label("Old panels and live data are hidden. No Host window is closed or overwritten.");
            });
            if let Some((info, label)) = next {
                if ui
                    .add_enabled(
                        !self.loading_workspace && !editor_mode,
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    self.open_saved(&info);
                }
            } else if ui
                .add_enabled(!self.fetching, egui::Button::new("Refresh catalog"))
                .clicked()
            {
                self.refresh();
            }
            return;
        }
        if let Some(review) = self.inventory_review.as_mut() {
            self.registry.dispose_all();
            let owner = self
                .native_owner
                .as_ref()
                .filter(|(info, _)| info == &review.info)
                .map(|(_, owner)| owner);
            let ready = owner.is_some_and(|worker| worker.is_ready());
            if matches!(review.state, InventoryState::Running) {
                if let Some(result) = owner.and_then(|worker| worker.take_inventory()) {
                    review.state = InventoryState::Finished(result);
                } else if !ready {
                    review.state = InventoryState::Finished(Err(
                        "Native presentation lost; inventory retired".into(),
                    ));
                }
            }
            if !ready && matches!(review.state, InventoryState::Finished(Ok(_))) {
                review.state = InventoryState::Finished(Err(
                    "Native presentation changed; previous inventory expired".into(),
                ));
                review.mounted = None;
            }
            let mut dismiss = false;
            egui::Frame::new().fill(p.card).stroke(Stroke::new(1.,p.edge)).corner_radius(10).inner_margin(18).show(ui,|ui|{
                ui.heading("Workspace save participants · read-only");
                ui.label("Local Chart preview paused. Saved inventory is not a mounted editor capture.");
                ui.colored_label(p.ember_text,format!("0 / {} mounted editor participants verified · Save blocked",review.inventory.rows.len()));
                for row in &review.inventory.rows{
                    ui.label(format!("{} · {} — {}",row.panel,row.module,row.detail));
                }
                if review.inventory.blockers.is_empty(){
                    ui.label("All saved Chart panel manifests are parsed; actual persisted inventory still needs Host verification.");
                }else{
                    for blocker in &review.inventory.blockers{ui.colored_label(p.danger,blocker);}
                }
                match &review.state{
                    InventoryState::Review=>{
                        if ui.add_enabled(ready && review.inventory.expected.is_some(),egui::Button::new("Confirm persisted inventory read")).clicked(){
                            review.state=match owner.unwrap().request_inventory(review.inventory.expected.clone().unwrap()){
                                Ok(())=>InventoryState::Running,Err(error)=>InventoryState::Finished(Err(error)),
                            };
                        }
                    }
                    InventoryState::Running=>{ui.spinner();ui.label("Checking original Host complete saved Chart inventory…");}
                    InventoryState::Finished(Ok(charts))=>{
                        ui.colored_label(p.success,format!("Complete persisted inventory verified: {} Charts",charts.len()));
                        for (index, chart) in charts.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} · revision {}",chart.chart_id,chart.revision));
                                if ui.add_enabled(ready && review.mounted.is_none(),
                                    egui::Button::new(format!("Inspect scope {}", index+1))).clicked() {
                                    match owner.unwrap().mount_read_scope(charts.clone(), chart.clone()) {
                                        Ok(handle) => { review.mounted = Some(handle); review.mount_error = None; }
                                        Err(error) => { review.mount_error = Some(error); }
                                    }
                                }
                            });
                        }
                    }
                    InventoryState::Finished(Err(error))=>{ui.colored_label(p.danger,format!("Inventory refused: {error}"));}
                }
                if let Some(error) = &review.mount_error { ui.colored_label(p.danger, error); }
                if let Some(handle) = &review.mounted {
                    let mut clear = false;
                    ui.separator();
                    ui.label("Actual selected module stream · read-only, not a mounted editor");
                    match handle.status() {
                        bridge::MountedReadStatus::Pending => {
                            ui.spinner();
                            ui.label("Waiting for exact module fence; previous scope hidden.");
                            if ui.button("Release scope").clicked() { handle.stop(); }
                        }
                        bridge::MountedReadStatus::Active(proof) => {
                            ui.colored_label(p.success,format!("Read scope mounted · Chart epoch {} · fence {}",proof.epoch,proof.fence_sequence));
                            ui.label(format!("{} · revision {} · worker PID {}",proof.chart.chart_id,proof.chart.revision,proof.worker_pid));
                            ui.label(format!("Host {} · presentation {} · module {}",proof.boot.chars().take(8).collect::<String>(),&proof.presentation[..8],&proof.module_generation[..8]))
                                .on_hover_text(format!("Host {}
Presentation {}
Module {}
Worker digest {}",proof.boot,proof.presentation,proof.module_generation,proof.worker_digest));
                            ui.label("Exact saved workspace revision verified").on_hover_text(proof.workspace_revision.as_str().unwrap_or("Unsaved"));
                            ui.label("One confirmed read; cancel-only probes · expires after 2 minutes.");
                            if ui.button("Release scope").clicked() { handle.stop(); }
                        }
                        bridge::MountedReadStatus::Ended(reason) => {
                            ui.colored_label(p.ember_text,format!("Read scope retired: {reason}"));
                            if ui.button("Inspect another").clicked() { clear = true; }
                        }
                    }
                    if clear { review.mounted = None; }
                }
                ui.label(RichText::new("Write authorization: false. No flush, adoption, onSaved or save.").color(p.ember_text));
                if !matches!(review.state,InventoryState::Running) && ui.button("Return to saved preview").clicked(){dismiss=true;}
            });
            if dismiss {
                self.inventory_review = None;
            }
            return;
        }
        if let Some(attempt) = self.preflight.as_mut() {
            self.registry.dispose_all();
            let owner = self
                .native_owner
                .as_ref()
                .filter(|(info, _)| info == &attempt.info)
                .map(|(_, owner)| owner);
            let ready = owner.is_some_and(|worker| worker.is_ready());
            if matches!(attempt.state, PreflightState::Running) {
                if let Some(result) = owner.and_then(|worker| worker.take_preflight()) {
                    attempt.state = PreflightState::Finished(result);
                } else if !ready {
                    attempt.state = PreflightState::Finished(Err(
                        "Native presentation lost; diagnostic retired".into(),
                    ));
                }
            }
            if !ready && matches!(attempt.state, PreflightState::Finished(Ok(_))) {
                attempt.state = PreflightState::Finished(Err(
                    "Native presentation changed; previous diagnostic expired".into(),
                ));
            }
            let mut dismiss = false;
            egui::Frame::new().fill(p.card).stroke(Stroke::new(1.,p.edge)).corner_radius(10).inner_margin(18).show(ui,|ui|{
                ui.heading("Saved-state diagnostic · read-only");
                ui.label("Local Chart preview paused. Verify the exact saved revision and real module inventory.");
                ui.label(RichText::new("This is not Save, module flush, onSaved, or permission to overwrite. No workspace data will be written.").small().color(p.muted));
                match &attempt.state {
                    PreflightState::Confirm=>{
                        ui.label("Confirm a one-time read-only capture and acknowledgment. Ordinary Host windows retain priority.");
                        if ui.add_enabled(ready,egui::Button::new("Confirm read-only check")).clicked(){
                            attempt.state=match owner.unwrap().request_preflight(){
                                Ok(())=>PreflightState::Running,
                                Err(error)=>PreflightState::Finished(Err(error)),
                            };
                        }
                        if ui.button("Cancel diagnostic").clicked(){dismiss=true;}
                    }
                    PreflightState::Running=>{ui.spinner();ui.label("Checking actual saved snapshot and Chart inventory…");}
                    PreflightState::Finished(Ok(receipt))=>{
                        ui.colored_label(p.success,"Point-in-time saved state verified");
                        ui.label(format!("Chart: {} · revision {}",receipt.chart_id,receipt.chart_revision));
                        ui.label(format!("Confirmed read {} · independent acknowledgment {}",receipt.read_sequence,receipt.verification_sequence));
                        ui.label(RichText::new("Write authorization: false · existing workspace remains read-only").color(p.ember_text));
                        if ui.button("Return to saved preview").clicked(){dismiss=true;}
                    }
                    PreflightState::Finished(Err(error))=>{
                        ui.colored_label(p.danger,format!("Diagnostic refused: {error}"));
                        ui.label("Nothing was saved; reopen the current verified preview before retrying.");
                        if ui.button("Return to saved preview").clicked(){dismiss=true;}
                    }
                }
            });
            if dismiss {
                self.preflight = None;
            }
            return;
        }
        if w.saved {
            #[cfg(feature = "fixture-native-plugins")]
            let actual_owner = self
                .product_preview
                .as_ref()
                .is_some_and(|p| p.actual_owner());
            #[cfg(not(feature = "fixture-native-plugins"))]
            let actual_owner = false;
            if actual_owner {
                ui.colored_label(
                    p.success,
                    "Original Host confirms this actual native workspace window",
                );
            } else if matches!(
                preview_state,
                PreviewState::Current {
                    ordinary_busy: true
                }
            ) {
                ui.colored_label(
                    p.ember_text,
                    "Another Host window or unsaved session is active · saved layout only",
                );
            }
            ui.label(RichText::new(if product_mode {"Saved v6 Dock · actual independent native plugin mounts · scoped workspace save"}
                else if self.integrated_preview {"Saved v6 Dock · five original module scopes · divider geometry only"}
                else if quant_mode {"Saved v6 Dock · exact Quant scope · read-only local selection"}
                else if agent_mode {"Saved v6 Dock · exact Agent metadata scope · no conversation content"}
                else if developer_mode {"Saved v6 Dock · exact Developer reference scope · no source access"}
                else if fixture_mode {"Saved v6 Dock · exact Chart + Market fixture · local divider resize only"}
                else {"Native layout preview · drag dividers to resize locally; saved workspace remains untouched."}).small().color(p.muted));
            if let Some(err) = &w.dock_error {
                ui.label(
                    RichText::new(format!("Grid preview unavailable: {err}"))
                        .small()
                        .color(p.muted),
                );
                let (r, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width().min(680.0), 180.),
                    Sense::hover(),
                );
                paint_summary(ui.painter(), r, w.preview.as_ref(), p);
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Layout:");
                for (mode, label) in [
                    (LayoutMode::Tabbed, "Tabs"),
                    (LayoutMode::Columns, "Columns"),
                    (LayoutMode::Rows, "Rows"),
                ] {
                    if ui
                        .selectable_label(w.mode == mode && w.dock.is_none(), label)
                        .clicked()
                    {
                        w.preset(mode);
                    }
                }
                ui.label(
                    RichText::new("Drag tabs to split / stack · Drag dividers to resize")
                        .small()
                        .color(p.muted),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Add module:");
                for module in self.catalog.modules.iter().filter(|m| m.launcher()) {
                    if ui
                        .add_enabled(
                            self.catalog_valid && module.can_launch_preview(),
                            egui::Button::new(&module.name),
                        )
                        .clicked()
                    {
                        self.serial += 1;
                        w.add_panel(format!("p-{}", self.serial), module);
                    }
                }
                if self.catalog.modules.is_empty() {
                    ui.label("Connect to Host to see installed modules.");
                }
            });
        }
        let (body, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), ui.available_height().max(90.0)),
            Sense::hover(),
        );
        #[cfg(test)]
        {
            self.dock_body = Some(body);
        }
        let painter = ui.painter_at(body);
        painter.rect(
            body,
            8,
            p.panel,
            Stroke::new(1., p.edge),
            StrokeKind::Inside,
        );
        let Some(grid) = w.grid() else {
            self.registry.dispose_all();
            painter.text(
                body.center(),
                Align2::CENTER_CENTER,
                if w.saved && w.dock_error.is_some() {
                    "Unsupported saved grid · layout unchanged"
                } else {
                    "Empty workspace"
                },
                FontId::proportional(18.),
                p.muted,
            );
            return;
        };
        let mut visible_instances = HashSet::new();
        let mut select = None;
        let mut remove = None;
        let mut drop_target = None;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        for g in grid.groups() {
            let r = normalized_rect(body, g.rect).shrink(3.);
            if r.width() < 10. || r.height() < 10. {
                continue;
            }
            let selected = w.selected.as_ref().is_some_and(|id| g.tabs.contains(id));
            painter.rect(
                r,
                5,
                p.card,
                Stroke::new(1., if selected { p.ember } else { p.edge }),
                StrokeKind::Inside,
            );
            let bar =
                Rect::from_min_max(r.min, Pos2::new(r.right(), (r.top() + 30.).min(r.bottom())));
            let mut x = bar.left() + 5.;
            for id in &g.tabs {
                let Some(panel) = w.panels.iter().find(|p| &p.id == id) else {
                    continue;
                };
                let width = (panel.label().chars().count() as f32 * 7. + 36.).clamp(48., 175.);
                let tab = Rect::from_min_max(
                    Pos2::new(x, bar.top() + 3.),
                    Pos2::new((x + width).min(bar.right()), bar.bottom() - 2.),
                );
                if tab.width() < 12. {
                    break;
                }
                let clip = painter.with_clip_rect(tab);
                let active = id == &g.active;
                clip.rect_filled(tab, 4, if active { p.panel } else { p.card });
                clip.text(
                    tab.left_center() + Vec2::new(8., 0.),
                    Align2::LEFT_CENTER,
                    panel.label(),
                    FontId::proportional(12.),
                    if active { p.text } else { p.muted },
                );
                let tab_hit = if !w.saved {
                    Rect::from_min_max(
                        tab.min,
                        Pos2::new((tab.right() - 20.).max(tab.left()), tab.bottom()),
                    )
                } else {
                    tab
                };
                let response = ui.interact(
                    tab_hit,
                    ui.scope_id().with((&w.id, id, "dock-tab")),
                    if w.saved {
                        Sense::click()
                    } else {
                        Sense::click_and_drag()
                    },
                );
                if response.clicked() {
                    select = Some(id.clone());
                }
                if response.drag_started() && !w.saved {
                    self.dragged_tab = Some((w.id.clone(), id.clone()));
                }
                if !w.saved {
                    let close =
                        Rect::from_min_max(Pos2::new(tab.right() - 18., tab.top()), tab.max);
                    clip.text(
                        close.center(),
                        Align2::CENTER_CENTER,
                        "×",
                        FontId::proportional(13.),
                        p.muted,
                    );
                    if ui
                        .interact(
                            close,
                            ui.scope_id().with((&w.id, id, "dock-close")),
                            Sense::click(),
                        )
                        .clicked()
                    {
                        remove = Some(id.clone());
                    }
                }
                x = tab.right() + 3.;
            }
            painter.line_segment(
                [bar.left_bottom(), bar.right_bottom()],
                Stroke::new(1., p.edge),
            );
            let content = Rect::from_min_max(bar.left_bottom(), r.max);
            if let Some(panel) = w.panels.iter().find(|p| p.id == g.active) {
                #[cfg(feature = "fixture-native-plugins")]
                if let Some(product) = &mut self.product_preview {
                    let rect = content.shrink(10.);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt((&w.id, &panel.id, "actual-native-product"))
                            .max_rect(rect),
                        |child| {
                            child.set_clip_rect(rect);
                            if !product.panel(child, panel, w.selected.as_ref() == Some(&panel.id))
                            {
                                child.label("Unsupported actual native module mount");
                            }
                        },
                    );
                    continue;
                }
                #[cfg(feature = "fixture-quant-preview")]
                if let Some(preview) = &mut self.quant_preview
                    && (!self.integrated_preview || panel.kind == "module:quant")
                {
                    let rect = content.shrink(12.);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt((&w.id, &panel.id, "quant-read-only"))
                            .max_rect(rect),
                        |child| {
                            child.set_clip_rect(rect);
                            if panel.kind == "module:quant" {
                                preview.ui(child);
                            } else {
                                child.label("Unsupported Quant fixture panel");
                            }
                        },
                    );
                    continue; // no Chart registry/owner or mixed editor
                }
                #[cfg(feature = "fixture-agent-preview")]
                if let Some(preview) = &mut self.agent_preview
                    && (!self.integrated_preview || panel.kind == "module:agent")
                {
                    let rect = content.shrink(12.);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt((&w.id, &panel.id, "agent-read-only"))
                            .max_rect(rect),
                        |child| {
                            child.set_clip_rect(rect);
                            if panel.kind == "module:agent" {
                                preview.ui(child);
                            } else {
                                child.label("Unsupported Agent fixture panel");
                            }
                        },
                    );
                    continue; // no Chart registry/owner or mixed editor
                }
                #[cfg(feature = "fixture-developer-preview")]
                if let Some(preview) = &mut self.developer_preview
                    && (!self.integrated_preview || panel.kind == "module:developer")
                {
                    let rect = content.shrink(12.);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt((&w.id, &panel.id, "developer-read-only"))
                            .max_rect(rect),
                        |child| {
                            child.set_clip_rect(rect);
                            if panel.kind == "module:developer" {
                                preview.ui(child);
                            } else {
                                child.label("Unsupported Developer fixture panel");
                            }
                        },
                    );
                    continue; // no Chart registry/owner or mixed editor
                }
                #[cfg(feature = "fixture-native-editor")]
                if let Some(fixture) = &mut self.mixed_fixture {
                    let rect = content.shrink(10.);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt((&w.id, &panel.id, "disposable-mixed"))
                            .max_rect(rect),
                        |child| {
                            child.set_clip_rect(rect);
                            if panel.kind == "module:chart" {
                                fixture.editor.chart_ui(child);
                            } else if panel.kind == "module:market" {
                                fixture.editor.market_ui(child);
                            } else {
                                child.label("Unsupported disposable participant");
                            }
                        },
                    );
                    continue; // no competing registry/observer or ordinary native owner
                }
                #[cfg(feature = "fixture-native-editor")]
                if panel.kind == "module:market"
                    && let Some(preview) = &mut self.market_preview
                {
                    let rect = content.shrink(10.);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt((&w.id, &panel.id, "restored-market"))
                            .max_rect(rect),
                        |child| {
                            child.set_clip_rect(rect);
                            preview.ui(child);
                        },
                    );
                    continue;
                }
                let module = self.catalog.modules.iter().find(|m| m.id == panel.module());
                if let Some(key) = self
                    .registry
                    .bind(panel, &w.panels, w.info.as_ref(), module)
                {
                    visible_instances.insert(key.clone());
                    let mut request = false;
                    let other = self.registry.other_canvas(&key).map(|k| k.panel.clone());
                    let other_name = other
                        .as_ref()
                        .and_then(|id| w.panels.iter().find(|p| &p.id == id))
                        .map(|p| p.label().to_owned());

                    let mut open_canvas = None;
                    let mut close_canvas = false;
                    let rect = content.shrink(12.);
                    if rect.width() > 100. && rect.height() > 48. {
                        ui.scope_builder(egui::UiBuilder::new().id_salt((&w.id,&panel.id,"native-module")).max_rect(rect),|child|{
                            child.set_clip_rect(rect);
                            if let Some(canvas)=self.registry.canvas(&key){
                                if child.button("Back to Chart inventory").clicked(){close_canvas=true;}
                                canvas.ui(child);
                            }else{
                                child.label(RichText::new("Chart backend · read-only adapter").strong().color(p.text));
                                if let Some(name) = &other_name {
                                    child.label(RichText::new(format!("Live preview is in {name}. Close it before opening this panel.")).small().color(p.ember_text));
                                }
                                if let Some(instance)=self.registry.get(&key){
                                    if child.add_enabled(self.worker.is_some()&&self.registry.can_inspect(&key),egui::Button::new("Inspect Chart workspace")).clicked(){request=true;}
                                    match &instance.status{
                                        ModuleStatus::Ready=>{
                                            child.label(RichText::new("Read current chart inventory from the official Host process.").small().color(p.muted));
                                            if w.panels.len() > 1 && matches!(&instance.panel_scope,PanelScope::Bound { .. }) && self.worker.is_some() {request=true;}
                                        }
                                        ModuleStatus::Loading=>{child.spinner();child.label("Verifying Host workspace and module…");}
                                        ModuleStatus::Failed(err)=>{child.colored_label(p.ember_text,err);}
                                        ModuleStatus::Read(result)=>{
                                            match &instance.panel_scope {
                                                PanelScope::Bound { revisions, .. } => {
                                                    if w.panels.len() > 1 {
                                                        child.label(RichText::new(format!("{} / {} saved panel charts", result.total, revisions.len())).small().color(p.muted));
                                                    }
                                                    for id in revisions.keys().filter(|id| !result.charts.iter().any(|r| &r.chart_id==*id)) {
                                                        child.label(RichText::new(format!("Chart {id} unavailable")).small().color(p.ember_text));
                                                    }
                                                }
                                                PanelScope::LegacySingle => {child.label(RichText::new("Legacy single panel · unbound workspace inventory").small().color(p.muted));}
                                                PanelScope::Unavailable(_) => {}
                                            }
                                            child.label(RichText::new(format!("{} charts · process {} · read {}",result.total,result.observation.module.pid.unwrap_or_default(),result.observed_at.format("%H:%M:%S"))).small().color(p.muted));
                                            let blocked=result.observation.other_window||result.observation.unsaved;
                                            if result.observation.other_window {child.label(RichText::new("Another window is open; current backend inventory only. Native canvas disabled to avoid disrupting its active flow.").small().color(p.ember_text));}
                                            if result.observation.unsaved {child.label(RichText::new("Host reports unsaved changes; no write performed.").small().color(p.ember_text));}
                                            if result.observation.reconnected {child.label(RichText::new("Host bridge reconnected; read verified again.").small().color(p.muted));}
                                            egui::ScrollArea::vertical().id_salt("native-chart-inventory").max_height((rect.height()-145.).max(10.)).show(child,|child|{
                                                if result.total==0{child.label(if matches!(&instance.panel_scope,PanelScope::Bound { .. }){"No matching charts in this saved panel."}else{"No charts in this workspace."});}
                                                for row in &result.charts{
                                                    child.separator();
                                                    child.horizontal_wrapped(|child|{
                                                        let active = matches!(&instance.panel_scope, PanelScope::Bound { active, .. } if active == &row.chart_id);
                                                        child.label(RichText::new(format!("{} · {} · {}{}",row.symbol,row.timeframe,row.chart_type,if active && w.panels.len()>1{" · active"}else{""})).strong());
                                                        if child.add_enabled(!blocked&&other.is_none()&&instance.panel_scope.can_open(row)&&self.endpoint.is_some(),egui::Button::new("Open native canvas")).clicked(){open_canvas=Some(row.chart_id.clone());}
                                                    });
                                                    child.label(RichText::new(format!("{} · rev {} · {}",row.chart_id,row.revision,if row.saved{"saved"}else{"unsaved"})).small().color(p.muted));
                                                    if let Some(expected) = instance.panel_scope.expected_revision(&row.chart_id).filter(|rev| *rev != row.revision) {
                                                        child.label(RichText::new(format!("Saved panel revision {expected} required; refresh/reopen workspace")).small().color(p.ember_text));
                                                    }
                                                }
                                                if result.total>result.charts.len(){child.label(format!("Showing first {} charts",result.charts.len()));}
                                            });
                                        }
                                    }
                                }
                            }
                        });
                    }
                    if close_canvas {
                        self.registry.close_canvas(&key);
                    }
                    if let (Some(id), Some(endpoint)) = (open_canvas, self.endpoint.clone()) {
                        if let Err(e) = self.registry.start_canvas(&key, &id, endpoint) {
                            self.status = Some(e);
                        }
                    }
                    if request {
                        if let (Some(worker), Some(ticket)) =
                            (&self.worker, self.registry.inspect(&key))
                        {
                            if let Err(reply) = worker.send(ticket) {
                                self.registry.accept(reply);
                            }
                        }
                    }
                } else {
                    let clip = painter.with_clip_rect(content);
                    clip.text(
                        content.center() - Vec2::new(0., 10.),
                        Align2::CENTER_CENTER,
                        panel.label(),
                        FontId::proportional(18.),
                        p.text,
                    );
                    clip.text(
                        content.center() + Vec2::new(0., 15.),
                        Align2::CENTER_CENTER,
                        "Module UI pending Rust port",
                        FontId::proportional(11.),
                        p.muted,
                    );
                    if ui
                        .interact(
                            content,
                            ui.scope_id().with((&w.id, &g.id, "dock-content")),
                            Sense::click(),
                        )
                        .clicked()
                    {
                        select = Some(g.active.clone());
                    }
                }
            }
            if !w.saved
                && self
                    .dragged_tab
                    .as_ref()
                    .is_some_and(|(wid, _)| wid == &w.id)
            {
                if let Some(pos) = pointer.filter(|pos| r.contains(*pos)) {
                    let fx = (pos.x - r.left()) / r.width();
                    let fy = (pos.y - r.top()) / r.height();
                    let zone = if bar.contains(pos) {
                        DropZone::Tabs
                    } else if fx < 0.22 {
                        DropZone::Left
                    } else if fx > 0.78 {
                        DropZone::Right
                    } else if fy < 0.25 {
                        DropZone::Top
                    } else if fy > 0.75 {
                        DropZone::Bottom
                    } else {
                        DropZone::Tabs
                    };
                    let mut highlight = r;
                    match zone {
                        DropZone::Left => highlight.max.x = r.center().x,
                        DropZone::Right => highlight.min.x = r.center().x,
                        DropZone::Top => highlight.max.y = r.center().y,
                        DropZone::Bottom => highlight.min.y = r.center().y,
                        DropZone::Tabs => highlight = highlight.shrink(8.),
                    }
                    painter.rect(
                        highlight,
                        4,
                        p.ember.gamma_multiply(0.16),
                        Stroke::new(2., p.ember),
                        StrokeKind::Inside,
                    );
                    drop_target = Some((g.id.clone(), zone));
                }
            }
        }
        {
            for divider in grid.dividers() {
                let r = normalized_rect(body, divider.rect).expand(4.);
                let resp = ui.interact(
                    r,
                    ui.scope_id()
                        .with((&w.id, &divider.path, divider.index, "divider")),
                    Sense::drag(),
                );
                if resp.hovered() || resp.dragged() {
                    painter.rect_filled(r, 2, p.ember);
                    ui.ctx()
                        .set_cursor_icon(if divider.axis == Axis::Horizontal {
                            egui::CursorIcon::ResizeHorizontal
                        } else {
                            egui::CursorIcon::ResizeVertical
                        });
                }
                if resp.dragged() {
                    let delta = ui.input(|i| i.pointer.delta());
                    let change = if divider.axis == Axis::Horizontal {
                        delta.x / body.width()
                    } else {
                        delta.y / body.height()
                    };
                    if divider.extent > 0. {
                        w.resize_preview(&divider.path, divider.index, change / divider.extent);
                    }
                }
            }
            if released && !w.saved {
                if let Some((wid, panel)) = self.dragged_tab.take() {
                    if wid == w.id {
                        if let Some((target, zone)) = drop_target {
                            self.serial += 1;
                            w.move_panel(
                                &panel,
                                &target,
                                zone,
                                &format!("native-drag-{}", self.serial),
                            );
                        }
                    }
                }
            }
        }
        self.registry.retain_visible(&visible_instances);
        if let Some(id) = select {
            w.select_panel(&id);
        }
        if let Some(id) = remove {
            w.close_panel(&id);
        }
    }
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(feature = "fixture-workspace-preview")]
        self.poll_layout_save();
        // Only actual native windows poll the existing read-only catalog.
        // No background/pseudo-window mounts or Host writes are performed.
        #[cfg(feature = "fixture-native-editor")]
        let saving = self
            .mixed_fixture
            .as_ref()
            .is_some_and(|f| f.editor.busy_save());
        #[cfg(not(feature = "fixture-native-editor"))]
        let saving = false;
        #[cfg(feature = "fixture-workspace-preview")]
        let saving = saving || self.layout_pending;
        if !saving
            && !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false))
            && !self.loading_workspace
            && self
                .last_catalog_attempt
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(3))
        {
            self.refresh_catalog(true);
        }
        #[cfg(feature = "fixture-native-plugins")]
        if self.product_preview.is_some() {
            let holds_save = self
                .product_preview
                .as_ref()
                .is_some_and(|p| p.holds_save());
            let started = self.product_preview.as_ref().is_some_and(|p| p.started());
            let claim = if self.screen == Screen::Workspace
                && !self.loading_workspace
                && self.catalog_valid
                && !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false))
            {
                self.workspaces
                    .iter()
                    .find(|w| Some(&w.id) == self.active.as_ref())
                    .filter(|w| {
                        holds_save
                            || matches!(
                                self.catalog.preview_state(w, self.catalog_valid),
                                PreviewState::Current {
                                    ordinary_busy: false
                                }
                            )
                            || started
                                && matches!(
                                    self.catalog.preview_state(w, self.catalog_valid),
                                    PreviewState::Current { .. }
                                )
                    })
                    .cloned()
                    .zip(self.endpoint.clone())
            } else {
                None
            };
            let product = self.product_preview.as_mut().unwrap();
            if let Some((workspace, endpoint)) = claim {
                if workspace
                    .info
                    .as_ref()
                    .is_some_and(|i| i.snapshot_id == product.snapshot)
                {
                    product.prepare(endpoint, &workspace, &self.catalog);
                }
            } else if product.discarding() {
                product.poll_discard();
            } else if product.started() && !product.departed() {
                product.retire();
            }
        }
        #[cfg(feature = "fixture-native-editor")]
        if self.mixed_fixture.is_some() {
            let scope = self.mixed_scope();
            let minimized = ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false));
            let fixture = self.mixed_fixture.as_mut().unwrap();
            if !fixture.departed
                && !minimized
                && scope.is_some()
                && fixture
                    .mounted
                    .as_ref()
                    .is_none_or(|info| Some(info) == scope.as_ref())
            {
                if !fixture.editor.started() {
                    fixture.mounted = scope;
                }
                fixture.editor.presented(ui.ctx());
            } else if fixture.editor.started() && !fixture.editor.terminal() {
                fixture.editor.retire(
                    "Actual Dock workspace/presentation changed; no remount or retry".into(),
                );
            }
        }
        #[cfg(feature = "fixture-native-editor")]
        if self.market_preview.is_some() {
            #[cfg(feature = "fixture-workspace-preview")]
            let market_scope = if self.integrated_preview {
                self.single_metadata_scope(
                    &self.market_preview.as_ref().unwrap().snapshot,
                    "module:market",
                    "market.main",
                )
            } else {
                self.mixed_scope()
            };
            #[cfg(not(feature = "fixture-workspace-preview"))]
            let market_scope = self.mixed_scope();
            let claim = market_scope.and_then(|scope| {
                let w = self
                    .workspaces
                    .iter()
                    .find(|w| Some(&w.id) == self.active.as_ref())?;
                let panel = if self.integrated_preview {
                    let mut rows = w.panels.iter().filter(|p| p.module() == "market");
                    let panel = rows.next()?.clone();
                    if rows.next().is_some() {
                        return None;
                    }
                    panel
                } else {
                    w.panels.get(1)?.clone()
                };
                let module = self
                    .catalog
                    .modules
                    .iter()
                    .find(|m| m.id == "market")?
                    .clone();
                Some((
                    scope,
                    self.catalog.boot_id.clone(),
                    panel,
                    module,
                    self.endpoint.clone()?,
                ))
            });
            let preview = self.market_preview.as_mut().unwrap();
            if let Some((scope, boot, panel, module, endpoint)) =
                claim.filter(|_| !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false)))
            {
                preview.present(endpoint, scope, boot, &panel, &module);
            } else if preview.mounted.is_some() {
                preview.retire();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(feature = "fixture-quant-preview")]
        if self.quant_preview.is_some() {
            let claim = self.metadata_claim(self.quant_scope(), "quant");
            let preview = self.quant_preview.as_mut().unwrap();
            if let Some((scope, boot, panel, module, endpoint)) =
                claim.filter(|_| !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false)))
            {
                preview.present(endpoint, scope, boot, &panel, &module);
            } else if preview.mounted() {
                preview.retire();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(feature = "fixture-agent-preview")]
        if self.agent_preview.is_some() {
            let claim = self.metadata_claim(self.agent_scope(), "agent");
            let preview = self.agent_preview.as_mut().unwrap();
            if let Some((scope, boot, panel, module, endpoint)) =
                claim.filter(|_| !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false)))
            {
                preview.present(endpoint, scope, boot, &panel, &module);
            } else if preview.mounted() {
                preview.retire();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(feature = "fixture-developer-preview")]
        if self.developer_preview.is_some() {
            let claim = self.metadata_claim(self.developer_scope(), "developer");
            let preview = self.developer_preview.as_mut().unwrap();
            if let Some((scope, boot, panel, module, endpoint)) =
                claim.filter(|_| !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false)))
            {
                preview.present(endpoint, scope, boot, &panel, &module);
            } else if preview.mounted() {
                preview.retire();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(feature = "fixture-native-editor")]
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            self.request_departure(DepartureTarget::CloseWindow, ui.ctx());
        }
        self.render(ui);
        #[cfg(feature = "fixture-native-plugins")]
        if self.product_preview.is_some() {
            let grid = self
                .workspaces
                .iter()
                .find(|w| Some(&w.id) == self.active.as_ref())
                .and_then(|w| w.grid())
                .map(|g| g.encode());
            if self.screen == Screen::Workspace
                && let Some(grid) = grid
            {
                self.product_preview.as_mut().unwrap().presented(grid);
            }
            if self.catalog_valid
                && !self.loading_workspace
                && let Some((info, ticket)) = self
                    .product_preview
                    .as_mut()
                    .unwrap()
                    .take_reopen(&self.catalog)
            {
                self.product_preview = Some(crate::product_workspace::ProductWorkspace::new(
                    info.snapshot_id.clone(),
                    ticket,
                ));
                self.product_departure = None;
                self.open_saved(&info);
            }
            self.show_product_departure(ui.ctx());
            self.registry.dispose_all();
            self.native_owner = None;
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        }
        #[cfg(feature = "fixture-workspace-preview")]
        self.review_layout(ui.ctx());
        #[cfg(feature = "fixture-native-editor")]
        self.show_departure(ui.ctx());
        #[cfg(feature = "fixture-quant-preview")]
        if self.quant_preview.is_some() {
            let valid = self.quant_scope().is_some();
            let preview = self.quant_preview.as_mut().unwrap();
            if !valid && preview.mounted() {
                preview.retire();
            }
            if !self.integrated_preview {
                self.registry.dispose_all();
                self.native_owner = None;
                return;
            }
        }
        #[cfg(feature = "fixture-agent-preview")]
        if self.agent_preview.is_some() {
            let valid = self.agent_scope().is_some();
            let preview = self.agent_preview.as_mut().unwrap();
            if !valid && preview.mounted() {
                preview.retire();
            }
            if !self.integrated_preview {
                self.registry.dispose_all();
                self.native_owner = None;
                return;
            }
        }
        #[cfg(feature = "fixture-developer-preview")]
        if self.developer_preview.is_some() {
            let valid = self.developer_scope().is_some();
            let preview = self.developer_preview.as_mut().unwrap();
            if !valid && preview.mounted() {
                preview.retire();
            }
            if !self.integrated_preview {
                self.registry.dispose_all();
                self.native_owner = None;
                return;
            }
        }
        #[cfg(feature = "fixture-native-editor")]
        #[cfg(all(
            feature = "fixture-native-editor",
            feature = "fixture-workspace-preview"
        ))]
        if self.integrated_preview
            && self.market_preview.as_ref().is_some_and(|p| {
                p.mounted.is_some()
                    && self
                        .single_metadata_scope(&p.snapshot, "module:market", "market.main")
                        .is_none()
            })
        {
            self.market_preview.as_mut().unwrap().retire();
        }
        #[cfg(feature = "fixture-native-editor")]
        if self.market_preview.is_some() && !self.integrated_preview && self.mixed_scope().is_none()
        {
            let preview = self.market_preview.as_mut().unwrap();
            if preview.mounted.is_some() {
                preview.retire();
            }
        }
        #[cfg(feature = "fixture-native-editor")]
        if self.mixed_fixture.is_some() {
            let current = self.mixed_scope();
            let fixture = self.mixed_fixture.as_mut().unwrap();
            if fixture.editor.started()
                && !fixture.editor.terminal()
                && fixture.mounted.as_ref() != current.as_ref()
            {
                fixture.editor.retire(
                    "Actual Dock workspace/presentation changed; no remount or retry".into(),
                );
            }
            self.registry.dispose_all();
            self.native_owner = None;
            return; // the one private EDITOR owner replaces the normal observer in this opt-in window
        }
        // This callback belongs to the actual eframe window; render() also
        // serves headless capture/tests and does not claim presentation.
        let scope = if self.screen == Screen::Workspace
            && matches!(
                self.active_preview_state(),
                Some(PreviewState::Current {
                    ordinary_busy: false
                })
            )
            && !ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false))
        {
            self.workspaces
                .iter()
                .find(|w| Some(w.id.as_str()) == self.active.as_deref())
                .and_then(|w| w.info.clone())
        } else {
            None
        };
        if self
            .preflight
            .as_ref()
            .is_some_and(|attempt| Some(&attempt.info) != scope.as_ref())
        {
            self.preflight = None;
        }
        if self
            .inventory_review
            .as_ref()
            .is_some_and(|review| Some(&review.info) != scope.as_ref())
        {
            self.inventory_review = None;
        }
        #[cfg(feature = "fixture-workspace-preview")]
        if self.layout_pending {
            if let Some((_, worker)) = &self.native_owner {
                worker.presented();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        }
        if self.native_owner.as_ref().map(|(info, _)| info) != scope.as_ref() {
            self.native_owner = None;
            if let (Some(info), Some(endpoint)) = (scope, self.endpoint.clone()) {
                self.native_owner = Some((
                    info.clone(),
                    bridge::NativeOwnerWorker::start(endpoint, info),
                ));
            }
        }
        if let Some((_, worker)) = &self.native_owner {
            worker.presented();
        }
    }
}

fn normalized_rect(body: Rect, [x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(
        body.min + Vec2::new(body.width() * x, body.height() * y),
        Vec2::new(body.width() * w, body.height() * h),
    )
}

fn card(painter: &egui::Painter, rect: Rect, p: Palette, hovered: bool) {
    painter.rect(
        rect,
        18,
        p.card.gamma_multiply(0.94),
        Stroke::new(1.0, if hovered { p.ember } else { p.edge }),
        StrokeKind::Inside,
    );
}

/// Host-created normalized preview tiles, not fabricated charts/screenshots.
fn paint_summary(painter: &egui::Painter, rect: Rect, summary: Option<&Summary>, p: Palette) {
    painter.rect(rect, 5, p.bg, Stroke::new(1.0, p.edge), StrokeKind::Inside);
    let clip = painter.with_clip_rect(rect);
    let tiles = summary.map(|s| s.tiles.as_slice()).unwrap_or(&[]);
    for tile in tiles.iter().filter(|t| t.valid()) {
        let r = tile_rect(rect, tile).shrink(2.0);
        clip.rect(r, 2, p.panel, Stroke::new(1.0, p.edge), StrokeKind::Inside);
        if r.width() > 38.0 && r.height() > 20.0 {
            clip.text(
                r.left_top() + Vec2::splat(5.0),
                Align2::LEFT_TOP,
                &tile.module,
                FontId::proportional(11.0),
                p.muted,
            );
        }
    }
}
pub fn tile_rect(rect: Rect, tile: &Tile) -> Rect {
    Rect::from_min_size(
        rect.min + Vec2::new(rect.width() * tile.x, rect.height() * tile.y),
        Vec2::new(rect.width() * tile.w, rect.height() * tile.h),
    )
}

/// Native line glyphs for the manifest icons (original TALYX TxIcon concepts on a 24-point grid).
fn module_glyph(painter: &egui::Painter, center: Pos2, size: f32, name: &str, color: Color32) {
    let pt = |x: f32, y: f32| center + Vec2::new((x - 12.) * size / 24., (y - 12.) * size / 24.);
    let stroke = Stroke::new((size / 12.).max(1.), color);
    let line = |coords: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            coords.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        painter.rect_stroke(
            Rect::from_min_max(pt(x, y), pt(x + w, y + h)),
            1,
            stroke,
            StrokeKind::Middle,
        );
    };
    match name {
        "chart" => {
            line(&[(3., 3.), (3., 21.), (21., 21.)]);
            line(&[(9., 5.), (9., 9.)]);
            line(&[(9., 15.), (9., 17.)]);
            line(&[(17., 3.), (17., 5.)]);
            line(&[(17., 13.), (17., 16.)]);
            rect(7., 9., 4., 6.);
            rect(15., 5., 4., 8.);
        }
        "flask" => {
            line(&[
                (10., 2.),
                (10., 8.),
                (4., 19.),
                (4., 21.),
                (6., 22.),
                (18., 22.),
                (20., 21.),
                (20., 19.),
                (14., 8.),
                (14., 2.),
            ]);
            line(&[(8.5, 2.), (15.5, 2.)]);
            line(&[(6.5, 15.), (17.5, 15.)]);
        }
        "layers" => {
            line(&[(12., 2.), (22., 7.), (12., 12.), (2., 7.), (12., 2.)]);
            line(&[(2., 12.), (12., 17.), (22., 12.)]);
            line(&[(2., 17.), (12., 22.), (22., 17.)]);
        }
        "message" => {
            line(&[
                (2., 21.),
                (2., 4.),
                (4., 2.),
                (20., 2.),
                (22., 4.),
                (22., 17.),
                (20., 19.),
                (7., 19.),
                (2., 22.),
                (2., 21.),
            ]);
        }
        "code-slash" => {
            line(&[(6., 8.), (2., 12.), (6., 16.)]);
            line(&[(18., 8.), (22., 12.), (18., 16.)]);
            line(&[(14.5, 4.), (9.5, 20.)]);
        }
        _ => {
            line(&[
                (2., 22.),
                (2., 6.),
                (10., 6.),
                (10., 22.),
                (18., 22.),
                (18., 14.),
                (2., 14.),
            ]);
            rect(14., 2., 8., 8.);
        }
    }
}
fn saved_when(iso: &str) -> String {
    let Ok(date) = chrono::DateTime::parse_from_rfc3339(iso) else {
        return iso.to_owned();
    };
    let age = Utc::now().signed_duration_since(date.with_timezone(&Utc));
    if age.num_seconds() < 0 {
        return date
            .with_timezone(&Local)
            .format("%b %d, %H:%M")
            .to_string();
    }
    if age.num_minutes() < 1 {
        "just now".into()
    } else if age.num_hours() < 1 {
        format!("{} min ago", age.num_minutes())
    } else if age.num_days() < 1 {
        format!("{} hr ago", age.num_hours())
    } else if age.num_days() == 1 {
        "Yesterday".into()
    } else if age.num_days() < 7 {
        format!("{} days ago", age.num_days())
    } else {
        date.with_timezone(&Local).format("%b %d, %Y").to_string()
    }
}

#[cfg(test)]
mod dock_ui_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    fn frame(ctx: &egui::Context, shell: &mut Shell, events: Vec<Event>) {
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1180., 760.))),
                events,
                ..Default::default()
            },
            |ui| shell.render(ui),
        );
        out.textures_delta.clear();
    }
    fn press(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    #[test]
    fn pointer_drags_native_tab_into_split_and_resizes_divider() {
        let ctx = egui::Context::default();
        Theme::Dark.apply(&ctx);
        let mut shell = Shell::offline();
        shell.new_workspace();
        let m:crate::model::Module=serde_json::from_value(serde_json::json!({"id":"chart","name":"Chart","version":"1","description":"test","source":"official","enabled":true,"state":"ready","problem":null,"manifest":{"panels":{"main":{"launcher":true}}}})).unwrap();
        shell.workspaces[0].add_panel("p1".into(), &m);
        shell.workspaces[0].add_panel("p2".into(), &m);
        frame(&ctx, &mut shell, vec![]);
        let body = shell.dock_body.unwrap();
        let start = body.min + Vec2::new(25., 15.);
        let dest = Pos2::new(body.right() - 30., body.center().y);
        frame(
            &ctx,
            &mut shell,
            vec![Event::PointerMoved(start), press(start, true)],
        );
        frame(&ctx, &mut shell, vec![Event::PointerMoved(dest)]);
        assert!(
            shell.dragged_tab.is_some(),
            "egui response recognized native tab drag"
        );
        frame(&ctx, &mut shell, vec![press(dest, false)]);
        let grid = shell.workspaces[0].grid().unwrap();
        assert_eq!(grid.groups().len(), 2);
        assert_eq!(grid.groups()[1].active, "p1");
        let divider = Pos2::new(body.center().x, body.center().y);
        frame(&ctx, &mut shell, vec![Event::PointerMoved(divider)]);
        frame(
            &ctx,
            &mut shell,
            vec![Event::PointerMoved(divider), press(divider, true)],
        );
        let moved = divider + Vec2::new(100., 0.);
        frame(&ctx, &mut shell, vec![Event::PointerMoved(moved)]);
        frame(&ctx, &mut shell, vec![press(moved, false)]);
        assert!(shell.workspaces[0].grid().unwrap().groups()[0].rect[2] > 0.55);
    }
}
