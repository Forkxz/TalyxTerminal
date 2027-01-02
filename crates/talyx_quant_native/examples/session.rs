//! Deterministic stdin/stdout embedding harness. The original Host test adapter
//! consumes requests and feeds authoritative replies. No networking in Rust.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use talyx_quant_native::*;
fn main() {
    let mut panel: Option<QuantPanel> = None;
    let ctx = egui::Context::default();
    for line in io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let v: Value = serde_json::from_str(&line).expect("JSON line");
        let mut shapes = None;
        let result: Result<(), String> = (|| {
            let op = v["op"].as_str().ok_or("Missing op")?;
            if op == "mount" {
                let scope =
                    serde_json::from_value(v["scope"].clone()).map_err(|e| e.to_string())?;
                let mut p = QuantPanel::new(scope, v["state"].clone())?;
                p.mount()?;
                panel = Some(p);
                return Ok(());
            }
            let p = panel.as_mut().ok_or("Not mounted")?;
            match op {
                "navigate" => p.accept_target(v["target"].as_str().ok_or("Missing target")?),
                "refresh" => p.refresh(),
                "poll_task" => p.poll_task(),
                "read_kernel" => p.read_kernel(),
                "library_values" => p.read_library_values(
                    v["start"].as_str().ok_or("Missing start")?.into(),
                    v["end"].as_str().ok_or("Missing end")?.into(),
                    v["as_of"].as_str().ok_or("Missing as-of")?.into(),
                    v["cursor"].as_str().map(str::to_owned),
                ),
                "cancel_task" => p.request_cancel_task(),
                "all" => p.set_all(v["value"].as_bool().ok_or("Missing all")?),
                "search" => p.search(
                    v["query"].as_str().unwrap_or("").into(),
                    serde_json::from_value(v["kind"].clone()).map_err(|e| e.to_string())?,
                    v["folder"].as_str().map(str::to_owned),
                ),
                "more" => p.more(),
                "more_object_part" => p.more_object_part(),
                "read_part" => p.read_part(
                    serde_json::from_value(v["part"].clone()).map_err(|e| e.to_string())?,
                ),
                "select_sweep_cell" => {
                    p.select_sweep_cell(v["cell"].as_u64().ok_or("Missing cell")?)
                }
                "run_part" => p.read_run_part(
                    serde_json::from_value(v["part"].clone()).map_err(|e| e.to_string())?,
                ),
                "run_table" => p.read_run_table(
                    serde_json::from_value(v["table"].clone()).map_err(|e| e.to_string())?,
                    v["cursor"].as_str().map(str::to_owned),
                ),
                "submit" => p.submit(
                    serde_json::from_value(v["command"].clone()).map_err(|e| e.to_string())?,
                ),
                "reply" => {
                    if !p.receive(
                        serde_json::from_value(v["reply"].clone()).map_err(|e| e.to_string())?,
                    ) {
                        return Err("Stale/foreign reply".into());
                    }
                    Ok(())
                }
                "dirty" => {
                    p.set_draft_dirty(v["value"].as_bool().ok_or("Missing dirty")?);
                    Ok(())
                }
                "reconcile" => p.reconcile_after_review(),
                "frame" => {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1120., 780.),
                        )),
                        ..Default::default()
                    };
                    let mut output = ctx.run_ui(input, |ui| {
                        p.show(ui);
                    });
                    shapes = Some(output.shapes.len());
                    output.textures_delta.clear(); // headless frame: no display backend
                    Ok(())
                }
                "dispose" => {
                    p.dispose();
                    Ok(())
                }
                _ => Err("Unknown op".into()),
            }
        })();
        let out = if let Some(p) = panel.as_mut() {
            let requests: Vec<Value> = p
                .take_requests()
                .into_iter()
                .map(|r| json!({"request":r,"wire":r.command.wire()}))
                .collect();
            json!({"ok":result.is_ok(),"error":result.err(),"panelError":p.error(),"unknown":p.unknown(),"state":p.capture_state(),"target":p.target(),"feed":p.feed(),"activeTask":p.active_task(),"requests":requests,"changes":p.take_state_changes(),"leave":p.prepare_leave("close"),"shapes":shapes})
        } else {
            json!({"ok":false,"error":result.err()})
        };
        println!("{out}");
        io::stdout().flush().unwrap();
    }
}
