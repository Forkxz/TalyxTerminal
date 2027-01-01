use eframe::egui;
use serde_json::{Value, json};
use talyx_chart_native::{
    feed::Feed,
    scene::{ChartScene, FeedBatch, SceneUpdate},
    wire::{self, Frame, Message},
};
const FIXTURE: &str = include_str!("../fixtures/alert_chart_fixture.ndjson");
pub fn rows() -> Vec<Value> {
    FIXTURE
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
pub fn frame(v: Value) -> Frame {
    let Message::Frame(f) = wire::parse(v.to_string().as_bytes()).unwrap() else {
        panic!("not Chart frame");
    };
    f
}
pub fn slice_bars(mut row: Value, indices: &[usize]) -> Value {
    for value in row.as_object_mut().unwrap().values_mut() {
        if let Some(items) = value.as_array_mut() {
            *items = indices.iter().map(|i| items[*i].clone()).collect();
        }
    }
    row["op"] = json!("replace");
    row["windowRows"] = json!(indices.len());
    row
}
pub struct Pane {
    pub feed: Feed,
    pub scene: ChartScene,
}
impl Pane {
    pub fn new(id: &str, basis: Option<&str>, subset: Option<&[usize]>) -> Self {
        let mut f = Feed::default();
        let mut s = ChartScene::new();
        let mut data = rows();
        data[0]["document"]["id"] = json!(id);
        if let Some(basis) = basis {
            data[0]["document"]["series"]["priceBasis"] = json!(basis);
            data[0]["document"]["series"]["seriesId"] = json!(format!("fixture-{basis}"));
        }
        if let Some(indices) = subset {
            data[1] = slice_bars(data[1].clone(), indices);
            data.truncate(2);
        }
        let mut batch = FeedBatch::new(&f);
        for value in data {
            batch.apply(&mut f, frame(value)).unwrap();
        }
        assert_eq!(s.sync_batch(&f, batch), SceneUpdate::Rebuilt);
        s.chart.set_visible_bars(45);
        Self { feed: f, scene: s }
    }
    pub fn update(&mut self, value: Value) {
        let mut batch = FeedBatch::new(&self.feed);
        batch.apply(&mut self.feed, frame(value)).unwrap();
        self.scene.sync_batch(&self.feed, batch);
    }
    pub fn point(&self, index: usize) -> egui::Pos2 {
        let time = chrono::DateTime::from_timestamp_millis(self.feed.closed()[index].time).unwrap();
        let x = self.scene.chart.time_to_x(time).unwrap();
        let plot = self.scene.chart.get_rendered_price_rect();
        assert!(
            x >= plot.left() && x <= plot.right(),
            "fixture bar not visible"
        );
        egui::pos2(x, plot.top() + plot.height() * 0.37)
    }
}

pub fn make_coarse(pane: &mut Pane) {
    // A test-only coarse series derived from the *existing synthetic* 1m
    // fixture rows, by combining groups of five exact contiguous rows.
    // No aggregation runs in the production sync path.
    let mut data = rows();
    data[0]["document"]["id"] = json!(pane.feed.document.as_ref().unwrap().id.clone());
    data[0]["document"]["series"]["timeframe"] = json!("5m");
    data[0]["document"]["series"]["seriesId"] = json!("fixture-coarse-5m");
    let fine = data[1].clone();
    let groups: Vec<_> = (0..160).step_by(5).collect();
    let agg = |k: &str, first: usize| -> Value {
        let vals = fine[k].as_array().unwrap();
        let last = first + 4;
        match k {
            "time" | "open" => vals[first].clone(),
            "closeTime" | "close" => vals[last].clone(),
            "high" => json!(
                vals[first..=last]
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .fold(f64::NEG_INFINITY, f64::max)
            ),
            "low" => json!(
                vals[first..=last]
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .fold(f64::INFINITY, f64::min)
            ),
            "volume" => vals[first..=last]
                .iter()
                .map(Value::as_f64)
                .collect::<Option<Vec<_>>>()
                .map(|v| json!(v.iter().sum::<f64>()))
                .unwrap_or(Value::Null),
            _ => unreachable!(),
        }
    };
    let mut coarse = fine.clone();
    for k in [
        "time",
        "closeTime",
        "open",
        "high",
        "low",
        "close",
        "volume",
    ] {
        coarse[k] = Value::Array(groups.iter().map(|first| agg(k, *first)).collect());
    }
    coarse["windowRows"] = json!(groups.len());
    pane.update(data[0].clone());
    pane.update(coarse);
    pane.scene.chart.set_visible_bars(30);
}
