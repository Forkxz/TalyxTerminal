use serde_json::{Value, json};
use std::{net::TcpListener, thread, time::Duration};
use talyx_chart_native::{
    adapter::{document_renderer, render_bar},
    feed::{Feed, MAX_BARS},
    transport::{Event, Source, chart_url, spawn},
    wire::{self, Message},
};

fn frame(feed: &mut Feed, v: Value) -> Result<bool, wire::WireError> {
    match wire::parse(v.to_string().as_bytes())? {
        Message::Frame(frame) => feed.apply(frame),
        _ => panic!("expected frame"),
    }
}
fn bar(t: i64, price: f64) -> Value {
    json!({"time":t,"closeTime":t+59999,"open":price,"high":price+1.0,"low":price-1.0,"close":price,"volume":null})
}
fn bars(op: &str, items: Vec<Value>, extra: Value) -> Value {
    let mut out = json!({"type":"bars","op":op,"replay":false});
    for k in [
        "time",
        "closeTime",
        "open",
        "high",
        "low",
        "close",
        "volume",
    ] {
        out[k] = Value::Array(items.iter().map(|b| b[k].clone()).collect());
    }
    out.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    out
}
fn doc(revision: u64, symbol: &str, ct: &str) -> Value {
    json!({"type":"document","revision":revision,"document":{
        "id":"chart-1","instrument":{"symbol":symbol,"instrumentId":symbol},"series":{"timeframe":"1m"},
        "chartType":ct,"projection":{},"indicators":[],"drawings":{},"display":{}
    }})
}
#[test]
fn split_replace_and_append_complete_window() {
    let mut f = Feed::default();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.)],
            json!({"windowRows":2,"partial":true,
        "priceFormat":{"precision":3,"minMove":0.001}}),
        ),
    )
    .unwrap();
    assert!(!f.complete_window());
    frame(&mut f, bars("append", vec![bar(120000, 11.)], json!({}))).unwrap();
    assert!(f.complete_window());
    assert_eq!(f.closed().len(), 2);
    assert_eq!(f.price_format.unwrap().precision, 3);
}
#[test]
fn delayed_close_keeps_newer_forming_and_ignores_late_update() {
    let mut f = Feed::default();
    frame(&mut f, bars("replace", vec![bar(60000, 10.)], json!({}))).unwrap();
    frame(
        &mut f,
        json!({"type":"update","replay":false,"bar":bar(180000,14.)}),
    )
    .unwrap();
    frame(&mut f, bars("append", vec![bar(120000, 11.)], json!({}))).unwrap();
    assert_eq!(
        f.closed().iter().map(|b| b.time).collect::<Vec<_>>(),
        vec![60000, 120000]
    );
    assert_eq!(f.forming().unwrap().time, 180000);
    assert!(
        !frame(
            &mut f,
            json!({"type":"update","replay":false,"bar":bar(120000,99.)})
        )
        .unwrap()
    );
    frame(&mut f, bars("append", vec![bar(180000, 15.)], json!({}))).unwrap();
    assert!(f.forming().is_none());
    assert_eq!(f.closed().last().unwrap().close, 15.);
}
#[test]
fn append_revises_last_and_splice_rolls_back_forming_branch() {
    let mut f = Feed::default();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.)],
            json!({}),
        ),
    )
    .unwrap();
    frame(
        &mut f,
        bars("append", vec![bar(60000, 99.), bar(120000, 12.)], json!({})),
    )
    .unwrap();
    assert_eq!(f.closed()[0].close, 10.);
    assert_eq!(f.closed()[1].close, 12.);
    frame(&mut f, json!({"type":"update","bar":bar(180000,14.)})).unwrap();
    frame(
        &mut f,
        bars(
            "splice",
            vec![bar(120000, 13.), bar(150000, 17.)],
            json!({"start":1}),
        ),
    )
    .unwrap();
    assert_eq!(f.closed().len(), 3);
    assert_eq!(f.closed()[1].close, 13.);
    assert!(f.forming().is_none());
}
#[test]
fn malformed_frames_are_transactional() {
    let mut f = Feed::default();
    frame(&mut f, bars("replace", vec![bar(60000, 10.)], json!({}))).unwrap();
    let mut bad = bars("replace", vec![bar(120000, 11.)], json!({}));
    bad["close"] = json!([]);
    assert!(frame(&mut f, bad).is_err());
    assert!(
        frame(
            &mut f,
            bars("splice", vec![bar(120000, 11.)], json!({"start":999}))
        )
        .is_err()
    );
    assert!(
        frame(
            &mut f,
            bars(
                "append",
                vec![bar(180000, 11.), bar(120000, 12.)],
                json!({})
            )
        )
        .is_err()
    );
    assert_eq!(f.closed()[0].close, 10.);
    assert_eq!(f.closed().len(), 1);
}
#[test]
fn document_change_and_reconnect_do_not_merge_stale_data() {
    let mut f = Feed::default();
    frame(&mut f, doc(1, "AAA", "candles")).unwrap();
    frame(&mut f, bars("replace", vec![bar(60000, 10.)], json!({}))).unwrap();
    frame(&mut f, doc(2, "AAA", "candles")).unwrap();
    assert!(f.loaded);
    frame(&mut f, doc(3, "BBB", "candles")).unwrap();
    assert!(!f.loaded);
    assert!(f.closed().is_empty());
    assert!(!frame(&mut f, bars("append", vec![bar(120000, 11.)], json!({}))).unwrap());
    frame(&mut f, bars("replace", vec![bar(120000, 11.)], json!({}))).unwrap();
    f.await_replace();
    assert!(!frame(&mut f, bars("append", vec![bar(180000, 12.)], json!({}))).unwrap());
    frame(&mut f, doc(1, "BBB", "candles")).unwrap();
    assert_eq!(f.revision, Some(1));
}
#[test]
fn window_remains_bounded() {
    let mut f = Feed::default();
    let history = (0..MAX_BARS).map(|i| bar(i as i64 * 60000, 10.)).collect();
    frame(&mut f, bars("replace", history, json!({}))).unwrap();
    frame(
        &mut f,
        bars("append", vec![bar(MAX_BARS as i64 * 60000, 12.)], json!({})),
    )
    .unwrap();
    assert_eq!(f.closed().len(), MAX_BARS);
    assert_eq!(f.closed()[0].time, 60000);
    assert!(f.has_more_before);
}
#[test]
fn nullable_volume_and_projected_timestamp_stay_intact_in_renderer() {
    let mut f = Feed::default();
    frame(&mut f, doc(1, "AAA", "renko")).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(60001, 11.)],
            json!({"sourceTime":[60000,60000]}),
        ),
    )
    .unwrap();
    let rendered = f.bars().map(|b| render_bar(b).unwrap()).collect::<Vec<_>>();
    let mut chart =
        egui_charts::widget::Chart::new(egui_charts::model::BarData::from_bars(Vec::new()));
    assert_eq!(document_renderer("renko"), egui_charts::ChartType::Candles);
    chart.set_chart_type(document_renderer("renko"));
    chart.set_timeframe(egui_charts::model::Timeframe::Min1);
    chart.set_data(egui_charts::widget::SeriesId::MAIN, rendered);
    let retained = chart.bars(egui_charts::widget::SeriesId::MAIN);
    assert_eq!(retained.len(), 2); // no collapsing equal raw source timestamps
    assert_eq!(retained[1].time.timestamp_millis(), 60001);
    assert!(retained[1].payload.as_ref().unwrap()["volume"].is_null());
    let context = eframe::egui::Context::default();
    let mut output = context.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1000., 600.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();
}
#[test]
fn private_route_never_targets_remote_hosts_or_unescaped_ids() {
    assert!(chart_url("http://example.com:80", "w", "c", "s").is_err());
    assert!(chart_url("https://127.0.0.1:8000", "w", "c", "s").is_err());
    assert!(chart_url("http://127.0.0.1:8000/leak", "w", "c", "s").is_err());
    let u = chart_url("http://127.0.0.1:8000", "w&x", "chart/id", "s+secret").unwrap();
    assert_eq!(u.path(), "/m/chart/streams/chart/chart%2Fid");
    assert_eq!(
        u.query_pairs().collect::<Vec<_>>(),
        vec![
            ("talyx-session".into(), "s+secret".into()),
            ("talyx-workspace".into(), "w&x".into())
        ]
    );
}
#[test]
fn live_transport_consumes_binary_and_text_frames_from_host_route() {
    use tungstenite::{
        Message as Ws, accept_hdr,
        handshake::server::{Request, Response},
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let mut ws = accept_hdr(tcp, |r: &Request, response: Response| {
            assert_eq!(r.uri().path(), "/m/chart/streams/chart/chart-1");
            assert_eq!(
                r.uri().query(),
                Some("talyx-session=test&talyx-workspace=ws-1")
            );
            Ok(response)
        })
        .unwrap();
        ws.send(Ws::Binary(
            doc(4, "AAA", "candles").to_string().into_bytes().into(),
        ))
        .unwrap();
        ws.send(Ws::Text(
            bars("replace", vec![bar(60000, 10.)], json!({}))
                .to_string()
                .into(),
        ))
        .unwrap();
        ws.send(Ws::Text(json!({"end":null}).to_string().into()))
            .unwrap();
    });
    let worker = spawn(Source::Live(
        chart_url(&format!("http://{addr}"), "ws-1", "chart-1", "test").unwrap(),
    ));
    let mut f = Feed::default();
    loop {
        match worker.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Data(m) => {
                if let Message::Frame(m) = *m {
                    f.apply(m).unwrap();
                }
            }
            Event::Finished => break,
            Event::Error(e) => panic!("{e}"),
            _ => {}
        }
    }
    server.join().unwrap();
    assert_eq!(f.document.as_ref().unwrap().symbol(), "AAA");
    assert_eq!(f.closed()[0].close, 10.);
}

#[test]
fn backend_indicator_rows_align_by_time_and_splice_drops_old_suffix() {
    let mut f = Feed::default();
    let mut document = doc(1, "AAA", "candles");
    document["document"]["indicators"] = json!([{"id":"study","name":"MA","paneId":"price","visible":true,"definition":{"id":"sma","source":"builtin"},"params":{"length":3},"styles":{}}]);
    frame(&mut f, document.clone()).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.), bar(180000, 12.)],
            json!({}),
        ),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"study","op":"replace","time":[120000,180000],
        "values":{"p":[null,11.]}, "meta":[{"id":"p","kind":"plot","title":"MA"}],"colors":{},"behindChart":true,"noScale":false})).unwrap();
    let rows = &f.indicators["study"].rows;
    assert_eq!(rows.value("p", 60000), None);
    assert_eq!(rows.value("p", 120000), None);
    assert_eq!(rows.value("p", 180000), Some(11.));
    frame(&mut f,json!({"type":"indicator","instanceId":"study","op":"splice","start":2,"time":[180000],"values":{"p":[12.]}, "colors":{}})).unwrap();
    assert_eq!(f.indicators["study"].rows.value("p", 180000), Some(12.));
    assert!(frame(&mut f,json!({"type":"indicator","instanceId":"study","op":"update","time":[180000],"values":{"p":[]},"colors":{}})).is_err());
    assert_eq!(f.indicators["study"].rows.value("p", 180000), Some(12.));
    document["revision"] = json!(2);
    document["document"]["indicators"][0]["params"]["length"] = json!(4);
    frame(&mut f, document).unwrap();
    assert!(!f.indicators.contains_key("study"));
}

#[test]
fn native_backend_line_and_comparison_have_separate_panes_and_preserve_gaps() {
    use egui_charts::{
        model::BarData,
        scales::PriceScaleMode,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::series_view::ExternalView;
    let mut f = Feed::default();
    let mut document = doc(1, "AAA", "candles");
    document["document"]["display"] = json!({"scale":{"mode":"percent","side":"right"}});
    document["document"]["panes"] = json!([{"id":"price","height":3.,"collapsed":false},{"id":"rsi","height":1.,"collapsed":false}]);
    document["document"]["indicators"] =
        json!([{"id":"rsi","paneId":"rsi","visible":true,"name":"RSI","styles":{}}]);
    document["document"]["comparisons"] = json!([{"id":"other","symbol":"BBB","instrument":{"symbol":"BBB"},"scale":"same_percent","visible":true}]);
    frame(&mut f, document.clone()).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.), bar(180000, 12.)],
            json!({}),
        ),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"rsi","op":"replace","time":[60000,120000,180000],
        "values":{"p":[null,55.,63.],"hist":[null,60.,70.]},
        "meta":[{"id":"p","kind":"plot","title":"RSI","color":"#ffbb33"},{"id":"hist","kind":"plot","style":"histogram"}],
        "colors":{}, "noScale":false})).unwrap();
    frame(&mut f,json!({"type":"comparison","comparisonId":"other","op":"replace","time":[60000,120000,180000],"value":[20.,null,22.],"priceFormat":{"precision":2,"minMove":0.01}})).unwrap();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 3);
    assert_eq!(view.pending_outputs, 0); // histogram has a native columns renderer
    assert_eq!(
        chart.price_scale_mut().options_mut().mode,
        PriceScaleMode::Percentage
    );
    let series = chart
        .series()
        .map(|(id, opts)| (id, opts.name.clone()))
        .collect::<Vec<_>>();
    let rsi = view.rich.curve_series("rsi", "p").unwrap();
    let cmp = series.iter().find(|(_, n)| n == "BBB").unwrap().0;
    assert_ne!(chart.series_pane(rsi), chart.series_pane(SeriesId::MAIN));
    assert_eq!(chart.series_pane(cmp), chart.series_pane(SeriesId::MAIN));
    assert_eq!(
        chart.custom_points::<talyx_chart_native::curve_view::CurvePoint>(rsi)[0].value,
        None
    );
    assert!(chart.bars(cmp)[1].is_whitespace());
    assert_eq!(
        chart.custom_points::<talyx_chart_native::curve_view::CurvePoint>(rsi)[2].value,
        Some(63.)
    );
    frame(&mut f,json!({"type":"indicator_error","instanceId":"rsi","code":"handler_error","message":"test"})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 1);
    assert_eq!(f.indicator_errors["rsi"], "test");
}

#[test]
fn navigation_and_replay_ignore_racing_live_ticks() {
    let mut f = Feed::default();
    frame(&mut f, bars("replace", vec![bar(60000, 10.)], json!({}))).unwrap();
    frame(
        &mut f,
        json!({"type":"replay","active":true,"at":60000,"end":false}),
    )
    .unwrap();
    assert!(
        !frame(
            &mut f,
            json!({"type":"update","bar":bar(120000,18.),"replay":false})
        )
        .unwrap()
    );
    assert!(f.forming().is_none());
    // An actual mode-specific replacement must precede a replay update.
    assert!(
        !frame(
            &mut f,
            json!({"type":"update","bar":bar(120000,12.),"replay":true})
        )
        .unwrap()
    );
    assert!(!f.presentation_current());
    let mut replacement = bars("replace", vec![bar(60000, 10.)], json!({}));
    replacement["replay"] = json!(true);
    frame(&mut f, replacement).unwrap();
    assert!(f.presentation_current());
    assert!(
        frame(
            &mut f,
            json!({"type":"update","bar":bar(120000,12.),"replay":true})
        )
        .unwrap()
    );
    assert!(!f.presentation_current()); // clock has not arrived
    frame(
        &mut f,
        json!({"type":"replay","active":true,"at":120000,"end":false}),
    )
    .unwrap();
    assert!(f.presentation_current());
    assert_eq!(f.forming().unwrap().close, 12.);
    frame(
        &mut f,
        json!({"type":"navigate","requestId":"n","op":"goto_range","from":60000,"to":120000}),
    )
    .unwrap();
    assert_eq!(f.navigation.as_ref().unwrap().op, "goto_range");
}

#[test]
fn original_python_projection_golden_frames_preserve_exact_display_rows() {
    let cases: Value =
        serde_json::from_str(include_str!("fixtures/projection_golden.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let kind = case["kind"].as_str().unwrap();
        let mut f = Feed::default();
        frame(&mut f, doc(1, "GOLDEN", kind)).unwrap();
        for step in case["frames"].as_array().unwrap() {
            frame(&mut f, step["frame"].clone()).unwrap_or_else(|error| panic!("{kind}: {error}"));
            let expected = &step["expected"];
            assert_eq!(
                f.closed().len(),
                expected["time"].as_array().unwrap().len(),
                "{kind}"
            );
            for (i, bar) in f.closed().iter().enumerate() {
                assert_eq!(Some(bar.time), expected["time"][i].as_i64(), "{kind}");
                assert_eq!(
                    bar.source_time,
                    expected["sourceTime"][i].as_i64(),
                    "{kind}"
                );
                assert_eq!(
                    Some(bar.close_time),
                    expected["closeTime"][i].as_i64(),
                    "{kind}"
                );
                for (value, key) in [
                    (bar.open, "open"),
                    (bar.high, "high"),
                    (bar.low, "low"),
                    (bar.close, "close"),
                ] {
                    let want = expected[key][i].as_f64().unwrap();
                    assert!(
                        (value - want).abs() < 1e-10,
                        "{kind} {key}: {value} != {want}"
                    );
                }
                assert_eq!(bar.volume, expected["volume"][i].as_f64(), "{kind}");
            }
        }
        let mut chart =
            egui_charts::widget::Chart::new(egui_charts::model::BarData::from_bars(vec![]));
        chart.set_chart_type(document_renderer(kind));
        chart.set_data(
            egui_charts::widget::SeriesId::MAIN,
            f.bars().filter_map(render_bar).collect(),
        );
        assert_eq!(
            chart.bars(egui_charts::widget::SeriesId::MAIN).len(),
            f.closed().len(),
            "{kind} display rows lost"
        );
    }
}

#[test]
fn committed_drawing_preview_preserves_utc_anchors_and_cannot_be_cleared_locally() {
    use egui_charts::{model::BarData, widget::Chart};
    use talyx_chart_native::{drawing_view::StoredDrawings, series_view::ExternalView};
    let mut f = Feed::default();
    let mut document = doc(1, "AAA", "candles");
    document["drawingGroup"] = json!("saved-instrument");
    document["document"]["drawings"] = json!({"saved-instrument":[
        {"id":"line-1","tool":"trendline","paneId":"price","visible":true,"locked":true,
         "points":[{"time":60001,"price":10.},{"time":120010,"price":12.}],
         "style":{"color":"#ffbb44","lineWidth":2.},"settings":{},"visibility":{}},
        {"id":"hide","tool":"hline","paneId":"price","visible":true,
         "points":[{"time":60000,"price":10.}],
         "style":{},"settings":{},"visibility":{"minutes":{"enabled":false,"from":1,"to":60}}}
    ],"other-group":[{"id":"not-shown","tool":"hline","points":[{"time":60000,"price":10.}]}]});
    frame(&mut f, document.clone()).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.), bar(180000, 12.)],
            json!({}),
        ),
    )
    .unwrap();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut drawings = StoredDrawings::default();
    let panes = ExternalView::default();
    drawings.sync(&mut chart, &f, &panes);
    assert_eq!(drawings.count(), 1);
    let d = &chart.drawings().drawings[0];
    assert!(!d.saveable);
    assert!(!d.user_edit_enabled);
    let anchors = chart.drawing_points(d.id).unwrap();
    assert_eq!(anchors[0].0.timestamp_millis(), 60001);
    assert_eq!(anchors[1].0.timestamp_millis(), 120010);
    chart.drawings_mut().clear_all();
    assert_eq!(chart.drawings().drawings.len(), 1);
    document["revision"] = json!(2);
    document["drawingGroup"] = json!("other-empty");
    frame(&mut f, document).unwrap();
    drawings.sync(&mut chart, &f, &panes);
    assert_eq!(drawings.count(), 0);
    assert!(chart.drawings().drawings.is_empty());
}

#[test]
fn temporary_server_end_reconnects_before_next_replace() {
    use tungstenite::{Message as Ws, accept};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let mut ws = accept(tcp).unwrap();
        ws.send(Ws::Text(
            json!({"end":{"code":"provider_restarted","message":"fixture restart"}})
                .to_string()
                .into(),
        ))
        .unwrap();
        drop(ws);
        let (tcp, _) = listener.accept().unwrap();
        let mut ws = accept(tcp).unwrap();
        ws.send(Ws::Text(
            bars("replace", vec![bar(120000, 18.)], json!({}))
                .to_string()
                .into(),
        ))
        .unwrap();
        ws.send(Ws::Text(json!({"end":null}).to_string().into()))
            .unwrap();
    });
    let worker = spawn(Source::Live(
        chart_url(&format!("http://{addr}"), "w", "c", "s").unwrap(),
    ));
    let mut f = Feed::default();
    let mut connections = 0;
    loop {
        match worker.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Connected => connections += 1,
            Event::Connecting | Event::Disconnected | Event::Error(_) => f.await_replace(),
            Event::Data(m) => {
                if let Message::Frame(m) = *m {
                    f.apply(m).unwrap();
                }
            }
            Event::Finished => break,
        }
    }
    server.join().unwrap();
    assert_eq!(connections, 2);
    assert_eq!(f.closed()[0].close, 18.);
}

#[test]
fn drawing_review_is_revision_group_and_geometry_guarded() {
    use egui_charts::{
        drawings::{Drawing, DrawingToolType},
        model::BarData,
        widget::Chart,
    };
    use talyx_chart_native::drawing_commit::{Draft, eligible, record};
    let mut f = Feed::default();
    let mut document = doc(10, "AAA", "candles");
    document["drawingGroup"] = json!("live-group");
    frame(&mut f, document.clone()).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.), bar(180000, 12.)],
            json!({}),
        ),
    )
    .unwrap();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut drawing = Drawing::new(0, DrawingToolType::TrendLine);
    drawing.color = [255, 187, 68, 255];
    drawing.stroke_width = 2.0;
    drawing.font_size = 12.0;
    let local = chart
        .create_drawing(
            drawing,
            &[
                (chrono::DateTime::from_timestamp_millis(60001).unwrap(), 10.),
                (
                    chrono::DateTime::from_timestamp_millis(120010).unwrap(),
                    12.,
                ),
            ],
        )
        .unwrap();
    assert!(eligible(&chart, local));
    let actual = record(&chart, local, "native-contract-fixture").unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/native_drawing.json")).unwrap();
    assert_eq!(actual, fixture);
    let draft = Draft::review(&chart, &f, local).unwrap();
    assert_eq!(draft.base_revision, 10);
    assert!(draft.matches_current(&chart, &f));
    assert!(!draft.confirmed(&f));
    chart
        .drawings_mut()
        .edit_drawing(local, |drawing| drawing.stroke_width = 3.0)
        .unwrap();
    assert!(!draft.matches_current(&chart, &f)); // geometry/style changed since review
    chart
        .drawings_mut()
        .edit_drawing(local, |drawing| drawing.stroke_width = 2.0)
        .unwrap();
    assert!(draft.matches_current(&chart, &f));
    document["drawingGroup"] = json!("other-group");
    frame(&mut f, document.clone()).unwrap();
    assert!(!draft.matches_current(&chart, &f));
    document["drawingGroup"] = json!("live-group");
    document["revision"] = json!(11);
    frame(&mut f, document.clone()).unwrap();
    assert!(!draft.matches_current(&chart, &f)); // don't rebase stale revision
    let draft = Draft::review(&chart, &f, local).unwrap();
    document["revision"] = json!(12);
    document["document"]["drawings"]["live-group"] = json!([draft.record.clone()]);
    frame(&mut f, document).unwrap();
    assert!(draft.confirmed(&f));
    assert!(!draft.matches_current(&chart, &f));
    let mut readonly = Drawing::new(0, DrawingToolType::HorizontalLine);
    readonly.user_edit_enabled = false;
    let hidden = chart
        .create_drawing(
            readonly,
            &[(chrono::DateTime::from_timestamp_millis(60000).unwrap(), 10.)],
        )
        .unwrap();
    assert!(!eligible(&chart, hidden));
    assert!(Draft::review(&chart, &f, hidden).is_err());
}

#[test]
fn native_plot_shapes_dynamic_colors_and_na_preserve_values_and_gaps() {
    use eframe::egui::Color32;
    use egui_charts::{ChartType, model::BarData, widget::Chart};
    use talyx_chart_native::series_view::ExternalView;
    let mut f = Feed::default();
    let mut document = doc(1, "AAA", "candles");
    document["document"]["panes"] = json!([{"id":"price","height":3.0,"collapsed":false},{"id":"momentum","height":1.0,"collapsed":false}]);
    document["document"]["indicators"] = json!([{"id":"plots","paneId":"momentum","visible":true,"name":"Rich","styles":{"step":{"lineStyle":"dashed"}}}]);
    frame(&mut f, document.clone()).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.), bar(180000, 12.)],
            json!({}),
        ),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"plots","op":"replace","time":[60000,120000,180000],
       "values":{"hist":[-2.,4.,null],"area":[1.,2.,3.],"step":[1.,null,3.],"pending":[1.,2.,3.]},
       "meta":[{"id":"hist","kind":"plot","title":"Histogram","style":"histogram","dynamic":true,"color":"#22AA22","histbase":1.0},
               {"id":"area","kind":"plot","title":"Area","style":"area","color":"#FFAA66AA"},
               {"id":"step","kind":"plot","title":"Step","style":"stepline","color":"#3344FF"},
               {"id":"pending","kind":"plot","style":"linebr"}],
       "colors":{"hist":["#FF0000FF","na",null]},"noScale":false})).unwrap();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 4);
    assert_eq!(view.pending_outputs, 0); // linebr now uses native custom geometry
    let (hist, hist_opt) = chart.series().find(|(_, o)| o.name == "Histogram").unwrap();
    assert_eq!(hist_opt.chart_type, ChartType::Columns);
    assert_eq!(hist_opt.columns_base, Some(1.0));
    let hist_bars = chart.bars(hist);
    assert_eq!(hist_bars[0].close, -2.);
    assert_eq!(
        hist_bars[0].colors.as_ref().unwrap().color,
        Some(Color32::RED)
    );
    assert_eq!(hist_bars[1].close, 4.);
    assert_eq!(
        hist_bars[1].colors.as_ref().unwrap().color,
        Some(Color32::TRANSPARENT)
    );
    assert!(hist_bars[2].is_whitespace());
    use talyx_chart_native::curve_view::CurvePoint;
    let area = view.rich.curve_series("plots", "area").unwrap();
    assert_eq!(chart.custom_points::<CurvePoint>(area).len(), 3);
    let step = view.rich.curve_series("plots", "step").unwrap();
    assert_eq!(chart.custom_points::<CurvePoint>(step)[1].value, None);
    let broken = view.rich.curve_series("plots", "pending").unwrap();
    assert_eq!(chart.custom_points::<CurvePoint>(broken)[2].value, Some(3.));
    frame(&mut f,json!({"type":"indicator","instanceId":"plots","op":"update","time":[60000],"values":{"hist":[-1.]},"colors":{"hist":[["#00FF00FF","na"]]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(chart.bars(hist)[0].close, -1.);
    assert_eq!(
        chart.bars(hist)[0].colors.as_ref().unwrap().color,
        Some(Color32::GREEN)
    );
    // Style overrides apply to visible colors, never reveal a scripted na.
    document["revision"] = json!(2);
    document["document"]["indicators"][0]["styles"]["hist"] = json!({"color":"#3399FFFF"});
    frame(&mut f, document).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(
        chart.bars(hist)[0].colors.as_ref().unwrap().color,
        Some(Color32::from_rgb(51, 153, 255))
    );
    assert_eq!(
        chart.bars(hist)[1].colors.as_ref().unwrap().color,
        Some(Color32::TRANSPARENT)
    );
}

#[test]
fn stored_drawing_edits_preserve_fields_and_require_exact_live_revision() {
    use talyx_chart_native::controls::Action;
    use talyx_chart_native::drawing_commit::{StoredDraft, stored_candidates};
    let mut f = Feed::default();
    let mut d = doc(10, "AAA", "candles");
    let before = json!({"id":"edit","tool":"trendline","paneId":"price","points":[{"time":60001,"price":10.0},{"time":120001,"price":12.0}],"locked":false,"visible":true,"sync":null,"style":{"color":"#aa0000","fontWeight":600},"name":"my entry","settings":{"extension":true},"visibility":{}});
    let mut locked = before.clone();
    locked["id"] = json!("locked");
    locked["locked"] = json!(true);
    let mut synced = before.clone();
    synced["id"] = json!("synced");
    synced["sync"] = json!("layout");
    let mut hidden = before.clone();
    hidden["id"] = json!("hidden");
    hidden["visible"] = json!(false);
    let mut other = before.clone();
    other["id"] = json!("other");
    other["paneId"] = json!("momentum");
    let mut unsupported = before.clone();
    unsupported["id"] = json!("unsupported");
    unsupported["tool"] = json!("unknown");
    d["drawingGroup"] = json!("live-group");
    d["document"]["drawings"]["live-group"] =
        json!([before.clone(), locked, synced, hidden, other, unsupported]);
    frame(&mut f, d.clone()).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            vec![bar(60000, 10.), bar(120000, 11.), bar(180000, 12.)],
            json!({}),
        ),
    )
    .unwrap();
    assert_eq!(stored_candidates(&f), vec![before.clone()]);
    let new = json!([{"time":60002,"price":10.25},{"time":120030,"price":13.0}]);
    let edit = StoredDraft::review(&f, &before, Some(new.clone())).unwrap();
    let delete = StoredDraft::review(&f, &before, None).unwrap();
    assert_eq!(
        edit.action(),
        Action::UpdateDrawingAnchors {
            base_revision: 10,
            id: "edit".into(),
            points: new.clone()
        }
    );
    assert_eq!(
        delete.action(),
        Action::DeleteDrawing {
            base_revision: 10,
            id: "edit".into()
        }
    );
    assert!(edit.matches_current(&f));
    assert!(delete.matches_current(&f));
    assert!(!edit.confirmed(&f));
    assert!(!delete.confirmed(&f));
    assert!(StoredDraft::review(&f, &before, Some(before["points"].clone())).is_err());
    assert!(StoredDraft::review(&f, &before, Some(json!([{"time":1,"price":null}]))).is_err());
    for record in d["document"]["drawings"]["live-group"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
    {
        assert!(StoredDraft::review(&f, record, None).is_err());
    }
    let mut duplicate = d.clone();
    duplicate["document"]["drawings"]["live-group"]
        .as_array_mut()
        .unwrap()
        .push(before.clone());
    frame(&mut f, duplicate).unwrap();
    assert!(!edit.matches_current(&f));
    frame(&mut f, d.clone()).unwrap();
    f.replay = true;
    assert!(!edit.matches_current(&f));
    f.replay = false;
    f.partial = true;
    assert!(!edit.matches_current(&f));
    f.partial = false;
    d["revision"] = json!(11);
    d["document"]["drawings"]["live-group"][0]["points"] = new.clone();
    let mut changed_style = d.clone();
    changed_style["document"]["drawings"]["live-group"][0]["style"]["color"] = json!("#000000");
    frame(&mut f, changed_style).unwrap();
    assert!(!edit.confirmed(&f)); // exact untouched fields matter
    frame(&mut f, d.clone()).unwrap();
    assert!(edit.confirmed(&f));
    assert!(!edit.matches_current(&f));
    assert!(!delete.confirmed(&f));
    let removal =
        StoredDraft::review(&f, &d["document"]["drawings"]["live-group"][0], None).unwrap();
    d["revision"] = json!(12);
    d["document"]["drawings"]["live-group"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    let mut wrong_group = d.clone();
    wrong_group["drawingGroup"] = json!("other-group");
    frame(&mut f, wrong_group).unwrap();
    assert!(!removal.confirmed(&f));
    frame(&mut f, d).unwrap();
    assert!(removal.confirmed(&f));
    f.await_replace();
    assert!(!removal.confirmed(&f));
    assert!(stored_candidates(&f).is_empty());
}

#[test]
fn pine_rich_hlines_fill_preserve_bounds_gaps_colors_and_panes() {
    use eframe::egui::Color32;
    use egui_charts::{
        model::{BarData, LineStyle},
        widget::{Chart, PaneId, SeriesId},
    };
    use talyx_chart_native::{
        rich_view::{BandPoint, RichContent, band_polygons, band_segments, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    let mut d = doc(1, "AAA", "candles");
    d["document"]["panes"] = json!([{"id":"price","height":3.},{"id":"osc","height":1.}]);
    d["document"]["indicators"] = json!([{"id":"rich","paneId":"osc","visible":true,"styles":{"upper":{"lineWidth":3,"lineStyle":"dotted"},"na-level":{"color":"#ffffff"},"fill#0":{"color":"#ff00ff40"}}}]);
    frame(&mut f, d.clone()).unwrap();
    let times = [60000, 120000, 180000, 240000, 300000, 360000];
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|&t| bar(t, 100.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"rich","op":"replace","time":times,"meta":[
        {"id":"a","kind":"plot","title":"A","color":"#009900"},
        {"id":"b","kind":"plot","title":"B","color":"#ffff00"},
        {"id":"upper","kind":"hline","price":70.,"color":"#123456","linestyle":"dashed","linewidth":1},
        {"id":"lower","kind":"hline","price":30.,"color":"#654321","linestyle":"dashed"},
        {"id":"na-level","kind":"hline","price":99.,"color":"na"},
        {"id":"main-level","kind":"hline","price":105.,"color":"#cccccc","force_overlay":true},
        {"id":"fill#0","kind":"fill","plot1":"a","plot2":"b","dynamic":true,"color":"#00ff0040","fillgaps":false},
        {"id":"fill#1","kind":"fill","hline1":"upper","hline2":"lower","color":"#aaaaaa22","fillgaps":true},
        {"id":"bad-fill","kind":"fill","plot1":"missing","plot2":"a"}],
        "values":{"a":[30.,60.,null,45.,35.,50.],"b":[50.,40.,30.,60.,55.,40.]},
        "colors":{"fill#0":[null,"#00ff0040",null,"na",["92","12","#ff000080","#00220040"],null]}
    })).unwrap();
    let (plans, pending) = plan(&f, &[("price".into(), 3.), ("osc".into(), 1.)]);
    assert_eq!(pending, 1);
    assert_eq!(plans.len(), 7);
    let upper = plans.iter().find(|p| p.key.1 == "upper").unwrap();
    let RichContent::Hline(line) = &upper.content else {
        panic!()
    };
    assert_eq!(line.price, 70.);
    assert_eq!(line.style, LineStyle::Dotted);
    assert_eq!(line.width, 3.);
    assert!(!line.axis_label);
    let fill = plans.iter().find(|p| p.key.1 == "fill#0").unwrap();
    let RichContent::Fill { points, bridge } = &fill.content else {
        panic!()
    };
    assert!(!bridge);
    assert_eq!(points[0].bounds, Some([30., 50.]));
    assert_eq!(points[1].bounds, Some([60., 40.]));
    assert_eq!(points[2].bounds, None);
    assert_eq!(points[3].bounds, None); // na overrides user's color
    assert_eq!(
        points[4].color,
        Color32::from_rgba_unmultiplied(255, 0, 255, 64)
    );
    assert_eq!(band_segments(points, false, 0..6), vec![(0, 1), (4, 5)]);
    assert_eq!(
        band_segments(points, true, 0..6),
        vec![(0, 1), (1, 4), (4, 5)]
    );
    assert_eq!(band_segments(points, true, 2..4), vec![(1, 4)]);
    assert_eq!(band_polygons(0., 10., [10., 20.], [30., 10.]).len(), 2);
    assert_eq!(band_polygons(0., 10., [10., 20.], [15., 30.]).len(), 1);
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 1);
    assert_eq!(view.count(), 7);
    let main = view.rich.line("rich", "main-level").unwrap();
    assert!(
        chart
            .price_lines(SeriesId::MAIN)
            .any(|(id, l)| id == main && l.price == 105.)
    );
    let band = view.rich.fill_series("rich", "fill#0").unwrap();
    assert_eq!(chart.custom_points::<BandPoint>(band), points);
    assert_eq!(chart.series_pane(band), view.pane("osc"));
    assert_ne!(view.pane("osc"), Some(PaneId::MAIN));
    let ctx = eframe::egui::Context::default();
    let mut painted = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(900., 600.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    assert!(!painted.shapes.is_empty());
    painted.textures_delta.clear();
    d["revision"] = json!(2);
    d["document"]["indicators"][0]["visible"] = json!(false);
    frame(&mut f, d).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 0);
    assert_eq!(view.pane("osc"), None);
    assert!(chart.price_line(main).is_none());
}

#[test]
fn actual_patched_pyne_worker_rich_golden_matches_native_plan() {
    use egui_charts::{
        model::{BarData, LineStyle},
        widget::Chart,
    };
    use talyx_chart_native::{
        rich_view::{BandPoint, RichContent, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    for line in include_str!("fixtures/pine_rich_golden.ndjson").lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    assert_eq!(f.closed().len(), 160);
    let (plans, pending) = plan(
        &f,
        &[
            ("price".into(), 3.),
            ("rsi".into(), 1.),
            ("bands".into(), 1.),
        ],
    );
    assert_eq!(pending, 0);
    assert_eq!(plans.len(), 9);
    let upper = plans
        .iter()
        .find(|p| p.key == ("builtin-rsi".into(), "hline#0".into()))
        .unwrap();
    let RichContent::Hline(line) = &upper.content else {
        panic!()
    };
    assert_eq!(line.price, 70.0);
    assert_eq!(line.style, LineStyle::Dashed);
    let rsi = plans
        .iter()
        .find(|p| p.key == ("builtin-rsi".into(), "fill#0".into()))
        .unwrap();
    let RichContent::Fill { points, .. } = &rsi.content else {
        panic!()
    };
    assert!(points.iter().all(|p| p.bounds == Some([70., 30.])));
    let band = plans
        .iter()
        .find(|p| p.key == ("custom-band".into(), "fill#0".into()))
        .unwrap();
    let RichContent::Fill { points, .. } = &band.content else {
        panic!()
    };
    let original = &f.indicators["custom-band"];
    for point in points {
        let t = point.time.timestamp_millis();
        let raw = original
            .color("fill#0", t)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("na");
        let source = original
            .rows
            .value("left", t)
            .zip(original.rows.value("right", t))
            .map(|(a, b)| [a, b]);
        assert_eq!(point.bounds, if raw == "na" { None } else { source });
    }
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 0);
    assert_eq!(view.count(), 9);
    let series = view.rich.fill_series("custom-band", "fill#0").unwrap();
    assert_eq!(chart.custom_points::<BandPoint>(series), points);
    assert_eq!(chart.series_pane(series), view.pane("bands"));
}

#[test]
fn actual_pyne_curve_golden_preserves_all_six_modes_and_exact_na() {
    use eframe::egui::{Color32, Pos2, Rect};
    use egui_charts::{model::BarData, widget::Chart};
    use talyx_chart_native::{
        curve_view::{
            CurveMode, CurvePoint, clip_segment, curve_path, curve_segments, isolated_points,
        },
        rich_view::{RichContent, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    for line in include_str!("fixtures/pine_curve_golden.ndjson").lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let panes = [
        ("price".into(), 2.),
        ("lines".into(), 1.),
        ("steps".into(), 1.),
        ("areas".into(), 1.),
        ("broken-area".into(), 1.),
    ];
    let (plans, pending) = plan(&f, &panes);
    assert_eq!(plans.len(), 7);
    assert_eq!(pending, 0);
    let curve = |id: &str, name: &str| {
        let p = plans
            .iter()
            .find(|p| p.key.0 == id && p.key.1 == name)
            .unwrap();
        let RichContent::Curve { points, style } = &p.content else {
            panic!()
        };
        (points, style)
    };
    let (continuous, style) = curve("lines", "Continuous Line");
    assert_eq!(style.mode, CurveMode::Line);
    assert_eq!(continuous[5].value, Some(-5.));
    assert_eq!(continuous[6].value, None);
    assert_eq!(continuous[11].value, Some(1.));
    assert!(curve_segments(continuous, style.mode, 0..15).contains(&(5, 11)));
    assert!(curve_segments(continuous, style.mode, 6..10).contains(&(5, 11)));
    let (broken, style) = curve("lines", "Broken Line");
    assert_eq!(style.mode, CurveMode::LineBr);
    assert!(!curve_segments(broken, style.mode, 0..15).contains(&(5, 11)));
    assert_eq!(broken[11].color, Color32::from_rgb(76, 175, 80)); // actual destination row
    let (step, style) = curve("steps", "Continuous Step");
    assert_eq!(style.mode, CurveMode::Step);
    assert!(curve_segments(step, style.mode, 0..12).contains(&(4, 9)));
    let a = Pos2::new(1., 2.);
    let b = Pos2::new(8., 9.);
    assert_eq!(curve_path(a, b, style.mode), vec![a, Pos2::new(8., 2.), b]);
    let (step_br, style) = curve("steps", "Broken Step");
    assert_eq!(style.mode, CurveMode::StepBr);
    assert!(!curve_segments(step_br, style.mode, 0..15).contains(&(4, 9)));
    assert_eq!(step_br[13].value, Some(8.));
    assert_eq!(step_br[13].color, Color32::TRANSPARENT);
    assert!(!curve_segments(step_br, style.mode, 0..15).contains(&(12, 13)));
    let (area, style) = curve("areas", "Dynamic Area");
    assert_eq!(style.mode, CurveMode::Area);
    assert!(curve_segments(area, style.mode, 0..15).contains(&(6, 10)));
    assert_eq!(
        area[13].fill_color,
        Color32::from_rgba_unmultiplied(41, 98, 255, 0x8c)
    );
    let (area_br, style) = curve("broken-area", "Broken Area");
    assert_eq!(style.mode, CurveMode::AreaBr);
    assert_eq!(style.histbase, 2.);
    assert!(!curve_segments(area_br, style.mode, 0..15).contains(&(6, 10)));
    assert_eq!(
        area_br[13].fill_color,
        Color32::from_rgba_unmultiplied(76, 175, 80, 0x59)
    );
    let mut isolated = broken[..3].to_vec();
    isolated[0].value = None;
    isolated[2].value = None;
    assert_eq!(isolated_points(&isolated, CurveMode::LineBr, 0..3), vec![1]);
    assert!(isolated_points(&isolated, CurveMode::Line, 0..3).is_empty());
    let clipped = clip_segment(
        Pos2::new(-100000., 5.),
        Pos2::new(100000., 5.),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(10., 10.)),
    )
    .unwrap();
    assert!((clipped.0 - 0.5).abs() < 0.0001 && (clipped.1 - 0.50005).abs() < 0.0001);
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 7);
    assert_eq!(view.pending_outputs, 0);
    for p in plans {
        let id = view.rich.curve_series(&p.key.0, &p.key.1).unwrap();
        let RichContent::Curve { points, .. } = p.content else {
            panic!()
        };
        assert_eq!(chart.custom_points::<CurvePoint>(id), points);
        assert_eq!(chart.series_pane(id), view.pane(&p.pane));
    }
    let step_id = view.rich.curve_series("steps", "Broken Step").unwrap();
    let t = f.closed().last().unwrap().time;
    frame(&mut f,json!({"type":"indicator","instanceId":"steps","op":"update","time":[t],"values":{"Broken Step":[99.]},"colors":{"Broken Step":["na"]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(
        view.rich.curve_series("steps", "Broken Step"),
        Some(step_id)
    );
    let last = chart.custom_points::<CurvePoint>(step_id).last().unwrap();
    assert_eq!(last.value, Some(99.));
    assert_eq!(last.color, Color32::TRANSPARENT);
    let mut updated_doc: Value = serde_json::from_str(
        include_str!("fixtures/pine_curve_golden.ndjson")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    updated_doc["revision"] = json!(2);
    updated_doc["document"]["indicators"][1]["styles"] =
        json!({"Broken Step":{"color":"#ffffff","lineStyle":"dotted"}});
    frame(&mut f, updated_doc).unwrap();
    view.sync(&mut chart, &f);
    let step_id = view.rich.curve_series("steps", "Broken Step").unwrap();
    let points = chart.custom_points::<CurvePoint>(step_id);
    assert_eq!(points[1].color, Color32::WHITE);
    assert_eq!(points.last().unwrap().color, Color32::TRANSPARENT);
    let ctx = eframe::egui::Context::default();
    let mut painted = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                eframe::egui::vec2(1100., 800.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    assert!(!painted.shapes.is_empty());
    painted.textures_delta.clear();
}

#[test]
fn custom_curve_keeps_distinct_projected_display_times_within_one_minute() {
    use egui_charts::{
        model::{BarData, Timeframe},
        widget::Chart,
    };
    use talyx_chart_native::{curve_view::CurvePoint, series_view::ExternalView};
    let mut f = Feed::default();
    let mut d = doc(1, "AAA", "renko");
    d["document"]["indicators"] = json!([{"id":"curve","paneId":"price","visible":true}]);
    frame(&mut f, d).unwrap();
    let times = [60000, 60001, 60002, 60003];
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|&t| bar(t, 11.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    frame(
        &mut f,
        json!({"type":"indicator","instanceId":"curve","op":"replace","time":times,
       "meta":[{"id":"p","kind":"plot","style":"linebr"}],"values":{"p":[1.,null,3.,4.]}}),
    )
    .unwrap();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    chart.set_timeframe(Timeframe::Min1);
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    let id = view.rich.curve_series("curve", "p").unwrap();
    let points = chart.custom_points::<CurvePoint>(id);
    assert_eq!(
        points
            .iter()
            .map(|p| p.time.timestamp_millis())
            .collect::<Vec<_>>(),
        times
    );
    assert_eq!(
        points.iter().map(|p| p.value).collect::<Vec<_>>(),
        vec![Some(1.), None, Some(3.), Some(4.)]
    );
}

#[test]
fn actual_pyne_offset_window_format_and_tracking_golden() {
    use eframe::egui::{Color32, Pos2, Rect};
    use egui_charts::{
        model::{BarData, SeriesFormat},
        scales::StudyFormat,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{
        curve_view::{CurvePoint, tracked_value},
        rich_view::{RichContent, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    for line in include_str!("fixtures/pine_offset_golden.ndjson").lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    assert_eq!(times.len(), 160);
    let panes = [
        ("price".into(), 2.),
        ("offset".into(), 1.),
        ("percent".into(), 1.),
        ("amount".into(), 1.),
        ("columns".into(), 1.),
    ];
    let (plans, pending) = plan(&f, &panes);
    assert_eq!(pending, 1); // missing positive future slots, not silent extrapolation
    assert_eq!(plans.len(), 4);
    let curve = |name: &str| {
        let RichContent::Curve { points, style } =
            &plans.iter().find(|p| p.key.1 == name).unwrap().content
        else {
            panic!()
        };
        (points, style)
    };
    let (past, past_style) = curve("Past Window");
    // show_last applied to SOURCE rows 136..159 before -3 offset.
    assert_eq!(past.len(), 24);
    assert_eq!(
        (
            past[0].logical,
            past[0].time.timestamp_millis(),
            past[0].value
        ),
        (133, times[133], Some(0.25))
    );
    assert_eq!(past[0].color, Color32::from_rgb(76, 175, 80));
    assert_eq!(past[3].value, None);
    assert_eq!(past.last().unwrap().logical, 156);
    assert_eq!(
        tracked_value(past, past_style),
        Some((6.25, Color32::from_rgb(242, 54, 69)))
    );
    let (future, future_style) = curve("Future Window");
    assert_eq!(future.len(), 20);
    assert_eq!(
        (
            future[0].logical,
            future[0].time.timestamp_millis(),
            future[0].value
        ),
        (140, times[140], Some(4.25))
    );
    assert_eq!(future.last().unwrap().logical, 159);
    assert!(future_style.future_clipped);
    assert!(tracked_value(future, future_style).is_none());
    let (pct, pct_style) = curve("Percent");
    assert_eq!(pct.len(), 36);
    assert_eq!(pct_style.value_format, StudyFormat::Percent);
    assert_eq!(pct_style.precision, Some(1));
    assert_eq!(tracked_value(pct, pct_style).unwrap().0, 4.75);
    let (volume, volume_style) = curve("Volume Curve");
    assert_eq!(volume.len(), 35);
    assert_eq!(volume_style.value_format, StudyFormat::Volume);
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 5);
    assert_eq!(view.pending_outputs, 1);
    let past_id = view.rich.curve_series("offset", "Past Window").unwrap();
    let pct_id = view.rich.curve_series("percent", "Percent").unwrap();
    let volume_id = view.rich.curve_series("amount", "Volume Curve").unwrap();
    assert_eq!(chart.custom_points::<CurvePoint>(past_id), past);
    let pct_study = chart.indicators().find(|(id, _)| *id == pct_id).unwrap().1;
    assert_eq!(pct_study.format_value(4.75), "4.8%");
    let vol_study = chart
        .indicators()
        .find(|(id, _)| *id == volume_id)
        .unwrap()
        .1;
    assert_eq!(vol_study.format_value(-12345.), "-12.35K");
    let (columns_id, options) = chart
        .series()
        .find(|(_, opts)| opts.name == "Volume Columns")
        .unwrap();
    assert_eq!(
        options.style.display_format.unwrap().kind,
        SeriesFormat::Volume
    );
    assert!(options.style.price_line_visible);
    let columns = chart.bars(columns_id);
    assert_eq!(columns.len(), 30);
    assert_eq!(
        (columns[0].time.timestamp_millis(), columns[0].close),
        (times[128], 12000.)
    );
    assert_eq!(
        columns[0].colors.as_ref().unwrap().color,
        Some(Color32::from_rgb(242, 54, 69))
    );
    assert_eq!(columns.last().unwrap().time.timestamp_millis(), times[157]);
    // New forming row advances the window and reveals exactly one previously
    // unresolved +4 value at the received timestamp. Before its indicator
    // frame arrives, negative terminal is whitespace, never stale tracking.
    let t = times[159] + 60000;
    frame(
        &mut f,
        json!({"type":"update","bar":bar(t,100.),"replay":false}),
    )
    .unwrap();
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    assert_eq!(
        view.rich.curve_series("offset", "Past Window"),
        Some(past_id)
    );
    let p = chart.custom_points::<CurvePoint>(past_id);
    assert_eq!((p[0].logical, p[0].value), (134, Some(1.25)));
    assert_eq!(p.last().unwrap().value, None);
    let future_id = view.rich.curve_series("offset", "Future Window").unwrap();
    let future = chart.custom_points::<CurvePoint>(future_id);
    assert_eq!(future.last().unwrap().time.timestamp_millis(), t);
    assert_eq!(future.last().unwrap().value, Some(7.25)); // source 156 now has a real target
    frame(&mut f,json!({"type":"indicator","instanceId":"offset","op":"update","time":[t],
        "values":{"Past Window":[99.],"Future Window":[103.]}, "colors":{"Past Window":["#0088ff"]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(
        chart
            .custom_points::<CurvePoint>(past_id)
            .last()
            .unwrap()
            .value,
        Some(99.)
    );
    let ctx = eframe::egui::Context::default();
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(1200., 850.))),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();
}

#[test]
fn logical_offsets_clip_unknown_sessions_and_show_last_zero() {
    use talyx_chart_native::series::plot_rows;
    let mut f = Feed::default();
    let times = [60000, 60001, 180000, 180002];
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|&t| bar(t, 11.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    let (rows, pending) = plot_rows(&f, &json!({"offset":-2,"show_last":3}));
    assert!(!pending);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].source_time, rows[0].target_time, rows[0].logical),
        (180000, 60000, 0)
    );
    assert_eq!((rows[1].source_time, rows[1].target_time), (180002, 60001));
    let (rows, pending) = plot_rows(&f, &json!({"offset":2}));
    assert!(pending);
    assert_eq!(
        rows.iter()
            .map(|r| (r.source_time, r.target_time))
            .collect::<Vec<_>>(),
        vec![(60000, 180000), (60001, 180002)]
    );
    let (rows, pending) = plot_rows(&f, &json!({"show_last":0,"offset":25}));
    assert!(rows.is_empty() && !pending);
    let (rows, pending) = plot_rows(&f, &json!({"offset":i64::MAX}));
    assert!(rows.is_empty() && pending);
    let (rows, pending) = plot_rows(&f, &json!({"offset":i64::MIN}));
    assert!(rows.is_empty() && !pending);
}

#[test]
fn actual_patched_pyne_worker_fill_offsets_align_targets_colors_and_window() {
    use eframe::egui::Color32;
    use egui_charts::{
        model::BarData,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{
        rich_view::{BandPoint, RichContent, band_segments, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    for line in include_str!("fixtures/pine_fill_offset_golden.ndjson").lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let panes = [
        ("price".into(), 2.),
        ("same".into(), 1.),
        ("mixed".into(), 1.),
        ("past".into(), 1.),
    ];
    let (plans, pending) = plan(&f, &panes);
    assert_eq!(pending, 5); // 3 positive curves and 2 fills with future slots
    let band = |name: &str| {
        let RichContent::Fill { points, bridge } = &plans
            .iter()
            .find(|p| p.key.0 == name && p.key.1 == "fill#0")
            .unwrap()
            .content
        else {
            panic!()
        };
        (points, *bridge)
    };
    let (same, bridge) = band("same");
    assert!(!bridge);
    assert_eq!(same.len(), 30);
    assert_eq!(same[0].time.timestamp_millis(), times[130]);
    assert_eq!(same[0].bounds, None); // source 127 has na color
    assert_eq!(same[1].bounds, None); // source 128 has na value
    assert_eq!(same[2].bounds, Some([18., 9.])); // source 129 despite boundary's show_last=10
    assert_eq!(
        same[2].color,
        Color32::from_rgba_unmultiplied(76, 175, 80, 128)
    );
    assert_eq!(same.last().unwrap().bounds, Some([12., 3.])); // source 156
    assert_eq!(same.last().unwrap().time.timestamp_millis(), times[159]);

    let (mixed, bridge) = band("mixed");
    assert!(bridge);
    assert_eq!(mixed.len(), 33);
    assert_eq!(mixed[0].time.timestamp_millis(), times[127]);
    assert_eq!(mixed[0].bounds, Some([26., 9.])); // source 131/125
    assert_eq!(
        mixed[0].color,
        Color32::from_rgba_unmultiplied(41, 98, 255, 115)
    ); // COLOR at 127
    assert_eq!(mixed[4].bounds, None); // target 131 color na, not either source
    assert_eq!(mixed[3].bounds, None); // source 128 for second plot na
    assert!(
        band_segments(mixed, true, 0..mixed.len())
            .iter()
            .any(|(a, b)| b - a > 1)
    );
    assert!(mixed[29..].iter().all(|p| p.bounds.is_none())); // no source 160+ for negative offset

    let (past, _) = band("past");
    assert_eq!(past.len(), 160);
    assert_eq!(past[0].bounds, Some([17., 3.]));
    assert_eq!(
        past[0].color,
        Color32::from_rgba_unmultiplied(156, 39, 176, 89)
    ); // source 2 gradient top
    assert_eq!(
        past[1].color,
        Color32::from_rgba_unmultiplied(8, 153, 129, 89)
    );
    assert_eq!(past[157].bounds, Some([24., 10.]));
    assert!(past[158..].iter().all(|p| p.bounds.is_none()));

    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 5);
    let id = view.rich.fill_series("same", "fill#0").unwrap();
    assert_eq!(chart.custom_points::<BandPoint>(id), same);
    // Advance by a real, deliberately non-uniform timestamp; now a previously
    // pending shifted value is renderable, while the target show_last moves.
    let t = times[159] + 180000;
    frame(
        &mut f,
        json!({"type":"update","bar":bar(t,100.),"replay":false}),
    )
    .unwrap();
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    assert_eq!(view.rich.fill_series("same", "fill#0"), Some(id));
    let shifted = chart.custom_points::<BandPoint>(id);
    assert_eq!(shifted.len(), 30);
    assert_eq!(shifted[0].time.timestamp_millis(), times[131]);
    assert_eq!(shifted.last().unwrap().time.timestamp_millis(), t);
    assert_eq!(shifted.last().unwrap().bounds, Some([13., 4.]));
}

#[test]
fn fill_mixed_plot_hline_and_zero_window_guard_index_bounds() {
    use talyx_chart_native::rich_view::{RichContent, plan};
    let mut f = Feed::default();
    let mut d = doc(1, "AAA", "candles");
    d["document"]["indicators"] = json!([{"id":"i","paneId":"price","visible":true}]);
    frame(&mut f, d).unwrap();
    let times = [60000, 120000, 360000, 420000];
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|&t| bar(t, 100.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    frame(
        &mut f,
        json!({"type":"indicator","instanceId":"i","op":"replace","time":times,
        "meta":[{"id":"a","kind":"plot","offset":-1,"show_last":1},
            {"id":"h","kind":"hline","price":10.},
            {"id":"mixed","kind":"fill","plot1":"a","hline2":"h","show_last":3,"color":"#123456"},
            {"id":"zero","kind":"fill","plot1":"a","hline2":"h","show_last":0,"color":"#123456"},
            {"id":"extreme","kind":"plot","offset":i64::MIN},
            {"id":"extreme-fill","kind":"fill","plot1":"extreme","hline2":"h","color":"#123456"}],
        "values":{"a":[1.,2.,3.,4.],"extreme":[1.,2.,3.,4.]}}),
    )
    .unwrap();
    let (plans, pending) = plan(&f, &[("price".into(), 1.)]);
    assert_eq!(pending, 0);
    let band = |name: &str| {
        let RichContent::Fill { points, .. } =
            &plans.iter().find(|p| p.key.1 == name).unwrap().content
        else {
            panic!()
        };
        points
    };
    assert_eq!(
        band("mixed").iter().map(|p| p.bounds).collect::<Vec<_>>(),
        vec![Some([3., 10.]), Some([4., 10.]), None]
    );
    assert_eq!(band("mixed")[1].time.timestamp_millis(), 360000);
    assert!(band("zero").is_empty());
    assert!(band("extreme-fill").iter().all(|p| p.bounds.is_none()));
}

#[test]
fn actual_patched_pyne_worker_point_markers_preserve_web_modes() {
    use eframe::egui::{Color32, Pos2};
    use egui_charts::{model::BarData, scales::StudyFormat, widget::Chart};
    use talyx_chart_native::{
        curve_view::{
            CurveMode, CurvePoint, curve_path, curve_segments, marker_indices, tracked_value,
        },
        rich_view::{RichContent, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    for line in include_str!("fixtures/pine_marker_golden.ndjson").lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let panes = [
        ("price".into(), 2.),
        ("points".into(), 1.),
        ("steps".into(), 1.),
    ];
    let (plans, pending) = plan(&f, &panes);
    assert_eq!(pending, 1); // only the three unknown future Cross slots
    assert_eq!(plans.len(), 4);
    let curve = |name: &str| {
        let RichContent::Curve { points, style } =
            &plans.iter().find(|p| p.key.1 == name).unwrap().content
        else {
            panic!()
        };
        (points, style)
    };
    let (circles, style) = curve("Circles");
    assert_eq!(style.mode, CurveMode::Circles);
    assert_eq!(style.marker_radius, Some(4.));
    assert_eq!(circles.len(), 48);
    assert_eq!(
        (
            circles[0].logical,
            circles[0].time.timestamp_millis(),
            circles[0].value
        ),
        (110, times[110], Some(8.))
    );
    assert_eq!(circles[0].color, Color32::from_rgb(76, 175, 80));
    assert_eq!(circles[45].value, None); // source 157
    assert_eq!(circles[46].value, Some(9.)); // explicit color=na is not numeric whitespace
    assert_eq!(circles[46].color, Color32::TRANSPARENT);
    let indices = marker_indices(circles, style, 0..48);
    assert_eq!(indices.first(), Some(&47)); // newest painted first
    assert!(indices.contains(&0) && !indices.contains(&45) && !indices.contains(&46));
    assert!(curve_segments(circles, style.mode, 0..48).is_empty());
    assert_eq!(
        tracked_value(circles, style),
        Some((10., Color32::from_rgb(242, 54, 69)))
    );

    let (cross, style) = curve("Cross");
    assert_eq!(style.mode, CurveMode::Cross);
    assert_eq!(style.marker_radius, Some(3.)); // same round marker as circles
    assert_eq!(cross.len(), 37);
    assert_eq!(
        (
            cross[0].logical,
            cross[0].time.timestamp_millis(),
            cross[0].value
        ),
        (123, times[123], Some(20.))
    );
    assert!(style.future_clipped);
    assert!(curve_segments(cross, style.mode, 0..37).is_empty());
    assert_eq!(marker_indices(cross, style, 0..2), vec![1, 0]);

    let (hidden, style) = curve("Hidden Points");
    assert_eq!(style.marker_radius, None);
    assert!(marker_indices(hidden, style, 0..36).is_empty());
    assert!(curve_segments(hidden, style.mode, 0..36).is_empty());
    assert_eq!(CurveMode::Cross.marker_radius(-1.), None);
    assert_eq!(CurveMode::Circles.marker_radius(0.), None);

    let (step, style) = curve("Step Diamonds");
    assert_eq!(style.mode, CurveMode::StepDiamond);
    assert_eq!(style.marker_radius, Some(3.)); // LWC default lineWidth/2+2
    assert_eq!(style.value_format, StudyFormat::Percent);
    assert_eq!(style.precision, Some(1));
    assert_eq!(step.len(), 55);
    assert_eq!(step[0].value, Some(7.));
    assert_eq!(step[0].color, Color32::TRANSPARENT);
    assert_eq!(marker_indices(step, style, 0..3), vec![2, 1]);
    assert!(curve_segments(step, style.mode, 0..55).contains(&(7, 9))); // bridge missing row source113
    assert_eq!(
        curve_path(Pos2::new(1., 2.), Pos2::new(3., 4.), style.mode),
        vec![Pos2::new(1., 2.), Pos2::new(3., 2.), Pos2::new(3., 4.)]
    );
    assert_eq!(
        tracked_value(step, style),
        Some((6., Color32::from_rgb(8, 153, 129)))
    );

    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 1);
    assert_eq!(view.count(), 4);
    let circle_id = view.rich.curve_series("points", "Circles").unwrap();
    assert_eq!(chart.custom_points::<CurvePoint>(circle_id), circles);
    // User linewidth and color override changes marker size but never reveals
    // an explicit script na. Negative/zero width produce no point geometry.
    let mut docframe: serde_json::Value = serde_json::from_str(
        include_str!("fixtures/pine_marker_golden.ndjson")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    docframe["revision"] = json!(2);
    docframe["document"]["indicators"][0]["styles"] =
        json!({"Circles":{"lineWidth":5,"color":"#123456"},"Cross":{"lineWidth":-1}});
    frame(&mut f, docframe).unwrap();
    let (updated, _) = plan(&f, &panes);
    let band = |name: &str| {
        let RichContent::Curve { points, style } =
            &updated.iter().find(|p| p.key.1 == name).unwrap().content
        else {
            panic!()
        };
        (points, style)
    };
    let (p, style) = band("Circles");
    assert_eq!(style.marker_radius, Some(6.));
    assert_eq!(p[0].color, Color32::from_rgb(18, 52, 86));
    assert_eq!(p[46].color, Color32::TRANSPARENT);
    let (p, style) = band("Cross");
    assert_eq!(style.marker_radius, None);
    assert!(marker_indices(p, style, 0..p.len()).is_empty());
}

#[test]
fn actual_liquidation_backend_stacked_and_mirrored_columns() {
    use egui_charts::{model::BarData, widget::Chart};
    use talyx_chart_native::{curve_view::CurvePoint, series_view::ExternalView};
    let mut f = Feed::default();
    for line in include_str!("fixtures/liquidation_golden.ndjson").lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 0);
    assert_eq!(view.count(), 8); // each has two columns, net curve and real zero hline
    let ids = |chart: &Chart, view: &ExternalView, pane: &str| {
        let pane = view.pane(pane).unwrap();
        let find = |name| {
            chart
                .series()
                .find(|(id, o)| {
                    chart.series_pane(*id) == Some(pane)
                        && (o.name == name || o.name == format!("{name} (stacked total)"))
                })
                .unwrap()
                .0
        };
        (find("Short liquidations"), find("Long liquidations"))
    };
    let (short, long) = ids(&chart, &view, "stacked");
    let (ms, ml) = ids(&chart, &view, "mirrored");
    assert_eq!(
        chart
            .bars(short)
            .iter()
            .take(3)
            .map(|b| b.close)
            .collect::<Vec<_>>(),
        vec![4500., 7000., 9500.]
    );
    assert_eq!(chart.bars(long)[0].close, 4500.);
    assert!(chart.bars(short)[3].is_whitespace());
    assert!(chart.bars(long)[3].is_whitespace());
    assert_eq!(chart.bars(ms)[0].close, 0.);
    assert_eq!(chart.bars(ml)[0].close, -4500.);
    assert_eq!(chart.bars(ml)[4].close, -0.);
    let ctx = eframe::egui::Context::default();
    let mut paint = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1200., 900.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    paint.textures_delta.clear();
    assert_eq!(chart.format_series_price(ml, -4500.).unwrap(), "4.50K");
    assert_eq!(chart.format_series_price(ml, -0.).unwrap(), "0");
    assert!(chart.series_order(short).unwrap() < chart.series_order(long).unwrap());
    let series_option =
        |chart: &Chart, id| chart.series().find(|(i, _)| *i == id).unwrap().1.clone();
    assert!(!series_option(&chart, short).style.last_value_visible);
    assert_eq!(
        series_option(&chart, short).name,
        "Short liquidations (stacked total)"
    );
    assert!(series_option(&chart, long).style.last_value_visible);
    assert!(series_option(&chart, ml).style.last_value_visible);
    let net = view.rich.curve_series("mirrored", "net_liq").unwrap();
    assert_eq!(
        chart.custom_points::<CurvePoint>(net)[0].value,
        Some(-4500.)
    );

    let mut docframe: serde_json::Value = serde_json::from_str(
        include_str!("fixtures/liquidation_golden.ndjson")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    docframe["revision"] = json!(2);
    docframe["document"]["indicators"][0]["styles"] = json!({"long_liq":{"visible":false}});
    frame(&mut f, docframe.clone()).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(chart.bars(short)[1].close, 1000.);
    assert!(series_option(&chart, short).style.last_value_visible);
    assert_eq!(series_option(&chart, short).name, "Short liquidations");
    // Reopen the peer and hide/reopen the sum: the sum must still be beneath
    // its long peer, not cover it due to the new native series handle.
    docframe["revision"] = json!(3);
    docframe["document"]["indicators"][0]["styles"] = json!({"short_liq":{"visible":false}});
    frame(&mut f, docframe.clone()).unwrap();
    view.sync(&mut chart, &f);
    docframe["revision"] = json!(4);
    docframe["document"]["indicators"][0]["styles"] = json!({});
    frame(&mut f, docframe).unwrap();
    view.sync(&mut chart, &f);
    let (new_short, new_long) = ids(&chart, &view, "stacked");
    assert_ne!(new_short, short);
    assert_eq!(chart.bars(new_short)[1].close, 7000.);
    assert!(chart.series_order(new_short).unwrap() < chart.series_order(new_long).unwrap());
    assert!(!series_option(&chart, new_short).style.last_value_visible);
}

#[test]
fn stacked_inverted_source_values_preserve_raw_whitespace_offsets_and_format() {
    use eframe::egui::Color32;
    use egui_charts::{model::BarData, widget::Chart};
    use talyx_chart_native::{
        curve_view::{CurvePoint, tracked_value},
        rich_view::{RichContent, plan},
        series_view::ExternalView,
    };
    let mut f = Feed::default();
    let mut d = doc(1, "AAA", "candles");
    d["document"]["indicators"] = json!([{"id":"combo","paneId":"price","visible":true}]);
    frame(&mut f, d.clone()).unwrap();
    let times = [60000, 120000, 300000, 420000, 480000];
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|&t| bar(t, 100.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"combo","op":"replace","time":times,
      "values":{"p":[1.,2.,null,4.,5.],"peer":[10.,null,20.,30.,40.],"extra":[100.,100.,100.,100.,100.],"col":[1.,null,3.,4.,5.]},
      "meta":[{"id":"p","kind":"plot","style":"line","stackWith":"peer","invert":true,"format":"volume","offset":-1,"show_last":4,"trackprice":true,"dynamic":true,"color":"#ff0000"},
              {"id":"peer","kind":"plot","style":"line","invert":true,"stackWith":"extra","offset":2},
              {"id":"extra","kind":"plot","style":"line"},
              {"id":"col","kind":"plot","style":"columns","stackWith":"peer","invert":true,"offset":1,"show_last":4,"dynamic":true,"color":"#abcdef","trackprice":true}],
      "colors":{"p":[null,null,null,"na","#00ff00"],"col":[null,null,"#ff0000",null,null]}})).unwrap();
    let (plans, pending) = plan(&f, &[("price".into(), 1.)]);
    assert_eq!(pending, 1); // peer +2 future slots
    let RichContent::Curve { points, style } =
        &plans.iter().find(|p| p.key.1 == "p").unwrap().content
    else {
        panic!()
    };
    assert_eq!(
        points.iter().map(|p| p.value).collect::<Vec<_>>(),
        vec![Some(-2.), None, Some(-34.), Some(-45.)]
    );
    assert_eq!(points[0].time.timestamp_millis(), times[0]); // source1 shifted -1
    assert_eq!(points[2].color, Color32::TRANSPARENT);
    assert!(style.stacked && style.abs_volume);
    assert_eq!(tracked_value(points, style), Some((-45., Color32::GREEN)));
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 2); // curve peer and +1 columns clipped
    let p_id = view.rich.curve_series("combo", "p").unwrap();
    assert_eq!(chart.custom_points::<CurvePoint>(p_id), points);
    let study = chart.indicators().find(|(i, _)| *i == p_id).unwrap().1;
    assert_eq!(study.settings().untagged_plots, vec![0]);
    assert_eq!(study.format_value(-1234.), "1.23K");
    let col = chart
        .series()
        .find(|(_, o)| o.name == "col (stacked total)")
        .unwrap()
        .0;
    let colbars = chart.bars(col);
    assert!(colbars[0].is_whitespace());
    assert_eq!(colbars[1].close, -23.);
    assert_eq!(colbars[1].time.timestamp_millis(), times[3]);
    assert_eq!(
        colbars[1].colors.as_ref().unwrap().color,
        Some(Color32::RED)
    );
    assert_eq!(colbars[2].close, -34.);
    // Peer-style hiding disables stacking, not inversion or source offsets.
    d["revision"] = json!(2);
    d["document"]["indicators"][0]["styles"] = json!({"peer":{"visible":false}});
    frame(&mut f, d).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 1);
    let pid = view.rich.curve_series("combo", "p").unwrap();
    let points = chart.custom_points::<CurvePoint>(pid);
    assert_eq!(points[2].value, Some(-4.));
    assert_eq!(points[3].value, Some(-5.));
    assert!(
        chart
            .indicators()
            .find(|(i, _)| *i == pid)
            .unwrap()
            .1
            .settings()
            .untagged_plots
            .is_empty()
    );
    assert_eq!(chart.bars(col)[1].close, -3.);
    // Update the raw source, display remains projected to its actual target bar.
    frame(&mut f,json!({"type":"indicator","instanceId":"combo","op":"update","time":[480000],"values":{"p":[8.]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(
        chart.custom_points::<CurvePoint>(pid).last().unwrap().value,
        Some(-8.)
    );
}

#[test]
fn actual_pyne_annotations_keep_source_color_offset_and_native_anchors() {
    use eframe::egui::Color32;
    use egui_charts::{
        model::{BarData, Marker, MarkerPos, MarkerShape},
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{
        marker_view::{Anchor, plan},
        series_view::ExternalView,
    };
    let fixture = include_str!("fixtures/pine_annotation_golden.ndjson");
    let mut f = Feed::default();
    for line in fixture.lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let (plans, pending) = plan(&f);
    assert_eq!(pending, 1); // Letter at source 159 -> logical 161; no invented timestamp
    assert_eq!(plans.len(), 6); // excludes display.data_window
    let by = |name: &str| {
        plans
            .iter()
            .find(|p| {
                p.markers.first().is_some_and(|(_, _, m)| {
                    m.id.as_ref().unwrap().contains(&format!("\"{name}\""))
                })
            })
            .unwrap()
    };
    let buy = by("Buy");
    assert_eq!(
        buy.markers
            .iter()
            .map(|(i, _, m)| (*i, m.time.timestamp_millis()))
            .collect::<Vec<_>>(),
        vec![(119, times[117]), (133, times[131]), (147, times[145])]
    );
    let m = &buy.markers[0].2;
    assert_eq!(
        (m.position, m.shape, m.color, m.size, m.text.as_deref()),
        (
            MarkerPos::BelowBar,
            MarkerShape::ArrowUp,
            Color32::from_rgb(76, 175, 80),
            1.5,
            Some("BUY")
        )
    );
    let letters = by("Letter");
    assert_eq!(letters.markers.len(), 6);
    assert_eq!(letters.markers[0].2.time.timestamp_millis(), times[119]);
    assert_eq!(
        (
            letters.markers[0].2.position,
            letters.markers[0].2.shape,
            letters.markers[0].2.size,
            letters.markers[0].2.text.as_deref()
        ),
        (
            MarkerPos::AboveBar,
            MarkerShape::Circle,
            0.75,
            Some("R REV")
        )
    );
    let arrows = by("Direction");
    assert_eq!(
        arrows
            .markers
            .iter()
            .map(|(i, _, _)| *i)
            .collect::<Vec<_>>(),
        vec![104, 121, 126, 143, 148]
    );
    assert_eq!(
        (
            arrows.markers[0].2.position,
            arrows.markers[0].2.shape,
            arrows.markers[0].2.color
        ),
        (
            MarkerPos::AboveBar,
            MarkerShape::ArrowDown,
            Color32::from_rgb(242, 54, 69)
        )
    );
    assert_eq!(
        (
            arrows.markers[1].2.position,
            arrows.markers[1].2.shape,
            arrows.markers[1].2.color
        ),
        (
            MarkerPos::BelowBar,
            MarkerShape::ArrowUp,
            Color32::from_rgb(8, 153, 129)
        )
    );
    let absolute = by("Absolute");
    assert_eq!(absolute.markers.len(), 4);
    let m = &absolute.markers[0].2;
    assert_eq!(m.position, MarkerPos::AtPriceMiddle);
    assert_eq!(m.shape, MarkerShape::Square); // original LWC diamond mapping, not native diamond
    assert_eq!(
        m.price,
        f.indicators["signals"].rows.value("Absolute", times[102])
    );
    assert_eq!(m.size, 2.);
    assert_eq!(by("Forced").anchor, Anchor::Main);
    assert_eq!(
        by("Forced").markers[0].2.time.timestamp_millis(),
        times[118]
    );
    assert_eq!(
        by("Local").anchor,
        Anchor::Local {
            instance: "local".into(),
            plot: "Anchor".into()
        }
    );
    assert_eq!(by("Local").markers[0].2.shape, MarkerShape::Square);

    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    assert!(chart.set_markers(
        SeriesId::MAIN,
        vec![
                Marker::new(chrono::DateTime::from_timestamp_millis(times[118]).unwrap())
                    .with_id("not-pine")
                    .with_text("other owner")
            ]
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 1);
    assert_eq!(view.count(), 7); // 6 marker outputs and actual local column series
    let local = chart
        .series()
        .find(|(_, opt)| opt.name == "Anchor")
        .unwrap()
        .0;
    assert_eq!(chart.series_pane(local), view.pane("local"));
    assert_eq!(chart.markers(local).len(), 4);
    assert_eq!(chart.markers(SeriesId::MAIN).len(), 23); // 22 Pine annotations, one external owner
    assert!(
        chart.markers(SeriesId::MAIN)[1..]
            .windows(2)
            .all(|w| w[0].time <= w[1].time)
    );
    view.sync(&mut chart, &f);
    assert_eq!(chart.markers(SeriesId::MAIN).len(), 23); // no duplicates
    // A local relative marker must never be interpolated onto an absent
    // host value by the widget. Mark the output pending, then restore.
    let local_t = times[121];
    frame(&mut f,json!({"type":"indicator","instanceId":"local","op":"append","time":[local_t],"values":{"Anchor":[null]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 2);
    assert_eq!(chart.markers(local).len(), 3);
    frame(&mut f,json!({"type":"indicator","instanceId":"local","op":"append","time":[local_t],"values":{"Anchor":[5.]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 1);
    assert_eq!(chart.markers(local).len(), 4);
    let mut docframe: Value = serde_json::from_str(fixture.lines().next().unwrap()).unwrap();
    docframe["revision"] = json!(2);
    docframe["document"]["indicators"][0]["styles"] =
        json!({"Buy":{"visible":false},"Letter":{"color":"#FFFFFF"}});
    frame(&mut f, docframe.clone()).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(chart.markers(SeriesId::MAIN).len(), 20);
    // Original markerOutput ignores style.color, including for a char with text.
    let letter = chart
        .markers(SeriesId::MAIN)
        .iter()
        .find(|m| m.text.as_deref() == Some("R REV"))
        .unwrap();
    assert_eq!(letter.color, Color32::from_rgb(255, 152, 0));
    let t = times[156];
    frame(&mut f,json!({"type":"indicator","instanceId":"signals","op":"append","time":[t],"values":{"Letter":[0.]}})).unwrap();
    view.sync(&mut chart, &f);
    assert!(
        !chart
            .markers(SeriesId::MAIN)
            .iter()
            .any(|m| m.time.timestamp_millis() == times[158] && m.text.as_deref() == Some("R REV"))
    );
    // Actual incoming target bar releases the held +2 marker.
    let t1 = times[159] + 60000;
    let t2 = t1 + 60000;
    frame(
        &mut f,
        bars("append", vec![bar(t1, 120.), bar(t2, 121.)], json!({})),
    )
    .unwrap();
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 0);
    assert!(
        chart
            .markers(SeriesId::MAIN)
            .iter()
            .any(|m| m.time.timestamp_millis() == t2 && m.text.as_deref() == Some("R REV"))
    );
    docframe["revision"] = json!(3);
    docframe["document"]["indicators"][0]["visible"] = json!(false);
    docframe["document"]["indicators"][1]["visible"] = json!(false);
    frame(&mut f, docframe).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(chart.markers(SeriesId::MAIN).len(), 1);
    assert_eq!(
        chart.markers(SeriesId::MAIN)[0].id.as_deref(),
        Some("not-pine")
    );
    assert!(chart.markers(local).is_empty());
    f.await_replace();
    view.sync(&mut chart, &f);
    assert_eq!(chart.markers(SeriesId::MAIN).len(), 1);
}

#[test]
fn annotations_do_not_fallback_to_wrong_local_series_or_invent_time() {
    use talyx_chart_native::marker_view::{Anchor, plan};
    let mut f = Feed::default();
    let times = vec![60000, 120000, 300000];
    let mut d = doc(1, "BTC", "candles");
    d["document"]["panes"] = json!([{"id":"price"},{"id":"local"}]);
    d["document"]["indicators"] = json!([{"id":"i","paneId":"local","visible":true}]);
    frame(&mut f, d).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|t| bar(*t, 10.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"i","op":"replace","time":times,
        "meta":[{"id":"line","kind":"plot"},{"id":"columns","kind":"plot","style":"histogram"},
          {"id":"local","kind":"shape"},{"id":"offset","kind":"shape","force_overlay":true,"offset":1,"show_last":3},
          {"id":"extreme","kind":"shape","force_overlay":true,"offset":i64::MAX},
          {"id":"left","kind":"shape","force_overlay":true,"offset":i64::MIN},
          {"id":"zero","kind":"shape","force_overlay":true,"show_last":0},
          {"id":"only","kind":"shape","force_overlay":true,"display":"data_window"}],
        "values":{"line":[1.,2.,3.],"columns":[1.,2.,3.],"local":[1.,1.,1.],"offset":[null,1.,0.],
        "extreme":[1.,0.,null],"left":[1.,1.,1.],"zero":[1.,1.,1.],"only":[1.,1.,1.]}})).unwrap();
    let (p, pending) = plan(&f);
    assert_eq!(pending, 2); // unsupported first local line host, huge positive offset
    assert_eq!(p.len(), 4);
    assert!(p.iter().all(|p| p.anchor == Anchor::Main));
    assert_eq!(p[0].markers.len(), 1);
    assert_eq!(p[0].markers[0].2.time.timestamp_millis(), 300000);
    assert!(p[1..].iter().all(|p| p.markers.is_empty()));
}

#[test]
fn actual_pyne_ohlc_preserves_four_columns_and_independent_color_channels() {
    use eframe::egui::Color32;
    use egui_charts::{
        ChartType,
        model::{BarData, SeriesFormat},
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::series_view::ExternalView;
    let fixture = include_str!("fixtures/pine_ohlc_golden.ndjson");
    let mut f = Feed::default();
    for line in fixture.lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 9); // 8 OHLC series + 1 local signal; data_window not mounted
    assert_eq!(view.pending_outputs, 1); // one mark has no valued local OHLC host
    let id = |chart: &Chart, name: &str| chart.series().find(|(_, o)| o.name == name).unwrap().0;
    let d = id(&chart, "Dynamic Candles");
    let wick = id(&chart, "Wick Only");
    let all_na = id(&chart, "All NA");
    let unnamed = id(&chart, "Unnamed Body");
    let forced = id(&chart, "Forced Candles");
    let dynamic_bar = id(&chart, "Dynamic Bars");
    let static_bar = id(&chart, "Static Bars");
    let hidden = id(&chart, "Hidden Bars");
    assert_eq!(chart.series_pane(d), view.pane("candles"));
    assert_eq!(chart.series_pane(dynamic_bar), view.pane("bars"));
    assert_eq!(
        chart.series_pane(forced),
        Some(egui_charts::widget::PaneId::MAIN)
    );
    assert!(chart.series_order(forced).unwrap() < chart.series_order(SeriesId::MAIN).unwrap());
    let options = |chart: &Chart, id| chart.series().find(|(s, _)| *s == id).unwrap().1.clone();
    let o = options(&chart, d);
    assert_eq!(o.chart_type, ChartType::Candles);
    assert_eq!(o.candle_border_width, 1.);
    assert!(!o.style.price_line_visible);
    assert_eq!(options(&chart, dynamic_bar).chart_type, ChartType::Bars);
    assert_eq!(
        options(&chart, dynamic_bar)
            .style
            .display_format
            .unwrap()
            .kind,
        SeriesFormat::Percentage
    );
    assert_eq!(
        options(&chart, dynamic_bar)
            .style
            .display_format
            .unwrap()
            .precision,
        1
    );
    assert_eq!(
        options(&chart, static_bar)
            .style
            .display_format
            .unwrap()
            .kind,
        SeriesFormat::Volume
    );

    let data = &f.indicators["candles"];
    let bars = chart.bars(d);
    assert_eq!(bars.len(), 72);
    assert_eq!(bars[0].time.timestamp_millis(), times[88]);
    assert!(bars[0].is_whitespace()); // all channels explicitly NA, real numeric columns
    let b = &bars[1]; // source89
    let raw = |part: &str, i: usize| {
        data.rows
            .value(&format!("Dynamic Candles ({part})"), times[i])
            .unwrap()
    };
    assert_eq!(
        (b.open, b.high, b.low, b.close),
        (
            raw("open", 89),
            raw("high", 89),
            raw("low", 89),
            raw("close", 89)
        )
    );
    let colors = b.colors.as_ref().unwrap();
    assert_eq!(
        (colors.color, colors.wick, colors.border),
        (
            Some(Color32::from_rgb(242, 54, 69)),
            Some(Color32::from_rgb(255, 152, 0)),
            Some(Color32::from_rgb(41, 98, 255))
        )
    );
    let b = &bars[4]; // source92: NA body, colored wick+border, not whitespace
    assert!(!b.is_whitespace());
    assert_eq!(b.close, raw("close", 92));
    let c = b.colors.as_ref().unwrap();
    assert_eq!(
        (c.color, c.wick, c.border),
        (
            Some(Color32::TRANSPARENT),
            Some(Color32::from_rgb(255, 152, 0)),
            Some(Color32::from_rgb(41, 98, 255))
        )
    );
    assert!(bars[91 - 88].is_whitespace()); // missing close at source91
    assert!(bars[96 - 88].is_whitespace());
    let wb = &chart.bars(wick)[0];
    assert!(!wb.is_whitespace());
    let c = wb.colors.as_ref().unwrap();
    assert_eq!(
        (c.color, c.wick, c.border),
        (
            Some(Color32::TRANSPARENT),
            Some(Color32::from_rgb(156, 39, 176)),
            Some(Color32::TRANSPARENT)
        )
    );
    assert!(chart.bars(all_na).iter().all(|b| b.is_whitespace()));
    let un = &chart.bars(unnamed)[0];
    assert_eq!(un.time.timestamp_millis(), times[144]);
    assert!(!un.is_whitespace());
    let c = un.colors.as_ref().unwrap();
    // Dynamic unnamed body is clear, while its unnamed border falls back to
    // the series color rather than the transparent body actually painted.
    assert_eq!(
        (c.color, c.wick, c.border),
        (
            Some(Color32::TRANSPARENT),
            Some(Color32::from_rgb(8, 153, 129)),
            Some(options(&chart, unnamed).color)
        )
    );
    assert!(chart.bars(forced)[0].is_whitespace());
    let b = &chart.bars(forced)[2];
    assert!(!b.is_whitespace());
    assert_eq!(
        b.close,
        data.rows
            .value("Forced Candles (close)", times[102])
            .unwrap()
    );
    let db = chart.bars(dynamic_bar);
    assert_eq!(db.len(), 80);
    assert!(db[0].is_whitespace());
    assert_eq!(
        db[1].colors.as_ref().unwrap().color,
        Some(Color32::from_rgb(0, 188, 212))
    );
    assert!(db[8].is_whitespace()); // source88 has absent close
    assert!(chart.bars(hidden).iter().all(|b| b.is_whitespace()));
    assert_eq!(chart.markers(d).len(), 2);
    assert!(
        chart
            .markers(d)
            .iter()
            .all(|m| m.time.timestamp_millis() != times[144])
    );
    assert!(chart.markers(SeriesId::MAIN).is_empty());

    // A color override never exposes any script-NA channel. Each visible
    // channel changes independently rather than using a single body color.
    let mut docframe: Value = serde_json::from_str(fixture.lines().next().unwrap()).unwrap();
    docframe["revision"] = json!(2);
    docframe["document"]["display"]["scales"] = json!({"indicatorLabels":false});
    docframe["document"]["indicators"][0]["styles"] =
        json!({"Dynamic Candles":{"color":"#123456"},"Wick Only":{"color":"#FEDCBA"}});
    frame(&mut f, docframe.clone()).unwrap();
    view.sync(&mut chart, &f);
    let c = chart.bars(d)[4].colors.as_ref().unwrap();
    let override_color = Color32::from_rgb(18, 52, 86);
    assert_eq!(
        (c.color, c.wick, c.border),
        (
            Some(Color32::TRANSPARENT),
            Some(override_color),
            Some(override_color)
        )
    );
    assert!(chart.bars(d)[0].is_whitespace());
    let c = chart.bars(wick)[0].colors.as_ref().unwrap();
    assert_eq!(
        (c.color, c.wick, c.border),
        (
            Some(Color32::TRANSPARENT),
            Some(Color32::from_rgb(254, 220, 186)),
            Some(Color32::TRANSPARENT)
        )
    );
    assert!(!options(&chart, d).style.last_value_visible);
    frame(&mut f,json!({"type":"indicator","instanceId":"candles","op":"append","time":[times[159]],"values":{},"behindChart":false})).unwrap();
    view.sync(&mut chart, &f);
    assert!(chart.series_order(forced).unwrap() > chart.series_order(SeriesId::MAIN).unwrap());
    // Force-overlay no-scale is an unsupported independent scale, not a
    // silent price-pane substitution or invented price.
    frame(&mut f,json!({"type":"indicator","instanceId":"candles","op":"append","time":[times[159]],"values":{},"noScale":true})).unwrap();
    view.sync(&mut chart, &f);
    assert!(chart.series().all(|(_, o)| o.name != "Forced Candles"));
    assert!(view.pending_outputs >= 2);
    docframe["revision"] = json!(3);
    docframe["document"]["indicators"][0]["visible"] = json!(false);
    frame(&mut f, docframe).unwrap();
    view.sync(&mut chart, &f);
    assert!(chart.series().all(|(_, o)| o.name != "Dynamic Candles"));
    assert!(chart.markers(d).is_empty());
    f.await_replace();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 0);
}

#[test]
fn ohlc_wire_offsets_and_missing_or_invalid_rows_never_invent_prices() {
    use eframe::egui::Color32;
    use talyx_chart_native::ohlc_view::plan;
    let mut f = Feed::default();
    let times = vec![60000, 120000, 300000, 360000, 420000];
    frame(&mut f, doc(1, "BTC", "candles")).unwrap();
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|t| bar(*t, 10.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    let meta = json!({"id":"ohlc","kind":"candle","show_last":4,"offset":1,"color":"#112233"});
    frame(
        &mut f,
        json!({"type":"indicator","instanceId":"i","op":"replace","time":times,
        "meta":[meta.clone()],
        "values":{"ohlc (open)":[1.,2.,3.,4.,5.],"ohlc (high)":[2.,4.,null,3.,7.],
                  "ohlc (low)":[0.,1.,2.,3.,4.],"ohlc (close)":[2.,3.,4.,5.,6.]}}),
    )
    .unwrap();
    let p = plan(&f, &f.indicators["i"], &meta, None, Color32::WHITE);
    assert!(p.pending);
    assert_eq!(p.bars.len(), 3);
    assert_eq!(p.bars[0].time.timestamp_millis(), times[2]);
    assert_eq!(
        (
            p.bars[0].open,
            p.bars[0].high,
            p.bars[0].low,
            p.bars[0].close
        ),
        (2., 4., 1., 3.)
    );
    assert_eq!(p.bars[1].time.timestamp_millis(), times[3]);
    assert!(p.bars[1].is_whitespace()); // absent high
    assert_eq!(p.bars[2].time.timestamp_millis(), times[4]);
    assert!(p.bars[2].is_whitespace()); // invalid high, no auto repair or dropped logical slot
    assert!(!p.terminal_label);
    frame(&mut f, bars("append", vec![bar(600000, 11.)], json!({}))).unwrap();
    let p = plan(&f, &f.indicators["i"], &meta, None, Color32::WHITE);
    assert_eq!(p.bars.len(), 3);
    assert_eq!(p.bars[2].time.timestamp_millis(), 600000);
    assert_eq!(
        (
            p.bars[2].open,
            p.bars[2].high,
            p.bars[2].low,
            p.bars[2].close
        ),
        (5., 7., 4., 6.)
    );
    assert!(p.pending); // malformed host row and still-unreceived future logical slot
}

#[test]
fn actual_pyne_colors_keep_call_and_provider_order_and_background_panes() {
    use eframe::egui::{Color32, Shape};
    use egui_charts::{
        model::{BarColors, BarData},
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{color_view::ColorView, series_view::ExternalView};
    let fixture = include_str!("fixtures/pine_color_golden.ndjson");
    let mut f = Feed::default();
    for line in fixture.lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let mut cv = ColorView::default();
    let p = cv.plan(&f);
    let yellow = Color32::from_rgb(253, 216, 53);
    let fuchsia = Color32::from_rgb(224, 64, 251);
    let aqua = Color32::from_rgb(0, 188, 212);
    let blue = Color32::from_rgba_unmultiplied(41, 98, 255, 0x38);
    let orange = Color32::from_rgba_unmultiplied(255, 152, 0, 0x4d);
    let teal = Color32::from_rgba_unmultiplied(8, 153, 129, 0x52);
    let purple = Color32::from_rgba_unmultiplied(156, 39, 176, 0x59);
    assert_eq!((p.bar_calls, p.bg_calls), (3, 4));
    assert_eq!(p.bars[&times[0]], yellow);
    assert_eq!(p.bars[&times[2]], fuchsia); // later call offset -1: source3
    assert_eq!(p.bars[&times[3]], aqua); // local script colors main bars, offset +1
    assert_eq!(p.bars[&times[13]], aqua); // second provider wins over base yellow
    assert!(!p.bars.contains_key(&times[4]));
    let bg = &p.backgrounds["price"];
    assert_eq!(bg.len(), 2); // two alpha layers, not one overwritten color
    assert_eq!(bg[0][&times[0]], blue);
    // Original colorOf ignores show_last; actual output declares show_last=3.
    assert_eq!(bg[0][&times[3]], orange); // later color at source2 + 1 wins blue
    assert!(!bg[0].contains_key(&times[5]));
    assert_eq!(bg[1][&times[8]], purple); // negative offset from source10
    assert_eq!(p.backgrounds["local"][0][&times[1]], teal);
    assert!(!p.backgrounds["local"][0].contains_key(&times[3]));
    // A background-only subpane still exists without a fake numeric series.
    let mut main = f.bars().filter_map(render_bar).collect::<Vec<_>>();
    let mut other = BarColors::default();
    other.color = Some(Color32::WHITE);
    other.top_line = Some(Color32::LIGHT_BLUE);
    main[0].colors = Some(Box::new(other.clone()));
    let before = main.clone();
    let mut chart = Chart::new(BarData::from_bars(main));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 0);
    assert_eq!(view.count(), 7);
    let local = view.pane("local").unwrap();
    assert!(
        chart
            .series()
            .all(|(id, _)| chart.series_pane(id) != Some(local))
    );
    let first = &chart.bars(SeriesId::MAIN)[0];
    let c = first.colors.as_ref().unwrap();
    assert_eq!(
        (c.color, c.wick, c.border, c.top_line),
        (Some(yellow), Some(yellow), Some(yellow), other.top_line)
    );
    // All actual prices, payload and times remain verbatim.
    for (before, after) in before.iter().zip(chart.bars(SeriesId::MAIN)) {
        assert_eq!(
            (
                before.time,
                before.open,
                before.high,
                before.low,
                before.close,
                before.volume,
                &before.payload
            ),
            (
                after.time,
                after.open,
                after.high,
                after.low,
                after.close,
                after.volume,
                &after.payload
            )
        );
    }
    let ctx = eframe::egui::Context::default();
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1200., 800.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    fn painted(shape: &Shape, color: Color32) -> bool {
        match shape {
            Shape::Rect(r) => r.fill == color,
            Shape::Vec(v) => v.iter().any(|s| painted(s, color)),
            _ => false,
        }
    }
    // All layers paint actual rectangle geometry, including the no-plot pane.
    for color in [blue, orange, teal, purple] {
        assert!(
            output.shapes.iter().any(|s| painted(&s.shape, color)),
            "missing background {color:?}"
        );
    }
    output.textures_delta.clear();

    // A partial row update does not re-register its provider, but a new
    // presentation style does, matching the web's Map insertion order.
    frame(&mut f,json!({"type":"indicator","instanceId":"base","op":"append","time":[times[13]],"values":{},"colors":{"barcolor#0":["#FDD835FF"]}})).unwrap();
    view.sync(&mut chart, &f);
    let read = |chart: &Chart, i: usize| {
        chart.bars(SeriesId::MAIN)[i]
            .colors
            .as_ref()
            .and_then(|c| c.color)
    };
    assert_eq!(read(&chart, 13), Some(aqua));
    let mut d: Value = serde_json::from_str(fixture.lines().next().unwrap()).unwrap();
    d["revision"] = json!(2);
    d["document"]["indicators"][0]["styles"] =
        json!({"barcolor#0":{"color":"#112233"},"bgcolor#1":{"color":"#AA0000"}});
    frame(&mut f, d.clone()).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(read(&chart, 13), Some(Color32::from_rgb(17, 34, 51))); // base rebuilt after local, now wins
    assert_eq!(read(&chart, 4), None); // an override cannot reveal script NA
    let p = view.colors.plan(&f);
    assert_eq!(
        p.backgrounds["price"][1][&times[3]],
        Color32::from_rgb(170, 0, 0)
    );

    // Update only a current row to NA, exposing earlier provider rather than
    // retaining the adapter's previous color.
    frame(&mut f,json!({"type":"indicator","instanceId":"base","op":"append","time":[times[13]],"values":{},"colors":{"barcolor#0":["na"]}})).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(read(&chart, 13), Some(aqua));

    // Preserve a later external owner updating a color while our paint was
    // mounted. Other channels restore only if they are still adapter-owned.
    let mut incoming = chart.bars(SeriesId::MAIN).to_vec();
    incoming[0].colors.as_mut().unwrap().color = Some(Color32::LIGHT_GREEN);
    chart.set_data(SeriesId::MAIN, incoming);
    d["revision"] = json!(3);
    d["document"]["indicators"][0]["visible"] = json!(false);
    d["document"]["indicators"][1]["visible"] = json!(false);
    frame(&mut f, d).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.count(), 0);
    assert!(view.pane("local").is_none());
    let c = chart.bars(SeriesId::MAIN)[0].colors.as_ref().unwrap();
    assert_eq!(
        (c.color, c.wick, c.border, c.top_line),
        (Some(Color32::LIGHT_GREEN), None, None, other.top_line)
    );
    assert_eq!(read(&chart, 13), None);
    f.await_replace();
    view.sync(&mut chart, &f);
    assert!(!view.colors.active());
    assert_eq!(read(&chart, 0), Some(Color32::LIGHT_GREEN));
}

#[test]
fn pine_bar_colors_do_not_recolor_unsupported_or_reconnected_main_bars() {
    use eframe::egui::Color32;
    use egui_charts::{
        ChartType,
        model::{BarColors, BarData},
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::series_view::ExternalView;
    let fixture = include_str!("fixtures/pine_color_golden.ndjson");
    let mut f = Feed::default();
    for line in fixture.lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    chart.set_chart_type(ChartType::HollowCandles);
    view.sync(&mut chart, &f);
    // Find a rising, colored actual bar; the hollow web mode uses clear
    // body but preserves explicitly colored wick and border.
    let rising = chart
        .bars(SeriesId::MAIN)
        .iter()
        .find(|b| b.close >= b.open && b.colors.is_some())
        .unwrap();
    assert_eq!(
        rising.colors.as_ref().unwrap().color,
        Some(Color32::TRANSPARENT)
    );
    assert_eq!(
        rising.colors.as_ref().unwrap().wick,
        rising.colors.as_ref().unwrap().border
    );
    // Rebuild on ordinary supported type, then unsupported preview.
    chart.set_chart_type(ChartType::Bars);
    view.sync(&mut chart, &f);
    assert_eq!(
        chart.bars(SeriesId::MAIN)[0].colors.as_ref().unwrap().color,
        Some(Color32::from_rgb(253, 216, 53))
    );
    chart.set_chart_type(ChartType::Line);
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 3);
    assert!(
        chart
            .bars(SeriesId::MAIN)
            .iter()
            .all(|b| b.colors.is_none())
    );
    chart.set_chart_type(ChartType::Candles);
    view.sync(&mut chart, &f);
    // Existing forming data can be newly replaced by its canonical render
    // bar; the adapter must repaint it from the underlying color source.
    frame(
        &mut f,
        json!({"type":"update","replay":false,"bar":bar(times[159]+60000,120.)}),
    )
    .unwrap();
    let latest = f.forming().unwrap();
    chart.update(SeriesId::MAIN, render_bar(latest).unwrap());
    view.sync(&mut chart, &f);
    let mut canon = f.bars().filter_map(render_bar).collect::<Vec<_>>();
    let mut own = BarColors::default();
    own.color = Some(Color32::RED);
    canon[0].colors = Some(Box::new(own.clone()));
    chart.set_data(SeriesId::MAIN, canon);
    view.sync(&mut chart, &f);
    f.await_replace();
    view.sync(&mut chart, &f);
    assert_eq!(chart.bars(SeriesId::MAIN)[0].colors.as_deref(), Some(&own));
    assert!(
        chart.bars(SeriesId::MAIN)[1..]
            .iter()
            .all(|b| b.colors.is_none())
    );
}

#[test]
fn color_offsets_repaint_only_received_replay_and_forming_rows() {
    use eframe::egui::Color32;
    use egui_charts::{
        model::BarData,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::series_view::ExternalView;
    let fixture = include_str!("fixtures/pine_color_golden.ndjson");
    let mut f = Feed::default();
    for line in fixture.lines() {
        frame(&mut f, serde_json::from_str(line).unwrap()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    let fuchsia = Color32::from_rgb(224, 64, 251);
    view.sync(&mut chart, &f);
    assert_eq!(
        chart.bars(SeriesId::MAIN)[2].colors.as_ref().unwrap().color,
        Some(fuchsia)
    );
    // Enter replay, only three original source times are received. The
    // negative offset at source3 can no longer paint target2.
    frame(
        &mut f,
        json!({"type":"replay","active":true,"at":times[2],"end":false}),
    )
    .unwrap();
    let mut short: Value = serde_json::from_str(fixture.lines().nth(1).unwrap()).unwrap();
    short["replay"] = json!(true);
    for key in [
        "time",
        "closeTime",
        "open",
        "high",
        "low",
        "close",
        "volume",
    ] {
        short[key].as_array_mut().unwrap().truncate(3);
    }
    frame(&mut f, short).unwrap();
    // Prior live worker rows are retired. Simulate the next replay worker
    // replacement using only the three already received fixture rows.
    assert!(f.indicators.is_empty());
    for line in fixture.lines().skip(2) {
        let mut v: Value = serde_json::from_str(line).unwrap();
        if v["type"] != "indicator" {
            continue;
        }
        v["replay"] = json!(true);
        v["op"] = json!("replace");
        v["time"].as_array_mut().unwrap().truncate(3);
        for field in ["values", "colors"] {
            for column in v[field].as_object_mut().unwrap().values_mut() {
                column.as_array_mut().unwrap().truncate(3);
            }
        }
        frame(&mut f, v).unwrap();
    }
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    assert_eq!(chart.bars(SeriesId::MAIN).len(), 3);
    assert!(chart.bars(SeriesId::MAIN)[2].colors.is_none());
    assert!(
        !frame(
            &mut f,
            json!({"type":"update","replay":false,"bar":bar(times[3],100.)})
        )
        .unwrap()
    );
    // Now replay actually receives the next bar and the worker's row.
    frame(
        &mut f,
        json!({"type":"update","replay":true,"bar":bar(times[3],102.)}),
    )
    .unwrap();
    frame(&mut f,json!({"type":"indicator","instanceId":"base","op":"append","replay":true,"time":[times[3]],"values":{},"colors":{"barcolor#1":["#E040FBFF"]}})).unwrap();
    chart.update(SeriesId::MAIN, render_bar(f.forming().unwrap()).unwrap());
    view.sync(&mut chart, &f);
    assert_eq!(chart.bars(SeriesId::MAIN).len(), 4);
    assert_eq!(
        chart.bars(SeriesId::MAIN)[2].colors.as_ref().unwrap().color,
        Some(fuchsia)
    );
    assert_eq!(
        chart.bars(SeriesId::MAIN)[3].colors.as_ref().unwrap().color,
        Some(Color32::from_rgb(0, 188, 212))
    ); // source2 +1 released by actual target3
    assert!(f.bars().all(|b| b.time <= times[3]));
}

#[test]
fn actual_pyne_drawing_snapshot_delta_and_read_only_rendering() {
    use eframe::egui::{Color32, Shape};
    use egui_charts::{
        model::BarData,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{
        script_drawings::{Extend, ScriptShape, ScriptTarget, Style, plan},
        series_view::ExternalView,
    };
    let fixture = include_str!("fixtures/pine_drawing_golden.ndjson");
    let frames: Vec<Value> = fixture
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mut f = Feed::default();
    for v in &frames[..3] {
        frame(&mut f, v.clone()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let state = &f.indicators["drawing"].script_drawings;
    assert!(state.bar_index_valid);
    assert_eq!((state.bar_index_offset, state.bar_index_shift), (0, 0));
    let ids = |state: &talyx_chart_native::script_drawings::DrawingState, family: &str| {
        state.snapshot.as_ref().unwrap()[family]
            .iter()
            .map(|v| v["id"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(state, "lines"), vec![1, 3, 4, 5]);
    assert_eq!(ids(state, "boxes"), vec![2, 6]);
    let (p, pending) = plan(&f);
    assert_eq!(pending, 0);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].target, ScriptTarget::Main);
    assert!(p[0].behind); // actual worker's behindChart
    assert_eq!(
        p[1].target,
        ScriptTarget::Local {
            instance: "drawing".into(),
            plot: "Local host".into(),
            pane: "local".into()
        }
    );
    assert!(!p[1].behind);
    assert_eq!(p.iter().map(|g| g.shapes.len()).sum::<usize>(), 6);
    assert!(matches!(&p[0].shapes[0], ScriptShape::Box { id: 6, .. }));
    assert!(
        matches!(&p[0].shapes[1],ScriptShape::Line{id:3,at,prices,style:Style::ArrowRight,..} if at[0].timestamp_millis()==times[133] && at[1].timestamp_millis()==times[144]+30000 && prices[1]>prices[0])
    );
    assert!(matches!(
        &p[0].shapes[2],
        ScriptShape::Line {
            id: 4,
            style: Style::Dotted,
            extend: Extend::Right,
            ..
        }
    ));
    assert!(
        matches!(&p[1].shapes[2],ScriptShape::Line{id:5,extend:Extend::Both,at,..} if at[0]==at[1])
    );
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 0);
    assert_eq!(view.scripts.count, 6);
    assert_eq!(view.count(), 7); // one real local host, six read-only script objects
    assert!(chart.drawings().drawings.is_empty());
    for v in &frames[3..] {
        frame(&mut f, v.clone()).unwrap();
    }
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    let state = &f.indicators["drawing"].script_drawings;
    assert_eq!(ids(state, "lines"), vec![1, 3, 4, 7]); // worker drops prior moving object
    assert_eq!(ids(state, "boxes"), vec![2, 6]); // existing box remains in place
    assert_eq!(
        state.snapshot.as_ref().unwrap()["boxes"][1]["right"].as_f64(),
        Some(158.)
    );
    assert_eq!(view.pending_outputs, 0);
    assert!(chart.drawings().drawings.is_empty());
    // Verify actual widget paint path, not just planned objects.
    let ctx = eframe::egui::Context::default();
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1200., 900.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    fn painted(shape: &Shape, c: Color32) -> bool {
        match shape {
            Shape::LineSegment { stroke, .. } => stroke.color == c,
            Shape::Rect(r) => r.fill == c || r.stroke.color == c,
            Shape::Path(p) => p.fill == c,
            Shape::Vec(v) => v.iter().any(|s| painted(s, c)),
            _ => false,
        }
    }
    for c in [
        Color32::from_rgb(224, 64, 251),
        Color32::from_rgba_unmultiplied(76, 175, 80, 0x38),
        Color32::from_rgba_unmultiplied(8, 153, 129, 0x40),
    ] {
        assert!(
            output.shapes.iter().any(|s| painted(&s.shape, c)),
            "missing script geometry {c:?}"
        );
    }
    output.textures_delta.clear();
    // Malformed delta and accompanying numeric update must fail together.
    let before = f.indicators["drawing"].script_drawings.clone();
    let time = times[150];
    let value = f.indicators["drawing"].rows.value("Local host", time);
    assert!(frame(&mut f,json!({"type":"indicator","instanceId":"drawing","op":"append","time":[time],
        "values":{"Local host":[9999.]},"drawingChanges":{"lines":{"set":[{"id":7},{"id":7}],"drop":[]}}})).is_err());
    assert_eq!(f.indicators["drawing"].script_drawings, before);
    assert_eq!(
        f.indicators["drawing"].rows.value("Local host", time),
        value
    );
    let mut d = frames[0].clone();
    d["revision"] = json!(2);
    d["document"]["indicators"][0]["visible"] = json!(false);
    frame(&mut f, d).unwrap();
    view.sync(&mut chart, &f);
    assert_eq!(view.scripts.count, 0);
    assert!(chart.drawings().drawings.is_empty());
    f.await_replace();
    view.sync(&mut chart, &f);
    assert_eq!(view.scripts.count, 0);
}

#[test]
fn pine_drawing_index_shift_trim_missing_snapshot_and_unknown_future() {
    use talyx_chart_native::script_drawings::{ScriptShape, plan};
    let mut f = Feed::default();
    let mut d = doc(1, "G", "candles");
    d["document"]["indicators"] = json!([{"id":"i","paneId":"price","visible":true}]);
    frame(&mut f, d).unwrap();
    let times = [60_000, 120_000, 300_000, 360_000, 420_000];
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|t| bar(*t, 10.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    let a = json!({"id":1,"x1":0.,"x2":1.,"y1":10.,"y2":11.,"xloc":"bar_index","color":"#FFFFFF","style":"solid","extend":"none","width":1});
    let future = json!({"id":2,"x1":2.,"x2":10.,"y1":10.,"y2":10.,"xloc":"bar_index","color":"#FFFFFF","style":"solid","extend":"right","width":1});
    frame(&mut f,json!({"type":"indicator","instanceId":"i","op":"replace","time":[360000,420000],"values":{},"barIndexOffset":0,"drawings":{"lines":[a.clone(),future]}})).unwrap();
    let st = &f.indicators["i"].script_drawings;
    assert_eq!((st.bar_index_shift, st.bar_index_offset), (-3, -3));
    let (p, pending) = plan(&f);
    assert_eq!(pending, 1);
    assert!(
        matches!(&p[0].shapes[0],ScriptShape::Line{at,..} if at[0].timestamp_millis()==360000&&at[1].timestamp_millis()==420000)
    );
    frame(&mut f,json!({"type":"indicator","instanceId":"i","op":"append","time":[420000],"values":{},"barIndexOffset":0})).unwrap();
    assert_eq!(f.indicators["i"].script_drawings.bar_index_offset, -3);
    // A new price replace clears old logical drawings before their worker arrives.
    frame(
        &mut f,
        bars(
            "replace",
            times.iter().map(|t| bar(*t, 10.)).collect(),
            json!({}),
        ),
    )
    .unwrap();
    assert!(f.indicators["i"].script_drawings.snapshot.is_none());
    frame(&mut f,json!({"type":"indicator","instanceId":"i","op":"append","time":[420000],"values":{},"drawingChanges":{"lines":{"set":[a],"drop":[]}}})).unwrap();
    let (p, pending) = plan(&f);
    assert!(p.is_empty());
    assert_eq!(pending, 1);

    // Exercise actual MAX_BARS retention and offset on a real Feed, not a
    // manually adjusted drawing state.
    let many = (1..=MAX_BARS)
        .map(|i| bar(i as i64 * 60_000, 10.))
        .collect();
    frame(&mut f, bars("replace", many, json!({}))).unwrap();
    let t = (MAX_BARS as i64) * 60_000;
    let line = json!({"id":3,"x1":0.,"x2":2.,"y1":10.,"y2":11.,"xloc":"bar_index","color":"#FF0000","width":1});
    frame(&mut f,json!({"type":"indicator","instanceId":"i","op":"replace","time":[60000],"values":{},"barIndexOffset":0,"drawings":{"lines":[line]}})).unwrap();
    assert_eq!(f.indicators["i"].script_drawings.bar_index_offset, 0);
    frame(
        &mut f,
        bars("append", vec![bar(t + 60_000, 11.)], json!({})),
    )
    .unwrap();
    assert_eq!(f.closed().len(), MAX_BARS);
    assert_eq!(f.indicators["i"].script_drawings.bar_index_offset, 1);
    // This initial checkpoint does not invent an off-window time for the
    // left-trimmed endpoint; it reports the shape pending.
    let (p, pending) = plan(&f);
    assert!(p.is_empty());
    assert_eq!(pending, 1);
}

#[test]
fn script_line_extensions_keep_directed_vertical_and_reversed_geometry() {
    use eframe::egui::{Rect, pos2};
    use talyx_chart_native::script_drawings::{Extend, extended_endpoints};
    let rect = Rect::from_min_max(pos2(10., 20.), pos2(110., 120.));
    let a = pos2(60., 70.);
    let b = pos2(60., 90.);
    assert_eq!(
        extended_endpoints(a, b, Extend::Both, rect),
        Some([pos2(60., 20.), pos2(60., 120.)])
    );
    assert_eq!(
        extended_endpoints(b, a, Extend::Right, rect),
        Some([b, pos2(60., 20.)])
    );
    assert_eq!(
        extended_endpoints(a, b, Extend::Left, rect),
        Some([pos2(60., 20.), b])
    );
    let a = pos2(90., 50.);
    let b = pos2(50., 70.);
    assert_eq!(
        extended_endpoints(a, b, Extend::Right, rect),
        Some([a, pos2(10., 90.)])
    );
    assert_eq!(
        extended_endpoints(a, b, Extend::Left, rect),
        Some([pos2(110., 40.), b])
    );
}

#[test]
fn actual_worker_linefills_polylines_snapshot_delta_and_native_meshes() {
    use eframe::egui::{Color32, Shape};
    use egui_charts::{
        model::BarData,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{
        script_drawings::{Extend, ScriptShape, ScriptTarget, Style, plan},
        series_view::ExternalView,
    };
    let frames = include_str!("fixtures/pine_polygon_golden.ndjson")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    let mut f = Feed::default();
    for v in &frames[..3] {
        frame(&mut f, v.clone()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let (groups, pending) = plan(&f);
    assert_eq!(pending, 0);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].target, ScriptTarget::Main);
    assert!(matches!(
        groups[0].shapes[0],
        ScriptShape::Linefill { id: 3, .. }
    ));
    assert!(matches!(
        groups[0].shapes[1],
        ScriptShape::Line { id: 1, .. }
    ));
    assert!(matches!(
        groups[0].shapes[2],
        ScriptShape::Line { id: 2, .. }
    ));
    assert!(
        matches!(&groups[0].shapes[3],ScriptShape::Polyline{id:7,points,closed:false,style:Style::Dashed,fill:Some(_),..} if points[0].0.timestamp_millis()==times[122] && points.len()==4)
    );
    assert!(
        matches!(&groups[1].shapes[0],ScriptShape::Linefill{id:6,lines,..} if lines[0].extend==Extend::Right && lines[1].extend==Extend::Right)
    );
    assert!(
        matches!(&groups[1].shapes[3],ScriptShape::Polyline{id:8,points,closed:true,style:Style::Dotted,..} if points[4].0.timestamp_millis()==times[159]-30000)
    );
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.scripts.count, 8);
    assert_eq!(view.pending_outputs, 0);
    for v in &frames[3..] {
        frame(&mut f, v.clone()).unwrap();
    }
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    let (after, pending) = plan(&f);
    assert_eq!(pending, 0);
    assert_eq!(view.scripts.count, 8);
    assert!(
        matches!(&after[1].shapes[0],ScriptShape::Linefill{id:6,lines,..} if lines[0].prices[1]==20.784266154690243)
    );
    assert!(matches!(
        &after[1].shapes[3],
        ScriptShape::Polyline { id: 9, .. }
    ));
    assert!(chart.drawings().drawings.is_empty());
    let ctx = eframe::egui::Context::default();
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1200., 900.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    fn mesh_painted(shape: &Shape, c: Color32) -> bool {
        match shape {
            Shape::Mesh(m) => !m.indices.is_empty() && m.vertices.iter().all(|v| v.color == c),
            Shape::Vec(v) => v.iter().any(|s| mesh_painted(s, c)),
            _ => false,
        }
    }
    for c in [
        Color32::from_rgba_unmultiplied(255, 152, 0, 0x59),
        Color32::from_rgba_unmultiplied(8, 153, 129, 0x4d),
        Color32::from_rgba_unmultiplied(224, 64, 251, 0x33),
        Color32::from_rgba_unmultiplied(0, 230, 118, 0x2b),
    ] {
        assert!(
            output.shapes.iter().any(|s| mesh_painted(&s.shape, c)),
            "missing actual worker polygon mesh {c:?}"
        );
    }
    output.textures_delta.clear();
    f.await_replace();
    view.sync(&mut chart, &f);
    assert_eq!(view.scripts.count, 0);
}

#[test]
fn polygon_tessellation_nonzero_winding_concave_crossings_and_alpha() {
    use eframe::egui::{Color32, pos2};
    use talyx_chart_native::script_drawings::polygon_mesh;
    let c = Color32::from_rgba_unmultiplied(10, 120, 180, 77);
    let area = |points: &[(f32, f32)]| {
        let mesh = polygon_mesh(
            &points.iter().map(|&(x, y)| pos2(x, y)).collect::<Vec<_>>(),
            c,
        )
        .unwrap();
        assert!(mesh.vertices.iter().all(|v| v.color == c));
        mesh.indices
            .chunks_exact(3)
            .map(|t| {
                let a = mesh.vertices[t[0] as usize].pos;
                let b = mesh.vertices[t[1] as usize].pos;
                let d = mesh.vertices[t[2] as usize].pos;
                ((b.x - a.x) * (d.y - a.y) - (b.y - a.y) * (d.x - a.x)).abs() * 0.5
            })
            .sum::<f32>()
    };
    assert!((area(&[(0., 0.), (4., 4.), (4., 0.), (0., 4.)]) - 8.).abs() < 0.001);
    assert!((area(&[(0., 0.), (4., 0.), (4., 4.), (2., 2.), (0., 4.)]) - 12.).abs() < 0.001);
    // Same winding drawn twice: nonzero fills once, even-odd would fill nothing.
    assert!(
        (area(&[
            (0., 0.),
            (4., 0.),
            (4., 4.),
            (0., 4.),
            (0., 0.),
            (4., 0.),
            (4., 4.),
            (0., 4.)
        ]) - 16.)
            .abs()
            < 0.001
    );
    assert!(polygon_mesh(&[pos2(0., 0.), pos2(1., 1.), pos2(f32::NAN, 0.)], c).is_none());
    assert!(polygon_mesh(&vec![pos2(0., 0.); 129], c).is_none());
}

#[test]
fn polygon_unknown_anchor_bad_identity_na_and_point_budget_are_not_fabricated() {
    use talyx_chart_native::script_drawings::{ScriptShape, plan};
    let frames = include_str!("fixtures/pine_polygon_golden.ndjson")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    let mut f = Feed::default();
    for v in &frames[..3] {
        frame(&mut f, v.clone()).unwrap();
    }
    let mut state = f.indicators["drawing"]
        .script_drawings
        .snapshot
        .clone()
        .unwrap();
    let mut future = state["polylines"][0].clone();
    future["id"] = json!(101);
    future["points"][0]["index"] = json!(190);
    let mut oversized = state["polylines"][0].clone();
    oversized["id"] = json!(102);
    oversized["points"] = json!(vec![oversized["points"][0].clone(); 129]);
    let mut na = state["polylines"][0].clone();
    na["id"] = json!(103);
    na["line_color"] = Value::Null;
    na["fill_color"] = json!("na");
    let mut invalid = state["linefills"][0].clone();
    invalid["id"] = json!(104);
    invalid["line2"] = json!(99);
    let mut one_force = state["linefills"][0].clone();
    one_force["id"] = json!(105);
    one_force["line1_state"]["force_overlay"] = json!(false);
    state
        .get_mut("polylines")
        .unwrap()
        .extend([future, oversized, na]);
    state
        .get_mut("linefills")
        .unwrap()
        .extend([invalid, one_force]);
    f.indicators
        .get_mut("drawing")
        .unwrap()
        .script_drawings
        .snapshot = Some(state);
    let (groups, pending) = plan(&f);
    assert_eq!(pending, 3);
    assert!(
        groups[0]
            .shapes
            .iter()
            .any(|s| matches!(s, ScriptShape::Linefill { id: 105, .. }))
    );
    assert_eq!(groups.iter().map(|g| g.shapes.len()).sum::<usize>(), 9);
}

#[test]
fn actual_worker_labels_tables_and_passive_tooltip_use_real_host() {
    use eframe::egui::{Color32, Event, Pos2, Rect, Shape, vec2};
    use egui_charts::{
        model::BarData,
        widget::{Chart, SeriesId},
    };
    use talyx_chart_native::{
        script_drawings::{ScriptShape, ScriptTarget, plan, resolve_label},
        series_view::ExternalView,
    };
    let frames = include_str!("fixtures/pine_text_golden.ndjson")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    let mut f = Feed::default();
    for v in &frames[..3] {
        frame(&mut f, v.clone()).unwrap();
    }
    let times = f.bars().map(|b| b.time).collect::<Vec<_>>();
    let (groups, pending) = plan(&f);
    assert_eq!(pending, 0);
    assert_eq!(groups.len(), 4);
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.pending_outputs, 0);
    assert_eq!(view.scripts.count, 6);
    let local = chart.pane_series(view.pane("local").unwrap())[0];
    let main = groups
        .iter()
        .find(|g| g.target == ScriptTarget::Main)
        .unwrap();
    let mut above = main.shapes[1].clone();
    assert!(
        matches!(&above,ScriptShape::Label{id:2,at,bar_anchor:Some(t),price:None,..} if at.timestamp_millis()==times[137]+30_000 && t.timestamp_millis()==times[138])
    );
    assert!(resolve_label(&mut above, &chart, SeriesId::MAIN));
    assert!(
        matches!(above,ScriptShape::Label{price:Some(n),..} if n==chart.bars(SeriesId::MAIN)[138].high)
    );
    let mut below = groups
        .iter()
        .find(|g| matches!(g.target, ScriptTarget::Local { .. }))
        .unwrap()
        .shapes[0]
        .clone();
    assert!(resolve_label(&mut below, &chart, local));
    assert!(
        matches!(below,ScriptShape::Label{id:3,price:Some(n),..} if n==chart.bars(local)[138].low && n!=0.)
    );
    let table_group = groups
        .iter()
        .find(|g| {
            g.target
                == (ScriptTarget::TablePane {
                    pane: "price".into(),
                })
        })
        .unwrap();
    assert!(
        matches!(&table_group.shapes[0],ScriptShape::Table{id:4,table} if table.cells.len()==4 && table.cells[0].end_col==1 && table.cells[0].text=="Merged header")
    );
    for fr in &frames[3..] {
        frame(&mut f, fr.clone()).unwrap();
    }
    chart.set_data(SeriesId::MAIN, f.bars().filter_map(render_bar).collect());
    view.sync(&mut chart, &f);
    let (after, pending) = plan(&f);
    assert_eq!(pending, 0);
    assert!(
        after
            .iter()
            .flat_map(|g| &g.shapes)
            .any(|s| matches!(s, ScriptShape::Label { id: 7, .. }))
    );
    assert!(
        !after
            .iter()
            .flat_map(|g| &g.shapes)
            .any(|s| matches!(s, ScriptShape::Label { id: 6, .. }))
    );
    assert!(after.iter().flat_map(|g| &g.shapes).any(
        |s| matches!(s,ScriptShape::Table{id:4,table} if table.cells.iter().any(|c|c.text=="160.0"))
    ));
    assert!(chart.drawings().drawings.is_empty());
    let ctx = eframe::egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.));
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    fn has_text(shape: &Shape, needle: &str) -> bool {
        match shape {
            Shape::Text(t) => t.galley.text() == needle,
            Shape::Vec(v) => v.iter().any(|s| has_text(s, needle)),
            _ => false,
        }
    }
    fn fill_rect(shape: &Shape, c: Color32) -> Option<Rect> {
        match shape {
            Shape::Rect(r) if r.fill == c => Some(r.rect),
            Shape::Vec(v) => v.iter().find_map(|s| fill_rect(s, c)),
            _ => None,
        }
    }
    for needle in [
        "Price",
        "left",
        "Above actual bar",
        "Local below",
        "Local price",
        "Merged header",
        "160.0",
        "Local table",
        "Two",
        "lines",
    ] {
        assert!(
            output.shapes.iter().any(|s| has_text(&s.shape, needle)),
            "missing actual text {needle}"
        );
    }
    assert!(!output.shapes.iter().any(|s| has_text(&s.shape, "Covered")));
    let orange = output
        .shapes
        .iter()
        .find_map(|s| fill_rect(&s.shape, Color32::from_rgb(255, 152, 0)))
        .unwrap();
    output.textures_delta.clear();
    let mut hover = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(screen),
            events: vec![Event::PointerMoved(orange.center())],
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    assert!(
        hover
            .shapes
            .iter()
            .any(|s| has_text(&s.shape, "Price label"))
    );
    hover.textures_delta.clear();
    f.await_replace();
    view.sync(&mut chart, &f);
    assert_eq!(view.scripts.count, 0);
}

#[test]
fn table_only_pane_and_missing_relative_host_no_dummy_series() {
    use egui_charts::{model::BarData, widget::Chart};
    use talyx_chart_native::series_view::ExternalView;
    let frames = include_str!("fixtures/pine_text_golden.ndjson")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    let mut f = Feed::default();
    for v in &frames[..3] {
        frame(&mut f, v.clone()).unwrap();
    }
    f.indicators.get_mut("drawing").unwrap().meta.clear();
    let mut chart = Chart::new(BarData::from_bars(
        f.bars().filter_map(render_bar).collect(),
    ));
    let mut view = ExternalView::default();
    view.sync(&mut chart, &f);
    assert_eq!(view.scripts.count, 4); // two main labels plus two tables, no local labels
    assert_eq!(view.pending_outputs, 2);
    let pane = view.pane("local").unwrap();
    assert!(chart.pane_series(pane).is_empty());
    let ctx = eframe::egui::Context::default();
    let mut out = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1200., 900.),
            )),
            ..Default::default()
        },
        |ui| {
            chart.show(ui);
        },
    );
    assert!(out.shapes.iter().any(
        |s| matches!(&s.shape,eframe::egui::Shape::Text(t) if t.galley.text()=="Local table")
    ));
    out.textures_delta.clear();
    f.indicators
        .get_mut("drawing")
        .unwrap()
        .script_drawings
        .snapshot
        .as_mut()
        .unwrap()
        .get_mut("tables")
        .unwrap()
        .clear();
    view.sync(&mut chart, &f);
    assert!(view.pane("local").is_none());
}

#[test]
fn table_merge_layout_bounds_and_label_pointer_geometry() {
    use eframe::egui::{Pos2, Rect, pos2, vec2};
    use talyx_chart_native::script_text::{LabelText, ScriptTable, label_layout, table_layout};
    let frame: Value = serde_json::from_str(
        include_str!("fixtures/pine_text_golden.ndjson")
            .lines()
            .nth(2)
            .unwrap(),
    )
    .unwrap();
    let raw = &frame["drawings"]["tables"][0];
    let table = ScriptTable::parse(raw).unwrap();
    let mut invalid = raw.clone();
    invalid["cells"][1]["merge"] = json!([0, 0, 0, 0]);
    assert!(ScriptTable::parse(&invalid).is_none());
    let mut invalid = raw.clone();
    invalid["rows"] = json!(10000);
    assert!(ScriptTable::parse(&invalid).is_none());
    let mut invalid = raw.clone();
    invalid["cells"][4]["text"] = json!("x".repeat(4097));
    assert!(ScriptTable::parse(&invalid).is_none());
    let mut invalid = raw.clone();
    invalid["cells"][1]["merge"] = Value::Null;
    assert!(ScriptTable::parse(&invalid).is_none());
    let label = LabelText::parse(&frame["drawings"]["labels"][1]).unwrap();
    let ctx = eframe::egui::Context::default();
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(500., 400.));
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ui| {
            let layout = table_layout(ui.painter(), &table, rect);
            assert!((layout.rect.right() - 492.).abs() < 0.01);
            assert_eq!(layout.rect.top(), 8.);
            assert!((layout.cells[0].width() - layout.widths.iter().sum::<f32>()).abs() < 0.001);
            assert!(layout.cells[1].top() >= layout.cells[0].bottom() - 0.001);
            let layout = label_layout(ui.painter(), pos2(100., 200.), &label).unwrap();
            assert_eq!(layout.rect.bottom(), 194.);
            assert!(layout.pointer.is_some());
            assert!(layout.hit.contains(pos2(100., 200.)));
            for v in [
                "top_left",
                "top_center",
                "top_right",
                "middle_left",
                "middle_center",
                "middle_right",
                "bottom_left",
                "bottom_center",
                "bottom_right",
            ] {
                let mut t = table.clone();
                t.position = v.into();
                let l = table_layout(ui.painter(), &t, rect);
                assert!(rect.contains_rect(l.rect), "{v}");
            }
        },
    );
    output.textures_delta.clear();
}
