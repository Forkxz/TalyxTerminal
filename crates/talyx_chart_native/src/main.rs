//! Native, opt-in front end for the existing Talyx Chart module.
use eframe::egui;
#[cfg(all(target_os = "linux", feature = "headless-capture"))]
mod capture;
use egui_charts::{
    ChartType,
    drawings::DrawingToolType,
    studies::{BollingerBands, EMA, RSI, SMA},
    theme::Theme,
    widget::SeriesId,
};
use std::{path::PathBuf, time::Duration};
use talyx_chart_native::{
    alert_history::AlertHistory,
    controls::{Action, Controls},
    drawing_commit::{
        Draft, DrawingOutcome, DrawingReview, SentDrawing, StoredDraft, eligible, record,
        stored_candidates,
    },
    feed::Feed,
    footprint_view::{self, FootprintCache},
    projection_view,
    replay_control::{SentReplay, is_replay_action},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    transport::{Event, Source, Worker},
    wire::Message,
    workspace_alerts::{
        Alert, AlertCreate, AlertMutation, AlertPriceUpdate, AlertStateUpdate, NewPriceAlert,
        SentAlertCreate, SentAlertUpdate, WorkspaceAlerts, WorkspaceFrame,
    },
};

const USAGE: &str = "talyx-chart-native --fixture <ndjson> | --headless-fixture <ndjson> | --footprint-fixture <chart.ndjson> <market.ndjson> | --headless-footprint-fixture <chart.ndjson> <market.ndjson> | --orderbook-fixture <chart.ndjson> <market.ndjson> | --dom-fixture <chart.ndjson> <market.ndjson> | --headless-dom-fixture <chart.ndjson> <market.ndjson> | --headless-orderbook-fixture <chart.ndjson> <market.ndjson> | --live <loopback-host-origin> <workspace-id> <chart-id>\nLive mode requires TALYX_WINDOW_SESSION in the environment; never put a session in argv.";
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if let [flag, path, extra @ ..] = args.as_slice() {
        if (flag == "--headless-fixture" && extra.is_empty())
            || (matches!(
                flag.as_str(),
                "--headless-footprint-fixture"
                    | "--headless-orderbook-fixture"
                    | "--headless-dom-fixture"
            ) && extra.len() == 1)
        {
            let mut app = NativeChart::new(Source::Fixture(PathBuf::from(path)), true);
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while app.transport != "Fixture complete (offline)" {
                app.drain();
                if let Some(err) = app.error {
                    return Err(err.into());
                }
                if std::time::Instant::now() > until {
                    return Err("Fixture timed out".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if flag == "--headless-footprint-fixture" {
                app.load_footprint_fixture(std::path::Path::new(&extra[0]))?;
                app.scene
                    .chart
                    .set_visible_bars((app.feed.closed().len() + 2).clamp(8, 30));
            }
            if matches!(
                flag.as_str(),
                "--headless-orderbook-fixture" | "--headless-dom-fixture"
            ) {
                app.scene.set_dom_visible(flag == "--headless-dom-fixture");
                app.load_orderbook_fixture(std::path::Path::new(&extra[0]))?;
                app.scene
                    .chart
                    .set_visible_bars((app.feed.closed().len() + 2).clamp(8, 80));
            }
            let context = egui::Context::default();
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 760.),
                    )),
                    ..Default::default()
                },
                |ui| app.render_ui(ui),
            );
            let shapes = output.shapes.len();
            output.textures_delta.clear();
            let rows = app.scene.chart.bars(SeriesId::MAIN).len();
            if rows == 0 || shapes == 0 {
                return Err("No chart bars or render shapes".into());
            }
            println!(
                "Offline fixture: {rows} bars, {shapes} paint shapes; native GUI window not opened"
            );
            return Ok(());
        }
    }
    #[cfg(all(target_os = "linux", feature = "headless-capture"))]
    if let [flag, fixture, out, theme @ ..] = args.as_slice() {
        if flag == "--capture-fixture"
            && (theme.is_empty()
                || theme == ["light"]
                || theme == ["stored-editor"]
                || (theme.len() == 2
                    && matches!(
                        theme[0].as_str(),
                        "alerts" | "alert-editor" | "footprint" | "orderbook" | "dom"
                    )))
        {
            let mut app = NativeChart::new(Source::Fixture(PathBuf::from(fixture)), true);
            app.use_dark = theme != ["light"];
            if theme.len() == 2 && matches!(theme[0].as_str(), "alerts" | "alert-editor") {
                app.workspace_worker = Some(talyx_chart_native::transport::spawn(
                    Source::WorkspaceFixture(PathBuf::from(&theme[1])),
                ));
                app.workspace_visible = true;
            }
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while app.transport != "Fixture complete (offline)"
                || (app.workspace_worker.is_some()
                    && app.workspace_transport != "Workspace fixture complete (offline)")
            {
                app.drain();
                app.drain_workspace();
                if app.workspace_error {
                    return Err("Workspace fixture rejected".into());
                }
                if let Some(err) = app.error {
                    return Err(err.into());
                }
                if std::time::Instant::now() > until {
                    return Err("Fixture timed out".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if theme == ["stored-editor"] {
                let candidate = stored_candidates(&app.feed)
                    .into_iter()
                    .next()
                    .ok_or("Fixture has no eligible drawing")?;
                app.stored_editor = StoredEditor::new(&app.feed, candidate);
                app.enable_stored_edit = true;
                app.fixture_stored_preview = true; // no HTTP client exists; actions disabled
            }
            if theme.len() == 2 && theme[0] == "alert-editor" {
                let doc = app
                    .feed
                    .document
                    .as_ref()
                    .ok_or("Fixture has no chart document")?;
                let now = chrono::Utc::now().timestamp_millis();
                let mut editor = app
                    .workspace
                    .alerts
                    .iter()
                    .find_map(|a| AlertEditor::new(&app.workspace, doc, a, now))
                    .ok_or("Fixture has no editable alert")?;
                let price = editor
                    .original
                    .threshold(doc, now)
                    .ok_or("Fixture threshold not found")?
                    + 1.;
                editor.text = price.to_string();
                editor.review =
                    AlertPriceUpdate::review(&app.workspace, doc, &editor.original.id, price, now);
                app.alert_editor = Some(editor);
            }
            if theme.len() == 2 && theme[0] == "footprint" {
                app.load_footprint_fixture(std::path::Path::new(&theme[1]))?;
                app.scene
                    .chart
                    .set_visible_bars((app.feed.closed().len() + 2).clamp(8, 30));
            }
            if theme.len() == 2 && matches!(theme[0].as_str(), "orderbook" | "dom") {
                app.scene.set_dom_visible(theme[0] == "dom");
                app.load_orderbook_fixture(std::path::Path::new(&theme[1]))?;
                app.scene
                    .chart
                    .set_visible_bars((app.feed.closed().len() + 2).clamp(8, 80));
            }
            if projection_view::mode(&app.feed, true).is_some()
                || app.scene.estimated_heatmaps() > 0
                || app.scene.realized_profiles() > 0
            {
                app.scene
                    .chart
                    .set_visible_bars((app.feed.closed().len() + 4).clamp(8, 80));
            }
            let (width, height) = (1440, 900);
            let ctx = egui::Context::default();
            let mut capture = capture::Capture::new(width, height)?;
            for _ in 0..4 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width as f32, height as f32),
                        )),
                        ..Default::default()
                    },
                    |ui| app.render_ui(ui),
                );
                capture.paint(&ctx, output);
            }
            capture.png(std::path::Path::new(out))?;
            println!("Captured actual native Chart paint output: {out}");
            return Ok(());
        }
    }
    let mut controls = None;
    let mut workspace_source = None;
    let mut footprint_path = None;
    let mut orderbook_path = None;
    let mut show_dom = false;
    let (source, fixture) = match args.as_slice() {
        [flag, path] if flag == "--fixture" => (Source::Fixture(PathBuf::from(path)), true),
        [flag, path, market] if flag == "--footprint-fixture" => {
            footprint_path = Some(PathBuf::from(market));
            (Source::Fixture(PathBuf::from(path)), true)
        }
        [flag, path, market]
            if matches!(flag.as_str(), "--orderbook-fixture" | "--dom-fixture") =>
        {
            show_dom = flag == "--dom-fixture";
            orderbook_path = Some(PathBuf::from(market));
            (Source::Fixture(PathBuf::from(path)), true)
        }
        [flag, host, workspace, chart] if flag == "--live" => {
            let session = std::env::var("TALYX_WINDOW_SESSION")
                .map_err(|_| "TALYX_WINDOW_SESSION is required")?;
            controls = Some(Controls::new(host, workspace, chart, &session)?);
            workspace_source = Some(Source::WorkspaceLive(
                talyx_chart_native::transport::workspace_url(host, workspace, &session)?,
            ));
            (
                Source::Live(talyx_chart_native::transport::chart_url(
                    host, workspace, chart, &session,
                )?),
                false,
            )
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Talyx • Native Chart (preview)",
        options,
        Box::new(move |_| {
            let mut app = NativeChart::new(source, fixture);
            app.controls = controls;
            app.pending_footprint = footprint_path;
            app.pending_orderbook = orderbook_path;
            app.scene.set_dom_visible(show_dom);
            if let Some(source) = workspace_source {
                app.workspace_worker = Some(talyx_chart_native::transport::spawn(source));
                app.workspace_visible = true;
            }
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}

struct StoredEditor {
    chart_id: String,
    group: String,
    revision: u64,
    before: serde_json::Value,
    fields: Vec<(String, String)>,
}
impl StoredEditor {
    fn new(feed: &Feed, before: serde_json::Value) -> Option<Self> {
        let fields = before["points"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| (p["time"].to_string(), p["price"].to_string()))
            .collect();
        Some(Self {
            chart_id: feed.document.as_ref()?.id.clone(),
            group: feed.drawing_group.clone()?,
            revision: feed.revision?,
            before,
            fields,
        })
    }
    fn matches_current(&self, feed: &Feed) -> bool {
        feed.document
            .as_ref()
            .is_some_and(|d| d.id == self.chart_id)
            && feed.drawing_group.as_ref() == Some(&self.group)
            && feed.revision == Some(self.revision)
            && stored_candidates(feed).iter().any(|r| r == &self.before)
    }
    fn points(&self) -> Option<serde_json::Value> {
        Some(serde_json::Value::Array(
            self.fields
                .iter()
                .map(|(time, price)| {
                    let time = time.trim().parse::<i64>().ok()?;
                    let price = price.trim().parse::<f64>().ok().filter(|p| p.is_finite())?;
                    Some(serde_json::json!({"time":time,"price":price}))
                })
                .collect::<Option<Vec<_>>>()?,
        ))
    }
}
struct AlertEditor {
    original: Alert,
    epoch: u64,
    chart_id: String,
    text: String,
    review: Option<AlertPriceUpdate>,
}
impl AlertEditor {
    fn new(
        state: &WorkspaceAlerts,
        doc: &talyx_chart_native::wire::Document,
        a: &Alert,
        now: i64,
    ) -> Option<Self> {
        let price = a.threshold(doc, now)?;
        Some(Self {
            original: a.clone(),
            epoch: state.epoch,
            chart_id: doc.id.clone(),
            text: price.to_string(),
            review: None,
        })
    }
    fn current(
        &self,
        state: &WorkspaceAlerts,
        doc: &talyx_chart_native::wire::Document,
        now: i64,
    ) -> bool {
        state.ready
            && state.epoch == self.epoch
            && self.chart_id == doc.id
            && state
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
            && state
                .alerts
                .iter()
                .any(|a| a == &self.original && a.threshold(doc, now).is_some())
    }
}
fn history_utc(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string())
        .unwrap_or_else(|| "Unknown time".into())
}
struct PendingAlert {
    sent: SentAlertUpdate,
    sent_at: std::time::Instant,
}
struct CreateEditor {
    price: String,
    op: String,
    frequency: String,
    name: String,
    message: String,
    toast: bool,
    review: Option<AlertCreate>,
}
impl Default for CreateEditor {
    fn default() -> Self {
        Self {
            price: String::new(),
            op: "greater".into(),
            frequency: "once".into(),
            name: String::new(),
            message: String::new(),
            toast: false,
            review: None,
        }
    }
}
struct NativeChart {
    scene: ChartScene,
    worker: Worker,
    workspace_worker: Option<Worker>,
    workspace: WorkspaceAlerts,
    pending_footprint: Option<PathBuf>,
    pending_orderbook: Option<PathBuf>,
    orderbook_error: Option<String>,
    footprint_error: Option<String>,
    workspace_transport: &'static str,
    workspace_error: bool,
    workspace_visible: bool,
    history_visible: bool,
    alert_history: AlertHistory,
    allow_alert_edit: bool,
    alert_editor: Option<AlertEditor>,
    allow_alert_state: bool,
    alert_state_review: Option<AlertStateUpdate>,
    pending_alert: Option<PendingAlert>,
    allow_alert_create: bool,
    create_editor: CreateEditor,
    pending_create: Option<(SentAlertCreate, std::time::Instant)>,
    sent_creates: std::collections::BTreeSet<String>,
    sent_alerts: std::collections::BTreeSet<(String, u64)>,
    alert_status: Option<String>,
    feed: Feed,
    fixture: bool,
    transport: &'static str,
    error: Option<String>,
    studies: [Option<SeriesId>; 4],
    controls: Option<Controls>,
    pending_replay: Option<SentReplay>,
    control_shared: bool,
    enable_drawing_add: bool,
    enable_stored_edit: bool,
    fixture_stored_preview: bool,
    stored_editor: Option<StoredEditor>,
    reviewed_stored: Option<(StoredDraft, bool)>,
    sent_stored: std::collections::BTreeSet<(String, String, String, u64)>,
    draft_selection: Option<usize>,
    reviewed_drawing: Option<(Draft, bool)>,
    pending_drawing: Option<SentDrawing>,
    sent_drawings: std::collections::BTreeSet<usize>,
    control_status: Option<String>,
    last_reported_view: Option<Action>,
    pending_view: Option<(Action, std::time::Instant)>,
    use_dark: bool,
}
impl NativeChart {
    fn new(source: Source, fixture: bool) -> Self {
        Self {
            scene: ChartScene::new(),
            worker: talyx_chart_native::transport::spawn(source),
            workspace_worker: None,
            workspace: WorkspaceAlerts::default(),
            pending_footprint: None,
            pending_orderbook: None,
            orderbook_error: None,
            footprint_error: None,
            workspace_transport: "Workspace unavailable",
            workspace_error: false,
            workspace_visible: false,
            history_visible: false,
            alert_history: AlertHistory::default(),
            allow_alert_edit: false,
            alert_editor: None,
            allow_alert_state: false,
            alert_state_review: None,
            pending_alert: None,
            allow_alert_create: false,
            create_editor: CreateEditor::default(),
            pending_create: None,
            sent_creates: std::collections::BTreeSet::new(),
            sent_alerts: std::collections::BTreeSet::new(),
            alert_status: None,
            feed: Feed::default(),
            fixture,
            transport: "Connecting",
            error: None,
            studies: [None; 4],
            controls: None,
            pending_replay: None,
            control_shared: false,
            enable_drawing_add: false,
            enable_stored_edit: false,
            fixture_stored_preview: false,
            stored_editor: None,
            reviewed_stored: None,
            sent_stored: std::collections::BTreeSet::new(),
            draft_selection: None,
            reviewed_drawing: None,
            pending_drawing: None,
            sent_drawings: std::collections::BTreeSet::new(),
            control_status: None,
            last_reported_view: None,
            pending_view: None,
            use_dark: true,
        }
    }
    fn drain_workspace(&mut self) {
        let Some(worker) = self.workspace_worker.as_ref() else {
            return;
        };
        let old_epoch = self.workspace.epoch;
        for _ in 0..128 {
            let event = match worker.rx.try_recv() {
                Ok(event) => event,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !(self.fixture
                        && self.workspace_transport == "Workspace fixture complete (offline)")
                        && self.workspace_transport != "Workspace stream ended"
                        && !self.workspace_error
                    {
                        self.workspace.reset();
                        self.workspace_transport = "Workspace unavailable";
                    }
                    break;
                }
            };
            match event {
                Event::Connecting => {
                    self.workspace.reset();
                    self.workspace_transport = "Workspace connecting";
                    self.workspace_error = false;
                }
                Event::Connected => {
                    self.workspace.reset();
                    self.workspace_transport = "Awaiting workspace snapshot";
                    self.workspace_error = false;
                }
                Event::Disconnected => {
                    self.workspace.reset();
                    self.workspace_transport = "Workspace disconnected; retrying";
                }
                Event::Error(_) => {
                    self.workspace.reset();
                    self.workspace_transport = "Workspace data rejected or access denied";
                    self.workspace_error = true;
                }
                Event::Finished => {
                    if self.fixture && self.workspace.ready {
                        self.workspace_transport = "Workspace fixture complete (offline)"
                    } else {
                        self.workspace.reset();
                        self.workspace_transport = "Workspace stream ended";
                    }
                }
                Event::Data(message) => {
                    if let Message::Workspace(frame) = *message {
                        match &frame {
                            WorkspaceFrame::FiredCleared { .. } => self.alert_history.retire(),
                            WorkspaceFrame::Fired { event } => self.alert_history.live_event(event),
                            _ => {}
                        }
                        if self.workspace.apply(frame).is_err() {
                            self.workspace.reset();
                            self.workspace_error = true;
                            self.workspace_transport = "Workspace data rejected";
                        } else if self.workspace.ready {
                            self.workspace_transport = if self.fixture {
                                "Workspace fixture (offline)"
                            } else {
                                "Workspace live"
                            };
                        }
                    } else {
                        self.workspace.reset();
                        self.workspace_error = true;
                        self.workspace_transport = "Unexpected workspace frame";
                    }
                }
            }
        }
        if !self.fixture && old_epoch != self.workspace.epoch {
            self.allow_alert_edit = false;
            self.invalidate_alert_review(
                "Review invalidated by workspace snapshot/connection change.",
            );
        }
    }
    fn history_readable(&self) -> bool {
        !self.fixture
            && self.controls.is_some()
            && self.workspace.ready
            && self.workspace_transport == "Workspace live"
            && self.transport == "Receiving"
            && self.error.is_none()
            && self
                .workspace
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
    }
    fn sync_history_scope(&mut self) {
        let scope = self.history_readable().then_some(self.workspace.epoch);
        self.alert_history.bind(scope);
        // A deleted selection can still have historical events under All,
        // but the current-alert filter must come from the verified snapshot.
        if self
            .alert_history
            .filter()
            .is_some_and(|id| !self.workspace.alerts.iter().any(|a| a.id == id))
        {
            self.alert_history.select(None);
        }
    }
    fn request_history(&mut self, older: bool) {
        if self.pending_alert.is_some()
            || self.pending_create.is_some()
            || !self.history_readable()
            || self.controls.as_ref().is_none_or(|c| c.pending)
        {
            return;
        }
        let Some(request) = self.alert_history.begin(older) else {
            return;
        };
        if !self
            .controls
            .as_mut()
            .is_some_and(|c| c.send(Action::ReadAlertLog(request.clone())))
        {
            self.alert_history.receive(&request, Err("Controls busy"));
        }
    }
    fn show_alert_history(&mut self, ui: &mut egui::Ui) {
        ui.label("Stored history · read-only");
        ui.label("Separate from events received this connection.");
        if !self.history_readable() {
            ui.label("No verified live workspace history connection.");
            return;
        }
        let label = |a: &Alert| {
            let name = a
                .name
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("Alert");
            format!("{name} · {}", a.target.label())
        };
        let mut filter = self.alert_history.filter().map(str::to_owned);
        egui::ComboBox::from_id_salt("history-alert-filter")
            .selected_text(
                filter
                    .as_deref()
                    .and_then(|id| self.workspace.alerts.iter().find(|a| a.id == id))
                    .map(label)
                    .unwrap_or_else(|| "All historical alerts".into()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut filter, None, "All historical alerts");
                for a in &self.workspace.alerts {
                    ui.selectable_value(&mut filter, Some(a.id.clone()), label(a));
                }
            });
        self.alert_history.select(filter);
        let available = self.pending_alert.is_none()
            && self.pending_create.is_none()
            && !self.alert_history.pending()
            && self.controls.as_ref().is_some_and(|c| !c.pending);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(available, egui::Button::new("Refresh history"))
                .clicked()
            {
                self.request_history(false);
            }
            if ui
                .add_enabled(
                    available && self.alert_history.has_older(),
                    egui::Button::new("Load older"),
                )
                .clicked()
            {
                self.request_history(true);
            }
        });
        if self.alert_history.pending() {
            ui.label("Reading stored history…");
        }
        if let Some(error) = self.alert_history.error() {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if self.alert_history.refresh_hint() {
            ui.label("Alert history may have changed; refresh to update.");
        }
        if !self.alert_history.loaded() {
            return;
        }
        ui.label(format!(
            "{} stored rows returned",
            self.alert_history.events().len()
        ));
        if self.alert_history.capped() {
            ui.label("Local history display limit reached; refresh or choose a filter.");
        } else if self.alert_history.has_older() {
            ui.label("Older page available.");
        }
        ui.label(
            "Host pages use an exclusive timestamp cursor; ties at a page boundary may be omitted.",
        );
        if self.alert_history.events().is_empty() {
            ui.label("No stored events were returned for this view.");
        }
        egui::ScrollArea::vertical()
            .id_salt("alert-history-log")
            .show(ui, |ui| {
                for event in self.alert_history.events() {
                    ui.strong(
                        event
                            .alert_name
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Alert"),
                    );
                    ui.label(format!(
                        "{} · {}",
                        event.symbol,
                        event
                            .timeframe
                            .as_deref()
                            .unwrap_or("Timeframe unavailable")
                    ));
                    ui.label(format!("Triggered {}", history_utc(event.at)));
                    ui.label(format!("Bar {}", history_utc(event.bar_time)));
                    if let Some(value) = event.value {
                        ui.label(format!("Value: {value}"));
                    }
                    ui.label(&event.message);
                    if event.delivered.is_empty() {
                        ui.label("No delivery status recorded");
                    }
                    for (channel, result) in &event.delivered {
                        ui.label(format!("{channel}: {result}"));
                    }
                    ui.separator();
                }
            });
    }
    fn alerts_writable(&self) -> bool {
        !self.fixture
            && self.controls.is_some()
            && self.workspace.ready
            && self.workspace_transport == "Workspace live"
            && self.transport == "Receiving"
            && self.feed.presentation_current()
            && !self.feed.partial
            && self.feed.complete_window()
            && !self.feed.replay
            && self.error.is_none()
            && self
                .workspace
                .health
                .as_ref()
                .is_some_and(|h| h.alert_store.state == "ok")
    }
    fn invalidate_alert_review(&mut self, message: &str) {
        let price = self.alert_editor.take().is_some();
        let state = self.alert_state_review.take().is_some();
        let create = self.allow_alert_create || self.create_editor.review.is_some();
        self.create_editor = CreateEditor::default();
        self.allow_alert_create = false;
        self.allow_alert_edit = false;
        self.allow_alert_state = false;
        if price || state || create {
            self.alert_status = Some(message.into());
        }
    }
    fn reconcile_alert_edit(&mut self) {
        let now = chrono::Utc::now().timestamp_millis();
        if !self.fixture
            && (!self.alerts_writable()
                || self.alert_editor.as_ref().is_some_and(|e| {
                    !self
                        .feed
                        .document
                        .as_ref()
                        .is_some_and(|d| e.current(&self.workspace, d, now))
                })
                || self.create_editor.review.as_ref().is_some_and(|e| {
                    !self
                        .feed
                        .document
                        .as_ref()
                        .is_some_and(|d| e.matches_current(&self.workspace, d))
                })
                || self.alert_state_review.as_ref().is_some_and(|e| {
                    !self
                        .feed
                        .document
                        .as_ref()
                        .is_some_and(|d| e.matches_current(&self.workspace, d, now))
                }))
        {
            self.invalidate_alert_review(
                "Review invalidated: current alert, scope or connection changed.",
            );
        }
        if let Some((sent, _)) = self.pending_create.as_ref() {
            let result = sent.reconcile(&self.workspace);
            self.alert_status = Some(result.label());
            if result.terminal() {
                self.pending_create = None;
            }
        }
        let Some(p) = self.pending_alert.as_ref() else {
            return;
        };
        let status = p.sent.reconcile(&self.workspace);
        self.alert_status = Some(status.label());
        if status.terminal() {
            self.pending_alert = None;
            self.allow_alert_edit = false;
            self.allow_alert_state = false;
        }
    }

    fn show_alert_editor(&mut self, ui: &mut egui::Ui) {
        if self.controls.is_none() && self.alert_editor.is_none() {
            return;
        }
        let writable = self.alerts_writable()
            && self.pending_alert.is_none()
            && self.pending_create.is_none()
            && !self.controls_busy();
        if !self.fixture {
            if ui
                .add_enabled(
                    writable,
                    egui::Checkbox::new(
                        &mut self.allow_alert_edit,
                        "Allow explicit threshold edit",
                    ),
                )
                .changed()
                && self.allow_alert_edit
            {
                self.allow_alert_state = false;
                self.alert_state_review = None;
                self.allow_alert_create = false;
                self.create_editor = CreateEditor::default();
            }
            if !self.allow_alert_edit {
                self.alert_editor = None;
            }
            if ui
                .add_enabled(
                    writable,
                    egui::Checkbox::new(&mut self.allow_alert_state, "Allow pause / resume"),
                )
                .changed()
                && self.allow_alert_state
            {
                self.allow_alert_edit = false;
                self.alert_editor = None;
                self.allow_alert_create = false;
                self.create_editor = CreateEditor::default();
            }
            if !self.allow_alert_state {
                self.alert_state_review = None;
            }
            if ui
                .add_enabled(
                    writable && self.sent_creates.len() < 256,
                    egui::Checkbox::new(&mut self.allow_alert_create, "Allow new price alert"),
                )
                .changed()
            {
                self.create_editor = CreateEditor::default();
                if self.allow_alert_create {
                    self.allow_alert_state = false;
                    self.allow_alert_edit = false;
                    self.alert_state_review = None;
                    self.alert_editor = None;
                }
            }
        }
        if let Some(status) = &self.alert_status {
            ui.label(status);
        }
        if self
            .pending_alert
            .as_ref()
            .is_some_and(|p| p.sent_at.elapsed() > Duration::from_secs(65))
            && !self.controls_busy()
            && ui.button("Stop waiting (outcome not confirmed)").clicked()
        {
            // Only stop tracking; the dispatched revision stays in sent_alerts.
            // The user cannot automatically or manually resend this same edit.
            self.pending_alert = None;
            self.allow_alert_edit = false;
            self.allow_alert_state = false;
            self.alert_status =
                Some("Stopped waiting; original update outcome unconfirmed. No retry.".into());
        }
        if self
            .pending_create
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(65))
            && !self.controls_busy()
            && ui
                .button("Stop waiting (creation outcome unknown)")
                .clicked()
        {
            self.pending_create = None;
            self.alert_status = Some(
                "Stopped waiting; exact dispatched spec remains blocked this session. No retry."
                    .into(),
            );
        }
        if self.allow_alert_create {
            self.show_create_alert(ui, writable);
            return;
        }
        let Some(doc) = self.feed.document.as_ref() else {
            return;
        };
        let now = chrono::Utc::now().timestamp_millis();
        if self.allow_alert_state {
            self.show_alert_state_review(ui, writable, now);
            return;
        }
        if self.allow_alert_edit && self.alert_editor.is_none() {
            let mut chosen = None;
            egui::ScrollArea::vertical()
                .id_salt("eligible-alert-edits")
                .max_height(120.)
                .show(ui, |ui| {
                    for a in &self.workspace.alerts {
                        if let Some(price) = a.threshold(doc, now) {
                            let key = (a.id.clone(), a.revision);
                            if ui
                                .add_enabled(
                                    writable && !self.sent_alerts.contains(&key),
                                    egui::Button::new(format!(
                                        "Edit {} · {price}",
                                        a.name.as_deref().unwrap_or(&a.id)
                                    )),
                                )
                                .clicked()
                            {
                                chosen = AlertEditor::new(&self.workspace, doc, a, now);
                            }
                        }
                    }
                });
            self.alert_editor = chosen;
        }
        let Some(e) = self.alert_editor.as_mut() else {
            return;
        };
        ui.separator();
        ui.strong(format!(
            "Review {}",
            e.original.name.as_deref().unwrap_or(&e.original.id)
        ));
        ui.label(format!(
            "{} · revision {}",
            e.original.target.label(),
            e.original.revision
        ));
        ui.small(&e.original.id);
        ui.label(format!(
            "Current threshold: {}",
            e.original.threshold(doc, now).unwrap_or(f64::NAN)
        ));
        if let Some(c) = e.original.conditions.first() {
            ui.label(format!(
                "{} · {}",
                c.left
                    .get("field")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("price"),
                c.op
            ));
        }
        ui.label(format!(
            "{} · channels: {}",
            e.original.frequency,
            e.original.channel_summary()
        ));
        if ui.text_edit_singleline(&mut e.text).changed() {
            e.review = None;
        }
        if ui
            .add_enabled(
                e.current(&self.workspace, doc, now),
                egui::Button::new("Review threshold change"),
            )
            .clicked()
        {
            e.review = e.text.trim().parse::<f64>().ok().and_then(|v| {
                AlertPriceUpdate::review(&self.workspace, doc, &e.original.id, v, now)
            });
        }
        let mut confirm = None;
        if let Some(review) = &e.review {
            ui.label(format!(
                "New threshold: {} · all other settings retained",
                review.price()
            ));
            ui.label(
                "Backend restarts alert evaluation; existing notification settings are preserved.",
            );
            if self.fixture {
                ui.label("Offline preview only; no Host controls.");
            }
            let key = (review.alert_id().to_owned(), review.revision());
            if ui
                .add_enabled(
                    writable
                        && self.allow_alert_edit
                        && !self.sent_alerts.contains(&key)
                        && review.matches_current(&self.workspace, doc, now),
                    egui::Button::new("Confirm update"),
                )
                .clicked()
            {
                confirm = Some((review.clone(), key));
            }
        }
        let cancel = ui.button("Cancel").clicked();
        if cancel {
            self.alert_editor = None;
        }
        if let Some((update, key)) = confirm
            && self
                .controls
                .as_mut()
                .is_some_and(|c| c.send(Action::UpdateAlertPrice(update.clone())))
        {
            self.sent_alerts.insert(key);
            self.pending_alert = Some(PendingAlert {
                sent: SentAlertUpdate::new(update),
                sent_at: std::time::Instant::now(),
            });
            self.alert_editor = None;
            self.allow_alert_edit = false;
            self.alert_status =
                Some("Sent explicit revision-guarded update; awaiting backend.".into());
        }
    }
    fn show_alert_state_review(&mut self, ui: &mut egui::Ui, writable: bool, now: i64) {
        let Some(doc) = self.feed.document.as_ref() else {
            return;
        };
        if self.alert_state_review.is_none() {
            egui::ScrollArea::vertical()
                .id_salt("eligible-alert-state")
                .max_height(120.)
                .show(ui, |ui| {
                    for a in &self.workspace.alerts {
                        if let Some(review) =
                            AlertStateUpdate::review(&self.workspace, doc, &a.id, now)
                        {
                            let verb = if review.desired().as_str() == "paused" {
                                "Pause"
                            } else {
                                "Resume"
                            };
                            let key = (a.id.clone(), a.revision);
                            if ui
                                .add_enabled(
                                    writable && !self.sent_alerts.contains(&key),
                                    egui::Button::new(format!(
                                        "Review {verb} {}",
                                        a.name.as_deref().unwrap_or(&a.id)
                                    )),
                                )
                                .clicked()
                            {
                                self.alert_state_review = Some(review);
                            }
                        }
                    }
                });
        }
        let Some(review) = self.alert_state_review.as_ref() else {
            return;
        };
        let a = review.original();
        let pause = review.desired().as_str() == "paused";
        ui.separator();
        ui.strong(format!(
            "Review {} {}",
            if pause { "pause" } else { "resume" },
            a.name.as_deref().unwrap_or(&a.id)
        ));
        ui.label(format!("{} · revision {}", a.target.label(), a.revision));
        ui.small(&a.id);
        ui.label(format!(
            "{} -> {}",
            a.state.as_str(),
            review.desired().as_str()
        ));
        ui.label(format!(
            "{} · channels: {}",
            a.frequency,
            a.channel_summary()
        ));
        if let Some(c) = a.conditions.first() {
            ui.label(format!(
                "{} · {} · {}",
                c.left
                    .get("field")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("price"),
                c.op,
                c.right
                    .as_ref()
                    .and_then(|v| v.get("value"))
                    .map(ToString::to_string)
                    .unwrap_or_default()
            ));
        }
        ui.label(
            a.expires_at
                .map(|t| format!("Expires: {}", history_utc(t)))
                .unwrap_or_else(|| "No expiration".into()),
        );
        ui.label("Full conditions and existing notification settings are retained.");
        if pause {
            ui.label("Backend stops monitoring this alert.");
        } else {
            ui.label("Backend restarts monitoring and resets fired-bar deduplication. Existing notification channels may deliver new alerts.");
        }
        let key = (review.alert_id().to_owned(), review.revision());
        let confirm = ui
            .add_enabled(
                writable
                    && !self.sent_alerts.contains(&key)
                    && review.matches_current(&self.workspace, doc, now),
                egui::Button::new(if pause {
                    "Confirm pause"
                } else {
                    "Confirm resume"
                }),
            )
            .clicked();
        let cancel = ui.button("Cancel").clicked();
        if confirm
            && self
                .controls
                .as_mut()
                .is_some_and(|c| c.send(Action::SetAlertState(review.clone())))
        {
            self.sent_alerts.insert(key);
            self.pending_alert = Some(PendingAlert {
                sent: SentAlertUpdate::new(review.clone()),
                sent_at: std::time::Instant::now(),
            });
            self.allow_alert_state = false;
            self.alert_state_review = None;
            self.alert_status = Some("Sent explicit alert state change; awaiting backend.".into());
        } else if cancel {
            self.alert_state_review = None;
        }
    }
    fn show_create_alert(&mut self, ui: &mut egui::Ui, writable: bool) {
        let Some(doc) = self.feed.document.as_ref() else {
            return;
        };
        let e = &mut self.create_editor;
        ui.separator();
        ui.strong(format!(
            "New close-price alert: {} {}",
            doc.symbol(),
            doc.timeframe()
        ));
        if let Some(review) = e.review.as_ref() {
            let spec = review.spec();
            ui.label("Review exact new alert");
            ui.label(format!("Chart: {}", doc.id));
            ui.label(format!(
                "Close {} {}",
                spec["conditions"][0]["op"].as_str().unwrap_or(""),
                spec["conditions"][0]["right"]["value"]
            ));
            ui.label(format!(
                "Frequency: {} · no expiry",
                spec["frequency"].as_str().unwrap_or("")
            ));
            ui.label(format!(
                "Name: {}",
                spec["name"].as_str().unwrap_or("(none)")
            ));
            ui.label(format!(
                "Message: {}",
                spec["message"].as_str().unwrap_or("")
            ));
            ui.label(if spec["channels"]["toast"] == true {
                "Desktop toast explicitly enabled; sound/mobile off."
            } else {
                "Delivery channels off; evaluated by Host, stored in history."
            });
            ui.label("Creates an active alert. It may fire immediately. Host assigns ID; no automatic retry.");
            let key = review.key();
            if ui
                .add_enabled(
                    writable
                        && review.matches_current(&self.workspace, doc)
                        && !self.sent_creates.contains(&key)
                        && self.sent_creates.len() < 256,
                    egui::Button::new("Confirm create"),
                )
                .clicked()
                && self
                    .controls
                    .as_mut()
                    .is_some_and(|c| c.send(Action::CreateAlert(review.clone())))
            {
                self.sent_creates.insert(key);
                self.pending_create = Some((
                    SentAlertCreate::new(review.clone()),
                    std::time::Instant::now(),
                ));
                self.alert_status = Some("Creation dispatched once; awaiting HTTP result.".into());
                self.create_editor = CreateEditor::default();
                self.allow_alert_create = false;
            } else if ui.button("Cancel review").clicked() {
                e.review = None;
            }
            return;
        }
        ui.label("Threshold");
        ui.add(
            egui::TextEdit::singleline(&mut e.price)
                .hint_text("Enter close price")
                .desired_width(180.),
        );
        egui::ComboBox::from_id_salt("create-alert-op")
            .selected_text(&e.op)
            .show_ui(ui, |ui| {
                for v in [
                    "greater",
                    "less",
                    "crossing",
                    "crossing_up",
                    "crossing_down",
                ] {
                    ui.selectable_value(&mut e.op, v.into(), v);
                }
            });
        egui::ComboBox::from_id_salt("create-alert-frequency")
            .selected_text(&e.frequency)
            .show_ui(ui, |ui| {
                for v in [
                    "once",
                    "once_per_bar",
                    "once_per_bar_close",
                    "once_per_minute",
                ] {
                    ui.selectable_value(&mut e.frequency, v.into(), v);
                }
            });
        ui.label("Name (optional)");
        ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(180.));
        ui.label("Message (optional)");
        ui.add(egui::TextEdit::singleline(&mut e.message).desired_width(180.));
        ui.checkbox(&mut e.toast, "Desktop toast (opt-in)");
        ui.label("No expiration. Sound/mobile off. Host evaluates alerts.");
        let draft = e
            .price
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|threshold| {
                AlertCreate::review(
                    &self.workspace,
                    doc,
                    &NewPriceAlert {
                        threshold,
                        op: e.op.clone(),
                        frequency: e.frequency.clone(),
                        name: e.name.clone(),
                        message: e.message.clone(),
                        toast: e.toast,
                    },
                )
            })
            .filter(|d| !self.sent_creates.contains(&d.key()));
        if ui
            .add_enabled(
                writable && draft.is_some(),
                egui::Button::new("Review new alert"),
            )
            .clicked()
        {
            e.review = draft;
        } else if !e.price.is_empty() && draft.is_none() {
            ui.label("Invalid scope/input or duplicate spec; creation blocked.");
        }
    }
    fn show_workspace_alerts(&mut self, ui: &mut egui::Ui) {
        if !self.workspace_visible || self.workspace_worker.is_none() {
            return;
        }
        egui::Panel::right("workspace-alerts")
            .default_size(250.)
            .show(ui, |ui| {
                ui.heading(if self.history_visible {
                    "Alerts · stored history"
                } else if self.allow_alert_create {
                    "Alerts · new price alert"
                } else if self.allow_alert_state {
                    "Alerts · state review"
                } else if self.allow_alert_edit || self.alert_editor.is_some() {
                    "Alerts · threshold review"
                } else {
                    "Alerts · read-only"
                });
                ui.label(self.workspace_transport);
                if !self.workspace.ready {
                    ui.label("No current workspace alert snapshot. No stale price levels shown.");
                    return;
                }
                if let Some(h) = &self.workspace.health {
                    ui.label(format!(
                        "Pine: {} · Store: {}",
                        h.pine.state, h.alert_store.state
                    ));
                    if let Some(reason) = &h.alert_store.reason {
                        ui.colored_label(egui::Color32::LIGHT_RED, reason);
                    }
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.history_visible, false, "Alerts");
                    ui.selectable_value(&mut self.history_visible, true, "History");
                });
                if self.history_visible {
                    self.invalidate_alert_review("Review cancelled when switching to history.");
                    self.show_alert_history(ui);
                    return;
                }
                ui.label(format!(
                    "{} alerts · {} price levels on current chart",
                    self.workspace.alerts.len(),
                    self.scene.alert_lines()
                ));
                ui.separator();
                self.show_alert_editor(ui);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for a in &self.workspace.alerts {
                        ui.strong(
                            a.name
                                .as_deref()
                                .filter(|v| !v.is_empty())
                                .unwrap_or("Alert"),
                        );
                        ui.label(a.target.label());
                        ui.label(format!(
                            "{} · rev {} · {} fires",
                            a.state.as_str(),
                            a.revision,
                            a.fire_count
                        ));
                        if a.outdated {
                            ui.label("Indicator source changed");
                        }
                        for c in &a.conditions {
                            let left = c
                                .left
                                .get("field")
                                .or_else(|| c.left.get("kind"))
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("condition");
                            let levels = [c.right.as_ref(), c.right2.as_ref()]
                                .into_iter()
                                .flatten()
                                .filter_map(|v| v.get("value").and_then(serde_json::Value::as_f64))
                                .map(|n| format!("{n}"))
                                .collect::<Vec<_>>();
                            ui.label(format!("{left} {} {}", c.op, levels.join(" / ")));
                        }
                        if let Some(reason) = a
                            .reason
                            .as_ref()
                            .and_then(|v| v.get("message"))
                            .and_then(serde_json::Value::as_str)
                        {
                            ui.label(reason);
                        }
                        ui.separator();
                    }
                    ui.label("Received this connection (not historical log)");
                    for f in self.workspace.fired.iter().rev() {
                        ui.label(format!(
                            "{} · {}",
                            f.symbol,
                            chrono::DateTime::from_timestamp_millis(f.at)
                                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                                .unwrap_or_else(|| "unknown time".into())
                        ));
                        ui.label(&f.message);
                    }
                });
            });
    }
    fn drain(&mut self) {
        let mut batch = FeedBatch::new(&self.feed);
        for _ in 0..128 {
            let Ok(event) = self.worker.rx.try_recv() else {
                break;
            };
            match event {
                Event::Connecting => {
                    self.alert_history.bind(None);
                    self.transport = "Connecting";
                    self.invalidate_replay_request();
                    self.invalidate_drawing_reviews();
                    self.feed.await_replace();
                    batch.mark_reset();
                }
                Event::Connected => {
                    self.alert_history.bind(None);
                    self.transport = "Receiving";
                    self.error = None;
                }
                Event::Disconnected => {
                    self.alert_history.bind(None);
                    self.transport = "Disconnected; retrying";
                    self.invalidate_replay_request();
                    self.invalidate_drawing_reviews();
                    self.feed.await_replace();
                    batch.mark_reset();
                }
                Event::Finished => {
                    self.alert_history.bind(None);
                    self.invalidate_replay_request();
                    self.invalidate_drawing_reviews();
                    self.transport = if self.fixture {
                        "Fixture complete (offline)"
                    } else {
                        "Stream ended"
                    }
                }
                Event::Error(error) => {
                    self.alert_history.bind(None);
                    self.error = Some(error);
                    self.transport = "Data error";
                    self.invalidate_replay_request();
                    self.invalidate_drawing_reviews();
                    self.feed.await_replace();
                    batch.mark_reset();
                }
                Event::Data(message) => {
                    if let Message::Frame(frame) = *message {
                        match batch.apply(&mut self.feed, frame) {
                            Ok(_) => {}
                            Err(error) => {
                                self.alert_history.bind(None);
                                self.error = Some(error.to_string());
                                self.invalidate_replay_request();
                                self.invalidate_drawing_reviews();
                                self.feed.await_replace();
                                batch.mark_reset();
                            }
                        }
                    }
                }
            }
        }
        if self.scene.sync_batch(&self.feed, batch) == SceneUpdate::Rejected {
            self.alert_history.bind(None);
            self.error = Some("Native widget rejected canonical bar presentation".into());
            self.invalidate_replay_request();
            self.invalidate_drawing_reviews();
        }
        self.apply_navigation();
    }
    fn load_footprint_fixture(
        &mut self,
        path: &std::path::Path,
    ) -> Result<(), footprint_view::FootprintError> {
        if !self.fixture {
            return Err(footprint_view::FootprintError);
        }
        let doc = self
            .feed
            .document
            .as_ref()
            .ok_or(footprint_view::FootprintError)?;
        let cache = FootprintCache::from_fixture(doc, footprint_view::read_fixture(path)?)?;
        if self.scene.set_footprint_cache(&self.feed, cache) == SceneUpdate::Rejected {
            return Err(footprint_view::FootprintError);
        }
        Ok(())
    }
    fn load_orderbook_fixture(
        &mut self,
        path: &std::path::Path,
    ) -> Result<(), talyx_chart_native::orderbook_view::BookError> {
        use talyx_chart_native::orderbook_view::{BookError, Cache, read_fixture};
        if !self.fixture {
            return Err(BookError);
        }
        let cache = Cache::from_fixture(&self.feed, read_fixture(path)?)?;
        if self.scene.set_orderbook_cache(&self.feed, cache) == SceneUpdate::Rejected {
            return Err(BookError);
        }
        Ok(())
    }
    fn apply_navigation(&mut self) {
        if !self.feed.presentation_current() {
            return;
        }
        let Some(nav) = self.feed.navigation.take() else {
            return;
        };
        let date = |ms: Option<i64>| ms.and_then(chrono::DateTime::from_timestamp_millis);
        match nav.op.as_str() {
            "goto_time" => {
                if let Some(at) = date(nav.at) {
                    self.scene.chart.scroll_to_time(at);
                }
            }
            "goto_range" => {
                if let Some(from) = date(nav.from) {
                    if let Some(to) = date(nav.to)
                        && from < to
                    {
                        let range = egui_charts::widget::VisibleTimeRange::new(from, to);
                        if !self.scene.chart.set_visible_time_range(range) {
                            self.scene.chart.scroll_to_time(from);
                        }
                    } else {
                        self.scene.chart.scroll_to_time(from);
                    }
                }
            }
            "jump_latest" => self.scene.chart.scroll_to_real_time(false),
            "reset_view" => self.scene.chart.reset_chart_view(),
            "set_auto_scale" => {
                if let Some(auto) = nav.auto_scale {
                    let scale = self.scene.chart.price_scale_mut();
                    if auto {
                        scale.reset();
                    } else {
                        let range = scale.range();
                        scale.set_range(range.min, range.max);
                    }
                }
            }
            _ => {
                self.control_status = Some(format!("Unsupported navigation: {}", nav.op));
            }
        }
    }
    // A new connection generation cannot reuse an unsent review, even if
    // the server reports the same numeric revision after reconnect.
    fn invalidate_drawing_reviews(&mut self) {
        self.enable_drawing_add = false;
        self.enable_stored_edit = false;
        self.invalidate_alert_review("Review invalidated by chart connection change.");
        self.stored_editor = None;
        if self
            .reviewed_drawing
            .as_ref()
            .is_some_and(|(_, sent)| !sent)
        {
            self.reviewed_drawing = None;
        }
        if self.reviewed_stored.as_ref().is_some_and(|(_, sent)| !sent) {
            self.reviewed_stored = None;
        }
    }
    fn invalidate_replay_request(&mut self) {
        if self.pending_replay.take().is_some() {
            self.control_shared = false;
            self.control_status = Some(
                "Replay request interrupted; outcome unknown. Check current stream; no retry."
                    .into(),
            );
        }
    }
    fn controls_busy(&self) -> bool {
        self.pending_replay.is_some()
            || self
                .controls
                .as_ref()
                .is_some_and(|controls| controls.pending)
    }
    fn send_action(&mut self, action: Action) {
        if self.controls_busy() || !self.feed.presentation_current() {
            return;
        }
        let replay = if is_replay_action(&action) {
            let Some(sent) = SentReplay::review(&self.feed, &action) else {
                return;
            };
            Some(sent)
        } else {
            None
        };
        if self.control_shared
            && let Some(controls) = self.controls.as_mut()
            && controls.send(action.clone())
        {
            if let Some(sent) = replay {
                self.pending_replay = Some(sent);
            }
            if action.is_view() {
                self.last_reported_view = Some(action);
            } else {
                self.control_status = Some("Waiting for the Host stream…".into());
            }
        }
    }
    fn reconcile_replay_request(&mut self) {
        if self
            .pending_replay
            .as_ref()
            .is_some_and(|sent| !sent.scope_matches(&self.feed))
        {
            self.invalidate_replay_request();
            return;
        }
        if self
            .pending_replay
            .as_ref()
            .is_some_and(|sent| sent.confirmed(&self.feed))
        {
            self.pending_replay = None;
            self.control_status =
                Some("Replay request accepted and matching canonical stream received.".into());
        }
    }
    fn poll_control(&mut self) {
        let Some(response) = self.controls.as_mut().and_then(Controls::poll) else {
            return;
        };
        if let Action::ReadAlertLog(request) = &response.action {
            self.sync_history_scope();
            self.alert_history
                .receive(request, response.result.as_ref().map_err(String::as_str));
            return;
        }
        if let Action::CreateAlert(review) = &response.action {
            if let Some((sent, _)) = self.pending_create.as_mut() {
                sent.acknowledge(
                    review,
                    response.result.as_ref().map_err(String::as_str),
                    response.http_status,
                );
            }
            self.allow_alert_create = false;
            return;
        }
        let mutation = match &response.action {
            Action::UpdateAlertPrice(update) => Some(AlertMutation::Price(update.clone())),
            Action::SetAlertState(update) => Some(AlertMutation::State(update.clone())),
            _ => None,
        };
        if let Some(update) = mutation {
            if let Some(p) = self.pending_alert.as_mut() {
                p.sent.acknowledge(
                    &update,
                    response.result.as_ref().map_err(String::as_str),
                    response.http_status,
                );
            }
            self.allow_alert_edit = false;
            self.allow_alert_state = false;
            return;
        }
        if matches!(
            response.action,
            Action::AddDrawing { .. }
                | Action::UpdateDrawingAnchors { .. }
                | Action::DeleteDrawing { .. }
        ) {
            if let Some(sent) = self.pending_drawing.as_mut() {
                if sent.acknowledge(
                    &response.action,
                    response.result.as_ref().map_err(String::as_str),
                    response.http_status,
                ) {
                    self.control_status = Some(sent.reconcile(&self.feed).label());
                }
            }
            return;
        }
        match response.result {
            Ok(result) => match response.action {
                Action::Older { .. } | Action::Newer { .. } => {
                    let count = result.get("loaded").and_then(|v| v.as_u64()).unwrap_or(0);
                    if count == 0 {
                        if let Some(reached) = result.get("reachedStart").and_then(|v| v.as_bool())
                        {
                            self.feed.has_more_before = !reached;
                        }
                        if let Some(more) = result.get("hasMoreAfter").and_then(|v| v.as_bool()) {
                            self.feed.has_more_after = more;
                        }
                    }
                    self.control_status = Some(format!(
                        "Host history response: {count} rows; chart updates on stream."
                    ));
                }
                Action::JumpLatest => {
                    self.scene.chart.scroll_to_real_time(false);
                    self.control_status = Some("Host latest requested; waiting for stream.".into());
                }
                Action::ReplayStart { .. } | Action::ReplayStep { .. } | Action::ReplayStop => {
                    if let Some(sent) = self.pending_replay.as_mut()
                        && sent.acknowledge(&response.action)
                    {
                        self.control_status = Some(
                            "Host replay accepted; awaiting matching state and canonical bars."
                                .into(),
                        );
                    }
                }
                _ => {}
            },
            Err(error) => {
                self.pending_replay = None;
                self.control_status = Some(error);
                // Do not repeat a failed command or continue sending viewport mutations automatically.
                self.control_shared = false;
                self.invalidate_drawing_reviews();
                self.pending_view = None;
                self.last_reported_view = None;
            }
        }
    }
    fn reconcile_drawing_edit(&mut self) {
        let Some(sent) = self.pending_drawing.as_ref() else {
            return;
        };
        let outcome = sent.reconcile(&self.feed);
        if !outcome.terminal() {
            return;
        }
        let sent = self.pending_drawing.take().expect("pending drawing");
        self.control_status = Some(outcome.label());
        match sent.review() {
            DrawingReview::Add(draft) => {
                self.reviewed_drawing = None;
                // Local geometry remains visible on an ambiguous/rejected
                // result; exact HTTP AND authoritative stream are required.
                if outcome == DrawingOutcome::Confirmed
                    && record(&self.scene.chart, draft.local_id, &draft.record_id)
                        .is_ok_and(|r| r == draft.record)
                {
                    self.scene
                        .chart
                        .drawings_mut()
                        .delete_drawing(draft.local_id);
                }
                self.draft_selection = None;
            }
            DrawingReview::Stored(_) => {
                self.reviewed_stored = None;
                self.stored_editor = None;
            }
        }
    }
    fn show_drawing_add(&mut self, ui: &mut egui::Ui) {
        if self.controls.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.enable_drawing_add,
                "Allow explicit new drawing additions",
            );
            if !self.enable_drawing_add {
                return;
            }
            ui.label(
                "Appends local price-pane drawings only; existing edits use a separate review.",
            );
            let candidates = self
                .scene
                .chart
                .drawings()
                .drawings
                .iter()
                .filter(|d| {
                    eligible(&self.scene.chart, d.id) && !self.sent_drawings.contains(&d.id)
                })
                .map(|d| (d.id, format!("{:?} #{}", d.tool_type, d.id)))
                .collect::<Vec<_>>();
            if self
                .draft_selection
                .is_none_or(|id| !candidates.iter().any(|(n, _)| *n == id))
            {
                self.draft_selection = candidates.first().map(|(id, _)| *id);
            }
            egui::ComboBox::from_id_salt("save-drawing-selected")
                .selected_text(
                    candidates
                        .iter()
                        .find(|(id, _)| Some(*id) == self.draft_selection)
                        .map(|(_, s)| s.as_str())
                        .unwrap_or("No eligible local drawing"),
                )
                .show_ui(ui, |ui| {
                    for (id, label) in &candidates {
                        ui.selectable_value(&mut self.draft_selection, Some(*id), label);
                    }
                });
            let ready = self.transport == "Receiving"
                && !self.controls_busy()
                && self.reviewed_drawing.is_none()
                && self.reviewed_stored.is_none();
            if ui
                .add_enabled(
                    ready && self.draft_selection.is_some(),
                    egui::Button::new("Review add"),
                )
                .clicked()
                && let Some(id) = self.draft_selection
            {
                match Draft::review(&self.scene.chart, &self.feed, id) {
                    Ok(d) => {
                        self.reviewed_drawing = Some((d, false));
                        self.control_status = None;
                    }
                    Err(e) => self.control_status = Some(e.into()),
                }
            }
        });
        if let Some((draft, sent)) = self.reviewed_drawing.as_ref() {
            if *sent {
                ui.label(format!(
                    "Awaiting Chart revision/record {}. Never automatically resend.",
                    draft.record_id
                ));
                if ui
                    .add_enabled(
                        !self.controls_busy(),
                        egui::Button::new("Stop tracking (do not resend)"),
                    )
                    .clicked()
                {
                    self.reviewed_drawing = None;
                    self.pending_drawing = None;
                    self.control_status =
                        Some("Stopped tracking; drawing outcome unconfirmed. No retry.".into());
                }
            } else {
                ui.label(format!(
                    "Review: {} → current group {} at revision {}. Adds ONE new record only.",
                    draft.record["tool"].as_str().unwrap_or("drawing"),
                    draft.group,
                    draft.base_revision
                ));
                let valid = self.enable_drawing_add
                    && self.transport == "Receiving"
                    && !self.controls_busy()
                    && draft.matches_current(&self.scene.chart, &self.feed);
                if !valid {
                    ui.label("Chart revision, group, drawing, or connection changed. Cancel and review again.");
                }
                let mut do_send = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    do_send = ui
                        .add_enabled(valid, egui::Button::new("Confirm add to Chart"))
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if do_send {
                    let review = DrawingReview::Add(draft.clone());
                    let action = review.action();
                    if self.controls.as_mut().is_some_and(|c| c.send(action)) {
                        self.pending_drawing = Some(SentDrawing::new(review));
                        self.sent_drawings.insert(draft.local_id);
                        if let Some((_, sent)) = self.reviewed_drawing.as_mut() {
                            *sent = true;
                        }
                    }
                } else if cancel {
                    self.reviewed_drawing = None;
                }
            }
        }
    }
    fn show_stored_edit(&mut self, ui: &mut egui::Ui) {
        if self.controls.is_none() && !self.fixture_stored_preview {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.enable_stored_edit, "Allow explicit stored drawing edits");
            if !self.enable_stored_edit || self.reviewed_stored.is_some() {return;}
            let candidates = stored_candidates(&self.feed);
            let selected=self.stored_editor.as_ref().and_then(|e|e.before["id"].as_str()).unwrap_or("Select drawing").to_owned();
            egui::ComboBox::from_id_salt("stored-drawing-selected").selected_text(selected).show_ui(ui, |ui| {
                for record in candidates {
                    let id=record["id"].as_str().unwrap_or("");
                    let label=format!("{} · {}",record["tool"].as_str().unwrap_or("drawing"),id);
                    if ui.selectable_label(self.stored_editor.as_ref().is_some_and(|e|e.before==record),label).clicked() {
                        self.stored_editor=StoredEditor::new(&self.feed,record);
                    }
                }
            });
            if ui.button("Clear selection").clicked() {self.stored_editor=None;}
            ui.label("Only unlocked, unsynced, visible price-pane drawings; one record, no workspace save.");
            if self.fixture_stored_preview {ui.small("Offline editor example: Host actions disabled");}
        });
        let ready = self.enable_stored_edit
            && self.controls.is_some()
            && self.transport == "Receiving"
            && !self.controls_busy()
            && self.reviewed_drawing.is_none();
        if self.enable_stored_edit && self.reviewed_stored.is_none() {
            if let Some(editor) = self.stored_editor.as_mut() {
                let current = editor.matches_current(&self.feed);
                if !current {
                    ui.label("Stored record/revision/group changed; clear selection and reselect.");
                }
                for (index, (time, price)) in editor.fields.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Anchor {} UTC epoch ms", index + 1));
                        ui.add(egui::TextEdit::singleline(time).desired_width(130.));
                        if let Some(instant) = time
                            .trim()
                            .parse::<i64>()
                            .ok()
                            .and_then(chrono::DateTime::from_timestamp_millis)
                        {
                            ui.small(instant.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string());
                        }
                        ui.label("Price");
                        ui.add(egui::TextEdit::singleline(price).desired_width(100.));
                    });
                }
                let mut request = None;
                ui.horizontal_wrapped(|ui| {
                    let points = editor.points();
                    if ui
                        .add_enabled(
                            ready && current && points.is_some(),
                            egui::Button::new("Review anchor update"),
                        )
                        .clicked()
                    {
                        request = points.map(Some);
                    }
                    if ui
                        .add_enabled(ready && current, egui::Button::new("Review removal"))
                        .clicked()
                    {
                        request = Some(None);
                    }
                });
                if let Some(points) = request {
                    match StoredDraft::review(&self.feed, &editor.before, points) {
                        Ok(d) => {
                            let key = (
                                d.chart_id.clone(),
                                d.group.clone(),
                                d.record_id.clone(),
                                d.base_revision,
                            );
                            if self.sent_stored.contains(&key) {
                                self.control_status=Some("A command for this record and revision was already sent; no retry.".into());
                            } else {
                                self.reviewed_stored = Some((d, false));
                                self.control_status = None;
                            }
                        }
                        Err(e) => self.control_status = Some(e.into()),
                    }
                }
            }
        }
        if let Some((draft, sent)) = self.reviewed_stored.as_ref() {
            if *sent {
                ui.label(format!(
                    "Awaiting exact stored record change for {}. Never automatically resend.",
                    draft.record_id
                ));
                if ui
                    .add_enabled(
                        !self.controls_busy(),
                        egui::Button::new("Stop tracking stored edit (do not resend)"),
                    )
                    .clicked()
                {
                    self.reviewed_stored = None;
                    self.pending_drawing = None;
                    self.control_status =
                        Some("Stopped tracking; stored edit outcome unconfirmed. No retry.".into());
                    self.stored_editor = None;
                }
            } else {
                let verb = if draft.points.is_some() {
                    "Update anchors"
                } else {
                    "Remove"
                };
                ui.label(format!(
                    "Review: {verb} {} in {} revision {}. Other stored records unchanged.",
                    draft.record_id, draft.group, draft.base_revision
                ));
                ui.label(format!("Before: {}", draft.before["points"]));
                if let Some(points) = &draft.points {
                    ui.label(format!("After: {points}"));
                } else {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        "This removes the selected record from the open Chart and may pause related drawing alerts.",
                    );
                }
                let valid = ready && draft.matches_current(&self.feed);
                if !valid {
                    ui.label(
                        "Revision, record, group or connection changed. Cancel and select again.",
                    );
                }
                let (mut confirm, mut cancel) = (false, false);
                ui.horizontal_wrapped(|ui| {
                    confirm = ui
                        .add_enabled(valid, egui::Button::new(format!("Confirm {verb}")))
                        .clicked();
                    cancel = ui.button("Cancel stored edit").clicked();
                });
                if confirm {
                    let key = (
                        draft.chart_id.clone(),
                        draft.group.clone(),
                        draft.record_id.clone(),
                        draft.base_revision,
                    );
                    if self
                        .controls
                        .as_mut()
                        .is_some_and(|c| c.send(draft.action()))
                    {
                        self.pending_drawing =
                            Some(SentDrawing::new(DrawingReview::Stored(draft.clone())));
                        self.sent_stored.insert(key);
                        if let Some((_, sent)) = self.reviewed_stored.as_mut() {
                            *sent = true;
                        }
                    }
                } else if cancel {
                    self.reviewed_stored = None;
                    self.stored_editor = None;
                }
            }
        }
    }
    fn view_action(&self) -> Option<Action> {
        let range = self.scene.chart.visible_time_range()?;
        let mut visible = self.feed.bars().filter(|bar| {
            bar.time >= range.from.timestamp_millis() && bar.time <= range.to.timestamp_millis()
        });
        let first = visible.next()?.time;
        let mut last = first;
        let mut count = 1;
        for bar in visible {
            last = bar.time;
            count += 1;
        }
        if self.feed.bars().last().is_some_and(|bar| bar.time == last) && !self.feed.has_more_after
        {
            Some(Action::ViewLatest { bars: count })
        } else {
            Some(Action::View {
                left: first,
                right: last,
            })
        }
    }
    fn report_visible_range(&mut self) {
        if !self.control_shared
            || !self.feed.presentation_current()
            || self.feed.partial
            || !self.feed.complete_window()
        {
            return;
        }
        let Some(action) = self.view_action() else {
            return;
        };
        if self.last_reported_view.as_ref() == Some(&action) {
            self.pending_view = None;
            return;
        }
        if let Some((candidate, since)) = self.pending_view.as_ref()
            && candidate == &action
        {
            if since.elapsed() >= Duration::from_millis(400) && !self.controls_busy() {
                self.pending_view = None;
                self.send_action(action);
            }
        } else {
            self.pending_view = Some((action, std::time::Instant::now()));
        }
    }
    fn show_host_controls(&mut self, ui: &mut egui::Ui) {
        if self.controls.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(
                    &mut self.control_shared,
                    "Control shared chart history / replay",
                )
                .changed()
            {
                self.last_reported_view = None;
                self.pending_view = None;
                self.control_status = None;
            }
            if !self.control_shared {
                return;
            }
            ui.label("Affects the same open chart's runtime; no persisted edits or orders.");
            if self
                .pending_replay
                .as_ref()
                .is_some_and(SentReplay::waiting_long)
                && self.controls.as_ref().is_some_and(|c| !c.pending)
                && ui.button("Stop waiting (outcome unknown)").clicked()
            {
                self.invalidate_replay_request();
                return;
            }
            let ready = self.feed.presentation_current()
                && !self.feed.partial
                && self.feed.complete_window()
                && !self.controls_busy();
            if ui
                .add_enabled(
                    ready && self.feed.has_more_before && !self.feed.replay,
                    egui::Button::new("Older 500"),
                )
                .clicked()
            {
                self.send_action(Action::Older { bars: 500 });
            }
            if ui
                .add_enabled(
                    ready && self.feed.has_more_after && !self.feed.replay,
                    egui::Button::new("Newer 500"),
                )
                .clicked()
            {
                self.send_action(Action::Newer { bars: 500 });
            }
            if ui
                .add_enabled(
                    ready && !self.feed.replay,
                    egui::Button::new("Return to live"),
                )
                .clicked()
            {
                self.send_action(Action::JumpLatest);
            }
            let at = self.scene.chart.visible_time_range().and_then(|r| {
                self.feed
                    .bars()
                    .find(|b| b.time >= r.from.timestamp_millis())
                    .map(|b| b.time)
            });
            let can_start = ready
                && at.is_some_and(|t| {
                    !self.feed.replay || self.feed.replay_at.is_some_and(|clock| t < clock)
                });
            if ui
                .add_enabled(
                    can_start,
                    egui::Button::new(if self.feed.replay {
                        "Rewind replay to view start"
                    } else {
                        "Replay from view start"
                    }),
                )
                .clicked()
                && let Some(at) = at
            {
                self.send_action(Action::ReplayStart { at });
            }
            if ui
                .add_enabled(
                    ready && self.feed.replay && !self.feed.replay_end,
                    egui::Button::new("Step 1"),
                )
                .clicked()
            {
                self.send_action(Action::ReplayStep { bars: 1 });
            }
            if ui
                .add_enabled(ready && self.feed.replay, egui::Button::new("Stop replay"))
                .clicked()
            {
                self.send_action(Action::ReplayStop);
            }
        });
        if let Some(status) = &self.control_status {
            ui.label(status);
        }
    }
    fn toggle_study(&mut self, ui: &mut egui::Ui, i: usize, label: &str) {
        let mut active = self.studies[i].is_some();
        if ui.checkbox(&mut active, label).changed() {
            if active {
                use egui_charts::studies::Indicator;
                let indicator: Box<dyn Indicator> = match i {
                    0 => Box::new(SMA::new(20)),
                    1 => Box::new(EMA::new(50)),
                    2 => Box::new(RSI::new(14)),
                    _ => Box::new(BollingerBands::new(20, 2.0)),
                };
                self.studies[i] = Some(self.scene.chart.add_indicator(indicator));
            } else if let Some(id) = self.studies[i].take() {
                self.scene.chart.remove_series(id);
            }
        }
    }
}
impl NativeChart {
    fn render_ui(&mut self, ui: &mut egui::Ui) {
        self.drain();
        self.drain_workspace();
        self.sync_history_scope();
        if self.fixture
            && self.feed.loaded
            && let Some(path) = self.pending_footprint.take()
        {
            match self.load_footprint_fixture(&path) {
                Ok(()) => self
                    .scene
                    .chart
                    .set_visible_bars((self.feed.closed().len() + 2).clamp(8, 30)),
                Err(e) => self.footprint_error = Some(e.to_string()),
            }
        }
        if self.fixture
            && self.feed.loaded
            && let Some(path) = self.pending_orderbook.take()
        {
            match self.load_orderbook_fixture(&path) {
                Ok(()) => self
                    .scene
                    .chart
                    .set_visible_bars((self.feed.closed().len() + 2).clamp(8, 80)),
                Err(e) => self.orderbook_error = Some(e.to_string()),
            }
        }
        self.poll_control();
        self.reconcile_replay_request();
        self.reconcile_drawing_edit();
        self.reconcile_alert_edit();
        let theme = if self.use_dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        egui_charts::theme::apply_to_egui(ui.ctx(), &theme);
        self.scene.prepare_paint(
            &self.feed,
            &theme,
            Some(&self.workspace),
            self.fixture || self.transport != "Stream ended",
        );
        ui.set_style(ui.ctx().global_style());
        egui::Panel::top("chart-controls").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("TALYX / CHART");
                ui.label(if self.fixture { "OFFLINE FIXTURE" } else if self.control_shared { "HOST STREAM + OPT-IN CONTROLS" } else { "READ-ONLY HOST STREAM" });
                ui.separator();
                ui.label(self.transport);
                if let Some(status) = &self.feed.status { ui.label(format!("Market: {status}")); }
                if let Some(minutes) = self.feed.delay_minutes { ui.label(format!("Delay: {minutes} min")); }
                if self.feed.replay { ui.label("BACKEND REPLAY"); }
                if self.scene.presentation_pending() { ui.label("REPLAY/LIVE TRANSITION · DATA WITHHELD"); }
                if self.feed.live_only { ui.label("LIVE ONLY"); }
                if self.feed.partial || (self.feed.loaded && !self.feed.complete_window()) { ui.label("LOADING HISTORY"); }
                if self.feed.has_more_before { ui.label("Older history available"); }
                ui.checkbox(&mut self.use_dark, "Dark");
                let mut dom_open=self.scene.dom_visible();
                if ui.checkbox(&mut dom_open,"DOM").changed(){self.scene.set_dom_visible(dom_open);}
                if self.workspace_worker.is_some(){ui.checkbox(&mut self.workspace_visible,"Alerts");ui.label(self.workspace_transport);}
            });
            ui.horizontal_wrapped(|ui| {
                if let Some(doc) = &self.feed.document {
                    ui.label(format!("{}  |  {}  |  {}", doc.symbol(), doc.timeframe(), doc.chart_type));
                }
                ui.label(format!("{} closed bars", if self.feed.presentation_current() { self.feed.closed().len() } else { 0 }));
                if self.feed.forming().is_some() { ui.label("forming bar"); }
                if self.feed.bars().last().is_some_and(|bar| bar.volume.is_none()) { ui.label("Latest volume unavailable"); }
                ui.separator();
                let mut visual = self.scene.visual();
                egui::ComboBox::from_id_salt("visual").selected_text(visual.map_or("Document".into(), |v| format!("{v:?}"))).show_ui(ui, |ui| {
                    ui.selectable_value(&mut visual, None, "Document style");
                    for (label, value) in [("Candles", ChartType::Candles), ("OHLC", ChartType::Bars),
                        ("Hollow", ChartType::HollowCandles), ("Line", ChartType::Line), ("Area", ChartType::Area),
                        ("HLC area", ChartType::HlcArea), ("Step", ChartType::StepLine)] {
                        ui.selectable_value(&mut visual, Some(value), label);
                    }
                });
                if visual != self.scene.visual(){
                    if self.scene.set_visual(&self.feed,visual)==SceneUpdate::Rejected {
                        self.error=Some("Unsupported local chart visual style".into());
                    }
                }
                if ui.button("Latest / 120").clicked() { self.scene.chart.set_visible_bars(120); self.scene.chart.scroll_to_real_time(false); }
                ui.separator();
                ui.label(format!("Backend plots: {}", self.scene.backend_plots()));
                ui.label("Local studies:");
                for (i, label) in ["SMA20", "EMA50", "RSI14", "BB20"].iter().enumerate() { self.toggle_study(ui, i, label); }
            });
            self.show_host_controls(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Stored drawings: {} (canvas preview)",self.scene.stored_drawings()));
                if self.scene.pending_drawings()>0 {ui.label(format!("{} drawing tools pending",self.scene.pending_drawings()));}
                ui.label("Local drawings:");
                for (name, tool) in [("Cursor", None), ("Trend", Some(DrawingToolType::TrendLine)), ("H-line",Some(DrawingToolType::HorizontalLine)), ("V-line",Some(DrawingToolType::VerticalLine)), ("Fib", Some(DrawingToolType::FibonacciRetracement))] {
                    if ui.button(name).clicked() { self.scene.chart.drawings_mut().set_active_tool(tool); }
                }
                if ui.button("Clear local drawings").clicked() { self.scene.chart.drawings_mut().clear_all(); }
                if self.feed.unsupported_frames > 0 { ui.label(format!("{} event frames not yet rendered", self.feed.unsupported_frames)); }
                if self.scene.pending_outputs() > 0 { ui.label(format!("{} rich/unsupported plots pending", self.scene.pending_outputs())); }
            });
            self.show_drawing_add(ui);
            self.show_stored_edit(ui);
            if let Some(doc) = &self.feed.document && matches!(doc.chart_type.as_str(), "renko" | "kagi" | "point_figure" | "line_break" | "range" | "heikin_ashi" | "footprint") {
                if doc.chart_type=="footprint"{
                    if self.scene.footprint_active(&self.feed){
                        let (count,inferred)=self.scene.footprint_counts();
                        let cluster=footprint_view::ClusterMode::for_doc(doc).map_or("unsupported",|c|c.as_str());
                        ui.label(format!("OFFLINE Market clusters · {} scoped rows · {} inferred (~) · {} · VA 70%",count,inferred,cluster));
                    }else{
                        ui.label("Market footprint fixture unavailable or style overridden; candle fallback. Live Market bridge not connected.");
                    }
                }else{
                match self.scene.projection_mode(&self.feed) {
                    Some(projection_view::ProjectionMode::Kagi)=>{ui.label("Backend-projected Kagi · native yang/yin geometry");}
                    Some(projection_view::ProjectionMode::PointFigure(Some(b)))=>{ui.label(format!("Backend-projected Point & Figure · box {b}"));},
                    Some(projection_view::ProjectionMode::PointFigure(None))=>{ui.label("Point & Figure waiting for a valid backend box size");},
                    None=>{ui.label("Backend display rows, no second projection; specialized style pending or locally overridden.");}
                }
                }
            }
            if self.feed.document.as_ref().is_some_and(talyx_chart_native::orderbook_view::requested){
                if self.scene.liquidity_active(){
                    let cache=self.scene.orderbook();
                    ui.label(format!("OFFLINE Market order book · {} received minute snapshots · sizes (not executions)",cache.records.len()));
                }else{ui.label("Order-book liquidity unavailable or hidden; live Market bridge not connected.");}
            }
            if let Some(e)=&self.orderbook_error{ui.colored_label(egui::Color32::LIGHT_RED,e);}
            if let Some(e)=&self.footprint_error { ui.colored_label(egui::Color32::LIGHT_RED,e); }
            for (id, error) in &self.feed.indicator_errors { ui.label(format!("Indicator {id}: {error}")); }
            if let Some(error) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED, error); }
            if let Some(problem) = &self.feed.problem {
                if let Some(message) = problem.get("message").and_then(|v| v.as_str()) { ui.label(message); }
            }
        });
        self.scene.prepare_paint(
            &self.feed,
            &theme,
            Some(&self.workspace),
            self.fixture || self.transport != "Stream ended",
        );
        self.show_workspace_alerts(ui);
        self.scene.show_dom(
            ui,
            &self.feed,
            &theme,
            self.fixture || self.transport != "Stream ended",
            if self.fixture {
                talyx_chart_native::dom_view::Context::OfflineFixture
            } else {
                talyx_chart_native::dom_view::Context::VerifiedReadOnly
            },
        );
        egui::CentralPanel::default().show(ui, |ui| {
            if !self.feed.loaded {
                ui.label("Waiting for a complete initial price stream; no stale data are shown.");
            }
            self.scene.show(ui);
            // Consume widget events even when this read-only preview does not act on them.
            for _ in self.scene.chart.drain_events() {}
        });
        self.report_visible_range();
        if !self.fixture || self.transport != "Fixture complete (offline)" {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
}
impl eframe::App for NativeChart {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_ui(ui);
    }
}
#[cfg(test)]
mod stored_editor_tests {
    use super::*;
    #[test]
    fn selection_is_bound_to_revision_group_and_connection_review_is_invalidated() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo.ndjson");
        let mut app = NativeChart::new(Source::Fixture(fixture), true);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while app.transport != "Fixture complete (offline)" {
            app.drain();
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        let record = stored_candidates(&app.feed)
            .into_iter()
            .next()
            .expect("eligible fixture");
        let editor = StoredEditor::new(&app.feed, record.clone()).unwrap();
        assert!(editor.matches_current(&app.feed));
        let original = app.feed.drawing_group.clone().unwrap();
        let mut other = app.feed.document.as_ref().unwrap().drawings[&original].clone();
        assert!(other.as_array_mut().is_some());
        app.feed.document.as_mut().unwrap().drawings["other-group"] = other;
        app.feed.drawing_group = Some("other-group".into());
        assert!(!editor.matches_current(&app.feed)); // identical record, wrong group
        app.feed.drawing_group = Some(original);
        app.feed.revision = Some(editor.revision + 1);
        assert!(!editor.matches_current(&app.feed));
        app.feed.revision = Some(editor.revision);
        assert!(editor.matches_current(&app.feed));
        app.stored_editor = Some(editor);
        app.reviewed_stored = Some((
            StoredDraft::review(&app.feed, &record, None).unwrap(),
            false,
        ));
        app.enable_stored_edit = true;
        app.invalidate_drawing_reviews();
        assert!(app.reviewed_stored.is_none());
        assert!(app.stored_editor.is_none());
        assert!(!app.enable_stored_edit);
        app.reviewed_stored = Some((StoredDraft::review(&app.feed, &record, None).unwrap(), true));
        app.invalidate_drawing_reviews();
        assert!(app.reviewed_stored.is_some()); // sent review may still reconcile, never resend
    }
    #[test]
    fn standalone_uses_common_drawing_ack_and_never_confirms_stream_only() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo.ndjson");
        let mut app = NativeChart::new(Source::Fixture(fixture), true);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while app.transport != "Fixture complete (offline)" {
            app.drain();
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        let before = stored_candidates(&app.feed).into_iter().next().unwrap();
        let draft = StoredDraft::review(&app.feed, &before, None).unwrap();
        let action = draft.action();
        let key = (
            draft.chart_id.clone(),
            draft.group.clone(),
            draft.record_id.clone(),
            draft.base_revision,
        );
        app.sent_stored.insert(key.clone());
        app.reviewed_stored = Some((draft.clone(), true));
        app.pending_drawing = Some(SentDrawing::new(DrawingReview::Stored(draft.clone())));
        // Simulate the canonical fixture document arriving before HTTP; only
        // the real Host integration test performs real HTTP/stream updates.
        app.feed.revision = Some(draft.base_revision + 1);
        app.feed.document.as_mut().unwrap().drawings[&draft.group]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["id"].as_str() != Some(&draft.record_id));
        app.reconcile_drawing_edit();
        assert!(app.reviewed_stored.is_some());
        assert!(app.pending_drawing.is_some());
        assert!(app.pending_drawing.as_mut().unwrap().acknowledge(
            &action,
            Err("lost response"),
            Some(200)
        ));
        app.reconcile_drawing_edit();
        assert!(app.reviewed_stored.is_none());
        assert!(app.pending_drawing.is_none());
        assert!(app.sent_stored.contains(&key));
        assert!(app.control_status.as_deref().unwrap().contains("unknown"));
        assert!(
            !app.control_status
                .as_deref()
                .unwrap()
                .contains("confirm drawing edit")
        );

        let response = serde_json::json!({"chartId":draft.chart_id,"revision":draft.base_revision+1,
            "drawingGroup":draft.group,"document":{"id":draft.chart_id,"drawings":app.feed.document.as_ref().unwrap().drawings},"syncedCharts":[]});
        // Separate reconciliation of a matching acknowledgement, not a retry.
        app.reviewed_stored = Some((draft.clone(), true));
        app.pending_drawing = Some(SentDrawing::new(DrawingReview::Stored(draft)));
        assert!(app.pending_drawing.as_mut().unwrap().acknowledge(
            &action,
            Ok(&response),
            Some(200)
        ));
        app.reconcile_drawing_edit();
        assert!(app.reviewed_stored.is_none());
        assert!(app.sent_stored.contains(&key));
        assert!(
            app.control_status
                .as_deref()
                .unwrap()
                .contains("HTTP and authoritative")
        );
    }
}
