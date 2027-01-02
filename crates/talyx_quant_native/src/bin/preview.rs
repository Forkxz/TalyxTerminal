//! Native render preview with optional authoritative JSON feed file.
//! This binary never opens a Host connection, uses no stored credentials,
//! and explicitly shows disconnected mode. Shell integration owns transport.
use serde_json::{Value, json};
use talyx_quant_native::{Outcome, QuantPanel, Reply, Scope};
struct Preview {
    panel: QuantPanel,
    feed: Value,
}
impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.label(
            "Quant native preview · disconnected; use Shell's original Host adapter for actions",
        );
        self.panel.show(ui);
        for req in self.panel.take_requests() {
            let supplied = if req.command.is_write() {
                None
            } else {
                match req.command.wire() {
                    talyx_quant_native::Wire::Action { name, .. } => self.feed.get(&name).cloned(),
                    talyx_quant_native::Wire::Route { path, .. } => self.feed.get(&path).cloned(),
                    _ => None,
                }
            };
            let outcome =
                supplied
                    .map(|value| Outcome::Ok { value })
                    .unwrap_or(Outcome::Rejected {
                        code: "unavailable".into(),
                        message: "No connected Host in standalone preview.".into(),
                    });
            self.panel.receive(Reply {
                scope: req.scope,
                id: req.id,
                outcome,
            });
        }
    }
}
fn main() -> eframe::Result {
    let feed = std::env::args()
        .nth(1)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({}));
    let mut panel = QuantPanel::new(
        Scope {
            workspace_id: "preview".into(),
            panel_id: "quant-preview".into(),
            generation: 1,
        },
        json!({}),
    )
    .unwrap();
    panel.mount().unwrap();
    eframe::run_native(
        "TALYX Quant • Native Preview",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([1120., 780.]),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(Preview { panel, feed }))
        }),
    )
}
