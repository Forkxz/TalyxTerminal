use eframe::egui::{self, Color32, Shape};
use egui_charts::theme::Theme;
use serde_json::{Value, json};
use talyx_chart_native::{
    feed::Feed,
    heatmap_view::{ColorMode, Grid, Level, channel_p95, display_columns, heat_rgba},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Message, WireError},
};
const BIPOLAR: &str = include_str!("fixtures/liquidation_heatmap_bipolar_golden.ndjson");
const INTENSITY: &str = include_str!("fixtures/liquidation_heatmap_intensity_golden.ndjson");
const REPLAY: &str = include_str!("fixtures/liquidation_heatmap_replay_golden.ndjson");
fn frames(input: &str) -> Vec<Value> {
    input
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn apply(feed: &mut Feed, scene: &mut ChartScene, value: Value) -> Result<SceneUpdate, WireError> {
    let Message::Frame(frame) = wire::parse(value.to_string().as_bytes())? else {
        panic!()
    };
    let mut batch = FeedBatch::new(feed);
    batch.apply(feed, frame)?;
    Ok(scene.sync_batch(feed, batch))
}
fn loaded(input: &str) -> (Feed, ChartScene) {
    let mut f = Feed::default();
    let mut s = ChartScene::new();
    for frame in frames(input) {
        apply(&mut f, &mut s, frame).unwrap();
    }
    (f, s)
}
fn p95(v: &Value) -> [f64; 3] {
    ["total", "long", "short"].map(|k| v[k].as_f64().unwrap())
}
fn rgba(s: &str) -> Option<[u8; 4]> {
    if s == "transparent" {
        return None;
    }
    let vals = s
        .strip_prefix("rgba(")
        .unwrap()
        .strip_suffix(')')
        .unwrap()
        .split(',')
        .map(|p| p.parse::<f64>().unwrap())
        .collect::<Vec<_>>();
    Some([
        vals[0] as u8,
        vals[1] as u8,
        vals[2] as u8,
        (vals[3] * 255.).round() as u8,
    ])
}
#[test]
fn actual_backend_grid_replace_append_and_replay_payloads_preserved() {
    for (input, mode, n) in [
        (BIPOLAR, ColorMode::Bipolar, 43),
        (INTENSITY, ColorMode::Intensity, 43),
        (REPLAY, ColorMode::Bipolar, 23),
    ] {
        let values = frames(input);
        let matches = values
            .iter()
            .filter(|f| f.get("heatmapGrid").is_some())
            .collect::<Vec<_>>();
        assert_eq!(matches.len(), 2);
        let a = Grid::parse(matches[0]["heatmapGrid"].clone()).unwrap();
        let b = Grid::parse(matches[1]["heatmapGrid"].clone()).unwrap();
        assert_eq!(b.columns.len(), a.columns.len() + 1);
        assert_eq!(b.color_mode, mode);
        assert!(b.cells() > 1000);
        let (f, s) = loaded(input);
        assert_eq!(f.closed().len(), n);
        assert!(s.main_series_matches_feed(&f));
        let data = &f.indicators["lh"];
        assert_eq!(data.heatmap.as_deref(), Some(&b));
        assert_eq!(data.heatmap_replay, f.replay);
        assert!(!data.rich_outputs_pending);
        assert_eq!(s.estimated_heatmaps(), 1);
        assert_eq!(s.pending_outputs(), 0);
        if f.replay {
            assert!(b.columns.last().unwrap().time <= f.replay_at.unwrap());
        }
    }
}
#[test]
fn original_web_p95_color_and_dense_peak_render_reference() {
    let reference: Value = serde_json::from_str(include_str!(
        "fixtures/liquidation_heatmap_render_reference.json"
    ))
    .unwrap();
    let grid = |mode: &str| {
        let input = match mode {
            "bipolar" => BIPOLAR,
            "intensity" => INTENSITY,
            _ => REPLAY,
        };
        let final_frame = frames(input)
            .into_iter()
            .filter(|e| e.get("heatmapGrid").is_some())
            .last()
            .unwrap();
        Grid::parse(final_frame["heatmapGrid"].clone()).unwrap()
    };
    for c in reference["grids"].as_array().unwrap() {
        let g = grid(c["mode"].as_str().unwrap());
        let x = channel_p95(&g.columns);
        let y = p95(&c["p95"]);
        for (a, b) in x.into_iter().zip(y) {
            assert!((a - b).abs() <= b * 1e-12);
        }
    }
    for c in reference["colorCases"].as_array().unwrap() {
        let mode: ColorMode = serde_json::from_value(c["mode"].clone()).unwrap();
        let l: Level = serde_json::from_value(c["level"].clone()).unwrap();
        assert_eq!(
            heat_rgba(mode, &l, p95(&c["p95"]), c["dark"].as_bool().unwrap()),
            rgba(c["expected"].as_str().unwrap()),
            "{c}"
        );
    }
    for c in reference["columnCases"].as_array().unwrap() {
        let g = grid(c["mode"].as_str().unwrap());
        let input = g
            .columns
            .iter()
            .zip(c["xs"].as_array().unwrap())
            .map(|(col, x)| (col, x.as_f64().unwrap() as f32))
            .collect::<Vec<_>>();
        let actual = display_columns(
            &input,
            c["spacing"].as_f64().unwrap() as f32,
            c["width"].as_f64().unwrap() as f32,
        );
        let expected = c["expected"].as_array().unwrap();
        assert_eq!(actual.len(), expected.len(), "{c}");
        for (a, e) in actual.iter().zip(expected) {
            assert_eq!(a.x, e["x"].as_f64().unwrap() as f32);
            assert_eq!(a.width, e["colW"].as_f64().unwrap() as f32);
            let mut rows = e["levels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| Level {
                    price: l["price"].as_f64().unwrap(),
                    long_qty: l["longQty"].as_f64().unwrap(),
                    short_qty: l["shortQty"].as_f64().unwrap(),
                })
                .collect::<Vec<_>>();
            rows.sort_by(|a, b| a.price.total_cmp(&b.price));
            assert_eq!(a.levels, rows);
        }
    }
}
fn walk(s: &Shape, palette: &[Color32], count: &mut usize, text: &mut bool) {
    match s {
        Shape::Vec(v) => {
            for s in v {
                walk(s, palette, count, text);
            }
        }
        Shape::Rect(r) => {
            if palette.contains(&r.fill) {
                *count += 1;
            }
        }
        Shape::Text(t) => {
            *text |= t.galley.text().contains("Estimated liquidation clusters");
        }
        _ => {}
    }
}
fn paint(
    f: &Feed,
    s: &mut ChartScene,
    available: bool,
    theme: &Theme,
    palette: &[Color32],
) -> (usize, bool) {
    s.prepare_paint(f, theme, None, available);
    s.chart.set_visible_bars(f.closed().len() + 3);
    let ctx = egui::Context::default();
    let mut result = (0, false);
    for _ in 0..4 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                ..Default::default()
            },
            |ui| {
                s.chart.show(ui);
            },
        );
        result = (0, false);
        for c in &output.shapes {
            walk(&c.shape, palette, &mut result.0, &mut result.1);
        }
    }
    result
}
use egui::Rect;
#[test]
fn native_price_pane_paint_and_owned_view_lifecycle() {
    for input in [BIPOLAR, INTENSITY] {
        let (mut f, mut s) = loaded(input);
        let g = f.indicators["lh"].heatmap.as_ref().unwrap().clone();
        let norm = channel_p95(&g.columns);
        let colors = |dark| {
            g.columns
                .iter()
                .flat_map(|c| c.levels.iter())
                .filter_map(|l| heat_rgba(g.color_mode, l, norm, dark))
                .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
                .collect::<Vec<_>>()
        };
        let dark = colors(true);
        let light = colors(false);
        let (a, text) = paint(&f, &mut s, true, &Theme::dark(), &dark);
        assert!(a > 20 && text, "{a} {text}");
        let (a, text) = paint(&f, &mut s, true, &Theme::light(), &light);
        assert!(a > 20 && text, "{a} {text}");
        assert_eq!(paint(&f, &mut s, false, &Theme::dark(), &dark), (0, false));
        assert_eq!(s.estimated_heatmaps(), 0);
        assert!(paint(&f, &mut s, true, &Theme::dark(), &dark).0 > 20);
        let mut doc = frames(input)[0].clone();
        doc["revision"] = json!(2);
        doc["document"]["indicators"][0]["visible"] = json!(false);
        apply(&mut f, &mut s, doc.clone()).unwrap();
        assert_eq!(paint(&f, &mut s, true, &Theme::dark(), &dark), (0, false));
        assert_eq!(
            f.indicators["lh"].heatmap.as_ref().unwrap().as_ref(),
            g.as_ref()
        );
        doc["revision"] = json!(3);
        doc["document"]["indicators"][0]["visible"] = json!(true);
        apply(&mut f, &mut s, doc.clone()).unwrap();
        assert!(paint(&f, &mut s, true, &Theme::dark(), &dark).0 > 20);
        doc["revision"] = json!(4);
        doc["document"]["indicators"] = json!([]);
        apply(&mut f, &mut s, doc).unwrap();
        assert_eq!(paint(&f, &mut s, true, &Theme::dark(), &dark), (0, false));
        assert!(!f.indicators.contains_key("lh"));
        assert!(s.main_series_matches_feed(&f));
    }
}
#[test]
fn malformed_wrong_scope_reset_and_replay_cannot_retain_or_show_foreign_grid() {
    let (mut f, mut s) = loaded(BIPOLAR);
    let original = f.indicators["lh"].heatmap.as_ref().unwrap().clone();
    let final_frame = frames(BIPOLAR)
        .into_iter()
        .filter(|e| e.get("heatmapGrid").is_some())
        .last()
        .unwrap();
    for (ptr, bad) in [
        ("/heatmapGrid/colorMode", json!("other")),
        ("/heatmapGrid/priceStep", json!(0)),
        ("/heatmapGrid/columns/0/levels/0/longQty", json!(-1)),
        ("/heatmapGrid/columns/0/levels/0/price", json!(0)),
        ("/op", json!("append")),
    ] {
        let mut frame = final_frame.clone();
        *frame.pointer_mut(ptr).unwrap() = bad;
        assert!(
            matches!(apply(&mut f, &mut s, frame), Err(WireError::InvalidHeatmap)),
            "{ptr}"
        );
        assert!(std::sync::Arc::ptr_eq(
            f.indicators["lh"].heatmap.as_ref().unwrap(),
            &original
        ));
    }
    let mut bad = final_frame.clone();
    bad["heatmapGrid"]["columns"][1]["time"] = bad["heatmapGrid"]["columns"][0]["time"].clone();
    assert!(apply(&mut f, &mut s, bad).is_err());
    let mut bad = final_frame.clone();
    bad["instanceId"] = json!("foreign");
    assert_eq!(apply(&mut f, &mut s, bad).unwrap(), SceneUpdate::Unchanged);
    assert!(!f.indicators.contains_key("foreign"));
    let mut bad = final_frame.clone();
    bad["replay"] = json!(true);
    assert_eq!(apply(&mut f, &mut s, bad).unwrap(), SceneUpdate::Unchanged);
    assert!(std::sync::Arc::ptr_eq(
        f.indicators["lh"].heatmap.as_ref().unwrap(),
        &original
    ));
    // Replay switch retires the non-replay model; old grid cannot be reused.
    apply(
        &mut f,
        &mut s,
        json!({"type":"replay","active":true,"at":f_time(&original),"end":false}),
    )
    .unwrap();
    assert!(f.indicators.get("lh").is_none_or(|d| d.heatmap.is_none()));
    assert_eq!(s.estimated_heatmaps(), 0);
    assert_eq!(
        apply(&mut f, &mut s, final_frame.clone()).unwrap(),
        SceneUpdate::Unchanged
    );
    f.await_replace();
    let mut batch = FeedBatch::new(&f);
    batch.mark_reset();
    s.sync_batch(&f, batch);
    assert_eq!(s.estimated_heatmaps(), 0);
    for x in frames(REPLAY) {
        apply(&mut f, &mut s, x).unwrap();
    }
    assert!(f.replay && s.estimated_heatmaps() == 1);
    let replay_frame = frames(REPLAY)
        .into_iter()
        .filter(|e| e.get("heatmapGrid").is_some())
        .last()
        .unwrap();
    let mut reset = frames(REPLAY)[2].clone();
    reset["replay"] = json!(true);
    apply(&mut f, &mut s, reset).unwrap();
    assert!(f.indicators.get("lh").is_none_or(|d| d.heatmap.is_none()));
    assert_eq!(s.estimated_heatmaps(), 0);
    apply(&mut f, &mut s, replay_frame).unwrap();
    apply(
        &mut f,
        &mut s,
        json!({"type":"indicator_error","instanceId":"lh","message":"unavailable"}),
    )
    .unwrap();
    assert_eq!(s.estimated_heatmaps(), 0);
}
fn f_time(g: &Grid) -> i64 {
    g.columns[5].time
}
