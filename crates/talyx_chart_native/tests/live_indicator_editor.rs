//! Actual original disposable Host + Chart worker; no actual user data.
use serde_json::json;
use std::{
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    controls::{Action, Controls, Response},
    feed::Feed,
    indicator_editor::{Catalog, Outcome, Review, Sent, SettingsDraft},
    transport::{Event, Source, Worker, chart_url, spawn},
    wire::Message,
};
fn read_until(w: &Worker, f: &mut Feed, ready: impl Fn(&Feed) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready(f) {
        match w
            .rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .expect("actual chart stream timeout")
        {
            Event::Data(m) => {
                if let Message::Frame(frame) = *m {
                    f.apply(frame).unwrap();
                } else {
                    panic!("wrong stream")
                }
            }
            Event::Error(e) => panic!("stream error: {e}"),
            Event::Finished => panic!("stream ended"),
            _ => {}
        }
    }
}
fn reply(c: &mut Controls) -> Response {
    let end = Instant::now() + Duration::from_secs(65);
    loop {
        if let Some(r) = c.poll() {
            return r;
        }
        assert!(Instant::now() < end, "actual original Host timeout");
        thread::sleep(Duration::from_millis(10));
    }
}
#[test]
#[ignore = "Original disposable Host fixture via verify_live_indicator_editor.py"]
fn original_catalog_indicator_add_and_settings() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").as_deref(),
        Ok("yes")
    );
    let get = |key| std::env::var(key).unwrap();
    let origin = get("TALYX_NATIVE_TEST_ORIGIN");
    let workspace = get("TALYX_NATIVE_TEST_WORKSPACE");
    let chart = get("TALYX_NATIVE_TEST_CHART");
    let session = get("TALYX_WINDOW_SESSION");
    let w = spawn(Source::Live(
        chart_url(&origin, &workspace, &chart, &session).unwrap(),
    ));
    let mut feed = Feed::default();
    read_until(&w, &mut feed, |f| {
        f.revision == Some(1) && f.presentation_current() && f.complete_window()
    });
    let mut c = Controls::new(&origin, &workspace, &chart, &session).unwrap();
    assert!(c.send(Action::ReadIndicatorCatalog(1)));
    let response = reply(&mut c);
    assert_eq!(response.http_status, Some(200));
    let catalog = Catalog::parse(&response.result.unwrap()).unwrap();
    let entry = catalog
        .entries
        .iter()
        .find(|e| e.id == "sma" && e.source == "builtin")
        .expect("original SMA catalog");
    println!(
        "Actual catalog {} definitions, SMA inputs: {:?}",
        catalog.entries.len(),
        entry.inputs
    );
    let review = Review::add(&feed, entry).unwrap();
    let instance = review.request()["commands"][0]["value"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(c.send(Action::CommitIndicator(review.clone())));
    let mut sent = Sent::new(review);
    let r = reply(&mut c);
    println!("Actual add receipt status {:?}", r.http_status);
    assert_eq!(r.http_status, Some(200));
    sent.acknowledge(&r);
    read_until(&w, &mut feed, |f| {
        f.revision == Some(2) && f.presentation_current() && f.complete_window()
    });
    assert_eq!(sent.observe(&feed), Outcome::Confirmed);
    read_until(&w, &mut feed, |f| {
        f.indicators.get(&instance).is_some_and(|d| {
            !d.meta.is_empty() && d.rows.plots.values().any(|rows| !rows.is_empty())
        }) || f.indicator_errors.contains_key(&instance)
    });
    assert!(
        !feed.indicator_errors.contains_key(&instance),
        "original indicator error: {:?}",
        feed.indicator_errors
    );
    let record = feed
        .document
        .as_ref()
        .unwrap()
        .indicators
        .iter()
        .find(|r| r["id"] == instance)
        .unwrap();
    let mut draft = SettingsDraft::from_record(record).unwrap();
    let length = entry
        .inputs
        .iter()
        .find(|i| i.kind == "int" && i.id.to_lowercase().contains("length"))
        .or_else(|| entry.inputs.iter().find(|i| i.kind == "int"))
        .expect("integer input");
    let n = length.default.as_i64().unwrap() + 1;
    assert!(length.valid(&json!(n)));
    draft.params.insert(length.id.clone(), json!(n));
    let meta = feed
        .indicators
        .get(&instance)
        .unwrap()
        .meta
        .iter()
        .find(|m| m["kind"] == "plot" && m["display"] != "none")
        .expect("original plot meta");
    let plot = meta["id"].as_str().unwrap().to_owned();
    draft.styles.insert(
        plot.clone(),
        json!({"visible":true,"color":"#FF8800FF","lineWidth":2,"lineStyle":"dashed"}),
    );
    let review = Review::settings(&feed, entry, &draft).unwrap();
    let mut sent = Sent::new(review.clone());
    assert!(c.send(Action::CommitIndicator(review)));
    read_until(&w, &mut feed, |f| {
        f.revision == Some(3) && f.presentation_current() && f.complete_window()
    });
    assert_eq!(sent.observe(&feed), Outcome::Waiting);
    let r = reply(&mut c);
    assert_eq!(r.http_status, Some(200));
    sent.acknowledge(&r);
    assert_eq!(sent.observe(&feed), Outcome::Confirmed);
    let actual = feed
        .document
        .as_ref()
        .unwrap()
        .indicators
        .iter()
        .find(|r| r["id"] == instance)
        .unwrap();
    assert_eq!(actual["params"][&length.id], n);
    assert_eq!(actual["styles"][&plot]["lineWidth"], 2);
    read_until(&w, &mut feed, |f| {
        f.indicators
            .get(&instance)
            .is_some_and(|d| d.rows.plots.values().any(|rows| !rows.is_empty()))
            || f.indicator_errors.contains_key(&instance)
    });
    assert!(
        !feed.indicator_errors.contains_key(&instance),
        "updated original Pine output failed: {:?}",
        feed.indicator_errors
    );
    println!(
        "PASS original catalog, revision 2 added {}, real output, revision 3 exact original settings {}",
        instance, plot
    );
}
