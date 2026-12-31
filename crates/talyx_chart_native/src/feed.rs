//! Independent Chart state reducer. Rendering must not silently re-project data.
use crate::wire::{Bar, BarsFrame, Document, Frame, Operation, PriceFormat, WireError};

pub const MAX_BARS: usize = 50_000;

#[derive(Debug, Clone, Default)]
pub struct Feed {
    closed: Vec<Bar>,
    forming: Option<Bar>,
    pub loaded: bool,
    pub expected_rows: usize,
    pub partial: bool,
    pub live_only: bool,
    pub has_more_before: bool,
    pub has_more_after: bool,
    pub limit_reached: bool,
    pub box_size: Option<f64>,
    pub price_format: Option<PriceFormat>,
    pub document: Option<Document>,
    pub revision: Option<u64>,
    pub status: Option<String>,
    pub problem: Option<serde_json::Value>,
    pub delay_minutes: Option<f64>,
    pub status_since: Option<i64>,
    pub replay: bool,
    pub replay_at: Option<i64>,
    pub replay_end: bool,
    pub unsupported_frames: usize,
}

impl Feed {
    pub fn closed(&self) -> &[Bar] {
        &self.closed
    }
    pub fn forming(&self) -> Option<&Bar> {
        self.forming.as_ref()
    }
    pub fn bars(&self) -> impl Iterator<Item = &Bar> {
        self.closed.iter().chain(self.forming.iter())
    }
    pub fn complete_window(&self) -> bool {
        self.loaded && self.closed.len() + usize::from(self.forming.is_some()) >= self.expected_rows
    }

    /// A new subscription must not append to the old generation's window.
    pub fn await_replace(&mut self) {
        self.loaded = false;
        self.forming = None;
        self.revision = None;
        self.status = None;
        self.problem = None;
        self.delay_minutes = None;
        self.status_since = None;
    }
    fn reset_series(&mut self) {
        self.closed.clear();
        self.forming = None;
        self.loaded = false;
        self.expected_rows = 0;
        self.partial = false;
        self.live_only = false;
        self.has_more_before = false;
        self.has_more_after = false;
        self.limit_reached = false;
        self.box_size = None;
        self.price_format = None;
        self.status = None;
        self.problem = None;
        self.delay_minutes = None;
        self.status_since = None;
        self.replay = false;
        self.replay_at = None;
        self.replay_end = false;
    }
    /// True only when price data or document presentation changed: redraw once per UI frame.
    pub fn apply(&mut self, frame: Frame) -> Result<bool, WireError> {
        match frame {
            Frame::Document { revision, document } => {
                if self.revision.is_some_and(|old| revision < old) {
                    return Ok(false);
                }
                if self
                    .document
                    .as_ref()
                    .is_some_and(|old| !old.same_series(&document))
                {
                    self.reset_series();
                }
                self.document = Some(document);
                self.revision = Some(revision);
                Ok(true)
            }
            Frame::Bars(frame) => self.apply_bars(*frame),
            Frame::Update { bar, replay } => {
                if !self.loaded {
                    return Ok(false);
                }
                bar.validate()?;
                if self.closed.last().is_some_and(|last| bar.time <= last.time) {
                    return Ok(false);
                }
                self.forming = Some(bar);
                self.replay = replay;
                if self.closed.is_empty() && self.partial {
                    self.partial = false;
                }
                Ok(true)
            }
            Frame::PriceFormat { price_format } => {
                self.price_format = Some(price_format);
                Ok(true)
            }
            Frame::Status {
                state,
                problem,
                since,
                delay_minutes,
            } => {
                self.status = Some(state);
                self.problem = problem;
                self.delay_minutes = delay_minutes;
                self.status_since = Some(since);
                Ok(false)
            }
            Frame::Replay { active, at, end } => {
                self.replay = active;
                self.replay_at = at;
                self.replay_end = end;
                Ok(false)
            }
            Frame::Unsupported => {
                self.unsupported_frames += 1;
                Ok(false)
            }
        }
    }

    fn apply_bars(&mut self, frame: BarsFrame) -> Result<bool, WireError> {
        if frame.op != Operation::Replace && !self.loaded {
            return Ok(false);
        }
        // Validate the entire payload before changing any current data.
        let rows = frame.columns.into_bars()?;
        let old_empty = self.closed.is_empty() && self.forming.is_none();
        match frame.op {
            Operation::Replace => {
                self.closed = rows;
                self.forming = None;
                self.loaded = true;
                self.expected_rows = frame.window_rows.unwrap_or(self.closed.len());
                self.price_format = frame.price_format;
                self.partial = frame.partial;
                self.live_only = frame.live_only;
                self.has_more_before = frame.has_more_before;
                self.has_more_after = frame.has_more_after;
                self.limit_reached = frame.limit_reached;
                self.box_size = frame.box_size;
            }
            Operation::Splice => {
                let start = frame.start.ok_or(WireError::InvalidSplice)?;
                if start > self.closed.len() {
                    return Err(WireError::InvalidSplice);
                }
                if start > 0
                    && rows
                        .first()
                        .is_some_and(|first| first.time < self.closed[start - 1].time)
                {
                    return Err(WireError::Unordered);
                }
                self.closed.truncate(start);
                self.forming = None;
                self.append(rows);
            }
            Operation::Append => {
                // A closed bar can arrive after a newer forming tick. Do not duplicate or lose it.
                self.append(rows);
                if self
                    .forming
                    .as_ref()
                    .zip(self.closed.last())
                    .is_some_and(|(forming, closed)| forming.time <= closed.time)
                {
                    self.forming = None;
                }
                if old_empty && !self.closed.is_empty() && self.partial {
                    self.partial = false;
                }
            }
        }
        self.replay = frame.replay;
        let drop = self.closed.len().saturating_sub(MAX_BARS);
        if drop > 0 {
            self.closed.drain(..drop);
            self.has_more_before = true;
        }
        Ok(true)
    }
    fn append(&mut self, rows: Vec<Bar>) {
        let last_closed = self.closed.last().map(|bar| bar.time);
        for row in rows {
            if last_closed.is_some_and(|time| row.time < time) {
                continue;
            }
            if self.closed.last().is_some_and(|last| last.time == row.time) {
                *self.closed.last_mut().expect("existing last") = row;
            } else {
                self.closed.push(row);
            }
        }
    }
}
