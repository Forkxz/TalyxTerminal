use serde_json::{Value, json};
use talyx_chart_native::{
    alert_history::{AlertHistory, MAX_HISTORY, PAGE_LIMIT},
    workspace_alerts::Fired,
};

fn event(id: &str, alert: &str, at: i64) -> Value {
    json!({
        "id":id,"alertId":alert,"alertName":"Historic name","timeframe":"5m",
        "at":at,"barTime":at-1,"instrumentId":"instrument","symbol":"SYNTH",
        "message":"Stored message","value":123.5,"delivered":{"toast":"sent","sound":"failed"}
    })
}
fn page(events: Vec<Value>, next: Option<i64>) -> Value {
    json!({"events":events,"next":next})
}
#[test]
fn ordered_read_only_pages_keep_backend_exact_cursor_and_recorded_fields() {
    let mut h = AlertHistory::new(2).unwrap();
    assert!(h.begin(false).is_none());
    h.bind(Some(7));
    assert!(h.select(Some("a".into())));
    let first = h.begin(false).unwrap();
    assert_eq!(first.before(), None);
    assert_eq!(first.limit(), 2);
    assert_eq!(first.filter(), Some("a"));
    assert!(h.begin(false).is_none());
    let raw = page(
        vec![event("e1", "a", 200), event("e2", "a", 200)],
        Some(200),
    );
    assert!(h.receive(&first, Ok(&raw)));
    assert!(h.loaded() && h.has_older());
    assert_eq!(h.events()[0].timeframe.as_deref(), Some("5m"));
    assert_eq!(h.events()[0].alert_name.as_deref(), Some("Historic name"));
    assert_eq!(h.events()[0].value, Some(123.5));
    assert_eq!(h.events()[0].delivered["sound"], "failed");
    let second = h.begin(true).unwrap();
    assert_eq!(second.before(), Some(200));
    // An equal timestamp must never be accepted on the exclusive older page.
    let wrong = page(vec![event("e3", "a", 200)], None);
    assert!(!h.receive(&second, Ok(&wrong)));
    assert_eq!(h.events().len(), 2);
    assert!(h.has_older() && h.error().is_some());
    let retry = h.begin(true).unwrap();
    assert_ne!(retry, second);
    assert_eq!(retry.before(), Some(200));
    assert!(h.receive(&retry, Ok(&page(vec![event("e4", "a", 100)], None))));
    assert_eq!(
        h.events().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
        ["e1", "e2", "e4"]
    );
    assert!(!h.has_older());
    assert!(h.begin(true).is_none());
}
#[test]
fn malformed_foreign_duplicate_and_wrong_cursor_pages_never_replace_verified_prefix() {
    let mut h = AlertHistory::new(2).unwrap();
    h.bind(Some(1));
    assert!(h.select(Some("a".into())));
    let first = h.begin(false).unwrap();
    assert!(h.receive(
        &first,
        Ok(&page(
            vec![event("e1", "a", 100), event("e2", "a", 90)],
            Some(90)
        ))
    ));
    let before = h.events().to_vec();
    let mut bad_delivery = event("x", "a", 80);
    bad_delivery["delivered"]["toast"] = json!("invented");
    let rejected = [
        page(vec![event("x", "foreign", 80)], None),
        page(vec![event("e1", "a", 80)], None),
        page(vec![event("x", "a", 70), event("y", "a", 80)], Some(80)),
        page(vec![event("x", "a", 90)], None),
        page(vec![event("x", "a", 80), event("y", "a", 70)], Some(69)),
        page(vec![event("x", "a", 80)], Some(80)),
        page(
            vec![
                event("x", "a", 80),
                event("y", "a", 70),
                event("z", "a", 60),
            ],
            Some(60),
        ),
        page(vec![bad_delivery], None),
        json!({"events":[event("x","a",80)]}),
        json!({"events":"not a page","next":null}),
    ];
    for raw in rejected {
        let req = h.begin(true).unwrap();
        assert_eq!(req.before(), Some(90));
        assert!(!h.receive(&req, Ok(&raw)));
        assert_eq!(h.events(), before);
        assert!(h.has_older() && h.error().is_some() && !h.pending());
    }
}
#[test]
fn epoch_filter_and_clear_retire_pending_read_and_live_events_never_become_history() {
    let mut h = AlertHistory::new(2).unwrap();
    h.bind(Some(10));
    assert!(h.select(Some("a".into())));
    let old = h.begin(false).unwrap();
    assert!(h.select(Some("b".into())));
    let current = h.begin(false).unwrap();
    let raw = page(vec![event("x", "b", 100)], None);
    assert!(!h.receive(&old, Ok(&raw)) && h.pending());
    assert!(h.receive(&current, Ok(&raw)));
    let live: Fired = serde_json::from_value(event("live", "b", 200)).unwrap();
    h.live_event(&live);
    assert!(h.refresh_hint());
    assert_eq!(h.events().len(), 1);
    let refresh = h.begin(false).unwrap();
    assert!(h.events().is_empty());
    h.retire(); // original workspace FiredCleared event
    assert!(!h.receive(&refresh, Ok(&raw)));
    assert!(!h.loaded() && h.events().is_empty());
    let pending = h.begin(false).unwrap();
    h.bind(None); // connection ended
    assert!(!h.receive(&pending, Ok(&raw)) && !h.loaded());
    h.bind(Some(11));
    assert_eq!(h.filter(), None);
    let next = h.begin(false).unwrap();
    assert!(!h.receive(&next, Err("HTTP rejected")));
    assert!(h.error().is_some() && !h.pending());
}
#[test]
fn local_log_display_bound_and_no_automatic_pagination() {
    let mut h = AlertHistory::default();
    h.bind(Some(9));
    for p in 0..MAX_HISTORY / PAGE_LIMIT {
        let req = h.begin(p != 0).unwrap();
        let events: Vec<_> = (0..PAGE_LIMIT)
            .map(|i| {
                let n = p * PAGE_LIMIT + i;
                event(&format!("f{n}"), "a", 2000 - n as i64)
            })
            .collect();
        let next = events.last().unwrap()["at"].as_i64();
        assert!(h.receive(&req, Ok(&page(events, next))));
        assert!(!h.pending());
    }
    assert_eq!(h.events().len(), MAX_HISTORY);
    assert!(h.capped() && !h.has_older());
    assert!(h.begin(true).is_none());
    assert!(h.begin(false).is_some());
    assert!(h.events().is_empty());
}

#[test]
fn same_firing_delivery_update_only_marks_history_stale_then_refreshes_one_row() {
    let mut history = AlertHistory::new(2).unwrap();
    history.bind(Some(19));
    let mut initial = event("same-id", "a", 100);
    initial["delivered"] = json!({"mobile":"sent"});
    let first = history.begin(false).unwrap();
    assert!(history.receive(&first, Ok(&page(vec![initial.clone()], None))));
    let mut revised = initial.clone();
    revised["delivered"] = json!({"mobile":"failed"});
    // Original backend may emit the same firing again when its delivery
    // outcome changes. This is not an additional trigger or durable page.
    let update: Fired = serde_json::from_value(revised.clone()).unwrap();
    history.live_event(&update);
    assert!(history.refresh_hint());
    assert_eq!(history.events().len(), 1);
    assert_eq!(history.events()[0].delivered["mobile"], "sent");
    let manual = history.begin(false).unwrap();
    assert!(history.receive(&manual, Ok(&page(vec![revised], None))));
    assert_eq!(history.events().len(), 1);
    assert_eq!(history.events()[0].id, "same-id");
    assert_eq!(history.events()[0].delivered["mobile"], "failed");
    assert!(!history.refresh_hint());
}
