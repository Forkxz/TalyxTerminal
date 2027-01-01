//! Native, opt-in front end for the existing Talyx Chart module.
use eframe::egui;
#[cfg(all(target_os = "linux", feature = "headless-capture"))]
mod capture;
use egui_charts::{
    ChartType,
    drawings::DrawingToolType,
    model::{BarData, Timeframe},
    studies::{BollingerBands, EMA, RSI, SMA},
    theme::Theme,
    widget::{Chart, SeriesId},
};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    time::Duration,
};
use talyx_chart_native::{
    adapter::{document_renderer as renderer, render_bar},
    controls::{Action, Controls},
    drawing_commit::{Draft, StoredDraft, eligible, record, stored_candidates},
    drawing_view::StoredDrawings,
    feed::{Feed, MAX_BARS},
    series_view::ExternalView,
    transport::{Event, Source, Worker},
    wire::Message,
    workspace_alerts::{AlertLineView, WorkspaceAlerts},
};

const USAGE: &str = "talyx-chart-native --fixture <ndjson> | --headless-fixture <ndjson> | --live <loopback-host-origin> <workspace-id> <chart-id>\nLive mode requires TALYX_WINDOW_SESSION in the environment; never put a session in argv.";
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if let [flag, path] = args.as_slice() {
        if flag == "--headless-fixture" {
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
            let rows = app.chart.bars(SeriesId::MAIN).len();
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
                || (theme.len() == 2 && theme[0] == "alerts"))
        {
            let mut app = NativeChart::new(Source::Fixture(PathBuf::from(fixture)), true);
            app.use_dark = theme != ["light"];
            if theme.len() == 2 && theme[0] == "alerts" {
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
    let (source, fixture) = match args.as_slice() {
        [flag, path] if flag == "--fixture" => (Source::Fixture(PathBuf::from(path)), true),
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
struct NativeChart {
    chart: Chart,
    worker: Worker,
    workspace_worker: Option<Worker>,
    workspace: WorkspaceAlerts,
    workspace_lines: AlertLineView,
    workspace_transport: &'static str,
    workspace_error: bool,
    workspace_visible: bool,
    feed: Feed,
    fixture: bool,
    transport: &'static str,
    error: Option<String>,
    selected: Option<ChartType>,
    last_document: Option<talyx_chart_native::wire::Document>,
    studies: [Option<SeriesId>; 4],
    external: ExternalView,
    drawings: StoredDrawings,
    controls: Option<Controls>,
    control_shared: bool,
    enable_drawing_add: bool,
    enable_stored_edit: bool,
    fixture_stored_preview: bool,
    stored_editor: Option<StoredEditor>,
    reviewed_stored: Option<(StoredDraft, bool)>,
    sent_stored: std::collections::BTreeSet<(String, String, String, u64)>,
    draft_selection: Option<usize>,
    reviewed_drawing: Option<(Draft, bool)>,
    sent_drawings: std::collections::BTreeSet<usize>,
    control_status: Option<String>,
    last_reported_view: Option<Action>,
    pending_view: Option<(Action, std::time::Instant)>,
    use_dark: bool,
}
impl NativeChart {
    fn new(source: Source, fixture: bool) -> Self {
        let mut chart = Chart::new(BarData::from_bars(Vec::new()));
        chart.set_visible_bars(120);
        chart.set_bar_limit(SeriesId::MAIN, NonZeroUsize::new(MAX_BARS + 1));
        Self {
            chart,
            worker: talyx_chart_native::transport::spawn(source),
            workspace_worker: None,
            workspace: WorkspaceAlerts::default(),
            workspace_lines: AlertLineView::default(),
            workspace_transport: "Workspace unavailable",
            workspace_error: false,
            workspace_visible: false,
            feed: Feed::default(),
            fixture,
            transport: "Connecting",
            error: None,
            selected: None,
            last_document: None,
            studies: [None; 4],
            external: ExternalView::default(),
            drawings: StoredDrawings::default(),
            controls: None,
            control_shared: false,
            enable_drawing_add: false,
            enable_stored_edit: false,
            fixture_stored_preview: false,
            stored_editor: None,
            reviewed_stored: None,
            sent_stored: std::collections::BTreeSet::new(),
            draft_selection: None,
            reviewed_drawing: None,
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
    }
    fn show_workspace_alerts(&mut self, ui: &mut egui::Ui) {
        if !self.workspace_visible || self.workspace_worker.is_none() {
            return;
        }
        egui::Panel::right("workspace-alerts")
            .default_size(250.)
            .show(ui, |ui| {
                ui.heading("Alerts · read-only");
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
                ui.label(format!(
                    "{} alerts · {} price levels on current chart",
                    self.workspace.alerts.len(),
                    self.workspace_lines.count()
                ));
                ui.separator();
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
        let mut dirty = false;
        let mut updates_only = true;
        let was_loaded = self.feed.loaded;
        let old_forming = self.feed.forming().map(|bar| bar.time);
        // Coalesce multiple binary/text frames in arrival order into one renderer update.
        for _ in 0..128 {
            let Ok(event) = self.worker.rx.try_recv() else {
                break;
            };
            match event {
                Event::Connecting => {
                    self.transport = "Connecting";
                    self.invalidate_drawing_reviews();
                    self.feed.await_replace();
                    dirty = true;
                    updates_only = false;
                }
                Event::Connected => {
                    self.transport = "Receiving";
                    self.error = None;
                }
                Event::Disconnected => {
                    self.transport = "Disconnected; retrying";
                    self.invalidate_drawing_reviews();
                    self.feed.await_replace();
                    dirty = true;
                    updates_only = false;
                }
                Event::Finished => {
                    self.invalidate_drawing_reviews();
                    self.transport = if self.fixture {
                        "Fixture complete (offline)"
                    } else {
                        "Stream ended"
                    }
                }
                Event::Error(error) => {
                    self.error = Some(error);
                    self.transport = "Data error";
                    self.invalidate_drawing_reviews();
                    self.feed.await_replace();
                    dirty = true;
                    updates_only = false;
                }
                Event::Data(message) => {
                    if let Message::Frame(frame) = *message {
                        let is_update =
                            matches!(&frame, talyx_chart_native::wire::Frame::Update { .. });
                        match self.feed.apply(frame) {
                            Ok(changed) => {
                                dirty |= changed;
                                if changed && !is_update {
                                    updates_only = false;
                                }
                            }
                            Err(error) => {
                                self.error = Some(error.to_string());
                                self.invalidate_drawing_reviews();
                                self.feed.await_replace();
                                dirty = true;
                                updates_only = false;
                            }
                        }
                    }
                }
            }
        }
        if !dirty {
            self.apply_navigation();
            return;
        }
        // A same-time forming tick may update one bar without copying 50,000 history rows.
        // A new forming time that replaces an unclosed provisional bar must replace the window.
        if updates_only
            && !self.external.colors.active()
            && !self.feed.indicators.values().any(|data| {
                data.script_drawings.snapshot.is_some() || data.script_drawings.missing_snapshot
            })
            && !talyx_chart_native::color_view::has_colors(&self.feed)
            && was_loaded
            && self.feed.loaded
            && let Some(forming) = self.feed.forming()
            && old_forming.is_none_or(|time| time == forming.time)
            && let Some(bar) = render_bar(forming)
        {
            self.chart.update(SeriesId::MAIN, bar);
            self.apply_navigation();
            return;
        }
        if let Some(document) = &self.feed.document {
            let changed = self
                .last_document
                .as_ref()
                .is_none_or(|old| !old.same_series(document));
            if self
                .last_document
                .as_ref()
                .is_none_or(|old| old.symbol() != document.symbol())
            {
                self.chart.set_symbol(document.symbol());
            }
            if changed {
                self.chart.drawings_mut().clear_all();
                if let Some(interval) = timeframe(document.timeframe()) {
                    self.chart.set_timeframe(interval);
                }
                self.selected = None;
                self.last_document = Some(document.clone());
            }
        }
        let kind = self.selected.unwrap_or_else(|| {
            renderer(
                self.feed
                    .document
                    .as_ref()
                    .map(|d| d.chart_type.as_str())
                    .unwrap_or("candles"),
            )
        });
        self.chart.set_chart_type(kind);
        if let Some(format) = &self.feed.price_format {
            self.chart.set_price_formatter(Some(std::sync::Arc::new(
                egui_charts::scales::DefaultPriceFormatter::with_precision(
                    format.precision.min(16) as usize,
                ),
            )));
        } else {
            self.chart.set_price_formatter(None);
        }
        let bars = if self.feed.loaded {
            self.feed.bars().filter_map(render_bar).collect()
        } else {
            Vec::new()
        };
        self.chart.set_data(SeriesId::MAIN, bars);
        self.external.sync(&mut self.chart, &self.feed);
        self.drawings
            .sync(&mut self.chart, &self.feed, &self.external);
        self.apply_navigation();
    }
    fn apply_navigation(&mut self) {
        if !self.feed.loaded {
            return;
        }
        let Some(nav) = self.feed.navigation.take() else {
            return;
        };
        let date = |ms: Option<i64>| ms.and_then(chrono::DateTime::from_timestamp_millis);
        match nav.op.as_str() {
            "goto_time" => {
                if let Some(at) = date(nav.at) {
                    self.chart.scroll_to_time(at);
                }
            }
            "goto_range" => {
                if let Some(from) = date(nav.from) {
                    if let Some(to) = date(nav.to)
                        && from < to
                    {
                        let range = egui_charts::widget::VisibleTimeRange::new(from, to);
                        if !self.chart.set_visible_time_range(range) {
                            self.chart.scroll_to_time(from);
                        }
                    } else {
                        self.chart.scroll_to_time(from);
                    }
                }
            }
            "jump_latest" => self.chart.scroll_to_real_time(false),
            "reset_view" => self.chart.reset_chart_view(),
            "set_auto_scale" => {
                if let Some(auto) = nav.auto_scale {
                    let scale = self.chart.price_scale_mut();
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
    fn controls_busy(&self) -> bool {
        self.controls
            .as_ref()
            .is_some_and(|controls| controls.pending)
    }
    fn send_action(&mut self, action: Action) {
        if self.control_shared
            && let Some(controls) = self.controls.as_mut()
            && controls.send(action.clone())
        {
            if action.is_view() {
                self.last_reported_view = Some(action);
            } else {
                self.control_status = Some("Waiting for the Host stream…".into());
            }
        }
    }
    fn poll_control(&mut self) {
        let Some(response) = self.controls.as_mut().and_then(Controls::poll) else {
            return;
        };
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
                    self.chart.scroll_to_real_time(false);
                    self.control_status = Some("Host latest requested; waiting for stream.".into());
                }
                Action::AddDrawing { .. } => {
                    if self.reviewed_drawing.is_some() {
                        self.control_status=Some("Drawing commit accepted; waiting for the new document revision. Workspace save is separate.".into());
                    }
                }
                Action::UpdateDrawingAnchors { .. } | Action::DeleteDrawing { .. } => {
                    if self.reviewed_stored.is_some() {
                        self.control_status = Some("Stored drawing command accepted; awaiting exact document change. Workspace save is separate.".into());
                    }
                }
                Action::ReplayStart { .. } | Action::ReplayStep { .. } | Action::ReplayStop => {
                    self.control_status =
                        Some("Host replay request accepted; state follows stream.".into());
                }
                _ => {}
            },
            Err(error) => {
                if matches!(response.action, Action::AddDrawing { .. })
                    && self.reviewed_drawing.is_none()
                {
                    return;
                }
                self.control_status = Some(error);
                // Do not repeat a failed command or continue sending viewport mutations automatically.
                self.control_shared = false;
                self.invalidate_drawing_reviews();
                self.pending_view = None;
                self.last_reported_view = None;
            }
        }
    }
    fn reconcile_drawing_add(&mut self) {
        let confirmed = self
            .reviewed_drawing
            .as_ref()
            .is_some_and(|(draft, sent)| *sent && draft.confirmed(&self.feed));
        if !confirmed {
            return;
        }
        let (draft, _) = self.reviewed_drawing.take().expect("confirmed draft");
        if record(&self.chart, draft.local_id, &draft.record_id).is_ok_and(|r| r == draft.record) {
            self.chart.drawings_mut().delete_drawing(draft.local_id);
        }
        self.draft_selection = None;
        self.control_status = Some(
            "New drawing confirmed in the Chart document. Existing workspace save is separate."
                .into(),
        );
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
                .chart
                .drawings()
                .drawings
                .iter()
                .filter(|d| eligible(&self.chart, d.id) && !self.sent_drawings.contains(&d.id))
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
                match Draft::review(&self.chart, &self.feed, id) {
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
                    && draft.matches_current(&self.chart, &self.feed);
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
                    let action = Action::AddDrawing {
                        base_revision: draft.base_revision,
                        record: draft.record.clone(),
                    };
                    if self.controls.as_mut().is_some_and(|c| c.send(action)) {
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
    fn reconcile_stored_edit(&mut self) {
        if !self
            .reviewed_stored
            .as_ref()
            .is_some_and(|(draft, sent)| *sent && draft.confirmed(&self.feed))
        {
            return;
        }
        let (draft, _) = self
            .reviewed_stored
            .take()
            .expect("confirmed stored review");
        self.stored_editor = None;
        self.control_status = Some(
            if draft.points.is_some() {
                "Stored drawing anchors confirmed in the Chart document. Other fields preserved."
            } else {
                "Stored drawing removal confirmed in the Chart document."
            }
            .into(),
        );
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
        let range = self.chart.visible_time_range()?;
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
            || !self.feed.loaded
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
            let ready = self.feed.loaded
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
            let at = self.chart.visible_time_range().and_then(|r| {
                self.feed
                    .bars()
                    .find(|b| b.time >= r.from.timestamp_millis())
                    .map(|b| b.time)
            });
            if ui
                .add_enabled(
                    ready && !self.feed.replay && at.is_some(),
                    egui::Button::new("Replay from view start"),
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
                self.studies[i] = Some(self.chart.add_indicator(indicator));
            } else if let Some(id) = self.studies[i].take() {
                self.chart.remove_series(id);
            }
        }
    }
}
impl NativeChart {
    fn render_ui(&mut self, ui: &mut egui::Ui) {
        self.drain();
        self.drain_workspace();
        self.poll_control();
        self.reconcile_drawing_add();
        self.reconcile_stored_edit();
        let theme = if self.use_dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        egui_charts::theme::apply_to_egui(ui.ctx(), &theme);
        self.workspace_lines.sync(
            &mut self.chart,
            self.feed
                .document
                .as_ref()
                .filter(|_| self.feed.loaded && (self.fixture || self.transport != "Stream ended")),
            &self.workspace,
            theme.ui.accent,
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
                if self.feed.live_only { ui.label("LIVE ONLY"); }
                if self.feed.partial || (self.feed.loaded && !self.feed.complete_window()) { ui.label("LOADING HISTORY"); }
                if self.feed.has_more_before { ui.label("Older history available"); }
                ui.checkbox(&mut self.use_dark, "Dark");
                if self.workspace_worker.is_some(){ui.checkbox(&mut self.workspace_visible,"Alerts");ui.label(self.workspace_transport);}
            });
            ui.horizontal_wrapped(|ui| {
                if let Some(doc) = &self.feed.document {
                    ui.label(format!("{}  |  {}  |  {}", doc.symbol(), doc.timeframe(), doc.chart_type));
                }
                ui.label(format!("{} closed bars", if self.feed.loaded { self.feed.closed().len() } else { 0 }));
                if self.feed.forming().is_some() { ui.label("forming bar"); }
                if self.feed.bars().last().is_some_and(|bar| bar.volume.is_none()) { ui.label("Latest volume unavailable"); }
                ui.separator();
                let mut visual = self.selected;
                egui::ComboBox::from_id_salt("visual").selected_text(visual.map_or("Document".into(), |v| format!("{v:?}"))).show_ui(ui, |ui| {
                    ui.selectable_value(&mut visual, None, "Document style");
                    for (label, value) in [("Candles", ChartType::Candles), ("OHLC", ChartType::Bars),
                        ("Hollow", ChartType::HollowCandles), ("Line", ChartType::Line), ("Area", ChartType::Area),
                        ("HLC area", ChartType::HlcArea), ("Step", ChartType::StepLine)] {
                        ui.selectable_value(&mut visual, Some(value), label);
                    }
                });
                if visual != self.selected {
                    self.selected = visual;
                    self.chart.set_chart_type(visual.unwrap_or_else(|| renderer(self.feed.document.as_ref().map(|d|d.chart_type.as_str()).unwrap_or("candles"))));
                }
                if ui.button("Latest / 120").clicked() { self.chart.set_visible_bars(120); self.chart.scroll_to_real_time(false); }
                ui.separator();
                ui.label(format!("Backend plots: {}", self.external.count()));
                ui.label("Local studies:");
                for (i, label) in ["SMA20", "EMA50", "RSI14", "BB20"].iter().enumerate() { self.toggle_study(ui, i, label); }
            });
            self.show_host_controls(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Stored drawings: {} (canvas preview)",self.drawings.count()));
                if self.drawings.pending>0 {ui.label(format!("{} drawing tools pending",self.drawings.pending));}
                ui.label("Local drawings:");
                for (name, tool) in [("Cursor", None), ("Trend", Some(DrawingToolType::TrendLine)), ("H-line",Some(DrawingToolType::HorizontalLine)), ("V-line",Some(DrawingToolType::VerticalLine)), ("Fib", Some(DrawingToolType::FibonacciRetracement))] {
                    if ui.button(name).clicked() { self.chart.drawings_mut().set_active_tool(tool); }
                }
                if ui.button("Clear local drawings").clicked() { self.chart.drawings_mut().clear_all(); }
                if self.feed.unsupported_frames > 0 { ui.label(format!("{} event frames not yet rendered", self.feed.unsupported_frames)); }
                if self.external.pending_outputs > 0 { ui.label(format!("{} rich/unsupported plots pending", self.external.pending_outputs)); }
            });
            self.show_drawing_add(ui);
            self.show_stored_edit(ui);
            if let Some(doc) = &self.feed.document && matches!(doc.chart_type.as_str(), "renko" | "kagi" | "point_figure" | "line_break" | "range" | "heikin_ashi" | "footprint") {
                ui.label("Backend-projected data are displayed without re-projecting; specialized rendering and full parity pending.");
            }
            for (id, error) in &self.feed.indicator_errors { ui.label(format!("Indicator {id}: {error}")); }
            if let Some(error) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED, error); }
            if let Some(problem) = &self.feed.problem {
                if let Some(message) = problem.get("message").and_then(|v| v.as_str()) { ui.label(message); }
            }
        });
        self.show_workspace_alerts(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            if !self.feed.loaded {
                ui.label("Waiting for a complete initial price stream; no stale data are shown.");
            }
            self.chart.show(ui);
            // Consume widget events even when this read-only preview does not act on them.
            for _ in self.chart.drain_events() {}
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
fn timeframe(s: &str) -> Option<Timeframe> {
    match s {
        "1m" => Some(Timeframe::Min1),
        "5m" => Some(Timeframe::Min5),
        "15m" => Some(Timeframe::Min15),
        "30m" => Some(Timeframe::Min30),
        "1h" => Some(Timeframe::Hour1),
        "4h" => Some(Timeframe::Hour4),
        "1d" => Some(Timeframe::Day1),
        "1w" => Some(Timeframe::Week1),
        "1M" => Some(Timeframe::Month1),
        _ => {
            let (index, _) = s.char_indices().last()?;
            let (n, unit) = s.split_at(index);
            let n: u64 = n.parse().ok()?;
            let factor = match unit {
                "s" => 1,
                "m" => 60,
                "h" => 3600,
                "d" => 86400,
                _ => return None,
            };
            NonZeroU64::new(n.checked_mul(factor)?).map(Timeframe::Custom)
        }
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
}
