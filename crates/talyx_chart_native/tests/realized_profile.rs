use eframe::egui::{self, Color32, Shape};
use egui_charts::theme::Theme;
use serde_json::{Value, json};
use talyx_chart_native::{
    feed::Feed,
    realized_profile::{Dock, Profile, Row, Side, profile_rects},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Message, WireError},
};
const LEFT: &str = include_str!("fixtures/realized_profile_left_golden.ndjson");
const RIGHT: &str = include_str!("fixtures/realized_profile_right_golden.ndjson");
const VISIBLE: &str = include_str!("fixtures/realized_profile_visible_golden.ndjson");
const REPLAY: &str = include_str!("fixtures/realized_profile_replay_golden.ndjson");
fn frames(raw: &str) -> Vec<Value> {
    raw.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn apply(f: &mut Feed, s: &mut ChartScene, v: Value) -> Result<SceneUpdate, WireError> {
    let Message::Frame(frame) = wire::parse(v.to_string().as_bytes())? else {
        panic!()
    };
    let mut b = FeedBatch::new(f);
    b.apply(f, frame)?;
    Ok(s.sync_batch(f, b))
}
fn loaded(raw: &str) -> (Feed, ChartScene) {
    let (mut f, mut s) = (Feed::default(), ChartScene::new());
    for x in frames(raw) {
        apply(&mut f, &mut s, x).unwrap();
    }
    (f, s)
}
fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= a.abs().max(b.abs()).max(1.) * 1e-10,
        "{a} != {b}"
    );
}
fn parsed(v: &Value) -> Profile {
    Profile::parse(
        v["profileRows"].clone(),
        v["profileDock"].as_str().map(str::to_owned),
        Some(v["profileColors"].clone()),
        Some(v["profileWindow"].clone()),
    )
    .unwrap()
}
#[test]
fn real_backend_fixed_visible_replay_exact_tick_only_rows() {
    for (raw, n, dock) in [
        (LEFT, 50, Dock::Left),
        (RIGHT, 50, Dock::Right),
        (VISIBLE, 50, Dock::Left),
        (REPLAY, 24, Dock::Right),
    ] {
        let (f, s) = loaded(raw);
        let final_frame = frames(raw).pop().unwrap();
        let expected = parsed(&final_frame);
        assert_eq!(f.closed().len(), n);
        assert!(s.main_series_matches_feed(&f));
        assert_eq!(expected.dock, dock);
        assert_eq!(expected.rows.len(), 32);
        let data = &f.indicators["rl"];
        assert_eq!(data.profile.as_deref(), Some(&expected));
        assert_eq!(data.profile_replay, f.replay);
        assert!(!data.rich_outputs_pending);
        assert_eq!(s.realized_profiles(), 1);
        assert_eq!(s.pending_outputs(), 0);
        if f.replay {
            assert!(
                expected.window.as_ref().unwrap().cutoff_ms.unwrap()
                    < f.closed().last().unwrap().close_time
            );
        }
        if raw == VISIBLE {
            let initial = frames(raw)[3].clone();
            assert_ne!(initial["profileRows"], final_frame["profileRows"]);
        }
    }
    let (f, _) = loaded(RIGHT);
    let [l, s] = f.indicators["rl"]
        .profile
        .as_ref()
        .unwrap()
        .colors(&Theme::dark());
    assert_eq!(l, Color32::from_rgba_unmultiplied(232, 89, 138, 204));
    assert_eq!(s, Color32::from_rgba_unmultiplied(99, 210, 255, 153));
}
#[test]
fn direct_original_ts_profile_geometry_including_docks_clip_and_fallback() {
    let r: Value = serde_json::from_str(include_str!(
        "fixtures/realized_profile_render_reference.json"
    ))
    .unwrap();
    assert_eq!(r["sourceSha256"].as_str().unwrap().len(), 64);
    for c in r["cases"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let edge = name == "edge";
        let rows: Vec<Row> = if edge {
            serde_json::from_value(c["rows"].clone()).unwrap()
        } else {
            let raw = match name {
                "left" => LEFT,
                "right" => RIGHT,
                "visible" => VISIBLE,
                _ => REPLAY,
            };
            parsed(&frames(raw).pop().unwrap()).rows
        };
        let dock = serde_json::from_value::<Dock>(c["dock"].clone()).unwrap();
        let out = profile_rects(
            &rows,
            c["width"].as_f64().unwrap(),
            c["height"].as_f64().unwrap(),
            dock,
            c["widthRatio"].as_f64().unwrap(),
            |p| {
                if edge && p == 50010. {
                    None
                } else {
                    Some(400. - (p - 50000.) * if edge { 2. } else { 0.5 })
                }
            },
        );
        let e = c["expected"].as_array().unwrap();
        assert_eq!(out.len(), e.len(), "{name} {dock:?}");
        for (a, b) in out.iter().zip(e) {
            for (x, k) in [
                (a.x, "x"),
                (a.y, "y"),
                (a.width, "width"),
                (a.height, "height"),
            ] {
                close(x, b[k].as_f64().unwrap());
            }
            assert_eq!(
                a.side,
                if b["side"] == "long" {
                    Side::Long
                } else {
                    Side::Short
                }
            );
        }
    }
}
fn shape(s: &Shape, palette: &[Color32], count: &mut usize, label: &mut bool, waiting: &mut bool) {
    match s {
        Shape::Vec(v) => v
            .iter()
            .for_each(|s| shape(s, palette, count, label, waiting)),
        Shape::Rect(r) => {
            if palette.contains(&r.fill) {
                *count += 1;
            }
        }
        Shape::Text(t) => {
            *label |= t.galley.text().contains("Realized liquidation profile");
            *waiting |= t
                .galley
                .text()
                .contains("waiting for matching backend view");
        }
        _ => {}
    }
}
fn paint(
    f: &Feed,
    s: &mut ChartScene,
    theme: &Theme,
    active: bool,
    visible: usize,
    palette: &[Color32],
) -> (usize, bool, bool) {
    s.prepare_paint(f, theme, None, active);
    s.chart.set_visible_bars(visible);
    let ctx = egui::Context::default();
    let mut out = (0, false, false);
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
                s.show(ui);
            },
        );
        out = (0, false, false);
        for c in &frame.shapes {
            shape(&c.shape, palette, &mut out.0, &mut out.1, &mut out.2);
        }
    }
    out
}
#[test]
fn actual_native_docks_colors_replay_visible_match_and_hide() {
    for raw in [LEFT, RIGHT, REPLAY] {
        let (mut f, mut s) = loaded(raw);
        let p = f.indicators["rl"].profile.as_ref().unwrap().clone();
        let theme = Theme::dark();
        let pal = p.colors(&theme);
        let out = paint(&f, &mut s, &theme, true, f.closed().len() + 4, &pal);
        assert!(out.0 >= 10 && out.1 && !out.2, "{out:?}");
        assert_eq!(
            paint(&f, &mut s, &theme, false, f.closed().len() + 4, &pal),
            (0, false, false)
        );
        let mut d = frames(raw)[0].clone();
        d["revision"] = json!(2);
        d["document"]["indicators"][0]["visible"] = json!(false);
        apply(&mut f, &mut s, d.clone()).unwrap();
        assert_eq!(paint(&f, &mut s, &theme, true, 50, &pal), (0, false, false));
        d["revision"] = json!(3);
        d["document"]["indicators"][0]["visible"] = json!(true);
        apply(&mut f, &mut s, d).unwrap();
        assert!(paint(&f, &mut s, &theme, true, 50, &pal).0 > 0);
        assert_eq!(
            f.indicators["rl"].profile.as_ref().unwrap().as_ref(),
            p.as_ref()
        );
    }
    let (f, mut s) = loaded(VISIBLE);
    let theme = Theme::dark();
    let palette = f.indicators["rl"].profile.as_ref().unwrap().colors(&theme);
    let wide = paint(&f, &mut s, &theme, true, 60, &palette);
    assert!(wide.0 > 10 && wide.1 && !wide.2, "wide: {wide:?}");
    let narrow = paint(&f, &mut s, &theme, true, 10, &palette);
    assert_eq!(
        narrow,
        (0, false, true),
        "visible profile may not be drawn from wrong viewport"
    );
}
#[test]
fn malformed_scope_window_legacy_replay_and_canonical_changes_fail_closed() {
    let (mut f, mut s) = loaded(LEFT);
    let old = f.indicators["rl"].profile.as_ref().unwrap().clone();
    let final_frame = frames(LEFT).pop().unwrap();
    for (ptr, bad) in [
        ("/profileRows/0/longUsd", json!(-1)),
        ("/profileRows/0/priceHigh", json!(0)),
        ("/profileDock", json!("center")),
        ("/profileColors/long", json!("bogus")),
        ("/profileWindow/endMs", json!(0)),
        ("/op", json!("append")),
    ] {
        let mut v = final_frame.clone();
        *v.pointer_mut(ptr).unwrap() = bad;
        assert!(
            matches!(apply(&mut f, &mut s, v), Err(WireError::InvalidProfile)),
            "{ptr}"
        );
        assert!(std::sync::Arc::ptr_eq(
            f.indicators["rl"].profile.as_ref().unwrap(),
            &old
        ));
    }
    let mut wrong = final_frame.clone();
    wrong["instanceId"] = json!("foreign");
    assert_eq!(
        apply(&mut f, &mut s, wrong).unwrap(),
        SceneUpdate::Unchanged
    );
    let mut wrong = final_frame.clone();
    wrong["replay"] = json!(true);
    assert_eq!(
        apply(&mut f, &mut s, wrong).unwrap(),
        SceneUpdate::Unchanged
    );
    let mut wrong = final_frame.clone();
    wrong["profileWindow"]["cutoffMs"] = json!(1);
    apply(&mut f, &mut s, wrong).unwrap();
    assert_eq!(s.realized_profiles(), 0);
    apply(&mut f, &mut s, final_frame.clone()).unwrap();
    let mut append = frames(LEFT)[2].clone();
    append["op"] = json!("append");
    for key in [
        "time",
        "closeTime",
        "open",
        "high",
        "low",
        "close",
        "volume",
    ] {
        let val = append[key].as_array().unwrap().last().unwrap().clone();
        append[key] = json!([val]);
    }
    append["time"][0] = json!(f.closed().last().unwrap().close_time);
    append["closeTime"][0] = json!(f.closed().last().unwrap().close_time + 300000);
    apply(&mut f, &mut s, append).unwrap();
    assert!(f.indicators["rl"].profile.is_none());
    assert_eq!(s.realized_profiles(), 0);
    // Old window cannot be reattached after a new closed bar.
    apply(&mut f, &mut s, final_frame).unwrap();
    assert_eq!(s.realized_profiles(), 0);
    let (mut legacy, mut legacy_scene) = loaded(LEFT);
    let mut untagged = frames(LEFT).pop().unwrap();
    untagged.as_object_mut().unwrap().remove("profileWindow");
    apply(&mut legacy, &mut legacy_scene, untagged).unwrap();
    assert_eq!(legacy_scene.realized_profiles(), 0);
    assert_eq!(legacy_scene.pending_outputs(), 1);
    let (mut f, mut s) = loaded(REPLAY);
    let mut old = frames(REPLAY).pop().unwrap();
    old.as_object_mut().unwrap().remove("profileWindow");
    apply(&mut f, &mut s, old).unwrap();
    assert_eq!(s.realized_profiles(), 0);
    let (mut f, mut s) = loaded(VISIBLE);
    let mut old = frames(VISIBLE).pop().unwrap();
    old.as_object_mut().unwrap().remove("profileWindow");
    apply(&mut f, &mut s, old).unwrap();
    assert_eq!(s.realized_profiles(), 0);
    assert_eq!(s.pending_outputs(), 1);
    let mut empty = frames(VISIBLE).pop().unwrap();
    empty["profileRows"] = json!([]);
    apply(&mut f, &mut s, empty).unwrap();
    assert_eq!(s.realized_profiles(), 0);
    let mut d = frames(VISIBLE)[0].clone();
    d["revision"] = json!(3);
    d["document"]["indicators"] = json!([]);
    apply(&mut f, &mut s, d).unwrap();
    assert!(!f.indicators.contains_key("rl"));
}
