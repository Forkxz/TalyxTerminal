//! Native read-only DOM using the exact shared orderbook_view cache. No
//! subscriptions, orders, account access, fabricated quotes, or chart writes.
use crate::{
    feed::Feed,
    orderbook_view::{Book, Cache, Origin, Record},
};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Vec2};
use egui_charts::theme::Theme;

const ROW_HEIGHT: f32 = 20.;
const MID_HEIGHT: f32 = 30.;
const STACKED_MID_HEIGHT: f32 = 44.;
const TEXT_GAP: f32 = 4.;
pub fn levels_for_height(h: f32) -> usize {
    if !h.is_finite() || h <= MID_HEIGHT {
        return 8;
    }
    (((h - MID_HEIGHT) / (2. * ROW_HEIGHT)).floor() as usize).clamp(8, 50)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ask,
    Bid,
}
#[derive(Debug, Clone, PartialEq)]
pub struct LadderRow {
    pub price: f64,
    pub qty: f64,
    pub cum: f64,
    pub pct: f64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct LadderSide {
    pub rows: Vec<LadderRow>,
    pub total: f64,
    pub best: Option<f64>,
}
pub fn build_ladder_rows(levels: &[[f64; 2]], side: Side, max_levels: usize) -> LadderSide {
    let mut sorted = levels
        .iter()
        .copied()
        .filter(|l| l[0].is_finite() && l[1].is_finite() && l[1] > 0.)
        .collect::<Vec<_>>();
    sorted.sort_by(|a, b| {
        if side == Side::Ask {
            a[0].total_cmp(&b[0])
        } else {
            b[0].total_cmp(&a[0])
        }
    });
    sorted.truncate(max_levels.min(50));
    let best = sorted.first().map(|l| l[0]);
    let max = sorted.iter().map(|l| l[1]).fold(0., f64::max);
    let mut running = 0.;
    let mut rows = sorted
        .into_iter()
        .map(|l| {
            running += l[1];
            LadderRow {
                price: l[0],
                qty: l[1],
                cum: running,
                pct: if max > 0. {
                    (l[1] / max * 100.).min(100.)
                } else {
                    0.
                },
            }
        })
        .collect::<Vec<_>>();
    if side == Side::Ask {
        rows.reverse();
    }
    LadderSide {
        rows,
        total: running,
        best,
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Ladder {
    pub asks: LadderSide,
    pub bids: LadderSide,
    pub midpoint: Option<f64>,
    pub spread: Option<f64>,
    pub spread_pct: Option<f64>,
    pub bid_share: f64,
    pub crossed: bool,
}
pub fn ladder(book: &Book, max_levels: usize) -> Ladder {
    let asks = build_ladder_rows(&book.asks, Side::Ask, max_levels);
    let bids = build_ladder_rows(&book.bids, Side::Bid, max_levels);
    let (midpoint, spread, crossed) = match (asks.best, bids.best) {
        (Some(a), Some(b)) => {
            let sum = a + b;
            let mid = if sum.is_finite() {
                sum / 2.
            } else {
                a / 2. + b / 2.
            };
            (
                Some(mid),
                if a >= b && (a - b).is_finite() {
                    Some(a - b)
                } else {
                    None
                },
                a < b,
            )
        }
        (a, b) => (a.or(b), None, false),
    };
    let spread_pct = spread
        .zip(midpoint)
        .and_then(|(s, m)| (m > 0.).then_some(s / m * 100.))
        .filter(|v| v.is_finite());
    let sum = asks.total + bids.total;
    let bid_share = if sum.is_finite() && sum > 0. {
        bids.total / sum * 100.
    } else if !sum.is_finite() {
        let denom = asks.total / 2. + bids.total / 2.;
        if denom.is_finite() && denom > 0. {
            (bids.total / 2.) / denom * 100.
        } else {
            50.
        }
    } else {
        50.
    };
    Ladder {
        asks,
        bids,
        midpoint,
        spread,
        spread_pct,
        bid_share,
        crossed,
    }
}
/// JS toFixed rounds an exact binary value, with ties away from zero.
/// For the normal compact-quantity range, avoid an f64 multiply rounding
/// twice (2.675 toFixed(2) is 2.67, not 2.68).
fn fixed(n: f64, d: usize) -> String {
    if !n.is_finite() {
        return "—".into();
    }
    if n.abs() >= 1e21 {
        return format!("{n:e}").replace("e", "e+");
    }
    let a = n.abs();
    let bits = a.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let mantissa = (bits & ((1u64 << 52) - 1)) | if exponent > 0 { 1 << 52 } else { 0 };
    let e = if exponent == 0 {
        -1074
    } else {
        exponent - 1023 - 52
    };
    let scale = 10_u128.pow(d as u32);
    let m = u128::from(mantissa) * scale;
    let scaled = if e >= 0 {
        m.checked_shl(e as u32).unwrap_or(u128::MAX)
    } else if -e >= 128 {
        0
    } else {
        let shift = (-e) as u32;
        let floor = m >> shift;
        let remainder = m & ((1u128 << shift) - 1);
        floor + u128::from(remainder >= (1u128 << (shift - 1)))
    };
    let sign = if n < 0. { "-" } else { "" };
    if d == 0 {
        format!("{sign}{scaled}")
    } else {
        format!("{sign}{}.{:0d$}", scaled / scale, scaled % scale)
    }
}
fn trim_decimal(s: String) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}
pub fn compact_qty(n: f64) -> String {
    if !n.is_finite() || n == 0. {
        return "0".into();
    }
    let a = n.abs();
    if a >= 1e9 {
        return format!("{}G", fixed(n / 1e9, 1));
    }
    if a >= 1e6 {
        return format!("{}M", fixed(n / 1e6, 1));
    }
    if a >= 1e4 {
        return format!("{}k", fixed(n / 1e3, 0));
    }
    if a >= 1e3 {
        return format!("{}k", fixed(n / 1e3, 1));
    }
    if a >= 100. {
        return format!("{:.0}", (n + 0.5).floor());
    }
    let d = if a >= 10. {
        1
    } else if a >= 1. {
        2
    } else if a >= 0.01 {
        3
    } else if a >= 0.001 {
        4
    } else if a >= 0.0001 {
        5
    } else if a >= 1e-6 {
        6
    } else {
        return format!("{n:.1e}");
    };
    trim_decimal(fixed(n, d))
}
/// Original Intl formatting uses a shortest decimal value with fixed digits,
/// grouping, and no negative zero. Avoid parsing formatted display into data.
pub fn format_price(n: f64, digits: usize) -> String {
    if !n.is_finite() {
        return "—".into();
    }
    let d = digits.min(20);
    let negative = n < 0. && n.abs() >= 0.5 * 10_f64.powi(-(d as i32));
    let text = n.abs().to_string();
    let (whole, frac) = text.split_once('.').unwrap_or((&text, ""));
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return fixed(n, d.min(6));
    }
    let mut all = whole.as_bytes().to_vec();
    all.extend(frac.bytes().take(d));
    all.resize(whole.len() + d, b'0');
    if frac.as_bytes().get(d).is_some_and(|b| *b >= b'5') {
        let mut carry = true;
        for b in all.iter_mut().rev() {
            if *b == b'9' {
                *b = b'0';
            } else {
                *b += 1;
                carry = false;
                break;
            }
        }
        if carry {
            all.insert(0, b'1');
        }
    }
    let split = all.len() - d;
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    for (i, b) in all[..split].iter().enumerate() {
        if i > 0 && (split - i) % 3 == 0 {
            out.push(',');
        }
        out.push(char::from(*b));
    }
    if d > 0 {
        out.push('.');
        out.extend(all[split..].iter().map(|b| char::from(*b)));
    }
    out
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    OfflineFixture,
    VerifiedReadOnly,
    /// Authorized historical-only transport, never a session observation.
    RecordedOnly,
}
fn time_label(r: &Record) -> String {
    let millis = i64::try_from(r.event_ns / 1_000_000).ok();
    millis
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string())
        .unwrap_or_else(|| "Unknown event time".into())
}
fn origin_label(r: &Record) -> &'static str {
    match r.origin {
        Origin::Historical => "Recorded minute bucket",
        Origin::SessionSnapshot => "Session snapshot",
        Origin::StreamUpdate => "Session update",
    }
}
pub fn state_label(feed: &Feed, cache: &Cache, available: bool, context: Context) -> String {
    if !available || !feed.loaded {
        return "Chart stream unavailable · no stale book".into();
    }
    if !cache.dom_active_for(feed) {
        return match context {
            Context::OfflineFixture => "No scoped order-book fixture".into(),
            Context::VerifiedReadOnly => "No authorized order-book scope".into(),
            Context::RecordedOnly => "No authorized recorded order-book scope".into(),
        };
    }
    if cache.revoked {
        return "Order-book session revoked · waiting for fresh scope".into();
    }
    if feed.replay {
        return "Replay · no recorded closed-minute snapshot".into();
    }
    if context == Context::RecordedOnly {
        return "No recorded closed-minute snapshot".into();
    }
    match cache.status.as_deref() {
        Some("market_closed") => "Market closed · no current observation".into(),
        Some("history_only") => "Historical only · no current observation".into(),
        Some("delayed") => "Delayed session · waiting for observation".into(),
        Some("recovering" | "failed") => "Order-book session unavailable".into(),
        _ => "Waiting for scoped session observation".into(),
    }
}
#[derive(Default)]
pub struct DomView {
    open: bool,
}
impl DomView {
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }
    /// Shared right rail for standalone or embedded UI. Closing it only
    /// changes local visibility, never retires a still-authorized cache.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        feed: &Feed,
        cache: &Cache,
        theme: &Theme,
        available: bool,
        context: Context,
    ) {
        if !self.open {
            return;
        }
        let id = ui
            .scope_id()
            .with(("talyx-dom", feed.document.as_ref().map(|d| d.id.as_str())));
        let mut close = false;
        egui::Panel::right(id)
            .default_size(296.)
            .min_size(248.)
            .max_size(440.)
            .resizable(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("DOM ladder");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui.button("×").on_hover_text("Close DOM").clicked();
                    });
                });
                if let Some(doc) = &feed.document {
                    ui.label(doc.symbol());
                }
                ui.label(
                    RichText::new(match context {
                        Context::OfflineFixture => "OFFLINE fixture · read-only",
                        Context::VerifiedReadOnly => "Scoped observations · read-only",
                        Context::RecordedOnly => "Historical-only · read-only",
                    })
                    .small()
                    .color(theme.chart.axis_text),
                );
                let Some(record) = available
                    .then(|| {
                        if context == Context::RecordedOnly {
                            cache.latest_recorded(feed)
                        } else {
                            cache.latest(feed)
                        }
                    })
                    .flatten()
                else {
                    ui.separator();
                    ui.label(state_label(feed, cache, available, context));
                    return;
                };
                ui.label(
                    RichText::new(if context == Context::RecordedOnly {
                        "Recorded minute bucket · not current/live"
                    } else {
                        origin_label(record)
                    })
                    .small()
                    .color(theme.chart.axis_text),
                );
                ui.label(
                    RichText::new(time_label(record))
                        .small()
                        .color(theme.chart.axis_text),
                );
                if feed.replay {
                    ui.label(RichText::new("Replay · live DOM paused").small());
                } else if cache.status.as_deref() == Some("delayed") {
                    ui.label(RichText::new("Delayed source · observation only").small());
                }
                let precision = feed
                    .document
                    .as_ref()
                    .and_then(|d| d.display.get("precision"))
                    .and_then(|v| v.as_u64())
                    .map(|n| n.min(20) as usize)
                    .or_else(|| {
                        feed.price_format
                            .as_ref()
                            .map(|p| p.precision.min(20) as usize)
                    })
                    .unwrap_or(2);
                let height = (ui.available_height() - 68.).max(0.);
                let width = ui.available_width();
                let (header, response) =
                    ui.allocate_exact_size(Vec2::new(width, 22.), Sense::hover());
                for (i, (label, cell)) in ["Price", "Size", "Total"]
                    .into_iter()
                    .zip(column_cells(header))
                    .enumerate()
                {
                    paint_cell(
                        ui,
                        cell,
                        response.id.with(i),
                        label,
                        11.,
                        i == 0,
                        theme.chart.axis_text,
                    );
                }
                let model = egui::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        // Best prices and spread are independent of visible depth (at
                        // least one level is retained). Measure using the actual
                        // scroll viewport before choosing the visible depth.
                        let depth = levels_for_height(height);
                        let mut model = ladder(&record.book, depth);
                        let (mid, spread) = midpoint_labels(&model, precision);
                        let width = ui.available_width();
                        let stacked =
                            midpoint_stacked(ui, width, &mid, &spread, theme.chart.axis_text);
                        let mid_height = if stacked {
                            STACKED_MID_HEIGHT
                        } else {
                            MID_HEIGHT
                        };
                        let fitted_depth = levels_for_height(height - (mid_height - MID_HEIGHT));
                        if fitted_depth != depth {
                            model = ladder(&record.book, fitted_depth);
                        }
                        for row in &model.asks.rows {
                            paint_row(
                                ui,
                                row,
                                precision,
                                theme.chart.candle_down,
                                theme.chart.axis_text,
                            );
                        }
                        let (r, response) =
                            ui.allocate_exact_size(Vec2::new(width, mid_height), Sense::hover());
                        ui.painter().rect_filled(r, 1., theme.ui.panel_bg_secondary);
                        let [mid_cell, spread_cell] =
                            midpoint_cells(ui, r, &mid, &spread, stacked, theme.chart.axis_text);
                        paint_cell(
                            ui,
                            mid_cell,
                            response.id.with("mid"),
                            &mid,
                            12.,
                            true,
                            theme.chart.axis_text,
                        );
                        paint_cell(
                            ui,
                            spread_cell,
                            response.id.with("spread"),
                            &spread,
                            11.,
                            stacked,
                            theme.chart.axis_text,
                        );
                        for row in &model.bids.rows {
                            paint_row(
                                ui,
                                row,
                                precision,
                                theme.chart.candle_up,
                                theme.chart.axis_text,
                            );
                        }
                        model
                    })
                    .inner;
                ui.separator();
                let bid_share = model.bid_share.clamp(0., 100.);
                ui.horizontal(|ui| {
                    ui.colored_label(
                        theme.chart.candle_up,
                        format!("Bid {:.0}% ({})", bid_share, compact_qty(model.bids.total)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            theme.chart.candle_down,
                            format!(
                                "({}) {:.0}% Ask",
                                compact_qty(model.asks.total),
                                100. - bid_share
                            ),
                        );
                    });
                });
                let (bar, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.), Sense::hover());
                let split = bar.left() + bar.width() * (bid_share / 100.) as f32;
                ui.painter().rect_filled(
                    Rect::from_min_max(bar.min, Pos2::new(split, bar.bottom())),
                    0.,
                    theme.chart.candle_up,
                );
                ui.painter().rect_filled(
                    Rect::from_min_max(Pos2::new(split, bar.top()), bar.max),
                    0.,
                    theme.chart.candle_down,
                );
            });
        if close {
            self.open = false;
        }
    }
}
// All labels have independent hit/clip rectangles. The ellipsis is display
// only; hovering always exposes the complete formatted numeric value.
fn paint_cell(
    ui: &mut egui::Ui,
    cell: Rect,
    id: egui::Id,
    full: &str,
    size: f32,
    left: bool,
    color: Color32,
) {
    let painter = ui.painter();
    let mut galley = painter.layout_no_wrap(full.to_owned(), FontId::monospace(size), color);
    if galley.size().x > cell.width() {
        galley = painter.layout_no_wrap(full.to_owned(), FontId::monospace(9.), color);
    }
    if galley.size().x > cell.width() {
        let mut short = full.to_owned();
        loop {
            short.pop();
            galley = painter.layout_no_wrap(format!("{short}…"), FontId::monospace(9.), color);
            if galley.size().x <= cell.width() || short.is_empty() {
                break;
            }
        }
    }
    let anchor = if left {
        cell.left_center()
    } else {
        cell.right_center()
    };
    let align = if left {
        Align2::LEFT_CENTER
    } else {
        Align2::RIGHT_CENTER
    };
    let pos = align.anchor_size(anchor, galley.size()).min;
    painter.with_clip_rect(cell).galley(pos, galley, color);
    ui.interact(cell, id, Sense::hover()).on_hover_text(full);
}
fn column_cells(r: Rect) -> [Rect; 3] {
    // A little more width for high precision prices, with a physical gap
    // between every adjacent pair even when values are extremely long.
    let split1 = r.left() + r.width() * 0.52;
    let split2 = r.left() + r.width() * 0.76;
    [
        Rect::from_min_max(
            Pos2::new(r.left() + 4., r.top()),
            Pos2::new(split1 - TEXT_GAP / 2., r.bottom()),
        ),
        Rect::from_min_max(
            Pos2::new(split1 + TEXT_GAP / 2., r.top()),
            Pos2::new(split2 - TEXT_GAP / 2., r.bottom()),
        ),
        Rect::from_min_max(
            Pos2::new(split2 + TEXT_GAP / 2., r.top()),
            Pos2::new(r.right() - 4., r.bottom()),
        ),
    ]
}
fn midpoint_labels(model: &Ladder, precision: usize) -> (String, String) {
    let mid = model
        .midpoint
        .map(|n| format_price(n, precision))
        .unwrap_or_else(|| "—".into());
    let a = if model.crossed {
        "Crossed book"
    } else if model.asks.best.is_some() && model.bids.best.is_some() {
        "Mid"
    } else {
        "One-side best"
    };
    let spread = model
        .spread
        .map(|s| {
            format!(
                "Spread {}{}",
                format_price(s, precision),
                model
                    .spread_pct
                    .map(|v| format!(" ({v:.2}%)"))
                    .unwrap_or_default()
            )
        })
        .unwrap_or_else(|| "Spread —".into());
    (format!("{a} {mid}"), spread)
}
fn midpoint_widths(ui: &egui::Ui, mid: &str, spread: &str, color: Color32) -> (f32, f32) {
    let painter = ui.painter();
    (
        painter
            .layout_no_wrap(mid.to_owned(), FontId::monospace(12.), color)
            .size()
            .x,
        painter
            .layout_no_wrap(spread.to_owned(), FontId::monospace(11.), color)
            .size()
            .x,
    )
}
fn midpoint_stacked(ui: &egui::Ui, width: f32, mid: &str, spread: &str, color: Color32) -> bool {
    let (a, b) = midpoint_widths(ui, mid, spread, color);
    a + b + 9. + TEXT_GAP > width
}
fn midpoint_cells(
    ui: &egui::Ui,
    r: Rect,
    mid: &str,
    spread: &str,
    stacked: bool,
    color: Color32,
) -> [Rect; 2] {
    let r = Rect::from_min_max(r.min + Vec2::new(5., 0.), r.max - Vec2::new(4., 0.));
    if stacked {
        let y = r.center().y;
        [
            Rect::from_min_max(r.min, Pos2::new(r.right(), y - 1.)),
            Rect::from_min_max(Pos2::new(r.left(), y + 1.), r.max),
        ]
    } else {
        let (a, b) = midpoint_widths(ui, mid, spread, color);
        let split = r.left() + a + ((r.width() - a - b) / 2.).max(0.);
        [
            Rect::from_min_max(r.min, Pos2::new(split - TEXT_GAP / 2., r.bottom())),
            Rect::from_min_max(Pos2::new(split + TEXT_GAP / 2., r.top()), r.max),
        ]
    }
}
fn paint_row(ui: &mut egui::Ui, row: &LadderRow, precision: usize, color: Color32, text: Color32) {
    let (r, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let fill = r.left() + r.width() * (row.pct / 100.).clamp(0., 1.) as f32;
    ui.painter().rect_filled(
        Rect::from_min_max(r.min, Pos2::new(fill, r.bottom())),
        0.,
        color.gamma_multiply(0.22),
    );
    for (i, (value, cell)) in [
        format_price(row.price, precision),
        compact_qty(row.qty),
        compact_qty(row.cum),
    ]
    .into_iter()
    .zip(column_cells(r))
    .enumerate()
    {
        paint_cell(ui, cell, response.id.with(i), &value, 11.5, i == 0, text);
    }
}
