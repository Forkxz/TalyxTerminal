//! Projection of the original chat summary (Tasks, Changes, Attached).
//! Only authoritative snapshot cards become rows; navigation is a scoped
//! intent through AgentController, not an OS or module effect.
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SummaryAction {
    Child {
        card: String,
    },
    Module {
        card: String,
        binding: String,
    },
    Change {
        card: String,
        index: usize,
        binding: String,
    },
    Attachment {
        card: String,
        id: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryRow {
    pub title: String,
    pub state: String,
    pub detail: String,
    pub kind: String,
    pub action: SummaryAction,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SummaryRail {
    pub tasks: Vec<SummaryRow>,
    pub changes: Vec<SummaryRow>,
    pub attached: Vec<SummaryRow>,
}
fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}
fn rows<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(v) => Some(v.clone()),
        Value::Number(v) => Some(v.to_string()),
        _ => None,
    }
}
fn status(card: &Value) -> String {
    if text(card, "type") == "task" {
        if let Some(v) = card.get("task").and_then(|v| v.get("progress")) {
            if let Some(v) = scalar(v) {
                return v;
            }
            if v.is_object() {
                let s = ["stage", "progress"]
                    .into_iter()
                    .filter_map(|k| v.get(k).and_then(scalar))
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    text(card, "state")
}
fn child_cost(card: &Value) -> String {
    rows(card, "usage")
        .iter()
        .flat_map(|v| {
            v.get("amounts")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(|map| map.iter())
        })
        .filter_map(|(currency, v)| scalar(v).map(|v| format!("{v} {currency}")))
        .collect::<Vec<_>>()
        .join(", ")
}
pub fn project(cards: &[Value]) -> SummaryRail {
    let mut out = SummaryRail::default();
    // Original SidePane places children before module tasks, then stable
    // running-first partition, with remaining tasks in start order.
    for card in cards.iter().filter(|c| text(c, "type") == "child_run") {
        let id = text(card, "id");
        if id.is_empty() {
            continue;
        }
        let state = match text(card, "state").as_str() {
            "completed" => "done",
            "queued" => "queued",
            "failed" | "interrupted" | "cancelled" => "failed",
            _ => "running",
        };
        let detail = if state == "done" {
            child_cost(card)
        } else {
            card.get("resultPreview")
                .and_then(Value::as_str)
                .or_else(|| card.get("lastAction").and_then(Value::as_str))
                .unwrap_or("")
                .into()
        };
        out.tasks.push(SummaryRow {
            title: text(card, "title"),
            state: state.into(),
            detail,
            kind: "Subagent".into(),
            action: SummaryAction::Child { card: id },
        });
    }
    for card in cards
        .iter()
        .filter(|c| matches!(text(c, "type").as_str(), "task" | "result"))
    {
        let id = text(card, "id");
        if id.is_empty() {
            continue;
        }
        let state = if text(card, "type") == "task" {
            "running"
        } else if text(card, "state") == "completed" {
            "done"
        } else {
            "failed"
        };
        let kind = text(card, "action")
            .split('.')
            .next()
            .unwrap_or("")
            .to_owned();
        out.tasks.push(SummaryRow {
            title: text(card, "title"),
            state: state.into(),
            detail: status(card),
            kind,
            action: SummaryAction::Module {
                card: id,
                binding: card.get("openTarget").unwrap_or(&Value::Null).to_string(),
            },
        });
    }
    out.tasks.sort_by_key(|row| row.state != "running");
    if let Some(card) = cards.iter().rev().find(|c| text(c, "type") == "changes") {
        let id = text(card, "id");
        if !id.is_empty() && card.get("undone").and_then(Value::as_bool) != Some(true) {
            for (index, item) in rows(card, "items").iter().enumerate() {
                out.changes.push(SummaryRow {
                    title: text(item, "label"),
                    state: text(item, "kind"),
                    detail: String::new(),
                    kind: "Change".into(),
                    action: SummaryAction::Change {
                        card: id.clone(),
                        index,
                        binding:serde_json::json!({"target":item.get("openTarget"),"path":item.get("objectId")}).to_string(),
                    },
                });
            }
        }
    }
    for card in cards
        .iter()
        .filter(|c| text(c, "type") == "answer" && text(c, "role") == "user")
    {
        let card_id = text(card, "id");
        if card_id.is_empty() {
            continue;
        }
        for file in rows(card, "materials") {
            let id = text(file, "id");
            if id.is_empty() {
                continue;
            }
            out.attached.push(SummaryRow {
                title: text(file, "name"),
                state: String::new(),
                detail: String::new(),
                kind: "Attachment".into(),
                action: SummaryAction::Attachment {
                    card: card_id.clone(),
                    id,
                },
            });
        }
    }
    out
}
