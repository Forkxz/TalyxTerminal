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
