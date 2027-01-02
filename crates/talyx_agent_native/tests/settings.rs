use serde_json::{Value, json};
use talyx_agent_native::*;

fn scope(view: SettingsView, workspace: Option<&str>, level: Level) -> SettingsScope {
    SettingsScope {
        workspace_id: workspace.map(str::to_owned),
        view,
        view_id: "mounted-settings".into(),
        generation: 1,
        level,
    }
}
fn feed(c: &mut SettingsController, request: &SettingsRequest, value: Value) -> Result<(), String> {
    c.accept(SettingsResponse {
        id: request.id,
        scope: request.scope.clone(),
        result: Ok(value),
    })
}
#[test]
fn global_and_workspace_settings_have_distinct_original_authority() {
    assert!(
        SettingsController::new(scope(SettingsView::ChatsSettings, None, Level::Workspace))
            .is_err()
    );
    assert!(
        SettingsController::new(scope(
            SettingsView::ModelsSettings,
            Some("ws"),
            Level::Workspace
        ))
        .is_err()
    );
    let mut c = SettingsController::new(scope(
        SettingsView::GeneralSettings,
        Some("ws"),
        Level::Workspace,
    ))
    .unwrap();
    let req = c.take_requests();
    let read = req.iter().find(|r| r.operation == "read").unwrap();
    let page = req.iter().find(|r| r.operation == "page").unwrap();
    assert_eq!(page.value, json!({"scope":"workspace","kind":"general"}));
    assert!(
        c.accept(SettingsResponse {
            id: read.id,
            scope: scope(SettingsView::GeneralSettings, None, Level::Global),
            result: Ok(json!({"connections":[],"models":[]}))
        })
        .is_err()
    );
    feed(&mut c, read, json!({"connections":[],"models":[]})).unwrap();
    feed(
        &mut c,
        page,
        json!({"defaults":{"memoryTokens":2000},"overrides":{"memoryTokens":2000}}),
    )
    .unwrap();
    assert!(!c.set_default("defaultPermission", json!("full"))); // wrong view
    assert!(c.set_default("memoryTokens", json!(4000)));
    let save = c.take_requests().pop().unwrap();
    assert_eq!(save.operation, "set_defaults");
    assert_eq!(
        save.value,
        json!({"scope":"workspace","kind":"general","changes":{"memoryTokens":4000}})
    );
    assert_eq!(c.page.as_ref().unwrap()["defaults"]["memoryTokens"], 2000); // no optimism
    feed(&mut c, &save, json!({"memoryTokens":4000})).unwrap();
    assert_eq!(c.take_requests().len(), 2); // real refresh after mutation
}
#[test]
fn settings_credentials_can_only_use_actual_known_original_connection() {
    let mut c =
        SettingsController::new(scope(SettingsView::ModelsSettings, None, Level::Global)).unwrap();
    let req = c.take_requests().pop().unwrap();
    feed(&mut c,&req,json!({"connections":[{"id":"fixture","kind":"relay","secretRef":"model.fixture"}],"models":[]})).unwrap();
    assert!(!c.replace_connection_credential("unknown", "dummy fixture".into()));
    assert!(c.replace_connection_credential("fixture", "dummy fixture".into()));
    let req = c.take_requests().pop().unwrap();
    assert_eq!(req.operation, "credential");
    assert_eq!(req.value["reference"], "model.fixture");
    assert_eq!(req.value["connectionId"], "fixture");
}
#[test]
fn workspace_personalization_preserves_revision_and_scope() {
    let mut c = SettingsController::new(scope(
        SettingsView::PersonalizationSettings,
        Some("ws"),
        Level::Workspace,
    ))
    .unwrap();
    let requests = c.take_requests();
    for r in &requests {
        let v = match r.operation.as_str() {
            "read" => json!({"connections":[],"models":[]}),
            "instructions" => json!(""),
            _ => {
                json!({"items":[{"id":"global","workspaceId":null,"revision":1},{"id":"own","workspaceId":"ws","revision":2}],"nextOffset":null})
            }
        };
        feed(&mut c, r, v).unwrap();
    }
    assert!(!c.memory_edit("global", 1, "changed", false));
    assert!(!c.memory_edit("own", 1, "stale revision", false));
    assert!(c.memory_edit("own", 2, "new", false));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.value["expectedRevision"], 2);
}
#[test]
fn native_settings_actual_egui_shapes_and_no_unrequested_write() {
    let mut c =
        SettingsController::new(scope(SettingsView::GeneralSettings, None, Level::Global)).unwrap();
    for r in &c.take_requests() {
        let v = if r.operation == "read" {
            json!({"connections":[],"models":[]})
        } else {
            json!({"defaults":{"memoryEnabled":true,"memoryTokens":2000,"autoCompact":true,"compactAt":80,"idleCompact":false,"idleCompactMinutes":60},"overrides":{}})
        };
        feed(&mut c, r, v).unwrap();
    }
    let ctx = egui::Context::default();
    let mut pane = AgentSettingsPane::new();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000., 700.),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| pane.show(ui, &mut c));
    assert!(out.shapes.len() > 15);
    out.textures_delta.clear();
    assert!(c.take_requests().is_empty());
}

#[test]
fn original_official_relay_metadata_and_scoped_explicit_provider_operations() {
    let mut c =
        SettingsController::new(scope(SettingsView::ModelsSettings, None, Level::Global)).unwrap();
    let r = c.take_requests().pop().unwrap();
    feed(&mut c,&r,json!({"connections":[{"id":"local","kind":"local","providerId":"ollama","baseUrl":"http://127.0.0.1:11434","secretRef":null}],"models":[]})).unwrap();
    assert!(!c.add_official_connection("moonshotai", None));
    assert!(c.add_official_connection("moonshotai", Some("domestic")));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.operation, "put_connection");
    assert_eq!(r.value["baseUrl"], "https://api.moonshot.cn/v1");
    assert_eq!(r.value["secretRef"], "model.moonshotai-domestic");
    assert!(r.value.get("credential").is_none());
    feed(&mut c, &r, json!({})).unwrap();
    let read = c.take_requests().pop().unwrap();
    feed(&mut c,&read,json!({"connections":[{"id":"moonshotai-domestic","kind":"official","providerId":"moonshotai","secretRef":"model.moonshotai-domestic"},{"id":"local","kind":"local","providerId":"ollama","baseUrl":"http://127.0.0.1:11434","secretRef":null}],"models":[]})).unwrap();
    assert!(c.add_relay_connection("Fixture relay", "anthropic", "https://fixture.invalid/api/"));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.value["baseUrl"], "https://fixture.invalid/api");
    feed(&mut c, &r, json!({})).unwrap();
    let read = c.take_requests().pop().unwrap();
    feed(&mut c,&read,json!({"connections":[{"id":"local","kind":"local","providerId":"ollama","baseUrl":"http://127.0.0.1:11434","secretRef":null},{"id":"fixture-relay","kind":"relay","providerId":"anthropic","secretRef":"model.fixture-relay"}],"models":[{"id":"local/model","connectionId":"local","model":"fixture","overrides":{"id":"local/model","connectionId":"local","model":"fixture"},"searchMode":"talyx"}]})).unwrap();
    assert!(!c.discover_local_models("fixture-relay"));
    assert!(c.discover_local_models("local"));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.operation, "discover_models");
    assert_eq!(
        r.value,
        json!({"kind":"ollama","baseUrl":"http://127.0.0.1:11434"})
    );
    feed(
        &mut c,
        &r,
        json!({"kind":"ollama","state":"available","models":[{"model":"fixture","contextWindow":4096,"tools":true}]}),
    )
    .unwrap(); // inert receipt, no actual network
    assert!(c.load_provider_profiles("anthropic"));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.operation, "profiles");
    feed(
        &mut c,
        &r,
        json!({"items":[{"model":"fixture","profile":{}}],"nextOffset":null}),
    )
    .unwrap();
    assert_eq!(c.provider_profiles.len(), 1);
    assert!(!c.test_original_model("foreign", false));
    assert!(c.test_original_model("local/model", false));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.operation, "test_connection");
    assert_eq!(r.value, json!({"modelId":"local/model","testSearch":false}));
    // Explicit synthetic receipt only. No external model/tool/search.
    feed(
        &mut c,
        &r,
        json!({"state":"tested","checks":{"connection":{"state":"passed"}}}),
    )
    .unwrap();
    let read = c.take_requests().pop().unwrap();
    feed(&mut c,&read,json!({"connections":[{"id":"local","kind":"local","providerId":"ollama"}],"models":[{"id":"local/model","connectionId":"local","model":"fixture","overrides":{"id":"local/model","connectionId":"local","model":"fixture"},"searchMode":"talyx"}]})).unwrap();
    let mut draft = talyx_agent_native::provider::ModelEditDraft::from_model(
        &c.settings.as_ref().unwrap()["models"][0],
    )
    .unwrap();
    draft.window = "4096".into();
    draft.output = "1024".into();
    draft.input_price = "0.123".into();
    draft.output_price = "0.456".into();
    draft.cache_read = "0.001".into();
    draft.images = Some(false);
    assert!(c.edit_model_overrides(&draft));
    let r = c.take_requests().pop().unwrap();
    assert_eq!(r.operation, "put_model");
    assert_eq!(r.value["id"], "local/model");
    assert_eq!(r.value["price"]["cache_read"], "0.001");
    assert_eq!(r.value["images"], false);
    feed(&mut c, &r, json!({})).unwrap();
    let read = c.take_requests().pop().unwrap();
    feed(
        &mut c,
        &read,
        json!({"connections":[],"models":[{"id":"local/model"}]}),
    )
    .unwrap();
    assert!(c.test_original_model("local/model", false));
    let r = c.take_requests().pop().unwrap();
    assert!(c.cancel_model_test());
    let cancellation = c.take_cancellations().pop().unwrap();
    assert_eq!(cancellation.scope, r.scope);
    assert_eq!(cancellation.request_id, r.id);
    feed(&mut c, &r, json!({"state":"tested","checks":{}})).unwrap();
    assert!(c.model_test.is_none() && c.take_requests().is_empty());
}
