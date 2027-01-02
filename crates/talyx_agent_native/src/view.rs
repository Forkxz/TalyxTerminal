use crate::{AgentController, ExperienceFile, ExperienceMode, Mode, ScheduledRoutine};
use egui::{Color32, RichText, ScrollArea, TextEdit, Ui};
use serde_json::Value;
use std::collections::BTreeSet;

/// Render only the Agent panel interior; Shell owns outer dock, typography,
/// panel visibility, auth transport, and persistent state coordination.
/// Drafts and confirmations belong to this mount, not the saved workspace.
#[derive(Default)]
pub struct AgentPane {
    draft: String,
    include_view: bool,
    filter: String,
    content_query: String,
    file_query: String,
    chat_delete_confirm: Option<String>,
    revert_confirm: Option<(String, bool)>,
    child_stop_confirm: Option<String>,
    rewrite_editor: Option<(String, String)>,
    rewrite_undo: bool,
    show_permissions: bool,
    show_summary: bool,
    show_archived: bool,
    rename: String,
    selected_for_rename: Option<String>,
    confirm: Option<(String, u64)>,
    new_model: Option<String>,
    bot_name: String,
    bot_duty: String,
    group_members: BTreeSet<String>,
    show_hidden_bots: bool,
    bot_draft: String,
    bot_edit_name: String,
    bot_edit_duty: String,
    bot_editor: Option<String>,
    bot_delete_confirm: Option<String>,
    experience_rollback_confirm: Option<(String, u64, String)>,
    experience_auto_confirm: Option<String>,
    routine_name: String,
    routine_instruction: String,
    routine_when: String,
    routine_rrule: String,
    routine_zone: String,
    routine_active: bool,
    routine_delete_confirm: Option<String>,
    routine_editor: Option<String>,
    routine_edit_name: String,
    routine_edit_instruction: String,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}
fn truth(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn heading(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).strong());
}

impl AgentPane {
    pub fn new() -> Self {
        Self {
            include_view: true,
            routine_zone: "UTC".into(),
            routine_rrule: "FREQ=DAILY;BYHOUR=9;BYMINUTE=0;BYSECOND=0".into(),
            ..Self::default()
        }
    }
    pub fn set_summary_visible(&mut self, visible: bool) {
        self.show_summary = visible;
    }
    pub fn show(&mut self, ui: &mut Ui, c: &mut AgentController) {
        if let Some((chat, text)) = c.take_sent_text() {
            if c.selected() == Some(&chat) && self.draft == text {
                self.draft.clear();
            }
        }
        ui.horizontal(|ui| {
            heading(ui, "Agent");
            if ui
                .selectable_label(c.mode() == Mode::Chats, "Chats")
                .clicked()
            {
                self.confirm = None;
                c.set_mode(Mode::Chats);
            }
            if ui
                .selectable_label(c.mode() == Mode::Bots, "Bots")
                .clicked()
            {
                self.confirm = None;
                c.set_mode(Mode::Bots);
            }
            if ui.button("Refresh").clicked() {
                match c.mode() {
                    Mode::Chats => {
                        c.refresh_list();
                        c.refresh_current();
                    }
                    Mode::Bots => c.refresh_bots(),
                }
            }
            if c.busy() {
                ui.spinner();
            }
        });
        if let Some(e) = &c.error {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(Color32::LIGHT_RED, e);
            });
        }
        ui.separator();
        match c.mode() {
            Mode::Chats => self.chats(ui, c),
            Mode::Bots => self.bots(ui, c),
        }
        ui.separator();
        ui.small("Native Agent • original execution and permissions • advanced provider and event workflows remain original");
    }
    fn chats(&mut self, ui: &mut Ui, c: &mut AgentController) {
        let rows = c.conversations.clone();
        let mode_width = ui.available_width();
        let list_width = (mode_width * 0.28).clamp(130.0, 260.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(list_width);
                ui.horizontal(|ui| {
                    if ui.button("+ New chat").clicked() {
                        c.create(self.new_model.as_deref());
                    }
                    ui.checkbox(&mut self.show_archived, "Archived");
                });
                let models = c
                    .settings
                    .as_ref()
                    .and_then(|x| x.get("models"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                egui::ComboBox::from_id_salt("native-agent-model")
                    .selected_text(
                        self.new_model
                            .as_ref()
                            .and_then(|id| models.iter().find(|m| text(m, "id") == *id))
                            .map(|m| text(m, "model"))
                            .unwrap_or_else(|| "Default model".into()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.new_model, None, "Default model");
                        for m in models
                            .iter()
                            .filter(|m| m.get("tools").and_then(Value::as_bool) != Some(false))
                        {
                            let id = text(m, "id");
                            if !id.is_empty() {
                                ui.selectable_value(
                                    &mut self.new_model,
                                    Some(id),
                                    text(m, "model"),
                                );
                            }
                        }
                    });
                ui.add(TextEdit::singleline(&mut self.filter).hint_text("Filter titles"));
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.content_query)
                            .desired_width(100.)
                            .hint_text("Search messages"),
                    );
                    if ui.button("Search").clicked() {
                        c.search_chats(&self.content_query);
                    }
                    if ui.button("×").clicked() {
                        self.content_query.clear();
                        c.search_chats("");
                    }
                });
                ScrollArea::vertical()
                    .id_salt("native-agent-list")
                    .max_height(ui.available_height().max(120.0))
                    .show(ui, |ui| {
                        let mut ordered = rows.clone();
                        ordered.sort_by(|a, b| {
                            truth(b, "pinned").cmp(&truth(a, "pinned")).then_with(|| {
                                b["updatedAt"]
                                    .as_f64()
                                    .unwrap_or(0.)
                                    .total_cmp(&a["updatedAt"].as_f64().unwrap_or(0.))
                            })
                        });
                        for row in ordered
                            .iter()
                            .filter(|r| truth(r, "archived") == self.show_archived)
                        {
                            let title = text(row, "title");
                            if !title.to_lowercase().contains(&self.filter.to_lowercase()) {
                                continue;
                            }
                            let id = text(row, "id");
                            let activity = row.get("activity").unwrap_or(&Value::Null);
                            let status = if truth(activity, "waitingApproval") {
                                " • approval"
                            } else if truth(activity, "running") {
                                " • running"
                            } else if truth(row, "unread") {
                                " • unread"
                            } else {
                                ""
                            };
                            let prefix = if truth(row, "pinned") { "★ " } else { "" };
                            if ui
                                .selectable_label(
                                    c.selected() == Some(&id),
                                    format!("{prefix}{title}{status}"),
                                )
                                .clicked()
                            {
                                self.confirm = None;
                                self.draft.clear();
                                c.select_conversation(&id);
                            }
                        }
                        if ordered.is_empty() {
                            ui.weak("No chats in this workspace.");
                        }
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().max(100.0));
                self.chat_thread(ui, c);
            });
        });
    }
    fn chat_thread(&mut self, ui: &mut Ui, c: &mut AgentController) {
        if c.snapshot.is_some() {
            ui.horizontal(|ui| {
                if ui
                    .button(if self.show_summary {
                        "Hide summary"
                    } else {
                        "Show summary"
                    })
                    .clicked()
                {
                    self.show_summary = !self.show_summary;
                }
            });
        }
        let width = ui.available_width();
        if self.show_summary && c.snapshot.is_some() && width >= 700.0 {
            let rail_width = 240.0_f32.min(width * 0.34);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((width - rail_width - 20.0).max(100.0));
                    ui.set_max_width((width - rail_width - 20.0).max(100.0));
                    self.chat_thread_content(ui, c);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(rail_width);
                    ui.set_max_width(rail_width);
                    let max_height = ui.available_height().max(90.0);
                    self.summary_rail(ui, c, max_height);
                });
            });
        } else {
            if self.show_summary && c.snapshot.is_some() {
                ui.collapsing("Chat summary", |ui| {
                    self.summary_rail(ui, c, 220.0);
                });
            }
            self.chat_thread_content(ui, c);
        }
    }
    fn summary_rail(&mut self, ui: &mut Ui, c: &mut AgentController, max_height: f32) {
        let Some(snapshot) = c.snapshot.as_ref() else {
            return;
        };
        let rail = crate::summary::project(&snapshot.cards);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                heading(ui, "Summary");
                if ui.button("×").clicked() {
                    self.show_summary = false;
                }
            });
            ScrollArea::vertical()
                .id_salt("native-agent-summary")
                .max_height(max_height)
                .show(ui, |ui| {
                    for (title, rows) in [
                        ("Tasks", &rail.tasks),
                        ("Changes", &rail.changes),
                        ("Attached", &rail.attached),
                    ] {
                        if rows.is_empty() {
                            continue;
                        }
                        ui.separator();
                        ui.weak(title);
                        for (index, row) in rows.iter().enumerate() {
                            ui.push_id((title, index), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if row.state == "running" {
                                        ui.spinner();
                                    }
                                    if ui.link(&row.title).clicked() {
                                        c.open_summary_row(&row.action);
                                    }
                                    if !row.state.is_empty() {
                                        ui.small(&row.state);
                                    }
                                    if !row.detail.is_empty() {
                                        ui.small(&row.detail);
                                    }
                                    if title == "Tasks" {
                                        ui.small(&row.kind);
                                    }
                                });
                            });
                        }
                    }
                    if rail.tasks.is_empty() && rail.changes.is_empty() && rail.attached.is_empty()
                    {
                        ui.weak("Nothing running, changed or attached");
                    }
                });
        });
    }
    fn chat_thread_content(&mut self, ui: &mut Ui, c: &mut AgentController) {
        let Some(s) = c.snapshot.clone() else {
            self.confirm = None;
            ui.weak("Select or create a conversation.");
            return;
        };
        let chat_id = text(&s.conversation, "id");
        if self.selected_for_rename.as_deref() != Some(&chat_id) {
            self.rename = text(&s.conversation, "title");
            self.selected_for_rename = Some(chat_id.clone());
            self.confirm = None;
            self.chat_delete_confirm = None;
            self.revert_confirm = None;
            self.file_query.clear();
            self.show_permissions = false;
        }
        ui.horizontal_wrapped(|ui| {
            heading(ui, &text(&s.conversation, "title"));
            let model = text(&s.conversation, "modelId");
            if !model.is_empty() {
                ui.small(format!("Model: {model}"));
            }
            ui.small(format!(
                "Permission: {}",
                text(&s.conversation, "permission")
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.rename)
                    .desired_width(150.)
                    .hint_text("Title"),
            );
            if ui.button("Rename").clicked() {
                c.update_title(&self.rename);
            }
            let pinned = truth(&s.conversation, "pinned");
            if ui.button(if pinned { "Unpin" } else { "Pin" }).clicked() {
                c.set_pinned(!pinned);
            }
            let archived = truth(&s.conversation, "archived");
            if ui
                .button(if archived { "Unarchive" } else { "Archive" })
                .clicked()
            {
                c.set_archived(!archived);
            }
            if ui.button("Export Markdown").clicked() {
                c.export_chat();
            }
            if ui.button("Delete…").clicked() {
                self.chat_delete_confirm = Some(chat_id.clone());
            }
            if ui.button("Permission rules").clicked() {
                self.show_permissions = !self.show_permissions;
                if self.show_permissions {
                    c.load_permission_rules();
                }
            }
        });
        if let Some(name) = &c.last_export {
            ui.small(format!("Original worker exported: {name}"));
        }
        if self.chat_delete_confirm.as_deref() == Some(&chat_id) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    Color32::YELLOW,
                    "Delete this chat and its messages? Prior tool effects remain.",
                );
                if ui.button("Confirm delete").clicked() && c.delete_chat() {
                    self.chat_delete_confirm = None;
                }
                if ui.button("Cancel").clicked() {
                    self.chat_delete_confirm = None;
                }
            });
        }
        if self.show_permissions {
            ui.group(|ui| {
                heading(ui, "Original conversation permission rules");
                let rows = c.permission_rules.clone();
                for rule in rows {
                    let id = text(&rule, "id");
                    ui.horizontal_wrapped(|ui| {
                        ui.label(text(&rule, "action"));
                        if let Some(risks) = rule.get("risks").and_then(Value::as_array) {
                            ui.small(
                                risks
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                        }
                        if ui.button("Revoke").clicked() {
                            c.revoke_permission(&id);
                        }
                    });
                }
            });
        }
        let activity = s.conversation.get("activity").unwrap_or(&Value::Null);
        if truth(activity, "waitingApproval") {
            ui.colored_label(Color32::YELLOW, "Approval needed");
        }
        if truth(activity, "running") {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Agent is running");
                if ui.button("Stop").clicked() {
                    c.stop();
                }
            });
        }
        if c.selected_child().is_some() {
            self.child_view(ui, c);
            return;
        }
        let scroll_h = (ui.available_height() - 112.0).max(100.0);
        ScrollArea::vertical()
            .id_salt(("native-thread", chat_id.as_str()))
            .max_height(scroll_h)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if s.next_before.is_some() && ui.button("Load earlier messages").clicked() {
                    c.load_earlier();
                }
                for card in &s.cards {
                    self.card(ui, card, c);
                }
                if s.cards.is_empty() {
                    ui.weak("No messages.");
                }
            });
        ui.separator();
        ui.collapsing("Attachments",|ui|{
            if ui.add_enabled(!c.raw_attachment_pending(),egui::Button::new("Choose file or image…")).clicked(){c.request_attachment_picker();}
            if c.picker_waiting(){ui.horizontal_wrapped(|ui|{ui.small("Waiting for authorized Shell file selection");if ui.button("Cancel picker").clicked(){c.cancel_attachment_picker();}});}
            if let Some(picked)=c.picked_attachment().cloned(){
                ui.horizontal_wrapped(|ui|{
                    ui.label(format!("{} ({} bytes)",picked.name,picked.size));
                    if ui.button("Attach selected file").clicked(){c.upload_picked_attachment();}
                    if ui.button("Discard").clicked(){c.discard_picked_attachment();}
                });
            }
            if c.raw_uploading(){ui.spinner();ui.small("Uploading selected file through original Agent");}

            ui.horizontal(|ui|{
                ui.add(TextEdit::singleline(&mut self.file_query).hint_text("File name"));
                if ui.button("Find files").clicked(){c.find_files(&self.file_query);}
            });
            ScrollArea::vertical().id_salt("native-agent-file-choices").max_height(95.).show(ui,|ui|{
                for f in c.files.clone(){
                    ui.horizontal(|ui|{ui.label(&f.path);if ui.button("Attach").clicked(){c.attach_file_choice(&f.path);}});
                }
            });
            for item in c.current_attachments().to_vec(){
                ui.horizontal(|ui|{ui.label(format!("Attached: {}",item.label));if ui.button("Remove").clicked(){c.remove_attachment(&item.id);}});
            }
            ui.small("Files are selected and read by the original authorized Agent; no native filesystem access.");
        });
        if let Some(queued) = s.conversation.get("queued").and_then(Value::as_array) {
            for (index, message) in queued.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!("Queued: {}", message.as_str().unwrap_or("")));
                    if ui.button("Remove queued").clicked() {
                        c.remove_queued(index);
                    }
                });
            }
        }
        ui.add(
            TextEdit::multiline(&mut self.draft)
                .hint_text("Message Agent")
                .desired_rows(3)
                .desired_width(ui.available_width()),
        );
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.include_view, "Include current view");
            let model_available = s
                .conversation
                .get("modelId")
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty());
            if ui
                .add_enabled(
                    model_available
                        && !c.sending()
                        && !c.raw_attachment_pending()
                        && (!self.draft.trim().is_empty() || !c.current_attachments().is_empty()),
                    egui::Button::new("Send"),
                )
                .clicked()
            {
                c.send_text(&self.draft, self.include_view);
            }
            if truth(activity, "running")
                && c.current_attachments().is_empty()
                && !self.draft.trim().is_empty()
                && ui.button("Queue").clicked()
            {
                c.queue_chat(&self.draft);
            }
            if !model_available {
                ui.weak("No configured model for this chat.");
            }
        });
    }
    fn child_view(&mut self, ui: &mut Ui, c: &mut AgentController) {
        let child_id = c.selected_child().unwrap_or("").to_owned();
        if ui.button("← Back to conversation").clicked() {
            c.close_child();
            self.child_stop_confirm = None;
            return;
        }
        let Some(thread) = c.child_thread.clone() else {
            ui.spinner();
            ui.weak("Reading original child journal");
            return;
        };
        heading(ui, &text(&thread.child, "title"));
        ui.small(format!(
            "Subagent · {} · {}",
            text(&thread.child, "modelId"),
            text(&thread.child, "state")
        ));
        let running = matches!(
            text(&thread.child, "state").as_str(),
            "running" | "waiting_business" | "waiting_approval" | "stopping"
        );
        if running {
            ui.horizontal_wrapped(|ui| {
                if self.child_stop_confirm.as_deref() == Some(&child_id) {
                    ui.colored_label(Color32::YELLOW, "Stop this exact subagent?");
                    if ui.button("Confirm stop").clicked() && c.stop_child(&child_id) {
                        self.child_stop_confirm = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.child_stop_confirm = None;
                    }
                } else if ui.button("Stop subagent…").clicked() {
                    self.child_stop_confirm = Some(child_id.clone());
                }
            });
        }
        ScrollArea::vertical()
            .id_salt(("native-agent-child", &child_id))
            .show(ui, |ui| {
                for card in &thread.cards {
                    ui.push_id(text(card, "id"), |ui| match text(card, "type").as_str() {
                        "thinking" => {
                            ui.collapsing("Reasoning", |ui| {
                                ui.label(text(card, "text"));
                            });
                        }
                        "process_group" => {
                            ui.collapsing(text(card, "title"), |ui| {
                                for step in card
                                    .get("steps")
                                    .and_then(Value::as_array)
                                    .into_iter()
                                    .flatten()
                                {
                                    ui.label(format!(
                                        "{} · {}",
                                        text(step, "title"),
                                        text(step, "state")
                                    ));
                                    if let Some(details) = step.get("details") {
                                        if let Some(note) =
                                            details.get("text").and_then(Value::as_str)
                                        {
                                            ui.label(note);
                                        }
                                    }
                                }
                            });
                        }
                        "answer" => {
                            ui.label(text(card, "text"));
                        }
                        "approval" => {
                            ui.colored_label(
                                Color32::YELLOW,
                                "Approval: review in parent conversation",
                            );
                            ui.small(text(card, "state"));
                        }
                        "error" => {
                            ui.colored_label(Color32::LIGHT_RED, text(card, "message"));
                        }
                        "task" | "result" | "summary" => {
                            heading(ui, &text(card, "title"));
                            ui.label(text(card, "state"));
                            ui.small(text(card, "subtitle"));
                        }
                        _ => {
                            ui.weak(text(card, "type"));
                        }
                    });
                }
                if thread.cards.is_empty() {
                    ui.weak("No child detail records yet.");
                }
                let result = text(&thread.child, "resultPreview");
                if !result.is_empty() {
                    ui.separator();
                    ui.label(result);
                }
            });
    }
    fn card(&mut self, ui: &mut Ui, card: &Value, c: &mut AgentController) {
        let kind = text(card, "type");
        let id = text(card, "id");
        ui.push_id(&id, |ui| {
            match kind.as_str() {
                "answer" => {
                    let role = text(card, "role");
                    heading(ui, if role == "user" { "You" } else { "Agent" });
                    if role == "user" {
                        ui.label(text(card, "text"));
                    } else {
                        crate::markdown::render(ui, &text(card, "text"), card, c);
                    }
                    if ui.button("Fork chat from message").clicked() {
                        c.fork_chat(&id);
                    }
                    if role == "user" {
                        if self.rewrite_editor.as_ref().is_some_and(|(k, _)| k == &id) {
                            let mut confirmed = false;
                            let mut cancelled = false;
                            if let Some((_, draft)) = &mut self.rewrite_editor {
                                ui.add(TextEdit::multiline(draft).desired_rows(3));
                                ui.checkbox(&mut self.rewrite_undo, "Undo later original changes");
                                ui.colored_label(
                                    Color32::YELLOW,
                                    "Rewind this conversation and send the edited message again?",
                                );
                                ui.horizontal(|ui| {
                                    if ui.button("Confirm edit and resend").clicked() {
                                        confirmed = c.rewrite_chat(&id, draft, self.rewrite_undo);
                                    }
                                    if ui.button("Cancel").clicked() {
                                        cancelled = true;
                                    }
                                });
                            }
                            if confirmed || cancelled {
                                self.rewrite_editor = None;
                            }
                        } else if ui.button("Edit and resend…").clicked() {
                            self.rewrite_editor = Some((id.clone(), text(card, "text")));
                            self.rewrite_undo = false;
                        }
                    }
                    if let Some(files) = card.get("materials").and_then(Value::as_array) {
                        for file in files {
                            if ui
                                .link(format!("Attachment: {}", text(file, "name")))
                                .clicked()
                            {
                                c.open_attachment(&id, &text(file, "id"));
                            }
                        }
                    }
                    if let Some(sources) = card.get("sources").and_then(Value::as_array) {
                        for source in sources {
                            let url = text(source, "url");
                            if ui
                                .link(format!("Source: {}", text(source, "title")))
                                .clicked()
                            {
                                c.open_source(&id, &url);
                            }
                        }
                    }
                }
                "thinking" => {
                    ui.collapsing("Reasoning", |ui| {
                        ui.label(text(card, "text"));
                    });
                }
                "process_group" => {
                    ui.collapsing(format!("Work · {}", text(card, "title")), |ui| {
                        if let Some(steps) = card.get("steps").and_then(Value::as_array) {
                            for step in steps {
                                ui.label(format!(
                                    "{} · {}",
                                    text(step, "title"),
                                    text(step, "state")
                                ));
                            }
                        }
                    });
                }
                "approval" => {
                    let state = text(card, "state");
                    heading(ui, &format!("Approval · {state}"));
                    ui.label(text(card, "action"));
                    if let Some(risks) = card
                        .get("proposal")
                        .and_then(|p| p.get("risks"))
                        .and_then(Value::as_array)
                    {
                        ui.small(format!(
                            "Effects: {}",
                            risks
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    if let Some(input) = card.get("input") {
                        ui.monospace(serde_json::to_string_pretty(input).unwrap_or_default());
                    }
                    if state == "waiting"
                        && let Some(version) = card.get("version").and_then(Value::as_u64)
                    {
                        if self.confirm.as_ref() == Some(&(id.clone(), version)) {
                            ui.colored_label(Color32::YELLOW, "Allow this exact action once?");
                            ui.horizontal(|ui| {
                                if ui.button("Confirm allow").clicked() {
                                    if c.decide(&id, version, true) {
                                        self.confirm = None;
                                    }
                                }
                                if ui.button("Cancel").clicked() {
                                    self.confirm = None;
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                if ui.button("Review allow once").clicked() {
                                    self.confirm = Some((id.clone(), version));
                                }
                                if ui.button("Deny").clicked() {
                                    c.decide(&id, version, false);
                                }
                            });
                        }
                    }
                }
                "plan" => {
                    heading(ui, "Proposed plan");
                    ui.label(text(card, "text"));
                    if text(card, "state") == "waiting" {
                        ui.horizontal(|ui| {
                            if ui.button("Accept plan").clicked() {
                                c.decide_plan(&id, true);
                            }
                            if ui.button("Skip plan").clicked() {
                                c.decide_plan(&id, false);
                            }
                        });
                    }
                }
                "error" => {
                    ui.colored_label(Color32::LIGHT_RED, text(card, "message"));
                    if ui.button("Retry").clicked() {
                        c.retry_card(&id);
                    }
                }
                "todos" => {
                    heading(ui, "To do");
                    if let Some(items) = card.get("items").and_then(Value::as_array) {
                        for item in items {
                            ui.label(format!(
                                "{} · {}",
                                text(item, "status"),
                                text(item, "content")
                            ));
                        }
                    }
                }
                "child_run" => {
                    heading(ui, &format!("Subagent · {}", text(card, "title")));
                    ui.label(text(card, "state"));
                    if ui.button("Open child thread").clicked() {
                        c.select_child(&id);
                    }
                }
                "task" | "result" | "summary" => {
                    heading(ui, &format!("{} · {}", kind, text(card, "title")));
                    ui.label(text(card, "state"));
                    let sub = text(card, "subtitle");
                    if !sub.is_empty() {
                        ui.label(sub);
                    }
                    if let Some(items) = card.get("keyNumbers").and_then(Value::as_array) {
                        for item in items {
                            ui.label(format!(
                                "{}: {} {}",
                                text(item, "label"),
                                text(item, "value"),
                                text(item, "unit")
                            ));
                        }
                    }
                    if card.get("openTarget").is_some_and(Value::is_object)
                        && ui.button("Open original target").clicked()
                    {
                        c.open_card_target(&id, None);
                    }
                }
                "changes" => {
                    heading(ui, "Changes");
                    if let Some(items) = card.get("items").and_then(Value::as_array) {
                        for (index, item) in items.iter().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!(
                                    "{} · {}",
                                    text(item, "label"),
                                    text(item, "kind")
                                ));
                                if (item.get("openTarget").is_some_and(Value::is_object)
                                    || text(item, "objectId").starts_with('/'))
                                    && ui.button("Open").clicked()
                                {
                                    c.open_change_item(&id, index);
                                }
                            });
                        }
                    }
                    let turn = text(card, "turnId");
                    let redo = truth(card, "undone");
                    if !turn.is_empty() {
                        if self.revert_confirm.as_ref() == Some(&(turn.clone(), redo)) {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    Color32::YELLOW,
                                    if redo {
                                        "Redo original changes?"
                                    } else {
                                        "Undo original changes?"
                                    },
                                );
                                if ui.button("Confirm").clicked() && c.revert_turn(&turn, redo) {
                                    self.revert_confirm = None;
                                }
                                if ui.button("Cancel").clicked() {
                                    self.revert_confirm = None;
                                }
                            });
                        } else if ui.button(if redo { "Redo…" } else { "Undo…" }).clicked() {
                            self.revert_confirm = Some((turn, redo));
                        }
                    }
                    if let Some(items) = card.get("items").and_then(Value::as_array) {
                        for item in items {
                            ui.label(format!("{} · {}", text(item, "kind"), text(item, "label")));
                        }
                    }
                }
                "compaction" => {
                    ui.weak("Conversation compacted");
                }
                "memory_saved" => {
                    ui.label("Memory saved");
                    if let Some(m) = card.get("memory") {
                        ui.label(text(m, "body"));
                    }
                }
                "experience_note" | "experience_promoted" => {
                    ui.label(text(card, "label"));
                    ui.label(text(card, "text"));
                }
                _ => {
                    ui.weak(format!(
                        "Unsupported card: {kind} (open original Agent to see details)"
                    ));
                }
            }
            ui.add_space(8.0);
        });
    }
    fn experience_settings(
        &mut self,
        ui: &mut Ui,
        c: &mut AgentController,
        entry: &Value,
        line: &str,
    ) {
        let models = c
            .settings
            .as_ref()
            .and_then(|x| x.get("models"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let current = text(entry, "model");
        ui.label("Configured model");
        let mut selected = current.clone();
        let label = models
            .iter()
            .find(|m| text(m, "id") == current)
            .map(|m| text(m, "model"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if current.is_empty() {
                    "No model selected".into()
                } else {
                    "Unavailable model".into()
                }
            });
        ui.add_enabled_ui(!c.bot_writing(), |ui| {
            egui::ComboBox::from_id_salt(("bot-experience-model", line))
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for model in models
                        .iter()
                        .filter(|m| m.get("tools").and_then(Value::as_bool) != Some(false))
                    {
                        let id = text(model, "id");
                        if !id.is_empty() {
                            ui.selectable_value(&mut selected, id, text(model, "model"));
                        }
                    }
                    if models.is_empty() {
                        ui.weak("Configure a model in Agent settings first.");
                    }
                });
        });
        if selected != current {
            c.set_bot_model(&selected);
        }
        ui.separator();
        heading(ui, "Experience");
        ui.small("Experimental • lessons and ledger in an originally authorized writable folder. Ask first requires the original approval; at most 12 standing lessons.");
        let mode = ExperienceMode::from_entry(entry).unwrap_or(ExperienceMode::Off);
        ui.horizontal_wrapped(|ui| {
            for (choice, label) in [
                (ExperienceMode::Off, "Off"),
                (ExperienceMode::Ask, "Ask first"),
                (ExperienceMode::Auto, "Auto"),
            ] {
                if ui
                    .add_enabled(
                        !c.bot_writing(),
                        egui::Button::selectable(mode == choice, label),
                    )
                    .clicked()
                    && mode != choice
                {
                    if choice == ExperienceMode::Auto {
                        self.experience_auto_confirm = Some(line.into());
                    } else {
                        self.experience_auto_confirm = None;
                        c.set_experience_mode(choice);
                    }
                }
            }
        });
        if self.experience_auto_confirm.as_deref() == Some(line) {
            ui.colored_label(
                Color32::YELLOW,
                "Enable the original automatic experience mode for this bot?",
            );
            ui.horizontal(|ui| {
                if ui.button("Confirm Auto").clicked()
                    && c.set_experience_mode(ExperienceMode::Auto)
                {
                    self.experience_auto_confirm = None;
                }
                if ui.button("Cancel").clicked() {
                    self.experience_auto_confirm = None;
                }
            });
        }
        if mode == ExperienceMode::Off {
            return;
        }
        let folder = crate::bot_experience::folder_from_entry(entry).unwrap_or_default();
        let folders = c.experience_folders().to_vec();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Write to: {folder}"));
            if ui
                .add_enabled(!c.bot_writing(), egui::Button::new("Writable folders…"))
                .clicked()
            {
                c.load_experience_folders();
            }
        });
        if !folders.is_empty() {
            let mut chosen = folder.clone();
            ui.add_enabled_ui(!c.bot_writing(), |ui| {
                egui::ComboBox::from_id_salt(("bot-experience-folder", line))
                    .selected_text(&folder)
                    .show_ui(ui, |ui| {
                        for f in &folders {
                            ui.selectable_value(&mut chosen, f.id.clone(), &f.label);
                        }
                    });
            });
            if chosen != folder {
                c.set_experience_folder(&chosen);
            }
        }
        let summary = entry.get("experience").unwrap_or(&Value::Null);
        let count = |k: &str| summary.get(k).and_then(Value::as_u64).unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !c.bot_writing(),
                    egui::Button::new(format!(
                        "Lessons {} ({} standing)",
                        count("lessonsCount"),
                        count("standingCount")
                    )),
                )
                .clicked()
            {
                self.experience_rollback_confirm = None;
                c.open_experience(ExperienceFile::Lessons);
            }
            if ui
                .add_enabled(
                    !c.bot_writing(),
                    egui::Button::new(format!("Ledger {}", count("ledgerCount"))),
                )
                .clicked()
            {
                self.experience_rollback_confirm = None;
                c.open_experience(ExperienceFile::Ledger);
            }
        });
    }
    fn experience_editor(&mut self, ui: &mut Ui, c: &mut AgentController) {
        let Some(session) = c.experience_session().cloned() else {
            return;
        };
        let busy = c.experience_busy();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("← Back")).clicked() && c.close_experience()
            {
                self.experience_rollback_confirm = None;
            }
            heading(
                ui,
                &format!("{}/experience/{}.md", session.folder, session.file.key()),
            );
            if busy {
                ui.spinner();
            }
        });
        if c.experience_session().is_none() {
            return;
        }
        if session.stale {
            ui.colored_label(Color32::YELLOW,"The selected bot's folder or mode changed. This draft cannot be saved here; copy or cancel it, then reopen.");
        }
        if let Some(mut draft) = session.draft.clone() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!busy && !session.stale, egui::Button::new("Save"))
                    .clicked()
                {
                    c.save_experience();
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("Cancel edit"))
                    .clicked()
                {
                    c.cancel_experience_edit();
                }
                if ui.button("Copy draft").clicked() {
                    ui.ctx().copy_text(draft.clone());
                }
            });
            ScrollArea::vertical()
                .id_salt(("experience-editor", session.epoch))
                .show(ui, |ui| {
                    let response = ui.add_enabled(
                        !busy,
                        TextEdit::multiline(&mut draft)
                            .desired_width(f32::INFINITY)
                            .desired_rows(18)
                            .code_editor(),
                    );
                    if response.changed() {
                        c.edit_experience_draft(&draft);
                    }
                });
            return;
        }
        let Some(doc) = session.document.as_ref() else {
            ui.weak("Awaiting original experience files.");
            if ui
                .add_enabled(!busy && !session.stale, egui::Button::new("Reload"))
                .clicked()
            {
                c.open_experience(session.file);
            }
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy && !session.stale, egui::Button::new("Edit"))
                .clicked()
            {
                c.begin_experience_edit();
            }
            if ui
                .add_enabled(!busy && !session.stale, egui::Button::new("Reload"))
                .clicked()
            {
                c.open_experience(session.file);
            }
        });
        if session.file == ExperienceFile::Lessons && !doc.backups.is_empty() {
            ui.collapsing("Rollback to backup", |ui| {
                for backup in &doc.backups {
                    if ui
                        .add_enabled(!busy && !session.stale, egui::Button::new(&backup.at))
                        .clicked()
                    {
                        self.experience_rollback_confirm = Some((
                            session.bot_id.clone(),
                            session.epoch,
                            backup.backup_id.clone(),
                        ));
                    }
                }
            });
        }
        if let Some((bot, epoch, backup)) = self.experience_rollback_confirm.clone() {
            if bot == session.bot_id && epoch == session.epoch {
                ui.colored_label(Color32::YELLOW,"Restore the selected lessons backup? Original Worker preserves the current lessons when needed.");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !busy && !session.stale,
                            egui::Button::new("Confirm rollback"),
                        )
                        .clicked()
                        && c.rollback_experience(&backup)
                    {
                        self.experience_rollback_confirm = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.experience_rollback_confirm = None;
                    }
                });
            } else {
                self.experience_rollback_confirm = None;
            }
        }
        let markdown = doc.markdown(session.file);
        ScrollArea::vertical()
            .id_salt(("experience-document", session.epoch))
            .show(ui, |ui| {
                if markdown.trim().is_empty() {
                    ui.weak(if session.file == ExperienceFile::Lessons {
                        "No lessons recorded yet"
                    } else {
                        "No ledger entries yet"
                    });
                } else {
                    // Original experience preview hides internal Markdown comments;
                    // raw editor still retains them byte-for-byte. No links open.
                    let re = regex::Regex::new(r"(?s)<!--.*?-->\s*").expect("constant regex");
                    let visible = re.replace_all(markdown, "");
                    crate::markdown::render(ui, &visible, &Value::Null, c);
                }
            });
    }
    fn bots(&mut self, ui: &mut Ui, c: &mut AgentController) {
        if let Some((line, sent)) = c.take_sent_bot_text() {
            if c.selected_bot() == Some(&line) && self.bot_draft == sent {
                self.bot_draft.clear();
            }
        }
        let data = c.bots.clone().unwrap_or(Value::Null);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(200.);
                heading(ui, "Bots and groups");
                ui.collapsing("New bot", |ui| {
                    ui.add(TextEdit::singleline(&mut self.bot_name).hint_text("Name"));
                    ui.add(
                        TextEdit::multiline(&mut self.bot_duty)
                            .hint_text("Duty")
                            .desired_rows(2),
                    );
                    if ui
                        .add_enabled(
                            !c.bot_writing() && !self.bot_name.trim().is_empty(),
                            egui::Button::new("Create bot"),
                        )
                        .clicked()
                    {
                        c.create_bot(&self.bot_name, &self.bot_duty);
                    }
                });
                ui.collapsing("New group", |ui| {
                    if let Some(rows) = data.get("bots").and_then(Value::as_array) {
                        let available: BTreeSet<_> = rows
                            .iter()
                            .filter(|r| !truth(r, "hidden"))
                            .map(|r| text(r, "id"))
                            .collect();
                        self.group_members.retain(|key| available.contains(key));
                        for bot in rows.iter().filter(|r| !truth(r, "hidden")) {
                            let id = text(bot, "id");
                            let mut checked = self.group_members.contains(&id);
                            if ui.checkbox(&mut checked, text(bot, "name")).changed() {
                                if checked {
                                    self.group_members.insert(id);
                                } else {
                                    self.group_members.remove(&id);
                                }
                            }
                        }
                    }
                    if ui
                        .add_enabled(
                            !c.bot_writing() && self.group_members.len() >= 2,
                            egui::Button::new("Create group"),
                        )
                        .clicked()
                    {
                        let members = self.group_members.iter().cloned().collect::<Vec<_>>();
                        c.create_group(&members);
                    }
                });
                ui.checkbox(&mut self.show_hidden_bots, "Show hidden");
                ScrollArea::vertical()
                    .id_salt("native-bot-list")
                    .max_height(ui.available_height().max(120.))
                    .show(ui, |ui| {
                        for key in ["bots", "groups"] {
                            if let Some(rows) = data.get(key).and_then(Value::as_array) {
                                for row in rows {
                                    if truth(row, "hidden") && !self.show_hidden_bots {
                                        continue;
                                    }
                                    let line = text(row, "id");
                                    let title = text(row, "name");
                                    let mark = if truth(row, "pinned") { "★ " } else { "" };
                                    let status = text(row, "state");
                                    if ui
                                        .selectable_label(
                                            c.selected_bot() == Some(&line),
                                            format!("{mark}{title} {status}"),
                                        )
                                        .clicked()
                                    {
                                        self.confirm = None;
                                        c.select_bot(&line);
                                    }
                                }
                            }
                        }
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().max(100.));
                let Some(line) = c.selected_bot().map(str::to_owned) else {
                    ui.weak("Select a bot or group.");
                    return;
                };
                if c.experience_session().is_some() {
                    self.experience_editor(ui, c);
                    return;
                }
                let Some(entry) = c.bot_entry(&line).cloned() else {
                    ui.weak("Awaiting bot list");
                    return;
                };
                if self.bot_editor.as_deref() != Some(&line) {
                    self.bot_editor = Some(line.clone());
                    self.bot_edit_name = text(&entry, "name");
                    self.bot_edit_duty = text(&entry, "duty");
                    self.bot_draft.clear();
                    self.bot_delete_confirm = None;
                    self.experience_rollback_confirm = None;
                    self.experience_auto_confirm = None;
                    self.confirm = None;
                    self.routine_delete_confirm = None;
                    self.routine_editor = None;
                    self.routine_name.clear();
                    self.routine_instruction.clear();
                    self.routine_when.clear();
                    self.routine_active = false;
                }
                heading(ui, &text(&entry, "name"));
                ui.small(format!(
                    "{} · {}",
                    text(&entry, "state"),
                    text(&entry, "permission")
                ));
                if let Some(reason) = entry.get("unavailableReason").and_then(Value::as_str) {
                    ui.colored_label(Color32::YELLOW, reason);
                }
                ui.collapsing("Manage", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.bot_edit_name)
                                .hint_text("Name")
                                .desired_width(150.),
                        );
                        if ui
                            .add_enabled(!c.bot_writing(), egui::Button::new("Rename"))
                            .clicked()
                        {
                            c.rename_bot(&self.bot_edit_name);
                        }
                        let pinned = truth(&entry, "pinned");
                        let hidden = truth(&entry, "hidden");
                        if ui
                            .add_enabled(
                                !c.bot_writing(),
                                egui::Button::new(if pinned { "Unpin" } else { "Pin" }),
                            )
                            .clicked()
                        {
                            c.set_bot_pinned(!pinned);
                        }
                        if ui
                            .add_enabled(
                                !c.bot_writing(),
                                egui::Button::new(if hidden { "Show" } else { "Hide" }),
                            )
                            .clicked()
                        {
                            c.set_bot_hidden(!hidden);
                        }
                    });
                    if entry.get("duty").is_some() {
                        ui.add(
                            TextEdit::multiline(&mut self.bot_edit_duty)
                                .hint_text("Duty")
                                .desired_rows(2),
                        );
                        if ui
                            .add_enabled(!c.bot_writing(), egui::Button::new("Save duty"))
                            .clicked()
                        {
                            c.change_bot_duty(&self.bot_edit_duty);
                        }
                    }
                    if self.bot_delete_confirm.as_deref() == Some(&line) {
                        ui.colored_label(Color32::YELLOW, "Delete this bot/group and its thread?");
                        ui.horizontal(|ui| {
                            if ui.button("Confirm delete").clicked() && c.delete_bot_entry() {
                                self.bot_delete_confirm = None;
                            }
                            if ui.button("Cancel").clicked() {
                                self.bot_delete_confirm = None;
                            }
                        });
                    } else if ui.button("Delete…").clicked() {
                        self.bot_delete_confirm = Some(line.clone());
                    }
                });
                if entry.get("duty").is_some() {
                    ui.collapsing("Model and experience", |ui| {
                        self.experience_settings(ui, c, &entry, &line)
                    });
                }
                if entry.get("routines").is_some() {
                    ui.collapsing("Routines", |ui| self.routines(ui, c, &entry));
                }
                let Some(thread) = c.bot_thread.clone() else {
                    ui.weak("Awaiting original thread");
                    return;
                };
                if truth(&thread, "running") {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Running");
                        if ui
                            .add_enabled(!c.bot_writing(), egui::Button::new("Stop"))
                            .clicked()
                        {
                            c.stop_bot();
                        }
                    });
                }
                for skipped in &c.skipped_bot_recipients {
                    ui.colored_label(
                        Color32::YELLOW,
                        format!(
                            "{} did not receive the last message: {}",
                            text(skipped, "name"),
                            text(skipped, "reason")
                        ),
                    );
                }
                let scroll_h = (ui.available_height() - 100.).max(100.);
                ScrollArea::vertical()
                    .id_salt(("native-bot-thread", line))
                    .max_height(scroll_h)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if let Some(blocks) = thread.get("blocks").and_then(Value::as_array) {
                            for block in blocks {
                                ui.separator();
                                ui.small(text(block, "at"));
                                if let Some(wake) = block.get("wake") {
                                    ui.small(format!(
                                        "{} · {}",
                                        text(wake, "kind"),
                                        text(wake, "routine")
                                    ));
                                }
                                if let Some(items) = block.get("items").and_then(Value::as_array) {
                                    for item in items {
                                        heading(ui, &text(item, "kind"));
                                        ui.label(text(item, "text"));
                                    }
                                }
                                if let Some(s) = block.get("snapshot") {
                                    if let Some(cards) = s.get("cards").and_then(Value::as_array) {
                                        for card in cards {
                                            if text(card, "type") == "approval"
                                                && text(card, "state") == "waiting"
                                            {
                                                let id = text(card, "id");
                                                heading(
                                                    ui,
                                                    &format!("Approval · {}", text(card, "action")),
                                                );
                                                if let Some(risks) = card
                                                    .get("proposal")
                                                    .and_then(|p| p.get("risks"))
                                                    .and_then(Value::as_array)
                                                {
                                                    ui.small(format!(
                                                        "Effects: {}",
                                                        risks
                                                            .iter()
                                                            .filter_map(Value::as_str)
                                                            .collect::<Vec<_>>()
                                                            .join(", ")
                                                    ));
                                                }
                                                if let Some(input) = card.get("input") {
                                                    ui.monospace(
                                                        serde_json::to_string_pretty(input)
                                                            .unwrap_or_default(),
                                                    );
                                                }
                                                if let Some(version) =
                                                    card.get("version").and_then(Value::as_u64)
                                                {
                                                    if self.confirm.as_ref()
                                                        == Some(&(id.clone(), version))
                                                    {
                                                        ui.colored_label(
                                                            Color32::YELLOW,
                                                            "Allow once?",
                                                        );
                                                        ui.horizontal(|ui| {
                                                            if ui.button("Confirm allow").clicked()
                                                                && c.bot_decide(&id, version, true)
                                                            {
                                                                self.confirm = None;
                                                            }
                                                            if ui.button("Cancel").clicked() {
                                                                self.confirm = None;
                                                            }
                                                        });
                                                    } else {
                                                        ui.horizontal(|ui| {
                                                            if ui.button("Review allow").clicked() {
                                                                self.confirm =
                                                                    Some((id.clone(), version));
                                                            }
                                                            if ui.button("Deny").clicked() {
                                                                c.bot_decide(&id, version, false);
                                                            }
                                                        });
                                                    }
                                                }
                                            } else {
                                                heading(ui, &text(card, "type"));
                                                ui.label(text(card, "text"));
                                                ui.label(text(card, "title"));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    });
                ui.add(
                    TextEdit::multiline(&mut self.bot_draft)
                        .hint_text("Message selected bot or group")
                        .desired_rows(3)
                        .desired_width(ui.available_width()),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !c.bot_writing() && !self.bot_draft.trim().is_empty(),
                            egui::Button::new("Send"),
                        )
                        .clicked()
                    {
                        c.send_bot_text(&self.bot_draft, false);
                    }
                    ui.small(
                        "Original recipient/permission handling; partial delivery is reported.",
                    );
                });
            });
        });
    }
    fn routines(&mut self, ui: &mut Ui, c: &mut AgentController, entry: &Value) {
        if let Some(rows) = entry.get("routines").and_then(Value::as_array) {
            for row in rows {
                let rid = text(row, "id");
                let name = text(row, "name");
                let active = truth(row, "active");
                ui.push_id(&rid, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        heading(ui, &name);
                        let when = row
                            .get("when")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(" · ")
                            })
                            .unwrap_or_default();
                        ui.label(when);
                        if ui
                            .add_enabled(
                                !c.bot_writing(),
                                egui::Button::new(if active { "Pause" } else { "Enable" }),
                            )
                            .clicked()
                        {
                            c.toggle_bot_routine(&rid, !active);
                        }
                        if ui.button("Edit").clicked() {
                            self.routine_editor = Some(rid.clone());
                            self.routine_edit_name = name.clone();
                            self.routine_edit_instruction = text(row, "instruction");
                        }
                        if ui.button("Delete…").clicked() {
                            self.routine_delete_confirm = Some(rid.clone());
                        }
                    });
                    if self.routine_editor.as_deref() == Some(&rid) {
                        ui.add(TextEdit::singleline(&mut self.routine_edit_name).hint_text("Name"));
                        ui.add(
                            TextEdit::multiline(&mut self.routine_edit_instruction)
                                .hint_text("Instruction")
                                .desired_rows(2),
                        );
                        if ui
                            .add_enabled(!c.bot_writing(), egui::Button::new("Save changes"))
                            .clicked()
                            && c.edit_bot_routine(
                                &rid,
                                &self.routine_edit_name,
                                &self.routine_edit_instruction,
                            )
                        {
                            self.routine_editor = None;
                        }
                    }
                    if self.routine_delete_confirm.as_deref() == Some(&rid) {
                        ui.horizontal(|ui| {
                            ui.colored_label(Color32::YELLOW, "Delete routine? Past runs remain.");
                            if ui.button("Confirm delete").clicked() && c.delete_bot_routine(&rid) {
                                self.routine_delete_confirm = None;
                            }
                            if ui.button("Cancel").clicked() {
                                self.routine_delete_confirm = None;
                            }
                        });
                    }
                });
            }
        }
        ui.collapsing("New scheduled routine",|ui|{
            ui.add(TextEdit::singleline(&mut self.routine_name).hint_text("Name"));
            ui.add(TextEdit::multiline(&mut self.routine_instruction).hint_text("Instruction").desired_rows(2));
            ui.add(TextEdit::singleline(&mut self.routine_when).hint_text("When, in words"));
            ui.add(TextEdit::singleline(&mut self.routine_zone).hint_text("IANA time zone"));
            ui.add(TextEdit::singleline(&mut self.routine_rrule).hint_text("RRULE"));
            ui.checkbox(&mut self.routine_active,"Enable immediately");
            if ui.add_enabled(!c.bot_writing(),egui::Button::new("Save routine")).clicked(){
                c.save_bot_schedule(&ScheduledRoutine{name:self.routine_name.clone(),instruction:self.routine_instruction.clone(),when:self.routine_when.clone(),rrule:self.routine_rrule.clone(),zone:self.routine_zone.clone(),active:self.routine_active});
            }
            ui.small("Original scheduler validates recurrence; event triggers and test runs remain in legacy Agent.");
        });
    }
}
