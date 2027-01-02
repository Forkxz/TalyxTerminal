//! JSON-lines test driver for the genuine native Agent panel/controller. The Python
//! fixture, not this program, owns the original worker's private route authority.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use talyx_agent_native::{AgentController, AgentPane, Event, Mode, Scope};

fn main() {
    let mut controller: Option<AgentController> = None;
    let mut pane = AgentPane::new();
    let ctx = egui::Context::default();
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        let op = v["op"].as_str().unwrap();
        let mut accepted = Value::Null;
        let mut error = Value::Null;
        let mut shapes = Value::Null;
        if op == "mount" {
            let c = AgentController::new(
                serde_json::from_value(v["scope"].clone()).unwrap(),
                serde_json::from_value(v["state"].clone()).unwrap(),
            )
            .unwrap();
            controller = Some(c);
            pane = AgentPane::new();
        } else {
            let c = controller.as_mut().expect("mounted");
            match op {
                "accept" => {
                    if let Err(e) = c.accept(serde_json::from_value(v["response"].clone()).unwrap())
                    {
                        error = json!(e);
                    }
                }
                "select" => accepted = json!(c.select_conversation(v["id"].as_str().unwrap())),
                "openReference" => {
                    accepted = json!(
                        c.open_reference(v["card"].as_str().unwrap(), v["id"].as_str().unwrap())
                    )
                }
                "openSource" => {
                    accepted = json!(
                        c.open_source(v["card"].as_str().unwrap(), v["url"].as_str().unwrap())
                    )
                }
                "openTarget" => {
                    accepted = json!(c.open_card_target(
                        v["card"].as_str().unwrap(),
                        v.get("index").and_then(Value::as_u64).map(|n| n as usize)
                    ))
                }
                "openAttachment" => {
                    accepted = json!(
                        c.open_attachment(v["card"].as_str().unwrap(), v["id"].as_str().unwrap())
                    )
                }
                "rewrite" => {
                    accepted = json!(c.rewrite_chat(
                        v["card"].as_str().unwrap(),
                        v["text"].as_str().unwrap(),
                        v["undoChanges"].as_bool().unwrap()
                    ))
                }
                "selectChild" => accepted = json!(c.select_child(v["id"].as_str().unwrap())),
                "closeChild" => c.close_child(),
                "stopChild" => accepted = json!(c.stop_child(v["id"].as_str().unwrap())),
                "selectBot" => accepted = json!(c.select_bot(v["id"].as_str().unwrap())),
                "create" => accepted = json!(c.create(None)),
                "rename" => accepted = json!(c.update_title(v["title"].as_str().unwrap())),
                "pinned" => accepted = json!(c.set_pinned(v["value"].as_bool().unwrap())),
                "archived" => accepted = json!(c.set_archived(v["value"].as_bool().unwrap())),
                "mode" => c.set_mode(serde_json::from_value::<Mode>(v["mode"].clone()).unwrap()),
                "presence" => c.presence(
                    v["active"].as_bool().unwrap(),
                    v["visible"].as_bool().unwrap(),
                ),
                "send" => accepted = json!(c.send_text(v["text"].as_str().unwrap(), false)),
                "stop" => accepted = json!(c.stop()),
                "decide" => {
                    accepted = json!(c.decide(
                        v["id"].as_str().unwrap(),
                        v["version"].as_u64().unwrap(),
                        v["allow"].as_bool().unwrap()
                    ))
                }
                "botCreate" => {
                    accepted = json!(c.create_bot(
                        v["name"].as_str().unwrap(),
                        v["duty"].as_str().unwrap_or("")
                    ))
                }
                "groupCreate" => {
                    accepted = json!(c.create_group(
                        &serde_json::from_value::<Vec<String>>(v["members"].clone()).unwrap()
                    ))
                }
                "botModel" => accepted = json!(c.set_bot_model(v["model"].as_str().unwrap())),
                "experienceMode" => {
                    accepted = json!(
                        c.set_experience_mode(serde_json::from_value(v["mode"].clone()).unwrap())
                    )
                }
                "experienceFolders" => accepted = json!(c.load_experience_folders()),
                "experienceFolder" => {
                    accepted = json!(c.set_experience_folder(v["folder"].as_str().unwrap()))
                }
                "experienceOpen" => {
                    accepted =
                        json!(c.open_experience(serde_json::from_value(v["file"].clone()).unwrap()))
                }
                "experienceClose" => accepted = json!(c.close_experience()),
                "experienceBegin" => accepted = json!(c.begin_experience_edit()),
                "experienceDraft" => {
                    accepted = json!(c.edit_experience_draft(v["text"].as_str().unwrap()))
                }
                "experienceCancel" => accepted = json!(c.cancel_experience_edit()),
                "experienceSave" => accepted = json!(c.save_experience()),
                "experienceRollback" => {
                    accepted = json!(c.rollback_experience(v["backupId"].as_str().unwrap()))
                }
                "botRename" => accepted = json!(c.rename_bot(v["name"].as_str().unwrap())),
                "botDuty" => accepted = json!(c.change_bot_duty(v["duty"].as_str().unwrap())),
                "botPin" => accepted = json!(c.set_bot_pinned(v["value"].as_bool().unwrap())),
                "botHide" => accepted = json!(c.set_bot_hidden(v["value"].as_bool().unwrap())),
                "botDelete" => accepted = json!(c.delete_bot_entry()),
                "botSend" => accepted = json!(c.send_bot_text(v["text"].as_str().unwrap(), false)),
                "botStop" => accepted = json!(c.stop_bot()),
                "botSchedule" => {
                    accepted = json!(
                        c.save_bot_schedule(&serde_json::from_value(v["spec"].clone()).unwrap())
                    )
                }
                "routineEdit" => {
                    accepted = json!(c.edit_bot_routine(
                        v["id"].as_str().unwrap(),
                        v["name"].as_str().unwrap(),
                        v["instruction"].as_str().unwrap()
                    ))
                }
                "routineToggle" => {
                    accepted = json!(c.toggle_bot_routine(
                        v["id"].as_str().unwrap(),
                        v["active"].as_bool().unwrap()
                    ))
                }
                "routineDelete" => {
                    accepted = json!(c.delete_bot_routine(v["id"].as_str().unwrap()))
                }
                "botDecide" => {
                    accepted = json!(c.bot_decide(
                        v["id"].as_str().unwrap(),
                        v["version"].as_u64().unwrap(),
                        v["allow"].as_bool().unwrap()
                    ))
                }
                "searchChats" => c.search_chats(v["query"].as_str().unwrap()),
                "findFiles" => accepted = json!(c.find_files(v["query"].as_str().unwrap())),
                "attach" => accepted = json!(c.attach_file_choice(v["path"].as_str().unwrap())),
                // Entirely synthetic fixed fixture, never accepts paths or real user bytes.
                "pickFixtureText" => {
                    assert!(c.request_attachment_picker());
                    let intent = c.take_attachment_picker().expect("fixture picker");
                    assert!(c.accept_attachment_picker(
                        &intent,
                        "native-picker-fixture.txt".into(),
                        vec![b'x'; 128 * 1024 + 7]
                    ));
                    accepted = json!(c.upload_picked_attachment());
                }
                "removeAttachment" => {
                    accepted = json!(c.remove_attachment(v["id"].as_str().unwrap()))
                }
                "rules" => accepted = json!(c.load_permission_rules()),
                "revokeRule" => accepted = json!(c.revoke_permission(v["id"].as_str().unwrap())),
                "deleteChat" => accepted = json!(c.delete_chat()),
                "exportChat" => accepted = json!(c.export_chat()),
                "forkChat" => accepted = json!(c.fork_chat(v["id"].as_str().unwrap())),
                "earlier" => c.load_earlier(),
                "event" => {
                    let scope: Scope = serde_json::from_value(v["scope"].clone()).unwrap();
                    let e = match v["event"].as_str().unwrap() {
                        "conversation" => Event::ConversationChanged {
                            workspace_id: v["workspaceId"].as_str().unwrap().into(),
                            conversation_id: v["conversationId"].as_str().unwrap().into(),
                        },
                        "bots" => Event::BotsChanged {
                            workspace_id: v["workspaceId"].as_str().unwrap().into(),
                        },
                        "settings" => Event::SettingsChanged,
                        _ => Event::Reopen,
                    };
                    c.notify(&scope, e);
                }
                "frame" => {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1100., 700.),
                        )),
                        ..Default::default()
                    };
                    let mut output = ctx.run_ui(input, |ui| pane.show(ui, c));
                    shapes = json!(output.shapes.len());
                    // Headless shape test has no GPU texture consumer.
                    output.textures_delta.clear();
                }
                "leave" => c.leave(),
                _ => panic!("unknown driver operation"),
            }
        }
        let c = controller.as_mut().unwrap();
        let output = json!({"requests":c.take_requests(),"navigation":c.take_navigation(),"accepted":accepted,"error":error,"shapes":shapes,
            "state":c.capture_state(),"selected":c.selected(),"selectedBot":c.selected_bot(),"selectedChild":c.selected_child(),"childThread":c.child_thread,
            "conversations":c.conversations,"snapshot":c.snapshot,"bots":c.bots,"botThread":c.bot_thread,"busy":c.busy(),"files":c.files,"attachments":c.current_attachments(),"rules":c.permission_rules,"search":c.search_matches,"lastExport":c.last_export,"experience":c.experience_session(),"experienceFolders":c.experience_folders(),"unsavedExperience":c.unsaved_experience()});
        writeln!(out, "{output}").unwrap();
        out.flush().unwrap();
    }
}
