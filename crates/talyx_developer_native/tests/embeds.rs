use serde_json::json;
use talyx_developer_native::{
    DocumentViewProps, Endpoint, Leave, Outcome, ProjectViewProps, Reply, Request, Scope, Source,
    ViewEvent, Workbench,
};
fn scope() -> Scope {
    Scope {
        workspace_id: "workspace".into(),
        panel_id: "developer".into(),
        mount_id: "main-panel".into(),
        module_generation: 1,
        epoch: 1,
    }
}
fn ok(w: &mut Workbench, r: Request, v: serde_json::Value) {
    assert!(w.complete(Reply {
        scope: r.scope,
        id: r.id,
        outcome: Outcome::Ok { value: v }
    }));
}
fn project() -> serde_json::Value {
    json!({"projectId":"p","rootIdentity":"1:2","rootUri":"file:///fixture","contextId":"project:p","name":"fixture","status":"available"})
}
fn snap(id: &str, uri: &str, content: &str, base: Option<&str>, v: u64) -> serde_json::Value {
    json!({"documentId":id,"uri":uri,"name":"a.py","source":{"kind":"file","uri":uri,"projectId":"p"},"context":{"contextId":"project:p","projectId":"p","rootUri":"file:///fixture"},"content":content,"baseContent":base,"version":v,"sourceVersion":"hash","dirty":base.is_some_and(|b|b!=content),"conflict":false,"readOnly":false,"language":"python","externalState":"present","error":null})
}
fn receipt(id: &str, uri: &str, v: u64) -> serde_json::Value {
    json!({"documentId":id,"uri":uri,"name":"a.py","version":v,"dirty":v>1,"conflict":false})
}
fn main_model() -> Workbench {
    let mut w = Workbench::new(scope(), json!({})).unwrap();
    w.start_restore().unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, r, json!({"projects":[project()]}));
    assert!(w.take_request().is_none());
    w.open_source(
        Source::File {
            uri: "file:///fixture/a.py".into(),
            project_id: Some("p".into()),
        },
        false,
    )
    .unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, r, receipt("a", "file:///fixture/a.py", 1));
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        snap("a", "file:///fixture/a.py", "base", None, 1),
    );
    w
}
fn document(id: &str, readonly: bool) -> DocumentViewProps {
    serde_json::from_value(json!({"documentId":id,"readOnly":readonly})).unwrap()
}
#[test]
fn native_embedded_views_share_versions_and_close_guard() {
    let mut w = main_model();
    w.mount_document_view("view-a".into(), "group-a".into(), document("a", false))
        .unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        snap("a", "file:///fixture/a.py", "base", None, 1),
    );
    w.mount_document_view("view-b".into(), "group-b".into(), document("a", true))
        .unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        snap("a", "file:///fixture/a.py", "base", None, 1),
    );
    assert!(w.view_edit("view-b", "forbidden".into()).is_err());
    w.view_edit("view-a", "changed".into()).unwrap();
    assert!(matches!(
        w.take_view_events("view-b").unwrap().last(),
        Some(ViewEvent::Changed { dirty: true, .. })
    ));
    let r = w.take_request().unwrap();
    ok(&mut w, r, receipt("a", "file:///fixture/a.py", 2));
    assert_eq!(w.document("a").unwrap().text, "changed");
    assert!(w.request_close_tab("a").unwrap());
    assert!(matches!(w.prepare_view_leave("view-a"), Leave::Allow));
    w.unmount_view("view-b").unwrap();
    assert!(matches!(
        w.prepare_view_leave("view-a"),
        Leave::Confirm { .. }
    ));
    assert!(w.unmount_view("view-a").is_err());
    w.view_save("view-a").unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        json!({"documentId":"a","version":2,"status":"saved","message":null}),
    );
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        snap("a", "file:///fixture/a.py", "changed", None, 2),
    );
    assert!(w.take_request().is_none());
    w.unmount_view("view-a").unwrap();
}
#[test]
fn superseded_open_receipt_is_never_bound_or_read() {
    let mut w = main_model();
    let p: DocumentViewProps = serde_json::from_value(
        json!({"source":{"kind":"file","uri":"file:///fixture/b.py","projectId":"p"}}),
    )
    .unwrap();
    w.mount_document_view("turn".into(), "turn-panel".into(), p)
        .unwrap();
    let old = w.take_request().unwrap();
    w.update_document_view("turn", document("a", false))
        .unwrap();
    ok(&mut w, old, receipt("b", "file:///fixture/b.py", 1));
    let next = w.take_request().unwrap();
    assert!(matches!(&next.endpoint,Endpoint::Route{path,..} if path=="/documents/a/text"));
    ok(
        &mut w,
        next,
        snap("a", "file:///fixture/a.py", "base", None, 1),
    );
    assert!(w.document("b").is_none());
    assert_eq!(
        w.embedded_states()[0].active_document_id.as_deref(),
        Some("a")
    );
}
#[test]
fn project_scope_not_inferred_from_props_or_foreign_receipt() {
    let mut w = main_model();
    let p: ProjectViewProps = serde_json::from_value(
        json!({"projectId":"p","rootUri":"file:///other","file":"file:///other/a.py"}),
    )
    .unwrap();
    assert!(
        w.mount_project_view("bad".into(), "group".into(), p)
            .is_err()
    );
    let p: ProjectViewProps = serde_json::from_value(
        json!({"projectId":"p","rootUri":"file:///fixture","file":"file:///fixture/%2e%2e/a.py"}),
    )
    .unwrap();
    assert!(
        w.mount_project_view("bad2".into(), "group".into(), p)
            .is_err()
    );
    let p: ProjectViewProps = serde_json::from_value(
        json!({"projectId":"p","rootUri":"file:///fixture","file":"file:///fixture/b.py"}),
    )
    .unwrap();
    w.mount_project_view("pview".into(), "group".into(), p)
        .unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, r, json!({"entries":[]}));
    let r = w.take_request().unwrap();
    ok(&mut w, r, receipt("wrong", "file:///outside/b.py", 1));
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        snap("wrong", "file:///outside/b.py", "wrong", None, 1),
    );
    assert!(w.document("wrong").is_none());
    assert_eq!(w.embedded_states()[0].active_document_id, None);
}
#[test]
fn embedded_editor_paints_actual_shared_model() {
    let mut w = main_model();
    let mut props = document("a", false);
    props.position = Some(talyx_developer_native::Position {
        line: 1,
        column: Some(2),
    });
    w.mount_document_view("view".into(), "group".into(), props)
        .unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        snap("a", "file:///fixture/a.py", "base", None, 1),
    );
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(780., 480.),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| w.paint_view("view", ui).unwrap());
        },
    );
    assert!(out.shapes.len() > 5);
    assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
    out.textures_delta.clear();
}
