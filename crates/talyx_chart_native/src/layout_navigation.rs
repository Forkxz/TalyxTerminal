//! Shared local multi-chart navigation; never opens history or modifies a
//! document. The containing actual layout owns authorized transport and
//! may separately review an unmet data requirement.
use crate::{
    crosshair_sync::{Member, bar_at, unique_members},
    feed::Feed,
};
use chrono::{DateTime, Utc};
use eframe::egui;
use egui_charts::{
    model::LogicalRange,
    widget::{Chart, ChartElementId, ChartEvent, PointerTarget, SeriesId, VisibleTimeRange},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    pub from: i64,
    pub to: i64,
}
impl TimeRange {
    pub fn new(from: i64, to: i64) -> Option<Self> {
        (from < to
            && to.checked_sub(from).is_some()
            && DateTime::<Utc>::from_timestamp_millis(from).is_some()
            && DateTime::<Utc>::from_timestamp_millis(to).is_some())
        .then_some(Self { from, to })
    }
    fn from_native(r: VisibleTimeRange) -> Option<Self> {
        Self::new(r.from.timestamp_millis(), r.to.timestamp_millis())
    }
    fn native(self) -> Option<VisibleTimeRange> {
        Some(VisibleTimeRange::new(
            DateTime::from_timestamp_millis(self.from)?,
            DateTime::from_timestamp_millis(self.to)?,
        ))
    }
}

/// Exact original clampSyncedDateRange arithmetic for valid timestamp ranges.
/// Checked arithmetic fails closed instead of creating an impossible future.
pub fn clamp_date_range(
    range: TimeRange,
    target_cutoff: Option<i64>,
    source_cutoff: Option<i64>,
) -> Option<TimeRange> {
    let range = TimeRange::new(range.from, range.to)?;
    let Some(target) = target_cutoff else {
        return Some(range);
    };
    if range.to <= target {
        return Some(range);
    }
    let width = range.to.checked_sub(range.from)?.max(1);
    let margin = match source_cutoff {
        Some(source) if range.from < source => range.to.checked_sub(source)?.max(0),
        _ => 0,
    };
    let max_to = target.checked_add(margin)?;
    if range.to <= max_to {
        return Some(range);
    }
    TimeRange::new(range.from.min(max_to.checked_sub(width)?), max_to)
}

/// Original centeredRange, in local logical bar coordinates, with its
/// bounded right margin for short histories.
pub fn centered_range(at: f64, from: f64, to: f64, bars: usize) -> Option<(f64, f64)> {
    if ![at, from, to].into_iter().all(f64::is_finite) || to <= from || bars == 0 {
        return None;
    }
    let width = (to - from).max(0.);
    let mut left = (at - width / 2.).max(0.);
    let mut right = left + width;
    let margin = (10_f64).min((bars as f64 * 0.15).floor().max(1.));
    let max_right = bars as f64 - 1. + margin;
    if right > max_right {
        right = max_right.max(1.);
        left = (right - width).max(0.);
        if left == 0. {
            right = max_right.max(1.);
        }
    }
    (right > left).then_some((left, right))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    DateRange(TimeRange),
    Center(i64),
    Latest,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intent {
    source: Member,
    navigation: Navigation,
}
impl Intent {
    pub fn navigation(&self) -> Navigation {
        self.navigation
    }
}
#[derive(Debug, Clone)]
pub struct Baseline {
    member: Member,
    range: Option<TimeRange>,
    click_blocked: bool,
}
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub date_range: bool,
    pub time_click: bool,
}
/// Receiver command is consumed once; not Copy/Clone. It is scoped to exact
/// source and target generations and discarded on membership replacement.
pub struct PeerNavigation {
    source: Member,
    target: Member,
    navigation: Navigation,
}

#[derive(Default)]
pub struct LayoutNavigation {
    options: Options,
    members: Vec<Member>,
    pending: Vec<PeerNavigation>,
}
impl LayoutNavigation {
    pub fn configure(&mut self, options: Options, members: impl IntoIterator<Item = Member>) {
        self.options = options;
        let members: Vec<_> = members.into_iter().collect();
        self.members = if unique_members(&members) {
            members
        } else {
            Vec::new()
        };
        self.pending.retain(|p| {
            self.members.contains(&p.source)
                && self.members.contains(&p.target)
                && allowed(options, p.navigation, p.source == p.target)
        });
    }
    /// Publish at most one unambiguous physical source event from this frame.
    /// An empty frame retires undelivered one-shot work; never echo a receiver.
    pub fn publish_frame(&mut self, intents: impl IntoIterator<Item = Intent>) -> bool {
        self.pending.clear();
        let mut it = intents.into_iter();
        let Some(intent) = it.next() else {
            return false;
        };
        if it.next().is_some() || !self.members.contains(&intent.source) {
            return false;
        }
        for target in &self.members {
            if allowed(self.options, intent.navigation, target == &intent.source) {
                self.pending.push(PeerNavigation {
                    source: intent.source.clone(),
                    target: target.clone(),
                    navigation: intent.navigation,
                });
            }
        }
        !self.pending.is_empty()
    }
    pub fn take_for(&mut self, target: &Member) -> Option<PeerNavigation> {
        let i = self.pending.iter().position(|p| p.target == *target)?;
        Some(self.pending.remove(i))
    }
}
fn allowed(opt: Options, nav: Navigation, is_source: bool) -> bool {
    match nav {
        Navigation::DateRange(_) => !is_source && opt.date_range,
        Navigation::Center(_) => !is_source && opt.time_click,
        Navigation::Latest => is_source || opt.date_range || opt.time_click,
    }
}
fn blocked(chart: &Chart) -> bool {
    chart.drawings().active_tool().is_some()
        || chart.drawings().active_custom_tool().is_some()
        || chart.drawings().curr_drawing().is_some()
        || chart.drawings().dragging_handle().is_some()
        || chart.drawings().selected_ids().next().is_some()
}
pub(crate) fn baseline(member: Member, chart: &Chart) -> Baseline {
    Baseline {
        member,
        range: chart.visible_time_range().and_then(TimeRange::from_native),
        click_blocked: blocked(chart),
    }
}

fn in_plot(chart: &Chart, pos: egui::Pos2) -> bool {
    chart.get_rendered_price_rect().contains(pos)
        || chart.get_rendered_volume_rect().contains(pos)
        || chart
            .get_rendered_indicator_panes()
            .iter()
            .any(|p| p.chart_rect.contains(pos))
}

pub(crate) fn observe(
    member: Member,
    chart: &Chart,
    feed: &Feed,
    before: &Baseline,
    response: &egui::Response,
    events: &[ChartEvent],
) -> Option<Intent> {
    if member != before.member {
        return None;
    }
    // Compare visible UTC edges around the local widget paint. Merely
    // receiving or installing a synchronized range cannot emit a new intent.
    let after = chart.visible_time_range().and_then(TimeRange::from_native);
    let hovered = response
        .hover_pos()
        .is_some_and(|pos| response.contains_pointer() && in_plot(chart, pos));
    let wheel =
        hovered
            && response.ctx.input(|i| {
                i.is_scrolling() || i.events.iter()
        .any(|e|matches!(e,egui::Event::MouseWheel{delta,..} if *delta!=egui::Vec2::ZERO))
            });
    let drag = hovered && response.dragged_by(egui::PointerButton::Primary);
    if !before.click_blocked
        && !blocked(chart)
        && (wheel || drag)
        && let Some(range) = after
        && before.range.is_some()
        && before.range != after
    {
        return Some(Intent {
            source: member,
            navigation: Navigation::DateRange(range),
        });
    }
    // Only an actual unmodified primary plot click reported by the widget,
    // not a double-click, tool, drawing, annotation, price axis or sync.
    if before.click_blocked
        || blocked(chart)
        || before.range != after
        || !hovered
        || events
            .iter()
            .any(|e| matches!(e, ChartEvent::DoubleClick { .. }))
    {
        return None;
    }
    let clicks: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            ChartEvent::Click { position, button }
                if *button == egui::PointerButton::Primary
                    && position.modifiers == egui::Modifiers::NONE
                    && matches!(
                        position.target,
                        None | Some(PointerTarget::Element(ChartElementId::Series(
                            SeriesId::MAIN
                        )))
                    )
                    && matches!(
                        position.origin,
                        Some(egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            ..
                        })
                    )
                    && in_plot(chart, position.pos) =>
            {
                position.time.map(|t| t.timestamp_millis())
            }
            _ => None,
        })
        .collect();
    let [time] = clicks.as_slice() else {
        return None;
    };
    bar_at(feed, *time)?;
    if member.replay_cutoff().is_some_and(|cut| *time > cut) {
        return None;
    }
    Some(Intent {
        source: member,
        navigation: Navigation::Center(*time),
    })
}
pub(crate) fn latest(member: Member, response: &egui::Response) -> Option<Intent> {
    (response.clicked() && response.ctx.input(|i| i.modifiers == egui::Modifiers::NONE)).then_some(
        Intent {
            source: member,
            navigation: Navigation::Latest,
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Range(TimeRange),
    Center(i64),
    LatestReceived,
    /// The local window is not sufficient; no request is sent by this layer.
    HistoryRequired(Navigation),
    Unavailable,
    Retired,
}
pub(crate) fn apply(
    member: Option<Member>,
    chart: &mut Chart,
    feed: &Feed,
    peer: PeerNavigation,
) -> Applied {
    let Some(member) = member.filter(|m| *m == peer.target) else {
        return Applied::Retired;
    };
    let Some(first) = feed.closed().first() else {
        return Applied::Unavailable;
    };
    let Some(last) = feed
        .bars()
        .last()
        .filter(|_| !feed.replay)
        .or_else(|| feed.closed().last())
    else {
        return Applied::Unavailable;
    };
    let latest = last.time;
    let cutoff = member.replay_cutoff();
    match peer.navigation {
        Navigation::DateRange(range) => {
            let Some(range) = clamp_date_range(range, cutoff, peer.source.replay_cutoff()) else {
                return Applied::Unavailable;
            };
            // A detached sliding window must not be passed off as complete.
            if (range.from < first.time && feed.has_more_before)
                || (range.to > last.close_time && feed.has_more_after && !feed.replay)
            {
                return Applied::HistoryRequired(Navigation::DateRange(range));
            }
            if range.to <= first.time || range.from >= last.close_time {
                return Applied::Unavailable;
            }
            // Right whitespace is presentation only; no row is generated.
            // In replay, clamp_date_range already limits it to explicit
            // source replay whitespace; no time after a target cutoff is
            // added when the source has no replay margin.
            let Some(native) = range.native() else {
                return Applied::Unavailable;
            };
            if chart.set_visible_time_range(native) {
                Applied::Range(range)
            } else {
                Applied::Unavailable
            }
        }
        Navigation::Center(time) => {
            let requested = time;
            if (time < first.time && feed.has_more_before)
                || (time > latest && feed.has_more_after && !feed.replay)
            {
                return Applied::HistoryRequired(Navigation::Center(requested));
            }
            let time = time.clamp(first.time, latest.min(cutoff.unwrap_or(latest)));
            let Some((index, bar)) = bar_at(feed, time) else {
                return Applied::Unavailable;
            };
            let Some(logical) = chart.time_to_index(DateTime::from_timestamp_millis(time).unwrap())
            else {
                return Applied::Unavailable;
            };
            // Original centeredRange uses the applied canonical row slots.
            // If custom added points change logical alignment, fail closed
            // rather than center the wrong bar.
            let Some(open) =
                chart.time_to_index(DateTime::from_timestamp_millis(bar.time).unwrap())
            else {
                return Applied::Unavailable;
            };
            if (open - index as f64).abs() > 1e-6 {
                return Applied::Unavailable;
            }
            let Some(current) = chart.visible_logical_range() else {
                return Applied::Unavailable;
            };
            let count = feed.closed().len() + usize::from(!feed.replay && feed.forming().is_some());
            let Some((from, to)) = centered_range(
                logical.clamp(index as f64, index as f64 + 1.),
                current.left as f64,
                current.right as f64,
                count,
            ) else {
                return Applied::Unavailable;
            };
            if chart.set_visible_logical_range(LogicalRange::new(from as f32, to as f32)) {
                Applied::Center(time)
            } else {
                Applied::Unavailable
            }
        }
        Navigation::Latest => {
            if !feed.replay && (feed.has_more_after || feed.closed().len() > 10_000) {
                return Applied::HistoryRequired(Navigation::Latest);
            }
            chart.scroll_to_real_time(false);
            Applied::LatestReceived
        }
    }
}
