//! Native Python language features using the original Developer private session.
//! The authorized host adapter owns the socket; no network/process/files here.
use super::*;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageTicket {
    pub scope: Scope,
    pub generation: u64,
    pub session: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LanguageCommand {
    Connect {
        ticket: LanguageTicket,
        path: String,
    },
    Send {
        ticket: LanguageTicket,
        message: Value,
    },
    Close {
        ticket: LanguageTicket,
    },
}
#[derive(Clone, Debug, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageFeature {
    Completion,
    Hover,
    Signature,
    Definition,
    References,
    PrepareRename,
}
impl LanguageFeature {
    fn method(self) -> &'static str {
        match self {
            Self::Completion => "textDocument/completion",
            Self::Hover => "textDocument/hover",
            Self::Signature => "textDocument/signatureHelp",
            Self::Definition => "textDocument/definition",
            Self::References => "textDocument/references",
            Self::PrepareRename => "textDocument/prepareRename",
        }
    }
}
/// Presentation of an original diagnostic at the exact current LSP version.
/// Positions remain UTF-16 and are displayed 1-based only when present.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanguageDiagnostic {
    pub message: String,
    pub severity: String,
    pub line: Option<u64>,
    pub column: Option<u64>,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanguageHoverBlock {
    pub kind: String,
    pub text: String,
    pub language: Option<String>,
}
pub fn diagnostic_display(value: &Value) -> Option<LanguageDiagnostic> {
    let message = value.get("message")?.as_str()?;
    if message.is_empty() || message.len() > 64 * 1024 {
        return None;
    }
    let severity = match value.get("severity").and_then(Value::as_u64) {
        Some(1) => "error",
        Some(2) => "warning",
        Some(3) => "information",
        Some(4) => "hint",
        _ => "unspecified",
    };
    let location = &value["range"]["start"];
    let position = location["line"]
        .as_u64()
        .and_then(|n| n.checked_add(1))
        .zip(
            location["character"]
                .as_u64()
                .and_then(|n| n.checked_add(1)),
        );
    Some(LanguageDiagnostic {
        message: message.into(),
        severity: severity.into(),
        line: position.map(|(a, _)| a),
        column: position.map(|(_, b)| b),
    })
}
/// LSP Hover.contents permits a MarkupContent object, a MarkedString, or an
/// array of MarkedString. Render their actual text only, never issue actions.
pub fn hover_display(result: &Value) -> Vec<LanguageHoverBlock> {
    fn block(value: &Value) -> Option<LanguageHoverBlock> {
        if let Some(text) = value.as_str() {
            return Some(LanguageHoverBlock {
                kind: "markdown".into(),
                text: text.into(),
                language: None,
            });
        }
        let text = value.get("value")?.as_str()?;
        if let Some(language) = value.get("language").and_then(Value::as_str) {
            return Some(LanguageHoverBlock {
                kind: "code".into(),
                text: text.into(),
                language: Some(language.into()),
            });
        }
        let kind = value.get("kind")?.as_str()?;
        if !matches!(kind, "markdown" | "plaintext") {
            return None;
        }
        Some(LanguageHoverBlock {
            kind: kind.into(),
            text: text.into(),
            language: None,
        })
    }
    let Some(contents) = result.get("contents") else {
        return vec![];
    };
    let values = if let Some(items) = contents.as_array() {
        if items.len() > 64 {
            return vec![];
        }
        items.iter().collect::<Vec<_>>()
    } else {
        vec![contents]
    };
    let mut total = 0usize;
    let mut output = vec![];
    for value in values {
        let Some(item) = block(value) else {
            return vec![];
        };
        total = total.saturating_add(item.text.len());
        if total > 64 * 1024 || item.language.as_ref().is_some_and(|s| s.len() > 128) {
            return vec![];
        }
        output.push(item);
    }
    output
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageState {
    pub status: String,
    pub document_id: Option<String>,
    pub version: u64,
    pub diagnostics: Vec<Value>,
    pub diagnostic_display: Vec<LanguageDiagnostic>,
    pub hover_contents: Vec<LanguageHoverBlock>,
    pub result: Option<Value>,
    pub feature: Option<LanguageFeature>,
}
#[derive(Default)]
pub(super) struct Language {
    generation: u64,
    ticket: Option<LanguageTicket>,
    pub(super) document: Option<String>,
    uri: String,
    text: String,
    raw_text: String,
    version: u64,
    phase: &'static str,
    sequence: u64,
    pending: Option<(u64, u64, LanguageFeature)>,
    commands: VecDeque<LanguageCommand>,
    diagnostics: Vec<Value>,
    result: Option<Value>,
    feature: Option<LanguageFeature>,
    cursor: usize,
    request_cursor: usize,
}
fn normalize(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}
fn pos(s: &str, index: usize) -> Option<Value> {
    if index > s.chars().count() {
        return None;
    }
    let (mut line, mut character) = (0, 0);
    for c in s.chars().take(index) {
        if c == '\n' {
            line += 1;
            character = 0;
        } else {
            character += c.len_utf16()
        }
    }
    Some(json!({"line":line,"character":character}))
}
/// Convert an LSP zero-based UTF-16 position to the original buffer byte
/// index without splitting a surrogate pair or changing line endings.
fn lsp_byte(text: &str, position: &Value) -> Option<usize> {
    let target_line = position["line"].as_u64()? as usize;
    let target_character = position["character"].as_u64()? as usize;
    let mut line = 0;
    let mut character = 0;
    let mut iter = text.char_indices().peekable();
    while let Some((byte, c)) = iter.next() {
        if line == target_line && character == target_character {
            return Some(byte);
        }
        if c == '\r' || c == '\n' {
            if line == target_line {
                return None;
            }
            if c == '\r' && iter.peek().is_some_and(|(_, n)| *n == '\n') {
                iter.next();
            }
            line += 1;
            character = 0;
        } else {
            character += c.len_utf16();
            if line == target_line && character > target_character {
                return None;
            }
        }
    }
    if line == target_line && character == target_character {
        Some(text.len())
    } else {
        None
    }
}
fn completion_items(result: &Value) -> Option<&Vec<Value>> {
    result
        .as_array()
        .or_else(|| result.get("items").and_then(Value::as_array))
}
impl Language {
    fn state(&self) -> LanguageState {
        LanguageState {
            status: if self.phase.is_empty() {
                "disabled".into()
            } else {
                self.phase.into()
            },
            document_id: self.document.clone(),
            version: self.version,
            diagnostics: self.diagnostics.clone(),
            diagnostic_display: self
                .diagnostics
                .iter()
                .filter_map(diagnostic_display)
                .collect(),
            hover_contents: if self.feature == Some(LanguageFeature::Hover) {
                self.result.as_ref().map(hover_display).unwrap_or_default()
            } else {
                vec![]
            },
            result: self.result.clone(),
            feature: self.feature,
        }
    }
    fn emit(&mut self, method: &str, params: Value, id: Option<u64>) {
        if self.commands.len() >= 64 {
            self.close();
            self.phase = "transport_backlog";
            return;
        }
        if let Some(ticket) = self.ticket.clone() {
            let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
            if let Some(id) = id {
                message["id"] = json!(id)
            }
            self.commands
                .push_back(LanguageCommand::Send { ticket, message });
        }
    }
    fn close(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            // Any undispatched messages for this exact socket must not be sent.
            self.commands.retain(|cmd|!matches!(cmd,LanguageCommand::Send{ticket:t,..}|LanguageCommand::Connect{ticket:t,..} if t==&ticket));
            self.commands.push_back(LanguageCommand::Close { ticket });
        }
        self.pending = None;
        self.diagnostics.clear();
        self.result = None;
        self.feature = None;
        self.document = None;
        self.phase = "disabled";
    }
    fn sync(&mut self, raw_text: String) {
        if raw_text == self.raw_text {
            return;
        }
        if let Some((id, _, _)) = self.pending.take() {
            self.emit("$/cancelRequest", json!({"id":id}), None)
        }
        self.text = normalize(&raw_text);
        self.raw_text = raw_text;
        self.version += 1;
        self.result = None;
        self.feature = None;
        self.diagnostics.clear();
        if self.phase == "ready" {
            self.emit("textDocument/didChange",json!({"textDocument":{"uri":self.uri,"version":self.version},"contentChanges":[{"text":self.text}]}),None);
        }
    }
}
impl Workbench {
    pub fn language_state(&self) -> LanguageState {
        self.language.state()
    }
    /// Explicit editor opt-in. The original backend decides which contributed
    /// language environment applies; null is an ordinary unavailable result.
    pub fn enable_language(&mut self, id: &str) -> Result<(), String> {
        self.mutable()?;
        let doc = self.documents.get(id).ok_or("Unknown document")?;
        if !self.shown_documents().iter().any(|x| x == id)
            || doc.snapshot.language != "python"
            || !matches!(doc.snapshot.source, Source::File { .. })
            || !doc.snapshot.uri.starts_with("file:")
        {
            return Err("Language service requires a shown Python file".into());
        }
        if self.language.document.as_deref() == Some(id)
            && matches!(
                self.language.phase,
                "resolving" | "connecting" | "initializing" | "ready"
            )
        {
            return Ok(());
        }
        let uri = doc.snapshot.uri.clone();
        let raw_text = doc.text.clone();
        let text = normalize(&raw_text);
        self.disable_language();
        self.language.generation = self
            .language
            .generation
            .checked_add(1)
            .ok_or("Language generation exhausted")?;
        self.language.document = Some(id.into());
        self.language.uri = uri;
        self.language.text = text;
        self.language.raw_text = raw_text;
        self.language.version = 1;
        self.language.phase = "resolving";
        self.queue.push_back(Op::LanguageResolve {
            document: id.into(),
            generation: self.language.generation,
        });
        Ok(())
    }
    pub(super) fn accept_language_resolution(
        &mut self,
        id: &str,
        generation: u64,
        value: Value,
    ) -> Result<(), String> {
        if self.language.generation != generation
            || self.language.document.as_deref() != Some(id)
            || self.language.phase != "resolving"
            || !self.shown_documents().iter().any(|x| x == id)
        {
            return Ok(());
        }
        if value.get("session").is_some_and(Value::is_null) {
            self.language.phase = "unavailable";
            return Ok(());
        }
        let session = value
            .get("session")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty() && v.len() <= 256)
            .ok_or("Invalid language session")?;
        if value.get("uri").and_then(Value::as_str) != Some(&self.language.uri) {
            self.language.phase = "unavailable";
            return Err("Foreign language source receipt".into());
        }
        let ticket = LanguageTicket {
            scope: self.scope.clone(),
            generation,
            session: session.into(),
        };
        self.language.commands.push_back(LanguageCommand::Connect {
            ticket: ticket.clone(),
            path: format!("/language/sessions/{}", segment(session)),
        });
        self.language.ticket = Some(ticket);
        self.language.phase = "connecting";
        Ok(())
    }
    pub(super) fn language_resolution_failed(&mut self, op: &Op) {
        if matches!(op, Op::LanguageResolve { document, generation } if self.language.generation == *generation && self.language.document.as_deref() == Some(document) && self.language.phase == "resolving")
        {
            self.language.phase = "unavailable";
        }
    }
    pub fn disable_language(&mut self) {
        self.queue
            .retain(|op| !matches!(op, Op::LanguageResolve { .. }));
        self.language.close()
    }
    pub fn take_language_command(&mut self) -> Option<LanguageCommand> {
        self.reconcile_language();
        self.language.commands.pop_front()
    }
    pub(super) fn reconcile_language(&mut self) {
        let Some(id) = self.language.document.clone() else {
            return;
        };
        if !self.shown_documents().contains(&id) {
            self.disable_language();
            return;
        }
        if let Some(doc) = self.documents.get(&id) {
            self.language.sync(doc.text.clone())
        } else {
            self.language.close()
        }
    }
    pub fn language_connected(&mut self, ticket: &LanguageTicket) -> bool {
        self.reconcile_language();
        if self.language.ticket.as_ref() != Some(ticket) || self.language.phase != "connecting" {
            return false;
        }
        self.language.phase = "initializing";
        self.language.sequence = 1;
        self.language.emit(
            "initialize",
            json!({"processId":null,"rootUri":null,"capabilities":{}}),
            Some(1),
        );
        true
    }
    pub fn language_disconnected(&mut self, ticket: &LanguageTicket) -> bool {
        if self.language.ticket.as_ref() != Some(ticket) {
            return false;
        }
        self.language.close();
        self.language.phase = "disconnected";
        true
    }
    pub fn request_language(
        &mut self,
        id: &str,
        index: usize,
        feature: LanguageFeature,
    ) -> Result<(), String> {
        self.reconcile_language();
        let doc = self.documents.get(id).ok_or("Unknown document")?;
        if index > doc.text.chars().count() {
            return Err("Invalid editor cursor".into());
        }
        let prefix: String = doc.text.chars().take(index).collect();
        let normalized_index = normalize(&prefix).chars().count();
        let l = &mut self.language;
        if l.phase != "ready" || l.document.as_deref() != Some(id) {
            return Err("Language session is not ready for this document".into());
        }
        let position = pos(&l.text, normalized_index).ok_or("Invalid editor cursor")?;
        if let Some((id, _, _)) = l.pending.take() {
            l.emit("$/cancelRequest", json!({"id":id}), None)
        }
        l.sequence = l
            .sequence
            .checked_add(1)
            .ok_or("Language request sequence exhausted")?;
        let request = l.sequence;
        l.pending = Some((request, l.version, feature));
        l.request_cursor = index;
        l.result = None;
        l.feature = None;
        let mut params = json!({"textDocument":{"uri":l.uri},"position":position});
        if feature == LanguageFeature::References {
            params["context"] = json!({"includeDeclaration":true})
        }
        l.emit(feature.method(), params, Some(request));
        Ok(())
    }
    pub fn language_message(&mut self, ticket: &LanguageTicket, message: Value) -> bool {
        self.reconcile_language();
        let l = &mut self.language;
        if l.ticket.as_ref() != Some(ticket)
            || message.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        {
            return false;
        }
        let id = message.get("id").and_then(Value::as_u64);
        if l.phase == "initializing" && id == Some(1) {
            if !message["result"]["capabilities"].is_object() {
                l.close();
                l.phase = "unavailable";
                return false;
            }
            l.phase = "ready";
            l.emit("initialized", json!({}), None);
            l.emit("textDocument/didOpen",json!({"textDocument":{"uri":l.uri,"languageId":"python","version":l.version,"text":l.text}}),None);
            return true;
        }
        if l.phase != "ready" {
            return false;
        }
        if message["method"] == "textDocument/publishDiagnostics" {
            let p = &message["params"];
            // Versionless diagnostics cannot establish which local edit they
            // describe; show only exact-version results.
            if p["uri"] != l.uri || p["version"].as_u64() != Some(l.version) {
                return false;
            }
            let Some(items) = p["diagnostics"].as_array().filter(|a| a.len() <= 1000) else {
                return false;
            };
            l.diagnostics = items.clone();
            return true;
        }
        if let Some((request, version, feature)) = l.pending {
            if id == Some(request) && version == l.version {
                l.pending = None;
                if let Some(result) = message.get("result") {
                    l.result = Some(result.clone());
                    l.feature = Some(feature);
                    return true;
                }
                return false;
            }
        }
        false
    }
    /// Apply a single reviewed completion to the exact current document.
    /// Commands, snippets and implicit additional edits are not executed.
    pub fn apply_language_completion(
        &mut self,
        id: &str,
        item_index: usize,
        confirmed: bool,
    ) -> Result<(), String> {
        self.mutable()?;
        self.reconcile_language();
        if !confirmed {
            return Err("Completion selection requires confirmation".into());
        }
        let l = &self.language;
        if l.document.as_deref() != Some(id)
            || l.phase != "ready"
            || l.feature != Some(LanguageFeature::Completion)
        {
            return Err("No current completion".into());
        }
        let doc = self
            .documents
            .get(id)
            .ok_or("Missing completion document")?;
        if doc.snapshot.read_only || doc.review() {
            return Err("Completion target is not editable".into());
        }
        let item = l
            .result
            .as_ref()
            .and_then(completion_items)
            .and_then(|items| items.get(item_index))
            .ok_or("Missing completion item")?;
        if item.get("command").is_some_and(|v| !v.is_null())
            || item["insertTextFormat"].as_u64() == Some(2)
            || item
                .get("additionalTextEdits")
                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
        {
            return Err(
                "Completion requires original editor for additional edits or commands".into(),
            );
        }
        let (start, end, new_text) = if let Some(edit) = item.get("textEdit") {
            let range = edit
                .get("range")
                .or_else(|| edit.get("replace"))
                .ok_or("Invalid completion range")?;
            let start = lsp_byte(&doc.text, &range["start"]).ok_or("Invalid completion start")?;
            let end = lsp_byte(&doc.text, &range["end"]).ok_or("Invalid completion end")?;
            (
                start,
                end,
                edit["newText"].as_str().ok_or("Invalid completion text")?,
            )
        } else {
            let end = doc
                .text
                .char_indices()
                .nth(l.request_cursor)
                .map(|(b, _)| b)
                .unwrap_or(doc.text.len());
            let mut start = end;
            for (byte, c) in doc.text[..end].char_indices().rev() {
                if c == '_' || c.is_alphanumeric() {
                    start = byte
                } else {
                    break;
                }
            }
            (
                start,
                end,
                item.get("insertText")
                    .or_else(|| item.get("label"))
                    .and_then(Value::as_str)
                    .ok_or("Missing completion text")?,
            )
        };
        if start > end {
            return Err("Reversed completion range".into());
        }
        let mut text = doc.text.clone();
        text.replace_range(start..end, new_text);
        self.edit(id, text)?;
        self.reconcile_language();
        Ok(())
    }
    pub(super) fn language_toolbar(&mut self, id: &str, ui: &mut egui::Ui, editable: bool) {
        if self
            .documents
            .get(id)
            .is_none_or(|d| d.snapshot.language != "python")
        {
            return;
        }
        self.reconcile_language();
        let state = self.language.state();
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!("Python: {}", state.status));
            if state.document_id.as_deref() != Some(id)
                || !matches!(
                    state.status.as_str(),
                    "resolving" | "connecting" | "initializing" | "ready"
                )
            {
                if ui.button("Language service").clicked() {
                    let r = self.enable_language(id);
                    self.show_error(r);
                }
            } else if ui.button("Stop language").clicked() {
                self.disable_language()
            }
            if state.status == "ready" && state.document_id.as_deref() == Some(id) {
                for (label, f) in [
                    ("Complete", LanguageFeature::Completion),
                    ("Hover", LanguageFeature::Hover),
                    ("Signature", LanguageFeature::Signature),
                    ("Definition", LanguageFeature::Definition),
                    ("References", LanguageFeature::References),
                ] {
                    if ui.button(label).clicked() {
                        let r = self.request_language(id, self.language.cursor, f);
                        self.show_error(r);
                    }
                }
            }
        });
        if state.document_id.as_deref() == Some(id) {
            for d in state.diagnostic_display.iter().take(30) {
                let position = d
                    .line
                    .zip(d.column)
                    .map(|(line, column)| format!("L{line}:{column} · "))
                    .unwrap_or_default();
                let color = match d.severity.as_str() {
                    "error" => egui::Color32::LIGHT_RED,
                    "warning" => egui::Color32::YELLOW,
                    _ => ui.visuals().weak_text_color(),
                };
                ui.colored_label(color, format!("{position}{} · {}", d.severity, d.message));
            }
            if let Some(result) = state.result {
                egui::CollapsingHeader::new("Language result")
                    .default_open(true)
                    .show(ui, |ui| {
                        if state.feature == Some(LanguageFeature::Completion) {
                            if let Some(items) = completion_items(&result) {
                                for (i, item) in items.iter().enumerate().take(50) {
                                    ui.horizontal_wrapped(|ui| {
                                        let label =
                                            item["label"].as_str().unwrap_or("Unnamed completion");
                                        if ui
                                            .add_enabled(editable, egui::Button::new(label))
                                            .clicked()
                                        {
                                            let r = self.apply_language_completion(id, i, true);
                                            self.show_error(r);
                                        }
                                        if let Some(detail) = item["detail"].as_str() {
                                            ui.weak(detail);
                                        }
                                    });
                                }
                            }
                        } else if state.feature == Some(LanguageFeature::Hover) {
                            if state.hover_contents.is_empty() {
                                ui.weak("No supported hover contents.");
                            }
                            for block in &state.hover_contents {
                                match block.kind.as_str() {
                                    "markdown" => {
                                        let mut page = 0;
                                        crate::reference::paint_markdown(
                                            ui,
                                            &block.text,
                                            &mut page,
                                        );
                                    }
                                    "code" => {
                                        if let Some(language) = &block.language {
                                            ui.weak(language);
                                        }
                                        ui.monospace(&block.text);
                                    }
                                    _ => {
                                        ui.label(&block.text);
                                    }
                                }
                            }
                        } else {
                            ui.monospace(result.to_string());
                        }
                    });
            }
        }
    }
    pub(super) fn language_cursor(&mut self, id: &str, index: usize) {
        if self.language.document.as_deref() == Some(id) {
            self.language.cursor = index
        }
    }
}
