use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};
use talyx_chart_native::controls::{Action, Controls};

#[test]
fn fixed_private_http_backfill_route_and_one_inflight() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut tcp);
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 {
                break;
            }
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line);
        }
        assert!(headers.starts_with("POST /m/chart/charts/backfill HTTP/1.1\r\n"));
        let headers = headers.to_lowercase();
        assert!(headers.contains("x-talyx-workspace: ws-1"));
        assert!(headers.contains("x-talyx-session: session-1"));
        let len = headers
            .lines()
            .find_map(|line| {
                line.strip_prefix("content-length: ")
                    .and_then(|s| s.trim().parse::<usize>().ok())
            })
            .unwrap();
        let mut payload = vec![0; len];
        reader.read_exact(&mut payload).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&payload).unwrap(),
            serde_json::json!({"chartId":"chart-1","bars":500,"direction":"backward"})
        );
        let body = r#"{"loaded":500,"reachedStart":false,"hasMoreAfter":true}"#;
        write!(tcp,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
    });
    let mut client =
        Controls::new(&format!("http://{addr}"), "ws-1", "chart-1", "session-1").unwrap();
    assert!(client.send(Action::Older { bars: 500 }));
    assert!(!client.send(Action::ReplayStep { bars: 1 }));
    let timeout = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(r) = client.poll() {
            assert_eq!(r.action, Action::Older { bars: 500 });
            assert_eq!(r.result.unwrap()["loaded"], 500);
            break;
        }
        assert!(std::time::Instant::now() < timeout);
        thread::sleep(Duration::from_millis(5));
    }
    server.join().unwrap();
    assert!(!client.pending);
}
#[test]
fn reject_non_loopback_and_no_redirect() {
    assert!(Controls::new("http://example.com", "w", "c", "s").is_err());
    assert!(Controls::new("http://127.0.0.1:80/path", "w", "c", "s").is_err());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let target = other.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let mut buffer = [0; 1024];
        let _ = tcp.read(&mut buffer);
        write!(tcp,"HTTP/1.1 302 Found\r\nLocation: http://{target}/leak\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let mut client =
        Controls::new(&format!("http://{addr}"), "w", "c", "sensitive-session").unwrap();
    assert!(client.send(Action::JumpLatest));
    let timeout = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(r) = client.poll() {
            assert!(r.result.is_err());
            break;
        }
        assert!(std::time::Instant::now() < timeout);
        thread::sleep(Duration::from_millis(5));
    }
    server.join().unwrap();
    assert!(other.accept().is_err());
}

#[test]
fn add_drawing_posts_one_revision_guarded_append_and_conflict_never_retries() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let record: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/native_drawing.json")).unwrap();
    let expected = record.clone();
    let server = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut tcp);
        let mut heads = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            heads.push_str(&line);
        }
        assert!(heads.starts_with("POST /m/chart/charts/commit HTTP/1.1\r\n"));
        let len = heads
            .to_lowercase()
            .lines()
            .find_map(|line| {
                line.strip_prefix("content-length: ")
                    .and_then(|s| s.trim().parse::<usize>().ok())
            })
            .unwrap();
        let mut payload = vec![0; len];
        reader.read_exact(&mut payload).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&payload).unwrap(),
            serde_json::json!({"chartId":"chart-1","baseRevision":42,"commands":[{"type":"drawing.add","value":expected}],"syncChartIds":[]})
        );
        let body = r#"{"error":"conflict","revision":43}"#;
        write!(tcp,"HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        listener.set_nonblocking(true).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(listener.accept().is_err()); // no retries
    });
    let mut client = Controls::new(&format!("http://{addr}"), "w", "chart-1", "s").unwrap();
    assert!(client.send(Action::AddDrawing {
        base_revision: 42,
        record: record.clone()
    }));
    assert!(!client.send(Action::AddDrawing {
        base_revision: 42,
        record
    }));
    let timeout = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(r) = client.poll() {
            assert!(r.result.unwrap_err().contains("409"));
            break;
        }
        assert!(std::time::Instant::now() < timeout);
        thread::sleep(Duration::from_millis(5));
    }
    server.join().unwrap();
}

#[test]
fn stored_edits_are_single_anchor_patch_and_delete_with_no_retry() {
    use serde_json::json;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let points = json!([{"time":60002,"price":10.25},{"time":120030,"price":13.0}]);
    let expect_points = points.clone();
    let server = thread::spawn(move || {
        for (revision, command, status) in [
            (
                42,
                json!({"type":"drawing.update","id":"edit","patch":{"points":expect_points}}),
                "200 OK",
            ),
            (
                43,
                json!({"type":"drawing.delete","id":"edit"}),
                "409 Conflict",
            ),
        ] {
            let (mut tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut reader = BufReader::new(&mut tcp);
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with("POST /m/chart/charts/commit HTTP/1.1\r\n"));
            let len = headers
                .to_lowercase()
                .lines()
                .find_map(|l| {
                    l.strip_prefix("content-length: ")
                        .and_then(|s| s.trim().parse::<usize>().ok())
                })
                .unwrap();
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                json!({"chartId":"chart-1","baseRevision":revision,"commands":[command],"syncChartIds":[]})
            );
            write!(tcp,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
        }
        listener.set_nonblocking(true).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(listener.accept().is_err());
    });
    let mut client = Controls::new(&format!("http://{addr}"), "w", "chart-1", "s").unwrap();
    for (action, ok) in [
        (
            Action::UpdateDrawingAnchors {
                base_revision: 42,
                id: "edit".into(),
                points,
            },
            true,
        ),
        (
            Action::DeleteDrawing {
                base_revision: 43,
                id: "edit".into(),
            },
            false,
        ),
    ] {
        assert!(client.send(action.clone()));
        assert!(!client.send(action));
        let until = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(r) = client.poll() {
                assert_eq!(r.result.is_ok(), ok);
                break;
            }
            assert!(std::time::Instant::now() < until);
            thread::sleep(Duration::from_millis(5));
        }
    }
    server.join().unwrap();
}

#[test]
fn alert_price_is_one_fixed_scoped_full_spec_post_no_retry_on_conflict() {
    use serde_json::{Value, json};
    use talyx_chart_native::{
        wire::{self, Message},
        workspace_alerts::{AlertPriceUpdate, WorkspaceAlerts},
    };
    let row = include_str!("fixtures/workspace_alerts_golden.ndjson")
        .lines()
        .next()
        .unwrap();
    let raw: Value = serde_json::from_str(row).unwrap();
    let id = raw["alerts"][2]["id"].as_str().unwrap();
    let mut state = WorkspaceAlerts::default();
    let Message::Workspace(frame) = wire::parse_workspace(row.as_bytes()).unwrap() else {
        panic!("workspace")
    };
    state.apply(frame).unwrap();
    let chart = include_str!("fixtures/alert_chart_fixture.ndjson")
        .lines()
        .next()
        .unwrap();
    // The first actual chart document is serialized directly into the wire record.
    let chart_raw: Value = serde_json::from_str(chart).unwrap();
    let doc = serde_json::from_value(chart_raw["document"].clone()).unwrap();
    let update = AlertPriceUpdate::review(&state, &doc, id, 117.5, 1700000000000).unwrap();
    let body = update.request();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut tcp);
        let mut heads = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            heads.push_str(&line);
        }
        assert!(heads.starts_with("POST /m/chart/alerts/update HTTP/1.1\r\n"));
        let heads = heads.to_lowercase();
        assert!(heads.contains("x-talyx-workspace: ws-1"));
        assert!(heads.contains("x-talyx-session: session-1"));
        let len = heads
            .lines()
            .find_map(|l| {
                l.strip_prefix("content-length: ")
                    .and_then(|n| n.trim().parse::<usize>().ok())
            })
            .unwrap();
        let mut actual = vec![0; len];
        reader.read_exact(&mut actual).unwrap();
        let actual: Value = serde_json::from_slice(&actual).unwrap();
        assert_eq!(actual, body);
        assert_eq!(actual["spec"]["channels"]["toast"], json!(false));
        write!(tcp,"HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
        listener.set_nonblocking(true).unwrap();
        thread::sleep(Duration::from_millis(150));
        assert!(listener.accept().is_err());
    });
    let mut controls =
        Controls::new(&format!("http://{addr}"), "ws-1", "chart-1", "session-1").unwrap();
    assert!(controls.send(Action::UpdateAlertPrice(update.clone())));
    assert!(!controls.send(Action::UpdateAlertPrice(update)));
    let until = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(response) = controls.poll() {
            assert!(response.result.unwrap_err().contains("409"));
            break;
        }
        assert!(std::time::Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    server.join().unwrap();
}
