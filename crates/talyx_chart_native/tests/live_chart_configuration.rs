//! Original disposable Host + Chart, fresh synthetic Market fixture with
//! correctly dimensioned minute and five-minute source bars.
use egui_charts::{
    ChartType,
    model::{SeriesScale, Timeframe},
    scales::PriceScaleMode,
    widget::SeriesId,
};
use std::{
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    chart_configuration::{Change, Outcome, Review, Sent, display_precision},
    controls::{Action, Controls, Response},
    feed::Feed,
    scene::{ChartScene, FeedBatch},
    transport::{Event, Source, Worker, chart_url, spawn},
    wire::Message,
};
fn read_until(w: &Worker, f: &mut Feed, s: &mut ChartScene, ready: impl Fn(&Feed) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready(f) {
        match w
            .rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .expect("actual original chart stream timeout")
        {
            Event::Data(m) => {
                if let Message::Frame(frame) = *m {
                    let mut batch = FeedBatch::new(f);
                    batch.apply(f, frame).unwrap();
                    s.sync_batch(f, batch);
                    eprintln!(
                        "fixture frame: revision={:?} loaded={} presentation={} rows={} expected={} partial={} status={:?} problem={:?}",
                        f.revision,
                        f.loaded,
                        f.presentation_current(),
                        f.closed().len(),
                        f.expected_rows,
                        f.partial,
                        f.status,
                        f.problem
                    );
                    if !f.loaded {
                        assert!(
                            s.main_series_matches_feed(f),
                            "retired canonical rows must be withheld"
                        );
                    }
                } else {
                    panic!("wrong Chart stream")
                }
            }
            Event::Error(e) => panic!("original chart stream: {e}"),
            Event::Finished => panic!("original chart stream ended"),
            _ => {}
        }
    }
}
fn original_volume(w: &Worker, f: &mut Feed, s: &mut ChartScene) {
    read_until(w, f, s, |f| {
        f.problem.is_some()
            || f.indicator_errors.contains_key("volume")
            || (f.status.as_deref() == Some("live")
                && f.indicators.get("volume").is_some_and(|d| {
                    !d.meta.is_empty()
                        && d.rows.plots.values().any(|rows| {
                            f.closed()
                                .iter()
                                .all(|bar| rows.get(&bar.time).copied().flatten() == bar.volume)
                        })
                }))
    });
    assert!(
        f.problem.is_none() && !f.indicator_errors.contains_key("volume"),
        "original Pine Volume unavailable: {:?} {:?}",
        f.problem,
        f.indicator_errors
    );
    assert_eq!(f.status.as_deref(), Some("live"));
    println!(
        "Original Pine Volume aligns with {} canonical rows at {}",
        f.closed().len(),
        f.document.as_ref().unwrap().timeframe()
    );
}
fn reply(c: &mut Controls) -> Response {
    let until = Instant::now() + Duration::from_secs(65);
    loop {
        if let Some(r) = c.poll() {
            return r;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    }
}
fn commit(
    w: &Worker,
    c: &mut Controls,
    f: &mut Feed,
    s: &mut ChartScene,
    change: Change,
    stream_first: bool,
) {
    let rev = f.revision.unwrap() + 1;
    eprintln!("fixture command {change:?}, expected revision {rev}");
    let review = Review::new(f, change).unwrap();
    assert!(review.current(f));
    let mut sent = Sent::new(review.clone());
    assert!(c.send(Action::CommitChartConfiguration(review)));
    if stream_first {
        read_until(w, f, s, |f| {
            f.revision == Some(rev) && f.presentation_current() && f.complete_window()
        });
        assert_eq!(sent.observe(f), Outcome::Waiting);
    }
    let response = reply(c);
    assert_eq!(response.http_status, Some(200), "{:?}", response.result);
    sent.acknowledge(&response);
    read_until(w, f, s, |f| {
        f.revision == Some(rev) && f.presentation_current() && f.complete_window()
    });
    assert_eq!(sent.observe(f), Outcome::Confirmed);
    assert!(s.main_series_matches_feed(f));
}
#[test]
#[ignore = "Run original isolated Host fixture only"]
fn original_persisted_toolbar_type_timeframe_and_scales() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").as_deref(),
        Ok("yes")
    );
    let get = |k| std::env::var(k).unwrap();
    let origin = get("TALYX_NATIVE_TEST_ORIGIN");
    let workspace = get("TALYX_NATIVE_TEST_WORKSPACE");
    let chart = get("TALYX_NATIVE_TEST_CHART");
    let session = get("TALYX_WINDOW_SESSION");
    eprintln!("fixture initial original stream");
    let w = spawn(Source::Live(
        chart_url(&origin, &workspace, &chart, &session).unwrap(),
    ));
    let mut f = Feed::default();
    let mut s = ChartScene::new();
    read_until(&w, &mut f, &mut s, |f| {
        f.revision == Some(1) && f.presentation_current() && f.complete_window()
    });
    original_volume(&w, &mut f, &mut s);
    assert_eq!(s.chart.chart_type(), ChartType::Candles);
    assert_eq!(f.document.as_ref().unwrap().timeframe(), "1m");
    let old = f.document.as_ref().unwrap().series["seriesId"].clone();
    let mut c = Controls::new(&origin, &workspace, &chart, &session).unwrap();
    commit(
        &w,
        &mut c,
        &mut f,
        &mut s,
        Change::ChartType("line".into()),
        false,
    );
    assert_eq!(s.chart.chart_type(), ChartType::Line);
    commit(
        &w,
        &mut c,
        &mut f,
        &mut s,
        Change::Timeframe("5m".into()),
        true,
    );
    original_volume(&w, &mut f, &mut s);
    let doc = f.document.as_ref().unwrap();
    assert_eq!(doc.timeframe(), "5m");
    assert_ne!(doc.series["seriesId"], old);
    assert_eq!(s.chart.timeframe(), Some(Timeframe::Min5));
    assert!(
        f.closed().len() > 2
            && f.closed()
                .windows(2)
                .all(|p| p[1].time - p[0].time == 300_000)
    );
    assert!(f.closed().iter().all(|b| b.close_time - b.time == 300_000));
    println!(
        "Original timeframe changed to actual {} / {} canonical five-minute bars",
        doc.series["seriesId"],
        f.closed().len()
    );
    commit(
        &w,
        &mut c,
        &mut f,
        &mut s,
        Change::ScaleMode("log".into()),
        false,
    );
    assert_eq!(
        s.chart
            .series_price_scale(SeriesId::MAIN)
            .unwrap()
            .options()
            .mode,
        PriceScaleMode::Logarithmic
    );
    commit(&w, &mut c, &mut f, &mut s, Change::Invert(true), true);
    assert!(
        s.chart
            .series_price_scale(SeriesId::MAIN)
            .unwrap()
            .options()
            .invert_scale
    );
    commit(
        &w,
        &mut c,
        &mut f,
        &mut s,
        Change::Side("left".into()),
        false,
    );
    assert_eq!(
        s.chart.series_scale(SeriesId::MAIN),
        Some(SeriesScale::Left)
    );
    commit(&w, &mut c, &mut f, &mut s, Change::Precision(Some(3)), true);
    assert_eq!(display_precision(f.document.as_ref().unwrap()), Some(3));
    assert!(f.problem.is_none() && !f.indicator_errors.contains_key("volume"));
    println!(
        "PASS exact original revision {} type, new backend series and canonical bars, log/invert/side/precision",
        f.revision.unwrap()
    );
}
