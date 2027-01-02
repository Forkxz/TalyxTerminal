use serde_json::{Value, json};
use talyx_agent_native::*;

fn scope() -> Scope {
    Scope {
        workspace_id: "workspace".into(),
        panel_id: "agent-panel".into(),
        generation: 1,
    }
}
fn conv(key: &str) -> Value {
    json!({"id":key,"workspaceId":"workspace","title":key,
    "activity":{"running":false,"waitingApproval":false},"modelId":"model"})
}
fn snapshot(key: &str, watermark: u64) -> Value {
    json!({"conversation":conv(key),"cards":[],"turns":[],"watermark":watermark,"nextBefore":null})
}
fn feed(c: &mut AgentController, r: &Request, value: Value) -> Result<(), String> {
    c.accept(Response {
        id: r.id,
        scope: r.scope.clone(),
        result: Ok(value),
    })
}
fn find(reqs: &[Request], op: &str) -> Request {
    reqs.iter().find(|r| r.operation == op).expect(op).clone()
}
fn start() -> AgentController {
    let state: PanelState = serde_json::from_value(
        json!({"mode":"chats","objectId":"old-ancestor","futureKey":{"opaque":7}}),
    )
    .unwrap();
    let mut c = AgentController::new(scope(), state).unwrap();
    let initial = c.take_requests();
    feed(&mut c, &find(&initial, "read"), json!({"models":[]})).unwrap();
    feed(
        &mut c,
        &find(&initial, "list"),
        json!({"items":[conv("actual"),conv("other")],"nextOffset":null}),
    )
    .unwrap();
    assert_eq!(
        find(&initial, "restore_selection").value,
        json!({"conversationId":"old-ancestor"})
    );
    feed(
        &mut c,
        &find(&initial, "restore_selection"),
        json!("actual"),
    )
    .unwrap();
    let r = c.take_requests();
    feed(&mut c, &find(&r, "presence"), Value::Null).unwrap();
    feed(&mut c, &find(&r, "read"), snapshot("actual", 5)).unwrap();
    let q = find(&c.take_requests(), "events");
    feed(&mut c, &q, json!({"items":[],"nextAfter":null})).unwrap();
    assert_eq!(c.capture_state().conversation_id.as_deref(), Some("actual"));
    c
}
#[test]
fn restore_legacy_state_and_scoped_responses() {
    let mut c = start();
    assert_eq!(c.capture_state().extra["futureKey"], json!({"opaque":7}));
    assert!(c.select_conversation("other"));
    let requests = c.take_requests();
    let read = find(&requests, "read");
    let mut foreign = read.scope.clone();
    foreign.generation += 1;
    assert!(
        c.accept(Response {
            id: read.id,
            scope: foreign,
            result: Ok(snapshot("other", 6))
        })
        .is_err()
    );
    assert!(c.snapshot.is_none());
    assert!(feed(&mut c, &read, snapshot("actual", 6)).is_err());
    assert!(c.snapshot.is_none());
    assert!(feed(&mut c, &read, snapshot("other", 6)).is_err()); // exact one result
}
#[test]
fn event_pages_and_rewind_no_optimistic_update() {
    let mut c = start();
    c.notify(
        &scope(),
        Event::ConversationChanged {
            workspace_id: "workspace".into(),
            conversation_id: "actual".into(),
        },
    );
    let reqs = c.take_requests();
    let events = find(&reqs, "events");
    assert_eq!(events.value["after"], 5);
    let card = json!({"id":"answer","type":"answer","role":"assistant","text":"One"});
    let row = json!({"conversationId":"actual","workspaceId":"workspace","seq":7,"type":"card","turnId":"t","payload":card,"activity":{"running":true,"waitingApproval":false}});
    feed(
        &mut c,
        &events,
        json!({"items":[row.clone(),row],"nextAfter":7}),
    )
    .unwrap();
    assert_eq!(c.snapshot.as_ref().unwrap().cards.len(), 1);
    let next = find(&c.take_requests(), "events");
    assert_eq!(next.value["after"], 7);
    let rewind = json!({"conversationId":"actual","workspaceId":"workspace","seq":10,"type":"rewind","payload":{},"activity":{"running":false,"waitingApproval":false}});
    feed(&mut c, &next, json!({"items":[rewind],"nextAfter":null})).unwrap();
    assert!(c.snapshot.is_none());
    let reload = find(&c.take_requests(), "read");
    feed(&mut c, &reload, snapshot("actual", 10)).unwrap();
    let e = find(&c.take_requests(), "events");
    feed(&mut c, &e, json!({"items":[],"nextAfter":null})).unwrap();
    assert!(c.snapshot.as_ref().unwrap().cards.is_empty());
    assert!(c.send_text("User message", false));
    assert!(!c.send_text("duplicate", false));
    let send = find(&c.take_requests(), "send");
    assert_eq!(send.value["text"], "User message");
    assert!(c.snapshot.as_ref().unwrap().cards.is_empty());
    assert!(
        c.accept(Response {
            id: send.id,
            scope: scope(),
            result: Err(json!({"code":"permission_denied","message":"Denied"}))
        })
        .is_err()
    );
    assert!(c.snapshot.as_ref().unwrap().cards.is_empty());
}
#[test]
fn approval_requires_authoritative_card_and_version() {
    let mut c = start();
    assert!(!c.decide("unknown", 1, true));
    c.refresh_current();
    let req = find(&c.take_requests(), "events");
    let a = json!({"id":"approval","type":"approval","state":"waiting","version":3,"conversationId":"actual","action":"write_file","input":{"path":"fixture"}});
    feed(&mut c,&req,json!({"items":[{"conversationId":"actual","workspaceId":"workspace","seq":6,"type":"card","turnId":"t","payload":a,"activity":{"running":true,"waitingApproval":true}}],"nextAfter":null})).unwrap();
    assert!(!c.decide("approval", 2, true));
    assert!(c.decide("approval", 3, false));
    let cmd = find(&c.take_requests(), "decide");
    assert_eq!(
        cmd.value,
        json!({"approvalId":"approval","version":3,"decision":"deny","reason":""})
    );
    assert!(!c.decide("approval", 3, true));
    assert_eq!(c.snapshot.as_ref().unwrap().cards[0]["state"], "waiting");
}
#[test]
fn egui_panel_mount_and_draw_actual_controller() {
    let mut c = start();
    let mut pane = AgentPane::new();
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1100., 700.),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| pane.show(ui, &mut c));
    assert!(out.shapes.len() > 15);
    out.textures_delta.clear();
    assert!(c.take_requests().is_empty()); // rendering has no side-effect
}

#[test]
fn bot_commands_use_authoritative_targets_and_original_partial_send_receipt() {
    let state = serde_json::from_value(json!({"mode":"bots","botLineId":"bot"})).unwrap();
    let mut c = AgentController::new(scope(), state).unwrap();
    let initial = c.take_requests();
    feed(&mut c, &find(&initial, "read"), json!({"models":[]})).unwrap();
    let bots = json!({"bots":[{"id":"bot","name":"Fixture","routines":[{"id":"r1","active":false}]},
        {"id":"other","name":"Other","routines":[]}],"groups":[],"sections":[]});
    feed(&mut c, &find(&initial, "list"), bots.clone()).unwrap();
    let r = find(&c.take_requests(), "read");
    let mut bot_snapshot = snapshot("bot-conversation", 3);
    bot_snapshot["cards"] = json!([{"id":"approval","type":"approval","version":2,"state":"waiting",
        "conversationId":"bot-conversation","action":"fixture"}]);
    let thread =
        json!({"id":"bot","blocks":[{"id":"block","snapshot":bot_snapshot}],"running":false});
    feed(&mut c, &r, thread.clone()).unwrap();
    assert!(!c.toggle_bot_routine("foreign", true));
    assert!(!c.create_group(&["bot".into(), "bot".into()]));
    assert!(!c.bot_decide("approval", 1, true));
    assert!(c.bot_decide("approval", 2, false));
    let decision = find(&c.take_requests(), "decide");
    assert_eq!(decision.route, Route::Conversation);
    assert_eq!(
        decision.value,
        json!({"approvalId":"approval","version":2,"decision":"deny","reason":""})
    );
    feed(&mut c, &decision, Value::Null).unwrap();
    let refreshed = find(&c.take_requests(), "list");
    feed(&mut c, &refreshed, bots.clone()).unwrap();
    let rethread = find(&c.take_requests(), "read");
    feed(&mut c, &rethread, thread.clone()).unwrap();
    assert!(c.send_bot_text("A group message", false));
    assert!(!c.send_bot_text("No implicit resubmit", false));
    let send = find(&c.take_requests(), "send");
    assert_eq!(send.route, Route::Bots);
    assert_eq!(send.value["id"], "bot");
    feed(
        &mut c,
        &send,
        json!({"skipped":[{"botId":"other","name":"Other","reason":"No model"}]}),
    )
    .unwrap();
    assert_eq!(c.skipped_bot_recipients.len(), 1);
    assert_eq!(
        c.take_sent_bot_text(),
        Some(("bot".into(), "A group message".into()))
    );
    assert_eq!(c.bot_thread.as_ref().unwrap(), &thread); // no optimistic message
}

#[test]
fn chat_files_require_authoritative_choices_and_refusal_retains_draft_attachments() {
    let mut c = start();
    assert!(!c.attach_file_choice("/workspace/not-authorized"));
    assert!(c.find_files("note"));
    let find_files = find(&c.take_requests(), "find_files");
    feed(
        &mut c,
        &find_files,
        json!([{"path":"/workspace/note.txt","place":"workspace"}]),
    )
    .unwrap();
    assert!(!c.attach_file_choice("/etc/shadow")); // no local access or fabricated choice
    assert!(c.attach_file_choice("/workspace/note.txt"));
    let attach = find(&c.take_requests(), "attach_paths");
    assert_eq!(attach.value["paths"], json!(["/workspace/note.txt"]));
    feed(&mut c, &attach, json!(["attachment-1"])).unwrap();
    assert_eq!(c.current_attachments()[0].id, "attachment-1");
    assert!(c.send_text("", false)); // original attachment-only message
    let send = find(&c.take_requests(), "send");
    assert_eq!(send.value["text"], "Attached note.txt");
    assert_eq!(send.value["attachments"], json!(["attachment-1"]));
    assert!(
        c.accept(Response {
            id: send.id,
            scope: scope(),
            result: Err(json!({"code":"model_missing","message":"No model"}))
        })
        .is_err()
    );
    assert_eq!(c.current_attachments()[0].id, "attachment-1");
    assert!(c.remove_attachment("attachment-1"));
    let remove = find(&c.take_requests(), "remove_attachment");
    feed(&mut c, &remove, Value::Null).unwrap();
    assert!(c.current_attachments().is_empty());
}

#[test]
fn child_thread_only_accepts_current_owner_and_monotonic_pages() {
    let mut c = start();
    c.refresh_current();
    let event = find(&c.take_requests(), "events");
    let owner = json!({"id":"child-a","type":"child_run","workspaceId":"workspace","conversationId":"actual",
        "state":"running","title":"Synthetic child","detailCursor":52});
    let row = json!({"conversationId":"actual","workspaceId":"workspace","seq":8,"type":"card","turnId":"t","payload":owner,
        "activity":{"running":true,"waitingApproval":false}});
    feed(&mut c, &event, json!({"items":[row],"nextAfter":null})).unwrap();
    assert!(!c.select_child("foreign"));
    assert!(c.select_child("child-a"));
    let first = find(&c.take_requests(), "child_read");
    assert_eq!(
        first.value,
        json!({"conversationId":"actual","childRunId":"child-a","after":0})
    );
    let mut bad = owner.clone();
    bad["workspaceId"] = json!("other");
    assert!(
        feed(
            &mut c,
            &first,
            json!({"child":bad,"items":[],"nextAfter":null})
        )
        .is_err()
    );
    assert!(c.child_thread.is_none());
    c.close_child();
    assert!(c.select_child("child-a"));
    let first = find(&c.take_requests(), "child_read");
    let mut rows:Vec<Value>=(1..=50).map(|seq|json!({"seq":seq,"card":{"id":format!("c{seq}"),"type":"thinking","childRunId":"child-a","text":"Synthetic"}})).collect();
    feed(
        &mut c,
        &first,
        json!({"child":owner,"items":rows,"nextAfter":50}),
    )
    .unwrap();
    assert_eq!(c.child_thread.as_ref().unwrap().cards.len(), 50);
    let second = find(&c.take_requests(), "child_read");
    assert_eq!(second.value["after"], 50);
    let replacement = json!({"seq":51,"card":{"id":"c1","type":"thinking","childRunId":"child-a","text":"updated"}});
    rows = vec![
        replacement,
        json!({"seq":52,"card":{"id":"c52","type":"answer","childRunId":"child-a","text":"final"}}),
    ];
    feed(
        &mut c,
        &second,
        json!({"child":owner,"items":rows,"nextAfter":null}),
    )
    .unwrap();
    assert_eq!(c.child_thread.as_ref().unwrap().cursor, 52);
    assert_eq!(c.child_thread.as_ref().unwrap().cards.len(), 51);
    assert_eq!(c.child_thread.as_ref().unwrap().cards[0]["text"], "updated");
    assert!(c.stop_child("child-a"));
    assert!(!c.stop_child("child-a"));
    let stop = find(&c.take_requests(), "child_stop");
    assert_eq!(
        stop.value,
        json!({"conversationId":"actual","childRunId":"child-a"})
    );
    // Switch away and back to same identity: stale old receipt cannot alter new epoch.
    c.close_child();
    assert!(c.select_child("child-a"));
    let new_read = find(&c.take_requests(), "child_read");
    let mut stopped = owner.clone();
    stopped["state"] = json!("cancelled");
    feed(&mut c, &stop, stopped).unwrap();
    assert!(c.child_thread.is_none());
    let bad_card = json!({"seq":1,"card":{"id":"bad","type":"thinking","childRunId":"foreign"}});
    assert!(
        feed(
            &mut c,
            &new_read,
            json!({"child":owner,"items":[bad_card],"nextAfter":null})
        )
        .is_err()
    );
    assert!(c.child_thread.is_none());
    assert!(c.select_conversation("other"));
    assert!(c.selected_child().is_none());
}

#[test]
fn rich_navigation_is_exact_card_bound_scoped_and_nonexecuting() {
    let mut c = start();
    c.refresh_current();
    let events = find(&c.take_requests(), "events");
    let reference = json!({"id":"r1","workspaceId":"workspace","kind":"source","target":{"url":"https://example.invalid/observed"},"label":"Source"});
    let answer = json!({"id":"answer","type":"answer","role":"assistant","text":"[[ref:r1]]",
        "references":[reference.clone()],"sources":[{"url":"https://example.invalid/observed"},{"url":"https://u:p@example.invalid/unsafe"}]});
    let user = json!({"id":"user","type":"answer","role":"user","text":"original","materials":[{"id":"fixture-attachment","name":"fixture.txt"}]});
    let summary = json!({"id":"summary","type":"summary","openTarget":{"module":"fixture","panelType":"fixture.panel","objectId":"synthetic"}});
    let rows:Vec<_>=[answer,user,summary].into_iter().enumerate().map(|(n,card)|json!({
        "conversationId":"actual","workspaceId":"workspace","seq":6+n,"type":"card","turnId":"t","payload":card,
        "activity":{"running":false,"waitingApproval":false}
    })).collect();
    feed(&mut c, &events, json!({"items":rows,"nextAfter":null})).unwrap();
    assert!(!c.open_reference("answer", "unknown"));
    assert!(!c.open_source("answer", "https://unobserved.invalid/"));
    assert!(!c.open_source("answer", "https://u:p@example.invalid/unsafe"));
    assert!(c.open_reference("answer", "r1"));
    let req = find(&c.take_requests(), "reference");
    assert_eq!(req.value, json!({"referenceId":"r1"}));
    let mut changed = reference.clone();
    changed["target"]["url"] = json!("https://other.invalid");
    assert!(feed(&mut c, &req, changed).is_err());
    assert!(c.take_navigation().is_empty());
    assert!(c.open_reference("answer", "r1"));
    let req = find(&c.take_requests(), "reference");
    feed(&mut c, &req, reference.clone()).unwrap();
    let nav = c.take_navigation();
    assert_eq!(nav.len(), 1);
    assert_eq!(nav[0].scope, scope());
    assert_eq!(nav[0].conversation_id, "actual");
    assert!(
        matches!(&nav[0].target,NavigationTarget::Source{url} if url=="https://example.invalid/observed")
    );
    assert!(c.open_card_target("summary", None));
    assert!(
        matches!(&c.take_navigation()[0].target,NavigationTarget::Object{module,..} if module=="fixture")
    );
    assert!(!c.open_attachment("user", "../../not-allowed"));
    assert!(c.open_attachment("user", "fixture-attachment"));
    let req = find(&c.take_requests(), "open_file");
    assert_eq!(
        req.value,
        json!({"conversationId":"actual","path":"/attachments/fixture-attachment"})
    );
    assert!(!c.rewrite_chat("answer", "not a user message", false));
    assert!(c.rewrite_chat("user", "edited", false));
    let req = find(&c.take_requests(), "rewrite");
    assert_eq!(
        req.value,
        json!({"conversationId":"actual","itemId":"user","text":"edited","undoChanges":false})
    );
    // No mutation or provider execution in reducer.
    assert_eq!(
        c.snapshot
            .as_ref()
            .unwrap()
            .cards
            .iter()
            .find(|x| x["id"] == "user")
            .unwrap()["text"],
        "original"
    );
    assert!(c.open_reference("answer", "r1"));
    let req = find(&c.take_requests(), "reference");
    assert!(c.select_conversation("other"));
    assert!(feed(&mut c, &req, reference).is_ok());
    assert!(c.take_navigation().is_empty());
}

#[test]
fn rich_markdown_parser_keeps_html_literal_and_original_block_dialect() {
    use talyx_agent_native::markdown::{Block, Inline, blocks, inlines};
    let parsed = blocks(
        "## Heading\n\n**bold** and *italic* [citation:3]\n\n- item\n- another\n\n| A | B |\n| -- | -- |\n| 1 | 2 |\n\n> quoted\n\n```text\n<script>literal</script>\n```\n\n---",
    );
    assert!(matches!(&parsed[0],Block::Heading(t) if t=="Heading"));
    assert!(
        parsed
            .iter()
            .any(|v| matches!(v,Block::List{items,..} if items.len()==2))
    );
    assert!(
        parsed
            .iter()
            .any(|v| matches!(v,Block::Table{headers,rows} if headers.len()==2 && rows.len()==1))
    );
    assert!(
        parsed
            .iter()
            .any(|v| matches!(v,Block::Code(t) if t=="<script>literal</script>"))
    );
    assert!(parsed.iter().any(|v| matches!(v, Block::Rule)));
    let parts = inlines("**bold** *em* `code` [[ref:observed]] [label](https://example.invalid/)");
    assert!(
        parts
            .iter()
            .any(|v| matches!(v,Inline::Strong(t) if t=="bold"))
    );
    assert!(
        parts
            .iter()
            .any(|v| matches!(v,Inline::Emphasis(t) if t=="em"))
    );
    assert!(
        parts
            .iter()
            .any(|v| matches!(v,Inline::Code(t) if t=="code"))
    );
    assert!(
        parts
            .iter()
            .any(|v| matches!(v,Inline::Reference(t) if t=="observed"))
    );
    assert!(
        parts
            .iter()
            .any(|v| matches!(v,Inline::Link{url,..} if url=="https://example.invalid/"))
    );
    assert_eq!(
        inlines("<script>literal</script>"),
        vec![Inline::Text("<script>literal</script>".into())]
    );
}

#[test]
fn summary_rail_original_order_latest_changes_and_scoped_opening() {
    use talyx_agent_native::summary::{SummaryAction, project};
    let mut c = start();
    c.snapshot.as_mut().unwrap().cards = vec![
        json!({"id":"done-child","type":"child_run","title":"Done child","state":"completed","usage":[{"amounts":{"USD":"0.10"}}]}),
        json!({"id":"run-child","type":"child_run","title":"Running child","state":"waiting_approval","lastAction":"Needs review"}),
        json!({"id":"old-changes","type":"changes","undone":false,"items":[{"label":"Old","kind":"created","objectId":"/workspace/old.txt"}]}),
        json!({"id":"result-card","type":"result","title":"Result","state":"completed","action":"chart.fixture","openTarget":{"module":"chart","panelType":"chart","objectId":"fixture-only"}}),
        json!({"id":"task-card","type":"task","title":"Active task","state":"running","action":"quant.fixture","task":{"progress":{"stage":"fixture","progress":42}},"openTarget":{"module":"quant","panelType":"lab","objectId":"fixture-only"}}),
        json!({"id":"latest-changes","type":"changes","undone":false,"items":[{"label":"Latest","kind":"modified","objectId":"/workspace/new.txt"}]}),
        json!({"id":"user-attach","type":"answer","role":"user","materials":[{"id":"fixture-attachment","name":"Synthetic.txt"}]}),
        json!({"id":"assistant-attach","type":"answer","role":"assistant","materials":[{"id":"not-user","name":"Ignored"}]}),
    ];
    let rail = project(&c.snapshot.as_ref().unwrap().cards);
    assert_eq!(
        rail.tasks
            .iter()
            .map(|x| x.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Running child", "Active task", "Done child", "Result"]
    );
    assert_eq!(rail.tasks[1].detail, "fixture · 42");
    assert_eq!(rail.tasks[2].detail, "0.10 USD");
    assert_eq!(rail.changes[0].title, "Latest");
    assert_eq!(rail.attached.len(), 1);
    let old = SummaryAction::Change {
        card: "old-changes".into(),
        index: 0,
        binding: json!({"target":null,"path":"/workspace/old.txt"}).to_string(),
    };
    assert!(!c.open_summary_row(&old));
    assert!(c.open_summary_row(&rail.tasks[1].action));
    assert!(
        matches!(&c.take_navigation()[0].target,NavigationTarget::Object{module,..} if module=="quant")
    );
    assert!(c.open_summary_row(&rail.changes[0].action));
    let r = find(&c.take_requests(), "open_file");
    assert_eq!(
        r.value,
        json!({"conversationId":"actual","path":"/workspace/new.txt"})
    );
    feed(&mut c, &r, Value::Null).unwrap();
    c.snapshot.as_mut().unwrap().cards[5]["undone"] = json!(true);
    assert!(!c.open_summary_row(&rail.changes[0].action));
    assert!(
        project(&c.snapshot.as_ref().unwrap().cards)
            .changes
            .is_empty()
    );
    assert!(c.open_summary_row(&rail.attached[0].action));
    let r = find(&c.take_requests(), "open_file");
    assert_eq!(r.value["path"], "/attachments/fixture-attachment");
    feed(&mut c, &r, Value::Null).unwrap();
    let mut pane = AgentPane::new();
    pane.set_summary_visible(true);
    let ctx = egui::Context::default();
    let mut frame = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 900.),
            )),
            ..Default::default()
        },
        |ui| pane.show(ui, &mut c),
    );
    assert!(frame.shapes.len() > 15);
    frame.textures_delta.clear();
    assert!(c.take_requests().is_empty());
}

fn raw_receipt(id: &str, state: &str, size: usize, received: usize) -> Value {
    if state == "complete" {
        json!({"id":id,"name":"Synthetic.txt","mime":"text/plain","size":size,"digest":"a".repeat(64),"state":"complete"})
    } else {
        json!({"id":id,"name":"Synthetic.txt","mime":"text/plain","size":size,"received":received,"state":"uploading"})
    }
}
#[test]
fn picker_requires_explicit_current_selection_and_original_chunk_receipts() {
    let mut c = start();
    assert!(c.request_attachment_picker());
    let intent = c.take_attachment_picker().unwrap();
    let mut stale = intent.clone();
    stale.scope.generation += 1;
    assert!(!c.accept_attachment_picker(&stale, "Synthetic.txt".into(), b"bad".to_vec()));
    let size = 128 * 1024 + 1;
    assert!(c.accept_attachment_picker(&intent, "Synthetic.txt".into(), vec![b'a'; size]));
    assert!(c.take_requests().is_empty()); // selecting alone uploads nothing
    assert!(!c.send_text("Draft", false));
    assert!(c.upload_picked_attachment());
    let start = find(&c.take_requests(), "upload_start");
    assert_eq!(
        start.value,
        json!({"conversationId":"actual","name":"Synthetic.txt","mime":"text/plain","size":size})
    );
    feed(&mut c, &start, raw_receipt("raw-id", "uploading", size, 0)).unwrap();
    let chunk = find(&c.take_requests(), "upload_chunk");
    assert_eq!(chunk.value["offset"], 0);
    assert_eq!(
        chunk.value["data"].as_str().unwrap().len(),
        (128usize * 1024).div_ceil(3) * 4
    );
    assert!(!format!("{chunk:?}").contains(chunk.value["data"].as_str().unwrap()));
    feed(
        &mut c,
        &chunk,
        raw_receipt("raw-id", "uploading", size, 128 * 1024),
    )
    .unwrap();
    let last = find(&c.take_requests(), "upload_chunk");
    assert_eq!(last.value["offset"], 128 * 1024);
    assert_eq!(last.value["data"], "YQ==");
    feed(
        &mut c,
        &last,
        raw_receipt("raw-id", "uploading", size, size),
    )
    .unwrap();
    let finish = find(&c.take_requests(), "upload_finish");
    assert!(c.current_attachments().is_empty());
    feed(
        &mut c,
        &finish,
        raw_receipt("raw-id", "complete", size, size),
    )
    .unwrap();
    assert_eq!(c.current_attachments()[0].id, "raw-id");
    assert!(!c.raw_attachment_pending());
    assert!(!c.accept_attachment_picker(&intent, "Synthetic.txt".into(), vec![]));
}
#[test]
fn stale_picker_and_partial_upload_cancel_no_new_chat_effect_or_retry() {
    let mut c = start();
    assert!(c.request_attachment_picker());
    let intent = c.take_attachment_picker().unwrap();
    assert!(c.cancel_attachment_picker());
    assert!(!c.accept_attachment_picker(&intent, "Synthetic.txt".into(), b"x".to_vec()));
    assert!(c.request_attachment_picker());
    let intent = c.take_attachment_picker().unwrap();
    assert!(!c.accept_attachment_picker(&intent, "../Synthetic.txt".into(), vec![1]));
    assert!(c.take_requests().is_empty());
    assert!(c.request_attachment_picker());
    let intent = c.take_attachment_picker().unwrap();
    assert!(c.accept_attachment_picker(&intent, "Synthetic.txt".into(), b"abc".to_vec()));
    assert!(c.upload_picked_attachment());
    let start = find(&c.take_requests(), "upload_start");
    feed(&mut c, &start, raw_receipt("partial", "uploading", 3, 0)).unwrap();
    let chunk = find(&c.take_requests(), "upload_chunk");
    assert!(c.select_conversation("other"));
    let new = c.take_requests();
    assert!(
        new.iter()
            .all(|r| r.operation != "upload_chunk" && r.operation != "upload_finish")
    );
    feed(&mut c, &chunk, raw_receipt("partial", "uploading", 3, 3)).unwrap();
    let cleanup = find(&c.take_requests(), "remove_attachment");
    assert_eq!(
        cleanup.value,
        json!({"conversationId":"actual","attachmentId":"partial"})
    );
    feed(&mut c, &cleanup, Value::Null).unwrap();
    assert!(c.current_attachments().is_empty() && !c.raw_attachment_pending());
    assert!(c.take_requests().is_empty());
}

#[test]
fn malformed_upload_receipt_never_creates_attachment_and_only_cleans_known_id() {
    let mut c = start();
    assert!(c.request_attachment_picker());
    let intent = c.take_attachment_picker().unwrap();
    assert!(c.accept_attachment_picker(&intent, "Synthetic.txt".into(), b"abc".to_vec()));
    assert!(c.upload_picked_attachment());
    let start = find(&c.take_requests(), "upload_start");
    feed(
        &mut c,
        &start,
        raw_receipt("known-partial", "uploading", 3, 0),
    )
    .unwrap();
    let chunk = find(&c.take_requests(), "upload_chunk");
    assert!(feed(&mut c, &chunk, raw_receipt("injected", "uploading", 3, 3)).is_err());
    let cleanup = find(&c.take_requests(), "remove_attachment");
    assert_eq!(cleanup.value["attachmentId"], "known-partial");
    feed(&mut c, &cleanup, Value::Null).unwrap();
    assert!(c.current_attachments().is_empty() && !c.raw_attachment_pending());
    assert!(c.take_requests().is_empty());
}

fn exp_bot(key: &str, mode: &str, folder: &str) -> Value {
    json!({"id":key,"name":key,"duty":"","model":"","experienceMode":mode,"experienceFolder":folder,"routines":[]})
}
fn exp_bots(mode: &str, folder: &str) -> Value {
    json!({"bots":[exp_bot("bot",mode,folder),exp_bot("other","ask","/workspace")],"groups":[],"sections":[]})
}
fn exp_doc(folder: &str, mode: &str, lessons: &str, ledger: &str) -> Value {
    json!({"folder":folder,"mode":mode,"displayPath":format!("{folder}/experience"),
        "physicalPath":"/private/path/should/not/be/retained","lessonsMarkdown":lessons,"ledgerMarkdown":ledger,
        "lessonsCount":1,"standingCount":0,"ledgerCount":1,"backups":[{"backupId":"known-1","createdAt":1,"at":"2027-01-01","botId":"bot"}]})
}
fn exp_start() -> AgentController {
    let state =
        serde_json::from_value(json!({"mode":"bots","botLineId":"bot","opaque":7})).unwrap();
    let mut c = AgentController::new(scope(), state).unwrap();
    let r = c.take_requests();
    feed(&mut c,&find(&r,"read"),json!({"models":[{"id":"configured","model":"Synthetic","tools":true},{"id":"summary","model":"Summary","tools":false}]})).unwrap();
    feed(&mut c, &find(&r, "list"), exp_bots("ask", "/workspace")).unwrap();
    let r = find(&c.take_requests(), "read");
    feed(&mut c, &r, json!({"id":"bot","blocks":[],"running":false})).unwrap();
    c
}
#[test]
fn bot_experience_scoped_settings_save_refusal_and_rollback_receipts() {
    let mut c = exp_start();
    assert!(!c.set_bot_model("foreign"));
    assert!(!c.set_bot_model("summary"));
    assert!(c.set_bot_model("configured"));
    let req = find(&c.take_requests(), "patch");
    assert_eq!(
        req.value,
        json!({"id":"bot","changes":{"model":"configured"}})
    );
    feed(&mut c, &req, Value::Null).unwrap();
    let refresh = find(&c.take_requests(), "list");
    feed(&mut c, &refresh, exp_bots("ask", "/workspace")).unwrap();
    let r = find(&c.take_requests(), "read");
    feed(&mut c, &r, json!({"id":"bot","blocks":[],"running":false})).unwrap();
    assert!(!c.set_experience_folder("/knowledge/forged"));
    assert!(!c.set_experience_folder("/etc"));
    assert!(c.load_experience_folders());
    let library = find(&c.take_requests(), "library");
    feed(&mut c,&library,json!({"writableFolders":[{"id":"/workspace","leaf":"Workspace","parent":"this workspace","path":"/workspace/experience","physical":"private"},{"id":"/knowledge/known","leaf":"Bound","parent":"local","path":"/knowledge/known/experience","physical":"private"}]})).unwrap();
    assert_eq!(c.experience_folders().len(), 2);
    assert!(
        !serde_json::to_string(c.experience_folders())
            .unwrap()
            .contains("physical")
    );
    assert!(c.open_experience(ExperienceFile::Lessons));
    let response = find(&c.take_requests(), "experience_read");
    assert_eq!(response.value, json!({"id":"bot"}));
    let mut foreign = response.scope.clone();
    foreign.generation += 1;
    assert!(
        c.accept(Response {
            id: response.id,
            scope: foreign,
            result: Ok(exp_doc("/workspace", "ask", "old", "ledger"))
        })
        .is_err()
    );
    feed(
        &mut c,
        &response,
        exp_doc("/workspace", "ask", "old", "ledger"),
    )
    .unwrap();
    assert!(
        !serde_json::to_string(c.experience_session().unwrap())
            .unwrap()
            .contains("physicalPath")
    );
    assert!(c.begin_experience_edit());
    assert!(c.edit_experience_draft("New\r\ntext"));
    assert!(c.unsaved_experience());
    assert!(!c.select_bot("other"));
    assert!(!c.create_bot("Blocked while editing", ""));
    assert!(!c.create_group(&["bot".into(), "other".into()]));
    c.set_mode(Mode::Chats);
    assert_eq!(c.mode(), Mode::Bots);
    assert!(!c.close_experience());
    assert!(!c.rollback_experience("known-1"));
    assert!(c.save_experience());
    let save = find(&c.take_requests(), "experience_save_file");
    assert_eq!(
        save.value,
        json!({"id":"bot","file":"lessons","content":"New\ntext"})
    );
    assert!(!format!("{save:?}").contains("New"));
    assert!(!c.save_experience());
    assert!(
        c.accept(Response {
            id: save.id,
            scope: save.scope.clone(),
            result: Err(json!({"code":"conflict","message":"Original refusal"}))
        })
        .is_err()
    );
    assert_eq!(
        c.experience_session().unwrap().draft.as_deref(),
        Some("New\ntext")
    );
    assert_eq!(
        c.experience_session()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .lessons_markdown,
        "old"
    );
    assert!(c.save_experience());
    let save = find(&c.take_requests(), "experience_save_file");
    feed(
        &mut c,
        &save,
        exp_doc("/workspace", "ask", "New\ntext", "ledger"),
    )
    .unwrap();
    assert!(!c.unsaved_experience());
    assert!(c.experience_session().unwrap().draft.is_none());
    let refresh = find(&c.take_requests(), "list");
    feed(&mut c, &refresh, exp_bots("ask", "/workspace")).unwrap();
    let r = find(&c.take_requests(), "read");
    feed(&mut c, &r, json!({"id":"bot","blocks":[],"running":false})).unwrap();
    assert!(!c.rollback_experience("forged-backup"));
    assert!(c.rollback_experience("known-1"));
    let roll = find(&c.take_requests(), "experience_rollback");
    assert_eq!(roll.value, json!({"id":"bot","backupId":"known-1"}));
    feed(
        &mut c,
        &roll,
        json!({"rolledBackTo":"known-1","lessonsCount":1,"standingCount":0}),
    )
    .unwrap();
    let requests = c.take_requests();
    let read = find(&requests, "experience_read");
    feed(&mut c, &read, exp_doc("/workspace", "ask", "old", "ledger")).unwrap();
    assert_eq!(
        c.experience_session()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .lessons_markdown,
        "old"
    );
    assert!(c.close_experience());
    assert!(c.experience_session().is_none());
    assert_eq!(c.capture_state().extra["opaque"], 7);
}
#[test]
fn bot_experience_late_receipts_mode_change_and_dirty_draft_never_cross_scope() {
    let mut c = exp_start();
    assert!(c.open_experience(ExperienceFile::Lessons));
    let old = find(&c.take_requests(), "experience_read");
    assert!(c.select_bot("other"));
    let new = find(&c.take_requests(), "read");
    feed(
        &mut c,
        &new,
        json!({"id":"other","blocks":[],"running":false}),
    )
    .unwrap();
    assert!(c.open_experience(ExperienceFile::Ledger));
    let read = find(&c.take_requests(), "experience_read");
    // A late receipt from previous bot is inert, even though both share folder.
    feed(
        &mut c,
        &old,
        exp_doc("/workspace", "ask", "old foreign", "foreign"),
    )
    .unwrap();
    assert!(c.experience_session().unwrap().document.is_none());
    assert!(
        feed(
            &mut c,
            &read,
            exp_doc("/knowledge/forged", "ask", "foreign", "foreign")
        )
        .is_err()
    );
    assert!(c.experience_session().unwrap().document.is_none());
    assert!(c.open_experience(ExperienceFile::Ledger));
    let read = find(&c.take_requests(), "experience_read");
    feed(
        &mut c,
        &read,
        exp_doc("/workspace", "ask", "safe", "ledger"),
    )
    .unwrap();
    assert!(!c.rollback_experience("known-1"));
    assert!(c.begin_experience_edit());
    assert!(c.edit_experience_draft("private local draft"));
    c.notify(
        &scope(),
        Event::BotsChanged {
            workspace_id: "workspace".into(),
        },
    );
    let list = find(&c.take_requests(), "list");
    feed(&mut c,&list,json!({"bots":[exp_bot("bot","ask","/workspace"),exp_bot("other","off","/workspace")],"groups":[],"sections":[]})).unwrap();
    assert!(c.experience_session().unwrap().stale);
    assert_eq!(
        c.experience_session().unwrap().draft.as_deref(),
        Some("private local draft")
    );
    assert!(!c.save_experience());
    assert!(c.cancel_experience_edit());
    assert!(c.close_experience());
    assert!(c.experience_session().is_none());
}
