//! Shared presentation coordinator for standalone and embedded Chart clients.
//! One chart widget, canonical rows and owned render views. The outer client
//! retains transport, session/authorization, Feed ownership, Host navigation,
//! workspace lifecycle and explicit edit controls; this module makes no calls.
use crate::{
    adapter::{document_renderer, same_plain_row},
    color_view,
    drawing_view::StoredDrawings,
    feed::{Feed, MAX_BARS},
    footprint_view::{FootprintCache, FootprintView},
    projection_view::{self, ProjectionMode, ProjectionView},
    series_view::ExternalView,
    wire::{Document, Frame, Operation, WireError},
    workspace_alerts::{AlertLineView, WorkspaceAlerts},
};
use egui_charts::{
    ChartType,
    model::{BarData, Timeframe},
    theme::Theme,
    widget::{Chart, SeriesId},
};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    sync::Arc,
};

/// Merge-scan the retained renderer rows against the authoritative current
/// canonical rows. An evicted first row is simply skipped; a correction,
/// changed forming row, wrong slot, mutation or color is freshly converted.
/// The same ordered Vec goes through the original widget replacement.
fn reuse_canonical_rows(
    feed: &Feed,
    installed: &[egui_charts::model::Bar],
) -> Vec<egui_charts::model::Bar> {
    let mut prior = installed.iter().peekable();
    let mut out = Vec::with_capacity(feed.closed().len() + usize::from(feed.forming().is_some()));
    for raw in feed.bars() {
        while prior
            .peek()
            .is_some_and(|r| r.time.timestamp_millis() < raw.time)
        {
            prior.next();
        }
        if prior.peek().is_some_and(|r| same_plain_row(r, raw)) {
            out.push(prior.next().expect("matched retained row").clone());
        } else if let Some(bar) = projection_view::main_bar(raw, false) {
            out.push(bar);
        }
    }
    out
}
/// Coalesce one outer UI drain. Call mark_reset on transport invalidation,
/// even if a new valid replacement arrives in the same drain.
#[derive(Debug, Clone, Copy)]
pub struct FeedBatch {
    dirty: bool,
    updates_only: bool,
    was_loaded: bool,
    old_forming: Option<i64>,
    reset: bool,
    closed_append_reuse: bool,
}
impl FeedBatch {
    pub fn new(feed: &Feed) -> Self {
        Self {
            dirty: false,
            updates_only: true,
            was_loaded: feed.loaded,
            old_forming: feed.forming().map(|b| b.time),
            reset: false,
            closed_append_reuse: false,
        }
    }
    pub fn apply(&mut self, feed: &mut Feed, frame: Frame) -> Result<bool, WireError> {
        let is_update = matches!(&frame, Frame::Update { .. });
        // Only consider one strictly newer closed row in an already coherent
        // live batch, optionally followed by a valid forming observation
        // at one strictly later, non-overlapping open time. Corrections,
        // replay, other coalesced changes, splice and replacement retain
        // the full conversion path. The original
        // Outbox.split windowRows counts closed replacement rows, not a
        // possible forming tick: require the complete closed prefix before
        // applying the append, not merely a complete resulting window.
        let append = !self.dirty
            && !self.reset
            && feed.presentation_current()
            && feed.closed().len() >= feed.expected_rows
            && !feed.partial
            && !feed.replay
            && matches!(&frame, Frame::Bars(b)
                if b.op == Operation::Append && !b.replay && b.columns.time.len() == 1
                && feed.closed().last().is_some_and(|old| old.time < b.columns.time[0]));
        // The original Outbox puts a close before the next forming tick,
        // and may coalesce ticks at the same open time. Only extend an
        // already eligible append by that one forming slot. A different
        // forming timestamp, overlap, update before the close, or any
        // other changed frame irrevocably falls back for this drain.
        let following_forming = self.closed_append_reuse
            && feed.presentation_current()
            && !feed.replay
            && matches!(&frame, Frame::Update { bar, replay: false }
                if feed.closed().last().is_some_and(|closed|
                    closed.close_time >= closed.time && bar.time > closed.time
                    && bar.time >= closed.close_time && bar.close_time >= bar.time)
                && feed.forming().is_none_or(|current| current.time == bar.time));
        let changed = match feed.apply(frame) {
            Ok(changed) => changed,
            Err(error) => {
                self.closed_append_reuse = false;
                return Err(error);
            }
        };
        if changed {
            self.closed_append_reuse = append || following_forming;
        }
        self.dirty |= changed;
        if changed && !is_update {
            self.updates_only = false;
        }
        Ok(changed)
    }
    pub fn mark_reset(&mut self) {
        self.dirty = true;
        self.updates_only = false;
        self.reset = true;
        self.closed_append_reuse = false;
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneUpdate {
    Unchanged,
    Incremental,
    Rebuilt,
    Rejected,
}

/// The shared render-only scene. The widget is exposed for the *local* UI
/// (pan/zoom, local drawing and studies), not for Host communication.
/// All canonical-data installs and render view ownership go through this
/// coordinator. Both consumers must keep the same series identity and
/// visible-style policy rather than invoking a second native projection.
pub struct ChartScene {
    pub chart: Chart,
    visual: Option<ChartType>,
    last_document: Option<Document>,
    external: ExternalView,
    drawings: StoredDrawings,
    projection: ProjectionView,
    footprint_cache: FootprintCache,
    footprint: FootprintView,
    workspace_lines: AlertLineView,
    heatmaps: crate::heatmap_view::HeatmapView,
    realized_profiles: crate::realized_profile::View,
    orderbook_cache: crate::orderbook_view::Cache,
    liquidity: crate::orderbook_view::View,
    dom: crate::dom_view::DomView,
    crosshair_instance: u64,
    crosshair_generation: u64,
    layout_crosshair: Option<crate::crosshair_sync::Placement>,
    presentation_pending: bool,
}
impl Default for ChartScene {
    fn default() -> Self {
        Self::new()
    }
}
impl ChartScene {
    pub fn new() -> Self {
        let mut chart = Chart::new(BarData::from_bars(Vec::new()));
        chart.set_visible_bars(120);
        chart.set_bar_limit(SeriesId::MAIN, NonZeroUsize::new(MAX_BARS + 1));
        Self {
            chart,
            visual: None,
            last_document: None,
            external: ExternalView::default(),
            drawings: StoredDrawings::default(),
            projection: ProjectionView::default(),
            footprint_cache: FootprintCache::default(),
            footprint: FootprintView::default(),
            workspace_lines: AlertLineView::default(),
            heatmaps: crate::heatmap_view::HeatmapView::default(),
            realized_profiles: Default::default(),
            orderbook_cache: Default::default(),
            liquidity: Default::default(),
            dom: Default::default(),
            crosshair_instance: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            crosshair_generation: 0,
            layout_crosshair: None,
            presentation_pending: false,
        }
    }
    /// Shell session invalidation can retire the entire widget. Standalone
    /// may retain local controls and use Feed::await_replace / mark_reset.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
    pub fn visual(&self) -> Option<ChartType> {
        self.visual
    }
    pub fn presentation_pending(&self) -> bool {
        self.presentation_pending
    }
    pub fn backend_plots(&self) -> usize {
        self.external.count() + self.heatmaps.count() + self.realized_profiles.count()
    }
    pub fn script_objects(&self) -> usize {
        self.external.scripts.count
    }
    pub fn stored_drawings(&self) -> usize {
        self.drawings.count()
    }
    pub fn pending_drawings(&self) -> usize {
        self.drawings.pending
    }
    pub fn pending_outputs(&self) -> usize {
        self.external.pending_outputs + self.heatmaps.pending + self.realized_profiles.pending
    }
    pub fn orderbook(&self) -> &crate::orderbook_view::Cache {
        &self.orderbook_cache
    }
    pub fn dom_visible(&self) -> bool {
        self.dom.is_open()
    }
    pub fn set_dom_visible(&mut self, shown: bool) {
        self.dom.set_open(shown);
    }
    /// The Chart library owns the DOM right rail; Shell may embed this
    /// exact method but must supply only its verified scoped adapter cache.
    pub fn show_dom(
        &mut self,
        ui: &mut eframe::egui::Ui,
        feed: &Feed,
        theme: &Theme,
        available: bool,
        context: crate::dom_view::Context,
    ) {
        self.dom.show(
            ui,
            feed,
            &self.orderbook_cache,
            theme,
            available && feed.presentation_current(),
            context,
        );
    }
    pub fn liquidity_active(&self) -> bool {
        self.liquidity.active()
    }
    pub fn set_orderbook_cache(
        &mut self,
        feed: &Feed,
        cache: crate::orderbook_view::Cache,
    ) -> SceneUpdate {
        if !cache.scope.as_ref().is_some_and(|s| s.matches(feed)) {
            return SceneUpdate::Rejected;
        }
        self.orderbook_cache = cache;
        self.liquidity.sync(
            &mut self.chart,
            feed,
            &self.orderbook_cache,
            &Theme::dark(),
            true,
        );
        SceneUpdate::Rebuilt
    }
    pub fn realized_profiles(&self) -> usize {
        self.realized_profiles.count()
    }
    pub fn estimated_heatmaps(&self) -> usize {
        self.heatmaps.count()
    }
    pub fn alert_lines(&self) -> usize {
        self.workspace_lines.count()
    }
    pub fn projection_active(&self) -> bool {
        self.projection.active()
    }
    pub fn footprint_active(&self, feed: &Feed) -> bool {
        self.footprint_cache.active_for(feed, self.visual.is_none())
    }
    pub fn footprint_counts(&self) -> (usize, usize) {
        self.footprint_cache.counts()
    }
    pub fn projection_mode(&self, feed: &Feed) -> Option<ProjectionMode> {
        projection_view::mode(feed, self.visual.is_none())
    }
    fn transparent_host(&self, feed: &Feed) -> bool {
        self.projection_mode(feed).is_some() || self.footprint_active(feed)
    }
    fn document_type(&self, feed: &Feed) -> ChartType {
        self.visual.unwrap_or_else(|| {
            document_renderer(
                feed.document
                    .as_ref()
                    .map(|d| d.chart_type.as_str())
                    .unwrap_or("candles"),
            )
        })
    }
    /// True only for non-projecting local visual styles. Native Renko/Kagi,
    /// Heikin/P&F/etc. would re-project already canonical backend rows.
    pub fn valid_visual(visual: Option<ChartType>) -> bool {
        visual.is_none_or(|v| {
            matches!(
                v,
                ChartType::Candles
                    | ChartType::Bars
                    | ChartType::HollowCandles
                    | ChartType::Line
                    | ChartType::LineWithMarkers
                    | ChartType::StepLine
                    | ChartType::Area
                    | ChartType::HlcArea
                    | ChartType::Baseline
                    | ChartType::Columns
                    | ChartType::HighLow
                    | ChartType::VolumeCandles
            )
        })
    }
    pub fn set_visual(&mut self, feed: &Feed, visual: Option<ChartType>) -> SceneUpdate {
        if !Self::valid_visual(visual) {
            return SceneUpdate::Rejected;
        }
        if visual == self.visual {
            return SceneUpdate::Unchanged;
        }
        self.visual = visual;
        self.chart.set_chart_type(self.document_type(feed));
        self.rebuild_main_bars(feed)
    }
    /// Accept a prevalidated cache (fixture or a future authorized outer
    /// Market subscription). Scope mismatch always falls back to candles.
    /// This method never opens Market or assumes credentials.
    pub fn set_footprint_cache(&mut self, feed: &Feed, cache: FootprintCache) -> SceneUpdate {
        self.footprint_cache = cache;
        self.rebuild_main_bars(feed)
    }
    /// Fast append/update only for a forming bar in the existing generation
    /// with no dependent row-indexed script/color repaint.
    pub fn sync_batch(&mut self, feed: &Feed, batch: FeedBatch) -> SceneUpdate {
        if !batch.dirty {
            return SceneUpdate::Unchanged;
        }
        if batch.reset {
            self.footprint_cache = FootprintCache::default();
            self.orderbook_cache = Default::default();
            self.liquidity.sync(
                &mut self.chart,
                feed,
                &self.orderbook_cache,
                &Theme::dark(),
                false,
            );
            // Retire the previous feed's owned indicator/plot/drawing handles
            // before a coalesced fresh replacement, even at equal revision.
            let empty = Feed::default();
            self.drawings.sync(&mut self.chart, &empty, &self.external);
            self.external.sync(&mut self.chart, &empty);
            self.heatmaps
                .sync(&mut self.chart, &empty, &Theme::dark(), false);
            self.realized_profiles
                .sync(&mut self.chart, &empty, &Theme::dark(), false);
            // Invalidate owned overlays even when new rows follow the reset
            // in the same caller drain. No stale scope cache is reused.
            self.projection
                .sync(&mut self.chart, feed, false, &Theme::dark());
            self.footprint.sync(
                &mut self.chart,
                &self.footprint_cache,
                feed,
                false,
                &Theme::dark(),
            );
            self.workspace_lines.sync(
                &mut self.chart,
                None,
                &WorkspaceAlerts::default(),
                Theme::dark().ui.accent,
            );
        }
        if batch.updates_only
            && !self.external.colors.active()
            && !color_view::has_colors(feed)
            && !feed.indicators.values().any(|data| {
                data.script_drawings.snapshot.is_some() || data.script_drawings.missing_snapshot
            })
            && batch.was_loaded
            && !self.presentation_pending
            && feed.presentation_current()
            && let Some(forming) = feed.forming()
            && batch.old_forming.is_none_or(|time| time == forming.time)
            && let Some(bar) = projection_view::main_bar(forming, self.transparent_host(feed))
            && self.chart.update(SeriesId::MAIN, bar)
        {
            return SceneUpdate::Incremental;
        }
        if self
            .orderbook_cache
            .scope
            .as_ref()
            .is_some_and(|scope| !scope.matches(feed))
        {
            self.orderbook_cache = Default::default();
        }
        if let Some(doc) = feed.document.as_ref() {
            let changed = self
                .last_document
                .as_ref()
                .is_none_or(|old| old.id != doc.id || !old.same_series(doc));
            if self
                .last_document
                .as_ref()
                .is_none_or(|old| old.symbol() != doc.symbol())
            {
                self.chart.set_symbol(doc.symbol());
            }
            if changed {
                self.chart.drawings_mut().clear_all();
                if let Some(interval) = timeframe(doc.timeframe()) {
                    self.chart.set_timeframe(interval);
                }
                self.visual = None;
            }
            // Mode/step/cluster scope may change without changing the
            // underlying chart series. Do not resurrect a retired cache
            // if that setting is later switched back.
            if self
                .footprint_cache
                .scope
                .as_ref()
                .is_some_and(|scope| !scope.matches(doc))
            {
                self.footprint_cache = FootprintCache::default();
            }
            self.last_document = Some(doc.clone());
        }
        self.chart.set_chart_type(self.document_type(feed));
        let precision = feed
            .document
            .as_ref()
            .and_then(crate::chart_configuration::display_precision)
            .map(usize::from)
            .or_else(|| {
                feed.price_format
                    .as_ref()
                    .map(|p| p.precision.min(16) as usize)
            });
        self.chart.set_price_formatter(precision.map(|p| {
            Arc::new(egui_charts::scales::DefaultPriceFormatter::with_precision(
                p,
            )) as _
        }));
        self.install_main_bars(feed, batch.closed_append_reuse)
    }
    fn rebuild_main_bars(&mut self, feed: &Feed) -> SceneUpdate {
        self.install_main_bars(feed, false)
    }
    fn install_main_bars(&mut self, feed: &Feed, closed_append_reuse: bool) -> SceneUpdate {
        self.presentation_pending = feed.loaded && !feed.presentation_current();
        let empty = Feed::default();
        let feed = if feed.presentation_current() {
            feed
        } else {
            &empty
        };
        let special = self.transparent_host(feed);
        let bars = if feed.loaded {
            // Reuse only the plain, coherent, dependency-free conversion.
            // Never replace the original set_data call with update/remove:
            // the pinned widget has different eviction, history and event
            // semantics on those APIs. Every reused payload is independently
            // checked against the *current* reducer, including exact cap
            // rollover and a formerly forming row.
            let reuse = closed_append_reuse
                && !special
                && !feed.replay
                && self.visual.is_none()
                && feed.indicators.is_empty()
                && feed.comparisons.is_empty()
                && !self.external.colors.active()
                && feed.document.as_ref().is_some_and(|doc| {
                    doc.chart_type == "candles"
                        && doc.indicators.is_empty()
                        && doc.comparisons.is_empty()
                });
            if reuse {
                reuse_canonical_rows(feed, self.chart.bars(SeriesId::MAIN))
            } else {
                feed.bars()
                    .filter_map(|b| projection_view::main_bar(b, special))
                    .collect()
            }
        } else {
            Vec::new()
        };
        if !self.chart.set_data(SeriesId::MAIN, bars) {
            return SceneUpdate::Rejected;
        }
        self.crosshair_generation = self.crosshair_generation.wrapping_add(1);
        self.clear_layout_crosshair();
        self.external.sync(&mut self.chart, feed);
        self.heatmaps
            .sync(&mut self.chart, feed, &Theme::dark(), true);
        self.realized_profiles
            .sync(&mut self.chart, feed, &Theme::dark(), true);
        self.drawings.sync(&mut self.chart, feed, &self.external);
        SceneUpdate::Rebuilt
    }
    /// Paint preparation is idempotent and independent of any feed command.
    /// The outer client supplies workspace alert state only if it has
    /// validated the corresponding read-only scope. A missing source,
    /// denied stream, unloaded window or replay removes alert lines.
    pub fn prepare_paint(
        &mut self,
        feed: &Feed,
        theme: &Theme,
        workspace: Option<&WorkspaceAlerts>,
        chart_stream_available: bool,
    ) {
        let empty = Feed::default();
        let ready = feed.presentation_current();
        let feed = if ready { feed } else { &empty };
        let chart_stream_available = chart_stream_available && ready;
        if self
            .crosshair_member(feed, chart_stream_available)
            .is_none()
        {
            self.clear_layout_crosshair();
        }
        self.projection
            .sync(&mut self.chart, feed, self.visual.is_none(), theme);
        self.footprint.sync(
            &mut self.chart,
            &self.footprint_cache,
            feed,
            self.visual.is_none(),
            theme,
        );
        if self
            .orderbook_cache
            .scope
            .as_ref()
            .is_some_and(|scope| !scope.matches(feed))
        {
            self.orderbook_cache = Default::default();
        }
        self.liquidity.sync(
            &mut self.chart,
            feed,
            &self.orderbook_cache,
            theme,
            chart_stream_available,
        );
        self.heatmaps
            .sync(&mut self.chart, feed, theme, chart_stream_available);
        self.realized_profiles
            .sync(&mut self.chart, feed, theme, chart_stream_available);
        if let Some(w) = workspace {
            self.workspace_lines.sync(
                &mut self.chart,
                feed.document
                    .as_ref()
                    .filter(|_| feed.loaded && !feed.replay && chart_stream_available),
                w,
                theme.ui.accent,
            );
        } else {
            self.workspace_lines.sync(
                &mut self.chart,
                None,
                &WorkspaceAlerts::default(),
                theme.ui.accent,
            );
        }
    }
    /// Read-only render diagnostics use the original canonical row payloads
    /// and special transparent host colors; ordinary Pine recoloring is not
    /// counted as a change to provider data.
    pub fn main_series_matches_feed(&self, feed: &Feed) -> bool {
        let special = self.transparent_host(feed);
        let actual = self.chart.bars(SeriesId::MAIN);
        if !feed.presentation_current() {
            return actual.is_empty();
        }
        let expected = feed
            .bars()
            .filter_map(|b| projection_view::main_bar(b, special))
            .collect::<Vec<_>>();
        expected.len() == actual.len()
            && actual.iter().zip(expected).all(|(a, e)| {
                a.time == e.time
                    && a.open == e.open
                    && a.high == e.high
                    && a.low == e.low
                    && a.close == e.close
                    && a.volume == e.volume
                    && a.payload == e.payload
                    && (!special || a.colors == e.colors)
            })
    }
    /// Current membership for this scene; the outer layout must not include
    /// an unavailable, detaching or unrelated scene.
    pub fn crosshair_member(
        &self,
        feed: &Feed,
        available: bool,
    ) -> Option<crate::crosshair_sync::Member> {
        let doc = feed.document.as_ref()?;
        let last = self.last_document.as_ref()?;
        if doc.id != last.id || !doc.same_series(last) || doc.series != last.series {
            return None;
        }
        crate::crosshair_sync::Member::new(
            self.crosshair_instance,
            self.crosshair_generation,
            feed,
            available,
        )
    }
    /// Capture one physical pointer observation after this scene's show().
    pub fn crosshair_sample(
        &self,
        feed: &Feed,
        response: &eframe::egui::Response,
        available: bool,
    ) -> Option<crate::crosshair_sync::PointerSample> {
        crate::crosshair_sync::pointer_sample(
            self.crosshair_member(feed, available)?,
            &self.chart,
            feed,
            response,
        )
    }
    /// Accept only a current receiver-specific borrowed dispatch before
    /// painting each frame. Passing None clears an old external cursor.
    pub fn apply_layout_crosshair(
        &mut self,
        feed: &Feed,
        available: bool,
        peer: Option<crate::crosshair_sync::PeerCrosshair<'_>>,
    ) -> Option<crate::crosshair_sync::Placement> {
        let requested =
            self.crosshair_member(feed, available)
                .zip(peer)
                .and_then(|(member, peer)| {
                    crate::crosshair_sync::placement(&member, &self.chart, feed, peer)
                });
        if requested != self.layout_crosshair {
            crate::crosshair_sync::paint(&mut self.chart, requested);
            self.layout_crosshair = requested;
        }
        requested
    }
    pub fn clear_layout_crosshair(&mut self) {
        if self.layout_crosshair.take().is_some() {
            crate::crosshair_sync::paint(&mut self.chart, None);
        }
    }
    /// Capture the actual pre-paint local range, after applying any inbound
    /// one-shot navigation, before the next user interaction.
    pub fn navigation_baseline(
        &self,
        feed: &Feed,
        available: bool,
    ) -> Option<crate::layout_navigation::Baseline> {
        Some(crate::layout_navigation::baseline(
            self.crosshair_member(feed, available)?,
            &self.chart,
        ))
    }
    /// Observe the widget's actual physical interaction and events. Call
    /// once on the final egui pass with the pre-frame baseline.
    pub fn navigation_intent(
        &self,
        feed: &Feed,
        available: bool,
        before: &crate::layout_navigation::Baseline,
        response: &eframe::egui::Response,
        events: &[egui_charts::widget::ChartEvent],
    ) -> Option<crate::layout_navigation::Intent> {
        crate::layout_navigation::observe(
            self.crosshair_member(feed, available)?,
            &self.chart,
            feed,
            before,
            response,
            events,
        )
    }
    /// Explicit UI button action; not a command from a chart delta.
    pub fn latest_intent(
        &self,
        feed: &Feed,
        available: bool,
        button: &eframe::egui::Response,
    ) -> Option<crate::layout_navigation::Intent> {
        crate::layout_navigation::latest(self.crosshair_member(feed, available)?, button)
    }
    /// Apply a one-shot layout peer command locally; out-of-window demands
    /// are explicit results, not backend calls or invented data.
    pub fn apply_layout_navigation(
        &mut self,
        feed: &Feed,
        available: bool,
        peer: crate::layout_navigation::PeerNavigation,
    ) -> crate::layout_navigation::Applied {
        crate::layout_navigation::apply(
            self.crosshair_member(feed, available),
            &mut self.chart,
            feed,
            peer,
        )
    }
    pub fn show(&mut self, ui: &mut eframe::egui::Ui) -> eframe::egui::Response {
        if self.presentation_pending {
            ui.label("Waiting for matching replay/live state and canonical bars; previous data withheld.")
        } else {
            self.chart.show(ui)
        }
    }
}
pub fn timeframe(s: &str) -> Option<Timeframe> {
    match s {
        "1m" => Some(Timeframe::Min1),
        "5m" => Some(Timeframe::Min5),
        "15m" => Some(Timeframe::Min15),
        "30m" => Some(Timeframe::Min30),
        "1h" => Some(Timeframe::Hour1),
        "4h" => Some(Timeframe::Hour4),
        "1d" => Some(Timeframe::Day1),
        "1w" => Some(Timeframe::Week1),
        "1M" => Some(Timeframe::Month1),
        _ => {
            let (index, _) = s.char_indices().last()?;
            let (n, unit) = s.split_at(index);
            let n: u64 = n.parse().ok()?;
            let factor = match unit {
                "s" => 1,
                "m" => 60,
                "h" => 3600,
                "d" => 86400,
                _ => return None,
            };
            NonZeroU64::new(n.checked_mul(factor)?).map(Timeframe::Custom)
        }
    }
}
