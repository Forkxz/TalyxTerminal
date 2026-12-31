use eframe::egui;
use talyx_native_shell::{bridge::Endpoint, shell::Shell, theme::Theme};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut host = None;
    let mut check_host = false;
    let mut snapshot = None;
    let mut origin = String::from("http://127.0.0.1:5173/");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--check-host" => check_host = true,
            "--open-snapshot" => {
                snapshot = Some(
                    args.next()
                        .ok_or("--open-snapshot needs a saved snapshot ID")?,
                )
            }
            "--host" => host = Some(args.next().ok_or("--host needs a websocket URL")?),
            "--origin" => {
                origin = args
                    .next()
                    .ok_or("--origin needs the Host's configured UI origin")?
            }
            "--help" | "-h" => {
                println!(
                    "TALYX native shell preview\n\n--host ws://127.0.0.1:8000/ws/bridge [--origin http://127.0.0.1:5173/]\nUse --open-snapshot ID to launch an explicit saved workspace. Add --check-host for a headless verification of catalog and first saved layout.\nWithout --host, starts offline with no fabricated data. Host writes only follow explicit Open, Save new layout, or Rename actions; --check-host is read-only."
                );
                return Ok(());
            }
            _ => return Err(format!("Unknown argument: {arg}").into()),
        }
    }
    if check_host {
        let host = host.ok_or("--check-host requires --host")?;
        let mut bridge = Endpoint::new(&host, &origin)?.connect()?;
        let catalog = bridge.catalog()?;
        println!(
            "Host verified: {} saved workspaces, {} modules, {} open workspaces, {} unreadable files",
            catalog.workspaces.saved.len(),
            catalog.modules.len(),
            catalog.open.len(),
            catalog.workspaces.unreadable.len()
        );
        if let Some(info) = catalog.workspaces.saved.first() {
            let layout = bridge.load(&info.snapshot_id)?;
            println!(
                "First saved layout validated: v{}, {} panels",
                layout.workspace.version,
                layout.workspace.panels.len()
            );
        }
        return Ok(());
    }
    let shell = match (host, snapshot) {
        (Some(url), Some(id)) => Shell::live_open(Endpoint::new(&url, &origin)?, id),
        (Some(url), None) => Shell::live(Endpoint::new(&url, &origin)?),
        (None, Some(_)) => return Err("--open-snapshot requires --host".into()),
        (None, None) => Shell::offline(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([540.0, 530.0]),
        ..Default::default()
    };
    eframe::run_native(
        "TALYX • Native Shell Preview",
        options,
        Box::new(|cc| {
            Theme::Dark.apply(&cc.egui_ctx);
            Ok(Box::new(shell))
        }),
    )?;
    Ok(())
}
