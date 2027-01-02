//! Disposable process harness: reads JSON intents and emits only typed requests
//! and local UI state. It never executes an action or opens a backend directly.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use talyx_developer_native::{
    DocumentChanged, DocumentViewProps, LanguageFeature, LanguageTicket, ProjectViewProps, Reply,
    Scope, Source, Workbench,
};
fn get<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or(format!("Missing {key}"))
}
fn run(model: &mut Option<Workbench>, v: Value) -> Result<Value, String> {
    let op = get(&v, "op")?;
    if op == "init" {
        let scope: Scope = serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
        *model = Some(Workbench::new(scope, v["state"].clone())?);
        return Ok(json!({}));
    }
    let app = model.as_mut().ok_or("Not initialized")?;
    let id = || get(&v, "id");
    match op {
        "restore" => app.start_restore()?,
        "projects" => app.refresh_projects()?,
        "open_project" => app.open_project(get(&v, "directory")?.into())?,
        "activate" => app.activate_project(id()?)?,
        "tree" => app.tree(get(&v, "project")?, get(&v, "path")?)?,
        "open_file" => app.open_tree_file(get(&v, "project")?, get(&v, "uri")?)?,
        "open_source" => {
            let source: Source =
                serde_json::from_value(v["source"].clone()).map_err(|e| e.to_string())?;
            app.open_source(source, v["reference"].as_bool().unwrap_or(false))?;
        }
        "target" => return Ok(json!({"accepted":app.accept_target(get(&v,"target")?)?})),
        "edit" => app.edit(id()?, get(&v, "text")?.into())?,
        "save" => app.save(id()?)?,
        "reconcile" => app.reread(id()?)?,
        "select" => app.select(id()?)?,
        "close" => return Ok(json!({"closed":app.request_close_tab(id()?)?})),
        "save_close" => app.save_and_close(id()?)?,
        "compare" => app.compare(id()?)?,
        "resolve" => {
            app.resolve_review(id()?, v["external"].as_bool().ok_or("Missing external")?)?
        }
        "prepare" => app.begin_prepare_save(get(&v, "submission")?.into())?,
        "finish" => {
            let scope: Scope =
                serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
            app.finish_workspace_save(
                &scope,
                get(&v, "submission")?,
                v["accepted"].as_bool().ok_or("Missing accepted")?,
            )?;
        }
        "on_saved" => {
            let scope: Scope =
                serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
            app.workspace_on_saved(&scope, get(&v, "submission")?)?;
        }
        "mount_editor" => {
            let props: DocumentViewProps =
                serde_json::from_value(v["props"].clone()).map_err(|e| e.to_string())?;
            app.mount_document_view(id()?.into(), get(&v, "group")?.into(), props)?;
        }
        "update_editor" => {
            let props: DocumentViewProps =
                serde_json::from_value(v["props"].clone()).map_err(|e| e.to_string())?;
            app.update_document_view(id()?, props)?;
        }
        "mount_project_view" => {
            let props: ProjectViewProps =
                serde_json::from_value(v["props"].clone()).map_err(|e| e.to_string())?;
            app.mount_project_view(id()?.into(), get(&v, "group")?.into(), props)?;
        }
        "update_project_view" => {
            let props: ProjectViewProps =
                serde_json::from_value(v["props"].clone()).map_err(|e| e.to_string())?;
            app.update_project_view(id()?, props)?;
        }
        "view_open_file" => app.view_open_file(id()?, get(&v, "uri")?)?,
        "view_select" => app.view_select(id()?, get(&v, "document")?)?,
        "view_edit" => app.view_edit(id()?, get(&v, "text")?.into())?,
        "view_save" => app.view_save(id()?)?,
        "view_events" => return Ok(json!(app.take_view_events(id()?)?)),
        "view_leave" => return Ok(json!(app.prepare_view_leave(id()?))),
        "unmount" => app.unmount_view(id()?)?,
        "recovery" => app.refresh_recovery()?,
        "open_recovery" => app.open_recovery(id()?)?,
        "discard_recovery" => app.discard_recovery(
            id()?,
            v["version"].as_u64().ok_or("Missing reviewed version")?,
            v["confirmed"].as_bool().unwrap_or(false),
        )?,
        "language" => app.enable_language(id()?)?,
        "language_stop" => app.disable_language(),
        "language_connected" => {
            let t: LanguageTicket =
                serde_json::from_value(v["ticket"].clone()).map_err(|e| e.to_string())?;
            return Ok(json!({"accepted":app.language_connected(&t)}));
        }
        "language_message" => {
            let t: LanguageTicket =
                serde_json::from_value(v["ticket"].clone()).map_err(|e| e.to_string())?;
            return Ok(json!({"accepted":app.language_message(&t,v["message"].clone())}));
        }
        "language_apply" => app.apply_language_completion(
            id()?,
            v["index"].as_u64().ok_or("Missing index")? as usize,
            v["confirmed"].as_bool().unwrap_or(false),
        )?,
        "language_feature" => {
            let f: LanguageFeature =
                serde_json::from_value(v["feature"].clone()).map_err(|e| e.to_string())?;
            app.request_language(
                id()?,
                v["cursor"].as_u64().ok_or("Missing cursor")? as usize,
                f,
            )?;
        }

        "language_command" => return Ok(json!(app.take_language_command())),
        "history" => app.history(id()?)?,
        "compare_revision" => app.compare_revision(id()?, get(&v, "revision")?)?,
        "restore_revision" => app.restore_revision(
            id()?,
            get(&v, "revision")?,
            v["confirmed"].as_bool().unwrap_or(false),
        )?,
        "compare_saved" => app.compare_saved(get(&v, "sourceKey")?)?,
        "keep_current" => app.keep_current_saved_conflict(get(&v, "sourceKey")?)?,
        "use_saved" => app.use_saved(
            get(&v, "sourceKey")?,
            v["confirmed"].as_bool().unwrap_or(false),
        )?,
        "portal" => app.refresh_portal()?,
        "help" => app.refresh_help()?,
        "more_help" => app.more_help()?,
        "open_help" => app.open_help(v["index"].as_u64().ok_or("Missing index")? as usize)?,
        "view_help" => app.view_help(v["index"].as_u64().ok_or("Missing index")? as usize)?,
        "reference_catalog" => app.refresh_reference_docs()?,
        "reference_item" => app.open_reference_item(
            v["group"].as_u64().ok_or("Missing group")? as usize,
            v["index"].as_u64().ok_or("Missing index")? as usize,
        )?,
        "reference_editor" => app.reference_open_editor()?,
        "reference_close" => app.close_reference()?,
        "logs_refresh" => app.refresh_module_logs()?,
        "portal_entry" => app.open_portal_entry(get(&v, "provider")?, get(&v, "entry")?)?,
        "portal_project" => app.open_portal_project(get(&v, "root")?)?,
        "create_module" => app.create_module(
            get(&v, "provider")?,
            get(&v, "template")?,
            get(&v, "name")?.into(),
            v["moduleId"].as_str().map(str::to_owned),
            v["author"].as_str().map(str::to_owned),
            v["confirmed"].as_bool().unwrap_or(false),
        )?,
        "module_status" => app.module_status(id()?)?,
        "save_project" => app.save_project(id()?)?,
        "package_module" => app.package_module(
            id()?,
            v["output"].as_str().map(str::to_owned),
            v["confirmed"].as_bool().unwrap_or(false),
        )?,
        "forget_project" => app.forget_project(id()?, v["confirmed"].as_bool().unwrap_or(false))?,
        "module_operation" => {
            let op = serde_json::from_value(v["operation"].clone()).map_err(|e| e.to_string())?;
            app.request_module_operation(id()?, op, v["confirmed"].as_bool().unwrap_or(false))?;
        }
        "take_handoff" => return Ok(json!(app.take_handoff())),
        "complete_handoff" => {
            let scope: Scope =
                serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
            let outcome =
                serde_json::from_value(v["outcome"].clone()).map_err(|e| e.to_string())?;
            return Ok(
                json!({"accepted":app.complete_handoff(&scope,v["handoffId"].as_u64().ok_or("Missing handoff id")?,outcome)}),
            );
        }
        "request" => return Ok(json!({"request":app.take_request()})),
        "reply" => {
            let r: Reply = serde_json::from_value(v["reply"].clone()).map_err(|e| e.to_string())?;
            return Ok(json!({"accepted":app.complete(r)}));
        }
        "document_event" => {
            let scope: Scope =
                serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
            let ev: DocumentChanged =
                serde_json::from_value(v["event"].clone()).map_err(|e| e.to_string())?;
            return Ok(json!({"accepted":app.document_changed(&scope,ev)}));
        }
        "projects_event" => {
            let scope: Scope =
                serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
            return Ok(json!({"accepted":app.projects_changed(&scope)}));
        }
        "state" => return Ok(json!(app.state())),
        "paint" | "paint_view" => {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1180., 760.),
                )),
                ..Default::default()
            };
            let mut error = None;
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    if op == "paint_view" {
                        if let Err(e) = app.paint_view(id().unwrap_or(""), ui) {
                            error = Some(e);
                        }
                    } else {
                        app.ui(ui);
                    }
                });
            });
            let shapes = out.shapes.len();
            let primitives = ctx.tessellate(out.shapes, out.pixels_per_point).len();
            out.textures_delta.clear();
            if let Some(error) = error {
                return Err(error);
            }
            return Ok(json!({"shapes":shapes,"primitives":primitives}));
        }
        _ => return Err("Unknown fixture intent".into()),
    }
    Ok(json!({}))
}
fn main() -> io::Result<()> {
    let mut model = None;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let reply = match serde_json::from_str::<Value>(&line)
            .map_err(|e| e.to_string())
            .and_then(|v| run(&mut model, v))
        {
            Ok(value) => json!({"ok":true,"value":value}),
            Err(error) => json!({"ok":false,"error":error}),
        };
        println!("{}", reply);
        io::stdout().flush()?;
    }
    Ok(())
}
