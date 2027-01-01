//! Backend-computed indicator and comparison rows are keyed by the Talyx display time,
//! independently of the widget's current viewport, never recomputed or forward-filled.
use crate::feed::{Feed, MAX_BARS};
use crate::wire::{ComparisonFrame, IndicatorFrame, PriceFormat, RowOp, WireError};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default)]
pub struct RowData {
    pub plots: BTreeMap<String, BTreeMap<i64, Option<f64>>>,
}

impl RowData {
    pub fn apply(
        &mut self,
        op: RowOp,
        time: &[i64],
        columns: &BTreeMap<String, Vec<Option<f64>>>,
        splice_from: Option<i64>,
        allowed: &BTreeSet<i64>,
    ) -> Result<(), WireError> {
        if columns.values().any(|col| col.len() != time.len()) {
            return Err(WireError::ColumnLength);
        }
        if time.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(WireError::Unordered);
        }
        if op == RowOp::Replace {
            self.plots.clear();
        }
        if op == RowOp::Splice
            && let Some(from) = splice_from
        {
            for rows in self.plots.values_mut() {
                rows.split_off(&from);
            }
        }
        for (id, column) in columns {
            let rows = self.plots.entry(id.clone()).or_default();
            for (&t, &v) in time.iter().zip(column) {
                if allowed.contains(&t) {
                    rows.insert(t, v.filter(|n| n.is_finite()));
                }
            }
            while rows.len() > MAX_BARS + 1 {
                rows.pop_first();
            }
        }
        self.retain(allowed);
        Ok(())
    }
    pub fn retain(&mut self, allowed: &BTreeSet<i64>) {
        for rows in self.plots.values_mut() {
            rows.retain(|time, _| allowed.contains(time));
        }
    }
    pub fn value(&self, plot: &str, time: i64) -> Option<f64> {
        self.plots.get(plot)?.get(&time).copied().flatten()
    }
}

#[derive(Debug, Clone, Default)]
pub struct IndicatorData {
    pub rows: RowData,
    pub meta: Vec<Value>,
    pub presentation_revision: u64,
    pub script_drawings: crate::script_drawings::DrawingState,
    pub dynamic_colors: BTreeSet<String>,
    pub color_rows: BTreeMap<String, BTreeMap<i64, Value>>,
    pub behind_chart: bool,
    pub no_scale: bool,
    pub rich_outputs_pending: bool,
    pub heatmap: Option<std::sync::Arc<crate::heatmap_view::Grid>>,
    pub heatmap_replay: bool,
    pub profile: Option<std::sync::Arc<crate::realized_profile::Profile>>,
    pub profile_replay: bool,
    pub status_text: Option<String>,
}
impl IndicatorData {
    pub fn apply(
        &mut self,
        mut frame: IndicatorFrame,
        from: Option<i64>,
        allowed: &BTreeSet<i64>,
    ) -> Result<(), WireError> {
        let rebuild = frame.op == RowOp::Replace || frame.meta.is_some();
        let next_heatmap = if let Some(raw) = frame.heatmap_grid.take() {
            if frame.op != RowOp::Replace
                || !frame.time.is_empty()
                || !frame.values.is_empty()
                || frame.replay.is_none()
            {
                return Err(WireError::InvalidHeatmap);
            }
            Some(std::sync::Arc::new(crate::heatmap_view::Grid::parse(
                raw.clone(),
            )?))
        } else {
            None
        };
        let next_profile = if let Some(raw) = frame.profile_rows.take() {
            if frame.op != RowOp::Replace
                || !frame.time.is_empty()
                || !frame.values.is_empty()
                || frame.replay.is_none()
            {
                return Err(WireError::InvalidProfile);
            }
            Some(std::sync::Arc::new(
                crate::realized_profile::Profile::parse(
                    raw,
                    frame.profile_dock.take(),
                    frame.profile_colors.take(),
                    frame.profile_window.take(),
                )?,
            ))
        } else {
            None
        };
        if frame
            .colors
            .values()
            .any(|col| col.len() != frame.time.len())
        {
            return Err(WireError::ColumnLength);
        }
        // Validate staged drawing state before touching existing row values.
        let next_drawings = if frame.op == RowOp::Replace
            || frame.drawings.is_some()
            || frame.drawing_changes.is_some()
            || frame.bar_index_offset.is_some_and(|raw| {
                raw.checked_add(self.script_drawings.bar_index_shift)
                    .is_none_or(|shifted| shifted > self.script_drawings.bar_index_offset)
            }) {
            Some(self.script_drawings.next(&frame, allowed)?)
        } else {
            None
        };
        self.rows
            .apply(frame.op, &frame.time, &frame.values, from, allowed)?;
        if let Some(next) = next_drawings {
            self.script_drawings = next;
        }
        if frame.op == RowOp::Replace {
            self.dynamic_colors.clear();
            self.color_rows.clear();
            self.rich_outputs_pending = false;
            self.heatmap = next_heatmap;
            self.heatmap_replay = frame.replay.unwrap_or(false);
            self.profile = next_profile;
            self.profile_replay = frame.replay.unwrap_or(false);
        }
        if let Some(meta) = frame.meta {
            self.meta = meta;
        }
        self.dynamic_colors.extend(frame.colors.keys().cloned());
        if frame.op == RowOp::Splice
            && let Some(start) = from
        {
            for rows in self.color_rows.values_mut() {
                rows.split_off(&start);
            }
        }
        for (plot, values) in frame.colors {
            let rows = self.color_rows.entry(plot).or_default();
            for (&time, color) in frame.time.iter().zip(values) {
                if allowed.contains(&time) {
                    rows.insert(time, color);
                }
            }
        }
        self.retain(allowed);
        if let Some(behind) = frame.behind_chart {
            self.behind_chart = behind;
        }
        if let Some(no_scale) = frame.no_scale {
            self.no_scale = no_scale;
        }
        if frame.status_text.is_some() {
            self.status_text = frame.status_text;
        }
        if rebuild {
            self.presentation_revision = self.presentation_revision.wrapping_add(1);
        }

        Ok(())
    }
    pub fn retain(&mut self, allowed: &BTreeSet<i64>) {
        self.rows.retain(allowed);
        for rows in self.color_rows.values_mut() {
            rows.retain(|time, _| allowed.contains(time));
        }
    }
    pub fn color(&self, plot: &str, time: i64) -> Option<&Value> {
        self.color_rows.get(plot)?.get(&time)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ComparisonData {
    pub rows: RowData,
    pub price_format: Option<PriceFormat>,
}
impl ComparisonData {
    pub fn apply(
        &mut self,
        frame: ComparisonFrame,
        allowed: &BTreeSet<i64>,
    ) -> Result<(), WireError> {
        if frame.op == RowOp::Splice {
            return Err(WireError::InvalidSplice);
        }
        self.rows.apply(
            frame.op,
            &frame.time,
            &BTreeMap::from([("value".into(), frame.value)]),
            None,
            allowed,
        )?;
        if let Some(format) = frame.price_format {
            self.price_format = Some(format);
        }
        Ok(())
    }
}

/// Original indicatorView.plot() reads the raw peer column at the same source
/// row, only while the peer is not explicitly hidden by its style override.
pub fn stack_source<'a>(data: &IndicatorData, meta: &'a Value, styles: &Value) -> Option<&'a str> {
    let id = meta.get("stackWith")?.as_str()?;
    (!id.is_empty()
        && styles
            .get(id)
            .and_then(|v| v.get("visible"))
            .and_then(Value::as_bool)
            != Some(false)
        && data.rows.plots.contains_key(id))
    .then_some(id)
}

/// Stack once, then invert. An absent/NA peer adds nothing; an absent raw
/// value is whitespace. Never recurse into the referenced plot's styling.
pub fn plotted_value(
    data: &IndicatorData,
    plot: &str,
    source: i64,
    stack: Option<&str>,
    invert: bool,
) -> Option<f64> {
    let raw = data.rows.value(plot, source)?;
    let value = stack
        .and_then(|id| data.rows.value(id, source))
        .map_or(raw, |add| raw + add);
    let value = if invert { -value } else { value };
    value.is_finite().then_some(value)
}
/// Resolve Pine plot offsets in logical-bar space, never timestamp arithmetic.
/// The web seriesOutput first filters source indices using barCount-show_last.
/// Projected/nonuniform historical times are read directly from the target bar.
/// Future logical slots without a received chart bar are not synthesized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlotRow {
    pub source_time: i64,
    pub target_time: i64,
    pub logical: usize,
}
pub fn plot_rows(feed: &Feed, meta: &Value) -> (Vec<PlotRow>, bool) {
    let times = feed.bars().map(|b| b.time).collect::<Vec<_>>();
    let offset = meta.get("offset").and_then(Value::as_i64).unwrap_or(0);
    let first = meta
        .get("show_last")
        .and_then(Value::as_u64)
        .map(|n| {
            times
                .len()
                .saturating_sub(usize::try_from(n).unwrap_or(usize::MAX))
        })
        .unwrap_or(0);
    let mut rows = Vec::with_capacity(times.len() - first);
    let mut future = false;
    for (source, &source_time) in times.iter().enumerate().skip(first) {
        let target = source as i128 + offset as i128;
        if target < 0 {
            continue; // same as the original LWC clipping before logical zero
        }
        if target >= times.len() as i128 {
            future = true;
            continue;
        }
        let logical = target as usize;
        rows.push(PlotRow {
            source_time,
            target_time: times[logical],
            logical,
        });
    }
    (rows, future)
}
