//! Opt-in real Host, actual Chart worker and native transport acceptance.
//! Launched only by verify_live_alert_reconciliation.py with an isolated
//! synthetic profile. The fixture injects a fault at HTTP delivery, not at
//! the real Chart transaction, and reads the persisted SQLite record.
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    controls::{Action, Controls, Response},
    feed::Feed,
    transport::{Event, Source, Worker, chart_url, spawn, workspace_url},
    wire::Message,
    workspace_alerts::{
        AlertCreate, AlertMutation, AlertPriceUpdate, AlertReconciliation as R, AlertStateUpdate,
        CreateOutcome, NewPriceAlert, SentAlertCreate, SentAlertUpdate, WorkspaceAlerts,
    },
};

fn event(worker: &Worker, deadline: Instant) -> Event {
    worker
        .rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .expect("actual stream timeout")
}
fn chart(worker: &Worker) -> Feed {
    let mut f = Feed::default();
    let end = Instant::now() + Duration::from_secs(20);
    while !f.loaded || f.document.is_none() || f.closed().is_empty() {
        match event(worker, end) {
            Event::Data(msg) => {
                if let Message::Frame(frame) = *msg {
                    f.apply(frame).unwrap();
                } else {
                    panic!("wrong chart message");
                }
            }
            Event::Error(e) => panic!("chart stream: {e}"),
            Event::Finished => panic!("chart stream finished"),
            _ => {}
        }
    }
    f
}
fn read_workspace(
    worker: &Worker,
    state: &mut WorkspaceAlerts,
    until: impl Fn(&WorkspaceAlerts) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    while !until(state) {
        match event(worker, end) {
            Event::Data(msg) => {
                if let Message::Workspace(frame) = *msg {
                    state.apply(frame).unwrap();
                } else {
                    panic!("wrong workspace message");
                }
            }
            Event::Connecting | Event::Disconnected => state.reset(),
            Event::Error(e) => panic!("workspace stream: {e}"),
            Event::Finished => panic!("workspace stream finished"),
            Event::Connected => {}
        }
    }
}
fn response(controls: &mut Controls) -> Response {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        if let Some(r) = controls.poll() {
            return r;
        }
        assert!(Instant::now() < end, "actual Host response timeout");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "Disposable real Host only; run Python harness"]
fn actual_host_alert_ack_loss_and_snapshot_reconciliation() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").as_deref(),
        Ok("yes")
    );
    let origin = std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap();
    let workspace = std::env::var("TALYX_NATIVE_TEST_WORKSPACE").unwrap();
    let chart_id = std::env::var("TALYX_NATIVE_TEST_CHART").unwrap();
    let session = std::env::var("TALYX_WINDOW_SESSION").unwrap();
    let alert_id = std::env::var("TALYX_NATIVE_TEST_ALERT").unwrap();
    let foreign = std::env::var("TALYX_NATIVE_TEST_FOREIGN_ALERT").unwrap();
    let mode = std::env::var("TALYX_NATIVE_TEST_FAULT").unwrap();
    let gate = PathBuf::from(std::env::var_os("TALYX_NATIVE_TEST_GATE").unwrap());
    assert!(matches!(
        mode.as_str(),
        "http_first" | "stream_first" | "ack_loss" | "stream_loss" | "both_loss"
    ));
    let price = 987654.25;
    let cw = spawn(Source::Live(
        chart_url(&origin, &workspace, &chart_id, &session).unwrap(),
    ));
    let f = chart(&cw);
    let doc = f.document.as_ref().unwrap();
    assert_eq!(doc.id, chart_id);
    let wurl = workspace_url(&origin, &workspace, &session).unwrap();
    let mut ws = Some(spawn(Source::WorkspaceLive(wurl.clone())));
    let mut state = WorkspaceAlerts::default();
    read_workspace(ws.as_ref().unwrap(), &mut state, |s| {
        s.ready && s.alerts.iter().any(|a| a.id == alert_id)
    });
    assert!(!state.alerts.iter().any(|a| a.id == foreign));
    assert!(state.fired.is_empty());
    if let Ok(name) = std::env::var("TALYX_NATIVE_TEST_CREATE") {
        let review = AlertCreate::review(
            &state,
            doc,
            &NewPriceAlert {
                threshold: 987654.25,
                op: "greater".into(),
                frequency: "once".into(),
                name,
                message: "Synthetic isolated create".into(),
                toast: false,
            },
        )
        .expect("actual create scope");
        assert!(review.matches_current(&state, doc));
        assert!(review.candidates(&state).is_empty());
        let initial_epoch = state.epoch;
        let stream_loss = matches!(mode.as_str(), "stream_loss" | "both_loss");
        let ack_loss = matches!(mode.as_str(), "ack_loss" | "both_loss");
        let count = if std::env::var("TALYX_NATIVE_TEST_COMPETE").as_deref() == Ok("yes") {
            2
        } else {
            1
        };
        let mut sent = SentAlertCreate::new(review.clone());
        if stream_loss {
            drop(ws.take());
            state.reset();
        }
        let mut controls = Controls::new(&origin, &workspace, &chart_id, &session).unwrap();
        let action = Action::CreateAlert(review.clone());
        assert!(controls.send(action.clone()));
        assert!(!controls.send(action.clone()));
        assert_eq!(sent.reconcile(&state), CreateOutcome::WaitingHttp);
        if mode == "stream_first" {
            read_workspace(ws.as_ref().unwrap(), &mut state, |s| {
                review.candidates(s).len() == 1
            });
            assert_eq!(sent.reconcile(&state), CreateOutcome::WaitingHttp);
            assert!(controls.poll().is_none());
            std::fs::write(&gate, b"observed stream before HTTP").unwrap();
        }
        let resp = response(&mut controls);
        assert_eq!(resp.action, action);
        let id = if ack_loss {
            assert!(resp.result.is_err());
            None
        } else {
            assert_eq!(resp.http_status, Some(200));
            Some(
                resp.result.as_ref().unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            )
        };
        assert!(sent.acknowledge(
            &review,
            resp.result.as_ref().map_err(String::as_str),
            resp.http_status
        ));
        assert!(!controls.pending);
        if stream_loss {
            ws = Some(spawn(Source::WorkspaceLive(wurl)));
        }
        read_workspace(ws.as_ref().unwrap(), &mut state, |s| {
            review.candidates(s).len() == count
        });
        if stream_loss {
            assert_ne!(state.epoch, initial_epoch);
        }
        assert!(state.fired.is_empty() && !state.alerts.iter().any(|a| a.id == foreign));
        let expected = id
            .map(CreateOutcome::Confirmed)
            .unwrap_or(CreateOutcome::Unknown(Some(count)));
        assert_eq!(sent.reconcile(&state), expected);
        assert!(!review.matches_current(&state, doc));
        std::thread::sleep(Duration::from_millis(250));
        assert!(controls.poll().is_none());
        println!(
            "native create {mode}: {expected:?}, {count} new candidate(s), one action, no fires"
        );
        return;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let transition = std::env::var("TALYX_NATIVE_TEST_STATE").ok();
    let revision = if transition.as_deref() == Some("active") {
        2
    } else {
        1
    };
    let update = match transition.as_deref() {
        Some(desired @ ("paused" | "active")) => {
            let update = AlertStateUpdate::review(&state, doc, &alert_id, now)
                .expect("actual state review eligible");
            assert_eq!(update.desired().as_str(), desired);
            AlertMutation::State(update)
        }
        None => AlertMutation::Price(
            AlertPriceUpdate::review(&state, doc, &alert_id, price, now)
                .expect("actual price review eligible"),
        ),
        _ => panic!("unexpected transition"),
    };
    assert_eq!(update.revision(), revision);
    let mut sent = SentAlertUpdate::new(update.clone());
    let initial_epoch = state.epoch;
    let before = state.clone();
    let stream_loss = matches!(mode.as_str(), "stream_loss" | "both_loss");
    let ack_loss = matches!(mode.as_str(), "ack_loss" | "both_loss");
    if stream_loss {
        drop(ws.take());
        state.reset();
    }

    let mut controls = Controls::new(&origin, &workspace, &chart_id, &session).unwrap();
    let action = match &update {
        AlertMutation::Price(u) => Action::UpdateAlertPrice(u.clone()),
        AlertMutation::State(u) => Action::SetAlertState(u.clone()),
    };
    assert!(controls.send(action.clone()));
    assert!(!controls.send(action.clone())); // no concurrent duplicate
    assert_eq!(sent.reconcile(&state), R::WaitingHttp);
    if mode == "stream_first" {
        read_workspace(ws.as_ref().unwrap(), &mut state, |s| {
            update.confirmed_on_stream(s)
        });
        assert_eq!(sent.reconcile(&state), R::WaitingHttp);
        assert!(controls.poll().is_none()); // real Host response is held after commit
        std::fs::write(&gate, b"native observed matching delta").unwrap();
    }
    let r = response(&mut controls);
    assert_eq!(r.action, action);
    if ack_loss {
        assert!(r.result.is_err(), "fault must lose HTTP response");
    } else {
        assert_eq!(r.http_status, Some(200));
        assert!(update.matches_response(r.result.as_ref().unwrap().clone()));
    }
    assert!(sent.acknowledge(
        &update,
        r.result.as_ref().map_err(String::as_str),
        r.http_status
    ));
    assert!(!controls.pending);
    if mode != "stream_first" {
        assert_eq!(
            sent.reconcile(&state),
            if ack_loss {
                R::OutcomeUnknown
            } else {
                R::AwaitingAuthoritative
            }
        );
        if !stream_loss {
            assert_eq!(state, before);
        }
    }
    if stream_loss {
        ws = Some(spawn(Source::WorkspaceLive(wurl)));
    }
    read_workspace(ws.as_ref().unwrap(), &mut state, |s| {
        s.ready && s.alerts.iter().any(|a| update.matches_record(a))
    });
    if stream_loss {
        assert!(state.epoch != initial_epoch);
    }
    assert!(!state.alerts.iter().any(|a| a.id == foreign));
    assert!(state.fired.is_empty());
    let expected = if ack_loss {
        R::DesiredStateObserved
    } else {
        R::Confirmed
    };
    assert_eq!(sent.reconcile(&state), expected);
    assert_eq!(
        state
            .alerts
            .iter()
            .find(|a| a.id == alert_id)
            .unwrap()
            .revision,
        revision + 1
    );
    // Leave enough time for an accidental automatic resend to be observed by
    // the real Host fixture; no second user action is invoked.
    thread::sleep(Duration::from_millis(250));
    assert!(controls.poll().is_none());
    println!(
        "native case {mode} {transition:?}: closed bars {}, rev{revision}→{}, {expected:?}, one action, no fired events",
        f.closed().len(),
        revision + 1
    );
}
