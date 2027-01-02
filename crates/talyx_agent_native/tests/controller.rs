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
