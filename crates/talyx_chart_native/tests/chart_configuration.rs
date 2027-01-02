use egui_charts::{model::SeriesScale, scales::PriceScaleMode, widget::SeriesId};
use serde_json::{Value, json};
use talyx_chart_native::{
    chart_configuration::{Change, Editor, Outcome, Review, Sent, display_precision},
    controls::{Action, Response},
    feed::Feed,
    indicator_editor::{CaptureState, OwnerRetirement},
    scene::{ChartScene, FeedBatch},
    wire::{Message, parse},
};
fn fixture() -> Feed {
    let mut f = Feed::default();
    for line in include_str!("fixtures/alert_chart_fixture.ndjson").lines() {
        if let Message::Frame(frame) = parse(line.as_bytes()).unwrap() {
            f.apply(frame).unwrap();
        }
    }
    f
}
fn doc_value(f: &Feed) -> Value {
    let d = f.document.as_ref().unwrap();
    json!({"id":d.id,"instrument":d.instrument,"series":d.series,"chartType":d.chart_type,
      "projection":d.projection,"display":d.display,"indicators":d.indicators,"drawings":d.drawings,
      "panes":d.panes,"comparisons":d.comparisons,"layers":d.layers})
}
fn reply(f: &Feed, r: &Review, document: Value) -> Response {
    Response {
        action: Action::CommitChartConfiguration(r.clone()),
        http_status: Some(200),
        result: Ok(
            json!({"chartId":r.chart_id(),"revision":f.revision.unwrap()+1,"drawingGroup":f.drawing_group,
            "document":document,"syncedCharts":[]}),
        ),
    }
}
fn update(f: &mut Feed, scene: &mut ChartScene, document: Value) {
    let raw = json!({"type":"document","revision":f.revision.unwrap()+1,"drawingGroup":f.drawing_group,"document":document});
    if let Message::Frame(frame) = parse(raw.to_string().as_bytes()).unwrap() {
        let mut batch = FeedBatch::new(f);
        batch.apply(f, frame).unwrap();
        scene.sync_batch(f, batch);
    }
}
#[test]
fn review_only_supported_types_timeframes_and_original_document_scope() {
    let mut f = fixture();
    let r = Review::new(&f, Change::ChartType("line".into())).unwrap();
    assert!(r.current(&f));
    assert_eq!(
        r.request()["commands"][0],
        json!({"type":"chart_type.set","chartType":"line"})
    );
    assert!(Review::new(&f, Change::ChartType("footprint".into())).is_err());
    assert!(Review::new(&f, Change::Timeframe("15s".into())).is_err());
    assert!(Review::new(&f, Change::Timeframe("5m".into())).is_ok());
    f.document
        .as_mut()
        .unwrap()
        .layers
        .push(json!({"id":"original-layer"}));
    assert!(Review::new(&f, Change::Timeframe("5m".into())).is_err());
    assert!(!r.current(&f));
    f.document.as_mut().unwrap().layers.clear();
    f.document.as_mut().unwrap().series["importId"] = json!("original-import");
    assert!(Review::new(&f, Change::Timeframe("5m".into())).is_err());
}
#[test]
fn timeframe_new_identity_from_exact_receipt_and_new_stream_only() {
    let f = fixture();
    let r = Review::new(&f, Change::Timeframe("5m".into())).unwrap();
    assert_eq!(
        r.request()["commands"][0],
        json!({"type":"selection.set","timeframe":"5m"})
    );
    let mut next = doc_value(&f);
    next["series"]["timeframe"] = json!("5m");
    // A synthetic receipt in this unit test is just a test of the comparison,
    // never a generated production series identity.
    next["series"]["seriesId"] = json!("test-backend-new-id");
    let mut sent = Sent::new(r.clone());
    sent.acknowledge(&reply(&f, &r, next.clone()));
    assert_eq!(sent.observe(&f), Outcome::Waiting);
    let mut scene = ChartScene::new();
    let mut f2 = f.clone();
    update(&mut f2, &mut scene, next.clone());
    assert!(!f2.loaded);
    assert_eq!(sent.observe(&f2), Outcome::Waiting);
    assert!(
        scene.main_series_matches_feed(&f2),
        "old series not installed"
    );
    let mut wrong = next.clone();
    wrong["series"]["priceBasis"] = json!("mark");
    let mut sent = Sent::new(r.clone());
    sent.acknowledge(&reply(&f, &r, wrong));
    assert_eq!(sent.observe(&f), Outcome::Unknown);
    let mut wrong = next;
    wrong["series"]["seriesId"] = json!("test-other-id");
    let mut sent = Sent::new(r.clone());
    sent.acknowledge(&reply(&f, &r, wrong));
    assert_eq!(sent.observe(&f2), Outcome::Unknown);
}
#[test]
fn exact_display_patch_preserves_opaque_values_and_shared_renderer_scale() {
    let mut f = fixture();
    let mut scene = ChartScene::new();
    f.document.as_mut().unwrap().display["scale"] = json!({"side":"left","invert":true,"opaque":7});
    let r = Review::new(&f, Change::ScaleMode("log".into())).unwrap();
    assert_eq!(
        r.request()["commands"][0]["patch"]["scale"],
        json!({"side":"left","invert":true,"opaque":7,"mode":"log"})
    );
    let mut expected = doc_value(&f);
    expected["display"]["scale"]["mode"] = json!("log");
    let mut s = Sent::new(r.clone());
    s.acknowledge(&reply(&f, &r, expected.clone()));
    update(&mut f, &mut scene, expected);
    assert_eq!(s.observe(&f), Outcome::Confirmed);
    assert_eq!(
        scene.chart.series_scale(SeriesId::MAIN),
        Some(SeriesScale::Left)
    );
    assert_eq!(
        scene
            .chart
            .series_price_scale(SeriesId::MAIN)
            .unwrap()
            .options()
            .mode,
        PriceScaleMode::Logarithmic
    );
    assert!(
        scene
            .chart
            .series_price_scale(SeriesId::MAIN)
            .unwrap()
            .options()
            .invert_scale
    );
    let r = Review::new(&f, Change::Precision(Some(3))).unwrap();
    let mut expected = doc_value(&f);
    expected["display"]["precision"] = json!(3);
    let mut s = Sent::new(r.clone());
    s.acknowledge(&reply(&f, &r, expected.clone()));
    update(&mut f, &mut scene, expected);
    assert_eq!(s.observe(&f), Outcome::Confirmed);
    assert_eq!(display_precision(f.document.as_ref().unwrap()), Some(3));
    let rp = Review::new(&f, Change::Precision(None)).unwrap();
    assert_eq!(
        rp.request()["commands"][0],
        json!({"type":"display.update","patch":{"precision":null}})
    );
    assert!(Review::new(&f, Change::Precision(Some(9))).is_err());
    assert!(Review::new(&f, Change::ScaleMode("mystery".into())).is_err());
}
#[test]
fn owner_retirement_keeps_ambiguous_configuration_blocker() {
    let mut e = Editor::default();
    assert_eq!(e.capture_state(), CaptureState::Ready);
    e.inherit_retirement(OwnerRetirement::DispatchedUnknown);
    assert_eq!(e.capture_state(), CaptureState::OutcomeUnknown);
    e.interrupt();
    assert!(e.capture_blocked());
    assert!(e.blocked());
    assert_eq!(e.retire_owner(), OwnerRetirement::DispatchedUnknown);
    e.inherit_retirement(OwnerRetirement::Clean);
    assert!(e.capture_blocked());
}

#[test]
fn ordinary_type_keeps_exact_original_standard_rows_but_projection_and_interval_retire() {
    let f = fixture();
    let retained = f.closed().to_vec();
    assert!(!retained.is_empty());
    let mut scene = ChartScene::new();
    let mut ordinary = f.clone();
    let mut next = doc_value(&f);
    next["chartType"] = json!("line");
    let r = Review::new(&f, Change::ChartType("line".into())).unwrap();
    let mut sent = Sent::new(r.clone());
    sent.acknowledge(&reply(&f, &r, next.clone()));
    update(&mut ordinary, &mut scene, next.clone());
    assert!(ordinary.loaded && ordinary.presentation_current() && ordinary.complete_window());
    assert_eq!(ordinary.closed(), retained);
    assert!(
        !f.document
            .as_ref()
            .unwrap()
            .same_series(ordinary.document.as_ref().unwrap())
    );
    assert_eq!(sent.observe(&ordinary), Outcome::Confirmed);
    assert_eq!(scene.chart.chart_type(), egui_charts::ChartType::Line);
    assert!(scene.main_series_matches_feed(&ordinary));
    let mut projection = next.clone();
    projection["chartType"] = json!("heikin_ashi");
    let mut projected = ordinary.clone();
    update(&mut projected, &mut scene, projection);
    assert!(!projected.loaded && projected.closed().is_empty());
    let mut interval = next.clone();
    interval["series"]["timeframe"] = json!("5m");
    interval["series"]["seriesId"] = json!("new-backend-series");
    let mut changed = ordinary.clone();
    update(&mut changed, &mut scene, interval);
    assert!(!changed.loaded && changed.closed().is_empty());
    next["chartType"] = json!("bars");
    next["instrument"]["opaqueIdentityMetadata"] = json!("changed");
    update(&mut ordinary, &mut scene, next);
    assert!(!ordinary.loaded && ordinary.closed().is_empty());
}
