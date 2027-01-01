//! Actual isolated Host/Chart worker/native Controls, one stream event per
//! UI drain. Launched only by verify_live_replay_session.py.
use eframe::egui;
use egui_charts::{theme::Theme, widget::SeriesId};
use std::{
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    controls::{Action, Controls, Response},
    feed::Feed,
    replay_control::SentReplay,
    scene::{ChartScene, FeedBatch, SceneUpdate},
    transport::{Event, Source, Worker, chart_url, spawn},
    wire::{Bar, Message},
};

struct Runtime {
    feed: Feed,
    scene: ChartScene,
    worker: Worker,
    ctx: egui::Context,
    pending_frames: usize,
}
impl Runtime {
    fn new(worker: Worker) -> Self {
        Self {
            feed: Feed::default(),
            scene: ChartScene::new(),
            worker,
            ctx: egui::Context::default(),
            pending_frames: 0,
        }
    }
    fn one(&mut self, deadline: Instant) {
        let event = self
            .worker
            .rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("actual stream deadline");
        match event {
            Event::Data(message) => {
                let Message::Frame(frame) = *message else {
                    panic!("unexpected stream data");
                };
                let mut batch = FeedBatch::new(&self.feed);
                batch.apply(&mut self.feed, frame).unwrap();
                assert_ne!(
                    self.scene.sync_batch(&self.feed, batch),
                    SceneUpdate::Rejected
                );
                self.scene
                    .prepare_paint(&self.feed, &Theme::dark(), None, true);
                assert!(self.scene.main_series_matches_feed(&self.feed));
                if self.feed.loaded && !self.feed.presentation_current() {
                    self.pending_frames += 1;
                    assert!(self.scene.presentation_pending());
                    assert!(self.scene.chart.bars(SeriesId::MAIN).is_empty());
                    assert_eq!(self.scene.backend_plots(), 0);
                    assert_eq!(self.scene.script_objects(), 0);
                    assert_eq!(self.scene.stored_drawings(), 0);
                    let output = self.ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1000., 700.),
                            )),
                            ..Default::default()
                        },
                        |ui| {
                            self.scene.show(ui);
                        },
                    );
                    assert!(
                        output.shapes.len() < 20,
                        "a pending scene must paint a waiting label, not old chart"
                    );
                }
            }
            Event::Connecting | Event::Connected => {}
            Event::Error(e) => panic!("actual stream error: {e}"),
            Event::Disconnected | Event::Finished => panic!("actual stream ended"),
        }
    }
    fn until(&mut self, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(25);
        while !done(self) {
            self.one(deadline);
        }
    }
    fn exact(&self, expected: &[Bar], replay: bool, at: Option<i64>, drawings: usize) {
        assert_eq!(self.feed.closed(), expected);
        assert_eq!(self.feed.replay, replay);
        assert_eq!(self.feed.replay_at, at);
        assert!(self.feed.presentation_current());
        assert!(!self.scene.presentation_pending());
        assert!(self.scene.main_series_matches_feed(&self.feed));
        assert_eq!(self.scene.stored_drawings(), drawings);
    }
}
fn response(controls: &mut Controls) -> Response {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if let Some(r) = controls.poll() {
            return r;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
}
fn command(
    runtime: &mut Runtime,
    controls: &mut Controls,
    action: Action,
    expected: &[Bar],
    replay: bool,
    at: Option<i64>,
    drawings: usize,
    stream_first: bool,
) {
    let before = runtime.feed.closed().to_vec();
    let old_frames = runtime.pending_frames;
    let mut request =
        SentReplay::review(&runtime.feed, &action).expect("valid actual control review");
    assert!(controls.send(action.clone()));
    assert!(!controls.send(action.clone()), "no concurrent duplicate");
    assert_eq!(runtime.feed.closed(), before, "no optimistic bar change");
    assert!(!request.confirmed(&runtime.feed));
    let done = |r: &Runtime| {
        r.feed.presentation_current()
            && r.feed.replay == replay
            && r.feed.replay_at == at
            && r.feed.closed() == expected
    };
    if stream_first {
        runtime.until(done);
        assert!(
            !request.confirmed(&runtime.feed),
            "matching stream alone is not the ack"
        );
    }
    let received = response(controls);
    assert_eq!(received.action, action);
    assert_eq!(received.http_status, Some(200));
    assert!(received.result.is_ok(), "{:?}", received.result);
    assert!(request.acknowledge(&action));
    if !stream_first {
        assert!(
            !request.confirmed(&runtime.feed),
            "HTTP alone is not matching stream"
        );
        runtime.until(done);
    }
    assert!(request.confirmed(&runtime.feed));
    assert!(
        runtime.pending_frames > old_frames,
        "actual price/control transition must have withheld old scene"
    );
    runtime.until(|r| !r.feed.indicators.is_empty());
    runtime.exact(expected, replay, at, drawings);
    println!(
        "actual {action:?}: {} canonical bars, at {at:?}, withheld {} intermediate frames, {drawings} stored drawings",
        expected.len(),
        runtime.pending_frames - old_frames
    );
}

#[test]
#[ignore = "Disposable actual Host only; run Python harness"]
fn actual_replay_start_step_rewind_end_stop_split_drains() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_HOST").as_deref(),
        Ok("yes")
    );
    let origin = std::env::var("TALYX_NATIVE_TEST_ORIGIN").unwrap();
    let workspace = std::env::var("TALYX_NATIVE_TEST_WORKSPACE").unwrap();
    let chart = std::env::var("TALYX_NATIVE_TEST_CHART").unwrap();
    let session = std::env::var("TALYX_WINDOW_SESSION").unwrap();
    let worker = spawn(Source::Live(
        chart_url(&origin, &workspace, &chart, &session).unwrap(),
    ));
    let mut runtime = Runtime::new(worker);
    runtime.until(|r| {
        r.feed.presentation_current()
            && r.feed.complete_window()
            && !r.feed.partial
            && r.feed.closed().len() >= 50
            && !r.feed.indicators.is_empty()
            && r.scene.stored_drawings() == 2
    });
    assert_eq!(runtime.feed.closed().len(), 50);
    let live = runtime.feed.closed().to_vec();
    assert!(!runtime.feed.replay);
    let mut controls = Controls::new(&origin, &workspace, &chart, &session).unwrap();

    let at = live[14].time;
    command(
        &mut runtime,
        &mut controls,
        Action::ReplayStart { at },
        &live[..15],
        true,
        Some(at),
        1,
        false,
    );
    let end = live[17].time;
    command(
        &mut runtime,
        &mut controls,
        Action::ReplayStep { bars: 3 },
        &live[..18],
        true,
        Some(end),
        1,
        true,
    );
    let rewind = live[5].time;
    command(
        &mut runtime,
        &mut controls,
        Action::ReplayStart { at: rewind },
        &live[..6],
        true,
        Some(rewind),
        1,
        false,
    );
    let final_at = live[49].time;
    command(
        &mut runtime,
        &mut controls,
        Action::ReplayStep { bars: 1000 },
        &live,
        true,
        Some(final_at),
        2,
        true,
    );
    assert!(runtime.feed.replay_end);
    assert!(SentReplay::review(&runtime.feed, &Action::ReplayStep { bars: 1 }).is_none());
    command(
        &mut runtime,
        &mut controls,
        Action::ReplayStop,
        &live,
        false,
        None,
        2,
        false,
    );
    assert!(!runtime.feed.replay_end);
    println!(
        "PASS actual replay controls: five requests, complete native stream/scene, no retained future rows"
    );
}
