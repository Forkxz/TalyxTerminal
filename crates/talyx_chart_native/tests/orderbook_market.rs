use eframe::egui::{self, Color32, Shape};
use egui_charts::theme::Theme;
use serde_json::{Value, json};
use talyx_chart_native::{
    feed::Feed,
    heatmap_view::{self, ColorMode, Column, Level},
    orderbook_view::{self, Cache, Envelope, Origin},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Message},
};
const CHART: &str = include_str!("fixtures/orderbook_chart_fixture.ndjson");
const RAW: &str = include_str!("fixtures/orderbook_market_golden.ndjson");
const REPLAY_CHART: &str = include_str!("fixtures/orderbook_replay_chart_fixture.ndjson");
const REPLAY_RAW: &str = include_str!("fixtures/orderbook_replay_market_golden.ndjson");
const BASE: i64 = 1767225600000;
fn vals(raw: &str) -> Vec<Value> {
    raw.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn envelope(v: Value) -> Envelope {
    serde_json::from_value(v).unwrap()
}
fn feed(input: &str) -> Feed {
    let mut f = Feed::default();
    for l in input.lines() {
        let Message::Frame(x) = wire::parse(l.as_bytes()).unwrap() else {
            panic!()
        };
        f.apply(x).unwrap();
    }
    f
}
fn cache(f: &Feed, raw: &str) -> Cache {
    Cache::from_fixture(f, orderbook_view::parse_fixture(raw).unwrap()).unwrap()
}
fn bookpair(raw: &Value) -> Vec<[f64; 2]> {
    raw.as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let n = |i| {
                l[i].as_f64()
                    .or_else(|| l[i].as_str()?.parse().ok())
                    .unwrap()
            };
            [n(0), n(1)]
        })
        .collect()
}
#[test]
fn actual_binned_page_session_snapshot_raw_update_and_late_history_precedence() {
    let f = feed(CHART);
    let frames = vals(RAW);
    let mut c = Cache::default();
    c.apply(&f, envelope(frames[0].clone())).unwrap();
    assert_eq!(
        c.scope.as_ref().unwrap().order_book_series["seriesId"]
            .as_str()
            .unwrap(),
        orderbook_view::order_book_series_id(
            &c.scope.as_ref().unwrap().instrument_id,
            "continuous"
        )
    );
    assert!(c.apply(&f, envelope(frames[3].clone())).is_err()); // no session replace
    c.apply(&f, envelope(frames[1].clone())).unwrap();
    assert_eq!(c.records.len(), 44);
    let raw = serde_json::from_str::<Value>(
        frames[1]["payload"]["columns"]["levels"][0]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let a = &c.records[&BASE];
    assert_eq!(a.origin, Origin::Historical);
    assert_eq!(a.book.bids, bookpair(&raw["bids"]));
    assert_eq!(a.book.asks, bookpair(&raw["asks"]));
    c.apply(&f, envelope(frames[2].clone())).unwrap();
    assert_eq!(c.records.len(), 45);
    assert_eq!(c.latest(&f).unwrap().origin, Origin::SessionSnapshot);
    for r in &frames[3..6] {
        c.apply(&f, envelope(r.clone())).unwrap();
    }
    let last = frames[5]["payload"]["row"].clone();
    let book = c.latest(&f).unwrap().clone();
    assert_eq!(book.origin, Origin::StreamUpdate);
    assert_eq!(
        book.event_ns,
        last["time"].as_str().unwrap().parse::<i128>().unwrap()
    );
    assert_eq!(book.book.bids, bookpair(&last["bids"]));
    assert_eq!(book.book.asks, bookpair(&last["asks"]));
    assert_eq!(c.records.len(), 46);
    assert_eq!(c.records[&(BASE + 47 * 60_000)].as_ref(), &book);
    c.apply(&f, envelope(frames[6].clone())).unwrap();
    assert_eq!(c.records[&(BASE + 47 * 60_000)].as_ref(), &book);
    c.apply(&f, envelope(frames[7].clone())).unwrap();
    assert_eq!(c.status.as_deref(), Some("live"));
    assert_eq!(c, cache(&f, RAW));
    assert!(
        !c.records.contains_key(&(BASE + 9 * 60_000))
            && !c.records.contains_key(&(BASE + 22 * 60_000))
    );
}
#[test]
fn original_web_single_channel_histogram_dense_peak_and_colors() {
    let f = feed(CHART);
    let c = cache(&f, RAW);
    let cols = c
        .records
        .iter()
        .map(|(t, r)| r.book.display_column(*t))
        .collect::<Vec<_>>();
    let reference: Value =
        serde_json::from_str(include_str!("fixtures/orderbook_render_reference.json")).unwrap();
    let p = heatmap_view::channel_p95(&cols);
    let expected = reference["p95"]["total"].as_f64().unwrap();
    assert!((p[0] - expected).abs() <= expected * 1e-12);
    for case in reference["cases"].as_array().unwrap() {
        let edge;
        let input: Vec<(&Column, f32)> = if let Some(e) = case.get("edge") {
            edge = e
                .as_array()
                .unwrap()
                .iter()
                .map(|v| Column {
                    time: v["time"].as_i64().unwrap(),
                    levels: v["levels"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|l| Level {
                            price: l["price"].as_f64().unwrap(),
                            long_qty: l["qty"].as_f64().unwrap(),
                            short_qty: 0.,
                        })
                        .collect(),
                })
                .collect::<Vec<_>>();
            edge.iter()
                .zip(case["xs"].as_array().unwrap())
                .map(|(c, x)| (c, x.as_f64().unwrap() as f32))
                .collect()
        } else {
            case["times"]
                .as_array()
                .unwrap()
                .iter()
                .zip(case["xs"].as_array().unwrap())
                .map(|(t, x)| {
                    (
                        cols.iter().find(|c| c.time == t.as_i64().unwrap()).unwrap(),
                        x.as_f64().unwrap() as f32,
                    )
                })
                .collect()
        };
        let out = heatmap_view::display_columns(
            &input,
            case["spacing"].as_f64().unwrap() as f32,
            case["width"].as_f64().unwrap() as f32,
        );
        let expect = case["expected"].as_array().unwrap();
        assert_eq!(out.len(), expect.len());
        for (a, b) in out.iter().zip(expect) {
            assert_eq!(a.x, b["x"].as_f64().unwrap() as f32);
            assert_eq!(a.width, b["colW"].as_f64().unwrap() as f32);
            assert!((a.inferred_step - b["inferredStep"].as_f64().unwrap()).abs() < 1e-10);
            let mut actual = a
                .levels
                .iter()
                .map(|l| [l.price, l.long_qty])
                .collect::<Vec<_>>();
            let mut expected = b["levels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| [l["price"].as_f64().unwrap(), l["qty"].as_f64().unwrap()])
                .collect::<Vec<_>>();
            actual.sort_by(|a, b| a[0].total_cmp(&b[0]));
            expected.sort_by(|a, b| a[0].total_cmp(&b[0]));
            assert_eq!(actual, expected);
        }
    }
    for x in reference["colors"].as_array().unwrap() {
        let l = Level {
            price: 1.,
            long_qty: x["q"].as_f64().unwrap(),
            short_qty: 0.,
        };
        let s = x["expected"].as_str().unwrap();
        let expected = if s == "transparent" {
            None
        } else {
            let v = s
                .strip_prefix("rgba(")
                .unwrap()
                .strip_suffix(')')
                .unwrap()
                .split(',')
                .map(|x| x.parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            Some([
                v[0] as u8,
                v[1] as u8,
                v[2] as u8,
                (v[3] * 255.).round() as u8,
            ])
        };
        assert_eq!(
            heatmap_view::heat_rgba(
                ColorMode::Intensity,
                &l,
                [1.; 3],
                x["dark"].as_bool().unwrap()
            ),
            expected
        );
    }
}
#[test]
fn wrong_scope_malformed_order_stale_update_and_recovery_are_transactional() {
    let f = feed(CHART);
    let frames = vals(RAW);
    let mut c = cache(&f, RAW);
    let before = c.clone();
    for (ptr, v) in [
        ("/scope/instrumentId", json!("foreign")),
        ("/scope/chartId", json!("foreign")),
        ("/scope/chartTimeframe", json!("1d")),
        ("/scope/sessionScope", json!("foreign")),
        ("/scope/orderBookSeries/seriesId", json!("vs1_wrong")),
        ("/scope/orderBookSeries/capability", json!("trades")),
        ("/generation", json!(2)),
        ("/payload/instrumentId", json!("foreign")),
        ("/payload/seriesId", json!("foreign")),
        ("/payload/columns/time/0", json!("123")),
        (
            "/payload/columns/levels/0",
            json!("{\"bids\":[[1,-2]],\"asks\":[]}"),
        ),
    ] {
        let mut x = frames[1].clone();
        *x.pointer_mut(ptr).unwrap() = v;
        assert!(c.apply(&f, envelope(x)).is_err(), "{ptr}");
        assert_eq!(c, before);
    }
    // An invalid identity cannot start a new generation even if the page repeats it.
    let mut reset = frames[0].clone();
    reset["generation"] = json!(2);
    reset["scope"]["orderBookSeries"]["seriesId"] = json!("vs1_wrong");
    assert!(c.apply(&f, envelope(reset)).is_err());
    assert!(c.apply(&f, envelope(frames[3].clone())).is_err());
    assert_eq!(c, before);
    let mut bad = frames[5].clone();
    bad["payload"]["row"]["bids"] = json!([[100, -1]]);
    assert!(c.apply(&f, envelope(bad)).is_err());
    let mut status = frames[7].clone();
    status["payload"]["state"] = json!("recovering");
    c.apply(&f, envelope(status)).unwrap();
    assert!(c.revoked && c.latest(&f).is_none());
    assert_eq!(c.records, before.records);
    assert!(c.apply(&f, envelope(frames[5].clone())).is_err());
    let mut reset = frames[0].clone();
    reset["generation"] = json!(2);
    c.apply(&f, envelope(reset)).unwrap();
    assert!(c.records.is_empty() && c.latest(&f).is_none() && !c.revoked);
    let mut replace = frames[2].clone();
    replace["generation"] = json!(2);
    c.apply(&f, envelope(replace)).unwrap();
    assert_eq!(c.records.len(), 1);
}
#[test]
fn replay_uses_only_closed_recorded_minute_and_disallows_live() {
    let f = feed(REPLAY_CHART);
    let c = cache(&f, REPLAY_RAW);
    assert!(f.replay && c.latest_live.is_none());
    assert_eq!(c.records.len(), 23);
    let last = c.latest(&f).unwrap();
    assert_eq!(last.origin, Origin::Historical);
    assert_eq!(last.event_ns, i128::from(BASE + 24 * 60_000) * 1_000_000);
    assert!(
        last.event_ns + 60_000 * 1_000_000 <= (i128::from(f.replay_at.unwrap()) + 1) * 1_000_000
    );
    let mut next = c.clone();
    let mut live = vals(RAW)[5].clone();
    live["scope"] = serde_json::to_value(vals(REPLAY_RAW)[0]["scope"].clone()).unwrap();
    assert!(next.apply(&f, envelope(live)).is_err());
    assert_eq!(c, next);
}
fn count(shape: &Shape, palette: &[Color32], n: &mut usize, label: &mut bool) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|x| count(x, palette, n, label)),
        Shape::Rect(r) => {
            if palette.contains(&r.fill) {
                *n += 1;
            }
        }
        Shape::Text(t) => {
            *label |= t
                .galley
                .text()
                .contains("Order-book liquidity · received sizes");
        }
        _ => {}
    }
}
fn paint(f: &Feed, s: &mut ChartScene, palette: &[Color32], available: bool) -> (usize, bool) {
    s.prepare_paint(f, &Theme::dark(), None, available);
    s.chart.set_visible_bars(f.closed().len() + 2);
    let ctx = egui::Context::default();
    let mut ans = (0, false);
    for _ in 0..4 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                ..Default::default()
            },
            |ui| {
                s.chart.show(ui);
            },
        );
        ans = (0, false);
        for x in output.shapes {
            count(&x.shape, palette, &mut ans.0, &mut ans.1);
        }
    }
    ans
}
fn doc_apply(f: &mut Feed, s: &mut ChartScene, v: Value) {
    let Message::Frame(frame) = wire::parse(v.to_string().as_bytes()).unwrap() else {
        panic!()
    };
    let mut b = FeedBatch::new(f);
    b.apply(f, frame).unwrap();
    s.sync_batch(f, b);
}
#[test]
fn actual_native_price_pane_heatmap_visibility_scope_reset_and_cache_preserved() {
    let mut f = feed(CHART);
    let mut s = ChartScene::new();
    let mut batch = FeedBatch::new(&f);
    batch.mark_reset();
    s.sync_batch(&f, batch);
    let c = cache(&f, RAW);
    assert_eq!(s.set_orderbook_cache(&f, c.clone()), SceneUpdate::Rebuilt);
    let cols = c
        .records
        .iter()
        .map(|(t, r)| r.book.display_column(*t))
        .collect::<Vec<_>>();
    let p = heatmap_view::channel_p95(&cols);
    let palette = cols
        .iter()
        .flat_map(|c| c.levels.iter())
        .filter_map(|l| heatmap_view::heat_rgba(ColorMode::Intensity, l, p, true))
        .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        .collect::<Vec<_>>();
    let (n, label) = paint(&f, &mut s, &palette, true);
    assert!(n > 100 && label, "{n} {label}");
    assert_eq!(s.orderbook(), &c);
    assert!(s.main_series_matches_feed(&f));
    assert_eq!(paint(&f, &mut s, &palette, false), (0, false));
    assert!(s.orderbook() == &c);
    let mut d = vals(CHART)[0].clone();
    d["revision"] = json!(2);
    d["document"]["indicators"][0]["visible"] = json!(false);
    doc_apply(&mut f, &mut s, d.clone());
    assert_eq!(paint(&f, &mut s, &palette, true), (0, false));
    assert_eq!(s.orderbook(), &c);
    d["revision"] = json!(3);
    d["document"]["indicators"][0]["visible"] = json!(true);
    doc_apply(&mut f, &mut s, d.clone());
    assert!(paint(&f, &mut s, &palette, true).0 > 100);
    d["revision"] = json!(4);
    d["document"]["id"] = json!("foreign-same-series");
    doc_apply(&mut f, &mut s, d);
    assert_eq!(paint(&f, &mut s, &palette, true), (0, false));
    assert!(s.orderbook().records.is_empty());
}
