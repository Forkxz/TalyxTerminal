//! Two render-only consumers share the exact scene implementation. Real
//! backend/worker fixtures exercise presentation wiring, not a live Shell
//! session (that has independent integration coverage).
use eframe::egui;
use egui_charts::{ChartType, model::Timeframe, theme::Theme, widget::SeriesId};
use serde_json::{Value, json};
use talyx_chart_native::{
    feed::Feed,
    footprint_view::{FootprintCache, parse_fixture},
    scene::{ChartScene, FeedBatch, SceneUpdate, timeframe},
    wire::{self, Frame, Message},
    workspace_alerts::WorkspaceAlerts,
};
const PINE: &str = include_str!("fixtures/pine_text_golden.ndjson");
const KAGI: &str = include_str!("fixtures/kagi_projected_fixture.ndjson");
const FP: &str = include_str!("fixtures/footprint_chart_fixture.ndjson");
const MARKET: &str = include_str!("fixtures/footprint_market_golden.ndjson");
const ALERT: &str = include_str!("fixtures/alert_chart_fixture.ndjson");
fn frame(line: &str) -> Frame {
    let Message::Frame(f) = wire::parse(line.as_bytes()).unwrap() else {
        panic!("not chart frame")
    };
    f
}
fn apply(f: &mut Feed, scene: &mut ChartScene, v: Value) -> SceneUpdate {
    let mut batch = FeedBatch::new(f);
    batch.apply(f, frame(&v.to_string())).unwrap();
    scene.sync_batch(f, batch)
}
fn load(input: &str, f: &mut Feed, scene: &mut ChartScene, coalesced: bool) {
    if coalesced {
        let mut batch = FeedBatch::new(f);
        for row in input.lines() {
            batch.apply(f, frame(row)).unwrap();
        }
        assert_eq!(scene.sync_batch(f, batch), SceneUpdate::Rebuilt);
    } else {
        for row in input.lines() {
            let mut batch = FeedBatch::new(f);
            batch.apply(f, frame(row)).unwrap();
            assert_ne!(scene.sync_batch(f, batch), SceneUpdate::Rejected);
        }
    }
}
fn paint(scene: &mut ChartScene, f: &Feed) -> usize {
    scene.prepare_paint(f, &Theme::dark(), None, true);
    let ctx = egui::Context::default();
    let mut shapes = 0;
    for _ in 0..3 {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 760.),
                )),
                ..Default::default()
            },
            |ui| {
                scene.show(ui);
            },
        );
        shapes = out.shapes.len();
        out.textures_delta.clear();
    }
    shapes
}
#[test]
fn standalone_drain_and_embedded_frame_delivery_share_one_pine_scene() {
    let (mut f1, mut s1) = (Feed::default(), ChartScene::new());
    let (mut f2, mut s2) = (Feed::default(), ChartScene::new());
    load(PINE, &mut f1, &mut s1, true);
    load(PINE, &mut f2, &mut s2, false);
    assert_eq!(f1.closed().len(), 161);
    assert_eq!(f2.closed().len(), 161);
    assert!(s1.main_series_matches_feed(&f1) && s2.main_series_matches_feed(&f2));
    assert_eq!(s1.backend_plots(), s2.backend_plots());
    assert_eq!(s1.script_objects(), s2.script_objects());
    assert!(s1.script_objects() >= 6);
    let (a, b) = (paint(&mut s1, &f1), paint(&mut s2, &f2));
    assert!(a > 100 && b > 100);
    assert_eq!(a, b);
    for (x, y) in s1
        .chart
        .bars(SeriesId::MAIN)
        .iter()
        .zip(s2.chart.bars(SeriesId::MAIN))
    {
        assert_eq!(x.payload, y.payload);
        assert_eq!(x.time, y.time);
        assert_eq!(x.close, y.close);
    }
    // Navigation belongs to the outer caller, never consumed by presentation.
    assert_eq!(
        apply(
            &mut f1,
            &mut s1,
            json!({"type":"navigate","requestId":"test","op":"goto_range","from":0,"to":60000})
        ),
        SceneUpdate::Unchanged
    );
    assert_eq!(f1.navigation.as_ref().unwrap().op, "goto_range");
}
#[test]
fn incremental_same_time_forming_rebuild_new_time_and_pine_dependents() {
    let (mut f, mut scene) = (Feed::default(), ChartScene::new());
    load(ALERT, &mut f, &mut scene, true); // actual 161 canonical candles, no Pine
    let t = f.closed().last().unwrap().time + 60_000;
    let bar = |time, price| json!({"type":"update","replay":false,"bar":{"time":time,"closeTime":time+59999,"open":price,"high":price+1.0,"low":price-1.0,"close":price,"volume":null}});
    assert_eq!(
        apply(&mut f, &mut scene, bar(t, 120.)),
        SceneUpdate::Incremental
    );
    assert_eq!(scene.chart.bars(SeriesId::MAIN).len(), 162);
    assert_eq!(
        apply(&mut f, &mut scene, bar(t, 121.)),
        SceneUpdate::Incremental
    );
    assert_eq!(scene.chart.bars(SeriesId::MAIN).last().unwrap().close, 121.);
    assert_eq!(
        apply(&mut f, &mut scene, bar(t + 60000, 122.)),
        SceneUpdate::Rebuilt
    );
    assert!(scene.main_series_matches_feed(&f));
    assert_eq!(scene.chart.bars(SeriesId::MAIN).len(), 162);
    assert!(
        !scene
            .chart
            .bars(SeriesId::MAIN)
            .iter()
            .any(|b| b.time.timestamp_millis() == t)
    );
    let (mut f2, mut s2) = (Feed::default(), ChartScene::new());
    load(PINE, &mut f2, &mut s2, true);
    let next = f2.closed().last().unwrap().time + 60000;
    assert_eq!(
        apply(&mut f2, &mut s2, bar(next, 120.)),
        SceneUpdate::Rebuilt
    );
    assert!(s2.main_series_matches_feed(&f2));
}
#[test]
fn shared_visual_ownership_prevents_reprojection_and_restores_rows() {
    let (mut f, mut s) = (Feed::default(), ChartScene::new());
    load(KAGI, &mut f, &mut s, true);
    s.prepare_paint(&f, &Theme::dark(), None, true);
    assert!(s.projection_active());
    assert_eq!(s.chart.chart_type(), ChartType::Candles);
    assert!(s.main_series_matches_feed(&f));
    assert_eq!(
        s.set_visual(&f, Some(ChartType::Kagi)),
        SceneUpdate::Rejected
    );
    assert_eq!(s.visual(), None);
    assert_eq!(
        s.set_visual(&f, Some(ChartType::Line)),
        SceneUpdate::Rebuilt
    );
    s.prepare_paint(&f, &Theme::dark(), None, true);
    assert!(!s.projection_active());
    assert_eq!(s.chart.chart_type(), ChartType::Line);
    assert!(
        s.chart
            .bars(SeriesId::MAIN)
            .iter()
            .all(|b| b.colors.is_none())
    );
    assert!(s.main_series_matches_feed(&f));
    assert_eq!(s.set_visual(&f, None), SceneUpdate::Rebuilt);
    s.prepare_paint(&f, &Theme::dark(), None, true);
    assert!(s.projection_active());
    assert!(s.main_series_matches_feed(&f));
    assert_eq!(timeframe("1m"), Some(Timeframe::Min1));
    assert!(matches!(timeframe("3m"),Some(Timeframe::Custom(v)) if v.get()==180));
    assert!(timeframe("99999999999999999d").is_none());
}
#[test]
fn coalesced_reconnect_at_equal_revision_retires_owned_plot_alert_footprint_scope() {
    let (mut f, mut s) = (Feed::default(), ChartScene::new());
    load(PINE, &mut f, &mut s, true);
    assert!(s.script_objects() >= 6);
    f.await_replace();
    let mut batch = FeedBatch::new(&f);
    batch.mark_reset();
    // Fresh generation with equal backend revision but different content.
    for row in ALERT.lines() {
        batch.apply(&mut f, frame(row)).unwrap();
    }
    assert_eq!(s.sync_batch(&f, batch), SceneUpdate::Rebuilt);
    assert_eq!(s.script_objects(), 0);
    assert_eq!(s.backend_plots(), 0);
    assert!(s.main_series_matches_feed(&f));
    let mut w = WorkspaceAlerts::default();
    let Message::Workspace(first) = wire::parse_workspace(
        include_str!("fixtures/workspace_alerts_golden.ndjson")
            .lines()
            .next()
            .unwrap()
            .as_bytes(),
    )
    .unwrap() else {
        panic!()
    };
    w.apply(first).unwrap();
    s.prepare_paint(&f, &Theme::dark(), Some(&w), true);
    assert!(s.alert_lines() > 0);
    s.prepare_paint(&f, &Theme::dark(), Some(&w), false);
    assert_eq!(s.alert_lines(), 0);
    s.prepare_paint(&f, &Theme::dark(), Some(&w), true);
    assert!(s.alert_lines() > 0);
    let (mut f2, mut s2) = (Feed::default(), ChartScene::new());
    load(FP, &mut f2, &mut s2, true);
    let c = FootprintCache::from_fixture(
        f2.document.as_ref().unwrap(),
        parse_fixture(MARKET).unwrap(),
    )
    .unwrap();
    assert_eq!(s2.set_footprint_cache(&f2, c), SceneUpdate::Rebuilt);
    assert!(s2.footprint_active(&f2));
    assert_eq!(s2.footprint_counts(), (13, 1));
    s2.prepare_paint(&f2, &Theme::dark(), None, true);
    assert!(s2.chart.bars(SeriesId::MAIN)[0].colors.is_some());
    let mut change: Value = serde_json::from_str(FP.lines().next().unwrap()).unwrap();
    change["revision"] = json!(2);
    change["document"]["display"]["footprint"]["step"] = json!(1.0);
    assert_eq!(
        apply(&mut f2, &mut s2, change.clone()),
        SceneUpdate::Rebuilt
    );
    assert_eq!(s2.footprint_counts(), (0, 0));
    change["revision"] = json!(3);
    change["document"]["display"]["footprint"]["step"] = json!(0.5);
    assert_eq!(apply(&mut f2, &mut s2, change), SceneUpdate::Rebuilt);
    assert!(!s2.footprint_active(&f2)); // no stale resurrection
    let c = FootprintCache::from_fixture(
        f2.document.as_ref().unwrap(),
        parse_fixture(MARKET).unwrap(),
    )
    .unwrap();
    assert_eq!(s2.set_footprint_cache(&f2, c), SceneUpdate::Rebuilt);
    // Reset and fresh same-scope data in one drain must not revive revoked
    // market-generation state without newly provided verified data.
    f2.await_replace();
    let mut batch = FeedBatch::new(&f2);
    batch.mark_reset();
    for row in FP.lines() {
        batch.apply(&mut f2, frame(row)).unwrap();
    }
    assert_eq!(s2.sync_batch(&f2, batch), SceneUpdate::Rebuilt);
    s2.prepare_paint(&f2, &Theme::dark(), None, true);
    assert!(!s2.footprint_active(&f2));
    assert_eq!(s2.footprint_counts(), (0, 0));
    assert!(
        s2.chart
            .bars(SeriesId::MAIN)
            .iter()
            .all(|b| b.colors.is_none())
    );
    assert!(s2.main_series_matches_feed(&f2));
    s.reset();
    assert_eq!(s.alert_lines(), 0);
    assert_eq!(s.backend_plots(), 0);
    assert!(s.chart.bars(SeriesId::MAIN).is_empty());
    assert_eq!(s.visual(), None);
}
