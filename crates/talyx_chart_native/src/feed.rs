//! Independent Chart state reducer. Rendering must not silently re-project data.
use crate::series::{ComparisonData, IndicatorData};
use crate::wire::{Bar, BarsFrame, Document, Frame, Operation, PriceFormat, RowOp, WireError};
use std::collections::{BTreeMap, BTreeSet};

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
    pub drawing_group: Option<String>,
    pub revision: Option<u64>,
    pub status: Option<String>,
    pub problem: Option<serde_json::Value>,
    pub delay_minutes: Option<f64>,
    pub status_since: Option<i64>,
    pub replay: bool,
    replay_known: bool,
    // Canonical rows' actual mode is separate from replay control messages.
    // Consumers requiring exact temporal scope must wait for matching rows.
    bars_replay: Option<bool>,
    rewind_wait_for_clock_below: Option<i64>,
    pub navigation: Option<crate::wire::Navigation>,
    pub replay_at: Option<i64>,
    pub replay_end: bool,
    pub replay_state_serial: u64,
    pub unsupported_frames: usize,
    pub indicators: BTreeMap<String, IndicatorData>,
    pub comparisons: BTreeMap<String, ComparisonData>,
    pub indicator_errors: BTreeMap<String, String>,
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

    /// A replay control and its authoritative price data are separate stream
    /// messages. Do not display an old live/replay window or a step's
    /// replacement/append ahead of the state announcing its actual clock.
    /// Projected row timestamps may be synthetic, so check sourceTime.
    pub fn presentation_current(&self) -> bool {
        if !self.loaded
            || self.bars_replay != Some(self.replay)
            || self.rewind_wait_for_clock_below.is_some()
        {
            return false;
        }
        if !self.replay {
            return true;
        }
        let Some(at) = self.replay_at else {
            return false;
        };
        let last = self.forming.as_ref().or_else(|| self.closed.last());
        // On ordinary time bars the original replay item announces the
        // exact last received open timestamp. On projected data the raw
        // observation clock can advance without producing a new column.
        last.is_none_or(|bar| match bar.source_time {
            Some(source) => source <= at,
            None => bar.time == at,
        })
    }
    pub fn crosshair_window_current(&self) -> bool {
        self.presentation_current()
    }

    /// Original web default anti-spoiler cutoff: end of last closed
    /// received bar, or the announced replay time, whichever is later.
    /// A developing bar's nominal future close is not evidence.
    pub fn replay_cutoff(&self) -> Option<i64> {
        if !self.replay || !self.presentation_current() {
            return None;
        }
        let at = self.replay_at?;
        Some(self.closed.last().map_or(at, |b| {
            at.max(if b.close_time > b.time {
                b.close_time - 1
            } else {
                b.source_time.unwrap_or(b.time)
            })
        }))
    }
    fn retire_mode_outputs(&mut self) {
        self.indicators.clear();
        self.comparisons.clear();
        self.indicator_errors.clear();
    }

    /// A new subscription must not append to the old generation's window.
    pub fn await_replace(&mut self) {
        self.loaded = false;
        self.forming = None;
        self.revision = None;
        self.replay_known = false;
        self.bars_replay = None;
        self.rewind_wait_for_clock_below = None;
        self.navigation = None;
        self.indicators.clear();
        self.comparisons.clear();
        self.indicator_errors.clear();
        self.status = None;
        self.problem = None;
        self.delay_minutes = None;
        self.status_since = None;
    }
    fn reset_series(&mut self) {
        self.closed.clear();
        self.indicators.clear();
        self.comparisons.clear();
        self.indicator_errors.clear();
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
        self.replay_known = false;
        self.bars_replay = None;
        self.rewind_wait_for_clock_below = None;
        self.navigation = None;
        self.replay_at = None;
        self.replay_end = false;
    }
    /// True only when price data or document presentation changed: redraw once per UI frame.
    pub fn apply(&mut self, frame: Frame) -> Result<bool, WireError> {
        match frame {
            Frame::Document {
                revision,
                document,
                drawing_group,
            } => {
                if self.revision.is_some_and(|old| revision < old) {
                    return Ok(false);
                }
                if self
                    .document
                    .as_ref()
                    .is_some_and(|old| !old.same_canonical_rows(&document))
                {
                    self.reset_series();
                }
                // A removed or reconfigured ID must not resurrect rows of its old computation.
                if let Some(old) = self.document.as_ref() {
                    if old.id != document.id {
                        for data in self.indicators.values_mut() {
                            data.heatmap = None;
                            data.profile = None;
                        }
                    }
                    self.indicators.retain(|id, _| {
                        unchanged_item(
                            &old.indicators,
                            &document.indicators,
                            id,
                            &["definition", "params"],
                        )
                    });
                    self.comparisons.retain(|id, _| {
                        unchanged_item(
                            &old.comparisons,
                            &document.comparisons,
                            id,
                            &["instrument", "series"],
                        )
                    });
                    self.indicator_errors.retain(|id, _| {
                        unchanged_item(
                            &old.indicators,
                            &document.indicators,
                            id,
                            &["definition", "params"],
                        )
                    });
                }
                self.document = Some(document);
                self.drawing_group = drawing_group;
                self.revision = Some(revision);
                Ok(true)
            }
            Frame::Bars(frame) => self.apply_bars(*frame),
            Frame::Update { bar, replay } => {
                if !self.loaded || replay != self.replay || self.bars_replay != Some(replay) {
                    return Ok(false);
                }
                bar.validate()?;
                if self.closed.last().is_some_and(|last| bar.time <= last.time) {
                    return Ok(false);
                }
                let changed_time = self
                    .forming
                    .as_ref()
                    .is_some_and(|old| old.time != bar.time);
                self.forming = Some(bar);
                if changed_time {
                    self.prune_series();
                }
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
                let changed = !self.replay_known
                    || self.replay != active
                    || self.replay_at != at
                    || self.replay_end != end;
                let rewind = active && self.replay_at.zip(at).is_some_and(|(old, new)| new < old);
                // Actual worker snapshots are freshly bound after the
                // mode/rewind item. Retire any previous worker's rows even
                // if replacement arrived first or dropped only a forming bar.
                if active != self.replay || rewind {
                    self.retire_mode_outputs();
                }
                let mut retired = false;
                for data in self.indicators.values_mut() {
                    if data.profile.is_some()
                        && (data.profile_replay != active || active && self.replay_at != at)
                    {
                        data.profile = None;
                        retired = true;
                    }
                    if data.heatmap.is_some()
                        && (data.heatmap_replay != active
                            || active && self.replay_at.zip(at).is_some_and(|(old, new)| new < old))
                    {
                        data.heatmap = None;
                        retired = true;
                    }
                }
                if !active
                    || self
                        .rewind_wait_for_clock_below
                        .zip(at)
                        .is_some_and(|(old, new)| new < old)
                {
                    self.rewind_wait_for_clock_below = None;
                }
                self.replay = active;
                self.replay_known = true;
                self.replay_at = at;
                self.replay_end = end;
                self.replay_state_serial = self.replay_state_serial.wrapping_add(1);
                Ok(retired || changed)
            }
            Frame::Navigate(nav) => {
                self.navigation = Some(nav);
                Ok(false)
            }
            Frame::Indicator(frame) => {
                // The actual original worker tags indicator mode. Older
                // untagged live fixtures remain supported, never untagged
                // replay or a delayed worker from the opposite mode.
                if !self.loaded
                    || match frame.replay {
                        Some(mode) => self.bars_replay != Some(mode) || self.replay != mode,
                        None => self.bars_replay != Some(false) || self.replay,
                    }
                {
                    return Ok(false);
                }
                let id = frame.instance_id.clone();
                if frame.profile_rows.is_some() {
                    let known = self.document.as_ref().is_some_and(|doc| {
                        doc.indicators.iter().any(|i| {
                            i.get("id").and_then(serde_json::Value::as_str) == Some(id.as_str())
                                && crate::realized_profile::is_definition(i)
                        })
                    });
                    if !known || frame.replay != self.bars_replay {
                        return Ok(false);
                    }
                }
                if let Some(raw) = &frame.heatmap_grid {
                    let known = self.document.as_ref().is_some_and(|doc| {
                        doc.indicators.iter().any(|i| {
                            i.get("id").and_then(serde_json::Value::as_str) == Some(id.as_str())
                                && crate::heatmap_view::is_definition(i)
                        })
                    });
                    if !known || frame.replay != self.bars_replay {
                        return Ok(false);
                    }
                    let cells = raw
                        .get("columns")
                        .and_then(serde_json::Value::as_array)
                        .map(|cols| {
                            cols.iter()
                                .map(|c| {
                                    c.get("levels")
                                        .and_then(serde_json::Value::as_array)
                                        .map_or(0, Vec::len)
                                })
                                .sum::<usize>()
                        })
                        .unwrap_or(0);
                    let old_cells = self
                        .indicators
                        .iter()
                        .filter(|(k, _)| *k != &id)
                        .filter_map(|(_, d)| d.heatmap.as_ref())
                        .map(|g| g.cells())
                        .sum::<usize>();
                    if cells.saturating_add(old_cells) > crate::heatmap_view::MAX_CELLS {
                        return Err(WireError::InvalidHeatmap);
                    }
                }
                if frame.op != RowOp::Replace && !self.indicators.contains_key(&id) {
                    return Ok(false);
                }
                let allowed: BTreeSet<_> = self.bars().map(|bar| bar.time).collect();
                let from = if frame.op == RowOp::Splice {
                    let start = frame.start.ok_or(WireError::InvalidSplice)?;
                    if start > allowed.len() {
                        return Err(WireError::InvalidSplice);
                    }
                    allowed.iter().nth(start).copied()
                } else {
                    None
                };
                // Clone only when first validating a newly delivered series, preserving the last valid
                // rows if the frame fails column validation.
                if let Some(existing) = self.indicators.get_mut(&id) {
                    existing.apply(*frame, from, &allowed)?;
                } else {
                    let mut data = IndicatorData::default();
                    data.apply(*frame, from, &allowed)?;
                    self.indicators.insert(id.clone(), data);
                }
                self.indicator_errors.remove(&id);
                Ok(true)
            }
            Frame::Comparison(frame) => {
                if !self.loaded || self.bars_replay != Some(self.replay) {
                    return Ok(false);
                }
                let id = frame.comparison_id.clone();
                if frame.op != RowOp::Replace && !self.comparisons.contains_key(&id) {
                    return Ok(false);
                }
                let allowed: BTreeSet<_> = self.bars().map(|bar| bar.time).collect();
                if let Some(existing) = self.comparisons.get_mut(&id) {
                    existing.apply(*frame, &allowed)?;
                } else {
                    let mut data = ComparisonData::default();
                    data.apply(*frame, &allowed)?;
                    self.comparisons.insert(id, data);
                }
                Ok(true)
            }
            Frame::IndicatorError {
                instance_id,
                message,
            } => {
                if !self.loaded || self.bars_replay != Some(self.replay) {
                    return Ok(false);
                }
                self.indicators.remove(&instance_id);
                self.indicator_errors.insert(instance_id, message);
                Ok(true)
            }
            Frame::Unsupported => {
                self.unsupported_frames += 1;
                Ok(false)
            }
        }
    }

    fn apply_bars(&mut self, frame: BarsFrame) -> Result<bool, WireError> {
        if frame.op != Operation::Replace
            && (!self.loaded || self.bars_replay != Some(frame.replay))
        {
            // Delayed live append must not contaminate replay rows (or vice
            // versa). Only a replacement can install the new mode.
            return Ok(false);
        }
        // Validate the entire payload before changing any current data.
        let rows = frame.columns.into_bars()?;
        let old_empty = self.closed.is_empty() && self.forming.is_none();
        match frame.op {
            Operation::Replace => {
                let mode_change = self.bars_replay.is_some_and(|mode| mode != frame.replay);
                let rewind = frame.replay
                    && self.closed.last().is_some_and(|old| {
                        rows.last().is_none_or(|new| {
                            new.source_time.unwrap_or(new.time)
                                < old.source_time.unwrap_or(old.time)
                        })
                    });
                if mode_change {
                    self.rewind_wait_for_clock_below = None;
                }
                if rewind
                    && self.bars_replay == Some(true)
                    && let Some(old_at) = self.replay_at
                    && self
                        .closed
                        .last()
                        .is_some_and(|old| old.source_time.unwrap_or(old.time) <= old_at)
                {
                    // Actual backend sends rewind bars before its lower
                    // replay item. Do not infer the new clock from rows.
                    self.rewind_wait_for_clock_below = Some(old_at);
                }
                if mode_change || rewind {
                    self.retire_mode_outputs();
                }
                // Script bar_index drawings belong to the old aligned
                // window until their own new worker replace arrives.
                for data in self.indicators.values_mut() {
                    data.script_drawings.reset();
                    data.heatmap = None;
                    data.profile = None;
                }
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
                for data in self.indicators.values_mut() {
                    data.heatmap = None;
                    data.profile = None;
                }
                self.closed.truncate(start);
                self.forming = None;
                self.append(rows);
            }
            Operation::Append => {
                if !rows.is_empty() {
                    for data in self.indicators.values_mut() {
                        data.profile = None;
                    }
                }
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
        if frame.op == Operation::Replace {
            self.bars_replay = Some(frame.replay);
        } else if self.bars_replay != Some(frame.replay) {
            self.bars_replay = None;
            self.rewind_wait_for_clock_below = None;
        }
        if !self.replay_known {
            self.replay = frame.replay;
        }
        let drop = self.closed.len().saturating_sub(MAX_BARS);
        if drop > 0 {
            self.closed.drain(..drop);
            for data in self.indicators.values_mut() {
                data.script_drawings.trim_left(drop);
            }
            self.has_more_before = true;
        }
        self.prune_series();
        Ok(true)
    }
    fn prune_series(&mut self) {
        if self.indicators.is_empty() && self.comparisons.is_empty() {
            return;
        }
        let times = self.bars().map(|bar| bar.time).collect::<BTreeSet<_>>();
        for item in self.indicators.values_mut() {
            item.retain(&times);
        }
        for item in self.comparisons.values_mut() {
            item.rows.retain(&times);
        }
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

fn unchanged_item(
    old: &[serde_json::Value],
    new: &[serde_json::Value],
    id: &str,
    fields: &[&str],
) -> bool {
    let old = old
        .iter()
        .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id));
    let new = new
        .iter()
        .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id));
    old.zip(new)
        .is_some_and(|(a, b)| fields.iter().all(|field| a.get(field) == b.get(field)))
}
