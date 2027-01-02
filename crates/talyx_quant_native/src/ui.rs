use crate::*;
use egui::{Color32, ScrollArea, Ui};
use serde_json::{Map, Value, json};

fn string(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").into()
}
fn compact(v: &Value) -> String {
    match v {
        Value::Null => "—".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => v.to_string(),
    }
}
fn json_display(ui: &mut Ui, title: &str, v: &Value) {
    ui.collapsing(title, |ui| {
        let mut s = serde_json::to_string_pretty(v).unwrap_or_default();
        ui.add(
            egui::TextEdit::multiline(&mut s)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .interactive(false),
        );
    });
}
fn select_param(ui: &mut Ui, p: &mut Map<String, Value>, key: &str, label: &str, options: &[&str]) {
    let Some(old) = p.get(key).and_then(Value::as_str) else {
        return;
    };
    let mut next = old.to_owned();
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(("signal", key))
            .selected_text(&next)
            .show_ui(ui, |ui| {
                for option in options {
                    ui.selectable_value(&mut next, (*option).to_owned(), *option);
                }
            });
    });
    if next != old {
        p.insert(key.into(), json!(next));
    }
}
fn int_param(ui: &mut Ui, p: &mut Map<String, Value>, key: &str, label: &str, min: i64, max: i64) {
    let Some(old) = p.get(key).and_then(Value::as_i64) else {
        return;
    };
    let mut next = old;
    ui.horizontal(|ui| {
        ui.label(label);
        if ui
            .add(egui::DragValue::new(&mut next).range(min..=max))
            .changed()
        {
            p.insert(key.into(), json!(next));
        }
    });
}
fn float_param(
    ui: &mut Ui,
    p: &mut Map<String, Value>,
    key: &str,
    label: &str,
    min: f64,
    max: f64,
) {
    let Some(old) = p.get(key).and_then(Value::as_f64) else {
        return;
    };
    let mut next = old;
    ui.horizontal(|ui| {
        ui.label(label);
        if ui
            .add(egui::DragValue::new(&mut next).range(min..=max).speed(0.01))
            .changed()
        {
            p.insert(key.into(), json!(next));
        }
    });
}
fn table_cell<'a>(row: &'a Value, index: usize, column: &str) -> Option<&'a Value> {
    if row.is_array() {
        row.get(index)
    } else {
        row.get(column)
    }
}
fn data_table(ui: &mut Ui, v: &Value) {
    let Some(rows) = v
        .get("rows")
        .or_else(|| v.get("items"))
        .and_then(Value::as_array)
    else {
        json_display(ui, "Original result", v);
        return;
    };
    if rows.is_empty() {
        ui.label("No rows");
        return;
    }
    let mut columns: Vec<String> = v
        .get("columns")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .or_else(|| v.get("name").and_then(Value::as_str).map(str::to_owned))
                })
                .collect()
        })
        .unwrap_or_default();
    if columns.is_empty() {
        columns = rows[0]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
    }
    if columns.is_empty() {
        json_display(ui, "Original rows", v);
        return;
    }
    ScrollArea::horizontal().show(ui, |ui| {
        egui::Grid::new("quant_table").striped(true).show(ui, |ui| {
            for c in &columns {
                ui.strong(c);
            }
            ui.end_row();
            for row in rows {
                for (index, c) in columns.iter().enumerate() {
                    let value = table_cell(row, index, c);
                    ui.label(compact(value.unwrap_or(&Value::Null)));
                }
                ui.end_row();
            }
        });
    });
}
fn row_action(ui: &mut Ui, row: &ObjectRow) -> bool {
    let click = ui.selectable_label(false, &row.name).clicked();
    ui.label(row.kind.label());
    ui.label(row.folder.as_deref().unwrap_or("—"));
    ui.label(format!("v{}", row.version));
    let rep = row.representative_run.as_ref().or(row.latest_run.as_ref());
    ui.label(
        rep.and_then(|r| r.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("—"),
    );
    ui.end_row();
    click
}
fn parse_map(s: &str) -> Result<Map<String, Value>, String> {
    serde_json::from_str::<Value>(s)
        .map_err(|e| e.to_string())?
        .as_object()
        .cloned()
        .ok_or("Expected JSON object".into())
}
impl QuantPanel {
    /// Draw the real module view into the caller's Dock pane. No native window,
    /// transport or Host state is created by this function.
    pub fn show(&mut self, ui: &mut Ui) {
        ui.push_id(self.scope().panel_id.clone(),|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.heading("Quant");
                for (name,t) in [("Home",Target::Home),("Objects",Target::Objects),("Library",Target::Library{item_id:None,version_id:None}),("Packages",Target::Packages)] {
                    if ui.selectable_label(self.target()==&t,name).clicked(){let res=self.navigate(t);self.report(res);}
                }
                if ui.button("Refresh").clicked(){let res=self.refresh();self.report(res);}
                let mut all=self.all();if ui.checkbox(&mut all,"All workspaces").changed(){let res=self.set_all(all);self.report(res);}
                if ui.button("Open original Quant…").on_hover_text("Shell compatibility path for workflows not yet migrated").clicked(){let res=self.submit(Command::OpenCompatibility{state:self.capture_state()});self.report(res);}
            });
            if let Some(e)=self.error.clone(){ui.colored_label(Color32::from_rgb(240,130,108),e);}
            if let Some(e)=self.unknown.clone(){ui.colored_label(Color32::from_rgb(235,180,85),format!("Uncertain action: {e}. Check original worker before reloading."));if ui.button("I reviewed the original state · reload").clicked(){let res=self.reconcile_after_review();self.report(res);}}
            if let Some(task)=self.active_task().cloned() {
                ui.group(|ui|{
                    ui.strong("Original Quant task");
                    let stage=task.progress.get("stage").and_then(Value::as_str).unwrap_or("Requested");
                    ui.horizontal(|ui|{ui.spinner();ui.label(stage);if let Some(msg)=task.progress.get("message").and_then(Value::as_str){ui.label(msg);}});
                    if let Some(p)=task.progress.get("progress").or_else(||task.progress.get("pct")).and_then(Value::as_f64).filter(|p|p.is_finite()&&(0.0..=1.0).contains(p)){ui.add(egui::ProgressBar::new(p as f32).show_percentage());}
                    if task.cancel_attempted{ui.label(if task.cancel_uncertain{"Cancellation response uncertain; observing original state."}else{"Cancellation requested; awaiting original terminal state."});}
                    ui.horizontal(|ui|{
                        if ui.button("Check task").clicked(){let res=self.poll_task();self.report(res);}
                        if ui.add_enabled(!task.cancel_attempted&&!task.status_unavailable,egui::Button::new("Request cancellation")).clicked(){let res=self.request_cancel_task();self.report(res);}
                    });
                });
                // Retained task observation only: no automatic retry of execution or cancellation.
                let now=ui.input(|i|i.time);
                if !task.status_unavailable && now-self.ui.last_task_poll>=0.3 {
                    self.ui.last_task_poll=now;
                    let res=self.poll_task();self.report(res);
                }
                if !task.status_unavailable {ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));}
            } else if self.busy(){ui.horizontal(|ui|{ui.spinner();ui.label("Waiting for authoritative result…");});}
            if self.reading(){ui.horizontal(|ui|{ui.spinner();ui.label("Loading research…");});}
            if self.draft_dirty(){ui.colored_label(Color32::from_rgb(235,180,85),"Unsaved edit — save or discard before leaving.");}
            ui.separator();
            ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|match self.target().clone(){
                Target::Home=>self.home_ui(ui),
                Target::Objects=>self.objects_ui(ui),
                Target::Object{object_id}=>self.object_ui(ui,&object_id),
                Target::Run{run_id,..}=>self.run_ui(ui,&run_id),
                Target::Library{item_id,version_id}=>self.library_ui(ui,item_id.as_deref(),version_id.as_deref()),
                Target::Packages=>{ui.heading("Optional and research packages");if let Some(v)=self.feed().packages.as_ref(){data_table(ui,v);json_display(ui,"Package status",v);}ui.label("Installation and removal use original Quant; no package installation is initiated by this panel.");},
            });
            if let Some(command)=self.ui.confirm.clone(){
                ui.separator();ui.group(|ui|{
                    let wire=command.wire();
                    ui.strong("Review action");ui.label(match &command {
                        Command::DeleteObject{..}=>"Delete this research object and its project, using original Quant’s undo backup.",
                        Command::DeleteCell{..}=>"Delete this notebook cell.",
                        Command::CreateNotebookExtract{..}=>"Create a separate saved research object from the reviewed Notebook extraction. Original Quant revalidates the exact source revision and preview; no code executes and the notebook is unchanged.",
                        Command::UpdateObject{patch,..} if patch.write_as_code==Some(true)=>"Convert this saved signal formula to equivalent original generated code. The original Quant worker preserves its prior mode configuration.",
                        Command::UpdateObject{patch,..} if patch.mode.is_some()=> "Switch only the saved research mode. Original Quant retains inactive parameter settings and supplies the new mode defaults.",
                        Command::UpdateObject{patch,..} if patch.library_inputs.is_some()=> "Change this exact saved code-Signal input reference. Original Quant checks immutable snapshot existence, kind and references.",
                        Command::SignalFactorEdit{..}=>"Review this exact immutable factor add, remove or replacement. The original worker validates and updates ordered references.",
                        Command::AllocationPoolEdit{..}=>"Modify one immutable strategy-return pool row. Review the exact original pool patch, including any removed obsolete group limits; original Quant validates fees, budget and references.",

                        Command::ExpandCell{..}=>"Generate the selected completed sweep cell report from its original frozen inputs. No automatic data fills or purchases.",
                        Command::PublishImport{..}=>"Publish this preview as an original immutable snapshot. Original Quant revalidates the workspace file and every explicit resolution.",
                        Command::RerunSnapshot{..}=>"Rerun the exact original stored source version. This executes preserved research code and can request configured Market data under original permissions.",
                        Command::PublishRun{..}=>"Publish the completed research result as an original global immutable Quant Library snapshot. Only the selected run/cell is used.",
                        Command::RunCell{..}=>"Execute the current saved Python cell in the original notebook kernel. It can change variables and produce files; unsaved drafts are not executed. No automatic retry.",
                        Command::ControlKernel{op:KernelOp::Restart|KernelOp::Stop,..}=>"Stop or restart this exact original notebook kernel. Its in-memory variables will be discarded.",
                        Command::ControlKernel{..}=>"Interrupt only this exact current session/execution.",
                        Command::StartRun{..}|Command::StartSweep{..}|Command::StartWalk{..}=>"Run the saved research using existing cached data. No automatic data purchases or fills.",
                        Command::CancelRun{..}=>"Request cancellation through original Quant.",
                        _=>"Submit this change to the original Quant worker.",
                    });
                    ui.collapsing("Request details",|ui|ui.monospace(serde_json::to_string_pretty(&wire).unwrap_or_default()));
                    ui.horizontal(|ui|{if ui.button("Confirm").clicked(){self.ui.confirm=None;let res=self.submit(command);self.report(res);}if ui.button("Keep editing / Cancel").clicked(){self.ui.confirm=None;}});
                });
            }
        });
    }
    fn home_ui(&mut self, ui: &mut Ui) {
        ui.heading("Research");
        ui.label("Write, run and compare research.");
        let home = self.feed().home.clone();
        let presets = self.feed().presets.clone();
        ui.columns(2, |cols| {
            for (i, kind) in Kind::ALL.into_iter().enumerate() {
                cols[i % 2].group(|ui| {
                    ui.heading(kind.label());
                    let count = home.as_ref().and_then(|h| h["counts"][kind.key()].as_u64());
                    ui.label(
                        count
                            .map(|n| format!("{n} objects"))
                            .unwrap_or("Loading…".into()),
                    );
                    let matching: Vec<_> = presets
                        .iter()
                        .filter(|x| x.get("kind").and_then(Value::as_str) == Some(kind.key()))
                        .collect();
                    if ui.button("New research…").clicked() {
                        self.ui.new_kind = Some(kind);
                        self.ui.new_name.clear();
                        self.ui.preset = if kind == Kind::Strategy {
                            Some("strategy_ma_cross".into())
                        } else {
                            None
                        };
                    }
                    for p in matching.into_iter().take(3) {
                        let label = p
                            .get("label")
                            .or_else(|| p.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("Preset");
                        if ui.small_button(label).clicked() {
                            self.ui.new_kind = Some(kind);
                            self.ui.preset = Some(string(p, "id"));
                            self.ui.new_name.clear();
                        }
                    }
                });
            }
        });
        self.create_form(ui);
        ui.separator();
        ui.heading("Recently changed");
        if let Some(h) = home {
            if let Some(archive) = h
                .get("legacyArchive")
                .filter(|v| v.get("hasLegacyArchive").and_then(Value::as_bool) == Some(true))
            {
                ui.colored_label(
                    Color32::from_rgb(235, 180, 85),
                    format!("Previous Quant archive: {}", string(archive, "archivePath")),
                );
            }
            if let Some(rows) = h.get("recent").and_then(Value::as_array) {
                self.object_rows(
                    ui,
                    rows.iter()
                        .filter_map(|r| serde_json::from_value(r.clone()).ok())
                        .collect(),
                );
            }
        }
    }
    fn create_form(&mut self, ui: &mut Ui) {
        let Some(kind) = self.ui.new_kind else { return };
        ui.group(|ui| {
            ui.heading(format!("New {}", kind.label()));
            ui.horizontal(|ui| {
                ui.label("Name (optional)");
                ui.text_edit_singleline(&mut self.ui.new_name);
            });
            let presets = self.feed().presets.clone();
            egui::ComboBox::from_id_salt("quant_create_preset")
                .selected_text(self.ui.preset.as_deref().unwrap_or("Default"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.ui.preset, None, "Default");
                    for p in presets
                        .iter()
                        .filter(|v| v["kind"].as_str() == Some(kind.key()))
                    {
                        ui.selectable_value(
                            &mut self.ui.preset,
                            Some(string(p, "id")),
                            p.get("label").and_then(Value::as_str).unwrap_or("Preset"),
                        );
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Create"))
                    .clicked()
                {
                    let preset =
                        self.ui.preset.clone().or_else(|| {
                            (kind == Kind::Strategy).then(|| "strategy_ma_cross".into())
                        });
                    let name = (!self.ui.new_name.trim().is_empty())
                        .then(|| self.ui.new_name.trim().to_owned());
                    let res = self.submit(Command::CreateObject {
                        kind,
                        name,
                        folder: None,
                        preset,
                        copy_of: None,
                    });
                    if res.is_ok() {
                        self.ui.new_kind = None;
                    }
                    self.report(res);
                }
                if ui.button("Cancel").clicked() {
                    self.ui.new_kind = None;
                }
            });
        });
    }
    fn object_rows(&mut self, ui: &mut Ui, rows: Vec<ObjectRow>) {
        if rows.is_empty() {
            ui.label("No research objects in this view.");
            return;
        }
        let mut open = None;
        egui::Grid::new("quant_objects")
            .striped(true)
            .show(ui, |ui| {
                for h in ["Name", "Kind", "Folder", "Revision", "Run"] {
                    ui.strong(h);
                }
                ui.end_row();
                for row in &rows {
                    if row_action(ui, row) {
                        open = Some(row.object_id.clone());
                    }
                }
            });
        if let Some(object_id) = open {
            let res = self.navigate(Target::Object { object_id });
            self.report(res);
        }
    }
    fn objects_ui(&mut self, ui: &mut Ui) {
        ui.heading("Research objects");
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.ui.search);
            egui::ComboBox::from_id_salt("quant_kind")
                .selected_text(self.ui.kind.map(Kind::label).unwrap_or("All kinds"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.ui.kind, None, "All kinds");
                    for k in Kind::ALL {
                        ui.selectable_value(&mut self.ui.kind, Some(k), k.label());
                    }
                });
            let folders = self.feed().folders.clone();
            egui::ComboBox::from_id_salt("quant_folder")
                .selected_text(self.ui.folder.as_deref().unwrap_or("All folders"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.ui.folder, None, "All folders");
                    for f in folders {
                        let name = string(&f, "name");
                        if !name.is_empty() {
                            ui.selectable_value(&mut self.ui.folder, Some(name.clone()), name);
                        }
                    }
                });
            if ui.button("Search").clicked() {
                let res = self.search(self.ui.search.clone(), self.ui.kind, self.ui.folder.clone());
                self.report(res);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for k in Kind::ALL {
                if ui.small_button(format!("+ {}", k.label())).clicked() {
                    self.ui.new_kind = Some(k);
                    self.ui.new_name.clear();
                    self.ui.preset = None;
                }
            }
        });
        self.create_form(ui);
        ui.horizontal(|ui| {
            ui.label("Folder");
            ui.text_edit_singleline(&mut self.ui.new_folder);
            if ui
                .add_enabled(
                    self.ui.kind.is_some() && !self.ui.new_folder.trim().is_empty(),
                    egui::Button::new("Create folder"),
                )
                .clicked()
            {
                let res = self.submit(Command::CreateFolder {
                    kind: self.ui.kind.unwrap(),
                    name: self.ui.new_folder.trim().to_owned(),
                });
                self.report(res);
            }
        });
        ui.label(format!(
            "{} of {} loaded",
            self.feed().objects.len(),
            self.feed()
                .objects_total
                .map(|n| n.to_string())
                .unwrap_or("—".into())
        ));
        self.object_rows(ui, self.feed().objects.clone());
        if self.feed().objects_next.is_some() && ui.button("Load more objects").clicked() {
            let res = self.more();
            self.report(res);
        }
    }
    fn object_ui(&mut self, ui: &mut Ui, id: &str) {
        let Some(row) = self.feed().detail.clone() else {
            ui.label("Opening original research object…");
            return;
        };
        if row.object_id != id {
            return;
        }
        ui.heading(&row.name);
        if let Some(receipt) = self.feed().notebook_extract_created.as_ref() {
            ui.label("Created from saved Notebook cells. Original Notebook unchanged.");
            json_display(ui, "Original extraction receipt / cells not taken", receipt);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(row.kind.label());
            ui.label(format!("Revision {}", row.version));
            ui.label(row.folder.as_deref().unwrap_or("No folder"));
            if row.workspace_id != self.scope().workspace_id {
                ui.colored_label(Color32::from_rgb(235, 180, 85), "Other workspace");
            }
        });
        let revision = row.revision();
        let edit_enabled = revision.is_some() && !self.busy();
        ui.add_enabled_ui(edit_enabled, |ui| {
            ui.horizontal(|ui| {
                ui.label("Name");
                if ui.text_edit_singleline(&mut self.ui.edit_name).changed() {
                    self.set_draft_dirty(true);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Folder");
                ui.text_edit_singleline(&mut self.ui.edit_folder);
                if ui.button("Move").clicked() {
                    let res = self.submit(Command::MoveObject {
                        object_id: id.into(),
                        revision: revision.clone().unwrap(),
                        folder: (!self.ui.edit_folder.trim().is_empty())
                            .then(|| self.ui.edit_folder.trim().to_owned()),
                    });
                    self.report(res);
                }
            });
            if row.kind != Kind::Notebook {
                if matches!(row.kind,Kind::Signal|Kind::Allocation) {
                    ui.horizontal_wrapped(|ui|{
                        ui.label("Research mode");
                        for (label,mode) in [("Formula",ResearchMode::Formula),("Multi-factor",ResearchMode::MultiFactor),("Tabular ML",ResearchMode::TabularMl),("Standard",ResearchMode::Standard),("Code",ResearchMode::Code)] {
                            if mode.valid(row.kind)&&ui.add_enabled(!self.draft_dirty(),egui::Button::selectable(row.mode.as_deref()==Some(mode.key()),label)).clicked()&&row.mode.as_deref()!=Some(mode.key()) {
                                self.ui.confirm=Some(Command::UpdateObject{object_id:id.into(),revision:revision.clone().unwrap(),patch:ObjectPatch{mode:Some(mode),..Default::default()}});
                            }
                        }
                    });
                    if row.kind==Kind::Signal&&row.mode.as_deref()==Some("formula")&&ui.add_enabled(!self.draft_dirty(),egui::Button::new("Convert saved formula to code…")).clicked(){
                        self.ui.confirm=Some(Command::UpdateObject{object_id:id.into(),revision:revision.clone().unwrap(),patch:ObjectPatch{write_as_code:Some(true),..Default::default()}});
                    }
                }
                if row.kind==Kind::Strategy||row.mode.as_deref()==Some("code") {
                    ui.group(|ui|{
                        ui.strong("Original entry source");
                        let source=self.feed().source_read.clone().filter(|s|s.object_id==id&&Some(s.revision.clone())==revision);
                        if let Some(source)=source.as_ref().filter(|s|s.complete){
                            ui.label(&source.entry);
                            if ui.add(egui::TextEdit::multiline(&mut self.ui.code).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(14)).changed(){self.set_draft_dirty(true)}
                            if ui.button("Validate entry code").clicked(){let res=self.submit(Command::ValidateObject{object_id:id.into(),mode:ValidateMode::Code,text:self.ui.code.clone()});self.report(res);}
                        }else{
                            ui.label("Read all original source pages at this revision before editing the primary entry; additional project files are read-only here.");
                            if let Some(source)=source {ui.label(format!("Read {} / {} characters",source.received,source.total));}
                            if ui.add_enabled(!self.draft_dirty(),egui::Button::new("Read entry source")).clicked(){let res=self.read_part(ObjectPart::Code);self.report(res);}
                            if self.ui.section==Some(ObjectPart::Code)&&self.feed().object_part_cursor.is_some()&&ui.button("Continue original source pages").clicked(){let res=self.more_object_part();self.report(res);}
                        }
                    });
                }
                if let Some(rev)=revision.clone(){
                    if row.kind==Kind::Signal {
                        if row.mode.as_deref()==Some("multi_factor") {self.signal_factor_ui(ui,id,&row,rev.clone());}
                        else if matches!(row.mode.as_deref(),Some("formula"|"code"|"tabular_ml")) {self.binding_ui(ui,id,&row,rev.clone());}
                        if matches!(row.mode.as_deref(),Some("multi_factor"|"tabular_ml")) {
                            self.signal_settings_ui(ui,id,&row,rev.clone());
                        }
                    }
                    if row.kind==Kind::Allocation{self.allocation_pool_ui(ui,id,&row,rev);}
                }
                if row.mode.as_deref() == Some("formula") {
                    ui.strong("Formula");
                    if ui.text_edit_multiline(&mut self.ui.formula).changed() {
                        self.set_draft_dirty(true);
                    }
                    if ui.button("Validate formula").clicked() {
                        let res = self.submit(Command::ValidateObject {
                            object_id: id.into(),
                            mode: ValidateMode::Formula,
                            text: self.ui.formula.clone(),
                        });
                        self.report(res);
                    }
                }
                egui::CollapsingHeader::new("Research parameters")
                    .default_open(true)
                    .show(ui, |ui| {
                        if ui
                            .add(
                                egui::TextEdit::multiline(&mut self.ui.params)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            self.set_draft_dirty(true);
                        }
                    });
                egui::CollapsingHeader::new("Run settings").show(ui,|ui|{
                    if ui.add(egui::TextEdit::multiline(&mut self.ui.run_settings).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY)).changed(){self.set_draft_dirty(true)}
                });
                egui::CollapsingHeader::new("Data settings").show(ui, |ui| {
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.ui.data)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        self.set_draft_dirty(true);
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.draft_dirty(), egui::Button::new("Save edits"))
                    .clicked()
                {
                    let result = (|| {
                        let mut patch = ObjectPatch::default();
                        if self.ui.edit_name != row.name {
                            patch.name = Some(self.ui.edit_name.trim().into());
                        }
                        if row.kind != Kind::Notebook {
                            let p = parse_map(&self.ui.params)?;
                            if row.settings.get("params").cloned().unwrap_or(json!({}))
                                != Value::Object(p.clone())
                            {
                                patch.params = Some(p);
                            }
                            let d = parse_map(&self.ui.data)?;
                            if row.settings.get("data").cloned().unwrap_or(json!({}))
                                != Value::Object(d.clone())
                            {
                                patch.data = Some(d);
                            }
                            let run=parse_map(&self.ui.run_settings)?;
                            if row.settings.get("run").cloned().unwrap_or(json!({}))!=Value::Object(run.clone()){patch.run=Some(run);}
                            if row.kind==Kind::Strategy||row.mode.as_deref()==Some("code"){
                                if let Some(src)=self.feed().source_read.as_ref().filter(|s|s.complete&&s.object_id==id&&Some(s.revision.clone())==revision){
                                    if self.ui.code!=src.entry_text {patch.code=Some(self.ui.code.clone());}
                                }
                            }
                            if row.mode.as_deref() == Some("formula")
                                && row.settings.get("formula").and_then(Value::as_str)
                                    != Some(self.ui.formula.as_str())
                            {
                                patch.formula = Some(self.ui.formula.clone());
                            }
                        }
                        if patch.empty() {
                            return Err(
                                "No object-level changes; save notebook cells in the cell editor."
                                    .into(),
                            );
                        }
                        self.submit(Command::UpdateObject {
                            object_id: id.into(),
                            revision: revision.clone().unwrap(),
                            patch,
                        })
                    })();
                    self.report(result);
                }
                if ui
                    .add_enabled(
                        self.draft_dirty(),
                        egui::Button::new("Discard draft · reload"),
                    )
                    .clicked()
                {
                    self.set_draft_dirty(false);
                    let res = self.refresh();
                    self.report(res);
                }
                if ui.button("Duplicate").clicked() {
                    let res = self.submit(Command::CreateObject {
                        kind: row.kind,
                        name: None,
                        folder: None,
                        preset: None,
                        copy_of: Some(id.into()),
                    });
                    self.report(res);
                }
                if ui.button("Delete…").clicked() {
                    self.ui.confirm = Some(Command::DeleteObject {
                        object_id: id.into(),
                    });
                }
                if row.kind != Kind::Notebook
                    && ui
                        .add_enabled(
                            !self.draft_dirty(),
                            egui::Button::new("Run cached research…"),
                        )
                        .clicked()
                {
                    self.ui.confirm = Some(Command::StartRun {
                        object_id: id.into(),
                        cache_only: true,
                    });
                }
            });
        });
        if matches!(row.kind, Kind::Strategy | Kind::Allocation)
            && row.workspace_id == self.scope().workspace_id
        {
            self.run_modes_ui(ui, id, row.kind);
        }
        if let Some(v) = self.feed().validation.as_ref() {
            if v.get("valid").and_then(Value::as_bool) == Some(true) {
                ui.colored_label(Color32::from_rgb(100, 200, 140), "Validation passed");
            } else {
                ui.colored_label(
                    Color32::from_rgb(240, 130, 108),
                    "Validation reported errors",
                );
            }
            json_display(ui, "Validation details", v);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let parts = if row.kind == Kind::Notebook {
                vec![
                    ("Cells", ObjectPart::Notebook),
                    ("Kernel status", ObjectPart::Kernel),
                ]
            } else {
                vec![
                    ("Parameters/options", ObjectPart::Options),
                    ("Source", ObjectPart::Code),
                    ("Data defaults", ObjectPart::DataDefaults),
                ]
            };
            for (label, part) in parts {
                if ui.small_button(label).clicked() {
                    let res = self.read_part(part);
                    self.report(res);
                }
            }
        });
        if let Some(part) = self.feed().object_part.clone() {
            if part["part"].as_str() == Some("notebook") {
                self.cells_ui(ui, id, &part, revision);
            } else {
                json_display(ui, "Original result (read only)", &part);
            }
            if self.feed().object_part_cursor.is_some() && ui.button("Next page").clicked() {
                let res = self.more_object_part();
                self.report(res);
            }
        }
        ui.separator();
        ui.heading("Runs");
        self.runs_ui(ui);
        if let Some(r) = row.representative_run.as_ref() {
            if let Some(rid) = r.get("runId").and_then(Value::as_str) {
                if ui.button("Representative run").clicked() {
                    let res = self.navigate(Target::Run {
                        run_id: rid.into(),
                        cell: None,
                        compare_to: None,
                    });
                    self.report(res);
                }
            }
        }
    }
    fn signal_factor_ui(&mut self, ui: &mut Ui, id: &str, row: &ObjectRow, revision: Revision) {
        ui.collapsing("Multi-factor immutable inputs", |ui| {
            ui.label("Choose exact original Library snapshot version. Replace only the selected factor or add a new input.");
            let command = |old:Option<String>,new:Option<String>| Command::SignalFactorEdit {
                object_id:id.into(), revision:revision.clone(), old_version_id:old, new_version_id:new, params:None,
            };
            ui.add_enabled_ui(!self.draft_dirty() && !self.busy(), |ui| {
                let inspected=self.feed().binding_library.as_ref().and_then(|r|r["selectedVersion"]["versionId"].as_str()).map(str::to_owned);
                if let Some(inputs)=row.settings["params"]["inputs"].as_array() {
                    for factor in inputs {if let Some(version)=factor["versionId"].as_str() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} · {}", string(factor,"name"), version));
                            if ui.button("Remove…").clicked(){
                                let mut c=command(Some(version.into()),None);
                                if let Command::SignalFactorEdit{params,..}=&mut c {
                                    match self.signal_factor_params(Some(version),None) {Ok(p)=>{*params=Some(p);self.ui.confirm=Some(c)},Err(e)=>self.report(Err(e))}
                                }
                            }
                            if let Some(new)=inspected.as_deref().filter(|new|*new!=version) {
                                if ui.button("Replace with inspected version…").clicked(){
                                    let mut c=command(Some(version.into()),Some(new.into()));
                                    if let Command::SignalFactorEdit{params,..}=&mut c {
                                        match self.signal_factor_params(Some(version),Some(new)){Ok(p)=>{*params=Some(p);self.ui.confirm=Some(c)},Err(e)=>self.report(Err(e))}
                                    }
                                }
                            }
                        });
                    }}
                }
                let browse=|query:String,cursor:Option<String>,version_id:Option<String>|Command::BrowseBindingLibrary{object_id:id.into(),kind:BindingLibraryKind::Signal,query,cursor,version_id};
                ui.horizontal(|ui|{ui.text_edit_singleline(&mut self.ui.binding_search);if ui.button("Search original Signal Library").clicked(){let res=self.submit(browse(self.ui.binding_search.clone(),None,None));self.report(res);}});
                ui.horizontal(|ui|{ui.text_edit_singleline(&mut self.ui.binding_version);if ui.button("Inspect exact version").clicked(){let res=self.submit(browse(String::new(),None,Some(self.ui.binding_version.clone())));self.report(res);}});
                if let Some(result)=self.feed().binding_library.clone() {
                    if let Some(rows)=result["items"].as_array() {for item in rows{let version=string(item,"latestVersionId");if !version.is_empty() && ui.link(format!("{} · {}",string(item,"name"),version)).clicked(){let res=self.submit(browse(String::new(),None,Some(version)));self.report(res);}}
                        if let (Some(cursor),Some(query))=(result["nextCursor"].as_str(),self.feed().binding_query.clone()){if ui.button("More Signal snapshots").clicked(){let res=self.submit(browse(query,Some(cursor.into()),None));self.report(res);}}
                    }else if let Some(version)=result["selectedVersion"]["versionId"].as_str(){
                        ui.label(format!("{} · {}",string(&result["item"],"name"),version));
                        json_display(ui,"Original snapshot metadata",&result["selectedVersion"]);
                        if ui.button("Add inspected version…").clicked(){let mut c=command(None,Some(version.into()));
                            if let Command::SignalFactorEdit{params,..}=&mut c{match self.signal_factor_params(None,Some(version)){Ok(p)=>{*params=Some(p);self.ui.confirm=Some(c)},Err(e)=>self.report(Err(e))}}
                        }
                    }
                }
            });
        });
    }
    fn signal_settings_ui(&mut self, ui: &mut Ui, id: &str, row: &ObjectRow, revision: Revision) {
        ui.collapsing("Signal model settings and local preflight",|ui|{
            // UI changes the same draft map as the original generic editor,
            // preserving unknown keys and original Worker schema validation.
            if let Ok(mut params)=parse_map(&self.ui.params){
                let before=params.clone();
                if row.mode.as_deref()==Some("multi_factor") {
                    select_param(ui,&mut params,"weighting","Weighting",&["equal","rolling_ic","rolling_icir"]);
                    if params["weighting"]!="equal" {
                        int_param(ui,&mut params,"window","Rolling bars",2,2500);
                        int_param(ui,&mut params,"minValidDays","Minimum valid bars",1,1000);
                        select_param(ui,&mut params,"negativeIc","Negative IC",&["allow_flip","clip_zero"]);
                    }
                    float_param(ui,&mut params,"minCoverage","Minimum coverage",0.0,1.0);
                    select_param(ui,&mut params,"postScale","Post-scale",&["none","zscore","rank"]);
                }else{
                    select_param(ui,&mut params,"algorithm","Algorithm",&["lightgbm","xgboost","catboost","ridge","lasso","linear"]);
                    select_param(ui,&mut params,"featureSet","Feature set",&["alpha158","alpha158+styles","styles","library"]);
                    int_param(ui,&mut params,"seed","Seed",0,999999);
                    int_param(ui,&mut params,"trainBars","Training bars",5,5000);
                    int_param(ui,&mut params,"valBars","Validation bars",0,2000);
                    int_param(ui,&mut params,"testBars","Testing bars",1,2000);
                    let mut expanding=params["expanding"].as_bool().unwrap_or(false);
                    if ui.checkbox(&mut expanding,"Expanding training window").changed(){params.insert("expanding".into(),json!(expanding));}
                    ui.horizontal(|ui|{
                        let mut custom=params.get("stepBars").is_some_and(|v|v.is_i64());
                        if ui.checkbox(&mut custom,"Explicit step bars").changed(){if custom{params.insert("stepBars".into(),params["testBars"].clone());}else{params.insert("stepBars".into(),Value::Null);}}
                        if custom{int_param(ui,&mut params,"stepBars","Step",1,5000);}
                    });
                    let algo=params["algorithm"].as_str().unwrap_or("");
                    let specs:&[(&str,f64,f64,f64,bool)]=match algo {
                        "lightgbm"=>&[("n_estimators",80.,10.,2000.,true),("learning_rate",0.05,0.001,1.,false),("num_leaves",15.,2.,256.,true),("min_child_samples",20.,1.,500.,true),("subsample",0.8,0.1,1.,false),("colsample_bytree",0.8,0.1,1.,false)],
                        "xgboost"=>&[("n_estimators",80.,10.,2000.,true),("learning_rate",0.05,0.001,1.,false),("max_depth",4.,1.,16.,true),("subsample",0.8,0.1,1.,false),("colsample_bytree",0.8,0.1,1.,false)],
                        "catboost"=>&[("iterations",80.,10.,2000.,true),("learning_rate",0.05,0.001,1.,false),("depth",4.,1.,10.,true)],
                        "ridge"=>&[("alpha",10.,0.,100000.,false)],
                        "lasso"=>&[("alpha",0.001,0.000001,1000.,false)],
                        _=>&[],
                    };
                    if !specs.is_empty() {
                        ui.collapsing("Model hyperparameters",|ui|{
                            let mut hyper=params.get("hyperparams").and_then(Value::as_object).cloned().unwrap_or_default();
                            let original=hyper.clone();
                            for &(key,default,min,max,integer) in specs {
                                let mut value=hyper.get(key).and_then(Value::as_f64).unwrap_or(default);
                                ui.horizontal(|ui|{ui.label(key);let drag=egui::DragValue::new(&mut value).range(min..=max);
                                    if ui.add(if integer{drag.max_decimals(0).speed(1.)}else{drag.speed(0.001)}).changed(){
                                        hyper.insert(key.into(),if integer{json!(value as i64)}else{json!(value)});
                                    }});
                            }
                            if hyper!=original{params.insert("hyperparams".into(),json!(hyper));}
                        });
                    }
                    ui.label("Custom columns and formulas remain available in Research parameters.");
                }
                if params!=before {
                    self.ui.params=serde_json::to_string_pretty(&params).unwrap_or_default();
                    self.set_draft_dirty(true);
                }
            }else{ui.label("Finish valid Research parameters JSON to enable structured controls.");}
            ui.label("Save edits before the original local-only preflight. It does not download bars or create a data freeze.");
            if ui.add_enabled(!self.draft_dirty()&&!self.busy(),egui::Button::new("Check saved Signal inputs")).clicked(){
                let res=self.submit(Command::SignalInputPreflight{object_id:id.into(),revision});self.report(res);
            }
            if let Some(p)=self.feed().signal_preflight.as_ref() {
                ui.label(format!("Original preflight · {}",if p["valid"]==true{"valid"}else{"issues"}));
                json_display(ui,"Coverage, purge gap, correlation and rolling split checks",p);
            }
        });
    }
    fn binding_ui(&mut self, ui: &mut Ui, id: &str, row: &ObjectRow, revision: Revision) {
        ui.collapsing("Immutable Library inputs",|ui|{
            ui.label("Each input references one exact original signal snapshot version, never a live changing alias.");
            ui.add_enabled_ui(!self.draft_dirty(),|ui|{
                let bound=row.extra.get("libraryInputs").or_else(||row.settings.get("libraryInputs")).and_then(Value::as_object);
                if let Some(bound)=bound {
                    for (key,value) in bound {
                        if value.is_string(){ui.horizontal_wrapped(|ui|{ui.label(format!("{} → {}",key,compact(value)));if ui.small_button("Remove…").clicked(){
                            self.ui.confirm=Some(Command::UpdateObject{object_id:id.into(),revision:revision.clone(),patch:ObjectPatch{library_inputs:Some(std::collections::BTreeMap::from([(key.clone(),None)])),..Default::default()}});
                        }});}
                    }
                }
                ui.horizontal(|ui|{ui.label("Input name");ui.text_edit_singleline(&mut self.ui.binding_key);});
                ui.horizontal(|ui|{ui.label("Find signal snapshots");ui.text_edit_singleline(&mut self.ui.binding_search);if ui.button("Search original Library").clicked(){
                    let res=self.submit(Command::BrowseBindingLibrary{object_id:id.into(),kind:BindingLibraryKind::Signal,query:self.ui.binding_search.clone(),cursor:None,version_id:None});self.report(res);
                }});
                ui.horizontal(|ui|{ui.label("Exact version ID");ui.text_edit_singleline(&mut self.ui.binding_version);if ui.button("Inspect version").clicked(){
                    let res=self.submit(Command::BrowseBindingLibrary{object_id:id.into(),kind:BindingLibraryKind::Signal,query:String::new(),cursor:None,version_id:Some(self.ui.binding_version.clone())});self.report(res);
                }});
                let Some(result)=self.feed().binding_library.clone() else{return};
                let mut candidates=Vec::new();
                if let Some(rows)=result["items"].as_array(){for item in rows{let version=string(item,"latestVersionId");if !version.is_empty(){candidates.push((string(item,"name"),version));}}}
                else if let Some(version)=result["selectedVersion"]["versionId"].as_str(){candidates.push((string(&result["item"],"name"),version.to_owned()));}
                for (name,version) in candidates {
                    ui.horizontal_wrapped(|ui|{ui.label(format!("{} · {}",name,version));if ui.add_enabled(!self.ui.binding_key.trim().is_empty(),egui::Button::new("Bind exact version…")).clicked(){
                        self.ui.confirm=Some(Command::UpdateObject{object_id:id.into(),revision:revision.clone(),patch:ObjectPatch{library_inputs:Some(std::collections::BTreeMap::from([(self.ui.binding_key.trim().to_owned(),Some(version))])),..Default::default()}});
                    }});
                }
                if let (Some(cursor),Some(query))=(result["nextCursor"].as_str(),self.feed().binding_query.clone()){if ui.button("More original signal snapshots").clicked(){let res=self.submit(Command::BrowseBindingLibrary{object_id:id.into(),kind:BindingLibraryKind::Signal,query,cursor:Some(cursor.into()),version_id:None});self.report(res);}}
            });
        });
    }
    fn allocation_pool_ui(&mut self, ui: &mut Ui, id: &str, row: &ObjectRow, revision: Revision) {
        ui.collapsing("Immutable strategy-return pool",|ui|{
            ui.label("Select a fixed strategy-return Library version. Existing Market rows and unrelated settings remain unchanged.");
            ui.add_enabled_ui(!self.draft_dirty(),|ui|{
                if let Some(pool)=row.settings["params"]["pool"].as_array(){
                    for asset in pool {
                        if let Some(version)=asset["versionId"].as_str(){
                            ui.horizontal_wrapped(|ui|{ui.label(format!("{} · {}",string(asset,"name"),version));if ui.small_button("Remove snapshot…").clicked(){
                                match self.allocation_pool_params(version,true){Ok(params)=>self.ui.confirm=Some(Command::AllocationPoolEdit{object_id:id.into(),revision:revision.clone(),version_id:version.into(),remove:true,params:Some(params)}),Err(e)=>self.report(Err(e))}
                            }});
                        }
                    }
                }
                let browse=|query:String,cursor:Option<String>,version_id:Option<String>|Command::BrowseBindingLibrary{object_id:id.into(),kind:BindingLibraryKind::StrategyReturns,query,cursor,version_id};
                ui.horizontal(|ui|{ui.label("Find strategy-return snapshots");ui.text_edit_singleline(&mut self.ui.binding_search);if ui.button("Search original Library").clicked(){let res=self.submit(browse(self.ui.binding_search.clone(),None,None));self.report(res);}});
                ui.horizontal(|ui|{ui.label("Exact version ID");ui.text_edit_singleline(&mut self.ui.binding_version);if ui.button("Inspect version").clicked(){let res=self.submit(browse(String::new(),None,Some(self.ui.binding_version.clone())));self.report(res);}});
                let Some(result)=self.feed().binding_library.clone() else{return};
                if let Some(rows)=result["items"].as_array(){
                    for item in rows{let version=string(item,"latestVersionId");if !version.is_empty()&&ui.link(format!("{} · {}",string(item,"name"),version)).clicked(){let res=self.submit(browse(String::new(),None,Some(version)));self.report(res);}}
                    if let (Some(cursor),Some(query))=(result["nextCursor"].as_str(),self.feed().binding_query.clone()){if ui.button("More strategy-return snapshots").clicked(){let res=self.submit(browse(query,Some(cursor.into()),None));self.report(res);}}
                }else if let Some(version)=result["selectedVersion"]["versionId"].as_str(){
                    ui.label(format!("{} · {}",string(&result["item"],"name"),version));
                    json_display(ui,"Exact original version metadata",&result["selectedVersion"]);
                    if ui.button("Review adding exact snapshot…").clicked(){
                        match self.allocation_pool_params(version,false){Ok(params)=>self.ui.confirm=Some(Command::AllocationPoolEdit{object_id:id.into(),revision:revision.clone(),version_id:version.into(),remove:false,params:Some(params)}),Err(e)=>self.report(Err(e))}
                    }
                }
            });
        });
    }
    fn run_modes_ui(&mut self, ui: &mut Ui, id: &str, kind: Kind) {
        egui::CollapsingHeader::new("Strategy validation and run modes").show(ui,|ui|{
            ui.label("Parameter sweep and walk-forward use the original Quant engine and its own validation rules.");
            ui.add_enabled_ui(!self.busy()&&!self.draft_dirty(),|ui|{
                ui.horizontal(|ui|{ui.label("Parameter");ui.text_edit_singleline(&mut self.ui.run_axis_name);});
                ui.horizontal(|ui|{ui.label("Values (JSON array)");ui.text_edit_singleline(&mut self.ui.run_axis_values);});
                if ui.button("Add parameter axis").clicked(){
                    let result=(||{
                        let name=self.ui.run_axis_name.trim().to_owned();
                        let values:Vec<Value>=serde_json::from_str(&self.ui.run_axis_values).map_err(|e|e.to_string())?;
                        if name.is_empty()||values.len()<2||self.ui.run_axes.iter().any(|a|a.name==name){return Err("Enter a new parameter name and at least two values".into())}
                        self.ui.run_axes.push(Axis{name,values:Some(values),start:None,stop:None,step:None});
                        self.ui.run_axis_name.clear();self.ui.run_axis_values.clear();
                        Ok(())
                    })();self.report(result);
                }
                let mut remove=None;
                for (i,a) in self.ui.run_axes.iter().enumerate(){ui.horizontal(|ui|{ui.label(format!("{}: {}",a.name,serde_json::to_value(&a.values).unwrap()));if ui.small_button("Remove").clicked(){remove=Some(i);}});}
                if let Some(i)=remove{self.ui.run_axes.remove(i);}
                if ui.add_enabled(!self.ui.run_axes.is_empty(),egui::Button::new("Validate sweep")).clicked(){
                    let res=self.submit(Command::ValidateSweep{object_id:id.into(),axes:self.ui.run_axes.clone()});self.report(res);
                }
                if ui.add_enabled(!self.ui.run_axes.is_empty(),egui::Button::new("Run cached sweep…")).clicked(){
                    self.ui.confirm=Some(Command::StartSweep{object_id:id.into(),axes:self.ui.run_axes.clone(),metric:Some("sharpe".into()),cache_only:true});
                }
                if kind==Kind::Strategy{
                if self.ui.walk_train==0{self.ui.walk_train=12;}if self.ui.walk_test==0{self.ui.walk_test=3;}
                ui.horizontal(|ui|{ui.label("Train (months)");ui.add(egui::DragValue::new(&mut self.ui.walk_train).range(1..=600));ui.label("Test (months)");ui.add(egui::DragValue::new(&mut self.ui.walk_test).range(1..=600));});
                let window=WalkWindow{window_type:WindowType::Rolling,unit:WindowUnit::Month,train_length:self.ui.walk_train,test_length:self.ui.walk_test,warmup_bars:None,warmup_duration:None};
                if ui.add_enabled(!self.ui.run_axes.is_empty(),egui::Button::new("Validate rolling walk-forward")).clicked(){let res=self.submit(Command::ValidateWalk{object_id:id.into(),axes:self.ui.run_axes.clone(),window:window.clone()});self.report(res);}
                if ui.add_enabled(!self.ui.run_axes.is_empty(),egui::Button::new("Run cached rolling walk-forward…")).clicked(){self.ui.confirm=Some(Command::StartWalk{object_id:id.into(),axes:self.ui.run_axes.clone(),window,pick_by:PickBy::Sharpe,cache_only:true});}
                }
            });
        });
    }
    fn cells_ui(&mut self, ui: &mut Ui, id: &str, part: &Value, rv: Option<Revision>) {
        ui.heading("Notebook cells");
        ui.label("Saved cells execute through the original Python kernel. Interactive live output/stdin/completion use the original workbench.");
        if let Some(k) = self.feed().kernel.clone() {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("Kernel: {}", string(&k, "state")));
                    ui.label(format!("Python {}", string(&k, "pythonVersion")));
                    if ui.button("Refresh kernel status").clicked() {
                        let r = self.read_kernel();
                        self.report(r);
                    }
                });
                if let Some(session) = k["sessionId"].as_str().filter(|s| !s.is_empty()) {
                    ui.horizontal(|ui| {
                        for (name, op) in [
                            ("Stop kernel…", KernelOp::Stop),
                            ("Restart kernel…", KernelOp::Restart),
                        ] {
                            if ui
                                .add_enabled(
                                    !self.busy() && !self.draft_dirty(),
                                    egui::Button::new(name),
                                )
                                .clicked()
                            {
                                self.ui.confirm = Some(Command::ControlKernel {
                                    object_id: id.into(),
                                    session_id: session.into(),
                                    execution_id: None,
                                    op,
                                });
                            }
                        }
                    });
                    if let Some(running) = k["running"].as_array() {
                        for run in running {
                            if let Some(execution) = run["executionId"].as_str() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("Running cell {}", string(run, "cell")));
                                    if ui
                                        .add_enabled(
                                            !self.busy() && !self.draft_dirty(),
                                            egui::Button::new("Interrupt…"),
                                        )
                                        .clicked()
                                    {
                                        self.ui.confirm = Some(Command::ControlKernel {
                                            object_id: id.into(),
                                            session_id: session.into(),
                                            execution_id: Some(execution.into()),
                                            op: KernelOp::Interrupt,
                                        });
                                    }
                                });
                            }
                        }
                    }
                }
                json_display(ui, "Kernel variables", &k["variables"]);
            });
        } else if ui.small_button("Read kernel status").clicked() {
            let r = self.read_kernel();
            self.report(r);
        }
        if let Some(result) = self.feed().last_cell_result.as_ref() {
            ui.group(|ui| {
                ui.label(format!(
                    "Last execution {} · {}",
                    string(result, "cellId"),
                    if result["saved"] == true {
                        "saved"
                    } else {
                        "not saved"
                    }
                ));
                if result["saved"] != true {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        "The original worker did not persist outputs. Review the saved notebook.",
                    );
                }
                json_display(ui, "Original cell result", result);
            });
        }
        if let Some(cells) = part.get("cells").and_then(Value::as_array) {
            for c in cells {
                let cid = string(c, "cellId");
                let ct = string(c, "cellType");
                if cid.is_empty() {
                    continue;
                }
                ui.group(|ui| {
                    ui.strong(format!("{ct} · {cid}"));
                    if ct == "code" {
                        let mut selected = self.ui.extract_cells.contains(&cid);
                        if ui
                            .add_enabled(
                                !self.ui.extract_all && !self.busy() && !self.draft_dirty(),
                                egui::Checkbox::new(&mut selected, "Include in extraction"),
                            )
                            .changed()
                        {
                            if selected {
                                self.ui.extract_cells.push(cid.clone());
                            } else {
                                self.ui.extract_cells.retain(|x| x != &cid);
                            }
                        }
                    }
                    let source = c.get("source").and_then(Value::as_str);
                    if let Some(source) = source {
                        ui.monospace(source);
                        if ct == "code"
                            && ui
                                .add_enabled(
                                    !self.busy() && !self.draft_dirty(),
                                    egui::Button::new("Run saved cell…"),
                                )
                                .clicked()
                        {
                            self.ui.confirm = Some(Command::RunCell {
                                object_id: id.into(),
                                cell_id: cid.clone(),
                                timeout_seconds: None,
                            });
                        }
                        if ui
                            .add_enabled(
                                !self.draft_dirty() && rv.is_some(),
                                egui::Button::new("Edit cell"),
                            )
                            .clicked()
                        {
                            self.ui.cell_id = Some(cid.clone());
                            self.ui.cell_source = source.to_owned();
                        }
                    } else {
                        ui.monospace(string(c, "sourcePreview"));
                        ui.label("Large cell; open original editor to avoid truncation.");
                    }
                    if let Some(outputs) = c.get("outputs") {
                        json_display(ui, "Stored outputs", outputs);
                    }
                    if ui
                        .add_enabled(
                            !self.draft_dirty() && rv.is_some(),
                            egui::Button::new("Delete cell…"),
                        )
                        .clicked()
                    {
                        self.ui.confirm = Some(Command::DeleteCell {
                            object_id: id.into(),
                            revision: rv.clone().unwrap(),
                            cell_id: cid,
                        });
                    }
                });
            }
        }
        ui.separator();
        ui.group(|ui| {
            ui.strong("Extract saved cells into research");
            ui.label(
                "This is a static preview from the original saved Notebook. No kernel execution.",
            );
            ui.checkbox(&mut self.ui.extract_all, "All saved code cells");
            if !self.ui.extract_all {
                ui.label(format!(
                    "{} selected on this page",
                    self.ui.extract_cells.len()
                ));
            }
            let mut kind = self.ui.extract_kind.unwrap_or(Kind::Signal);
            egui::ComboBox::from_id_salt("quant_extract_kind")
                .selected_text(kind.label())
                .show_ui(ui, |ui| {
                    for k in [Kind::Signal, Kind::Allocation, Kind::Strategy] {
                        ui.selectable_value(&mut kind, k, k.label());
                    }
                });
            self.ui.extract_kind = Some(kind);
            ui.text_edit_singleline(&mut self.ui.extract_name);
            let cells = (!self.ui.extract_all).then(|| self.ui.extract_cells.clone());
            let enabled = !self.busy()
                && !self.draft_dirty()
                && rv.is_some()
                && cells.as_ref().is_none_or(|c| !c.is_empty());
            if ui
                .add_enabled(enabled, egui::Button::new("Preview saved extraction"))
                .clicked()
            {
                let res = self.submit(Command::ValidateNotebookExtract {
                    object_id: id.into(),
                    revision: rv.clone().unwrap(),
                    target_kind: kind,
                    cells: cells.clone(),
                });
                self.report(res);
            }
            if let Some(p) = self.feed().notebook_extract.clone() {
                let same = p.object_id == id
                    && Some(&p.revision) == rv.as_ref()
                    && p.target_kind == kind
                    && p.cells == cells;
                if !same {
                    ui.label("Selection changed; preview again.");
                } else {
                    let valid = p.result["valid"] == true;
                    ui.label(format!(
                        "Original preview: {} code cells · {}",
                        p.result["cellCount"],
                        if valid { "valid" } else { "conflicts" }
                    ));
                    for (label, key) in [
                        ("Generated code", "code"),
                        ("Data and universe", "data"),
                        ("Parameters", "parameters"),
                        ("Library sources", "libraryInputs"),
                        ("Pool / settings", "params"),
                        ("Conflicts", "conflicts"),
                        ("Not taken", "notTaken"),
                        ("Unresolved Library inputs", "unresolvedLibraryInputs"),
                        ("Runs", "runs"),
                    ] {
                        if let Some(value) = p.result.get(key) {
                            json_display(ui, label, value);
                        }
                    }
                    if ui
                        .add_enabled(
                            enabled && valid && !self.ui.extract_name.trim().is_empty(),
                            egui::Button::new("Review creation…"),
                        )
                        .clicked()
                    {
                        self.ui.confirm = Some(Command::CreateNotebookExtract {
                            object_id: id.into(),
                            revision: p.revision,
                            target_kind: kind,
                            cells: cells.clone(),
                            preview_digest: string(&p.result, "previewDigest"),
                            name: self.ui.extract_name.clone(),
                        });
                    }
                }
            }
        });
        if let Some(cid) = self.ui.cell_id.clone() {
            ui.label(format!("Editing {cid}"));
            if ui
                .add(
                    egui::TextEdit::multiline(&mut self.ui.cell_source)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                self.set_draft_dirty(true);
            }
            if ui
                .add_enabled(rv.is_some() && !self.busy(), egui::Button::new("Save cell"))
                .clicked()
            {
                let res = self.submit(Command::ReplaceCell {
                    object_id: id.into(),
                    revision: rv.clone().unwrap(),
                    cell_id: cid,
                    source: self.ui.cell_source.clone(),
                });
                self.report(res);
            }
        }
        if ui
            .add_enabled(
                !self.draft_dirty() && rv.is_some(),
                egui::Button::new("+ Code cell"),
            )
            .clicked()
        {
            let res = self.submit(Command::AddCell {
                object_id: id.into(),
                revision: rv.clone().unwrap(),
                cell_type: CellKind::Code,
                source: String::new(),
            });
            self.report(res);
        }
        if ui
            .add_enabled(
                !self.draft_dirty() && rv.is_some(),
                egui::Button::new("+ Markdown cell"),
            )
            .clicked()
        {
            let res = self.submit(Command::AddCell {
                object_id: id.into(),
                revision: rv.unwrap(),
                cell_type: CellKind::Markdown,
                source: String::new(),
            });
            self.report(res);
        }
    }
    fn runs_ui(&mut self, ui: &mut Ui) {
        let runs = self.feed().runs.clone();
        let mut open = None;
        if runs.is_empty() {
            ui.label("No saved runs");
        }
        egui::Grid::new("quant_run_rows")
            .striped(true)
            .show(ui, |ui| {
                for h in ["Run", "Mode", "State", "Note"] {
                    ui.strong(h);
                }
                ui.end_row();
                for r in runs {
                    let id = string(&r, "runId");
                    let label = format!(
                        "#{} · {}",
                        compact(r.get("number").unwrap_or(&Value::Null)),
                        id
                    );
                    if ui.selectable_label(false, label).clicked() {
                        open = Some(id);
                    }
                    ui.label(string(&r, "runKind"));
                    ui.label(string(&r, "state"));
                    ui.label(string(&r, "note"));
                    ui.end_row();
                }
            });
        if let Some(run_id) = open {
            let res = self.navigate(Target::Run {
                run_id,
                cell: None,
                compare_to: None,
            });
            self.report(res);
        }
        if self.feed().runs_next.is_some() && ui.button("Load more runs").clicked() {
            let res = self.more();
            self.report(res);
        }
    }
    fn run_ui(&mut self, ui: &mut Ui, id: &str) {
        let Some(run) = self.feed().run.clone() else {
            ui.label(format!("Reading run {id}…"));
            return;
        };
        ui.heading(format!(
            "Run #{} · {}",
            compact(&run["number"]),
            string(&run, "state")
        ));
        if let Some(object) = run["editableObjectId"].as_str() {
            if ui.button("Open source object").clicked() {
                let res = self.navigate(Target::Object {
                    object_id: object.into(),
                });
                self.report(res);
            }
        }
        if !matches!(
            run["state"].as_str(),
            Some("completed" | "failed" | "cancelled" | "interrupted")
        ) {
            if ui.button("Cancel run…").clicked() {
                self.ui.confirm = Some(Command::CancelRun { run_id: id.into() });
            }
        }
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.ui.run_note);
            if ui.button("Save note").clicked() {
                let res = self.submit(Command::AnnotateRun {
                    run_id: id.into(),
                    note: Some(self.ui.run_note.clone()),
                    starred: None,
                });
                self.report(res);
            }
            if ui
                .button(if run["starred"].as_bool() == Some(true) {
                    "Unstar"
                } else {
                    "Star"
                })
                .clicked()
            {
                let res = self.submit(Command::AnnotateRun {
                    run_id: id.into(),
                    note: None,
                    starred: Some(run["starred"].as_bool() != Some(true)),
                });
                self.report(res);
            }
        });
        if let Some(m) = run.get("metrics").and_then(Value::as_object) {
            egui::Grid::new("quant_metrics")
                .striped(true)
                .show(ui, |ui| {
                    for (k, v) in m {
                        ui.label(k);
                        ui.strong(compact(v));
                        ui.end_row();
                    }
                });
        }
        if run["state"] == "completed"
            && (run["runKind"] != "sweep"
                || (run["cell"].is_number() && run["reportBuilt"] == true))
            && matches!(
                run["objectKind"].as_str(),
                Some("signal" | "strategy" | "allocation")
            )
        {
            ui.group(|ui| {
                ui.heading("Publish immutable snapshot");
                ui.label("Snapshot name");
                ui.text_edit_singleline(&mut self.ui.publish_name);
                ui.label("Note (optional)");
                ui.text_edit_singleline(&mut self.ui.publish_note);
                if ui
                    .add_enabled(
                        !self.busy() && !self.ui.publish_name.trim().is_empty(),
                        egui::Button::new("Publish snapshot…"),
                    )
                    .clicked()
                {
                    let cell = match self.target() {
                        Target::Run { cell, .. } => *cell,
                        _ => None,
                    };
                    self.ui.confirm = Some(Command::PublishRun {
                        run_id: id.into(),
                        cell,
                        name: self.ui.publish_name.clone(),
                        note: (!self.ui.publish_note.is_empty())
                            .then(|| self.ui.publish_note.clone()),
                        request_id: self.publication_request_id(),
                    });
                }
            });
        }
        if run["runKind"] == "sweep" {
            if let Target::Run {
                cell: Some(cell),
                compare_to,
                ..
            } = self.target().clone()
            {
                ui.horizontal(|ui| {
                    if ui.button("Back to sweep grid").clicked() {
                        let r = self.navigate(Target::Run {
                            run_id: id.into(),
                            cell: None,
                            compare_to,
                        });
                        self.report(r);
                    }
                    ui.label(format!("Cell {cell}"));
                    if run["objectKind"] == "strategy"
                        && run["reportBuilt"] == false
                        && ui
                            .add_enabled(
                                !self.busy(),
                                egui::Button::new("Generate full cell report…"),
                            )
                            .clicked()
                    {
                        self.ui.confirm = Some(Command::ExpandCell {
                            run_id: id.into(),
                            cell,
                        });
                    }
                });
                json_display(ui, "Cell summary", &run["cellSummary"]);
            } else if let Some(proj) = self
                .feed()
                .run_part
                .clone()
                .filter(|p| p["part"] == "sweep")
            {
                ui.heading("Parameter sweep");
                if let Some(best) = proj["data"].get("best") {
                    json_display(ui, "Original best case", best);
                }
                if let Some(cells) = proj["data"]["cells"].as_array() {
                    for row in cells {
                        let n = row["index"].as_u64().or_else(|| row["cell"].as_u64());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!(
                                "Cell {} · {}",
                                n.map(|n| n.to_string()).unwrap_or_default(),
                                string(row, "state")
                            ));
                            ui.label(compact(&row["params"]));
                            ui.label(compact(&row["metrics"]));
                            if row["state"] == "completed"
                                && n.is_some()
                                && ui.small_button("Open case").clicked()
                            {
                                let r = self.select_sweep_cell(n.unwrap());
                                self.report(r);
                            }
                        });
                    }
                }
            }
        }
        if run["runKind"] == "walk_forward" {
            if let Some(proj) = self
                .feed()
                .run_part
                .clone()
                .filter(|p| p["part"] == "walk_forward")
            {
                ui.heading("Out of sample windows");
                if let Some(w) = proj["data"]["windows"].as_array() {
                    data_table(ui, &serde_json::json!({"rows":w}));
                }
            }
        }
        json_display(ui, "Run summary", &run);
        ui.horizontal_wrapped(|ui| {
            for (name, part) in [
                ("Results", RunPart::Results),
                ("Work", RunPart::Work),
                ("Equity", RunPart::Equity),
                ("Settings", RunPart::Settings),
                ("Returns", RunPart::Returns),
                ("IC", RunPart::Ic),
                ("Weights", RunPart::Weights),
                ("Risk", RunPart::Risk),
                ("Sweep", RunPart::Sweep),
                ("Walk-forward", RunPart::WalkForward),
                ("Rolling", RunPart::Rolling),
                ("Periods", RunPart::Periods),
                ("Long/short", RunPart::LongShort),
                ("Account", RunPart::Account),
                ("Sectors", RunPart::Sectors),
                ("Instruments", RunPart::Instruments),
                ("Style", RunPart::Style),
                ("Costs", RunPart::Costs),
                ("Crisis", RunPart::Crisis),
                ("Turnover", RunPart::Turnover),
                ("Industry/size", RunPart::IndustrySize),
                ("Styles", RunPart::Styles),
                ("Overlay", RunPart::Overlay),
                ("Windows", RunPart::Windows),
                ("Brinson", RunPart::Brinson),
            ] {
                if ui.small_button(name).clicked() {
                    let res = self.read_run_part(part);
                    self.report(res);
                }
            }
        });
        if let Some(p) = self.feed().run_part.as_ref() {
            crate::report::render_figures(ui, p, run["objectKind"].as_str());
            data_table(ui, p);
            json_display(ui, "Original report projection", p);
        }
        ui.horizontal_wrapped(|ui| {
            for (name, table) in [
                ("Trades", RunTable::Trades),
                ("Orders", RunTable::Orders),
                ("Daily", RunTable::Daily),
                ("Rebalances", RunTable::Rebalances),
                ("Log", RunTable::Log),
                ("Cells", RunTable::Cells),
            ] {
                if ui.small_button(name).clicked() {
                    let res = self.read_run_table(table, None);
                    self.report(res);
                }
            }
        });
        if let Some(t) = self.feed().run_table.as_ref() {
            data_table(ui, t);
        }
    }
    fn import_ui(&mut self, ui: &mut Ui) {
        ui.collapsing("Import workspace CSV/Parquet", |ui| {
            ui.label("Workspace-relative file only. Original Quant checks path access, file fingerprint and point-in-time symbol availability.");
            let u = &mut self.ui;
            let kind = u.import_kind.get_or_insert(ImportKind::Signal);
            ui.horizontal(|ui| { ui.selectable_value(kind, ImportKind::Signal, "Signal"); ui.selectable_value(kind, ImportKind::StrategyReturns, "Strategy returns"); });
            fn edit(ui: &mut Ui, label: &str, value: &mut String) {
                ui.horizontal(|ui| { ui.label(label); ui.text_edit_singleline(value); });
            }
            edit(ui, "Relative CSV/Parquet path", &mut u.import_file);
            edit(ui, "Date column", &mut u.import_date);
            edit(ui, "Value column", &mut u.import_value);
            if *kind == ImportKind::Signal { edit(ui, "Symbol column", &mut u.import_symbol); edit(ui, "Field column (optional)", &mut u.import_field); edit(ui, "Market hint (optional)", &mut u.import_market); }
            else { edit(ui, "Currency", &mut u.import_currency); edit(ui, "Calendar ID", &mut u.import_calendar); ui.checkbox(&mut u.import_net, "Returns net of costs"); }
            edit(ui, "Available-at column (optional)", &mut u.import_available_at);
            edit(ui, "Valid-until column (optional)", &mut u.import_valid_until);
            edit(ui, "Timezone (optional)", &mut u.import_timezone);
            ui.horizontal(|ui| {
                ui.label("Timing");
                ui.selectable_value(&mut u.import_timing, Some(ImportTiming::CloseAt), "Close");
                ui.selectable_value(&mut u.import_timing, Some(ImportTiming::OpenAt), "Open");
                ui.selectable_value(&mut u.import_timing, None, "Explicit available-at");
            });
            let day = u.import_non_trading.get_or_insert(NonTrading::Error);
            ui.horizontal(|ui| { ui.label("Non-trading day"); ui.selectable_value(day, NonTrading::Error, "Error"); ui.selectable_value(day, NonTrading::PreviousClose, "Previous close"); });
            let optional = |s: &str| if s.trim().is_empty() { None } else { Some(s.trim().to_owned()) };
            let signal = *kind == ImportKind::Signal;
            let cfg = ImportConfig {
                file_path: u.import_file.trim().to_owned(), kind: *kind,
                columns: ImportColumns { date: u.import_date.trim().to_owned(), value: u.import_value.trim().to_owned(), symbol: if signal {optional(&u.import_symbol)} else {None}, field: if signal {optional(&u.import_field)} else {None}, available_at: optional(&u.import_available_at), valid_until: optional(&u.import_valid_until) },
                timing_rule:u.import_timing, non_trading_day:*day, market_hint: if signal {optional(&u.import_market)} else {None}, timezone:optional(&u.import_timezone), currency:if signal {None} else {optional(&u.import_currency)}, calendar_id:if signal {None} else {optional(&u.import_calendar)}, net_of_cost: if signal {None} else {Some(u.import_net)},
            };
            if ui.add_enabled(cfg.valid(), egui::Button::new("Preview exact file")).clicked() {
                let res=self.submit(Command::PreviewImport{config:cfg.clone(),preview_id:None,cursor:None}); self.report(res);
            }
            let Some(preview)=self.feed().import_preview.clone() else{return};
            if self.feed().import_config.as_ref()!=Some(&cfg) { ui.label("Import settings changed. Preview the new configuration before publishing."); return; }
            json_display(ui,"Original preview", &preview);
            for group in ["matched","ambiguous","unmatched","sample"] { if let Some(rows)=preview[group].as_array(){ if !rows.is_empty() { ui.label(group); data_table(ui,&json!({"rows": rows})); } } }
            if let Some(cursor)=preview["nextCursor"].as_str(){ if ui.button("Load next preview page").clicked(){ let res=self.submit(Command::PreviewImport{config:cfg,preview_id:Some(string(&preview,"previewId")),cursor:Some(cursor.to_owned())}); self.report(res); } }
            for (key,row) in self.feed().import_unresolved.clone() {
                ui.group(|ui| {
                    ui.label(format!("{} · {}",string(&row,"date"),string(&row,"input")));
                    let choice=self.ui.import_resolutions.entry(key).or_default();
                    if let Some(candidates)=row["candidates"].as_array(){for candidate in candidates { let id=string(candidate,"instrumentId"); if ui.selectable_label(*choice==id,format!("{} · {}",string(candidate,"displaySymbol"),id)).clicked(){*choice=id;} } }
                    else { edit(ui,"Explicit instrument for this date",choice); }
                    if ui.selectable_label(choice=="skip","Explicitly skip").clicked(){*choice="skip".into();}
                });
            }
            edit(ui,"New snapshot name",&mut self.ui.import_name);
            edit(ui,"Note",&mut self.ui.import_note);
            if ui.button("Review import publication").clicked(){
                self.ui.confirm=Some(Command::PublishImport{preview_id:string(&preview,"previewId"),name:self.ui.import_name.clone(),note:optional(&self.ui.import_note),resolutions:self.ui.import_resolutions.clone(),request_id:self.publication_request_id()});
            }
        });
    }
    fn library_ui(&mut self, ui: &mut Ui, item: Option<&str>, version: Option<&str>) {
        ui.heading("Immutable snapshot library");
        if item.is_none() && version.is_none() {
            self.import_ui(ui);
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.ui.search);
                if ui.button("Search").clicked() {
                    let res = self.search(self.ui.search.clone(), None, None);
                    self.report(res);
                }
            });
        }
        let Some(v) = self.feed().library.clone() else {
            return;
        };
        if let Some(rows) = v.get("items").and_then(Value::as_array) {
            for row in rows {
                let id = string(row, "itemId");
                if !id.is_empty() {
                    ui.horizontal(|ui| {
                        if ui.link(string(row, "name")).clicked() {
                            let res = self.navigate(Target::Library {
                                item_id: Some(id),
                                version_id: None,
                            });
                            self.report(res);
                        }
                        ui.label(string(row, "kind"));
                    });
                }
            }
        }
        if let Some(item) = v.get("item") {
            ui.heading(string(item, "name"));
            json_display(ui, "Item metadata", item);
        }
        if let Some(versions) = v.get("versions").and_then(Value::as_array) {
            for row in versions {
                let id = string(row, "versionId");
                if !id.is_empty()
                    && ui
                        .link(format!(
                            "Version {} · {}",
                            compact(&row["version"]),
                            string(row, "state")
                        ))
                        .clicked()
                {
                    let res = self.navigate(Target::Library {
                        item_id: item.map(str::to_owned),
                        version_id: Some(id),
                    });
                    self.report(res);
                }
            }
        }
        if let Some(v) = v.get("selectedVersion") {
            json_display(ui, "Selected immutable version", v);
            if v["canRerun"] == true && v["sourceKind"] != "import" {
                if let (Some(i), Some(ver)) = (item, version) {
                    ui.horizontal(|ui| {
                        ui.label("Rerun note");
                        ui.text_edit_singleline(&mut self.ui.import_note);
                    });
                    if ui.button("Review exact version rerun").clicked() {
                        self.ui.confirm = Some(Command::RerunSnapshot {
                            item_id: i.to_owned(),
                            base_version_id: ver.to_owned(),
                            note: if self.ui.import_note.trim().is_empty() {
                                None
                            } else {
                                Some(self.ui.import_note.clone())
                            },
                            request_id: self.publication_request_id(),
                        });
                    }
                }
            }
        }
        if let (Some(i), Some(ver)) = (item, version) {
            ui.group(|ui|{
                ui.heading("Frozen version details");
                let detail=|part,compare_to,cursor|Command::ReadLibraryDetail{item_id:i.into(),version_id:ver.into(),part,compare_to,cursor};
                ui.horizontal_wrapped(|ui|{
                    for (name,part) in [("All item references",LibraryDetailPart::Refs),("Frozen source",LibraryDetailPart::Source),("Frozen report",LibraryDetailPart::Report),("Raw immutable table",LibraryDetailPart::Table)]{
                        if ui.button(name).clicked(){let res=self.submit(detail(part,None,None));self.report(res);}
                    }
                });
                if let Some(rows)=v["versions"].as_array(){
                    ui.horizontal_wrapped(|ui|{ui.label("Compare selected version with");for row in rows{let other=string(row,"versionId");if !other.is_empty()&&other!=ver&&ui.small_button(format!("v{}",compact(&row["version"]))).clicked(){let res=self.submit(detail(LibraryDetailPart::Summary,Some(other),None));self.report(res);}}});
                }
                if let Some(content)=self.feed().library_detail.clone(){
                    if content["file"].is_object(){ui.label("Original worker supplied a file handoff; open the original compatibility view to consume it. No native file access inferred.");}
                    if self.feed().library_detail_part==Some(LibraryDetailPart::Table){ui.label("Raw frozen values (not a point-in-time filtered research input).");data_table(ui,&content);}
                    if self.feed().library_detail_part==Some(LibraryDetailPart::Refs){if let Some(items)=content["items"].as_array(){data_table(ui,&json!({"rows":items}));}}
                    json_display(ui,"Original frozen detail",&content);
                    if let (Some(part),Some(cursor))=(self.feed().library_detail_part,self.feed().library_detail_next.clone()){
                        if ui.button("Next original detail page").clicked(){let res=self.submit(detail(part,self.feed().library_detail_compare.clone(),Some(cursor)));self.report(res);}
                    }
                }
            });
        }
        if self.feed().library_next.is_some() && ui.button("Load more library items").clicked() {
            let res = self.more();
            self.report(res);
        }
        if version.is_some() {
            ui.group(|ui| {
                ui.heading("Point-in-time values");
                ui.label("Start / end (YYYY-MM-DD), as-of (explicit date/time)");
                ui.horizontal_wrapped(|ui| {
                    ui.text_edit_singleline(&mut self.ui.library_start);
                    ui.text_edit_singleline(&mut self.ui.library_end);
                    ui.text_edit_singleline(&mut self.ui.library_as_of);
                });
                if ui.button("Read exact version values").clicked() {
                    let res = self.read_library_values(
                        self.ui.library_start.clone(),
                        self.ui.library_end.clone(),
                        self.ui.library_as_of.clone(),
                        None,
                    );
                    self.report(res);
                }
                if let Some(page) = self.feed().library_values.clone() {
                    ui.label(format!("{} rows", compact(&page["total"])));
                    data_table(ui, &page);
                    if let Some(cursor) = page["nextCursor"].as_str() {
                        if ui.button("Next values page").clicked() {
                            let res = self.read_library_values(
                                self.ui.library_start.clone(),
                                self.ui.library_end.clone(),
                                self.ui.library_as_of.clone(),
                                Some(cursor.into()),
                            );
                            self.report(res);
                        }
                    }
                }
            });
        }
        ui.label(
            "Import, rerun, reference release and full snapshot reports still use original Quant.",
        );
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn original_positional_table_rows_show_actual_values() {
        let a = json!(["FQNTA", 42]);
        let b = json!({"symbol":"FQNTA","value":42});
        assert_eq!(table_cell(&a, 0, "symbol"), table_cell(&b, 0, "symbol"));
        assert_eq!(table_cell(&a, 1, "value"), Some(&json!(42)));
        assert_eq!(table_cell(&b, 1, "value"), Some(&json!(42)));
        assert!(table_cell(&a, 2, "missing").is_none());
    }
}
