//! Actual embedded Canvas render/drain compatibility lab. Receives original
//! ordinary-flow wire recordings only; no Endpoint, network, commands or
//! native replay ownership. One step advances a recorded chunk, not replay.
use eframe::egui;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use talyx_native_shell::{
    chart_canvas::{CanvasRequest, ReplayRecordingCanvas},
    model::SavedInfo,
    theme::Theme,
};
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Chunk {
    name: String,
    frames: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    scope: SavedInfo,
    chart_id: String,
    revision: u64,
    boot_id: String,
    chart_pid: u32,
    chart_digest: String,
    stopped: bool,
    chunks: Vec<Chunk>,
}
struct App {
    replay: ReplayRecordingCanvas,
    chunks: Vec<Chunk>,
    displayed: usize,
    report: PathBuf,
}
impl App {
    fn new(input: Input, report: PathBuf) -> Result<Self, String> {
        if !input.stopped
            || input
                .chunks
                .iter()
                .map(|x| x.name.as_str())
                .collect::<Vec<_>>()
                != [
                    "ordinary_initial",
                    "start_pending",
                    "start_coherent",
                    "stop_pending",
                    "stop_coherent",
                ]
        {
            return Err("Exact stopped ordinary-flow recording sequence required".into());
        }
        let replay = ReplayRecordingCanvas::new(CanvasRequest {
            scope: input.scope,
            chart_id: input.chart_id,
            expected_revision: Some(input.revision),
            boot_id: input.boot_id,
            pid: input.chart_pid,
            digest: input.chart_digest,
        })?;
        replay.append_recorded(&input.chunks[0].frames)?;
        Ok(Self {
            replay,
            chunks: input.chunks,
            displayed: 0,
            report,
        })
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.strong("TALYX • Native Shell");
            ui.separator();
            ui.label("Actual ordinary replay wire recording · disconnected fixture");
        });
        ui.colored_label(
            Theme::Dark.palette().success,
            "READ-ONLY · original worker frames · no replay commands or live Host connection",
        );
        let button = ui.add_enabled(
            self.displayed + 1 < self.chunks.len(),
            egui::Button::new("Read next recorded frame group"),
        );
        ui.label(format!(
            "Recorded group: {}",
            self.chunks[self.displayed].name
        ));
        ui.separator();
        self.replay.canvas.ui(ui);
        // The actual Canvas renderer above consumed this group's frames.
        // Publish diagnostics on the final pass, then queue a new recorded
        // group only in response to the explicit fixture-local button.
        if !ctx.will_discard() {
            let r = json!({"group":self.chunks[self.displayed].name,
                "index":self.displayed,"state":self.replay.canvas.replay_recording_diagnostics(),
                "button":[button.rect.center().x,button.rect.center().y]});
            let tmp = self.report.with_extension("tmp");
            fs::write(&tmp, r.to_string()).expect("write fixture report");
            fs::rename(tmp, &self.report).expect("publish fixture report");
            if button.clicked() && self.displayed + 1 < self.chunks.len() {
                self.displayed += 1;
                self.replay
                    .append_recorded(&self.chunks[self.displayed].frames)
                    .expect("advance recording");
                ctx.request_repaint();
            }
        }
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("TALYX_NATIVE_DISPOSABLE_REPLAY_RECORDING").as_deref() != Ok("yes") {
        return Err("Disposable recording flag required".into());
    }
    let path = PathBuf::from(std::env::var("TALYX_REPLAY_RECORDING_FILE")?);
    let parent = path
        .parent()
        .ok_or("Missing recording directory")?
        .canonicalize()?;
    if !path.is_absolute()
        || path.file_name().and_then(|s| s.to_str()) != Some("ordinary-replay-recording.json")
        || !parent.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|v| v.starts_with("talyx-native-replay-recording-"))
        })
    {
        return Err("Only private disposable recording accepted".into());
    }
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_file() || metadata.len() > 2 * 1024 * 1024 {
        return Err("Invalid recording".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Recording must be owner-private".into());
        }
    }
    let input: Input = serde_json::from_slice(&fs::read(&path)?)?;
    let app = App::new(input, parent.join("replay-report.json"))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180., 760.]),
        ..Default::default()
    };
    eframe::run_native(
        "TALYX • Recorded replay fixture",
        options,
        Box::new(|cc| {
            Theme::Dark.apply(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}
