//! Exact canonical fixture rows arranged in the original worker's observed
//! bars-first start/step/rewind and control-first stop delivery order.
use egui_charts::{theme::Theme, widget::SeriesId};
use serde_json::{Value, json};
use talyx_chart_native::{
    controls::Action,
    feed::Feed,
    replay_control::SentReplay,
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Message},
};
const ROWS: &str = include_str!("fixtures/alert_chart_fixture.ndjson");
fn data() -> Vec<Value> {
    ROWS.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn slice(mut b: Value, indices: &[usize], op: &str, replay: bool) -> Value {
    for val in b.as_object_mut().unwrap().values_mut() {
        if let Some(items) = val.as_array_mut() {
            *items = indices.iter().map(|i| items[*i].clone()).collect();
        }
    }
    b["op"] = json!(op);
    b["replay"] = json!(replay);
    b["windowRows"] = json!(indices.len());
    b
}
fn apply(feed: &mut Feed, scene: &mut ChartScene, v: Value) {
    let Message::Frame(frame) = wire::parse(v.to_string().as_bytes()).unwrap() else {
        panic!()
    };
    let mut batch = FeedBatch::new(feed);
    batch.apply(feed, frame).unwrap();
    assert_ne!(scene.sync_batch(feed, batch), SceneUpdate::Rejected);
    scene.prepare_paint(feed, &Theme::dark(), None, true);
    assert!(scene.main_series_matches_feed(feed));
}
fn pending(feed: &Feed, scene: &ChartScene) {
    assert!(!feed.presentation_current());
    assert!(scene.presentation_pending());
    assert!(scene.chart.bars(SeriesId::MAIN).is_empty());
    assert_eq!(scene.stored_drawings(), 0);
    assert_eq!(scene.backend_plots(), 0);
}
#[test]
fn split_bar_and_clock_messages_clear_previous_scene_and_gate_commands() {
    let (mut feed, mut scene) = (Feed::default(), ChartScene::new());
    let mut frames = data();
    let b = frames[1].clone();
    let t = |i: usize| b["time"][i].as_i64().unwrap();
    let base: Value = serde_json::from_str(include_str!("fixtures/native_drawing.json")).unwrap();
    let mut past = base.clone();
    past["id"] = json!("past");
    past["points"] = json!([{"time":t(1),"price":110.},{"time":t(3),"price":112.}]);
    let mut future = base;
    future["id"] = json!("future");
    future["points"] = json!([{"time":t(20),"price":110.},{"time":t(25),"price":112.}]);
    let group = frames[0]["drawingGroup"].as_str().unwrap().to_owned();
    // Dynamic key (json! object variables need parenthesized form).
    frames[0]["document"]["drawings"] =
        Value::Object(serde_json::Map::from_iter([(group, json!([past, future]))]));
    apply(&mut feed, &mut scene, frames[0].clone());
    apply(
        &mut feed,
        &mut scene,
        json!({"type":"replay","active":false,"at":null,"end":false}),
    );
    apply(&mut feed, &mut scene, b.clone());
    assert!(feed.presentation_current());
    assert_eq!(scene.stored_drawings(), 2);
    let start = Action::ReplayStart { at: t(14) };
    let mut sent = SentReplay::review(&feed, &start).unwrap();
    assert!(sent.acknowledge(&start));
    assert!(!sent.confirmed(&feed));
    apply(
        &mut feed,
        &mut scene,
        slice(b.clone(), &(0..15).collect::<Vec<_>>(), "replace", true),
    );
    pending(&feed, &scene);
    assert!(!sent.confirmed(&feed));
    assert!(SentReplay::review(&feed, &start).is_none());
    apply(
        &mut feed,
        &mut scene,
        json!({"type":"replay","active":true,"at":t(14),"end":false}),
    );
    assert!(sent.confirmed(&feed));
    assert_eq!(scene.stored_drawings(), 1);
    let step = Action::ReplayStep { bars: 3 };
    let mut sent = SentReplay::review(&feed, &step).unwrap();
    apply(
        &mut feed,
        &mut scene,
        slice(b.clone(), &[15, 16, 17], "append", true),
    );
    pending(&feed, &scene);
    apply(
        &mut feed,
        &mut scene,
        json!({"type":"replay","active":true,"at":t(17),"end":false}),
    );
    assert!(!sent.confirmed(&feed));
    assert!(sent.acknowledge(&step));
    assert!(sent.confirmed(&feed));
    assert_eq!(scene.stored_drawings(), 1);
    let rewind = Action::ReplayStart { at: t(5) };
    let mut sent = SentReplay::review(&feed, &rewind).unwrap();
    assert!(sent.acknowledge(&rewind));
    apply(
        &mut feed,
        &mut scene,
        slice(b.clone(), &(0..6).collect::<Vec<_>>(), "replace", true),
    );
    pending(&feed, &scene);
    assert!(!sent.confirmed(&feed));
    // A repeated old clock still isn't the lower rewind acknowledgement.
    apply(
        &mut feed,
        &mut scene,
        json!({"type":"replay","active":true,"at":t(17),"end":false}),
    );
    pending(&feed, &scene);
    apply(
        &mut feed,
        &mut scene,
        json!({"type":"replay","active":true,"at":t(5),"end":false}),
    );
    assert!(sent.confirmed(&feed));
    assert_eq!(scene.stored_drawings(), 1);
    let stop = Action::ReplayStop;
    let mut sent = SentReplay::review(&feed, &stop).unwrap();
    assert!(sent.acknowledge(&stop));
    apply(
        &mut feed,
        &mut scene,
        json!({"type":"replay","active":false,"at":null,"end":false}),
    );
    pending(&feed, &scene);
    assert!(!sent.confirmed(&feed));
    // Delayed opposite-mode append cannot be mixed into new mode.
    apply(
        &mut feed,
        &mut scene,
        slice(b.clone(), &[18], "append", false),
    );
    pending(&feed, &scene);
    apply(&mut feed, &mut scene, b);
    assert!(sent.confirmed(&feed));
    assert_eq!(scene.stored_drawings(), 2);
    assert_eq!(feed.closed().len(), 160);
}
