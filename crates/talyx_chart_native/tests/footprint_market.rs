use eframe::egui::{self, Color32, Shape};
use egui_charts::{
    ChartType,
    model::BarData,
    theme::Theme,
    widget::{Chart, SeriesId},
};
use serde_json::{Value, json};
use talyx_chart_native::{
    feed::Feed,
    footprint_view::{
        Envelope, FootprintCache, FootprintView, SideKind, aligned, parse_fixture, partial,
    },
    projection_view,
    wire::{self, Message},
};
fn feed() -> Feed {
    let mut f = Feed::default();
    for row in include_str!("fixtures/footprint_chart_fixture.ndjson").lines() {
        let Message::Frame(frame) = wire::parse(row.as_bytes()).unwrap() else {
            panic!()
        };
        f.apply(frame).unwrap();
    }
    f
}
fn raw() -> Vec<Value> {
    include_str!("fixtures/footprint_market_golden.ndjson")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn env(v: Value) -> Envelope {
    serde_json::from_value(v).unwrap()
}
fn cache() -> FootprintCache {
    let f = feed();
    FootprintCache::from_fixture(
        f.document.as_ref().unwrap(),
        parse_fixture(include_str!("fixtures/footprint_market_golden.ndjson")).unwrap(),
    )
    .unwrap()
}
#[test]
fn actual_market_result_and_session_preserve_exact_levels_and_live_over_range() {
    let f = feed();
    let doc = f.document.as_ref().unwrap();
    let rows = raw();
    let mut c = FootprintCache::default();
    for row in &rows[..4] {
        c.apply(doc, env(row.clone())).unwrap();
    }
    let key = f.closed()[13].time;
    let live = c.records[&key].clone();
    assert!(live.closed && live.from_session);
    let expected = &rows[3]["payload"]["bar"];
    assert_eq!(live.bar.delta, expected["delta"].as_f64().unwrap());
    assert_eq!(live.bar.volume, expected["volume"].as_f64().unwrap());
    assert_eq!(live.bar.poc, expected["poc"].as_f64().unwrap());
    assert_eq!(
        live.bar.levels.len(),
        expected["levels"].as_array().unwrap().len()
    );
    for (l, r) in live
        .bar
        .levels
        .iter()
        .zip(expected["levels"].as_array().unwrap())
    {
        assert_eq!(
            (l.price, l.buy_volume, l.sell_volume, l.delta),
            (
                r["price"].as_f64().unwrap(),
                r["buyVolume"].as_f64().unwrap(),
                r["sellVolume"].as_f64().unwrap(),
                r["delta"].as_f64().unwrap()
            )
        );
        assert_eq!(l.buy_imbalance, r["buyImbalance"].as_bool().unwrap());
        assert_eq!(l.sell_imbalance, r["sellImbalance"].as_bool().unwrap());
    }
    c.apply(doc, env(rows[4].clone())).unwrap();
    assert_eq!(c.records[&key], live); // late range cannot overwrite closed live
    c.apply(doc, env(rows[5].clone())).unwrap();
    assert_eq!(c.counts(), (13, 1));
    assert_eq!(
        c.records[&f.closed()[8].time].bar.side_kind,
        SideKind::Inferred
    );
    assert_eq!(c.status.as_deref(), Some("subscribed"));
    assert_eq!(c, cache());
}
#[test]
fn fail_closed_scope_generation_invalid_step_and_snapshot_order_transactionally() {
    let f = feed();
    let doc = f.document.as_ref().unwrap();
    let rows = raw();
    let mut c = FootprintCache::default();
    c.apply(doc, env(rows[0].clone())).unwrap();
    assert!(c.apply(doc, env(rows[3].clone())).is_err()); // bar delta before session snapshot
    c.apply(doc, env(rows[1].clone())).unwrap();
    let before = c.clone();
    for (path, val) in [
        ("/scope/instrumentId", json!("foreign")),
        ("/scope/chartId", json!("another")),
        ("/scope/seriesId", json!("other")),
        ("/scope/timeframe", json!("1m")),
        ("/scope/sessionScope", json!("other")),
        ("/scope/imbalanceRatio", json!(4.)),
        ("/scope/minImbalanceRun", json!(4)),
        ("/generation", json!(2)),
        ("/payload/instrumentId", json!("foreign")),
        ("/payload/timeframe", json!("1m")),
        ("/payload/priceStep", json!(1.0)),
        ("/payload/priceStep", Value::Null),
        ("/payload/bars/0/levels/0/buyVolume", json!(-2)),
        ("/payload/bars/0/time", json!("123")),
    ] {
        let mut r = rows[1].clone();
        *r.pointer_mut(path).unwrap() = val;
        assert!(c.apply(doc, env(r)).is_err(), "{path}");
        assert_eq!(c, before);
    }
    let mut dup = rows[1].clone();
    let v = dup["payload"]["bars"][0].clone();
    dup["payload"]["bars"].as_array_mut().unwrap().push(v);
    assert!(c.apply(doc, env(dup)).is_err());
    assert_eq!(c, before);
    let mut wrong_doc = doc.clone();
    wrong_doc.display["footprint"]["mode"] = json!("trades");
    let mut trades = FootprintCache::default();
    let mut reset = rows[0].clone();
    reset["scope"]["mode"] = json!("trades");
    trades.apply(&wrong_doc, env(reset)).unwrap();
    let mut mixed = rows[1].clone();
    mixed["scope"]["mode"] = json!("trades");
    assert!(trades.apply(&wrong_doc, env(mixed)).is_err());
    assert!(trades.records.is_empty());
    c.apply(doc, env(rows[2].clone())).unwrap();
    let mut status = rows[5].clone();
    status["payload"]["state"] = json!("reconnecting");
    c.apply(doc, env(status)).unwrap();
    assert!(c.records.is_empty() && !c.ready && c.revoked);
    assert!(c.apply(doc, env(rows[2].clone())).is_err());
    let mut reset = rows[0].clone();
    reset["generation"] = json!(2);
    c.apply(doc, env(reset)).unwrap();
    let mut snapshot = rows[2].clone();
    snapshot["generation"] = json!(2);
    c.apply(doc, env(snapshot)).unwrap();
    assert_eq!(c.records.len(), 4);
    assert!(!c.revoked);
}
#[test]
fn alignment_partial_skeleton_missing_inferred_and_exclusive_replay_cutoff() {
    let f = feed();
    let c = cache();
    let render = f
        .bars()
        .map(|b| projection_view::main_bar(b, true).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(render.len(), 14);
    let present = render
        .iter()
        .enumerate()
        .filter(|(i, b)| aligned(&c, b, *i + 1 == render.len(), None).is_some())
        .count();
    assert_eq!(present, 12);
    assert!(partial(
        &c.records[&f.closed()[4].time].bar,
        &render[4],
        false
    ));
    assert!(aligned(&c, &render[4], false, None).is_none());
    assert!(aligned(&c, &render[5], false, None).is_none());
    assert_eq!(
        aligned(&c, &render[8], false, None).unwrap().side_kind,
        SideKind::Inferred
    );
    let limit = f.closed()[7].close_time;
    assert!(aligned(&c, &render[7], false, Some(limit)).is_some());
    assert!(aligned(&c, &render[8], false, Some(limit)).is_none());
    let mut mismatch = render[0].clone();
    mismatch.payload = Some(std::sync::Arc::new(json!({"volume":100,"closeTime":1})));
    assert!(aligned(&c, &mismatch, false, None).is_none());
    let mut wrong = f.clone();
    wrong.document.as_mut().unwrap().series["seriesId"] = json!("foreign");
    assert!(!c.active_for(&wrong, true));
    let mut unsupported = f.clone();
    unsupported.document.as_mut().unwrap().display["footprint"]["cluster"] = json!("unknown");
    assert!(!c.active_for(&unsupported, true));
}
fn shapes(s: &Shape, out: &mut Vec<String>, yellow: &mut usize) {
    match s {
        Shape::Vec(v) => {
            for s in v {
                shapes(s, out, yellow);
            }
        }
        Shape::Text(t) => out.push(t.galley.text().to_owned()),
        Shape::Rect(r) if r.stroke.color == Color32::YELLOW => *yellow += 1,
        _ => {}
    }
}
fn paint(chart: &mut Chart, ctx: &egui::Context, visible: usize) -> (Vec<String>, usize) {
    chart.set_visible_bars(visible);
    let mut out = (vec![], 0);
    for _ in 0..4 {
        let frame = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                ..Default::default()
            },
            |ui| {
                chart.show(ui);
            },
        );
        out = (vec![], 0);
        for s in &frame.shapes {
            shapes(&s.shape, &mut out.0, &mut out.1);
        }
    }
    out
}
#[test]
fn actual_native_cluster_and_skeleton_zoom_paint_no_optimistic_or_fake_trade_data() {
    let f = feed();
    let c = cache();
    let rows = f
        .bars()
        .map(|b| projection_view::main_bar(b, true).unwrap())
        .collect();
    let mut chart = Chart::new(BarData::from_bars(rows));
    chart.set_chart_type(ChartType::Candles);
    let mut view = FootprintView::default();
    assert!(c.active_for(&f, true));
    view.sync(&mut chart, &c, &f, true, &Theme::dark());
    assert!(view.active());
    let ctx = egui::Context::default();
    let (texts, poc) = paint(&mut chart, &ctx, 16);
    assert!(poc >= 8, "actual POC outline count {poc}");
    assert!(
        texts.iter().any(|s| s.starts_with("~")),
        "inferred marker missing"
    );
    assert!(
        texts.iter().any(|s| s.starts_with("+")),
        "actual delta missing"
    );
    let (zoom, poc) = paint(&mut chart, &ctx, 120);
    assert!(
        zoom.iter().any(|s| s == "Zoom in for footprint clusters"),
        "zoom degradation missing"
    );
    assert_eq!(poc, 0);
    view.sync(&mut chart, &c, &f, false, &Theme::dark());
    assert!(!view.active());
    chart.set_data(
        SeriesId::MAIN,
        f.bars()
            .map(|b| projection_view::main_bar(b, false).unwrap())
            .collect(),
    );
    let (restored, poc) = paint(&mut chart, &ctx, 16);
    assert_eq!(poc, 0);
    assert!(!restored.iter().any(|s| s.starts_with("~")));
    assert_eq!(chart.bars(SeriesId::MAIN).len(), 14);
    assert!(
        chart
            .bars(SeriesId::MAIN)
            .iter()
            .all(|b| b.colors.is_none())
    );
}

#[test]
fn exact_original_web_value_area_reference_and_profile_geometry() {
    use talyx_chart_native::footprint_view::{
        Level, delta_profile_width, profile_widths, value_area,
    };
    let cases: Value =
        serde_json::from_str(include_str!("fixtures/footprint_value_area_golden.json")).unwrap();
    for c in cases.as_array().unwrap() {
        let levels: Vec<Level> = serde_json::from_value(c["levels"].clone()).unwrap();
        let expected = c["expected"]["val"]
            .as_f64()
            .zip(c["expected"]["vah"].as_f64());
        assert_eq!(
            value_area(&levels, c["poc"].as_f64()),
            expected,
            "{}",
            c["name"]
        );
    }
    let l = Level {
        price: 100.,
        buy_volume: 4.,
        sell_volume: 3.,
        total_volume: 10.,
        delta: 1.,
        buy_imbalance: false,
        sell_imbalance: false,
    };
    let w = profile_widths(&l, 20., 100.);
    assert!(
        (w.total - 50.).abs() < 1e-5
            && (w.sell - 15.).abs() < 1e-5
            && (w.buy - 20.).abs() < 1e-5
            && (w.neutral - 15.).abs() < 1e-5
    );
    assert_eq!(delta_profile_width(-6., 12., 40.), 20.);
    assert_eq!(delta_profile_width(6., 12., 40.), 20.);
    assert_eq!(delta_profile_width(0., 12., 40.), 2.);
}
#[test]
fn actual_all_four_manual_cluster_modes_share_scope_and_paint_without_rebucketing() {
    use talyx_chart_native::{
        footprint_view::ClusterMode,
        scene::{ChartScene, FeedBatch, SceneUpdate},
    };
    let charts = [
        include_str!("fixtures/footprint_chart_fixture.ndjson"),
        include_str!("fixtures/footprint_delta_chart_fixture.ndjson"),
        include_str!("fixtures/footprint_profile_chart_fixture.ndjson"),
        include_str!("fixtures/footprint_delta_profile_chart_fixture.ndjson"),
    ];
    let modes = [
        ClusterMode::BidAsk,
        ClusterMode::Delta,
        ClusterMode::Profile,
        ClusterMode::DeltaProfile,
    ];
    let mut f = feed();
    let c = cache();
    let mut scene = ChartScene::new();
    let mut batch = FeedBatch::new(&f);
    batch.mark_reset();
    assert_eq!(scene.sync_batch(&f, batch), SceneUpdate::Rebuilt);
    assert_eq!(
        scene.set_footprint_cache(&f, c.clone()),
        SceneUpdate::Rebuilt
    );
    let ctx = egui::Context::default();
    for (i, input) in charts.iter().enumerate() {
        let mut doc: Value = serde_json::from_str(input.lines().next().unwrap()).unwrap();
        doc["revision"] = json!(i + 2);
        let mut batch = FeedBatch::new(&f);
        let Message::Frame(frame) = wire::parse(doc.to_string().as_bytes()).unwrap() else {
            panic!()
        };
        batch.apply(&mut f, frame).unwrap();
        assert_eq!(scene.sync_batch(&f, batch), SceneUpdate::Rebuilt);
        assert_eq!(
            ClusterMode::for_doc(f.document.as_ref().unwrap()),
            Some(modes[i])
        );
        // Different display modes do not request a different Market data scope.
        assert!(scene.footprint_active(&f));
        assert_eq!(scene.footprint_counts(), (13, 1));
        assert!(scene.main_series_matches_feed(&f));
        scene.prepare_paint(&f, &Theme::dark(), None, true);
        let (text, poc) = paint(&mut scene.chart, &ctx, 16);
        assert!(poc >= 8, "mode {i} POC paint count {poc}");
        assert!(
            text.iter().any(|s| s.starts_with("~")),
            "mode {i} inferred marker"
        );
        let signed = text
            .iter()
            .filter(|s| s.starts_with("+") || s.starts_with("-"))
            .count();
        if i == 1 {
            assert!(signed > 20, "delta cells: {signed}");
        }
        if i >= 2 {
            assert!(signed <= 1, "profile has no numbered delta cells: {signed}");
        }
    }
    // Imbalance settings are real Market request parameters, unlike cluster.
    let mut doc: Value = serde_json::from_str(charts[0].lines().next().unwrap()).unwrap();
    doc["revision"] = json!(6);
    doc["document"]["display"]["footprint"]["imbalanceRatio"] = json!(4.);
    let mut batch = FeedBatch::new(&f);
    let Message::Frame(frame) = wire::parse(doc.to_string().as_bytes()).unwrap() else {
        panic!()
    };
    batch.apply(&mut f, frame).unwrap();
    assert_eq!(scene.sync_batch(&f, batch), SceneUpdate::Rebuilt);
    assert!(!scene.footprint_active(&f));
    assert_eq!(scene.footprint_counts(), (0, 0));
    assert!(
        FootprintCache::from_fixture(
            f.document.as_ref().unwrap(),
            parse_fixture(include_str!("fixtures/footprint_market_golden.ndjson")).unwrap()
        )
        .is_err()
    );
}

#[test]
fn original_web_aggregation_and_auto_step_reference() {
    use talyx_chart_native::footprint_view::{
        FootprintBar, Level, Run, aggregate_display, auto_step,
    };
    let reference: Value =
        serde_json::from_str(include_str!("fixtures/footprint_aggregation_golden.json")).unwrap();
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-10 * a.abs().max(b.abs()).max(1.);
    for c in reference["stepCases"].as_array().unwrap() {
        let read = |k: &str| c[k].as_f64().unwrap();
        assert!(
            near(
                auto_step(read("base"), read("ppx"), read("target")).unwrap(),
                read("expected")
            ),
            "{c}"
        );
    }
    for c in reference["cases"].as_array().unwrap() {
        let f: FootprintBar = serde_json::from_value(c["bar"].clone()).unwrap();
        let original = f.clone();
        let a = aggregate_display(
            &f,
            c["base"].as_f64().unwrap(),
            c["step"].as_f64().unwrap(),
            c["ratio"].as_f64().unwrap(),
            c["run"].as_u64().unwrap() as usize,
        )
        .unwrap();
        let expect = &c["expected"];
        let label = &c["name"];
        assert!(
            near(a.step, expect["step"].as_f64().unwrap()),
            "{label}: step"
        );
        assert_eq!(a.poc, expect["poc"].as_f64(), "{label}: POC");
        assert_eq!(
            a.value_area,
            expect["val"].as_f64().zip(expect["vah"].as_f64()),
            "{label}: VA"
        );
        let rows: Vec<Level> = serde_json::from_value(expect["levels"].clone()).unwrap();
        assert_eq!(a.levels.len(), rows.len(), "{label}: bucket count");
        for (l, r) in a.levels.iter().zip(rows) {
            for (u, v) in [
                (l.price, r.price),
                (l.buy_volume, r.buy_volume),
                (l.sell_volume, r.sell_volume),
                (l.total_volume, r.total_volume),
                (l.delta, r.delta),
            ] {
                assert!(near(u, v), "{label}: {u} != {v}");
            }
            assert_eq!(
                (l.buy_imbalance, l.sell_imbalance),
                (r.buy_imbalance, r.sell_imbalance),
                "{label}: flags"
            );
        }
        let br: Vec<Run> = serde_json::from_value(expect["buyImbalanceRuns"].clone()).unwrap();
        let sr: Vec<Run> = serde_json::from_value(expect["sellImbalanceRuns"].clone()).unwrap();
        assert_eq!(a.buy_runs.as_ref(), &br, "{label}: buy runs");
        assert_eq!(a.sell_runs.as_ref(), &sr, "{label}: sell runs");
        let volumes = |rows: &[Level]| {
            rows.iter().fold((0., 0., 0.), |(v, b, s), l| {
                (v + l.total_volume, b + l.buy_volume, s + l.sell_volume)
            })
        };
        let aa = volumes(&a.levels);
        let bb = volumes(&f.levels);
        assert!(
            near(aa.0, bb.0) && near(aa.1, bb.1) && near(aa.2, bb.2),
            "{label}: neutral/side conservation"
        );
        assert_eq!(f, original, "{label}: received bars modified");
    }
    assert!(auto_step(0., 1., 15.).is_none());
    assert!(auto_step(0.01, 1e10, 15.).is_none());
    let c = cache();
    let bar = &c.records.values().next().unwrap().bar;
    assert!(aggregate_display(bar, 0.5, f64::INFINITY, 3., 3).is_none());
    assert!(aggregate_display(bar, 0.5, 1e15, 3., 3).is_none());
    let mut invalid = bar.clone();
    invalid.levels[0].price = 1e18;
    assert!(aggregate_display(&invalid, 0.5, 1., 3., 3).is_none());
}
#[test]
fn native_auto_step_rebuckets_only_the_display_and_respects_replay_and_reset() {
    let mut f = Feed::default();
    for row in include_str!("fixtures/footprint_auto_chart_fixture.ndjson").lines() {
        let Message::Frame(frame) = wire::parse(row.as_bytes()).unwrap() else {
            panic!()
        };
        f.apply(frame).unwrap();
    }
    let mut c = FootprintCache::from_fixture(
        f.document.as_ref().unwrap(),
        parse_fixture(include_str!(
            "fixtures/footprint_auto_market_fixture.ndjson"
        ))
        .unwrap(),
    )
    .unwrap();
    let before = c.clone();
    let original = cache();
    assert_eq!(c.records, original.records);
    assert_eq!(c.step, original.step);
    let rows = f
        .bars()
        .map(|b| projection_view::main_bar(b, true).unwrap())
        .collect();
    let mut chart = Chart::new(BarData::from_bars(rows));
    let mut view = FootprintView::default();
    let ctx = egui::Context::default();
    view.sync(&mut chart, &c, &f, true, &Theme::dark());
    let (texts, poc) = paint(&mut chart, &ctx, 16);
    assert!(poc >= 8);
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Auto display step ") && t.ends_with("received base 0.5")),
        "{texts:?}"
    );
    assert_eq!(c, before);
    assert_eq!(chart.bars(SeriesId::MAIN).len(), 14);
    f.replay = true;
    f.replay_at = Some(f.closed()[3].close_time);
    view.sync(&mut chart, &c, &f, true, &Theme::dark());
    let (_, replay_poc) = paint(&mut chart, &ctx, 16);
    assert!(replay_poc < poc);
    assert_eq!(c, before);
    f.replay = false;
    let mut reset: Value = serde_json::from_str(
        include_str!("fixtures/footprint_auto_market_fixture.ndjson")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    reset["generation"] = json!(2);
    c.apply(f.document.as_ref().unwrap(), env(reset)).unwrap();
    view.sync(&mut chart, &c, &f, true, &Theme::dark());
    assert!(!view.active());
    let (texts, poc) = paint(&mut chart, &ctx, 16);
    assert_eq!(poc, 0);
    assert!(!texts.iter().any(|t| t.starts_with("Auto display step ")));
}
