use serde_json::{Value, json};
use talyx_chart_native::{
    controls::Action,
    drawing_commit::{StoredDraft, stored_candidates},
    feed::Feed,
    panel_participant::{
        ChartPanelParticipant, PanelBinding, PanelState, SaveOperation, Settle,
        VerifiedCommitReceipt, WorkspaceRevision,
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
fn workspace_revision(n: u64) -> WorkspaceRevision {
    WorkspaceRevision::parse(Some(&format!("{n:064x}"))).unwrap()
}
fn op(binding: &PanelBinding, expected: u64, id: &str) -> SaveOperation {
    SaveOperation {
        id: id.into(),
        binding: binding.clone(),
        expected_workspace_revision: workspace_revision(expected),
    }
}
fn ready() -> (ChartPanelParticipant, Feed, Feed, PanelBinding) {
    let binding = scope();
    let a = make_feed("a", 2, original());
    let b = make_feed("b", 1, original());
    let mut p =
        ChartPanelParticipant::new(binding.clone(), panel("a", "b", 2), workspace_revision(7))
            .unwrap();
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
    let mut p =
        ChartPanelParticipant::new(binding.clone(), panel("a", "b", 2), workspace_revision(7))
            .unwrap();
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
    {
        use talyx_chart_native::drawing_commit::DrawingOutcome;
        let view = p.editor_view("a", 1, &next).unwrap();
        assert!(view.current && view.ready && view.local_uncommitted);
        assert!(view.pending.is_none() && view.failure.is_none());
        let completed = view.completed.unwrap();
        assert_eq!(completed.outcome, DrawingOutcome::Confirmed);
        assert_eq!(&completed.intent, &intent);
        assert!(view.sent_stored.contains(&review.key()));
    }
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
        workspace_revision: workspace_revision(8),
    };
    receipt.panel_digest = "wrong".into();
    assert!(p.on_verified_saved(&prepared, &receipt).is_err());
    assert!(p.dirty());
    receipt.panel_digest = prepared.digest().into();
    receipt.workspace_revision = workspace_revision(7);
    assert!(p.on_verified_saved(&prepared, &receipt).is_err()); // dirty panel cannot keep same content hash
    receipt.workspace_revision = WorkspaceRevision::parse(None).unwrap();
    assert!(p.on_verified_saved(&prepared, &receipt).is_err()); // actual save cannot result in unsaved scope
    receipt.workspace_revision = workspace_revision(8);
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

#[test]
fn shared_drawing_ack_exact_record_confirmation_and_unknown_outcome() {
    use talyx_chart_native::drawing_commit::{Draft, DrawingOutcome, DrawingReview, SentDrawing};
    let before = original();
    let a = make_feed("a", 2, before.clone());
    let mut points = before["points"].clone();
    points[0]["price"] = json!(42.0);
    let edit = StoredDraft::review(&a, &before, Some(points.clone())).unwrap();
    let review = DrawingReview::Stored(edit);
    let action = review.action();
    let mut changed = before.clone();
    changed["points"] = points;
    let next = make_feed("a", 3, changed.clone());
    let ack = json!({"chartId":"a","revision":3,"drawingGroup":"golden","document":{"id":"a","drawings":{"golden":[changed]}},"syncedCharts":[]});
    let mut sent = SentDrawing::new(review.clone());
    assert_eq!(sent.reconcile(&next), DrawingOutcome::WaitingHttp);
    assert!(!sent.acknowledge(&Action::JumpLatest, Ok(&ack), Some(200)));
    assert!(sent.acknowledge(&action, Ok(&ack), Some(200)));
    assert_eq!(sent.reconcile(&a), DrawingOutcome::AwaitingAuthoritative);
    assert_eq!(sent.reconcile(&next), DrawingOutcome::Confirmed);
    assert!(!sent.acknowledge(&action, Ok(&ack), Some(200)));
    let mut lost = SentDrawing::new(review.clone());
    assert!(lost.acknowledge(&action, Err("lost"), Some(200)));
    assert_eq!(lost.reconcile(&next), DrawingOutcome::OutcomeUnknown);
    let mut bad = SentDrawing::new(review.clone());
    let mut wrong = ack.clone();
    wrong["document"]["drawings"]["golden"][0]["points"][0]["price"] = json!(90.0);
    assert!(bad.acknowledge(&action, Ok(&wrong), Some(200)));
    assert_eq!(bad.reconcile(&next), DrawingOutcome::OutcomeUnknown);
    let mut rejected = SentDrawing::new(review);
    assert!(rejected.acknowledge(&action, Err("stale"), Some(409)));
    assert_eq!(rejected.reconcile(&next), DrawingOutcome::Rejected(409));

    let mut added = original();
    added["id"] = json!("new-local");
    let add = DrawingReview::Add(Draft {
        local_id: 7,
        chart_id: "a".into(),
        group: "golden".into(),
        base_revision: 2,
        record_id: "new-local".into(),
        record: added.clone(),
    });
    let mut canonical = added.clone();
    canonical["name"] = json!(""); // original model may add defaults
    let ack = json!({"chartId":"a","revision":3,"drawingGroup":"golden","document":{"id":"a","drawings":{"golden":[before,canonical]}},"syncedCharts":[]});
    let mut valid = SentDrawing::new(add.clone());
    assert!(valid.acknowledge(&add.action(), Ok(&ack), Some(200)));
    let mut f = next.clone();
    f.document.as_mut().unwrap().drawings["golden"] = ack["document"]["drawings"]["golden"].clone();
    assert_eq!(valid.reconcile(&f), DrawingOutcome::Confirmed);
    let mut wrong = ack.clone();
    wrong["document"]["drawings"]["golden"][1]["points"][0]["price"] = json!(900.0);
    let mut bad = SentDrawing::new(add.clone());
    assert!(bad.acknowledge(&add.action(), Ok(&wrong), Some(200)));
    assert_eq!(bad.reconcile(&f), DrawingOutcome::OutcomeUnknown);
    f.revision = Some(4);
    assert_eq!(valid.reconcile(&f), DrawingOutcome::RecordDiffers);
}

#[test]
fn workspace_revision_is_exact_hash_or_unsaved_not_numeric() {
    let hash = "db1f98a8e23324ccfb3fd974b504353a480048b414d44e08ccc314b3c105f8ce";
    let rev = WorkspaceRevision::parse(Some(hash)).unwrap();
    assert_eq!(rev.as_str(), Some(hash));
    for invalid in [
        "7",
        "",
        &hash[..63],
        "DB1f98a8e23324ccfb3fd974b504353a480048b414d44e08ccc314b3c105f8ce",
        "zb1f98a8e23324ccfb3fd974b504353a480048b414d44e08ccc314b3c105f8ce",
    ] {
        assert!(WorkspaceRevision::parse(Some(invalid)).is_err());
    }
    assert_ne!(rev, WorkspaceRevision::parse(None).unwrap());
    let (mut p, _, _, binding) = ready();
    let prepared = p.prepare_save(op(&binding, 7, "unchanged")).unwrap();
    let receipt = VerifiedCommitReceipt {
        operation: prepared.operation().clone(),
        capture_sequence: prepared.sequence(),
        panel_digest: prepared.digest().into(),
        persisted_panel_state: prepared.state().value().clone(),
        workspace_revision: workspace_revision(7),
    };
    p.on_verified_saved(&prepared, &receipt).unwrap(); // unchanged snapshot legitimately retains hash
    assert_eq!(p.workspace_revision(), &workspace_revision(7));
}

#[test]
fn shared_drawing_ui_emits_only_exact_typed_review_and_confirm_and_observer_never_dispatches() {
    use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Shape};
    use std::collections::BTreeSet;
    use talyx_chart_native::{
        drawing_commit::DrawingReview,
        drawing_editor_ui::{
            DrawingEditorUi, EditorContext, EditorEvent, EditorMode, StoredEditor,
        },
        scene::ChartScene,
    };
    fn locate(s: &Shape, label: &str) -> Option<Pos2> {
        match s {
            Shape::Text(t) if t.galley.text() == label => {
                Some(Rect::from_min_size(t.pos, t.galley.size()).center())
            }
            Shape::Vec(v) => v.iter().find_map(|s| locate(s, label)),
            _ => None,
        }
    }
    fn frame(
        gui: &egui::Context,
        editor: &mut DrawingEditorUi,
        ctx: &EditorContext<'_>,
        events: Vec<Event>,
    ) -> (egui::FullOutput, Option<EditorEvent>) {
        let mut event = None;
        let out = gui.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1180., 760.))),
                events,
                ..Default::default()
            },
            |ui| {
                assert!(editor.show_add(ui, ctx).is_none());
                event = editor.show_stored(ui, ctx);
            },
        );
        (out, event)
    }
    fn button(out: &egui::FullOutput, label: &str) -> Pos2 {
        out.shapes
            .iter()
            .find_map(|s| locate(&s.shape, label))
            .unwrap_or_else(|| panic!("missing actual painted {label}"))
    }
    fn click(
        gui: &egui::Context,
        editor: &mut DrawingEditorUi,
        ctx: &EditorContext<'_>,
        pos: Pos2,
    ) -> Option<EditorEvent> {
        let (_, down) = frame(
            gui,
            editor,
            ctx,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(down.is_none());
        frame(
            gui,
            editor,
            ctx,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        )
        .1
    }
    let feed = make_feed("editor-chart", 2, original());
    let original_records = feed.document.as_ref().unwrap().drawings.clone();
    let record = stored_candidates(&feed).into_iter().next().unwrap();
    let scene = ChartScene::new();
    let gui = egui::Context::default();
    let (sent_drawings, sent_stored) = (BTreeSet::new(), BTreeSet::new());
    let mut editor = DrawingEditorUi::default();
    editor.enable_stored_edit = true;
    editor.stored_editor = StoredEditor::new(&feed, record.clone());
    let mut ctx = EditorContext {
        chart: &scene.chart,
        feed: &feed,
        mode: EditorMode::Editable,
        ready: true,
        busy: false,
        reviewed_add: None,
        reviewed_stored: None,
        sent_drawings: &sent_drawings,
        sent_stored: &sent_stored,
    };
    let (paint, _) = frame(&gui, &mut editor, &ctx, vec![]);
    let pos = button(&paint, "Review removal");
    let Some(EditorEvent::Review(DrawingReview::Stored(review))) =
        click(&gui, &mut editor, &ctx, pos)
    else {
        panic!("typed review event")
    };
    assert_eq!(review, StoredDraft::review(&feed, &record, None).unwrap());
    let stage = (review.clone(), false);
    ctx.reviewed_stored = Some((&stage.0, stage.1)); // only the owner returns its staged review
    let (paint, _) = frame(&gui, &mut editor, &ctx, vec![]);
    let pos = button(&paint, "Confirm Remove");
    let Some(EditorEvent::Confirm(DrawingReview::Stored(confirmed))) =
        click(&gui, &mut editor, &ctx, pos)
    else {
        panic!("typed confirm event")
    };
    assert_eq!(confirmed, review);
    assert_eq!(feed.document.as_ref().unwrap().drawings, original_records);
    let mut stale = feed.clone();
    stale.revision = Some(3);
    ctx.feed = &stale;
    let (paint, _) = frame(&gui, &mut editor, &ctx, vec![]);
    assert!(click(&gui, &mut editor, &ctx, button(&paint, "Confirm Remove")).is_none());
    ctx.feed = &feed;
    ctx.mode = EditorMode::ReadOnly;
    ctx.reviewed_stored = None;
    let (paint, _) = frame(&gui, &mut editor, &ctx, vec![]);
    assert!(!editor.enable_stored_edit && editor.stored_editor.is_none()); // authority change invalidates local selections
    assert!(
        click(
            &gui,
            &mut editor,
            &ctx,
            button(&paint, "Show stored drawings")
        )
        .is_none()
    );
    editor.stored_editor = StoredEditor::new(&feed, record);
    let (paint, _) = frame(&gui, &mut editor, &ctx, vec![]);
    let _ = button(&paint, "Read-only observer: Host actions disabled");
    assert!(click(&gui, &mut editor, &ctx, button(&paint, "Review removal")).is_none());
    ctx.reviewed_stored = Some((&stage.0, stage.1)); // stale/foreign review view still cannot make observer confirm
    let (paint, event) = frame(&gui, &mut editor, &ctx, vec![]);
    assert!(event.is_none());
    assert!(
        paint
            .shapes
            .iter()
            .all(|s| locate(&s.shape, "Confirm Remove").is_none())
    );
    assert_eq!(feed.document.as_ref().unwrap().drawings, original_records);
}

#[test]
fn mounted_view_borrows_the_one_ledger_and_stop_tracking_preserves_unresolved_failure() {
    use talyx_chart_native::{
        drawing_commit::{DrawingOutcome, DrawingReview},
        drawing_editor_ui::{EditorContext, EditorMode},
        scene::ChartScene,
    };
    let (mut p, a, b, binding) = ready();
    let scene = ChartScene::new();
    let record = stored_candidates(&a).into_iter().next().unwrap();
    let review = StoredDraft::review(&a, &record, None).unwrap();
    assert!(p.editor_view("a", 2, &a).is_err());
    assert!(!p.editor_view("a", 1, &b).unwrap().current);
    {
        let view = p.editor_view("a", 1, &a).unwrap();
        assert!(view.current && view.ready && view.pending.is_none() && view.completed.is_none());
        let context =
            EditorContext::from_slot(&scene.chart, EditorMode::ReadOnly, true, false, &view);
        assert!(!context.ready);
        assert!(std::ptr::eq(context.feed, &a));
        let context =
            EditorContext::from_slot(&scene.chart, EditorMode::Editable, false, false, &view);
        assert!(!context.ready);
    }
    let cancelled = p.stage_stored(1, &a, review.clone()).unwrap();
    assert!(p.stop_tracking(&cancelled).is_err());
    {
        let view = p.editor_view("a", 1, &a).unwrap();
        let pending = view.pending.as_ref().unwrap();
        assert_eq!(pending.intent, &cancelled);
        assert!(!pending.sent && view.ready && view.sent_stored.is_empty());
        let context =
            EditorContext::from_slot(&scene.chart, EditorMode::Editable, true, false, &view);
        assert!(context.ready);
        match pending.intent.review() {
            DrawingReview::Stored(d) => {
                assert!(std::ptr::eq(context.reviewed_stored.unwrap().0, d))
            }
            _ => panic!("wrong type"),
        }
    }
    p.cancel_review(&cancelled).unwrap();
    let intent = p.stage_stored(1, &a, review.clone()).unwrap();
    assert_ne!(intent.sequence(), cancelled.sequence());
    assert!(p.stop_tracking(&cancelled).is_err());
    let action = p.confirm_dispatch(&intent, &a, None).unwrap();
    {
        let view = p.editor_view("a", 1, &a).unwrap();
        assert!(view.current && !view.ready && view.pending.as_ref().unwrap().sent);
        assert!(view.sent_stored.contains(&review.key()));
        let context =
            EditorContext::from_slot(&scene.chart, EditorMode::Editable, true, false, &view);
        assert!(!context.ready && context.reviewed_stored.unwrap().1);
    }
    assert!(p.cancel_review(&intent).is_err());
    p.stop_tracking(&intent).unwrap();
    assert!(p.stop_tracking(&intent).is_err());
    {
        let view = p.editor_view("a", 1, &a).unwrap();
        assert!(view.current && !view.ready && view.pending.is_none());
        assert!(view.failure.unwrap().contains("unknown"));
        let c = view.completed.unwrap();
        assert_eq!(&c.intent, &intent);
        assert_eq!(c.outcome, DrawingOutcome::OutcomeUnknown);
        assert!(view.sent_stored.contains(&review.key()));
    }
    let returned = json!({"chartId":"a","revision":3,"drawingGroup":"golden","document":{"id":"a","drawings":{"golden":[]}},"syncedCharts":[]});
    assert!(
        p.acknowledge(&intent, &action, Ok(&returned), Some(200))
            .is_err()
    );
    let mut advanced = a.clone();
    advanced.revision = Some(3);
    advanced.document.as_mut().unwrap().drawings["golden"] = json!([]);
    p.observe("a", 1, &advanced).unwrap();
    p.open("a", 2).unwrap();
    p.observe("a", 2, &advanced).unwrap();
    let view = p.editor_view("a", 2, &advanced).unwrap();
    assert!(view.current && !view.ready && view.pending.is_none());
    assert_eq!(view.completed.unwrap().intent.epoch(), 1);
    assert!(view.sent_stored.contains(&review.key()));
    assert!(p.editor_view("a", 1, &advanced).is_err());
    assert!(p.prepare_save(op(&binding, 7, "blocked")).is_err());
    let other = p.editor_view("b", 1, &b).unwrap();
    assert!(other.ready && other.sent_stored.is_empty() && other.completed.is_none());
}

#[test]
fn mounted_add_uses_exact_sent_id_and_shared_local_retirement_only_after_confirmation() {
    use egui_charts::{
        drawings::{Drawing, DrawingToolType},
        model::BarData,
        widget::Chart,
    };
    use talyx_chart_native::{
        adapter::render_bar,
        drawing_commit::{Draft, DrawingOutcome, eligible},
    };
    let (mut p, a, _, _) = ready();
    let first = a.bars().next().unwrap();
    let mut chart = Chart::new(BarData::from_bars(
        a.bars().filter_map(render_bar).collect(),
    ));
    let local = chart
        .create_drawing(
            Drawing::new(0, DrawingToolType::HorizontalLine),
            &[(
                chrono::DateTime::from_timestamp_millis(first.time).unwrap(),
                first.close,
            )],
        )
        .unwrap();
    let draft = Draft::review(&chart, &a, local).unwrap();
    p.local_uncommitted("a", 1, true).unwrap();
    let intent = p.stage_add(1, &chart, &a, draft.clone()).unwrap();
    let action = p.confirm_dispatch(&intent, &a, Some(&chart)).unwrap();
    let mut next = a.clone();
    next.revision = Some(3);
    next.document.as_mut().unwrap().drawings["golden"]
        .as_array_mut()
        .unwrap()
        .push(draft.record.clone());
    p.observe("a", 1, &next).unwrap(); // stream first: preserve local draft
    {
        let view = p.editor_view("a", 1, &next).unwrap();
        assert!(view.pending.as_ref().unwrap().sent && view.sent_drawings.contains(&local));
        assert!(view.completed.is_none());
        assert!(!view.retire_confirmed_local(&mut chart) && eligible(&chart, local));
    }
    let reply = json!({"chartId":"a","revision":3,"drawingGroup":"golden","document":{"id":"a","drawings":next.document.as_ref().unwrap().drawings},"syncedCharts":[]});
    p.acknowledge(&intent, &action, Ok(&reply), Some(200))
        .unwrap();
    p.observe("a", 1, &next).unwrap();
    let view = p.editor_view("a", 1, &next).unwrap();
    assert_eq!(view.completed.unwrap().outcome, DrawingOutcome::Confirmed);
    assert!(view.local_uncommitted && view.sent_drawings.contains(&local));
    // Exact geometry has not been retired by the tracker. If edited, retain it.
    let width = chart
        .drawings()
        .drawings
        .iter()
        .find(|d| d.id == local)
        .unwrap()
        .stroke_width;
    chart
        .drawings_mut()
        .edit_drawing(local, |d| d.stroke_width = width + 1.)
        .unwrap();
    assert!(!view.retire_confirmed_local(&mut chart) && eligible(&chart, local));
    chart
        .drawings_mut()
        .edit_drawing(local, |d| d.stroke_width = width)
        .unwrap();
    // A new review ID at next revision cannot replay the already-dispatched local drawing.
    let replay = Draft::review(&chart, &next, local).unwrap();
    assert!(p.stage_add(1, &chart, &next, replay).is_err());
    // Rebind to current view after the rejected attempt and remove only this exact local geometry.
    let view = p.editor_view("a", 1, &next).unwrap();
    assert!(view.retire_confirmed_local(&mut chart));
    assert!(!eligible(&chart, local));
    assert!(!view.retire_confirmed_local(&mut chart));
    p.local_uncommitted("a", 1, false).unwrap();
    assert_eq!(p.settle(), Settle::Ready);
}
