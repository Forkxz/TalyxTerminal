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
