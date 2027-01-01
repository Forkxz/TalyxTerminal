//! Original SDK activation declaration agreement; no handshake or route authority.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Facts {
    actions: BTreeSet<String>,
    streams: BTreeSet<String>,
    changes: bool,
    delete_workspace: bool,
    migration: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    declared: Facts,
    served: Facts,
}
pub fn check(input: Input) -> Value {
    let Input { declared, served } = input;
    let mut problems = Vec::new();
    for (different, message) in [
        (
            declared.changes != served.changes,
            "changes hooks differ from the contract",
        ),
        (
            declared.delete_workspace != served.delete_workspace,
            "workspace deletion handler does not match its declaration",
        ),
        (
            declared.migration != served.migration,
            "migration handler does not match its declaration",
        ),
    ] {
        if different {
            problems.push(message.to_owned());
        }
    }
    for (kind, declared, served) in [
        ("action", declared.actions, served.actions),
        ("stream", declared.streams, served.streams),
    ] {
        problems.extend(
            declared
                .difference(&served)
                .map(|name| format!("{kind} {name} is in the contract but has no handler")),
        );
        problems.extend(
            served
                .difference(&declared)
                .map(|name| format!("{kind} {name} has a handler but is not in the contract")),
        );
    }
    json!({"problems":problems})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_order_and_duplicates() {
        let facts = |actions, streams, flag| json!({"actions":actions,"streams":streams,"changes":flag,"deleteWorkspace":flag,"migration":flag});
        let input=serde_json::from_value(json!({"declared":facts(["β","a"],["z","z"],true),"served":facts(["中","b"],["a","a"],false)})).unwrap();
        assert_eq!(
            check(input),
            json!({"problems":[
                "changes hooks differ from the contract","workspace deletion handler does not match its declaration","migration handler does not match its declaration",
                "action a is in the contract but has no handler","action β is in the contract but has no handler",
                "action b has a handler but is not in the contract","action 中 has a handler but is not in the contract",
                "stream z is in the contract but has no handler","stream a has a handler but is not in the contract"
            ]})
        );
    }
    #[test]
    fn strict_shape() {
        assert!(
            serde_json::from_value::<Input>(json!({"declared":{},"served":{},"routes":{}}))
                .is_err()
        );
    }
}
