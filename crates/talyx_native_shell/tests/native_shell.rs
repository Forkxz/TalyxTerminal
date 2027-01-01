use eframe::egui::{self, Pos2, Rect, Vec2};
use serde_json::json;
use std::{net::TcpListener, thread};
use talyx_native_shell::{
    bridge::{Endpoint, decode},
    model::{LoadedWorkspace, Module, NativeWorkspace, Tile},
    shell::{Shell, tile_rect},
    theme::Theme,
};

fn layout() -> serde_json::Value {
    json!({
        "snapshotId":"s1","workspaceId":"w1","name":"Research","savedAt":"2026-12-30T00:00:00Z","revision":"r1",
        "summary":{"tiles":[{"module":"chart","x":0.0,"y":0.0,"w":0.7,"h":1.0},{"module":"market","x":0.7,"y":0.0,"w":0.3,"h":1.0}]},
        "workspace":{"version":6,"panels":[{"id":"p1","kind":"module:chart","title":"Chart","state":{"secretOpaque":"not retained"}},{"id":"p2","kind":"module:market"}],
        "activePanelId":"p1","layout":{"grid":{},"panels":{"p1":{},"p2":{}}}}
    })
}

fn module() -> Module {
    serde_json::from_value(json!({"id":"chart","name":"Chart","version":"1","description":"charting","source":"official","enabled":true,"state":"ready","problem":null,
        "manifest":{"panels":{"main":{"launcher":true,"title":"Chart"}}}})).unwrap()
}

#[test]
fn host_bridge_queries_existing_platform_actions_and_loads_snapshot() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept_hdr(
            tcp,
            |req: &tungstenite::handshake::server::Request,
             res: tungstenite::handshake::server::Response| {
                assert_eq!(req.uri().path(), "/ws/bridge");
                assert_eq!(req.headers()["origin"], "http://127.0.0.1:5173");
                Ok(res)
            },
        )
        .unwrap();
        ws.send(tungstenite::Message::Text(
            "{\"t\":\"welcome\",\"session\":\"fake-session\",\"host\":\"local-host\"}\n".into(),
        ))
        .unwrap();
        let work = layout();
        let mut info = work.clone();
        info.as_object_mut().unwrap().remove("workspace");
        for (cap, response) in [
            (
                "platform.workspace.list",
                json!({"saved":[info],"unreadable":[]}),
            ),
            ("platform.modules.definitions", json!([module()])),
            (
                "platform.workspace.list_open",
                json!([{"workspaceId":"w1","name":"Research","snapshotId":"s1","hasWindow":false,"unsaved":false}]),
            ),
            (
                "platform.modules.list",
                json!([module(), {"id":"official:broken","name":"Broken",
                "version":"","description":"","source":"official","enabled":true,"state":"failed",
                "problem":"Unreadable manifest","pid":null}]),
            ),
            ("platform.workspace.load", work),
        ] {
            let msg = ws.read().unwrap();
            let data = msg.into_data();
            let (head, body) = decode(&data).unwrap();
            assert_eq!(head["t"], "call");
            assert_eq!(head["cap"], cap);
            assert!(
                head.get("module").is_none(),
                "same user-origin envelope as the existing home window"
            );
            if cap.ends_with(".load") {
                assert_eq!(body, json!({"snapshotId":"s1"}));
            } else {
                assert_eq!(body, json!({}));
            }
            let frame = format!("{}\n{}", json!({"t":"result","id":head["id"]}), response);
            ws.send(tungstenite::Message::Binary(frame.into_bytes().into()))
                .unwrap();
        }
    });
    let endpoint = Endpoint::new(
        &format!("ws://127.0.0.1:{port}/ws/bridge"),
        "http://127.0.0.1:5173/",
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let catalog = bridge.catalog().unwrap();
    assert_eq!(catalog.workspaces.saved[0].name, "Research");
    assert!(
        catalog
            .modules
            .iter()
            .find(|m| m.id == "chart")
            .unwrap()
            .can_launch_preview()
    );
    assert!(catalog.modules.iter().all(|m| m.id != "official:broken"));
    let broken = catalog
        .unreadable_modules
        .iter()
        .find(|m| m.id == "official:broken")
        .unwrap();
    assert!(broken.unreadable() && broken.attention() && !broken.can_launch_preview());
    assert_eq!(catalog.open[0].workspace_id, "w1");
    let loaded = bridge.load("s1").unwrap();
    let workspace = NativeWorkspace::from_loaded(loaded).unwrap();
    assert_eq!(workspace.selected.as_deref(), Some("p1"));
    assert_eq!(workspace.panels[1].module(), "market");
    assert!(workspace.saved);
    server.join().unwrap();
}

#[test]
fn endpoint_never_connects_nonlocal_or_wrong_route() {
    for addr in [
        "ws://example.org/ws/bridge",
        "ws://127.0.0.1/other",
        "ws://user@127.0.0.1/ws/bridge",
        "ws://127.0.0.1/ws/bridge?token=bad",
        "http://127.0.0.1/ws/bridge",
    ] {
        assert!(
            Endpoint::new(addr, "http://127.0.0.1:5173/").is_err(),
            "{addr}"
        );
    }
    assert!(Endpoint::new("ws://127.0.0.1/ws/bridge", "http://example.org").is_err());
    assert!(Endpoint::new("ws://127.0.0.1/ws/bridge", "http://127.0.0.1:5173/path").is_err());
}

#[test]
fn rejects_malformed_saved_layout_and_preserves_read_only() {
    let mut data = layout();
    data["workspace"]["layout"]["panels"]
        .as_object_mut()
        .unwrap()
        .remove("p2");
    let bad: LoadedWorkspace = serde_json::from_value(data).unwrap();
    assert!(bad.validate().is_err());
    let mut saved =
        NativeWorkspace::from_loaded(serde_json::from_value(layout()).unwrap()).unwrap();
    assert!(!saved.add_panel("p3".into(), &module()));
    saved.close_panel("p1");
    assert_eq!(saved.panels.len(), 2);
    assert_eq!(saved.selected.as_deref(), Some("p1"));
    let mut scratch = NativeWorkspace::scratch("local".into());
    assert!(scratch.add_panel("p3".into(), &module()));
    assert!(!scratch.add_panel("p3".into(), &module()));
    scratch.close_panel("p3");
    assert!(scratch.panels.is_empty());
    assert!(scratch.selected.is_none());
}

#[test]
fn normalized_tiles_map_to_native_rectangles() {
    let rect = Rect::from_min_size(Pos2::new(10., 20.), Vec2::new(100., 200.));
    let tile = Tile {
        module: "chart".into(),
        x: 0.5,
        y: 0.25,
        w: 0.5,
        h: 0.75,
    };
    assert!(tile.valid());
    assert_eq!(
        tile_rect(rect, &tile),
        Rect::from_min_size(Pos2::new(60., 70.), Vec2::new(50., 150.))
    );
    let invalid = Tile { x: 0.8, ..tile };
    assert!(!invalid.valid());
}

#[test]
fn home_frame_paints_natively_at_desktop_and_small_sizes() {
    let ctx = egui::Context::default();
    Theme::Dark.apply(&ctx);
    let mut shell = Shell::offline();
    for size in [Vec2::new(1180., 760.), Vec2::new(540., 530.)] {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| shell.render(ui),
        );
        assert!(
            output.shapes.len() > 20,
            "native shape output should include clock, cards and background"
        );
        output.textures_delta.clear();
    }
    Theme::Light.apply(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| shell.render(ui));
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();
}

#[test]
fn new_layout_has_compatible_v6_panel_states_and_geometry() {
    use talyx_native_shell::model::LayoutMode;
    let mut scratch = NativeWorkspace::scratch("native-fixture".into());
    scratch.add_panel("p1".into(), &module());
    scratch.add_panel("p2".into(), &module());
    assert!(scratch.save_request(" ").is_err());
    let tabbed = scratch.save_request("Research test").unwrap();
    assert_eq!(tabbed["workspace"]["version"], 6);
    assert_eq!(
        tabbed["workspace"]["panels"][0]["state"],
        json!({"panelType":"chart.main","state":null})
    );
    assert_eq!(tabbed["workspace"]["activePanelId"], "p2");
    assert_eq!(
        tabbed["workspace"]["layout"]["grid"]["root"]["data"][0]["data"]["views"],
        json!(["p1", "p2"])
    );
    scratch.mode = LayoutMode::Columns;
    let col = scratch.save_request("Research test").unwrap();
    assert_eq!(
        col["workspace"]["layout"]["grid"]["orientation"],
        "HORIZONTAL"
    );
    assert_eq!(
        col["workspace"]["layout"]["grid"]["root"]["data"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(scratch.summary().tiles[1].x, 0.5);
    scratch.mode = LayoutMode::Rows;
    assert_eq!(
        scratch.save_request("Research test").unwrap()["workspace"]["layout"]["grid"]["orientation"],
        "VERTICAL"
    );
    assert_eq!(scratch.summary().tiles[1].y, 0.5);
}

#[test]
#[ignore = "Only run through live_host_smoke.py --mutations, which creates a disposable Host"]
fn actual_host_workspace_mutations() {
    use talyx_native_shell::model::LayoutMode;
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let initial = bridge.catalog().unwrap();
    assert_eq!(initial.workspaces.saved.len(), 1);
    let original = &initial.workspaces.saved[0];
    assert_eq!(original.name, "Native shell smoke");
    assert!(initial.open.is_empty());
    let opened = bridge.open_saved(&original.snapshot_id).unwrap();
    assert_eq!(opened.info.revision, original.revision);
    assert!(
        bridge
            .catalog()
            .unwrap()
            .open
            .iter()
            .any(|o| o.workspace_id == original.workspace_id)
    );
    let module = initial.modules.iter().find(|m| m.launcher()).unwrap();
    let mut scratch = NativeWorkspace::scratch(format!("native-{}", uuid::Uuid::new_v4().simple()));
    assert!(scratch.add_panel("p1".into(), module));
    assert!(scratch.add_panel("p2".into(), module));
    scratch.mode = LayoutMode::Columns;
    assert!(scratch.add_panel("p3".into(), module));
    assert!(scratch.move_panel(
        "p3",
        "native-group-1",
        talyx_native_shell::dock::DropZone::Bottom,
        "nested-bottom"
    ));
    assert!(scratch.resize(&[], 0, 0.1));
    let saved = bridge.save_new(&scratch, "Native layout (test)").unwrap();
    assert_eq!(saved.info.workspace_id, scratch.id);
    assert_eq!(saved.workspace.panels.len(), 3);
    let reopened = NativeWorkspace::from_loaded(saved.clone()).unwrap();
    assert_eq!(reopened.grid().unwrap().groups().len(), 3);
    assert!(reopened.save_request("overwrite forbidden").is_err());
    assert_eq!(saved.workspace.layout["grid"]["orientation"], "HORIZONTAL");
    // Retrying an already-saved scratch returns the same verified revision; it does not create duplicates.
    let replay = bridge.save_new(&scratch, "Native layout (test)").unwrap();
    assert_eq!(replay.info.revision, saved.info.revision);
    assert_eq!(bridge.catalog().unwrap().workspaces.saved.len(), 2);
    let renamed = bridge
        .rename_saved(&saved.info, "Renamed native layout (test)")
        .unwrap();
    assert_ne!(renamed.info.revision, saved.info.revision);
    assert_eq!(renamed.workspace.layout, saved.workspace.layout);
    assert!(
        bridge
            .rename_saved(&saved.info, "Reject stale edit")
            .is_err()
    );
    assert_eq!(
        bridge.load(&original.snapshot_id).unwrap().info.revision,
        original.revision
    );
    assert_eq!(
        bridge.load(&saved.info.snapshot_id).unwrap().info.name,
        "Renamed native layout (test)"
    );
    let empty = NativeWorkspace::scratch(format!("native-{}", uuid::Uuid::new_v4().simple()));
    let empty_saved = bridge
        .save_new(&empty, "Empty native layout (test)")
        .unwrap();
    assert!(empty_saved.workspace.panels.is_empty());
    assert!(empty_saved.workspace.layout.get("activeGroup").is_none());
    let conflicting = NativeWorkspace::scratch(format!("native-{}", uuid::Uuid::new_v4().simple()));
    assert!(
        bridge
            .save_new(&conflicting, "Empty native layout (test)")
            .is_err()
    );
    assert!(
        !bridge
            .catalog()
            .unwrap()
            .open
            .iter()
            .any(|w| w.workspace_id == conflicting.id)
    );
}

#[test]
fn nested_dock_roundtrips_tabs_split_weights_and_rejects_malformed_grids() {
    use talyx_native_shell::dock::{Axis, DropZone, Node};
    let mut scratch = NativeWorkspace::scratch("nested-test".into());
    for id in ["p1", "p2", "p3", "p4"] {
        assert!(scratch.add_panel(id.into(), &module()));
    }
    assert!(scratch.move_panel("p2", "native-group-0", DropZone::Right, "right"));
    assert!(scratch.move_panel("p3", "right", DropZone::Bottom, "bottom"));
    assert!(scratch.move_panel("p4", "bottom", DropZone::Tabs, "unused"));
    let grid = scratch.grid().unwrap();
    let groups = grid.groups();
    assert_eq!(groups.len(), 3);
    assert_eq!(
        groups.iter().find(|g| g.id == "bottom").unwrap().tabs,
        ["p3", "p4"]
    );
    let divider = grid
        .dividers()
        .iter()
        .find(|d| d.axis == Axis::Horizontal)
        .unwrap()
        .clone();
    assert!(scratch.resize(&divider.path, divider.index, 0.2));
    let grid = scratch.grid().unwrap();
    let request = scratch.save_request("nested").unwrap();
    let layout = &request["workspace"]["layout"];
    let decoded = Node::parse(layout, ["p1", "p2", "p3", "p4"].map(str::to_owned))
        .unwrap()
        .unwrap();
    for (a, b) in grid.groups().iter().zip(decoded.groups().iter()) {
        assert_eq!((&a.id, &a.tabs, &a.active), (&b.id, &b.tabs, &b.active));
        for (x, y) in a.rect.iter().zip(b.rect) {
            assert!((x - y).abs() < 0.00001);
        }
    }
    assert!((decoded.groups()[0].rect[2] - 0.7).abs() < 0.00001);
    assert_eq!(layout["activeGroup"], "bottom");
    let mut corrupt = layout.clone();
    corrupt["floatingGroups"] = json!([{"id":"ignored"}]);
    assert!(Node::parse(&corrupt, ["p1", "p2", "p3", "p4"].map(str::to_owned)).is_err());
    assert!(Node::parse(layout, ["p1", "p2", "p3"].map(str::to_owned)).is_err());
    assert!(!scratch.move_panel("p4", "does-not-exist", DropZone::Tabs, "never"));
    scratch.close_panel("p3");
    assert!(scratch.save_request("nested").is_ok());
    scratch.close_panel("p4");
    assert!(scratch.save_request("nested").is_ok());
}

#[test]
fn parsed_saved_nested_grid_read_only_without_module_flush() {
    use talyx_native_shell::dock::DropZone;
    let mut scratch = NativeWorkspace::scratch("nested-test".into());
    scratch.add_panel("p1".into(), &module());
    scratch.add_panel("p2".into(), &module());
    assert!(scratch.move_panel("p2", "native-group-0", DropZone::Bottom, "lower"));
    let mut value = layout();
    let request = scratch.save_request("nested").unwrap();
    value["workspace"] = request["workspace"].clone();
    let mut saved = NativeWorkspace::from_loaded(serde_json::from_value(value).unwrap()).unwrap();
    let original = saved.grid().unwrap();
    assert_eq!(original.groups().len(), 2);
    assert!(!saved.resize(&[], 0, 0.3));
    assert!(!saved.move_panel("p2", "native-group-0", DropZone::Tabs, "ignored"));
    saved.close_panel("p1");
    assert_eq!(saved.grid().unwrap(), original);
    assert!(saved.save_request("must not overwrite").is_err());
}

#[test]
fn registry_fences_disposed_mounts_and_preserves_opaque_state() {
    use talyx_native_shell::{
        bridge::{HostStamp, ModuleObservation},
        registry::{ReadReply, Registry, Status},
    };
    let mut v = layout();
    let opaque = json!({"panelType":"chart.main","state":{"unrecognized":{"privateData":[1,2,3]},"revision":77}});
    v["workspace"]["panels"][0]["state"] = opaque.clone();
    let loaded: LoadedWorkspace = serde_json::from_value(v).unwrap();
    let mut workspace = NativeWorkspace::from_loaded(loaded).unwrap();
    assert_eq!(workspace.panels[0].opaque_state, opaque);
    assert_eq!(workspace.panels[0].panel_type(), Some("chart.main"));
    assert!(workspace.save_request("overwrite not allowed").is_err());
    let mut m = module();
    m.pid = Some(111);
    m.digest = "digest1".into();
    let mut registry = Registry::default();
    let key = registry
        .bind(
            &workspace.panels[0],
            &workspace.panels,
            workspace.info.as_ref(),
            Some(&m),
        )
        .unwrap();
    let ticket = registry.inspect(&key).unwrap();
    let result = ModuleObservation {
        stamp: HostStamp {
            session_id: "session1".into(),
            boot_id: "boot1".into(),
        },
        module: m.clone(),
        data: json!({"view":"list","charts":[{"chartId":"c1","symbol":"TEST","timeframe":"1d","chartType":"line","revision":1,"saved":true}]}),
        other_window: true,
        unsaved: true,
        reconnected: false,
        host_restarted: false,
    };
    registry.dispose_all();
    let remount = registry
        .bind(
            &workspace.panels[0],
            &workspace.panels,
            workspace.info.as_ref(),
            Some(&m),
        )
        .unwrap();
    assert_eq!(key, remount);
    assert!(!registry.accept(ReadReply {
        ticket,
        result: Ok(result.clone())
    }));
    let ticket = registry.inspect(&key).unwrap();
    assert!(registry.accept(ReadReply {
        ticket,
        result: Ok(result.clone())
    }));
    assert!(
        matches!(&registry.get(&key).unwrap().status,Status::Read(r) if r.total==1 && r.observation.other_window && r.observation.unsaved)
    );
    let ticket = registry.inspect(&key).unwrap();
    let mut changed = result.clone();
    changed.module.pid = Some(112);
    assert!(registry.accept(ReadReply {
        ticket,
        result: Ok(changed)
    }));
    assert!(matches!(
        &registry.get(&key).unwrap().status,
        Status::Failed(_)
    ));
    let mut installed = m.clone();
    installed.source = "installed".into();
    assert!(
        registry
            .bind(
                &workspace.panels[0],
                &workspace.panels,
                workspace.info.as_ref(),
                Some(&installed)
            )
            .is_none()
    );
    workspace.panels[0].opaque_state["panelType"] = json!("market.main");
    assert!(
        registry
            .bind(
                &workspace.panels[0],
                &workspace.panels,
                workspace.info.as_ref(),
                Some(&m)
            )
            .is_none()
    );
    assert!(!registry.can_overwrite_saved());
}

#[test]
#[ignore = "Only run through live_module_smoke.py on a disposable real Host"]
fn actual_host_module_lifecycle() {
    use talyx_native_shell::{
        bridge::{ModuleRead, ModuleSession},
        registry::{ReadReply, Registry, Status},
    };
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let catalog = bridge.catalog().unwrap();
    let info = catalog
        .workspaces
        .saved
        .iter()
        .find(|r| r.name == "Native module fixture")
        .unwrap()
        .clone();
    let loaded = bridge.load(&info.snapshot_id).unwrap();
    let workspace = NativeWorkspace::from_loaded(loaded).unwrap();
    let original = workspace.panels[0].opaque_state.clone();
    assert_eq!(original["state"]["sentinel"], "opaque-test-state");
    let m = catalog.modules.iter().find(|m| m.id == "chart").unwrap();
    let mut registry = Registry::default();
    let key = registry
        .bind(
            &workspace.panels[0],
            &workspace.panels,
            Some(&info),
            Some(m),
        )
        .unwrap();
    let ticket = registry.inspect(&key).unwrap();
    let mut session = ModuleSession::new(endpoint.clone());
    let observed = session.observe(&ticket.read).unwrap();
    assert!(observed.other_window && observed.unsaved);
    assert!(observed.module.pid.is_some());
    assert_eq!(observed.data["view"], "list");
    assert_eq!(observed.data["charts"].as_array().unwrap().len(), 1);
    let chart_id = observed.data["charts"][0]["chartId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(registry.accept(ReadReply {
        ticket,
        result: Ok(observed.clone())
    }));
    assert!(matches!(&registry.get(&key).unwrap().status,Status::Read(r) if r.total==1));
    assert!(
        registry.start_canvas(&key, &chart_id, endpoint).is_err(),
        "competing window must refuse canvas"
    );
    // Host stamps user caller and correct workspace through an independently spawned fixture module.
    let echo = ModuleRead {
        scope: info.clone(),
        module: "echo".into(),
        action: "whoami".into(),
        body: json!({}),
    };
    let who = session.observe(&echo).unwrap();
    assert_eq!(who.data["origin"], "user");
    assert!(who.data["module"].is_null());
    assert_eq!(who.data["workspaceId"], info.workspace_id);
    assert_eq!(who.data["pid"], who.module.pid.unwrap());
    assert_eq!(who.stamp, observed.stamp);
    session.disconnect();
    let reconnected = session.observe(&echo).unwrap();
    assert!(reconnected.reconnected);
    assert!(!reconnected.host_restarted);
    assert_ne!(reconnected.stamp.session_id, who.stamp.session_id);
    assert_eq!(reconnected.stamp.boot_id, who.stamp.boot_id);
    let bad = ModuleRead {
        scope: info.clone(),
        module: "chart".into(),
        action: "write_chart".into(),
        body: json!({}),
    };
    assert!(session.observe(&bad).unwrap_err().contains("read actions"));
    let mut stale = echo.clone();
    stale.scope.revision = "stale".into();
    assert!(session.observe(&stale).unwrap_err().contains("changed"));
    assert_eq!(
        bridge.load(&info.snapshot_id).unwrap().workspace.panels[0].opaque_state,
        original
    );
    assert!(workspace.save_request("overwrite not allowed").is_err());
    assert_eq!(
        bridge.load(&info.snapshot_id).unwrap().info.revision,
        info.revision
    );
    // Python harness restarts ONLY the disposable Echo process. Re-open read without changing workspace.
    if let Ok(marker) = std::env::var("TALYX_NATIVE_TEST_RESTART_MARKER") {
        std::fs::write(&marker, reconnected.stamp.session_id.as_bytes()).unwrap();
        let done = format!("{marker}.done");
        for _ in 0..200 {
            if std::path::Path::new(&done).exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(
            std::path::Path::new(&done).exists(),
            "isolated fixture restart completed"
        );
        let restarted = session.observe(&echo).unwrap();
        assert_ne!(restarted.module.pid, who.module.pid);
        assert_eq!(restarted.data["pid"], restarted.module.pid.unwrap());
        assert_eq!(restarted.stamp.boot_id, who.stamp.boot_id);
        assert!(restarted.reconnected);
        assert_ne!(restarted.stamp.session_id, reconnected.stamp.session_id);
    }
}

#[test]
#[ignore = "Run only through live_chart_canvas_smoke.py against disposable real Host"]
fn actual_native_chart_canvas_stream() {
    use talyx_native_shell::{
        bridge::ModuleSession,
        chart_canvas::{Canvas, CanvasRequest},
        registry::{ReadReply, Registry},
    };
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let catalog = bridge.catalog().unwrap();
    let info = catalog
        .workspaces
        .saved
        .iter()
        .find(|r| r.name == "Native Chart canvas (fixture)")
        .unwrap()
        .clone();
    let original = bridge.load(&info.snapshot_id).unwrap();
    let workspace = NativeWorkspace::from_loaded(original.clone()).unwrap();
    let module = catalog.modules.iter().find(|m| m.id == "chart").unwrap();
    let mut registry = Registry::default();
    let key = registry
        .bind(
            &workspace.panels[0],
            &workspace.panels,
            Some(&info),
            Some(module),
        )
        .unwrap();
    let ticket = registry.inspect(&key).unwrap();
    let mut session = ModuleSession::new(endpoint.clone());
    let observation = session.observe(&ticket.read).unwrap();
    assert!(!observation.other_window && !observation.unsaved);
    let chart_id = observation.data["charts"][0]["chartId"]
        .as_str()
        .unwrap()
        .to_owned();
    let request = CanvasRequest {
        scope: info.clone(),
        chart_id: chart_id.clone(),
        expected_revision: None,
        boot_id: observation.stamp.boot_id.clone(),
        pid: module.pid.unwrap(),
        digest: module.digest.clone(),
    };
    assert!(registry.accept(ReadReply {
        ticket,
        result: Ok(observation.clone())
    }));
    assert!(
        registry
            .start_canvas(&key, "nonexistent-chart", endpoint.clone())
            .is_err()
    );
    // Scope guard rejects a stale revision before ever subscribing.
    let mut stale = request.clone();
    stale.scope.revision = "stale".into();
    let mut bad = Canvas::new(endpoint.clone(), stale);
    for _ in 0..100 {
        bad.drain();
        if bad.error.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(bad.error.as_deref().is_some_and(|e| e.contains("changed")));
    assert_eq!(bad.closed_bars(), 0);
    drop(bad);
    // Only the canvas owns a real session during the transport interruption phase.
    drop(session);
    drop(bridge);
    registry
        .start_canvas(&key, &chart_id, endpoint.clone())
        .unwrap();
    let canvas = registry.canvas(&key).unwrap();
    for _ in 0..400 {
        canvas.drain();
        if canvas.error.is_some()
            || (canvas.closed_bars() >= 100
                && canvas.backend_plots() >= 6
                && canvas.stored_drawings() == 1)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(canvas.error.is_none(), "{:?}", canvas.error);
    assert!(
        canvas.closed_bars() >= 100,
        "{} {}",
        canvas.closed_bars(),
        canvas.status
    );
    assert_eq!(canvas.document_id(), Some(chart_id.as_str()));
    assert!(
        canvas.backend_plots() >= 6,
        "official SMA/RSI and reference/fill outputs were not rendered: {}",
        canvas.backend_plots()
    );
    assert_eq!(canvas.stored_drawings(), 1);
    // Exercise native paint path with real stream data.
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100., 650.))),
            ..Default::default()
        },
        |ui| canvas.ui(ui),
    );
    assert!(output.shapes.len() > 30);
    output.textures_delta.clear();
    let marker =
        std::path::PathBuf::from(std::env::var("TALYX_NATIVE_TEST_CANVAS_MARKERS").unwrap());
    let old_generation = canvas.generation;
    let old_revision = canvas
        .document_revision()
        .expect("original document revision");
    let old_plots = canvas.backend_plots();
    let old_widget_series = canvas.widget_series_count();
    let old_drawings = canvas.stored_drawings();
    assert!(canvas.main_series_matches_feed());
    std::fs::write(marker.join("loaded"), b"ready").unwrap();
    // Deliberately do not drain until the original Host fixture confirms
    // a fresh authenticated preview is subscribed and replacement has queued.
    // No synthetic Canvas events: both Reset and data originate from real I/O.
    for _ in 0..500 {
        if marker.join("replacement-queued").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(marker.join("replacement-queued").exists());
    canvas.drain(); // Exactly one drain; reset + same-revision replacement.
    assert!(canvas.error.is_none(), "{:?}", canvas.error);
    assert!(canvas.generation > old_generation);
    assert_eq!(canvas.document_revision(), Some(old_revision));
    assert!(
        canvas.closed_bars() >= 100 && canvas.last_close() == Some(143.25),
        "coalesced fresh replacement missing: {:?}",
        canvas.last_close()
    );
    assert!(canvas.main_series_matches_feed());
    assert_eq!(canvas.backend_plots(), old_plots);
    assert_eq!(
        canvas.widget_series_count(),
        old_widget_series,
        "retired overlay series must not survive alongside replacement views"
    );
    assert_eq!(canvas.stored_drawings(), old_drawings);
    println!(
        "One drain: observer reset generation {old_generation} -> {}, same revision {old_revision}, fresh close {:?}, {old_plots} outputs / {old_widget_series} widget series / {old_drawings} drawing, no stale duplicates",
        canvas.generation,
        canvas.last_close()
    );
    std::fs::write(marker.join("reconnected"), b"ready").unwrap();
    for _ in 0..400 {
        canvas.drain();
        if canvas.error.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        canvas
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Another window")),
        "{:?}",
        canvas.error
    );
    assert!(!canvas.loaded());
    assert_eq!(
        canvas.closed_bars(),
        0,
        "stale data cleared when another window claims workspace"
    );
    assert_eq!(canvas.backend_plots(), 0);
    assert_eq!(canvas.stored_drawings(), 0);
    assert!(canvas.main_series_matches_feed());
    registry.dispose_all();
    assert!(registry.canvas(&key).is_none());
    let mut bridge = endpoint.connect().unwrap();
    let after = bridge.load(&info.snapshot_id).unwrap();
    assert_eq!(after.info.revision, info.revision);
    assert_eq!(
        after.workspace.panels[0].opaque_state,
        original.workspace.panels[0].opaque_state
    );
}

#[test]
fn save_diagnostic_rejects_writer_token_or_wrong_manifest() {
    use talyx_native_shell::bridge::NativeSaveCheck;
    let info = serde_json::from_value(layout()).unwrap();
    let good = json!({
        "workspaceId":"w1", "snapshotId":"s1", "revision":"r1",
        "charts":[{"chartId":"chart-a","revision":3},{"chartId":"chart-b","revision":4}],
        "writeAuthorized":false,
    });
    let check: NativeSaveCheck = serde_json::from_value(good.clone()).unwrap();
    assert!(check.validate(&info).is_ok());
    for (field, bad) in [
        ("writeAuthorized", json!(true)),
        ("revision", json!("other")),
        (
            "charts",
            json!([{"chartId":"chart-a","revision":3},{"chartId":"chart-a","revision":4}]),
        ),
        (
            "charts",
            json!([{"chartId":"chart-b","revision":3},{"chartId":"chart-a","revision":4}]),
        ),
        ("charts", json!([])),
    ] {
        let mut value = good.clone();
        value[field] = bad;
        let check: NativeSaveCheck = serde_json::from_value(value).unwrap();
        assert!(check.validate(&info).is_err(), "{field}");
    }
    let mut extra = good;
    extra["token"] = json!("not accepted");
    assert!(serde_json::from_value::<NativeSaveCheck>(extra).is_err());
}

#[test]
#[ignore = "Only run through live_native_save_check.py against a disposable real Host"]
fn actual_native_save_diagnostic() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let info = bridge
        .catalog()
        .unwrap()
        .workspaces
        .saved
        .into_iter()
        .find(|r| r.name == "Native save diagnostic fixture")
        .unwrap();
    let original = bridge.load(&info.snapshot_id).unwrap();
    let check = endpoint.check_native_save(&mut bridge, &info).unwrap();
    assert!(!check.write_authorized);
    assert_eq!(check.charts.len(), 1);
    let captured = &original.workspace.panels[0].opaque_state["state"]["revisions"];
    assert_eq!(
        captured[&check.charts[0].chart_id],
        check.charts[0].revision
    );
    let after = bridge.load(&info.snapshot_id).unwrap();
    assert_eq!(after.info, original.info);
    assert_eq!(
        after.workspace.panels[0].opaque_state,
        original.workspace.panels[0].opaque_state
    );
    let mut stale = info.clone();
    stale.revision = "0".repeat(64);
    assert!(endpoint.check_native_save(&mut bridge, &stale).is_err());
    // No writer capability is enabled because preparation is not a lease.
    let workspace = NativeWorkspace::from_loaded(after).unwrap();
    assert!(
        workspace
            .save_request("Native save diagnostic fixture")
            .is_err()
    );
}

#[test]
#[ignore = "Only run through live_native_writer_reservation.py on a disposable Host"]
fn actual_native_writer_candidate() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let info = bridge
        .catalog()
        .unwrap()
        .workspaces
        .saved
        .into_iter()
        .find(|r| r.name == "Native writer fixture")
        .unwrap();
    let candidate = endpoint.reserve_native_writer(&mut bridge, &info).unwrap();
    let mut rival = endpoint.connect().unwrap();
    assert!(endpoint.reserve_native_writer(&mut rival, &info).is_err());
    drop(candidate);
    let after = bridge.load(&info.snapshot_id).unwrap();
    assert_eq!(after.info, info);
    let workspace = NativeWorkspace::from_loaded(after).unwrap();
    assert!(workspace.save_request("Native writer fixture").is_err());
}

#[test]
#[ignore = "Only run through live_native_window_owner.py against isolated Host"]
fn actual_native_window_owner() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let info = bridge
        .catalog()
        .unwrap()
        .workspaces
        .saved
        .into_iter()
        .find(|r| r.name == "Native owner fixture")
        .unwrap();
    let mut owner = endpoint.native_window_owner(&info).unwrap();
    let generation = owner.generation().to_owned();
    owner.check().unwrap();
    owner.check().unwrap();
    assert!(endpoint.native_window_owner(&info).is_err());
    assert!(endpoint.reserve_native_writer(&mut bridge, &info).is_err());
    drop(owner);
    std::thread::sleep(std::time::Duration::from_millis(250));
    let mut later = endpoint.native_window_owner(&info).unwrap();
    assert_ne!(later.generation(), generation);
    later.check().unwrap();
    drop(later);
    let workspace = NativeWorkspace::from_loaded(bridge.load(&info.snapshot_id).unwrap()).unwrap();
    assert!(workspace.save_request("Native owner fixture").is_err());
}

#[test]
#[ignore = "Run only with live_native_chart_module.py on a disposable Host"]
fn actual_native_chart_module() {
    use talyx_native_shell::bridge::NativeChartIntent;
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let info = bridge
        .catalog()
        .unwrap()
        .workspaces
        .saved
        .into_iter()
        .find(|r| r.name == "Native module owner fixture")
        .unwrap();
    let original = bridge.load(&info.snapshot_id).unwrap();
    let state = &original.workspace.panels[0].opaque_state["state"]["revisions"];
    let (id, revision) = state.as_object().unwrap().iter().next().unwrap();
    let revision = revision.as_u64().unwrap();
    let mut owner = endpoint.native_window_owner(&info).unwrap();
    let mut module = endpoint
        .claim_chart_module(&mut owner, &info, id, revision)
        .unwrap();
    module.prepare(NativeChartIntent::ReadDocument).unwrap();
    assert!(module.commit_read(false).is_err());
    let data = module.commit_read(true).unwrap();
    assert_eq!(data["chartId"], id.as_str());
    assert_eq!(data["revision"], revision);
    module.prepare(NativeChartIntent::WritePreflight).unwrap();
    assert!(module.commit_read(true).is_err());
    module.cancel().unwrap();
    drop(module);
    drop(owner);
    let after = bridge.load(&info.snapshot_id).unwrap();
    assert_eq!(after.info, original.info);
    assert_eq!(
        after.workspace.panels[0].opaque_state,
        original.workspace.panels[0].opaque_state
    );
    let workspace = NativeWorkspace::from_loaded(after).unwrap();
    assert!(
        workspace
            .save_request("Native module owner fixture")
            .is_err()
    );
}

#[test]
#[ignore = "Run only through live_native_save_lifecycle.py or live_native_worker_receipt.py --rust-client against actual disposable Host"]
fn actual_native_save_lifecycle() {
    use std::{
        path::PathBuf,
        time::{Duration, Instant},
    };
    use talyx_chart_native::wire::{Frame, Message, Operation};
    use talyx_native_shell::{
        chart_canvas::{CanvasEvent, CanvasRequest, CanvasWorker},
        save_lifecycle::NativeSaveLifecycle,
    };
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let snapshot = std::env::var("TALYX_NATIVE_TEST_SAVE_SNAPSHOT").unwrap();
    let chart = std::env::var("TALYX_NATIVE_TEST_SAVE_CHART").unwrap();
    let revision = std::env::var("TALYX_NATIVE_TEST_SAVE_REVISION")
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let mode = std::env::var("TALYX_NATIVE_TEST_SAVE_MODE").unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let original = bridge.open_saved(&snapshot).unwrap();
    let info = original.info.clone();
    let raw_state = original.workspace.panels[0].opaque_state.clone();
    let mut stale = info.clone();
    stale.revision = "0".repeat(64);
    assert!(endpoint.native_window_owner(&stale).is_err());
    fn owner(
        endpoint: &Endpoint,
        info: &talyx_native_shell::model::SavedInfo,
    ) -> talyx_native_shell::bridge::NativeOwnerSession {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match endpoint.native_window_owner(info) {
                Ok(v) => return v,
                Err(e) if Instant::now() >= deadline => panic!("Fresh owner refused: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
    let mut old = owner(&endpoint, &info);
    let old_owner = old.generation().to_owned();
    assert!(
        endpoint
            .claim_chart_module(&mut old, &info, "wrong-id", revision)
            .is_err()
    );
    let mut module = endpoint
        .claim_chart_module(&mut old, &info, &chart, revision)
        .unwrap();
    let old_module = module.generation().to_owned();
    let mut lifecycle = NativeSaveLifecycle::new(&mut module).unwrap();
    if mode == "extra" {
        // The selected saved chart genuinely exists and module stream is
        // ready, but the complete worker inventory includes an unsaved chart.
        // Preparation must fail without treating omission as deletion.
        assert!(lifecycle.prepare_save().is_err());
        return;
    }
    let canceled = lifecycle.prepare_save().unwrap();
    assert!(!canceled.write_authorized() && canceled.chart_revision() == revision);
    lifecycle.cancel(&canceled).unwrap();
    assert!(lifecycle.cancel(&canceled).is_err());
    let ticket = lifecycle.prepare_save().unwrap();
    assert!(lifecycle.capture_state(&canceled, true).is_err());
    assert!(lifecycle.capture_state(&ticket, false).is_err());
    let captured = lifecycle.capture_state(&ticket, true).unwrap();
    assert_eq!(
        captured.snapshot()["workspace"]["panels"][0]["state"],
        raw_state
    );
    assert_eq!(captured.document()["revision"], revision);
    assert!(!captured.write_authorized());
    let receipt = lifecycle.acknowledge_read_only(&captured).unwrap();
    assert!(!receipt.write_authorized() && receipt.different_verification_operation());
    assert_eq!(receipt.verification_sequence(), receipt.read_sequence() + 2);
    assert_eq!(receipt.capture().document(), captured.document());
    assert!(lifecycle.acknowledge_read_only(&captured).is_err());
    let original_doc = captured.document()["document"].clone();
    let mut current_revision = revision;
    let mut current_info = info.clone();
    let mut current_doc = original_doc.clone();
    if mode == "lifecycle" {
        // Expired local preparation retires this exact generation, not a
        // mutation or automatic reconnect. A newly claimed generation is distinct.
        let expired = lifecycle.prepare_save().unwrap();
        std::thread::sleep(Duration::from_millis(5150));
        assert!(lifecycle.capture_state(&expired, true).is_err());
        drop(lifecycle);
        drop(module);
        drop(old);
        let mut later = owner(&endpoint, &info);
        assert_ne!(later.generation(), old_owner);
        let mut module = endpoint
            .claim_chart_module(&mut later, &info, &chart, revision)
            .unwrap();
        assert_ne!(module.generation(), old_module);
        let mut lifecycle = NativeSaveLifecycle::new(&mut module).unwrap();
        let ticket = lifecycle.prepare_save().unwrap();
        let markers = PathBuf::from(std::env::var("TALYX_NATIVE_TEST_SAVE_MARKERS").unwrap());
        std::fs::write(markers.join("prepared"), b"ready").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !markers.join("ordinary-saved").exists() {
            assert!(Instant::now() < deadline, "Ordinary save did not complete");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            lifecycle.capture_state(&ticket, true).is_err(),
            "Revoked old capture survived ordinary save"
        );
        drop(lifecycle);
        drop(module);
        drop(later);
        current_info = bridge.load(&snapshot).unwrap().info;
        assert_ne!(current_info.revision, info.revision);
        current_revision = revision + 1;
        let mut fresh = owner(&endpoint, &current_info);
        assert_ne!(fresh.generation(), old_owner);
        let mut module = endpoint
            .claim_chart_module(&mut fresh, &current_info, &chart, current_revision)
            .unwrap();
        assert_ne!(module.generation(), old_module);
        let mut lifecycle = NativeSaveLifecycle::new(&mut module).unwrap();
        let fresh_ticket = lifecycle.prepare_save().unwrap();
        assert!(lifecycle.capture_state(&ticket, true).is_err());
        let fresh_state = lifecycle.capture_state(&fresh_ticket, true).unwrap();
        assert_eq!(fresh_state.chart_revision(), current_revision);
        current_doc = fresh_state.document()["document"].clone();
        assert_ne!(current_doc, original_doc);
        assert_eq!(
            fresh_state.snapshot()["workspace"]["panels"][0]["state"]["state"]["opaque"],
            raw_state["state"]["opaque"]
        );
        assert!(
            !lifecycle
                .acknowledge_read_only(&fresh_state)
                .unwrap()
                .write_authorized()
        );
        drop(lifecycle);
        drop(module);
        drop(fresh);
    } else {
        assert_eq!(mode, "handoff");
        drop(lifecycle);
        drop(module);
        drop(old);
    }
    // Genuine fresh Host-origin observer WebSocket via the actual CanvasWorker;
    // no private worker secret, synthetic window registration or old owner.
    // The fixture's ordinary Host has opened normally; startup quarantine was
    // not bypassed. Give exact owner/flow cleanup a bounded opportunity.
    std::thread::sleep(Duration::from_millis(350));
    let mut bridge = endpoint.connect().unwrap();
    let catalog = bridge.catalog().unwrap();
    let chart_module = catalog.modules.iter().find(|m| m.id == "chart").unwrap();
    let request = CanvasRequest {
        scope: current_info.clone(),
        chart_id: chart.clone(),
        expected_revision: None,
        boot_id: bridge.stamp().boot_id.clone(),
        pid: chart_module.pid.unwrap(),
        digest: chart_module.digest.clone(),
    };
    let worker = CanvasWorker::start(endpoint.clone(), request);
    let deadline = Instant::now() + Duration::from_secs(18);
    let mut verified = false;
    let mut document = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "Fresh Host Chart preview did not arrive"
        );
        match worker.rx.recv_timeout(Duration::from_millis(250)) {
            Ok(CanvasEvent::Verified) => verified = true,
            Ok(CanvasEvent::Data(data)) => match data.as_ref() {
                Message::Frame(Frame::Document {
                    revision,
                    document: doc,
                    ..
                }) => {
                    assert!(verified);
                    assert_eq!(*revision, current_revision);
                    assert_eq!(doc.id, chart);
                    assert_eq!(doc.drawings, current_doc["drawings"]);
                    assert_eq!(doc.series, current_doc["series"]);
                    document = true;
                }
                Message::Frame(Frame::Bars(bars))
                    if matches!(bars.op, Operation::Replace) && !bars.columns.time.is_empty() =>
                {
                    assert!(document, "Bars arrived before exact fresh document");
                    println!(
                        "Actual Host-origin observer: chart {chart}, revision {current_revision}, {} bars",
                        bars.columns.time.len()
                    );
                    break;
                }
                _ => {}
            },
            #[cfg(feature = "fixture-recorded-market")]
            Ok(CanvasEvent::Recorded { .. } | CanvasEvent::RecordedRefused { .. }) => {
                panic!("Default observer unexpectedly received fixture event")
            }
            Ok(CanvasEvent::Failed(e)) => panic!("Real observer failed: {e}"),
            Ok(CanvasEvent::Reset(_)) => {
                verified = false;
                document = false;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => panic!("{e}"),
        }
    }
    if mode == "lifecycle" {
        let markers = PathBuf::from(std::env::var("TALYX_NATIVE_TEST_SAVE_MARKERS").unwrap());
        std::fs::write(markers.join("preview"), b"ready").unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            assert!(
                Instant::now() < deadline,
                "Ordinary Chart reader did not revoke preview"
            );
            match worker.rx.recv_timeout(Duration::from_millis(250)) {
                Ok(CanvasEvent::Failed(_)) => break,
                Ok(CanvasEvent::Reset(_)) => {}
                Ok(CanvasEvent::Data(_)) | Ok(CanvasEvent::Verified) => {}
                #[cfg(feature = "fixture-recorded-market")]
                Ok(CanvasEvent::Recorded { .. } | CanvasEvent::RecordedRefused { .. }) => {
                    panic!("Default observer unexpectedly received fixture event")
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(e) => panic!("Observer closed without explicit refusal: {e}"),
            }
        }
    }
    drop(worker);
    let after = bridge.load(&snapshot).unwrap();
    assert_eq!(after.info, current_info);
    let workspace = NativeWorkspace::from_loaded(after).unwrap();
    assert!(workspace.save_request("Blocked overwrite").is_err());
}

#[test]
#[ignore = "Run only with live_native_chart_embed_pin.py on actual isolated original Host"]
fn actual_embedded_chart_pin() {
    use std::time::{Duration, Instant};
    use talyx_native_shell::chart_canvas::{Canvas, CanvasRequest};
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let snapshot = std::env::var("TALYX_NATIVE_TEST_SAVE_SNAPSHOT").unwrap();
    let chart = std::env::var("TALYX_NATIVE_TEST_SAVE_CHART").unwrap();
    let expected = std::env::var("TALYX_NATIVE_TEST_SCRIPT_COUNT")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let projected = std::env::var("TALYX_NATIVE_TEST_SPECIAL_PROJECTION").unwrap() == "yes";
    let original = bridge.open_saved(&snapshot).unwrap();
    let module = bridge
        .catalog()
        .unwrap()
        .modules
        .into_iter()
        .find(|m| m.id == "chart")
        .unwrap();
    let request = CanvasRequest {
        scope: original.info.clone(),
        chart_id: chart.clone(),
        expected_revision: None,
        boot_id: bridge.stamp().boot_id.clone(),
        pid: module.pid.unwrap(),
        digest: module.digest.clone(),
    };
    let mut canvas = Canvas::new(endpoint, request);
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1120., 650.))),
                ..Default::default()
            },
            |ui| canvas.ui(ui),
        );
        output.textures_delta.clear();
        assert!(canvas.error.is_none(), "{:?}", canvas.error);
        if canvas.loaded()
            && canvas.closed_bars() > 0
            && canvas.main_series_matches_feed()
            && canvas.script_objects() >= expected
            && canvas.special_projection_active() == projected
        {
            assert_eq!(canvas.document_id(), Some(chart.as_str()));
            assert!(output.shapes.len() > 30);
            println!(
                "Embedded shared Chart adapter: chart {chart}, {} canonical closed bars, {} attached Pine objects, special projection {projected}",
                canvas.closed_bars(),
                canvas.script_objects()
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Actual embedded adapter not ready: bars {}, scripts {} expected {}, projection {}, pending status {}",
            canvas.closed_bars(),
            canvas.script_objects(),
            expected,
            canvas.special_projection_active(),
            canvas.status
        );
        std::thread::sleep(Duration::from_millis(60));
    }
    drop(canvas);
    let after = bridge.load(&snapshot).unwrap();
    assert_eq!(after.info, original.info);
    assert_eq!(
        after.workspace.panels[0].opaque_state,
        original.workspace.panels[0].opaque_state
    );
    assert!(
        NativeWorkspace::from_loaded(after)
            .unwrap()
            .save_request("Refused existing save")
            .is_err()
    );
}

#[test]
fn saved_panel_scope_is_disjoint_and_revision_bound() {
    use talyx_native_shell::{
        bridge::{HostStamp, ModuleObservation},
        registry::{PanelScope, ReadReply, Registry, Status},
    };
    let mut v = layout();
    v["workspace"]["panels"][0]["state"] = json!({"panelType":"chart.main","state":{"version":1,"layout":{"charts":["c1"],"active":"c1"},"revisions":{"c1":3},"opaque":{"preserve":1}}});
    v["workspace"]["panels"][1]["kind"] = json!("module:chart");
    v["workspace"]["panels"][1]["state"] = json!({"panelType":"chart.main","state":{"version":1,"layout":{"charts":["c2"],"active":"c2"},"revisions":{"c2":7}}});
    let mut w = NativeWorkspace::from_loaded(serde_json::from_value(v).unwrap()).unwrap();
    let mut m = module();
    m.pid = Some(111);
    m.digest = "fixture".into();
    let mut r = Registry::default();
    let endpoint = Endpoint::new("ws://127.0.0.1:1/ws/bridge", "http://127.0.0.1:1").unwrap();
    let observed = ModuleObservation {
        stamp: HostStamp {
            session_id: "session".into(),
            boot_id: "boot".into(),
        },
        module: m.clone(),
        data: json!({"view":"list","charts":[
            {"chartId":"c1","symbol":"A","timeframe":"1m","chartType":"candles","revision":3,"saved":true},
            {"chartId":"c2","symbol":"B","timeframe":"1m","chartType":"line","revision":8,"saved":true},
            {"chartId":"outsider","symbol":"X","timeframe":"1m","chartType":"line","revision":1,"saved":true}
        ]}),
        other_window: false,
        unsaved: false,
        reconnected: false,
        host_restarted: false,
    };
    let keys: Vec<_> = w
        .panels
        .iter()
        .map(|p| r.bind(p, &w.panels, w.info.as_ref(), Some(&m)).unwrap())
        .collect();
    for (i, key) in keys.iter().enumerate() {
        let ticket = r.inspect(key).unwrap();
        assert!(r.accept(ReadReply {
            ticket,
            result: Ok(observed.clone())
        }));
        let instance = r.get(key).unwrap();
        let scope = &instance.panel_scope;
        let Status::Read(result) = &instance.status else {
            panic!("scope read missing")
        };
        assert_eq!(result.charts.len(), 1);
        assert_eq!(result.charts[0].chart_id, format!("c{}", i + 1));
        assert_eq!(scope.can_open(&result.charts[0]), i == 0);
        assert!(r.start_canvas(key, "outsider", endpoint.clone()).is_err());
    }
    assert!(r.start_canvas(&keys[0], "c2", endpoint.clone()).is_err());
    assert!(
        r.start_canvas(&keys[1], "c2", endpoint.clone()).is_err(),
        "stale captured revision must be refused"
    );
    let original = w.panels[0].opaque_state.clone();
    w.panels[1].opaque_state["state"]["layout"] = json!({"charts":["c1"],"active":"c1"});
    w.panels[1].opaque_state["state"]["revisions"] = json!({"c1":3});
    for p in &w.panels {
        let key = r.bind(p, &w.panels, w.info.as_ref(), Some(&m)).unwrap();
        assert!(matches!(
            r.get(&key).unwrap().panel_scope,
            PanelScope::Unavailable(_)
        ));
        assert!(r.inspect(&key).is_none());
    }
    w.panels[1].opaque_state["state"] = json!({"old":true});
    for p in &w.panels {
        let key = r.bind(p, &w.panels, w.info.as_ref(), Some(&m)).unwrap();
        assert!(matches!(
            r.get(&key).unwrap().panel_scope,
            PanelScope::Unavailable(_)
        ));
    }
    assert_eq!(w.panels[0].opaque_state, original);
    assert!(w.save_request("No overwrite").is_err());
}

#[test]
#[ignore = "Only run through live_native_multi_panel.py using disposable original Host"]
fn actual_native_multi_panel_scope() {
    use std::time::{Duration, Instant};
    use talyx_native_shell::{
        bridge::ModuleSession,
        registry::{ReadReply, Registry, Status},
    };
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let marker =
        std::path::PathBuf::from(std::env::var("TALYX_NATIVE_TEST_CANVAS_MARKERS").unwrap());
    let snapshot = std::env::var("TALYX_NATIVE_TEST_SAVE_SNAPSHOT").unwrap();
    let ids = [
        std::env::var("TALYX_MULTI_CHART_A").unwrap(),
        std::env::var("TALYX_MULTI_CHART_B").unwrap(),
    ];
    let mut b = endpoint.connect().unwrap();
    let original = b.open_saved(&snapshot).unwrap();
    let mut w = NativeWorkspace::from_loaded(original.clone()).unwrap();
    let module = b
        .catalog()
        .unwrap()
        .modules
        .into_iter()
        .find(|m| m.id == "chart")
        .unwrap();
    let mut r = Registry::default();
    let keys: Vec<_> = w
        .panels
        .iter()
        .map(|panel| {
            r.bind(panel, &w.panels, w.info.as_ref(), Some(&module))
                .unwrap()
        })
        .collect();
    assert_eq!(keys.len(), 2);
    let mut session = ModuleSession::new(endpoint.clone());
    for (i, key) in keys.iter().enumerate() {
        let t = r.inspect(key).unwrap();
        let o = session.observe(&t.read).unwrap();
        assert_eq!(o.data["charts"].as_array().unwrap().len(), 2);
        assert!(r.accept(ReadReply {
            ticket: t,
            result: Ok(o)
        }));
        let instance = r.get(key).unwrap();
        let Status::Read(inv) = &instance.status else {
            panic!("missing scoped inventory")
        };
        assert_eq!(inv.charts.len(), 1);
        assert_eq!(inv.charts[0].chart_id, ids[i]);
        assert!(instance.panel_scope.can_open(&inv.charts[0]));
        assert!(r.start_canvas(key, &ids[1 - i], endpoint.clone()).is_err());
    }
    let old = w.grid().unwrap().groups()[0].rect[2];
    assert!(!w.resize(&[], 0, 0.1));
    assert!(w.resize_preview(&[], 0, 0.1));
    assert!(w.grid().unwrap().groups()[0].rect[2] > old);
    w.select_panel(&keys[1].panel);
    assert_eq!(w.selected.as_deref(), Some(keys[1].panel.as_str()));
    assert!(w.save_request("Refused").is_err());
    drop(session);
    drop(b);
    for i in 0..2 {
        r.start_canvas(&keys[i], &ids[i], endpoint.clone()).unwrap();
        assert_eq!(r.other_canvas(&keys[1 - i]), Some(&keys[i]));
        assert!(
            r.start_canvas(&keys[1 - i], &ids[1 - i], endpoint.clone())
                .is_err()
        );
        let c = r.canvas(&keys[i]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            c.drain();
            assert!(c.error.is_none(), "{:?}", c.error);
            if c.loaded() && c.closed_bars() > 0 && c.main_series_matches_feed() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(c.document_id(), Some(ids[i].as_str()));
        assert_eq!(c.document_revision(), c.request.expected_revision);
        println!(
            "Native panel {} exact chart {} rev {:?}, {} bars",
            keys[i].panel,
            ids[i],
            c.document_revision(),
            c.closed_bars()
        );
        if i == 0 {
            std::fs::write(marker.join("first-loaded"), b"ready").unwrap();
            while !marker.join("close-first").exists() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(50));
            }
            r.close_canvas(&keys[i]);
            std::fs::write(marker.join("first-closed"), b"ready").unwrap();
            let until = Instant::now() + Duration::from_secs(15);
            while !marker.join("released").exists() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(50));
            }
        } else {
            std::fs::write(marker.join("second-loaded"), b"ready").unwrap();
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                c.drain();
                if c.error.is_some() {
                    break;
                }
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(
                !c.loaded()
                    && c.closed_bars() == 0
                    && c.stored_drawings() == 0
                    && c.backend_plots() == 0
            );
            r.dispose_all();
        }
    }
    let mut b = endpoint.connect().unwrap();
    let after = b.load(&snapshot).unwrap();
    assert_eq!(after.info, original.info);
    assert_eq!(after.workspace.layout, original.workspace.layout);
    for (p, q) in after
        .workspace
        .panels
        .iter()
        .zip(original.workspace.panels.iter())
    {
        assert_eq!(p.opaque_state, q.opaque_state);
    }
}

#[test]
fn saved_preview_catalog_fences_boot_revision_and_missing_open_record() {
    use talyx_native_shell::model::{Catalog, OpenRecord, PreviewState};
    let mut loaded: LoadedWorkspace = serde_json::from_value(layout()).unwrap();
    loaded.boot_id = "host-a".into();
    let mut catalog = Catalog::default();
    catalog.boot_id = "host-a".into();
    catalog.workspaces.saved.push(loaded.info.clone());
    catalog.open.push(OpenRecord {
        workspace_id: loaded.info.workspace_id.clone(),
        snapshot_id: Some(loaded.info.snapshot_id.clone()),
        ..Default::default()
    });
    let original = loaded.info.clone();
    let workspace = NativeWorkspace::from_loaded(loaded).unwrap();
    assert!(matches!(
        catalog.preview_state(&workspace, false),
        PreviewState::Unavailable(_)
    ));
    assert_eq!(
        catalog.preview_state(&workspace, true),
        PreviewState::Current {
            ordinary_busy: false
        }
    );
    catalog.open[0].has_window = true;
    assert_eq!(
        catalog.preview_state(&workspace, true),
        PreviewState::Current {
            ordinary_busy: true
        }
    );
    catalog.open[0].has_window = false;
    catalog.open[0].unsaved = Some(true);
    assert_eq!(
        catalog.preview_state(&workspace, true),
        PreviewState::Current {
            ordinary_busy: true
        }
    );
    catalog.open[0].unsaved = Some(false);
    catalog.open[0].snapshot_id = Some("different".into());
    assert!(matches!(
        catalog.preview_state(&workspace, true),
        PreviewState::Unavailable(_)
    ));
    catalog.open.clear();
    assert_eq!(
        catalog.preview_state(&workspace, true),
        PreviewState::Reopen(original.clone())
    );
    catalog.boot_id = "host-b".into();
    assert_eq!(
        catalog.preview_state(&workspace, true),
        PreviewState::Reload(original.clone())
    );
    catalog.boot_id = "host-a".into();
    catalog.workspaces.saved[0].revision = "new".into();
    assert_eq!(
        catalog.preview_state(&workspace, true),
        PreviewState::Reload(catalog.workspaces.saved[0].clone())
    );
    catalog.workspaces.saved.clear();
    assert!(matches!(
        catalog.preview_state(&workspace, true),
        PreviewState::Unavailable(_)
    ));
    assert_eq!(workspace.info.as_ref(), Some(&original));
    assert!(workspace.save_request("refused").is_err());
}

#[test]
#[ignore = "Only run through live_native_catalog_lifecycle.py with disposable original Host"]
fn actual_native_catalog_open() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").unwrap(),
        "yes"
    );
    let endpoint = Endpoint::new(
        &std::env::var("TALYX_NATIVE_TEST_HOST").unwrap(),
        &std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap(),
    )
    .unwrap();
    let snapshot = std::env::var("TALYX_NATIVE_TEST_SAVE_SNAPSHOT").unwrap();
    let mut bridge = endpoint.connect().unwrap();
    let catalog = bridge.catalog().unwrap();
    let info = catalog
        .workspaces
        .saved
        .iter()
        .find(|r| r.snapshot_id == snapshot)
        .unwrap()
        .clone();
    assert!(!catalog.boot_id.is_empty());
    let mut stale = info.clone();
    stale.revision = "0".repeat(64);
    assert!(bridge.open_catalog(&stale).unwrap_err().contains("changed"));
    let loaded = bridge.open_catalog(&info).unwrap();
    assert_eq!(loaded.info, info);
    assert_eq!(loaded.boot_id, catalog.boot_id);
    assert_eq!(
        bridge.load(&snapshot).unwrap().workspace.layout,
        loaded.workspace.layout
    );
    assert!(
        NativeWorkspace::from_loaded(loaded)
            .unwrap()
            .save_request("refused")
            .is_err()
    );
}
