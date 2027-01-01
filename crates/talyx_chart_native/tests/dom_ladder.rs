use eframe::egui::{self, Pos2, Rect, Shape};
use egui_charts::theme::Theme;
use serde_json::{Value, json};
use talyx_chart_native::{
    dom_view::{self, Context, Side},
    feed::Feed,
    orderbook_view::{self, Book, Cache, Envelope, Origin},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Message},
};
const CHART: &str = include_str!("fixtures/orderbook_chart_fixture.ndjson");
const RAW: &str = include_str!("fixtures/dom_market_golden.ndjson");
const REPLAY_CHART: &str = include_str!("fixtures/orderbook_replay_chart_fixture.ndjson");
const REPLAY_RAW: &str = include_str!("fixtures/dom_replay_market_golden.ndjson");
const DAILY_CHART: &str = include_str!("fixtures/dom_daily_chart_fixture.ndjson");
const DAILY_RAW: &str = include_str!("fixtures/dom_daily_market_golden.ndjson");
fn vals(r: &str) -> Vec<Value> {
    r.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn feed(raw: &str) -> Feed {
    let mut f = Feed::default();
    for l in raw.lines() {
        let Message::Frame(frame) = wire::parse(l.as_bytes()).unwrap() else {
            panic!()
        };
        f.apply(frame).unwrap();
    }
    f
}
fn cache(f: &Feed, raw: &str) -> Cache {
    Cache::from_fixture(f, orderbook_view::parse_fixture(raw).unwrap()).unwrap()
}
fn book(v: &Value) -> Book {
    let side = |key: &str| {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| [l[0].as_f64().unwrap(), l[1].as_f64().unwrap()])
            .collect()
    };
    Book {
        asks: side("asks"),
        bids: side("bids"),
    }
}
fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= a.abs().max(b.abs()).max(1.) * 1e-11,
        "{a} != {b}"
    );
}
#[test]
fn original_web_dom_ladder_math_height_and_formatting_reference() {
    let reference: Value =
        serde_json::from_str(include_str!("fixtures/dom_render_reference.json")).unwrap();
    assert_eq!(reference["sourceSha256"].as_str().unwrap().len(), 64);
    for case in reference["cases"].as_array().unwrap() {
        let b = book(&case["book"]);
        let n = case["levels"].as_u64().unwrap() as usize;
        let a = dom_view::ladder(&b, n);
        let e = &case["expected"];
        for (side, expect) in [(&a.asks, &e["asks"]), (&a.bids, &e["bids"])] {
            close(side.total, expect["total"].as_f64().unwrap());
            assert_eq!(side.best, expect["best"].as_f64());
            let er = expect["rows"].as_array().unwrap();
            assert_eq!(side.rows.len(), er.len());
            for (r, b) in side.rows.iter().zip(er) {
                close(r.price, b["price"].as_f64().unwrap());
                close(r.qty, b["qty"].as_f64().unwrap());
                close(r.cum, b["cum"].as_f64().unwrap());
                close(r.pct, b["pct"].as_f64().unwrap());
            }
        }
        for (a, b) in [
            (a.midpoint, e["midDisplay"].as_f64()),
            (a.spread, e["spread"].as_f64()),
            (a.spread_pct, e["spreadPct"].as_f64()),
        ] {
            match (a, b) {
                (Some(a), Some(b)) => close(a, b),
                (None, None) => {}
                _ => panic!("mismatch {:?}", case["name"]),
            }
        }
        close(a.bid_share, e["bidShare"].as_f64().unwrap());
        if case["name"] == "crossed" {
            assert!(a.crossed && a.spread.is_none());
        }
    }
    for h in reference["heights"].as_array().unwrap() {
        assert_eq!(
            dom_view::levels_for_height(h["h"].as_f64().unwrap_or(f64::NAN) as f32),
            h["expected"].as_u64().unwrap() as usize
        );
    }
    for h in reference["quantities"].as_array().unwrap() {
        assert_eq!(
            dom_view::compact_qty(h["n"].as_f64().unwrap()),
            h["expected"].as_str().unwrap(),
            "{h}"
        );
    }
    for h in reference["prices"].as_array().unwrap() {
        assert_eq!(
            dom_view::format_price(h["n"].as_f64().unwrap(), h["d"].as_u64().unwrap() as usize),
            h["expected"].as_str().unwrap(),
            "{h}"
        );
    }
    assert_eq!(
        dom_view::build_ladder_rows(&[[1., 1.], [2., 2.]], Side::Ask, 1).rows[0].price,
        1.
    );
}
fn scene(f: &Feed, c: Cache) -> ChartScene {
    let mut s = ChartScene::new();
    let mut b = FeedBatch::new(f);
    b.mark_reset();
    s.sync_batch(f, b);
    assert_eq!(s.set_orderbook_cache(f, c), SceneUpdate::Rebuilt);
    s
}
fn doc_apply(f: &mut Feed, s: &mut ChartScene, v: Value) {
    let Message::Frame(frame) = wire::parse(v.to_string().as_bytes()).unwrap() else {
        panic!()
    };
    let mut batch = FeedBatch::new(f);
    batch.apply(f, frame).unwrap();
    s.sync_batch(f, batch);
}
#[test]
fn explicit_shared_dom_scope_survives_heatmap_hide_or_remove_and_daily_is_independent() {
    let mut f = feed(CHART);
    let c = cache(&f, RAW);
    let mut s = scene(&f, c.clone());
    assert!(s.liquidity_active() && s.orderbook().dom_active_for(&f));
    let original_payload = s.orderbook().latest(&f).unwrap().clone();
    let mut d = vals(CHART)[0].clone();
    d["revision"] = json!(2);
    d["document"]["indicators"][0]["visible"] = json!(false);
    doc_apply(&mut f, &mut s, d.clone());
    s.prepare_paint(&f, &Theme::dark(), None, true);
    assert!(!s.liquidity_active() && s.orderbook().dom_active_for(&f));
    assert_eq!(s.orderbook().latest(&f), Some(&original_payload));
    s.set_dom_visible(true);
    s.set_dom_visible(false);
    assert_eq!(s.orderbook(), &c);
    d["revision"] = json!(3);
    d["document"]["indicators"] = json!([]);
    doc_apply(&mut f, &mut s, d.clone());
    s.prepare_paint(&f, &Theme::dark(), None, true);
    assert!(!s.liquidity_active());
    assert_eq!(s.orderbook().latest(&f), Some(&original_payload));
    d["revision"] = json!(4);
    d["document"]["id"] = json!("foreign");
    doc_apply(&mut f, &mut s, d);
    s.prepare_paint(&f, &Theme::dark(), None, true);
    assert!(s.orderbook().latest(&f).is_none());
    assert!(s.orderbook().records.is_empty());
    let daily = feed(DAILY_CHART);
    assert!(daily.document.as_ref().unwrap().indicators.is_empty());
    let daily_cache = cache(&daily, DAILY_RAW);
    let mut daily_scene = scene(&daily, daily_cache);
    daily_scene.prepare_paint(&daily, &Theme::dark(), None, true);
    assert!(!daily_scene.liquidity_active());
    assert!(daily_scene.orderbook().dom_active_for(&daily));
    assert_eq!(
        daily_scene.orderbook().latest(&daily),
        Some(&original_payload)
    );
    let mut denied = vals(DAILY_RAW)[0].clone();
    denied["scope"]["dom"] = json!(false);
    assert!(
        Cache::default()
            .apply(&daily, serde_json::from_value::<Envelope>(denied).unwrap())
            .is_err()
    );
}
#[test]
fn replay_and_invalidated_session_never_show_latest_session_as_current() {
    let f = feed(REPLAY_CHART);
    let c = cache(&f, REPLAY_RAW);
    assert_eq!(c.latest(&f).unwrap().origin, Origin::Historical);
    assert!(c.latest_live.is_none());
    let f = feed(CHART);
    let mut c = cache(&f, RAW);
    let prior = c.records.clone();
    let mut status = vals(RAW).last().unwrap().clone();
    status["payload"]["state"] = json!("market_closed");
    c.apply(
        &f,
        serde_json::from_value::<Envelope>(status.clone()).unwrap(),
    )
    .unwrap();
    assert!(c.latest(&f).is_none());
    assert_eq!(c.records, prior);
    assert!(dom_view::state_label(&f, &c, true, Context::OfflineFixture).contains("Market closed"));
    status["payload"]["state"] = json!("live");
    c.apply(
        &f,
        serde_json::from_value::<Envelope>(status.clone()).unwrap(),
    )
    .unwrap();
    assert!(
        c.latest(&f).is_none(),
        "a new status alone must not resurrect the old quote"
    );
    status["payload"]["state"] = json!("recovering");
    c.apply(&f, serde_json::from_value::<Envelope>(status).unwrap())
        .unwrap();
    assert!(c.latest(&f).is_none() && c.revoked);
    assert!(dom_view::state_label(&f, &c, true, Context::OfflineFixture).contains("revoked"));
    assert!(
        dom_view::state_label(&f, &c, false, Context::OfflineFixture).contains("no stale book")
    );
}
fn texts(shape: &Shape, out: &mut Vec<String>, button: &mut Option<Pos2>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, out, button)),
        Shape::Text(t) => {
            let label = t.galley.text().to_owned();
            if label == "×" {
                *button = Some(t.pos + t.galley.size() / 2.);
            }
            out.push(label);
        }
        _ => {}
    }
}
fn frame(
    ctx: &egui::Context,
    f: &Feed,
    s: &mut ChartScene,
    available: bool,
    events: Vec<egui::Event>,
) -> (Vec<String>, Option<Pos2>) {
    s.prepare_paint(f, &Theme::dark(), None, available);
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1440., 900.))),
            events,
            ..Default::default()
        },
        |ui| {
            s.show_dom(ui, f, &Theme::dark(), available, Context::OfflineFixture);
            egui::CentralPanel::default().show(ui, |ui| {
                s.show(ui);
            });
        },
    );
    let mut out = vec![];
    let mut button = None;
    for x in &output.shapes {
        texts(&x.shape, &mut out, &mut button);
    }
    (out, button)
}
#[test]
fn actual_native_right_rail_live_fixture_replay_and_pointer_close_only_local() {
    let f = feed(CHART);
    let c = cache(&f, RAW);
    let mut s = scene(&f, c.clone());
    s.set_dom_visible(true);
    let ctx = egui::Context::default();
    let mut result = (vec![], None);
    for _ in 0..4 {
        result = frame(&ctx, &f, &mut s, true, vec![]);
    }
    let (paint, close) = result;
    for text in [
        "DOM ladder",
        "OFFLINE fixture · read-only",
        "Session update",
        "Price",
        "Size",
        "Total",
        "Mid 103.35",
    ] {
        assert!(paint.iter().any(|x| x == text), "missing {text}: {paint:?}");
    }
    assert!(paint.iter().any(|x| x.starts_with("Spread 0.36")));
    assert!(paint.iter().any(|x| x.starts_with("Bid ")));
    let p = close.expect("actual painted close button");
    frame(
        &ctx,
        &f,
        &mut s,
        true,
        vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    frame(
        &ctx,
        &f,
        &mut s,
        true,
        vec![egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(!s.dom_visible(), "actual native close must only hide panel");
    assert_eq!(s.orderbook(), &c);
    s.set_dom_visible(true);
    let (paint, _) = frame(&ctx, &f, &mut s, false, vec![]);
    assert!(paint.iter().any(|x| x.contains("no stale book")));
    assert!(!paint.iter().any(|x| x.starts_with("Mid ")));
    let replay = feed(REPLAY_CHART);
    let rc = cache(&replay, REPLAY_RAW);
    let mut s = scene(&replay, rc);
    s.set_dom_visible(true);
    let ctx = egui::Context::default();
    let mut paint = vec![];
    for _ in 0..4 {
        paint = frame(&ctx, &replay, &mut s, true, vec![]).0;
    }
    assert!(paint.iter().any(|x| x == "Recorded minute bucket"));
    assert!(paint.iter().any(|x| x == "Replay · live DOM paused"));
    assert!(!paint.iter().any(|x| x == "Session update"));
}

#[test]
fn real_recorded_only_dom_context_never_relabels_history_as_a_live_book() {
    let f = feed(CHART);
    let raw = vals(RAW);
    let mut c = Cache::default();
    for mut frame in raw
        .into_iter()
        .filter(|v| matches!(v["kind"].as_str(), Some("reset" | "history")))
    {
        frame["scope"]["live"] = json!(false);
        c.apply(&f, serde_json::from_value::<Envelope>(frame).unwrap())
            .unwrap();
    }
    assert!(c.latest(&f).is_none());
    let r = c
        .latest_recorded(&f)
        .expect("actual stored closed-minute record");
    assert_eq!(r.origin, Origin::Historical);
    assert!(
        r.event_ns + 60_000 * 1_000_000
            <= i128::from(f.closed().last().unwrap().close_time) * 1_000_000
    );
    let live = cache(&f, RAW);
    assert!(live.latest_recorded(&f).is_none());
    let mut s = scene(&f, c);
    s.set_dom_visible(true);
    let ctx = egui::Context::default();
    let mut labels = vec![];
    for _ in 0..3 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1440., 900.))),
                ..Default::default()
            },
            |ui| {
                s.show_dom(ui, &f, &Theme::dark(), true, Context::RecordedOnly);
            },
        );
        labels.clear();
        let mut button = None;
        for x in &output.shapes {
            texts(&x.shape, &mut labels, &mut button);
        }
    }
    assert!(
        labels
            .iter()
            .any(|x| x == "Recorded minute bucket · not current/live"),
        "{labels:?}"
    );
    assert!(labels.iter().any(|x| x == "Historical-only · read-only"));
    assert!(
        !labels
            .iter()
            .any(|x| x == "Session update" || x == "Session snapshot")
    );
}
