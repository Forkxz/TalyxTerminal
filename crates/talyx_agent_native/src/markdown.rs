//! Text-only rendering of the original Agent markdown dialect. HTML is never
//! interpreted; references and source links are clickable only when the
//! current authoritative card binds them. No network or local file access.
use crate::AgentController;
use egui::{RichText, ScrollArea, Ui};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;
fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("literal markdown regex"))
}
static INLINE: OnceLock<Regex> = OnceLock::new();
static CITATION: OnceLock<Regex> = OnceLock::new();
static LIST: OnceLock<Regex> = OnceLock::new();
static TABLE: OnceLock<Regex> = OnceLock::new();
static HEADING: OnceLock<Regex> = OnceLock::new();
static RULE: OnceLock<Regex> = OnceLock::new();
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Code(String),
    Strong(String),
    Emphasis(String),
    Reference(String),
    Link { label: String, url: String },
}
pub fn inlines(text: &str) -> Vec<Inline> {
    let regex = re(
        &INLINE,
        r"\[\[ref:([A-Za-z0-9_-]+)\]\]|`([^\x60\n]+)`|\*\*([^*\n]+?)\*\*|__([^_\n]+?)__|\[([^\]\n]+)\]\((https?://[^)\s]+)\)|\*([^*\n]+?)\*|_([^_\n]+?)_",
    );
    let mut out = vec![];
    let mut last = 0;
    for cap in regex.captures_iter(text) {
        let m = cap.get(0).unwrap();
        if m.start() > last {
            out.push(Inline::Text(text[last..m.start()].to_owned()));
        }
        let part = if let Some(v) = cap.get(1) {
            Inline::Reference(v.as_str().into())
        } else if let Some(v) = cap.get(2) {
            Inline::Code(v.as_str().into())
        } else if let Some(v) = cap.get(3).or_else(|| cap.get(4)) {
            Inline::Strong(v.as_str().into())
        } else if let Some(v) = cap.get(5) {
            Inline::Link {
                label: v.as_str().into(),
                url: cap.get(6).unwrap().as_str().into(),
            }
        } else {
            let v = cap.get(7).or_else(|| cap.get(8)).unwrap().as_str();
            let prev = text[..m.start()].chars().next_back();
            let next = text[m.end()..].chars().next();
            let delimiter = m.as_str().chars().next().unwrap();
            let boundary = |c: Option<char>| {
                c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == delimiter)
            };
            if v.starts_with(char::is_whitespace) || boundary(prev) || boundary(next) {
                Inline::Text(m.as_str().into())
            } else {
                Inline::Emphasis(v.into())
            }
        };
        out.push(part);
        last = m.end();
    }
    if last < text.len() {
        out.push(Inline::Text(text[last..].to_owned()));
    }
    out
}
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Vec<String>),
    Heading(String),
    Code(String),
    Rule,
    Quote(Vec<String>),
    List {
        ordered: bool,
        start: usize,
        items: Vec<String>,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}
fn table_cells(s: &str) -> Vec<String> {
    s.trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|v| v.trim().into())
        .collect()
}
fn table_at(lines: &[&str], i: usize) -> bool {
    lines[i].contains('|')
        && lines.get(i + 1).is_some_and(|v| {
            re(&TABLE, r"^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$").is_match(v)
        })
}
fn marker(line: &str) -> Option<(bool, usize, String, bool)> {
    let c = re(&LIST, r"^(\s*)([-*+]|\d+[.)])\s+(.*)$").captures(line)?;
    let m = c.get(2)?.as_str();
    let ordered = m.starts_with(|c: char| c.is_ascii_digit());
    let n = if ordered {
        m.trim_end_matches(['.', ')']).parse().unwrap_or(1)
    } else {
        1
    };
    Some((
        ordered,
        n,
        c.get(3)?.as_str().into(),
        !c.get(1)?.as_str().is_empty(),
    ))
}
pub fn blocks(text: &str) -> Vec<Block> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let stripped = re(&CITATION, r"\[citation:[^\]\n]*\]").replace_all(&normalized, "");
    let lines: Vec<_> = stripped.split('\n').collect();
    let mut i = 0;
    let mut out = vec![];
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let fence = &trimmed[..3];
            i += 1;
            let mut body = vec![];
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                body.push(lines[i]);
                i += 1
            }
            if i < lines.len() {
                i += 1
            }
            out.push(Block::Code(body.join("\n")));
            continue;
        }
        if let Some(c) = re(&HEADING, r"^\s*#{1,6}\s+(.*)$").captures(line) {
            out.push(Block::Heading(c[1].into()));
            i += 1;
            continue;
        }
        if re(&RULE, r"^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$").is_match(line) {
            out.push(Block::Rule);
            i += 1;
            continue;
        }
        if table_at(&lines, i) {
            let headers = table_cells(line);
            i += 2;
            let mut rows = vec![];
            while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                rows.push(table_cells(lines[i]));
                i += 1
            }
            out.push(Block::Table { headers, rows });
            continue;
        }
        if trimmed.starts_with('>') {
            let mut body = vec![];
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let t = lines[i].trim_start().strip_prefix('>').unwrap();
                body.push(t.strip_prefix(' ').unwrap_or(t).into());
                i += 1
            }
            out.push(Block::Quote(body));
            continue;
        }
        if let Some((ordered, start, entry, _)) = marker(line) {
            let mut items = vec![entry];
            i += 1;
            while i < lines.len() {
                if let Some((same, _, entry, indent)) = marker(lines[i]) {
                    if same == ordered && !indent {
                        items.push(entry);
                        i += 1;
                        continue;
                    }
                }
                if !lines[i].trim().is_empty() && lines[i].starts_with(char::is_whitespace) {
                    items.last_mut().unwrap().push('\n');
                    items.last_mut().unwrap().push_str(lines[i].trim());
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Block::List {
                ordered,
                start,
                items,
            });
            continue;
        }
        let mut body = vec![line.into()];
        i += 1;
        while i < lines.len() {
            let line = lines[i];
            let t = line.trim_start();
            if t.is_empty()
                || marker(line).is_some()
                || table_at(&lines, i)
                || t.starts_with("```")
                || t.starts_with("~~~")
                || t.starts_with('>')
                || re(&HEADING, r"^\s*#{1,6}\s+(.*)$").is_match(line)
                || re(&RULE, r"^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$").is_match(line)
            {
                break;
            }
            body.push(line.into());
            i += 1;
        }
        out.push(Block::Paragraph(body));
    }
    out
}
fn render_inline(
    ui: &mut Ui,
    parts: Vec<Inline>,
    card: &Value,
    c: &mut AgentController,
    style: u8,
) {
    let card_id = card.get("id").and_then(Value::as_str).unwrap_or("");
    for part in parts {
        match part {
            Inline::Text(t) => {
                let rich = RichText::new(t);
                ui.label(match style {
                    1 => rich.strong(),
                    2 => rich.italics(),
                    _ => rich,
                });
            }
            Inline::Code(t) => {
                ui.monospace(t);
            }
            Inline::Strong(t) => render_inline(ui, inlines(&t), card, c, 1),
            Inline::Emphasis(t) => render_inline(ui, inlines(&t), card, c, 2),
            Inline::Reference(id) => {
                let label = card
                    .get("references")
                    .and_then(Value::as_array)
                    .and_then(|refs| refs.iter().find(|v| v["id"].as_str() == Some(&id)))
                    .and_then(|v| v["label"].as_str());
                if let Some(label) = label {
                    if ui.link(label).clicked() {
                        c.open_reference(card_id, &id);
                    }
                } else {
                    ui.label(format!("[[ref:{id}]]"));
                }
            }
            Inline::Link { label, url } => {
                let bound = card
                    .get("sources")
                    .and_then(Value::as_array)
                    .is_some_and(|rows| rows.iter().any(|v| v["url"].as_str() == Some(&url)));
                if bound {
                    if ui.link(label).clicked() {
                        c.open_source(card_id, &url);
                    }
                } else {
                    ui.label(label);
                }
            }
        }
    }
}
fn line(ui: &mut Ui, text: &str, card: &Value, c: &mut AgentController, style: u8) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        render_inline(ui, inlines(text), card, c, style);
    });
}
pub fn render(ui: &mut Ui, text: &str, card: &Value, c: &mut AgentController) {
    for (index, block) in blocks(text).into_iter().enumerate() {
        match block {
            Block::Paragraph(lines) => {
                for text in lines {
                    line(ui, &text, card, c, 0)
                }
            }
            Block::Heading(t) => {
                line(ui, &t, card, c, 1);
            }
            Block::Code(t) => {
                ui.group(|ui| {
                    if ui.small_button("Copy code").clicked() {
                        ui.ctx().copy_text(t.clone())
                    }
                    ScrollArea::horizontal()
                        .id_salt(("code", index))
                        .show(ui, |ui| {
                            ui.monospace(t);
                        });
                });
            }
            Block::Rule => {
                ui.separator();
            }
            Block::Quote(lines) => {
                ui.indent(("quote", index), |ui| {
                    for t in lines {
                        line(ui, &t, card, c, 2)
                    }
                });
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                for (idx, item) in items.into_iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if ordered {
                            format!("{}.", start.saturating_add(idx))
                        } else {
                            "•".into()
                        });
                        for t in item.split('\n') {
                            line(ui, t, card, c, 0)
                        }
                    });
                }
            }
            Block::Table { headers, rows } => {
                ScrollArea::horizontal()
                    .id_salt(("table", index))
                    .show(ui, |ui| {
                        egui::Grid::new(("markdown-grid", index))
                            .striped(true)
                            .show(ui, |ui| {
                                for h in &headers {
                                    line(ui, h, card, c, 1)
                                }
                                ui.end_row();
                                for row in rows {
                                    for col in 0..headers.len() {
                                        line(
                                            ui,
                                            row.get(col).map(String::as_str).unwrap_or(""),
                                            card,
                                            c,
                                            0,
                                        )
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            }
        }
        ui.add_space(2.);
    }
}
