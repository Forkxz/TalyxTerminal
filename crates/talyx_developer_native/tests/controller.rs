use serde_json::{Value, json};
use talyx_developer_native::{
    DocumentChanged, Endpoint, Error, Leave, Outcome, Reply, Request, Scope, Source, Workbench,
};

fn scope() -> Scope {
    Scope {
        workspace_id: "workspace".into(),
        panel_id: "developer".into(),
        mount_id: "mount".into(),
        module_generation: 1,
        epoch: 1,
    }
}
fn fixture() -> Workbench {
    let mut w = Workbench::new(scope(), json!({"future":{"exact":true}})).unwrap();
    w.start_restore().unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, &r, json!({"projects":[]}));
    assert!(w.take_request().is_none());
    w
}
fn ok(w: &mut Workbench, r: &Request, v: Value) {
    assert!(w.complete(Reply {
        scope: r.scope.clone(),
        id: r.id,
        outcome: Outcome::Ok { value: v }
    }));
}
fn snap(content: &str, base: Option<&str>, v: u64, read_only: bool, conflict: bool) -> Value {
    json!({"documentId":"doc:1","uri":"file:///fixture/a.py","name":"a.py",
        "source":{"kind":"file","uri":"file:///fixture/a.py","projectId":"p"},
        "context":{"contextId":"project:p","projectId":"p","rootUri":"file:///fixture"},
        "content":content,"baseContent":base,"version":v,"sourceVersion":"source-hash",
        "dirty":base.is_some_and(|b|b!=content),"conflict":conflict,"readOnly":read_only,
        "language":"python","externalState":"present","error":null})
}
fn receipt(v: u64, dirty: bool) -> Value {
    json!({"documentId":"doc:1","uri":"file:///fixture/a.py","name":"a.py","version":v,"dirty":dirty,"conflict":false})
}
fn open(w: &mut Workbench, ro: bool) {
    w.open_source(
        Source::File {
            uri: "file:///fixture/a.py".into(),
            project_id: None,
        },
        ro,
    )
    .unwrap();
    let r = w.take_request().unwrap();
    ok(w, &r, receipt(1, false));
    let r = w.take_request().unwrap();
    assert!(matches!(&r.endpoint,Endpoint::Route {path,..} if path=="/documents/doc%3A1/text"));
    ok(w, &r, snap("before", None, 1, ro, false));
    assert!(w.take_request().is_none());
}
fn edit(w: &mut Workbench, text: &str) -> Request {
    w.edit("doc:1", text.into()).unwrap();
    w.take_request().unwrap()
}

#[test]
fn exact_scope_and_receipts_no_optimistic_save() {
    let mut w = fixture();
    open(&mut w, false);
    let r = edit(&mut w, "mine");
    assert!(w.take_request().is_none());
    assert!(!w.complete(Reply {
        scope: Scope {
            epoch: 0,
            ..scope()
        },
        id: r.id,
        outcome: Outcome::Ok {
            value: receipt(2, true)
        }
    }));
    assert!(!w.complete(Reply {
        scope: scope(),
        id: r.id + 10,
        outcome: Outcome::Ok {
            value: receipt(2, true)
        }
    }));
    assert_eq!(w.document("doc:1").unwrap().snapshot.version, 1);
    ok(&mut w, &r, receipt(2, true));
    let d = w.document("doc:1").unwrap();
    assert!(d.dirty());
    assert_eq!(d.snapshot.base_content.as_deref(), Some("before"));
    w.save("doc:1").unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        &r,
        json!({"documentId":"doc:1","version":2,"status":"saved","message":null}),
    );
    assert!(w.document("doc:1").unwrap().dirty());
    let r = w.take_request().unwrap();
    ok(&mut w, &r, snap("mine", None, 2, false, false));
    assert!(w.take_request().is_none());
    assert!(matches!(w.prepare_leave(), Leave::Allow));
}

#[test]
fn newer_local_typing_kept_and_malformed_receipt_does_not_mutate_snapshot() {
    let mut w = fixture();
    open(&mut w, false);
    let r = edit(&mut w, "first");
    w.edit("doc:1", "second".into()).unwrap();
    ok(&mut w, &r, receipt(2, true));
    let next = w.take_request().unwrap();
    assert!(
        matches!(&next.endpoint,Endpoint::Action{input,..} if input["expectedVersion"]==2&&input["content"]=="second")
    );
    ok(&mut w, &next, receipt(3, false)); // impossible dirty flag
    let doc = w.document("doc:1").unwrap();
    assert_eq!(doc.snapshot.content, "first");
    assert_eq!(doc.text, "second");
    assert!(doc.uncertain);
    assert!(w.take_request().is_none());
    assert!(matches!(w.prepare_leave(), Leave::Confirm { .. }));
}

#[test]
fn lost_write_ack_not_automatically_retried() {
    let mut w = fixture();
    open(&mut w, false);
    let r = edit(&mut w, "mine");
    assert!(w.complete(Reply {
        scope: scope(),
        id: r.id,
        outcome: Outcome::Error {
            error: Error {
                code: "lost".into(),
                message: "unknown".into(),
                outcome_unknown: true
            }
        }
    }));
    assert!(w.take_request().is_none());
    assert!(w.document("doc:1").unwrap().uncertain);
    assert!(w.save("doc:1").is_err());
    w.compare("doc:1").unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        &r,
        json!({"base":{"content":"before","version":"source-hash"},"disk":{"content":"before","version":"source-hash"},
        "unsaved":snap("mine",Some("before"),2,false,false)}),
    );
    assert!(w.take_request().is_none());
    assert!(w.document("doc:1").unwrap().uncertain);
    w.resolve_review("doc:1", false).unwrap();
    assert!(!w.document("doc:1").unwrap().uncertain);
    assert!(w.take_request().is_none());
}

#[test]
fn read_only_and_last_view_guard() {
    let mut w = fixture();
    open(&mut w, true);
    assert!(w.edit("doc:1", "forbidden".into()).is_err());
    assert!(w.request_close_tab("doc:1").unwrap());
    let mut w = fixture();
    open(&mut w, false);
    w.edit("doc:1", "mine".into()).unwrap();
    assert!(!w.request_close_tab("doc:1").unwrap());
    assert!(matches!(w.prepare_leave(), Leave::Confirm { .. }));
}

#[test]
fn event_scope_and_same_version_save_follow_original_source() {
    let mut w = fixture();
    open(&mut w, false);
    let r = edit(&mut w, "mine");
    ok(&mut w, &r, receipt(2, true));
    let ev = DocumentChanged {
        document_id: "doc:1".into(),
        version: 2,
        kind: "saved".into(),
        origin: "disk".into(),
    };
    assert!(!w.document_changed(
        &Scope {
            epoch: 0,
            ..scope()
        },
        ev.clone()
    ));
    assert!(w.take_request().is_none());
    assert!(w.document_changed(&scope(), ev));
    let r = w.take_request().unwrap();
    ok(&mut w, &r, snap("mine", None, 2, false, false));
    assert!(w.take_request().is_none());
    assert!(!w.document("doc:1").unwrap().dirty());
}

#[test]
fn configured_checkpoint_only_committed_on_exact_coordinator_ack() {
    let mut w = fixture();
    open(&mut w, false);
    w.begin_prepare_save("unique-1".into()).unwrap();
    let r = w.take_request().unwrap();
    let got = json!({"checkpoint":{"checkpointId":"cp","digest":"digest"},"documents":[{"capturedDocumentId":"doc:1","version":1}]});
    ok(&mut w, &r, got.clone());
    assert_eq!(
        w.state().prepared.unwrap().state["checkpoint"]["checkpointId"],
        "cp"
    );
    assert!(w.finish_workspace_save(&scope(), "other", true).is_err());
    w.finish_workspace_save(&scope(), "unique-1", false)
        .unwrap();
    assert!(w.state().persisted_state.get("checkpoint").is_none());
    w.begin_prepare_save("unique-2".into()).unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, &r, got);
    w.finish_workspace_save(&scope(), "unique-2", true).unwrap();
    assert_eq!(w.state().persisted_state["future"], json!({"exact":true}));
    assert_eq!(
        w.state().persisted_state["checkpoint"]["checkpointId"],
        "cp"
    );
}

#[test]
fn incomplete_restore_preserves_opaque_original_state() {
    let initial = json!({"view":"editor","future":{"key":1},"checkpoint":{"checkpointId":"cp","digest":"digest"}});
    let mut w = Workbench::new(scope(), initial.clone()).unwrap();
    w.start_restore().unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, &r, json!({"projects":[]}));
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        &r,
        json!({"checkpoint":initial["checkpoint"],"documents":[{"status":"conflict"}]}),
    );
    assert!(w.take_request().is_none());
    assert_eq!(w.capture_state(), initial);
    assert!(w.begin_prepare_save("never".into()).is_err());
}

#[test]
fn native_ui_renders_real_editor_state() {
    let mut w = fixture();
    open(&mut w, false);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1180., 760.),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| w.ui(ui));
        },
    );
    assert!(out.shapes.len() > 10);
    assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
    out.textures_delta.clear();
}

#[test]
fn language_native_session_exact_scope_and_current_buffer() {
    use talyx_developer_native::{LanguageCommand, LanguageFeature};
    let mut w = fixture();
    open(&mut w, false);
    w.enable_language("doc:1").unwrap();
    let r = w.take_request().unwrap();
    assert!(
        matches!(&r.endpoint,Endpoint::Route{path,body:Some(body),..} if path=="/language/resolve"&&body["documentId"]=="doc:1")
    );
    ok(
        &mut w,
        &r,
        json!({"session":"fixture-session","uri":"file:///fixture/a.py","rootUri":"file:///fixture"}),
    );
    let LanguageCommand::Connect { ticket, path } = w.take_language_command().unwrap() else {
        panic!("missing open")
    };
    assert_eq!(path, "/language/sessions/fixture-session");
    let mut foreign = ticket.clone();
    foreign.scope.epoch += 1;
    assert!(!w.language_connected(&foreign));
    assert!(w.language_connected(&ticket));
    let LanguageCommand::Send { message, .. } = w.take_language_command().unwrap() else {
        panic!()
    };
    assert_eq!(message["method"], "initialize");
    assert!(!w.language_message(
        &foreign,
        json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}})
    ));
    assert!(w.language_message(
        &ticket,
        json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}})
    ));
    for method in ["initialized", "textDocument/didOpen"] {
        let LanguageCommand::Send { message, .. } = w.take_language_command().unwrap() else {
            panic!()
        };
        assert_eq!(message["method"], method);
        if method.ends_with("didOpen") {
            assert_eq!(message["params"]["textDocument"]["text"], "before");
        }
    }
    w.edit("doc:1", "a😀\r\nb".into()).unwrap();
    w.request_language("doc:1", 2, LanguageFeature::Completion)
        .unwrap();
    let LanguageCommand::Send { message, .. } = w.take_language_command().unwrap() else {
        panic!()
    };
    assert_eq!(message["method"], "textDocument/didChange");
    assert_eq!(message["params"]["contentChanges"][0]["text"], "a😀\nb");
    let LanguageCommand::Send { message, .. } = w.take_language_command().unwrap() else {
        panic!()
    };
    assert_eq!(
        message["params"]["position"],
        json!({"line":0,"character":3})
    );
    let id = message["id"].as_u64().unwrap();
    assert!(!w.language_message(&ticket,json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///fixture/a.py","version":1,"diagnostics":[{"message":"stale"}]}})));
    assert!(w.language_message(&ticket,json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///fixture/a.py","version":2,"diagnostics":[{"message":"current"}]}})));
    assert!(w.language_message(
        &ticket,
        json!({"jsonrpc":"2.0","id":id,"result":[{"label":"x"}]})
    ));
    assert_eq!(w.language_state().result.unwrap()[0]["label"], "x");
    w.request_language("doc:1", 4, LanguageFeature::Hover)
        .unwrap();
    let LanguageCommand::Send { message, .. } = w.take_language_command().unwrap() else {
        panic!()
    };
    assert_eq!(
        message["params"]["position"],
        json!({"line":1,"character":0})
    );
    let old = message["id"].as_u64().unwrap();
    w.edit("doc:1", "new input".into()).unwrap();
    assert!(!w.language_message(&ticket, json!({"jsonrpc":"2.0","id":old,"result":"stale"})));
    assert!(w.language_state().result.is_none());
    assert!(w.apply_language_completion("doc:1", 0, true).is_err());
    w.edit("doc:1", "a😀\r\nb".into()).unwrap();
    w.request_language("doc:1", 2, LanguageFeature::Completion)
        .unwrap();
    let mut request_id = None;
    while let Some(LanguageCommand::Send { message, .. }) = w.take_language_command() {
        if message["method"] == "textDocument/completion" {
            request_id = message["id"].as_u64();
        }
    }
    assert!(w.language_message(&ticket,json!({"jsonrpc":"2.0","id":request_id.unwrap(),"result":[
        {"label":"split","textEdit":{"range":{"start":{"line":0,"character":2},"end":{"line":0,"character":3}},"newText":"x"}},
        {"label":"command","command":{"command":"anything"}},
        {"label":"valid","textEdit":{"range":{"start":{"line":0,"character":1},"end":{"line":0,"character":3}},"newText":"done"}}
    ]})));
    assert!(w.apply_language_completion("doc:1", 0, true).is_err());
    assert!(w.apply_language_completion("doc:1", 1, true).is_err());
    assert!(w.apply_language_completion("doc:1", 2, false).is_err());
    w.apply_language_completion("doc:1", 2, true).unwrap();
    assert_eq!(w.document("doc:1").unwrap().text, "adone\r\nb");
    assert!(w.apply_language_completion("doc:1", 2, true).is_err());
    w.disable_language();
    assert!(
        matches!(w.take_language_command(),Some(LanguageCommand::Close{ticket:t}) if t==ticket)
    );
    assert!(!w.language_message(&ticket, json!({"jsonrpc":"2.0","id":old,"result":"stale"})));
}

#[test]
fn language_unavailable_original_resolution_no_socket() {
    let mut w = fixture();
    open(&mut w, false);
    w.enable_language("doc:1").unwrap();
    let r = w.take_request().unwrap();
    ok(&mut w, &r, json!({"session":null}));
    assert_eq!(w.language_state().status, "unavailable");
    assert!(w.take_language_command().is_none());
}

#[test]
fn original_language_hover_and_diagnostic_presentation_are_inert_and_exact() {
    use talyx_developer_native::{diagnostic_display, hover_display};
    let d=diagnostic_display(&json!({"message":"unknown fixture","severity":1,"range":{"start":{"line":2,"character":4}}})).unwrap();
    assert_eq!(
        (d.line, d.column, d.severity.as_str()),
        (Some(3), Some(5), "error")
    );
    let d = diagnostic_display(&json!({"message":"without location"})).unwrap();
    assert_eq!((d.line, d.column), (None, None));
    let h = hover_display(
        &json!({"contents":[{"language":"python","value":"score: int"},"[external](https://example.invalid)"]}),
    );
    assert_eq!(h[0].text, "score: int");
    assert_eq!(h[0].kind, "code");
    assert_eq!(h[1].text, "[external](https://example.invalid)");
    assert!(hover_display(&json!({"contents":{"kind":"html","value":"<script>"}})).is_empty());
}
