use serde_json::{Value, json};
use talyx_chart_native::{
    controls::Action,
    drawing_commit::{StoredDraft, stored_candidates},
    feed::Feed,
    panel_participant::{
        ChartPanelParticipant, PanelBinding, PanelState, SaveOperation, Settle,
        VerifiedCommitReceipt,
    },
    wire::{self, Message},
};

fn scope() -> PanelBinding {
    PanelBinding {
        workspace_id: "ws-test".into(),
        panel_id: "panel-main".into(),
        host_boot: "boot-one".into(),
        presentation: "presentation-one".into(),
        module_generation: "module-one".into(),
        owner_generation: "owner-one".into(),
    }
}
fn panel(a: &str, b: &str, rev: u64) -> PanelState {
    PanelState::parse(json!({"version":1,"layout":{"charts":[a,b],"active":a,"arrangement":"2","opaque":{"keep":[1,"x"]}},"revisions":{(a):rev,(b):1},"opaqueTop":"keep exact"})).unwrap()
}
fn make_feed(id: &str, rev: u64, drawing: Value) -> Feed {
    let mut f = Feed::default();
    for raw in include_str!("fixtures/alert_chart_fixture.ndjson").lines() {
        let mut v: Value = serde_json::from_str(raw).unwrap();
        if v["type"] == "document" {
            v["revision"] = json!(rev);
            v["drawingGroup"] = json!("golden");
            v["document"]["id"] = json!(id);
            v["document"]["drawings"] = json!({"golden":[drawing.clone()]});
        }
        if let Message::Frame(frame) = wire::parse(v.to_string().as_bytes()).unwrap() {
            f.apply(frame).unwrap();
        }
    }
    assert!(f.presentation_current() && f.complete_window());
    f
}
fn original() -> Value {
    serde_json::from_str(include_str!("fixtures/native_drawing.json")).unwrap()
}
fn op(binding: &PanelBinding, expected: u64, id: &str) -> SaveOperation {
    SaveOperation {
        id: id.into(),
        binding: binding.clone(),
        expected_workspace_revision: expected,
    }
}
fn ready() -> (ChartPanelParticipant, Feed, Feed, PanelBinding) {
    let binding = scope();
    let a = make_feed("a", 2, original());
    let b = make_feed("b", 1, original());
    let mut p = ChartPanelParticipant::new(binding.clone(), panel("a", "b", 2), 7).unwrap();
    p.open("a", 1).unwrap();
    p.open("b", 1).unwrap();
    p.observe("a", 1, &a).unwrap();
    p.observe("b", 1, &b).unwrap();
    (p, a, b, binding)
}

#[test]
fn exact_inventory_and_opaque_state_no_fallback() {
    for raw in [
        json!({"version":1,"layout":{"charts":["a","b"],"active":"a"},"revisions":{"a":1}}),
        json!({"version":1,"layout":{"charts":["a"],"active":"b"},"revisions":{"a":1}}),
        json!({"version":1,"layout":{"charts":["a","a"],"active":"a"},"revisions":{"a":1}}),
        json!({"version":1,"layout":{"charts":["a"],"active":"a"},"revisions":{"a":1,"hidden":2}}),
        json!({"version":1,"layout":{"charts":["a"],"active":"a"},"revisions":{"a":9007199254740992u64}}),
    ] {
        assert!(PanelState::parse(raw).is_err());
    }
    let binding = scope();
    let mut p = ChartPanelParticipant::new(binding.clone(), panel("a", "b", 2), 7).unwrap();
    p.open("a", 1).unwrap();
    p.open("b", 1).unwrap();
    let a = make_feed("a", 2, original());
    let b = make_feed("b", 1, original());
    p.observe("a", 1, &a).unwrap();
    assert!(matches!(p.settle(), Settle::Waiting(_)));
    assert!(p.prepare_save(op(&binding, 7, "save0")).is_err());
    assert!(p.observe("b", 1, &a).is_err());
    p.observe("b", 1, &b).unwrap();
    let prepared = p.prepare_save(op(&binding, 7, "save1")).unwrap();
    let state = p.capture(&prepared).unwrap().value();
    assert_eq!(state["opaqueTop"], "keep exact");
    assert_eq!(state["layout"]["opaque"], json!({"keep":[1,"x"]}));
    assert_eq!(state["revisions"], json!({"a":2,"b":1}));
    assert!(p.observe("b", 1, &a).is_err());
    assert!(p.capture(&prepared).is_err());
    assert!(matches!(p.settle(), Settle::Waiting(_)));
}
#[test]
fn typed_drawing_operation_blocks_prepare_until_exact_http_and_stream_match() {
    let (mut p, a, _, binding) = ready();
    let before = stored_candidates(&a)
        .into_iter()
        .next()
        .expect("stored fixture");
    let mut points = before["points"].clone();
    points[0]["price"] = json!(42.0);
    let review = StoredDraft::review(&a, &before, Some(points.clone())).unwrap();
    let intent = p.stage_stored(1, &a, review.clone()).unwrap();
    assert!(matches!(p.settle(), Settle::Blocked(_)));
    assert!(p.prepare_save(op(&binding, 7, "save0")).is_err());
    // Set local draft dirty separately; confirmed edit must not clear it.
    p.local_uncommitted("a", 1, true).unwrap();
    let action = p.confirm_dispatch(&intent, &a, None).unwrap();
    assert!(matches!(action, Action::UpdateDrawingAnchors { .. }));
    assert!(p.confirm_dispatch(&intent, &a, None).is_err());
    assert!(p.cancel_review(&intent).is_err());
    assert!(matches!(p.settle(), Settle::Waiting(_)));
    let mut modified = before.clone();
    modified["points"] = points;
    let next = make_feed("a", 3, modified.clone());
    p.observe("a", 1, &next).unwrap(); // stream before HTTP
    assert!(matches!(p.settle(), Settle::Waiting(_)));
    let response = json!({"chartId":"a","revision":3,"drawingGroup":"golden","document":{"id":"a","drawings":{"golden":[modified]}},"syncedCharts":[]});
    assert!(
        p.acknowledge(&intent, &Action::JumpLatest, Ok(&response), Some(200))
            .is_err()
    );
    p.acknowledge(&intent, &action, Ok(&response), Some(200))
        .unwrap();
    p.observe("a", 1, &next).unwrap(); // reconcile same current feed after HTTP
    assert!(matches!(p.settle(), Settle::Blocked(_)));
    p.local_uncommitted("a", 1, false).unwrap();
    assert_eq!(p.settle(), Settle::Ready);
    assert!(p.dirty());
    let prepared = p.prepare_save(op(&binding, 7, "save1")).unwrap();
    let captured = p.capture(&prepared).unwrap().value().clone();
    assert_eq!(captured["revisions"], json!({"a":3,"b":1}));
    assert_eq!(captured["layout"]["opaque"], json!({"keep":[1,"x"]}));
    let mut receipt = VerifiedCommitReceipt {
        operation: prepared.operation().clone(),
        capture_sequence: prepared.sequence(),
        panel_digest: prepared.digest().into(),
        persisted_panel_state: captured,
        workspace_revision: 8,
    };
    receipt.panel_digest = "wrong".into();
    assert!(p.on_verified_saved(&prepared, &receipt).is_err());
    assert!(p.dirty());
    receipt.panel_digest = prepared.digest().into();
    p.on_verified_saved(&prepared, &receipt).unwrap();
    assert!(!p.dirty());
    assert!(p.on_verified_saved(&prepared, &receipt).is_err());
    assert!(p.prepare_save(op(&binding, 7, "stale")).is_err());
}
#[test]
fn stale_generation_unknown_http_and_unobserved_chart_fail_closed() {
    let (mut p, a, b, binding) = ready();
    let before = stored_candidates(&a).into_iter().next().unwrap();
    let draft = StoredDraft::review(&a, &before, None).unwrap();
    let intent = p.stage_stored(1, &a, draft).unwrap();
    let action = p.confirm_dispatch(&intent, &a, None).unwrap();
    assert!(
        p.acknowledge(&intent, &action, Err("HTTP lost"), None)
            .is_err()
    );
    assert!(matches!(p.settle(), Settle::Blocked(_)));
    p.disconnected("a", 1).unwrap();
    p.open("a", 2).unwrap();
    assert!(p.observe("a", 1, &a).is_err());
    p.observe("a", 2, &a).unwrap();
    assert!(p.prepare_save(op(&binding, 7, "fail")).is_err());
    assert!(p.dirty());
    let (mut q, _, _, binding) = ready();
    let prep = q.prepare_save(op(&binding, 7, "read")).unwrap();
    q.open("b", 2).unwrap();
    assert!(q.capture(&prep).is_err());
    assert!(q.prepare_save(op(&binding, 7, "next")).is_err());
    q.observe("b", 2, &b).unwrap();
    let prep = q.prepare_save(op(&binding, 7, "next")).unwrap();
    q.cancel_save(&prep).unwrap();
    assert!(q.capture(&prep).is_err());
    assert!(!q.dirty());
}
