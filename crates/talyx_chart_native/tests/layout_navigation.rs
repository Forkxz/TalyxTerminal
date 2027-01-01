use eframe::egui;
use egui_charts::{model::LogicalRange, theme::Theme, widget::ChartEvent};
use serde_json::{Value, json};
use talyx_chart_native::layout_navigation::{
    Applied, Intent, LayoutNavigation, Navigation, Options, TimeRange, centered_range,
    clamp_date_range,
};
#[path = "support/layout_fixture.rs"]
mod layout_fixture;
use layout_fixture::{Pane, make_coarse, rows, slice_bars};

#[test]
fn exact_original_replay_range_and_center_references() {
    let refv: Value =
        serde_json::from_str(include_str!("fixtures/layout_navigation_reference.json")).unwrap();
    for x in refv["dateCases"].as_array().unwrap() {
        let actual = clamp_date_range(
            TimeRange::new(x["from"].as_i64().unwrap(), x["to"].as_i64().unwrap()).unwrap(),
            x["target"].as_i64(),
            x["source"].as_i64(),
        )
        .unwrap();
        assert_eq!(
            actual.from,
            x["expected"]["fromTime"].as_i64().unwrap(),
            "{x}"
        );
        assert_eq!(actual.to, x["expected"]["toTime"].as_i64().unwrap(), "{x}");
    }
    for x in refv["centers"].as_array().unwrap() {
        let (from, to) = centered_range(
            x["at"].as_f64().unwrap(),
            x["from"].as_f64().unwrap(),
            x["to"].as_f64().unwrap(),
            x["bars"].as_u64().unwrap() as usize,
        )
        .unwrap();
        assert!(
            (from - x["expected"]["from"].as_f64().unwrap()).abs() < 1e-9,
            "{x}"
        );
        assert!(
            (to - x["expected"]["to"].as_f64().unwrap()).abs() < 1e-9,
            "{x}"
        );
    }
}

struct Pair {
    left: Pane,
    right: Pane,
    layout: LayoutNavigation,
    options: Options,
    time: f64,
}
struct Painted {
    output: egui::FullOutput,
    applied: [Option<Applied>; 2],
    intents: Vec<Intent>,
    buttons: [egui::Rect; 2],
    repaint: bool,
}
impl Pair {
    fn new(coarse: bool) -> Self {
        let mut pair = Self {
            left: Pane::new("left", None, None),
            right: Pane::new("right", None, None),
            layout: LayoutNavigation::default(),
            options: Options {
                date_range: true,
                time_click: true,
            },
            time: 0.,
        };
        if coarse {
            make_coarse(&mut pair.right);
        }
        pair
    }
    fn render(&mut self, ctx: &egui::Context, input: Vec<egui::Event>) -> Painted {
        self.time += 0.05;
        let theme = Theme::dark();
        egui_charts::theme::apply_to_egui(ctx, &theme);
        for pane in [&mut self.left, &mut self.right] {
            pane.scene.prepare_paint(&pane.feed, &theme, None, true);
        }
        let a = self.left.scene.crosshair_member(&self.left.feed, true);
        let b = self.right.scene.crosshair_member(&self.right.feed, true);
        self.layout
            .configure(self.options, a.clone().into_iter().chain(b.clone()));
        let applied = [
            a.as_ref().and_then(|m| self.layout.take_for(m)).map(|p| {
                self.left
                    .scene
                    .apply_layout_navigation(&self.left.feed, true, p)
            }),
            b.as_ref().and_then(|m| self.layout.take_for(m)).map(|p| {
                self.right
                    .scene
                    .apply_layout_navigation(&self.right.feed, true, p)
            }),
        ];
        let before = [
            self.left.scene.navigation_baseline(&self.left.feed, true),
            self.right.scene.navigation_baseline(&self.right.feed, true),
        ];
        let mut buttons: [Option<egui::Response>; 2] = [None, None];
        let mut responses: [Option<egui::Response>; 2] = [None, None];
        let mut events: [Vec<ChartEvent>; 2] = [vec![], vec![]];
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                time: Some(self.time),
                events: input,
                ..Default::default()
            },
            |ui| {
                ui.label("TALYX / CHART     Offline layout · Date range & time click");
                ui.columns(2, |cols| {
                    for (i, pane) in [&mut self.left, &mut self.right].into_iter().enumerate() {
                        buttons[i] = Some(cols[i].button(if i == 0 {
                            "Left · Latest received"
                        } else {
                            "Right · Latest received"
                        }));
                        responses[i] = Some(pane.scene.show(&mut cols[i]));
                        events[i].extend(pane.scene.chart.drain_events());
                    }
                });
            },
        );
        // Only final-pass responses, one pre-frame baseline, actual widget
        // events accumulated (an earlier discard must not drop a real click).
        let intents = [&self.left, &self.right]
            .into_iter()
            .enumerate()
            .filter_map(|(i, pane)| {
                pane.scene
                    .latest_intent(&pane.feed, true, buttons[i].as_ref()?)
                    .or_else(|| {
                        pane.scene.navigation_intent(
                            &pane.feed,
                            true,
                            before[i].as_ref()?,
                            responses[i].as_ref()?,
                            &events[i],
                        )
                    })
            })
            .collect::<Vec<_>>();
        let repaint = self.layout.publish_frame(intents.clone());
        if repaint {
            ctx.request_repaint();
        }
        Painted {
            output,
            applied,
            intents,
            buttons: buttons.map(|b| b.unwrap().rect),
            repaint,
        }
    }
    fn warm(&mut self, ctx: &egui::Context) {
        for _ in 0..4 {
            self.render(ctx, vec![]);
        }
    }
}
fn wheel(delta: egui::Vec2) -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    }
}
fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}
fn actual_range(pane: &Pane) -> TimeRange {
    let r = pane.scene.chart.visible_time_range().unwrap();
    TimeRange::new(r.from.timestamp_millis(), r.to.timestamp_millis()).unwrap()
}
fn zoom(pair: &mut Pair, ctx: &egui::Context) -> TimeRange {
    let p = pair.left.point(143);
    let first = pair.render(
        ctx,
        vec![egui::Event::PointerMoved(p), wheel(egui::vec2(0., 120.))],
    );
    let mut result = first.intents.iter().find_map(|i| {
        if let Navigation::DateRange(r) = i.navigation() {
            Some(r)
        } else {
            None
        }
    });
    for _ in 0..10 {
        if result.is_some() {
            break;
        }
        let next = pair.render(ctx, vec![]);
        result = next.intents.iter().find_map(|i| {
            if let Navigation::DateRange(r) = i.navigation() {
                Some(r)
            } else {
                None
            }
        });
    }
    result.expect("actual physical wheel moved local date range")
}
#[test]
fn actual_wheel_different_interval_one_shot_and_no_receiver_feedback() {
    let ctx = egui::Context::default();
    let mut pair = Pair::new(true);
    pair.warm(&ctx);
    let previous = actual_range(&pair.left);
    let r = zoom(&mut pair, &ctx);
    assert_ne!(r, previous);
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(next.applied, [None, Some(Applied::Range(r))]);
    assert!(next.output.shapes.len() > 100);
    assert!(next.intents.is_empty());
    let settled = pair.render(&ctx, vec![]);
    assert_eq!(settled.applied, [None, None]);
    assert!(
        !settled.repaint,
        "receiver/programmatic frame must not echo"
    );
    let after = actual_range(&pair.right);
    // The native viewport quantizes by its five-minute slots/plot width.
    assert!(
        (after.from - r.from).abs() < 300_000 && (after.to - r.to).abs() < 300_000,
        "{after:?} vs {r:?}"
    );
    assert_eq!(pair.right.feed.closed().len(), 32);
    // A programmatic viewport change without a user gesture emits nothing.
    pair.left
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(10., 40.));
    assert!(pair.render(&ctx, vec![]).intents.is_empty());
}
#[test]
fn actual_plot_time_click_and_latest_button_no_echo() {
    let ctx = egui::Context::default();
    let mut pair = Pair::new(false);
    pair.warm(&ctx);
    pair.right
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(10., 35.));
    pair.render(&ctx, vec![]);
    let index = 144;
    let p = pair.left.point(index);
    let time = pair.left.feed.closed()[index].time;
    pair.render(&ctx, vec![egui::Event::PointerMoved(p), button(p, true)]);
    let release = pair.render(&ctx, vec![button(p, false)]);
    assert_eq!(
        release
            .intents
            .iter()
            .map(Intent::navigation)
            .collect::<Vec<_>>(),
        vec![Navigation::Center(time)]
    );
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(next.applied, [None, Some(Applied::Center(time))]);
    assert!(next.intents.is_empty());
    assert_eq!(pair.render(&ctx, vec![]).applied, [None, None]);
    // Explicit local latest button fans out to both scenes when sync is enabled.
    pair.left
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(0., 25.));
    pair.right
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(10., 35.));
    let laid = pair.render(&ctx, vec![]);
    let p = laid.buttons[0].center();
    pair.render(&ctx, vec![egui::Event::PointerMoved(p), button(p, true)]);
    let release = pair.render(&ctx, vec![button(p, false)]);
    assert_eq!(
        release
            .intents
            .iter()
            .map(Intent::navigation)
            .collect::<Vec<_>>(),
        vec![Navigation::Latest]
    );
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(
        next.applied,
        [Some(Applied::LatestReceived), Some(Applied::LatestReceived)]
    );
    assert!(next.intents.is_empty());
}
#[test]
fn replay_target_clamp_and_missing_history_demand_without_fetch() {
    let ctx = egui::Context::default();
    let mut pair = Pair::new(false);
    let time = pair.right.feed.closed()[79].time;
    pair.right
        .update(json!({"type":"replay","active":true,"at":time,"end":false}));
    let mut b = slice_bars(rows()[1].clone(), &(0..80).collect::<Vec<_>>());
    b["replay"] = json!(true);
    pair.right.update(b);
    pair.warm(&ctx);
    let r = zoom(&mut pair, &ctx);
    let cutoff = pair.right.feed.closed().last().unwrap().close_time - 1;
    let expected = clamp_date_range(r, Some(cutoff), None).unwrap();
    assert!(expected.to <= cutoff);
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(next.applied[1], Some(Applied::Range(expected)));
    assert_eq!(pair.right.feed.closed().len(), 80);
    assert!(next.intents.is_empty());

    let ctx = egui::Context::default();
    let mut pair = Pair::new(false);
    let mut b = slice_bars(rows()[1].clone(), &(90..160).collect::<Vec<_>>());
    b["hasMoreBefore"] = json!(true);
    pair.right.update(b);
    pair.left
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(10., 40.));
    pair.warm(&ctx);
    let time = pair.left.feed.closed()[25].time;
    let p = pair.left.point(25);
    let before = actual_range(&pair.right);
    pair.render(&ctx, vec![egui::Event::PointerMoved(p), button(p, true)]);
    let release = pair.render(&ctx, vec![button(p, false)]);
    assert_eq!(
        release
            .intents
            .iter()
            .map(Intent::navigation)
            .collect::<Vec<_>>(),
        vec![Navigation::Center(time)]
    );
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(
        next.applied[1],
        Some(Applied::HistoryRequired(Navigation::Center(time)))
    );
    assert_eq!(actual_range(&pair.right), before);
}

#[test]
fn queued_navigation_is_retired_on_replacement_and_latest_can_remain_local() {
    use layout_fixture::frame;
    use talyx_chart_native::scene::{FeedBatch, SceneUpdate};
    let ctx = egui::Context::default();
    let mut pair = Pair::new(false);
    pair.warm(&ctx);
    let _r = zoom(&mut pair, &ctx);
    // Source emitted a real wheel intent, but receiver reconnects before
    // delivery. Reuse the same revision with a new canonical generation.
    pair.right.feed.await_replace();
    let mut batch = FeedBatch::new(&pair.right.feed);
    batch.mark_reset();
    let mut data = rows();
    data[0]["document"]["id"] = json!("right");
    for v in data {
        batch.apply(&mut pair.right.feed, frame(v)).unwrap();
    }
    assert_eq!(
        pair.right.scene.sync_batch(&pair.right.feed, batch),
        SceneUpdate::Rebuilt
    );
    assert_eq!(
        pair.render(&ctx, vec![egui::Event::PointerGone]).applied,
        [None, None]
    );
    pair.options = Options {
        date_range: false,
        time_click: false,
    };
    pair.left
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(5., 30.));
    pair.right
        .scene
        .chart
        .set_visible_logical_range(LogicalRange::new(5., 30.));
    let laid = pair.render(&ctx, vec![]);
    let right = actual_range(&pair.right);
    let p = laid.buttons[0].center();
    pair.render(&ctx, vec![egui::Event::PointerMoved(p), button(p, true)]);
    let release = pair.render(&ctx, vec![button(p, false)]);
    assert_eq!(
        release
            .intents
            .iter()
            .map(Intent::navigation)
            .collect::<Vec<_>>(),
        vec![Navigation::Latest]
    );
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(next.applied, [Some(Applied::LatestReceived), None]);
    assert_eq!(actual_range(&pair.right), right);
}

#[cfg(all(target_os = "linux", feature = "headless-capture"))]
#[path = "../src/capture.rs"]
mod capture;
#[cfg(all(target_os = "linux", feature = "headless-capture"))]
#[test]
#[ignore = "Explicit actual native EGL screenshot"]
fn capture_native_layout_date_range() {
    let output = std::path::PathBuf::from(std::env::var_os("TALYX_NAVIGATION_CAPTURE").unwrap());
    let ctx = egui::Context::default();
    let mut cap = capture::Capture::new(1440, 900).unwrap();
    let mut pair = Pair::new(true);
    for _ in 0..4 {
        cap.paint(&ctx, pair.render(&ctx, vec![]).output);
    }
    let p = pair.left.point(143);
    let first = pair.render(
        &ctx,
        vec![egui::Event::PointerMoved(p), wheel(egui::vec2(0., 120.))],
    );
    let mut r = first.intents.iter().find_map(|i| {
        if let Navigation::DateRange(r) = i.navigation() {
            Some(r)
        } else {
            None
        }
    });
    cap.paint(&ctx, first.output);
    for _ in 0..10 {
        if r.is_some() {
            break;
        }
        let next = pair.render(&ctx, vec![]);
        r = next.intents.iter().find_map(|i| {
            if let Navigation::DateRange(r) = i.navigation() {
                Some(r)
            } else {
                None
            }
        });
        cap.paint(&ctx, next.output);
    }
    let r = r.unwrap();
    let next = pair.render(&ctx, vec![egui::Event::PointerGone]);
    assert_eq!(next.applied[1], Some(Applied::Range(r)));
    cap.paint(&ctx, next.output);
    cap.paint(&ctx, pair.render(&ctx, vec![]).output);
    cap.png(&output).unwrap();
}
