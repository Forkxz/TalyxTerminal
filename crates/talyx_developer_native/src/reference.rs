//! Read-only original Developer help and bounded platform logs views.
//! The Shell owns the authenticated platform transport; this module only
//! emits typed read intents and renders actual scoped replies as inert text.
use super::*;
use crate::portal::{HandoffKind, PortalOp};

const MAX_REFERENCE: usize = 16 * 1024 * 1024;
const MAX_GUIDE_PAGES: usize = 16;
pub const LOG_TAIL: usize = 300;
pub const LOG_CHARS: usize = 12000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelpSupport {
    pub module_id: String,
    pub name: String,
    pub documentation: Vec<SupportDoc>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SupportDoc {
    pub name: String,
    pub source: Source,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleDefinition {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GuideInfo {
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GuideTopic {
    pub topic: String,
    pub title: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogModule {
    pub module: String,
    pub name: String,
    pub guide: Option<GuideInfo>,
    pub docs: Vec<GuideTopic>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogPage {
    modules: Vec<CatalogModule>,
    version: u64,
    next_cursor: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GuidePage {
    text: String,
    next_cursor: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReferenceTarget {
    Source {
        source: Source,
    },
    Guide {
        module: String,
        topic: Option<String>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceItem {
    pub title: String,
    pub target: ReferenceTarget,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceGroup {
    pub module_id: String,
    pub title: String,
    pub items: Vec<ReferenceItem>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceDocument {
    pub title: String,
    pub content: String,
    pub language: String,
    pub source: Option<Source>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogLine {
    pub seq: u64,
    pub ts: String,
    pub text: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleLogs {
    pub module_id: String,
    pub state: String,
    pub total_lines: u64,
    pub truncated_lines: u64,
    pub truncated_chars: bool,
    pub lines: Vec<LogLine>,
}
impl ModuleLogs {
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| format!("[{}] {}", l.ts, l.text))
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn validate(&self, module: &str) -> Result<(), String> {
        if self.module_id != module
            || self.state.is_empty()
            || self.lines.len() > LOG_TAIL
            || self.total_lines < self.lines.len() as u64
            || self.truncated_lines > self.total_lines
            || self.lines.iter().any(|l| {
                l.seq == 0 || l.seq > self.total_lines || l.ts.is_empty() || l.ts.len() > 128
            })
            || self.lines.windows(2).any(|w| w[0].seq >= w[1].seq)
            || self
                .lines
                .iter()
                .map(|l| l.text.chars().count())
                .sum::<usize>()
                > LOG_CHARS
        {
            return Err("Invalid original bounded module-log receipt".into());
        }
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct References {
    supports: Vec<HelpSupport>,
    definitions: Vec<ModuleDefinition>,
    catalog: Vec<CatalogModule>,
    catalog_version: Option<u64>,
    catalog_pages: usize,
    groups: Vec<ReferenceGroup>,
    pub(super) active: Option<ReferenceDocument>,
    pending_guide: Option<(String, String, Option<String>, String, usize)>,
    pub(super) logs: Option<ModuleLogs>,
    pub(super) log_project: Option<String>,
    pub(super) show_logs: bool,
    show_reader: bool,
    catalog_ready: bool,
    reader_page: usize,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceState {
    pub groups: Vec<ReferenceGroup>,
    pub active: Option<ReferenceDocument>,
    pub catalog_ready: bool,
    pub logs: Option<ModuleLogs>,
    pub show_logs: bool,
}
fn normalized(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(c))
        .collect()
}
fn source_tokens(source: &Source) -> Vec<String> {
    let raw = match source {
        Source::Contribution { source_key, .. } => source_key,
        Source::File { uri, .. } => uri,
    };
    let last = raw.rsplit('/').next().unwrap_or(raw);
    let base = last.rsplit_once('.').map(|(a, _)| a).unwrap_or(last);
    vec![normalized(raw), normalized(base)]
}
fn groups(
    supports: &[HelpSupport],
    definitions: &[ModuleDefinition],
    catalog: &[CatalogModule],
) -> Vec<ReferenceGroup> {
    let mut out = Vec::<ReferenceGroup>::new();
    let mut keys = Vec::<(String, BTreeSet<String>, BTreeSet<String>)>::new();
    for support in supports.iter().filter(|s| !s.documentation.is_empty()) {
        let key = if support.module_id == "developer" && support.name == "TALYX SDK" {
            "sdk".to_owned()
        } else {
            format!("mod:{}", support.module_id)
        };
        let i = keys
            .iter()
            .position(|(k, _, _)| k == &key)
            .unwrap_or_else(|| {
                keys.push((key, BTreeSet::new(), BTreeSet::new()));
                out.push(ReferenceGroup {
                    module_id: support.module_id.clone(),
                    title: support.name.clone(),
                    items: vec![],
                });
                keys.len() - 1
            });
        for doc in &support.documentation {
            let norm = normalized(&doc.name);
            if !norm.is_empty() && !keys[i].1.insert(norm.clone()) {
                continue;
            }
            keys[i].2.insert(norm);
            keys[i].2.extend(source_tokens(&doc.source));
            out[i].items.push(ReferenceItem {
                title: doc.name.clone(),
                target: ReferenceTarget::Source {
                    source: doc.source.clone(),
                },
            });
        }
    }
    for module in catalog {
        let def = definitions
            .iter()
            .find(|d| d.id == module.module && d.enabled);
        if !definitions.is_empty() && def.is_none() {
            continue;
        }
        let key = format!("mod:{}", module.module);
        let existing = keys.iter().position(|(k, _, _)| k == &key);
        let had_support = existing.is_some_and(|i| !out[i].items.is_empty());
        let i = existing.unwrap_or_else(|| {
            keys.push((key, BTreeSet::new(), BTreeSet::new()));
            out.push(ReferenceGroup {
                module_id: module.module.clone(),
                title: def
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| module.name.clone()),
                items: vec![],
            });
            keys.len() - 1
        });
        if !had_support {
            if let Some(guide) = &module.guide {
                let title = if guide.name.is_empty() {
                    format!("{} · Guide", out[i].title)
                } else {
                    guide.name.clone()
                };
                if !keys[i].1.contains(&normalized(&title)) && !keys[i].2.contains("guide") {
                    keys[i].1.insert(normalized(&title));
                    keys[i].2.insert("guide".into());
                    out[i].items.push(ReferenceItem {
                        title,
                        target: ReferenceTarget::Guide {
                            module: module.module.clone(),
                            topic: None,
                        },
                    });
                }
            }
        }
        for doc in &module.docs {
            let title = if doc.title.trim().is_empty() {
                doc.topic.clone()
            } else {
                doc.title.clone()
            };
            let norm = normalized(&title);
            let topic = normalized(&doc.topic);
            if keys[i].1.contains(&norm) || keys[i].2.contains(&norm) || keys[i].2.contains(&topic)
            {
                continue;
            }
            keys[i].1.insert(norm.clone());
            keys[i].2.insert(norm);
            keys[i].2.insert(topic);
            out[i].items.push(ReferenceItem {
                title,
                target: ReferenceTarget::Guide {
                    module: module.module.clone(),
                    topic: Some(doc.topic.clone()),
                },
            });
        }
    }
    out.retain(|g| !g.items.is_empty());
    out
}
impl Workbench {
    pub fn reference_state(&self) -> ReferenceState {
        let r = &self.portal.references;
        ReferenceState {
            groups: r.groups.clone(),
            active: r.active.clone(),
            catalog_ready: r.catalog_ready,
            logs: r.logs.clone(),
            show_logs: r.show_logs,
        }
    }
    pub fn refresh_reference_docs(&mut self) -> Result<(), String> {
        self.mutable()?;
        if self.busy() {
            return Err("Wait for original Developer requests".into());
        }
        self.portal.references.catalog_ready = false;
        self.queue
            .push_back(Op::Portal(PortalOp::ReferenceSupports));
        Ok(())
    }
    pub fn view_help(&mut self, index: usize) -> Result<(), String> {
        let entry = self
            .portal
            .help
            .get(index)
            .ok_or("Choose a known reference")?
            .clone();
        self.view_reference_source(entry.name, entry.source)
    }
    fn view_reference_source(&mut self, title: String, source: Source) -> Result<(), String> {
        self.mutable()?;
        if self.busy() {
            return Err("Wait for original reference request".into());
        }
        self.portal.references.active = None;
        self.queue
            .push_back(Op::Portal(PortalOp::ReferenceSource { title, source }));
        Ok(())
    }
    pub fn open_reference_item(&mut self, group: usize, index: usize) -> Result<(), String> {
        self.mutable()?;
        if self.busy() {
            return Err("Wait for original reference request".into());
        }
        let item = self
            .portal
            .references
            .groups
            .get(group)
            .and_then(|g| g.items.get(index))
            .ok_or("Choose a known reference item")?
            .clone();
        match item.target {
            ReferenceTarget::Source { source } => self.view_reference_source(item.title, source),
            ReferenceTarget::Guide { module, topic } => {
                self.portal.references.active = None;
                self.portal.references.pending_guide =
                    Some((item.title, module.clone(), topic.clone(), String::new(), 0));
                self.issue_handoff(
                    HandoffKind::ReferenceGuide {
                        module,
                        topic,
                        cursor: 0,
                    },
                    None,
                )
            }
        }
    }
    pub fn reference_open_editor(&mut self) -> Result<(), String> {
        let source = self
            .portal
            .references
            .active
            .as_ref()
            .and_then(|d| d.source.clone())
            .ok_or("Guide has no editor source")?;
        self.open_source(source, true)
    }
    pub fn close_reference(&mut self) -> Result<(), String> {
        self.mutable()?;
        if self.busy() {
            return Err("Wait for original reference request".into());
        }
        self.portal.references.active = None;
        self.portal.references.show_reader = false;
        Ok(())
    }
    pub fn refresh_module_logs(&mut self) -> Result<(), String> {
        let project = self
            .portal
            .references
            .log_project
            .clone()
            .ok_or("No selected module logs")?;
        self.request_module_operation(&project, ModuleOperation::Logs, true)
    }
    pub(super) fn apply_reference_supports(&mut self, value: Value) -> Result<(), String> {
        let supports: Vec<HelpSupport> = deserialize(
            value
                .get("supports")
                .cloned()
                .ok_or("Missing reference supports")?,
        )?;
        if supports
            .iter()
            .any(|s| s.module_id.is_empty() || s.name.is_empty())
        {
            return Err("Invalid original reference support".into());
        }
        let r = &mut self.portal.references;
        r.supports = supports;
        r.definitions.clear();
        r.catalog.clear();
        r.catalog_version = None;
        r.catalog_pages = 0;
        r.groups = groups(&r.supports, &[], &[]);
        self.issue_handoff(HandoffKind::ReferenceDefinitions, None)
    }
    pub(super) fn apply_reference_source(
        &mut self,
        title: &str,
        source: &Source,
        value: Value,
    ) -> Result<(), String> {
        let snapshot: Snapshot = deserialize(value)?;
        // Original read_source may identify a file by its enrolled project;
        // exact URI, or exact contribution provider/key/target must match.
        let matches = match (&snapshot.source, source) {
            (Source::File { uri: a, .. }, Source::File { uri: b, .. }) => a == b,
            (a, b) => a == b,
        };
        snapshot.validate()?;
        if !matches || snapshot.content.len() > MAX_REFERENCE {
            return Err("Foreign or oversized reference source".into());
        }
        let language = if snapshot.name.to_lowercase().ends_with(".md") {
            "markdown".into()
        } else {
            snapshot.language
        };
        self.portal.references.active = Some(ReferenceDocument {
            title: title.into(),
            content: snapshot.content,
            language,
            source: Some(source.clone()),
        });
        self.portal.references.show_reader = true;
        self.portal.references.reader_page = 0;
        Ok(())
    }
    pub(super) fn apply_read_handoff(
        &mut self,
        operation: &HandoffKind,
        value: Value,
        project: Option<String>,
    ) -> Result<bool, String> {
        let r = &mut self.portal.references;
        match operation {
            HandoffKind::Logs { module_id } => {
                let data: ModuleLogs = deserialize(value)?;
                data.validate(module_id)?;
                r.logs = Some(data);
                r.log_project = project;
                r.show_logs = true;
                Ok(true)
            }
            HandoffKind::ReferenceDefinitions => {
                r.definitions = deserialize(value)?;
                if r.definitions.iter().any(|d| d.id.is_empty()) {
                    return Err("Invalid original module definitions".into());
                }
                self.issue_handoff(HandoffKind::ReferenceCatalog { cursor: 0 }, None)?;
                Ok(true)
            }
            HandoffKind::ReferenceCatalog { cursor } => {
                let page: CatalogPage = deserialize(value)?;
                if r.catalog_version.is_some_and(|v| v != page.version)
                    || page
                        .modules
                        .iter()
                        .any(|m| m.module.is_empty() || m.docs.iter().any(|d| d.topic.is_empty()))
                    || page
                        .modules
                        .iter()
                        .any(|m| r.catalog.iter().any(|other| other.module == m.module))
                {
                    return Err("Original reference catalog changed; refresh".into());
                }
                r.catalog_version = Some(page.version);
                r.catalog_pages += 1;
                r.catalog.extend(page.modules);
                if let Some(next) = page.next_cursor {
                    if next <= *cursor || r.catalog_pages >= MAX_GUIDE_PAGES {
                        return Err("Original reference catalog exceeded safe page bound".into());
                    }
                    self.issue_handoff(HandoffKind::ReferenceCatalog { cursor: next }, None)?;
                } else {
                    r.groups = groups(&r.supports, &r.definitions, &r.catalog);
                    r.catalog_ready = true
                }
                Ok(true)
            }
            HandoffKind::ReferenceGuide {
                module,
                topic,
                cursor,
            } => {
                let p: GuidePage = deserialize(value)?;
                let (title, id, selected, content, count) =
                    r.pending_guide.as_mut().ok_or("No selected guide")?;
                if id != module
                    || selected != topic
                    || content.len().saturating_add(p.text.len()) > MAX_REFERENCE
                {
                    return Err("Foreign or oversized guide page".into());
                }
                content.push_str(&p.text);
                *count += 1;
                if let Some(next) = p.next_cursor {
                    if next <= *cursor || *count >= MAX_GUIDE_PAGES {
                        return Err("Original guide page bound exceeded".into());
                    }
                    self.issue_handoff(
                        HandoffKind::ReferenceGuide {
                            module: module.clone(),
                            topic: topic.clone(),
                            cursor: next,
                        },
                        None,
                    )?;
                } else {
                    r.active = Some(ReferenceDocument {
                        title: title.clone(),
                        content: content.clone(),
                        language: "markdown".into(),
                        source: None,
                    });
                    r.pending_guide = None;
                    r.reader_page = 0;
                    r.show_reader = true;
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }
    pub(super) fn paint_reference_views(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy() || self.prepared.is_some();
        if self.portal.show_help {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new("Reference catalog"))
                    .clicked()
                {
                    let r = self.refresh_reference_docs();
                    self.show_error(r)
                }
                if !self.portal.references.catalog_ready {
                    ui.weak("Platform guide catalog not yet confirmed");
                }
            });
            let groups = self.portal.references.groups.clone();
            for (g, group) in groups.iter().enumerate() {
                ui.collapsing(&group.title, |ui| {
                    for (i, item) in group.items.iter().enumerate() {
                        if ui
                            .add_enabled(!busy, egui::Button::new(&item.title))
                            .clicked()
                        {
                            let r = self.open_reference_item(g, i);
                            self.show_error(r)
                        }
                    }
                });
            }
        }
        if self.portal.references.show_reader {
            if let Some(doc) = self.portal.references.active.clone() {
                ui.separator();
                ui.heading(&doc.title);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                        let r = self.close_reference();
                        self.show_error(r)
                    }
                    if ui
                        .add_enabled(
                            !busy && doc.source.is_some(),
                            egui::Button::new("Open in editor"),
                        )
                        .clicked()
                    {
                        let r = self.reference_open_editor();
                        self.show_error(r)
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("developer-reference")
                    .max_height(360.)
                    .show(ui, |ui| {
                        if doc.language == "markdown" {
                            paint_markdown(
                                ui,
                                &doc.content,
                                &mut self.portal.references.reader_page,
                            )
                        } else {
                            ui.monospace(&doc.content);
                        }
                    });
            }
        }
        if self.portal.references.show_logs {
            if let Some(logs) = self.portal.references.logs.clone() {
                ui.separator();
                ui.heading(format!("Logs · {}", logs.module_id));
                ui.label(format!(
                    "State: {} · {} of {} lines",
                    logs.state,
                    logs.lines.len(),
                    logs.total_lines
                ));
                if logs.truncated_lines > 0 || logs.truncated_chars {
                    ui.weak("Showing latest redacted output");
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy && !logs.lines.is_empty(), egui::Button::new("Copy"))
                        .clicked()
                    {
                        ui.ctx().copy_text(logs.text())
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new("Refresh"))
                        .clicked()
                    {
                        let r = self.refresh_module_logs();
                        self.show_error(r)
                    }
                    if ui.button("Close").clicked() {
                        self.portal.references.show_logs = false;
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("developer-logs")
                    .max_height(250.)
                    .show(ui, |ui| {
                        if logs.lines.is_empty() {
                            ui.weak("No recent log output.");
                        } else {
                            ui.monospace(logs.text());
                        }
                    });
            }
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading(usize, String),
    Code(String, String),
    Rule,
    Table(Vec<String>, Vec<Vec<String>>),
    Quote(String),
    List(String, String),
    Paragraph(String),
}
fn table_row(line: &str) -> Vec<String> {
    let mut cells = vec![];
    let mut cell = String::new();
    let mut code = false;
    let mut chars = line.trim().trim_matches('|').chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            cell.push('|');
        } else if c == '`' {
            code = !code;
            cell.push(c)
        } else if c == '|' && !code {
            cells.push(cell.trim().into());
            cell.clear()
        } else {
            cell.push(c)
        }
    }
    cells.push(cell.trim().into());
    cells
}
fn table_separator(s: &str) -> bool {
    s.contains('|')
        && table_row(s).iter().all(|c| {
            let c = c.trim_matches(':');
            c.len() >= 3 && c.bytes().all(|b| b == b'-')
        })
}
fn list_marker(s: &str) -> Option<(&str, &str)> {
    let (prefix, body) = s.trim().split_once(char::is_whitespace)?;
    if matches!(prefix, "-" | "*" | "+")
        || prefix
            .strip_suffix('.')
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        Some((prefix, body.trim()))
    } else {
        None
    }
}
fn block_start(s: &str) -> bool {
    let t = s.trim();
    t.is_empty()
        || t.starts_with(['#', '>'])
        || t.starts_with("```")
        || t.starts_with("~~~")
        || list_marker(t).is_some()
        || rule(t)
}
fn rule(s: &str) -> bool {
    s.len() >= 3
        && s.chars()
            .next()
            .is_some_and(|c| matches!(c, '-' | '*' | '_') && s.chars().all(|x| x == c))
}
pub fn markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<_> = source.lines().collect();
    let mut i = 0;
    let mut blocks = vec![];
    if lines.first() == Some(&"---") {
        if let Some(end) = lines.iter().skip(1).position(|l| *l == "---") {
            i = end + 2
        }
    }
    while i < lines.len() {
        let line = lines[i].trim();
        if line.is_empty() {
            i += 1;
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            let ch = line.chars().next().unwrap();
            let n = line.chars().take_while(|c| *c == ch).count();
            let lang = line[n..].trim().to_owned();
            i += 1;
            let start = i;
            while i < lines.len()
                && !{
                    let t = lines[i].trim();
                    t.chars().count() >= n && t.chars().all(|c| c == ch)
                }
            {
                i += 1
            }
            blocks.push(MarkdownBlock::Code(lang, lines[start..i].join("\n")));
            if i < lines.len() {
                i += 1
            }
            continue;
        }
        let n = line.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&n) && line.as_bytes().get(n).is_some_and(u8::is_ascii_whitespace) {
            blocks.push(MarkdownBlock::Heading(
                n.min(4),
                line[n..].trim().trim_end_matches('#').trim().into(),
            ));
            i += 1;
            continue;
        }
        if rule(line) {
            blocks.push(MarkdownBlock::Rule);
            i += 1;
            continue;
        }
        if i + 1 < lines.len() && line.contains('|') && table_separator(lines[i + 1]) {
            let headers = table_row(line);
            i += 2;
            let mut rows = vec![];
            while i < lines.len() && lines[i].contains('|') {
                let mut row = table_row(lines[i]);
                row.resize(headers.len(), String::new());
                rows.push(row);
                i += 1
            }
            blocks.push(MarkdownBlock::Table(headers, rows));
            continue;
        }
        if let Some(text) = line.strip_prefix('>') {
            blocks.push(MarkdownBlock::Quote(text.trim().into()));
            i += 1;
            continue;
        }
        if let Some((marker, text)) = list_marker(line) {
            blocks.push(MarkdownBlock::List(marker.into(), text.into()));
            i += 1;
            continue;
        }
        let mut text = line.to_owned();
        i += 1;
        while i < lines.len()
            && !block_start(lines[i])
            && !(i + 1 < lines.len() && lines[i].contains('|') && table_separator(lines[i + 1]))
        {
            text.push(' ');
            text.push_str(lines[i].trim());
            i += 1
        }
        blocks.push(MarkdownBlock::Paragraph(text));
    }
    blocks
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownInline {
    Text(String),
    Code(String),
    Strong(String),
    Emphasis(String),
    Link { label: String, destination: String },
}
/// Original Markdown link labels are rendered without click handlers or URL
/// activation. Keep the destination in the parsed value, never execute it.
pub fn markdown_inlines(text: &str) -> Vec<MarkdownInline> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut plain = 0;
    while at < text.len() {
        let tail = &text[at..];
        let found = if tail.starts_with('`') {
            tail[1..]
                .find('`')
                .filter(|n| *n > 0)
                .map(|n| (n + 2, MarkdownInline::Code(tail[1..n + 1].into())))
        } else if tail.starts_with("**") {
            tail[2..]
                .find("**")
                .filter(|n| *n > 0 && !tail[2..n + 2].contains('*'))
                .map(|n| (n + 4, MarkdownInline::Strong(tail[2..n + 2].into())))
        } else if tail.starts_with('*') {
            tail[1..]
                .find('*')
                .filter(|n| *n > 0 && tail[1..n + 1].trim() == &tail[1..n + 1])
                .map(|n| (n + 2, MarkdownInline::Emphasis(tail[1..n + 1].into())))
        } else if tail.starts_with('[') {
            tail[1..].find("](").and_then(|n| {
                let start = n + 3;
                let end = tail[start..].find(')')? + start;
                let destination = &tail[start..end];
                if n == 0 || destination.is_empty() || destination.chars().any(char::is_whitespace)
                {
                    return None;
                }
                Some((
                    end + 1,
                    MarkdownInline::Link {
                        label: tail[1..n + 1].into(),
                        destination: destination.into(),
                    },
                ))
            })
        } else {
            None
        };
        if let Some((length, token)) = found {
            if at > plain {
                out.push(MarkdownInline::Text(text[plain..at].into()))
            }
            out.push(token);
            at += length;
            plain = at;
        } else {
            at += tail.chars().next().expect("nonempty").len_utf8();
        }
    }
    if plain < text.len() {
        out.push(MarkdownInline::Text(text[plain..].into()))
    }
    out
}
fn paint_inline(ui: &mut egui::Ui, text: &str) {
    let color = ui.visuals().text_color();
    let mut job = egui::text::LayoutJob::default();
    for token in markdown_inlines(text) {
        let mut format = egui::TextFormat {
            font_id: egui::TextStyle::Body.resolve(ui.style()),
            color,
            ..Default::default()
        };
        let content = match token {
            MarkdownInline::Text(s) => s,
            MarkdownInline::Code(s) => {
                format.font_id = egui::TextStyle::Monospace.resolve(ui.style());
                format.background = ui.visuals().faint_bg_color;
                s
            }
            MarkdownInline::Strong(s) => {
                format.color = ui.visuals().strong_text_color();
                s
            }
            MarkdownInline::Emphasis(s) => {
                format.italics = true;
                s
            }
            MarkdownInline::Link { label, .. } => {
                format.underline = egui::Stroke::new(1., color);
                label
            }
        };
        job.append(&content, 0., format);
    }
    ui.label(job);
}
/// Text is always inert: no raw HTML, URLs, image fetching or browser handoff.
pub(super) fn paint_markdown(ui: &mut egui::Ui, content: &str, page: &mut usize) {
    let blocks = markdown_blocks(content);
    let pages = blocks.len().div_ceil(150).max(1);
    *page = (*page).min(pages - 1);
    if pages > 1 {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(*page > 0, egui::Button::new("Previous blocks"))
                .clicked()
            {
                *page -= 1
            }
            ui.label(format!("{} / {}", *page + 1, pages));
            if ui
                .add_enabled(*page + 1 < pages, egui::Button::new("Next blocks"))
                .clicked()
            {
                *page += 1
            }
        });
    }
    for (i, block) in blocks.iter().enumerate().skip(*page * 150).take(150) {
        match block {
            MarkdownBlock::Heading(n, text) => {
                ui.label(
                    egui::RichText::new(text)
                        .strong()
                        .size(26. - *n as f32 * 3.),
                );
            }
            MarkdownBlock::Code(lang, code) => {
                ui.weak(lang);
                ui.monospace(code);
            }
            MarkdownBlock::Rule => {
                ui.separator();
            }
            MarkdownBlock::Table(headers, rows) => {
                egui::Grid::new(("ref-table", i))
                    .striped(true)
                    .show(ui, |ui| {
                        for h in headers {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for row in rows {
                            for cell in row {
                                paint_inline(ui, cell);
                            }
                            ui.end_row();
                        }
                    });
            }
            MarkdownBlock::Quote(text) => {
                ui.label(egui::RichText::new(format!("│ {text}")).italics());
            }
            MarkdownBlock::List(marker, text) => {
                paint_inline(ui, &format!("{marker} {text}"));
            }
            MarkdownBlock::Paragraph(text) => {
                paint_inline(ui, text);
            }
        }
    }
}
