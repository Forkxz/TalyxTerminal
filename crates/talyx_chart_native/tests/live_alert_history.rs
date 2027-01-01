//! Original Host / Chart worker / Store acceptance, seeded with synthetic
//! historical records by verify_live_alert_history.py. No notification or
//! production writes. Exact native fixed private route responses.
use serde_json::Value;
use std::{
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    alert_history::AlertHistory,
    controls::{Action, Controls},
    transport::{Event, Source, spawn, workspace_url},
    wire::Message,
    workspace_alerts::WorkspaceAlerts,
};
#[test]
#[ignore = "Actual disposable Host and Store only; launch Python harness"]
fn actual_original_host_alert_history_pages_and_workspace_scope() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").as_deref(),
        Ok("yes")
    );
    let env = |name| std::env::var(name).expect(name);
    let origin = env("TALYX_NATIVE_TEST_ORIGIN");
    let workspace = env("TALYX_NATIVE_TEST_WORKSPACE");
    let chart = env("TALYX_NATIVE_TEST_CHART");
    let session = env("TALYX_WINDOW_SESSION");
    let oracle: Value =
        serde_json::from_slice(&std::fs::read(env("TALYX_NATIVE_TEST_LOG_ORACLE")).unwrap())
            .unwrap();
    let worker = spawn(Source::WorkspaceLive(
        workspace_url(&origin, &workspace, &session).unwrap(),
    ));
    let mut state = WorkspaceAlerts::default();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !state.ready {
        match worker
            .rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("workspace stream")
        {
            Event::Data(message) => match *message {
                Message::Workspace(frame) => {
                    state.apply(frame).unwrap();
                }
                _ => panic!("not workspace"),
            },
            Event::Error(e) => panic!("{e}"),
            Event::Finished => panic!("workspace ended"),
            _ => {}
        }
    }
    let foreign = oracle["foreign"].as_str().unwrap();
    assert!(!state.alerts.iter().any(|a| a.id == foreign));
    assert!(
        state.fired.is_empty(),
        "durable prior events must not be mistaken for live notification"
    );
    let mut controls = Controls::new(&origin, &workspace, &chart, &session).unwrap();
    let mut history = AlertHistory::new(3).unwrap();
    history.bind(Some(state.epoch));
    for expectation in oracle["queries"].as_array().unwrap() {
        let filter = expectation["filter"].as_str().map(str::to_owned);
        assert!(history.select(filter));
        let older = expectation["older"].as_bool().unwrap();
        let query = history.begin(older).unwrap();
        assert_eq!(query.before(), expectation["before"].as_i64());
        assert_eq!(query.limit(), 3);
        assert!(controls.send(Action::ReadAlertLog(query.clone())));
        let deadline = Instant::now() + Duration::from_secs(30);
        let reply = loop {
            if let Some(reply) = controls.poll() {
                break reply;
            }
            assert!(
                Instant::now() < deadline,
                "actual original Host read timeout"
            );
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(reply.action, Action::ReadAlertLog(query.clone()));
        assert_eq!(reply.http_status, Some(200));
        let raw = reply.result.unwrap();
        assert_eq!(raw, expectation["page"], "exact original private page");
        assert!(history.receive(&query, Ok(&raw)));
        let ids: Vec<_> = history.events().iter().map(|v| v.id.as_str()).collect();
        let expected: Vec<_> = expectation["accumulated"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(ids, expected);
        assert_eq!(history.has_older(), expectation["page"]["next"].is_number());
        assert!(
            !history
                .events()
                .iter()
                .any(|e| e.alert_id == foreign || e.id == "fixture-history-cleared")
        );
    }
    assert!(
        history.events().is_empty(),
        "foreign alert query scoped to local workspace"
    );
    assert!(
        state.fired.is_empty(),
        "history read must not synthesize a stream event"
    );
    println!(
        "PASS real native alert history route, scoped pages, original cursor, no stream firing"
    );
}
