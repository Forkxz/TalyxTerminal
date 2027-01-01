//! The shared egui drawing editor presenter. No transport, mutation tracker,
//! or authority. The owning Chart/PanelParticipant supplies exact current
//! review state and handles typed events; observer mode cannot emit edits.
use crate::{
    drawing_commit::{Draft, DrawingReview, StoredDraft, eligible, stored_candidates},
    feed::Feed,
    panel_participant::SlotEditView,
};
use eframe::egui;
use egui_charts::widget::Chart;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Hidden,
    ReadOnly,
    OfflineExample,
    Editable,
}

pub use crate::drawing_commit::StoredKey;
/// These are borrowed views of the authority owner's exact state, not a
/// second review ledger or optimistic copies.
pub struct EditorContext<'a> {
    pub chart: &'a Chart,
    pub feed: &'a Feed,
    pub mode: EditorMode,
    pub ready: bool,
    pub busy: bool,
    pub reviewed_add: Option<(&'a Draft, bool)>,
    pub reviewed_stored: Option<(&'a StoredDraft, bool)>,
    pub sent_drawings: &'a BTreeSet<usize>,
    pub sent_stored: &'a BTreeSet<StoredKey>,
}

impl<'a> EditorContext<'a> {
    /// Build a presenter view directly from the mounted Chart participant.
    /// `owner_ready`/mode/busy must be supplied by the actual authenticated
    /// embedding; a local participant view does not grant write permission.
    pub fn from_slot(
        chart: &'a Chart,
        mode: EditorMode,
        owner_ready: bool,
        busy: bool,
        slot: &SlotEditView<'a>,
    ) -> Self {
        let (reviewed_add, reviewed_stored) =
            match slot.pending.as_ref().map(|p| (p.intent, p.sent)) {
                Some((intent, sent)) => match intent.review() {
                    DrawingReview::Add(d) => (Some((d, sent)), None),
                    DrawingReview::Stored(d) => (None, Some((d, sent))),
                },
                None => (None, None),
            };
        Self {
            chart,
            feed: slot.feed(),
            mode,
            ready: mode == EditorMode::Editable && owner_ready && slot.ready,
            busy,
            reviewed_add,
            reviewed_stored,
            sent_drawings: slot.sent_drawings,
            sent_stored: slot.sent_stored,
        }
    }
}
#[derive(Debug, Clone)]
pub enum EditorEvent {
    Review(DrawingReview),
    Confirm(DrawingReview),
    CancelAdd,
    CancelStored,
    StopTrackingAdd,
    StopTrackingStored,
    Error(String),
}

/// All fields are UI-only selection, editable text and opt-in controls.
/// An event is not a dispatch, and no event changes authoritative Chart data.
#[derive(Default)]
pub struct DrawingEditorUi {
    pub enable_drawing_add: bool,
    pub enable_stored_edit: bool,
    pub stored_editor: Option<StoredEditor>,
    pub draft_selection: Option<usize>,
    previous_mode: Option<EditorMode>,
}
impl DrawingEditorUi {
    pub fn invalidate(&mut self) {
        self.enable_drawing_add = false;
        self.enable_stored_edit = false;
        self.stored_editor = None;
        self.draft_selection = None;
    }
    fn enter_mode(&mut self, mode: EditorMode) {
        if self.previous_mode.is_some_and(|previous| previous != mode) {
            self.invalidate();
        }
        self.previous_mode = Some(mode);
    }
    pub fn show_add(&mut self, ui: &mut egui::Ui, ctx: &EditorContext<'_>) -> Option<EditorEvent> {
        self.enter_mode(ctx.mode);
        let mut event = None;
        if ctx.mode != EditorMode::Editable {
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.enable_drawing_add,
                "Allow explicit new drawing additions",
            );
            if !self.enable_drawing_add {
                return;
            }
            ui.label(
                "Appends local price-pane drawings only; existing edits use a separate review.",
            );
            let candidates = ctx
                .chart
                .drawings()
                .drawings
                .iter()
                .filter(|d| eligible(ctx.chart, d.id) && !ctx.sent_drawings.contains(&d.id))
                .map(|d| (d.id, format!("{:?} #{}", d.tool_type, d.id)))
                .collect::<Vec<_>>();
            if self
                .draft_selection
                .is_none_or(|id| !candidates.iter().any(|(n, _)| *n == id))
            {
                self.draft_selection = candidates.first().map(|(id, _)| *id);
            }
            egui::ComboBox::from_id_salt("save-drawing-selected")
                .selected_text(
                    candidates
                        .iter()
                        .find(|(id, _)| Some(*id) == self.draft_selection)
                        .map(|(_, s)| s.as_str())
                        .unwrap_or("No eligible local drawing"),
                )
                .show_ui(ui, |ui| {
                    for (id, label) in &candidates {
                        ui.selectable_value(&mut self.draft_selection, Some(*id), label);
                    }
                });
            let ready = ctx.ready
                && !ctx.busy
                && ctx.reviewed_add.is_none()
                && ctx.reviewed_stored.is_none();
            if ui
                .add_enabled(
                    ready && self.draft_selection.is_some(),
                    egui::Button::new("Review add"),
                )
                .clicked()
                && let Some(id) = self.draft_selection
            {
                match Draft::review(ctx.chart, ctx.feed, id) {
                    Ok(d) => {
                        event = Some(EditorEvent::Review(DrawingReview::Add(d)));
                    }
                    Err(e) => event = Some(EditorEvent::Error(e.into())),
                }
            }
        });
        if let Some((draft, sent)) = ctx.reviewed_add {
            if sent {
                ui.label(format!(
                    "Awaiting Chart revision/record {}. Never automatically resend.",
                    draft.record_id
                ));
                if ui
                    .add_enabled(
                        !ctx.busy,
                        egui::Button::new("Stop tracking (do not resend)"),
                    )
                    .clicked()
                {
                    event = Some(EditorEvent::StopTrackingAdd);
                }
            } else {
                ui.label(format!(
                    "Review: {} → current group {} at revision {}. Adds ONE new record only.",
                    draft.record["tool"].as_str().unwrap_or("drawing"),
                    draft.group,
                    draft.base_revision
                ));
                let valid = self.enable_drawing_add
                    && ctx.ready
                    && !ctx.busy
                    && draft.matches_current(ctx.chart, ctx.feed);
                if !valid {
                    ui.label("Chart revision, group, drawing, or connection changed. Cancel and review again.");
                }
                let mut do_send = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    do_send = ui
                        .add_enabled(valid, egui::Button::new("Confirm add to Chart"))
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if do_send {
                    event = Some(EditorEvent::Confirm(DrawingReview::Add(draft.clone())));
                } else if cancel {
                    event = Some(EditorEvent::CancelAdd);
                }
            }
        }
        event
    }
    pub fn show_stored(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &EditorContext<'_>,
    ) -> Option<EditorEvent> {
        self.enter_mode(ctx.mode);
        let mut event = None;
        if ctx.mode == EditorMode::Hidden {
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.enable_stored_edit, if ctx.mode == EditorMode::ReadOnly {"Show stored drawings"} else {"Allow explicit stored drawing edits"});
            if !self.enable_stored_edit || ctx.reviewed_stored.is_some() {return;}
            let candidates = stored_candidates(ctx.feed);
            let selected=self.stored_editor.as_ref().and_then(|e|e.before["id"].as_str()).unwrap_or("Select drawing").to_owned();
            egui::ComboBox::from_id_salt("stored-drawing-selected").selected_text(selected).show_ui(ui, |ui| {
                for record in candidates {
                    let id=record["id"].as_str().unwrap_or("");
                    let label=format!("{} · {}",record["tool"].as_str().unwrap_or("drawing"),id);
                    if ui.selectable_label(self.stored_editor.as_ref().is_some_and(|e|e.before==record),label).clicked() {
                        self.stored_editor=StoredEditor::new(ctx.feed,record);
                    }
                }
            });
            if ui.button("Clear selection").clicked() {self.stored_editor=None;}
            ui.label("Only unlocked, unsynced, visible price-pane drawings; one record, no workspace save.");
            if ctx.mode == EditorMode::OfflineExample {ui.small("Offline editor example: Host actions disabled");} else if ctx.mode == EditorMode::ReadOnly {ui.small("Read-only observer: Host actions disabled");}
        });
        let ready = self.enable_stored_edit
            && ctx.mode == EditorMode::Editable
            && ctx.ready
            && !ctx.busy
            && ctx.reviewed_add.is_none();
        if self.enable_stored_edit && ctx.reviewed_stored.is_none() {
            if let Some(editor) = self.stored_editor.as_mut() {
                let current = editor.matches_current(ctx.feed);
                if !current {
                    ui.label("Stored record/revision/group changed; clear selection and reselect.");
                }
                for (index, (time, price)) in editor.fields.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Anchor {} UTC epoch ms", index + 1));
                        ui.add_enabled(
                            ctx.mode != EditorMode::ReadOnly,
                            egui::TextEdit::singleline(time).desired_width(130.),
                        );
                        if let Some(instant) = time
                            .trim()
                            .parse::<i64>()
                            .ok()
                            .and_then(chrono::DateTime::from_timestamp_millis)
                        {
                            ui.small(instant.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string());
                        }
                        ui.label("Price");
                        ui.add_enabled(
                            ctx.mode != EditorMode::ReadOnly,
                            egui::TextEdit::singleline(price).desired_width(100.),
                        );
                    });
                }
                let mut request = None;
                ui.horizontal_wrapped(|ui| {
                    let points = editor.points();
                    if ui
                        .add_enabled(
                            ready && current && points.is_some(),
                            egui::Button::new("Review anchor update"),
                        )
                        .clicked()
                    {
                        request = points.map(Some);
                    }
                    if ui
                        .add_enabled(ready && current, egui::Button::new("Review removal"))
                        .clicked()
                    {
                        request = Some(None);
                    }
                });
                if let Some(points) = request {
                    match StoredDraft::review(ctx.feed, &editor.before, points) {
                        Ok(d) => {
                            let key = d.key();
                            if ctx.sent_stored.contains(&key) {
                                event = Some(EditorEvent::Error("A command for this record and revision was already sent; no retry.".into()));
                            } else {
                                event = Some(EditorEvent::Review(DrawingReview::Stored(d)));
                            }
                        }
                        Err(e) => event = Some(EditorEvent::Error(e.into())),
                    }
                }
            }
        }
        if ctx.mode == EditorMode::Editable
            && let Some((draft, sent)) = ctx.reviewed_stored
        {
            if sent {
                ui.label(format!(
                    "Awaiting exact stored record change for {}. Never automatically resend.",
                    draft.record_id
                ));
                if ui
                    .add_enabled(
                        ctx.mode == EditorMode::Editable && !ctx.busy,
                        egui::Button::new("Stop tracking stored edit (do not resend)"),
                    )
                    .clicked()
                {
                    event = Some(EditorEvent::StopTrackingStored);
                }
            } else {
                let verb = if draft.points.is_some() {
                    "Update anchors"
                } else {
                    "Remove"
                };
                ui.label(format!(
                    "Review: {verb} {} in {} revision {}. Other stored records unchanged.",
                    draft.record_id, draft.group, draft.base_revision
                ));
                ui.label(format!("Before: {}", draft.before["points"]));
                if let Some(points) = &draft.points {
                    ui.label(format!("After: {points}"));
                } else {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        "This removes the selected record from the open Chart and may pause related drawing alerts.",
                    );
                }
                let valid = ready && draft.matches_current(ctx.feed);
                if !valid {
                    ui.label(
                        "Revision, record, group or connection changed. Cancel and select again.",
                    );
                }
                let (mut confirm, mut cancel) = (false, false);
                ui.horizontal_wrapped(|ui| {
                    confirm = ui
                        .add_enabled(valid, egui::Button::new(format!("Confirm {verb}")))
                        .clicked();
                    cancel = ui
                        .add_enabled(
                            ctx.mode == EditorMode::Editable,
                            egui::Button::new("Cancel stored edit"),
                        )
                        .clicked();
                });
                if confirm {
                    event = Some(EditorEvent::Confirm(DrawingReview::Stored(draft.clone())));
                } else if cancel {
                    event = Some(EditorEvent::CancelStored);
                }
            }
        }
        if ctx.mode == EditorMode::Editable {
            event
        } else {
            None
        }
    }
}
pub struct StoredEditor {
    chart_id: String,
    group: String,
    revision: u64,
    before: serde_json::Value,
    fields: Vec<(String, String)>,
}
impl StoredEditor {
    pub fn new(feed: &Feed, before: serde_json::Value) -> Option<Self> {
        let fields = before["points"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| (p["time"].to_string(), p["price"].to_string()))
            .collect();
        Some(Self {
            chart_id: feed.document.as_ref()?.id.clone(),
            group: feed.drawing_group.clone()?,
            revision: feed.revision?,
            before,
            fields,
        })
    }
    pub fn matches_current(&self, feed: &Feed) -> bool {
        feed.document
            .as_ref()
            .is_some_and(|d| d.id == self.chart_id)
            && feed.drawing_group.as_ref() == Some(&self.group)
            && feed.revision == Some(self.revision)
            && stored_candidates(feed).iter().any(|r| r == &self.before)
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    fn points(&self) -> Option<serde_json::Value> {
        Some(serde_json::Value::Array(
            self.fields
                .iter()
                .map(|(time, price)| {
                    let time = time.trim().parse::<i64>().ok()?;
                    let price = price.trim().parse::<f64>().ok().filter(|p| p.is_finite())?;
                    Some(serde_json::json!({"time":time,"price":price}))
                })
                .collect::<Option<Vec<_>>>()?,
        ))
    }
}
