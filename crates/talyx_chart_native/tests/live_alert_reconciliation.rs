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
        AlertPriceUpdate, AlertReconciliation as R, SentAlertUpdate, WorkspaceAlerts,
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
    let update = AlertPriceUpdate::review(
        &state,
        doc,
        &alert_id,
        price,
        chrono::Utc::now().timestamp_millis(),
    )
    .expect("actual review eligible");
    assert_eq!(update.revision(), 1);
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
    let action = Action::UpdateAlertPrice(update.clone());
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
        2
    );
    // Leave enough time for an accidental automatic resend to be observed by
    // the real Host fixture; no second user action is invoked.
    thread::sleep(Duration::from_millis(250));
    assert!(controls.poll().is_none());
    println!(
        "native case {mode}: closed bars {}, rev1→2, {expected:?}, one action, no fired events",
        f.closed().len()
    );
}
