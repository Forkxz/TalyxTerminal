use eframe::egui;
use egui_charts::{model::LogicalRange, theme::Theme};
use serde_json::{Value, json};
use talyx_chart_native::{
    crosshair_sync::{LayoutCrosshair, Placement, PointerSample, PriceKey, bar_at},
    scene::{FeedBatch, SceneUpdate},
    wire::Document,
};

#[path = "support/layout_fixture.rs"]
mod layout_fixture;
use layout_fixture::{Pane, frame, make_coarse, rows, slice_bars};
fn reference() -> Value {
    serde_json::from_str(include_str!("fixtures/crosshair_reference.json")).unwrap()
}
struct Pair {
    left: Pane,
    right: Pane,
    layout: LayoutCrosshair,
    enabled: bool,
}
struct Painted {
    output: egui::FullOutput,
    placements: [Option<Placement>; 2],
    samples: Vec<PointerSample>,
    repaint: bool,
}
impl Pair {
    fn new(basis: Option<&str>, subset: Option<&[usize]>) -> Self {
        Self {
            left: Pane::new("left", None, None),
            right: Pane::new("right", basis, subset),
            layout: LayoutCrosshair::default(),
            enabled: true,
        }
    }
    fn render(&mut self, ctx: &egui::Context, events: Vec<egui::Event>) -> Painted {
        let theme = Theme::dark();
        egui_charts::theme::apply_to_egui(ctx, &theme);
        self.left
            .scene
            .prepare_paint(&self.left.feed, &theme, None, true);
        self.right
            .scene
            .prepare_paint(&self.right.feed, &theme, None, true);
        let a = self.left.scene.crosshair_member(&self.left.feed, true);
        let b = self.right.scene.crosshair_member(&self.right.feed, true);
        self.layout
            .configure(self.enabled, a.clone().into_iter().chain(b.clone()));
        let pa = self.left.scene.apply_layout_crosshair(
            &self.left.feed,
            true,
            a.as_ref().and_then(|m| self.layout.for_peer(m)),
        );
        let pb = self.right.scene.apply_layout_crosshair(
            &self.right.feed,
            true,
            b.as_ref().and_then(|m| self.layout.for_peer(m)),
        );
        let mut samples = Vec::new();
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                samples.clear(); // egui may discard/re-render an intermediate pass
                ui.label("TALYX / CHART   Offline layout fixture — linked crosshair");
                ui.columns(2, |cols| {
                    for (i, pane) in [&mut self.left, &mut self.right].into_iter().enumerate() {
                        cols[i].label(if i == 0 {
                            "Source · physical pointer"
                        } else {
                            "Receiver · shared Chart scene"
                        });
                        let response = pane.scene.show(&mut cols[i]);
                        if let Some(sample) =
                            pane.scene.crosshair_sample(&pane.feed, &response, true)
                        {
                            samples.push(sample);
                        }
                        for _ in pane.scene.chart.drain_events() {}
                    }
                });
            },
        );
        let repaint = self.layout.publish_frame(samples.clone());
        if repaint {
            ctx.request_repaint();
        }
        Painted {
            output,
            placements: [pa, pb],
            samples,
            repaint,
        }
    }
}

#[test]
fn original_web_price_identity_and_canonical_time_interval_reference() {
    let reference = reference();
    let base: Document = serde_json::from_value(rows()[0]["document"].clone()).unwrap();
    let base_key = PriceKey::from_document(&base).unwrap();
    for item in reference["keys"].as_array().unwrap() {
        let doc = serde_json::from_value(item["doc"].clone()).unwrap();
        let key = PriceKey::from_document(&doc).unwrap();
        assert_eq!(key.web_key(), item["key"].as_str().unwrap(), "{item}");
        assert_eq!(key == base_key, item["same"].as_bool().unwrap());
    }
    let chosen: Vec<usize> = reference["indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect();
    let pane = Pane::new("gaps", None, Some(&chosen));
    for v in reference["cases"].as_array().unwrap() {
        let result = v["time"]
            .as_i64()
            .and_then(|time| bar_at(&pane.feed, time))
            .map(|(i, _)| i as u64);
        assert_eq!(result, v["full"]["index"].as_u64(), "{v}");
    }
    // Original time placement never substitutes a future bar or a gap.
    assert_eq!(pane.feed.closed().len(), 6);
}

fn warm(pair: &mut Pair, ctx: &egui::Context) {
    for _ in 0..3 {
        pair.render(ctx, vec![]);
    }
}
fn point_sample(pair: &mut Pair, ctx: &egui::Context, index: usize) -> PointerSample {
    let point = pair.left.point(index);
    let painted = pair.render(ctx, vec![egui::Event::PointerMoved(point)]);
    assert_eq!(painted.samples.len(), 1, "only physical source may emit");
    assert!(
        painted.repaint,
        "changed pointer needs one follow-up repaint"
    );
    assert_eq!(
        painted.placements[1], None,
        "prior frame has no new pointer"
    );
    painted.samples[0].clone()
}
#[test]
fn real_two_scene_pointer_exact_price_and_no_feedback_or_stale_source() {
    let ctx = egui::Context::default();
    let mut pair = Pair::new(None, None);
    warm(&mut pair, &ctx);
    let index = 146;
    let sample = point_sample(&mut pair, &ctx, index);
    assert_eq!(sample.time(), pair.left.feed.closed()[index].time);
    let price = sample.price().expect("actual price-pane pointer");
    // Read-only target lies on the comparable scale; price is exactly the
    // physical pointer value, not an OHLC close.
    let painted = pair.render(&ctx, vec![]);
    assert_eq!(painted.samples.len(), 1, "sync receiver must not emit");
    assert_eq!(painted.placements[0], None);
    assert_eq!(
        painted.placements[1],
        Some(Placement::Price {
            index,
            time: sample.time(),
            price
        })
    );
    assert!(painted.output.shapes.len() > 100);
    assert!(
        !painted.repaint,
        "stationary pointer must not force continuous repaint"
    );

    // Pointer departure clears the next dispatch; no retained source.
    let gone = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert!(gone.repaint, "disappearance needs one follow-up repaint");
    let cleared = pair.render(&ctx, vec![]);
    assert_eq!(cleared.placements, [None, None]);
    assert!(!cleared.repaint);

    // A disabled layout may not project any pointer, even if it is over a chart.
    pair.enabled = false;
    pair.render(
        &ctx,
        vec![egui::Event::PointerMoved(pair.left.point(index))],
    );
    assert_eq!(pair.render(&ctx, vec![]).placements, [None, None]);
    pair.enabled = true;
    pair.render(&ctx, vec![]);
    assert!(pair.render(&ctx, vec![]).placements[1].is_some());

    // Retiring and rebuilding the exact same revision generates new membership.
    pair.left.feed.await_replace();
    let mut batch = FeedBatch::new(&pair.left.feed);
    batch.mark_reset();
    let mut data = rows();
    data[0]["document"]["id"] = json!("left");
    for v in data {
        batch.apply(&mut pair.left.feed, frame(v)).unwrap();
    }
    assert_eq!(
        pair.left.scene.sync_batch(&pair.left.feed, batch),
        SceneUpdate::Rebuilt
    );
    let retired = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(retired.placements, [None, None]);
    assert_eq!(pair.render(&ctx, vec![]).placements, [None, None]);

    // A foreign sample from another layout, or duplicate member, cannot route.
    let other = Pane::new("other", None, None);
    let a = pair
        .left
        .scene
        .crosshair_member(&pair.left.feed, true)
        .unwrap();
    let b = pair
        .right
        .scene
        .crosshair_member(&pair.right.feed, true)
        .unwrap();
    let o = other.scene.crosshair_member(&other.feed, true).unwrap();
    pair.layout.configure(true, [a.clone(), b.clone()]);
    pair.layout.publish_frame([sample]); // old generation
    assert!(pair.layout.for_peer(&b).is_none());
    pair.layout.configure(true, [a.clone(), o.clone()]);
    assert!(pair.layout.for_peer(&b).is_none());
    pair.layout
        .configure(true, [a.clone(), a.clone(), b.clone()]);
    assert!(pair.layout.for_peer(&b).is_none());
}

#[test]
fn different_price_identity_outside_scale_gap_and_offscreen_withhold_only_correct_parts() {
    let ctx = egui::Context::default();
    let mut pair = Pair::new(Some("mark"), None);
    warm(&mut pair, &ctx);
    let index = 146;
    let sample = point_sample(&mut pair, &ctx, index);
    let rendered = pair.render(&ctx, vec![]);
    assert_eq!(rendered.samples.len(), 1);
    assert_eq!(
        rendered.placements[1],
        Some(Placement::Vertical {
            index,
            time: sample.time()
        })
    );
    pair.right
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(0., 30.));
    assert_eq!(
        pair.render(&ctx, vec![]).placements[1],
        None,
        "offscreen must clear"
    );

    let ctx = egui::Context::default();
    let mut pair = Pair::new(None, None);
    warm(&mut pair, &ctx);
    let sample = point_sample(&mut pair, &ctx, index);
    pair.right
        .scene
        .chart
        .price_scale_mut()
        .set_range(100000., 100100.);
    pair.render(&ctx, vec![]); // establish actual new scale/viewport
    assert_eq!(
        pair.render(&ctx, vec![]).placements[1],
        Some(Placement::Vertical {
            index,
            time: sample.time()
        })
    );

    let ctx = egui::Context::default();
    let chosen: Vec<_> = (0..160).filter(|i| *i != index).collect();
    let mut pair = Pair::new(None, Some(&chosen));
    warm(&mut pair, &ctx);
    let sample = point_sample(&mut pair, &ctx, index);
    assert!(bar_at(&pair.right.feed, sample.time()).is_none());
    assert_eq!(
        pair.render(&ctx, vec![]).placements[1],
        None,
        "gap never snaps to neighbor"
    );
}

#[test]
fn same_price_scale_different_interval_resolves_target_containing_bar() {
    let ctx = egui::Context::default();
    let mut pair = Pair::new(None, None);
    make_coarse(&mut pair.right);
    warm(&mut pair, &ctx);
    let sample = point_sample(&mut pair, &ctx, 146);
    let (target, bar) = bar_at(&pair.right.feed, sample.time()).unwrap();
    assert_eq!(target, 29);
    assert!(bar.time < sample.time() && sample.time() < bar.close_time);
    let target_time = bar.time;
    let price = sample.price().unwrap();
    assert_eq!(
        pair.render(&ctx, vec![]).placements[1],
        Some(Placement::Price {
            index: target,
            time: target_time,
            price
        })
    );
}

#[test]
fn replay_control_before_matching_rows_and_rewind_retire_scope() {
    let mut pane = Pane::new("replay", None, None);
    let last = pane.feed.closed()[59].time;
    assert!(pane.scene.crosshair_member(&pane.feed, true).is_some());
    pane.update(json!({"type":"replay","active":true,"at":last,"end":false}));
    assert!(!pane.feed.crosshair_window_current());
    assert!(pane.scene.crosshair_member(&pane.feed, true).is_none());
    assert!(bar_at(&pane.feed, last).is_none());
    let mut bars = slice_bars(rows()[1].clone(), &(0..60).collect::<Vec<_>>());
    bars["replay"] = json!(true);
    pane.update(bars);
    assert!(pane.feed.crosshair_window_current());
    assert!(pane.scene.crosshair_member(&pane.feed, true).is_some());
    assert!(bar_at(&pane.feed, last).is_some());
    assert!(bar_at(&pane.feed, pane.feed.closed().last().unwrap().close_time).is_none());
    pane.update(
        json!({"type":"replay","active":true,"at":pane.feed.closed()[19].time,"end":false}),
    );
    assert!(pane.scene.crosshair_member(&pane.feed, true).is_none());
    pane.update(json!({"type":"replay","active":false,"at":null,"end":false}));
    assert!(pane.scene.crosshair_member(&pane.feed, true).is_none());
    pane.update(rows()[1].clone());
    assert!(pane.scene.crosshair_member(&pane.feed, true).is_some());
    assert!(pane.scene.crosshair_member(&pane.feed, false).is_none());
}

#[cfg(all(target_os = "linux", feature = "headless-capture"))]
#[path = "../src/capture.rs"]
mod capture;
#[cfg(all(target_os = "linux", feature = "headless-capture"))]
#[test]
#[ignore = "Explicit actual EGL screenshot fixture"]
fn capture_native_crosshair_pair() {
    let dir = std::path::PathBuf::from(std::env::var_os("TALYX_CROSSHAIR_CAPTURE_DIR").unwrap());
    for (mode, basis) in [("same", None), ("different", Some("mark"))] {
        let ctx = egui::Context::default();
        let mut cap = capture::Capture::new(1440, 900).unwrap();
        let mut pair = Pair::new(basis, None);
        for _ in 0..4 {
            cap.paint(&ctx, pair.render(&ctx, vec![]).output);
        }
        let p = pair.left.point(146);
        cap.paint(
            &ctx,
            pair.render(&ctx, vec![egui::Event::PointerMoved(p)]).output,
        );
        let painted = pair.render(&ctx, vec![]);
        assert_eq!(painted.samples.len(), 1);
        assert!(match (mode, painted.placements[1]) {
            ("same", Some(Placement::Price { .. }))
            | ("different", Some(Placement::Vertical { .. })) => true,
            _ => false,
        });
        cap.paint(&ctx, painted.output);
        cap.png(&dir.join(format!("TalyxChartNative-crosshair-{mode}-Linux.png")))
            .unwrap();
    }
}

#[test]
fn retained_payload_single_close_still_retires_actual_linked_pointer_generation() {
    use egui_charts::widget::SeriesId;
    use std::sync::Arc;
    let ctx = egui::Context::default();
    let mut pair = Pair::new(None, None);
    warm(&mut pair, &ctx);
    let sample = point_sample(&mut pair, &ctx, 146);
    assert!(pair.render(&ctx, vec![]).placements[1].is_some());
    let old = pair
        .left
        .scene
        .crosshair_member(&pair.left.feed, true)
        .unwrap();
    let retained = pair.left.scene.chart.bars(SeriesId::MAIN)[0]
        .payload
        .clone()
        .unwrap();
    let last = pair.left.feed.closed().last().unwrap();
    let time = last.time + 60_000;
    let close = last.close;
    pair.left.update(json!({
        "type":"bars","op":"append","replay":false,
        "time":[time],"closeTime":[time+60_000],
        "open":[close],"high":[close+1.],"low":[close-1.],
        "close":[close],"volume":[null]
    }));
    assert!(Arc::ptr_eq(
        &retained,
        pair.left.scene.chart.bars(SeriesId::MAIN)[0]
            .payload
            .as_ref()
            .unwrap()
    ));
    let now = pair
        .left
        .scene
        .crosshair_member(&pair.left.feed, true)
        .unwrap();
    let peer = pair
        .right
        .scene
        .crosshair_member(&pair.right.feed, true)
        .unwrap();
    assert_ne!(old, now, "payload reuse must not retain generation");
    pair.layout.configure(true, [now, peer.clone()]);
    pair.layout.publish_frame([sample]);
    assert!(pair.layout.for_peer(&peer).is_none());
    let cleared = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(cleared.placements, [None, None]);
    assert_eq!(pair.render(&ctx, vec![]).placements, [None, None]);
}

#[test]
fn same_drain_close_next_forming_reuse_retires_linked_pointer() {
    use egui_charts::widget::SeriesId;
    use std::sync::Arc;
    let ctx = egui::Context::default();
    let mut pair = Pair::new(None, None);
    warm(&mut pair, &ctx);
    let sample = point_sample(&mut pair, &ctx, 146);
    assert!(pair.render(&ctx, vec![]).placements[1].is_some());
    let old = pair
        .left
        .scene
        .crosshair_member(&pair.left.feed, true)
        .unwrap();
    let retained = pair.left.scene.chart.bars(SeriesId::MAIN)[0]
        .payload
        .clone()
        .unwrap();
    let last = pair.left.feed.closed().last().unwrap();
    let time = last.time + 60_000;
    let price = last.close;
    let mut batch = FeedBatch::new(&pair.left.feed);
    assert!(batch.apply(&mut pair.left.feed,frame(json!({
      "type":"bars","op":"append","replay":false,"time":[time],"closeTime":[time+60_000],
      "open":[price],"high":[price+1.],"low":[price-1.],"close":[price],"volume":[null]
    }))).unwrap());
    assert!(
        batch
            .apply(
                &mut pair.left.feed,
                frame(json!({
                  "type":"update","replay":false,"bar":{"time":time+60_000,"closeTime":time+120_000,
                    "open":price,"high":price+1.,"low":price-1.,"close":price+0.5,"volume":null}
                }))
            )
            .unwrap()
    );
    assert_eq!(
        pair.left.scene.sync_batch(&pair.left.feed, batch),
        SceneUpdate::Rebuilt
    );
    assert!(pair.left.scene.main_series_matches_feed(&pair.left.feed));
    assert!(Arc::ptr_eq(
        &retained,
        pair.left.scene.chart.bars(SeriesId::MAIN)[0]
            .payload
            .as_ref()
            .unwrap()
    ));
    let now = pair
        .left
        .scene
        .crosshair_member(&pair.left.feed, true)
        .unwrap();
    let peer = pair
        .right
        .scene
        .crosshair_member(&pair.right.feed, true)
        .unwrap();
    assert_ne!(old, now);
    pair.layout.configure(true, [now, peer.clone()]);
    pair.layout.publish_frame([sample]);
    assert!(pair.layout.for_peer(&peer).is_none());
    assert_eq!(
        pair.render(&ctx, vec![egui::Event::PointerGone]).placements,
        [None, None]
    );
    let next = pair.render(&ctx, vec![]);
    assert_eq!(next.placements, [None, None]);
    assert!(!next.repaint);
}
