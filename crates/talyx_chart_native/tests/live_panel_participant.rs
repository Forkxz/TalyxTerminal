//! Explicit opt-in actual original Host/Chart integration, disposable fixture.
//! This exercises real revision-guarded drawing commit and shared participant
//! settle/capture, never production workspace save or a forged Host receipt.
use serde_json::json;
use std::{
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    controls::{Controls, Response},
    drawing_commit::{
        Draft, DrawingOutcome, DrawingReview, SentDrawing, StoredDraft, stored_candidates,
    },
    feed::Feed,
    panel_participant::{
        ChartPanelParticipant, PanelBinding, PanelState, SaveOperation, Settle, WorkspaceRevision,
    },
    transport::{Event, Source, Worker, chart_url, spawn},
    wire::Message,
};
fn read_until(worker: &Worker, feed: &mut Feed, ready: impl Fn(&Feed) -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !ready(feed) {
        match worker
            .rx
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .expect("actual chart stream timeout")
        {
            Event::Data(m) => {
                if let Message::Frame(frame) = *m {
                    feed.apply(frame).unwrap()
                } else {
                    panic!("wrong stream message")
                };
            }
            Event::Error(e) => panic!("actual stream: {e}"),
            Event::Finished => panic!("actual stream ended"),
            _ => {}
        }
    }
}
fn wait_reply(controls: &mut Controls) -> Response {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(r) = controls.poll() {
            return r;
        }
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "Run disposable original Host fixture script"]
fn actual_panel_participant_settles_original_two_chart_inventory() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").as_deref(),
        Ok("yes")
    );
    let origin = std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap();
    let workspace = std::env::var("TALYX_NATIVE_TEST_WORKSPACE").unwrap();
    let a = std::env::var("TALYX_NATIVE_TEST_CHART").unwrap();
    let b = std::env::var("TALYX_NATIVE_TEST_PEER").unwrap();
    let session = std::env::var("TALYX_WINDOW_SESSION").unwrap();
    let wa = spawn(Source::Live(
        chart_url(&origin, &workspace, &a, &session).unwrap(),
    ));
    let wb = spawn(Source::Live(
        chart_url(&origin, &workspace, &b, &session).unwrap(),
    ));
    let mut fa = Feed::default();
    let mut fb = Feed::default();
    read_until(&wa, &mut fa, |f| {
        f.revision == Some(2) && f.presentation_current() && f.complete_window()
    });
    read_until(&wb, &mut fb, |f| {
        f.revision == Some(1) && f.presentation_current() && f.complete_window()
    });
    let binding = PanelBinding {
        workspace_id: workspace.clone(),
        panel_id: "fixture-panel".into(),
        host_boot: "fixture-original-host".into(),
        presentation: "fixture-scope".into(),
        module_generation: "fixture-chart".into(),
        owner_generation: "fixture-owner".into(),
    };
    let state=PanelState::parse(json!({"version":1,"layout":{"charts":[a,b],"active":a,"arrangement":"2","opaque":{"fixture":true}},"revisions":{(&a):2,(&b):1},"opaqueTop":["keep",3]})).unwrap();
    let exact_hash = std::env::var("TALYX_NATIVE_TEST_SNAPSHOT_REVISION").unwrap();
    let revision = WorkspaceRevision::parse(Some(&exact_hash)).unwrap();
    let mut p =
        ChartPanelParticipant::new(binding.clone(), state.clone(), revision.clone()).unwrap();
    assert_eq!(p.workspace_revision().as_str(), Some(exact_hash.as_str()));
    p.open(&a, 1).unwrap();
    p.open(&b, 1).unwrap();
    p.observe(&a, 1, &fa).unwrap();
    assert!(matches!(p.settle(), Settle::Waiting(_)));
    p.observe(&b, 1, &fb).unwrap();
    assert_eq!(p.settle(), Settle::Ready);
    let before = stored_candidates(&fa)
        .into_iter()
        .find(|d| d["id"] == "native-contract-fixture")
        .unwrap();
    let points = json!([{"time":60002,"price":10.25},{"time":120030,"price":13.0}]);
    let review = StoredDraft::review(&fa, &before, Some(points.clone())).unwrap();
    let intent = p.stage_stored(1, &fa, review).unwrap();
    {
        let view = p.editor_view(&a, 1, &fa).unwrap();
        assert!(view.ready && !view.pending.as_ref().unwrap().sent);
        assert_eq!(view.pending.unwrap().intent, &intent);
    }
    let action = p.confirm_dispatch(&intent, &fa, None).unwrap();
    {
        let view = p.editor_view(&a, 1, &fa).unwrap();
        assert!(!view.ready && view.pending.unwrap().sent);
    }
    let mut controls = Controls::new(&origin, &workspace, &a, &session).unwrap();
    assert!(controls.send(action.clone()));
    assert!(!controls.send(action.clone()));
    assert!(matches!(p.settle(), Settle::Waiting(_)));
    let op = SaveOperation {
        id: "fixture-capture-only".into(),
        binding,
        expected_workspace_revision: revision,
    };
    assert!(p.prepare_save(op.clone()).is_err());
    let r = wait_reply(&mut controls);
    assert_eq!(r.action, action);
    assert_eq!(r.http_status, Some(200));
    p.acknowledge(
        &intent,
        &r.action,
        r.result.as_ref().map_err(String::as_str),
        r.http_status,
    )
    .unwrap();
    assert!(matches!(p.settle(), Settle::Waiting(_)));
    read_until(&wa, &mut fa, |f| {
        f.revision == Some(3) && f.presentation_current()
    });
    p.observe(&a, 1, &fa).unwrap();
    assert_eq!(p.settle(), Settle::Ready);
    {
        let view = p.editor_view(&a, 1, &fa).unwrap();
        assert!(view.ready && view.pending.is_none() && view.failure.is_none());
        let result = view.completed.unwrap();
        assert_eq!(&result.intent, &intent);
        assert_eq!(result.outcome, DrawingOutcome::Confirmed);
    }
    assert!(p.dirty());
    let capture = p.prepare_save(op).unwrap();
    let current = p.capture(&capture).unwrap();
    assert_eq!(current.value()["revisions"], json!({(&a):3,(&b):1}));
    assert_eq!(current.value()["layout"], state.value()["layout"]);
    assert_eq!(current.value()["opaqueTop"], state.value()["opaqueTop"]);
    p.cancel_save(&capture).unwrap();
    assert!(p.dirty()); // no Host snapshot commit, no onSaved operation
    assert!(p.capture(&capture).is_err());
    assert_eq!(p.saved_state(), &state);
    assert_eq!(p.workspace_revision().as_str(), Some(exact_hash.as_str()));
    println!(
        "PASS original Host real drawing commit, complete two-chart capture with opaque layout, cancel retains dirty and no save"
    );
    // Standalone uses the SAME public sent-drawing reconciler. Read the actual
    // authoritative drawing first and deliberately postpone consuming HTTP.
    let mut record: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/native_drawing.json")).unwrap();
    record["id"] = json!("native-shared-ack-fixture");
    let review = DrawingReview::Add(Draft {
        local_id: 1,
        chart_id: a.clone(),
        group: fa.drawing_group.clone().unwrap(),
        base_revision: 3,
        record_id: "native-shared-ack-fixture".into(),
        record,
    });
    let mut sent = SentDrawing::new(review.clone());
    let action = review.action();
    assert!(controls.send(action.clone()));
    assert!(!controls.send(action.clone()));
    read_until(&wa, &mut fa, |f| {
        f.revision == Some(4) && f.presentation_current()
    });
    assert_eq!(sent.reconcile(&fa), DrawingOutcome::WaitingHttp);
    let r = wait_reply(&mut controls);
    assert_eq!(r.http_status, Some(200));
    assert_eq!(r.action, action);
    assert!(sent.acknowledge(
        &r.action,
        r.result.as_ref().map_err(String::as_str),
        r.http_status
    ));
    assert_eq!(sent.reconcile(&fa), DrawingOutcome::Confirmed);
    assert!(!sent.acknowledge(
        &r.action,
        r.result.as_ref().map_err(String::as_str),
        r.http_status
    ));
    println!(
        "PASS shared actual original Host drawing add; stream-before-HTTP consumption, exact canonical drawing and revision; no save"
    );
}
