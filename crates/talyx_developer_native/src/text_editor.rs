//! Developer's transport-free controlled `text_editor` view. Its owner keeps
//! the value and provides any assistance. UTF-16 offsets match the original
//! Monaco-facing manifest; egui uses Unicode scalar indices internally.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditorKey {
    #[serde(rename = "Shift+Enter")]
    ShiftEnter,
    #[serde(rename = "Ctrl+Enter")]
    CtrlEnter,
    #[serde(rename = "Alt+Enter")]
    AltEnter,
    #[serde(rename = "Ctrl+S")]
    CtrlS,
    Escape,
}
impl EditorKey {
    fn egui(self) -> (egui::Modifiers, egui::Key) {
        match self {
            Self::ShiftEnter => (egui::Modifiers::SHIFT, egui::Key::Enter),
            Self::CtrlEnter => (egui::Modifiers::COMMAND, egui::Key::Enter),
            Self::AltEnter => (egui::Modifiers::ALT, egui::Key::Enter),
            Self::CtrlS => (egui::Modifiers::COMMAND, egui::Key::S),
            Self::Escape => (egui::Modifiers::NONE, egui::Key::Escape),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionKind {
    Function,
    Class,
    Module,
    Variable,
    Keyword,
    Property,
    File,
    Text,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Suggestion {
    pub label: String,
    pub kind: Option<SuggestionKind>,
    pub detail: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AssistAnswer {
    Complete {
        request_id: String,
        start: usize,
        end: usize,
        items: Vec<Suggestion>,
    },
    Inspect {
        request_id: String,
        text: Option<String>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextEditorProps {
    pub value: String,
    pub language: String,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub auto_height: bool,
    #[serde(default)]
    pub line_numbers: bool,
    #[serde(default)]
    pub keys: Vec<EditorKey>,
    #[serde(default)]
    pub assist: bool,
    pub answer: Option<AssistAnswer>,
    pub focus_request_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "event",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TextEditorEvent {
    Changed {
        value: String,
    },
    Focus {
        focused: bool,
    },
    Key {
        key: EditorKey,
    },
    Complete {
        request_id: String,
        value: String,
        offset: usize,
    },
    Inspect {
        request_id: String,
        value: String,
        offset: usize,
    },
}
#[derive(Clone, Debug)]
struct Awaiting {
    kind: &'static str,
    value: String,
    expires_at: u64,
}
#[derive(Clone, Debug)]
struct Completion {
    value: String,
    start: usize,
    end: usize,
    items: Vec<Suggestion>,
}

/// Character index to UTF-16 offset. A non-BMP scalar counts as two units.
pub fn utf16_offset(text: &str, char_index: usize) -> Option<usize> {
    if char_index > text.chars().count() {
        return None;
    }
    Some(text.chars().take(char_index).map(char::len_utf16).sum())
}
fn utf16_byte(text: &str, offset: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units == offset {
            return Some(byte);
        }
        units += c.len_utf16();
        if units > offset {
            return None;
        }
    }
    (units == offset).then_some(text.len())
}
fn line_lf(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n")
}

pub struct TextEditor {
    id: String,
    props: TextEditorProps,
    text: String,
    reported: VecDeque<String>,
    awaiting: BTreeMap<String, Awaiting>,
    completion: Option<Completion>,
    inspect: Option<String>,
    events: VecDeque<TextEditorEvent>,
    sequence: u64,
    focus_applied: Option<String>,
    focused: bool,
    char_cursor: usize,
}
impl TextEditor {
    pub fn new(id: String, props: TextEditorProps) -> Result<Self, String> {
        if id.is_empty() {
            return Err("Text editor mount id is required".into());
        }
        Self::validate_props(&props)?;
        Ok(Self {
            id,
            text: line_lf(&props.value),
            props,
            reported: VecDeque::new(),
            awaiting: BTreeMap::new(),
            completion: None,
            inspect: None,
            events: VecDeque::new(),
            sequence: 0,
            focus_applied: None,
            focused: false,
            char_cursor: 0,
        })
    }
    fn validate_props(props: &TextEditorProps) -> Result<(), String> {
        if props.language.is_empty()
            || props
                .keys
                .iter()
                .enumerate()
                .any(|(i, k)| props.keys[..i].contains(k))
        {
            return Err("Invalid text_editor props".into());
        }
        if let Some(AssistAnswer::Complete {
            request_id,
            start,
            end,
            items,
        }) = &props.answer
        {
            if request_id.is_empty()
                || start > end
                || items.len() > 2000
                || items.iter().any(|i| i.label.is_empty())
            {
                return Err("Invalid text_editor completion answer".into());
            }
        }
        if let Some(AssistAnswer::Inspect { request_id, .. }) = &props.answer {
            if request_id.is_empty() {
                return Err("Invalid text_editor inspection answer".into());
            }
        }
        Ok(())
    }
    pub fn value(&self) -> &str {
        &self.text
    }
    pub fn suggestions(&self) -> &[Suggestion] {
        self.completion.as_ref().map_or(&[], |c| &c.items)
    }
    pub fn inspection(&self) -> Option<&str> {
        self.inspect.as_deref()
    }
    pub fn take_events(&mut self) -> Vec<TextEditorEvent> {
        self.events.drain(..).collect()
    }
    /// Controlled values are echoed by the owner. An older reported value
    /// cannot overwrite newer typing while its echo is traveling.
    pub fn update(&mut self, props: TextEditorProps, now_ms: u64) -> Result<(), String> {
        Self::validate_props(&props)?;
        let value = line_lf(&props.value);
        if value != self.text {
            if let Some(index) = self.reported.iter().position(|v| v == &value) {
                self.reported.drain(..=index);
            } else {
                self.reported.clear();
                self.text = value;
                self.completion = None;
                self.inspect = None;
            }
        } else {
            self.reported.clear();
        }
        if !props.assist {
            self.awaiting.clear();
            self.completion = None;
            self.inspect = None;
        }
        if props.read_only {
            self.completion = None;
        }
        self.expire(now_ms);
        if props.assist {
            if let Some(a) = &props.answer {
                if !props.read_only || matches!(a, AssistAnswer::Inspect { .. }) {
                    self.answer(a.clone());
                }
            }
        }
        self.props = props;
        Ok(())
    }
    pub fn edit(&mut self, value: String) -> Result<(), String> {
        if self.props.read_only {
            return Err("Text editor is read-only".into());
        }
        let value = line_lf(&value);
        if value == self.text {
            return Ok(());
        }
        self.text = value;
        self.reported.push_back(self.text.clone());
        if self.reported.len() > 50 {
            self.reported.pop_front();
        }
        self.completion = None;
        self.inspect = None;
        self.events.push_back(TextEditorEvent::Changed {
            value: self.text.clone(),
        });
        Ok(())
    }
    pub fn key(&mut self, key: EditorKey) -> bool {
        if self.props.keys.contains(&key) {
            self.events.push_back(TextEditorEvent::Key { key });
            true
        } else {
            false
        }
    }
    pub fn focus(&mut self, focused: bool) {
        if focused != self.focused {
            self.focused = focused;
            self.events.push_back(TextEditorEvent::Focus { focused });
        }
    }
    pub fn ask_complete(&mut self, char_index: usize, now_ms: u64) -> Option<String> {
        if self.props.read_only {
            return None;
        }
        self.ask("complete", char_index, now_ms)
    }
    pub fn ask_inspect(&mut self, char_index: usize, now_ms: u64) -> Option<String> {
        self.ask("inspect", char_index, now_ms)
    }
    fn ask(&mut self, kind: &'static str, char_index: usize, now_ms: u64) -> Option<String> {
        self.expire(now_ms);
        if !self.props.assist || self.awaiting.len() >= 64 {
            return None;
        }
        let offset = utf16_offset(&self.text, char_index)?;
        self.sequence = self.sequence.checked_add(1)?;
        let id = format!("{kind}-{}", self.sequence);
        let value = self.text.clone();
        self.awaiting.insert(
            id.clone(),
            Awaiting {
                kind,
                value: value.clone(),
                expires_at: now_ms.saturating_add(4000),
            },
        );
        self.events.push_back(if kind == "complete" {
            TextEditorEvent::Complete {
                request_id: id.clone(),
                value,
                offset,
            }
        } else {
            TextEditorEvent::Inspect {
                request_id: id.clone(),
                value,
                offset,
            }
        });
        Some(id)
    }
    fn expire(&mut self, now_ms: u64) {
        self.awaiting.retain(|_, a| a.expires_at > now_ms);
    }
    fn answer(&mut self, answer: AssistAnswer) {
        let (id, kind) = match &answer {
            AssistAnswer::Complete { request_id, .. } => (request_id, "complete"),
            AssistAnswer::Inspect { request_id, .. } => (request_id, "inspect"),
        };
        let Some(awaited) = self.awaiting.remove(id) else {
            return;
        };
        if awaited.kind != kind || awaited.value != self.text {
            return;
        }
        match answer {
            AssistAnswer::Complete {
                start, end, items, ..
            } => {
                if start <= end
                    && utf16_byte(&self.text, start).is_some()
                    && utf16_byte(&self.text, end).is_some()
                {
                    self.completion = Some(Completion {
                        value: self.text.clone(),
                        start,
                        end,
                        items,
                    });
                }
            }
            AssistAnswer::Inspect { text, .. } => self.inspect = text,
        }
    }
    /// Only an exact current answer and explicit choice may insert suggestion
    /// text. No evaluation, call, or external authorization is inferred.
    pub fn choose(&mut self, index: usize) -> Result<(), String> {
        let c = self.completion.take().ok_or("No current completion")?;
        if c.value != self.text || self.props.read_only {
            return Err("Completion is stale or read-only".into());
        }
        let item = c.items.get(index).ok_or("Unknown completion")?;
        let start = utf16_byte(&self.text, c.start).ok_or("Incorrect completion start")?;
        let end = utf16_byte(&self.text, c.end).ok_or("Incorrect completion end")?;
        let mut value = self.text.clone();
        value.replace_range(start..end, &item.label);
        self.edit(value)
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let now = (ui.input(|i| i.time).max(0.0) * 1000.0) as u64;
        self.expire(now);
        let id = ui.make_persistent_id(("developer-text-editor", &self.id));
        if ui.memory(|m| m.has_focus(id)) {
            for key in self.props.keys.clone() {
                let (modifiers, code) = key.egui();
                if ui.input_mut(|i| i.consume_key(modifiers, code)) {
                    self.key(key);
                }
            }
            if self.props.assist
                && !self.props.read_only
                && self
                    .text
                    .chars()
                    .take(self.char_cursor)
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
            {
                self.ask_complete(self.char_cursor, now);
            }
        }
        let mut value = self.text.clone();
        let rows = if self.props.auto_height {
            value.lines().count().max(1)
        } else {
            12
        };
        ui.horizontal_top(|ui| {
            if self.props.line_numbers {
                ui.monospace(
                    (1..=value.split('\n').count())
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            let output = egui::TextEdit::multiline(&mut value)
                .code_editor()
                .id(id)
                .desired_width(f32::INFINITY)
                .desired_rows(rows)
                .interactive(!self.props.read_only)
                .show(ui);
            if let Some(cursor) = output.cursor_range {
                self.char_cursor = cursor.primary.index.into();
            }
            if self.props.focus_request_id.is_some()
                && self.props.focus_request_id != self.focus_applied
            {
                output.response.request_focus();
                self.focus_applied = self.props.focus_request_id.clone();
            }
            self.focus(output.response.has_focus());
            if output.response.changed() {
                let _ = self.edit(value.clone());
            }
        });
        if self.props.assist {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.props.read_only, egui::Button::new("Complete"))
                    .clicked()
                {
                    self.ask_complete(self.char_cursor, now);
                }
                if ui.button("Inspect").clicked() {
                    self.ask_inspect(self.char_cursor, now);
                }
                ui.weak(&self.props.language);
            });
        }
        let mut selected = None;
        if let Some(c) = &self.completion {
            egui::ScrollArea::vertical()
                .max_height(180.)
                .show(ui, |ui| {
                    for (index, item) in c.items.iter().enumerate() {
                        if ui
                            .button(&item.label)
                            .on_hover_text(item.detail.as_deref().unwrap_or(""))
                            .clicked()
                        {
                            selected = Some(index);
                        }
                    }
                });
        }
        if let Some(index) = selected {
            let _ = self.choose(index);
        }
        if let Some(text) = &self.inspect {
            ui.monospace(text);
        }
    }
}
