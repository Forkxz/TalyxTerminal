use eframe::egui::Color32;
use egui_charts::{
    model::{BarData, LineStyle, PriceLine},
    widget::{Chart, SeriesId},
};
use serde_json::{Value, json};
use std::{net::TcpListener, thread, time::Duration};
use talyx_chart_native::{
    adapter::render_bar,
    feed::Feed,
    transport::{Event, Source, chart_url, spawn, workspace_url},
    wire::{self, Message},
    workspace_alerts::{AlertLineView, WorkspaceAlerts, lines_from_alerts},
};
fn frame(line: &str) -> talyx_chart_native::workspace_alerts::WorkspaceFrame {
    match wire::parse_workspace(line.as_bytes()).unwrap() {
        Message::Workspace(f) => f,
        _ => panic!("wrong workspace message"),
    }
}
fn fixture() -> Vec<&'static str> {
    include_str!("fixtures/workspace_alerts_golden.ndjson")
        .lines()
        .collect()
}
fn chart_feed() -> Feed {
    let mut f = Feed::default();
    for l in include_str!("fixtures/alert_chart_fixture.ndjson").lines() {
        if let Message::Frame(x) = wire::parse(l.as_bytes()).unwrap() {
            f.apply(x).unwrap();
        }
    }
    f
}
#[test]
fn actual_workspace_snapshot_delta_and_exact_instrument_price_lines() {
    let rows = fixture();
    let feed = chart_feed();
    let doc = feed.document.as_ref().unwrap();
    let instrument = doc.instrument["instrumentId"].as_str().unwrap();
    let mut state = WorkspaceAlerts::default();
    assert!(state.apply(frame(rows[1])).is_err());
    assert!(!state.ready);
    state.apply(frame(rows[0])).unwrap();
    assert!(state.ready);
    let lines = lines_from_alerts(&state, instrument);
    assert_eq!(
        lines.iter().map(|l| l.price).collect::<Vec<_>>(),
        vec![115., 118., 120., 121.]
    );
    let single = state
        .alerts
        .iter()
        .find(|a| a.name.as_deref() == Some("Single threshold"))
        .unwrap();
    assert_eq!(lines[1].alert_id, single.id);
    assert!(lines[1].single_value);
    assert!(!lines[0].single_value && !lines[3].single_value);
    assert!(lines_from_alerts(&state, "SYNTHETIC").is_empty()); // exact id, not symbol
    let other = state
        .alerts
        .iter()
        .find(|a| a.name.as_deref() == Some("Other instrument"))
        .unwrap()
        .target
        .instrument_id()
        .unwrap();
    assert_eq!(lines_from_alerts(&state, other)[0].price, 120.);
    let mut chart = Chart::new(BarData::from_bars(
        feed.bars().filter_map(render_bar).collect(),
    ));
    let peer = chart
        .add_price_line(SeriesId::MAIN, PriceLine::new(110., Color32::GREEN))
        .unwrap();
    let mut view = AlertLineView::default();
    view.sync(&mut chart, Some(doc), &state, Color32::LIGHT_BLUE);
    assert_eq!(view.count(), 4);
    for (_, p) in chart
        .price_lines(SeriesId::MAIN)
        .filter(|(id, _)| *id != peer)
    {
        assert_eq!(p.color, Color32::from_rgb(255, 167, 38));
        assert_eq!(p.width, 2.);
        assert_eq!(p.style, LineStyle::Dotted);
        assert!(p.axis_label);
    }
    let old_ids = chart
        .price_lines(SeriesId::MAIN)
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    view.sync(&mut chart, Some(doc), &state, Color32::LIGHT_BLUE);
    assert_eq!(
        chart
            .price_lines(SeriesId::MAIN)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        old_ids
    );
    for l in &rows[1..] {
        state.apply(frame(l)).unwrap();
    }
    assert_eq!(
        lines_from_alerts(&state, instrument)
            .iter()
            .map(|l| l.price)
            .collect::<Vec<_>>(),
        vec![115., 117.5, 120.5, 121.]
    );
    assert_eq!(
        state
            .alerts
            .iter()
            .find(|a| a.name.as_deref() == Some("Single threshold"))
            .unwrap()
            .revision,
        2
    );
    assert!(
        !state
            .alerts
            .iter()
            .any(|a| a.name.as_deref() == Some("FOREIGN workspace"))
    );
    view.sync(&mut chart, Some(doc), &state, Color32::LIGHT_BLUE);
    assert_eq!(view.count(), 4);
    assert!(chart.price_line(peer).is_some());
    assert!(chart.drawings().drawings.is_empty());
    let mut wrong = doc.clone();
    wrong.instrument["instrumentId"] = json!("unknown");
    view.sync(&mut chart, Some(&wrong), &state, Color32::LIGHT_BLUE);
    assert_eq!(view.count(), 0);
    assert!(chart.price_line(peer).is_some());
    view.sync(&mut chart, Some(doc), &state, Color32::LIGHT_BLUE);
    let mut reconnect = WorkspaceAlerts::default();
    reconnect
        .apply(frame(include_str!(
            "fixtures/workspace_alerts_reconnect.ndjson"
        )))
        .unwrap();
    assert_eq!(state.alerts, reconnect.alerts);
    state.reset();
    view.sync(&mut chart, Some(doc), &state, Color32::LIGHT_BLUE);
    assert_eq!(view.count(), 0);
    assert_eq!(chart.price_lines(SeriesId::MAIN).count(), 1);
}
#[test]
fn workspace_parser_bounds_and_received_firings_not_local_actions() {
    let rows = fixture();
    let initial: Value = serde_json::from_str(rows[0]).unwrap();
    let mut duplicate = initial.clone();
    duplicate["alerts"]
        .as_array_mut()
        .unwrap()
        .push(initial["alerts"][0].clone());
    assert!(wire::parse_workspace(duplicate.to_string().as_bytes()).is_err());
    let mut malformed = initial.clone();
    malformed["alerts"][0]["conditions"][0]["right"]["value"] = json!("bad");
    assert!(wire::parse_workspace(malformed.to_string().as_bytes()).is_err());
    let mut oversize = initial.clone();
    oversize["alerts"][0]["reason"] = json!({"message":"x".repeat(40_000)});
    assert!(wire::parse_workspace(oversize.to_string().as_bytes()).is_err());
    let mut state = WorkspaceAlerts::default();
    state.apply(frame(rows[0])).unwrap();
    state.apply(frame(rows[1])).unwrap();
    let before = state.clone();
    let old = json!({"type":"alert","value":initial["alerts"][2].clone()});
    assert!(state.apply(frame(&old.to_string())).is_err());
    assert_eq!(state, before);
    let event = json!({"type":"fired","event":{"id":"fi-test","alertId":initial["alerts"][0]["id"],"at":1700000120000i64,"barTime":1700000060000i64,"instrumentId":"fixture","symbol":"SYNTHETIC","message":"Synthetic supplemental firing observation, not evaluated here","delivered":{}}});
    state.apply(frame(&event.to_string())).unwrap();
    let mut delivered = event.clone();
    delivered["event"]["delivered"] = json!({"toast":"sent"});
    state.apply(frame(&delivered.to_string())).unwrap();
    assert_eq!(state.fired.len(), 1);
    assert_eq!(state.fired[0].delivered["toast"], "sent");
    // Backend clear is observed without invoking any clear endpoint.
    state
        .apply(frame(r#"{"type":"fired_cleared","id":"fi-test"}"#))
        .unwrap();
    assert!(state.fired.is_empty());
    let prior = state.clone();
    assert!(
        !state
            .apply(frame(
                r#"{"type":"panel_command","requestId":"x","command":{"kind":"read-only ignored"}}"#
            ))
            .unwrap()
    );
    assert_eq!(state, prior);
    state.reset();
    assert!(!state.ready && state.alerts.is_empty());
    assert!(state.apply(frame(&event.to_string())).is_err());
}
#[test]
fn workspace_transport_scope_reconnect_and_delta_without_snapshot() {
    use tungstenite::{
        Message as Ws, accept_hdr,
        handshake::server::{Request, Response},
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://{addr}");
    let url = workspace_url(&origin, "work space/1", "session?=x").unwrap();
    assert_eq!(url.path(), "/m/chart/streams/workspace");
    let query = url
        .query_pairs()
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(query["talyx-workspace"], "work space/1");
    assert_eq!(query["talyx-session"], "session?=x");
    assert!(workspace_url("https://example.org", "w", "s").is_err());
    // Even a URL built by chart_url cannot be used as a workspace source.
    let wrong = spawn(Source::WorkspaceLive(
        chart_url(&origin, "w", "c", "s").unwrap(),
    ));
    assert!(matches!(
        wrong.rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        Event::Error(_)
    ));
    let rows = fixture();
    let reconnect = include_str!("fixtures/workspace_alerts_reconnect.ndjson").trim();
    let srv = thread::spawn(move || {
        for connection in 0..3 {
            let (tcp, _) = listener.accept().unwrap();
            let mut ws = accept_hdr(tcp, |req: &Request, res: Response| {
                assert_eq!(req.uri().path(), "/m/chart/streams/workspace");
                let url = url::Url::parse(&format!("ws://127.0.0.1{}", req.uri())).unwrap();
                let pairs = url
                    .query_pairs()
                    .collect::<std::collections::BTreeMap<_, _>>();
                assert_eq!(pairs["talyx-workspace"], "work space/1");
                assert_eq!(pairs["talyx-session"], "session?=x");
                Ok(res)
            })
            .unwrap();
            match connection {
                0 => {
                    ws.send(Ws::Binary(rows[0].as_bytes().to_vec().into()))
                        .unwrap();
                    ws.send(Ws::Text(rows[1].into())).unwrap();
                }
                1 => {
                    ws.send(Ws::Text(rows[2].into())).unwrap();
                } // missing snapshot: reject and reconnect
                _ => {
                    ws.send(Ws::Text(reconnect.into())).unwrap();
                    ws.send(Ws::Text(r#"{"end":null}"#.into())).unwrap();
                }
            }
            drop(ws);
        }
    });
    let worker = spawn(Source::WorkspaceLive(url));
    let mut state = WorkspaceAlerts::default();
    let mut connections = 0;
    let mut errors = 0;
    let mut snapshots = 0;
    loop {
        match worker.rx.recv_timeout(Duration::from_secs(15)).unwrap() {
            Event::Connecting | Event::Disconnected => state.reset(),
            Event::Connected => {
                connections += 1;
                state.reset();
            }
            Event::Error(_) => {
                errors += 1;
                state.reset();
            }
            Event::Finished => break,
            Event::Data(m) => {
                if let Message::Workspace(f) = *m {
                    if matches!(
                        f,
                        talyx_chart_native::workspace_alerts::WorkspaceFrame::Snapshot { .. }
                    ) {
                        snapshots += 1;
                    }
                    state.apply(f).unwrap();
                } else {
                    panic!("cross-stream message")
                }
            }
        }
    }
    srv.join().unwrap();
    assert_eq!((connections, errors, snapshots), (3, 1, 2));
    assert_eq!(state.alerts.len(), 7);
}

#[test]
fn guarded_alert_review_copies_full_actual_spec_and_only_confirms_exact_delta() {
    use talyx_chart_native::workspace_alerts::AlertPriceUpdate;
    let rows = fixture();
    let feed = chart_feed();
    let doc = feed.document.as_ref().unwrap();
    let mut state = WorkspaceAlerts::default();
    state.apply(frame(rows[0])).unwrap();
    let source: Value = serde_json::from_str(rows[0]).unwrap();
    let raw = &source["alerts"][2];
    let id = raw["id"].as_str().unwrap();
    let mut expected = serde_json::Map::new();
    for field in [
        "target",
        "conditions",
        "frequency",
        "expiresAt",
        "message",
        "name",
        "channels",
    ] {
        expected.insert(field.into(), raw[field].clone());
    }
    let mut expected = Value::Object(expected);
    expected["conditions"][0]["right"]["value"] = json!(117.5);
    let next = AlertPriceUpdate::review(&state, doc, id, 117.5, 1700000000000).unwrap();
    assert_eq!(
        next.request(),
        json!({"alertId":id,"revision":1,"spec":expected})
    );
    assert!(next.matches_current(&state, doc, 1700000000000));
    assert!(!next.confirmed_on_stream(&state));
    let result: Value = serde_json::from_str(rows[1]).unwrap();
    assert!(next.matches_response(result["value"].clone()));
    for (path, bad) in [
        ("/revision", json!(9)),
        ("/id", json!("foreign")),
        ("/channels/toast", json!(true)),
        ("/conditions/0/right/value", json!(115.)),
        ("/state", json!("paused")),
    ] {
        let mut wrong = result["value"].clone();
        *wrong.pointer_mut(path).unwrap() = bad;
        assert!(!next.matches_response(wrong));
    }
    state.apply(frame(rows[1])).unwrap();
    assert!(!next.matches_current(&state, doc, 1700000000000));
    assert!(next.confirmed_on_stream(&state));
    state
        .apply(frame(include_str!(
            "fixtures/workspace_alerts_reconnect.ndjson"
        )))
        .unwrap();
    assert!(!next.confirmed_on_stream(&state)); // even identical new record isn't proof in new epoch
}
#[test]
fn guard_refuses_nonplain_wrong_scope_stale_same_revision_unhealthy_and_expired() {
    use talyx_chart_native::workspace_alerts::AlertPriceUpdate;
    let rows = fixture();
    let feed = chart_feed();
    let doc = feed.document.as_ref().unwrap();
    let source: Value = serde_json::from_str(rows[0]).unwrap();
    let mut state = WorkspaceAlerts::default();
    state.apply(frame(rows[0])).unwrap();
    let id = source["alerts"][2]["id"].as_str().unwrap();
    let now = 1700000000000;
    let draft = AlertPriceUpdate::review(&state, doc, id, 117.5, now).unwrap();
    for i in [0, 1, 3, 4, 5] {
        assert!(
            AlertPriceUpdate::review(
                &state,
                doc,
                source["alerts"][i]["id"].as_str().unwrap(),
                117.5,
                now
            )
            .is_none()
        );
    }
    assert!(AlertPriceUpdate::review(&state, doc, id, f64::INFINITY, now).is_none());
    assert!(AlertPriceUpdate::review(&state, doc, id, 118., now).is_none());
    let mut wrong = doc.clone();
    wrong.series["seriesId"] = json!("wrong");
    assert!(AlertPriceUpdate::review(&state, &wrong, id, 117.5, now).is_none());
    let mut wrong = doc.clone();
    wrong.id = "new-chart".into();
    assert!(!draft.matches_current(&state, &wrong, now));
    for (path, bad) in [
        (
            "/source",
            json!({"code":"recovering","message":"recovering"}),
        ),
        ("/outdated", json!(true)),
        ("/expiresAt", json!(now - 1)),
        ("/target/chartId", json!("other-chart")),
        ("/conditions/0/amount", json!(2)),
        ("/channels", json!({"toast":false})),
    ] {
        let mut altered = source.clone();
        *altered["alerts"][2].pointer_mut(path).unwrap() = bad;
        let mut s = WorkspaceAlerts::default();
        s.apply(frame(&altered.to_string())).unwrap();
        assert!(
            AlertPriceUpdate::review(&s, doc, id, 117.5, now).is_none(),
            "{path}"
        );
    }
    // Repeated alert firing may change the same revision's metadata. It
    // invalidates the displayed review, rather than pretending no change.
    let mut firing = source["alerts"][2].clone();
    firing["fireCount"] = json!(1);
    state
        .apply(frame(&json!({"type":"alert","value":firing}).to_string()))
        .unwrap();
    assert!(!draft.matches_current(&state, doc, now));
    state.apply(frame(r#"{"type":"health","pine":{"state":"ok"},"alertStore":{"state":"failing","reason":"failed"}}"#)).unwrap();
    assert!(AlertPriceUpdate::review(&state, doc, id, 117.5, now).is_none());
    state.reset();
    state.apply(frame(rows[0])).unwrap();
    assert!(!draft.matches_current(&state, doc, now));
}

#[test]
fn dispatched_alert_reconciles_both_ack_orders_and_fresh_snapshot_without_resend() {
    use talyx_chart_native::workspace_alerts::{
        AlertPriceUpdate, AlertReconciliation as R, SentAlertUpdate,
    };
    let rows = fixture();
    let feed = chart_feed();
    let doc = feed.document.as_ref().unwrap();
    let mut initial = WorkspaceAlerts::default();
    initial.apply(frame(rows[0])).unwrap();
    let before: Value = serde_json::from_str(rows[0]).unwrap();
    let id = before["alerts"][2]["id"].as_str().unwrap();
    let update = AlertPriceUpdate::review(&initial, doc, id, 117.5, 1700000000000).unwrap();
    let changed: Value = serde_json::from_str(rows[1]).unwrap();
    let mut delta = initial.clone();
    delta.apply(frame(rows[1])).unwrap();
    let mut fresh = initial.clone();
    fresh.reset();
    fresh
        .apply(frame(include_str!(
            "fixtures/workspace_alerts_reconnect.ndjson"
        )))
        .unwrap();
    assert!(!update.same_epoch(&fresh));
    assert!(!update.matches_current(&fresh, doc, 1700000000000));

    let mut ack_first = SentAlertUpdate::new(update.clone());
    assert!(ack_first.acknowledge(&update, Ok(&changed["value"]), Some(200)));
    assert_eq!(ack_first.reconcile(&initial), R::AwaitingAuthoritative);
    assert_eq!(ack_first.reconcile(&delta), R::Confirmed);
    assert_eq!(ack_first.reconcile(&fresh), R::Confirmed);

    let mut stream_first = SentAlertUpdate::new(update.clone());
    assert_eq!(stream_first.reconcile(&delta), R::WaitingHttp);
    assert!(stream_first.acknowledge(&update, Ok(&changed["value"]), Some(200)));
    assert_eq!(stream_first.reconcile(&delta), R::Confirmed);
    assert!(!stream_first.acknowledge(&update, Err("later duplicate"), None));

    let mut lost = SentAlertUpdate::new(update.clone());
    let different = AlertPriceUpdate::review(&initial, doc, id, 119.5, 1700000000000).unwrap();
    assert!(!lost.acknowledge(&different, Err("wrong action"), None));
    assert!(lost.acknowledge(&update, Err("reply lost"), None));
    assert_eq!(lost.reconcile(&initial), R::OutcomeUnknown);
    let mut disconnected = initial.clone();
    disconnected.reset();
    assert_eq!(lost.reconcile(&disconnected), R::OutcomeUnknown);
    disconnected.apply(frame(rows[0])).unwrap(); // snapshot before commit
    assert_eq!(lost.reconcile(&disconnected), R::OutcomeUnknown);
    assert_eq!(lost.reconcile(&fresh), R::DesiredStateObserved);
    assert_eq!(lost.reconcile(&delta), R::DesiredStateObserved);
    assert_ne!(R::DesiredStateObserved.label(), R::Confirmed.label());

    let mut unhealthy = fresh.clone();
    unhealthy.apply(frame(r#"{"type":"health","pine":{"state":"ok"},"alertStore":{"state":"failing","reason":"failed"}}"#)).unwrap();
    assert_eq!(lost.reconcile(&unhealthy), R::OutcomeUnknown);
    let mut later = fresh.clone();
    let mut altered = changed["value"].clone();
    altered["revision"] = json!(3);
    later
        .apply(frame(&json!({"type":"alert","value":altered}).to_string()))
        .unwrap();
    assert_eq!(lost.reconcile(&later), R::CurrentStateDiffers);
    let mut ordinary = initial.clone();
    let mut different_record = changed["value"].clone();
    different_record["conditions"][0]["right"]["value"] = json!(121.);
    ordinary
        .apply(frame(
            &json!({"type":"alert","value":different_record}).to_string(),
        ))
        .unwrap();
    assert_eq!(lost.reconcile(&ordinary), R::CurrentStateDiffers);
    ordinary
        .apply(frame(&json!({"type":"alert_removed","id":id}).to_string()))
        .unwrap();
    assert_eq!(lost.reconcile(&ordinary), R::RecordRemoved);

    for status in [None, Some(200), Some(500)] {
        let mut bad = SentAlertUpdate::new(update.clone());
        assert!(bad.acknowledge(&update, Err("response unavailable"), status));
        assert_eq!(bad.reconcile(&initial), R::OutcomeUnknown);
        assert_eq!(bad.reconcile(&fresh), R::DesiredStateObserved);
    }
    let mut wrong_body = SentAlertUpdate::new(update.clone());
    assert!(wrong_body.acknowledge(&update, Ok(&before["alerts"][2]), Some(200)));
    assert_eq!(wrong_body.reconcile(&fresh), R::DesiredStateObserved);
    for status in [404, 409, 422] {
        let mut rejected = SentAlertUpdate::new(update.clone());
        assert!(rejected.acknowledge(&update, Err("explicit rejection"), Some(status)));
        assert_eq!(rejected.reconcile(&fresh), R::Rejected(status));
    }
}

#[test]
fn explicit_state_review_preserves_spec_and_guards_both_transitions() {
    use talyx_chart_native::workspace_alerts::{
        AlertPriceUpdate, AlertReconciliation as R, AlertStateUpdate, SentAlertUpdate,
    };
    let feed = chart_feed();
    let now = 1700000000000;
    let raw: Value = serde_json::from_str(fixture()[0]).unwrap();
    // Older fixture rewrites the chart's display symbol to SYNTHETIC. State
    // review deliberately requires full instrument identity; use the exact
    // original workspace instrument for this synthetic document.
    let mut exact_doc = feed.document.as_ref().unwrap().clone();
    exact_doc.instrument = raw["alerts"][2]["target"]["instrument"].clone();
    let doc = &exact_doc;
    let id = raw["alerts"][2]["id"].as_str().unwrap();
    let state_for = |record: Value| {
        let mut snapshot = raw.clone();
        snapshot["alerts"][2] = record;
        let mut state = WorkspaceAlerts::default();
        state.apply(frame(&snapshot.to_string())).unwrap();
        state
    };
    let initial = state_for(raw["alerts"][2].clone());
    let pause = AlertStateUpdate::review(&initial, doc, id, now).expect("plain active");
    assert_eq!(
        pause.request(),
        json!({"alertId": id, "revision":1, "state":"paused"})
    );
    assert!(pause.matches_current(&initial, doc, now));
    for i in [0, 1, 4, 5] {
        assert!(
            AlertStateUpdate::review(&initial, doc, raw["alerts"][i]["id"].as_str().unwrap(), now)
                .is_none()
        );
    }
    for (path, invalid) in [
        ("/state", json!("expired")),
        ("/state", json!("triggered")),
        ("/outdated", json!(true)),
        ("/expiresAt", json!(now)),
        ("/reason", json!({"code":"error","message":"error"})),
        ("/source", json!({"code":"error","message":"error"})),
        ("/target/chartId", json!("foreign")),
        (
            "/target/instrument/displaySymbol",
            json!("different identity"),
        ),
        ("/conditions/0/amount", json!(2)),
        ("/revision", json!(u64::MAX)),
    ] {
        let mut x = raw["alerts"][2].clone();
        *x.pointer_mut(path).unwrap() = invalid;
        assert!(
            AlertStateUpdate::review(&state_for(x), doc, id, now).is_none(),
            "{path}"
        );
    }
    let mut wrong = doc.clone();
    wrong.id = "another-chart".into();
    assert!(!pause.matches_current(&initial, &wrong, now));
    wrong = doc.clone();
    wrong.series["seriesId"] = json!("another-series");
    assert!(!pause.matches_current(&initial, &wrong, now));
    let mut record = raw["alerts"][2].clone();
    record["state"] = json!("paused");
    record["revision"] = json!(2);
    let paused = state_for(record.clone());
    assert!(!pause.matches_current(&paused, doc, now));
    assert!(pause.matches_response(record.clone()));
    assert!(AlertPriceUpdate::review(&paused, doc, id, 120., now).is_none());
    let resume = AlertStateUpdate::review(&paused, doc, id, now).unwrap();
    assert_eq!(
        resume.request(),
        json!({"alertId":id,"revision":2,"state":"active"})
    );
    assert!(resume.matches_current(&paused, doc, now));
    for (path, bad) in [
        ("/revision", json!(3)),
        ("/id", json!("different")),
        ("/state", json!("active")),
        (
            "/channels/toast",
            json!(!record["channels"]["toast"].as_bool().unwrap()),
        ),
        ("/conditions/0/right/value", json!(999.)),
        ("/message", json!("modified")),
    ] {
        let mut r = record.clone();
        *r.pointer_mut(path).unwrap() = bad;
        assert!(!pause.matches_response(r), "{path}");
    }
    let mut p = SentAlertUpdate::new(pause.clone());
    assert_eq!(p.reconcile(&paused), R::WaitingHttp);
    assert!(!p.acknowledge(&resume, Ok(&record), Some(200)));
    let price = AlertPriceUpdate::review(&initial, doc, id, 120., now).unwrap();
    assert!(!p.acknowledge(&price, Ok(&record), Some(200)));
    assert!(p.acknowledge(&pause, Ok(&record), Some(200)));
    assert_eq!(p.reconcile(&initial), R::AwaitingAuthoritative);
    assert_eq!(p.reconcile(&paused), R::Confirmed);

    let mut firing = record.clone();
    firing["fireCount"] = json!(1);
    assert!(!resume.matches_current(&state_for(firing), doc, now));
    let mut unhealthy = paused.clone();
    unhealthy.apply(frame(r#"{"type":"health","pine":{"state":"ok"},"alertStore":{"state":"failing","reason":"failed"}}"#)).unwrap();
    assert!(!resume.matches_current(&unhealthy, doc, now));
    unhealthy.reset();
    unhealthy.apply(frame(fixture()[0])).unwrap();
    assert!(!resume.matches_current(&unhealthy, doc, now));
    record["state"] = json!("active");
    record["revision"] = json!(3);
    let resumed = state_for(record);
    let mut s = SentAlertUpdate::new(resume.clone());
    assert!(s.acknowledge(&resume, Err("lost response"), None));
    assert_eq!(s.reconcile(&paused), R::OutcomeUnknown);
    assert_eq!(s.reconcile(&resumed), R::DesiredStateObserved);
    let mut reject = SentAlertUpdate::new(resume.clone());
    assert!(reject.acknowledge(&resume, Err("conflict"), Some(409)));
    assert_eq!(reject.reconcile(&resumed), R::Rejected(409));
}

#[test]
fn creation_requires_exact_series_and_http_id_never_attributes_lost_ack_candidates() {
    use talyx_chart_native::workspace_alerts::{
        AlertCreate, CreateOutcome, NewPriceAlert, SentAlertCreate,
    };
    let feed = chart_feed();
    let doc = feed.document.as_ref().unwrap();
    let mut state = WorkspaceAlerts::default();
    state.apply(frame(fixture()[0])).unwrap();
    let input = NewPriceAlert {
        threshold: 987654.25,
        op: "greater".into(),
        frequency: "once".into(),
        name: "Synthetic".into(),
        message: "isolated".into(),
        toast: false,
    };
    let review = AlertCreate::review(&state, doc, &input).expect("canonical source fixture");
    assert!(review.matches_current(&state, doc));
    assert_eq!(review.spec()["channels"]["toast"], false);
    assert_eq!(review.spec()["channels"]["mobile"], false);
    assert_eq!(review.spec()["channels"]["sound"], false);
    let mut wrong = doc.clone();
    wrong.series["seriesId"] = json!("wrong");
    assert!(AlertCreate::review(&state, &wrong, &input).is_none());
    wrong = doc.clone();
    wrong.series["adjustmentAnchor"] = json!("earliest");
    assert!(AlertCreate::review(&state, &wrong, &input).is_none());
    let mut bad = input.clone();
    bad.threshold = f64::NAN;
    assert!(AlertCreate::review(&state, doc, &bad).is_none());
    bad = input.clone();
    bad.op = "triggered".into();
    assert!(AlertCreate::review(&state, doc, &bad).is_none());
    let mut rec = review.spec().clone();
    let obj = rec.as_object_mut().unwrap();
    for (k, v) in [
        ("id", json!("al-create-test")),
        ("revision", json!(1)),
        ("state", json!("active")),
        ("createdAt", json!(1700000000000i64)),
        ("updatedAt", json!(1700000000000i64)),
        ("lastFiredAt", Value::Null),
        ("fireCount", json!(0)),
        ("outdated", json!(false)),
        ("reason", Value::Null),
        ("source", Value::Null),
    ] {
        obj.insert(k.into(), v);
    }
    let mut sent = SentAlertCreate::new(review.clone());
    state
        .apply(frame(&json!({"type":"alert","value":rec}).to_string()))
        .unwrap();
    assert_eq!(sent.reconcile(&state), CreateOutcome::WaitingHttp);
    assert!(!review.matches_current(&state, doc));
    assert!(AlertCreate::review(&state, doc, &input).is_none());
    assert!(sent.acknowledge(&review, Err("lost body"), Some(200)));
    assert_eq!(sent.reconcile(&state), CreateOutcome::Unknown(Some(1)));
    let mut other = rec.clone();
    other["id"] = json!("al-other-independent");
    state
        .apply(frame(&json!({"type":"alert","value":other}).to_string()))
        .unwrap();
    assert_eq!(sent.reconcile(&state), CreateOutcome::Unknown(Some(2)));
    assert!(!sent.reconcile(&state).terminal());
    let mut accepted = SentAlertCreate::new(review.clone());
    assert!(accepted.acknowledge(&review, Ok(&rec), Some(200)));
    assert_eq!(
        accepted.reconcile(&state),
        CreateOutcome::Confirmed("al-create-test".into())
    );
    rec["revision"] = json!(2);
    state
        .apply(frame(&json!({"type":"alert","value":rec}).to_string()))
        .unwrap();
    assert_eq!(
        accepted.reconcile(&state),
        CreateOutcome::RecordDiffers("al-create-test".into())
    );
    state.reset();
    assert!(!review.matches_current(&state, doc));
    assert!(matches!(
        accepted.reconcile(&state),
        CreateOutcome::AwaitingRecord(_)
    ));
}
