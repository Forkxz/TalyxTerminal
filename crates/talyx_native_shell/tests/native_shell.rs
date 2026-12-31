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
    assert!(catalog.modules[0].launcher());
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
