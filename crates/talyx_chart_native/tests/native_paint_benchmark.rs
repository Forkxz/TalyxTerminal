//! Deliberately opt-in, reproducible CPU-only baseline. No provider, Host,
//! network, wall-time regression threshold or Electron/GPU comparison.
use eframe::egui;
use egui_charts::theme::Theme;
use std::{hint::black_box, time::Instant};
use talyx_chart_native::{
    feed::{Feed, MAX_BARS},
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Bar, BarColumns, BarsFrame, Frame, Message, Operation},
};

const START: i64 = 1_700_000_000_000;
const STEP: i64 = 60_000;
const DOCUMENT: &str = include_str!("fixtures/alert_chart_fixture.ndjson");

fn row(i: usize, delta: f64) -> Bar {
    let time = START + i as i64 * STEP;
    let open = 100. + (i % 127) as f64 * 0.025;
    let close = open + delta;
    Bar {
        time,
        close_time: time + STEP,
        open,
        high: open.max(close) + 0.5,
        low: open.min(close) - 0.5,
        close,
        volume: Some((i % 300 + 1) as f64),
        source_time: None,
    }
}
fn rows(op: Operation, from: usize, end: usize) -> Frame {
    let data: Vec<_> = (from..end).map(|i| row(i, 0.1)).collect();
    Frame::Bars(Box::new(BarsFrame {
        op,
        replay: false,
        start: None,
        price_format: None,
        has_more_before: false,
        has_more_after: false,
        limit_reached: false,
        partial: false,
        live_only: false,
        window_rows: None,
        box_size: None,
        columns: BarColumns {
            time: data.iter().map(|b| b.time).collect(),
            close_time: data.iter().map(|b| b.close_time).collect(),
            open: data.iter().map(|b| b.open).collect(),
            high: data.iter().map(|b| b.high).collect(),
            low: data.iter().map(|b| b.low).collect(),
            close: data.iter().map(|b| b.close).collect(),
            volume: data.iter().map(|b| b.volume).collect(),
            source_time: None,
        },
    }))
}
type Sample = (f64, f64, usize, usize); // reducer+sync ms, paint+tessellate ms, shapes, primitives
fn measure(
    f: &mut Feed,
    s: &mut ChartScene,
    ctx: &egui::Context,
    frames: Vec<Frame>,
    expected: SceneUpdate,
) -> Sample {
    let start = Instant::now();
    let mut batch = FeedBatch::new(f);
    for frame in frames {
        assert!(batch.apply(f, frame).unwrap());
    }
    assert_eq!(s.sync_batch(f, batch), expected);
    let reducer_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    s.prepare_paint(f, &Theme::dark(), None, true);
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 760.),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                s.show(ui);
            });
        },
    );
    let count = out.shapes.len();
    let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
    let paint_ms = start.elapsed().as_secs_f64() * 1000.;
    assert!(count > 0 && !primitives.is_empty());
    assert!(s.main_series_matches_feed(f));
    assert_eq!(s.backend_plots(), 0);
    assert_eq!(s.script_objects(), 0);
    black_box(&primitives);
    (reducer_ms, paint_ms, count, primitives.len())
}
fn stats(n: usize, phase: &str, samples: &[Sample]) {
    fn percentiles(mut values: Vec<f64>) -> (f64, f64) {
        values.sort_by(f64::total_cmp);
        let get = |p: f64| values[((p * values.len() as f64).ceil() as usize).max(1) - 1];
        (get(0.5), get(0.95))
    }
    let (r50, r95) = percentiles(samples.iter().map(|s| s.0).collect());
    let (p50, p95) = percentiles(samples.iter().map(|s| s.1).collect());
    println!(
        "BENCH n={n} {phase} samples={} reducer_ms p50={r50:.3} p95={r95:.3} paint+tess_ms p50={p50:.3} p95={p95:.3} shapes={}..{} primitives={}..{}",
        samples.len(),
        samples.iter().map(|s| s.2).min().unwrap(),
        samples.iter().map(|s| s.2).max().unwrap(),
        samples.iter().map(|s| s.3).min().unwrap(),
        samples.iter().map(|s| s.3).max().unwrap()
    );
}
#[test]
#[ignore = "opt-in release-mode CPU paint baseline; no CI timing threshold"]
fn actual_native_cpu_paint_10k_50k() {
    for n in [10_000, MAX_BARS] {
        let document = || match wire::parse(DOCUMENT.lines().next().unwrap().as_bytes()).unwrap() {
            Message::Frame(f) => f,
            _ => panic!("chart document"),
        };
        let mut cold = Vec::new();
        for _ in 0..8 {
            let mut f = Feed::default();
            let mut s = ChartScene::new();
            let ctx = egui::Context::default();
            cold.push(measure(
                &mut f,
                &mut s,
                &ctx,
                vec![document(), rows(Operation::Replace, 0, n)],
                SceneUpdate::Rebuilt,
            ));
            assert_eq!(f.closed().len(), n);
            assert_eq!(f.closed().first().unwrap().time, START);
            assert_eq!(f.closed().last().unwrap().time, row(n - 1, 0.1).time);
        }
        stats(n, "initial_new_scene_and_context", &cold);
        let mut f = Feed::default();
        let mut s = ChartScene::new();
        let ctx = egui::Context::default();
        measure(
            &mut f,
            &mut s,
            &ctx,
            vec![document(), rows(Operation::Replace, 0, n)],
            SceneUpdate::Rebuilt,
        );
        let mut forming = Vec::new();
        // Prime the forming slot before timing repeated same-time updates.
        measure(
            &mut f,
            &mut s,
            &ctx,
            vec![Frame::Update {
                bar: row(n, 0.1),
                replay: false,
            }],
            SceneUpdate::Incremental,
        );
        for i in 0..40 {
            let b = row(n, 0.01 + i as f64 * 0.002);
            forming.push(measure(
                &mut f,
                &mut s,
                &ctx,
                vec![Frame::Update {
                    bar: b.clone(),
                    replay: false,
                }],
                SceneUpdate::Incremental,
            ));
            assert_eq!(f.forming().unwrap(), &b);
            assert_eq!(f.closed().len(), n);
        }
        stats(n, "same_time_forming", &forming);
        let mut append = Vec::new();
        for i in n..n + 40 {
            append.push(measure(
                &mut f,
                &mut s,
                &ctx,
                vec![rows(Operation::Append, i, i + 1)],
                SceneUpdate::Rebuilt,
            ));
            let retained = (i + 1).min(MAX_BARS);
            assert_eq!(f.closed().len(), retained);
            assert_eq!(
                f.closed().first().unwrap().time,
                row(i + 1 - retained, 0.1).time
            );
            assert_eq!(f.closed().last().unwrap().time, row(i, 0.1).time);
            assert!(f.forming().is_none());
        }
        stats(n, "closed_append", &append);
    }
}

// Independent full-conversion reference: the original document frame at the
// same revision/id/series is delivered in the same drain; it forces the
// original full path without altering canonical row, display or scope.
fn document() -> Frame {
    match wire::parse(DOCUMENT.lines().next().unwrap().as_bytes()).unwrap() {
        Message::Frame(f) => f,
        _ => panic!("chart document"),
    }
}
fn install(f: &mut Feed, s: &mut ChartScene, frames: Vec<Frame>) {
    let mut b = FeedBatch::new(f);
    for frame in frames {
        assert!(b.apply(f, frame).unwrap());
    }
    assert_eq!(s.sync_batch(f, b), SceneUpdate::Rebuilt);
}
fn actual_frame(f: &Feed, s: &mut ChartScene, ctx: &egui::Context) -> usize {
    s.prepare_paint(f, &Theme::dark(), None, true);
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 760.),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                s.show(ui);
            });
        },
    )
    .shapes
    .len()
}
fn payload(s: &ChartScene, index: usize) -> std::sync::Arc<serde_json::Value> {
    s.chart.bars(egui_charts::widget::SeriesId::MAIN)[index]
        .payload
        .clone()
        .unwrap()
}
fn compare(a: &ChartScene, fa: &Feed, b: &ChartScene, fb: &Feed) {
    use egui_charts::widget::SeriesId;
    assert_eq!(fa.closed(), fb.closed());
    assert_eq!(fa.forming(), fb.forming());
    assert_eq!(a.chart.bars(SeriesId::MAIN), b.chart.bars(SeriesId::MAIN));
    assert!(a.main_series_matches_feed(fa) && b.main_series_matches_feed(fb));
    assert_eq!(
        a.chart.visible_logical_range(),
        b.chart.visible_logical_range()
    );
    assert_eq!(a.chart.visible_time_range(), b.chart.visible_time_range());
    assert_eq!(a.backend_plots(), b.backend_plots());
    assert_eq!(a.script_objects(), b.script_objects());
    assert_eq!(a.stored_drawings(), b.stored_drawings());
}
fn advance(a: &mut ChartScene, fa: &mut Feed, b: &mut ChartScene, fb: &mut Feed, frame: Frame) {
    install(fa, a, vec![frame.clone()]);
    install(fb, b, vec![document(), frame]);
}
#[test]
fn exact_single_close_payload_reuse_matches_full_conversion_at_live_oldest_and_backscroll() {
    use egui_charts::widget::{SeriesId, VisibleTimeRange};
    use std::sync::Arc;
    for n in [1_000, MAX_BARS] {
        let (mut a, mut fa, ca) = (ChartScene::new(), Feed::default(), egui::Context::default());
        let (mut b, mut fb, cb) = (ChartScene::new(), Feed::default(), egui::Context::default());
        let mut initial = rows(Operation::Replace, 0, n);
        if let Frame::Bars(ref mut bars) = initial {
            bars.columns.volume[3] = None;
        }
        install(&mut fa, &mut a, vec![document(), initial.clone()]);
        install(&mut fb, &mut b, vec![document(), initial]);
        for _ in 0..3 {
            assert_eq!(
                actual_frame(&fa, &mut a, &ca),
                actual_frame(&fb, &mut b, &cb)
            );
        }
        let mut test_time = n;
        // Live edge, oldest edge, and well inside history, with real frames.
        for view in [None, Some(2), Some(n / 2)] {
            if let Some(index) = view {
                let range = VisibleTimeRange::new(
                    chrono::DateTime::from_timestamp_millis(fa.closed()[index].time).unwrap(),
                    chrono::DateTime::from_timestamp_millis(fa.closed()[index + 80].time).unwrap(),
                );
                assert!(a.chart.set_visible_time_range(range));
                assert!(b.chart.set_visible_time_range(range));
            } else {
                a.chart.scroll_to_real_time(false);
                b.chart.scroll_to_real_time(false);
            }
            for _ in 0..2 {
                actual_frame(&fa, &mut a, &ca);
                actual_frame(&fb, &mut b, &cb);
            }
            compare(&a, &fa, &b, &fb);

            // A newer forming observation must survive the closed append;
            // the next actual close at that exact open can replace it.
            let forming = Frame::Update {
                bar: row(test_time + 1, 0.35),
                replay: false,
            };
            for (f, s) in [(&mut fa, &mut a), (&mut fb, &mut b)] {
                let mut batch = FeedBatch::new(f);
                assert!(batch.apply(f, forming.clone()).unwrap());
                assert_eq!(s.sync_batch(f, batch), SceneUpdate::Incremental);
            }
            let old_member = a.crosshair_member(&fa, true).unwrap();
            let prior = payload(&a, if n == MAX_BARS { 1 } else { 0 });
            let ref_prior = payload(&b, if n == MAX_BARS { 1 } else { 0 });
            let old_forming = payload(&a, a.chart.bars(SeriesId::MAIN).len() - 1);
            advance(
                &mut a,
                &mut fa,
                &mut b,
                &mut fb,
                rows(Operation::Append, test_time, test_time + 1),
            );
            assert!(
                Arc::ptr_eq(&prior, &payload(&a, 0)),
                "retained payload wasn't reused"
            );
            assert!(
                !Arc::ptr_eq(&ref_prior, &payload(&b, 0)),
                "reference must fully convert"
            );
            assert!(Arc::ptr_eq(
                &old_forming,
                &payload(&a, a.chart.bars(SeriesId::MAIN).len() - 1)
            ));
            assert_ne!(old_member, a.crosshair_member(&fa, true).unwrap());
            assert_eq!(fa.closed().len(), (test_time + 1).min(MAX_BARS));
            assert_eq!(fa.forming().unwrap().time, row(test_time + 1, 0.35).time);
            assert_eq!(
                actual_frame(&fa, &mut a, &ca),
                actual_frame(&fb, &mut b, &cb)
            );
            compare(&a, &fa, &b, &fb);

            // Correct final OHLC at exactly the forming time, not reusing
            // its old payload. Native volume and raw canonical payload match.
            advance(
                &mut a,
                &mut fa,
                &mut b,
                &mut fb,
                rows(Operation::Append, test_time + 1, test_time + 2),
            );
            assert!(fa.forming().is_none());
            assert_eq!(fa.closed().len(), (test_time + 2).min(MAX_BARS));
            assert!(!Arc::ptr_eq(
                &old_forming,
                &payload(&a, a.chart.bars(SeriesId::MAIN).len() - 1)
            ));
            assert_eq!(
                actual_frame(&fa, &mut a, &ca),
                actual_frame(&fb, &mut b, &cb)
            );
            compare(&a, &fa, &b, &fb);
            test_time += 2;
        }
    }
}
#[test]
fn reused_rows_check_every_field_and_ambiguous_batches_keep_original_conversion() {
    use egui_charts::{model::BarColors, widget::SeriesId};
    use std::sync::Arc;
    let (mut a, mut fa) = (ChartScene::new(), Feed::default());
    let (mut b, mut fb) = (ChartScene::new(), Feed::default());
    install(
        &mut fa,
        &mut a,
        vec![document(), rows(Operation::Replace, 0, 200)],
    );
    install(
        &mut fb,
        &mut b,
        vec![document(), rows(Operation::Replace, 0, 200)],
    );
    let mut public = a.chart.bars(SeriesId::MAIN).to_vec();
    // Public-widget edits are not trusted: distinguish altered OHLC,
    // raw null/volume, timestamp, projected source metadata and colors.
    public[1].open += 0.1;
    public[2].payload = Some(Arc::new(
        serde_json::json!({"closeTime": row(2,0.1).close_time, "sourceTime":null,"volume":null}),
    ));
    public[3].payload = Some(Arc::new(
        serde_json::json!({"closeTime": row(3,0.1).close_time, "sourceTime":123,"volume":row(3,0.1).volume}),
    ));
    public[4].colors = Some(Box::new(BarColors::default()));
    public[5].time += chrono::Duration::milliseconds(1);
    assert!(a.chart.set_data(SeriesId::MAIN, public));
    let good = payload(&a, 0);
    let bad = payload(&a, 2);
    advance(
        &mut a,
        &mut fa,
        &mut b,
        &mut fb,
        rows(Operation::Append, 200, 201),
    );
    assert!(Arc::ptr_eq(&good, &payload(&a, 0)));
    assert!(!Arc::ptr_eq(&bad, &payload(&a, 2)));
    assert_eq!(a.chart.bars(SeriesId::MAIN), b.chart.bars(SeriesId::MAIN));

    // Duplicate latest raw timestamp is a correction, not a newer append.
    let p = payload(&a, 0);
    let mut correction = rows(Operation::Append, 200, 201);
    if let Frame::Bars(ref mut frame) = correction {
        frame.columns.close[0] -= 0.05;
    }
    advance(&mut a, &mut fa, &mut b, &mut fb, correction);
    assert!(!Arc::ptr_eq(&p, &payload(&a, 0)));
    assert_eq!(a.chart.bars(SeriesId::MAIN), b.chart.bars(SeriesId::MAIN));

    // Older row is ignored by the reducer; full path remains in force.
    let p = payload(&a, 0);
    advance(
        &mut a,
        &mut fa,
        &mut b,
        &mut fb,
        rows(Operation::Append, 10, 11),
    );
    assert!(!Arc::ptr_eq(&p, &payload(&a, 0)));
    let p = payload(&a, 0);
    let multi = vec![
        rows(Operation::Append, 201, 202),
        rows(Operation::Append, 202, 203),
    ];
    install(&mut fa, &mut a, multi.clone());
    install(&mut fb, &mut b, multi);
    assert!(!Arc::ptr_eq(&p, &payload(&a, 0)));
    assert_eq!(a.chart.bars(SeriesId::MAIN), b.chart.bars(SeriesId::MAIN));

    // Malformed append must never modify the validated feed.
    let p = payload(&a, 0);
    let before = fa.closed().to_vec();
    let mut malformed = rows(Operation::Append, 203, 204);
    if let Frame::Bars(ref mut frame) = malformed {
        frame.columns.volume.clear();
    }
    let mut batch = FeedBatch::new(&fa);
    assert!(batch.apply(&mut fa, malformed).is_err());
    assert_eq!(a.sync_batch(&fa, batch), SceneUpdate::Unchanged);
    assert_eq!(fa.closed(), before);
    assert!(Arc::ptr_eq(&p, &payload(&a, 0)));

    // Row-dependent document, even without returned indicator data, must
    // never reuse the plain conversion path.
    let mut with_overlay = document();
    if let Frame::Document {
        ref mut document, ..
    } = with_overlay
    {
        document
            .indicators
            .push(serde_json::json!({"id":"pending"}));
    }
    install(&mut fa, &mut a, vec![with_overlay]);
    let p = payload(&a, 0);
    install(&mut fa, &mut a, vec![rows(Operation::Append, 203, 204)]);
    assert!(!Arc::ptr_eq(&p, &payload(&a, 0)));
    assert!(a.main_series_matches_feed(&fa));
}

#[test]
fn original_outbox_split_prefix_cannot_qualify_as_a_live_close() {
    use std::sync::Arc;
    const SPLIT: &str = include_str!("fixtures/closed_append_split_golden.ndjson");
    let frames: Vec<Frame> = SPLIT
        .lines()
        .map(|line| match wire::parse(line.as_bytes()).unwrap() {
            Message::Frame(frame) => frame,
            _ => panic!("split bar frame"),
        })
        .collect();
    assert_eq!(frames.len(), 11);
    for early_forming in [false, true] {
        let (mut s, mut f) = (ChartScene::new(), Feed::default());
        install(&mut f, &mut s, vec![document(), frames[0].clone()]);
        assert_eq!(f.expected_rows, 101);
        assert!(f.presentation_current() && !f.complete_window());
        for frame in &frames[1..frames.len() - 1] {
            let prior = payload(&s, 0);
            install(&mut f, &mut s, vec![frame.clone()]);
            assert!(!Arc::ptr_eq(&prior, &payload(&s, 0)));
        }
        assert_eq!(f.closed().len(), 100);
        assert!(!f.complete_window());
        // Defensive adversarial ordering: an early forming row must not
        // satisfy the missing closed replacement fragment, even though the
        // general presentation complete_window includes a forming row.
        if early_forming {
            let mut batch = FeedBatch::new(&f);
            assert!(
                batch
                    .apply(
                        &mut f,
                        Frame::Update {
                            bar: row(101, 0.05),
                            replay: false
                        }
                    )
                    .unwrap()
            );
            assert_eq!(s.sync_batch(&f, batch), SceneUpdate::Incremental);
            assert!(f.complete_window());
        }
        let prior = payload(&s, 0);
        install(&mut f, &mut s, vec![frames.last().unwrap().clone()]);
        assert_eq!(f.closed().len(), 101);
        assert!(f.complete_window() && s.main_series_matches_feed(&f));
        assert!(
            !Arc::ptr_eq(&prior, &payload(&s, 0)),
            "final one-row replacement fragment must fully convert"
        );
        let prior = payload(&s, 0);
        install(&mut f, &mut s, vec![rows(Operation::Append, 101, 102)]);
        assert_eq!(f.closed().len(), 102);
        assert!(s.main_series_matches_feed(&f));
        assert!(
            Arc::ptr_eq(&prior, &payload(&s, 0)),
            "only following genuine close may reuse"
        );
    }
}

#[test]
#[ignore = "opt-in actual close/next forming stream-order baseline; no CI timing threshold"]
fn actual_ordered_close_and_next_forming_one_or_split_drains() {
    for n in [10_000, MAX_BARS] {
        for split in [false, true] {
            let (mut f, mut s, ctx) =
                (Feed::default(), ChartScene::new(), egui::Context::default());
            measure(
                &mut f,
                &mut s,
                &ctx,
                vec![document(), rows(Operation::Replace, 0, n)],
                SceneUpdate::Rebuilt,
            );
            measure(
                &mut f,
                &mut s,
                &ctx,
                vec![Frame::Update {
                    bar: row(n, 0.05),
                    replay: false,
                }],
                SceneUpdate::Incremental,
            );
            let mut closed = Vec::new();
            let mut next = Vec::new();
            for i in n..n + 40 {
                let new_forming = Frame::Update {
                    bar: row(i + 1, 0.05),
                    replay: false,
                };
                if split {
                    closed.push(measure(
                        &mut f,
                        &mut s,
                        &ctx,
                        vec![rows(Operation::Append, i, i + 1)],
                        SceneUpdate::Rebuilt,
                    ));
                    assert!(f.forming().is_none());
                    next.push(measure(
                        &mut f,
                        &mut s,
                        &ctx,
                        vec![new_forming],
                        SceneUpdate::Incremental,
                    ));
                } else {
                    closed.push(measure(
                        &mut f,
                        &mut s,
                        &ctx,
                        vec![rows(Operation::Append, i, i + 1), new_forming],
                        SceneUpdate::Rebuilt,
                    ));
                }
                assert_eq!(f.closed().len(), (i + 1).min(MAX_BARS));
                assert_eq!(
                    f.closed().first().unwrap().time,
                    row(i + 1 - f.closed().len(), 0.1).time
                );
                assert_eq!(f.closed().last().unwrap(), &row(i, 0.1));
                assert_eq!(f.forming().unwrap(), &row(i + 1, 0.05));
            }
            stats(
                n,
                if split {
                    "ordered_split_closed"
                } else {
                    "ordered_coalesced_close_then_forming"
                },
                &closed,
            );
            if split {
                stats(n, "ordered_split_next_forming", &next);
            }
        }
    }
}

fn forming(i: usize, delta: f64) -> Frame {
    Frame::Update {
        bar: row(i, delta),
        replay: false,
    }
}
fn install_forming(f: &mut Feed, s: &mut ChartScene, frame: Frame) {
    let mut batch = FeedBatch::new(f);
    assert!(batch.apply(f, frame).unwrap());
    assert_eq!(s.sync_batch(f, batch), SceneUpdate::Incremental);
}

#[test]
fn actual_outbox_close_then_forming_coalesced_matches_full_conversion() {
    use std::sync::Arc;
    let frames: Vec<Frame> = include_str!("fixtures/closed_append_order_golden.ndjson")
        .lines()
        .map(|line| match wire::parse(line.as_bytes()).unwrap() {
            Message::Frame(frame) => frame,
            _ => panic!("actual Outbox item"),
        })
        .collect();
    assert_eq!(frames.len(), 4);
    let (mut a, mut fa, ca) = (ChartScene::new(), Feed::default(), egui::Context::default());
    let (mut b, mut fb, cb) = (ChartScene::new(), Feed::default(), egui::Context::default());
    for (f, s) in [(&mut fa, &mut a), (&mut fb, &mut b)] {
        install(f, s, vec![document(), frames[0].clone()]);
        install_forming(f, s, frames[1].clone());
    }
    for _ in 0..3 {
        actual_frame(&fa, &mut a, &ca);
        actual_frame(&fb, &mut b, &cb);
    }
    let prior = payload(&a, 0);
    let generation = a.crosshair_member(&fa, true).unwrap();
    install(&mut fa, &mut a, frames[2..].to_vec());
    let mut reference = vec![document()];
    reference.extend_from_slice(&frames[2..]);
    install(&mut fb, &mut b, reference);
    assert!(Arc::ptr_eq(&prior, &payload(&a, 0)));
    assert_ne!(generation, a.crosshair_member(&fa, true).unwrap());
    assert_eq!(fa.closed().len(), 102);
    assert_eq!(fa.forming().unwrap(), &row(102, 0.05));
    assert_eq!(
        actual_frame(&fa, &mut a, &ca),
        actual_frame(&fb, &mut b, &cb)
    );
    compare(&a, &fa, &b, &fb);
}

#[test]
fn ordered_close_reuse_matches_full_reference_at_cap_and_repeated_same_forming() {
    use egui_charts::widget::{SeriesId, VisibleTimeRange};
    use std::sync::Arc;
    for n in [1000, MAX_BARS] {
        let (mut a, mut fa, ca) = (ChartScene::new(), Feed::default(), egui::Context::default());
        let (mut b, mut fb, cb) = (ChartScene::new(), Feed::default(), egui::Context::default());
        for (f, s) in [(&mut fa, &mut a), (&mut fb, &mut b)] {
            install(f, s, vec![document(), rows(Operation::Replace, 0, n)]);
            install_forming(f, s, forming(n, 0.05));
        }
        for _ in 0..3 {
            actual_frame(&fa, &mut a, &ca);
            actual_frame(&fb, &mut b, &cb);
        }
        for (i, view) in [None, Some(2), Some(n / 2)].into_iter().enumerate() {
            if let Some(index) = view {
                let range = VisibleTimeRange::new(
                    chrono::DateTime::from_timestamp_millis(fa.closed()[index].time).unwrap(),
                    chrono::DateTime::from_timestamp_millis(fa.closed()[index + 80].time).unwrap(),
                );
                assert!(a.chart.set_visible_time_range(range));
                assert!(b.chart.set_visible_time_range(range));
            } else {
                a.chart.scroll_to_real_time(false);
                b.chart.scroll_to_real_time(false);
            }
            for _ in 0..2 {
                actual_frame(&fa, &mut a, &ca);
                actual_frame(&fb, &mut b, &cb);
            }
            compare(&a, &fa, &b, &fb);
            let prior = payload(&a, if n == MAX_BARS { 1 } else { 0 });
            let ref_prior = payload(&b, if n == MAX_BARS { 1 } else { 0 });
            let old_forming = payload(&a, a.chart.bars(SeriesId::MAIN).len() - 1);
            let current = n + i;
            let series = vec![
                rows(Operation::Append, current, current + 1),
                forming(current + 1, 0.03),
                forming(current + 1, 0.05),
            ];
            install(&mut fa, &mut a, series.clone());
            let mut reference = vec![document()];
            reference.extend(series);
            install(&mut fb, &mut b, reference);
            assert!(Arc::ptr_eq(&prior, &payload(&a, 0)));
            assert!(!Arc::ptr_eq(&ref_prior, &payload(&b, 0)));
            assert!(!Arc::ptr_eq(
                &old_forming,
                &payload(&a, a.chart.bars(SeriesId::MAIN).len() - 2)
            ));
            assert_eq!(fa.closed().len(), (current + 1).min(MAX_BARS));
            assert_eq!(fa.forming().unwrap(), &row(current + 1, 0.05));
            assert_eq!(
                actual_frame(&fa, &mut a, &ca),
                actual_frame(&fb, &mut b, &cb)
            );
            compare(&a, &fa, &b, &fb);
        }
    }
}

#[test]
fn unrelated_or_invalid_coalesced_frames_never_extend_closed_reuse() {
    use egui_charts::widget::SeriesId;
    use std::sync::Arc;
    let mut overlap = row(201, 0.05);
    overlap.time -= 1; // strictly later than close open but before its closeTime
    let cases = [
        vec![
            forming(200, 0.05),
            rows(Operation::Append, 200, 201),
            forming(201, 0.05),
        ],
        vec![
            rows(Operation::Append, 200, 201),
            rows(Operation::Append, 201, 202),
            forming(202, 0.05),
        ],
        vec![
            rows(Operation::Append, 200, 201),
            forming(201, 0.05),
            forming(202, 0.05),
        ],
        vec![
            rows(Operation::Append, 200, 201),
            Frame::Update {
                bar: overlap,
                replay: false,
            },
        ],
        vec![
            rows(Operation::Append, 200, 201),
            document(),
            forming(201, 0.05),
        ],
        vec![
            rows(Operation::Append, 200, 201),
            Frame::PriceFormat {
                price_format: talyx_chart_native::wire::PriceFormat {
                    precision: 3,
                    min_move: 0.001,
                },
            },
            forming(201, 0.05),
        ],
    ];
    for frames in cases {
        let (mut a, mut fa) = (ChartScene::new(), Feed::default());
        let (mut b, mut fb) = (ChartScene::new(), Feed::default());
        for (f, s) in [(&mut fa, &mut a), (&mut fb, &mut b)] {
            install(f, s, vec![document(), rows(Operation::Replace, 0, 200)]);
        }
        let prior = payload(&a, 0);
        install(&mut fa, &mut a, frames.clone());
        let mut reference = vec![document()];
        reference.extend(frames);
        install(&mut fb, &mut b, reference);
        assert!(!Arc::ptr_eq(&prior, &payload(&a, 0)));
        assert_eq!(a.chart.bars(SeriesId::MAIN), b.chart.bars(SeriesId::MAIN));
    }
    let (mut a, mut fa) = (ChartScene::new(), Feed::default());
    install(
        &mut fa,
        &mut a,
        vec![document(), rows(Operation::Replace, 0, 200)],
    );
    let prior = payload(&a, 0);
    let mut broken = row(201, 0.05);
    broken.volume = Some(-1.);
    let mut batch = FeedBatch::new(&fa);
    assert!(
        batch
            .apply(&mut fa, rows(Operation::Append, 200, 201))
            .unwrap()
    );
    assert!(
        batch
            .apply(
                &mut fa,
                Frame::Update {
                    bar: broken,
                    replay: false
                }
            )
            .is_err()
    );
    assert!(batch.apply(&mut fa, forming(201, 0.05)).unwrap());
    assert_eq!(a.sync_batch(&fa, batch), SceneUpdate::Rebuilt);
    assert!(!Arc::ptr_eq(&prior, &payload(&a, 0)));
    assert!(a.main_series_matches_feed(&fa));
}
