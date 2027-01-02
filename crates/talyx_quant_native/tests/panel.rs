use serde_json::{Value, json};
use talyx_quant_native::*;
fn scope() -> Scope {
    Scope {
        workspace_id: "ws".into(),
        panel_id: "panel".into(),
        generation: 1,
    }
}
fn p(s: Value) -> QuantPanel {
    let mut p = QuantPanel::new(scope(), s).unwrap();
    p.mount().unwrap();
    p
}
fn ok(p: &mut QuantPanel, r: &Request, value: Value) -> bool {
    p.receive(Reply {
        scope: r.scope.clone(),
        id: r.id,
        outcome: Outcome::Ok { value },
    })
}
fn get(p: &mut QuantPanel, f: impl Fn(&Command) -> bool) -> Request {
    p.take_requests()
        .into_iter()
        .find(|r| f(&r.command))
        .unwrap()
}
fn object(id: &str, version: u64) -> Value {
    json!({"objectId":id,"workspaceId":"ws","name":"MA Cross","kind":"strategy","version":version,"projectDigest":"digest","settings":{"params":{"fast":10,"slow":20}}})
}
#[test]
fn scoped_adopt_and_opaque_state() {
    let mut p = p(json!({"objectId":"object:abc","sideSize":220,"futureKey":{"a":1}}));
    let r = get(&mut p, |c| matches!(c, Command::Adopt { .. }));
    assert!(!p.receive(Reply {
        scope: Scope {
            generation: 2,
            ..scope()
        },
        id: r.id,
        outcome: Outcome::Ok { value: json!({}) }
    }));
    assert!(ok(
        &mut p,
        &r,
        json!({"objectId":"copied","sideSize":220,"futureKey":{"a":1}})
    ));
    assert_eq!(p.capture_state()["objectId"], "copied");
    let r = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    assert!(ok(&mut p, &r, object("copied", 2)));
    assert!(p.accept_target("objects").is_ok());
    assert_eq!(
        p.capture_state(),
        json!({"objects":true,"sideSize":220,"futureKey":{"a":1}})
    );
}
#[test]
fn stale_object_reply_and_mutation_reconciliation() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "a".into(),
    })
    .unwrap();
    let old = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    p.navigate(Target::Object {
        object_id: "b".into(),
    })
    .unwrap();
    let new = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    assert!(!ok(&mut p, &old, object("a", 1)));
    assert!(ok(&mut p, &new, object("b", 2)));
    let revision = p.feed().detail.as_ref().unwrap().revision().unwrap();
    let c = Command::UpdateObject {
        object_id: "b".into(),
        revision: revision.clone(),
        patch: ObjectPatch {
            name: Some("Changed".into()),
            ..Default::default()
        },
    };
    assert!(p.submit(c.clone()).is_ok());
    assert!(p.submit(c.clone()).is_err());
    let r = get(&mut p, Command::is_write);
    assert!(p.receive(Reply {
        scope: r.scope.clone(),
        id: r.id,
        outcome: Outcome::Unknown {
            message: "Lost ack".into()
        }
    }));
    assert!(matches!(
        p.prepare_leave("close"),
        LeaveDecision::Block { .. }
    ));
    assert!(p.submit(c).is_err());
    assert!(p.take_requests().is_empty());
    assert_eq!(p.feed().detail.as_ref().unwrap().name, "MA Cross");
    p.reconcile_after_review().unwrap();
    assert!(p.reading());
}
#[test]
fn wrong_write_identity_blocks_and_never_optimistic() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "a".into(),
    })
    .unwrap();
    let r = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    ok(&mut p, &r, object("a", 3));
    let revision = p.feed().detail.as_ref().unwrap().revision().unwrap();
    assert!(
        p.submit(Command::UpdateObject {
            object_id: "a".into(),
            revision: Revision {
                version: 1,
                ..revision.clone()
            },
            patch: ObjectPatch {
                name: Some("stale".into()),
                ..Default::default()
            }
        })
        .is_err()
    );
    p.submit(Command::UpdateObject {
        object_id: "a".into(),
        revision,
        patch: ObjectPatch {
            name: Some("valid".into()),
            ..Default::default()
        },
    })
    .unwrap();
    let r = get(&mut p, Command::is_write);
    ok(&mut p, &r, object("b", 4));
    assert!(p.unknown().is_some());
    assert_eq!(p.feed().detail.as_ref().unwrap().name, "MA Cross");
}
#[test]
fn original_wire_and_universe_normalization() {
    let command = Command::UpdateObject {
        object_id: "a".into(),
        revision: Revision {
            version: 4,
            project_digest: "abc".into(),
        },
        patch: ObjectPatch {
            name: Some("renamed".into()),
            ..Default::default()
        },
    };
    assert_eq!(
        command.wire(),
        Wire::Action {
            name: "quant.update_object".into(),
            input: json!({"objectId":"a","expectedVersion":4,"expectedProjectDigest":"abc","name":"renamed"})
        }
    );
    let d = json!({"listId":"list","symbols":[1],"freezeId":"old","since":"2025-01-01","until":"latest","index":{"unused":true}});
    let n = serialize_data_settings(d.as_object().unwrap().clone()).unwrap();
    assert_eq!(n["list"], "list");
    assert_eq!(n["freezeId"], Value::Null);
    assert_eq!(n["symbols"], Value::Null);
    assert_eq!(n["index"], Value::Null);
    assert_eq!(n["start"], "2025-01-01");
    assert_eq!(n["end"], "latest");
}
#[test]
fn object_pages_scopes_and_draft_guard() {
    let mut p = p(json!({"objects":true}));
    let r = get(&mut p, |c| matches!(c, Command::ListObjects { .. }));
    ok(
        &mut p,
        &r,
        json!({"items":[object("a",1)],"total":2,"nextCursor":"1"}),
    );
    assert_eq!(p.feed().objects.len(), 1);
    p.more().unwrap();
    let r = get(&mut p, |c| matches!(c, Command::ListObjects { .. }));
    ok(
        &mut p,
        &r,
        json!({"items":[object("a",1)],"total":2,"nextCursor":null}),
    );
    assert!(p.error().is_some());
    assert_eq!(p.feed().objects.len(), 1);
    p.set_draft_dirty(true);
    assert!(p.accept_target("home").is_err());
    assert!(matches!(
        p.prepare_leave("close"),
        LeaveDecision::Block { .. }
    ));
}
#[test]
fn genuine_egui_frame() {
    let mut p = p(json!({}));
    let r = get(&mut p, |c| matches!(c, Command::Home { .. }));
    ok(
        &mut p,
        &r,
        json!({"workspaceId":"ws","scope":"workspace","recent":[object("abc",1)],"counts":{"strategy":1}}),
    );
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000., 800.),
            )),
            ..Default::default()
        },
        |ui| p.show(ui),
    );
    assert!(output.shapes.len() > 20);
    output.textures_delta.clear(); // intentional headless test: no graphics backend
}

#[test]
fn concurrent_refresh_cannot_rebase_unsaved_draft() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "a".into(),
    })
    .unwrap();
    let r = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    ok(&mut p, &r, object("a", 1));
    p.refresh().unwrap();
    let r = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    p.set_draft_dirty(true);
    assert!(ok(&mut p, &r, object("a", 2)));
    assert_eq!(p.feed().detail.as_ref().unwrap().version, 1);
    assert!(p.error().unwrap().contains("changed while editing"));
    assert!(
        p.submit(Command::UpdateObject {
            object_id: "a".into(),
            revision: Revision {
                version: 2,
                project_digest: "digest".into()
            },
            patch: ObjectPatch {
                name: Some("must not rebase".into()),
                ..Default::default()
            }
        })
        .is_err()
    );
}

fn task_record(task: &str, state: &str) -> Value {
    json!({"taskId":task,"workspaceId":"ws","module":"quant","action":"quant.start_run","state":state,
        "progress":{"stage":"preparing","progress":0.3},"result":null,"error":null})
}
fn loaded_research() -> QuantPanel {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "a".into(),
    })
    .unwrap();
    let r = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    ok(&mut p, &r, object("a", 1));
    p
}
#[test]
fn accepted_task_is_not_run_and_cancel_ack_is_not_terminal() {
    let mut p = loaded_research();
    p.submit(Command::StartRun {
        object_id: "a".into(),
        cache_only: true,
    })
    .unwrap();
    let start = get(&mut p, |c| matches!(c, Command::StartRun { .. }));
    ok(&mut p, &start, json!({"taskId":"t_one"}));
    assert_eq!(p.active_task().unwrap().task_id, "t_one");
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    assert_eq!(
        poll.command.wire(),
        Wire::Action {
            name: "platform.tasks.get".into(),
            input: json!({"taskId":"t_one"})
        }
    );
    p.request_cancel_task().unwrap();
    assert!(!ok(&mut p, &poll, task_record("t_one", "running")));
    let cancel = get(&mut p, |c| matches!(c, Command::CancelTask { .. }));
    ok(&mut p, &cancel, task_record("t_one", "running"));
    assert!(p.active_task().unwrap().cancel_attempted);
    assert!(p.request_cancel_task().is_err());
    assert!(
        p.submit(Command::StartRun {
            object_id: "a".into(),
            cache_only: true
        })
        .is_err()
    );
    p.poll_task().unwrap();
    let r = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    let mut cancelled = task_record("t_one", "cancelled");
    cancelled["error"] = json!({"code":"cancelled","message":"Cancelled by original worker","execution":"failed","effects":"may_have_occurred"});
    ok(&mut p, &r, cancelled);
    assert!(p.active_task().is_none());
    assert!(matches!(p.target(), Target::Object { .. }));
    assert_eq!(p.feed().last_task.as_ref().unwrap()["state"], "cancelled");
}
#[test]
fn task_completion_exact_identity_and_run_projection() {
    let mut p = loaded_research();
    p.submit(Command::StartRun {
        object_id: "a".into(),
        cache_only: true,
    })
    .unwrap();
    let started = get(&mut p, |c| matches!(c, Command::StartRun { .. }));
    ok(&mut p, &started, json!({"taskId":"t_two"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    let mut done = task_record("t_two", "completed");
    done["result"] = json!({"runId":"run-actual","objectId":"a","workspaceId":"ws"});
    ok(&mut p, &poll, done);
    assert!(p.active_task().is_none());
    assert_eq!(
        p.target(),
        &Target::Run {
            run_id: "run-actual".into(),
            cell: None,
            compare_to: None
        }
    );
    let requests = p.take_requests();
    assert!(
        requests
            .iter()
            .any(|r| matches!(&r.command,Command::ReadRun{run_id,..} if run_id=="run-actual"))
    );
}
#[test]
fn wrong_task_subject_quarantine_and_no_replay() {
    let mut p = loaded_research();
    p.submit(Command::StartRun {
        object_id: "a".into(),
        cache_only: true,
    })
    .unwrap();
    let started = get(&mut p, |c| matches!(c, Command::StartRun { .. }));
    ok(&mut p, &started, json!({"taskId":"t_three"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    ok(&mut p, &poll, task_record("t_wrong", "completed"));
    assert!(p.unknown().is_some());
    assert!(p.active_task().unwrap().status_unavailable);
    assert!(p.request_cancel_task().is_err());
    assert!(
        p.submit(Command::StartRun {
            object_id: "a".into(),
            cache_only: true
        })
        .is_err()
    );
}

fn loaded_notebook() -> QuantPanel {
    let mut p = p(json!({}));
    p.take_requests();
    p.accept_target("object:note").unwrap();
    let summary = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    let mut row = object("note", 2);
    row["kind"] = json!("notebook");
    row["name"] = json!("Arithmetic fixture");
    assert!(ok(&mut p, &summary, row));
    let requests = p.take_requests();
    let cells = requests
        .iter()
        .find(|r| {
            matches!(
                r.command,
                Command::ReadObject {
                    part: ObjectPart::Notebook,
                    ..
                }
            )
        })
        .unwrap();
    let kernel = requests
        .iter()
        .find(|r| {
            matches!(
                r.command,
                Command::ReadObject {
                    part: ObjectPart::Kernel,
                    ..
                }
            )
        })
        .unwrap();
    assert!(ok(
        &mut p,
        cells,
        json!({"objectId":"note","part":"notebook","version":2,"projectDigest":"digest","cells":[
        {"cellId":"c1","cellType":"code","source":"print(42)"},{"cellId":"md","cellType":"markdown","source":"note"}]})
    ));
    assert!(ok(
        &mut p,
        kernel,
        json!({"objectId":"note","part":"kernel","state":"idle","sessionId":"epoch","running":[],"variables":[{"name":"x"}]})
    ));
    p
}
fn cell_command(id: &str) -> Command {
    Command::RunCell {
        object_id: "note".into(),
        cell_id: id.into(),
        timeout_seconds: Some(30),
    }
}
fn cell_task(state: &str, cell: &str) -> Value {
    json!({"taskId":"t_cell","module":"quant","action":"quant.run_cell","workspaceId":"ws","state":state,
        "progress":{"cellId":"c1","sessionId":"epoch","executionId":"ex"},"result":{
            "taskId":"t_cell","objectId":"note","cellId":cell,"sessionId":"epoch","executionId":"ex",
            "codeDigest":"digest","status":"ok","saved":true,"version":3,"projectDigest":"next",
            "outputs":[{"text":"42"}]}})
}
#[test]
fn notebook_saved_cell_receipt_is_not_research_run() {
    let mut p = loaded_notebook();
    assert!(p.submit(cell_command("md")).is_err());
    p.set_draft_dirty(true);
    assert!(p.submit(cell_command("c1")).is_err());
    p.set_draft_dirty(false);
    p.submit(cell_command("c1")).unwrap();
    let start = get(&mut p, |c| matches!(c, Command::RunCell { .. }));
    assert_eq!(
        start.command.wire(),
        Wire::Action {
            name: "quant.run_cell".into(),
            input: json!({"objectId":"note","cellId":"c1","timeoutSeconds":30})
        }
    );
    ok(&mut p, &start, json!({"taskId":"t_cell"}));
    assert_eq!(p.active_task().unwrap().action, "quant.run_cell");
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    ok(&mut p, &poll, cell_task("running", "c1"));
    p.poll_task().unwrap();
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    ok(&mut p, &poll, cell_task("completed", "c1"));
    assert!(p.active_task().is_none());
    assert!(p.unknown().is_none());
    assert_eq!(
        p.target(),
        &Target::Object {
            object_id: "note".into()
        }
    );
    assert_eq!(
        p.feed().last_cell_result.as_ref().unwrap()["outputs"][0]["text"],
        "42"
    );
    assert!(
        p.take_requests()
            .iter()
            .all(|r| !matches!(r.command, Command::ReadRun { .. }))
    );
}
#[test]
fn notebook_wrong_result_and_kernel_session_fail_closed() {
    let mut p = loaded_notebook();
    assert!(
        p.submit(Command::ControlKernel {
            object_id: "note".into(),
            session_id: "wrong".into(),
            execution_id: None,
            op: KernelOp::Stop
        })
        .is_err()
    );
    assert!(
        p.submit(Command::ControlKernel {
            object_id: "note".into(),
            session_id: "epoch".into(),
            execution_id: Some("not-running".into()),
            op: KernelOp::Interrupt
        })
        .is_err()
    );
    p.submit(cell_command("c1")).unwrap();
    let start = get(&mut p, |c| matches!(c, Command::RunCell { .. }));
    ok(&mut p, &start, json!({"taskId":"t_cell"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    ok(&mut p, &poll, cell_task("completed", "foreign"));
    assert!(p.unknown().is_some());
    assert!(p.feed().last_cell_result.is_none());
    assert!(p.submit(cell_command("c1")).is_err());
}

#[test]
fn publication_requires_selected_completed_run_and_matching_terminal_receipt() {
    let mut p = loaded_research();
    p.submit(Command::StartRun {
        object_id: "a".into(),
        cache_only: true,
    })
    .unwrap();
    let start = get(&mut p, |c| matches!(c, Command::StartRun { .. }));
    ok(&mut p, &start, json!({"taskId":"t_run"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    let mut done = task_record("t_run", "completed");
    done["result"] = json!({"runId":"run-source","objectId":"a","workspaceId":"ws"});
    ok(&mut p, &poll, done);
    let summary = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadRun {
                part: RunPart::Summary,
                ..
            }
        )
    });
    ok(
        &mut p,
        &summary,
        json!({"runId":"run-source","objectId":"a","workspaceId":"ws","objectKind":"signal","state":"completed","runKind":"single"}),
    );
    p.take_requests();
    let command = |run: &str| Command::PublishRun {
        run_id: run.into(),
        cell: None,
        name: "Snapshot".into(),
        note: None,
        request_id: "publication-test".into(),
    };
    assert!(p.submit(command("foreign-run")).is_err());
    p.submit(command("run-source")).unwrap();
    let send = get(&mut p, |c| matches!(c, Command::PublishRun { .. }));
    assert_eq!(
        send.command.wire(),
        Wire::Action {
            name: "quant.publish_snapshot".into(),
            input: json!({"source":"from_run","runId":"run-source","name":"Snapshot","requestId":"publication-test"})
        }
    );
    ok(&mut p, &send, json!({"taskId":"t_pub"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    let mut foreign = task_record("t_pub", "completed");
    foreign["action"] = json!("quant.publish_snapshot");
    foreign["result"] = json!({"runId":"foreign-run","itemId":"si_x","versionId":"sv_y","kind":"signal","version":1,"rowCount":200});
    ok(&mut p, &poll, foreign);
    assert!(p.unknown().is_some());
    assert!(p.feed().last_publication.is_none());
    assert!(matches!(p.target(),Target::Run{run_id,..} if run_id=="run-source"));
    assert!(p.submit(command("run-source")).is_err());
}

#[test]
fn library_import_exact_preview_cursor_and_explicit_row_resolution() {
    let mut p = p(json!({"library":true}));
    p.take_requests();
    let config: ImportConfig = serde_json::from_value(json!({
        "filePath":"signals/fixture.csv","kind":"signal",
        "columns":{"date":"day","symbol":"symbol","value":"value"},
        "timingRule":"closeAt","nonTradingDay":"error"
    }))
    .unwrap();
    let preview =
        |config: ImportConfig, pid: Option<&str>, cursor: Option<&str>| Command::PreviewImport {
            config,
            preview_id: pid.map(str::to_owned),
            cursor: cursor.map(str::to_owned),
        };
    let mut outside = config.clone();
    outside.file_path = "../fixture.csv".into();
    assert!(p.submit(preview(outside, None, None)).is_err());
    p.submit(preview(config.clone(), None, None)).unwrap();
    let start = get(&mut p, |c| matches!(c, Command::PreviewImport { .. }));
    assert_eq!(
        start.command.wire(),
        Wire::Action {
            name: "quant.preview_snapshot_import".into(),
            input: json!({
                "filePath":"signals/fixture.csv","kind":"signal",
                "columns":{"date":"day","symbol":"symbol","value":"value"},"timingRule":"closeAt","nonTradingDay":"error","limit":50
            })
        }
    );
    ok(&mut p, &start, json!({"taskId":"t_prev1"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    let receipt = |task: &str, result: Value| json!({"taskId":task,"module":"quant","action":"quant.preview_snapshot_import","workspaceId":"ws","state":"completed","result":result});
    ok(
        &mut p,
        &poll,
        receipt(
            "t_prev1",
            json!({"previewId":"imp_exact","kind":"signal","counts":{"ambiguous":1,"unmatched":1},"nextCursor":"50","ambiguous":[{"rowKey":"row:1","input":"X","date":"2025-03-03","candidates":[{"instrumentId":"a"},{"instrumentId":"b"}]}],"unmatched":[]}),
        ),
    );
    let publish = |choices: serde_json::Value| Command::PublishImport {
        preview_id: "imp_exact".into(),
        name: "Fixture".into(),
        note: None,
        resolutions: serde_json::from_value(choices).unwrap(),
        request_id: "request".into(),
    };
    assert!(p.submit(publish(json!({"row:1":"a"}))).is_err());
    assert!(
        p.submit(preview(config.clone(), Some("imp_wrong"), Some("50")))
            .is_err()
    );
    assert!(
        p.submit(preview(config.clone(), Some("imp_exact"), Some("49")))
            .is_err()
    );
    p.submit(preview(config, Some("imp_exact"), Some("50")))
        .unwrap();
    let start = get(&mut p, |c| matches!(c, Command::PreviewImport { .. }));
    ok(&mut p, &start, json!({"taskId":"t_prev2"}));
    let poll = get(&mut p, |c| matches!(c, Command::ReadTask { .. }));
    ok(
        &mut p,
        &poll,
        receipt(
            "t_prev2",
            json!({"previewId":"imp_exact","kind":"signal","counts":{"ambiguous":1,"unmatched":1},"nextCursor":null,"ambiguous":[],"unmatched":[{"rowKey":"row:2","input":"Y","date":"2025-03-03"}]}),
        ),
    );
    assert!(
        p.submit(publish(json!({"row:1":"foreign","row:2":"skip"})))
            .is_err()
    );
    assert!(p.submit(publish(json!({"row:1":"a","row:2":""}))).is_err());
    p.submit(publish(json!({"row:1":"a","row:2":"skip"})))
        .unwrap();
    let cmd = get(&mut p, |c| matches!(c, Command::PublishImport { .. }));
    assert_eq!(
        cmd.command.wire(),
        Wire::Action {
            name: "quant.publish_snapshot".into(),
            input: json!({"source":"from_import","previewId":"imp_exact","name":"Fixture","requestId":"request","resolutions":{"row:1":"a","row:2":"skip"},"onUnmatched":"error"})
        }
    );
}

#[test]
fn source_pages_exact_unicode_offsets_and_revision_guard() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "a".into(),
    })
    .unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    let mut row = object("a", 2);
    row["entry"] = json!("main.py");
    assert!(ok(&mut p, &read, row));
    let rv = p.feed().detail.as_ref().unwrap().revision().unwrap();
    let edit = || Command::UpdateObject {
        object_id: "a".into(),
        revision: rv.clone(),
        patch: ObjectPatch {
            code: Some("# edited".into()),
            ..Default::default()
        },
    };
    assert!(p.submit(edit()).is_err());
    p.read_part(ObjectPart::Code).unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Code,
                ..
            }
        )
    });
    let page = |from: u64, txt: &str, next: Value, digest: &str| json!({"objectId":"a","part":"code","version":2,"projectDigest":digest,"chars":5,"files":[{"file":"main.py","from":from,"text":txt}],"nextOffset":next});
    assert!(ok(&mut p, &read, page(0, "量化", json!(2), "digest")));
    assert!(!p.feed().source_read.as_ref().unwrap().complete);
    assert!(p.submit(edit()).is_err());
    p.more_object_part().unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Code,
                ..
            }
        )
    });
    assert!(ok(&mut p, &read, page(1, "研究α", Value::Null, "digest")));
    assert_eq!(p.feed().source_read.as_ref().unwrap().entry_text, "量化");
    assert!(p.submit(edit()).is_err());
    p.more_object_part().unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Code,
                ..
            }
        )
    });
    assert!(ok(&mut p, &read, page(2, "研究α", Value::Null, "foreign")));
    assert!(!p.feed().source_read.as_ref().unwrap().complete);
    p.more_object_part().unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Code,
                ..
            }
        )
    });
    assert!(ok(&mut p, &read, page(2, "研究α", Value::Null, "digest")));
    let src = p.feed().source_read.as_ref().unwrap();
    assert!(src.complete);
    assert_eq!(src.received, 5);
    assert_eq!(src.entry_text, "量化研究α");
    p.submit(edit()).unwrap();
    let write = get(&mut p, |c| matches!(c, Command::UpdateObject { .. }));
    assert_eq!(
        write.command.wire(),
        Wire::Action {
            name: "quant.update_object".into(),
            input: json!({"objectId":"a","expectedVersion":2,"expectedProjectDigest":"digest","code":"# edited"})
        }
    );
}

#[test]
fn upstream_library_binding_is_exact_scope_version_and_revision() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "sig".into(),
    })
    .unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    let mut row = object("sig", 2);
    row["kind"] = json!("signal");
    row["mode"] = json!("code");
    row["libraryInputs"] = json!({});
    assert!(ok(&mut p, &read, row.clone()));
    let rv = p.feed().detail.as_ref().unwrap().revision().unwrap();
    let bind = |vid: Option<&str>, revision: Revision| Command::UpdateObject {
        object_id: "sig".into(),
        revision,
        patch: ObjectPatch {
            library_inputs: Some(std::collections::BTreeMap::from([(
                "factor".into(),
                vid.map(str::to_owned),
            )])),
            ..Default::default()
        },
    };
    let browse = |id: &str, version: Option<&str>| Command::BrowseBindingLibrary {
        object_id: id.into(),
        kind: BindingLibraryKind::Signal,
        query: String::new(),
        cursor: None,
        version_id: version.map(str::to_owned),
    };
    assert!(p.submit(bind(Some("sv_1"), rv.clone())).is_err());
    assert!(p.submit(browse("foreign", Some("sv_1"))).is_err());
    p.submit(browse("sig", Some("sv_1"))).unwrap();
    let read = get(&mut p, |c| {
        matches!(c, Command::BrowseBindingLibrary { .. })
    });
    assert_eq!(
        read.command.wire(),
        Wire::Action {
            name: "quant.read_library".into(),
            input: json!({"kind":"signal","part":"summary","limit":100,"versionId":"sv_1"})
        }
    );
    assert!(ok(
        &mut p,
        &read,
        json!({"item":{"kind":"strategy_returns"},"selectedVersion":{"versionId":"sv_1"}})
    ));
    assert!(p.submit(bind(Some("sv_1"), rv.clone())).is_err());
    p.submit(browse("sig", Some("sv_1"))).unwrap();
    let read = get(&mut p, |c| {
        matches!(c, Command::BrowseBindingLibrary { .. })
    });
    assert!(ok(
        &mut p,
        &read,
        json!({"item":{"kind":"signal","name":"Fixture"},"selectedVersion":{"versionId":"sv_1"} })
    ));
    assert!(p.submit(bind(Some("sv_foreign"), rv.clone())).is_err());
    p.submit(bind(Some("sv_1"), rv.clone())).unwrap();
    let write = get(&mut p, |c| matches!(c, Command::UpdateObject { .. }));
    assert_eq!(
        write.command.wire(),
        Wire::Action {
            name: "quant.update_object".into(),
            input: json!({"objectId":"sig","expectedVersion":2,"expectedProjectDigest":"digest","libraryInputs":{"factor":"sv_1"}})
        }
    );
    row["version"] = json!(3);
    row["libraryInputs"] = json!({"factor":"sv_1"});
    row["refs"] = json!([{"versionId":"sv_1","bindingKind":"libraryInput:factor"}]);
    assert!(ok(&mut p, &write, row));
    assert!(p.submit(bind(None, rv)).is_err());
    let rev = p.feed().detail.as_ref().unwrap().revision().unwrap();
    p.submit(bind(None, rev)).unwrap();
    let write = get(&mut p, |c| matches!(c, Command::UpdateObject { .. }));
    assert_eq!(
        write.command.wire(),
        Wire::Action {
            name: "quant.update_object".into(),
            input: json!({"objectId":"sig","expectedVersion":3,"expectedProjectDigest":"digest","libraryInputs":{"factor":null}})
        }
    );
}

#[test]
fn allocation_snapshot_pool_requires_inspected_version_and_preserves_existing_rows() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "alloc".into(),
    })
    .unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    let mut row = object("alloc", 2);
    row["kind"] = json!("allocation");
    row["mode"] = json!("standard");
    let stock = json!({"ticker":"US:FIXTURE","group":"Stocks","currency":"USD","from":""});
    row["settings"] =
        json!({"params":{"pool":[stock.clone()],"budget":[{"group":"Stocks","share":100}] }});
    assert!(ok(&mut p, &read, row.clone()));
    let edit = |revision: Revision, params: Option<serde_json::Map<String, Value>>| {
        Command::AllocationPoolEdit {
            object_id: "alloc".into(),
            revision,
            version_id: "sv_1".into(),
            remove: false,
            params,
        }
    };
    let revision = p.feed().detail.as_ref().unwrap().revision().unwrap();
    assert!(p.submit(edit(revision.clone(), None)).is_err());
    let browse = |kind| Command::BrowseBindingLibrary {
        object_id: "alloc".into(),
        kind,
        query: String::new(),
        cursor: None,
        version_id: Some("sv_1".into()),
    };
    assert!(p.submit(browse(BindingLibraryKind::Signal)).is_err());
    p.submit(browse(BindingLibraryKind::StrategyReturns))
        .unwrap();
    let read = get(&mut p, |c| {
        matches!(c, Command::BrowseBindingLibrary { .. })
    });
    assert_eq!(
        read.command.wire(),
        Wire::Action {
            name: "quant.read_library".into(),
            input: json!({"part":"summary","kind":"strategy_returns","limit":100,"versionId":"sv_1"})
        }
    );
    assert!(ok(
        &mut p,
        &read,
        json!({"item":{"kind":"strategy_returns","name":"Synthetic returns"},"selectedVersion":{"versionId":"sv_1","currency":"USD"}})
    ));
    assert!(p.submit(edit(revision.clone(), None)).is_err()); // group change needs reviewed risk budget
    p.refresh().unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    row["version"] = json!(3);
    row["settings"]["params"]["budget"] = json!([]);
    assert!(ok(&mut p, &read, row.clone()));
    let revision = p.feed().detail.as_ref().unwrap().revision().unwrap();
    let bad = serde_json::from_value(json!({"pool":[]})).unwrap();
    assert!(p.submit(edit(revision.clone(), Some(bad))).is_err());
    p.submit(edit(revision, None)).unwrap();
    let write = get(&mut p, |c| matches!(c, Command::AllocationPoolEdit { .. }));
    assert_eq!(
        write.command.wire(),
        Wire::Action {
            name: "quant.update_object".into(),
            input: json!({"objectId":"alloc","expectedVersion":3,"expectedProjectDigest":"digest","params":{"pool":[stock,{"ticker":"Synthetic returns","name":"Synthetic returns","group":"Strategies","currency":"USD","from":"","kind":"strategy_returns","versionId":"sv_1"}],"costs":[{"group":"Stocks","bps":5.0},{"group":"Strategies","bps":0.0}]}})
        }
    );
}

#[test]
fn notebook_extract_requires_exact_static_preview_and_cas() {
    let mut p = loaded_notebook();
    let revision = p.feed().detail.as_ref().unwrap().revision().unwrap();
    let validate = |cells| Command::ValidateNotebookExtract {
        object_id: "note".into(),
        revision: revision.clone(),
        target_kind: Kind::Signal,
        cells,
    };
    let digest = "a".repeat(64);
    let create = |cells| Command::CreateNotebookExtract {
        object_id: "note".into(),
        revision: revision.clone(),
        target_kind: Kind::Signal,
        cells,
        preview_digest: digest.clone(),
        name: "Extracted".into(),
    };
    assert!(p.submit(validate(Some(vec!["md".into()]))).is_err());
    assert!(
        p.submit(validate(Some(vec!["c1".into(), "c1".into()])))
            .is_err()
    );
    assert!(p.submit(create(None)).is_err());
    p.submit(validate(None)).unwrap();
    let req = get(&mut p, |c| {
        matches!(c, Command::ValidateNotebookExtract { .. })
    });
    assert_eq!(
        req.command.wire(),
        Wire::Action {
            name: "quant.validate_object".into(),
            input: json!({"objectId":"note","mode":"notebook_extract","targetKind":"signal"})
        }
    );
    let result = json!({"mode":"notebook_extract","kind":"signal","targetKind":"signal",
        "expectedVersion":revision.version,"expectedProjectDigest":revision.project_digest,
        "cellCount":1,"previewDigest":digest,"valid":true,"notTaken":[],"conflicts":[],
        "createPayload":{"kind":"signal","code":"pass","mode":"code"}});
    let mut stale = result.clone();
    stale["expectedVersion"] = json!(revision.version + 1);
    assert!(ok(&mut p, &req, stale));
    assert!(p.feed().notebook_extract.is_none());
    assert!(p.submit(create(None)).is_err());
    p.submit(validate(None)).unwrap();
    let req = get(&mut p, |c| {
        matches!(c, Command::ValidateNotebookExtract { .. })
    });
    assert!(ok(&mut p, &req, result));
    assert!(p.submit(create(Some(vec!["c1".into()]))).is_err());
    p.set_draft_dirty(true);
    assert!(p.submit(create(None)).is_err());
    p.set_draft_dirty(false);
    p.submit(create(None)).unwrap();
    let req = get(&mut p, Command::is_write);
    assert_eq!(
        req.command.wire(),
        Wire::Action {
            name: "quant.create_object".into(),
            input: json!({"kind":"signal","name":"Extracted","fromNotebook":{"objectId":"note",
            "expectedVersion":revision.version,"expectedProjectDigest":revision.project_digest,"previewDigest":digest}})
        }
    );
    let mut receipt = object("created", 1);
    receipt["kind"] = json!("signal");
    receipt["notTaken"] = json!(["reference"]);
    assert!(ok(&mut p, &req, receipt));
    assert_eq!(
        p.target(),
        &Target::Object {
            object_id: "created".into()
        }
    );
    assert_eq!(
        p.feed().notebook_extract_created.as_ref().unwrap()["notTaken"],
        json!(["reference"])
    );
    assert!(p.feed().notebook_extract.is_none());
}

#[test]
fn signal_factor_edits_exact_order_and_preflight_revision() {
    let mut p = p(json!({}));
    p.take_requests();
    p.navigate(Target::Object {
        object_id: "sig".into(),
    })
    .unwrap();
    let read = get(&mut p, |c| {
        matches!(
            c,
            Command::ReadObject {
                part: ObjectPart::Summary,
                ..
            }
        )
    });
    let mut row = object("sig", 2);
    row["kind"] = json!("signal");
    row["mode"] = json!("multi_factor");
    row["settings"] =
        json!({"params":{"inputs":[{"versionId":"sv_old","name":"Old"}],"weighting":"equal"}});
    assert!(ok(&mut p, &read, row.clone()));
    let rv = p.feed().detail.as_ref().unwrap().revision().unwrap();
    let edit = |old: Option<&str>, new: Option<&str>| Command::SignalFactorEdit {
        object_id: "sig".into(),
        revision: rv.clone(),
        old_version_id: old.map(str::to_owned),
        new_version_id: new.map(str::to_owned),
        params: None,
    };
    assert!(p.submit(edit(None, Some("sv_new"))).is_err());
    p.submit(Command::BrowseBindingLibrary {
        object_id: "sig".into(),
        kind: BindingLibraryKind::Signal,
        query: String::new(),
        cursor: None,
        version_id: Some("sv_new".into()),
    })
    .unwrap();
    let read = get(&mut p, |c| {
        matches!(c, Command::BrowseBindingLibrary { .. })
    });
    assert!(ok(
        &mut p,
        &read,
        json!({"item":{"kind":"signal","itemId":"item_new","name":"New"},
        "selectedVersion":{"versionId":"sv_new","version":2}})
    ));
    assert!(p.submit(edit(Some("unknown"), Some("sv_new"))).is_err());
    p.submit(edit(Some("sv_old"), Some("sv_new"))).unwrap();
    let write = get(&mut p, Command::is_write);
    let expected = json!([{"versionId":"sv_new","name":"New","itemId":"item_new","version":2}]);
    assert_eq!(
        write.command.wire(),
        Wire::Action {
            name: "quant.update_object".into(),
            input: json!({
        "objectId":"sig","expectedVersion":2,"expectedProjectDigest":"digest","params":{"inputs":expected}})
        }
    );
    row["version"] = json!(3);
    row["settings"]["params"]["inputs"] = expected;
    row["refs"] = json!([{"bindingKind":"multi_factor:0","versionId":"sv_new"}]);
    assert!(ok(&mut p, &write, row.clone()));
    assert!(p.unknown().is_none());
    let rev = p.feed().detail.as_ref().unwrap().revision().unwrap();
    assert!(
        p.submit(Command::SignalInputPreflight {
            object_id: "sig".into(),
            revision: rv
        })
        .is_err()
    );
    p.take_requests();
    p.submit(Command::SignalInputPreflight {
        object_id: "sig".into(),
        revision: rev.clone(),
    })
    .unwrap();
    let req = get(&mut p, |c| {
        matches!(c, Command::SignalInputPreflight { .. })
    });
    assert_eq!(
        req.command.wire(),
        Wire::Action {
            name: "quant.validate_object".into(),
            input: json!({"objectId":"sig","mode":"signal_inputs"})
        }
    );
    p.set_draft_dirty(true);
    assert!(!ok(
        &mut p,
        &req,
        json!({"mode":"signal_inputs","valid":true,"issues":[]})
    ));
    assert!(p.feed().signal_preflight.is_none());
}
