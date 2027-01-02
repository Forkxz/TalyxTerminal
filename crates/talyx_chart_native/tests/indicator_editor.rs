use serde_json::{Value, json};
use talyx_chart_native::{
    controls::{Action, Controls, Response},
    feed::Feed,
    indicator_editor::{Catalog, Outcome, Review, Sent, SettingsDraft},
    wire::{Message, parse},
};

fn feed() -> Feed {
    let mut f = Feed::default();
    for line in include_str!("fixtures/demo.ndjson").lines() {
        if let Message::Frame(frame) = parse(line.as_bytes()).unwrap() {
            f.apply(frame).unwrap();
        }
    }
    f.drawing_group = Some("fixture-drawings".into());
    f
}
fn catalog() -> Catalog {
    Catalog::parse(&json!({"entries":[
        {"source":"builtin","id":"sma","title":"Simple Moving Average","shortTitle":"SMA","description":"Price average","category":"Moving Averages","overlay":true,"digest":"builtin","inputs":[{"id":"length","title":"Length","type":"int","default":20,"min":1,"max":1000},{"id":"source","title":"Source","type":"source","default":"close"}]},
        {"source":"builtin","id":"rsi","title":"Relative Strength Index","shortTitle":"RSI","description":"Momentum","category":"Oscillators","overlay":false,"digest":"builtin","inputs":[{"id":"length","title":"Length","type":"int","default":14}]},
        {"source":"user","id":"private-fixture","title":"Custom indicator","shortTitle":"CUSTOM","description":"User catalog","category":"Other","overlay":true,"digest":"user","inputs":[]},
        {"source":"builtin","id":"open_interest","title":"Open Interest","shortTitle":"OI","description":"Market only","category":"Other","overlay":false,"digest":"builtin","inputs":[]},
    ]})).unwrap()
}
#[test]
fn catalog_search_defaults_types_and_capability_boundaries() {
    let cat = catalog();
    let fav = Default::default();
    assert_eq!(cat.search("sma price", "Built-in", &fav).len(), 1);
    assert_eq!(cat.search("CUSTOM", "Built-in", &fav).len(), 1);
    assert!(!cat.entries[2].available());
    assert!(cat.search("open interest", "Built-in", &fav).is_empty());
    assert_eq!(cat.categories(), vec!["Moving Averages", "Oscillators"]);
    let s = &cat.entries[0];
    assert_eq!(s.default_params()["length"], 20);
    assert!(s.inputs[0].valid(&json!(12)));
    assert!(!s.inputs[0].valid(&json!(0)));
    assert!(!s.inputs[0].valid(&json!(1.5)));
    assert!(!s.inputs[0].valid(&json!("12")));
    assert!(s.inputs[1].valid(&json!("hlc3")));
    assert!(!s.inputs[1].valid(&json!("unsupported")));
    assert!(Catalog::parse(&json!({"entries":[{"source":"builtin"}]})).is_err());
}
fn response(review: &Review, f: &Feed, doc: Value, status: Option<u16>) -> Response {
    Response {
        action: Action::CommitIndicator(review.clone()),
        http_status: status,
        result: Ok(
            json!({"chartId":review.chart_id(),"drawingGroup":f.drawing_group,"revision":f.revision.unwrap()+1,"document":doc,"syncedCharts":[]}),
        ),
    }
}
fn doc_json(f: &Feed) -> Value {
    let d = f.document.as_ref().unwrap();
    json!({"id":d.id,"instrument":d.instrument,"series":d.series,"chartType":d.chart_type,"projection":d.projection,"display":d.display,"indicators":d.indicators,"drawings":d.drawings,"panes":d.panes,"comparisons":d.comparisons})
}
fn observe_doc(f: &mut Feed, d: Value) {
    let frame = json!({"type":"document","revision":f.revision.unwrap()+1,"drawingGroup":f.drawing_group,"document":d});
    if let Message::Frame(msg) = parse(frame.to_string().as_bytes()).unwrap() {
        f.apply(msg).unwrap();
    }
}
#[test]
fn review_is_read_only_and_receipt_and_stream_must_match() {
    let f = feed();
    let cat = catalog();
    let r = Review::add(&f, &cat.entries[0]).unwrap();
    assert!(r.current(&f));
    assert_eq!(r.request()["baseRevision"], f.revision.unwrap());
    let record = r.request()["commands"][0]["value"].clone();
    let mut expected = doc_json(&f);
    expected["indicators"].as_array_mut().unwrap().push(record);
    let receipt = response(&r, &f, expected.clone(), Some(200));
    let mut a = Sent::new(r.clone());
    a.acknowledge(&receipt);
    assert_eq!(a.observe(&f), Outcome::Waiting);
    let mut next = f.clone();
    observe_doc(&mut next, expected);
    assert_eq!(a.observe(&next), Outcome::Confirmed);
    let mut b = Sent::new(r.clone());
    assert_eq!(b.observe(&next), Outcome::Waiting);
    b.acknowledge(&receipt);
    assert_eq!(b.observe(&next), Outcome::Confirmed);
    let mut unknown = Sent::new(r.clone());
    unknown.interrupt();
    unknown.acknowledge(&receipt);
    assert_eq!(unknown.observe(&next), Outcome::Unknown);
    let mut wrong = receipt.result.unwrap();
    wrong["document"]["indicators"][0]["visible"] = json!(false);
    let mut invalid = Sent::new(r.clone());
    invalid.acknowledge(&Response {
        action: Action::CommitIndicator(r.clone()),
        result: Ok(wrong),
        http_status: Some(200),
    });
    assert_eq!(invalid.observe(&next), Outcome::Unknown);
    let mut rejected = Sent::new(r.clone());
    rejected.acknowledge(&Response {
        action: Action::CommitIndicator(r.clone()),
        result: Err("conflict".into()),
        http_status: Some(409),
    });
    assert_eq!(rejected.observe(&f), Outcome::Rejected);
    let c = Controls::new("http://127.0.0.1:1", "fixture", "wrong-chart", "test").unwrap();
    let mut c = c;
    assert!(!c.send(Action::CommitIndicator(r)));
}
#[test]
fn settings_preserve_other_records_and_reject_stale_invalid_params() {
    let mut f = feed();
    let cat = catalog();
    // Original fixture contains an orphaned pane warning? Normalize only the
    // test document's panes to its exact indicator occupancy.
    let doc = f.document.as_mut().unwrap();
    let used = doc
        .indicators
        .iter()
        .map(|r| r["paneId"].clone())
        .collect::<Vec<_>>();
    doc.panes
        .retain(|p| p["id"] == "price" || used.contains(&p["id"]));
    let mut draft = SettingsDraft::from_record(&doc.indicators[0]).unwrap();
    draft.params.insert("length".into(), json!(30));
    let r = Review::settings(&f, &cat.entries[0], &draft).unwrap();
    assert_eq!(
        r.request()["commands"][0]["patch"],
        json!({"params":{"length":30}})
    );
    assert!(r.current(&f));
    draft.params.insert("unknown".into(), json!(1));
    assert!(Review::settings(&f, &cat.entries[0], &draft).is_err());
    draft.params.remove("unknown");
    draft.params.insert("length".into(), json!(0));
    assert!(Review::settings(&f, &cat.entries[0], &draft).is_err());
    f.document.as_mut().unwrap().indicators[0]["visible"] = json!(false);
    assert!(!r.current(&f));
    assert!(Review::settings(&f, &cat.entries[0], &draft).is_err());
}

#[test]
fn exact_original_empty_drawing_groups_are_removed_not_created() {
    let mut f = feed();
    f.document.as_mut().unwrap().drawings = json!({"fixture-drawings":[]});
    let r = Review::add(&f, &catalog().entries[0]).unwrap();
    let mut expected = doc_json(&f);
    expected["drawings"] = json!({});
    expected["indicators"]
        .as_array_mut()
        .unwrap()
        .push(r.request()["commands"][0]["value"].clone());
    let original = response(&r, &f, expected.clone(), Some(200));
    let mut sent = Sent::new(r.clone());
    sent.acknowledge(&original);
    let mut next = f.clone();
    observe_doc(&mut next, expected.clone());
    assert_eq!(sent.observe(&next), Outcome::Confirmed);
    // Actual nonempty records must not silently disappear.
    let mut bad = original.result.unwrap();
    bad["document"]["drawings"] = json!({"fixture-drawings":[{"id":"unexpected"}]});
    let mut sent = Sent::new(r.clone());
    sent.acknowledge(&Response {
        action: Action::CommitIndicator(r),
        http_status: Some(200),
        result: Ok(bad),
    });
    assert_eq!(sent.observe(&next), Outcome::Unknown);
}
