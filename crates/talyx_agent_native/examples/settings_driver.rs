//! Test-only native settings entry point. Never pass real credentials to this tool.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use talyx_agent_native::{AgentSettingsPane, SettingsController};

fn main() {
    let mut ctrl: Option<SettingsController> = None;
    let mut pane = AgentSettingsPane::new();
    let ctx = egui::Context::default();
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let v: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let mut accepted = Value::Null;
        let mut error = Value::Null;
        let mut shapes = Value::Null;
        match v["op"].as_str().unwrap() {
            "mount" => {
                ctrl = Some(
                    SettingsController::new(serde_json::from_value(v["scope"].clone()).unwrap())
                        .unwrap(),
                );
                pane = AgentSettingsPane::new();
            }
            op => {
                let c = ctrl.as_mut().unwrap();
                match op {
                    "accept" => {
                        if let Err(e) =
                            c.accept(serde_json::from_value(v["response"].clone()).unwrap())
                        {
                            error = json!(e);
                        }
                    }
                    "default" => {
                        accepted =
                            json!(c.set_default(v["key"].as_str().unwrap(), v["value"].clone()))
                    }
                    "reset" => accepted = json!(c.reset_default(v["key"].as_str().unwrap())),
                    "instructions" => {
                        accepted = json!(c.save_instructions(v["text"].as_str().unwrap()))
                    }
                    "bindFolder" => {
                        accepted = json!(c.bind_knowledge_folder(v["path"].as_str().unwrap()))
                    }
                    "folderAccess" => {
                        accepted = json!(c.set_folder_access(
                            v["id"].as_str().unwrap(),
                            v["writable"].as_bool().unwrap()
                        ))
                    }
                    "unbindFolder" => accepted = json!(c.unbind_folder(v["id"].as_str().unwrap())),
                    "usage" => {
                        accepted =
                            json!(c.select_usage(v["group"].as_str().unwrap(), v["month"].as_str()))
                    }
                    "limit" => accepted = json!(c.spending_limit(v["limit"].as_str())),
                    "search" => {
                        accepted = json!(c.configure_search(
                            v["mode"].as_str().unwrap(),
                            v["source"].as_str().unwrap()
                        ))
                    }
                    // Metadata-only fixture operations, no key or external delivery.
                    "addOfficial" => {
                        accepted = json!(c.add_official_connection(
                            v["provider"].as_str().unwrap(),
                            v["site"].as_str()
                        ))
                    }
                    "addRelay" => {
                        accepted = json!(c.add_relay_connection(
                            v["name"].as_str().unwrap(),
                            v["protocol"].as_str().unwrap(),
                            v["baseUrl"].as_str().unwrap()
                        ))
                    }
                    "addProfileModel" => {
                        accepted = json!(c.add_profile_model(
                            v["connectionId"].as_str().unwrap(),
                            v["model"].as_str().unwrap(),
                            v["profileProvider"].as_str(),
                            v["profileModel"].as_str(),
                            v["window"].as_u64(),
                            v["output"].as_u64()
                        ))
                    }
                    "editFixtureModel" => {
                        let id = v["id"].as_str().unwrap();
                        let model = c.settings.as_ref().unwrap()["models"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|m| m["id"] == id)
                            .unwrap();
                        let mut draft =
                            talyx_agent_native::provider::ModelEditDraft::from_model(model)
                                .unwrap();
                        draft.window = "4096".into();
                        draft.output = "1024".into();
                        draft.input_price = "0.123".into();
                        draft.output_price = "0.456".into();
                        draft.cache_read = "0.001".into();
                        draft.tools = Some(true);
                        draft.images = Some(false);
                        draft.pdf = Some(false);
                        draft.show_price = true;
                        accepted = json!(c.edit_model_overrides(&draft));
                    }
                    "frame" => {
                        let raw = egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1000., 700.),
                            )),
                            ..Default::default()
                        };
                        let mut frame = ctx.run_ui(raw, |ui| pane.show(ui, c));
                        shapes = json!(frame.shapes.len());
                        frame.textures_delta.clear();
                    }
                    _ => panic!("Unsupported test-only settings action"),
                }
            }
        }
        let c = ctrl.as_mut().unwrap();
        let requests = c.take_requests();
        assert!(
            requests.iter().all(|r| !matches!(
                r.operation.as_str(),
                "credential"
                    | "delete_credential"
                    | "discover_models"
                    | "test_connection"
                    | "refresh_profiles"
            )),
            "Real credential requests forbidden in fixture"
        );
        let result = json!({"requests":requests,"accepted":accepted,"error":error,"shapes":shapes,
            "scope":c.scope(),"page":c.page,"instructions":c.instructions,"folders":c.folders,"usage":c.usage,
            "spending":c.spending,"settings":c.settings});
        writeln!(output, "{result}").unwrap();
        output.flush().unwrap();
    }
}
