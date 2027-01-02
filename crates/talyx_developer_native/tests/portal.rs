use serde_json::json;
use talyx_developer_native::{
    Error, HandoffKind, ModuleOperation, Outcome, Reply, Request, Scope, Workbench,
    module_identifier,
};
fn scope() -> Scope {
    Scope {
        workspace_id: "w".into(),
        panel_id: "d".into(),
        mount_id: "m".into(),
        module_generation: 1,
        epoch: 1,
    }
}
fn ok(w: &mut Workbench, r: Request, value: serde_json::Value) {
    assert!(w.complete(Reply {
        scope: r.scope,
        id: r.id,
        outcome: Outcome::Ok { value }
    }));
}
fn model() -> Workbench {
    let mut w = Workbench::new(scope(), json!({})).unwrap();
    w.start_restore().unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        json!({"projects":[{"projectId":"p","rootIdentity":"a:b","rootUri":"file:///fixture","root":"/fixture","contextId":"project:p","name":"Fixture","status":"available"}]}),
    );
    assert!(w.take_request().is_none());
    w
}
#[test]
fn module_ids_match_default_identifier_rule() {
    assert_eq!(module_identifier("123  Native Signals!"), "native_signals");
    assert_eq!(module_identifier("你好"), "");
    assert_eq!(module_identifier("a--b__C"), "a_b_c");
}
#[test]
fn original_platform_handoff_is_exact_once_not_self_executed() {
    let mut w = model();
    w.module_status("p").unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        json!({"module":{"id":"fixture","name":"Fixture","directory":"/fixture","installed":false},"runtime":null}),
    );
    assert!(
        w.request_module_operation("p", ModuleOperation::Use, false)
            .is_err()
    );
    w.request_module_operation("p", ModuleOperation::Use, true)
        .unwrap();
    let h = w.take_handoff().unwrap();
    assert!(matches!(h.operation,HandoffKind::Install{module_id,..} if module_id=="fixture"));
    assert!(w.take_handoff().is_none() && w.take_request().is_none());
    assert!(w.refresh_portal().is_err());
    let error = || Outcome::Error {
        error: Error {
            code: "cancelled".into(),
            message: "no authorization".into(),
            outcome_unknown: false,
        },
    };
    assert!(!w.complete_handoff(
        &Scope {
            epoch: 0,
            ..scope()
        },
        h.id,
        error()
    ));
    assert!(w.complete_handoff(&scope(), h.id, error()));
    assert!(!w.complete_handoff(&scope(), h.id, error()));
    assert!(w.take_handoff().is_none());
}
#[test]
fn portal_only_opens_a_declared_entry_and_typed_target() {
    let mut w = model();
    w.refresh_portal().unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        json!({"templates":[],"projects":[],"externalModules":[],"entries":[{"provider":"quant:dev","moduleId":"quant","supportId":"dev","entryId":"entry","title":"Entry","help":"Help","category":"script"}]}),
    );
    assert!(w.open_portal_entry("invented", "entry").is_err());
    w.open_portal_entry("quant:dev", "entry").unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        json!({"openTarget":{"module":"quant","panelType":"main","objectId":"fixture"},"documentSource":null}),
    );
    assert!(
        matches!(w.take_handoff().unwrap().operation,HandoffKind::OpenTarget{target} if target.module=="quant"&&target.object_id=="fixture")
    );
    assert!(w.take_request().is_none());
}
#[test]
fn read_reference_catalog_and_logs_have_exact_platform_action_shapes() {
    use talyx_developer_native::Endpoint;
    let action = HandoffKind::Logs {
        module_id: "fixture".into(),
    }
    .read_action()
    .unwrap();
    assert!(
        matches!(action,Endpoint::Action{name,input} if name=="platform.modules.logs"&&input==json!({"id":"fixture","tail":300,"maxChars":12000}))
    );
    let action = HandoffKind::ReferenceGuide {
        module: "fixture".into(),
        topic: Some("guide".into()),
        cursor: 5,
    }
    .read_action()
    .unwrap();
    assert!(
        matches!(action,Endpoint::Action{name,input} if name=="platform.ai.guide"&&input==json!({"module":"fixture","topic":"guide","cursor":5}))
    );
    assert!(
        HandoffKind::Enable {
            module_id: "fixture".into()
        }
        .read_action()
        .is_none()
    );
    let mut w = model();
    w.module_status("p").unwrap();
    let r = w.take_request().unwrap();
    ok(
        &mut w,
        r,
        json!({"module":{"id":"fixture","name":"Fixture","directory":"/fixture","installed":false},"runtime":{"enabled":true,"state":"ready","problem":null,"source":"official"}}),
    );
    w.request_module_operation("p", ModuleOperation::Logs, true)
        .unwrap();
    let h = w.take_handoff().unwrap();
    assert!(w.complete_handoff(&scope(),h.id,Outcome::Ok{value:json!({"moduleId":"other","state":"ready","totalLines":0,"truncatedLines":0,"truncatedChars":false,"lines":[]})}));
    assert!(w.reference_state().logs.is_none());
    assert!(w.take_request().is_none());
    w.request_module_operation("p", ModuleOperation::Logs, true)
        .unwrap();
    let h = w.take_handoff().unwrap();
    assert!(w.complete_handoff(&scope(),h.id,Outcome::Ok{value:json!({"moduleId":"fixture","state":"ready","totalLines":2,"truncatedLines":1,"truncatedChars":false,"lines":[{"seq":2,"ts":"2027-01-02T00:00:00Z","text":"redacted startup"}]})}));
    assert_eq!(
        w.reference_state().logs.unwrap().text(),
        "[2027-01-02T00:00:00Z] redacted startup"
    );
    assert!(w.take_request().is_none());
}
#[test]
fn markdown_preserves_inert_code_tables_and_unicode() {
    use talyx_developer_native::{MarkdownBlock, markdown_blocks};
    let text = "---\nname: hidden\n---\n# 参考\n\n| A | B |\n| --- | --- |\n| `x|y` | a\\|b |\n\n```python\nprint('sample')\n```\n\n> [external](https://example.invalid)\n- list\n";
    let blocks = markdown_blocks(text);
    assert_eq!(blocks[0], MarkdownBlock::Heading(1, "参考".into()));
    assert_eq!(
        blocks[1],
        MarkdownBlock::Table(
            vec!["A".into(), "B".into()],
            vec![vec!["`x|y`".into(), "a|b".into()]]
        )
    );
    assert_eq!(
        blocks[2],
        MarkdownBlock::Code("python".into(), "print('sample')".into())
    );
    assert_eq!(
        blocks[3],
        MarkdownBlock::Quote("[external](https://example.invalid)".into())
    );
    assert_eq!(blocks[4], MarkdownBlock::List("-".into(), "list".into()));
}

#[test]
fn markdown_inline_link_is_inert_and_preserves_label() {
    use talyx_developer_native::{MarkdownInline, markdown_inlines};
    let tokens = markdown_inlines("α **bold** `code` *em* [label](https://example.invalid)");
    assert!(tokens.contains(&MarkdownInline::Strong("bold".into())));
    assert!(tokens.contains(&MarkdownInline::Code("code".into())));
    assert!(tokens.contains(&MarkdownInline::Emphasis("em".into())));
    assert!(tokens.contains(&MarkdownInline::Link {
        label: "label".into(),
        destination: "https://example.invalid".into()
    }));
}
