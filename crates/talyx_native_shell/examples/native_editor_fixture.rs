//! Standalone regression harness; real Shell Dock uses the same controller.
use eframe::egui;
use std::io::{self, BufRead};
use talyx_native_shell::{
    bridge::{Endpoint, fixture_editor::Launch},
    fixture_workspace::EditorWorkspace,
    theme::Theme,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mixed = args.len() == 5 && args[4] == "mixed-save-fixture";
    let save_mode = args.len() == 5 && (args[4] == "save-fixture" || mixed);
    let multi = args.len() == 5 && (args[4] == "multi" || save_mode);
    if args.len() != 4 && !multi {
        return Err("usage: native_editor_fixture HOST ORIGIN SNAPSHOT DRAWING; ticket via private stdin pipe".into());
    }
    let mut ticket = String::new();
    io::stdin().lock().read_line(&mut ticket)?;
    let launch = Launch {
        endpoint: Endpoint::new(&args[0], &args[1])?,
        snapshot: args[2].clone(),
        drawing: args[3].clone(),
        ticket: ticket.trim().into(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180., 760.]),
        ..Default::default()
    };
    eframe::run_native(
        "TALYX · Disposable native editor",
        options,
        Box::new(|cc| {
            Theme::Dark.apply(&cc.egui_ctx);
            Ok(Box::new(EditorWorkspace::new(
                launch, multi, save_mode, mixed,
            )))
        }),
    )?;
    Ok(())
}
