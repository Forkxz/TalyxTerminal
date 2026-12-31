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
    let rsi = series.iter().find(|(_, n)| n == "RSI").unwrap().0;
    let cmp = series.iter().find(|(_, n)| n == "BBB").unwrap().0;
    assert_ne!(chart.series_pane(rsi), chart.series_pane(SeriesId::MAIN));
    assert_eq!(chart.series_pane(cmp), chart.series_pane(SeriesId::MAIN));
    assert!(chart.bars(rsi)[0].is_whitespace());
    assert!(chart.bars(cmp)[1].is_whitespace());
    assert_eq!(chart.bars(rsi)[2].close, 63.);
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
    assert!(
        frame(
            &mut f,
            json!({"type":"update","bar":bar(120000,12.),"replay":true})
        )
        .unwrap()
    );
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
    use egui_charts::{
        ChartType,
        model::{BarData, LineStyle},
        widget::Chart,
    };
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
    assert_eq!(view.count(), 3);
    assert_eq!(view.pending_outputs, 1); // broken-line semantics remain pending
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
    let (_, area) = chart.series().find(|(_, o)| o.name == "Area").unwrap();
    assert_eq!(area.chart_type, ChartType::Area);
    assert!(area.area_style.is_some());
    let (step, step_opt) = chart.series().find(|(_, o)| o.name == "Step").unwrap();
    assert_eq!(step_opt.chart_type, ChartType::StepLine);
    assert_eq!(
        step_opt.line_style.as_ref().unwrap().style,
        LineStyle::Dashed
    );
    assert!(chart.bars(step)[1].is_whitespace());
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
    assert_eq!(plans.len(), 5);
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
    assert_eq!(plans.len(), 6);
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
