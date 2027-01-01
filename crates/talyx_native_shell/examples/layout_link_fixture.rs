//! Disposable Shell layout transport integration only. The production Registry
//! still admits one observer. These two real scenes consume immutable recordings
//! from sequential authorized Host preview leases, after both have stopped.
use eframe::egui::{self, Pos2, Rect, Vec2};
use egui_charts::widget::ChartEvent;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use talyx_chart_native::{
    crosshair_sync::{LayoutCrosshair, Member, Placement, PointerSample},
    feed::Feed,
    layout_navigation::{Applied, Baseline, Intent, LayoutNavigation, Options},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Message},
};
use talyx_native_shell::{
    model::{LoadedWorkspace, NativeWorkspace},
    theme::Theme,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recording {
    panel_id: String,
    chart_id: String,
    revision: u64,
    frames: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    layout: LoadedWorkspace,
    recordings: Vec<Recording>,
    stopped: bool,
}
struct Pane {
    panel_id: String,
    feed: Feed,
    scene: ChartScene,
    frame_count: usize,
}
impl Pane {
    fn load(recording: Recording) -> Result<Self, String> {
        let mut scene = ChartScene::new();
        let mut feed = Feed::default();
        let mut batch = FeedBatch::new(&feed);
        let frame_count = recording.frames.len();
        if frame_count == 0 || frame_count > 8 {
            return Err("Unexpected recording frames".into());
        }
        for value in recording.frames {
            let Message::Frame(frame) =
                wire::parse(value.to_string().as_bytes()).map_err(|e| format!("{e:?}"))?
            else {
                return Err("Non-Chart recording frame".into());
            };
            batch
                .apply(&mut feed, frame)
                .map_err(|e| format!("{e:?}"))?;
        }
        if scene.sync_batch(&feed, batch) != SceneUpdate::Rebuilt
            || !feed.loaded
            || !feed.complete_window()
            || feed.partial
            || feed.revision != Some(recording.revision)
            || feed.document.as_ref().map(|d| d.id.as_str()) != Some(recording.chart_id.as_str())
            || !scene.main_series_matches_feed(&feed)
        {
            return Err("Recording is not the exact loaded canonical Chart".into());
        }
        scene.chart.set_visible_bars(55);
        Ok(Self {
            panel_id: recording.panel_id,
            feed,
            scene,
            frame_count,
        })
    }
}
struct Fixture {
    workspace: NativeWorkspace,
    panes: [Pane; 2],
    crosshair: LayoutCrosshair,
    navigation: LayoutNavigation,
    members: [Option<Member>; 2],
    baseline: [Option<Baseline>; 2],
    events: [Vec<ChartEvent>; 2],
    placements: [Option<Placement>; 2],
    applied: [Option<Applied>; 2],
    frame: u64,
    physical_moves: usize,
    raw_moves: usize,
    raw_coordinates: Vec<[f32; 2]>,
    last_physical_position: Option<Pos2>,
    physical_leaves: usize,
    crosshair_changes: u64,
    navigation_changes: u64,
    requested_repaints: u64,
    last_dispatch_frame: u64,
    last_peer_frame: u64,
    last_clear_frame: u64,
    last_navigation_frame: u64,
    last_navigation_apply_frame: u64,
    was_peer: bool,
    config_changed: bool,
    report: PathBuf,
}
impl Fixture {
    fn new(input: Input, report: PathBuf) -> Result<Self, String> {
        if !input.stopped || input.recordings.len() != 2 {
            return Err("Require exactly two stopped authorized recordings".into());
        }
        let workspace = NativeWorkspace::from_loaded(input.layout)?;
        let groups = workspace
            .dock
            .as_ref()
            .ok_or("No saved Dock layout")?
            .groups();
        if groups.len() != 2
            || workspace.panels.len() != 2
            || groups.iter().any(|g| g.tabs.len() != 1)
        {
            return Err("Expected exactly two explicitly visible saved groups".into());
        }
        let mut recordings = input.recordings;
        let mut panes = Vec::new();
        for group in groups {
            let panel = workspace
                .panels
                .iter()
                .find(|p| p.id == group.active)
                .ok_or("Missing saved panel")?;
            let at = recordings
                .iter()
                .position(|r| r.panel_id == panel.id)
                .ok_or("Missing panel recording")?;
            let record = recordings.remove(at);
            let state = &panel.opaque_state["state"];
            if panel.module() != "chart"
                || panel.panel_type() != Some("chart.main")
                || state["layout"]["charts"] != json!([record.chart_id])
                || state["layout"]["active"] != record.chart_id
                || state["revisions"][&record.chart_id] != record.revision
            {
                return Err("Recording does not match exact saved panel scope".into());
            }
            panes.push(Pane::load(record)?);
        }
        let mut panes: [Pane; 2] = panes.try_into().map_err(|_| "Missing pane")?;
        if panes[0].feed.document.as_ref().map(|d| &d.id)
            == panes[1].feed.document.as_ref().map(|d| &d.id)
        {
            return Err("Duplicate Chart identity".into());
        }
        panes[1].scene.chart.set_visible_bars(80);
        Ok(Self {
            workspace,
            panes,
            crosshair: Default::default(),
            navigation: Default::default(),
            members: [None, None],
            baseline: [None, None],
            events: [vec![], vec![]],
            placements: [None, None],
            applied: [None, None],
            frame: 0,
            physical_moves: 0,
            raw_moves: 0,
            raw_coordinates: Vec::new(),
            last_physical_position: None,
            physical_leaves: 0,
            crosshair_changes: 0,
            navigation_changes: 0,
            requested_repaints: 0,
            last_dispatch_frame: 0,
            last_peer_frame: 0,
            last_clear_frame: 0,
            last_navigation_frame: 0,
            last_navigation_apply_frame: 0,
            was_peer: false,
            config_changed: false,
            report,
        })
    }
    fn begin_frame(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::PointerMoved(pos) => {
                        // X11 may deliver duplicate enter/motion observations for
                        // one physical XTEST action. Preserve raw counts and
                        // coordinates, count only an exact position change.
                        self.raw_moves += 1;
                        if self.raw_coordinates.len() < 64 {
                            self.raw_coordinates.push([pos.x, pos.y]);
                        }
                        if self.last_physical_position != Some(*pos) {
                            self.physical_moves += 1;
                            self.last_physical_position = Some(*pos);
                        }
                    }
                    egui::Event::PointerGone => {
                        self.physical_leaves += 1;
                        self.last_physical_position = None;
                    }
                    _ => {}
                }
            }
        });
        let theme = egui_charts::theme::Theme::dark();
        for pane in &mut self.panes {
            pane.scene.prepare_paint(&pane.feed, &theme, None, true);
        }
        self.members = self
            .panes
            .each_ref()
            .map(|p| p.scene.crosshair_member(&p.feed, true));
        self.config_changed = self
            .crosshair
            .configure(true, self.members.iter().flatten().cloned());
        self.navigation.configure(
            Options {
                date_range: true,
                time_click: true,
            },
            self.members.iter().flatten().cloned(),
        );
        for i in 0..2 {
            let p = &mut self.panes[i];
            self.applied[i] = self.members[i]
                .as_ref()
                .and_then(|m| self.navigation.take_for(m))
                .map(|command| p.scene.apply_layout_navigation(&p.feed, true, command));
            self.placements[i] = p.scene.apply_layout_crosshair(
                &p.feed,
                true,
                self.members[i]
                    .as_ref()
                    .and_then(|m| self.crosshair.for_peer(m)),
            );
            self.baseline[i] = p.scene.navigation_baseline(&p.feed, true);
            self.events[i].clear();
        }
        if self.applied.iter().any(Option::is_some) {
            self.last_navigation_apply_frame = self.frame;
        }
    }
    fn finish_frame(
        &mut self,
        ctx: &egui::Context,
        responses: [Option<egui::Response>; 2],
        latest: [Option<egui::Response>; 2],
    ) {
        // Only final accepted egui pass can publish. One pre-frame baseline,
        // accumulated actual widget events, final physical response.
        let samples: Vec<PointerSample> = self
            .panes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                p.scene
                    .crosshair_sample(&p.feed, responses[i].as_ref()?, true)
            })
            .collect();
        let intents: Vec<Intent> = self
            .panes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                p.scene
                    .latest_intent(&p.feed, true, latest[i].as_ref()?)
                    .or_else(|| {
                        p.scene.navigation_intent(
                            &p.feed,
                            true,
                            self.baseline[i].as_ref()?,
                            responses[i].as_ref()?,
                            &self.events[i],
                        )
                    })
            })
            .collect();
        let sample_count = samples.len();
        let crosshair = self.crosshair.publish_frame(samples);
        let navigation = self.navigation.publish_frame(intents);
        if crosshair {
            self.crosshair_changes += 1;
            self.last_dispatch_frame = self.frame;
        }
        if navigation {
            self.navigation_changes += 1;
            self.last_navigation_frame = self.frame;
        }
        if self.config_changed || crosshair || navigation {
            self.requested_repaints += 1;
            ctx.request_repaint(); // exactly one conditional follow-up; no timer
        }
        let peer = self.placements[1].is_some();
        if peer && !self.was_peer {
            self.last_peer_frame = self.frame;
        }
        if !peer && self.was_peer {
            self.last_clear_frame = self.frame;
        }
        self.was_peer = peer;
        let panes=self.panes.each_ref().map(|p|{
            let chart=&p.scene.chart;
            let r=chart.get_rendered_price_rect();
            // Coordinate for XTEST only; not dispatcher policy: choose one
            // known visible bar in the actual rendered price pane.
            let t=p.feed.closed()[p.feed.closed().len()-12].time;
            let x=chrono::DateTime::from_timestamp_millis(t).and_then(|t|chart.time_to_x(t)).unwrap_or(r.center().x);
            let range=chart.visible_time_range().map(|r|[r.from.timestamp_millis(),r.to.timestamp_millis()]);
            json!({"panelId":p.panel_id,"chartId":p.feed.document.as_ref().map(|d|&d.id),
                "revision":p.feed.revision,"bars":p.feed.closed().len(),"frames":p.frame_count,
                "canonical":p.scene.main_series_matches_feed(&p.feed),
                "point":[x,r.center().y],"plot":[r.left(),r.top(),r.right(),r.bottom()],"range":range})
        });
        let report = json!({"frame":self.frame,"physicalMoves":self.physical_moves,"rawMoves":self.raw_moves,"rawCoordinates":self.raw_coordinates,"physicalLeaves":self.physical_leaves,
            "samples":sample_count,"crosshairChanges":self.crosshair_changes,"navigationChanges":self.navigation_changes,
            "requestedRepaints":self.requested_repaints,"lastDispatchFrame":self.last_dispatch_frame,
            "lastPeerFrame":self.last_peer_frame,"lastClearFrame":self.last_clear_frame,
            "lastNavigationFrame":self.last_navigation_frame,"lastNavigationApplyFrame":self.last_navigation_apply_frame,
            "peer":peer,"leftPeer":self.placements[0].is_some(),
            "applied":self.applied.each_ref().map(|x|x.as_ref().map(|a|format!("{a:?}"))),
            "stopped":true,"panes":panes});
        let tmp = self.report.with_extension("tmp");
        fs::write(&tmp, report.to_string()).expect("write fixture report");
        fs::rename(tmp, &self.report).expect("publish fixture report");
    }
}
impl eframe::App for Fixture {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.current_pass_index() == 0 {
            self.begin_frame(&ctx);
        }
        let p = Theme::Dark.palette();
        ui.horizontal(|ui| {
            ui.strong("TALYX • Native Shell");
            ui.separator();
            ui.label(&self.workspace.title);
        });
        ui.colored_label(
            p.success,
            "DISPOSABLE recorded Chart layout · two sequential verified previews · streams stopped",
        );
        ui.label("Shared Chart crosshair / date range / time click • read-only recorded data • no Host connected");
        ui.separator();
        let body = ui.available_rect_before_wrap();
        let groups = self.workspace.dock.as_ref().unwrap().groups();
        let mut responses = [None, None];
        let mut latest = [None, None];
        for (i, (group, pane)) in groups.iter().zip(self.panes.iter_mut()).enumerate() {
            let [x, y, w, h] = group.rect;
            let r = Rect::from_min_size(
                body.min + Vec2::new(body.width() * x, body.height() * y),
                Vec2::new(body.width() * w, body.height() * h),
            )
            .shrink(4.);
            ui.painter().rect_stroke(
                r,
                4.,
                egui::Stroke::new(1., p.ember),
                egui::StrokeKind::Inside,
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt((&self.workspace.id, &pane.panel_id))
                    .max_rect(r.shrink(8.)),
                |child| {
                    child.set_clip_rect(r);
                    child.horizontal(|ui| {
                        ui.strong(if i == 0 {
                            "Source • saved Chart A"
                        } else {
                            "Peer • saved Chart B"
                        });
                        latest[i] = Some(ui.button("Latest received"));
                    });
                    responses[i] = Some(pane.scene.show(child));
                    self.events[i].extend(pane.scene.chart.drain_events());
                },
            );
        }
        if !ctx.will_discard() {
            self.finish_frame(&ctx, responses, latest);
        }
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("TALYX_NATIVE_DISPOSABLE_LAYOUT").as_deref() != Ok("yes") {
        return Err("Disposable fixture flag required".into());
    }
    let path = PathBuf::from(std::env::var("TALYX_LAYOUT_RECORDING")?);
    let parent = path
        .parent()
        .ok_or("Missing recording directory")?
        .canonicalize()?;
    if !path.is_absolute()
        || path.file_name().and_then(|s| s.to_str()) != Some("recorded-layout.json")
        || !parent.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|v| v.starts_with("talyx-native-layout-"))
        })
    {
        return Err("Only fresh disposable recording directory accepted".into());
    }
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_file() || metadata.len() > 2 * 1024 * 1024 {
        return Err("Invalid bounded fixture recording".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Recording must be owner-private".into());
        }
    }
    let bytes = fs::read(&path)?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Recording too large".into());
    }
    let input: Input = serde_json::from_slice(&bytes)?;
    let app = Fixture::new(input, parent.join("layout-report.json"))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280., 800.])
            .with_position(Pos2::new(0., 0.)),
        ..Default::default()
    };
    eframe::run_native(
        "TALYX • Stopped layout fixture",
        options,
        Box::new(|cc| {
            Theme::Dark.apply(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}
