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
