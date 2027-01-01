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
    projection_view::{
        self, KagiSegment, ProjectionMode, ProjectionView, kagi_segments, point_bounds,
        point_column,
    },
    wire::{self, Message},
};

fn apply(f: &mut Feed, record: &Value) {
    let Message::Frame(frame) = wire::parse(record.to_string().as_bytes()).unwrap() else {
        panic!("not chart frame")
    };
    f.apply(frame).unwrap();
}
fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/special_projection_golden.json")).unwrap()
}
fn final_feed(index: usize) -> Feed {
    let c = &fixtures()[index];
    let mut f = Feed::default();
    apply(&mut f, &c["document"]);
    apply(&mut f, &c["final"]);
    f
}
fn exact_rows(f: &Feed, want: &Value) {
    assert_eq!(f.closed().len(), want["time"].as_array().unwrap().len());
    for (i, b) in f.closed().iter().enumerate() {
        assert_eq!(b.time, want["time"][i].as_i64().unwrap());
        assert_eq!(b.source_time, want["sourceTime"][i].as_i64());
        assert_eq!(b.close_time, want["closeTime"][i].as_i64().unwrap());
        assert_eq!(
            [b.open, b.high, b.low, b.close],
            [
                want["open"][i].as_f64().unwrap(),
                want["high"][i].as_f64().unwrap(),
                want["low"][i].as_f64().unwrap(),
                want["close"][i].as_f64().unwrap()
            ]
        );
        assert_eq!(b.volume, want["volume"][i].as_f64());
    }
}
#[test]
fn original_projector_and_bars_item_replay_splice_replace_keep_exact_rows_and_box() {
    for case in fixtures().as_array().unwrap() {
        let mut f = Feed::default();
        apply(&mut f, &case["document"]);
        for s in case["steps"].as_array().unwrap() {
            apply(&mut f, &s["frame"]);
            exact_rows(&f, &s["expected"]);
            assert_eq!(f.box_size, Some(2.));
            let rows = f
                .bars()
                .map(|b| projection_view::main_bar(b, true).unwrap())
                .collect::<Vec<_>>();
            assert_eq!(rows.len(), f.closed().len());
            for (b, wire) in rows.iter().zip(f.closed()) {
                assert_eq!(b.close, wire.close);
                assert_eq!(b.time.timestamp_millis(), wire.time);
                assert_eq!(
                    b.payload.as_ref().unwrap()["sourceTime"],
                    json!(wire.source_time)
                );
                assert_eq!(b.colors.as_ref().unwrap().color, Some(Color32::TRANSPARENT));
            }
        }
        apply(
            &mut f,
            &json!({"type":"replay","active":true,"at":0,"end":false}),
        );
        apply(&mut f, &case["replay"]);
        assert!(f.replay);
        exact_rows(&f, &case["replay"]);
        assert_eq!(f.closed().len(), 16);
        apply(
            &mut f,
            &json!({"type":"replay","active":false,"at":null,"end":false}),
        );
        apply(&mut f, &case["final"]);
        assert!(!f.replay);
        exact_rows(&f, &case["final"]);
        assert_eq!(f.closed().len(), 33);
    }
}
#[test]
fn kagi_yang_yin_exact_turns_and_hidden_prefix_shoulder() {
    let f = final_feed(0);
    let rows = f
        .bars()
        .map(|b| projection_view::main_bar(b, true).unwrap())
        .collect::<Vec<_>>();
    let segments = kagi_segments(&rows, 3..7);
    assert!(segments.contains(&KagiSegment {
        from: 2,
        to: 3,
        price_from: 118.,
        price_to: 118.,
        yang: true
    }));
    let vert = |i| {
        segments
            .iter()
            .filter(|s| s.from == i && s.to == i)
            .copied()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        vert(3),
        vec![
            KagiSegment {
                from: 3,
                to: 3,
                price_from: 118.,
                price_to: 104.,
                yang: true
            },
            KagiSegment {
                from: 3,
                to: 3,
                price_from: 104.,
                price_to: 96.,
                yang: false
            }
        ]
    );
    assert_eq!(
        vert(4),
        vec![KagiSegment {
            from: 4,
            to: 4,
            price_from: 96.,
            price_to: 108.,
            yang: false
        }]
    );
    assert_eq!(
        vert(6),
        vec![
            KagiSegment {
                from: 6,
                to: 6,
                price_from: 88.,
                price_to: 108.,
                yang: false
            },
            KagiSegment {
                from: 6,
                to: 6,
                price_from: 108.,
                price_to: 110.,
                yang: true
            }
        ]
    );
    let clipped = kagi_segments(&rows, 6..7);
    assert_eq!(
        clipped
            .iter()
            .filter(|s| s.from == 6 && s.to == 6)
            .copied()
            .collect::<Vec<_>>(),
        vert(6)
    );
    assert!(kagi_segments(&rows, 1000..2000).is_empty());
}
#[test]
fn point_figure_real_box_counts_half_box_bounds_and_invalid_inputs() {
    let f = final_feed(1);
    assert_eq!(
        projection_view::mode(&f, true),
        Some(ProjectionMode::PointFigure(Some(2.)))
    );
    let rows = f
        .bars()
        .map(|b| projection_view::main_bar(b, true).unwrap())
        .collect::<Vec<_>>();
    let x = point_column(&rows[0], 2.).unwrap();
    assert!(x.up);
    assert_eq!(x.count, 7);
    assert_eq!(x.level(0), 100.);
    assert_eq!(x.level(6), 112.);
    let o = point_column(&rows[1], 2.).unwrap();
    assert!(!o.up);
    assert_eq!(o.count, 4);
    assert_eq!(o.level(0), 110.);
    assert_eq!(o.level(3), 104.);
    assert_eq!(point_bounds(&rows, 0..1, 2.), Some((99., 113.)));
    assert_eq!(point_bounds(&rows, 1..2, 2.), Some((103., 111.)));
    assert!(point_column(&rows[0], 0.).is_none());
    assert!(point_column(&rows[0], f64::INFINITY).is_none());
    assert!(point_column(&rows[0], 0.00001).is_none());
    assert!(point_column(&rows[0], 7.).is_none());
    let mut missing = f.clone();
    missing.box_size = None;
    assert_eq!(
        projection_view::mode(&missing, true),
        Some(ProjectionMode::PointFigure(None))
    );
    let mut bad = f.clone();
    bad.box_size = Some(-1.);
    assert_eq!(
        projection_view::mode(&bad, true),
        Some(ProjectionMode::PointFigure(None))
    );
    assert_eq!(projection_view::mode(&f, false), None);
}
fn shape_counts(s: &Shape, up: Color32, down: Color32) -> (usize, usize, usize) {
    match s {
        Shape::Vec(children) => children
            .iter()
            .map(|x| shape_counts(x, up, down))
            .fold((0, 0, 0), |(a, b, c), (x, y, z)| (a + x, b + y, c + z)),
        Shape::LineSegment { stroke, .. } if stroke.color == up => (1, 0, 0),
        Shape::LineSegment { stroke, .. } if stroke.color == down => (0, 1, 0),
        Shape::Ellipse(e) if e.stroke.color == down => (0, 0, 1),
        _ => (0, 0, 0),
    }
}
fn paint(chart: &mut Chart, ctx: &egui::Context) -> (usize, usize, usize) {
    let up = Color32::from_rgb(38, 166, 154);
    let down = Color32::from_rgb(239, 83, 80);
    let mut count = (0, 0, 0);
    for _ in 0..3 {
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 760.),
                )),
                ..Default::default()
            },
            |ui| {
                chart.show(ui);
            },
        );
        count = out
            .shapes
            .iter()
            .map(|s| shape_counts(&s.shape, up, down))
            .fold((0, 0, 0), |(a, b, c), (x, y, z)| (a + x, b + y, c + z));
    }
    count
}
#[test]
fn actual_native_specialized_paint_keeps_main_canonical_and_detaches_on_override() {
    for index in 0..2 {
        let f = final_feed(index);
        let rows = f
            .bars()
            .map(|b| projection_view::main_bar(b, true).unwrap())
            .collect::<Vec<_>>();
        let mut chart = Chart::new(BarData::from_bars(rows));
        chart.set_chart_type(ChartType::Candles);
        chart.set_visible_bars(38);
        let mut view = ProjectionView::default();
        view.sync(&mut chart, &f, true, &Theme::dark());
        assert!(view.active());
        let ctx = egui::Context::default();
        let (up, down, ellipses) = paint(&mut chart, &ctx);
        assert!(up > 8, "real up paint: {up}, {down}, {ellipses}");
        if index == 0 {
            assert!(down > 5);
            assert_eq!(ellipses, 0);
        } else {
            assert!(ellipses > 5, "real down ellipses: {ellipses}");
        }
        assert_eq!(chart.chart_type(), ChartType::Candles); // no egui reprojection
        assert_eq!(chart.bars(SeriesId::MAIN).len(), f.closed().len());
        view.sync(&mut chart, &f, false, &Theme::dark());
        assert!(!view.active());
        chart.set_data(
            SeriesId::MAIN,
            f.bars()
                .map(|b| projection_view::main_bar(b, false).unwrap())
                .collect(),
        );
        assert!(
            chart
                .bars(SeriesId::MAIN)
                .iter()
                .all(|b| b.colors.is_none())
        );
        assert_eq!(paint(&mut chart, &ctx), (0, 0, 0)); // owned primitive gone
    }
}
