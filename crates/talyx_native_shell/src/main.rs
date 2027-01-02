use eframe::egui;
use talyx_native_shell::{bridge::Endpoint, shell::Shell, theme::Theme};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut host = None;
    let mut check_host = false;
    #[cfg(feature = "fixture-workspace-preview")]
    let mut disposable_workspace = false;
    #[cfg(feature = "fixture-native-plugins")]
    let mut disposable_native_plugins = false;
    #[cfg(feature = "fixture-quant-preview")]
    let mut disposable_quant = false;
    #[cfg(feature = "fixture-agent-preview")]
    let mut disposable_agent = false;
    #[cfg(feature = "fixture-developer-preview")]
    let mut disposable_developer = false;
    let mut snapshot = None;
    #[cfg(feature = "fixture-native-editor")]
    let mut disposable_editor = None;
    #[cfg(feature = "fixture-native-editor")]
    let mut disposable_preview = false;
    let mut origin = String::from("http://127.0.0.1:5173/");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--check-host" => check_host = true,
            #[cfg(feature = "fixture-workspace-preview")]
            "--disposable-workspace-preview" => disposable_workspace = true,
            #[cfg(feature = "fixture-native-plugins")]
            "--disposable-native-plugins" => disposable_native_plugins = true,
            #[cfg(feature = "fixture-quant-preview")]
            "--disposable-quant-preview" => disposable_quant = true,
            #[cfg(feature = "fixture-agent-preview")]
            "--disposable-agent-preview" => disposable_agent = true,
            #[cfg(feature = "fixture-developer-preview")]
            "--disposable-developer-preview" => disposable_developer = true,
            #[cfg(feature = "fixture-native-editor")]
            "--disposable-mixed-preview" => disposable_preview = true,
            #[cfg(feature = "fixture-native-editor")]
            "--disposable-mixed-editor" => {
                disposable_editor = Some(args.next().ok_or("Actual scoped drawing ID required")?)
            }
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
    #[cfg(feature = "fixture-native-editor")]
    if (disposable_editor.is_some() || disposable_preview)
        && (check_host
            || (disposable_editor.is_some() && disposable_preview)
            || host.is_none()
            || snapshot.is_none()
            || std::env::var("TALYX_NATIVE_DISPOSABLE_EDITOR").as_deref() != Ok("yes"))
    {
        return Err("Explicit isolated mixed fixture requires Host, snapshot, drawing, disposable opt-in and private pipe".into());
    }
    #[cfg(feature = "fixture-quant-preview")]
    if disposable_quant
        && (check_host
            || host.is_none()
            || snapshot.is_none()
            || std::env::var("TALYX_NATIVE_DISPOSABLE_QUANT").as_deref() != Ok("yes"))
    {
        return Err("Explicit isolated read-only Quant fixture requires Host, snapshot and disposable opt-in".into());
    }
    #[cfg(all(feature = "fixture-quant-preview", feature = "fixture-native-editor"))]
    if disposable_quant && (disposable_editor.is_some() || disposable_preview) {
        return Err("Quant and mixed editor fixture modes are mutually exclusive".into());
    }
    #[cfg(feature = "fixture-agent-preview")]
    if disposable_agent
        && (check_host
            || host.is_none()
            || snapshot.is_none()
            || std::env::var("TALYX_NATIVE_DISPOSABLE_AGENT").as_deref() != Ok("yes"))
    {
        return Err("Explicit isolated read-only Agent metadata fixture requires Host, snapshot and disposable opt-in".into());
    }
    #[cfg(all(feature = "fixture-agent-preview", feature = "fixture-quant-preview"))]
    if disposable_agent && disposable_quant {
        return Err("Agent and Quant fixture modes are mutually exclusive".into());
    }
    #[cfg(all(feature = "fixture-agent-preview", feature = "fixture-native-editor"))]
    if disposable_agent && (disposable_editor.is_some() || disposable_preview) {
        return Err("Agent and mixed editor fixture modes are mutually exclusive".into());
    }
    #[cfg(feature = "fixture-developer-preview")]
    if disposable_developer
        && (check_host
            || host.is_none()
            || snapshot.is_none()
            || std::env::var("TALYX_NATIVE_DISPOSABLE_DEVELOPER").as_deref() != Ok("yes"))
    {
        return Err("Explicit isolated read-only Developer metadata fixture requires Host, snapshot and disposable opt-in".into());
    }
    #[cfg(all(
        feature = "fixture-developer-preview",
        feature = "fixture-quant-preview"
    ))]
    if disposable_developer && disposable_quant {
        return Err("Developer and Quant fixture modes are mutually exclusive".into());
    }
    #[cfg(all(
        feature = "fixture-developer-preview",
        feature = "fixture-agent-preview"
    ))]
    if disposable_developer && disposable_agent {
        return Err("Developer and Agent fixture modes are mutually exclusive".into());
    }
    #[cfg(all(
        feature = "fixture-developer-preview",
        feature = "fixture-native-editor"
    ))]
    if disposable_developer && (disposable_editor.is_some() || disposable_preview) {
        return Err("Developer and mixed editor fixture modes are mutually exclusive".into());
    }
    #[cfg(feature = "fixture-workspace-preview")]
    if disposable_workspace
        && (check_host
            || host.is_none()
            || snapshot.is_none()
            || disposable_editor.is_some()
            || disposable_preview
            || disposable_quant
            || disposable_agent
            || disposable_developer
            || std::env::var("TALYX_NATIVE_DISPOSABLE_WORKSPACE").as_deref() != Ok("yes"))
    {
        return Err("Explicit integrated disposable workspace requires exact Host, snapshot and private opt-in".into());
    }
    #[cfg(feature = "fixture-native-plugins")]
    if disposable_native_plugins
        && (check_host
            || host.is_none()
            || snapshot.is_none()
            || disposable_workspace
            || disposable_editor.is_some()
            || disposable_preview
            || disposable_quant
            || disposable_agent
            || disposable_developer
            || std::env::var("TALYX_NATIVE_DISPOSABLE_PLUGINS").as_deref() != Ok("yes"))
    {
        return Err("Actual native product requires explicit disposable original Host, snapshot and private pipe".into());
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
    #[cfg(feature = "fixture-native-editor")]
    let fixture = if let Some(drawing) = disposable_editor {
        use std::io::BufRead;
        let mut ticket = String::new();
        std::io::stdin().lock().read_line(&mut ticket)?;
        let ticket = ticket.trim().to_owned();
        if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Explicit private fixture ticket refused".into());
        }
        Some(Shell::live_open_mixed_fixture(
            talyx_native_shell::bridge::fixture_editor::Launch {
                endpoint: Endpoint::new(host.as_deref().unwrap(), &origin)?,
                snapshot: snapshot.clone().unwrap(),
                drawing,
                ticket,
            },
        ))
    } else if disposable_preview {
        Some(Shell::live_open_mixed_preview(
            Endpoint::new(host.as_deref().unwrap(), &origin)?,
            snapshot.clone().unwrap(),
        ))
    } else {
        None
    };
    #[cfg(not(feature = "fixture-native-editor"))]
    let fixture: Option<Shell> = None;
    #[cfg(feature = "fixture-quant-preview")]
    let fixture = if disposable_quant {
        Some(Shell::live_open_quant_preview(
            Endpoint::new(host.as_deref().unwrap(), &origin)?,
            snapshot.clone().unwrap(),
        ))
    } else {
        fixture
    };
    #[cfg(feature = "fixture-agent-preview")]
    let fixture = if disposable_agent {
        Some(Shell::live_open_agent_preview(
            Endpoint::new(host.as_deref().unwrap(), &origin)?,
            snapshot.clone().unwrap(),
        ))
    } else {
        fixture
    };
    #[cfg(feature = "fixture-developer-preview")]
    let fixture = if disposable_developer {
        Some(Shell::live_open_developer_preview(
            Endpoint::new(host.as_deref().unwrap(), &origin)?,
            snapshot.clone().unwrap(),
        ))
    } else {
        fixture
    };
    #[cfg(feature = "fixture-workspace-preview")]
    let fixture = if disposable_workspace {
        use std::io::BufRead;
        let mut ticket = String::new();
        std::io::stdin().lock().read_line(&mut ticket)?;
        let ticket = ticket.trim().to_owned();
        if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Private layout ticket refused".into());
        }
        Some(Shell::live_open_workspace_preview(
            Endpoint::new(host.as_deref().unwrap(), &origin)?,
            snapshot.clone().unwrap(),
            ticket,
        ))
    } else {
        fixture
    };
    #[cfg(feature = "fixture-native-plugins")]
    let fixture = if disposable_native_plugins {
        use std::io::BufRead;
        let mut ticket = String::new();
        std::io::stdin().lock().read_line(&mut ticket)?;
        let ticket = ticket.trim().to_owned();
        if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Private product ticket refused".into());
        }
        Some(Shell::live_open_native_plugins(
            Endpoint::new(host.as_deref().unwrap(), &origin)?,
            snapshot.clone().unwrap(),
            ticket,
        ))
    } else {
        fixture
    };
    let shell = if let Some(fixture) = fixture {
        fixture
    } else {
        match (host, snapshot) {
            (Some(url), Some(id)) => Shell::live_open(Endpoint::new(&url, &origin)?, id),
            (Some(url), None) => Shell::live(Endpoint::new(&url, &origin)?),
            (None, Some(_)) => return Err("--open-snapshot requires --host".into()),
            (None, None) => Shell::offline(),
        }
    };
    #[cfg(feature = "fixture-workspace-preview")]
    let initial_size = if disposable_workspace
        || cfg!(feature = "fixture-native-plugins") && {
            #[cfg(feature = "fixture-native-plugins")]
            {
                disposable_native_plugins
            }
            #[cfg(not(feature = "fixture-native-plugins"))]
            {
                false
            }
        } {
        [1720.0, 980.0]
    } else {
        [1180.0, 760.0]
    };
    #[cfg(not(feature = "fixture-workspace-preview"))]
    let initial_size = [1180.0, 760.0];
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(initial_size)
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
